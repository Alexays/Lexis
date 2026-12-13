import CoreVideo
import Foundation
import Metal

/// The field builder an interlaced film goes through: each frame built up a
/// field at a time to a full picture, or as the film frame it carries, woven
/// back, and stored as ten bit YCbCr with the source's own codes and tags, so
/// the display shows it as the SDR picture it was. A frame with no field to
/// build is stored as it came.
public final class FieldBuilder {
    public static let outputFormat = kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange

    /// How a picture is built from an interlaced frame.
    public enum FieldBuild {
        /// One field built up to a full picture by `Deinterlacer`'s rule:
        /// `second` where it is the frame's second field, between the
        /// frames shown before and after, the frame itself standing in for
        /// one missing at either end.
        case field(VideoField, second: Bool, previous: CVPixelBuffer, next: CVPixelBuffer)
        /// A film frame woven back out of 3:2 pulldown: `field`'s rows from
        /// the frame and the others from `previous`, or the frame as it is
        /// where nil.
        case film(VideoField, previous: CVPixelBuffer?)
    }

    /// What each picture's pass costs the GPU.
    let gpuTiming = GPUTiming(label: "fields")
    private let queue: MTLCommandQueue
    private let pipeline: MTLComputePipelineState
    private let textureCache: CVMetalTextureCache
    private let cacheQueue = DispatchQueue(label: "org.lexis.cvmetal.fields")
    private var pool: PixelBufferPool?
    private var poolWidth = 0
    private var poolHeight = 0
    private let poolCeilingBytes: Int
    private let rendererAttributes: [String: Any]

    private struct Kernel {
        let device: MTLDevice
        let pipeline: MTLComputePipelineState
    }

    private static let kernelLock = NSLock()
    private static var kernel: Kernel?

    private static func compiledKernel() throws -> Kernel {
        kernelLock.lock()
        defer { kernelLock.unlock() }
        if let kernel { return kernel }
        guard let device = MTLCreateSystemDefaultDevice() else { throw ToneMapError.noDevice }
        let library = try device.makeLibrary(source: FieldBuilder.shader, options: nil)
        guard let function = library.makeFunction(name: "lexis_build_fields") else { throw ToneMapError.noDevice }
        let built = Kernel(device: device, pipeline: try device.makeComputePipelineState(function: function))
        kernel = built
        return built
    }

