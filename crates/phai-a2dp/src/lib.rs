//! Sound over Bluetooth (A2DP): the SBC coder, the media packets, AVDTP's signalling, and the words the
//! Bluetooth service and a person's sound program say to each other ([`wire`]). Pure bytes and time, no
//! `unsafe`, no sockets: phai-bluetooth has the links, `phai-sound bluetooth` the sound.
//!
//! Written from the Bluetooth SIG's A2DP 1.3.2 (SBC is its chapter 12) and AVDTP 1.3.

#![forbid(unsafe_code)]

pub mod a2dp;
pub mod avdtp;
pub mod sbc;
pub mod sbc_tables;
pub mod wire;
