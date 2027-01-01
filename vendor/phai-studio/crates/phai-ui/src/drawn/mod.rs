//! `phai_ui::drawn` (phai-app until 2026-12-10, merged into phai-ui: docs/phai-ui-merge.md): a program whose screens are Phai Studio forms (`platform = "phai"`) runs on Phai
//! Desktop as a window of its own.
//!
//! The program says what its form is, what each click does and what it draws in its own areas
//! ([`Program`]); phai-app does the rest: a Wayland client (phai-wayland's wire, xdg-shell, a
//! wl_shm buffer in a file under `$XDG_RUNTIME_DIR`), the form laid out and drawn in water-drop
//! glass with phai-surface through phai-display's canvas (Thai shaped by phai-font, Phai's icons),
//! the springs under the pointer, and keys typed through phai-input's layouts (Kedmanee when the
//! desktop is in Thai). This is the first part of "phai-ui on Phai Desktop" (blueprint 8.3): what
//! Studio designs runs here unchanged.

use phai_display::canvas::{Canvas, Rect as CRect};
use phai_display::shell::{Look, Surface};
use phai_surface::{rgba, Control, Cursor, Form, Live, MenuHit, Painter, Rect, Scaled, Springs, Theme};

pub mod buffer;
pub mod film;
pub mod frame;
pub mod touch;
pub mod wlpointer;
#[cfg(unix)]
pub mod wl;
/// A window a program drives from its own loop (สะพานไผ่'s user32).
#[cfg(unix)]
pub mod window;
pub mod wlclip;

pub use buffer::{Buffer, Damage};

/// A key the program is told of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Delete,
    Escape,
    Tab,
    /// Shift+Tab: back to the box before.
    BackTab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Ctrl with a letter (lower case), a digit, `=`, `-`, `[`, `]`, `.`, `,`, `;`, a space or `\t` (Ctrl+Tab);
    /// true with Shift too (Ctrl+Shift+N).
    Ctrl(char, bool),
    /// A function key: F1 to F12.
    F(u8),
    /// Ctrl with a function key, F1 to F12; true with Shift too (Outlook's Ctrl+F2 to Ctrl+F12 for its
    /// categories, สารไผ่ 2026-12-10). Before it, Ctrl was dropped and the key came as [`Key::F`].
    CtrlF(u8, bool),
}

/// Alt pressed with a key, or alone. It is not a [`Key`] (programs that match every key keep working
/// as they did): the window gives it through [`alt_key`], which shows KeyTips (Word's), chooses a menu
/// row of its shortcut (`Ctrl+Alt+1`), else tells the program ([`Program::alt`]). Alt+F4, Alt+Tab,
/// Alt+Space and Alt+Esc stay the system's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alt {
    /// Alt pressed and let go with nothing between (Word's KeyTips; F10 does the same).
    Alone,
    /// Alt with a key, and Ctrl and Shift as held: `With(key, ctrl, shift)`. The key is what it is
    /// without Alt: a letter, digit or mark by its **place** on the keyboard as the US layout names it
    /// (lower case: Alt+H is Alt+H with Thai typed too, Ctrl+Alt+1 is Ctrl+Alt+1), or a named key
    /// (`With(Key::Up, false, true)` is Alt+Shift+Up), or F1-F12.
    With(Key, bool, bool),
}

impl Alt {
    /// Alt with `k` (Ctrl and Shift as given): a printable ASCII letter (lower case), a named key or
    /// F1-F12. None for what cannot be one (a Thai letter: give the key's place instead).
    pub fn with(k: Key, ctrl: bool, shift: bool) -> Option<Alt> {
        let k = match k {
            Key::Char(c) if (' '..='~').contains(&c) => Key::Char(c.to_ascii_lowercase()),
            // Ctrl comes as its flag: Ctrl+Alt+F2 is With(F(2), true, ..)
            Key::Char(_) | Key::Ctrl(..) | Key::CtrlF(..) => return None,
            Key::F(n) if !(1..=12).contains(&n) => return None,
            Key::BackTab => Key::Tab,
            k => k,
        };
        Some(Alt::With(k, ctrl, shift))
    }
}

thread_local! {
    /// The place on the keyboard of the key that typed the last letter, as the US layout names it.
    static PLACE: std::cell::Cell<Option<char>> = const { std::cell::Cell::new(None) };
}

/// The place on the keyboard of the key that typed the last letter ([`Key::Char`]), as the US layout
/// names it, lower case: with Thai typed, ก's key is `d`. The window says it before each letter (from
/// the key's scan code); KeyTips read it, so they work in either language.
pub fn key_place() -> Option<char> {
    PLACE.with(|p| p.get())
}

/// Says where the next letter's key is ([`key_place`]); none: not known (the letter itself is read).
pub fn set_key_place(place: Option<char>) {
    PLACE.with(|p| p.set(place));
}

/// The place of the key that types `c` on the US or the Thai Kedmanee layout (with or without Shift),
/// as the US layout names it, lower case: `d` for ก, `h` for ้ and for H. None: on neither.
pub fn place_of(c: char) -> Option<char> {
    if c.is_ascii_graphic() {
        let lower = c.to_ascii_lowercase();
        // a shifted mark (`!`) is the key of its unshifted one (`1`)
        for code in 1..128u16 {
            if phai_input::US.char(code, true) == Some(c) && !c.is_ascii_alphabetic() {
                return phai_input::US.char(code, false);
            }
        }
        return Some(lower);
    }
    (1..128u16).find(|&code| phai_input::KEDMANEE.char(code, false) == Some(c) || phai_input::KEDMANEE.char(code, true) == Some(c)).and_then(|code| phai_input::US.char(code, false))
}

/// The text-box key a key is, if it is one.
pub fn edit_key(k: Key) -> Option<phai_surface::EditKey> {
    let (shift, ctrl) = mods();
    edit_key_with(k, shift, ctrl)
}

/// [`edit_key`] with Shift and Ctrl as given: Windows' keys in a text box (the owner, 2026-12-15:
/// "อยากได้ shortcut หรือกดปุ่มต่างๆ เหมือน windows เลย"): Shift with a move chooses, Ctrl+← → a word
/// (a Thai word too), Ctrl+Home End the first and the last letter, Ctrl+Backspace and Ctrl+Delete a word.
pub fn edit_key_with(k: Key, shift: bool, ctrl: bool) -> Option<phai_surface::EditKey> {
    use phai_surface::edit::Move as M;
    use phai_surface::EditKey as E;
    let moved = |plain: M, with_ctrl: M| {
        let m = if ctrl { with_ctrl } else { plain };
        Some(if shift {
            E::Select(m)
        } else if ctrl {
            E::Go(m)
        } else {
            match m {
                M::Left => E::Left,
                M::Right => E::Right,
                M::Up => E::Up,
                M::Down => E::Down,
                M::Home => E::Home,
                M::End => E::End,
                m => E::Go(m),
            }
        })
    };
    Some(match k {
        Key::Char(c) => E::Char(c),
        Key::Enter => E::Enter,
        Key::Backspace if ctrl => E::WordBackspace,
        Key::Delete if ctrl => E::WordDelete,
        Key::Backspace => E::Backspace,
        Key::Delete => E::Delete,
        Key::Left => return moved(M::Left, M::WordLeft),
        Key::Right => return moved(M::Right, M::WordRight),
        // Ctrl+↑ ↓ move as ↑ ↓ (Word moves a paragraph; a box has its lines)
        Key::Up => return moved(M::Up, M::Up),
        Key::Down => return moved(M::Down, M::Down),
        Key::Home => return moved(M::Home, M::Top),
        Key::End => return moved(M::End, M::Bottom),
        Key::Ctrl('a', false) => E::SelectAll,
        Key::Escape | Key::Tab | Key::BackTab | Key::Ctrl(..) | Key::F(_) | Key::CtrlF(..) | Key::PageUp | Key::PageDown => return None,
    })
}

/// [`Key::CtrlF`] offered to the program ([`Program::ctrl_f`]): None when it took it, else the plain
/// function key; any other key as it is.
pub fn ctrl_f_or_plain(prog: &mut dyn Program, k: Key) -> Option<Key> {
    match k {
        Key::CtrlF(n, shift) if prog.ctrl_f(n, shift) => None,
        Key::CtrlF(n, _) => Some(Key::F(n)),
        k => Some(k),
    }
}

/// The key an evdev code means with Ctrl held too: Ctrl with a letter, digit, `=`, `-`, `[`, `]`, `.`, `,`, `;` or
/// a space (by the
/// US layout, whatever the language: Ctrl+S is Ctrl+S in Thai too), F1 to F12; else [`key_of`].
pub fn key_with_ctrl(code: u16, shift: bool, ctrl: bool, group: u32) -> Option<Key> {
    // F1-F10 are evdev 59-68, F11 and F12 87 and 88; with Ctrl, Key::CtrlF
    let f = match code {
        59..=68 => Some((code - 58) as u8),
        87 => Some(11),
        88 => Some(12),
        _ => None,
    };
    if let Some(n) = f {
        return Some(if ctrl { Key::CtrlF(n, shift) } else { Key::F(n) });
    }
    if ctrl {
        if let Some(c) = phai_input::US.char(code, false).filter(|c| c.is_ascii_alphanumeric() || "=-[].,; ".contains(*c)) {
            return Some(Key::Ctrl(c.to_ascii_lowercase(), shift));
        }
    }
    key_of(code, shift, group)
}

/// Alt with the key of an evdev code (Alt held): the key by its place (the US layout's letter, whatever
/// the language), a named key or F1-F12, Ctrl and Shift as held. None for Alt, Shift and Ctrl themselves.
pub fn alt_of_code(code: u16, shift: bool, ctrl: bool) -> Option<Alt> {
    if matches!(code, phai_input::KEY_LEFTALT | phai_input::KEY_RIGHTALT | phai_input::KEY_LEFTSHIFT | phai_input::KEY_RIGHTSHIFT | phai_input::KEY_LEFTCTRL | phai_input::KEY_RIGHTCTRL) {
        return None;
    }
    let plain = match key_with_ctrl(code, false, false, 0)? {
        Key::Char(_) => Key::Char(phai_input::US.char(code, false)?),
        k => k,
    };
    Alt::with(plain, ctrl, shift)
}

/// The key an evdev code means, with Shift and the desktop's language (`group` 1: Thai Kedmanee).
pub fn key_of(code: u16, shift: bool, group: u32) -> Option<Key> {
    use phai_input as i;
    Some(match code {
        28 | 96 => Key::Enter,
        14 => Key::Backspace,
        i::KEY_DELETE => Key::Delete,
        1 => Key::Escape,
        15 if shift => Key::BackTab,
        15 => Key::Tab,
        105 => Key::Left,
        106 => Key::Right,
        103 => Key::Up,
        i::KEY_DOWN => Key::Down,
        i::KEY_HOME => Key::Home,
        i::KEY_END => Key::End,
        104 => Key::PageUp,
        109 => Key::PageDown,
        _ => {
            // the number pad types its digits in either language
            let pad = match code {
                71 => '7',
                72 => '8',
                73 => '9',
                75 => '4',
                76 => '5',
                77 => '6',
                79 => '1',
                80 => '2',
                81 => '3',
                82 => '0',
                83 => '.',
                78 => '+',
                74 => '-',
                55 => '*',
                98 => '/',
                _ => '\0',
            };
            if pad != '\0' {
                return Some(Key::Char(pad));
            }
            let layout = if group == 1 { &i::KEDMANEE } else { &i::US };
            Key::Char(layout.char(code, shift)?)
        }
    })
}

/// Reads the words on the desktop's clipboard, on the window's thread; none when it has none.
pub type ClipRead = std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// A key of the keyboard itself ([`Program::raw_key`]): its place on it (evdev's code), the keys held with it and
/// the language typed in (`group` 1: Thai).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKey {
    pub code: u16,
    pub down: bool,
    pub repeat: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub group: u32,
}

/// A program: its form (from Studio), what changes as it is used, what a click and a key do, and
/// what it draws itself in its form's own areas.
pub trait Program {
    /// The form shown now (`FORM` from its `_ui.rs`).
    fn form(&self) -> &Form<'static>;
    /// What changes as it is used (words, values, checked, hidden, what is typed).
    fn live(&self) -> &Live;
    /// The same, to change: phai-app types into its text boxes here.
    fn live_mut(&mut self) -> &mut Live;
    /// A text box's words changed (typed): `id` is its control.
    fn typed(&mut self, _id: &str) {}
    /// A button was clicked: call the form's `clicked` with it.
    fn clicked(&mut self, c: &Control<'static>);
    /// A toolbar band's grip (its control's id) dragged `dy` pixels down (up when less than 0) and let go.
    fn band_moved(&mut self, _id: &str, _dy: i32) {}
    /// A key was typed.
    fn key(&mut self, _k: Key) {}
    /// A key pressed while control `id` has the keyboard, before the control has it: its KeyDown, the program's
    /// (Alt held: `alt`). True when the program kept it from the control (`e.set_handled()`: an arrow in a
    /// search box that moves the choice in the list under it).
    fn key_down(&mut self, _id: &str, _k: Key, _alt: bool) -> bool {
        false
    }
    /// A key as it went down, came again while held, or was let go, before anything else of the window hears it
    /// (but an open menu or dialog): for a program that sends keys on (a remote desktop). True when it took it:
    /// it is then no shortcut, no letter, no menu's. Each key let go is told, whatever is open.
    fn raw_key(&mut self, _k: RawKey) -> bool {
        false
    }
    /// The keyboard has gone to another window: what is held is let go for this one. True: draw again.
    fn keys_let_go(&mut self) -> bool {
        false
    }
    /// How the words on the desktop's clipboard are read from now (told again when the clipboard changes).
    fn clipboard(&mut self, _read: ClipRead) {}
    /// Ctrl with function key F`n` (Shift too when `shift`), before anything else hears it: true when the
    /// program took it (สารไผ่'s Ctrl+F2 for a category). Not taken, it is told as the plain [`Key::F`], as it
    /// was before phai-app knew Ctrl with a function key (a browser's Ctrl+F5 reloads as F5 does).
    fn ctrl_f(&mut self, _n: u8, _shift: bool) -> bool {
        false
    }
    /// A key was typed, with the window's painter `p` to measure words by (a page of a text area,
    /// Space in a mail being read: `Form::page_text`) in the window's `area`. Unless a program has
    /// one, it is [`Program::key`].
    fn key_with(&mut self, _p: &mut dyn Painter, _area: Rect, k: Key) {
        self.key(k);
    }
    /// Draws what the program draws itself (a panel's contents), after the form; `area` is the
    /// whole window.
    fn paint(&mut self, _p: &mut dyn Painter, _area: Rect) {}
    /// A film's picture for the desktop to show over what [`Program::paint`] draws, asked before each drawing where the desktop takes
    /// such ([`crate::sys::shows_films`]). `under`: a menu or a dialog of the window's is open and may lie over it. None: the program
    /// draws the film itself in the `paint` that follows.
    fn film(&mut self, _area: Rect, _under: bool) -> Option<film::Film> {
        None
    }
    /// Whether it is moving and wants to be drawn again soon (a progress).
    fn busy(&self) -> bool {
        false
    }
    /// Whether a busy window is drawn at every step. A program that only comes back often for its timers says no: it is
    /// drawn when a tick changed something (Studio, left alone, took nearly half a processor for a timer of 250 ms).
    fn moving(&self) -> bool {
        self.busy()
    }
    /// Whether the window takes no clicks or keys now (it is still drawn, moved and closed): a window under one
    /// of its program's dialogs (`show_dialog`), as Windows disables a modal dialog's owner.
    fn inert(&self) -> bool {
        false
    }
    /// The system's handle of the window that owns this one (a dialog's owner: it stays over it, and goes with
    /// it), 0 for none. Windows only for now (on Phai Desktop each window is a toplevel of its own).
    fn owner(&self) -> isize {
        0
    }
    /// Called many times a second: work that waits (saving after the typing stops). True when
    /// the window should be drawn again.
    fn tick(&mut self) -> bool {
        false
    }
    /// The window is closing: last words (save what is not saved).
    fn closing(&mut self) {}
    /// The window is open: its handle on this system (an HWND on Windows), for a program that
    /// draws into it with the graphics card (a browser's pages). Before the first frame.
    fn opened(&mut self, _window: isize) {}
    /// The window's frame (`w` x `h` pixels, premultiplied 0xAARRGGBB; see-through where the
    /// program cleared it) to be shown by the program itself, over what it draws with the
    /// graphics card. True when it did; false and the window shows the frame as it always does.
    fn present(&mut self, _frame: &[u32], _w: usize, _h: usize) -> bool {
        false
    }
    /// [`Program::present`] told what the frame drew again (`damage`, device pixels; all of it
    /// when `damage.full`): a program that shows the frame itself may send only that. Unless it
    /// says otherwise, the whole frame goes to `present`.
    fn present_part(&mut self, frame: &[u32], w: usize, h: usize, damage: &Damage) -> bool {
        let _ = damage;
        self.present(frame, w, h)
    }
    /// The pointer over what the program draws itself (a web page, say): moves, the buttons that
    /// land on no control, the wheel. True when the window should be drawn again.
    fn pointer(&mut self, _p: Pointer) -> bool {
        false
    }
    /// The window's title now, when it is not the form's (a web page's title, say).
    fn title(&self) -> Option<String> {
        None
    }
    /// A click on a row of tabs (`id`): show a tab, close one, or a new one.
    fn tab(&mut self, _id: &str, _hit: phai_surface::TabHit) {}
    /// A click on chip `index` of the row of chips `id` (a bookmark); `middle`: the middle button
    /// (open it in a new tab).
    fn chip(&mut self, _id: &str, _index: usize, _middle: bool) {}
    /// Chip `from` of the row of chips `id` dragged and let go where `to` says (before a chip, or
    /// into one that holds others), as a bookmarks bar is reordered. Only a drop that changes
    /// something is told; a chip pressed and let go without moving is a click ([`Program::chip`]).
    fn chip_moved(&mut self, _id: &str, _from: usize, _to: phai_surface::ChipDrop) {}
    /// Whether the window goes without the system's title bar, its own top row in its place (as a
    /// web browser's tabs are): phai-ui then draws the window's buttons (minimize,
    /// maximize, close) in the top-right corner, [`WINDOW_BUTTONS`] wide.
    fn frameless(&self) -> bool {
        false
    }
    /// Whether the window opens maximized: the form's `maximized` (Phai Studio writes `MAXIMIZED`
    /// beside the form when it is set, and the program gives it here: `fn maximized(&self) -> bool
    /// { MAXIMIZED }`). Restored, the window is the form's own size. On Windows SW_SHOWMAXIMIZED;
    /// on Phai Desktop xdg_toplevel's set_maximized, which the desktop may grant or not.
    fn maximized(&self) -> bool {
        false
    }
    /// Whether the window is a dialog, always of the form's own size: the form's fixed `border` (Phai Studio writes `ONE_SIZE` beside
    /// the form, and the program gives it here: `fn one_size(&self) -> bool { ONE_SIZE }`). Its edges are not pulled, + does not
    /// make it fill the screen, and Phai Desktop opens it in the middle at that size.
    fn one_size(&self) -> bool {
        false
    }
    /// Whether the window opens at the form's own size the first time, where Phai Desktop has a program's main window fill the screen:
    /// a tool or a settings window (the form's `opens = "own"`; Phai Studio writes `OWN_SIZE`, the program gives it here). It can be
    /// made larger, and comes back as the person left it.
    fn own_size(&self) -> bool {
        false
    }
    /// Where a frameless window is moved from (the empty part of its top row): dragged there it
    /// moves, double-clicked it is maximized, as by a title bar.
    fn drag_rects(&self, _area: Rect) -> Vec<Rect> {
        Vec::new()
    }
    /// A row of the open menu ([`Live::menu`]) was chosen: its id. The menu is closed already.
    fn menu(&mut self, _id: &str) {}
    /// The form's menu named `name` (`menu_named` of its `_ui.rs`), for a menu bar's titles (a
    /// panel of class `menubar`: ไฟล์ แก้ไข มุมมอง): a click on a title opens it, and the
    /// shortcut keys of its rows (Ctrl+S) choose them. None: no such menu.
    fn menu_named(&self, _name: &str) -> Option<Vec<phai_surface::MenuItem>> {
        None
    }
    /// The pointer's shape over what the program draws itself (a web page's link: a hand); `None`
    /// is the default arrow. Text boxes show an I-beam without asking.
    fn cursor(&self, _x: i32, _y: i32) -> Option<Cursor> {
        None
    }
    /// The window has gone to full screen or come back from it, by [`Order::Fullscreen`] or by the desktop itself: a
    /// program that shows something else in full screen goes by this, never by its own count of what it asked.
    fn full_screen(&mut self, _on: bool) {}
    /// In full screen, where there is no title bar: the id of the control at the top that stands in for it
    /// while it is shown (its menu bar). The window's buttons are drawn at its right end, and its empty part double-clicked, or the middle
    /// button, gives the window back (the owner, 2026-12-28: "doubleclick title bar หรือ กด maximized").
    fn full_row(&self) -> Option<&str> {
        None
    }
    /// What the program asks of its window, asked after each round (once each).
    fn order(&mut self) -> Option<Order> {
        None
    }
    /// Words the program puts on the clipboard itself (a คัดลอก button: a key's public half, a link),
    /// asked after each round with [`Program::order`]; taken once.
    fn clipboard_out(&mut self) -> Option<String> {
        None
    }
    /// The open dialog ([`Live::dialog`]) was answered: its button's id, and what was typed in its
    /// line when it has one. The dialog is closed already.
    fn dialog(&mut self, _id: &str, _typed: Option<String>) {}
    /// The same answer with all of a dialog's fields (`Dialog::fields`, in order) and tick boxes
    /// (id, ticked). The default tells [`Program::dialog`] the first field (or the one `input`
    /// line), so a program that knows only the old way works as before; a program with a
    /// Find and Replace window overrides this.
    fn dialog_answer(&mut self, id: &str, fields: Vec<String>, _ticks: Vec<(String, bool)>) {
        self.dialog(id, fields.into_iter().next());
    }
    /// The whole dialog answered, its pages of parts too (`Dialog::pages`: a settings window, read
    /// with `Dialog::text_of`, `number`, `ticked`, `colour`...). The default tells
    /// [`Program::dialog_answer`] its fields and ticks ([`dialog_values`]).
    fn dialog_closed(&mut self, id: &str, d: phai_surface::Dialog) {
        let (fields, ticks) = dialog_values(&d);
        self.dialog_answer(id, fields, ticks);
    }
    /// A part of the open dialog changed (`id`: a number stepped, a tick turned, a colour chosen),
    /// or a button part that keeps it open was pressed: the program may change the dialog
    /// (`live_mut().dialog`), its preview drawn again.
    fn dialog_changed(&mut self, _id: &str) {}
    /// Draws the open dialog's box `id` of the program's own (a preview) in `r`.
    fn paint_part(&mut self, _p: &mut dyn Painter, _id: &str, _r: Rect) {}
    /// Files chosen in the system's file picker that [`Order::PickFiles`] opened (none: cancelled).
    fn files_chosen(&mut self, _paths: Vec<std::path::PathBuf>) {}
    /// A row of list `id` was chosen (a click, or ↑ ↓ Home End with the list's keyboard):
    /// `live().lists[id].chosen` is `index` already.
    fn chose(&mut self, _id: &str, _index: usize) {}
    /// The rows chosen in list `id` changed in a way [`Program::chose`] does not tell (many chosen
    /// with Ctrl or Shift, a band dragged, none after a click on the empty part, Ctrl+A): read
    /// `live().lists[id].selected()`.
    fn selection(&mut self, _id: &str) {}
    /// Row `index` of list `id` double-clicked: open it (a folder, a file).
    fn open_row(&mut self, _id: &str, _index: usize) {}
    /// Text box `id` double-clicked (its caret where the first click put it): its DoubleClick - a build's line
    /// opened at the file it names.
    fn open_text(&mut self, _id: &str) {}
    /// A part of list `id` clicked that is not a row: a details view's header (sort by it) or a
    /// row's small button (a USB stick's ⏏).
    fn list_part(&mut self, _id: &str, _hit: phai_surface::ListHit) {}
    /// Split container `id`'s bar was dragged and let go somewhere else (`live().splits[id].distance`):
    /// WinForms' SplitterMoved.
    fn split_moved(&mut self, _id: &str) {}
    /// Part `index` of the path in address box `id` clicked ([`Live::crumbs`]): go there.
    fn crumb(&mut self, _id: &str, _index: usize) {}
    /// The right button pressed at (x, y): on control `on` (a list: its row under the pointer is
    /// chosen first, unless it is among those chosen), or on none. True when the program opened
    /// something (its menu); false and the press goes on as before.
    fn context(&mut self, _on: Option<&str>, _x: i32, _y: i32) -> bool {
        false
    }
    /// Shift+F10 or the menu key while the program's own caret has the keyboard (a document's words): its
    /// right button's menu at that caret, as Word's. True when it showed one; false: [`context_key`] opens
    /// it on the control with the keyboard, as before.
    fn context_at_caret(&mut self) -> bool {
        false
    }
    /// A press in document `id` (a panel of class `document`), or a move while the button is held
    /// (`drag`): the place on its pages nearest the pointer, for the caret and the words chosen.
    fn doc(&mut self, _id: &str, _at: phai_surface::DocPoint, _drag: bool) {}
    /// Whether the program takes KeyTips on its ribbon (Alt, F10: [`keytip_key`]): it does what is chosen
    /// in [`Program::ribbon`]. False (the default): Alt and F10 come as keys.
    fn keytips(&self) -> bool {
        false
    }
    /// A ribbon's command chosen with the keyboard (its KeyTip), as [`Form::press_ribbon`] gives a click
    /// on it: do what that click does.
    fn ribbon(&mut self, _press: phai_surface::RibbonPress) {}
    /// Alt alone or with a key that neither KeyTips nor a menu row's shortcut took ([`alt_key`]).
    fn alt(&mut self, _a: Alt) {}
    /// A command the system gives (the mouse's side buttons, a keyboard's Back, Refresh or Home
    /// key: Windows' WM_APPCOMMAND); true when the program did it. A program that takes none
    /// leaves it to the system, as before.
    fn app_command(&mut self, _c: AppCommand) -> bool {
        false
    }
    /// Whether files may be dropped on the window (dragged from File Explorer): when true, Windows
    /// shows the drop as allowed and [`Program::files_dropped`] gets them. False by default: a
    /// program that does nothing with them is not offered them.
    fn takes_files(&self) -> bool {
        false
    }
    /// Files dropped at (x, y) in the window (the form's units), in the order given; true when
    /// something changed to draw.
    fn files_dropped(&mut self, _x: i32, _y: i32, _files: Vec<std::path::PathBuf>) -> bool {
        false
    }
    /// Whether words and links may be dropped on the window from other programs (chosen text from
    /// an editor, a link from a browser): when true, [`Program::words_dropped`] gets them. False by
    /// default, as [`Program::takes_files`].
    fn takes_words(&self) -> bool {
        false
    }
    /// Words dropped at (x, y) (the form's units): chosen text, or a link's address. True when
    /// something changed to draw.
    fn words_dropped(&mut self, _x: i32, _y: i32, _words: String) -> bool {
        false
    }
    /// The system's light or dark for programs changed (Windows' Settings > Personalisation >
    /// Colours); [`system_dark`] says it at any time. True when something changed to draw.
    fn system_dark(&mut self, _dark: bool) -> bool {
        false
    }
    /// A text box's right-click menu ([`TEXT_MENU`]'s rows, Windows' own) before it opens: the
    /// program may add rows of its own (a browser's "Paste and go"); a chosen row of its own
    /// comes to [`Program::menu`] as any other.
    fn text_menu(&mut self, _id: &str, _items: &mut Vec<phai_surface::MenuItem>) {}
    /// Something was copied, in this program or another (Windows' WM_CLIPBOARDUPDATE): a
    /// "Paste" made usable or not at once. True when something changed to draw.
    fn clipboard_changed(&mut self) -> bool {
        false
    }
    /// The computer woke from sleep (Windows' WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC): the
    /// time has jumped and the network may be another - check the clock, fetch again, reconnect.
    /// True when something changed to draw.
    fn woke(&mut self) -> bool {
        false
    }
    /// The program was started again while this copy runs, and it asked for one copy
    /// (`phai_ui::sys::single_instance` before `run`): that copy's arguments (a file to open, a
    /// link); the window is brought to the front already. True when something changed to draw.
    fn another_instance(&mut self, _args: Vec<String>) -> bool {
        false
    }
    /// A pen over or on the window at (`x`, `y`) (the form's units): how hard, how it leans, which
    /// end. Comes before the mouse messages Windows makes of the same pen, so a drawing program
    /// keeps it for the stroke the mouse draws. True when something changed to draw.
    fn pen(&mut self, _x: i32, _y: i32, _pen: crate::sys::Pen) -> bool {
        false
    }
    /// A notification of [`notify`] was clicked (the window is brought to the front first).
    fn notification_clicked(&mut self) -> bool {
        false
    }
}

/// Work going on, shown on the window's taskbar button (Windows; nothing elsewhere for now).
#[cfg(windows)]
pub use taskbar::Progress;

/// Shows `p` on the window's taskbar button; called as often as wanted, Windows is told only a
/// change.
#[cfg(windows)]
pub fn set_progress(p: Progress) {
    taskbar::set_progress(win::window(), p)
}

/// A notification from the program in the system's notification centre (Windows: the program's
/// tray icon, added on the first and gone when the window closes); a click on it brings the
/// window forward and tells [`Program::notification_clicked`]. False when it could not be shown.
#[cfg(windows)]
pub fn notify(tip: &str, title: &str, words: &str) -> bool {
    let h = win::window();
    taskbar::notify(h, win::window_icon(h), tip, title, words)
}

/// Whether the program's window is the one in front.
#[cfg(windows)]
pub fn in_front() -> bool {
    taskbar::in_front(win::window())
}

/// Whether the system is set to dark for programs: Windows' AppsUseLightTheme (0 is dark), as
/// Studio's phai-ui `theme::windows_dark` reads it; on Phai Desktop, a theme other than light in its
/// settings ([`system_theme`]); false elsewhere.
pub fn system_dark() -> bool {
    #[cfg(windows)]
    {
        win::windows_dark()
    }
    #[cfg(not(windows))]
    {
        system_theme().name != Theme::LIGHT.name
    }
}

/// Where Phai Desktop's settings window writes (phai-os, phai-display's `Settings::to_text`): its
/// `theme = light|dark|phai` line is the theme Phai's programs wear there when people let them follow
/// the system (the owner, 2026-12-13: Phai Office on Phai Desktop follows the desktop's theme).
pub const DESKTOP_SETTINGS: &str = "/etc/phai/desktop.conf";

/// The theme a Phai Desktop's settings text asks programs to wear: its `theme =` line, a Studio theme's
/// name ([`Theme::named`]; the last such line, as the settings window reads them). No line, or a name not
/// known (a newer Desktop's theme): the Desktop's own emerald glass, which is how it looks.
pub fn desktop_theme(settings: &str) -> Theme {
    let named = settings.lines().filter_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == "theme" && !l.trim_start().starts_with('#')).then(|| v.trim())
    });
    named.last().and_then(Theme::named).unwrap_or(Theme::PHAI)
}

/// The theme the system asks programs to wear, for people who chose to follow it (Phai Office's
/// ตามระบบ): on Windows dark or light (AppsUseLightTheme); on Phai Desktop the theme in its settings
/// ([`desktop_theme`]); on another system, or when the settings cannot be read, light. Cheap enough to
/// ask once a second (one small file, or one registry value).
pub fn system_theme() -> Theme {
    #[cfg(windows)]
    {
        if win::windows_dark() {
            Theme::DARK
        } else {
            Theme::LIGHT
        }
    }
    #[cfg(not(windows))]
    {
        match std::fs::read_to_string(DESKTOP_SETTINGS) {
            Ok(t) => desktop_theme(&t),
            Err(_) => Theme::LIGHT,
        }
    }
}

pub use crate::sys::AppCommand;

/// Where the program's window is on its screen, in the screen's own pixels (a page's `screen.width`,
/// `availWidth`, `screenX`, `outerWidth`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenPlace {
    /// The whole screen (monitor) the window is most on.
    pub screen: Rect,
    /// The part of it programs may use: without the taskbar or the desktop's bars.
    pub work: Rect,
    /// The window, with its frame.
    pub window: Rect,
}

