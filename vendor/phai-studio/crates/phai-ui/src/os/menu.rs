//! A window's menu bar and its controls' context menus on a drawn form - the same items and calls as
//! phai-ui's on Windows and phai-web's (the code Studio writes calls them alike): menus within menus,
//! ticks a click turns over, greyed items, shortcut keys. The bar is phai-surface's panel of class
//! `menubar` across the window's top ([`BAR_H`]); a menu is phai-surface's [`phai_surface::Menu`], drawn and
//! used by the window (phai-app), its row chosen told back to the program here ([`chosen`]).
//!
//! The toolbar is a row of phai-surface's flat buttons under the bar ([`TOOL_H`] tall, over the top of the
//! controls' area as Windows' docked toolbar is), each its Phai colour icon (the Segoe glyph's, [`icon_of`]) or
//! its words; a button that stays down is ticked with the menu item of the same id, and greyed with it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use phai_surface::MenuItem;

use crate::os::win::HWND;

/// The height of the menu bar over a window's controls, in the form's pixels.
pub const BAR_H: i32 = 30;

/// The toolbar's height: Windows' own (the designer's `TOOLBAR_HEIGHT`).
pub const TOOL_H: i32 = 34;

/// The id a toolbar button has among the form's controls: this, then its item's id.
pub const TOOL: &str = "__tool:";

/// A [`Tool`] whose id begins so begins a band of the toolbar (Visual Studio's bars in one tray: Standard,
/// Layout): its words are the band's name, the rest of its id the band's own. A band is on the row of the one
/// before it until it is dragged by its grip to a row of its own (and back). A tool with an empty id is a gap.
pub const BAND: &str = "|";

/// The id of a band's grip among the form's controls: this, then the band's id (without [`BAND`]).
pub const GRIP: &str = "__grip:";

/// The id of a row's » among the form's controls: [`TOOL`], this, then the row (from 0). Shown when the row's
/// tools do not all fit the window: those that do not are in the menu it opens.
pub const MORE: &str = "__more";

/// One place on a row of the toolbar.
#[derive(Clone, Debug)]
pub(crate) enum Place {
    /// A band's grip: the band's id.
    Grip(&'static str),
    /// A little room between groups of tools.
    Gap,
    /// A button.
    Tool(Tool),
}

/// One item of a menu, as the form has it.
#[derive(Clone, Debug, Default)]
pub struct Item {
    /// The program's method for it; empty for a separator or a menu of its own.
    pub id: &'static str,
    pub label: &'static str,
    /// Its shortcut, as `Ctrl+S`.
    pub key: &'static str,
    /// A Segoe icon's code, 0 for none (not drawn here: Phai's menus have Phai's icons).
    pub glyph: u16,
    pub checked: bool,
    pub check_on_click: bool,
    pub disabled: bool,
    /// Not shown: on the menu bar left out; in a context menu until the program shows it
    /// (`crate::os::popup::set_visible`).
    pub hidden: bool,
    pub separator: bool,
    /// A menu of its own that opens beside it.
    pub items: Vec<Item>,
}

/// A menu of the bar: its words and its items.
#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub label: &'static str,
    pub items: Vec<Item>,
}

/// A toolbar button.
#[derive(Clone, Debug, Default)]
pub struct Tool {
    pub id: &'static str,
    pub label: &'static str,
    pub glyph: u16,
    /// It stays down until clicked again, ticked with the menu item of the same id.
    pub toggle: bool,
}

type Chosen = Rc<RefCell<dyn FnMut(&String)>>;

/// A control's context menu: its items, its Opening, what a chosen item runs.
struct Context {
    window: HWND,
    items: Vec<Item>,
    opening: Rc<RefCell<dyn FnMut()>>,
    chosen: Chosen,
}

