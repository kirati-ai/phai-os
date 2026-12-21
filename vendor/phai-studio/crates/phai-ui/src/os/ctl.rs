//! The controls as a program's code uses them - `ui.name.text()`, `ui.ok.set_enabled(false)` -
//! the same types and methods as `phai_ui::ctl` on Windows (and phai-web's), working on what the
//! form shows (phai-surface's `Live`).

use crate::os::form::{ctl_of, rows, with_ctl, with_live, WORLD};
use crate::os::win::HWND;

pub use crate::os::components::{ColorDialog, FolderBrowserDialog, OpenFileDialog, SaveFileDialog};
pub use crate::os::tree::Node;

/// Whether a kind is typed into (its words are what is typed).
fn typed_in(kind: &str) -> bool {
    matches!(kind, "edit" | "textarea" | "richtext" | "masked" | "number")
}

/// The words a control shows: a box's text, a button's, a check box's, the line chosen.
fn text_of(h: HWND) -> String {
    let Some((kind, id)) = ctl_of(h) else { return String::new() };
    with_live(|l| match kind.as_str() {
        // a text area of a library's own (phai-editor's): its words are its own
        k if typed_in(k) && l.owned.contains_key(&id) => l.owned.get(&id).map(|o| o.lock().text()).unwrap_or_default(),
        k if typed_in(k) => l.edits.get(&id).map(|e| e.text.clone()).unwrap_or_default(),
        // the item chosen, else the words typed in an editable combo's box
        "combo" => l.combos.get(&id).and_then(|c| c.shown_words().map(str::to_string)).or_else(|| l.text.get(&id).cloned()).unwrap_or_default(),
        "list" | "listbox" | "checkedlist" => l.chosen(&id).map(|r| r.words.clone()).unwrap_or_default(),
        _ => l.text.get(&id).cloned().unwrap_or_default(),
    })
}

fn set_text_of(h: HWND, s: &str) {
    let Some((kind, id)) = ctl_of(h) else { return };
    let max = with_ctl(h, |c| c.max_length).flatten();
    with_live(|l| match kind.as_str() {
        k if typed_in(k) && l.owned.contains_key(&id) => {
            if let Some(o) = l.owned.get(&id) {
                o.lock().set_text(s);
            }
        }
        k if typed_in(k) => {
            let s: String = match max {
                Some(n) => s.chars().take(n).collect(),
                None => s.to_string(),
            };
            let e = l.edits.entry(id).or_default();
            e.caret = s.len();
            e.anchor = None;
            e.left = None;
            e.text = s;
        }
        "combo" => {
            let at = l.combos.get(&id).and_then(|c| c.items.iter().position(|x| x == s));
            l.choose(&id, at);
            // an editable combo shows words that are no item of it, as Windows' DropDown does
            if let Some(c) = l.combos.get_mut(&id).filter(|c| c.editable) {
                c.words = (!s.is_empty() || at.is_some()).then(|| s.to_string());
            }
            l.set_text(&id, s);
        }
        "list" | "listbox" | "checkedlist" => {
            if let Some(list) = l.lists.get_mut(&id) {
                list.chosen = list.rows.iter().position(|r| r.words == s);
            }
        }
        _ => l.set_text(&id, s),
    })
}

fn id_of(h: HWND) -> String {
    ctl_of(h).map(|c| c.1).unwrap_or_default()
}