/// Where the program's window is on its screen ([`ScreenPlace`]). Windows: the monitor it is most
/// on (MonitorFromWindow), its work area and the window's rectangle. Wayland: the screen's current
/// mode as wl_output says it, and the window at the screen's corner with its own size (a Wayland
/// program is not told where its window is). None before the window opens, or before the screen
/// has said its size.
pub fn screen_place() -> Option<ScreenPlace> {
    #[cfg(windows)]
    {
        win::screen_place()
    }
    #[cfg(not(windows))]
    {
        wayland_place(&WL_PLACE.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

/// What Wayland has said: the screen's current mode and the window's size, in pixels.
#[cfg_attr(windows, allow(dead_code))]
#[derive(Clone, Copy, Debug, Default)]
struct WlPlace {
    screen: Option<(i32, i32)>,
    window: Option<(i32, i32)>,
}

#[cfg(not(windows))]
static WL_PLACE: std::sync::Mutex<WlPlace> = std::sync::Mutex::new(WlPlace { screen: None, window: None });

/// The place from what Wayland said: the window at the corner, never larger than the screen.
#[cfg_attr(windows, allow(dead_code))]
fn wayland_place(p: &WlPlace) -> Option<ScreenPlace> {
    let (sw, sh) = p.screen.filter(|&(w, h)| w > 0 && h > 0)?;
    let (ww, wh) = p.window.unwrap_or((sw, sh));
    let screen = Rect { x: 0, y: 0, w: sw, h: sh };
    Some(ScreenPlace { screen, work: screen, window: Rect { x: 0, y: 0, w: ww.clamp(0, sw), h: wh.clamp(0, sh) } })
}

/// The system's contrast colours as a theme while the person has them on (Windows' high contrast:
/// its window, words and chosen colours, GetSysColor); None when off, and elsewhere for now.
pub fn system_contrast() -> Option<Theme> {
    #[cfg(windows)]
    {
        win::contrast_colours().map(|(window, text, chosen)| Theme::high_contrast(window, text, chosen))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// What the program had before the system's contrast was put on: its theme and its sheet.
pub type BeforeContrast = Option<(Theme, Option<std::sync::Arc<phai_surface::sheet::Sheet>>)>;

/// Keeps `live` in the system's contrast colours while `contrast` is Some: the program's theme and
/// CSS set aside (a sheet would put its own colours back), and again if the program sets another
/// theme meanwhile (the system's wins, as in Windows); both given back when it goes off. True when
/// anything changed (drawn whole again).
pub fn follow_contrast(live: &mut Live, contrast: Option<Theme>, before: &mut BeforeContrast) -> bool {
    match contrast {
        Some(t) => {
            if live.theme == t && live.css.is_none() {
                return false;
            }
            // what the program has now is its own choice: kept for when contrast goes off (a theme
            // or a sheet it set while contrast was on replaces the one kept before)
            let theme = if live.theme == t { before.as_ref().map_or(live.theme, |b| b.0) } else { live.theme };
            let new_css = live.css.take();
            let css = match before.take() {
                None => new_css,
                Some((_, old)) => new_css.or(old),
            };
            *before = Some((theme, css));
            live.theme = t;
            true
        }
        None => match before.take() {
            Some((theme, css)) => {
                live.theme = theme;
                live.css = css;
                true
            }
            None => false,
        },
    }
}

thread_local! {
    /// The document a press began in, while the button is held (a drag chooses words).
    static DRAGGING: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// A toolbar band's grip a press began on, and where (y), while the button is held: let go, the band moves.
    static GRIP_DRAG: std::cell::RefCell<Option<(String, i32)>> = const { std::cell::RefCell::new(None) };
    /// A text area of a library's own a press began in, while the button is held ([`phai_surface::own`]).
    static OWN_DRAG: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// The last press in a text area of a library's own: its id, where, when, and how many in a row (a
    /// second near and soon after chooses a word, a third the line).
    static OWN_CLICKS: std::cell::RefCell<Option<(String, i32, i32, std::time::Instant, u32)>> = const { std::cell::RefCell::new(None) };
    /// Shift and Ctrl held, as the window last heard ([`set_mods`]).
    static MODS: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
    /// A drag in a list while the button is held: a band, or a column's edge.
    static LIST_DRAG: std::cell::RefCell<Option<ListDrag>> = const { std::cell::RefCell::new(None) };
    /// A split container's bar held: its id, where the press was (x or y) and where the bar was.
    static SPLIT_DRAG: std::cell::RefCell<Option<(String, i32, i32)>> = const { std::cell::RefCell::new(None) };
    /// The last row clicked and when: a second click on it soon after opens it.
    static LAST_ROW: std::cell::RefCell<Option<(String, usize, std::time::Instant)>> = const { std::cell::RefCell::new(None) };
    /// The last text box clicked, where and when: a second click there soon after is its DoubleClick.
    static LAST_TEXT: std::cell::RefCell<Option<(String, i32, i32, std::time::Instant)>> = const { std::cell::RefCell::new(None) };
    /// What was typed into a list lately (finding a row by its name) and when.
    static TYPED: std::cell::RefCell<(String, Option<std::time::Instant>)> = const { std::cell::RefCell::new((String::new(), None)) };
}

/// A drag in a list.
#[derive(Debug, Clone)]
enum ListDrag {
    /// A band from (x, y), those chosen before kept (Ctrl).
    Band { id: String, from: (i32, i32), keep: std::collections::BTreeSet<usize> },
    /// Column `k`'s right edge, from x with the column `w` wide.
    Column { id: String, k: usize, x: i32, w: i32 },
    /// Row `row` held from (x, y), to be dragged onto a text area of a library's own (Studio's Toolbox onto its
    /// design surface): `moving` once it went further than [`ROW_DRAG_FROM`], `over` the control under it then.
    Row { id: String, row: usize, from: (i32, i32), moving: bool, over: Option<String> },
}

/// How far a row held must go before it is dragged (a click that shakes a little stays a click).
pub const ROW_DRAG_FROM: i32 = 5;

/// How long after a click a second one on the same row opens it, where the system cannot say
/// ([`crate::sys::double_click_time`] is the person's own, used by the rows).
pub const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(450);
/// How long letters typed into a list stay one name to find.
pub const TYPED_FOR: std::time::Duration = std::time::Duration::from_millis(900);

/// Shift and Ctrl as held now (the window's loop says, as it hears of them): a click with Ctrl
/// adds a row to those chosen, with Shift a run.
pub fn set_mods(shift: bool, ctrl: bool) {
    MODS.with(|m| m.set((shift, ctrl)));
}

/// Shift and Ctrl as held now.
pub fn mods() -> (bool, bool) {
    MODS.with(|m| m.get())
}

/// A key for the list with the keyboard (`id`): the arrows, Page Up and Down, Home and End move
/// the choice (with Shift, a run), Ctrl+A chooses all, letters find a row by its name. True when
/// the list took it; the program is told what changed.
fn list_key(prog: &mut dyn Program, area: Rect, id: &str, k: Key) -> bool {
    use phai_surface::ListKey as L;
    let form = *prog.form();
    let (shift, _) = mods();
    let lk = match k {
        Key::Up => L::Up,
        Key::Down => L::Down,
        Key::Left => L::Left,
        Key::Right => L::Right,
        Key::Home => L::Home,
        Key::End => L::End,
        Key::PageUp => L::PageUp,
        Key::PageDown => L::PageDown,
        Key::Ctrl('a', false) => L::All,
        Key::Char(c) if !c.is_control() => {
            // letters typed close together are one name; a pause starts again
            let typed = TYPED.with(|t| {
                let mut t = t.borrow_mut();
                if t.1.is_none_or(|at| at.elapsed() > TYPED_FOR) {
                    t.0.clear();
                }
                t.0.push(c);
                t.1 = Some(std::time::Instant::now());
                t.0.clone()
            });
            // spaces alone are not a name (Space is the program's: a page of the mail being read),
            // however fast they come; a space after letters is part of the name
            if typed.trim().is_empty() {
                TYPED.with(|t| t.borrow_mut().0.clear());
                return false;
            }
            let Some(l) = prog.live().lists.get(id) else { return false };
            let Some(i) = phai_surface::list::find(l, &typed) else { return true };
            let r = form.rect_live(area, prog.live(), id).unwrap_or(area);
            let l = prog.live_mut().lists.get_mut(id).expect("the list");
            l.click(i, false, false);
            phai_surface::list::keep_chosen_in_view(r, l);
            prog.chose(id, i);
            return true;
        }
        _ => return false,
    };
    let before = prog.live().lists.get(id).map(|l| (l.chosen, l.marked.clone()));
    if !form.list_key(area, prog.live_mut(), id, lk, shift) {
        return false;
    }
    let after = prog.live().lists.get(id).map(|l| (l.chosen, l.marked.clone()));
    if after != before {
        match after {
            Some((Some(i), m)) if m.is_empty() => prog.chose(id, i),
            _ => prog.selection(id),
        }
    }
    true
}

/// Shift+F10 or the keyboard's menu key (≣), as on Windows (the owner, 2026-12-15: "อยากได้ shortcut หรือ
/// กดปุ่มต่างๆ เหมือน windows เลย"): the right button's menu where the keyboard is, not where the mouse
/// is: on the chosen row of a list that has the keyboard (its lower left corner), else on the control
/// that has it, else the window's top left. True when the program showed one.
pub fn context_key(prog: &mut dyn Program, area: Rect) -> bool {
    // a program with its own caret (a document) says where its keyboard is
    if prog.context_at_caret() {
        return true;
    }
    let form = *prog.form();
    let focus = prog.live().focus.clone();
    let at = focus.as_deref().and_then(|id| {
        let r = form.rect_live(area, prog.live(), id)?;
        let row = prog.live().lists.get(id).and_then(|l| {
            let i = l.chosen?;
            let g = phai_surface::list::geo(r, l);
            Some(g.cell(l.top, i))
        });
        Some(match row {
            Some(c) if c.w > 0 && r.contains(c.x, c.y) => (c.x + 12, c.bottom()),
            _ => (r.x + 12, r.y + 12.min(r.h)),
        })
    });
    let (x, y) = at.unwrap_or((area.x + 12, area.y + 12));
    prog.context(focus.as_deref(), x, y)
}

/// A key as Windows names it for a text area of a library's own ([`phai_surface::own::OwnKey`]): its
/// virtual-key code, Ctrl and Shift (Shift with a move or Enter as held now, [`mods`]). None: a letter, typed.
pub fn own_key_of(k: Key) -> Option<phai_surface::own::OwnKey> {
    let (shift, ctrl) = mods();
    let ctrl_vk = |c: char| -> u16 {
        match c {
            'a'..='z' => c.to_ascii_uppercase() as u16,
            '0'..='9' | 'A'..='Z' => c as u16,
            ' ' => 0x20,
            '\t' => 0x09,
            '/' => 0xBF,
            '.' => 0xBE,
            ',' => 0xBC,
            '=' | '+' => 0xBB,
            '-' => 0xBD,
            '[' => 0xDB,
            ']' => 0xDD,
            ';' => 0xBA,
            _ => 0,
        }
    };
    let (vk, ctrl, shift) = match k {
        Key::Char(_) => return None,
        Key::Enter => (0x0D, ctrl, shift),
        Key::Backspace => (0x08, ctrl, shift),
        Key::Delete => (0x2E, ctrl, shift),
        Key::Escape => (0x1B, false, false),
        Key::Tab => (0x09, false, false),
        Key::BackTab => (0x09, false, true),
        Key::Left => (0x25, ctrl, shift),
        Key::Right => (0x27, ctrl, shift),
        Key::Up => (0x26, ctrl, shift),
        Key::Down => (0x28, ctrl, shift),
        Key::Home => (0x24, ctrl, shift),
        Key::End => (0x23, ctrl, shift),
        Key::PageUp => (0x21, ctrl, shift),
        Key::PageDown => (0x22, ctrl, shift),
        Key::Ctrl(c, shift) => (ctrl_vk(c), true, shift),
        Key::F(n) => (0x6F + n as u16, false, shift),
        Key::CtrlF(n, shift) => (0x6F + n as u16, true, shift),
    };
    Some(phai_surface::own::OwnKey { vk, ctrl, shift, alt: false })
}

/// A key for the text area of a library's own `id` (in `r`): what it did told to the program (`typed`), its
/// words copied to the clipboard or the clipboard's given to it. True when it took the key.
#[allow(clippy::too_many_arguments)]
fn own_key(prog: &mut dyn Program, s: &mut dyn Painter, r: Rect, id: &str, o: &phai_surface::own::Owned, k: Key, clip: Option<(&dyn Fn() -> Option<String>, &dyn Fn(&str))>) -> bool {
    let mut did = match (k, own_key_of(k)) {
        (Key::Char(c), _) => o.lock().type_text(s, r, c.encode_utf8(&mut [0; 4])),
        (_, Some(ok)) => o.lock().key(s, r, ok),
        _ => return false,
    };
    if let Some(words) = did.copy.take() {
        if let Some((_, set)) = clip {
            set(&words);
        }
    }
    if did.paste {
        if let Some(words) = clip.and_then(|(get, _)| get()) {
            let more = o.lock().paste(&words.replace("\r\n", "\n"));
            did.changed |= more.changed;
        }
    }
    if did.changed {
        prog.typed(id);
    }
    did.took
}

/// The words of row `row` of list `id` (what a drop of it is told), empty when it is gone.
fn row_words(live: &Live, id: &str, row: usize) -> String {
    live.lists.get(id).and_then(|l| l.rows.get(row)).map(|r| r.words.clone()).unwrap_or_default()
}

/// A list's row held and the pointer moved: once it has gone [`ROW_DRAG_FROM`], a text area of a library's own under
/// the pointer is told where it would land (`drop_over`), the one it left that it left (`drop_left`); the list keeps
/// its row chosen meanwhile.
#[allow(clippy::too_many_arguments)]
fn row_dragged(prog: &mut dyn Program, s: &mut dyn Painter, area: Rect, (x, y): (i32, i32), id: String, row: usize, from: (i32, i32), moving: bool, over: Option<String>) -> bool {
    let moving = moving || (x - from.0).abs() > ROW_DRAG_FROM || (y - from.1).abs() > ROW_DRAG_FROM;
    if !moving {
        return false;
    }
    let form = *prog.form();
    let under = form.owned_at(area, prog.live(), x, y).map(|(oid, r, o)| (oid.to_string(), r, o));
    let mut dirty = false;
    if let Some(was) = over.as_ref().filter(|w| under.as_ref().is_none_or(|(u, _, _)| u != *w)) {
        if let Some(o) = prog.live().owned.get(was).cloned() {
            o.lock().drop_left();
            dirty = true;
        }
    }
    let words = row_words(prog.live(), &id, row);
    if let Some((_, r, o)) = &under {
        dirty |= o.lock().drop_over(s, *r, x, y, &words);
    }
    let over = under.map(|(u, _, _)| u);
    LIST_DRAG.with(|d| *d.borrow_mut() = Some(ListDrag::Row { id, row, from, moving, over }));
    dirty
}

/// The pointer moved, with the window's painter at hand: a text area of a library's own held (a drag
/// choosing its words) follows it first; then as [`moved`].
pub fn moved_with(prog: &mut dyn Program, s: &mut dyn Painter, area: Rect, x: i32, y: i32) -> bool {
    if let Some(ListDrag::Row { id, row, from, moving, over }) = LIST_DRAG.with(|d| d.borrow().clone()) {
        return row_dragged(prog, s, area, (x, y), id, row, from, moving, over);
    }
    if let Some(id) = OWN_DRAG.with(|d| d.borrow().clone()) {
        let form = *prog.form();
        match form.owned_rect(area, prog.live(), &id) {
            Some((r, o)) => {
                let did = o.lock().drag(s, r, x, y);
                // what a drag changes, its program hears (Studio's design surface: a control moved)
                if did.changed {
                    prog.typed(&id);
                }
                return did.took | moved(prog, area, x, y);
            }
            None => {
                OWN_DRAG.with(|d| d.borrow_mut().take());
            }
        }
    }
    let form = *prog.form();
    let over = if prog.live().owned.is_empty() { None } else { form.owned_at(area, prog.live(), x, y) };
    let lit = over.is_some_and(|(_, r, o)| o.lock().hover(s, r, x, y));
    lit | moved(prog, area, x, y)
}

/// A key for the form first (phai-app's own keys after a dialog's and a menu's): Tab and
/// Shift+Tab from box to box, Ctrl+C / X / V with the clipboard (`clip`: read and write it; none:
/// those keys are the program's), the text box, list or document with the keyboard. True when the
/// form took it; the program is told what changed (`typed`, `chose`). False: the program's key.
pub fn form_key(prog: &mut dyn Program, s: &mut dyn Painter, area: Rect, k: Key, clip: Option<(&dyn Fn() -> Option<String>, &dyn Fn(&str))>) -> bool {
    let form = *prog.form();
    // a text area of a library's own with the keyboard (a code editor): its program's KeyDown first, then
    // every key its own - Tab too (it indents), Ctrl+C / X / V through the clipboard
    if let Some(id) = prog.live().focus.clone().filter(|f| prog.live().owned.contains_key(f)) {
        if let Some((r, o)) = form.owned_rect(area, prog.live(), &id) {
            if prog.key_down(&id, k, false) {
                return true;
            }
            return own_key(prog, s, r, &id, &o, k, clip);
        }
    }
    if matches!(k, Key::Tab | Key::BackTab) && form.tab(prog.live_mut(), k == Key::BackTab) {
        // a form that scrolls: the place with the keyboard brought into the window
        form.show_focus(area, prog.live_mut());
        return true;
    }
    // an open combo's list: Escape closes it
    if k == Key::Escape && prog.live_mut().close_combos() {
        return true;
    }
    let focus = prog.live().focus.clone();
    // the control with the keyboard hears the key first (its KeyDown), and may keep it (Tab moves on before it, as
    // a dialog's controls are passed on Windows)
    if let Some(id) = focus.as_deref() {
        if prog.key_down(id, k, false) {
            return true;
        }
    }
    // a card with the keyboard (a panel the program hears a Click of): Space clicks it, an arrow chooses the card
    // beside it (clicked, the keyboard with it; past the last the first, as round choices go), as on Windows
    if let Some(at) = focus.as_deref().and_then(|f| form.get(f)).filter(|c| c.kind == phai_surface::Kind::Panel && !c.on_click.is_empty()) {
        let step: i32 = match k {
            Key::Char(' ') => 0,
            Key::Left | Key::Up => -1,
            Key::Right | Key::Down => 1,
            _ => return false,
        };
        let live = prog.live();
        let mut cards: Vec<&'static phai_surface::Control<'static>> = form.controls.iter().filter(|c| c.kind == phai_surface::Kind::Panel && !c.on_click.is_empty() && !live.hidden.contains(c.id) && !live.off.contains(c.id)).collect();
        // read by rows (tops within a few pixels are one row), then left to right
        cards.sort_by_key(|c| (c.bounds[1] / 8, c.bounds[0]));
        let Some(i) = cards.iter().position(|c| c.id == at.id) else { return false };
        let to = cards[(i as i32 + step).rem_euclid(cards.len() as i32) as usize];
        prog.live_mut().focus = Some(to.id.to_string());
        prog.clicked(to);
        return true;
    }
    // an editable combo with the keyboard (Windows' DropDown): letters, Backspace and Ctrl+V change the words in its
    // box (its TextChanged), Enter makes them its choice (`on_change`), as a choice from its list does
    if let Some(c) = focus.as_deref().and_then(|f| form.get(f)).filter(|c| c.kind == phai_surface::Kind::Combo && prog.live().combos.get(c.id).is_some_and(|b| b.editable)) {
        let pasted = match k {
            Key::Ctrl('v', false) => clip.and_then(|(get, _)| get()).map(|w| w.lines().next().unwrap_or_default().to_string()),
            _ => None,
        };
        let open = prog.live().combos.get(c.id).is_some_and(|b| b.open);
        let typed: Option<Box<dyn FnOnce(&mut String)>> = match k {
            Key::Char(ch) if !ch.is_control() => Some(Box::new(move |w: &mut String| w.push(ch))),
            Key::Backspace => Some(Box::new(|w: &mut String| {
                w.pop();
            })),
            Key::Ctrl('v', false) => pasted.map(|p| Box::new(move |w: &mut String| w.push_str(&p)) as Box<dyn FnOnce(&mut String)>),
            _ => None,
        };
        if let Some(f) = typed {
            let cb = prog.live_mut().combos.entry(c.id.to_string()).or_default();
            if cb.items.is_empty() {
                cb.items = phai_surface::designed_items(c);
            }
            let before = cb.shown_words().map(str::to_string);
            cb.type_words(f);
            if cb.shown_words().map(str::to_string) != before {
                prog.typed(c.id);
            }
            return true;
        }
        if k == Key::Enter && !open {
            prog.clicked(c);
            return true;
        }
    }
    // a combo with the keyboard: a new choice calls its method (`on_change` in the form)
    if let Some(id) = focus.as_deref().filter(|f| form.get(f).is_some_and(|c| c.kind == phai_surface::Kind::Combo)) {
        let Some(ek) = edit_key(k) else { return false };
        let before = prog.live().combos.get(id).cloned();
        if let Some((c, _)) = form.combo_key(prog.live_mut(), ek) {
            prog.clicked(c);
            return true;
        }
        return prog.live().combos.get(id) != before.as_ref();
    }
    // a list with the keyboard: its own keys (Shift and the arrows, Page Up and Down, a name typed)
    if let Some(id) = focus.as_deref().filter(|f| form.get(f).is_some_and(|c| c.kind == phai_surface::Kind::List)) {
        return list_key(prog, area, id, k);
    }
    // a text box with the keyboard: Ctrl+Z a step back, Ctrl+Y or Ctrl+Shift+Z forward again
    if let Some(id) = focus.as_deref().filter(|f| undoable(&form, f)) {
        let back = match k {
            Key::Ctrl('z', false) => Some(true),
            Key::Ctrl('y', false) | Key::Ctrl('z', true) => Some(false),
            _ => None,
        };
        if let Some(back) = back {
            if undo_redo(prog.live_mut(), id, back) {
                prog.typed(id);
            }
            return true;
        }
    }
    let text_before = focus.as_ref().and_then(|f| prog.live().edits.get(f).map(|e| e.text.clone()));
    // a box not typed in yet is empty (the key makes it)
    let edit_before = focus.as_deref().filter(|f| undoable(&form, f)).map(|f| prog.live().edits.get(f).cloned().unwrap_or_default());
    let chosen_before = focus.as_ref().and_then(|f| prog.live().lists.get(f).map(|l| l.chosen));
    let took = clip.is_some_and(|(get, set)| clipboard_key(&form, s, area, prog.live_mut(), k, get, set)) || edit_key(k).is_some_and(|ek| form.type_key(s, area, prog.live_mut(), ek));
    if !took {
        return false;
    }
    let id = prog.live().focus.clone().unwrap_or_default();
    // kept for undo: what the key did to the box (letters typed one after another are one step)
    if let (Some(before), true) = (edit_before.as_ref(), focus.as_deref() == Some(id.as_str())) {
        if let Some(after) = prog.live().edits.get(&id).cloned() {
            use phai_surface::undo::Change;
            let chosen = before.selection().is_some();
            let change = match k {
                Key::Char(c) if !chosen => Change::Typing(c.is_whitespace()),
                Key::Backspace | Key::Delete if !chosen => Change::Deleting,
                _ if before.text == after.text => Change::Moved,
                _ => Change::Other,
            };
            prog.live_mut().edit_history.entry(id.clone()).or_default().record(before, &after, change, std::time::Instant::now());
        }
    }
    if prog.live().edits.get(&id).map(|e| &e.text) != text_before.as_ref() {
        prog.typed(&id);
    }
    if let Some(Some(i)) = prog.live().lists.get(&id).map(|l| l.chosen) {
        if chosen_before != Some(Some(i)) {
            prog.chose(&id, i);
        }
    }
    true
}

/// Whether box `id` keeps steps to undo: a text box or area that can be changed (not `readonly`).
fn undoable(form: &Form, id: &str) -> bool {
    form.get(id).is_some_and(|c| matches!(c.kind, phai_surface::Kind::Edit | phai_surface::Kind::Text) && !c.is("readonly"))
}

/// Text box `id` a step back (`back`) or forward again: true when its words changed.
pub fn undo_redo(live: &mut Live, id: &str, back: bool) -> bool {
    let Some(e) = live.edits.get_mut(id) else { return false };
    let h = live.edit_history.entry(id.to_string()).or_default();
    if back { h.undo(e) } else { h.redo(e) }
}

/// The ids of the rows phai-app puts in a text box's right-click menu.
pub const TEXT_MENU: &str = "phai-text:";

/// What the clipboard holds as words now (None: nothing, or not on this system yet).
fn clipboard_words() -> Option<String> {
    #[cfg(windows)]
    {
        win::clipboard_text().filter(|t| !t.is_empty())
    }
    #[cfg(not(windows))]
    {
        // Phai Desktop's (wlclip): whether there are words, read only when pasted
        CLIP_WORDS.with(|c| c.get()).then(String::new)
    }
}

#[cfg(not(windows))]
thread_local! {
    /// Whether the system's clipboard holds words now (the Wayland loop keeps it).
    static CLIP_WORDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A text box's menu rows waiting to be done as their keys, with the clipboard, by the loop.
    static KEYS_LATER: std::cell::RefCell<Vec<Key>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The rows of text box `id`'s right-click menu, as Windows' Edit menu: each off when it can do
/// nothing (nothing chosen, a password's letters, an empty clipboard).
pub fn text_menu_items(form: &Form, live: &Live, id: &str, clipboard: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let w = |th: &str, en: &str| if live.english() { en.to_string() } else { th.to_string() };
    let e = live.edits.get(id);
    let chosen = e.and_then(|e| e.selection()).is_some();
    let any = e.is_some_and(|e| !e.text.is_empty());
    let mut focused = live.clone();
    focused.focus = Some(id.to_string());
    let copyable = form.copy_words(&focused).is_some();
    let row = |what: &str, th: &str, en: &str, icon: &str, keys: &str, off: bool| MenuItem::new(&format!("{TEXT_MENU}{what}"), &w(th, en)).icon(icon).keys(keys).off(off);
    let h = live.edit_history.get(id);
    let can = |back: bool| e.zip(h).is_some_and(|(e, h)| if back { h.can_undo(e) } else { h.can_redo(e) });
    let mut rows = Vec::new();
    // a box that keeps no steps (readonly) has no undo rows, as Windows' own read-only box
    if undoable(form, id) {
        rows.push(row("undo", "เลิกทำ", "Undo", "", "Ctrl+Z", !can(true)));
        rows.push(row("redo", "ทำซ้ำ", "Redo", "", "Ctrl+Y", !can(false)));
        rows.push(MenuItem::line());
    }
    rows.extend([
        row("cut", "ตัด", "Cut", "cut", "Ctrl+X", !copyable),
        row("copy", "คัดลอก", "Copy", "copy", "Ctrl+C", !copyable),
        row("paste", "วาง", "Paste", "paste", "Ctrl+V", !clipboard),
        row("delete", "ลบ", "Delete", "delete", "Del", !chosen),
        MenuItem::line(),
        row("select_all", "เลือกทั้งหมด", "Select all", "", "Ctrl+A", !any),
    ]);
    rows
}

/// Opens text box `id`'s right-click menu with its top left at (x, y).
fn open_text_menu(prog: &mut dyn Program, id: &str, x: i32, y: i32) {
    let form = *prog.form();
    let mut items = text_menu_items(&form, prog.live(), id, clipboard_words().is_some());
    prog.text_menu(id, &mut items);
    let mut m = phai_surface::Menu::new(items, x + 220, y);
    m.width = 220;
    prog.live_mut().menu = Some(m);
}

/// The key a row of [`TEXT_MENU`] is (the text box does it as that key, the clipboard with it).
pub fn text_menu_key(id: &str) -> Option<Key> {
    Some(match id.strip_prefix(TEXT_MENU)? {
        "undo" => Key::Ctrl('z', false),
        "redo" => Key::Ctrl('y', false),
        "cut" => Key::Ctrl('x', false),
        "copy" => Key::Ctrl('c', false),
        "paste" => Key::Ctrl('v', false),
        "delete" => Key::Delete,
        "select_all" => Key::Ctrl('a', false),
        _ => return None,
    })
}

/// A chosen menu row: phai-app's own text box rows done as their keys (on Windows, through the
/// window's own key path so the clipboard is the system's), any other row the program's.
fn menu_chosen(prog: &mut dyn Program, id: &str) {
    match text_menu_key(id) {
        #[cfg(windows)]
        Some(k) => win::key_later(k),
        #[cfg(not(windows))]
        Some(k) => KEYS_LATER.with(|q| {
            let mut q = q.borrow_mut();
            if q.len() < 16 {
                q.push(k);
            }
        }),
        None => prog.menu(id),
    }
}

/// A toolbar row's » clicked: the buttons of its row that do not fit the window now ([`Form::folded_tools`]) in a
/// menu under it, each by its words (its tip); a row chosen is that button clicked.
fn open_more_menu(prog: &mut dyn Program, area: Rect, more: &Control<'static>) {
    let form = *prog.form();
    let live = prog.live();
    let rows: Vec<phai_surface::MenuItem> = form
        .folded_tools(area, live, more.id)
        .into_iter()
        .map(|c| {
            let words = live.tooltips.get(c.id).cloned().filter(|w| !w.is_empty()).unwrap_or_else(|| c.text.to_string());
            phai_surface::MenuItem::new(c.id, &words).off(live.off.contains(c.id)).checked(live.checked.contains(c.id))
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    let r = form.rect_live(area, live, more.id).unwrap_or(Rect::new(area.right() - 24, area.y, 20, 30));
    // its top-right corner under the »'s, so it stays in the window at its right edge
    let menu = phai_surface::Menu::new(rows, r.right(), r.bottom() + 2);
    prog.live_mut().menu = Some(menu);
}

/// Opens the menu bar's menu `name` under its title's place `title` (nothing when the program has
/// no such menu).
fn open_bar_menu(prog: &mut dyn Program, name: &str, title: Rect) {
    if let Some(items) = prog.menu_named(name) {
        prog.live_mut().menu = Some(phai_surface::Menu::from_bar(items, name, title));
    }
}

/// How a key is written in a menu's row (`Ctrl+Shift+N`, `F5`, `Shift+F4`, `Ctrl+Enter`), if it is one a row
/// may have: so every shortcut of a program is a row of its form, none in its code (the owner, 2026-12-15:
/// one standard for every program). Enter alone is never one (it types).
pub fn key_words(k: Key) -> Option<String> {
    let (shift_held, ctrl_held) = mods();
    match k {
        Key::Ctrl(' ', shift) => Some(format!("Ctrl+{}Space", if shift { "Shift+" } else { "" })),
        // Ctrl+Tab and Ctrl+Shift+Tab: a browser's next and last tab (phai-browser's keys menu)
        Key::Ctrl('\t', shift) => Some(format!("Ctrl+{}Tab", if shift { "Shift+" } else { "" })),
        Key::Ctrl(c, shift) => Some(format!("Ctrl+{}{}", if shift { "Shift+" } else { "" }, c.to_ascii_uppercase())),
        Key::F(n) if shift_held => Some(format!("Shift+F{n}")),
        Key::F(n) => Some(format!("F{n}")),
        Key::Enter => match (shift_held, ctrl_held) {
            (true, true) => Some("Ctrl+Shift+Enter".into()),
            (false, true) => Some("Ctrl+Enter".into()),
            (true, false) => Some("Shift+Enter".into()),
            (false, false) => None,
        },
        Key::CtrlF(n, shift) => Some(format!("Ctrl+{}F{n}", if shift { "Shift+" } else { "" })),
        _ => None,
    }
}

/// How Alt with a key is written in a menu's row: Ctrl, Alt, Shift in that order (`Ctrl+Alt+1`,
/// `Alt+Shift+Up`), as Word's lists write them. None for Alt alone.
pub fn alt_words(a: Alt) -> Option<String> {
    let Alt::With(k, ctrl, shift) = a else { return None };
    let name = match k {
        Key::Char(' ') => "Space".to_string(),
        Key::Char(c) => c.to_ascii_uppercase().to_string(),
        Key::F(n) => format!("F{n}"),
        Key::Enter => "Enter".into(),
        Key::Backspace => "Backspace".into(),
        Key::Delete => "Delete".into(),
        Key::Escape => "Esc".into(),
        Key::Tab | Key::BackTab => "Tab".into(),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::Ctrl(..) | Key::CtrlF(..) => return None,
    };
    Some(format!("{}Alt+{}{name}", if ctrl { "Ctrl+" } else { "" }, if shift { "Shift+" } else { "" }))
}

/// Alt, alone or with a key ([`Alt`]): KeyTips first (Alt alone shows or hides them, Alt with a tab's
/// letter shows that tab's: [`keytip_key`]), then a menu bar's row with its shortcut (`Ctrl+Alt+1`),
/// else the program's ([`Program::alt`]). True when something took it (the window is drawn again).
pub fn alt_key(prog: &mut dyn Program, s: &mut dyn Painter, area: Rect, a: Alt) -> bool {
    if prog.keytips() {
        let form = *prog.form();
        let shown = form.ribbon_tips_shown(prog.live());
        match a {
            Alt::Alone if shown => {
                form.hide_ribbon_tips(prog.live_mut());
                return true;
            }
            Alt::Alone => {
                if form.show_ribbon_tips(s, area, prog.live_mut(), None) {
                    return true;
                }
            }
            Alt::With(Key::Char(c), false, false) if c.is_ascii_alphanumeric() && !shown => {
                if form.show_ribbon_tips(s, area, prog.live_mut(), Some(c)) {
                    return true;
                }
            }
            Alt::With(..) if shown => form.hide_ribbon_tips(prog.live_mut()),
            Alt::With(..) => {}
        }
    }
    if let Some(words) = alt_words(a) {
        if menu_shortcut_words(prog, &words) {
            return true;
        }
    }
    prog.alt(a);
    true
}

/// KeyTips on the form's ribbon (Word's), for a program that takes them ([`Program::keytips`]): F10
/// shows them, and again puts them away (Alt alone does the same through [`alt_key`]); while shown, a letter (by its key's place: [`key_place`], so Thai
/// typed works) narrows or chooses, Escape goes back a level, and what is chosen is told the program as
/// a click on it would be ([`Program::ribbon`]); any other key puts them away and goes on. True when the
/// key was theirs.
pub fn keytip_key(prog: &mut dyn Program, s: &mut dyn Painter, area: Rect, k: Key) -> bool {
    use phai_surface::TipKey;
    if !prog.keytips() {
        return false;
    }
    let form = *prog.form();
    let shown = form.ribbon_tips_shown(prog.live());
    if k == Key::F(10) && !mods().0 {
        if shown {
            form.hide_ribbon_tips(prog.live_mut());
            return true;
        }
        return form.show_ribbon_tips(s, area, prog.live_mut(), None);
    }
    if !shown {
        return false;
    }
    let tk = match k {
        Key::Escape => TipKey::Back,
        Key::Char(c) => match key_place().or_else(|| place_of(c)).filter(|p| p.is_ascii_alphanumeric()) {
            Some(p) => TipKey::Letter(p),
            None => TipKey::Other,
        },
        _ => TipKey::Other,
    };
    match form.ribbon_tip_key(s, area, prog.live_mut(), tk) {
        None => false,
        Some(phai_surface::RibbonPress::Shown) => true,
        Some(p) => {
            prog.ribbon(p);
            true
        }
    }
}

/// A key that is a shortcut of a row of the menu bar's menus (Ctrl+S: บันทึก): the program told
/// that row's id, as if it were chosen. True when it was one.
pub fn menu_shortcut(prog: &mut dyn Program, k: Key) -> bool {
    let Some(words) = key_words(k) else { return false };
    menu_shortcut_words(prog, &words)
}

/// The menu bar's row whose shortcut is written `words` (`Ctrl+Alt+1`), in its menus within menus too:
/// the program told its id. True when there was one; a greyed row takes the key and does nothing, as
/// Windows' menus do.
pub fn menu_shortcut_words(prog: &mut dyn Program, words: &str) -> bool {
    fn find(items: Vec<phai_surface::MenuItem>, words: &str, depth: u8) -> Option<phai_surface::MenuItem> {
        let mut subs = Vec::new();
        for i in items {
            if !i.id.is_empty() && i.keys.eq_ignore_ascii_case(words) {
                return Some(i);
            }
            if !i.sub.is_empty() {
                subs.push(i.sub);
            }
        }
        // menus within menus a few deep (a menu that holds itself, made by a program, stops)
        (depth < 8).then(|| subs.into_iter().find_map(|s| find(s, words, depth + 1))).flatten()
    }
    let form = *prog.form();
    for name in form.bar_menus(prog.live()) {
        if let Some(item) = prog.menu_named(&name).and_then(|items| find(items, words, 0)) {
            if !item.off {
                prog.menu(&item.id);
            }
            return true;
        }
    }
    false
}

/// The pointer moved to (x, y): a drag in a document goes on (the program told where), then the
/// program hears of the move. True when the window should be drawn again.
pub fn moved(prog: &mut dyn Program, area: Rect, x: i32, y: i32) -> bool {
    let mut dirty = ribbon_tip_wait(prog, area, x, y);
    // a document's scroll bar held: its view follows the pointer; scrolling by itself: its speed follows it
    {
        let form = *prog.form();
        if form.drag_doc_bar(area, prog.live_mut(), y) || form.drag_form_bar(area, prog.live_mut(), y) {
            return true;
        }
        dirty |= form.doc_auto_pointer(prog.live_mut(), y);
    }
    // the light on the form's glass follows the pointer (glass.js's tilt): a frosted card's rim
    // turns with it - eased, and drawn again only when it moved enough, only over a grove
    if phai_surface::window_grove(prog.live()).is_some() && area.w > 0 && area.h > 0 {
        let want = [(((x - area.x) as f32 / area.w as f32 - 0.5) * 1.6).clamp(-1.0, 1.0), (((y - area.y) as f32 / area.h as f32 - 0.5) * 1.6).clamp(-1.0, 1.0)];
        let t = prog.live().tilt;
        let next = [t[0] + (want[0] - t[0]) * 0.35, t[1] + (want[1] - t[1]) * 0.35];
        if (next[0] - t[0]).abs() > 0.02 || (next[1] - t[1]).abs() > 0.02 {
            prog.live_mut().tilt = next;
            dirty = true;
        }
    }
    // a menu bar's menu open: the pointer on another title opens that one, as a menu bar does
    let open = prog.live().menu.as_ref().map(|m| m.from.clone()).filter(|f| !f.is_empty());
    if let Some(open) = open {
        let form = *prog.form();
        if let Some((_, _, name, title)) = form.bar_hit(area, prog.live(), x, y) {
            if name != open {
                open_bar_menu(prog, &name, title);
                dirty = true;
            }
        }
    }
    // a chip held: dragged along its row once it has moved a little (the pointer still told to the
    // program, which may keep the row shown while the pointer is on it)
    if let Some(mut d) = prog.live_mut().chip_drag.take() {
        let changed = match prog.live().chips.get(&d.id) {
            Some(list) => d.moved(list, x, y),
            None => false,
        };
        prog.live_mut().chip_drag = Some(d);
        return prog.pointer(Pointer::Move(x, y)) | changed;
    }
    if let Some((id, from, d0)) = SPLIT_DRAG.with(|d| d.borrow().clone()) {
        // the bar follows the pointer; the controls in its panes are laid out again as it goes
        let form = *prog.form();
        if let Some(r) = form.rect_live(area, prog.live(), &id) {
            if let Some(s) = prog.live_mut().splits.get_mut(&id) {
                let at = if s.vertical { x } else { y };
                let d = phai_surface::split::dragged(r, s, from, d0, at);
                s.move_to(d, if s.vertical { r.w } else { r.h });
            }
        }
        return true;
    }
    if let Some(drag) = LIST_DRAG.with(|d| d.borrow().clone()) {
        let form = *prog.form();
        match drag {
            ListDrag::Band { id, from, keep } => {
                form.band_list(area, prog.live_mut(), &id, from, Some((x, y)), &keep);
                prog.selection(&id);
            }
            ListDrag::Column { id, k, x: x0, w } => {
                if let Some(c) = prog.live_mut().lists.get_mut(&id).and_then(|l| l.columns.get_mut(k)) {
                    c.width = (w + x - x0).clamp(40, 2000);
                }
            }
            // a row held (its drag needs the painter: moved_with): the list keeps its choice meanwhile
            ListDrag::Row { .. } => {}
        }
        return true;
    }
    if let Some(id) = DRAGGING.with(|d| d.borrow().clone()) {
        let form = *prog.form();
        if let (Some(r), Some(doc)) = (form.rect_live(area, prog.live(), &id), prog.live().docs.get(&id)) {
            let at = doc.nearest(r, x, y);
            prog.doc(&id, at, true);
            dirty = true;
        }
    }
    // the row under the pointer in each list (its tools shown there); off the window (-1, -1): none
    let form = *prog.form();
    dirty |= form.hover_list(area, prog.live_mut(), x, y);
    dirty | prog.pointer(Pointer::Move(x, y))
}

/// The wheel at (x, y), `dy` pixels down (48 a notch): a list or document under the pointer
/// scrolls (Ctrl: a document zooms, round the pointer); else the program hears of it.
pub fn wheel(prog: &mut dyn Program, area: Rect, x: i32, y: i32, dx: f32, dy: f32, ctrl: bool) -> bool {
    wheel_with(prog, &mut Measuring, area, x, y, dx, dy, ctrl)
}

/// The same, measuring words with `s` (the window's painter, its fonts): a text area under the
/// pointer scrolls as its lines are drawn, never stopping short of its last line.
#[allow(clippy::too_many_arguments)]
pub fn wheel_with(prog: &mut dyn Program, s: &mut dyn Painter, area: Rect, x: i32, y: i32, dx: f32, dy: f32, ctrl: bool) -> bool {
    // an open dialog: its list under the pointer scrolls; nothing behind it does (it is modal)
    if prog.live().dialog.is_some() {
        let notches = ((dy / 48.0).round() as i32).clamp(-20, 20);
        let notches = if notches == 0 { dy.signum() as i32 } else { notches };
        if let Some(d) = prog.live_mut().dialog.as_mut() {
            return d.wheel(&mut Measuring, area, x, y, notches);
        }
    }
    let form = *prog.form();
    if dy != 0.0 {
        if ctrl {
            if let Some((c, r)) = form.doc_box(area, prog.live(), x, y) {
                let d = prog.live_mut().docs.entry(c.id.to_string()).or_default();
                let z = d.zoom * if dy < 0.0 { 1.1 } else { 1.0 / 1.1 };
                d.zoom_to(r, z, y);
                return true;
            }
        }
        let notches = ((dy / 48.0).round() as i32).clamp(-20, 20);
        let notches = if notches == 0 { dy.signum() as i32 } else { notches };
        // Ctrl over a sheet (a grid): its zoom, ten per cent a notch; the program reads
        // `live.grids[id].zoom` when it is told of the wheel below.
        if ctrl && form.zoom_grid(area, prog.live_mut(), x, y, notches) {
            prog.pointer(Pointer::Wheel(x, y, dx, dy));
            return true;
        }
        // Ctrl over a text box its program zooms (สารไผ่'s reading pane, Outlook's): ten per cent a
        // notch; the program reads `live.zoom[id]` when it is told of the wheel below
        if ctrl && form.zoom_text(area, prog.live_mut(), x, y, notches) {
            prog.pointer(Pointer::Wheel(x, y, dx, dy));
            return true;
        }
        // a text area of a library's own: its own wheel (Ctrl: its words larger or smaller)
        if let Some((_, r, o)) = form.owned_at(area, prog.live(), x, y) {
            return o.lock().wheel(r, notches, ctrl).took;
        }
        if form.scroll(area, prog.live_mut(), x, y, notches) {
            return true;
        }
        // a text area under the pointer (a mail being read): three lines a notch, the caret staying;
        // the program is told, as it reads where the words are when it paints
        if form.scroll_text(s, area, prog.live_mut(), x, y, notches) {
            prog.pointer(Pointer::Wheel(x, y, dx, dy));
            return true;
        }
        // nothing under the pointer scrolled: the form, when it scrolls (as a web page)
        if !ctrl && form.scroll_form(area, prog.live_mut(), notches) {
            return true;
        }
    }
    // sideways (a touchpad, a wheel tilted): a text area whose lines do not wrap moves along them
    if dx != 0.0 && !ctrl && form.scroll_text_sideways(s, area, prog.live_mut(), x, y, dx) {
        prog.pointer(Pointer::Wheel(x, y, dx, dy));
        return true;
    }
    prog.pointer(Pointer::Wheel(x, y, dx, dy))
}

/// A folder of the person's own, found on the machine the program runs on ([`Order::PickFilesIn`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    /// Their documents: `เอกสาร` or `Documents` in their home, else the home itself.
    Documents,
}

impl Folder {
    /// Where it is here (None: no home to find it in).
    pub fn path(self) -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from)?;
        match self {
            Folder::Documents => Some(["เอกสาร", "Documents"].iter().map(|n| home.join(n)).find(|d| d.is_dir()).unwrap_or(home)),
        }
    }
}

/// What a program asks of its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Full screen, or back from it.
    Fullscreen,
    Minimize,
    /// Closed, as by its close button (the program is told [`Program::closing`]).
    Close,
    /// The system's file picker, one file or many: the answer comes to [`Program::files_chosen`].
    PickFiles { many: bool },
    /// The same, opened in a folder of the person's own ([`Folder`]: Backstage > เปิด > เครื่องนี้ opens เอกสาร); a
    /// folder that is not there: where the picker would open by itself.
    PickFilesIn { many: bool, at: Folder },
    /// The pages given to [`print_later`] printed, through the system's Print dialog.
    Print,
}

/// The types the next file picker offers, each (words, patterns: `*.docx;*.docp`), the first chosen; ทุกไฟล์ is
/// always offered last. Set before [`Order::PickFiles`] (Order is Copy: it cannot carry them); taken by it.
static PICK_KINDS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// The next file picker's types ([`PICK_KINDS`]): give them, then return [`Order::PickFiles`].
pub fn pick_kinds_later(kinds: &[(&str, &str)]) {
    *PICK_KINDS.lock().unwrap_or_else(|e| e.into_inner()) = kinds.iter().map(|(w, p)| (w.to_string(), p.to_string())).collect();
}

/// The types waiting for the file picker, taken (none: every file).
pub fn take_pick_kinds() -> Vec<(String, String)> {
    std::mem::take(&mut *PICK_KINDS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The file picker's filter as Windows reads it: each type's words and patterns, then ทุกไฟล์, each ended by a
/// nought and the whole by two. A pattern with a nought or nothing in it is left out.
pub fn pick_filter(kinds: &[(String, String)]) -> String {
    let mut s = String::new();
    for (w, p) in kinds.iter().filter(|(w, p)| !p.trim().is_empty() && !w.contains('\0') && !p.contains('\0')) {
        s.push_str(&format!("{w}\0{}\0", p.trim()));
    }
    s.push_str("ทุกไฟล์ (*.*)\0*.*\0\0");
    s
}

#[cfg(test)]
mod pick_tests {
    /// The file picker's types as Windows reads them: each type, then ทุกไฟล์; a bad one left out; taken once.
    #[test]
    fn the_file_picker_s_types() {
        super::pick_kinds_later(&[("เอกสาร (*.docx;*.docp)", "*.docx;*.docp"), ("bad", "a\0b"), ("ว่าง", "  ")]);
        let k = super::take_pick_kinds();
        assert_eq!(super::pick_filter(&k), "เอกสาร (*.docx;*.docp)\0*.docx;*.docp\0ทุกไฟล์ (*.*)\0*.*\0\0");
        assert!(super::take_pick_kinds().is_empty(), "taken");
        assert_eq!(super::pick_filter(&[]), "ทุกไฟล์ (*.*)\0*.*\0\0");
    }
}

/// Pages to print: each a picture (width, height, R G B A), with the document's name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Printout {
    pub title: String,
    pub pages: Vec<(u32, u32, Vec<u8>)>,
}

/// Pages waiting to be printed (Program::order's [`Order`] cannot carry them: it is Copy).
static PRINTOUT: std::sync::Mutex<Option<Printout>> = std::sync::Mutex::new(None);

/// Asks the window to print `p` (the system's Print dialog first): give it, then return
/// [`Order::Print`] from [`Program::order`].
pub fn print_later(p: Printout) {
    *PRINTOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
}

/// The pages waiting to be printed, taken.
pub fn take_printout() -> Option<Printout> {
    PRINTOUT.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Ctrl+C, Ctrl+X and Ctrl+V in the text box with the keyboard, through the system's clipboard
/// (`get` reads it, `set` writes it): what is chosen copied or cut, what is on it typed in (a new
/// line in a one-line box is left out). True when the key was one of them.
pub fn clipboard_key(form: &Form, p: &mut dyn Painter, area: Rect, live: &mut Live, k: Key, get: &dyn Fn() -> Option<String>, set: &dyn Fn(&str)) -> bool {
    use phai_surface::EditKey as E;
    let Key::Ctrl(c @ ('c' | 'x' | 'v'), false) = k else { return false };
    let Some(id) = live.focus.clone() else { return false };
    let Some(e) = live.edits.get(&id).cloned() else { return false };
    match c {
        'v' => {
            for ch in get().unwrap_or_default().chars().filter(|c| *c != '\r') {
                form.type_key(p, area, live, E::Char(ch));
            }
        }
        _ => {
            // the form says what may be copied: never a password's letters (copy_words)
            if let Some(words) = form.copy_words(live) {
                set(&words);
                if c == 'x' {
                    form.type_key(p, area, live, E::Backspace);
                }
            }
            let _ = e;
        }
    }
    true
}

/// A painter that only measures, 8 units a letter: where a dialog's parts are when the wheel turns
/// (no canvas at hand there; a settings window's parts do not depend on the words' widths).
struct Measuring;
impl Painter for Measuring {
    fn fill(&mut self, _: Rect, _: u32) {}
    fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
    fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
    fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
        self.width(s, size, b)
    }
    fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
        s.chars().count() as f32 * size * 0.55
    }
    fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
}

/// A dialog's fields and ticks as [`Program::dialog_answer`] hears them: the one line of `input`
/// first, then the fields; ticks as they stand.
pub fn dialog_values(d: &phai_surface::Dialog) -> (Vec<String>, Vec<(String, bool)>) {
    let mut fields: Vec<String> = d.input.iter().map(|e| e.text.clone()).collect();
    fields.extend(d.texts());
    (fields, d.tick_states())
}

/// A dialog's answer: its button `id` (the dialog closed), told to the program.
fn answer(prog: &mut dyn Program, id: &str) {
    if let Some(d) = prog.live_mut().dialog.take() {
        prog.dialog_closed(id, d);
    }
}

/// What a dialog's press or key did, told to the program.
fn dialog_did(prog: &mut dyn Program, did: phai_surface::DialogPress) {
    use phai_surface::DialogPress as D;
    match did {
        D::Answer(id) => answer(prog, &id),
        D::Changed(id) | D::Pressed(id) => prog.dialog_changed(&id),
        D::Nothing => {}
    }
}

/// The springs to light for the pointer over an open dialog's buttons (`dialog#<id>`).
pub fn dialog_hover(prog: &dyn Program, p: &mut dyn Painter, area: Rect, x: i32, y: i32) -> Vec<String> {
    prog.live().dialog.as_ref().and_then(|d| d.hit(p, area, x, y)).map(|id| vec![format!("dialog#{id}")]).unwrap_or_default()
}

/// A key while a dialog is open: Enter its main button, Escape its cancel, others typed in its
/// line. True: the key was the dialog's (all keys are while one is open).
pub fn dialog_key(prog: &mut dyn Program, p: &mut dyn Painter, k: Key) -> bool {
    use phai_surface::DialogKey as D;
    if prog.live().dialog.is_none() {
        return false;
    }
    // Tab and Shift+Tab between a dialog's fields and parts (they go nowhere else while it is open),
    // PageDown and PageUp between its pages
    let dk = match k {
        Key::Escape => D::Escape,
        Key::Tab => D::Tab,
        Key::BackTab => D::BackTab,
        Key::PageUp => D::PageUp,
        Key::PageDown => D::PageDown,
        k => match edit_key(k) {
            Some(ek) => D::Edit(ek),
            None => return true,
        },
    };
    let did = prog.live_mut().dialog.as_mut().map(|d| d.key(p, dk));
    if let Some(did) = did {
        dialog_did(prog, did);
    }
    true
}

/// The pointer's shape at (x, y): an open menu's arrow, a text box's I-beam, else the program's. On
/// a document's page (a panel of class `document`, an I-beam on its words) the program is asked
/// first: what it draws there itself has its own shape (a chosen picture's handles: the resize
/// arrows, the owner 2026-12-09: "cursor ในการย่อรูปก็เปลี่ยนด้วย").
pub fn cursor_at(prog: &dyn Program, area: Rect, x: i32, y: i32) -> Cursor {
    if prog.live().dialog.is_some() {
        return Cursor::Default;
    }
    let form = *prog.form();
    let outside_menu = prog.live().menu.as_ref().is_none_or(|m| m.hit(area, x, y) == MenuHit::Outside);
    match form.cursor_at(area, prog.live(), x, y) {
        Cursor::Default if outside_menu => prog.cursor(x, y).unwrap_or_default(),
        Cursor::Text if outside_menu && form.doc_box(area, prog.live(), x, y).is_some() => prog.cursor(x, y).unwrap_or(Cursor::Text),
        c => c,
    }
}

/// A key while a menu is open (true: the key was the menu's): Escape closes it; ↑ ↓ PageUp
/// PageDown Home End light a row and keep it in view ([`phai_surface::Menu::key`]); Enter chooses
/// the lit row (the menu closes and the program hears of it) and does nothing when none is lit.
/// Every other key is not the menu's. `area` is the window's, as the menu was drawn in.
pub fn menu_key_in(prog: &mut dyn Program, area: Rect, k: Key) -> bool {
    use phai_surface::MenuKey as M;
    let Some(mut m) = prog.live().menu.clone() else { return false };
    let mk = match k {
        Key::Escape => {
            prog.live_mut().menu = None;
            return true;
        }
        Key::Up => M::Up,
        Key::Down => M::Down,
        Key::PageUp => M::PageUp,
        Key::PageDown => M::PageDown,
        Key::Home => M::Home,
        Key::End => M::End,
        Key::Left => M::Left,
        Key::Right => M::Right,
        Key::Enter => M::Enter,
        _ => return false,
    };
    match m.key(area, mk) {
        MenuHit::Item(id) => {
            prog.live_mut().menu = None;
            menu_chosen(prog, &id);
        }
        // a row that stays (a tick in a list): the menu stays open and the program hears of it
        MenuHit::Part(id) => {
            prog.live_mut().menu = Some(m);
            prog.menu(&id);
        }
        _ => prog.live_mut().menu = Some(m),
    }
    true
}

/// [`menu_key_in`] for a window whose size is not at hand: Escape only (the rows' keys need the
/// window's area to keep the lit row in view).
pub fn menu_key(prog: &mut dyn Program, k: Key) -> bool {
    if prog.live().menu.is_some() && k == Key::Escape {
        prog.live_mut().menu = None;
        return true;
    }
    false
}

/// The pointer resting at (x, y) for `dt` seconds on an open menu's scroll arrow: its rows go by
/// ([`phai_surface::Menu::rest`]). True when they moved (draw again). Called each frame.
pub fn menu_rest(prog: &mut dyn Program, area: Rect, x: i32, y: i32, dt: f32) -> bool {
    if x < 0 {
        return false;
    }
    match prog.live_mut().menu.as_mut() {
        Some(m) => m.rest(area, x, y, dt),
        None => false,
    }
}

/// How wide the window's own buttons are in a frameless window's top-right corner (three of 46).
pub const WINDOW_BUTTONS: i32 = 138;

/// A button pressed at (x, y): a text box's caret, a row of tabs, a button, or else the program's
/// own drawing. True when the window should be drawn again. The same on Phai Desktop and Windows.
pub fn press(prog: &mut dyn Program, s: &mut dyn Painter, area: Rect, x: i32, y: i32, button: u32, down: bool) -> bool {
    let form = *prog.form();
    // a press anywhere puts KeyTips away (a click on the ribbon does what it does)
    if down && form.ribbon_tips_shown(prog.live()) {
        form.hide_ribbon_tips(prog.live_mut());
    }
    let left = button == phai_input::BTN_LEFT as u32;
    let middle = button == phai_input::BTN_MIDDLE as u32;
    // a toolbar band's grip let go: the band moved as far as it was dragged
    if !down && left {
        if let Some((id, y0)) = GRIP_DRAG.with(|d| d.borrow_mut().take()) {
            prog.band_moved(&id, y - y0);
            return true;
        }
    }
    // a press puts a ribbon's tip away; off a ribbon shown for a moment (folded), it folds again
    if down {
        ribbon_tip_off(prog);
        form.unpop_ribbons(area, prog.live_mut(), x, y);
    }
    // a document's scroll bar: let go; a document scrolling by itself: any press stops it (Word's)
    if !down && left && (form.release_doc_bar(prog.live_mut()) | form.release_form_bar(prog.live_mut())) {
        return true;
    }
    if down && form.stop_doc_auto(prog.live_mut()) {
        return true;
    }
    // a text area of a library's own held: let go
    if !down && left {
        if let Some(id) = OWN_DRAG.with(|d| d.borrow_mut().take()) {
            if let Some(o) = prog.live().owned.get(&id).cloned() {
                let did = o.lock().release_did();
                if did.changed {
                    prog.typed(&id);
                }
            }
            return true;
        }
    }
    // a chip held: let go, a click if it never moved, else the drop where it is (if it changes
    // anything and the row is still there as it was); any other press first lets an old hold go
    // (a let go the window never heard)
    if let Some(d) = prog.live_mut().chip_drag.take() {
        if !down && left {
            let there = !prog.live().hidden.contains(&d.id) && prog.live().chips.get(&d.id).is_some_and(|l| d.from < l.len());
            if !there {
                return true;
            }
            if !d.moving {
                prog.chip(&d.id, d.from, false);
            } else if let Some(to) = d.drop.filter(|t| !t.stays(d.from)) {
                prog.chip_moved(&d.id, d.from, to);
            }
            return true;
        }
    }
    // an open dialog takes every click: a button answers it, the rest wait (it is modal)
    if prog.live().dialog.is_some() {
        if down && left {
            let did = prog.live_mut().dialog.as_mut().map(|d| d.press(s, area, x, y));
            if let Some(did) = did {
                dialog_did(prog, did);
            }
        }
        return true;
    }
    // a menu bar's title: its menu opens under it; again, it closes
    if down && left {
        if let Some((_, _, name, title)) = form.bar_hit(area, prog.live(), x, y) {
            let was = prog.live().menu.as_ref().map(|m| m.from.clone());
            prog.live_mut().menu = None;
            if was.as_deref() != Some(name.as_str()) {
                open_bar_menu(prog, &name, title);
            }
            return true;
        }
    }
    // an open menu takes the pointer: a row chosen goes to the program, a click outside closes it
    if let Some(mut m) = prog.live().menu.clone() {
        if down {
            // a click on a scroll arrow moves the rows by one (`press` keeps them, `Inside`)
            let hit = m.press(area, x, y);
            prog.live_mut().menu = Some(m);
            match hit {
                MenuHit::Item(id) => {
                    prog.live_mut().menu = None;
                    menu_chosen(prog, &id);
                }
                // a row's small button (zoom − +): the menu stays open, the program may close it
                MenuHit::Part(id) => prog.menu(&id),
                MenuHit::Inside => {}
                MenuHit::Outside => prog.live_mut().menu = None,
            }
        }
        return true;
    }
    // a combo: asked first, its open list lies over the controls under it; a new choice calls
    // its method
    if down && left {
        if let Some(cc) = form.click_combo(area, prog.live_mut(), x, y) {
            if let phai_surface::ComboClick::Chose(c, _, true) = cc {
                prog.clicked(c);
            }
            return true;
        }
    }
    // a part of an address box's path: go there
    if down && left {
        if let Some((c, k)) = form.crumb_hit(s, area, prog.live(), x, y) {
            prog.crumb(c.id, k);
            return true;
        }
    }
    // a text area of a library's own (a code editor): the keyboard to it, the press its own - a second near the
    // first and soon after a word, a third its line - held, a drag chooses
    if down && left {
        if let Some((id, r, o)) = form.owned_at(area, prog.live(), x, y) {
            let near = |a: i32, b: i32| (a - b).abs() <= 4;
            let n = OWN_CLICKS.with(|l| match l.borrow().as_ref() {
                Some((was, x0, y0, at, n)) if was == id && near(*x0, x) && near(*y0, y) && at.elapsed() <= crate::sys::double_click_time() => n % 3 + 1,
                _ => 1,
            });
            OWN_CLICKS.with(|l| *l.borrow_mut() = Some((id.to_string(), x, y, std::time::Instant::now(), n)));
            let was = prog.live().focus.clone();
            if was.as_deref() != Some(id) {
                if let Some(old) = was.as_deref().and_then(|w| prog.live().owned.get(w).cloned()) {
                    old.lock().focus(false);
                }
                o.lock().focus(true);
            }
            prog.live_mut().focus = Some(id.to_string());
            let (shift, _) = mods();
            let did = o.lock().press(s, r, x, y, n, shift);
            OWN_DRAG.with(|d| *d.borrow_mut() = Some(id.to_string()));
            if did.changed {
                prog.typed(id);
            }
            return true;
        }
    }
    if down && left && form.click_text(s, area, prog.live_mut(), x, y) {
        // a second click on the same box, near the first and soon after: its DoubleClick (a build's line opened);
        // clicks on its sideways bar move the view only
        if let Some(id) = prog.live().focus.clone().filter(|_| !form.on_text_bar(s, area, prog.live(), x, y)) {
            let near = |a: i32, b: i32| (a - b).abs() <= 4;
            let again = LAST_TEXT.with(|l| l.borrow().as_ref().is_some_and(|(was, x0, y0, at)| *was == id && near(*x0, x) && near(*y0, y) && at.elapsed() <= crate::sys::double_click_time()));
            if again {
                LAST_TEXT.with(|l| l.borrow_mut().take());
                prog.open_text(&id);
            } else {
                LAST_TEXT.with(|l| *l.borrow_mut() = Some((id, x, y, std::time::Instant::now())));
            }
        }
        return true;
    }
    // the right button: on a list, the row under it chosen first (unless it is among those
    // chosen), then the program's menu
    if down && button == phai_input::BTN_RIGHT as u32 {
        let on = form.hit_any(area, prog.live(), x, y).map(|c| c.id);
        if let Some(c) = on.and_then(|id| form.get(id)).filter(|c| c.kind == phai_surface::Kind::List) {
            let i = form.list_row_at(area, prog.live(), c.id, x, y);
            let l = prog.live_mut().lists.entry(c.id.to_string()).or_default();
            match i {
                Some(i) if !l.is_chosen(i) && !l.rows[i].heading => {
                    l.click(i, false, false);
                    prog.chose(c.id, i);
                }
                None => {
                    l.choose_none();
                    prog.selection(c.id);
                }
                _ => {}
            }
            prog.live_mut().focus = Some(c.id.to_string());
        }
        if prog.context(on, x, y) {
            return true;
        }
        // a text box: Windows' own menu for it (cut, copy, paste, delete, select all)
        if let Some(c) = on.and_then(|id| form.get(id)).filter(|c| matches!(c.kind, phai_surface::Kind::Edit | phai_surface::Kind::Text)) {
            let id = c.id.to_string();
            let chosen = prog.live().edits.get(&id).and_then(|e| e.selection()).is_some();
            // pressed outside what is chosen: the caret goes there first, as Windows does
            if !chosen {
                form.click_text(s, area, prog.live_mut(), x, y);
            }
            prog.live_mut().focus = Some(id.clone());
            open_text_menu(prog, &id, x, y);
            return true;
        }
    }
    // the right button on a tab: its own menu (a group to add it to, close it)
    if down && button == phai_input::BTN_RIGHT as u32 {
        if let Some((c, phai_surface::TabHit::Show(i) | phai_surface::TabHit::Close(i))) = form.tab_hit(area, prog.live(), x, y, false) {
            prog.tab(c.id, phai_surface::TabHit::Menu(i));
            return true;
        }
    }
    if down && (left || middle) {
        if let Some((c, hit)) = form.tab_hit(area, prog.live(), x, y, middle) {
            prog.tab(c.id, hit);
            return true;
        }
        // the middle button opens it at once; the main one holds it: a click when let go where it
        // was, a drag along the row when moved
        if middle {
            if let Some((c, i)) = form.chip_hit(s, area, prog.live(), x, y) {
                prog.chip(c.id, i, true);
                return true;
            }
        } else if let Some(d) = form.chip_press(s, area, prog.live(), x, y) {
            prog.live_mut().chip_drag = Some(d);
            return true;
        }
    }
    // the wheel pressed over a document (not a tab or chip): it scrolls by itself, the pointer's distance its speed
    if down && middle && form.start_doc_auto(area, prog.live_mut(), x, y) {
        return true;
    }
    if let (true, true, Some(c)) = (down, left, form.hit(area, prog.live(), x, y)) {
        // a toolbar band's grip: held, to be dragged to another row
        if c.is("grip") {
            GRIP_DRAG.with(|d| *d.borrow_mut() = Some((c.id.to_string(), y)));
            return true;
        }
        // a toolbar row's »: the buttons that do not fit, in a menu under it
        if c.is("tool-more") {
            open_more_menu(prog, area, c);
            return true;
        }
        prog.clicked(c);
        return true;
    }
    // a tick box or a switch: turned (Live::checked), then its method if it has one
    if down && left {
        if let Some(c) = form.click_check(area, prog.live_mut(), x, y) {
            prog.clicked(c);
            return true;
        }
    }
    if !down {
        DRAGGING.with(|d| d.borrow_mut().take());
        if let Some((id, _, d0)) = SPLIT_DRAG.with(|d| d.borrow_mut().take()) {
            // SplitterMoved, once the bar is let go where it moved
            if prog.live().splits.get(&id).is_some_and(|s| s.distance != d0) {
                prog.split_moved(&id);
            }
            return true;
        }
        if let Some(drag) = LIST_DRAG.with(|d| d.borrow_mut().take()) {
            match drag {
                ListDrag::Band { id, from, keep } => form.band_list(area, prog.live_mut(), &id, from, None, &keep),
                // a row let go over a text area of a library's own: dropped there (a click that never went far is
                // a click, already heard)
                ListDrag::Row { id, row, moving: true, over, .. } => {
                    let words = row_words(prog.live(), &id, row);
                    let under = form.owned_at(area, prog.live(), x, y).map(|(oid, r, o)| (oid.to_string(), r, o));
                    if let Some(was) = over.as_ref().filter(|w| under.as_ref().is_none_or(|(u, _, _)| u != *w)) {
                        if let Some(o) = prog.live().owned.get(was).cloned() {
                            o.lock().drop_left();
                        }
                    }
                    if let Some((oid, r, o)) = under {
                        let did = o.lock().dropped(s, r, x, y, &words);
                        if did.changed {
                            prog.typed(&oid);
                        }
                    }
                }
                _ => {}
            }
            return true;
        }
    }
    if down && left {
        // a split container's bar: held, to drag
        if let Some(c) = form.split_at(area, prog.live(), x, y) {
            let r = form.rect_live(area, prog.live(), c.id);
            if let Some(s) = prog.live_mut().splits.get_mut(c.id) {
                // from where the bar is now (the second pane kept: not where it was designed)
                if let Some(r) = r {
                    s.distance = s.at(if s.vertical { r.w } else { r.h });
                }
                let at = if s.vertical { x } else { y };
                SPLIT_DRAG.with(|d| *d.borrow_mut() = Some((c.id.to_string(), at, s.distance)));
                return true;
            }
        }
        // a list: a row chosen (Ctrl, Shift), opened on a second click, a header to sort by, an
        // edge to widen a column, a row's button, a band from the empty part
        let (shift, ctrl) = mods();
        if let Some((c, at)) = form.press_list(area, prog.live_mut(), x, y, ctrl, shift) {
            use phai_surface::ListHit as H;
            match at {
                Some(H::Row(i) | H::More(i)) => {
                    let again = LAST_ROW.with(|l| l.borrow().as_ref().is_some_and(|(id, j, at)| id == c.id && *j == i && at.elapsed() <= crate::sys::double_click_time()));
                    if again && !ctrl && !shift {
                        LAST_ROW.with(|l| l.borrow_mut().take());
                        prog.open_row(c.id, i);
                    } else {
                        LAST_ROW.with(|l| *l.borrow_mut() = Some((c.id.to_string(), i, std::time::Instant::now())));
                        if ctrl || shift {
                            prog.selection(c.id);
                        } else {
                            prog.chose(c.id, i);
                            // held: it may be dragged onto a text area of a library's own (Studio's Toolbox)
                            if !prog.live().owned.is_empty() {
                                LIST_DRAG.with(|d| *d.borrow_mut() = Some(ListDrag::Row { id: c.id.to_string(), row: i, from: (x, y), moving: false, over: None }));
                            }
                        }
                    }
                }
                Some(H::Edge(k)) => {
                    let w = form.rect_live(area, prog.live(), c.id).map(|r| phai_surface::list::column_rects(r, &prog.live().lists[c.id])[k].w).unwrap_or(100);
                    LIST_DRAG.with(|d| *d.borrow_mut() = Some(ListDrag::Column { id: c.id.to_string(), k, x, w }));
                }
                Some(hit) => prog.list_part(c.id, hit),
                None => {
                    let keep = if ctrl { prog.live().lists.get(c.id).map(|l| l.selected().into_iter().collect()).unwrap_or_default() } else { Default::default() };
                    LIST_DRAG.with(|d| *d.borrow_mut() = Some(ListDrag::Band { id: c.id.to_string(), from: (x, y), keep }));
                    prog.selection(c.id);
                }
            }
            return true;
        }
        // a document's scroll bar (Word's): its thumb held, or a screen up or down
        if left && form.press_doc_bar(area, prog.live_mut(), x, y) {
            return true;
        }
        // a form that scrolls (as a web page): its bar at the window's edge
        if left && form.press_form_bar(area, prog.live_mut(), x, y) {
            return true;
        }
        // a document's pages: the place pressed, a drag from there
        if let Some((c, at)) = form.click_doc(area, prog.live_mut(), x, y) {
            DRAGGING.with(|d| *d.borrow_mut() = Some(c.id.to_string()));
            prog.doc(c.id, at, false);
            return true;
        }
    }
    prog.pointer(if down { Pointer::Down(x, y, button) } else { Pointer::Up(x, y, button) })
}

thread_local! {
    /// The ribbon's command the pointer rests on (its id, when it came, where), until its tip shows; and
    /// whether the tip shown is the ribbon's (the program's own tips are left alone).
    static RIBBON_TIP: std::cell::RefCell<(Option<(String, std::time::Instant, Rect)>, bool)> = const { std::cell::RefCell::new((None, false)) };
}

/// How long the pointer rests on a ribbon's command before its tip shows (Word's ScreenTip).
pub const RIBBON_TIP_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// The pointer at (x, y): a ribbon's command under it starts the wait for its tip; off it, the ribbon's tip goes.
fn ribbon_tip_wait(prog: &mut dyn Program, area: Rect, x: i32, y: i32) -> bool {
    let form = *prog.form();
    let at = form.ribbon_item_at(area, prog.live(), x, y);
    let same = RIBBON_TIP.with(|t| t.borrow().0.as_ref().map(|(id, _, _)| id.clone())) == at.as_ref().map(|(_, i)| i.id.clone());
    if same && at.is_some() {
        return false;
    }
    let was = ribbon_tip_off(prog);
    RIBBON_TIP.with(|t| t.borrow_mut().0 = at.map(|(r, i)| (i.id, std::time::Instant::now(), r)));
    was
}

/// The ribbon's tip put away (and its wait). True when one was shown.
fn ribbon_tip_off(prog: &mut dyn Program) -> bool {
    let shown = RIBBON_TIP.with(|t| {
        let mut t = t.borrow_mut();
        t.0 = None;
        std::mem::take(&mut t.1)
    });
    if shown {
        prog.live_mut().tip = None;
    }
    shown
}

/// Each frame: the pointer rested long enough on a ribbon's command: its tip shows. True when it did.
pub fn ribbon_tip_step(prog: &mut dyn Program, area: Rect) -> bool {
    let due = RIBBON_TIP.with(|t| t.borrow().0.as_ref().filter(|(_, at, _)| at.elapsed() >= RIBBON_TIP_WAIT && !t.borrow().1).map(|(id, _, r)| (id.clone(), *r)));
    let Some((id, r)) = due else { return false };
    show_ribbon_tip(prog, area, &id, r)
}

/// The tip of the ribbon's command `id` drawn at `r`, at once (Word's ScreenTip): its name; its keys, as the form's
/// menus give them (the command's own row, or its `key_` row); its short words. True when it shows.
pub fn show_ribbon_tip(prog: &mut dyn Program, area: Rect, id: &str, r: Rect) -> bool {
    let form = *prog.form();
    let words = form.controls.iter().filter(|c| c.kind == phai_surface::Kind::Panel && c.is("ribbon")).find_map(|c| prog.live().ribbon(c).item(id));
    let Some(item) = words else { return false };
    let keys = form.bar_menus(prog.live()).into_iter().find_map(|name| prog.menu_named(&name).and_then(|rows| rows.into_iter().find(|i| (i.id == id || i.id == format!("key_{id}")) && !i.keys.is_empty()).map(|i| i.keys)));
    let mut tip = item.words.clone();
    if let Some(k) = keys {
        tip = format!("{tip} ({k})");
    }
    if !item.about.is_empty() {
        tip = format!("{tip}\n{}", item.about);
    }
    let _ = area;
    prog.live_mut().tip = Some((r, tip));
    RIBBON_TIP.with(|t| t.borrow_mut().1 = true);
    true
}

/// A click at (x, y) in a window of the form's size, as a person's (the main button down and up),
/// with no window: for tests and pictures (a menu's row, a dialog's button, a control, the page).
pub fn click(prog: &mut dyn Program, x: i32, y: i32) {
    click_with(prog, x, y, phai_input::BTN_LEFT as u32)
}

/// The main button pressed at `from`, the pointer moved to `to` in `steps` steps, and let go
/// there unless `hold` (a picture then shows the drag under way), as a person's, with no window:
/// for tests and pictures (a chip dragged along its row, a list's band, a column's edge).
pub fn drag(prog: &mut dyn Program, from: (i32, i32), to: (i32, i32), steps: i32, hold: bool) {
    let [w, h] = first_size(prog);
    let area = Rect::new(0, 0, w, h);
    let left = phai_input::BTN_LEFT as u32;
    offscreen(w, h, &mut |s| {
        prog.pointer(Pointer::Move(from.0, from.1));
        press(prog, s, area, from.0, from.1, left, true);
        let n = steps.max(1);
        for i in 1..=n {
            moved(prog, area, from.0 + (to.0 - from.0) * i / n, from.1 + (to.1 - from.1) * i / n);
        }
        if !hold {
            press(prog, s, area, to.0, to.1, left, false);
        }
    });
}

/// The same with another button (evdev's: BTN_RIGHT 0x111, BTN_MIDDLE 0x112).
pub fn click_with(prog: &mut dyn Program, x: i32, y: i32, button: u32) {
    let [w, h] = first_size(prog);
    let area = Rect::new(0, 0, w, h);
    offscreen(w, h, &mut |s| {
        prog.pointer(Pointer::Move(x, y));
        for down in [true, false] {
            press(prog, s, area, x, y, button, down);
        }
    });
}

thread_local! {
    /// The canvas and look a window-less key or click measures words with ([`key`], [`click`]), kept for
    /// the next of the same size: making a look (its fonts, icons and wallpaper) costs seconds unoptimised,
    /// and a test types many keys.
    static OFFSCREEN: std::cell::RefCell<Option<((i32, i32), Canvas, Look)>> = const { std::cell::RefCell::new(None) };
}

/// `f` with a painter to measure words by, on this thread (kept for the next time).
pub(crate) fn measure(f: &mut dyn FnMut(&mut dyn Painter)) {
    offscreen(16, 16, f);
}

/// `f` with a painter of a window `w` x `h` that is not shown (kept between calls of the same size).
fn offscreen(w: i32, h: i32, f: &mut dyn FnMut(&mut dyn Painter)) {
    let kept = OFFSCREEN.with(|o| o.borrow_mut().take()).filter(|k| k.0 == (w, h));
    let (_, mut c, mut look) = kept.unwrap_or_else(|| ((w, h), Canvas::new(w.max(1) as usize, h.max(1) as usize), new_look()));
    {
        let mut s = Surface { c: &mut c, look: &mut look };
        f(&mut s);
    }
    OFFSCREEN.with(|o| *o.borrow_mut() = Some(((w, h), c, look)));
}

/// A key as a person's, with no window (tests and pictures): a dialog's first, a menu's, the text
/// box with the keyboard (`clip` the clipboard's words for Ctrl+V), else the program's.
pub fn key(prog: &mut dyn Program, k: Key, clip: Option<String>) {
    let Some(k) = ctrl_f_or_plain(prog, k) else { return };
    let [w, h] = first_size(prog);
    let area = Rect::new(0, 0, w, h);
    // a letter's key, as the window would say it
    if let Key::Char(c) = k {
        set_key_place(place_of(c));
    }
    offscreen(w, h, &mut |s| {
        if keytip_key(prog, s, area, k) || dialog_key(prog, s, k) || menu_key_in(prog, area, k) {
            return;
        }
        let got = clip.clone();
        let get = move || got.clone();
        let set = |_: &str| {};
        if !form_key(prog, s, area, k, Some((&get, &set))) && !menu_shortcut(prog, k) {
            prog.key_with(s, area, k);
        }
    });
}

/// Alt as a person's, with no window (tests and pictures): [`alt_key`].
pub fn press_alt(prog: &mut dyn Program, a: Alt) {
    let [w, h] = first_size(prog);
    let area = Rect::new(0, 0, w, h);
    offscreen(w, h, &mut |s| {
        alt_key(prog, s, area, a);
    });
}

/// What the pointer did, at (x, y) in the window; buttons are evdev's (BTN_LEFT 0x110,
/// BTN_RIGHT 0x111, BTN_MIDDLE 0x112).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Move(i32, i32),
    Down(i32, i32, u32),
    Up(i32, i32, u32),
    /// Scrolled: (x, y, across, down) in pixels, down positive.
    Wheel(i32, i32, f32, f32),
}

/// The window's inside: dark green glass, a little lighter at the top.
pub fn background(c: &mut Canvas) {
    background_in(c, &Theme::PHAI)
}

/// What a program's window has behind its form (the owner, 2026-12-06: "พื้นหลังของโปรแกรม ก็ให้มัน
/// โปร่งแสงด้วย"; desktop/docs/blueprint.md, see-through windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// Phai's dark green glass, solid: on Windows, where nothing frosts what is behind a window.
    Solid,
    /// Nothing: the buffer is see-through (ARGB) and Phai Desktop frosts what is behind the
    /// window, as it does for its frame, so the bamboo shows through the whole window.
    Clear,
    /// The frosted wallpaper drawn in, as Phai Desktop would show it: a picture of the window
    /// (`--picture`) looks as it does on the desktop.
    Frost,
}

thread_local! {
    static GROUND: std::cell::Cell<Ground> = const { std::cell::Cell::new(Ground::Solid) };
}

/// Sets what the windows on this thread have behind their form (the windowing code: Clear on
/// Phai Desktop; the pictures: Frost).
pub fn set_ground(g: Ground) {
    GROUND.with(|c| c.set(g));
}

/// What a window draws with, at the start: the fonts; each icon drawn the first time the form asks
/// for it ([`phai_display::icon_keyed`]) and the bamboo only when the window's ground is the frost
/// ([`frost_for`]). Made once per window and kept when the window changes size ([`resized`]): a
/// whole [`phai_display::look`] at 2560 x 1400 took 2.5 s (1.3 the blurred bamboo, 1.2 every icon
/// at every size), so maximizing froze the window on its old frame (the owner, 2026-12-09: "ตอนขยาย
/// form เต็มจอ มันนิ่งไปสักพักนึง"), and opening it waited as long.
pub fn new_look() -> Look {
    phai_display::look_with(1.0, Vec::new(), Vec::new())
}

/// Whether the window's buttons are the program's to draw now: a frameless window, or a full screen whose top row is shown.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn own_row(prog: &dyn Program, full_screen: bool) -> bool {
    prog.frameless() || full_screen && prog.full_row().is_some()
}

/// In full screen, the top row when (x, y) is on its empty part: not on one of its menus' titles.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn full_row_free(prog: &dyn Program, area: Rect, x: i32, y: i32) -> Option<Rect> {
    let r = prog.form().rect_live(area, prog.live(), prog.full_row()?)?;
    (r.contains(x, y) && prog.form().bar_hit(area, prog.live(), x, y).is_none()).then_some(r)
}