#[derive(Default)]
struct Menus {
    /// Each window's bar: its menus and what a chosen item runs.
    bars: Vec<(HWND, Vec<Menu>, Chosen)>,
    /// Each bar item's tick and whether it can be chosen, by (window, id), as the program changed them.
    items: HashMap<(u32, String), (bool, bool)>,
    /// Each window's toolbar: its buttons and what a click runs.
    tools: Vec<(HWND, Vec<Tool>, Chosen)>,
    /// The windows whose toolbar shows its words beside its icons ([`toolbar_words`]).
    worded: HashSet<u32>,
    /// The bands on a row of their own, by (window, band).
    own_rows: HashSet<(u32, String)>,
    /// Each control's context menu, by its handle.
    contexts: HashMap<u32, Context>,
    /// The control whose context menu is open now.
    open: Option<u32>,
    /// How many times the bars changed; and by window, how many it was told of.
    changes: u64,
    told: HashMap<u32, u64>,
}

thread_local! {
    static MENUS: RefCell<Menus> = RefCell::new(Menus::default());
}

/// The words with Windows' `&` (the underlined letter) taken out; `&&` stays one `&`.
pub fn plain(label: &str) -> String {
    label.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&")
}

/// The window's menu bar, across the top of its controls: `chosen` is given the id of the item chosen
/// (with the mouse, the keys, or its shortcut).
pub fn menu_bar(window: HWND, menus: Vec<Menu>, chosen: impl FnMut(&String) + 'static) {
    MENUS.with(|m| {
        let mut m = m.borrow_mut();
        fn states(window: HWND, items: &[Item], out: &mut HashMap<(u32, String), (bool, bool)>) {
            for it in items {
                if !it.id.is_empty() {
                    out.entry((window.0, it.id.to_string())).or_insert((it.checked, !it.disabled));
                }
                states(window, &it.items, out);
            }
        }
        for menu in &menus {
            states(window, &menu.items, &mut m.items);
        }
        m.bars.retain(|(w, _, _)| *w != window);
        m.bars.push((window, menus, Rc::new(RefCell::new(chosen))));
        m.changes += 1;
    });
}

/// The menus' shortcut keys: on a drawn window each row's own keys choose it (the window reads them off
/// the bar's rows), so nothing more is needed here.
pub fn shortcuts(_window: HWND, _menus: &[Menu], _chosen: impl FnMut(&String) + 'static) {}

/// Whether item `id` is ticked - its menu item (or toolbar button).
pub fn item_checked(window: HWND, id: &str) -> bool {
    MENUS.with(|m| m.borrow().items.get(&(window.0, id.to_string())).is_some_and(|s| s.0))
}

/// Item `id` ticked or not.
pub fn set_item_checked(window: HWND, id: &str, on: bool) {
    MENUS.with(|m| {
        let mut m = m.borrow_mut();
        m.items.entry((window.0, id.to_string())).or_insert((false, true)).0 = on;
        m.changes += 1;
    });
}

/// Item `id`'s words changed (its menu item; a toolbar button of the same id shows them too). Words are kept
/// once each, however often they are set (a program setting the same few words again grows nothing).
pub fn set_item_text(window: HWND, id: &str, text: &str) {
    thread_local! {
        static WORDS: RefCell<std::collections::HashSet<&'static str>> = RefCell::new(std::collections::HashSet::new());
    }
    let words: &'static str = WORDS.with(|w| {
        let mut w = w.borrow_mut();
        match w.get(text) {
            Some(s) => *s,
            None => {
                let s: &'static str = Box::leak(text.to_string().into_boxed_str());
                w.insert(s);
                s
            }
        }
    });
    fn rename(items: &mut [Item], id: &str, words: &'static str) {
        for it in items {
            if it.id == id {
                it.label = words;
            }
            rename(&mut it.items, id, words);
        }
    }
    MENUS.with(|m| {
        let mut m = m.borrow_mut();
        for (_, menus, _) in m.bars.iter_mut().filter(|(w, _, _)| *w == window) {
            for menu in menus.iter_mut() {
                rename(&mut menu.items, id, words);
            }
        }
        for (_, tools, _) in m.tools.iter_mut().filter(|(w, _, _)| *w == window) {
            for t in tools.iter_mut().filter(|t| t.id == id) {
                t.label = words;
            }
        }
        m.changes += 1;
    });
}

/// Item `id` usable or greyed.
pub fn set_item_enabled(window: HWND, id: &str, on: bool) {
    MENUS.with(|m| {
        let mut m = m.borrow_mut();
        m.items.entry((window.0, id.to_string())).or_insert((false, true)).1 = on;
        m.changes += 1;
    });
}