/// What every control does - WinForms' Control.
pub trait Control: Copy {
    fn hwnd(self) -> HWND;
    fn text(self) -> String {
        text_of(self.hwnd())
    }
    fn set_text(self, s: &str) {
        set_text_of(self.hwnd(), s)
    }
    fn enabled(self) -> bool {
        let id = id_of(self.hwnd());
        with_live(|l| !l.off.contains(&id))
    }
    fn set_enabled(self, on: bool) {
        let id = id_of(self.hwnd());
        with_live(|l| {
            if on {
                l.off.remove(&id);
            } else {
                l.off.insert(id);
            }
        });
    }
    fn visible(self) -> bool {
        let id = id_of(self.hwnd());
        with_live(|l| !l.hidden.contains(&id))
    }
    fn set_visible(self, on: bool) {
        crate::os::form::set_visible(self.hwnd(), on)
    }
    fn show(self) {
        self.set_visible(true)
    }
    fn hide(self) {
        self.set_visible(false)
    }
    /// The keyboard to it (a text box: its caret).
    fn focus(self) {
        let id = id_of(self.hwnd());
        with_live(|l| l.focus = Some(id));
    }
    fn focused(self) -> bool {
        let id = id_of(self.hwnd());
        with_live(|l| l.focus.as_deref() == Some(id.as_str()))
    }
    /// The words shown when the pointer rests on it (phai-surface's tips: step ล2).
    fn set_tooltip(self, _text: &str) {}
    /// Its own colour behind its words (BackColor; empty: the theme's), drawn over the theme's look as Windows
    /// draws it: its own declaration (`#id { background }`), the others it has kept.
    fn set_back_color(self, css: &str) {
        crate::os::form::set_own_decl(self.hwnd(), "background", css);
    }
    /// Its words' own colour (ForeColor; empty: the theme's).
    fn set_fore_color(self, css: &str) {
        crate::os::form::set_own_decl(self.hwnd(), "color", css);
    }
    fn bring_to_front(self) {}
    fn send_to_back(self) {}
    fn refresh(self) {
        self.invalidate()
    }
    /// Asks for its Paint to run again ([`crate::os::paint`]): once, after the method that asks.
    fn invalidate(self) {
        crate::os::form::repaint(self.hwnd())
    }
    /// The size inside it now, as its window lays it out, in the form's pixels - ClientSize; as designed before
    /// the window is shown.
    fn client_size(self) -> (i32, i32) {
        let Some((window, id, designed)) = with_ctl(self.hwnd(), |c| (c.window, c.id.clone(), (c.place.w, c.place.h))) else { return (0, 0) };
        crate::os::form::WORLD.with(|w| w.borrow().laid.get(&window).and_then(|l| l.get(&id)).copied()).unwrap_or(designed)
    }
    fn suspend_layout(self) {}
    fn resume_layout(self) {}
    /// Holds the mouse (Capture): a drawn window gives a control every move of a drag that began on it
    /// already, so there is nothing to hold.
    fn set_capture(self, _on: bool) {}
    fn capture(self) -> bool {
        false
    }
    /// Its classes, as the form gave them or [`Control::set_class`] since (`card primary`).
    fn class(self) -> String {
        with_ctl(self.hwnd(), |c| c.class.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default()
    }
    /// Other classes for it while it is shown: its look is then what the theme says of them (phai-surface's
    /// `Live::classes`), as on Windows.
    fn set_class(self, classes: &str) {
        let id = id_of(self.hwnd());
        let k = classes.split_whitespace().collect::<Vec<_>>().join(" ");
        // what the program reads back, and what is drawn: with the classes its kind is drawn with besides (a
        // label's `wrap`, a link's `link`) and where its words sit, as the form's own are
        let Some((kind, align)) = with_ctl(self.hwnd(), |c| {
            c.class = k.clone();
            (c.kind.clone(), c.align)
        }) else {
            return;
        };
        let extra = crate::os::host::surface_kind(&kind).map(|(_, e)| e).unwrap_or("");
        let drawn = format!("{k} {extra} {align}").split_whitespace().collect::<Vec<_>>().join(" ");
        with_live(|l| l.classes.insert(id, drawn));
    }
}

macro_rules! control {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
        pub struct $name(pub HWND);

        impl std::ops::Deref for $name {
            type Target = HWND;
            fn deref(&self) -> &HWND {
                &self.0
            }
        }
        impl From<$name> for HWND {
            fn from(c: $name) -> HWND {
                c.0
            }
        }
        impl Control for $name {
            fn hwnd(self) -> HWND {
                self.0
            }
        }
        #[allow(dead_code)]
        impl $name {
            pub fn hwnd(self) -> HWND {
                self.0
            }
            pub fn text(self) -> String {
                Control::text(self)
            }
            pub fn set_text(self, s: &str) {
                Control::set_text(self, s)
            }
            pub fn enabled(self) -> bool {
                Control::enabled(self)
            }
            pub fn set_enabled(self, on: bool) {
                Control::set_enabled(self, on)
            }
            pub fn visible(self) -> bool {
                Control::visible(self)
            }
            pub fn set_visible(self, on: bool) {
                Control::set_visible(self, on)
            }
            pub fn show(self) {
                Control::show(self)
            }
            pub fn hide(self) {
                Control::hide(self)
            }
            pub fn focus(self) {
                Control::focus(self)
            }
            pub fn focused(self) -> bool {
                Control::focused(self)
            }
            pub fn set_tooltip(self, text: &str) {
                Control::set_tooltip(self, text)
            }
            pub fn set_back_color(self, css: &str) {
                Control::set_back_color(self, css)
            }
            pub fn set_fore_color(self, css: &str) {
                Control::set_fore_color(self, css)
            }
            pub fn bring_to_front(self) {}
            pub fn send_to_back(self) {}
            pub fn refresh(self) {
                Control::refresh(self)
            }
            pub fn invalidate(self) {
                Control::invalidate(self)
            }
            pub fn client_size(self) -> (i32, i32) {
                Control::client_size(self)
            }
            pub fn suspend_layout(self) {}
            pub fn resume_layout(self) {}
            pub fn set_capture(self, on: bool) {
                Control::set_capture(self, on)
            }
            pub fn capture(self) -> bool {
                Control::capture(self)
            }
            pub fn class(self) -> String {
                Control::class(self)
            }
            pub fn set_class(self, classes: &str) {
                Control::set_class(self, classes)
            }
        }
    };
}

