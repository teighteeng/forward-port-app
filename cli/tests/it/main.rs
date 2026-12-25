//! One test program for all integration tests, so a module that uses only part of the rig
//! does not leave the rest of it as dead code.

mod cli;
mod client;
#[cfg(target_os = "linux")]
mod crash;
mod daemon;
#[cfg(target_os = "linux")]
mod exposes;
mod fixtures;
mod hosts;
mod logins;
mod proto;
#[cfg(target_os = "linux")]
mod reconnect;
#[path = "../rig/mod.rs"]
mod rig;
mod rig_login;
#[cfg(target_os = "linux")]
mod scan_tools;
mod tui;
mod tunnels;
