//! `phai-bt-sim`: a Bluetooth controller in a program, behind Linux's /dev/vhci (hci_vhci), so
//! Phai's Bluetooth (phai-bluetooth) is tested on a machine with no radio. A development tool, on
//! no CD, as phai-fuzz is. Written from the Bluetooth Core Specification (HCI, L2CAP, SDP, ATT,
//! SMP), the HID Profile and HID over GATT, and the kernel's documented interfaces; no BlueZ
//! (neither its emulator nor anything else of it).
//!
//! - [`hci`]: packets as they cross /dev/vhci.
//! - [`controller`]: what a controller answers, and the remote devices behind it, with no I/O.
//! - [`l2cap`], [`sdp`], [`att`], [`smp`], [`hid`]: the remote devices' protocols.
//! - [`script`]: scenarios; [`evdev`]: the kernel's input devices read back.
//! - `run` (Linux): /dev/vhci, the control socket and the input devices.

pub mod att;
pub mod controller;
pub mod evdev;
pub mod hci;
pub mod hid;
pub mod l2cap;
#[cfg(unix)]
pub mod run;
pub mod script;
pub mod sdp;
pub mod smp;
pub mod speaker;

#[cfg(test)]
mod tests;
