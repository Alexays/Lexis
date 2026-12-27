use std::ffi::{c_char, c_int};
use std::path::Path;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, ClassType, define_class};
use objc2_foundation::{NSArray, NSFileManager, NSString, NSURL, ns_string};
use objc2_tv_services::{
    TVTopShelfAction, TVTopShelfContent, TVTopShelfContentProvider, TVTopShelfItemCollection,
    TVTopShelfItemImageTraits, TVTopShelfSectionedContent, TVTopShelfSectionedItem,
    TVTopShelfSectionedItemImageShape,
};
use serde::Deserialize;

/// The `SNAPSHOT_VERSION` the app writes.
const VERSION: u32 = 4;

#[derive(Deserialize)]
struct Snapshot {
    version: u32,
    sections: Vec<Section>,
}

#[derive(Deserialize)]
struct Section {
    title: String,
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    url: String,
    name: String,
    image: String,
    progress: f64,
}

define_class!(
    // SAFETY: the provider asks nothing of a subclass, which has no Drop.
    #[unsafe(super(TVTopShelfContentProvider))]
    #[name = "LexisShelf"]
    struct Provider;

    unsafe impl NSObjectProtocol for Provider {}

    impl Provider {
        #[unsafe(method(loadTopShelfContentWithCompletionHandler:))]
        fn load(&self, done: &DynBlock<dyn Fn(*mut ProtocolObject<dyn TVTopShelfContent>)>) {
            let content = content().map(ProtocolObject::from_retained);
            let shown = content.as_ref().map_or(std::ptr::null(), Retained::as_ptr);
            done.call((shown.cast_mut(),));
        }
    }
);

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    fn NSExtensionMain(argc: c_int, argv: *const *const c_char) -> c_int;
}

/// Serves the system, which finds the class by the name Info.plist gives.
pub fn run() {
    Provider::class();
    // SAFETY: the entry of an extension, which reads its bundle and needs no arguments.
    unsafe { NSExtensionMain(0, std::ptr::null()) };
}

fn content() -> Option<Retained<TVTopShelfSectionedContent>> {
    let group = NSFileManager::defaultManager().containerURLForSecurityApplicationGroupIdentifier(
        ns_string!("group.io.github.alexays.lexis"),
    )?;
    let root = Path::new(&group.path()?.to_string()).join("Library/Caches");
    let shelf: Snapshot =
        serde_json::from_slice(&std::fs::read(root.join("shelf.json")).ok()?).ok()?;
    if shelf.version != VERSION || shelf.sections.is_empty() {
        return None;
    }
    let sections: Vec<_> = shelf
        .sections
        .iter()
        .map(|section| {
            let items: Vec<_> = section
                .items
                .iter()
                .map(|item| tile(item, &section.title, &root))
                .collect();
            // SAFETY: tiles, as the content takes.
            unsafe {
                let all = TVTopShelfItemCollection::initWithItems(
                    TVTopShelfItemCollection::alloc(),
                    &NSArray::from_retained_slice(&items),
                );
                all.setTitle(Some(&NSString::from_str(&section.title)));
                all
            }
        })
        .collect();
    let sections = NSArray::from_retained_slice(&sections);
    // SAFETY: sections of tiles, as it takes.
    Some(unsafe {
        TVTopShelfSectionedContent::initWithSections(TVTopShelfSectionedContent::alloc(), &sections)
    })
}

fn tile(item: &Item, section: &str, root: &Path) -> Retained<TVTopShelfSectionedItem> {
    let action = |url: &str| {
        let url = NSURL::URLWithString(&NSString::from_str(url))?;
        // SAFETY: a URL the system gives back to the app.
        Some(unsafe { TVTopShelfAction::initWithURL(TVTopShelfAction::alloc(), &url) })
    };
    let image = NSURL::fileURLWithPath(&NSString::from_str(
        &root.join(&item.image).to_string_lossy(),
    ));
    // SAFETY: setters of a tile of this thread's own.
    unsafe {
        let tile = TVTopShelfSectionedItem::initWithIdentifier(
            TVTopShelfSectionedItem::alloc(),
            // one title may stand in two sections, and no two tiles share a name
            &NSString::from_str(&format!("{section}/{}", item.url)),
        );
        tile.setTitle(Some(&NSString::from_str(&item.name)));
        tile.setImageShape(TVTopShelfSectionedItemImageShape::Poster);
        tile.setPlaybackProgress(item.progress);
        tile.setImageURL_forTraits(
            Some(&image),
            TVTopShelfItemImageTraits::ScreenScale1x | TVTopShelfItemImageTraits::ScreenScale2x,
        );
        tile.setDisplayAction(action(&item.url).as_deref());
        tile.setPlayAction(action(&format!("{}&play", item.url)).as_deref());
        tile
    }
}