control!(Label);
control!(Button);
control!(CheckBox);
control!(RadioButton);
control!(TextBox);
control!(RichTextBox);
control!(MaskedTextBox);
control!(ComboBox);
control!(ListBox);
control!(CheckedListBox);
control!(NumericUpDown);
control!(TrackBar);
control!(ProgressBar);
control!(GroupBox);
control!(Panel);
control!(StatusBar);
control!(PictureBox);
control!(
    /// WinForms' LinkLabel: words that are a link, its click the form's method.
    LinkLabel
);
control!(
    /// WinForms' ContextMenuStrip: it opens on a right-click on the controls that have it (the form's
    /// `context_menu`), its items' state changed through the window's `set_menu_item_*`.
    ContextMenu
);
control!(
    /// WinForms' TabControl: tabs across its top, each a page of the form's controls.
    TabControl
);
control!(
    /// WinForms' DataGridView: rows of cells under a header of columns (its methods: `crate::os::grid`).
    Grid
);
control!(
    /// WinForms' TreeView: nodes under nodes, opened and closed (its methods: `crate::os::tree`).
    TreeView
);
control!(
    /// WinForms' ListView in its details view: rows under a header of columns, chosen but not typed into -
    /// drawn as a grid that cannot be changed (its methods: `crate::os::grid`).
    ListView
);
control!(
    /// WinForms' WebBrowser: a web page. Linux has no page engine in Phai's forms yet, so it says the page
    /// cannot be shown here, as a Windows program built without its `browser` feature does.
    WebBrowser
);
control!(
    /// WinForms' SplitContainer: two panes and the bar between them the pointer drags (phai-surface's
    /// panel of class `split`, [`phai_surface::split`]).
    SplitContainer
);

/// What split container `h` holds now, read or changed.
pub(crate) fn with_split<R>(h: HWND, f: impl FnOnce(&mut phai_surface::split::Split) -> R) -> Option<R> {
    let id = id_of(h);
    with_live(|l| l.splits.get_mut(&id).map(f))
}

impl SplitContainer {
    /// The first pane's width (or height), design pixels.
    pub fn splitter_distance(self) -> i32 {
        with_split(self.0, |s| s.distance).unwrap_or(0)
    }
    /// Moves the bar; the panes' controls follow (kept where both panes have their least room).
    pub fn set_splitter_distance(self, d: i32) {
        let size = with_ctl(self.0, |c| if c.place.dock == "fill" { None } else { Some((c.place.w, c.place.h)) }).flatten();
        with_split(self.0, |s| {
            let total = size.map_or(i32::MAX, |(w, h)| if s.vertical { w } else { h });
            s.distance = d.clamp(0, (total - phai_surface::split::BAR).max(0));
        });
        // the second pane kept: measured, as client_size is, at the split's designed size
        crate::os::props::keep_second(self.0);
    }
    /// Whether the panes are side by side (Orientation.Vertical) - as the form says.
    pub fn is_vertical(self) -> bool {
        with_split(self.0, |s| s.vertical).unwrap_or(true)
    }
    /// Whether the first pane is folded away, the second taking all the room - Panel1Collapsed.
    pub fn panel1_collapsed(self) -> bool {
        with_split(self.0, |s| s.collapsed == 1).unwrap_or(false)
    }
    /// The first pane folded away (the second takes all the room) or back.
    pub fn set_panel1_collapsed(self, on: bool) {
        collapse(self.0, 1, on)
    }
    /// Whether the second pane is folded away - Panel2Collapsed.
    pub fn panel2_collapsed(self) -> bool {
        with_split(self.0, |s| s.collapsed == 2).unwrap_or(false)
    }
    /// The second pane folded away (the first takes all the room) or back.
    pub fn set_panel2_collapsed(self, on: bool) {
        collapse(self.0, 2, on)
    }
}

