//! Phai's writer of films (บันทึกจอไผ่ · Phai Capture): VP9 written from the bitstream specification (v0.7)
//! and WebM (RFC 8794, RFC 9559), nobody else's encoder read or used.
//!
//! - [`vp9::Encoder`]: profile 0, made for what a screen shows: what did not change costs next to nothing, what
//!   did is coded on as many threads as the frame has tile columns. Its own picture of each frame is, sample for
//!   sample, what `phai_video::vp9` decodes (the tests hold it to that).
//! - [`webm::WebmWriter`]: clusters go out as they come, so a film cut short by a power cut still plays.
//!
//! The screen's rows come in as the screen has them (B, G, R, X) and only where they changed: [`vp9::Encoder::put`].
#![forbid(unsafe_code)]

pub mod bits;
pub mod feed;
pub mod vp9;
pub mod webm;
