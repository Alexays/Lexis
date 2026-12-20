// Draws the macOS app icon from the tvOS App Store icon's layers into an .iconset directory:
// the layers' centre square, in the macOS icon grid's rounded square with its shadow.
// Usage: swift scripts/app-icon.swift <App Icon - App Store.imagestack> <out .iconset>
import AppKit

let args = CommandLine.arguments
let stack = URL(fileURLWithPath: args[1])
let out = URL(fileURLWithPath: args[2])
try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)

func layer(_ name: String) -> CGImage {
  let url = stack.appendingPathComponent("\(name).imagestacklayer/Content.imageset/content.png")
  let source = CGImageSourceCreateWithURL(url as CFURL, nil)!
  return CGImageSourceCreateImageAtIndex(source, 0, nil)!
}

func context(_ side: Int) -> CGContext {
  let context = CGContext(
    data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
    space: CGColorSpace(name: CGColorSpace.sRGB)!,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
  context.interpolationQuality = .high
  return context
}

// Apple's grid: a 1024 canvas, an 824 square at 100 with a 185 radius, a shadow below it.
let canvas = context(1024)
let body = CGRect(x: 100, y: 100, width: 824, height: 824)
let shape = CGPath(roundedRect: body, cornerWidth: 185, cornerHeight: 185, transform: nil)
canvas.saveGState()
canvas.setShadow(offset: CGSize(width: 0, height: -10), blur: 20, color: CGColor(gray: 0, alpha: 0.3))
canvas.addPath(shape)
canvas.setFillColor(gray: 0, alpha: 1)
canvas.fillPath()
canvas.restoreGState()
canvas.addPath(shape)
canvas.clip()
for name in ["Back", "Middle", "Front"] {
  let image = layer(name)
  let side = min(image.width, image.height)
  let square = image.cropping(
    to: CGRect(x: (image.width - side) / 2, y: (image.height - side) / 2, width: side, height: side))!
  canvas.draw(square, in: body)
}
let master = canvas.makeImage()!

for (points, scale) in [(16, 1), (16, 2), (32, 1), (32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)] {
  let side = points * scale
  let small = context(side)
  small.draw(master, in: CGRect(x: 0, y: 0, width: side, height: side))
  let name = scale == 1 ? "icon_\(points)x\(points).png" : "icon_\(points)x\(points)@2x.png"
  let rep = NSBitmapImageRep(cgImage: small.makeImage()!)
  try rep.representation(using: .png, properties: [:])!.write(to: out.appendingPathComponent(name))
}