/// What the window's middle button asks for: out of full screen first, else larger, or back.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn larger_or_back(full_screen: bool, maximized: bool) -> &'static str {
    match (full_screen, maximized) {
        (true, _) => "unset_fullscreen",
        (false, true) => "unset_maximized",
        (false, false) => "set_maximized",
    }
}

/// The window has changed size: its look is kept (the fonts, the icons, the lines already shaped,
/// the glyphs, the installed faces); only the bamboo of the old size is let go, made again at the
/// new size by [`frost_for`] if the ground wants it.
pub fn resized(look: &mut Look) {
    if !look.frosted.is_empty() || !look.wallpaper.is_empty() {
        look.wallpaper = std::sync::Arc::new(Vec::new());
        look.frosted = std::sync::Arc::new(Vec::new());
    }
}

/// The frosted bamboo the ground of a window in theme `t` needs, made for `c`'s size when it is
/// not there yet; nothing when the ground is not the frost (a theme that is not glass, a window on
/// Windows), so a window never makes a bamboo it does not draw.
pub fn frost_for(c: &Canvas, look: &mut Look, t: &Theme) {
    let frost = t.glass && GROUND.with(|g| g.get()) == Ground::Frost;
    if frost && look.frosted.len() != c.px.len() && !c.px.is_empty() {
        let (wallpaper, frosted) = phai_display::wallpaper(c.w, c.h);
        look.wallpaper = wallpaper;
        look.frosted = std::sync::Arc::new(frosted);
    }
}

