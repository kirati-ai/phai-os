//! The window: the controls the form made become a `phai_surface::Form`, run by phai-app as a
//! `Program`. Whenever the program's code is to run (a click, words typed, a timer), the window
//! lends what it shows (`Live`) back to the world the controls' methods read and change, then
//! takes it again to draw.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use phai_surface::{Control, Form, Kind, Live};

use crate::os::form::{fire, group_of, handle_of, Ctl, WORLD};
use crate::os::win::HWND;

/// The kind phai-surface draws for a form's kind, and a class it adds; none: not drawn here yet.
pub(crate) fn surface_kind(kind: &str) -> Option<(Kind, &'static str)> {
    Some(match kind {
        // words as tall as two lines or more wrap, as Windows' labels do; a link's words in the accent
        "label" => (Kind::Label, "wrap"),
        "link" => (Kind::Label, "wrap link"),
        "statusbar" => (Kind::Label, "dim"),
        "button" => (Kind::Button, ""),
        "edit" | "masked" | "number" => (Kind::Edit, ""),
        "textarea" | "richtext" => (Kind::Text, ""),
        "checkbox" | "radio" => (Kind::Check, ""),
        "listbox" | "checkedlist" => (Kind::List, ""),
        // ListView: a grid that cannot be changed ([`crate::os::grid`])
        "list" => (Kind::List, ""),
        // WebBrowser: its words say no page is shown here yet
        "browser" => (Kind::Label, "dim"),
        "combo" => (Kind::Combo, ""),
        "group" => (Kind::Panel, "card"),
        "panel" | "flow" | "table" => (Kind::Panel, ""),
        "progress" => (Kind::Progress, ""),
        "slider" => (Kind::Slider, ""),
        "picture" => (Kind::Picture, ""),
        "tabs" => (Kind::Tabs, "pages"),
        // DataGridView: the list's details view ([`crate::os::grid`])
        "grid" => (Kind::List, ""),
        // TreeView: the same, with no header, its rows indented ([`crate::os::tree`])
        "tree" => (Kind::List, ""),
        // SplitContainer: a panel whose bar is dragged, its panes' controls laid out in them
        "split" => (Kind::Panel, "split"),
        _ => return None,
    })
}

/// The anchor bits phai-surface keeps (left 1, top 2, right 4, bottom 8) from the form's words;
/// none written: left and top, as WinForms.
pub(crate) fn anchor_bits(words: &str) -> u8 {
    let mut bits = 0;
    for w in words.split([' ', ',', '|']).filter(|w| !w.is_empty()) {
        bits |= match w.to_ascii_lowercase().as_str() {
            "left" => 1,
            "top" => 2,
            "right" => 4,
            "bottom" => 8,
            "all" => 15,
            _ => 0,
        };
    }
    if bits == 0 {
        3
    } else {
        bits
    }
}

/// Each control's bounds and anchor in a window `size` big: docked ones take their edge of what
/// is left, in the order made, and `fill` takes the rest after them (as WinForms lays them out).
pub(crate) fn places(ctls: &[&Ctl], size: (i32, i32)) -> Vec<([i32; 4], u8)> {
    let mut rest = [0, 0, size.0, size.1];
    let mut out: Vec<([i32; 4], u8)> = ctls.iter().map(|c| ([c.place.x, c.place.y, c.place.w, c.place.h], anchor_bits(c.place.anchor))).collect();
    // the toolbar takes the top edge first, as Windows' docked toolbar: what docks or fills is under it
    let order = ctls.iter().enumerate().filter(|(_, c)| c.kind == "toolbar").chain(ctls.iter().enumerate().filter(|(_, c)| c.kind != "toolbar"));
    for (i, c) in order {
        let (w, h) = (c.place.w.max(0), c.place.h.max(0));
        let [x, y, rw, rh] = rest;
        out[i] = match c.place.dock {
            "top" => {
                rest = [x, y + h, rw, (rh - h).max(0)];
                ([x, y, rw, h], 1 | 2 | 4)
            }
            "bottom" => {
                rest = [x, y, rw, (rh - h).max(0)];
                ([x, y + rh - h, rw, h], 1 | 4 | 8)
            }
            "left" => {
                rest = [x + w, y, (rw - w).max(0), rh];
                ([x, y, w, rh], 1 | 2 | 8)
            }
            "right" => {
                rest = [x, y, (rw - w).max(0), rh];
                ([x + rw - w, y, w, rh], 2 | 4 | 8)
            }
            _ => continue,
        };
    }
    for (i, c) in ctls.iter().enumerate() {
        if c.place.dock == "fill" {
            out[i] = (rest, 15);
        }
    }
    out
}

/// About how wide `words` are on a toolbar button: 8 pixels a letter, Thai's marks above and below none.
fn words_width(words: &str) -> i32 {
    let mark = |c: &char| matches!(*c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E);
    words.chars().filter(|c| !mark(c)).count() as i32 * 8
}

thread_local! {
    /// Every form's words, kept once each for as long as the program runs ([`leak`]).
    static WORDS: RefCell<std::collections::HashSet<&'static str>> = RefCell::new(std::collections::HashSet::new());
    /// Every form made ([`build`]): a window opened again as it was takes the one made before.
    static FORMS: RefCell<Vec<&'static Form<'static>>> = const { RefCell::new(Vec::new()) };
}

/// `s` kept for as long as the program runs, once: the same words again are the same.
fn leak(s: &str) -> &'static str {
    WORDS.with(|w| {
        let mut w = w.borrow_mut();
        if let Some(k) = w.get(s) {
            return *k;
        }
        let k: &'static str = Box::leak(s.to_string().into_boxed_str());
        w.insert(k);
        k
    })
}

/// `form` kept for as long as the program runs, once: a window shown again as it was before (a dialog opened
/// a thousand times) takes the one made the first time, so nothing grows with each time.
fn keep_form(name: &'static str, title: &'static str, size: [i32; 2], controls: Vec<Control<'static>>) -> &'static Form<'static> {
    FORMS.with(|f| {
        let mut f = f.borrow_mut();
        if let Some(k) = f.iter().find(|k| k.name == name && k.title == title && k.size == size && k.controls == controls.as_slice()) {
            return *k;
        }
        let k: &'static Form<'static> = Box::leak(Box::new(Form { name, title, size, controls: Box::leak(controls.into_boxed_slice()) }));
        f.push(k);
        k
    })
}

