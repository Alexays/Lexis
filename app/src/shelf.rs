//! The Top Shelf, which tvOS shows above the app: its extension (`shelf/`) reads what is left here.

use crate::api::{AppContext, Asked};
use lexis_core::api::shelf::ShelfTitles;
use objc2_foundation::{NSFileManager, NSTimeZone, ns_string};
use std::sync::Arc;
use stitch_sdk::app::UiPageHandle;
use stitch_sdk::window::{Window, WindowApp, WindowEvent};

/// Writes the shelf each time the user leaves the app, and opens the titles pressed on it.
pub fn attach(app: &WindowApp, window: &Window, page: UiPageHandle, ctx: Arc<AppContext>) {
    let left = ctx.clone();
    window.on_event(move |event| {
        if matches!(event, WindowEvent::Focus(false)) {
            let ctx = left.clone();
            std::thread::spawn(move || write(&ctx));
        }
    });
    app.on_open_urls(move |urls| {
        *ctx.asked.lock() = urls.iter().find_map(|url| Asked::of(&ctx.core, url));
        // a page still loading has no such function yet, and takes the title as it starts
        let _ = page.call_global(0, "lexisAsked", "null");
    });
}

fn write(ctx: &AppContext) {
    let group = NSFileManager::defaultManager().containerURLForSecurityApplicationGroupIdentifier(
        ns_string!("group.io.github.alexays.lexis"),
    );
    // tvOS lets an app write nowhere else in a group's container
    let Some(dir) = group
        .and_then(|url| url.path())
        .map(|dir| format!("{dir}/Library/Caches"))
    else {
        return;
    };
    let french = match ctx.store.load_prefs().language.as_str() {
        "system" => WindowApp::languages()
            .first()
            .is_some_and(|tag| tag.starts_with("fr")),
        language => language == "fr",
    };
    let (tonight, up_next) = if french {
        ("Idées pour ce soir", "À suivre")
    } else {
        ("Ideas for Tonight", "Up Next")
    };
    let titles = ShelfTitles {
        tonight: tonight.into(),
        up_next: up_next.into(),
    };
    let offset = NSTimeZone::localTimeZone().secondsFromGMT() as i32;
    match ctx.core.write_shelf_snapshot(dir, titles, offset) {
        // SAFETY: a notice to the system, which any thread may give.
        Ok(_) => unsafe {
            objc2_tv_services::TVTopShelfContentProvider::topShelfContentDidChange()
        },
        Err(e) => eprintln!("lexis: no Top Shelf: {e:?}"),
    }
}