/// How dark the frost is under a window in front, as phai-display draws a window's frame.
pub const FROST_DARK: f32 = 0.5;

/// The window's inside, as [`Ground`] says (a theme that is not glass is always its own colour).
pub fn ground_in(c: &mut Canvas, look: &Look, t: &Theme) {
    let g = if t.glass { GROUND.with(|g| g.get()) } else { Ground::Solid };
    c.see_through = g == Ground::Clear;
    match g {
        Ground::Solid => background_in(c, t),
        // inside the band being drawn again, when there is one
        Ground::Clear => c.clear_px(c.full()),
        Ground::Frost if look.frosted.len() == c.px.len() => {
            let r = CRect::new(0, 0, (c.w as f32 / c.scale) as i32, (c.h as f32 / c.scale) as i32);
            c.frost_round(r, 0.0, &look.frosted, FROST_DARK);
        }
        // no frosted wallpaper of this size: the solid glass
        Ground::Frost => background_in(c, t),
    }
}

/// The window's inside in theme `t`: Phai's glass, or the theme's own colour.
pub fn background_in(c: &mut Canvas, t: &Theme) {
    if !t.glass {
        c.fill(CRect::new(0, 0, c.w as i32, c.h as i32), Theme::solid(t.window));
        return;
    }
    let h = c.h.max(1) as f32;
    // in a person's look: its own window colour, a little lighter at the top (the green stayed under
    // every theme, its dark words not read on it in a light one)
    if phai_surface::look::palette().is_some() {
        let w = phai_surface::look::theme(*t).window;
        for y in 0..c.h as i32 {
            let k = 0.06 * (1.0 - y as f32 / h);
            let m = |v: u8| (v as f32 + (255.0 - v as f32) * k) as u8;
            c.fill(CRect::new(0, y, c.w as i32, 1), rgba(m(w.0), m(w.1), m(w.2), 255));
        }
        return;
    }
    for y in 0..c.h as i32 {
        let t = y as f32 / h;
        c.fill(CRect::new(0, y, c.w as i32, 1), rgba((14.0 - 6.0 * t) as u8, (34.0 - 12.0 * t) as u8, (24.0 - 9.0 * t) as u8, 255));
    }
}

/// The program's window drawn into `c` (its size is the window's): background, form, its own
/// drawing.
/// The window's size and scale for the room (`w` x `h`) the desktop gives it. A form that grows
/// smaller by its anchors (a page anchored to the bottom) takes the room as it is, at 1. A form
/// that cannot (a calculator: its keys anchored to the top left only) and is larger than the room
/// is drawn smaller, all of it, its proportions kept: sharp, as at any scale (the owner, 2026-12-06:
/// a window must fit the screen; 2026-12-05: "หน้าต่างที่เล็กและเหมาะสม").
pub fn fit_to(form: &Form, w: i32, h: i32) -> (i32, i32, f32) {
    let [fw, fh] = form.size;
    let (fw, fh) = (fw.max(1), fh.max(1));
    let grows = |bit: u8| form.controls.iter().any(|c| c.anchor & bit != 0);
    let short = h < fh && !grows(phai_surface::BOTTOM);
    let narrow = w < fw && !grows(phai_surface::RIGHT);
    if !short && !narrow {
        return (w, h, 1.0);
    }
    let k = (w as f32 / fw as f32).min(h as f32 / fh as f32).min(1.0);
    (((fw as f32 * k).round() as i32).max(1), ((fh as f32 * k).round() as i32).max(1), k)
}

/// As [`fit_to`]; a window that fills what it is given (`whole`: maximized, full screen) takes all of it, the form
/// at the scale it fits in: a fixed form maximized at 200 % left a strip of the desktop beside it (2026-12-26).
pub fn fit_in(form: &Form, w: i32, h: i32, whole: bool) -> (i32, i32, f32) {
    let (fw, fh, k) = fit_to(form, w, h);
    if whole { (w.max(1), h.max(1), k) } else { (fw, fh, k) }
}

/// The same for a program's window: one whose form scrolls takes the room as it is, at 1, however tall its form (Phai Directory's page,
/// 1,932 tall, was drawn at a third of its size on a 768-line screen: 2026-12-29).
pub fn fit_prog(prog: &dyn Program, w: i32, h: i32, whole: bool) -> (i32, i32, f32) {
    if prog.live().scroll_form.is_some() {
        return (w.max(1), h.max(1), 1.0);
    }
    fit_in(prog.form(), w, h, whole)
}

/// The window `w` x `h` pixels in the form's units at scale `k`.
pub fn units(w: i32, h: i32, k: f32) -> Rect {
    Rect::new(0, 0, (w as f32 / k).round() as i32, (h as f32 / k).round() as i32)
}

pub fn render(c: &mut Canvas, look: &mut Look, prog: &mut dyn Program, springs: Option<&Springs>) {
    render_at(c, look, prog, springs, 1.0)
}