/// Window `win`'s form, made from its controls when it is shown: its menu bar across its top when it has one
/// ([`crate::os::menu::BAR_H`] tall, the controls under it). Each window's form is made once a time it is shown
/// (its words are kept for as long as the program runs: a window opened again and again makes them again, a few
/// hundred bytes each time).
pub(crate) fn build(win: u32) -> (&'static Form<'static>, String) {
    // full screen: no bar (its shortcuts go on, as [`Os`] keeps its rows)
    let full = WORLD.with(|w| w.borrow().full.contains(&win));
    let bar = crate::os::menu::bar(HWND(win)).filter(|_| !full);
    WORLD.with(|w| w.borrow_mut().rebuild.remove(&win));
    let made = WORLD.with(|w| {
        let w = w.borrow();
        let Some(window) = w.ctls.get((win as usize).wrapping_sub(1)).filter(|c| c.kind == "form") else {
            return (&*Box::leak(Box::new(Form { name: "", title: "", size: [400, 300], controls: &[] })), String::new(), Vec::new());
        };
        let win = win as usize - 1;
        let size = (window.place.w, window.place.h);
        let top = if bar.is_some() { crate::os::menu::BAR_H } else { 0 };
        // the toolbar is in the layout (it takes its room) and drawn as its buttons below
        // a tab control without its strip (TabStrip off) is not drawn: its pages' controls are
        let drawn: Vec<(u32, &Ctl)> = w.ctls.iter().enumerate().filter(|(_, c)| c.window == win as u32 + 1 && !c.no_strip && (surface_kind(&c.kind).is_some() || c.kind == "toolbar")).map(|(i, c)| (i as u32 + 1, c)).collect();
        // the window's own controls; those of forms held in its panels ([`crate::os::form::window_in`]) after them
        let own: Vec<(u32, &Ctl)> = drawn.iter().filter(|(_, c)| c.inner == 0).copied().collect();
        let at = places(&own.iter().map(|(_, c)| *c).collect::<Vec<_>>(), size);
        let mut placed: HashMap<u32, [i32; 4]> = own.iter().zip(&at).map(|((h, _), (b, _))| (*h, *b)).collect();
        let (mut mine, mut at): (Vec<&Ctl>, Vec<([i32; 4], u8)>) = own.iter().map(|(_, c)| *c).zip(at).filter(|(c, _)| c.kind != "toolbar").unzip();
        let insides = held(&w.ctls, win as u32 + 1, &drawn, &mut placed, &mut mine, &mut at, top);
        // the controls the program's code hears a Click of (a label, a card): phai-surface clicks them as buttons
        // (one that hears the mouse itself is clicked by its own presses, [`Os::pointer_at`])
        let clicked: HashSet<&str> = w.handlers.keys().filter(|(h, e)| e == "click" && !crate::os::input::hears_mouse(&w, *h)).filter_map(|(h, _)| w.ctls.get((*h as usize).wrapping_sub(1))).filter(|c| c.window == win as u32 + 1).map(|c| c.id.as_str()).collect();
        let mut controls: Vec<Control<'static>> = Vec::new();
        if let Some(bar) = &bar {
            // `m0 | ไฟล์`: each title's name (what `menu_named` is asked) and its words
            let titles: Vec<String> = bar.iter().map(|(name, words, _)| format!("{name} | {}", words.replace('\n', " "))).collect();
            controls.push(Control { kind: Kind::Panel, id: MENU_BAR, text: leak(&titles.join("\n")), bounds: [0, 0, size.0, top], anchor: 1 | 2 | 4, class: "menubar", image: "", font_size: 0, bold: false, on_click: "" });
        }
        // the toolbar: rows of flat buttons under the bar, over the controls' area's top (Windows' docked
        // toolbar), each its icon (its words when Phai has no icon like its glyph); each band its grip first, and
        // each row a » at the window's right that shows itself when the row does not fit (phai-surface folds it)
        let mut row = Vec::new();
        let worded = crate::os::menu::is_worded(HWND(win as u32 + 1));
        for (r, places) in crate::os::menu::tool_rows(HWND(win as u32 + 1)).iter().enumerate() {
            let y = top + r as i32 * crate::os::menu::TOOL_H + 2;
            let h = crate::os::menu::TOOL_H - 4;
            let mut x = 4;
            for p in places {
                match p {
                    crate::os::menu::Place::Gap => x += 6,
                    crate::os::menu::Place::Grip(band) => {
                        let id = leak(&format!("{}{band}", crate::os::menu::GRIP));
                        row.push(Control { kind: Kind::Button, id, text: ":", bounds: [x, y, 10, h], anchor: 1 | 2, class: "flat grip", image: "", font_size: 0, bold: false, on_click: "" });
                        x += 12;
                    }
                    crate::os::menu::Place::Tool(t) => {
                        let icon = crate::os::menu::icon_of(t.glyph);
                        let words = crate::os::menu::plain(t.label);
                        let w = match icon {
                            Some(_) if worded => 60 + words_width(&words),
                            Some(_) => 30,
                            None => 20 + words_width(&words),
                        };
                        let id = leak(&format!("{}{}", crate::os::menu::TOOL, t.id));
                        let (text, image, class) = match icon {
                            Some(i) => (if worded { leak(&words) } else { "" }, i, "flat tool colour"),
                            None => (leak(&words), "", "flat tool"),
                        };
                        row.push(Control { kind: Kind::Button, id, text, bounds: [x, y, w, h], anchor: 1 | 2, class, image, font_size: 0, bold: false, on_click: "" });
                        x += w + 2;
                    }
                }
            }
            let id = leak(&format!("{}{}{r}", crate::os::menu::TOOL, crate::os::menu::MORE));
            row.push(Control { kind: Kind::Button, id, text: "\u{BB}", bounds: [size.0 - 24, y, 20, h], anchor: 2 | 4, class: "flat tool-more", image: "", font_size: 0, bold: false, on_click: "" });
        }
        controls.extend(mine.iter().zip(at).map(|(c, (bounds, anchor))| {
            let (kind, extra) = surface_kind(&c.kind).unwrap_or((Kind::Label, ""));
            // a tab control of class `documents` (an editor's open files): a browser's row, each tab its ×, not pages
            let extra = if c.kind == "tabs" && c.class.split_whitespace().any(|w| w == "documents") { "" } else { extra };
            // a status bar's words a little in from its edges, as Windows' are
            let bounds = if c.kind == "statusbar" { [bounds[0] + 8, bounds[1], (bounds[2] - 16).max(0), bounds[3]] } else { bounds };
            let bounds = [bounds[0], bounds[1] + top, bounds[2], bounds[3]];
            // a label's words centred or to the right (TextAlign): a class the drawn label knows
            // a button's icon (its glyph, [`crate::os::props::glyph`]) is Studio's colour icon of that name, as the toolbar's
            let class = format!("{} {extra} {}{}", c.class, c.align, if c.image.is_empty() { "" } else { " colour" });
            // a text box's words are what is typed (Live); the form's are its hint
            let text = if matches!(kind, Kind::Edit | Kind::Text) { c.hint.as_str() } else { c.text.as_str() };
            // a link takes clicks as a button does (phai-surface clicks a label that has a method), and so does a
            // label or a panel the program hears a Click of (WinForms' Label.Click, a card chosen by a click)
            let on_click = if c.kind == "link" || (matches!(c.kind.as_str(), "label" | "panel") && clicked.contains(c.id.as_str())) { "click" } else { "" };
            Control { kind, id: leak(&c.id), text: leak(text), bounds, anchor, class: leak(class.trim()), image: c.image, font_size: c.font_size, bold: c.bold, on_click }
        }));
        // a split docked elsewhere than it was designed (under the toolbar, beside a docked panel): the
        // controls in its panes, placed as designed, go with it, as they do on Windows inside its panes; and when
        // docking made it larger or smaller, they grow or move with it as their anchors say (the first pane keeps
        // its width beside the bar, or its height over it; the rest is the second's). The splits from the outer in,
        // each moving only the controls straight in its panes: a split in a split moves its own when its turn comes
        if let Some(live) = w.lives.get(&(win as u32 + 1)) {
            let design: HashMap<&str, [i32; 4]> = mine.iter().filter(|c| c.inner == 0).map(|c| (c.id.as_str(), [c.place.x, c.place.y + top, c.place.w, c.place.h])).collect();
            let at: HashMap<&str, usize> = controls.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
            let splits: Vec<usize> = controls.iter().enumerate().filter(|(_, c)| live.splits.contains_key(c.id)).map(|(i, _)| i).collect();
            for &k in &splits {
                let (id, now) = (controls[k].id, controls[k].bounds);
                let (Some(s), Some(&[x, y, w0, h0])) = (live.splits.get(id), design.get(id)) else { continue };
                let d = (now[0] - x, now[1] - y);
                let grow = (now[2] - w0, now[3] - h0);
                if d == (0, 0) && grow == (0, 0) {
                    continue;
                }
                // the members of a split in this one are that split's to move
                let inner: HashSet<&str> = s.first.iter().chain(&s.second).filter_map(|m| live.splits.get(m.as_str())).flat_map(|n| n.first.iter().chain(&n.second)).map(String::as_str).collect();
                for (second, m) in s.first.iter().map(|m| (false, m)).chain(s.second.iter().map(|m| (true, m))) {
                    let Some(&i) = at.get(m.as_str()).filter(|_| !inner.contains(m.as_str())) else { continue };
                    let (dw, dh) = match (s.vertical, second) {
                        (true, false) => (0, grow.1),
                        (false, false) => (grow.0, 0),
                        _ => grow,
                    };
                    let c = &mut controls[i];
                    c.bounds[0] += d.0;
                    c.bounds[1] += d.1;
                    // anchored right: wider when anchored left too, else moved; the same down
                    if c.anchor & 4 != 0 {
                        if c.anchor & 1 != 0 {
                            c.bounds[2] = (c.bounds[2] + dw).max(0);
                        } else {
                            c.bounds[0] += dw;
                        }
                    }
                    if c.anchor & 8 != 0 {
                        if c.anchor & 2 != 0 {
                            c.bounds[3] = (c.bounds[3] + dh).max(0);
                        } else {
                            c.bounds[1] += dh;
                        }
                    }
                }
            }
        }
        // the toolbar over the controls: drawn last, it is what a click there reaches
        controls.extend(row);
        (keep_form(leak(&window.id), leak(&window.text), [size.0, size.1 + top], controls), window.text.clone(), insides)
    });
    let (form, title, insides) = made;
    // where the held forms are, with what the window shows (here while the program's code runs, or before it is shown)
    WORLD.with(|w| {
        if let Some(l) = w.borrow_mut().lives.get_mut(&win) {
            l.insides = insides;
        }
    });
    (form, title)
}

