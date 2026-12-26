//! The library of the Android application.
#![cfg(target_os = "android")]

#[global_allocator]
static ALLOCATOR: stitch_sys::allocator::Allocator = stitch_sys::allocator::Allocator;

fn main() {
    if let Err(err) = lexis_app::start::run() {
        eprintln!("lexis: {err}");
    }
}

stitch_sdk::android_main!(main);
