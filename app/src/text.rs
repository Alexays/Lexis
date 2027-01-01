//! The text in a picture of a film, read by the system's recognizer.

use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSRect};

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

/// `VNRequestTextRecognitionLevelFast`.
const FAST: isize = 1;

/// How many lines of text a JPEG shows above its bottom quarter, where burnt-in subtitles are.
pub fn raised_lines(jpeg: &[u8]) -> usize {
    autoreleasepool(|_| {
        let data = NSData::with_bytes(jpeg);
        let options = NSDictionary::<AnyObject, AnyObject>::new();
        // SAFETY: each message is sent as Vision's headers declare it, to an object of its class.
        unsafe {
            let handler: Allocated<AnyObject> = msg_send![class!(VNImageRequestHandler), alloc];
            let handler: Retained<AnyObject> =
                msg_send![handler, initWithData: &*data, options: &*options];
            let request: Retained<AnyObject> = msg_send![class!(VNRecognizeTextRequest), new];
            let _: () = msg_send![&request, setRecognitionLevel: FAST];
            let _: () = msg_send![&request, setUsesLanguageCorrection: false];
            let requests = NSArray::from_retained_slice(std::slice::from_ref(&request));
            let none = std::ptr::null_mut::<*mut NSError>();
            let _: bool = msg_send![&handler, performRequests: &*requests, error: none];
            let lines: Option<Retained<NSArray<AnyObject>>> = msg_send![&request, results];
            let raised = |line: Retained<AnyObject>| {
                let at: NSRect = msg_send![&line, boundingBox];
                at.origin.y + at.size.height / 2.0 > 0.25
            };
            lines.map_or(0, |lines| {
                lines.iter().filter(|l| raised(l.clone())).count()
            })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::raised_lines;

    #[test]
    fn a_roll_has_its_lines_and_a_subtitled_scene_none() {
        assert_eq!(
            raised_lines(include_bytes!("../tests/pictures/roll.jpg")),
            5
        );
        assert_eq!(
            raised_lines(include_bytes!("../tests/pictures/scene.jpg")),
            0
        );
        assert_eq!(raised_lines(b"no picture"), 0);
    }
}
