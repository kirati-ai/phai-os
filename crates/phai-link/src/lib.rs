//! `phai-link`: how Phai's machines talk to each other (blueprint: ด-ออฟฟิศ; docs/link.md).
//!
//! - [`noise`]: the Noise Protocol Framework (revision 34), Noise_XX and Noise_XXpsk3 with
//!   25519, ChaChaPoly and SHA256, from its specification, on phai-crypto.
//!
//! - [`pake`]: CPace, which turns the Server's 6-digit PIN into XXpsk3's key.
//! - [`office`]: joining an office with the PIN and meeting it again: the frames on TCP, the
//!   PIN's 10 minutes and 3 tries, tries per address, the machines the Server keeps.

pub mod files;
pub mod noise;
pub mod office;
pub mod pake;