/// The controls of the forms held in window `win`'s panels ([`crate::os::form::window_in`]) placed, after the
/// window's own (`mine`, `at`; `placed` by handle): each held form at its holder's corner, its controls laid out
/// at its own size from there; a held form in a panel of a held form after that one. What phai-surface needs to
/// lay them out in their holders as they are resized ([`phai_surface::Inside`]), the outer first. A held form
/// whose holder is not drawn (a page's TabStrip off) is not either.
fn held<'a>(ctls: &'a [Ctl], win: u32, drawn: &[(u32, &'a Ctl)], placed: &mut HashMap<u32, [i32; 4]>, mine: &mut Vec<&'a Ctl>, at: &mut Vec<([i32; 4], u8)>, top: i32) -> Vec<phai_surface::Inside> {
    let mut todo: Vec<(u32, &Ctl)> = ctls.iter().enumerate().filter(|(_, c)| c.window == win && c.kind == "inner").map(|(i, c)| (i as u32 + 1, c)).collect();
    let mut insides = Vec::new();
    loop {
        let before = todo.len();
        todo.retain(|(h, f)| {
            let origin = if f.host == 0 { Some([0, 0]) } else { placed.get(&f.host).map(|b| [b[0], b[1]]) };
            let Some(o) = origin else { return true };
            let members: Vec<(u32, &Ctl)> = drawn.iter().filter(|(_, c)| c.inner == *h && c.kind != "toolbar").copied().collect();
            let laid = places(&members.iter().map(|(_, c)| *c).collect::<Vec<_>>(), (f.place.w, f.place.h));
            for ((mh, c), (b, a)) in members.iter().zip(laid) {
                let b = [b[0] + o[0], b[1] + o[1], b[2], b[3]];
                placed.insert(*mh, b);
                mine.push(c);
                at.push((b, a));
            }
            let host = if f.host == 0 { String::new() } else { ctls.get(f.host as usize - 1).map_or_else(String::new, |c| c.id.clone()) };
            insides.push(phai_surface::Inside { name: f.id.clone(), host, designed: phai_surface::Rect::new(o[0], o[1] + top, f.place.w, f.place.h), members: members.iter().map(|(_, c)| c.id.clone()).collect() });
            false
        });
        if todo.is_empty() || todo.len() == before {
            break;
        }
    }
    insides
}

/// The id of the menu bar's panel on a window with menus.
pub const MENU_BAR: &str = "__menubar";

/// The main window's handle (the first made).
pub(crate) fn main_window() -> Option<HWND> {
    if let Some(Some(m)) = with_prog(|p| p.main) {
        return Some(HWND(m));
    }
    WORLD.with(|w| w.borrow().ctls.iter().position(|c| c.kind == "form").map(|i| HWND(i as u32 + 1)))
}

/// The windows open now, the main one among them (before the program runs: the main one alone).
pub(crate) fn open_windows() -> Vec<u32> {
    match with_prog(|p| p.to.keys().copied().collect::<Vec<_>>()) {
        Some(open) if !open.is_empty() => open,
        _ => main_window().map(|m| m.0).into_iter().collect(),
    }
}

/// The window whose event the program's code is running for now (the innermost, when a dialog's method runs
/// while the window that opened it waits); none outside the windows' events.
pub(crate) fn serving() -> Option<HWND> {
    with_prog(|p| p.serving.last().copied()).flatten().map(HWND)
}

/// A menu bar's titles: each its name, its words and its rows.
type Bar = Vec<(String, String, Vec<phai_surface::MenuItem>)>;

/// What happened in the window, for the program's code to hear ([`serve`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ev {
    /// Words typed in a text box.
    Typed(String),
    /// A control clicked (a button, a check box phai-app has turned already, a round choice, a combo).
    Clicked(String),
    /// A list's choice changed.
    Chose(String),
    /// Tab `1` of tab control `0` clicked.
    Tab(String, usize),
    /// Many times a second: what was to run once shown, the timers due.
    Tick,
    /// A row of an open menu chosen: its id.
    Menu(String),
    /// The right button pressed at (x, y), on a control (its id) or none.
    Context(Option<String>, i32, i32),
    /// A part of a list clicked that is not a row (a heading, a tree's ▸).
    Part(String, phai_surface::ListHit),
    /// Row `1` of list `0` double-clicked, in column `2` (a details view's, among those shown): a tree's node
    /// opened or closed, a grid's cell box opened, then the control's `dblclick` (its DoubleClick).
    Open(String, usize, Option<usize>),
    /// A split container's bar dragged somewhere else (SplitterMoved).
    SplitMoved(String),
    /// A text box double-clicked: its DoubleClick (`dblclick`).
    TextOpened(String),
    /// A box the window opened for the program answered, not waited on (a grid's cell editor): its
    /// button's id and the words typed.
    Answered(String, String),
    /// Enter (true) or Escape pressed where nothing else took it: the form's AcceptButton or CancelButton.
    Default(bool),
    /// A key pressed while control `0` has the keyboard, before the control has it: its KeyDown - Windows' code
    /// for the key, Ctrl, Shift, Alt.
    KeyDown(String, u16, bool, bool, bool),
    /// A toolbar band's grip (its id) dragged `1` pixels down (up when less than 0) and let go.
    BandMoved(String, i32),
    /// Tab `1` of tab control `0` closed by its ×.
    TabClosed(String, usize),
    /// The `+` after the tabs of tab control `0` clicked: a new tab asked for (`tabnew`).
    TabNew(String),
    /// The controls' sizes as the window lays them out now, when they changed.
    Laid(Vec<(String, (i32, i32))>),
    /// The mouse on control `0`: which event, and where.
    Mouse(String, &'static str, crate::os::input::Mouse),
    /// An event of control `0` that says nothing more: `mouseenter`, `mouseleave`, `dblclick`, `click`.
    Raised(String, &'static str),
    /// A key, for the form first (its KeyDown, then its KeyPress with the letter, or its KeyUp): `keydown` or
    /// `keyup`, Windows' code, Ctrl, Shift, Alt, the letter it types.
    FormKey(&'static str, u16, bool, bool, bool, Option<char>),
    /// A key let go while control `0` has the keyboard: its KeyUp.
    KeyUp(String, u16, bool, bool, bool),
    /// The window is closing: its FormClosed.
    Closed,
}

/// What the program's code did with an [`Ev`].
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Did {
    /// A menu opened (a context menu: `live.menu`).
    pub opened: bool,
    /// The menu bar's rows, when they changed.
    pub bar: Option<Bar>,
    /// Something ran: draw again.
    pub ran: bool,
    /// A timer runs, or another window is open: come back soon.
    pub busy: bool,
    /// The window is to close.
    pub quit: bool,
    /// The window's form made again: its controls changed (a form put in one of its panels, or taken out).
    pub form: Option<&'static Form<'static>>,
    /// A key's KeyDown kept it from its control (`e.set_handled()`).
    pub handled: bool,
    /// What the program hears of the mouse and the keys, when its form was made again.
    pub hears: Option<Arc<crate::os::input::Hears>>,
    /// Whether the window is to be in full screen, when its event ran.
    pub full: Option<bool>,
    /// Words the program put on the clipboard.
    pub clip: Option<String>,
}

/// Runs what the program does when `ev` happens in window `win`, with what that window shows lent to the world
/// (`WORLD.lives`): the controls' methods read and change it.
pub(crate) fn serve(win: u32, ev: Ev) -> Did {
    crate::os::form::set_at(win);
    let me = HWND(win);
    let mut ran = true;
    let mut opened = false;
    let mut handled = false;
    match ev {
        Ev::Typed(id) => {
            if let Some(h) = handle_of(&id) {
                fire(h, "input");
            }
        }
        Ev::Clicked(id) => match id.strip_prefix(crate::os::menu::TOOL) {
            Some(tool) => crate::os::menu::tool_clicked(me, tool),
            None => clicked(&id),
        },
        Ev::Chose(id) => {
            if let Some(h) = handle_of(&id) {
                if crate::os::form::ctl_of(h).is_some_and(|c| c.0 == "list") {
                    // a ListView's row chosen: its SelectedIndexChanged, the form's on_select (`click`)
                    fire(h, "click");
                } else if crate::os::form::ctl_of(h).is_some_and(|c| c.0 == "grid") {
                    // a grid's SelectionChanged; its detail grids follow the row chosen
                    crate::os::grid::follow_master(h);
                    fire(h, "select");
                } else if crate::os::tree::is_tree(h) {
                    crate::os::tree::chosen(h);
                } else {
                    fire(h, "change");
                }
            }
        }
        Ev::Part(id, hit) => match (handle_of(&id), hit) {
            (Some(h), phai_surface::ListHit::Head(k)) if crate::os::form::ctl_of(h).is_some_and(|c| c.0 == "grid") => {
                crate::os::grid::heading_clicked(h, k);
            }
            // a tree's ▸ or ▾
            (Some(h), phai_surface::ListHit::Fold(i)) if crate::os::tree::is_tree(h) => crate::os::tree::toggle_row(h, i),
            _ => {}
        },
        Ev::Open(id, row, col) => {
            // a tree's node double-clicked: opened or closed
            if let Some(h) = handle_of(&id).filter(|h| crate::os::tree::is_tree(*h)) {
                crate::os::tree::toggle_row(h, row);
            }
            if let Some(h) = handle_of(&id).filter(|h| crate::os::form::ctl_of(*h).is_some_and(|c| c.0 == "grid")) {
                // a grid's cell: its box opens over the window (unless it may not be changed)
                if let Some(d) = col.and_then(|k| crate::os::grid::cell_editor(h, row, k)) {
                    opened = true;
                    crate::os::form::with_live(|l| l.dialog = Some(d));
                }
            }
            // its DoubleClick, as on Windows (a ListView's row opened: New Project's template); a group's
            // heading double-clicked is no row, so nothing is opened
            if let Some(h) = handle_of(&id) {
                let heading = crate::os::form::with_live(|l| l.lists.get(&id).and_then(|x| x.rows.get(row)).is_some_and(|r| r.heading));
                if !heading {
                    fire(h, "dblclick");
                }
            }
        }
        Ev::SplitMoved(id) => {
            if let Some(h) = handle_of(&id) {
                fire(h, "change");
            }
        }
        Ev::TextOpened(id) => {
            if let Some(h) = handle_of(&id) {
                fire(h, "dblclick");
            }
        }
        Ev::KeyDown(id, key, ctrl, shift, alt) => {
            // a control with no KeyDown: nothing ran, nothing to draw again
            let (heard, kept) = handle_of(&id).map(|h| crate::os::form::key_down(h, key, ctrl, shift, alt)).unwrap_or((false, false));
            ran = heard;
            handled = kept;
        }
        Ev::Answered(button, words) => {
            if let Some((h, row, col)) = crate::os::grid::cell_answer(&button) {
                crate::os::grid::cell_edited(h, row, col, &words);
            }
        }
        Ev::Tab(id, i) => {
            if let Some(h) = handle_of(&id) {
                let was = crate::os::form::with_live(|l| l.tabs.get(&id).map(|t| t.shown));
                if was != Some(i) && crate::os::form::select_page(&id, i) {
                    fire(h, "click");
                }
            }
        }
        Ev::BandMoved(id, dy) => match id.strip_prefix(crate::os::menu::GRIP) {
            Some(band) => crate::os::menu::band_dragged(me, band, dy),
            None => ran = false,
        },
        Ev::TabClosed(id, i) => {
            // its Closing (the tab control's `tabclose`): the program reads which with `TabControl::closing_tab`
            match handle_of(&id) {
                Some(h) => {
                    WORLD.with(|w| w.borrow_mut().closing_tab = Some(i));
                    fire(h, "tabclose");
                    WORLD.with(|w| w.borrow_mut().closing_tab = None);
                }
                None => ran = false,
            }
        }
        Ev::TabNew(id) => match handle_of(&id) {
            Some(h) => ran = fire(h, "tabnew"),
            None => ran = false,
        },
        Ev::Tick => ran = tick(win),
        Ev::Laid(sizes) => {
            let sizes: HashMap<String, (i32, i32)> = sizes.into_iter().collect();
            let was = WORLD.with(|w| w.borrow_mut().laid.insert(win, sizes.clone())).unwrap_or_default();
            // a control of another size now is drawn for it
            let drawn: Vec<HWND> = WORLD.with(|w| {
                let w = w.borrow();
                let other = |h: u32| w.ctls.get((h as usize).wrapping_sub(1)).is_some_and(|c| c.window == win && sizes.get(&c.id) != was.get(&c.id));
                w.handlers.keys().filter(|(h, e)| e == "paint" && other(*h)).map(|(h, _)| HWND(*h)).collect()
            });
            drawn.into_iter().for_each(crate::os::form::repaint);
            ran = false;
        }
        Ev::Mouse(id, event, m) => ran = handle_of(&id).is_some_and(|h| crate::os::input::mouse(h, event, m)),
        Ev::Raised(id, event) => ran = handle_of(&id).is_some_and(|h| fire(h, event)),
        Ev::FormKey(event, key, ctrl, shift, alt, ch) => {
            let (heard, kept) = crate::os::form::key_event(me, event, key, ctrl, shift, alt);
            ran = heard;
            handled = kept;
            // the letter, unless the key was kept
            if let Some(ch) = ch.filter(|_| !kept && event == "keydown") {
                let (heard, kept) = crate::os::input::key_press(me, ch);
                ran |= heard;
                handled = kept;
            }
        }
        Ev::KeyUp(id, key, ctrl, shift, alt) => {
            let (heard, kept) = handle_of(&id).map(|h| crate::os::form::key_event(h, "keyup", key, ctrl, shift, alt)).unwrap_or((false, false));
            ran = heard;
            handled = kept;
        }
        Ev::Closed => crate::os::form::closed(win),
        Ev::Menu(id) => crate::os::menu::chosen(me, &id),
        Ev::Context(on, x, y) => {
            let target = on.as_deref().and_then(handle_of);
            let menu = target.and_then(|t| crate::os::menu::open_context(t, x, y));
            opened = menu.is_some();
            if opened {
                crate::os::form::with_live(|l| l.menu = menu);
            }
        }
        Ev::Default(accept) => {
            // the form's AcceptButton or CancelButton, clicked as by the mouse (its DialogResult closes the window)
            let button = WORLD.with(|w| w.borrow().defaults.get(&win).copied()).and_then(|(ok, cancel)| if accept { ok } else { cancel });
            match button.and_then(|b| crate::os::form::ctl_of(HWND(b)).map(|c| c.1)) {
                Some(id) => clicked(&id),
                None => ran = false,
            }
        }
    }
    // what it draws itself (Paint), asked for by the method or not drawn yet: once, after it
    ran |= crate::os::paint::run(win);
    let busy = WORLD.with(|w| w.borrow().timers.iter().any(|t| t.window == win && t.running)) || crate::os::invoke::waiting() || others_open(win);
    let quit = WORLD.with(|w| w.borrow_mut().quitting.remove(&win));
    let bar = crate::os::menu::bar_if_changed(me);
    // its controls changed (a form put in one of its panels, or taken out): its form made again, once
    let form = WORLD.with(|w| w.borrow().rebuild.contains(&win)).then(|| build(win).0);
    let hears = form.map(|_| Arc::new(crate::os::input::hears(win)));
    let (full, clip) = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        (Some(w.full.contains(&win)), w.clip_out.take())
    });
    Did { ran, busy, quit, opened, bar, form, handled, hears, full, clip }
}

/// A click on control `id` of the window whose event runs, as phai-app gives it.
fn clicked(id: &str) {
    let Some(h) = handle_of(id) else { return };
    let Some(kind) = crate::os::form::ctl_of(h).map(|c| c.0) else { return };
    if crate::os::form::with_live(|l| l.off.contains(id)) {
        return;
    }
    match kind.as_str() {
        "radio" => {
            // a round choice stays chosen when clicked again, and takes it from its group
            let group = group_of(h);
            crate::os::form::with_live(|l| {
                for o in &group {
                    l.checked.remove(o);
                }
                l.checked.insert(id.to_string());
            });
            fire(h, "click");
            fire(h, "change");
        }
        "checkbox" => {
            fire(h, "click");
            fire(h, "change");
        }
        "combo" => {
            fire(h, "change");
        }
        _ => {
            fire(h, "click");
            // a button with a DialogResult: after its method, the window closes with its answer (as Windows)
            if let Some(r) = WORLD.with(|w| w.borrow().button_results.get(&h.0).copied()) {
                crate::os::form::close_with(h, r);
            }
        }
    }
}

/// What was to run once window `win` is shown, then its timers due; true when anything ran.
fn tick(win: u32) -> bool {
    // work other threads handed the windows (begin_invoke), in its order
    let mut ran = crate::os::invoke::run_waiting();
    let after: Vec<Box<dyn FnOnce()>> = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut w.after_shown).into_iter().partition(|(at, _)| *at == win);
        w.after_shown = rest;
        mine.into_iter().map(|(_, f)| f).collect()
    });
    if !after.is_empty() {
        after.into_iter().for_each(|f| f());
        ran = true;
    }
    let now = crate::os::form::now();
    let due: Vec<usize> = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let mut due = Vec::new();
        for (i, t) in w.timers.iter_mut().enumerate() {
            if t.window == win && t.running && t.next <= now {
                // the next tick from now: a slow tick does not make many at once after it
                t.next = now + std::time::Duration::from_millis(t.ms as u64);
                due.push(i);
            }
        }
        due
    });
    for i in due {
        let Some(mut f) = WORLD.with(|w| w.borrow_mut().timers.get_mut(i).and_then(|t| t.tick.take())) else { continue };
        f();
        WORLD.with(|w| {
            // not into a timer let go meanwhile (its held form closed by its own tick)
            if let Some(t) = w.borrow_mut().timers.get_mut(i).filter(|t| !t.freed) {
                t.tick.get_or_insert(f);
            }
        });
        ran = true;
    }
    ran
}

