//! PNG is written by phai-image now (`phai_image::png::encode`, `encode_with`; lifted from here on
//! 2026-12-16, beside its reader). These names stay only for the programs not yet moved
//! (phai-browser, phai-office): they are the same functions, not a second writer, and go once those
//! read phai-image themselves.

pub use phai_image::png::{encode, encode_with};