/// The window's toolbar across the top of its controls' area (`height` the designer's): `chosen` is given
/// the id of the button clicked. Its handle is the window's (its buttons are the window's items).
pub fn toolbar(window: HWND, area: HWND, tools: Vec<Tool>, height: i32, chosen: impl FnMut(&String) + 'static) -> HWND {
    MENUS.with(|m| {
        let mut m = m.borrow_mut();
        for t in &tools {
            m.items.entry((window.0, t.id.to_string())).or_insert((false, true));
        }
        m.tools.retain(|(w, _, _)| *w != window);
        m.tools.push((window, tools, Rc::new(RefCell::new(chosen))));
        m.changes += 1;
    });
    // the toolbar a control of its own, not drawn as one (its buttons are): `win::show(ui.toolbar, false)`
    // hides its buttons, as Windows hides its toolbar, and never the window
    let within = crate::os::form::with_ctl(window, |c| (c.place.w, c.place.h)).unwrap_or((800, 600));
    let place = crate::os::form::Place { x: 0, y: 0, w: within.0, h: height, anchor: "", dock: "top", within, phone: "read" };
    crate::os::form::control(area, "toolbar", TOOLBAR, "", "", place)
}

/// `words` (already in the window's language) beside the icons of a toolbar (its handle, or its window's), in order, separators and
/// bands' grips skipped; they are its buttons' names everywhere else too (the tip, the » menu). For a toolbar whose
/// icons alone do not say enough, as Visual Studio's Start button. Fewer words than buttons: the rest keep theirs.
pub fn toolbar_words(toolbar: HWND, words: &[&str]) {
    let of_window = |h: HWND| MENUS.with(|m| m.borrow().tools.iter().any(|(w, _, _)| *w == h));
    let window = if of_window(toolbar) { toolbar } else { crate::os::form::with_ctl(toolbar, |c| HWND(c.window)).unwrap_or(toolbar) };
    if !of_window(window) {
        return;
    }
    let ids: Vec<&'static str> = MENUS.with(|m| {
        let mut m = m.borrow_mut();
        m.worded.insert(window.0);
        m.changes += 1;
        let tools = m.tools.iter().find(|(w, _, _)| *w == window).map(|(_, t, _)| t.as_slice()).unwrap_or(&[]);
        tools.iter().filter(|t| !t.id.is_empty() && !t.id.starts_with(BAND)).map(|t| t.id).collect()
    });
    for (id, w) in ids.iter().zip(words) {
        set_item_text(window, id, w);
    }
    crate::os::form::rebuild(window);
}

/// Whether `window`'s toolbar shows its words beside its icons.
pub(crate) fn is_worded(window: HWND) -> bool {
    MENUS.with(|m| m.borrow().worded.contains(&window.0))
}

/// The buttons of `window`'s toolbar (made by [`toolbar`]) given anew, with what a click runs: a program whose bar
/// changes as it runs (an IDE's bars from its command table, in bands). The toolbar as tall as its rows; the
/// window's form made again once the program's method has run.
pub fn set_tools(window: HWND, tools: Vec<Tool>, chosen: impl FnMut(&String) + 'static) {
    MENUS.with(|m| {
        let mut m = m.borrow_mut();
        for t in &tools {
            m.items.entry((window.0, t.id.to_string())).or_insert((false, true));
        }
        m.tools.retain(|(w, _, _)| *w != window);
        m.tools.push((window, tools, Rc::new(RefCell::new(chosen))));
        m.changes += 1;
    });
    let n = tool_rows(window).len().max(1) as i32;
    crate::os::form::set_toolbar_height(window, n * TOOL_H);
    crate::os::form::rebuild(window);
}

/// The id of a window's toolbar among its controls (hidden: its buttons are).
pub const TOOLBAR: &str = "__toolbar";

