//! phai-ui's names (`ctl::TextBox`, `form::`, `text::tf`...) served by forms Phai draws itself ([`crate::drawn`]):
//! the same `.phf` and the same program code as on Windows, on Linux (Phai Desktop's Wayland, and on Windows a
//! window of its own, so a program is tried here before it goes to Linux). phai-ui-os until 2026-12-10 (the owner:
//! "ฉันอยากให้ phai-ui รองรับทั้ง windows และ linux"): on Linux these are phai-ui's own names, so a program needs no
//! `extern crate phai_ui_os as phai_ui`. Phai Studio writes `src/os/<form>_ui.rs` from each form (phai-form `os.rs`).
//!
//! The way phai-web takes the same program to a web page (docs/linux-plan.md): the same names, the same `form::`
//! calls in the code Studio writes, its `events.rs`, and phai-ui's `text.rs` and `convert.rs` themselves.
//! Step ล1: the window, labels, buttons, text boxes, check boxes, round choices, lists, combos, panels, progress,
//! pictures, a status bar, message boxes and timers. Step ล2: pages (TabControl), the menu bar and context
//! menus, dialogs that wait for their answer, files and folders asked for, grids (DataGridView), trees (TreeView), split containers, second windows of their own (`show`, `show_dialog`).

pub mod app;
pub mod components;
pub use crate::convert;
pub mod ctl;
pub mod device;
pub mod dialogs;
#[path = "../../../phai-web/src/events.rs"]
pub mod events;
pub mod form;
pub mod grid;
pub(crate) mod input;
pub mod paint;
pub mod invoke;
pub mod keys;
mod host;
pub mod menu;
pub mod own;
pub mod popup;
pub use host::{run_with, run_with_windows, Os};
pub mod prelude;
pub mod props;
pub mod theme;
pub mod tree;
pub use crate::text;
pub mod win;
#[cfg(test)]
mod tests;
