#[cfg(feature = "stitch")]
#[global_allocator]
static ALLOCATOR: stitch_sys::allocator::Allocator = stitch_sys::allocator::Allocator;

fn main() -> std::process::ExitCode {
    // This executable is also its engine's page helper, started under that name.
    #[cfg(all(feature = "stitch", not(one_process)))]
    if let Some(code) = stitch_helper::main() {
        return code;
    }
    if let Err(err) = lexis_app::start::run() {
        eprintln!("lexis: {err}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