/// The toolbar of `window` in rows: each band on the row of the one before it, or on a row of its own; a band's
/// grip first, its tools after it. A toolbar with no bands is one row, as before.
pub(crate) fn tool_rows(window: HWND) -> Vec<Vec<Place>> {
    MENUS.with(|m| {
        let m = m.borrow();
        let Some((_, tools, _)) = m.tools.iter().find(|(w, _, _)| *w == window) else { return Vec::new() };
        let mut rows: Vec<Vec<Place>> = Vec::new();
        for t in tools {
            if let Some(band) = t.id.strip_prefix(BAND) {
                let own = m.own_rows.contains(&(window.0, band.to_string()));
                if own || rows.is_empty() {
                    rows.push(Vec::new());
                } else if let Some(r) = rows.last_mut().filter(|r| !matches!(r.last(), Some(Place::Gap))) {
                    r.push(Place::Gap);
                }
                if let Some(r) = rows.last_mut() {
                    r.push(Place::Grip(band));
                }
                continue;
            }
            if rows.is_empty() {
                rows.push(Vec::new());
            }
            let row = rows.last_mut().expect("a row");
            if t.id.is_empty() {
                // two gaps together, or one first, are one or none
                if row.last().is_some_and(|p| !matches!(p, Place::Gap | Place::Grip(_))) {
                    row.push(Place::Gap);
                }
            } else {
                row.push(Place::Tool(t.clone()));
            }
        }
        rows.retain(|r| r.iter().any(|p| matches!(p, Place::Tool(_))));
        rows
    })
}

/// Whether band `band` of `window`'s toolbar is on a row of its own.
pub fn band_on_own_row(window: HWND, band: &str) -> bool {
    MENUS.with(|m| m.borrow().own_rows.contains(&(window.0, band.to_string())))
}

/// Band `band` of `window`'s toolbar put on a row of its own, or back on the row of the band before it (as its
/// grip dragged down or up does): the toolbar as tall as its rows, the window's controls under it moved.
pub fn set_band_on_own_row(window: HWND, band: &str, own: bool) {
    let changed = MENUS.with(|m| {
        let mut m = m.borrow_mut();
        let key = (window.0, band.to_string());
        let changed = if own { m.own_rows.insert(key) } else { m.own_rows.remove(&key) };
        if changed {
            m.changes += 1;
        }
        changed
    });
    if changed {
        let n = tool_rows(window).len().max(1) as i32;
        crate::os::form::set_toolbar_height(window, n * TOOL_H);
    }
}

/// A band's grip dragged `dy` pixels down (up when less than 0) and let go: more than half a row down, the band
/// is on a row of its own; more than half a row up, back on the row before it.
pub(crate) fn band_dragged(window: HWND, band: &str, dy: i32) {
    if dy > TOOL_H / 2 {
        set_band_on_own_row(window, band, true);
    } else if dy < -TOOL_H / 2 {
        set_band_on_own_row(window, band, false);
    }
}

/// The Phai colour icon (phai-surface's `ribbon-icons`) for a Segoe glyph of `crate::icon::glyph`; none
/// when Phai has none like it (the button shows its words).
pub fn icon_of(glyph: u16) -> Option<&'static str> {
    use crate::glyph as g;
    let name = match glyph {
        0 => return None,
        g::NEW => "file-new",
        g::OPEN | g::FOLDER => "file-open",
        g::SAVE => "save",
        g::UNDO => "undo",
        g::REDO => "redo",
        g::CUT => "cut",
        g::COPY => "copy",
        g::PASTE => "paste",
        // a bin: the set's `delete` is a comment taken away (Review), not a file or a row
        g::DELETE => "trash",
        g::SETTINGS => "options",
        g::SEARCH => "find",
        g::DOCUMENT => "document",
        g::LANGUAGE => "language",
        g::RENAME => "text",
        g::UP => "move-up",
        g::DOWN => "move-down",
        g::REFRESH => "update",
        _ => {
            // the glyph's own name, when Phai has an icon of that name (PRINT: print)
            let (n, _) = g::NAMES.iter().find(|(_, c)| *c == glyph)?;
            let n = n.to_ascii_lowercase().replace('_', "-");
            return phai_surface::ribbon::icon_names().into_iter().find(|i| *i == n);
        }
    };
    Some(name)
}