thread_local! {
    /// The screen's scale for the window on this thread (1.5 at 150 %): its form is laid out in
    /// its own units and drawn `scale` device pixels each, sharp.
    static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

/// The scale the window is drawn at now (1.5 at 150 %): a program drawing its own pixels (a web
/// page) draws them at this many device pixels a unit.
pub fn scale() -> f32 {
    SCALE.with(|s| s.get())
}

/// Sets the scale the window is drawn at (the windowing code, as the screen says).
pub fn set_scale(s: f32) {
    SCALE.with(|c| c.set(s.clamp(0.5, 4.0)));
}

/// The program's window drawn into `c` (device pixels) at `scale`: the form laid out in its own
/// units (`c` / `scale`) and drawn sharp through phai-surface's [`Scaled`].
pub fn render_at(c: &mut Canvas, look: &mut Look, prog: &mut dyn Program, springs: Option<&Springs>, scale: f32) {
    frost_for(c, look, &prog.live().theme);
    ground_in(c, look, &prog.live().theme);
    let size = (c.w as i32, c.h as i32);
    buffer::scene(&mut Surface { c, look }, size, prog, springs, scale);
}

#[cfg(unix)]
mod run_unix {
    use super::*;
    use crate::drawn::wl::{Event, Wl};
    use phai_wayland::Arg;
    use std::io;
    use std::os::unix::fs::FileExt;
    use std::os::unix::io::AsRawFd;
    use std::time::{Duration, Instant};

    struct Buffers {
        file: std::fs::File,
        pool: u32,
        size: usize,
        ids: [u32; 2],
        busy: [bool; 2],
        w: i32,
        h: i32,
    }

    fn buffers(wl: &mut Wl, shm: u32, w: i32, h: i32) -> io::Result<Buffers> {
        let size = (w * h * 4) as usize * 2;
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let path = dir.join(format!("phai-app-{}-{}", std::process::id(), w * 10_000 + h));
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
        file.set_len(size as u64)?;
        let _ = std::fs::remove_file(&path);
        let pool = wl.new_id("wl_shm_pool");
        wl.call(shm, "create_pool", vec![Arg::NewId(pool), Arg::Fd, Arg::Int(size as i32)], &[file.as_raw_fd()])?;
        let mut ids = [0; 2];
        for (k, id) in ids.iter_mut().enumerate() {
            *id = wl.new_id("wl_buffer");
            // ARGB8888 (0): premultiplied 0xAARRGGBB (B, G, R, A in memory), as phai-display's canvas
            // keeps it: a see-through window's alpha is its own (Ground::Clear), a solid one's 255
            wl.call(pool, "create_buffer", vec![Arg::NewId(*id), Arg::Int((k * size / 2) as i32), Arg::Int(w), Arg::Int(h), Arg::Int(w * 4), Arg::Uint(0)], &[])?;
        }
        Ok(Buffers { file, pool, size, ids, busy: [false; 2], w, h })
    }

    /// Opens the window and runs until it is closed.
    pub fn run(title: &str, app_id: &str, prog: &mut dyn Program) -> io::Result<()> {
        // see-through on Phai Desktop, which frosts what is behind a framed window; a frameless
        // one (its own top row) has no frame frosted under it, so it stays solid glass
        set_ground(if prog.frameless() { Ground::Solid } else { Ground::Clear });
        let mut wl = Wl::connect()?;
        wl.stream.set_read_timeout(Some(Duration::from_millis(16)))?;
        let reg = wl.new_id("wl_registry");
        wl.call(1, "get_registry", vec![Arg::NewId(reg)], &[])?;
        let done = wl.new_id("wl_callback");
        wl.call(1, "sync", vec![Arg::NewId(done)], &[])?;
        let mut globals: Vec<(u32, String, u32)> = Vec::new();
        'wait: loop {
            let Some(evs) = wl.read()? else { return Ok(()) };
            for e in evs {
                match (e.interface, e.name) {
                    ("wl_registry", "global") => globals.push((e.uint(0), e.string(1).to_string(), e.uint(2))),
                    ("wl_callback", "done") if e.object == done => break 'wait,
                    _ => {}
                }
            }
        }
        let bind = |wl: &mut Wl, name: &str, want: u32| -> io::Result<u32> {
            let (n, _, v) = globals.iter().find(|g| g.1 == name).cloned().ok_or_else(|| io::Error::other(format!("the compositor has no {name}")))?;
            let id = wl.new_id(name);
            wl.call(reg, "bind", vec![Arg::Uint(n), Arg::String(Some(name.into())), Arg::Uint(v.min(want)), Arg::NewId(id)], &[])?;
            Ok(id)
        };
        let compositor = bind(&mut wl, "wl_compositor", 4)?;
        let shm = bind(&mut wl, "wl_shm", 1)?;
        let wm = bind(&mut wl, "xdg_wm_base", 2)?;
        let seat = bind(&mut wl, "wl_seat", 8).ok();
        // from 5 the pointer's events come in frames, from 8 the wheel in 120ths of a notch
        let seat_version = globals.iter().find(|g| g.1 == "wl_seat").map_or(0, |g| g.2.min(8));
        // the pointer's shape by its name, where the compositor draws them
        let shapes = bind(&mut wl, "wp_cursor_shape_manager_v1", 1).ok();
        // the screen kept on while the program asks (sys::keep_awake), where the compositor can
        let awake = bind(&mut wl, "zwp_idle_inhibit_manager_v1", 1).ok();
        crate::sys::CAN_KEEP_AWAKE.store(awake.is_some(), std::sync::atomic::Ordering::Relaxed);
        let mut inhibitor: Option<u32> = None;
        // the system's clipboard (wlclip), where the compositor has one
        let mut clip = match (seat, bind(&mut wl, "wl_data_device_manager", 3).ok()) {
            (Some(seat), Some(m)) => crate::drawn::wlclip::WlClip::new(&mut wl, m, seat).ok(),
            _ => None,
        };
        let surface = wl.new_id("wl_surface");
        wl.call(compositor, "create_surface", vec![Arg::NewId(surface)], &[])?;
        // the screen's scale (desktop/docs/scaling.md; CLAUDE.md: text drawn at the screen's own
        // pixels, never drawn small and enlarged): the exact one (wp_fractional_scale_v1, 1.5 at
        // 150 %) with a viewport saying the window's size in units; else wl_output's whole one
        // with wl_surface.set_buffer_scale
        let viewporter = bind(&mut wl, "wp_viewporter", 1).ok();
        let fractional = bind(&mut wl, "wp_fractional_scale_manager_v1", 1).ok();
        // a film's pictures on a surface of their own, where the compositor takes them (it says so of wl_shm)
        let subs = bind(&mut wl, "wl_subcompositor", 1).ok();
        let mut film: Option<film::View> = None;
        let viewport = match (viewporter, fractional) {
            (Some(vp), Some(fm)) => {
                let v = wl.new_id("wp_viewport");
                wl.call(vp, "get_viewport", vec![Arg::NewId(v), Arg::Object(surface)], &[])?;
                let f = wl.new_id("wp_fractional_scale_v1");
                wl.call(fm, "get_fractional_scale", vec![Arg::NewId(f), Arg::Object(surface)], &[])?;
                Some(v)
            }
            _ => None,
        };
        let _output = bind(&mut wl, "wl_output", 2).ok();
        let xdg = wl.new_id("xdg_surface");
        wl.call(wm, "get_xdg_surface", vec![Arg::NewId(xdg), Arg::Object(surface)], &[])?;
        let top = wl.new_id("xdg_toplevel");
        wl.call(xdg, "get_toplevel", vec![Arg::NewId(top)], &[])?;
        wl.call(top, "set_title", vec![Arg::String(Some(title.into()))], &[])?;
        wl.call(top, "set_app_id", vec![Arg::String(Some(app_id.into()))], &[])?;
        // whether the window is in full screen, as the desktop's last configure said (Order::Fullscreen asks for it and back)
        let mut full_screen = false;
        if prog.one_size() {
            // its least is its most: how xdg_shell says a window has one size
            let [w, h] = first_size(prog).map(|v| Arg::Int(v.max(1)));
            wl.call(top, "set_min_size", vec![w.clone(), h.clone()], &[])?;
            wl.call(top, "set_max_size", vec![w, h], &[])?;
        } else if prog.maximized() {
            wl.call(top, "set_maximized", vec![], &[])?;
        } else if prog.own_size() {
            // said before the window is there: not to fill the screen
            wl.call(top, "unset_maximized", vec![], &[])?;
        }
        // Phai Desktop draws the window's frame: its title and its three buttons (minimize,
        // maximize, close) as every window has them (the owner, 2026-12-06: "ทุกหน้าต่าง จะต้องมี
        // max/min/close"); a frameless program draws its own top row
        if !prog.frameless() {
            if let Ok(deco) = bind(&mut wl, "zxdg_decoration_manager_v1", 1) {
                let td = wl.new_id("zxdg_toplevel_decoration_v1");
                wl.call(deco, "get_toplevel_decoration", vec![Arg::NewId(td), Arg::Object(top)], &[])?;
                wl.call(td, "set_mode", vec![Arg::Uint(2)], &[])?;
            }
        }
        wl.call(surface, "commit", vec![], &[])?;

        let [fw, fh] = first_size(prog);
        let (mut w, mut h) = (fw.max(1), fh.max(1));
        let mut configured = false;
        let mut bufs: Option<Buffers> = None;
        let mut canvas = Canvas::new(w as usize, h as usize);
        let mut look = new_look();
        // only what changed is drawn again (buffer.rs); each of the two buffers the compositor
        // takes in turn keeps what it has not been given since it was last written (its age)
        let mut buffer = Buffer::new();
        let mut owed: [Vec<CRect>; 2] = Default::default();
        let mut springs = Springs::default();
        let mut stepped = Instant::now();
        let started = Instant::now();
        // the form's units to the window's pixels (below 1: drawn smaller to fit, fit_to)
        let mut fit = 1.0f32;
        // device pixels per window unit (1.5 at 150 %); the buffer is the window's size times it
        let mut dev = 1.0f32;
        let px = |v: i32, dev: f32| ((v as f32) * dev).round().max(1.0) as i32;
        let (mut ptr, mut pointer, mut keyboard) = ((-1i32, -1i32), 0u32, 0u32);
        let (mut shift, mut ctrl, mut alt, mut alt_alone, mut group) = (false, false, false, false, 0u32);
        // the pointer's place in the window's own units, the last enter's serial, the shape shown
        let mut at = (-1.0f32, -1.0f32);
        let (mut entered, mut shaper, mut shape_shown) = (0u32, 0u32, None::<Cursor>);
        let mut axes = wlpointer::Axes::default();
        // a frameless window: as the desktop says it is, the last press on its top row, the button held
        let (mut maximized, mut row_pressed, mut held_button) = (prog.maximized(), None::<Instant>, None::<usize>);
        // the top row or an edge took the press: its letting go is not the program's either
        let mut frame_took = false;
        // the frame the compositor has not asked the next of yet (none while the window is not seen)
        let mut frame: Option<(u32, Instant)> = None;
        let mut dirty = true;
        // whether the seat has a touch screen; when `phai_ui::device` was last told
        let (mut touch, mut told) = (None::<bool>, None::<Instant>);
        // the person's look (แผงควบคุม › ปรับแต่ง): read now, then followed at most once a second, so
        // a theme chosen recolours this window too
        let mut follow = phai_surface::look::Follow::person();
        follow.poll_with(Instant::now(), || crate::os::app::now().hour as u8);
        // the title shown, set again whenever the program's own changes (a folder opened in ไฟล์,
        // "(ผู้ดูแลเครื่อง)" in a window run as the keeper)
        let mut shown_title = title.to_string();
        // a held key said again as the compositor says (repeat_info); Wayland leaves it to the program
        let mut repeat = crate::sys::KeyRepeat::default();
        loop {
            let Some(mut evs) = wl.read()? else { return Ok(()) };
            // a repeat is the key again with Wayland's own word for it (key_state "repeated", 2)
            if let Some((code, serial)) = repeat.due(Instant::now()) {
                evs.push(Event { object: keyboard, interface: "wl_keyboard", name: "key", args: vec![Arg::Uint(serial), Arg::Uint(0), Arg::Uint(code), Arg::Uint(2)], fds: vec![] });
            }
            for e in &evs {
                // the clipboard's own events (a source's descriptor is taken by it)
                if clip.as_mut().is_some_and(|c| c.event(&mut wl, e)) {
                    // told at once: an offer let go must not be asked for by what comes next
                    if let Some(read) = clip.as_mut().and_then(|c| c.reader_if_changed(&wl)) {
                        prog.clipboard(read);
                        dirty |= prog.clipboard_changed();
                    }
                    continue;
                }
                match (e.interface, e.name) {
                    ("xdg_wm_base", "ping") => wl.call(wm, "pong", vec![Arg::Uint(e.uint(0))], &[])?,
                    ("xdg_toplevel", "close") => {
                        prog.closing();
                        return Ok(());
                    }
                    ("wl_callback", "done") if frame.is_some_and(|f| f.0 == e.object) => frame = None,
                    ("xdg_toplevel", "configure") => {
                        // the states (xdg_toplevel.state): maximized 1, fullscreen 2
                        if let Some(Arg::Array(states)) = e.args.get(2) {
                            let was = maximized;
                            maximized = states.chunks_exact(4).any(|s| matches!(u32::from_le_bytes([s[0], s[1], s[2], s[3]]), 1 | 2));
                            dirty |= was != maximized;
                            let now = states.chunks_exact(4).any(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) == 2);
                            if now != full_screen {
                                full_screen = now;
                                // no frame, so no frost of the desktop's behind it: its own ground, or the window under it shows
                                // through (the owner's Dell, 2026-12-28: two icons of phai-files over a film's buttons)
                                set_ground(if now || prog.frameless() { Ground::Solid } else { Ground::Clear });
                                buffer.invalidate();
                                prog.full_screen(now);
                                dirty = true;
                            }
                        }
                        // a form that cannot grow smaller by its anchors (a calculator's keys) is
                        // drawn smaller, sharp, when the room it is given is too small
                        // a dialog is never larger than its form, and smaller only where the screen is
                        let most = if prog.one_size() { first_size(prog) } else { [i32::MAX; 2] };
                        let (cw, ch, sc) = if e.int(0) > 0 && e.int(1) > 0 { fit_prog(prog, e.int(0).min(most[0]), e.int(1).min(most[1]), maximized) } else { (0, 0, fit) };
                        fit = sc;
                        if cw > 0 && ch > 0 && (cw, ch) != (w, h) {
                            (w, h) = (cw, ch);
                            canvas = Canvas::new(px(w, dev) as usize, px(h, dev) as usize);
                            resized(&mut look);
                            bufs = None;
                        }
                        set_scale(fit * dev);
                    }
                    // the screen's size: wl_output's current mode (flags bit 0), in its own pixels
                    ("wl_output", "mode") if e.uint(0) & 1 != 0 => {
                        WL_PLACE.lock().unwrap_or_else(|p| p.into_inner()).screen = Some((e.int(1), e.int(2)));
                    }
                    ("xdg_surface", "configure") => {
                        WL_PLACE.lock().unwrap_or_else(|p| p.into_inner()).window = Some((canvas.w as i32, canvas.h as i32));
                        wl.call(xdg, "ack_configure", vec![Arg::Uint(e.uint(0))], &[])?;
                        configured = true;
                        dirty = true;
                    }
                    // the screen's scale: the exact one, or (without it) wl_output's whole one
                    ("wp_fractional_scale_v1", "preferred_scale") | ("wl_output", "scale") => {
                        let exact = e.interface == "wp_fractional_scale_v1";
                        if exact == viewport.is_some() {
                            let d = if exact { e.uint(0) as f32 / 120.0 } else { e.int(0) as f32 };
                            let d = d.clamp(1.0, 4.0);
                            if (d - dev).abs() > 0.001 {
                                dev = d;
                                if !exact {
                                    wl.call(surface, "set_buffer_scale", vec![Arg::Int(dev as i32)], &[])?;
                                }
                                canvas = Canvas::new(px(w, dev) as usize, px(h, dev) as usize);
                                resized(&mut look);
                                bufs = None;
                                set_scale(fit * dev);
                                dirty = true;
                            }
                        }
                    }
                    ("wl_display", "delete_id") => wl.forget(e.uint(0)),
                    ("wl_display", "error") => return Err(io::Error::other(format!("the compositor says: {}", e.string(2)))),
                    ("wl_shm", "format") if e.uint(0) == film::NV12 && subs.is_some() && viewporter.is_some() => {
                        crate::sys::SHOWS_FILMS.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    ("wl_buffer", "release") => {
                        if let Some(f) = film.as_mut() {
                            f.released(e.object);
                        }
                        if let Some(b) = bufs.as_mut() {
                            if let Some(k) = b.ids.iter().position(|id| *id == e.object) {
                                b.busy[k] = false;
                            }
                        }
                    }
                    ("wl_seat", "capabilities") => {
                        let caps = e.uint(0);
                        touch = Some(caps & 4 != 0);
                        if caps & 1 != 0 && pointer == 0 {
                            pointer = wl.new_id("wl_pointer");
                            wl.call(e.object, "get_pointer", vec![Arg::NewId(pointer)], &[])?;
                            if let Some(m) = shapes {
                                shaper = wl.new_id("wp_cursor_shape_device_v1");
                                wl.call(m, "get_pointer", vec![Arg::NewId(shaper), Arg::Object(pointer)], &[])?;
                            }
                        }
                        if caps & 2 != 0 && keyboard == 0 {
                            keyboard = wl.new_id("wl_keyboard");
                            wl.call(e.object, "get_keyboard", vec![Arg::NewId(keyboard)], &[])?;
                        }
                    }
                    ("wl_pointer", "enter") => {
                        ptr = ((e.fixed(2) as f32 / fit) as i32, (e.fixed(3) as f32 / fit) as i32);
                        at = (e.fixed(2) as f32, e.fixed(3) as f32);
                        // the shape is the program's to say each time the pointer comes in
                        (entered, shape_shown) = (e.uint(0), None);
                        dirty |= own_row(prog, full_screen);
                    }
                    ("wl_pointer", "motion") => {
                        if own_row(prog, full_screen) {
                            // over the window's own buttons: drawn again as one lights or goes out
                            let on = |p: (f32, f32)| frame::window_buttons(canvas.w as i32).iter().position(|r| r.contains((p.0 * dev) as i32, (p.1 * dev) as i32));
                            dirty |= on(at) != on((e.fixed(1) as f32, e.fixed(2) as f32));
                        }
                        at = (e.fixed(1) as f32, e.fixed(2) as f32);
                        ptr = ((e.fixed(1) as f32 / fit) as i32, (e.fixed(2) as f32 / fit) as i32);
                        let mut s = Surface { c: &mut canvas, look: &mut look };
                        dirty |= moved_with(prog, &mut s, units(w, h, fit), ptr.0, ptr.1);
                    }
                    ("wl_pointer", "leave") => {
                        // nothing stays lit under a pointer that left (a list row's tools)
                        (ptr, at, held_button) = ((-1, -1), (-1.0, -1.0), None);
                        dirty |= moved(prog, units(w, h, fit), -1, -1) | own_row(prog, full_screen);
                    }
                    // the mouse's side buttons: back and forward, as Windows' WM_APPCOMMAND
                    // a window under one of its program's dialogs: no presses, wheels or keys (let go still: nothing stays held)
                    ("wl_pointer", "button") if prog.inert() && e.uint(3) == 1 => {}
                    ("wl_pointer", n) if prog.inert() && n.starts_with("axis") => {}
                    ("wl_keyboard", "key") if prog.inert() && e.uint(3) != 0 => {}
                    ("wl_pointer", "button") if crate::sys::AppCommand::from_evdev(e.uint(2)).is_some() => {
                        if e.uint(3) == 1 {
                            dirty |= crate::sys::AppCommand::from_evdev(e.uint(2)).is_some_and(|c| prog.app_command(c));
                        }
                    }
                    ("wl_pointer", "button") => {
                        let (button, down) = (e.uint(2), e.uint(3) == 1);
                        if let Some(c) = clip.as_mut() {
                            c.input(e.uint(0));
                        }
                        alt_alone = false;
                        // a frameless window's own frame: its edges and top row given to the desktop to pull,
                        // its buttons pressed here (let go on the same one)
                        if (own_row(prog, full_screen) || held_button.is_some()) && button == phai_input::BTN_LEFT as u32 {
                            let area = units(w, h, fit);
                            let drag: Vec<Rect> = if full_screen { full_row_free(prog, area, ptr.0, ptr.1).into_iter().collect() } else { prog.drag_rects(area) };
                            let drag: Vec<Rect> = drag.into_iter().map(|r| in_pixels(r, fit * dev)).collect();
                            let part = frame::hit((at.0 * dev) as i32, (at.1 * dev) as i32, canvas.w as i32, canvas.h as i32, maximized, &drag);
                            let was = held_button.take();
                            if std::mem::take(&mut frame_took) && !down {
                                continue;
                            }
                            frame_took = down && matches!(part, frame::Part::Edge(_) | frame::Part::Drag);
                            match (part, down) {
                                (frame::Part::Edge(edges), true) => {
                                    if let Some(seat) = seat {
                                        wl.call(top, "resize", vec![Arg::Object(seat), Arg::Uint(e.uint(0)), Arg::Uint(edges)], &[])?;
                                    }
                                    continue;
                                }
                                (frame::Part::Drag, true) => {
                                    if row_pressed.take().is_some_and(|t| t.elapsed() < crate::sys::double_click_time()) {
                                        wl.call(top, larger_or_back(full_screen, maximized), vec![], &[])?;
                                    } else if full_screen {
                                        row_pressed = Some(Instant::now());
                                    } else if let Some(seat) = seat {
                                        row_pressed = Some(Instant::now());
                                        wl.call(top, "move", vec![Arg::Object(seat), Arg::Uint(e.uint(0))], &[])?;
                                    }
                                    continue;
                                }
                                (frame::Part::Button(i), true) => {
                                    held_button = Some(i);
                                    continue;
                                }
                                (frame::Part::Button(i), false) if was == Some(i) => {
                                    match i {
                                        0 => wl.call(top, "set_minimized", vec![], &[])?,
                                        1 => wl.call(top, larger_or_back(full_screen, maximized), vec![], &[])?,
                                        _ => {
                                            prog.closing();
                                            return Ok(());
                                        }
                                    }
                                    continue;
                                }
                                // pressed on one of its buttons, let go elsewhere: nothing
                                (_, false) if was.is_some() => continue,
                                _ => {}
                            }
                        }
                        let mut s = Surface { c: &mut canvas, look: &mut look };
                        dirty |= press(prog, &mut s, units(w, h, fit), ptr.0, ptr.1, button, down);
                    }
                    // the wheel and the touchpad: what comes together counted together (wlpointer.rs)
                    ("wl_pointer", n) if n.starts_with("axis") || n == "frame" => {
                        axes.event(e);
                        if let Some((dx, dy)) = if n == "frame" || seat_version < 5 { axes.take() } else { None } {
                            let mut s = Surface { c: &mut canvas, look: &mut look };
                            dirty |= wheel_with(prog, &mut s, units(w, h, fit), ptr.0, ptr.1, dx, dy, ctrl);
                        }
                    }
                    ("wl_keyboard", "keymap") => {
                        for fd in &e.fds {
                            phai_wayland::socket::close_fd(*fd);
                        }
                    }
                    ("wl_keyboard", "repeat_info") => repeat.set(e.int(0), e.int(1)),
                    // the keyboard gone to another window: nothing held, nothing repeating, no Alt alone
                    ("wl_keyboard", "leave") => {
                        repeat.stop();
                        (shift, ctrl, alt, alt_alone) = (false, false, false, false);
                        set_mods(false, false);
                        dirty |= prog.keys_let_go();
                    }
                    // and come back: drawn again (the caret, the focused row)
                    ("wl_keyboard", "enter") => dirty = true,
                    ("wl_keyboard", "modifiers") => {
                        // the modifiers held: Shift 1, Control 4, Alt (Mod1) 8 (XKB's)
                        shift = e.uint(1) & 1 != 0;
                        ctrl = e.uint(1) & 4 != 0;
                        alt = e.uint(1) & 8 != 0;
                        set_mods(shift, ctrl);
                        group = e.uint(4);
                    }
                    // Alt let go with nothing pressed since it went down: Alt alone (KeyTips)
                    ("wl_keyboard", "key") if e.uint(3) == 0 => {
                        repeat.up(e.uint(2));
                        let code = e.uint(2) as u16;
                        dirty |= prog.raw_key(RawKey { code, down: false, repeat: false, shift, ctrl, alt, group });
                        if matches!(code, phai_input::KEY_LEFTALT | phai_input::KEY_RIGHTALT) && std::mem::take(&mut alt_alone) {
                            let area = units(w, h, fit);
                            let mut s = Surface { c: &mut canvas, look: &mut look };
                            alt_key(prog, &mut s, area, Alt::Alone);
                            dirty = true;
                        }
                    }
                    // pressed (1) or said again while held (2)
                    ("wl_keyboard", "key") if matches!(e.uint(3), 1 | 2) => {
                        let code = e.uint(2) as u16;
                        if e.uint(3) == 1 {
                            repeat.down(e.uint(2), e.uint(0), Instant::now());
                        }
                        // the program's own first, as it is on the keyboard (a remote desktop sends it on)
                        if prog.live().dialog.is_none() && prog.live().menu.is_none() && prog.raw_key(RawKey { code, down: true, repeat: e.uint(3) == 2, shift, ctrl, alt, group }) {
                            if let Some(c) = clip.as_mut() {
                                c.input(e.uint(0));
                            }
                            alt_alone = false;
                            dirty = true;
                            continue;
                        }
                        // Shift+F10 and the menu key (KEY_COMPOSE): the right button's menu from the keyboard
                        if e.uint(3) == 1 && !alt && !ctrl && (code == 127 || (code == 68 && shift)) {
                            dirty |= context_key(prog, units(w, h, fit));
                            continue;
                        }
                        // a keyboard's media and browser keys: the program's commands, as on Windows
                        if let Some(c) = crate::sys::AppCommand::from_evdev(e.uint(2)) {
                            dirty |= e.uint(3) == 1 && prog.app_command(c);
                            continue;
                        }
                        if let Some(c) = clip.as_mut() {
                            c.input(e.uint(0));
                        }
                        alt_alone = matches!(code, phai_input::KEY_LEFTALT | phai_input::KEY_RIGHTALT);
                        set_key_place(phai_input::US.char(code, false));
                        // Alt with a key: KeyTips, a menu row's shortcut, or the program's
                        if alt {
                            if let Some(a) = alt_of_code(code, shift, ctrl) {
                                let mut s = Surface { c: &mut canvas, look: &mut look };
                                dirty |= alt_key(prog, &mut s, units(w, h, fit), a);
                            }
                            continue;
                        }
                        // Ctrl with a function key: the program's own first, else the plain key as before
                        if let Some(k @ Key::CtrlF(..)) = key_with_ctrl(code, shift, ctrl, group) {
                            if ctrl_f_or_plain(prog, k).is_none() {
                                dirty = true;
                                continue;
                            }
                        }
                        let plain = |k: Key| if let Key::CtrlF(n, _) = k { Key::F(n) } else { k };
                        let taken = key_with_ctrl(code, shift, ctrl, group).map(plain).is_some_and(|k| {
                            let mut s = Surface { c: &mut canvas, look: &mut look };
                            keytip_key(prog, &mut s, units(w, h, fit), k)
                        });
                        if taken {
                            dirty = true;
                            continue;
                        }
                        let dk = key_with_ctrl(e.uint(2) as u16, shift, ctrl, group).map(plain).filter(|k| {
                            let mut s = Surface { c: &mut canvas, look: &mut look };
                            dialog_key(prog, &mut s, *k)
                        });
                        dirty |= dk.is_some();
                        if let Some(k) = key_with_ctrl(e.uint(2) as u16, shift, ctrl, group).map(plain).filter(|k| dk.is_none() && !menu_key_in(prog, units(w, h, fit), *k)) {
                            // the form first (Tab, the text box, list or document with the
                            // keyboard, Ctrl+C / X / V with the system's clipboard), then the program
                            let area = units(w, h, fit);
                            let mut s = Surface { c: &mut canvas, look: &mut look };
                            if !clip_key(prog, &mut s, area, k, &mut clip, &mut wl) && !menu_shortcut(prog, k) {
                                prog.key_with(&mut s, area, k);
                            }
                            dirty = true;
                        }
                    }
                    _ => {}
                }
                for fd in e.fds.iter().filter(|_| e.name != "keymap") {
                    phai_wayland::socket::close_fd(*fd);
                }
            }
            // a text box's menu rows (คัดลอก, วาง...) done as their keys, with the clipboard
            for k in KEYS_LATER.with(|q| std::mem::take(&mut *q.borrow_mut())) {
                let area = units(w, h, fit);
                let mut s = Surface { c: &mut canvas, look: &mut look };
                clip_key(prog, &mut s, area, k, &mut clip, &mut wl);
                dirty = true;
            }
            CLIP_WORDS.with(|c| c.set(clip.as_ref().is_some_and(|c| c.has_words())));
            // words the program copies itself (a คัดลอก button)
            if let Some(words) = prog.clipboard_out() {
                if let Some(c) = clip.as_mut() {
                    let _ = c.copy(&mut wl, &words);
                }
            }
            if let Some(read) = clip.as_mut().and_then(|c| c.reader_if_changed(&wl)) {
                prog.clipboard(read);
                dirty |= prog.clipboard_changed();
            }
            // what the program asks of its window (ปิดหน้าต่าง from its menu)
            while let Some(o) = prog.order() {
                match o {
                    Order::Close => {
                        prog.closing();
                        return Ok(());
                    }
                    Order::Minimize => wl.call(top, "set_minimized", vec![], &[])?,
                    // full screen and back, as on Windows (a video player's, a slideshow's); the
                    // desktop answers with a configure at the screen's size (no output: its choice)
                    Order::Fullscreen => {
                        // `full_screen` is what the desktop answered, never what was asked
                        if !full_screen {
                            wl.call(top, "set_fullscreen", vec![Arg::Object(0)], &[])?
                        } else {
                            wl.call(top, "unset_fullscreen", vec![], &[])?
                        }
                    }
                    _ => {}
                }
                dirty = true;
            }
            // the pointer's shape where it is, said when it changes
            if pointer != 0 && at.0 >= 0.0 {
                let area = units(w, h, fit);
                let mut c = cursor_at(prog, area, ptr.0, ptr.1);
                if own_row(prog, full_screen) {
                    match frame::hit((at.0 * dev) as i32, (at.1 * dev) as i32, canvas.w as i32, canvas.h as i32, maximized, &[]) {
                        frame::Part::Edge(edges) => c = frame::edge_cursor(edges),
                        frame::Part::Button(_) => c = Cursor::Default,
                        _ => {}
                    }
                }
                if shape_shown != Some(c) {
                    shape_shown = Some(c);
                    match wlpointer::shape(c) {
                        Some(n) if shaper != 0 => wl.call(shaper, "set_shape", vec![Arg::Uint(entered), Arg::Uint(n)], &[])?,
                        // hidden; a compositor without the shapes keeps its own arrow
                        None => wl.call(pointer, "set_cursor", vec![Arg::Uint(entered), Arg::Object(0), Arg::Int(0), Arg::Int(0)], &[])?,
                        _ => {}
                    }
                }
            }
            // the springs: what is under the pointer swells, what is not springs back
            let form = *prog.form();
            let area = units(w, h, fit);
            let mut on = form.hover_keys(area, prog.live(), ptr.0, ptr.1);
            on.extend(dialog_hover(prog, &mut Surface { c: &mut canvas, look: &mut look }, area, ptr.0, ptr.1));
            on.extend(form.chip_hover_keys(&mut Surface { c: &mut canvas, look: &mut look }, area, prog.live(), ptr.0, ptr.1));
            for k in &on {
                springs.aim(k, 1.0);
            }
            springs.rest_all_but(&on);
            form.aim(prog.live(), &mut springs);
            let dt = stepped.elapsed().as_secs_f32().min(0.05);
            stepped = Instant::now();
            // the pointer resting on an open menu's scroll arrow: its rows go by
            dirty |= menu_rest(prog, area, ptr.0, ptr.1, dt);
            // the caret blinks: drawn again as it turns on and off
            let phase = started.elapsed().as_secs_f32();
            let blink = prog.live().focus.is_some() && ((phase * 2.0).fract() < 0.6) != ((prog.live().phase * 2.0).fract() < 0.6);
            prog.live_mut().phase = phase;
            // the person's look changed: everything drawn again in it
            if follow.poll_with(Instant::now(), || crate::os::app::now().hour as u8) {
                buffer.invalidate();
                // Phai's own light or dark, as Windows' setting is told
                let _ = prog.system_dark(super::system_dark());
                dirty = true;
            }
            // what only a window hears, for `phai_ui::device` (once a second)
            if told.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                told = Some(Instant::now());
                let mode = WL_PLACE.lock().unwrap_or_else(|p| p.into_inner()).screen;
                crate::os::device::told(crate::os::device::Window {
                    screen: crate::os::device::design_screen(mode, dev),
                    pixel_ratio: Some(dev),
                    touch,
                    dark: Some(super::system_dark()),
                    // a frame asked for half a second ago and not answered: nobody sees the window
                    visible: Some(!frame.is_some_and(|f| f.1.elapsed() >= Duration::from_millis(500))),
                });
            }
            // every part asked each time (a busy program still needs its tick: Phai Browser loads in it)
            let (stepped_springs, moving, ticked) = (springs.step(dt), prog.moving(), prog.tick());
            let docs = form.doc_auto_step(area, prog.live_mut(), dt) | ribbon_tip_step(prog, area);
            if stepped_springs || moving || ticked || blink || docs {
                dirty = true;
            }
            if let Some(manager) = awake {
                match (crate::sys::AWAKE.load(std::sync::atomic::Ordering::Relaxed), inhibitor) {
                    (true, None) => {
                        let id = wl.new_id("zwp_idle_inhibitor_v1");
                        wl.call(manager, "create_inhibitor", vec![Arg::NewId(id), Arg::Object(surface)], &[])?;
                        inhibitor = Some(id);
                    }
                    (false, Some(id)) => {
                        wl.call(id, "destroy", vec![], &[])?;
                        inhibitor = None;
                    }
                    _ => {}
                }
            }
            // not seen (minimized, covered): the compositor asks for no next frame, and none is drawn; a second
            // without a word, and it is drawn all the same (a compositor that forgets must not stop a program)
            if !(configured && dirty) || frame.is_some_and(|f| f.1.elapsed() < Duration::from_secs(1)) {
                continue;
            }
            let (bw, bh) = (px(w, dev), px(h, dev));
            if bufs.as_ref().is_none_or(|b| (b.w, b.h) != (bw, bh)) {
                if let Some(old) = bufs.take() {
                    for id in old.ids {
                        wl.call(id, "destroy", vec![], &[])?;
                    }
                    wl.call(old.pool, "destroy", vec![], &[])?;
                }
                bufs = Some(buffers(&mut wl, shm, bw, bh)?);
                // new buffers hold nothing yet: all of it, into both
                buffer.invalidate();
                // the window's size in units, its buffer in the screen's pixels
                if let Some(v) = viewport {
                    wl.call(v, "set_destination", vec![Arg::Int(w), Arg::Int(h)], &[])?;
                }
            }
            let now_title = prog.title().unwrap_or_else(|| title.to_string());
            if now_title != shown_title {
                wl.call(top, "set_title", vec![Arg::String(Some(now_title.clone()))], &[])?;
                shown_title = now_title;
            }
            let Some(b) = bufs.as_mut() else { continue };
            let Some(k) = b.busy.iter().position(|x| !x) else { continue };
            if (canvas.w, canvas.h) != (bw as usize, bh as usize) {
                buffer.invalidate();
            }
            // a film first: `paint` then knows whether it is to draw it
            let mut left = film.as_ref().is_some_and(|f| f.is_on());
            if crate::sys::shows_films() {
                let under = prog.live().menu.is_some() || prog.live().dialog.is_some();
                if let (Some(f), Some(subs), Some(vp)) = (prog.film(units(w, h, fit), under), subs, viewporter) {
                    if film.is_none() {
                        film = Some(film::View::new(&mut wl, compositor, subs, vp, shm, surface)?);
                    }
                    if let Some(v) = film.as_mut() {
                        v.show(&mut wl, &f, fit)?;
                    }
                    left = false;
                }
            }
            // a frameless window's own buttons and edge over the form, as on Windows
            let (frameless, theme, cw, ch) = (own_row(prog, full_screen), prog.live().theme, canvas.w as i32, canvas.h as i32);
            let at_px = ((at.0 * dev).floor() as i32, (at.1 * dev).floor() as i32);
            let damage = buffer.render(&mut canvas, &mut look, prog, Some(&springs), fit * dev, &mut |p| {
                if frameless {
                    frame::draw_buttons(p, cw, at_px, maximized, &theme);
                    if !maximized {
                        phai_surface::edge(p, Rect::new(0, 0, cw, ch), &theme);
                    }
                }
            });
            if damage.is_empty() {
                // the same picture again: nothing to send, but the next one waits for the screen all the same (a
                // busy program that changes nothing was drawn without end, minimized too; 2026-12-26)
                let next = wl.new_id("wl_callback");
                wl.call(surface, "frame", vec![Arg::NewId(next)], &[])?;
                frame = Some((next, Instant::now()));
                wl.call(surface, "commit", vec![], &[])?;
                if let Some(v) = film.as_mut().filter(|_| left) {
                    v.hide(&mut wl)?;
                }
                dirty = false;
                continue;
            }
            for o in owed.iter_mut() {
                if damage.full {
                    *o = vec![CRect::new(0, 0, bw, bh)];
                } else {
                    o.extend_from_slice(&damage.rects);
                    // never more than a few: past that the whole buffer is written
                    if o.len() > 4 * buffer::MOST {
                        *o = vec![CRect::new(0, 0, bw, bh)];
                    }
                }
            }
            // the rows of every part this buffer lacks, written into it
            let base = (k * b.size / 2) as u64;
            for r in std::mem::take(&mut owed[k]) {
                let r = r.intersect(&CRect::new(0, 0, bw, bh));
                if r.is_empty() {
                    continue;
                }
                if r.x == 0 && r.w == bw {
                    let rows = &canvas.px[r.y as usize * canvas.w..(r.y + r.h) as usize * canvas.w];
                    let bytes: Vec<u8> = rows.iter().flat_map(|p| p.to_le_bytes()).collect();
                    b.file.write_all_at(&bytes, base + (r.y as usize * canvas.w * 4) as u64)?;
                    continue;
                }
                for y in r.y..r.bottom() {
                    let a = y as usize * canvas.w + r.x as usize;
                    let bytes: Vec<u8> = canvas.px[a..a + r.w as usize].iter().flat_map(|p| p.to_le_bytes()).collect();
                    b.file.write_all_at(&bytes, base + (a * 4) as u64)?;
                }
            }
            b.busy[k] = true;
            wl.call(surface, "attach", vec![Arg::Object(b.ids[k]), Arg::Int(0), Arg::Int(0)], &[])?;
            // the compositor is told only what changed since the frame it shows (wl_surface v4)
            for r in &damage.rects {
                wl.call(surface, "damage_buffer", vec![Arg::Int(r.x), Arg::Int(r.y), Arg::Int(r.w), Arg::Int(r.h)], &[])?;
            }
            let next = wl.new_id("wl_callback");
            wl.call(surface, "frame", vec![Arg::NewId(next)], &[])?;
            frame = Some((next, Instant::now()));
            wl.call(surface, "commit", vec![], &[])?;
            // the window has the film in it now
            if let Some(v) = film.as_mut().filter(|_| left) {
                v.hide(&mut wl)?;
            }
            dirty = false;
        }
    }

    /// A rectangle of the form's units in the window's pixels.
    fn in_pixels(r: Rect, sc: f32) -> Rect {
        Rect::new((r.x as f32 * sc) as i32, (r.y as f32 * sc) as i32, (r.w as f32 * sc).ceil() as i32, (r.h as f32 * sc).ceil() as i32)
    }

    /// A key for the form with the system's clipboard: Ctrl+V reads it first (only then: a paste
    /// may wait on another program), Ctrl+C and Ctrl+X give it the words the form copied.
    fn clip_key(prog: &mut dyn Program, s: &mut dyn Painter, area: Rect, k: Key, clip: &mut Option<crate::drawn::wlclip::WlClip>, wl: &mut Wl) -> bool {
        let Some(c) = clip.as_mut() else { return form_key(prog, s, area, k, None) };
        let pasted = if k == Key::Ctrl('v', false) && prog.live().focus.as_ref().is_some_and(|f| prog.live().edits.contains_key(f)) { c.paste(wl) } else { None };
        let copied = std::cell::RefCell::new(None::<String>);
        let get = || pasted.clone();
        let set = |w: &str| *copied.borrow_mut() = Some(w.to_string());
        let took = form_key(prog, s, area, k, Some((&get, &set)));
        if let Some(w) = copied.into_inner() {
            let _ = c.copy(wl, &w);
        }
        took
    }

    #[allow(dead_code)]
    fn _events_are_events(_: &Event) {}
}

/// Opens the program's window on Phai Desktop and runs until it is closed.
#[cfg(unix)]
pub fn run(title: &str, app_id: &str, prog: &mut dyn Program) -> std::io::Result<()> {
    run_unix::run(title, app_id, prog)
}

#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub use crate::taskbar;

/// Opens the program's window on Windows and runs until it is closed.
#[cfg(windows)]
pub fn run(title: &str, app_id: &str, prog: &mut dyn Program) -> std::io::Result<()> {
    win::run(title, app_id, prog)
}

/// Asks Phai Desktop (or Server) to run something as root after the owner's password, through the
/// session's `$XDG_RUNTIME_DIR/phai-ask` (phai-display's; only the person logged in may use it):
/// `["files", "/etc"]` (ไฟล์ as the machine's keeper), `["notes", PATH, DRAFT]` (สมุดจด, with what was
/// typed), `["share", DIR]`, `["unshare", DIR]`, `["font", FILE]`, `["unfont", DIR, FAMILY]`. The window
/// asks the password; this returns at once and hears no answer ([`ask_owner_answered`] does).
pub fn ask_owner(request: &[&str]) -> std::io::Result<()> {
    ask_owner_answered(request).map(|_| ())
}

/// [`ask_owner`], and the connection kept: the program reads what became of its request with
/// [`OwnerAsked::answers`] (in its tick; never waiting), so it can say "not done" when the owner
/// cancels, and "done" or "failed" when the job run as root ends.
pub fn ask_owner_answered(request: &[&str]) -> std::io::Result<OwnerAsked> {
    if request.iter().any(|p| p.chars().any(|c| c.is_control())) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "a request with a control character"));
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no XDG_RUNTIME_DIR"))?;
        let mut s = std::os::unix::net::UnixStream::connect(std::path::Path::new(&dir).join("phai-ask"))?;
        s.write_all(format!("{}\n", request.join("\t")).as_bytes())?;
        s.set_nonblocking(true)?;
        Ok(OwnerAsked { stream: s, got: Vec::new(), ended: false })
    }
    #[cfg(not(unix))]
    {
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "only on Phai OS"))
    }
}

/// What Phai Desktop answered a request (a line each on its connection; phai-display's
/// `shell::ASK_NO`, `ASK_YES`, `ASK_DONE`, `ASK_FAILED`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerAnswer {
    /// Not done: the password window cancelled or closed, another request in its place, or a
    /// request it does not know.
    No,
    /// The password was right: it runs as root now.
    Yes,
    /// What ran as root has ended: true when it did what was asked.
    Done(bool),
}

/// A request made with [`ask_owner_answered`], its answers read as they come.
pub struct OwnerAsked {
    #[cfg(unix)]
    stream: std::os::unix::net::UnixStream,
    got: Vec<u8>,
    ended: bool,
}

