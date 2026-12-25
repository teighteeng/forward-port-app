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

/// The command name, from Cargo.toml.
pub const NAME: &str = env!("CARGO_PKG_NAME");

/// Seconds since 1970 when `cli/fwd` built this binary; 0 for a plain `cargo build`.
/// It is read here, in the library, so that a new number recompiles the library.
pub fn build_number() -> u64 {
    option_env!("APP_BUILD")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}
