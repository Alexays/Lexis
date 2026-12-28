fn main() {
    let manifest = std::fs::read_to_string("Cargo.toml").expect("read Cargo.toml");
    let rev = manifest
        .lines()
        .find_map(|line| line.strip_prefix("rev = "))
        .expect("engine rev in app/Cargo.toml")
        .trim_matches('"');
    let checkout = manifest
        .lines()
        .find_map(|line| line.strip_prefix("stitch-sdk = { path = \""))
        .and_then(|path| path.split_once("/crates/stitch-sdk\""))
        .expect("Stitch SDK path in app/Cargo.toml")
        .0;
    // A linked worktree's .git is a file. Ask Git where its HEAD lives.
    let out = std::process::Command::new("git")
        .current_dir(checkout)
        .args(["rev-parse", "HEAD", "--absolute-git-dir"])
        .output()
        .expect("run git in ../stitch-engine-ref");
    let output = String::from_utf8_lossy(&out.stdout);
    let mut lines = output.lines();
    let head = lines.next().unwrap_or_default();
    if !out.status.success() || head != rev {
        panic!("expected Stitch {rev} at {checkout}, found {head:?}");
    }
    let git_dir = lines.next().expect("Git directory");
    // These start no other process: the page runs in the app's.
    println!("cargo:rustc-check-cfg=cfg(one_process)");
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("ios" | "tvos" | "android")
    ) {
        println!("cargo:rustc-cfg=one_process");
    }
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed={git_dir}/HEAD");
}