impl OwnerAsked {
    /// The answers that came since last looked; nothing while the owner is still typing. Nothing
    /// more once the other end is gone ([`OwnerAsked::ended`]: a Phai Desktop that does not answer,
    /// the session ended): the program then looks for itself whether it was done.
    pub fn answers(&mut self) -> Vec<OwnerAnswer> {
        #[cfg(unix)]
        while !self.ended {
            use std::io::Read;
            let mut buf = [0u8; 256];
            match self.stream.read(&mut buf) {
                Ok(0) => self.ended = true,
                Ok(n) => {
                    self.got.extend_from_slice(&buf[..n]);
                    // answers are a few short lines: more than this is no answer of Phai's
                    if self.got.len() > 4096 {
                        self.got.clear();
                        self.ended = true;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => self.ended = true,
            }
        }
        answers_in(&mut self.got)
    }

    /// No answer can come any more (the other end closed its connection).
    pub fn ended(&self) -> bool {
        self.ended
    }
}

/// The whole lines in `got` read as answers and taken out (a line not yet whole stays; a word not
/// known is passed over).
fn answers_in(got: &mut Vec<u8>) -> Vec<OwnerAnswer> {
    let Some(end) = got.iter().rposition(|&b| b == b'\n') else { return Vec::new() };
    let lines: Vec<u8> = got.drain(..=end).collect();
    String::from_utf8_lossy(&lines)
        .lines()
        .filter_map(|l| match l.trim() {
            "no" => Some(OwnerAnswer::No),
            "yes" => Some(OwnerAnswer::Yes),
            "done" => Some(OwnerAnswer::Done(true)),
            "failed" => Some(OwnerAnswer::Done(false)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod owner_tests {
    use super::*;

    /// Answers a line each, read as they come: a line cut in two waits for its end; a word not
    /// known is passed over.
    #[test]
    fn the_owner_s_answers_are_read_by_line() {
        let mut got = b"yes\ndo".to_vec();
        assert_eq!(answers_in(&mut got), [OwnerAnswer::Yes]);
        assert_eq!(got, b"do");
        assert!(answers_in(&mut got).is_empty(), "no whole line yet");
        got.extend_from_slice(b"ne\nfailed\r\nwhat\nno\n");
        assert_eq!(answers_in(&mut got), [OwnerAnswer::Done(true), OwnerAnswer::Done(false), OwnerAnswer::No]);
        assert!(got.is_empty());
        assert!(ask_owner_answered(&["font", "/a\nb"]).is_err(), "a control character is never sent");
    }
}

/// Wakes the window's loop at once, from any thread (the program's tick then runs, without
/// waiting for the next frame's time): for work on other threads that has something to show.
pub fn wake() {
    #[cfg(windows)]
    win::wake();
}

/// How many times a second the screen shows a new picture (60 where it cannot be known): a
/// program that draws its own frames shows no more than that many.
pub fn refresh_rate() -> u32 {
    #[cfg(windows)]
    return win::refresh_rate();
    #[cfg(not(windows))]
    60
}

/// Writes a picture (R G B A) to a PNG file.
pub fn save_rgba_png(w: u32, h: u32, rgba: &[u8], path: &std::path::Path) -> std::io::Result<()> {
    std::fs::write(path, phai_image::png::encode(&phai_icon::draw::Image { width: w as usize, height: h as usize, rgba: rgba.to_vec() }))
}

/// Writes a canvas (0x00RRGGBB) to a PNG file.
pub fn save_png(c: &Canvas, path: &std::path::Path) -> std::io::Result<()> {
    let rgba: Vec<u8> = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
    std::fs::write(path, phai_image::png::encode(&phai_icon::draw::Image { width: c.w, height: c.h, rgba }))
}

/// A picture wears the person's look, as their windows do (`~/.config/phai/look`, or under
/// `XDG_CONFIG_HOME`: so every theme of a program can be looked at); one the program set stays, and with
/// no such file Phai OS's own.
fn person_look() {
    if phai_surface::look::generation() == 0 {
        phai_surface::look::Follow::person().poll_with(std::time::Instant::now(), || crate::os::app::now().hour as u8);
    }
}

/// A picture of the program's window at the window's scale ([`scale`]: 1.5 for a screen at
/// 150 %), its pixels that many times the form's size.
pub fn picture_scaled(prog: &mut dyn Program, springs: Option<&Springs>) -> Canvas {
    let size = first_size(prog);
    picture_sized(prog, springs, size)
}

/// [`picture_scaled`] of the window at `[w, h]` (the form's units) instead of the size it opens at: a
/// window made bigger or maximized, its controls where their anchors and shares put them.
pub fn picture_sized(prog: &mut dyn Program, springs: Option<&Springs>, [w, h]: [i32; 2]) -> Canvas {
    person_look();
    // as Phai Desktop shows it: the frosted bamboo behind the window
    set_ground(Ground::Frost);
    let s = scale();
    let (pw, ph) = (((w.max(1) as f32) * s).round() as usize, ((h.max(1) as f32) * s).round() as usize);
    let mut c = Canvas::new(pw, ph);
    let mut look = phai_display::look(pw, ph);
    render_at(&mut c, &mut look, prog, springs, s);
    c
}

/// The most a form that scrolls ([`Live::scroll_form`]) is tall when its window opens: a window
/// that fits a screen 768 pixels high with its bars, the rest scrolled to.
pub const SCROLL_FORM_OPENS: i32 = 640;

/// The size a program's window opens at (and its pictures are), in the form's units: its form's;
/// a form that scrolls no taller than [`SCROLL_FORM_OPENS`].
pub fn first_size(prog: &dyn Program) -> [i32; 2] {
    let [w, h] = prog.form().size;
    if prog.live().scroll_form.is_some() {
        return [w, h.min(SCROLL_FORM_OPENS)];
    }
    [w, h]
}

/// A picture of the program's window, for a preview on Windows or a test: its pixels.
pub fn picture(prog: &mut dyn Program, springs: Option<&Springs>) -> Canvas {
    person_look();
    let [w, h] = first_size(prog);
    let mut c = Canvas::new(w.max(1) as usize, h.max(1) as usize);
    let mut look = phai_display::look(w.max(1) as usize, h.max(1) as usize);
    render(&mut c, &mut look, prog, springs);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The screen's place on Wayland: nothing until the screen says its size; then the window at the
    /// corner with its own size, never larger than the screen; a zero or odd mode is not a screen.
    #[test]
    fn the_screen_place_from_what_wayland_said() {
        assert_eq!(wayland_place(&WlPlace::default()), None);
        assert_eq!(wayland_place(&WlPlace { screen: Some((0, 1080)), window: Some((800, 600)) }), None);
        assert_eq!(wayland_place(&WlPlace { screen: Some((-5, 1080)), window: None }), None);
        let full = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let p = wayland_place(&WlPlace { screen: Some((1920, 1080)), window: Some((800, 600)) }).unwrap();
        assert_eq!((p.screen, p.work, p.window), (full, full, Rect { x: 0, y: 0, w: 800, h: 600 }));
        // before the first configure the window is taken as the whole screen
        assert_eq!(wayland_place(&WlPlace { screen: Some((1920, 1080)), window: None }).unwrap().window, full);
        // a window said larger than the screen (two screens, a stale size) is cut to it
        assert_eq!(wayland_place(&WlPlace { screen: Some((1280, 720)), window: Some((4000, -3)) }).unwrap().window, Rect { x: 0, y: 0, w: 1280, h: 0 });
    }

    /// Before the window opens there is no place to tell (Windows: no window yet).
    #[cfg(windows)]
    #[test]
    fn no_screen_place_before_the_window() {
        if win::window() == 0 {
            assert_eq!(screen_place(), None);
        }
    }

    /// Phai Desktop's settings text read for its theme: the line's name, spaces round it, the last line
    /// winning, a comment not read; none or a name not known: the Desktop's own glass.
    #[test]
    fn the_desktop_s_settings_say_its_theme() {
        assert_eq!(desktop_theme("thai_layout = kedmanee\ntheme = light\n"), Theme::LIGHT);
        assert_eq!(desktop_theme("theme=dark"), Theme::DARK);
        assert_eq!(desktop_theme("theme = light\ntheme = phai\n"), Theme::PHAI, "the last one");
        assert_eq!(desktop_theme("# theme = light\n"), Theme::PHAI, "a comment");
        assert_eq!(desktop_theme("theme = sunset\n"), Theme::PHAI, "not known");
        assert_eq!(desktop_theme(""), Theme::PHAI);
        assert_eq!(desktop_theme("themes = dark\nmy_theme = dark\n"), Theme::PHAI, "another key");
    }
    use phai_surface::{Kind, LEFT, TOP};

    /// Windows' high contrast put on: the form in its colours, the program's theme and sheet set
    /// aside; a theme or sheet the program sets meanwhile does not show but is kept; put off: the
    /// program's own back, its latest choice.
    #[test]
    fn the_system_s_contrast_comes_and_goes() {
        let hc = Theme::high_contrast((0, 0, 0), (255, 255, 255), (26, 235, 255));
        let own = phai_surface::sheet::layered("button { color: #ff0000 }", "");
        assert!(own.is_some());
        let mut live = Live { theme: Theme::PHAI, css: own.clone(), ..Live::default() };
        let mut before = None;
        assert!(!follow_contrast(&mut live, None, &mut before), "off: nothing");
        assert!(follow_contrast(&mut live, Some(hc), &mut before));
        assert_eq!(live.theme, hc);
        assert!(live.css.is_none(), "the program's colours set aside");
        assert!(!follow_contrast(&mut live, Some(hc), &mut before), "each turn after: nothing more");
        live.theme = Theme::LIGHT;
        assert!(follow_contrast(&mut live, Some(hc), &mut before));
        assert_eq!(live.theme, hc, "the system's wins while on");
        assert!(follow_contrast(&mut live, None, &mut before));
        assert_eq!(live.theme, Theme::LIGHT, "the program's latest choice back");
        assert!(live.css.as_ref().zip(own.as_ref()).is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b)), "its sheet back");
        assert!(!follow_contrast(&mut live, None, &mut before));
        assert!(before.is_none(), "nothing kept");
    }

    /// Maximizing a window (the owner, 2026-12-09: it froze on its old frame): the look is kept
    /// through a new size, with its fonts and every line already shaped, and the frosted bamboo is
    /// made only for a ground that draws it, once per size.
    #[test]
    fn a_new_size_keeps_the_look_and_makes_the_bamboo_only_when_it_is_drawn() {
        let mut look = new_look();
        assert!(look.frosted.is_empty() && look.wallpaper.is_empty(), "no bamboo at the start");
        assert!(look.icons.is_empty() && look.regular.len() == 3 && look.bold.len() == 3, "no icon drawn yet");
        let mut c = Canvas::new(40, 40);
        Surface { c: &mut c, look: &mut look }.icon("home-16", 2, 2, (0, 0, 0));
        assert!(look.icons.contains_key("home-16") && c.px.iter().any(|&p| p != c.px[0]), "an icon drawn when first wanted");
        look.layouts.insert(("ไผ่".to_string(), 12, false), (Vec::new(), 1.0));
        let c = Canvas::new(300, 200);
        set_ground(Ground::Solid);
        frost_for(&c, &mut look, &Theme::PHAI);
        assert!(look.frosted.is_empty(), "a solid ground (Windows): no bamboo made");
        set_ground(Ground::Frost);
        frost_for(&c, &mut look, &Theme::LIGHT);
        assert!(look.frosted.is_empty(), "a theme that is not glass draws no bamboo");
        frost_for(&c, &mut look, &Theme::PHAI);
        assert_eq!((look.frosted.len(), look.wallpaper.len()), (300 * 200, 300 * 200));
        let made = std::sync::Arc::as_ptr(&look.frosted);
        frost_for(&c, &mut look, &Theme::PHAI);
        assert_eq!(std::sync::Arc::as_ptr(&look.frosted), made, "the same size: not made again");
        // maximized
        let c = Canvas::new(500, 320);
        resized(&mut look);
        assert!(look.frosted.is_empty(), "the old size's bamboo let go");
        assert!(look.layouts.contains_key(&("ไผ่".to_string(), 12, false)), "the shaped lines kept");
        assert!(look.icons.contains_key("home-16") && look.regular.len() == 3);
        frost_for(&c, &mut look, &Theme::PHAI);
        assert_eq!(look.frosted.len(), 500 * 320);
        // drawn: the bamboo shows on the window's ground at the new size
        struct Plain(Live);
        static FORM: Form<'static> = Form { name: "T", title: "", size: [500, 320], controls: &[] };
        impl Program for Plain {
            fn form(&self) -> &Form<'static> { &FORM }
            fn live(&self) -> &Live { &self.0 }
            fn live_mut(&mut self) -> &mut Live { &mut self.0 }
            fn clicked(&mut self, _c: &Control<'static>) {}
        }
        let mut prog = Plain(Live { theme: Theme::PHAI, ..Live::default() });
        let mut c = c;
        render_at(&mut c, &mut look, &mut prog, None, 1.0);
        assert!(c.px.iter().any(|&p| p != c.px[0]), "the frost is drawn");
        // what if: a window of no size, resized many times in a row
        let empty = Canvas::new(0, 0);
        frost_for(&empty, &mut look, &Theme::PHAI);
        for _ in 0..1000 {
            resized(&mut look);
        }
        assert!(look.frosted.is_empty() && look.layouts.len() == 1);
        set_ground(Ground::Solid);
    }


    /// A settings window of pages and parts (Word's Font window): a part changed tells the program
    /// (it draws its preview again, in the box it draws itself), the keys and the wheel reach the
    /// parts, and the answer gives the whole dialog to read.
    #[test]
    fn a_window_of_pages_tells_its_changes_and_is_read_when_answered() {
        use phai_surface::dialogparts::{Page, Part};
        use phai_surface::Dialog;
        struct P(Live, Vec<String>, Option<(String, Dialog)>, u32);
        static FORM: Form<'static> = Form { name: "T", title: "", size: [900, 700], controls: &[] };
        impl Program for P {
            fn form(&self) -> &Form<'static> { &FORM }
            fn live(&self) -> &Live { &self.0 }
            fn live_mut(&mut self) -> &mut Live { &mut self.0 }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn dialog_changed(&mut self, id: &str) { self.1.push(id.into()); }
            fn dialog_closed(&mut self, id: &str, d: Dialog) { self.2 = Some((id.into(), d)); }
            fn paint_part(&mut self, p: &mut dyn Painter, id: &str, r: Rect) {
                assert_eq!(id, "preview");
                p.fill(r, rgba(255, 0, 0, 255));
                self.3 += 1;
            }
        }
        let fonts: Vec<String> = (0..50).map(|i| format!("F{i}")).collect();
        let window = Dialog::with_pages(
            "แบบอักษร",
            vec![Page::new("แบบอักษร").row(vec![Part::list("face", "แบบอักษร", fonts, Some(0), 6, true), Part::number("size", "ขนาด", 16.0, "", 0.5, 1.0, 1638.0, 1)]).row(vec![Part::tick("strike", "ขีดทับ", false)]).row(vec![Part::own("preview", "ตัวอย่าง", 60)]), Page::new("ขั้นสูง")],
            600,
            "ยกเลิก",
            "ตกลง",
        );
        let area = Rect::new(0, 0, 900, 700);
        let mut c = Canvas::new(900, 700);
        let mut look = phai_display::look(900, 700);
        let mut p = P(Live::default(), Vec::new(), None, 0);
        p.0.dialog = Some(window);
        let l = { let mut s = Surface { c: &mut c, look: &mut look }; p.0.dialog.clone().unwrap().layout(&mut s, area) };
        {
            let mut s = Surface { c: &mut c, look: &mut look };
            let up = l.parts[0][1].up.unwrap();
            press(&mut p, &mut s, area, up.x + 3, up.y + 3, phai_input::BTN_LEFT as u32, true);
            let tick = l.parts[1][0].body;
            press(&mut p, &mut s, area, tick.x + 3, tick.y + 3, phai_input::BTN_LEFT as u32, true);
        }
        assert_eq!(p.1, ["size", "strike"], "each change told");
        // the keys reach the part with the keyboard (Shift+Tab back to the list); the wheel scrolls it
        key(&mut p, Key::BackTab, None);
        key(&mut p, Key::BackTab, None);
        key(&mut p, Key::Down, None);
        assert_eq!(p.1.last().map(String::as_str), Some("face"));
        let rows = l.parts[0][0].rows.unwrap();
        assert!(wheel(&mut p, area, rows.x + 4, rows.y + 4, 0.0, 96.0, false));
        assert!(matches!(&p.0.dialog.as_ref().unwrap().pages[0].rows[0][0].kind, phai_surface::DialogPartKind::List(lb) if lb.combo.top == 6));
        // drawn: the program draws its preview in its box, inside the card
        render(&mut c, &mut look, &mut p, None);
        assert_eq!(p.3, 1);
        let pr = l.parts[2][0].body;
        assert_eq!(c.px[((pr.y + pr.h / 2) as usize) * 900 + (pr.x + pr.w / 2) as usize] & 0x00ff_ffff, 0x00ff_0000 & 0x00ff_ffff, "red where the program drew");
        // Enter answers with the whole dialog
        key(&mut p, Key::Enter, None);
        let (id, d) = p.2.take().unwrap();
        assert_eq!((id.as_str(), d.number("size"), d.ticked("strike"), d.text_of("face").as_deref()), ("ok", Some(16.5), Some(true), Some("F1")));
        assert!(p.0.dialog.is_none());
    }

    /// A dialog with fields and ticks (Find and Replace): Tab and a click choose the field that
    /// is typed in, a click turns a tick, and the program hears every text and tick through
    /// `dialog_answer`; a program that knows only `dialog` hears the first field, as before.
    #[test]
    fn a_dialog_with_fields_and_ticks_answers_with_all_of_them() {
        use phai_surface::{Dialog, Edit};
        struct P(Live, Vec<(String, Vec<String>, Vec<(String, bool)>)>);
        static FORM: Form<'static> = Form { name: "T", title: "", size: [600, 500], controls: &[] };
        impl Program for P {
            fn form(&self) -> &Form<'static> { &FORM }
            fn live(&self) -> &Live { &self.0 }
            fn live_mut(&mut self) -> &mut Live { &mut self.0 }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn dialog_answer(&mut self, id: &str, fields: Vec<String>, ticks: Vec<(String, bool)>) {
                self.1.push((id.into(), fields, ticks));
            }
        }
        struct Old(Live, Vec<(String, Option<String>)>);
        impl Program for Old {
            fn form(&self) -> &Form<'static> { &FORM }
            fn live(&self) -> &Live { &self.0 }
            fn live_mut(&mut self) -> &mut Live { &mut self.0 }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn dialog(&mut self, id: &str, typed: Option<String>) { self.1.push((id.into(), typed)); }
        }
        let window = || Dialog {
            title: "แทนที่".into(),
            fields: vec![("ค้นหาคำว่า".into(), Edit::new("ไผ่")), ("แทนที่ด้วย".into(), Edit::new(""))],
            ticks: vec![("case".into(), "ตรงตัวพิมพ์ใหญ่เล็ก".into(), false), ("word".into(), "ทั้งคำเท่านั้น".into(), false)],
            buttons: vec![("cancel".into(), "ยกเลิก".into()), ("all".into(), "แทนที่ทั้งหมด".into()), ("one".into(), "แทนที่".into())],
            cancel: Some(0),
            top: 40,
            ..Dialog::default()
        };
        let area = Rect::new(0, 0, 600, 500);
        let mut c = Canvas::new(600, 500);
        let mut look = phai_display::look(600, 500);
        let mut s = Surface { c: &mut c, look: &mut look };
        let click = |p: &mut dyn Program, s: &mut Surface, r: Rect| press(p, s, area, r.x + 4, r.y + 4, phai_input::BTN_LEFT as u32, true);
        let mut p = P(Live::default(), Vec::new());
        p.0.dialog = Some(window());
        p.0.dialog.as_mut().unwrap().fields[0].1.select_all();
        // typing goes to the first field (its words chosen, so typed over); Tab moves to the second
        for ch in "ไม้".chars() {
            key(&mut p, Key::Char(ch), None);
        }
        key(&mut p, Key::Tab, None);
        for ch in "bamboo".chars() {
            key(&mut p, Key::Char(ch), None);
        }
        // a click on the first field focuses it again; a click on a tick turns it (twice: back)
        let l = p.0.dialog.clone().unwrap().layout(&mut s, area);
        click(&mut p, &mut s, l.fields[0].1);
        assert_eq!(p.0.dialog.as_ref().unwrap().focus, 0);
        key(&mut p, Key::Char('!'), None);
        click(&mut p, &mut s, l.ticks[1]);
        click(&mut p, &mut s, l.ticks[0]);
        click(&mut p, &mut s, l.ticks[0]);
        key(&mut p, Key::BackTab, None);
        assert_eq!(p.0.dialog.as_ref().unwrap().focus, 1, "Shift+Tab goes round");
        // the main button (Enter) answers with everything; the dialog is closed
        key(&mut p, Key::Enter, None);
        assert!(p.0.dialog.is_none());
        let (id, fields, ticks) = p.1.pop().unwrap();
        assert_eq!(id, "one");
        assert_eq!(fields, ["!ไม้", "bamboo"], "the click put the caret at the start");
        assert_eq!(ticks, [("case".to_string(), false), ("word".to_string(), true)]);
        // a button's click answers too, with the ticks as they stood
        p.0.dialog = Some(window());
        let l = p.0.dialog.clone().unwrap().layout(&mut s, area);
        click(&mut p, &mut s, l.ticks[0]);
        click(&mut p, &mut s, l.buttons[1]);
        let (id, _, ticks) = p.1.pop().unwrap();
        assert_eq!((id.as_str(), ticks[0].1), ("all", true));
        // outside everything: nothing happens, the dialog stays (modal)
        p.0.dialog = Some(window());
        press(&mut p, &mut s, area, 2, 2, phai_input::BTN_LEFT as u32, true);
        assert!(p.0.dialog.is_some() && p.1.is_empty());
        // a program that knows only `dialog` hears the first field; a plain prompt as always
        let mut o = Old(Live::default(), Vec::new());
        o.0.dialog = Some(window());
        key(&mut o, Key::Escape, None);
        assert_eq!(o.1.pop(), Some(("cancel".into(), Some("ไผ่".into()))));
        o.0.dialog = Some(Dialog::prompt("a", "b", "ค่า", "ยกเลิก", "ตกลง"));
        key(&mut o, Key::Enter, None);
        assert_eq!(o.1.pop(), Some(("ok".into(), Some("ค่า".into()))));
        o.0.dialog = Some(Dialog::alert("a", "b", "ตกลง"));
        key(&mut o, Key::Enter, None);
        assert_eq!(o.1.pop(), Some(("ok".into(), None)));
    }

    /// In full screen the top row stands in for the title bar while the program shows it: its empty part, not its menus.
    #[test]
    fn a_full_screens_top_row_gives_the_window_back() {
        let bar = Control { kind: Kind::Panel, id: "bar", text: "file | ไฟล์\nview | มุมมอง", bounds: [0, 0, 400, 32], anchor: LEFT | TOP | phai_surface::RIGHT, class: "menubar", image: "", font_size: 0, bold: false, on_click: "" };
        let controls: &'static [Control<'static>] = Box::leak(Box::new([bar]));
        let form: &'static Form<'static> = Box::leak(Box::new(Form { name: "T", title: "", size: [400, 260], controls }));
        struct P(&'static Form<'static>, Live, bool);
        impl Program for P {
            fn form(&self) -> &Form<'static> { self.0 }
            fn live(&self) -> &Live { &self.1 }
            fn live_mut(&mut self) -> &mut Live { &mut self.1 }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn full_row(&self) -> Option<&str> { self.2.then_some("bar") }
        }
        let area = Rect::new(0, 0, 1366, 768);
        let mut p = P(form, Live::default(), true);
        assert!(own_row(&p, true) && !own_row(&p, false), "in a window the desktop's own title bar has them");
        assert_eq!(full_row_free(&p, area, 700, 10), Some(Rect::new(0, 0, 1366, 32)));
        assert_eq!(full_row_free(&p, area, 20, 10), None, "a menu's title is the menu's");
        assert_eq!(full_row_free(&p, area, 700, 40), None, "under it");
        p.2 = false;
        assert!(!own_row(&p, true) && full_row_free(&p, area, 700, 10).is_none(), "a film with its bars away");
        assert_eq!([(true, true), (true, false), (false, true), (false, false)].map(|(f, m)| larger_or_back(f, m)), ["unset_fullscreen", "unset_fullscreen", "unset_maximized", "set_maximized"]);
    }

    /// See-through windows (the owner, 2026-12-06: "พื้นหลังของโปรแกรม ก็ให้มัน โปร่งแสงด้วย", "ปุ่ม ก็
    /// โปร่งใสด้วย"): on a clear ground every kind of control leaves valid premultiplied pixels (no
    /// colour brighter than its alpha, or Phai Desktop would add light where there is none), the
    /// empty window is fully clear, a button is see-through and its words solid; the same form
    /// on the solid ground (Windows) is opaque everywhere.
    #[test]
    fn a_see_through_window() {
        use phai_surface::{List, Row};
        let ctl = |kind, id, text, bounds, class| Control { kind, id, text, bounds, anchor: LEFT | TOP, class, image: "", font_size: 0, bold: false, on_click: "" };
        let controls: &'static [Control<'static>] = Box::leak(Box::new([
            ctl(Kind::Label, "l", "ป้ายชื่อ ภาษาไทย", [10, 10, 200, 24], ""),
            ctl(Kind::Button, "p", "ตกลง", [10, 44, 120, 34], "primary"),
            ctl(Kind::Button, "b", "ยกเลิก", [140, 44, 120, 34], ""),
            ctl(Kind::Button, "q", "sin", [270, 44, 60, 30], "quiet"),
            ctl(Kind::Edit, "e", "พิมพ์ที่นี่", [10, 90, 200, 30], ""),
            ctl(Kind::Combo, "c", "องศา
เรเดียน", [220, 90, 150, 26], "segmented"),
            ctl(Kind::List, "li", "", [10, 130, 200, 100], "compact"),
            ctl(Kind::Panel, "ln", "", [220, 130, 1, 100], "line"),
            ctl(Kind::Progress, "pr", "", [230, 130, 140, 14], ""),
        ]));
        let form: &'static Form<'static> = Box::leak(Box::new(Form { name: "T", title: "", size: [400, 260], controls }));
        struct P(&'static Form<'static>, Live);
        impl Program for P {
            fn form(&self) -> &Form<'static> { self.0 }
            fn live(&self) -> &Live { &self.1 }
            fn live_mut(&mut self) -> &mut Live { &mut self.1 }
            fn clicked(&mut self, _c: &Control<'static>) {}
        }
        let mut live = Live::default();
        live.lists.insert("li".into(), List { rows: vec![Row::new("1", "5").more("sin(30) × 2 + √16"), Row::new("2", "87.5")], chosen: Some(0), compact: true, ..List::default() });
        live.value.insert("pr".into(), 0.5);
        live.set_items("c", vec!["องศา".into(), "เรเดียน".into()]);
        live.choose("c", Some(0));
        let mut p = P(form, live);
        let draw = |p: &mut P, g: Ground, scale: f32| {
            set_ground(g);
            let (w, h) = ((400.0 * scale) as usize, (260.0 * scale) as usize);
            let mut c = Canvas::new(w, h);
            let mut look = phai_display::look_scaled(w, h, scale);
            render_at(&mut c, &mut look, p, None, scale);
            set_ground(Ground::Solid);
            c
        };
        for scale in [1.0, 2.0] {
            let c = draw(&mut p, Ground::Clear, scale);
            let at = |x: f32, y: f32| c.px[(y * scale) as usize * c.w + (x * scale) as usize];
            for (i, &px) in c.px.iter().enumerate() {
                let a = px >> 24;
                assert!((px >> 16 & 0xFF) <= a && (px >> 8 & 0xFF) <= a && (px & 0xFF) <= a, "pixel {i} ({px:08x}) at {scale}x is not premultiplied");
            }
            assert_eq!(at(390.0, 250.0), 0, "the empty window is clear");
            let inside = at(30.0, 52.0) >> 24;
            assert!(inside > 0 && inside < 200, "the primary button is see-through ({inside})");
            let plain = at(160.0, 52.0) >> 24;
            assert!(plain < 120, "a plain button is clearer still ({plain})");
            assert!(c.px.iter().any(|p| p >> 24 == 255), "the words are solid");
            assert!(draw(&mut p, Ground::Solid, scale).px.iter().all(|p| p >> 24 == 255), "on Windows: opaque everywhere");
        }
    }

    #[test]
    fn copy_cut_and_paste_in_a_text_box() {
        use phai_surface::{Edit, Kind, LEFT, TOP};
        static F: Form<'static> = Form { name: "F", title: "", size: [300, 60], controls: &[Control { kind: Kind::Edit, id: "a", text: "", bounds: [0, 0, 300, 40], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" }] };
        let area = Rect::new(0, 0, 300, 60);
        let mut c = Canvas::new(300, 60);
        let mut look = phai_display::look(300, 60);
        let mut s = Surface { c: &mut c, look: &mut look };
        let mut live = Live::default();
        let mut e = Edit::new("th.wikipedia.org");
        e.select_all();
        live.edits.insert("a".into(), e);
        live.focus = Some("a".into());
        let kept = std::cell::RefCell::new(String::new());
        let set = |t: &str| *kept.borrow_mut() = t.to_string();
        assert!(clipboard_key(&F, &mut s, area, &mut live, Key::Ctrl('x', false), &|| None, &set));
        assert_eq!((kept.borrow().as_str(), live.edits["a"].text.as_str()), ("th.wikipedia.org", ""), "cut");
        assert!(clipboard_key(&F, &mut s, area, &mut live, Key::Ctrl('v', false), &|| Some("ไผ่.com\r\n".into()), &set));
        assert_eq!(live.edits["a"].text, "ไผ่.com", "pasted, the line end left out of one line");
        assert!(!clipboard_key(&F, &mut s, area, &mut live, Key::Ctrl('t', false), &|| None, &set), "Ctrl+T is the program's");
    }

    /// A text area clicked twice at one place soon after: its DoubleClick (Output's line opened at the file it
    /// names), the caret where the clicks were; clicked twice far apart, or once, nothing.
    #[test]
    fn a_text_area_double_clicked_is_heard() {
        use phai_surface::{Edit, Kind, LEFT, TOP};
        static F: Form<'static> = Form { name: "F", title: "", size: [300, 120], controls: &[
            Control { kind: Kind::Text, id: "log", text: "", bounds: [0, 0, 300, 120], anchor: LEFT | TOP, class: "readonly", image: "", font_size: 0, bold: false, on_click: "" },
        ] };
        struct P {
            live: Live,
            opened: Vec<(String, usize)>,
        }
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                &F
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn open_text(&mut self, id: &str) {
                let caret = self.live.edits[id].caret;
                self.opened.push((id.to_string(), caret));
            }
        }
        let mut p = P { live: Live::default(), opened: Vec::new() };
        let mut e = Edit::new("   Compiling demo\n  --> src/main.rs:4:13\nerror: 1");
        e.nowrap = true;
        p.live.edits.insert("log".into(), e);
        click(&mut p, 40, 20);
        assert!(p.opened.is_empty(), "one click opens nothing");
        click(&mut p, 40, 20);
        assert_eq!(p.opened.len(), 1, "the second click there: its DoubleClick");
        assert!(p.opened[0].1 < "   Compiling demo".len() + 1, "the caret on the first line: {:?}", p.opened);
        click(&mut p, 40, 20);
        click(&mut p, 200, 100);
        assert_eq!(p.opened.len(), 1, "two clicks far apart are two clicks");
    }

    #[test]
    fn a_text_box_has_windows_own_right_click_menu() {
        use phai_surface::{Edit, Kind, LEFT, TOP};
        static F: Form<'static> = Form { name: "F", title: "", size: [300, 90], controls: &[
            Control { kind: Kind::Edit, id: "a", text: "", bounds: [0, 0, 300, 40], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Edit, id: "pw", text: "", bounds: [0, 45, 300, 40], anchor: LEFT | TOP, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        ] };
        let mut live = Live::default();
        live.edits.insert("a".into(), Edit::new("th.wikipedia.org"));
        let off = |items: &[phai_surface::MenuItem]| items.iter().filter(|i| !i.id.is_empty()).map(|i| (i.id.trim_start_matches(TEXT_MENU).to_string(), i.off)).collect::<Vec<_>>();
        let rows = off(&text_menu_items(&F, &live, "a", false));
        assert_eq!(rows, [("undo".into(), true), ("redo".into(), true), ("cut".into(), true), ("copy".into(), true), ("paste".into(), true), ("delete".into(), true), ("select_all".into(), false)], "nothing chosen, an empty clipboard, nothing to undo");
        live.edits.get_mut("a").unwrap().select_all();
        let rows = off(&text_menu_items(&F, &live, "a", true));
        assert!(rows.iter().filter(|(id, _)| id != "undo" && id != "redo").all(|(_, off)| !off), "words chosen and words to paste: every row");
        let mut pw = Edit::new("secret");
        pw.select_all();
        live.edits.insert("pw".into(), pw);
        let rows = off(&text_menu_items(&F, &live, "pw", true));
        assert_eq!((rows[2].1, rows[3].1, rows[5].1), (true, true, false), "a password's letters are never cut or copied; they may be deleted");
        assert_eq!(text_menu_key("phai-text:paste"), Some(Key::Ctrl('v', false)));
        assert_eq!(text_menu_key("paste"), None, "a program's own row stays the program's");
    }

    /// Ctrl+Z takes a text box a step back (letters typed one after another, then a paste, each a
    /// step), Ctrl+Y and Ctrl+Shift+Z forward again, the program told each time the words change;
    /// the right-click menu's เลิกทำ / ทำซ้ำ are on only when there is a step; words the program
    /// puts in the box let the steps go; a readonly box keeps none.
    #[test]
    fn a_text_box_undoes_and_redoes() {
        use phai_surface::{Edit, Kind, LEFT, TOP};
        static F: Form<'static> = Form { name: "F", title: "", size: [300, 90], controls: &[
            Control { kind: Kind::Edit, id: "a", text: "", bounds: [0, 0, 300, 40], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Text, id: "ro", text: "", bounds: [0, 45, 300, 40], anchor: LEFT | TOP, class: "readonly", image: "", font_size: 0, bold: false, on_click: "" },
        ] };
        struct P {
            live: Live,
            typed: u32,
        }
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                &F
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn typed(&mut self, _id: &str) {
                self.typed += 1;
            }
        }
        let area = Rect::new(0, 0, 300, 90);
        let mut c = Canvas::new(300, 90);
        let mut look = phai_display::look(300, 90);
        let mut s = Surface { c: &mut c, look: &mut look };
        let mut p = P { live: Live::default(), typed: 0 };
        p.live.focus = Some("a".into());
        let get = || Some("ไผ่".to_string());
        let set = |_: &str| {};
        let mut key = |p: &mut P, k: Key| form_key(p, &mut s, area, k, Some((&get, &set)));
        for ch in "phai".chars() {
            key(&mut p, Key::Char(ch));
        }
        key(&mut p, Key::Ctrl('v', false));
        assert_eq!(p.live.edits["a"].text, "phaiไผ่");
        let rows = |live: &Live| text_menu_items(&F, live, "a", false).iter().filter(|i| i.id.ends_with("undo") || i.id.ends_with("redo")).map(|i| i.off).collect::<Vec<_>>();
        assert_eq!(rows(&p.live), [false, true], "a step back, none forward");
        let told = p.typed;
        assert!(key(&mut p, Key::Ctrl('z', false)));
        assert_eq!(p.live.edits["a"].text, "phai", "the paste is a step");
        assert!(key(&mut p, Key::Ctrl('z', false)));
        assert_eq!(p.live.edits["a"].text, "", "the letters typed are one");
        assert_eq!(p.typed, told + 2, "the program told");
        assert!(key(&mut p, Key::Ctrl('z', false)), "nothing left: still the box's key");
        assert_eq!(rows(&p.live), [true, false]);
        key(&mut p, Key::Ctrl('y', false));
        key(&mut p, Key::Ctrl('z', true));
        assert_eq!(p.live.edits["a"].text, "phaiไผ่", "forward again, by either key");
        assert_eq!(text_menu_key("phai-text:undo"), Some(Key::Ctrl('z', false)));
        // the program's words: no way back over them
        p.live.edits.insert("a".into(), Edit::new("https://example.com/"));
        key(&mut p, Key::Ctrl('z', false));
        assert_eq!(p.live.edits["a"].text, "https://example.com/");
        assert_eq!(rows(&p.live), [true, true]);
        // a readonly box: no rows, no steps
        p.live.edits.insert("ro".into(), Edit::new("mail"));
        assert!(text_menu_items(&F, &p.live, "ro", false).iter().all(|i| !i.id.ends_with("undo")));
        p.live.focus = Some("ro".into());
        key(&mut p, Key::Char('x'));
        assert!(!p.live.edit_history.contains_key("ro"));
    }

    /// Studio 0.2.22's forms through phai-app: Tab and Shift+Tab from box to box, a list chosen by
    /// a click and by ↓ (the program told each time), and a password box that copies nothing.
    /// Ctrl with F1-F12 is Key::CtrlF (Outlook's Ctrl+F2 for a category), written so in a menu's row; without
    /// Ctrl it is still Key::F; Alt with it gives Ctrl as its flag.
    #[test]
    fn ctrl_with_a_function_key() {
        assert_eq!(key_with_ctrl(60, false, true, 0), Some(Key::CtrlF(2, false)));
        assert_eq!(key_with_ctrl(88, true, true, 0), Some(Key::CtrlF(12, true)));
        assert_eq!(key_with_ctrl(60, false, false, 0), Some(Key::F(2)));
        assert_eq!(key_words(Key::CtrlF(2, false)).as_deref(), Some("Ctrl+F2"));
        assert_eq!(key_words(Key::Ctrl('\t', false)).as_deref(), Some("Ctrl+Tab"));
        assert_eq!(key_words(Key::Ctrl('\t', true)).as_deref(), Some("Ctrl+Shift+Tab"));
        assert_eq!(key_words(Key::Ctrl('9', false)).as_deref(), Some("Ctrl+9"));
        assert_eq!(key_words(Key::Ctrl('=', true)).as_deref(), Some("Ctrl+Shift+="));
        assert_eq!(key_words(Key::CtrlF(12, true)).as_deref(), Some("Ctrl+Shift+F12"));
        // Shift with F keys and Ctrl / Shift with Enter are named too; Enter alone is not a shortcut
        set_mods(true, false);
        assert_eq!(key_words(Key::F(4)).as_deref(), Some("Shift+F4"));
        assert_eq!(key_words(Key::Enter).as_deref(), Some("Shift+Enter"));
        set_mods(true, true);
        assert_eq!(key_words(Key::Enter).as_deref(), Some("Ctrl+Shift+Enter"));
        set_mods(false, true);
        assert_eq!(key_words(Key::Enter).as_deref(), Some("Ctrl+Enter"));
        set_mods(false, false);
        assert_eq!(key_words(Key::Enter), None);
        assert_eq!(key_words(Key::F(4)).as_deref(), Some("F4"));
        assert_eq!(Alt::with(Key::CtrlF(2, false), true, false), None);
        assert_eq!(edit_key(Key::CtrlF(2, false)), None, "not typed into a box");
        // a program that takes Ctrl+F2 (สารไผ่'s category) hears nothing more; one that does not hears the plain
        // key, as before (a browser's Ctrl+F5 reloads as F5)
        struct C {
            live: Live,
            ctrl: Vec<(u8, bool)>,
            keys: Vec<Key>,
        }
        impl Program for C {
            fn form(&self) -> &Form<'static> {
                &FORM
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn ctrl_f(&mut self, n: u8, shift: bool) -> bool {
                self.ctrl.push((n, shift));
                n == 2
            }
            fn key(&mut self, k: Key) {
                self.keys.push(k);
            }
        }
        let mut c = C { live: Live::default(), ctrl: Vec::new(), keys: Vec::new() };
        key(&mut c, Key::CtrlF(2, false), None);
        key(&mut c, Key::CtrlF(5, true), None);
        key(&mut c, Key::F(7), None);
        assert_eq!(c.ctrl, [(2, false), (5, true)]);
        assert_eq!(c.keys, [Key::F(5), Key::F(7)]);
        assert_eq!(ctrl_f_or_plain(&mut c, Key::Char('a')), Some(Key::Char('a')));
    }

    #[test]
    fn tab_lists_and_passwords() {
        use phai_surface::{Edit, Kind, List, Row, LEFT, TOP};
        let ctl = |kind, id, class, b: [i32; 4]| Control { kind, id, text: "", bounds: b, anchor: LEFT | TOP, class, image: "", font_size: 0, bold: false, on_click: "" };
        static CONTROLS: std::sync::OnceLock<Vec<Control<'static>>> = std::sync::OnceLock::new();
        let controls = CONTROLS.get_or_init(|| vec![ctl(Kind::Edit, "name", "", [10, 10, 280, 36]), ctl(Kind::Edit, "pw", "password", [10, 56, 280, 36]), ctl(Kind::List, "people", "", [10, 110, 280, 180])]);
        static FORM: std::sync::OnceLock<Form<'static>> = std::sync::OnceLock::new();
        let form = FORM.get_or_init(|| Form { name: "T", title: "", size: [300, 300], controls });
        struct P {
            live: Live,
            form: &'static Form<'static>,
            chosen: Vec<(String, usize)>,
            spaces: u32,
        }
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                self.form
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn chose(&mut self, id: &str, i: usize) {
                self.chosen.push((id.into(), i));
            }
            fn key(&mut self, k: Key) {
                if k == Key::Char(' ') {
                    self.spaces += 1;
                }
            }
        }
        let mut p = P { live: Live::default(), form, chosen: Vec::new(), spaces: 0 };
        p.live.lists.insert("people".into(), List::new(vec![Row::new("a", "รุ่ง"), Row::new("b", "น้อย"), Row::new("c", "สมใจ")]));
        p.live.edits.insert("name".into(), Edit::new("รุ่ง"));
        // Tab from nowhere: the first box; Tab again: the password; Shift+Tab: back
        key(&mut p, Key::Tab, None);
        assert_eq!(p.live.focus.as_deref(), Some("name"));
        key(&mut p, Key::Tab, None);
        assert_eq!(p.live.focus.as_deref(), Some("pw"));
        key(&mut p, Key::BackTab, None);
        assert_eq!(p.live.focus.as_deref(), Some("name"));
        assert_eq!(key_of(15, true, 0), Some(Key::BackTab));
        // a password typed, chosen all, Ctrl+C: nothing reaches the clipboard
        p.live.focus = Some("pw".into());
        for ch in "ลับ".chars() {
            key(&mut p, Key::Char(ch), None);
        }
        assert_eq!(p.live.edits["pw"].text, "ลับ");
        key(&mut p, Key::Ctrl('a', false), None);
        assert!(p.form.copy_words(&p.live).is_none(), "a password is never copied");
        // a click on the list's second row, then ↓: each a choice the program hears of
        let row_h = phai_surface::list::row_height(&p.live.lists["people"]);
        click(&mut p, 50, 110 + row_h + row_h / 2);
        assert_eq!(p.chosen.last(), Some(&("people".to_string(), 1)));
        key(&mut p, Key::Down, None);
        assert_eq!(p.chosen.last(), Some(&("people".to_string(), 2)));
        assert_eq!(p.live.lists["people"].chosen, Some(2));
        // Space in the list, however fast: the program's each time (a page of the mail read); a space
        // after letters is part of the name typed
        for _ in 0..3 {
            key(&mut p, Key::Char(' '), None);
        }
        assert_eq!(p.spaces, 3);
        for ch in "น ".chars() {
            key(&mut p, Key::Char(ch), None);
        }
        assert_eq!(p.spaces, 3, "the space after น is the name's");
        assert_eq!(p.live.lists["people"].chosen, Some(1), "น found น้อย");
    }

    /// A file manager's list through phai-app (phai-files): Ctrl and Shift clicks choose many, a
    /// second click opens, a header is the program's, a band from the empty part chooses what it
    /// touches, a name typed finds its row, the right button chooses the row under it and asks
    /// the program, a part of the path is the program's.
    #[test]
    fn a_file_manager_s_list() {
        use phai_surface::{Column, Edit, Kind, List, ListHit, Row, View, LEFT, TOP};
        let ctl = |kind, id, class, b: [i32; 4]| Control { kind, id, text: "", bounds: b, anchor: LEFT | TOP, class, image: "", font_size: 0, bold: false, on_click: "" };
        static CONTROLS: std::sync::OnceLock<Vec<Control<'static>>> = std::sync::OnceLock::new();
        let controls = CONTROLS.get_or_init(|| vec![ctl(Kind::Edit, "path", "address", [0, 0, 600, 36]), ctl(Kind::List, "files", "", [0, 40, 600, 400])]);
        static FORM: std::sync::OnceLock<Form<'static>> = std::sync::OnceLock::new();
        let form = FORM.get_or_init(|| Form { name: "F", title: "", size: [600, 440], controls });
        #[derive(Default)]
        struct P {
            live: Live,
            said: Vec<String>,
            caret: bool,
        }
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                FORM.get().unwrap()
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn chose(&mut self, _: &str, i: usize) {
                self.said.push(format!("chose {i}"));
            }
            fn selection(&mut self, id: &str) {
                let s = self.live.lists[id].selected();
                self.said.push(format!("selection {s:?}"));
            }
            fn open_row(&mut self, _: &str, i: usize) {
                self.said.push(format!("open {i}"));
            }
            fn list_part(&mut self, _: &str, hit: ListHit) {
                self.said.push(format!("{hit:?}"));
            }
            fn crumb(&mut self, _: &str, k: usize) {
                self.said.push(format!("crumb {k}"));
            }
            fn context(&mut self, on: Option<&str>, _: i32, _: i32) -> bool {
                self.said.push(format!("context {on:?}"));
                true
            }
            fn context_at_caret(&mut self) -> bool {
                if self.caret {
                    self.said.push("context at the caret".into());
                }
                self.caret
            }
        }
        let _ = form;
        let mut p = P::default();
        let mut l = List::new((0..30).map(|i| Row::new(format!("f{i}"), format!("ไฟล์ {i:02}")).cells([format!("{i} KB")])).collect());
        l.view = View::Details;
        l.columns = vec![Column::new("ชื่อ", 0), Column::new("ขนาด", 100).right()];
        p.live.lists.insert("files".into(), l);
        p.live.edits.insert("path".into(), Edit::new("/home/phai/เอกสาร"));
        p.live.crumbs.insert("path".into(), vec!["phai".into(), "เอกสาร".into()]);
        let row_y = |i: i32| 40 + phai_surface::list::HEAD_H + i * phai_surface::list::DETAIL_H + 10;
        // one canvas for every click: a second click must come soon after the first
        let mut c = Canvas::new(600, 440);
        let mut look = phai_display::look(600, 440);
        let area = Rect::new(0, 0, 600, 440);
        let mut tap = |p: &mut P, x: i32, y: i32| {
            let mut s = Surface { c: &mut c, look: &mut look };
            press(p, &mut s, area, x, y, phai_input::BTN_LEFT as u32, true);
            press(p, &mut s, area, x, y, phai_input::BTN_LEFT as u32, false);
        };
        let click = |p: &mut P, x: i32, y: i32| tap(p, x, y);
        let mut click = click;
        click(&mut p, 100, row_y(1));
        assert_eq!(p.said.last().unwrap(), "chose 1");
        set_mods(false, true);
        click(&mut p, 100, row_y(3));
        assert_eq!(p.said.last().unwrap(), "selection [1, 3]", "Ctrl adds");
        set_mods(true, false);
        click(&mut p, 100, row_y(5));
        assert_eq!(p.said.last().unwrap(), "selection [3, 4, 5]", "Shift: from the last Ctrl+click");
        set_mods(false, false);
        click(&mut p, 100, row_y(7));
        click(&mut p, 100, row_y(7));
        assert_eq!(p.said.last().unwrap(), "open 7", "a second click soon after opens it");
        // the header: a sort is the program's; its edge widens a column by a drag
        click(&mut p, 560, 40 + 10);
        assert_eq!(p.said.last().unwrap(), "Head(1)");
        // Shift with ↓ from the keyboard, then letters find a row
        set_mods(true, false);
        key(&mut p, Key::Down, None);
        set_mods(false, false);
        assert_eq!(p.live.lists["files"].selected(), vec![7, 8]);
        key(&mut p, Key::Char('ไ'), None);
        key(&mut p, Key::Char('ฟ'), None);
        assert!(p.said.last().unwrap().starts_with("chose"), "{:?}", p.said);
        // Shift+F10 or the menu key: the right button's menu on the list with the keyboard
        p.live.focus = Some("files".into());
        assert!(context_key(&mut p, area));
        assert_eq!(p.said.last().unwrap(), "context Some(\"files\")");
        // a program with its own caret (a document) is asked first, and says where its keyboard is
        p.caret = true;
        assert!(context_key(&mut p, area));
        assert_eq!(p.said.last().unwrap(), "context at the caret");
        p.caret = false;
        key(&mut p, Key::PageDown, None);
        assert!(p.live.lists["files"].chosen.unwrap() > 10, "Page Down goes a page");
        // a band from the empty part under the rows (a short list): what it touches
        p.live.lists.get_mut("files").unwrap().rows.truncate(5);
        p.live.lists.get_mut("files").unwrap().top = 0;
        drop(click);
        let mut c = Canvas::new(600, 440);
        let mut look = phai_display::look(600, 440);
        {
            let mut s = Surface { c: &mut c, look: &mut look };
            press(&mut p, &mut s, area, 50, 400, phai_input::BTN_LEFT as u32, true);
        }
        assert_eq!(p.live.lists["files"].selected(), Vec::<usize>::new(), "the empty part: none chosen");
        moved(&mut p, area, 60, row_y(2));
        assert_eq!(p.live.lists["files"].selected(), vec![2, 3, 4], "the band touches the last three");
        {
            let mut s = Surface { c: &mut c, look: &mut look };
            press(&mut p, &mut s, area, 60, row_y(2), phai_input::BTN_LEFT as u32, false);
        }
        assert!(p.live.lists["files"].band.is_none(), "let go: the band is gone, the choice stays");
        assert_eq!(p.live.lists["files"].selected(), vec![2, 3, 4]);
        // the right button on a row not chosen: it alone, then the program's menu
        click_with(&mut p, 100, row_y(0), phai_input::BTN_RIGHT as u32);
        assert_eq!(p.live.lists["files"].selected(), vec![0]);
        assert_eq!(p.said.last().unwrap(), "context Some(\"files\")");
        // a part of the path
        p.live.focus = None;
        let mut s = Surface { c: &mut c, look: &mut look };
        let parts = phai_surface::crumb_rects(&mut s, Rect::new(0, 0, 600, 36), &p.live.crumbs["path"], 0);
        press(&mut p, &mut s, area, parts[0].0.x + 3, 18, phai_input::BTN_LEFT as u32, true);
        assert_eq!(p.said.last().unwrap(), "crumb 0");
    }

    #[test]
    fn keys_in_both_languages() {
        assert_eq!(key_of(30, false, 0), Some(Key::Char('a')));
        assert_eq!(key_of(30, false, 1), Some(Key::Char('ฟ')), "Kedmanee");
        assert_eq!(key_of(2, true, 0), Some(Key::Char('!')));
        assert_eq!(key_of(79, false, 1), Some(Key::Char('1')), "the number pad types digits in Thai too");
        assert_eq!(key_of(28, false, 0), Some(Key::Enter));
        assert_eq!(key_of(14, false, 1), Some(Key::Backspace));
    }

    static FORM: Form<'static> = Form {
        name: "Try",
        title: "ลอง",
        size: [200, 100],
        controls: &[Control { kind: Kind::Button, id: "ok", text: "ตกลง", bounds: [50, 30, 100, 40], anchor: LEFT | TOP, class: "primary", image: "", font_size: 0, bold: false, on_click: "ok" }],
    };

    struct Try {
        live: Live,
        clicks: u32,
    }

    impl Program for Try {
        fn form(&self) -> &Form<'static> {
            &FORM
        }
        fn live(&self) -> &Live {
            &self.live
        }
        fn live_mut(&mut self) -> &mut Live {
            &mut self.live
        }
        fn clicked(&mut self, _c: &Control<'static>) {
            self.clicks += 1;
        }
    }

    /// A chip pressed and let go where it was is a click; pressed and dragged along its row it is
    /// moved (before a chip, after the last, into a folder), and a drop where it was, or off the
    /// row, or onto a row hidden meanwhile, tells nothing.
    #[test]
    fn a_chip_dragged_along_its_row_moves() {
        use phai_surface::{Chip, ChipDrop};
        static BAR: Form<'static> = Form {
            name: "B",
            title: "",
            size: [800, 200],
            controls: &[Control { kind: Kind::Panel, id: "bar", text: "", bounds: [0, 0, 800, 32], anchor: LEFT | TOP, class: "chips", image: "", font_size: 0, bold: false, on_click: "" }],
        };
        struct B {
            live: Live,
            clicks: Vec<usize>,
            moves: Vec<(usize, ChipDrop)>,
        }
        impl Program for B {
            fn form(&self) -> &Form<'static> {
                &BAR
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn chip(&mut self, _id: &str, i: usize, _middle: bool) {
                self.clicks.push(i);
            }
            fn chip_moved(&mut self, _id: &str, from: usize, to: ChipDrop) {
                self.moves.push((from, to));
            }
        }
        let mut b = B { live: Live::default(), clicks: Vec::new(), moves: Vec::new() };
        let mut chips: Vec<Chip> = (0..4).map(|i| Chip { id: format!("b{i}"), words: format!("bookmark {i}"), icon: "web".into(), ..Chip::default() }).collect();
        chips[2].holds = true;
        b.live.chips.insert("bar".into(), chips.clone());
        let area = Rect::new(0, 0, 800, 200);
        let left = phai_input::BTN_LEFT as u32;
        offscreen(800, 200, &mut |s| {
            let at = phai_surface::chips::places(s, Rect::new(0, 0, 800, 32), &chips);
            let mid = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
            let (x0, y0) = mid(at[0]);
            // a press that shakes a little is a click, told when let go
            press(&mut b, s, area, x0, y0, left, true);
            assert!(b.clicks.is_empty(), "not yet: it may become a drag");
            moved(&mut b, area, x0 + 2, y0 + 1);
            press(&mut b, s, area, x0 + 2, y0 + 1, left, false);
            assert_eq!(b.clicks, vec![0]);
            assert!(b.live.chip_drag.is_none());
            // dragged past the last chip: to the end
            press(&mut b, s, area, x0, y0, left, true);
            assert!(moved(&mut b, area, x0 + 30, y0));
            moved(&mut b, area, 790, y0);
            assert_eq!(b.live.chip_drag.as_ref().and_then(|d| d.drop), Some(ChipDrop::Before(4)));
            press(&mut b, s, area, 790, y0, left, false);
            assert_eq!(b.moves, vec![(0, ChipDrop::Before(4))]);
            assert_eq!(b.clicks, vec![0], "a drag is not a click");
            // onto the folder's middle: into it
            let (x3, _) = mid(at[3]);
            press(&mut b, s, area, x3, y0, left, true);
            let (x2, _) = mid(at[2]);
            moved(&mut b, area, x2, y0);
            press(&mut b, s, area, x2, y0, left, false);
            assert_eq!(b.moves[1], (3, ChipDrop::Into(2)));
            // back where it was, off the row, or the row hidden meanwhile: nothing
            press(&mut b, s, area, x0, y0, left, true);
            moved(&mut b, area, x0 + 20, y0);
            moved(&mut b, area, at[0].x + 2, y0);
            press(&mut b, s, area, at[0].x + 2, y0, left, false);
            press(&mut b, s, area, x0, y0, left, true);
            moved(&mut b, area, x0 + 60, 150);
            press(&mut b, s, area, x0 + 60, 150, left, false);
            press(&mut b, s, area, x0, y0, left, true);
            moved(&mut b, area, 790, y0);
            b.live.hidden.insert("bar".into());
            press(&mut b, s, area, 790, y0, left, false);
            assert_eq!(b.moves.len(), 2, "{:?}", b.moves);
            assert_eq!(b.clicks, vec![0]);
            b.live.hidden.clear();
            // a let go the window never heard: the next press starts afresh
            press(&mut b, s, area, x0, y0, left, true);
            press(&mut b, s, area, x0, y0, left, true);
            press(&mut b, s, area, x0, y0, left, false);
            assert_eq!(b.clicks, vec![0, 0]);
            // the middle button opens at once
            press(&mut b, s, area, x0, y0, phai_input::BTN_MIDDLE as u32, true);
            assert_eq!(b.clicks, vec![0, 0, 0]);
        });
    }

    /// Ctrl and the wheel over a sheet zoom it, ten per cent a notch, and the program is told of
    /// the wheel (to save the zoom); without Ctrl the wheel scrolls it.
    #[test]
    fn ctrl_and_the_wheel_zoom_a_sheet() {
        static SHEET: Form<'static> = Form {
            name: "S",
            title: "",
            size: [400, 300],
            controls: &[Control { kind: Kind::Panel, id: "sheet", text: "", bounds: [0, 0, 400, 300], anchor: LEFT | TOP, class: "sheet", image: "", font_size: 0, bold: false, on_click: "" }],
        };
        struct S {
            live: Live,
            wheels: u32,
        }
        impl Program for S {
            fn form(&self) -> &Form<'static> {
                &SHEET
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn pointer(&mut self, p: Pointer) -> bool {
                if matches!(p, Pointer::Wheel(..)) {
                    self.wheels += 1;
                }
                false
            }
        }
        let area = Rect::new(0, 0, 400, 300);
        let mut s = S { live: Live::default(), wheels: 0 };
        assert!(wheel(&mut s, area, 200, 150, 0.0, -48.0, true));
        assert_eq!(s.live.grids["sheet"].zoom, 110, "up: bigger");
        assert_eq!(s.wheels, 1, "the program is told, to save the zoom");
        assert!(wheel(&mut s, area, 200, 150, 0.0, 96.0, true));
        assert_eq!(s.live.grids["sheet"].zoom, 90, "down two notches");
        for _ in 0..40 {
            wheel(&mut s, area, 200, 150, 0.0, 480.0, true);
        }
        assert_eq!(s.live.grids["sheet"].zoom, 10, "never below ten per cent");
        let top = s.live.grids["sheet"].top;
        assert!(wheel(&mut s, area, 200, 150, 0.0, 48.0, false));
        assert_eq!(s.live.grids["sheet"].zoom, 10, "without Ctrl the zoom stays");
        assert!(s.live.grids["sheet"].top > top, "and the sheet scrolls");
    }

    /// Ctrl and the wheel over a text box its program zooms (สารไผ่'s reading pane) zoom its words,
    /// ten per cent a notch, and the program is told; a box not zoomed, or no Ctrl, only scrolls.
    #[test]
    fn ctrl_and_the_wheel_zoom_a_text_box() {
        static PANE: Form<'static> = Form {
            name: "P",
            title: "",
            size: [400, 300],
            controls: &[
                Control { kind: Kind::Text, id: "body", text: "", bounds: [0, 0, 400, 250], anchor: LEFT | TOP, class: "readonly", image: "", font_size: 0, bold: false, on_click: "" },
                Control { kind: Kind::Edit, id: "find", text: "", bounds: [0, 260, 400, 36], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            ],
        };
        struct P {
            live: Live,
            wheels: u32,
        }
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                &PANE
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn pointer(&mut self, p: Pointer) -> bool {
                if matches!(p, Pointer::Wheel(..)) {
                    self.wheels += 1;
                }
                false
            }
        }
        let area = Rect::new(0, 0, 400, 300);
        let mut s = P { live: Live::default(), wheels: 0 };
        s.live.zoom.insert("body".into(), 100);
        assert!(wheel(&mut s, area, 200, 100, 0.0, -48.0, true));
        assert_eq!(s.live.zoom["body"], 110, "up: larger");
        assert_eq!(s.wheels, 1, "the program is told, to show the zoom");
        assert!(wheel(&mut s, area, 200, 100, 0.0, 96.0, true));
        assert_eq!(s.live.zoom["body"], 90, "down two notches");
        wheel(&mut s, area, 200, 100, 0.0, 48.0, false);
        assert_eq!(s.live.zoom["body"], 90, "without Ctrl the zoom stays");
        wheel(&mut s, area, 200, 278, 0.0, -48.0, true);
        assert!(!s.live.zoom.contains_key("find"), "a box its program does not zoom");
        assert_eq!(s.live.zoom["body"], 90);
        // without Ctrl over a long text area: it scrolls, three lines a notch, the caret staying, and
        // the program is told; at its end the wheel goes no further
        let long = (0..80).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        s.live.edits.insert("body".into(), phai_surface::Edit { caret: 0, ..phai_surface::Edit::new(long) });
        let told = s.wheels;
        assert!(wheel(&mut s, area, 200, 100, 0.0, 96.0, false));
        assert_eq!((s.live.edits["body"].top, s.live.edits["body"].caret), (6, 0));
        assert!(s.live.edits["body"].scrolled);
        assert_eq!(s.wheels, told + 1);
        for _ in 0..3 {
            wheel(&mut s, area, 200, 100, 0.0, 48.0 * 20.0, false);
        }
        let end = s.live.edits["body"].top;
        assert!(end > 6 && end < 80, "{end}");
        wheel(&mut s, area, 200, 100, 0.0, 48.0 * 20.0, false);
        assert_eq!(s.live.edits["body"].top, end, "no further than the last page");
        wheel(&mut s, area, 200, 100, 0.0, -48.0 * 20.0, false);
        wheel(&mut s, area, 200, 100, 0.0, -48.0 * 20.0, false);
        assert_eq!(s.live.edits["body"].top, 0);
    }

    /// A form taller than its window (ไดเรกทอรีไผ่'s, the web page's form): the window opens at
    /// [`SCROLL_FORM_OPENS`], the wheel over an empty place scrolls it, its bar pages and drags, Tab
    /// brings a box below into view, and its picture is the window's, the bar at its edge.
    #[test]
    fn a_tall_form_scrolls_in_its_window() {
        static TALL: Form<'static> = Form {
            name: "Tall",
            title: "",
            size: [400, 1500],
            controls: &[
                Control { kind: Kind::Edit, id: "first", text: "", bounds: [10, 10, 200, 30], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
                Control { kind: Kind::Edit, id: "last", text: "", bounds: [10, 1400, 200, 30], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            ],
        };
        struct P(Live);
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                &TALL
            }
            fn live(&self) -> &Live {
                &self.0
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.0
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
        }
        let mut p = P(Live { scroll_form: Some(Default::default()), ..Live::default() });
        assert_eq!(first_size(&p), [400, SCROLL_FORM_OPENS]);
        assert_eq!((fit_prog(&p, 640, 300, true), fit_prog(&p, 200, 300, false)), ((640, 300, 1.0), (200, 300, 1.0)), "a form that scrolls is never drawn small");
        let area = Rect::new(0, 0, 400, SCROLL_FORM_OPENS);
        assert!(wheel(&mut p, area, 300, 300, 0.0, 96.0, false));
        assert_eq!(p.0.scroll_form.unwrap().y, 96, "two notches");
        assert!(!wheel(&mut p, area, 300, 300, 0.0, 96.0, true), "Ctrl and the wheel: not the form's");
        // the bar: below the thumb a window down; the thumb dragged to the end and let go
        let left = phai_input::BTN_LEFT as u32;
        assert!(press(&mut p, &mut Measuring, area, 395, 630, left, true));
        assert_eq!(p.0.scroll_form.unwrap().y, 96 + SCROLL_FORM_OPENS);
        let t = p.0.scroll_form.unwrap().thumb(1500, area).unwrap();
        assert!(press(&mut p, &mut Measuring, area, 395, t.y + 1, left, true));
        assert!(moved(&mut p, area, 395, 5000));
        assert_eq!(p.0.scroll_form.unwrap().y, 1500 - SCROLL_FORM_OPENS);
        assert!(press(&mut p, &mut Measuring, area, 395, 5000, left, false));
        assert_eq!(p.0.scroll_form.unwrap().held, None);
        // Tab from the last box round to the first: the form goes back up to show it
        p.0.focus = Some("last".into());
        assert!(form_key(&mut p, &mut Measuring, area, Key::Tab, None));
        assert_eq!(p.0.focus.as_deref(), Some("first"));
        assert_eq!(p.0.scroll_form.unwrap().y, 2, "the first box and 8 pixels over it");
        // the picture is the window's; the bar's thumb is drawn at its right edge
        let c = picture(&mut p, None);
        assert_eq!((c.w, c.h), (400, SCROLL_FORM_OPENS as usize));
    }

    /// A row's tools through phai-app: the pointer over a row keeps it (drawn again only when the row
    /// changes), a click on a tool is the program's `list_part` with `Tool` (the row not chosen), and
    /// the pointer leaving the window takes it away.
    #[test]
    fn a_row_s_tools_follow_the_pointer() {
        use phai_surface::{Kind, List, ListHit, Row, LEFT, TOP};
        static MAILS: Form<'static> = Form { name: "M", title: "", size: [400, 300], controls: &[Control { kind: Kind::List, id: "mails", text: "", bounds: [0, 0, 400, 300], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" }] };
        struct M {
            live: Live,
            parts: Vec<ListHit>,
            chosen: usize,
        }
        impl Program for M {
            fn form(&self) -> &Form<'static> {
                &MAILS
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn chose(&mut self, _id: &str, _i: usize) {
                self.chosen += 1;
            }
            fn list_part(&mut self, _id: &str, hit: ListHit) {
                self.parts.push(hit);
            }
        }
        let area = Rect::new(0, 0, 400, 300);
        let mut m = M { live: Live::default(), parts: Vec::new(), chosen: 0 };
        m.live.lists.insert("mails".into(), List::new(vec![Row::new("1", "สมชาย").more("ประชุม").tools(["delete", "flag"]), Row::new("2", "วิภาวดี").more("รายงาน").tools(["delete", "flag"])]));
        let h = phai_surface::list::row_height(&m.live.lists["mails"]);
        assert!(moved(&mut m, area, 100, h / 2), "over the first row: drawn again");
        assert!(!moved(&mut m, area, 110, h / 2), "the same row: not");
        assert_eq!(m.live.lists["mails"].hover, Some(0));
        let flag = phai_surface::list::tool_rects(area, &m.live.lists["mails"], 0)[1];
        click(&mut m, flag.x + 4, flag.y + 4);
        assert_eq!(m.parts, [ListHit::Tool(0, 1)]);
        assert_eq!((m.chosen, m.live.lists["mails"].chosen), (0, None), "the row not chosen");
        assert!(moved(&mut m, area, -1, -1), "left the window");
        assert_eq!(m.live.lists["mails"].hover, None);
    }

    /// A key the form does not take reaches the program with a painter to measure words by
    /// (`Program::key_with`), and a program without one hears it in `key`, as before.
    #[test]
    fn a_program_hears_a_key_with_a_painter() {
        struct K {
            live: Live,
            measured: f32,
            keys: Vec<Key>,
        }
        impl Program for K {
            fn form(&self) -> &Form<'static> {
                &FORM
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn key_with(&mut self, p: &mut dyn Painter, area: Rect, k: Key) {
                assert!(area.w > 0 && area.h > 0);
                self.measured = p.width("ไผ่ไผ่", 15.0, false);
                self.key(k);
            }
            fn key(&mut self, k: Key) {
                self.keys.push(k);
            }
        }
        let mut k = K { live: Live::default(), measured: 0.0, keys: Vec::new() };
        key(&mut k, Key::F(9), None);
        assert_eq!(k.keys, [Key::F(9)]);
        assert!(k.measured > 10.0, "the words measured: {}", k.measured);
        let mut t = Try { live: Live::default(), clicks: 0 };
        key(&mut t, Key::F(9), None);
    }

    /// Over a grove the light on the glass follows the pointer, eased, and the window is drawn
    /// again only when it moved; with no grove nothing changes.
    #[test]
    fn the_light_on_the_glass_follows_the_pointer() {
        let area = Rect::new(0, 0, 200, 100);
        let mut t = Try { live: Live::default(), clicks: 0 };
        moved(&mut t, area, 200, 50);
        assert_eq!(t.live.tilt, [0.0, 0.0], "no grove: no light to move");
        t.live.css = phai_surface::sheet::layered("@import \"phai:grove\";", "");
        assert!(moved(&mut t, area, 200, 50), "to the right edge: drawn again");
        assert!(t.live.tilt[0] > 0.2 && t.live.tilt[0] < 0.8, "eased: {:?}", t.live.tilt);
        for _ in 0..20 {
            moved(&mut t, area, 200, 50);
        }
        assert!((t.live.tilt[0] - 0.8).abs() < 0.05, "it arrives: {:?}", t.live.tilt);
        assert!(!moved(&mut t, area, 200, 50), "still there: not drawn again for it");
    }

    /// A program's window: the glass background, the form's button drawn over it with its words.
    #[test]
    fn a_program_s_window_is_drawn() {
        let mut t = Try { live: Live::default(), clicks: 0 };
        let c = picture(&mut t, None);
        assert_eq!((c.w, c.h), (200, 100));
        let bg = c.px[5 * 200 + 5];
        assert!((bg >> 8 & 0xff) > (bg >> 16 & 0xff) && (bg >> 8 & 0xff) > 20, "dark green glass: {bg:08x}");
        let in_button: Vec<u32> = (55..145).map(|x| c.px[50 * 200 + x]).collect();
        assert!(in_button.iter().any(|p| (p >> 16 & 0xff) > 200), "light words in the button");
        let form = *t.form();
        let hit = form.hit(Rect::new(0, 0, 200, 100), t.live(), 100, 50).unwrap();
        t.clicked(hit);
        assert_eq!(t.clicks, 1);
    }

    static TABBED: Form<'static> = Form {
        name: "Tabbed",
        title: "แท็บ",
        size: [600, 120],
        controls: &[Control { kind: phai_surface::Kind::Tabs, id: "tabs", text: "", bounds: [0, 0, 600, 42], anchor: LEFT | TOP, class: "", image: "web", font_size: 0, bold: false, on_click: "" }],
    };

    struct Tabbed {
        live: Live,
        got: Vec<phai_surface::TabHit>,
    }

    impl Program for Tabbed {
        fn form(&self) -> &Form<'static> {
            &TABBED
        }
        fn live(&self) -> &Live {
            &self.live
        }
        fn live_mut(&mut self) -> &mut Live {
            &mut self.live
        }
        fn clicked(&mut self, _c: &Control<'static>) {}
        fn tab(&mut self, id: &str, hit: phai_surface::TabHit) {
            assert_eq!(id, "tabs");
            self.got.push(hit);
        }
    }

    /// An open menu takes the pointer: a row chosen reaches the program and closes it; a click
    /// outside closes it and reaches nothing under it; Escape closes it.
    #[test]
    fn a_menu_chooses_and_closes() {
        use phai_surface::{Menu, MenuItem};
        struct M {
            live: Live,
            chosen: Vec<String>,
            clicks: u32,
        }
        impl Program for M {
            fn form(&self) -> &Form<'static> {
                &FORM
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {
                self.clicks += 1;
            }
            fn menu(&mut self, id: &str) {
                self.chosen.push(id.to_string());
            }
            fn cursor(&self, _x: i32, _y: i32) -> Option<Cursor> {
                Some(Cursor::Pointer)
            }
        }
        let mut m = M { live: Live::default(), chosen: vec![], clicks: 0 };
        let area = Rect::new(0, 0, 400, 300);
        let open = Menu::new(vec![MenuItem::new("new_tab", "แท็บใหม่"), MenuItem::new("quit", "ออก")], 390, 10);
        let (_, rows) = open.places(area);
        m.live.menu = Some(open.clone());
        let mut c = Canvas::new(400, 300);
        let mut look = phai_display::look(400, 300);
        let mut s = Surface { c: &mut c, look: &mut look };
        assert_eq!(cursor_at(&m, area, rows[0].x + 5, rows[0].y + 5), Cursor::Default, "an arrow on the menu");
        assert!(press(&mut m, &mut s, area, rows[1].x + 40, rows[1].y + 10, phai_input::BTN_LEFT as u32, true));
        assert_eq!((m.chosen.clone(), m.live.menu.is_none()), (vec!["quit".to_string()], true));
        m.live.menu = Some(open.clone());
        // outside the menu, on the form's button: the menu closes, the button is not clicked
        assert!(press(&mut m, &mut s, area, 60, 35, phai_input::BTN_LEFT as u32, true));
        assert_eq!((m.clicks, m.live.menu.is_none()), (0, true));
        m.live.menu = Some(open);
        assert!(menu_key(&mut m, Key::Escape) && m.live.menu.is_none());
        // a menu taller than the window (a font menu): the keys light its rows and keep them in
        // view, Enter chooses; a click on its down arrow and the pointer resting there scroll it
        let long: Vec<MenuItem> = (0..60).map(|i| MenuItem::new(&format!("f{i}"), &format!("ฟอนต์ {i}"))).collect();
        m.live.menu = Some(Menu::new(long, 390, 10));
        assert!(!menu_key_in(&mut m, area, Key::Char('a')), "a letter is not the menu's");
        assert!(menu_key_in(&mut m, area, Key::Down) && m.live.menu.as_ref().unwrap().lit == Some(0));
        assert!(menu_key_in(&mut m, area, Key::PageDown));
        let paged = m.live.menu.as_ref().unwrap().lit.unwrap();
        assert!(paged > 3, "a page down: {paged}");
        assert!(m.live.menu.as_ref().unwrap().scroll > 0, "the lit row kept in view");
        assert!(menu_key_in(&mut m, area, Key::End) && m.live.menu.as_ref().unwrap().lit == Some(59));
        assert!(menu_key_in(&mut m, area, Key::Home) && m.live.menu.as_ref().unwrap().scroll == 0);
        let down = m.live.menu.as_ref().unwrap().frame(area).down.expect("a menu that scrolls has arrows");
        assert!(press(&mut m, &mut s, area, down.x + down.w / 2, down.y + down.h / 2, phai_input::BTN_LEFT as u32, true));
        let after_click = m.live.menu.as_ref().map(|o| o.scroll).unwrap_or(0);
        assert!(after_click > 0 && m.chosen.len() == 1, "the arrow scrolls and chooses nothing: {after_click}");
        assert!(menu_rest(&mut m, area, down.x + down.w / 2, down.y + down.h / 2, 0.1));
        assert!(m.live.menu.as_ref().unwrap().scroll > after_click, "resting on the arrow goes on");
        assert!(!menu_rest(&mut m, area, 5, 290, 0.1), "elsewhere: nothing");
        assert!(menu_key_in(&mut m, area, Key::Up) && menu_key_in(&mut m, area, Key::Enter));
        assert_eq!((m.chosen.last().map(String::as_str), m.live.menu.is_none()), (Some("f59"), true));
        // a row that stays (a tick in a filter's list): clicked or Enter, the menu stays open and
        // the program hears of it
        let ticks = Menu::new(vec![MenuItem::new("v:0", "ก").stays(), MenuItem::new("ok", "ตกลง")], 390, 10);
        let (_, rows) = ticks.places(area);
        m.live.menu = Some(ticks);
        assert!(press(&mut m, &mut s, area, rows[0].x + 40, rows[0].y + 10, phai_input::BTN_LEFT as u32, true));
        assert_eq!((m.chosen.last().map(String::as_str), m.live.menu.is_some()), (Some("v:0"), true));
        assert!(menu_key_in(&mut m, area, Key::Home) && menu_key_in(&mut m, area, Key::Enter));
        assert_eq!((m.chosen.len(), m.live.menu.is_some()), (4, true));
        assert!(menu_key_in(&mut m, area, Key::End) && menu_key_in(&mut m, area, Key::Enter));
        assert_eq!((m.chosen.last().map(String::as_str), m.live.menu.is_none()), (Some("ok"), true));
        // a form that cannot grow smaller (anchored top left only) is drawn smaller to fit; one that can takes the room
        let fixed = Form { name: "f", title: "", size: [320, 458], controls: &[] };
        assert_eq!(fit_to(&fixed, 320, 334), (233, 334, 334.0 / 458.0));
        assert_eq!(fit_to(&fixed, 400, 500), (400, 500, 1.0), "room enough: as it is");
        assert_eq!(fit_in(&fixed, 640, 334, true), (640, 334, 334.0 / 458.0), "maximized: all of the room, the form as large as it fits");
        assert_eq!(fit_in(&fixed, 320, 334, false), fit_to(&fixed, 320, 334));
        assert_eq!(units(233, 334, 334.0 / 458.0), Rect::new(0, 0, 320, 458));
        // Ctrl and the F keys from evdev: S is 31, F5 63; Ctrl+S in Thai is still Ctrl+S
        assert_eq!(alt_of_code(35, false, false), Some(Alt::With(Key::Char('h'), false, false)), "Alt+H, in Thai too");
        assert_eq!(alt_of_code(103, true, false), Some(Alt::With(Key::Up, false, true)));
        assert_eq!(alt_of_code(2, false, true), Some(Alt::With(Key::Char('1'), true, false)));
        assert_eq!(alt_of_code(phai_input::KEY_LEFTALT, false, false), None);
        assert_eq!(alt_words(Alt::With(Key::Char('1'), true, false)).as_deref(), Some("Ctrl+Alt+1"));
        assert_eq!(alt_words(Alt::With(Key::Up, false, true)).as_deref(), Some("Alt+Shift+Up"));
        assert_eq!(alt_words(Alt::Alone), None);
        assert_eq!(Alt::with(Key::Char('ก'), false, false), None, "a Thai letter: its key's place instead");
        assert_eq!(place_of('ก'), Some('d'));
        assert_eq!(place_of('้'), Some('h'));
        assert_eq!(place_of('H'), Some('h'));
        assert_eq!(place_of('!'), Some('1'));
        assert_eq!(key_with_ctrl(31, false, true, 1), Some(Key::Ctrl('s', false)));
        assert_eq!(key_with_ctrl(49, true, true, 0), Some(Key::Ctrl('n', true)));
        assert_eq!(key_with_ctrl(39, false, true, 1), Some(Key::Ctrl(';', false)), "Ctrl+; by its place, Thai typed too");
        assert_eq!(key_with_ctrl(39, true, true, 0), Some(Key::Ctrl(';', true)));
        assert_eq!(key_words(Key::Ctrl(';', true)).as_deref(), Some("Ctrl+Shift+;"));
        assert_eq!(key_with_ctrl(63, false, false, 0), Some(Key::F(5)));
        assert_eq!(key_with_ctrl(31, false, false, 0), Some(Key::Char('s')));
        assert!(!menu_key(&mut m, Key::Escape), "no menu: Escape is the program's");
        assert_eq!(cursor_at(&m, area, 10, 290), Cursor::Pointer, "the program's own area: its shape");
        assert_eq!(edit_key(Key::Ctrl('a', false)), Some(phai_surface::EditKey::SelectAll));
        assert_eq!(edit_key(Key::Ctrl('t', false)), None);
        use phai_surface::edit::Move as Mv;
        use phai_surface::EditKey as E;
        assert_eq!(edit_key_with(Key::Left, true, false), Some(E::Select(Mv::Left)), "Shift+←");
        assert_eq!(edit_key_with(Key::Left, false, true), Some(E::Go(Mv::WordLeft)), "Ctrl+←");
        assert_eq!(edit_key_with(Key::Right, true, true), Some(E::Select(Mv::WordRight)), "Ctrl+Shift+→");
        assert_eq!(edit_key_with(Key::Home, false, true), Some(E::Go(Mv::Top)), "Ctrl+Home");
        assert_eq!(edit_key_with(Key::End, true, true), Some(E::Select(Mv::Bottom)), "Ctrl+Shift+End");
        assert_eq!(edit_key_with(Key::Backspace, false, true), Some(E::WordBackspace));
        assert_eq!(edit_key_with(Key::Delete, false, true), Some(E::WordDelete));
        assert_eq!(edit_key_with(Key::Left, false, false), Some(E::Left), "a plain ← as it always was");
    }

    /// A light theme: the window's inside is the theme's own colour.
    #[test]
    fn a_light_window() {
        let mut t = Try { live: Live { theme: Theme::LIGHT, ..Live::default() }, clicks: 0 };
        let c = picture(&mut t, None);
        assert_eq!(c.px[5 * 200 + 5] & 0xffffff, 0xffffff, "white");
    }

    /// A click on a row of tabs reaches the program as a tab shown, closed or new; the window draws
    /// the tab shown lighter than the frame behind the others.
    #[test]
    fn clicks_on_tabs_reach_the_program() {
        use phai_surface::{tabs, TabHit, Tabs};
        let mut t = Tabbed { live: Live::default(), got: Vec::new() };
        t.live.tabs.insert("tabs".into(), Tabs { names: vec!["ไผ่".into(), "วิกิพีเดีย".into()], shown: 0, ..Tabs::default() });
        let area = Rect::new(0, 0, 600, 120);
        let (places, plus) = tabs::places(Rect::new(0, 0, 600, 42), 2);
        let mut c = Canvas::new(600, 120);
        let mut look = phai_display::look(600, 120);
        let mut s = Surface { c: &mut c, look: &mut look };
        let close = tabs::close_rect(places[1]);
        for (x, y, b) in [(places[1].x + 30, 25, phai_input::BTN_LEFT), (close.x + 10, close.y + 10, phai_input::BTN_LEFT), (plus.x + 10, plus.y + 10, phai_input::BTN_LEFT), (places[0].x + 30, 25, phai_input::BTN_MIDDLE)] {
            assert!(press(&mut t, &mut s, area, x, y, b as u32, true));
        }
        assert_eq!(t.got, [TabHit::Show(1), TabHit::Close(1), TabHit::New, TabHit::Close(0)]);
        let pic = picture(&mut t, None);
        let lum = |p: u32| (p >> 16 & 0xff) + (p >> 8 & 0xff) + (p & 0xff);
        let (on, off) = (pic.px[30 * 600 + places[0].x as usize + 100], pic.px[30 * 600 + places[1].x as usize + 100]);
        assert!(lum(on) > lum(off), "the tab shown {on:08x} lighter than the others {off:08x}");
    }

    /// A text area of a library's own (phai-editor's code editor on Linux): drawn by it, the pointer and every
    /// key its own (Tab too, Ctrl+C and Ctrl+V through the clipboard), the program told its words changed.
    #[test]
    fn a_library_s_own_text_area_hears_the_pointer_and_the_keys() {
        use phai_surface::own::{Own, OwnDid, OwnKey, OwnLook, Owned};
        use std::sync::{Arc, Mutex};
        #[derive(Default)]
        struct Fake {
            heard: Arc<Mutex<Vec<String>>>,
            words: String,
            /// What a drag and a let go do change it (Studio's design surface: a control moved, one drawn)
            moves: bool,
        }
        impl Own for Fake {
            fn draw(&mut self, _: &mut dyn Painter, r: Rect, look: &OwnLook) {
                self.heard.lock().unwrap().push(format!("draw {} {}", r.w, look.focused));
            }
            fn key(&mut self, _: &mut dyn Painter, _: Rect, k: OwnKey) -> OwnDid {
                self.heard.lock().unwrap().push(format!("key {:x} {} {}", k.vk, k.ctrl, k.shift));
                match (k.vk, k.ctrl) {
                    (0x43, true) => OwnDid { took: true, copy: Some(self.words.clone()), ..OwnDid::default() },
                    (0x56, true) => OwnDid { took: true, paste: true, ..OwnDid::default() },
                    (0x1B, _) => OwnDid::default(),
                    _ => OwnDid::took(),
                }
            }
            fn type_text(&mut self, _: &mut dyn Painter, _: Rect, s: &str) -> OwnDid {
                self.words.push_str(s);
                OwnDid::changed()
            }
            fn press(&mut self, _: &mut dyn Painter, _: Rect, x: i32, y: i32, clicks: u32, _: bool) -> OwnDid {
                self.heard.lock().unwrap().push(format!("press {x} {y} {clicks}"));
                OwnDid::took()
            }
            fn drag(&mut self, _: &mut dyn Painter, _: Rect, x: i32, _: i32) -> OwnDid {
                self.heard.lock().unwrap().push(format!("drag {x}"));
                if self.moves { OwnDid::changed() } else { OwnDid::took() }
            }
            fn release_did(&mut self) -> OwnDid {
                OwnDid { changed: self.moves, ..OwnDid::default() }
            }
            fn wheel(&mut self, _: Rect, lines: i32, _: bool) -> OwnDid {
                self.heard.lock().unwrap().push(format!("wheel {lines}"));
                OwnDid::took()
            }
            fn paste(&mut self, s: &str) -> OwnDid {
                self.words.push_str(s);
                OwnDid::changed()
            }
            fn text(&self) -> String {
                self.words.clone()
            }
            fn set_text(&mut self, s: &str) {
                self.words = s.to_string();
            }
            fn selection(&self) -> (usize, usize) {
                (0, 0)
            }
            fn select(&mut self, _: usize, _: usize) {}
            fn replace_selection(&mut self, s: &str) {
                self.words = s.to_string();
            }
            fn as_any(&mut self) -> &mut dyn std::any::Any {
                self
            }
        }
        static F: Form<'static> = Form { name: "F", title: "", size: [400, 200], controls: &[
            Control { kind: Kind::Text, id: "code", text: "", bounds: [0, 0, 300, 150], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Edit, id: "e", text: "", bounds: [0, 160, 300, 30], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        ] };
        struct P(Live, Vec<String>);
        impl Program for P {
            fn form(&self) -> &Form<'static> { &F }
            fn live(&self) -> &Live { &self.0 }
            fn live_mut(&mut self) -> &mut Live { &mut self.0 }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn typed(&mut self, id: &str) { self.1.push(id.to_string()); }
        }
        let heard = Arc::new(Mutex::new(Vec::new()));
        let mut live = Live::default();
        live.owned.insert("code".into(), Owned::new(Box::new(Fake { heard: heard.clone(), words: String::new(), moves: false })));
        let mut p = P(live, vec![]);
        let area = Rect::new(0, 0, 400, 200);
        let mut s = Measuring;
        // drawn by itself, and a copy of what the form shows shares it (Live is cloned each frame)
        let copy = p.0.clone();
        phai_surface::draw(&mut s, &F, area, &copy, None);
        assert!(heard.lock().unwrap().iter().any(|h| h == "draw 300 false"), "{:?}", heard.lock().unwrap());
        // a press gives it the keyboard; a second near it soon after is a double-click; a drag follows
        assert!(press(&mut p, &mut s, area, 40, 20, phai_input::BTN_LEFT as u32, true));
        press(&mut p, &mut s, area, 40, 20, phai_input::BTN_LEFT as u32, false);
        press(&mut p, &mut s, area, 41, 20, phai_input::BTN_LEFT as u32, true);
        moved_with(&mut p, &mut s, area, 90, 20);
        press(&mut p, &mut s, area, 90, 20, phai_input::BTN_LEFT as u32, false);
        moved_with(&mut p, &mut s, area, 95, 20);
        assert_eq!(p.0.focus.as_deref(), Some("code"));
        // letters typed, Tab kept (it does not move to the next box), Ctrl+C and Ctrl+V through the clipboard
        let clip = std::cell::RefCell::new(None::<String>);
        let get = || Some("ป้อน".to_string());
        let set = |w: &str| *clip.borrow_mut() = Some(w.to_string());
        set_mods(false, false);
        assert!(form_key(&mut p, &mut s, area, Key::Char('ก'), Some((&get, &set))));
        assert!(form_key(&mut p, &mut s, area, Key::Tab, Some((&get, &set))));
        assert_eq!(p.0.focus.as_deref(), Some("code"), "Tab is the editor's");
        assert!(form_key(&mut p, &mut s, area, Key::Ctrl('c', false), Some((&get, &set))));
        assert_eq!(clip.borrow().as_deref(), Some("ก"));
        assert!(form_key(&mut p, &mut s, area, Key::Ctrl('v', false), Some((&get, &set))));
        assert_eq!(p.0.owned["code"].lock().text(), "กป้อน");
        set_mods(true, false);
        form_key(&mut p, &mut s, area, Key::Left, None);
        set_mods(false, false);
        // Escape not taken: the form's
        assert!(!form_key(&mut p, &mut s, area, Key::Escape, None));
        assert!(wheel(&mut p, area, 40, 40, 0.0, 96.0, false));
        assert_eq!(p.1, ["code", "code"], "told twice: the letter and the paste");
        let h = heard.lock().unwrap().clone();
        for want in ["press 40 20 1", "press 41 20 2", "drag 90", "key 9 false false", "key 25 false true", "key 1b false false", "wheel 2"] {
            assert!(h.iter().any(|x| x == want), "{want}: {h:?}");
        }
        assert!(!h.iter().any(|x| x == "drag 95"), "let go: no more drag: {h:?}");
        // a control a drag and a let go change: its program hears both
        p.0.owned.insert("code".into(), Owned::new(Box::new(Fake { heard: heard.clone(), words: String::new(), moves: true })));
        p.1.clear();
        press(&mut p, &mut s, area, 40, 20, phai_input::BTN_LEFT as u32, true);
        moved_with(&mut p, &mut s, area, 60, 20);
        press(&mut p, &mut s, area, 60, 20, phai_input::BTN_LEFT as u32, false);
        assert_eq!(p.1, ["code", "code"], "the drag and the let go");
    }

    /// An editable combo (Properties' drop-down in Studio): Thai letters typed after the item shown, Backspace takes
    /// the last letter (not half of one: a whole char), Ctrl+V the clipboard's first line, each its TextChanged; Enter
    /// makes the words its choice (its on_change); a combo only chosen from takes no letters.
    #[test]
    fn an_editable_combo_takes_words_typed_and_enter() {
        static F: Form<'static> = Form { name: "P", title: "", size: [300, 100], controls: &[
            Control { kind: Kind::Combo, id: "choices", text: "", bounds: [0, 0, 300, 26], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "choice_made" },
            Control { kind: Kind::Combo, id: "fixed", text: "", bounds: [0, 40, 300, 26], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "fixed" },
        ] };
        struct P(Live, Vec<String>);
        impl Program for P {
            fn form(&self) -> &Form<'static> { &F }
            fn live(&self) -> &Live { &self.0 }
            fn live_mut(&mut self) -> &mut Live { &mut self.0 }
            fn clicked(&mut self, c: &Control<'static>) { self.1.push(format!("clicked {}", c.id)); }
            fn typed(&mut self, id: &str) { self.1.push(format!("typed {id}")); }
        }
        let mut live = Live::default();
        live.set_items("choices", vec!["Left".into(), "Right".into()]);
        live.combos.get_mut("choices").unwrap().editable = true;
        live.combos.get_mut("choices").unwrap().chosen = Some(0);
        live.set_items("fixed", vec!["A".into(), "B".into()]);
        live.focus = Some("choices".into());
        let mut p = P(live, vec![]);
        let area = Rect::new(0, 0, 300, 100);
        let mut s = Measuring;
        set_mods(false, false);
        let get = || Some("ซ้าย\nอีกบรรทัด".to_string());
        let set = |_: &str| {};
        for ch in ['ก', 'ั'] {
            assert!(form_key(&mut p, &mut s, area, Key::Char(ch), None));
        }
        assert_eq!(p.0.combos["choices"].shown_words(), Some("Leftกั"));
        assert!(form_key(&mut p, &mut s, area, Key::Backspace, None));
        assert_eq!(p.0.combos["choices"].shown_words(), Some("Leftก"));
        assert!(form_key(&mut p, &mut s, area, Key::Ctrl('v', false), Some((&get, &set))));
        assert_eq!(p.0.combos["choices"].shown_words(), Some("Leftกซ้าย"));
        assert_eq!(p.0.combos["choices"].chosen, None);
        assert!(form_key(&mut p, &mut s, area, Key::Enter, None));
        assert_eq!(p.1, ["typed choices", "typed choices", "typed choices", "typed choices", "clicked choices"]);
        // a combo only chosen from: a letter is not its
        p.0.focus = Some("fixed".into());
        p.1.clear();
        assert!(!form_key(&mut p, &mut s, area, Key::Char('x'), None));
        assert_eq!(p.0.combos["fixed"].words, None);
        assert!(p.1.is_empty(), "{:?}", p.1);
    }

    /// A list's row dragged onto a text area of a library's own (Studio's Toolbox onto its design surface): told
    /// where it would land as it goes over, that it left, and the drop where it is let go - its words with it; a
    /// click that shakes a little, or a let go elsewhere, drops nothing; the list keeps its row chosen meanwhile.
    #[test]
    fn a_list_s_row_dragged_onto_a_library_s_control() {
        use phai_surface::own::{Own, OwnDid, OwnKey, OwnLook, Owned};
        use phai_surface::list::{List, Row};
        use std::sync::{Arc, Mutex};
        struct Target(Arc<Mutex<Vec<String>>>);
        impl Own for Target {
            fn draw(&mut self, _: &mut dyn Painter, _: Rect, _: &OwnLook) {}
            fn key(&mut self, _: &mut dyn Painter, _: Rect, _: OwnKey) -> OwnDid { OwnDid::default() }
            fn type_text(&mut self, _: &mut dyn Painter, _: Rect, _: &str) -> OwnDid { OwnDid::default() }
            fn press(&mut self, _: &mut dyn Painter, _: Rect, _: i32, _: i32, _: u32, _: bool) -> OwnDid { OwnDid::took() }
            fn drag(&mut self, _: &mut dyn Painter, _: Rect, _: i32, _: i32) -> OwnDid { OwnDid::took() }
            fn wheel(&mut self, _: Rect, _: i32, _: bool) -> OwnDid { OwnDid::default() }
            fn paste(&mut self, _: &str) -> OwnDid { OwnDid::default() }
            fn drop_over(&mut self, _: &mut dyn Painter, r: Rect, x: i32, y: i32, what: &str) -> bool {
                self.0.lock().unwrap().push(format!("over {} {} {what}", x - r.x, y - r.y));
                true
            }
            fn drop_left(&mut self) {
                self.0.lock().unwrap().push("left".into());
            }
            fn dropped(&mut self, _: &mut dyn Painter, r: Rect, x: i32, y: i32, what: &str) -> OwnDid {
                self.0.lock().unwrap().push(format!("dropped {} {} {what}", x - r.x, y - r.y));
                OwnDid::changed()
            }
            fn text(&self) -> String { String::new() }
            fn set_text(&mut self, _: &str) {}
            fn selection(&self) -> (usize, usize) { (0, 0) }
            fn select(&mut self, _: usize, _: usize) {}
            fn replace_selection(&mut self, _: &str) {}
            fn as_any(&mut self) -> &mut dyn std::any::Any { self }
        }
        static F: Form<'static> = Form { name: "T", title: "", size: [400, 200], controls: &[
            Control { kind: Kind::List, id: "tools", text: "", bounds: [0, 0, 100, 200], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Text, id: "surface", text: "", bounds: [120, 0, 280, 200], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        ] };
        struct P(Live, Vec<String>);
        impl Program for P {
            fn form(&self) -> &Form<'static> { &F }
            fn live(&self) -> &Live { &self.0 }
            fn live_mut(&mut self) -> &mut Live { &mut self.0 }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn typed(&mut self, id: &str) { self.1.push(id.to_string()); }
            fn chose(&mut self, id: &str, i: usize) { self.1.push(format!("chose {id} {i}")); }
        }
        let heard = Arc::new(Mutex::new(Vec::new()));
        let mut live = Live::default();
        live.lists.insert("tools".into(), List::new(vec![Row::new("button", "ปุ่ม"), Row::new("label", "ป้ายข้อความ")]));
        live.owned.insert("surface".into(), Owned::new(Box::new(Target(heard.clone()))));
        let mut p = P(live, vec![]);
        let area = Rect::new(0, 0, 400, 200);
        let mut s = Measuring;
        set_mods(false, false);
        let left = phai_input::BTN_LEFT as u32;
        // a click that shakes a little: chosen, nothing dropped
        assert!(press(&mut p, &mut s, area, 20, 10, left, true));
        let chosen = p.0.lists["tools"].chosen;
        assert!(chosen.is_some(), "{:?}", p.1);
        moved_with(&mut p, &mut s, area, 22, 12);
        press(&mut p, &mut s, area, 22, 12, left, false);
        assert!(heard.lock().unwrap().is_empty(), "{:?}", heard.lock().unwrap());
        // held and dragged over the surface, off it, back, let go there
        std::thread::sleep(crate::sys::double_click_time() + std::time::Duration::from_millis(30));
        press(&mut p, &mut s, area, 20, 10, left, true);
        moved_with(&mut p, &mut s, area, 200, 50);
        assert_eq!(p.0.lists["tools"].chosen, chosen, "the list keeps its row");
        moved_with(&mut p, &mut s, area, 60, 150);
        moved_with(&mut p, &mut s, area, 210, 60);
        press(&mut p, &mut s, area, 210, 60, left, false);
        let words = p.0.lists["tools"].rows[chosen.unwrap()].words.clone();
        let h = heard.lock().unwrap().clone();
        assert_eq!(h, [format!("over 80 50 {words}"), "left".to_string(), format!("over 90 60 {words}"), format!("dropped 90 60 {words}")], "{h:?}");
        assert_eq!(p.1.last().map(String::as_str), Some("surface"), "its program told it changed");
        // let go off it: nothing dropped, it told it was left
        heard.lock().unwrap().clear();
        std::thread::sleep(crate::sys::double_click_time() + std::time::Duration::from_millis(30));
        press(&mut p, &mut s, area, 20, 10, left, true);
        moved_with(&mut p, &mut s, area, 200, 50);
        moved_with(&mut p, &mut s, area, 60, 150);
        press(&mut p, &mut s, area, 60, 150, left, false);
        assert_eq!(heard.lock().unwrap().clone(), [format!("over 80 50 {words}"), "left".to_string()]);
        // a window with no library's control: a row held is no drag
        p.0.owned.clear();
        std::thread::sleep(crate::sys::double_click_time() + std::time::Duration::from_millis(30));
        press(&mut p, &mut s, area, 20, 10, left, true);
        assert!(LIST_DRAG.with(|d| d.borrow().is_none()));
        press(&mut p, &mut s, area, 20, 10, left, false);
    }
}
