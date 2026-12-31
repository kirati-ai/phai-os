//! `phai-dbus`: D-Bus as Phai speaks it, from the D-Bus Specification
//! (dbus.freedesktop.org/doc/dbus-specification.html), no libdbus: values and how they lie in
//! bytes ([`value`]), messages ([`message`]), and a client of a bus over its Unix socket
//! ([`Bus`]) that logs in by SASL EXTERNAL ("Authentication Protocol") and calls methods.
//! [`media`]: what plays, and the keyboard's keys for it (MPRIS).
//! Phai asks daemons through it that speak only D-Bus: iwd for Wi-Fi (phai-wifi, 2026-12-06).

pub mod media;
pub mod message;
pub mod value;

pub use message::Message;
pub use value::Value;

/// What went wrong: the bytes (not D-Bus as the specification says), the socket, or the other
/// side's error reply (its name, as `net.connman.iwd.Failed`, and its words).
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Wire(String),
    Io(String),
    Remote { name: String, message: String },
}

impl Error {
    pub fn wire(s: impl Into<String>) -> Error {
        Error::Wire(s.into())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Wire(s) => write!(f, "D-Bus: {s}"),
            Error::Io(s) => write!(f, "D-Bus: {s}"),
            Error::Remote { name, message } if message.is_empty() => write!(f, "{name}"),
            Error::Remote { name, message } => write!(f, "{name}: {message}"),
        }
    }
}

impl std::error::Error for Error {}

/// The system bus's socket when DBUS_SYSTEM_BUS_ADDRESS names none.
pub const SYSTEM_BUS: &str = "/run/dbus/system_bus_socket";

/// The socket's path in a bus address ("unix:path=/run/dbus/system_bus_socket,guid=..."); the
/// first `unix:path=` of its `;`-separated addresses.
pub fn address_path(a: &str) -> Option<String> {
    a.split(';').find_map(|one| {
        let rest = one.strip_prefix("unix:")?;
        rest.split(',').find_map(|kv| kv.strip_prefix("path=")).map(unescape)
    })
}

/// An address value's %XX escapes undone.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The first line a client sends after its NUL byte: EXTERNAL with its uid, as ASCII digits in hex.
pub fn auth_line(uid: u32) -> String {
    let hex: String = uid.to_string().bytes().map(|b| format!("{b:02x}")).collect();
    format!("AUTH EXTERNAL {hex}\r\n")
}

#[cfg(unix)]
mod bus;
#[cfg(unix)]
pub use bus::Bus;

#[cfg(test)]
mod tests;
