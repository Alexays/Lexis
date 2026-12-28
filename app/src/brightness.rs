//! The light of the iPad's screen, which a finger on a film changes until the film is left.

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};
use objc2_ui_kit::{
    UIApplicationDidBecomeActiveNotification, UIApplicationWillResignActiveNotification, UIScreen,
};
use parking_lot::Mutex;
use std::ptr::NonNull;
use stitch_sdk::window::WindowApp;

struct Light {
    /// The user's own level.
    own: f64,
    film: f64,
}

static LIGHT: Mutex<Option<Light>> = Mutex::new(None);

/// Changes the film's level by `by`, a part of its whole range; the level it has then.
pub fn change(by: f64) -> f64 {
    static OBSERVED: std::sync::Once = std::sync::Once::new();
    OBSERVED.call_once(|| WindowApp::post(observe));
    let (tell, told) = std::sync::mpsc::sync_channel(1);
    on_screen(move |screen| {
        let own = screen.brightness();
        let mut light = LIGHT.lock();
        let light = light.get_or_insert(Light { own, film: own });
        light.film = (light.film + by).clamp(0.0, 1.0);
        screen.setBrightness(light.film);
        let _ = tell.send(light.film);
    });
    told.recv().unwrap_or_default()
}

/// The film is left: the user's own level comes back.
pub fn restore() {
    on_screen(|screen| {
        if let Some(light) = LIGHT.lock().take() {
            screen.setBrightness(light.own);
        }
    });
}

/// Gives the user's own level back while the app is not in front, as the system no longer listens
/// to it once it has left.
fn observe() {
    let observe = |name: &NSNotificationName, told: fn(&UIScreen, &mut Light)| {
        let told = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let (Some(screen), Some(light)) = (screen(), &mut *LIGHT.lock()) {
                told(&screen, light);
            }
        });
        // SAFETY: the system posts these on the main thread; the block lives as long as the app.
        unsafe {
            NSNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(Some(name), None, None, &told);
        }
    };
    // SAFETY: the system's own constants.
    let (leaves, comes) = unsafe {
        (
            UIApplicationWillResignActiveNotification,
            UIApplicationDidBecomeActiveNotification,
        )
    };
    observe(leaves, |screen, light| screen.setBrightness(light.own));
    observe(comes, |screen, light| {
        light.own = screen.brightness();
        screen.setBrightness(light.film);
    });
}

#[expect(deprecated, reason = "the one screen of an iPad's application")]
fn screen() -> Option<objc2::rc::Retained<UIScreen>> {
    MainThreadMarker::new().map(UIScreen::mainScreen)
}

fn on_screen(work: impl FnOnce(&UIScreen) + Send + 'static) {
    WindowApp::post(move || {
        if let Some(screen) = screen() {
            work(&screen);
        }
    });
}