fn collapse(h: HWND, which: u8, on: bool) {
    with_split(h, |s| {
        if on {
            s.collapsed = which;
        } else if s.collapsed == which {
            s.collapsed = 0;
        }
    });
}

impl TabControl {
    /// The tabs' words, as many as are given (a document's tabs: one a file open): the tab shown kept when it is
    /// still there, else the last. None given: the strip is empty.
    /// ไทย: ตั้งชื่อแท็บใหม่ทั้งชุด (จำนวนตามที่ให้) แท็บที่เปิดอยู่ยังอยู่ถ้ายังมี
    pub fn set_tabs(self, names: &[&str]) {
        let id = id_of(self.0);
        with_live(|l| {
            let t = l.tabs.entry(id).or_default();
            t.names = names.iter().map(|s| s.to_string()).collect();
            t.shown = t.shown.min(names.len().saturating_sub(1));
            // pictures, groups and colours follow the names one for one: none kept past them
            t.pictures.truncate(names.len());
            t.group.truncate(names.len());
            t.colors.truncate(names.len());
        });
    }
    /// How many tabs there are.
    pub fn tab_count(self) -> usize {
        let id = id_of(self.0);
        with_live(|l| l.tabs.get(&id).map_or(0, |t| t.names.len()))
    }
    /// While its `tabclose` runs (a tab's × clicked, or the tab middle-clicked): which tab; else None.
    pub fn closing_tab(self) -> Option<usize> {
        crate::os::form::WORLD.with(|w| w.borrow().closing_tab)
    }
    /// The place of the tab in front (0 is the first).
    /// ไทย: แท็บที่อยู่หน้าอยู่ลำดับที่เท่าไร (แท็บแรกคือ 0)
    pub fn selected_index(self) -> usize {
        let id = id_of(self.0);
        with_live(|l| l.tabs.get(&id).map_or(0, |t| t.shown))
    }
    /// Goes to page `i`, its controls shown, as a click on its tab would (its method runs). A page that
    /// is not there: nothing.
    pub fn select_tab(self, i: usize) {
        let id = id_of(self.0);
        if crate::os::form::select_page(&id, i) {
            crate::os::form::fire(self.0, "click");
        }
    }
}

impl Button {
    /// A click, as the pointer would make it: its method runs.
    pub fn perform_click(self) {
        crate::os::form::fire(self.0, "click");
    }
}

fn checked_of(h: HWND) -> bool {
    let id = id_of(h);
    with_live(|l| l.checked.contains(&id))
}

impl CheckBox {
    pub fn checked(self) -> bool {
        checked_of(self.0)
    }
    pub fn set_checked(self, on: bool) {
        crate::os::form::set_checked(self.0, on)
    }
}

impl RadioButton {
    pub fn checked(self) -> bool {
        checked_of(self.0)
    }
    pub fn set_checked(self, on: bool) {
        crate::os::form::set_checked(self.0, on)
    }
}

