//! `phai-x11`: the X11 side of Phai's XWayland. phai-display starts Alpine's
//! `Xwayland :0 -rootless -wm FD` as one Wayland client, and on the `-wm` socket's other end is
//! this crate: an X11 client connection and the window manager (XWM) that tells the compositor
//! which X windows exist, which wl_surface shows each, and what they are.
//!
//! Written from the specifications: the X Window System Protocol (X11R7, with its Appendix B
//! "Protocol Encoding"), the ICCCM, the EWMH, and Xwayland's WL_SURFACE_ID ClientMessage. No
//! other window manager's or library's code.
//!
//! - [`proto`]: the encoding, with no I/O: requests to bytes, the setup reply and the server's
//!   messages from bytes.
//! - [`conn`]: [`Conn`], the connection: setup, requests buffered, the server's messages read
//!   without blocking, replies matched to their requests by sequence number.
//! - [`wm`]: [`Wm`], the window manager, and the [`WmEvent`]s it gives the compositor.
//! - [`clip`]: [`Clip`], copy and paste between X clients and the Wayland side (ICCCM
//!   selections, INCR, XFIXES), and the [`ClipEvent`]s it gives the compositor.
//!
//! The loop phai-display runs (the socket is non-blocking after [`Conn::setup`]):
//!
//! ```no_run
//! # fn run<S: std::io::Read + std::io::Write + Send + 'static>(stream: S) -> Result<(), phai_x11::Error> {
//! let mut conn = phai_x11::Conn::setup(stream)?;
//! let mut wm = phai_x11::Wm::new(&mut conn)?;
//! conn.flush()?;
//! loop {
//!     // ... poll conn.fd() for readable (and writable when conn.wants_write()) ...
//!     for ev in conn.read_events()? {
//!         for what in wm.handle(&mut conn, &ev) {
//!             // phai-display acts on `what`, and may call wm.configure / focus / raise ...
//!             let _ = what;
//!         }
//!     }
//!     wm.client_list(&mut conn);
//!     conn.flush()?;
//! }
//! # }
//! ```

pub mod clip;
pub mod conn;
pub mod proto;
pub mod wm;

pub use clip::{Clip, ClipEvent, Selection};
pub use conn::{Conn, Error, Event};
pub use proto::{Reply, XError, XEvent};
pub use wm::{WindowKind, Wm, WmEvent};

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod clip_tests;