/// The toolbar's buttons shown as the items now are: each ticked (it stays down) and greyed as its item.
pub(crate) fn tool_states(window: HWND, live: &mut phai_surface::Live) {
    MENUS.with(|m| {
        let m = m.borrow();
        let Some((_, tools, _)) = m.tools.iter().find(|(w, _, _)| *w == window) else { return };
        let shown = !live.hidden.contains(TOOLBAR);
        // the grips and each row's » come and go with the toolbar
        let rows = tools.iter().filter(|t| t.id.starts_with(BAND)).count() + 1;
        let extra = tools.iter().filter_map(|t| t.id.strip_prefix(BAND)).map(|b| format!("{GRIP}{b}")).chain((0..rows).map(|r| format!("{TOOL}{MORE}{r}")));
        for id in extra {
            if shown {
                live.hidden.remove(&id);
            } else {
                live.hidden.insert(id);
            }
        }
        for t in tools.iter().filter(|t| !t.id.is_empty() && !t.id.starts_with(BAND)) {
            let id = format!("{TOOL}{}", t.id);
            // its words as its tip (a button shows its icon alone), and as its row in the » menu
            let words = plain(t.label);
            if live.tooltips.get(&id) != Some(&words) {
                live.tooltips.insert(id.clone(), words);
            }
            if shown {
                live.hidden.remove(&id);
            } else {
                live.hidden.insert(id.clone());
            }
            let (checked, usable) = m.items.get(&(window.0, t.id.to_string())).copied().unwrap_or((false, true));
            if t.toggle && checked {
                live.checked.insert(id.clone());
            } else {
                live.checked.remove(&id);
            }
            if usable {
                live.off.remove(&id);
            } else {
                live.off.insert(id);
            }
        }
    });
}

/// Toolbar button `id` of `window` clicked: its tick turned when it stays down (its menu item's with it),
/// then the program told; greyed, nothing.
pub(crate) fn tool_clicked(window: HWND, id: &str) {
    let Some((toggle, run)) = MENUS.with(|m| {
        let m = m.borrow();
        let (w, tools, run) = m.tools.iter().find(|(w, _, _)| *w == window)?;
        let t = tools.iter().find(|t| t.id == id)?;
        let usable = m.items.get(&(w.0, id.to_string())).is_none_or(|s| s.1);
        usable.then(|| (t.toggle, run.clone()))
    }) else {
        return;
    };
    if toggle {
        let on = !item_checked(window, id);
        set_item_checked(window, id, on);
    }
    let id = id.to_string();
    crate::os::form::run_program(|| {
        if let Ok(mut f) = run.try_borrow_mut() {
            f(&id);
        }
    });
}

/// A control's context menu - WinForms' ContextMenuStrip: the right button on `target` opens `items`
/// where it was pressed, `opening` first (its Opening), `chosen` given the item's id.
pub fn context_menu(window: HWND, target: HWND, items: Vec<Item>, opening: impl FnMut() + 'static, chosen: impl FnMut(&String) + 'static) {
    MENUS.with(|m| {
        m.borrow_mut().contexts.insert(target.0, Context { window, items, opening: Rc::new(RefCell::new(opening)), chosen: Rc::new(RefCell::new(chosen)) });
    });
}

/// Window `window` has closed: its menu bar, toolbar and items' ticks let go, and the context menus of its
/// controls (`controls`, their handles) - their handles are other windows' next.
pub(crate) fn forget(window: HWND, controls: &[u32]) {
    MENUS.with(|m| {
        let mut m = m.borrow_mut();
        m.bars.retain(|(w, _, _)| *w != window);
        m.tools.retain(|(w, _, _)| *w != window);
        m.items.retain(|(w, _), _| *w != window.0);
        m.worded.remove(&window.0);
        m.told.remove(&window.0);
        for c in controls {
            m.contexts.remove(c);
        }
        if m.open.is_some_and(|o| controls.contains(&o)) {
            m.open = None;
        }
    });
}