/// A form shown by phai-app: the window's program (made by `form::run`; a test makes its own
/// with [`Os::new`] after the form's `create`, and clicks and types into it as phai-app does). Each
/// window of the program is one: the main window, and each window `show` or `show_dialog` opens.
pub struct Os {
    form: &'static Form<'static>,
    live: Live,
    /// A timer runs, or another window is open (the program's side said so last).
    busy: bool,
    /// The window is to close.
    quit: bool,
    /// The menu bar's titles and rows, as the program's side last said.
    bar: Bar,
    /// Where the program's code runs: here, or on the program's own thread ([`run_with`]).
    link: Option<Link>,
    /// The folders of the window open to find a file or folder in, looked through here.
    folders: Option<Box<phai_surface::folders::Folders>>,
    /// The window's handle among the program's (its form's `hwnd`).
    win: u32,
    /// The window's handle on this system once it is open (an HWND on Windows), for the windows it owns.
    native: Arc<AtomicIsize>,
    /// The system's handle of the window that owns this one (a dialog's owner), 0 for none.
    owner: isize,
    /// The window's inside as it was last drawn, in the form's units; none before that.
    area: Option<phai_surface::Rect>,
    /// The controls' sizes as last told the program ([`Ev::Laid`]).
    laid: Vec<(String, (i32, i32))>,
    hears: Arc<crate::os::input::Hears>,
    mouse: MouseOn,
    /// The keys down the program was told of (evdev's code, Windows').
    keys: Vec<(u16, u16)>,
    /// Those let go while its code waited: told when it no longer does.
    keys_up: Vec<u16>,
    /// Full screen as the window is, and as the program asks.
    full: bool,
    want_full: bool,
    /// Words the program put on the clipboard, for the desktop; and how the desktop's are read.
    clip_out: Option<String>,
    clip: Option<crate::drawn::ClipRead>,
}

/// The mouse over the controls that hear it.
#[derive(Default)]
struct MouseOn {
    at: (i32, i32),
    /// The control a button went down on, and the buttons still down: every move is its until all are up.
    held: Option<(String, Vec<u32>)>,
    /// The control the pointer is on.
    over: Option<String>,
    /// The last press of the main button, for a second one soon after.
    last: Option<(String, i32, i32, std::time::Instant)>,
}

/// The window's end of the program's thread ([`run_with`]): what happened goes there with what the
/// window shows, and comes back with what the program did to it.
struct Link {
    to: Sender<(u32, Req)>,
    from: Receiver<Resp>,
    /// The program's code waits (on the open dialog's answer, `message_box` with Yes and No; or on a window
    /// over this one, `show_dialog`): nothing of this window's goes to it until it is told it is done.
    waiting: bool,
}

/// What a window sends the program's thread, with its handle.
enum Req {
    /// Something happened.
    Ev(Ev, Live),
    /// The dialog the program waits on answered: its button's id and the dialog as it was closed.
    Answer(String, Box<phai_surface::Dialog>, Live),
    /// What the window shows, lent as the program asked ([`Resp::Lend`]) while it waits.
    Lent(Live),
    /// The words on the desktop's clipboard, asked for ([`Resp::Clip`]); none where there is no desktop's.
    Clip(Option<String>),
    /// The window has closed (its last word).
    Gone,
}

/// What the program's thread answers a window.
enum Resp {
    /// It ran what happened; what the window shows back, unless the window has it.
    Done(Did, Option<Live>),
    /// Its code waits: on the dialog it opened over this window (`live.dialog`; a window to find a file or folder
    /// in is looked through by the window itself, with this), or on another window. Nothing of this window's
    /// goes to it until it says [`Resp::Done`].
    Wait(Option<Live>, Option<Box<phai_surface::folders::Folders>>),
    /// The program's code needs what this waiting window shows (a dialog's method changing its owner's
    /// controls): lend it ([`Req::Lent`]) until [`Resp::Back`].
    Lend,
    /// What the window lent, back.
    Back(Live),
    /// The program's code asks for the desktop's clipboard ([`Req::Clip`]): its window's thread reads it.
    Clip,
    /// Close the window (the program's code closed it, or the main window has gone).
    Close,
}

/// What came from a window, its `Live` put in the world already.
enum Pending {
    Ev(Ev),
    Answer(String, Box<phai_surface::Dialog>),
    Lent,
    Clip(Option<String>),
    Gone,
}

/// Why a window waits: its method waits (on a box over it, or a window over it), told [`Resp::Done`] when the
/// method ends; or what it asked was dropped while the program's code waited at depth `n`, told when that ends.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Park {
    Serving,
    Dropped(usize),
}

/// What runs a window `show` or `show_dialog` opens, on its own thread: phai-app's window (`drawn::run`), or a
/// test's hand.
type Runner = Arc<dyn Fn(&mut Os) + Send + Sync>;

/// The program's thread's side of its windows ([`run_with`]).
struct Prog {
    rx: Rc<Receiver<(u32, Req)>>,
    tx: Sender<(u32, Req)>,
    /// Each open window's channel.
    to: HashMap<u32, Sender<Resp>>,
    /// Each second window's thread.
    threads: HashMap<u32, std::thread::JoinHandle<()>>,
    natives: HashMap<u32, Arc<AtomicIsize>>,
    /// The order windows opened in: a window opened after the innermost dialog is usable while it is open.
    seq: HashMap<u32, u64>,
    next_seq: u64,
    /// The dialogs open (their order), innermost last.
    modal: Vec<u64>,
    /// How many waits the program's code is in (dialogs and boxes).
    waits: usize,
    parked: HashMap<u32, Park>,
    /// What came while the program's code ran, to serve after it.
    deferred: VecDeque<(u32, Pending)>,
    /// Windows that lent what they show ([`Resp::Lend`]), to give back.
    lent: Vec<u32>,
    /// The windows whose events run now, innermost last.
    serving: Vec<u32>,
    runner: Runner,
    main: Option<u32>,
    /// The main window has gone: the others are closing.
    ended: bool,
    /// What a window `show` opened keeps (its form's program and controls) while it is open.
    kept: HashMap<u32, Box<dyn std::any::Any>>,
}

thread_local! {
    static PROG: RefCell<Option<Prog>> = const { RefCell::new(None) };
}

fn with_prog<R>(f: impl FnOnce(&mut Prog) -> R) -> Option<R> {
    PROG.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

/// Tells window `win` `r`; a window gone hears nothing.
fn tell(win: u32, r: Resp) {
    if let Some(to) = with_prog(|p| p.to.get(&win).cloned()).flatten() {
        let _ = to.send(r);
    }
}

/// Whether a window other than `win` is open: then every window comes back often (the program's code may ask
/// for what one shows).
fn others_open(win: u32) -> bool {
    with_prog(|p| p.to.keys().any(|w| *w != win)).unwrap_or(false)
}

/// The next word from a window, what it shows put in the world.
fn receive() -> Option<(u32, Pending)> {
    let rx = with_prog(|p| p.rx.clone())?;
    let (win, req) = rx.recv().ok()?;
    let put = |live: Live| WORLD.with(|w| w.borrow_mut().lives.insert(win, live));
    Some((
        win,
        match req {
            Req::Ev(ev, live) => {
                put(live);
                Pending::Ev(ev)
            }
            Req::Answer(id, d, live) => {
                put(live);
                Pending::Answer(id, d)
            }
            Req::Lent(live) => {
                put(live);
                Pending::Lent
            }
            Req::Clip(words) => Pending::Clip(words),
            Req::Gone => Pending::Gone,
        },
    ))
}

/// What waited first, else the next word from a window.
fn next() -> Option<(u32, Pending)> {
    if let Some(d) = with_prog(|p| p.deferred.pop_front()).flatten() {
        return Some(d);
    }
    receive()
}

/// Brings what window `x` shows here when its window has it, for the program's code to read or change: a
/// window waiting is asked to lend it; another comes back within a frame (every window comes back often while
/// two are open), what it says kept to serve after. Nothing when it is here, not open, or there is no program's
/// thread (a test's window, a picture).
pub(crate) fn fetch(x: u32) {
    if x == 0 || WORLD.with(|w| w.borrow().lives.contains_key(&x)) {
        return;
    }
    let Some((true, parked)) = with_prog(|p| (p.to.contains_key(&x), p.parked.contains_key(&x))) else { return };
    if parked {
        tell(x, Resp::Lend);
    }
    loop {
        let Some((y, p)) = receive() else { return };
        match p {
            Pending::Lent if y == x => {
                with_prog(|p| p.lent.push(x));
                return;
            }
            Pending::Lent => {
                if let Some(l) = take_live(y) {
                    tell(y, Resp::Back(l));
                }
            }
            Pending::Gone => {
                gone(y);
                if y == x {
                    return;
                }
            }
            other => {
                with_prog(|p| p.deferred.push_back((y, other)));
                if y == x {
                    return;
                }
            }
        }
    }
}

/// The words on the desktop's clipboard, read by the window whose event runs; none without one (a test's window,
/// a picture, a computer with no clipboard). What other windows say meanwhile is kept to serve after.
pub(crate) fn ask_clipboard() -> Option<String> {
    let win = serving()?.0;
    if with_prog(|p| p.to.contains_key(&win)) != Some(true) {
        return None;
    }
    tell(win, Resp::Clip);
    loop {
        let (y, p) = receive()?;
        match p {
            Pending::Clip(words) if y == win => return words,
            Pending::Clip(_) => {}
            Pending::Lent => {
                if let Some(l) = take_live(y) {
                    tell(y, Resp::Back(l));
                }
            }
            Pending::Gone => {
                gone(y);
                if y == win {
                    return None;
                }
            }
            other => {
                with_prog(|p| p.deferred.push_back((y, other)));
            }
        }
    }
}

/// What windows lent ([`fetch`]), back to them.
fn give_back() {
    for x in with_prog(|p| std::mem::take(&mut p.lent)).unwrap_or_default() {
        if let Some(l) = take_live(x) {
            tell(x, Resp::Back(l));
        }
    }
}

/// Whether the program goes on until the last of its windows has closed ([`crate::os::app::shutdown_on_last_window`]).
static LAST_WINDOW: AtomicBool = AtomicBool::new(false);

pub(crate) fn end_with_last_window(on: bool) {
    LAST_WINDOW.store(on, Ordering::Relaxed);
}

/// Window `win` has closed: its thread ended, what it kept let go; the main window gone, the others close - unless
/// the program asked to go on until the last of them has.
fn gone(win: u32) {
    let Some((thread, kept, main, others)) = with_prog(|p| {
        p.to.remove(&win);
        p.parked.remove(&win);
        p.lent.retain(|x| *x != win);
        p.deferred.retain(|(x, _)| *x != win);
        p.natives.remove(&win);
        p.seq.remove(&win);
        let main = p.main == Some(win);
        // the last one gone, or the main one in a program that ends with it
        p.ended |= p.to.is_empty() || main && !LAST_WINDOW.load(Ordering::Relaxed);
        if main && !p.ended {
            // the program goes on: the first of those left is its main window now
            p.main = None;
        }
        (p.threads.remove(&win), p.kept.remove(&win), main && p.ended, if p.ended { p.to.keys().copied().collect::<Vec<_>>() } else { Vec::new() })
    }) else {
        return;
    };
    if let Some(t) = thread {
        // its last word was this: its thread is ending
        let _ = t.join();
    }
    // its FormClosed, when its window could not say it was closing (its program's code waited then)
    let was = crate::os::form::at();
    crate::os::form::set_at(win);
    crate::os::form::closed(win);
    crate::os::form::set_at(was);
    if !main {
        drop(kept);
        crate::os::form::forget_window(win);
    }
    for x in others {
        tell(x, Resp::Close);
    }
}

/// Window `win`'s event has run: it is told what was done, with what it shows; what others lent goes back; the
/// windows the code closed are told.
fn finish(win: u32, did: Did) {
    let live = take_live(win);
    with_prog(|p| p.parked.remove(&win));
    tell(win, Resp::Done(did, live));
    give_back();
    let closing: Vec<u32> = WORLD.with(|w| std::mem::take(&mut w.borrow_mut().quitting).into_iter().collect());
    let mut later = Vec::new();
    for x in closing {
        if with_prog(|p| p.to.contains_key(&x)) == Some(true) {
            tell(x, Resp::Close);
        } else {
            // a window not shown yet: it closes when it is
            later.push(x);
        }
    }
    WORLD.with(|w| w.borrow_mut().quitting.extend(later));
}

/// Runs window `win`'s event `ev`: inside another window's method (a dialog's over the window that opened it,
/// as Windows' modal loop runs them), its own methods run as theirs do.
fn serve_window(win: u32, ev: Ev) {
    let nested = with_prog(|p| {
        let n = !p.serving.is_empty();
        p.serving.push(win);
        n
    })
    .unwrap_or(false);
    let saved = nested.then(|| {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            (std::mem::replace(&mut w.firing, false), std::mem::take(&mut w.later))
        })
    });
    let did = serve(win, ev);
    if let Some((firing, later)) = saved {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.firing = firing;
            w.later = later;
        });
    }
    with_prog(|p| p.serving.pop());
    finish(win, did);
}

