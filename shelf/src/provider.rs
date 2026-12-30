use std::ffi::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, ClassType, define_class};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColorSpace, CGContext, CGGradient, CGGradientDrawingOptions};
use objc2_foundation::{NSArray, NSFileManager, NSString, NSURL, ns_string};
use objc2_tv_services::{
    TVTopShelfAction, TVTopShelfContent, TVTopShelfContentProvider, TVTopShelfItemCollection,
    TVTopShelfItemImageTraits, TVTopShelfSectionedContent, TVTopShelfSectionedItem,
    TVTopShelfSectionedItemImageShape,
};
use objc2_ui_kit::{
    UIBezierPath, UIColor, UIGraphicsImageRenderer, UIGraphicsImageRendererContext,
    UIGraphicsImageRendererFormat, UIImage,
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
    let poster = root.join(&item.image);
    let image = (item.progress > 0.0)
        .then(|| watched(&poster, item.progress))
        .flatten()
        .unwrap_or(poster);
    let image = NSURL::fileURLWithPath(&NSString::from_str(&image.to_string_lossy()));
    // SAFETY: setters of a tile of this thread's own.
    unsafe {
        let tile = TVTopShelfSectionedItem::initWithIdentifier(
            TVTopShelfSectionedItem::alloc(),
            // one title may stand in two sections, and no two tiles share a name
            &NSString::from_str(&format!("{section}/{}", item.url)),
        );
        tile.setTitle(Some(&NSString::from_str(&item.name)));
        tile.setImageShape(TVTopShelfSectionedItemImageShape::Poster);
        tile.setImageURL_forTraits(
            Some(&image),
            TVTopShelfItemImageTraits::ScreenScale1x | TVTopShelfItemImageTraits::ScreenScale2x,
        );
        tile.setDisplayAction(action(&item.url).as_deref());
        tile.setPlayAction(action(&format!("{}&play", item.url)).as_deref());
        tile
    }
}

/// The poster with the bar of the app's own cards (`PosterCard.svelte`): the one tvOS draws for
/// `playbackProgress` lies across the poster's edge. It stands beside the poster until the app writes its next shelf,
/// which deletes every file it does not name.
fn watched(poster: &Path, progress: f64) -> Option<PathBuf> {
    let name = poster.file_stem()?.to_str()?;
    let drawn = poster.with_file_name(format!("{name}-{:.0}.jpg", progress * 100.0));
    if drawn.exists() {
        return Some(drawn);
    }
    let image = UIImage::imageWithContentsOfFile(&NSString::from_str(poster.to_str()?))?;
    // SAFETY: a plain read of the picture just opened.
    let from = unsafe { image.size() };
    let wide = from.width;
    // the shape of the tile, which the picture fills: tvOS then cuts nothing off the bar
    let tall = wide * 1.5;
    let fill = (tall / from.height).max(1.0);
    let rect = |x, y, width, height| CGRect::new(CGPoint::new(x, y), CGSize::new(width, height));
    let picture = rect(
        (wide - from.width * fill) / 2.0,
        (tall - from.height * fill) / 2.0,
        from.width * fill,
        from.height * fill,
    );
    // the card's measures, a card being 12.25rem wide
    let rem = wide / 12.25;
    let (track, thick) = (wide - 2.0 * rem, 0.375 * rem);
    let bar = move |width| {
        UIBezierPath::bezierPathWithRoundedRect_cornerRadius(
            rect(rem, tall - rem - thick, width, thick),
            thick / 2.0,
        )
    };
    let draw = RcBlock::new(move |context: NonNull<UIGraphicsImageRendererContext>| {
        image.drawInRect(picture);
        // SAFETY: the renderer's own context, alive for the call, and two colours of four parts.
        unsafe {
            let shade = CGGradient::with_color_components(
                CGColorSpace::new_device_rgb().as_deref(),
                [0.0, 0.0, 0.0, 0.6, 0.0, 0.0, 0.0, 0.0].as_ptr(),
                std::ptr::null(),
                2,
            );
            CGContext::draw_linear_gradient(
                Some(&context.as_ref().CGContext()),
                shade.as_deref(),
                CGPoint::new(0.0, tall),
                CGPoint::new(0.0, tall - 5.375 * rem),
                CGGradientDrawingOptions::empty(),
            );
        }
        UIColor::colorWithWhite_alpha(1.0, 0.26).setFill();
        bar(track).fill();
        UIColor::whiteColor().setFill();
        bar(track * progress.clamp(0.04, 1.0)).fill();
    });
    let format = UIGraphicsImageRendererFormat::new();
    format.setScale(1.0);
    format.setOpaque(true);
    let renderer = UIGraphicsImageRenderer::initWithSize_format(
        UIGraphicsImageRenderer::alloc(),
        CGSize::new(wide, tall),
        &format,
    );
    // SAFETY: the block draws on this thread, before the call returns.
    let jpeg =
        unsafe { renderer.JPEGDataWithCompressionQuality_actions(0.9, RcBlock::as_ptr(&draw)) };
    jpeg.writeToFile_atomically(&NSString::from_str(drawn.to_str()?), true)
        .then_some(drawn)
}