/// The rows of `items` to show: none hidden, no separator at either end or two together, no menu within
/// left empty; `state` gives an item's (shown, ticked, usable) from its id and the form's.
fn rows(items: &[Item], state: &dyn Fn(&Item) -> (bool, bool, bool)) -> Vec<MenuItem> {
    let mut out: Vec<MenuItem> = Vec::new();
    for it in items {
        if it.separator {
            if out.last().is_some_and(|l| !(l.id.is_empty() && l.words.is_empty())) {
                out.push(MenuItem::line());
            }
            continue;
        }
        let (shown, checked, usable) = state(it);
        if !shown {
            continue;
        }
        let row = if it.items.is_empty() {
            MenuItem::new(it.id, &plain(it.label)).keys(it.key).checked(checked).off(!usable)
        } else {
            let sub = rows(&it.items, state);
            if sub.is_empty() {
                continue;
            }
            MenuItem::new("", &plain(it.label)).sub(sub)
        };
        out.push(row);
    }
    while out.last().is_some_and(|l| l.id.is_empty() && l.words.is_empty()) {
        out.pop();
    }
    out
}

/// The menu bar of the window `window`: each title's name (`m0`, `m1`...) and words, and its rows now.
pub(crate) fn bar(window: HWND) -> Option<Vec<(String, String, Vec<MenuItem>)>> {
    MENUS.with(|m| {
        let m = m.borrow();
        let (_, menus, _) = m.bars.iter().find(|(w, _, _)| *w == window)?;
        let state = |it: &Item| {
            let (checked, usable) = m.items.get(&(window.0, it.id.to_string())).copied().unwrap_or((it.checked, !it.disabled));
            (!it.hidden, checked, usable)
        };
        Some(menus.iter().enumerate().map(|(i, menu)| (format!("m{i}"), plain(menu.label), rows(&menu.items, &state))).collect())
    })
}

/// The bars changed since this was last asked: the window's bar's rows anew.
pub(crate) fn bar_if_changed(window: HWND) -> Option<Vec<(String, String, Vec<MenuItem>)>> {
    let dirty = MENUS.with(|m| {
        let mut m = m.borrow_mut();
        let now = m.changes;
        m.told.insert(window.0, now) != Some(now)
    });
    if dirty {
        bar(window)
    } else {
        None
    }
}

/// The right button on control `target` (none: the window) at (x, y): its context menu, after its
/// Opening, as phai-surface's menu with its top-left there. None when it has none, or nothing in it is
/// shown (everything hidden by its Opening: no menu, not an empty box).
pub(crate) fn open_context(target: HWND, x: i32, y: i32) -> Option<phai_surface::Menu> {
    let opening = MENUS.with(|m| m.borrow().contexts.get(&target.0).map(|c| c.opening.clone()))?;
    crate::os::form::run_program(|| {
        if let Ok(mut f) = opening.try_borrow_mut() {
            f();
        }
    });
    let items = MENUS.with(|m| {
        let m = m.borrow();
        let c = m.contexts.get(&target.0)?;
        let w = c.window;
        let state = |it: &Item| {
            if it.id.is_empty() {
                return (!it.hidden, it.checked, !it.disabled);
            }
            (crate::os::popup::visible(w, it.id, !it.hidden), crate::os::popup::checked(w, it.id, it.checked), crate::os::popup::enabled(w, it.id, !it.disabled))
        };
        Some(rows(&c.items, &state))
    })?;
    if items.is_empty() {
        return None;
    }
    MENUS.with(|m| m.borrow_mut().open = Some(target.0));
    Some(phai_surface::Menu::from_bar(items, "", phai_surface::Rect::new(x + 4, y - 4, 0, 0)))
}

/// Finds item `id` in `items` (and the menus within).
fn find<'a>(items: &'a [Item], id: &str) -> Option<&'a Item> {
    items.iter().find_map(|it| if it.id == id { Some(it) } else { find(&it.items, id) })
}

