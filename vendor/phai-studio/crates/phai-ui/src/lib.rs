//! **phai-ui** - the windows of every Phai program, on Windows and on Linux (the owner, 2026-12-10: "ฉันอยากให้
//! phai-ui รองรับทั้ง windows และ linux"): Win32 forms the Windows 11 way (Windows), and forms Phai draws
//! itself ([`drawn`], feature `drawn`: Windows and Wayland). One list of the events each takes: docs/events.md.
//!
//! Real Windows controls (small, no runtime, Thai shaped by Windows itself), themed with CSS,
//! placed by dock and anchor, worded in Thai and English. Copied - not moved - from PhaiDesk's
//! console, which keeps its own.
//!
//! | module | what it is |
//! | --- | --- |
//! | [`win`] | windows, fonts, DPI, buttons, checkboxes, radios, edits, lists, toolbar, the frame |
//! | [`components`] | file, folder, colour and font dialogs; ErrorProvider; NotifyIcon |
//! | [`split`] | SplitContainer: two panes and the bar between them |
//! | [`mdi`] | MDI: forms inside a form, cascaded or tiled |
//! | [`drag`] | words dragged from one control to another (DoDragDrop) |
//! | [`extra`] | ListBox, CheckedListBox, LinkLabel, MaskedTextBox, MonthCalendar |
//! | [`popup`] | context menus built as they open: items hidden, ticked, greyed by the program, menus within |
//! | [`controls`] | group frame, tabs, status bar - drawn whole by the library |
//! | [`theme`] | themes as CSS; the built-in light and dark ones |
//! | [`layout`] | dock and anchor |
//! | [`text`] | `t()` / `tf()`: Thai and English, English as the key |
//! | [`icon`] | icons from pixels and from Windows' icon font |
//! | [`print`] | PrintDocument, its dialogs and print preview |
//! | [`report`] | banded reports: headers, groups, totals - previewed, printed, saved as PDF |
//! | [`dialogs`] | ask for a line of text; "waiting" with Cancel |
//! | [`keys`] | the keys beside a form's menu items made to work, two-step keys, other keys for an item |
//! | [`inspect`] | the Live Inspector: F12 in a debug build, a control's look and properties changed live |
//! | [`shot`] | photograph a window to PNG |
//! | [`license`] | the one licence of every Phai program, for every About |
//!
//! A program needs Common Controls 6 in its manifest, or Windows hands it the old controls:
//! see `apps/gallery/build.rs`.

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod binding;
#[cfg(windows)]
pub mod browser;
#[cfg(windows)]
pub mod chart;
#[cfg(windows)]
pub mod components;
#[cfg(windows)]
pub mod controls;
pub mod convert;
/// The numbers of controls' events, on every system (`events` re-exports them on Windows).
pub mod event_codes;
#[cfg(windows)]
pub mod ctl;
#[cfg(windows)]
pub mod device;
#[cfg(windows)]
pub mod dialogs;
#[cfg(windows)]
pub mod drag;
#[cfg(windows)]
pub mod events;
#[cfg(windows)]
pub mod extra;
#[cfg(windows)]
pub mod form;
#[cfg(windows)]
pub mod grid;
pub mod gridcol;
#[cfg(windows)]
pub mod gridfilter;
pub mod glyph;
#[cfg(windows)]
pub mod icon;
#[cfg(windows)]
pub mod inspect;
#[cfg(windows)]
pub mod invoke;
#[cfg(windows)]
pub mod keys;
#[cfg(windows)]
pub mod layout;
#[cfg(windows)]
pub mod mdi;
#[cfg(windows)]
pub mod picture;
#[cfg(windows)]
pub mod paint;
pub mod paging;
#[cfg(windows)]
pub mod popup;
#[cfg(windows)]
pub mod prelude;
#[cfg(windows)]
pub mod print;
#[cfg(windows)]
pub mod props;
#[cfg(windows)]
pub mod report;
#[cfg(feature = "shot")]
#[cfg(windows)]
pub mod shot;
#[cfg(windows)]
pub mod split;
pub mod text;
#[cfg(windows)]
pub mod theme;
#[cfg(windows)]
pub mod theme_edit;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod win;
pub mod xlsx;

pub use text::{t, tf};

/// Forms Phai draws itself (platform = "phai"), windows of their own on Windows and on Linux (Wayland): phai-app
/// until 2026-12-10 (docs/phai-ui-merge.md). The program says what its form is and what each click does ([`drawn::Program`]).
/// The taskbar button's progress, notifications, the jump list, bringing a window forward: for every
/// window on Windows, Win32 forms and drawn ones alike (phai-app's until 2026-12-10). `HWND` as `isize`.
#[cfg(windows)]
pub mod taskbar;
/// What the system gives every program, whatever its forms: keeping the screen awake (docs/events.md).
pub mod sys;
/// The one licence of every Phai program, for every About: its name, the signature, the whole text (ใบอนุญาตไผ่ 1.1).
pub mod license;
/// A program's place in the system's list of programs (the Start menu, a desktop entry), made and
/// taken away by the program: a web app installed from Phai Browser (docs/webapps.md there).
pub mod programs;

#[cfg(feature = "drawn")]
pub mod drawn;

/// phai-ui's names served by drawn forms (phai-ui-os until 2026-12-10): on Linux they are phai-ui's own, below.
#[cfg(feature = "drawn")]
pub mod os;
#[cfg(all(not(windows), feature = "drawn"))]
pub use os::{app, components, ctl, device, dialogs, events, form, grid, invoke, keys, menu, paint, popup, prelude, props, theme, tree, win, Os};
