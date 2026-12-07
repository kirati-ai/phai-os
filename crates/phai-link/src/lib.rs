//! `phai-link`: how Phai's machines talk to each other (blueprint: ด-ออฟฟิศ; docs/link.md).
//!
//! - [`noise`]: the Noise Protocol Framework (revision 34), Noise_XX and Noise_XXpsk3 with
//!   25519, ChaChaPoly and SHA256, from its specification, on phai-crypto.
//!
//! Next: the PIN's PAKE (CPace) whose key becomes XXpsk3's, the kept keys of joined machines,
//! and the framing on TCP.

pub mod noise;
pub mod pake;
