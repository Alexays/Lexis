fn main() {
    // The system refuses a library that misses a symbol: the link does first.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-z,defs");
    }
}