/// Whether window `win` takes clicks and keys now: not waiting, and opened after the innermost dialog open.
fn allowed(win: u32) -> bool {
    with_prog(|p| !p.parked.contains_key(&win) && p.modal.last().is_none_or(|top| p.seq.get(&win).is_some_and(|s| s >= top))).unwrap_or(false)
}

/// What a window said, at the top or while the program's code waits.
fn handle(x: u32, p: Pending) {
    match p {
        Pending::Ev(ev) if allowed(x) => serve_window(x, ev),
        Pending::Ev(_) => {
            // a click on a window under a dialog or a box: nothing, and it waits until that is done
            let depth = with_prog(|p| p.waits).unwrap_or(0);
            with_prog(|p| p.parked.insert(x, Park::Dropped(depth)));
            tell(x, Resp::Wait(take_live(x), None));
        }
        // a box no one waits for any more (the code gave up on it): closed as it was
        Pending::Answer(..) => {
            with_prog(|p| p.parked.remove(&x));
            tell(x, Resp::Done(Did::default(), take_live(x)));
        }
        Pending::Lent => {
            if let Some(l) = take_live(x) {
                tell(x, Resp::Back(l));
            }
        }
        // asked for by code that gave up on it
        Pending::Clip(_) => {}
        Pending::Gone => gone(x),
    }
}

/// The program's code is to wait (a box on window `on`, or a window over the others): the window whose method
/// runs, and those whose words waited, wait too, each with what it shows (`on` with its box and `folders`).
fn begin_wait(on: Option<u32>, folders: Option<Box<phai_surface::folders::Folders>>) {
    give_back();
    let Some((serving, deferred, depth)) = with_prog(|p| {
        p.waits += 1;
        (p.serving.last().copied(), std::mem::take(&mut p.deferred), p.waits)
    }) else {
        return;
    };
    for (x, p) in deferred {
        match p {
            Pending::Gone => gone(x),
            Pending::Clip(_) => {}
            Pending::Lent => {
                if let Some(l) = take_live(x) {
                    tell(x, Resp::Back(l));
                }
            }
            _ => {
                with_prog(|p| p.parked.insert(x, Park::Dropped(depth)));
                tell(x, Resp::Wait(take_live(x), None));
            }
        }
    }
    if let Some(s) = serving.filter(|s| Some(*s) != on) {
        with_prog(|p| p.parked.insert(s, Park::Serving));
        tell(s, Resp::Wait(take_live(s), None));
    }
    if let Some(b) = on {
        with_prog(|p| p.parked.insert(b, Park::Serving));
        tell(b, Resp::Wait(take_live(b), folders));
    }
}

/// A wait has ended: the windows whose words were dropped in it take clicks again.
fn end_wait() {
    let Some(free) = with_prog(|p| {
        p.waits = p.waits.saturating_sub(1);
        let n = p.waits;
        let free: Vec<u32> = p.parked.iter().filter(|(_, k)| matches!(k, Park::Dropped(d) if *d > n)).map(|(x, _)| *x).collect();
        for x in &free {
            p.parked.remove(x);
        }
        free
    }) else {
        return;
    };
    for x in free {
        tell(x, Resp::Done(Did { busy: true, ..Did::default() }, take_live(x)));
    }
}

/// What `PHAI_PICTURE_CLICK` names to click before a picture, in order: `id` in the program's first window,
/// `Form.id` in a window of form `Form` it opens (an id has no dot: phai-form takes Rust names only).
fn picture_clicks() -> Vec<String> {
    std::env::var("PHAI_PICTURE_CLICK").unwrap_or_default().split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// Window `hwnd` (its form's `make` has made it) shown beside `owner`; `modal`: over it, the program's code
/// waiting here until it closes, the other windows taking no clicks meanwhile. On a thread with no windows'
/// link (a test's window on its own thread, a picture), it cannot be opened: with `PHAI_PICTURE` it is drawn to
/// `<out>-<Form>.png`, and it is as closed at once (no answer: Cancel).
pub(crate) fn open(owner: HWND, hwnd: HWND, modal: bool, keep: Option<Box<dyn std::any::Any>>) {
    let win = crate::os::form::window_of(hwnd);
    if win == 0 {
        return;
    }
    if PROG.with(|p| p.borrow().is_none()) {
        if let Ok(out) = std::env::var("PHAI_PICTURE") {
            use crate::drawn::Program;
            let mut os = Os::of(win);
            os.tick();
            // `PHAI_PICTURE_CLICK=..,Form.id`: a control of this window clicked as it opens, before its picture
            let mine = format!("{}.", os.form.name);
            let clicks: Vec<String> = picture_clicks().iter().filter_map(|c| c.strip_prefix(mine.as_str())).map(str::to_string).collect();
            if !clicks.is_empty() {
                // opened from the method of a click being served: this window's events run now, not after it
                let saved = WORLD.with(|w| {
                    let mut w = w.borrow_mut();
                    (std::mem::replace(&mut w.firing, false), std::mem::take(&mut w.later))
                });
                for id in clicks {
                    os.send(Ev::Clicked(id));
                    os.tick();
                }
                WORLD.with(|w| {
                    let mut w = w.borrow_mut();
                    w.firing = saved.0;
                    w.later = saved.1;
                });
            }
            let c = crate::drawn::picture_scaled(&mut os, None);
            let path = match out.strip_suffix(".png") {
                Some(s) => format!("{s}-{}.png", os.form.name),
                None => format!("{out}-{}.png", os.form.name),
            };
            if let Err(e) = crate::drawn::save_png(&c, std::path::Path::new(&path)) {
                eprintln!("{path}: {e}");
            }
        }
        drop(keep);
        crate::os::form::forget_window(win);
        return;
    }
    let mut os = Os::of(win);
    if modal {
        os.first_focus();
    }
    // a second window comes back often: the program's code may ask for what it shows
    os.busy = true;
    let owner_win = crate::os::form::window_of(owner);
    let Some((tx, runner, owner_native)) = with_prog(|p| {
        let native = p.natives.get(&owner_win).or_else(|| p.main.and_then(|m| p.natives.get(&m))).map_or(0, |n| n.load(Ordering::Relaxed));
        (p.tx.clone(), p.runner.clone(), native)
    }) else {
        return;
    };
    os.owner = owner_native;
    let (to_ui, from_prog) = mpsc::channel::<Resp>();
    os.link = Some(Link { to: tx.clone(), from: from_prog, waiting: false });
    let native = os.native.clone();
    let seq = with_prog(|p| {
        p.next_seq += 1;
        let s = p.next_seq;
        p.seq.insert(win, s);
        p.to.insert(win, to_ui);
        p.natives.insert(win, native);
        s
    })
    .unwrap_or(0);
    if modal {
        // the window whose method opened it, and the others, wait (no clicks) while it is open
        begin_wait(None, None);
        with_prog(|p| p.modal.push(seq));
    }
    let thread = std::thread::Builder::new().name("phai-window".into()).spawn(move || {
        let _leaving = Leaving { to: tx, win };
        runner(&mut os);
    });
    match thread {
        Ok(t) => {
            with_prog(|p| p.threads.insert(win, t));
        }
        Err(e) => {
            eprintln!("phai-ui: no thread for a window: {e}");
            gone(win);
        }
    }
    if !modal {
        if let Some(k) = keep {
            with_prog(|p| p.kept.insert(win, k));
        }
        return;
    }
    // the program's code waits here until it has closed, its windows going on
    loop {
        if with_prog(|p| p.to.contains_key(&win)) != Some(true) {
            break;
        }
        let Some((x, p)) = next() else { break };
        handle(x, p);
    }
    with_prog(|p| p.modal.retain(|s| *s != seq));
    end_wait();
    crate::os::form::set_at(serving().map_or(win, |s| s.0));
}

/// A window's thread's last word, said however it ends (a panic too).
struct Leaving {
    to: Sender<(u32, Req)>,
    win: u32,
}

impl Drop for Leaving {
    fn drop(&mut self) {
        let _ = self.to.send((self.win, Req::Gone));
    }
}

/// Runs `f` with the window the form made first, on a thread of its own, while this thread (the
/// program's, where its form was made) runs the program's code each time something happens: so the
/// program's code may wait for an answer ([`wait_for_answer`]: `message_box` with Yes and No,
/// `input_box`), the window going on meanwhile, as on Windows. Windows the code opens (`show`,
/// `show_dialog`) are phai-app's, each on a thread of its own. Returns what `f` returns once it has
/// ended and the program's side has done the last of its work; a panic in `f` goes on here.
pub fn run_with<R: Send + 'static>(f: impl FnOnce(&mut Os) -> R + Send + 'static) -> R {
    run_with_windows(f, |os| {
        if let Err(e) = run_window(os) {
            eprintln!("{e}");
        }
    })
}

