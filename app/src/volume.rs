//! The sound of the iPad, a level the system lets an application turn only by the slider it draws.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, class, msg_send};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSTimer};
use objc2_ui_kit::{UIApplication, UISlider, UIView};
use std::cell::RefCell;
use stitch_sdk::window::WindowApp;

#[link(name = "MediaPlayer", kind = "framework")]
unsafe extern "C" {}

/// The system's slider, in the window for as long as the level turns: it silences the system's own
/// sign of a level, which the volume buttons must keep.
struct Turning {
    view: Retained<UIView>,
    slider: Retained<UISlider>,
    /// The session tells the level it took later than the next step comes.
    level: f32,
    rest: Retained<NSTimer>,
}

impl Drop for Turning {
    fn drop(&mut self) {
        self.rest.invalidate();
        self.view.removeFromSuperview();
    }
}

thread_local! {
    static TURNING: RefCell<Option<Turning>> = const { RefCell::new(None) };
}

/// Turns the system's level by `by`, a part of its whole range; the level it has then, `None` with
/// no slider to turn it.
pub fn change(by: f64) -> Option<f64> {
    let (tell, told) = std::sync::mpsc::sync_channel(1);
    WindowApp::post(move || {
        let _ = tell.send(TURNING.with_borrow_mut(|turning| turn(turning, by as f32)));
    });
    told.recv().ok().flatten().map(f64::from)
}

fn turn(turning: &mut Option<Turning>, by: f32) -> Option<f32> {
    let held = match turning {
        Some(held) => {
            held.rest.invalidate();
            held.rest = rest();
            held
        }
        None => turning.insert(slider()?),
    };
    held.level = (held.level + by).clamp(0.0, 1.0);
    held.slider.setValue(held.level);
    Some(held.level)
}

fn slider() -> Option<Turning> {
    let mtm = MainThreadMarker::new()?;
    #[expect(deprecated, reason = "the one window of an iPad's application")]
    let window = UIApplication::sharedApplication(mtm).keyWindow()?;
    let out_of_sight = NSRect::new(NSPoint::new(-1000.0, -1000.0), NSSize::new(100.0, 40.0));
    // SAFETY: a view of the system's and its shared session, made and read on the main thread.
    let (view, level): (Retained<UIView>, f32) = unsafe {
        let view: objc2::rc::Allocated<UIView> = msg_send![class!(MPVolumeView), alloc];
        let session: Retained<AnyObject> = msg_send![class!(AVAudioSession), sharedInstance];
        (
            msg_send![view, initWithFrame: out_of_sight],
            msg_send![&*session, outputVolume],
        )
    };
    let slider = view
        .subviews()
        .iter()
        .find_map(|view| view.downcast::<UISlider>().ok())?;
    window.insertSubview_atIndex(&view, 0);
    // The slider reads the system's level once it is in the window, over the one it was given.
    after(0.05, || {
        TURNING.with_borrow(|turning| {
            if let Some(held) = turning {
                held.slider.setValue(held.level);
            }
        });
    });
    Some(Turning {
        view,
        slider,
        level,
        rest: rest(),
    })
}

/// The slider leaves the window once the level has not turned for a while.
fn rest() -> Retained<NSTimer> {
    after(1.5, || TURNING.set(None))
}

fn after(secs: f64, work: impl Fn() + 'static) -> Retained<NSTimer> {
    let work = RcBlock::new(move |_| work());
    // SAFETY: the main thread's run loop fires it there, where all of this lives.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(secs, false, &work) }
}
