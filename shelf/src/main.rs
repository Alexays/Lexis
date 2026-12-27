//! What tvOS shows above Lexis on its home screen: the files the app left (`core/src/api/shelf.rs`),
//! in a process of the system's that ends soon after. With none, tvOS shows the app's own image.

#[cfg(target_os = "tvos")]
mod provider;

#[cfg(target_os = "tvos")]
fn main() {
    provider::run();
}

#[cfg(not(target_os = "tvos"))]
fn main() {}
