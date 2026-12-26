//! One test program for all integration tests, so a module that uses only part of the rig
//! does not leave the rest of it as dead code.

#[cfg(target_os = "linux")]
mod agreement;
#[cfg(target_os = "linux")]
mod check;
mod cli;
mod client;
#[cfg(target_os = "linux")]
mod crash;
mod daemon;
#[cfg(target_os = "linux")]
mod exposes;
mod fixtures;
#[cfg(target_os = "linux")]
mod handover;
mod hosts;
#[cfg(target_os = "linux")]
mod idle;
mod logins;
mod proto;
#[cfg(target_os = "linux")]
mod reconnect;
#[path = "../rig/mod.rs"]
mod rig;
mod rig_login;
#[cfg(target_os = "linux")]
mod saved;
#[cfg(target_os = "linux")]
mod scan_tools;
mod script;
mod tui;
mod tunnels;
