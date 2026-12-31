//! Phai's basic commands in one program: called by a command's name (a link to it) or as `phai-tools COMMAND ...`.
//! Written from POSIX.1-2024 and from what Linux's own do, never from their source.
#![forbid(unsafe_code)]
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::*;

mod glob;
mod help;
mod modes;
mod names;
mod regex;
mod time;
mod util;
mod volume;

#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(linux::start());
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("phai-tools: for Linux and Phai Kernel");
    std::process::exit(2);
}
