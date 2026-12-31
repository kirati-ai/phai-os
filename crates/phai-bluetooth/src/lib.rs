//! `phai-bluetooth`: Bluetooth for Phai OS (milestone ด5), through the kernel's own Bluetooth
//! Management interface (mgmt): a raw HCI socket on the control channel, whose commands and events
//! are laid out in the kernel's doc/mgmt-api.txt, and the data devices send (EIR and LE
//! advertising, class of device, appearance) as the Bluetooth Core Specification and Assigned
//! Numbers define them. Written from those documents; no BlueZ (neither its daemon nor its code).
//!
//! - [`mgmt`]: the packets, both ways ([`mgmt::Command`], [`mgmt::decode`]), status codes in
//!   English and Thai.
//! - [`eir`], [`kind`]: what a device says of itself, and what it is in a person's words.
//! - [`keys`]: link keys, long term keys and IRKs, kept in /var/lib/phai/bluetooth/<adapter>/
//!   (one file per device, root only) and loaded again at start.
//! - [`rfkill`]: blocked by software or by a switch, said plainly; unblocked to power on.
//! - [`core::Core`]: the state (adapters, a bounded table of devices, pairings and their
//!   questions, timeouts) with no socket, so every path is tested with bytes.
//! - [`hid::Hid`], [`audio::Audio`]: what paired devices are for: keyboards and mice, and speakers (A2DP), kept
//!   connected, without their sockets; `serve` has those.
//! - `Bluetooth` (Linux): the core on the socket, for a settings page's main loop or the
//!   `phai-bluetooth` command.

pub mod addr;
pub mod att;
pub mod audio;
pub mod client;
#[cfg(unix)]
mod bluetooth;
pub mod control;
pub mod core;
pub mod daemon;
pub mod eir;
pub mod hid;
pub mod hidp;
pub mod hogp;
pub mod keys;
pub mod kind;
#[cfg(unix)]
pub mod link;
pub mod mgmt;
pub mod rfkill;
pub mod sdp;
#[cfg(unix)]
pub mod serve;
#[cfg(unix)]
pub mod socket;
pub mod uhid;

pub use addr::{Address, AddressType};
#[cfg(unix)]
pub use bluetooth::Bluetooth;
pub use core::{Action, Adapter, Core, Device, Error, Event, Options, Request};
pub use kind::{Group, Kind};
pub use mgmt::{Discoverable, IoCapability, Status};
pub use rfkill::Blocked;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_hid;
