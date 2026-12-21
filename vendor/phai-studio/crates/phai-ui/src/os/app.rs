//! phai-ui's everyday calls on Linux, so a program that uses them builds there: the time now by
//! the computer's own zone, a file or web address opened with what the desktop opens it with,
//! the program's folder, the end of the program.

use std::path::PathBuf;

pub use crate::convert::DateTime;

thread_local! {
    /// What the program put on the clipboard, where there is no desktop's (a test, a picture).
    static CLIP: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The words on the desktop's clipboard now; empty when there are none (a picture copied), or when the program
/// that has them does not give them (2 seconds: [`crate::drawn`]'s clipboard).
pub fn clipboard_text() -> String {
    if let Some(t) = crate::os::form::WORLD.with(|w| w.borrow().clip_out.clone()) {
        return t;
    }
    if let Some(t) = crate::os::host::ask_clipboard() {
        return t;
    }
    CLIP.with(|c| c.borrow().clone())
}

/// Words put on the desktop's clipboard, for any program to paste: after the method that asks.
pub fn set_clipboard_text(text: &str) {
    crate::os::form::WORLD.with(|w| w.borrow_mut().clip_out = Some(text.to_string()));
    CLIP.with(|c| *c.borrow_mut() = text.to_string());
}

/// A file, folder or web address opened as the desktop opens it (`xdg-open`; on Windows `start`).
pub fn open_with_windows(target: &str) {
    #[cfg(windows)]
    let r = std::process::Command::new("cmd").args(["/C", "start", "", target]).spawn();
    #[cfg(not(windows))]
    let r = std::process::Command::new("xdg-open").arg(target).spawn();
    if let Err(e) = r {
        eprintln!("phai-ui-os: cannot open {target}: {e}");
    }
}

/// The folder the program is in.
pub fn app_folder() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

/// Whether the program ends with its main window (`false`, as a WinForms program does) or with the last of its
/// windows (`true`; WPF's `ShutdownMode.OnLastWindowClose`): a program whose first window only opens others - ask
/// where to connect, then close - says so before its first window.
pub fn shutdown_on_last_window(on: bool) {
    crate::os::host::end_with_last_window(on);
}

/// Ends the program: its window closes ([`crate::os::form::close`] of the main window).
pub fn exit_app() {
    crate::os::form::quit();
}

/// The local date and time now: the clock in UTC moved by the zone the computer is in
/// (`/etc/localtime`, or `TZ` naming a file under /usr/share/zoneinfo); UTC when it has none.
/// One code for every program: [`crate::sys::local_now`].
pub fn now() -> DateTime {
    crate::sys::local_now()
}

pub use crate::sys::{date_time, tzif_offset};
