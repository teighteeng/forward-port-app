//! Everything the program does; `main.rs` only picks the role.

pub mod askpass;
pub mod cli;
pub mod client;
pub mod daemon;
pub mod paths;
pub mod proto;
pub mod scan;
pub mod ssh;
pub mod tui;
pub mod wipe;

#[global_allocator]
static ALLOCATOR: wipe::WipingAllocator = wipe::WipingAllocator;

/// The command name, from Cargo.toml.
pub const NAME: &str = env!("CARGO_PKG_NAME");

/// The path of this program, as it was at the first call. Later the file can be another build, or
/// deleted, and Linux then gives another path.
pub fn program() -> std::io::Result<std::path::PathBuf> {
    static PROGRAM: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    if let Some(program) = PROGRAM.get() {
        return Ok(program.clone());
    }
    let program = std::env::current_exe()?;
    Ok(PROGRAM.get_or_init(|| program).clone())
}

/// Seconds since 1970 when `cli/fwd` built this binary; 0 for a plain `cargo build`.
/// It is read here, in the library, so that a new number recompiles the library.
pub fn build_number() -> u64 {
    option_env!("APP_BUILD")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}