/// [`run_with`], each other window the program's code opens (`show`, `show_dialog`) run by `others` on a thread
/// of its own: a test clicks and types into it as into the main window, and returns when it is done (or the
/// window is closing: [`Os::closing`]).
pub fn run_with_windows<R: Send + 'static>(f: impl FnOnce(&mut Os) -> R + Send + 'static, others: impl Fn(&mut Os) + Send + Sync + 'static) -> R {
    let mut os = Os::new();
    let main = os.win;
    let (tx, rx) = mpsc::channel::<(u32, Req)>();
    let (to_ui, from_prog) = mpsc::channel::<Resp>();
    os.link = Some(Link { to: tx.clone(), from: from_prog, waiting: false });
    let prog = Prog {
        rx: Rc::new(rx),
        tx: tx.clone(),
        to: HashMap::from([(main, to_ui)]),
        threads: HashMap::new(),
        natives: HashMap::from([(main, os.native.clone())]),
        seq: HashMap::from([(main, 0)]),
        next_seq: 0,
        modal: Vec::new(),
        waits: 0,
        parked: HashMap::new(),
        deferred: VecDeque::new(),
        lent: Vec::new(),
        serving: Vec::new(),
        runner: Arc::new(others),
        main: Some(main),
        ended: false,
        kept: HashMap::new(),
    };
    PROG.with(|p| *p.borrow_mut() = Some(prog));
    let window = std::thread::Builder::new().name("phai-window".into()).spawn(move || {
        let _leaving = Leaving { to: tx, win: main };
        f(&mut os)
    });
    let window = match window {
        Ok(w) => w,
        Err(e) => {
            PROG.with(|p| p.borrow_mut().take());
            panic!("phai-ui: no thread for the window: {e}");
        }
    };
    // the program's side: what happens, until the main window has gone and the others with it
    loop {
        if with_prog(|p| p.ended && p.to.is_empty()) != Some(false) {
            break;
        }
        let Some((x, p)) = next() else { break };
        handle(x, p);
    }
    // what the windows kept, let go here, on the thread it was made on
    let kept = PROG.with(|p| p.borrow_mut().take()).map(|p| p.kept);
    drop(kept);
    match window.join() {
        Ok(r) => r,
        Err(e) => std::panic::resume_unwind(e),
    }
}

/// What window `win` shows, taken back from the program's side (none when its window has it): the trees changed
/// made into rows first, its toolbar's buttons down and greyed as their items are now.
fn take_live(win: u32) -> Option<Live> {
    crate::os::tree::flush_in(win);
    let mut live = WORLD.with(|w| w.borrow_mut().lives.remove(&win))?;
    crate::os::menu::tool_states(HWND(win), &mut live);
    // its controls' own looks (a badge's BackColor), when they changed
    if let Some(css) = crate::os::form::own_sheet(win) {
        live.css = css;
    }
    Some(live)
}

/// Shows `dialog` over the window whose event runs and waits for its answer, the window going on meanwhile: its
/// button's id and the dialog as it was answered. None when the window cannot be waited on (its program runs on
/// the window's own thread: a test's [`Os::new`], a picture), or it closed before an answer. While it waits,
/// nothing else of the program runs (its timers too wait), and its other windows take no clicks.
pub(crate) fn wait_for_answer(dialog: phai_surface::Dialog) -> Option<(String, phai_surface::Dialog)> {
    wait_for_answer_in(dialog, None)
}

/// [`wait_for_answer`] for a window to find a file or folder in (its parts are [`phai_surface::folders`]'s):
/// the window looks through the folders itself as they are clicked, the program's code waiting.
pub(crate) fn wait_for_answer_in(dialog: phai_surface::Dialog, folders: Option<phai_surface::folders::Folders>) -> Option<(String, phai_surface::Dialog)> {
    let b = serving()?.0;
    crate::os::form::set_at(b);
    crate::os::form::with_live(|l| l.dialog = Some(dialog));
    begin_wait(Some(b), folders.map(Box::new));
    let answer = loop {
        let Some((x, p)) = next() else { break None };
        match p {
            Pending::Answer(id, d) if x == b => break Some((id, *d)),
            Pending::Gone if x == b => {
                gone(x);
                break None;
            }
            other => handle(x, other),
        }
    };
    // the window waits for the end of its method again, what it shows here
    with_prog(|p| p.parked.remove(&b));
    end_wait();
    crate::os::form::set_at(b);
    answer
}

impl Os {
    /// The program of the window the form made first (the main window).
    pub fn new() -> Os {
        Os::of(main_window().map_or(0, |h| h.0))
    }

    /// The program of window `win`, what it shows taken from the world.
    fn of(win: u32) -> Os {
        let (form, _) = build(win);
        let live = take_live(win).unwrap_or_default();
        let busy = WORLD.with(|w| w.borrow().timers.iter().any(|t| t.window == win && t.running));
        let bar = crate::os::menu::bar_if_changed(HWND(win)).or_else(|| crate::os::menu::bar(HWND(win))).unwrap_or_default();
        let hears = Arc::new(crate::os::input::hears(win));
        let want_full = WORLD.with(|w| w.borrow().full.contains(&win));
        Os {
            form,
            live,
            busy,
            quit: false,
            bar,
            link: None,
            folders: None,
            win,
            native: Arc::new(AtomicIsize::new(0)),
            owner: 0,
            area: None,
            laid: Vec::new(),
            hears,
            mouse: MouseOn::default(),
            keys: Vec::new(),
            keys_up: Vec::new(),
            full: false,
            want_full,
            clip_out: None,
            clip: None,
        }
    }

    /// The window's handle among the program's (its form's `hwnd`).
    pub fn window(&self) -> HWND {
        HWND(self.win)
    }

    /// The keyboard given to a dialog's first place as it opens (a box's words all chosen, to type over them), as
    /// Windows does: nothing when its code gave it to a control itself, or it has no such place.
    pub(crate) fn first_focus(&mut self) {
        if self.live.focus.is_none() {
            self.form.tab(&mut self.live, false);
        }
    }

    /// Whether the window is to close (the program's code closed it, or the main window has gone): a test's hand
    /// running a window returns then, as phai-app's window does.
    pub fn closing(&mut self) -> bool {
        if self.waiting() {
            self.poll();
        }
        self.quit
    }

    /// Runs `f` as the program's own code runs (a test calling a control's methods, as a click's method
    /// would): with what the window shows lent to it, here on the window's thread. A window whose program
    /// runs on a thread of its own ([`run_with`]): `f` runs with nothing lent, and changes nothing shown.
    pub fn as_program<R>(&mut self, f: impl FnOnce() -> R) -> R {
        if self.link.is_some() {
            return f();
        }
        let live = std::mem::take(&mut self.live);
        WORLD.with(|w| w.borrow_mut().lives.insert(self.win, live));
        crate::os::form::set_at(self.win);
        let r = f();
        self.live = take_live(self.win).unwrap_or_default();
        r
    }

    /// Whether the program's code waits (on the open dialog's answer, or on a window over this one): nothing of
    /// this window's runs now.
    pub fn waiting(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.waiting)
    }

    /// Runs `ev` on the program's side with what the window shows lent to it: here, or on the program's
    /// thread. While the program waits, nothing is sent.
    fn send(&mut self, ev: Ev) -> Did {
        let live = std::mem::take(&mut self.live);
        let did = match self.link.as_mut() {
            None => {
                WORLD.with(|w| w.borrow_mut().lives.insert(self.win, live));
                let did = serve(self.win, ev);
                self.live = take_live(self.win).unwrap_or_default();
                did
            }
            Some(link) if link.waiting => {
                self.live = live;
                return Did::default();
            }
            Some(link) => {
                if link.to.send((self.win, Req::Ev(ev, live))).is_err() {
                    // the program's thread has ended (its code panicked): the window closes
                    self.quit = true;
                    return Did::default();
                }
                self.take_answer()
            }
        };
        self.apply(&did);
        did
    }

    /// What the program's side did, kept: whether it comes back soon, closes, its menu bar.
    fn apply(&mut self, did: &Did) {
        if let Some(form) = did.form {
            self.form = form;
        }
        self.busy = did.busy;
        self.quit |= did.quit;
        if let Some(bar) = &did.bar {
            self.bar = bar.clone();
        }
        if let Some(h) = &did.hears {
            self.hears = h.clone();
        }
        if let Some(full) = did.full {
            self.want_full = full;
        }
        if let Some(words) = &did.clip {
            self.clip_out = Some(words.clone());
        }
    }

    /// The desktop's clipboard read for the program's code that asked ([`ask_clipboard`]).
    fn tell_clip(&mut self) {
        // words it copied that the desktop has not been given yet are the clipboard's already
        let words = self.clip_out.clone().or_else(|| self.clip.as_ref().map(|read| read().unwrap_or_default()));
        let win = self.win;
        if let Some(link) = self.link.as_mut() {
            if link.to.send((win, Req::Clip(words))).is_err() {
                self.quit = true;
            }
        }
    }

    /// The window's inside, in the form's units.
    fn inside(&self) -> phai_surface::Rect {
        self.area.unwrap_or(phai_surface::Rect::new(0, 0, self.form.size[0], self.form.size[1]))
    }

    /// The controls' sizes told to the program when they changed: what it draws itself is drawn for them.
    fn tell_sizes(&mut self) -> bool {
        let rects = self.form.layout_live(self.inside(), &self.live);
        let same = self.laid.len() == rects.len() && self.laid.iter().zip(self.form.controls).zip(&rects).all(|((was, c), r)| was.0 == c.id && was.1 == (r.w, r.h));
        if same {
            return false;
        }
        self.laid = self.form.controls.iter().zip(&rects).map(|(c, r)| (c.id.to_string(), (r.w, r.h))).collect();
        self.send(Ev::Laid(self.laid.clone())).ran
    }

    /// The control on top at (x, y), when it hears the mouse.
    fn mouse_at(&self, x: i32, y: i32) -> Option<String> {
        let rects = self.form.layout_live(self.inside(), &self.live);
        let gone = self.live.out_of_sight();
        let top = self.form.controls.iter().zip(rects).rev().find(|(c, r)| r.contains(x, y) && !self.live.hidden.contains(c.id) && !gone.contains(c.id))?.0;
        (self.hears.mouse.contains(top.id) && !self.live.off.contains(top.id)).then(|| top.id.to_string())
    }

    /// `event` of the mouse told to control `id`, its place from the control's top left.
    fn tell_mouse(&mut self, id: &str, event: &'static str, button: u32, delta: i32) -> bool {
        let Some(r) = self.form.rect_live(self.inside(), &self.live, id) else { return false };
        let (shift, ctrl) = crate::drawn::mods();
        let (x, y) = self.mouse.at;
        let m = crate::os::input::Mouse { x: x - r.x, y: y - r.y, button: crate::os::input::button_of(button), ctrl, shift, delta };
        self.send(Ev::Mouse(id.to_string(), event, m)).ran
    }

    /// The mouse where no control of phai-surface's took it: a control the program draws, or hears the mouse of.
    fn pointer_at(&mut self, p: crate::drawn::Pointer) -> bool {
        use crate::drawn::Pointer as P;
        if self.hears.mouse.is_empty() && self.mouse.held.is_none() {
            return false;
        }
        match p {
            P::Move(x, y) => {
                if self.mouse.at == (x, y) && self.mouse.over.is_some() {
                    return false;
                }
                self.mouse.at = (x, y);
                let on = match &self.mouse.held {
                    Some((id, _)) => Some(id.clone()),
                    None => self.mouse_at(x, y),
                };
                let mut ran = false;
                if on != self.mouse.over {
                    let was = std::mem::replace(&mut self.mouse.over, on.clone());
                    if let Some(id) = was {
                        ran |= self.send(Ev::Raised(id, "mouseleave")).ran;
                    }
                    if let Some(id) = &on {
                        ran |= self.send(Ev::Raised(id.clone(), "mouseenter")).ran;
                    }
                }
                let button = self.mouse.held.as_ref().and_then(|(_, b)| b.first().copied()).unwrap_or(0);
                on.is_some_and(|id| self.tell_mouse(&id, "mousemove", button, 0)) | ran
            }
            P::Down(x, y, button) => {
                self.mouse.at = (x, y);
                let id = match &self.mouse.held {
                    Some((id, _)) => id.clone(),
                    None => match self.mouse_at(x, y) {
                        Some(id) => id,
                        None => return false,
                    },
                };
                let held = self.mouse.held.get_or_insert_with(|| (id.clone(), Vec::new()));
                if !held.1.contains(&button) {
                    held.1.push(button);
                }
                let ran = self.tell_mouse(&id, "mousedown", button, 0);
                if button != phai_input::BTN_LEFT as u32 {
                    return ran;
                }
                // the second press near the first and soon after: its DoubleClick
                let near = |a: i32, b: i32| (a - b).abs() <= 4;
                let again = self.mouse.last.take().is_some_and(|(was, x0, y0, at)| was == id && near(x0, x) && near(y0, y) && at.elapsed() <= crate::sys::double_click_time());
                if again {
                    return self.send(Ev::Raised(id, "dblclick")).ran | ran;
                }
                self.mouse.last = Some((id, x, y, std::time::Instant::now()));
                ran
            }
            P::Up(x, y, button) => {
                self.mouse.at = (x, y);
                let Some((id, down)) = self.mouse.held.as_mut() else { return false };
                let was = down.len();
                down.retain(|b| *b != button);
                if down.len() == was {
                    return false;
                }
                let id = id.clone();
                if down.is_empty() {
                    self.mouse.held = None;
                }
                // let go on it: clicked
                let mut ran = false;
                if button == phai_input::BTN_LEFT as u32 && self.mouse_at(x, y).as_deref() == Some(id.as_str()) {
                    ran = self.send(Ev::Raised(id.clone(), "click")).ran;
                }
                self.tell_mouse(&id, "mouseup", button, 0) | ran
            }
            P::Wheel(x, y, _, down) => {
                self.mouse.at = (x, y);
                // a notch is 48 pixels down here, 120 up on Windows
                let delta = (-down * 120.0 / 48.0).round() as i32;
                let on = self.mouse.held.as_ref().map(|h| h.0.clone()).or_else(|| self.mouse_at(x, y));
                delta != 0 && on.is_some_and(|id| self.tell_mouse(&id, "wheel", 0, delta))
            }
        }
    }

    /// The buttons held on a control let go: a menu or a box opened over the window, whose click is the next.
    fn let_go(&mut self) -> bool {
        let Some((id, down)) = self.mouse.held.take() else { return false };
        let mut ran = false;
        for b in down {
            ran |= self.tell_mouse(&id, "mouseup", b, 0);
        }
        ran
    }

    /// Key `vk` let go, told the form then the control with the keyboard.
    fn key_up(&mut self, vk: u16, (ctrl, shift, alt): (bool, bool, bool)) -> bool {
        let mut handled = false;
        if self.hears.keys {
            handled = self.send(Ev::FormKey("keyup", vk, ctrl, shift, alt, None)).handled;
        }
        if let Some(id) = self.live.focus.clone().filter(|f| !handled && self.hears.keyup.contains(f)) {
            handled = self.send(Ev::KeyUp(id, vk, ctrl, shift, alt)).handled;
        }
        handled
    }

    /// What the program's thread answered: what it did, or that it now waits.
    fn take_answer(&mut self) -> Did {
        loop {
            let Some(link) = self.link.as_mut() else { return Did::default() };
            match link.from.recv() {
                Ok(Resp::Done(did, live)) => {
                    link.waiting = false;
                    if let Some(l) = live {
                        self.live = l;
                    }
                    return did;
                }
                Ok(Resp::Wait(live, folders)) => {
                    link.waiting = true;
                    if let Some(l) = live {
                        self.live = l;
                    }
                    self.folders = folders;
                    return Did { ran: true, busy: true, ..Did::default() };
                }
                // what it shows is with the program already (sent with what happened)
                Ok(Resp::Lend) => {}
                Ok(Resp::Back(l)) => self.live = l,
                Ok(Resp::Clip) => self.tell_clip(),
                Ok(Resp::Close) => self.quit = true,
                Err(_) => {
                    self.quit = true;
                    return Did::default();
                }
            }
        }
    }

    /// While the program's code waits: what it says meanwhile (it is done; it needs what this window shows; close).
    /// True when something changed to draw.
    fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            let Some(link) = self.link.as_mut() else { return changed };
            let r = match link.from.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return changed,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.quit = true;
                    return true;
                }
            };
            changed = true;
            match r {
                Resp::Done(did, live) => {
                    link.waiting = false;
                    if let Some(l) = live {
                        self.live = l;
                    }
                    self.apply(&did);
                    return true;
                }
                Resp::Wait(live, folders) => {
                    if let Some(l) = live {
                        self.live = l;
                    }
                    self.folders = folders;
                }
                Resp::Lend => {
                    if self.lend() {
                        return true;
                    }
                }
                Resp::Back(l) => self.live = l,
                Resp::Clip => self.tell_clip(),
                Resp::Close => self.quit = true,
            }
        }
    }

    /// What the window shows lent to the program's code that asked for it, waited for until it is back (a moment:
    /// the program's method that needed it ends). True when the program's code is done waiting meanwhile.
    fn lend(&mut self) -> bool {
        let live = std::mem::take(&mut self.live);
        let win = self.win;
        let Some(link) = self.link.as_mut() else { return true };
        if link.to.send((win, Req::Lent(live))).is_err() {
            self.quit = true;
            return true;
        }
        loop {
            let Some(link) = self.link.as_mut() else { return true };
            match link.from.recv() {
                Ok(Resp::Back(l)) => {
                    self.live = l;
                    return false;
                }
                Ok(Resp::Done(did, live)) => {
                    link.waiting = false;
                    if let Some(l) = live {
                        self.live = l;
                    }
                    self.apply(&did);
                    return true;
                }
                Ok(Resp::Wait(live, folders)) => {
                    if let Some(l) = live {
                        self.live = l;
                    }
                    self.folders = folders;
                    return false;
                }
                Ok(Resp::Lend) => {}
                Ok(Resp::Clip) => self.tell_clip(),
                Ok(Resp::Close) => self.quit = true,
                Err(_) => {
                    self.quit = true;
                    return true;
                }
            }
        }
    }
}

