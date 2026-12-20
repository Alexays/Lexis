// The engine comes by path from a checkout other work moves: the build stops
// when that checkout is not at the rev Cargo.toml records.
fn main() {
    let manifest = std::fs::read_to_string("Cargo.toml").expect("read Cargo.toml");
    let line = |prefix: &str| {
        manifest
            .lines()
            .find(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("no {prefix} line in app/Cargo.toml"))
    };
    let rev = line("rev = ")
        .trim_start_matches("rev = ")
        .trim_matches('"');
    let sdk = line("stitch-sdk = ");
    let checkout = sdk
        .split("path = \"")
        .nth(1)
        .and_then(|p| p.split("/crates/stitch-sdk\"").next())
        .expect("stitch-sdk is a path dependency on the engine checkout");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed={checkout}/.git/HEAD");
    let out = std::process::Command::new("git")
        .args(["-C", checkout, "rev-parse", "HEAD"])
        .output()
        .expect("run git");
    let head = String::from_utf8_lossy(&out.stdout);
    let head = head.trim();
    if !out.status.success() || head != rev {
        panic!(
            "the engine checkout {checkout} is at {head:?}, app/Cargo.toml records {rev}: \
             check out the recorded rev there, or record the new one"
        );
    }
}