macro_rules! text_edit {
    ($name:ident) => {
        impl $name {
            pub fn clear(self) {
                self.set_text("");
            }
            /// Words added at the end, the caret after them and the view brought to it, as on Windows. Costs what
            /// the words added are, not what the box holds: a log of 100,000 lines added to a line at a time stays
            /// quick. What the program adds is not cut by MaxLength, which bounds typing only.
            pub fn append_text(self, s: &str) {
                let id = id_of(self.0);
                with_live(|l| {
                    let e = l.edits.entry(id).or_default();
                    e.text.push_str(s);
                    e.caret = e.text.len();
                    e.anchor = None;
                    e.scrolled = false;
                    e.left = None;
                    e.marks.clear();
                });
            }
            /// Scrolls so the caret can be seen (a text area's view brought back to it).
            pub fn scroll_to_caret(self) {
                let id = id_of(self.0);
                with_live(|l| {
                    if let Some(e) = l.edits.get_mut(&id) {
                        e.scrolled = false;
                        e.left = None;
                    }
                });
            }
            pub fn select_all(self) {
                let id = id_of(self.0);
                with_live(|l| {
                    if let Some(e) = l.edits.get_mut(&id) {
                        e.anchor = Some(0);
                        e.caret = e.text.len();
                        e.left = None;
                    }
                });
            }
            /// Whether it cannot be typed in. (Typing is stopped by the window: step ล2 draws it
            /// as read-only too.)
            pub fn read_only(self) -> bool {
                with_ctl(self.0, |c| c.read_only).unwrap_or(false)
            }
            pub fn set_read_only(self, on: bool) {
                with_ctl(self.0, |c| c.read_only = on);
            }
            /// The most letters it takes.
            pub fn set_max_length(self, n: i32) {
                with_ctl(self.0, |c| c.max_length = usize::try_from(n).ok().filter(|n| *n > 0));
            }
            /// Its words line by line.
            pub fn lines(self) -> Vec<String> {
                self.text().lines().map(str::to_string).collect()
            }
            /// Chooses `length` letters from `start` (UTF-16 places, as on Windows); the caret at their end.
            pub fn select(self, start: usize, length: usize) {
                let id = id_of(self.0);
                with_live(|l| {
                    if let Some(o) = l.owned.get(&id) {
                        let mut o = o.lock();
                        let text = o.text();
                        let (a, b) = (byte_at(&text, start), byte_at(&text, start.saturating_add(length)));
                        o.select(a, b);
                        return;
                    }
                    if let Some(e) = l.edits.get_mut(&id) {
                        let a = byte_at(&e.text, start);
                        let b = byte_at(&e.text, start.saturating_add(length));
                        e.anchor = (b != a).then_some(a);
                        e.caret = b;
                        // the program moved the caret: a view scrolled sideways goes back to it
                        e.left = None;
                    }
                });
            }
            /// Where the chosen words begin (or where the caret is), in UTF-16 places.
            pub fn selection_start(self) -> usize {
                let (a, _) = chosen_range(self.0);
                self.text()[..a].encode_utf16().count()
            }
            /// How many letters are chosen (UTF-16 places).
            pub fn selection_length(self) -> usize {
                let (a, b) = chosen_range(self.0);
                self.text()[a..b].encode_utf16().count()
            }
            /// The words chosen.
            pub fn selected_text(self) -> String {
                let (a, b) = chosen_range(self.0);
                self.text()[a..b].to_string()
            }
            /// Puts words in at the caret, in place of the chosen ones; the caret after them.
            pub fn paste_text(self, s: &str) {
                let id = id_of(self.0);
                let (a, b) = chosen_range(self.0);
                with_live(|l| {
                    if let Some(o) = l.owned.get(&id) {
                        o.lock().replace_selection(s);
                        return;
                    }
                    if let Some(e) = l.edits.get_mut(&id) {
                        e.text.replace_range(a..b, s);
                        e.caret = a + s.len();
                        e.anchor = None;
                        e.left = None;
                    }
                });
            }
        }
    };
}

