//! ตัวผสมเสียงไผ่ · Phai Mixer: Phai's own sound server (docs/sound-server.md). Every program's sound comes in by the
//! PulseAudio protocol ([`server`]), is made stereo at the card's rate ([`sample`], [`resample`], [`play`]), added up and
//! written to the card, a Bluetooth speaker's pipe, or nowhere ([`run`]). The desktop and people steer it by [`control`]; what
//! they chose is kept by [`kept`].

#![deny(unsafe_op_in_unsafe_fn)]

pub mod control;
pub mod kept;
pub mod play;
pub mod resample;
#[cfg(target_os = "linux")]
pub mod run;
pub mod sample;
pub mod server;
