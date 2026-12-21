//! Themes written as CSS, as `crate::theme` on Windows: phai-theme's sheet reader, the same on every system
//! (a program reads, mixes and keeps its colours the same way). What only Windows has answers as a computer
//! that asks for nothing.

pub use phai_theme::*;

/// Whether the computer is set to dark for programs: not read on Linux yet (each desktop keeps it its own
/// way), so light, as Windows answers when it cannot be read.
pub fn windows_dark() -> bool {
    false
}

/// Whether the computer's high contrast is on: not read on Linux yet.
pub fn high_contrast() -> bool {
    false
}