/// A row of an open menu chosen (its id): the context menu's that was opened last when it has the row,
/// else the bar's of `window`; its tick turned when it ticks itself, then the program told. A row that
/// cannot be chosen now does nothing.
pub(crate) fn chosen(window: HWND, id: &str) {
    // a row of a »'s menu: that toolbar button clicked
    if let Some(tool) = id.strip_prefix(TOOL) {
        tool_clicked(window, tool);
        return;
    }
    let ctx = MENUS.with(|m| {
        let mut m = m.borrow_mut();
        let open = m.open.take()?;
        let c = m.contexts.get(&open)?;
        let it = find(&c.items, id)?;
        Some((c.window, it.check_on_click, it.checked, it.disabled, c.chosen.clone()))
    });
    let (toggle, run) = match ctx {
        Some((w, ticks, checked, disabled, run)) => {
            if !crate::os::popup::enabled(w, id, !disabled) {
                return;
            }
            if ticks {
                crate::os::popup::toggle(w, id, checked);
            }
            (None, run)
        }
        None => {
            let Some((ticks, run)) = MENUS.with(|m| {
                let m = m.borrow();
                let (w, menus, run) = m.bars.iter().find(|(w, _, _)| *w == window).or_else(|| m.bars.first())?;
                let it = menus.iter().find_map(|menu| find(&menu.items, id))?;
                let usable = m.items.get(&(w.0, id.to_string())).map_or(!it.disabled, |s| s.1);
                usable.then(|| (it.check_on_click.then_some(*w), run.clone()))
            }) else {
                return;
            };
            (ticks, run)
        }
    };
    if let Some(w) = toggle {
        let on = !item_checked(w, id);
        set_item_checked(w, id, on);
    }
    let id = id.to_string();
    crate::os::form::run_program(|| {
        if let Ok(mut f) = run.try_borrow_mut() {
            f(&id);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &'static str) -> Item {
        Item { id, label: id, ..Default::default() }
    }

    /// Rows as Windows shows them: no hidden item, no line at either end or two together, no menu within
    /// left empty, `&` taken out; greyed and ticked as their state says.
    #[test]
    fn rows_leave_out_what_windows_leaves_out() {
        let line = Item { separator: true, ..Default::default() };
        let hidden = Item { hidden: true, ..item("h") };
        let empty_sub = Item { label: "&Sub", items: vec![hidden.clone()], ..Default::default() };
        let sub = Item { label: "&More", items: vec![item("x")], ..Default::default() };
        let items = vec![line.clone(), item("a"), line.clone(), line.clone(), hidden, empty_sub, item("b"), sub, line];
        let r = rows(&items, &|it| (!it.hidden, it.id == "a", it.id != "b"));
        let ids: Vec<&str> = r.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["a", "", "b", ""], "a line between a and b only; the menu within last");
        assert!(r[0].checked && !r[0].off);
        assert!(r[2].off && !r[2].checked);
        assert_eq!((r[3].words.as_str(), r[3].sub.len()), ("More", 1));
        assert_eq!(plain("Save && &Exit"), "Save & Exit");
    }

    /// Bands share a row until one is dragged by its grip to a row of its own (more than half a row down), and go
    /// back when dragged up; a small drag does nothing; gaps never two together, never first.
    #[test]
    fn bands_share_a_row_until_one_is_dragged_to_its_own() {
        let w = HWND(9_001);
        let tool = |id: &'static str| Tool { id, label: id, glyph: 0, toggle: false };
        let tools = vec![tool("|standard"), tool(""), tool("new"), tool(""), tool(""), tool("save"), tool(""), tool("|layout"), tool("left"), tool("|empty")];
        MENUS.with(|m| m.borrow_mut().tools.push((w, tools, Rc::new(RefCell::new(|_: &String| {})))));
        let names = || -> Vec<Vec<String>> {
            tool_rows(w)
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|p| match p {
                            Place::Grip(b) => format!("grip:{b}"),
                            Place::Gap => "gap".to_string(),
                            Place::Tool(t) => t.id.to_string(),
                        })
                        .collect()
                })
                .collect()
        };
        assert_eq!(names(), [["grip:standard", "new", "gap", "save", "gap", "grip:layout", "left", "gap", "grip:empty"]]);
        band_dragged(w, "layout", TOOL_H / 3);
        assert_eq!(names().len(), 1, "a small drag leaves it");
        band_dragged(w, "layout", TOOL_H);
        assert!(band_on_own_row(w, "layout"));
        assert_eq!(names(), [vec!["grip:standard", "new", "gap", "save", "gap"], vec!["grip:layout", "left", "gap", "grip:empty"]]);
        // a band with no tools on a row of its own: no empty row
        set_band_on_own_row(w, "empty", true);
        assert_eq!(names().len(), 2);
        band_dragged(w, "layout", -TOOL_H);
        assert_eq!(names().len(), 1);
    }
}