/// Windows' code for key `k` (0x26 Up, 0x0D Enter, 0x41 A, 0x70 F1; 0: one Windows has no code for), with Ctrl
/// and Shift as it says them: what a KeyDown is told, the same on both systems.
pub(crate) fn key_code(k: crate::drawn::Key) -> (u16, bool, bool) {
    use crate::drawn::Key;
    let named = |s: &str| crate::os::events::virtual_key(s);
    match k {
        Key::Char(c) => (named(&c.to_string()), false, c.is_ascii_uppercase()),
        Key::Enter => (0x0D, false, false),
        Key::Backspace => (0x08, false, false),
        Key::Delete => (0x2E, false, false),
        Key::Escape => (0x1B, false, false),
        Key::Tab => (0x09, false, false),
        Key::BackTab => (0x09, false, true),
        Key::Left => (0x25, false, false),
        Key::Right => (0x27, false, false),
        Key::Up => (0x26, false, false),
        Key::Down => (0x28, false, false),
        Key::Home => (0x24, false, false),
        Key::End => (0x23, false, false),
        Key::PageUp => (0x21, false, false),
        Key::PageDown => (0x22, false, false),
        Key::Ctrl(c, shift) => (if c == '\t' { 0x09 } else { named(&c.to_string()) }, true, shift),
        Key::F(n) => (0x6F + n as u16, false, false),
        Key::CtrlF(n, shift) => (0x6F + n as u16, true, shift),
    }
}

impl Default for Os {
    fn default() -> Os {
        Os::new()
    }
}

impl crate::drawn::Program for Os {
    fn form(&self) -> &Form<'static> {
        self.form
    }
    fn live(&self) -> &Live {
        &self.live
    }
    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }
    fn typed(&mut self, id: &str) {
        self.send(Ev::Typed(id.to_string()));
    }
    fn key_down(&mut self, id: &str, k: crate::drawn::Key, alt: bool) -> bool {
        let (code, ctrl, shift) = key_code(k);
        code != 0 && self.send(Ev::KeyDown(id.to_string(), code, ctrl, shift, alt)).handled
    }
    fn clicked(&mut self, c: &Control<'static>) {
        self.send(Ev::Clicked(c.id.to_string()));
    }
    fn key(&mut self, k: crate::drawn::Key) {
        // Enter and Escape that nothing else took: the form's AcceptButton and CancelButton
        match k {
            crate::drawn::Key::Enter => {
                self.send(Ev::Default(true));
            }
            crate::drawn::Key::Escape => {
                self.send(Ev::Default(false));
            }
            _ => {}
        }
    }
    fn chose(&mut self, id: &str, _index: usize) {
        self.send(Ev::Chose(id.to_string()));
    }
    fn selection(&mut self, id: &str) {
        self.chose(id, 0);
    }
    fn split_moved(&mut self, id: &str) {
        self.send(Ev::SplitMoved(id.to_string()));
    }
    fn open_text(&mut self, id: &str) {
        self.send(Ev::TextOpened(id.to_string()));
    }
    fn list_part(&mut self, id: &str, hit: phai_surface::ListHit) {
        self.send(Ev::Part(id.to_string(), hit));
    }
    fn open_row(&mut self, id: &str, index: usize) {
        let col = self.live.lists.get(id).and_then(|l| l.col);
        self.send(Ev::Open(id.to_string(), index, col));
    }
    fn tab(&mut self, id: &str, hit: phai_surface::TabHit) {
        match hit {
            phai_surface::TabHit::Show(i) => {
                self.send(Ev::Tab(id.to_string(), i));
            }
            phai_surface::TabHit::Close(i) => {
                self.send(Ev::TabClosed(id.to_string(), i));
            }
            phai_surface::TabHit::New => {
                self.send(Ev::TabNew(id.to_string()));
            }
            _ => {}
        }
    }
    fn band_moved(&mut self, id: &str, dy: i32) {
        self.send(Ev::BandMoved(id.to_string(), dy));
    }
    fn tick(&mut self) -> bool {
        if self.waiting() {
            return self.poll();
        }
        let mut ran = false;
        for vk in std::mem::take(&mut self.keys_up) {
            ran |= self.key_up(vk, (false, false, false));
        }
        if self.mouse.held.is_some() && (self.live.menu.is_some() || self.live.dialog.is_some()) {
            ran |= self.let_go();
        }
        ran |= self.tell_sizes();
        self.send(Ev::Tick).ran | ran
    }
    fn busy(&self) -> bool {
        // a timer running, another window open, or the program's code waiting: come back soon
        self.busy || self.waiting()
    }
    fn moving(&self) -> bool {
        // a progress bar flows by itself; its own dialog's caret blinks; all else is drawn when an event or a tick ran
        self.busy() && (self.live.dialog.is_some() || self.form.controls.iter().any(|c| c.kind == phai_surface::Kind::Progress && !self.live.hidden.contains(c.id)))
    }
    fn inert(&self) -> bool {
        // a window under one of its program's dialogs takes no clicks or keys (its own box open over it does)
        self.waiting() && self.live.dialog.is_none()
    }
    fn owner(&self) -> isize {
        self.owner
    }
    fn opened(&mut self, window: isize) {
        self.native.store(window, Ordering::Relaxed);
    }
    fn title(&self) -> Option<String> {
        // the title the program set (`set_title`), when it set one
        self.live.text.get(crate::os::form::TITLE).cloned()
    }
    fn menu(&mut self, id: &str) {
        self.send(Ev::Menu(id.to_string()));
    }
    fn dialog_closed(&mut self, id: &str, d: phai_surface::Dialog) {
        // the answer the program's code waits on; a dialog it did not wait on (a message with OK on a
        // window that cannot wait) is closed and that is all
        self.folders = None;
        // a box the program opened without waiting on it (a grid's cell): its answer told as what happened
        if !self.waiting() {
            if id.starts_with(crate::os::grid::CELL) {
                let words = d.input.map(|e| e.text).unwrap_or_default();
                self.send(Ev::Answered(id.to_string(), words));
            }
            return;
        }
        let win = self.win;
        let Some(link) = self.link.as_mut().filter(|l| l.waiting) else { return };
        let live = std::mem::take(&mut self.live);
        if link.to.send((win, Req::Answer(id.to_string(), Box::new(d), live))).is_err() {
            self.quit = true;
            return;
        }
        let did = self.take_answer();
        self.apply(&did);
    }
    fn dialog_changed(&mut self, id: &str) {
        // a window to find a file in: into a folder clicked, up, a place, a kind of file, a new folder
        if let (Some(f), Some(d)) = (self.folders.as_mut(), self.live.dialog.as_mut()) {
            f.changed(d, id);
        }
    }
    fn menu_named(&self, name: &str) -> Option<Vec<phai_surface::MenuItem>> {
        self.bar.iter().find(|(n, _, _)| n == name).map(|(_, _, rows)| rows.clone())
    }
    fn context(&mut self, on: Option<&str>, x: i32, y: i32) -> bool {
        self.send(Ev::Context(on.map(str::to_string), x, y)).opened
    }
    fn paint(&mut self, _p: &mut dyn phai_surface::Painter, area: phai_surface::Rect) {
        // where the window is now: the controls' sizes are told by the next tick (what the program draws itself
        // is in the form's own drawing, `Live::painted`)
        self.area = Some(area);
    }
    fn pointer(&mut self, p: crate::drawn::Pointer) -> bool {
        self.pointer_at(p)
    }
    fn raw_key(&mut self, k: crate::drawn::RawKey) -> bool {
        let vk = crate::os::input::vk_of(k.code);
        if vk == 0 {
            return false;
        }
        if !k.down {
            // only what it was told went down is let go
            let Some(i) = self.keys.iter().position(|(c, _)| *c == k.code) else { return false };
            self.keys.remove(i);
            if self.waiting() {
                self.keys_up.push(vk);
                return false;
            }
            return self.key_up(vk, (k.ctrl, k.shift, k.alt));
        }
        let form = self.hears.keys && (self.hears.preview || self.live.focus.is_none());
        let control = self.live.focus.as_ref().is_some_and(|f| self.hears.keyup.contains(f));
        if (!form && !control) || self.waiting() {
            return false;
        }
        if !self.keys.iter().any(|(c, _)| *c == k.code) {
            self.keys.push((k.code, vk));
        }
        if !form {
            return false;
        }
        // a modifier is down in its own KeyDown, as Windows says it
        let (ctrl, shift, alt) = (k.ctrl || vk == 0x11, k.shift || vk == 0x10, k.alt || vk == 0x12);
        let ch = match crate::drawn::key_of(k.code, k.shift, k.group) {
            Some(crate::drawn::Key::Char(c)) if !ctrl && !alt => Some(c),
            _ => None,
        };
        self.send(Ev::FormKey("keydown", vk, ctrl, shift, alt, ch)).handled
    }
    fn keys_let_go(&mut self) -> bool {
        let keys = std::mem::take(&mut self.keys);
        if self.waiting() {
            self.keys_up.extend(keys.into_iter().map(|(_, vk)| vk));
            return false;
        }
        let some = !keys.is_empty();
        for (_, vk) in keys {
            self.key_up(vk, (false, false, false));
        }
        some
    }
    fn clipboard(&mut self, read: crate::drawn::ClipRead) {
        self.clip = Some(read);
    }
    fn clipboard_out(&mut self) -> Option<String> {
        self.clip_out.take()
    }
    fn closing(&mut self) {
        // what it shows still here: its FormClosed may read it
        self.send(Ev::Closed);
    }
    fn order(&mut self) -> Option<crate::drawn::Order> {
        if self.full != self.want_full {
            self.full = self.want_full;
            return Some(crate::drawn::Order::Fullscreen);
        }
        std::mem::take(&mut self.quit).then_some(crate::drawn::Order::Close)
    }
}

