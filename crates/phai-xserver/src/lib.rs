//! Phai's own X server: X11 programs on Phai's Wayland desktop, in Xwayland's place (docs/x-server.md).
//!
//! Written from the protocol's documents (X Window System Protocol X11R7 with its encoding, the
//! extensions' own). The encodings were checked against xcb-proto's descriptions, and the names of
//! colours are X.Org's list (NOTICE). No server's code was read.
//!
//! This library is the server without a system under it: bytes in, bytes out, pictures of the top
//! windows; so its tests run anywhere. `main.rs`, `sys.rs` and `wl.rs` are Linux's sockets, shared
//! memory and the Wayland side.
#![forbid(unsafe_code)]

pub mod colors;
pub mod core;
pub mod cursor;
pub mod damage;
pub mod draw;
pub mod ext;
pub mod font;
pub mod gc;
pub mod input;
pub mod keymap;
pub mod randr;
pub mod region;
pub mod render;
pub mod server;
pub mod shm;
pub mod sync;
pub mod window;
pub mod wire;
pub mod xi2;
pub mod xkb;

pub use server::Server;

#[cfg(test)]
mod tests;