    public init(poolCeilingBytes: Int = 1024 * 1024 * 1024, rendererAttributes: [String: Any] = [:]) throws {
        self.poolCeilingBytes = poolCeilingBytes
        self.rendererAttributes = rendererAttributes
        let kernel = try FieldBuilder.compiledKernel()
        guard let queue = kernel.device.makeCommandQueue() else { throw ToneMapError.noDevice }
        self.queue = queue
        pipeline = kernel.pipeline
        var cache: CVMetalTextureCache?
        let status = CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, kernel.device, nil, &cache)
        guard status == kCVReturnSuccess, let cache else { throw ToneMapError.textureFailed(status) }
        textureCache = cache
    }

    /// `frame` is eight or ten bit biplanar YCbCr, video range: what
    /// VideoToolbox hands back for an SDR stream when asked for its own
    /// depth. Encodes and commits without waiting, as the tone mapper does;
    /// `completion` runs on a Metal callback thread with the stored
    /// picture, tagged as the source was, or nil where the pass failed. With `field`, the picture is built
    /// from an interlaced frame that way, tagged progressive. `appending`
    /// encodes what follows into the same command buffer and answers the
    /// picture `completion` is handed instead.
    public func build(
        _ frame: CVPixelBuffer, field: FieldBuild? = nil,
        appending: ((MTLCommandBuffer, CVPixelBuffer) throws -> CVPixelBuffer)? = nil,
        completion: @escaping (CVPixelBuffer?) -> Void
    ) throws {
        let format = CVPixelBufferGetPixelFormatType(frame)
        let tenBit: Bool
        switch format {
        case kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange: tenBit = false
        case kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange: tenBit = true
        default: throw ToneMapError.unsupportedFormat(format)
        }
        let width = CVPixelBufferGetWidthOfPlane(frame, 0)
        let height = CVPixelBufferGetHeightOfPlane(frame, 0)
        let chromaWidth = CVPixelBufferGetWidthOfPlane(frame, 1)
        let chromaHeight = CVPixelBufferGetHeightOfPlane(frame, 1)
        let output = try makeOutput(width: width, height: height, like: frame)
        if field != nil {
            CVBufferSetAttachment(output, kCVImageBufferFieldCountKey, 1 as CFNumber, .shouldPropagate)
            CVBufferRemoveAttachment(output, kCVImageBufferFieldDetailKey)
        }
        // the frames a field is built between, or a film frame woven with
        let neighbours: [CVPixelBuffer]
        switch field {
        case .field(_, _, let previous, let next): neighbours = [previous, next]
        case .film(_, let previous?): neighbours = [previous]
        default: neighbours = []
        }
        let wrapped = try cacheQueue.sync { () -> PassTextures in
            var planes: [CVMetalTexture] = []
            for picture in [frame] + neighbours {
                planes.append(try texture(picture, plane: 0, format: tenBit ? .r16Unorm : .r8Unorm, width: width, height: height))
                planes.append(try texture(
                    picture, plane: 1, format: tenBit ? .rg16Unorm : .rg8Unorm, width: chromaWidth, height: chromaHeight))
            }
            return PassTextures(
                planes + [
                    try texture(output, plane: 0, format: .r16Unorm, width: width, height: height),
                    try texture(output, plane: 1, format: .rg16Unorm, width: chromaWidth, height: chromaHeight),
                ], cache: textureCache, pool: pool)
        }
        let textures = wrapped.wrappers.compactMap(CVMetalTextureGetTexture)
        guard textures.count == wrapped.wrappers.count, let command = queue.makeCommandBuffer(),
            let encoder = command.makeComputeCommandEncoder()
        else { throw ToneMapError.noDevice }
        // Every row the field holds is the frame's; each row between is built,
        // or woven from `previous`. With no field, the frame is woven with
        // itself: the picture as it came.
        var build: (parity: UInt32, second: UInt32, weaves: UInt32, tenBit: UInt32) = (0, 0, 1, tenBit ? 1 : 0)
        switch field {
        case .field(let field, let second, _, _): build = (UInt32(field.firstRow), second ? 1 : 0, 0, build.tenBit)
        case .film(let field, _?): build.parity = UInt32(field.firstRow)
        default: break
        }
        encoder.setComputePipelineState(pipeline)
        encoder.setBytes(&build, length: MemoryLayout.size(ofValue: build), index: 0)
        // a woven frame reads its previous frame alone: the frame stands in for the next
        let previousPlanes = neighbours.isEmpty ? 0 : 2
        let nextPlanes = neighbours.count > 1 ? 4 : 0
        for plane in 0..<2 {
            let to = textures[textures.count - 2 + plane]
            encoder.setTexture(textures[previousPlanes + plane], index: 0)
            encoder.setTexture(textures[plane], index: 1)
            encoder.setTexture(textures[nextPlanes + plane], index: 2)
            encoder.setTexture(to, index: 3)
            encoder.dispatchThreadgroups(
                MTLSize(width: (to.width + 31) / 32, height: (to.height + 7) / 8, depth: 1),
                threadsPerThreadgroup: MTLSize(width: 32, height: 8, depth: 1))
        }
        encoder.endEncoding()
        let delivered = try appending?(command, output) ?? output
        let pool = self.pool
        command.addCompletedHandler { [wrapped, cacheQueue, gpuTiming] buffer in
            gpuTiming.record((buffer.gpuEndTime - buffer.gpuStartTime) * 1000, beyondPool: pool?.allocatedBeyond ?? 0)
            completion(buffer.status == .completed ? delivered : nil)
            cacheQueue.async { wrapped.release() }
        }
        command.commit()
    }

    deinit {
        // what the cache still holds goes back to the pool while it is there
        cacheQueue.sync { CVMetalTextureCacheFlush(textureCache, 0) }
    }

    func releaseSpareBuffers() {
        pool?.releaseSpareBuffers()
    }

    private func texture(
        _ buffer: CVPixelBuffer, plane: Int, format: MTLPixelFormat, width: Int, height: Int
    ) throws -> CVMetalTexture {
        var texture: CVMetalTexture?
        let status = CVMetalTextureCacheCreateTextureFromImage(
            kCFAllocatorDefault, textureCache, buffer, writableTexture, format, width, height, plane, &texture)
        guard status == kCVReturnSuccess, let texture else { throw ToneMapError.textureFailed(status) }
        return texture
    }

    private func makeOutput(width: Int, height: Int, like source: CVPixelBuffer) throws -> CVPixelBuffer {
        if pool == nil || poolWidth != width || poolHeight != height {
            guard let created = try? PixelBufferPool(
                width: Int32(width), height: Int32(height), pixelFormat: FieldBuilder.outputFormat,
                warmCount: 2, ceilingBytes: poolCeilingBytes, rendererAttributes: rendererAttributes)
            else { throw ToneMapError.bufferFailed(kCVReturnAllocationFailed) }
            pool = created
            poolWidth = width
            poolHeight = height
        }
        var taken = pool!.take()
        if taken == nil {
            // Each landed pass flushes the cache; a pool still dry here may be
            // waiting on a flush that has not run yet.
            cacheQueue.sync { CVMetalTextureCacheFlush(textureCache, 0) }
            taken = pool!.take()
        }
        guard let buffer = taken ?? pool!.takeBeyondCapacity() else {
            throw ToneMapError.bufferFailed(kCVReturnAllocationFailed)
        }
        // The picture is the source's: it keeps the source's own colour
        // tags, mastering data and chroma siting.
        CVBufferPropagateAttachments(source, buffer)
        return buffer
    }

    static let shader = """
    #include <metal_stdlib>
    using namespace metal;

    // a 10 bit code sits in the top bits of the 16 bit sample
    constant float tenBitUnit = 64.0f / 65535.0f;

    // One field of an interlaced plane as a full-height plane, the CPU
    // Deinterlacer's own rule, FFmpeg's bwdif, on whole codes: an eight bit
    // plane comes out as the CPU's does to the code. A 4:2:0 chroma plane's
    // rows alternate between the fields as the luma's do, so both planes run
    // through it, a chroma pair's two codes each on their own. With
    // `weaves`, the rows between are the previous frame's own: a film frame
    // woven back from its two fields. Stored as the ten bit codes they are.
    struct Build {
        uint parity;
        uint second;
        uint weaves;
        uint tenBit;
    };

    static inline int2 codes_at(texture2d<float, access::read> plane, uint x, int row, float codes) {
        return int2(rint(plane.read(uint2(x, uint(row))).rg * codes));
    }

    // Row y, missing from the field, from `before` and `after`, the frames
    // holding the other field half a field either side; `previous` and
    // `next` are the frames either side of `current`.
    static inline int2 bwdif(texture2d<float, access::read> previous, texture2d<float, access::read> current,
                             texture2d<float, access::read> next, texture2d<float, access::read> before,
                             texture2d<float, access::read> after, uint x, int y, int height, float codes) {
        int up = y > 0 ? y - 1 : y + 1;
        int down = y + 1 < height ? y + 1 : y - 1;
        int2 c = codes_at(current, x, up, codes);
        int2 e = codes_at(current, x, down, codes);
        int2 early = codes_at(before, x, y, codes);
        int2 late = codes_at(after, x, y, codes);
        int2 d = (early + late) >> 1;
        int2 still = abs(early - late);
        int2 sincePrevious = (abs(codes_at(previous, x, up, codes) - c) + abs(codes_at(previous, x, down, codes) - e)) >> 1;
        int2 untilNext = (abs(codes_at(next, x, up, codes) - c) + abs(codes_at(next, x, down, codes) - e)) >> 1;
        int2 moved = max(still >> 1, max(sincePrevious, untilNext));
        int2 reach = moved;
        if (y >= 2 && y + 3 <= height) {
            int2 b = ((codes_at(before, x, y - 2, codes) + codes_at(after, x, y - 2, codes)) >> 1) - c;
            int2 f = ((codes_at(before, x, y + 2, codes) + codes_at(after, x, y + 2, codes)) >> 1) - e;
            int2 dc = d - c, de = d - e;
            int2 most = max(max(de, dc), min(b, f));
            int2 least = min(min(de, dc), max(b, f));
            reach = max(reach, max(least, -most));
        }
        int2 built;
        if (y >= 4 && y + 5 <= height) {
            int2 far = codes_at(current, x, y - 3, codes) + codes_at(current, x, y + 3, codes);
            int2 spatial = (5077 * (c + e) - 981 * far) >> 13;
            int2 twoAway = codes_at(before, x, y - 2, codes) + codes_at(after, x, y - 2, codes)
                + codes_at(before, x, y + 2, codes) + codes_at(after, x, y + 2, codes);
            int2 fourAway = codes_at(before, x, y - 4, codes) + codes_at(after, x, y - 4, codes)
                + codes_at(before, x, y + 4, codes) + codes_at(after, x, y + 4, codes);
            int2 high = (5570 * (early + late) - 3801 * twoAway + 1016 * fourAway) >> 2;
            int2 blended = (high + 4309 * (c + e) - 213 * far) >> 13;
            built = select(spatial, blended, abs(c - e) > still);
        } else {
            built = (c + e) >> 1;
        }
        built = clamp(min(max(built, d - reach), d + reach), int2(0), int2(int(codes)));
        // nothing moved in time: the other field's own rows, whatever the space says
        return select(built, d, moved == 0);
    }

    kernel void lexis_build_fields(texture2d<float, access::read> previous [[texture(0)]],
                                   texture2d<float, access::read> current [[texture(1)]],
                                   texture2d<float, access::read> next [[texture(2)]],
                                   texture2d<float, access::write> out [[texture(3)]],
                                   constant Build &p [[buffer(0)]],
                                   uint2 gid [[thread_position_in_grid]]) {
        int height = int(current.get_height());
        if (gid.x >= current.get_width() || int(gid.y) >= height) return;
        float codes = p.tenBit != 0u ? 65535.0f : 255.0f;
        int2 built;
        // a plane of one row has no row of the other field to read
        if ((gid.y & 1u) == p.parity || height < 2) {
            built = codes_at(current, gid.x, int(gid.y), codes);
        } else if (p.weaves != 0u) {
            built = codes_at(previous, gid.x, int(gid.y), codes);
        } else if (p.second != 0u) {
            built = bwdif(previous, current, next, current, next, gid.x, int(gid.y), height, codes);
        } else {
            built = bwdif(previous, current, next, previous, current, gid.x, int(gid.y), height, codes);
        }
        // a ten bit code sits in the top bits of the sixteen bit sample
        int2 stored = clamp(p.tenBit != 0u ? (built + 32) >> 6 : built << 2, int2(0), int2(1023));
        out.write(float4(float2(stored) * tenBitUnit, 0.0f, 1.0f), gid);
    }
    """
}