/// The app id every window of a program gives: its program file's name, as its desktop entry is named
/// (`phai-studio` and phai-studio.desktop), so a desktop finds the program's icon and puts its
/// windows together. A program that cannot know its file gives its form's name.
fn program_id(exe: Option<&std::path::Path>, form: &str) -> String {
    let file = exe.and_then(|e| e.file_name()).and_then(|f| f.to_str()).unwrap_or("");
    // Linux says this of a program replaced while it runs
    let file = file.strip_suffix(" (deleted)").unwrap_or(file);
    let name = file.strip_suffix(".exe").unwrap_or(file);
    let name = if name.is_empty() { form } else { name };
    name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c.to_ascii_lowercase() } else { '-' }).collect()
}

/// Runs `os` as phai-app's window until it closes: the main window's or another's, its title the form's.
fn run_window(os: &mut Os) -> Result<(), String> {
    let title = os.form.title.to_string();
    crate::drawn::run(&title, &program_id(std::env::current_exe().ok().as_deref(), &os.form.name), os).map_err(|e| format!("{title}: {e}"))
}

/// `PHAI_PICTURE_WAIT=ms`: the program runs `ms` milliseconds of its own time before its picture, each timer
/// ticking as often as it would in that time (a 50 ms timer in 300 ms: 6 times), however slowly the machine runs
/// it. The program's clock steps 10 ms at a time ([`crate::os::form::hold_clock`]) and the window ticks at each
/// step, the machine's clock let catch up first (work handed from other threads gets its time too); a step the
/// machine overslept, or a slow tick, is not a tick lost. Before, the wait was the machine's: on a busy machine
/// (a VM) one sleep of 10 ms could take 100 ms or more, the wait ended before a 50 ms timer had ticked once, and
/// the picture showed the window before any of it (Output with no lines and no message). At most 10 minutes.
pub(crate) fn picture_wait(os: &mut Os, ms: u64) {
    use crate::drawn::Program;
    const STEP: u64 = 10;
    let start = std::time::Instant::now();
    for k in 1..=ms.min(600_000).div_ceil(STEP) {
        let at = start + std::time::Duration::from_millis((k * STEP).min(ms));
        if let Some(rest) = at.checked_duration_since(std::time::Instant::now()) {
            std::thread::sleep(rest);
        }
        crate::os::form::hold_clock(Some(at));
        os.tick();
    }
    crate::os::form::hold_clock(None);
}

/// A key of `PHAI_PICTURE_KEYS` by its name.
fn picture_key(name: &str) -> Option<crate::drawn::Key> {
    use crate::drawn::Key;
    Some(match name.to_ascii_lowercase().as_str() {
        "tab" => Key::Tab,
        "backtab" => Key::BackTab,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "space" => Key::Char(' '),
        "enter" => Key::Enter,
        "escape" => Key::Escape,
        "backspace" => Key::Backspace,
        _ => {
            let mut c = name.chars();
            match (c.next(), c.next()) {
                (Some(one), None) => Key::Char(one),
                _ => return None,
            }
        }
    })
}

/// Runs the first window until it closes. `PHAI_PICTURE=out.png` draws it to a picture instead
/// (and `PHAI_SCALE=2` at 200 %): to see a program's window where it cannot be opened. `PHAI_PICTURE_MENU=id`
/// (ids with commas between) chooses those items of its menus first: a window one opens is drawn to
/// `out-<Form>.png`. `PHAI_PICTURE_WAIT=ms` lets it run that long first, its timers firing.
pub(crate) fn run() {
    if let Ok(out) = std::env::var("PHAI_PICTURE") {
        use crate::drawn::Program;
        let mut os = Os::new();
        if let Some(s) = std::env::var("PHAI_SCALE").ok().and_then(|s| s.parse::<f32>().ok()) {
            crate::drawn::set_scale(s);
        }
        os.tick();
        for id in std::env::var("PHAI_PICTURE_MENU").unwrap_or_default().split(',').map(str::trim).filter(|s| !s.is_empty()) {
            os.menu(id);
            os.tick();
        }
        // `PHAI_PICTURE_CLICK=id,..`: those controls clicked in turn, as the mouse would (a button that opens a
        // window); `Form.id`: one of the window of form `Form` that a click opened ([`open`])
        for id in picture_clicks().into_iter().filter(|c| !c.contains('.')) {
            os.send(Ev::Clicked(id));
            os.tick();
        }
        // `PHAI_PICTURE_FOCUS=id`: that control given the keyboard first (the keys below go to it)
        if let Ok(id) = std::env::var("PHAI_PICTURE_FOCUS") {
            if os.form().get(id.trim()).is_some() {
                os.live_mut().focus = Some(id.trim().to_string());
            }
        }
        // `PHAI_PICTURE_KEYS=tab,right,space`: those keys pressed in turn, as the keyboard would (a card chosen by
        // an arrow); tab, backtab, left, right, up, down, space, enter, escape, backspace, or one letter
        for k in std::env::var("PHAI_PICTURE_KEYS").unwrap_or_default().split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(k) = picture_key(k) {
                crate::drawn::key(&mut os, k, None);
                os.tick();
            }
        }
        // `PHAI_PICTURE_WAIT=ms`: the program runs that long first, its timers firing as they fall due (lines coming
        // in a few thousand a tick, a clock), then the picture
        if let Some(ms) = std::env::var("PHAI_PICTURE_WAIT").ok().and_then(|v| v.parse::<u64>().ok()) {
            picture_wait(&mut os, ms);
        }
        let c = crate::drawn::picture_scaled(&mut os, None);
        if let Err(e) = crate::drawn::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("{out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    // the program's code on this thread, the windows on their own: the code may wait for an answer
    if let Err(e) = run_with(run_window) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::form::Place;

    fn ctl(dock: &'static str, anchor: &'static str, b: [i32; 4]) -> Ctl {
        Ctl::new(1, "label", "x", "", "", Place { x: b[0], y: b[1], w: b[2], h: b[3], anchor, dock, within: (400, 300), phone: "read" })
    }

    #[test]
    fn docks_take_their_edges_and_fill_takes_the_rest() {
        let a = ctl("fill", "", [0, 0, 10, 10]);
        let b = ctl("bottom", "", [0, 0, 0, 26]);
        let c = ctl("top", "", [0, 0, 0, 30]);
        let d = ctl("none", "left top right", [16, 40, 100, 20]);
        let got = places(&[&a, &b, &c, &d], (400, 300));
        assert_eq!(got[1], ([0, 274, 400, 26], 13), "a status bar at the bottom");
        assert_eq!(got[2], ([0, 0, 400, 30], 7));
        assert_eq!(got[0], ([0, 30, 400, 244], 15), "fill between them, though made first");
        assert_eq!(got[3], ([16, 40, 100, 20], 7));
        assert_eq!(anchor_bits(""), 3);
        assert_eq!(anchor_bits("all"), 15);
        assert_eq!(anchor_bits("Left, Bottom"), 9);
        // a dock taller than what is left: nothing negative
        let big = ctl("top", "", [0, 0, 0, 500]);
        let after = ctl("fill", "", [0, 0, 0, 0]);
        let got = places(&[&big, &after], (400, 300));
        assert_eq!(got[1].0, [0, 500, 400, 0]);
    }

    /// The app id is the program file's name, whatever form is open: its desktop entry's.
    #[test]
    fn a_program_s_windows_give_its_file_s_name() {
        let id = |e: &str| program_id(Some(std::path::Path::new(e)), "frame");
        assert_eq!(id("/opt/phai-studio/phai-studio"), "phai-studio");
        assert_eq!(id("/opt/phai-studio/phai-studio (deleted)"), "phai-studio");
        assert_eq!(id("My Shop.exe"), "my-shop");
        assert_eq!((program_id(None, "Main Window"), program_id(None, "")), ("main-window".into(), String::new()));
    }
}