/// The byte where UTF-16 place `at` falls in `s` (its end when past it; never inside a letter).
fn byte_at(s: &str, at: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= at {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

/// A text box's chosen words as bytes: from the smaller end to the larger (the caret twice when none).
fn chosen_range(h: HWND) -> (usize, usize) {
    let id = id_of(h);
    with_live(|l| {
        if let Some(o) = l.owned.get(&id) {
            return o.lock().selection();
        }
        let Some(e) = l.edits.get(&id) else { return (0, 0) };
        let fit = |i: usize| {
            let mut i = i.min(e.text.len());
            while !e.text.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        let c = fit(e.caret);
        let a = fit(e.anchor.unwrap_or(c));
        (a.min(c), a.max(c))
    })
}

text_edit!(TextBox);

impl TextBox {
    /// Its letters shown as dots, or as they are - UseSystemPasswordChar, set while it runs.
    pub fn set_password(self, on: bool) {
        with_ctl(self.0, |c| {
            let mut words: Vec<&str> = c.class.split_whitespace().filter(|w| *w != "password").collect();
            if on {
                words.push("password");
            }
            c.class = words.join(" ");
        });
    }
}
text_edit!(RichTextBox);
text_edit!(MaskedTextBox);

impl MaskedTextBox {
    /// What was typed.
    pub fn value(self) -> String {
        self.text()
    }
    pub fn mask_completed(self) -> bool {
        !self.text().is_empty()
    }
}

/// A list's or combo's lines, read.
fn lines_of(h: HWND) -> Vec<String> {
    let Some((kind, id)) = ctl_of(h) else { return Vec::new() };
    with_live(|l| {
        if kind == "combo" {
            l.combos.get(&id).map(|c| c.items.clone()).unwrap_or_default()
        } else {
            l.lists.get(&id).map(|x| x.rows.iter().map(|r| r.words.clone()).collect()).unwrap_or_default()
        }
    })
}

/// A list's or combo's lines changed by `f`, the choice kept on the same line where it can be.
fn change_lines(h: HWND, f: impl FnOnce(&mut Vec<String>, &mut Option<usize>)) {
    let Some((kind, id)) = ctl_of(h) else { return };
    with_live(|l| {
        if kind == "combo" {
            let c = l.combos.entry(id).or_default();
            let mut chosen = c.chosen;
            f(&mut c.items, &mut chosen);
            c.chosen = chosen.filter(|i| *i < c.items.len());
            // emptied (Windows' ResetContent): the words typed in its box go too
            if c.items.is_empty() {
                c.words = None;
            }
        } else {
            let list = l.lists.entry(id).or_default();
            let mut lines: Vec<String> = list.rows.iter().map(|r| r.words.clone()).collect();
            let mut chosen = list.chosen;
            f(&mut lines, &mut chosen);
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            list.rows = rows(&refs);
            list.chosen = chosen.filter(|i| *i < list.rows.len());
            list.marked.retain(|i| *i < list.rows.len());
        }
    });
}

fn chosen_of(h: HWND) -> Option<usize> {
    let (kind, id) = ctl_of(h)?;
    with_live(|l| if kind == "combo" { l.chosen_index(&id) } else { l.lists.get(&id).and_then(|x| x.chosen) })
}

macro_rules! items {
    ($name:ident) => {
        impl $name {
            /// A line at the end: its place.
            pub fn items_add(self, s: &str) -> usize {
                let mut at = 0;
                change_lines(self.0, |v, _| {
                    v.push(s.to_string());
                    at = v.len() - 1;
                });
                at
            }
            pub fn items_insert(self, at: usize, s: &str) {
                change_lines(self.0, |v, chosen| {
                    let at = at.min(v.len());
                    v.insert(at, s.to_string());
                    if let Some(c) = chosen.as_mut().filter(|c| **c >= at) {
                        *c += 1;
                    }
                });
            }
            pub fn items_remove_at(self, at: usize) {
                change_lines(self.0, |v, chosen| {
                    if at < v.len() {
                        v.remove(at);
                        *chosen = match *chosen {
                            Some(c) if c == at => None,
                            Some(c) if c > at => Some(c - 1),
                            c => c,
                        };
                    }
                });
            }
            pub fn items_clear(self) {
                change_lines(self.0, |v, chosen| {
                    v.clear();
                    *chosen = None;
                });
            }
            pub fn items_count(self) -> usize {
                lines_of(self.0).len()
            }
            pub fn item(self, at: usize) -> String {
                lines_of(self.0).get(at).cloned().unwrap_or_default()
            }
            pub fn items(self) -> Vec<String> {
                lines_of(self.0)
            }
            pub fn selected_index(self) -> Option<usize> {
                chosen_of(self.0)
            }
            pub fn set_selected_index(self, i: Option<usize>) {
                change_lines(self.0, |v, chosen| *chosen = i.filter(|i| *i < v.len()));
            }
            pub fn selected_item(self) -> Option<String> {
                self.selected_index().map(|i| self.item(i))
            }
            pub fn find_string_exact(self, s: &str) -> Option<usize> {
                lines_of(self.0).iter().position(|x| x == s)
            }
            pub fn find_string(self, prefix: &str) -> Option<usize> {
                let p = prefix.to_lowercase();
                lines_of(self.0).iter().position(|x| x.to_lowercase().starts_with(&p))
            }
            pub fn begin_update(self) {}
            pub fn end_update(self) {}
        }
    };
}

items!(ComboBox);
items!(ListBox);
items!(CheckedListBox);

impl ListBox {
    /// Every chosen line - SelectedIndices.
    pub fn selected_indices(self) -> Vec<usize> {
        let id = id_of(self.0);
        with_live(|l| l.lists.get(&id).map(|x| x.selected().into_iter().collect()).unwrap_or_default())
    }
}

impl CheckedListBox {
    /// Whether the line at place `i` is ticked (the list's lines chosen together are its ticks).
    pub fn checked(self, i: usize) -> bool {
        let id = id_of(self.0);
        with_live(|l| l.lists.get(&id).is_some_and(|x| x.marked.contains(&i)))
    }
    /// Ticks (`true`) or clears (`false`) the line at place `i`.
    pub fn set_checked(self, i: usize, on: bool) {
        let id = id_of(self.0);
        with_live(|l| {
            if let Some(x) = l.lists.get_mut(&id).filter(|x| i < x.rows.len()) {
                if on {
                    x.marked.insert(i);
                } else {
                    x.marked.remove(&i);
                }
            }
        });
    }
    /// Every ticked line - CheckedIndices.
    pub fn checked_indices(self) -> Vec<usize> {
        let id = id_of(self.0);
        with_live(|l| l.lists.get(&id).map(|x| x.marked.iter().copied().filter(|i| *i < x.rows.len()).collect()).unwrap_or_default())
    }
}

impl NumericUpDown {
    /// The number it shows (its words read as a whole number, kept within its range; its least when none).
    pub fn value(self) -> i32 {
        let (lo, hi) = with_ctl(self.0, |c| c.range).unwrap_or((0, 100));
        self.text().trim().parse::<i64>().map(|v| v.clamp(lo as i64, hi as i64) as i32).unwrap_or(lo)
    }
    /// Kept within its range.
    pub fn set_value(self, v: i32) {
        let (lo, hi) = with_ctl(self.0, |c| c.range).unwrap_or((0, 100));
        self.set_text(&v.clamp(lo, hi).to_string());
    }
    /// Up by one, as its up arrow.
    pub fn up_button(self) {
        self.set_value(self.value().saturating_add(1))
    }
    /// Down by one, as its down arrow.
    pub fn down_button(self) {
        self.set_value(self.value().saturating_sub(1))
    }
}

/// A progress bar's or slider's value, kept as 0 to 1 for phai-surface.
fn number(h: HWND) -> i32 {
    let id = id_of(h);
    let (lo, hi) = with_ctl(h, |c| c.range).unwrap_or((0, 100));
    let v = with_live(|l| l.value.get(&id).copied().unwrap_or(0.0));
    lo + ((hi - lo) as f32 * v).round() as i32
}

fn set_number(h: HWND, v: i32) {
    let id = id_of(h);
    let (lo, hi) = with_ctl(h, |c| c.range).unwrap_or((0, 100));
    let at = if hi > lo { (v.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32 } else { 0.0 };
    with_live(|l| {
        l.value.insert(id, at);
    });
}

impl ProgressBar {
    pub fn value(self) -> i32 {
        number(self.0)
    }
    pub fn set_value(self, v: i32) {
        set_number(self.0, v)
    }
    pub fn increment(self, n: i32) {
        self.set_value(self.value() + n)
    }
    pub fn perform_step(self) {
        self.increment(10)
    }
}

impl TrackBar {
    pub fn value(self) -> i32 {
        number(self.0)
    }
    pub fn set_value(self, v: i32) {
        set_number(self.0, v)
    }
}

impl StatusBar {
    /// The words in part `part` (from 0): one line here, its parts side by side.
    pub fn set_part_text(self, part: usize, text: &str) {
        let id = id_of(self.0);
        if id.is_empty() {
            return;
        }
        with_live(|l| {
            let key = format!("{id}#parts");
            let mut parts: Vec<String> = l.text.get(&key).map(|s| s.split('\u{1f}').map(str::to_string).collect()).unwrap_or_default();
            if parts.len() <= part {
                parts.resize(part + 1, String::new());
            }
            parts[part] = text.to_string();
            l.set_text(&key, parts.join("\u{1f}"));
            l.set_text(&id, parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join("   "));
        });
    }
    pub fn set_parts(self, _widths: &[i32]) {}
}

impl LinkLabel {
    /// Its words, without the link's marks (`<a>`).
    pub fn link_text(self) -> String {
        let mut out = String::new();
        let mut tag = false;
        for ch in self.text().chars() {
            match ch {
                '<' => tag = true,
                '>' if tag => tag = false,
                c if !tag => out.push(c),
                _ => {}
            }
        }
        out
    }
    /// New words, all a link (a part marked `<a>` shows as words here, all of them clicked).
    pub fn set_link_text(self, s: &str) {
        self.set_text(s)
    }
}

impl PictureBox {
    /// The picture in a file (any kind phai-image reads), as on Windows: a path that is not absolute is
    /// looked for beside the program, then where it runs; one that cannot be read shows none.
    pub fn load(self, path: &str) {
        let p = std::path::PathBuf::from(path.trim());
        let found = if path.trim().is_empty() {
            None
        } else if p.is_absolute() {
            Some(p).filter(|p| p.is_file())
        } else {
            let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf));
            [exe_dir, std::env::current_dir().ok()].into_iter().flatten().map(|d| d.join(&p)).find(|c| c.is_file())
        };
        match found.and_then(|f| std::fs::read(f).ok()) {
            Some(bytes) => self.set_image(&bytes),
            None => {
                let id = id_of(self.0);
                with_live(|l| l.clear_image(&id));
            }
        }
    }
    /// A picture held in memory - a PNG or an icon built into the program; bytes that are not a picture
    /// (or one larger than 16384 pixels a side, as on Windows) show none.
    pub fn set_image(self, bytes: &[u8]) {
        let id = id_of(self.0);
        const MOST_SIDE: usize = 16384;
        let limits = phai_image::Limits { pixels: MOST_SIDE * MOST_SIDE, ..Default::default() };
        match phai_image::decode_with(bytes, &limits) {
            Ok(img) if img.width > 0 && img.height > 0 && img.width <= MOST_SIDE && img.height <= MOST_SIDE => {
                with_live(|l| l.set_image(&id, img.width, img.height, img.rgba));
            }
            _ => with_live(|l| l.clear_image(&id)),
        }
    }
}

/// A timer - WinForms' Timer: its tick every so many milliseconds while it runs (the window
/// ticks it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Timer(pub usize);

impl Timer {
    pub fn start(self) {
        WORLD.with(|w| {
            if let Some(t) = w.borrow_mut().timers.get_mut(self.0) {
                if !t.running {
                    t.running = true;
                    t.next = crate::os::form::now() + std::time::Duration::from_millis(t.ms as u64);
                }
            }
        });
    }
    pub fn stop(self) {
        WORLD.with(|w| {
            if let Some(t) = w.borrow_mut().timers.get_mut(self.0) {
                t.running = false;
            }
        });
    }
    pub fn enabled(self) -> bool {
        WORLD.with(|w| w.borrow().timers.get(self.0).is_some_and(|t| t.running))
    }
    pub fn set_enabled(self, on: bool) {
        if on {
            self.start()
        } else {
            self.stop()
        }
    }
    pub fn interval(self) -> u32 {
        WORLD.with(|w| w.borrow().timers.get(self.0).map(|t| t.ms).unwrap_or(0))
    }
    pub fn set_interval(self, ms: u32) {
        let was = self.enabled();
        self.stop();
        WORLD.with(|w| {
            if let Some(t) = w.borrow_mut().timers.get_mut(self.0) {
                t.ms = ms.max(1);
            }
        });
        if was {
            self.start();
        }
    }
}

/// What a web page control says on Linux, where no page can be shown yet.
pub(crate) const NO_PAGE: &str = "This page cannot be shown here yet: Phai's windows on Linux have no web page engine.";

impl WebBrowser {
    /// The page at `url` asked for: kept (`url`), not shown.
    pub fn navigate(self, url: &str) {
        let _ = with_ctl(self.0, |c| c.hint = url.to_string());
    }
    /// The page asked for last.
    pub fn url(self) -> String {
        with_ctl(self.0, |c| c.hint.clone()).unwrap_or_default()
    }
    /// The last message the page sent the program: none, as no page runs.
    pub fn message(self) -> String {
        String::new()
    }
    pub fn reload(self) {}
    pub fn go_back(self) {}
    /// Whether a page is shown and ready: never, here.
    pub fn ready(self) -> bool {
        false
    }
}

