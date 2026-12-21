//! What the code Studio writes (`os/<form>_ui.rs`) calls: a window, its controls where the form
//! puts them, what each does when used - the same calls as phai-web's, so one writer serves both.
//! Here they are kept in this thread's [`World`] and drawn by phai-surface when the window runs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use phai_surface::Live;

use crate::os::win::HWND;

/// What a dialog answers - WinForms' DialogResult.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogResult {
    #[default]
    None,
    Ok,
    Cancel,
    Yes,
    No,
    Retry,
    Abort,
    Ignore,
}

/// The buttons of a [`message_box`] - WinForms' MessageBoxButtons, as on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageBoxButtons {
    Ok,
    OkCancel,
    YesNo,
    YesNoCancel,
    RetryCancel,
    AbortRetryIgnore,
}

/// The picture of a [`message_box`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageBoxIcon {
    None,
    Information,
    Warning,
    Error,
    Question,
}

/// Where a control goes in its window, in the designer's pixels, and what it holds on to.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// `left`, `top`, `right`, `bottom` - the edges it keeps its distance to; `all`.
    pub anchor: &'static str,
    /// `top`, `bottom`, `left`, `right`, `fill` or `none`.
    pub dock: &'static str,
    /// The window's size in the designer, which the distances are measured in.
    pub within: (i32, i32),
    /// Where it goes when the window stacks on a narrow screen (PhoneOrder): `read`, `first`,
    /// `last` - the same field as on the web; a window on Phai OS does not stack yet.
    pub phone: &'static str,
}

/// A control as the form made it.
pub(crate) struct Ctl {
    /// The window it is in (its handle); 0 for a window itself.
    pub window: u32,
    /// The form's kind (`button`, `edit`...): `form` and `area` for a window and its inside.
    pub kind: String,
    pub id: String,
    pub class: String,
    pub text: String,
    pub place: Place,
    /// A progress bar's or slider's range.
    pub range: (i32, i32),
    /// A round choice's group: the form's name and its number.
    pub group: Option<(String, i32)>,
    pub read_only: bool,
    pub max_length: Option<usize>,
    /// A text box's hint, shown while it is empty.
    pub hint: String,
    /// The tab control (its id) and its page this control lies on, if it lies on one.
    pub page: Option<(String, usize)>,
    /// Hidden by the program (Visible = false), whatever page is shown.
    pub code_hidden: bool,
    /// A tab control whose tabs are not shown (TabStrip off): its pages are, the program choosing which.
    pub no_strip: bool,
    /// Its own font size in points (0: the form's) and boldness, as the form gives them ([`set_font`]).
    pub font_size: i32,
    pub bold: bool,
    /// Its own CSS declarations (`background: #00758f; color: #ffffff`): its BackColor, ForeColor... as the
    /// form gives them or the program sets them ([`set_own`]), drawn over the theme's as `#id { ... }`.
    pub own: String,
    /// Where its words sit (TextAlign): `center` or `right` (a class the drawn label knows), else empty.
    pub align: &'static str,
    /// The form held inside another's control it belongs to ([`create_in`]'s window, kind `inner`), 0: its window's
    /// own. For a held form itself: the held form it lies in (nested), 0 for none.
    pub inner: u32,
    /// For a held form (kind `inner`): the control it fills (a panel), 0: its window's whole inside.
    pub host: u32,
    /// A button's icon before its words: Phai's icon's name ([`crate::os::props::glyph`]), empty: none.
    pub image: &'static str,
}

impl Ctl {
    pub(crate) fn new(window: u32, kind: &str, id: &str, class: &str, text: &str, place: Place) -> Ctl {
        Ctl { window, kind: kind.into(), id: id.into(), class: class.into(), text: text.into(), place, range: (0, 100), group: None, read_only: false, max_length: None, hint: String::new(), page: None, code_hidden: false, no_strip: false, font_size: 0, bold: false, own: String::new(), align: "", inner: 0, host: 0, image: "" }
    }
}

type Handler = Box<dyn FnMut()>;

pub(crate) struct TimerState {
    /// The window it ticks in: its method runs when that window's time comes.
    pub window: u32,
    pub ms: u32,
    pub running: bool,
    pub next: std::time::Instant,
    pub tick: Option<Handler>,
    /// The held form whose code made it ([`window_in`]), 0: its window's: stopped and let go with it.
    pub inner: u32,
    /// Let go (its window or held form gone): its slot is used again by the next timer made.
    pub freed: bool,
}

/// Every window and control of this thread, what they hold and what they do.
#[derive(Default)]
pub(crate) struct World {
    /// Handle `n` is `ctls[n - 1]`; a closed window's slots are made again for the next ([`forget_window`]).
    pub ctls: Vec<Ctl>,
    /// The handles of slots a closed window left, to be used again.
    pub free: Vec<u32>,
    /// What each window shows (by the window's handle), here while it is not shown or while the program's
    /// code runs; while its window has it (phai-app's `Program`), it is lent back here whenever the program's
    /// code needs it (`host`). Each window its own: two windows' controls with the same id are two.
    pub lives: HashMap<u32, Live>,
    /// The window [`with_live`] works on: that of the control named last ([`ctl_of`], [`with_ctl`]), or of the
    /// window whose event runs.
    pub at: u32,
    /// (control, event) - "click", "change", "input" - and what runs.
    pub handlers: HashMap<(u32, String), Option<Handler>>,
    pub timers: Vec<TimerState>,
    /// Run once the window (the first of each pair) is on the screen.
    pub after_shown: Vec<(u32, Box<dyn FnOnce()>)>,
    /// The windows to close.
    pub quitting: HashSet<u32>,
    /// One of the program's methods is running ([`fire`]).
    pub firing: bool,
    /// Events the program's own code raised while its method ran, to run after it.
    pub later: Vec<(u32, String)>,
    /// Each window's answer, set by [`close_with`].
    pub results: HashMap<u32, DialogResult>,
    /// Each button's DialogResult (by its handle): clicked, after its method, its window closes with it.
    pub button_results: HashMap<u32, DialogResult>,
    /// Each window's AcceptButton and CancelButton (Enter and Escape), by their handles.
    pub defaults: HashMap<u32, (Option<u32>, Option<u32>)>,
    /// What runs work handed to a window from another thread ([`crate::os::invoke`]), by the window.
    pub invokers: HashMap<u32, (u64, Box<dyn FnMut(crate::os::invoke::Work) -> Option<crate::os::invoke::Work>>)>,
    /// The windows whose controls' own declarations changed ([`set_own`]): their sheet is made again once, when
    /// the window next takes what it shows ([`own_sheet`]), not at each control's.
    pub own_changed: HashSet<u32>,
    /// The windows shown whose controls changed since their form was made (a form put in a panel, or taken
    /// out): the form is made again once, after the program's method ([`crate::os::host::serve`]).
    pub rebuild: HashSet<u32>,
    /// What each held form's program keeps (its form's controls and code), by the held form's handle, with its
    /// window's: let go when it closes or its window does ([`forget_inner`]).
    pub held: HashMap<u32, (u32, Box<dyn std::any::Any>)>,
    /// The next window made goes inside this control of another ([`set_next_parent`]), as `create_in` asks.
    pub next_parent: Option<HWND>,
    /// The held form being made ([`window_in`] until [`keep_in`]): the timers its code makes are its own.
    pub making: u32,
    /// The tab whose × was clicked, while its tab control's `tabclose` runs ([`crate::os::ctl::TabControl::closing_tab`]).
    pub closing_tab: Option<usize>,
    /// The controls whose Paint is to run ([`repaint`]): once, after the program's method, however often asked.
    pub repaint: HashSet<u32>,
    /// Each window's controls' sizes as they are laid out now, by id ([`crate::os::ctl::Control::client_size`]).
    pub laid: HashMap<u32, HashMap<String, (i32, i32)>>,
    /// The windows in full screen ([`set_full_screen`]).
    pub full: HashSet<u32>,
    /// The windows whose form hears every key before its controls (KeyPreview).
    pub key_preview: HashSet<u32>,
    /// Words the program put on the clipboard, for its window to give the desktop.
    pub clip_out: Option<String>,
}

thread_local! {
    pub(crate) static WORLD: RefCell<World> = RefCell::new(World::default());
}

/// The window slot `i` (a handle less one) is of: a window's own handle, its inside's window, a control's.
fn window_at(ctls: &[Ctl], i: usize) -> u32 {
    match ctls.get(i) {
        Some(c) if c.kind == "form" => i as u32 + 1,
        Some(c) => c.window,
        None => 0,
    }
}

/// The window control `h` is in (a window: itself; its inside: the window); 0 when there is no such control.
pub(crate) fn window_of(h: HWND) -> u32 {
    WORLD.with(|w| window_at(&w.borrow().ctls, (h.0 as usize).wrapping_sub(1)))
}

/// The control `h` names: (kind, id), if there is one. What [`with_live`] works on is its window's from now.
pub(crate) fn ctl_of(h: HWND) -> Option<(String, String)> {
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let i = (h.0 as usize).wrapping_sub(1);
        let c = w.ctls.get(i).filter(|c| !c.kind.is_empty()).map(|c| (c.kind.clone(), c.id.clone()))?;
        w.at = window_at(&w.ctls, i);
        Some(c)
    })
}

/// Something of control `h`'s own. What [`with_live`] works on is its window's from now.
pub(crate) fn with_ctl<R>(h: HWND, f: impl FnOnce(&mut Ctl) -> R) -> Option<R> {
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let i = (h.0 as usize).wrapping_sub(1);
        if w.ctls.get(i).is_none_or(|c| c.kind.is_empty()) {
            return None;
        }
        w.at = window_at(&w.ctls, i);
        w.ctls.get_mut(i).map(f)
    })
}

/// The handle of the control with `id` in the window [`with_live`] works on (the window whose event runs).
pub(crate) fn handle_of(id: &str) -> Option<HWND> {
    WORLD.with(|w| {
        let w = w.borrow();
        w.ctls.iter().position(|c| c.id == id && c.window == w.at && c.kind != "area" && !c.kind.is_empty()).map(|i| HWND(i as u32 + 1))
    })
}

/// The window [`with_live`] works on from now: the window whose event runs.
pub(crate) fn set_at(window: u32) {
    WORLD.with(|w| w.borrow_mut().at = window);
}

/// The window [`with_live`] works on now.
pub(crate) fn at() -> u32 {
    WORLD.with(|w| w.borrow().at)
}

/// What the window of the control named last shows, to read or change ([`ctl_of`]). The program's code runs
/// while its window has lent what it shows back here (`host`); another window's is asked for when its window
/// has it ([`crate::os::host::fetch`]). A window not shown yet keeps its own here from the start.
pub(crate) fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> R {
    crate::os::host::fetch(at());
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let at = w.at;
        f(w.lives.entry(at).or_default())
    })
}

/// Control `h`'s own CSS declarations (`background: #00758f; color: #ffffff`), as Windows' `set_own_style`:
/// drawn over the theme's as `#id { ... }` (a badge's colour, a pane's). Empty: the theme's look alone. Its
/// window's sheet is made again when the window next takes what it shows, once for all that changed.
pub(crate) fn set_own(h: HWND, decls: &str) {
    let decls = decls.trim().trim_end_matches(';').trim();
    // words that would end the rule or open another are not a control's own look
    let decls = if decls.contains(['{', '}']) { "" } else { decls };
    let Some(window) = with_ctl(h, |c| {
        c.own = decls.to_string();
        c.window
    }) else {
        return;
    };
    WORLD.with(|w| w.borrow_mut().own_changed.insert(window));
}

/// One of control `h`'s own declarations (`background`, `color`) set to `value` (empty: taken off), the others
/// kept: its BackColor and ForeColor set by the program.
pub(crate) fn set_own_decl(h: HWND, name: &str, value: &str) {
    let Some(was) = with_ctl(h, |c| c.own.clone()) else { return };
    let mut decls: Vec<String> = was.split(';').map(str::trim).filter(|d| !d.is_empty() && d.split(':').next().map(str::trim) != Some(name)).map(String::from).collect();
    let value = value.trim();
    if !value.is_empty() && !value.contains([';', '{', '}']) {
        decls.push(format!("{name}: {value}"));
    }
    set_own(h, &decls.join("; "));
}

/// Window `win`'s sheet of its controls' own declarations, when they changed since it was made: None when
/// nothing changed (the sheet it has stays). The sheet is None when no control has its own.
pub(crate) fn own_sheet(win: u32) -> Option<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> {
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        if !w.own_changed.remove(&win) {
            return None;
        }
        let text: String = w.ctls.iter().filter(|c| c.window == win && !c.kind.is_empty() && !c.own.is_empty()).map(|c| format!("#{} {{ {} }}\n", c.id, c.own)).collect();
        Some(phai_surface::sheet::layered("", &text))
    })
}

/// A slot for `c`: one a closed window left, or a new one at the end. Its handle.
fn alloc(w: &mut World, c: Ctl) -> HWND {
    match w.free.pop() {
        Some(h) => {
            w.ctls[h as usize - 1] = c;
            HWND(h)
        }
        None => {
            w.ctls.push(c);
            HWND(w.ctls.len() as u32)
        }
    }
}

/// Window `window` has closed: what it had here is let go - its controls' slots (used again by the next window),
/// their methods, its timers, what was to run when it was shown, what it shows, its menus, grids and trees -
/// so windows opened and closed again and again take no more each time.
pub(crate) fn forget_window(window: u32) {
    if window == 0 {
        return;
    }
    let gone = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let mine: Vec<u32> = (0..w.ctls.len()).filter(|i| window_at(&w.ctls, *i) == window && !w.ctls[*i].kind.is_empty()).map(|i| i as u32 + 1).collect();
        for h in &mine {
            w.ctls[*h as usize - 1] = Ctl::new(0, "", "", "", "", Place { x: 0, y: 0, w: 0, h: 0, anchor: "", dock: "none", within: (0, 0), phone: "read" });
        }
        w.free.extend(mine.iter().rev());
        let set: HashSet<u32> = mine.iter().copied().collect();
        w.handlers.retain(|(h, _), _| !set.contains(h));
        w.later.retain(|(h, _)| !set.contains(h));
        for t in w.timers.iter_mut().filter(|t| t.window == window) {
            t.running = false;
            t.tick = None;
            t.freed = true;
        }
        w.after_shown.retain(|(win, _)| *win != window);
        w.lives.remove(&window);
        w.results.retain(|h, _| *h == window || !set.contains(h));
        w.button_results.retain(|h, _| !set.contains(h));
        w.defaults.remove(&window);
        w.quitting.remove(&window);
        w.rebuild.remove(&window);
        w.repaint.retain(|h| !set.contains(h));
        w.laid.remove(&window);
        w.full.remove(&window);
        w.key_preview.remove(&window);
        // the held forms' programs: let go below, out of the world (their code may still call into it)
        let held: Vec<u32> = w.held.iter().filter(|(_, (win, _))| *win == window).map(|(h, _)| *h).collect();
        let kept: Vec<Box<dyn std::any::Any>> = held.iter().filter_map(|h| w.held.remove(h)).map(|(_, k)| k).collect();
        (mine, kept)
    });
    let (gone, kept) = gone;
    drop(kept);
    crate::os::invoke::gone(HWND(window));
    crate::os::menu::forget(HWND(window), &gone);
    crate::os::popup::forget(HWND(window));
    for h in gone {
        crate::os::grid::forget(HWND(h));
        crate::os::tree::forget(HWND(h));
    }
}

/// Before the first window: nothing to do here (the page's style sheet on the web).
pub fn start() {}

/// A window: its handle and the handle of its inside, where its controls go.
/// Each window has its own controls and what it shows: the same ids in two windows are two controls.
pub fn window(name: &str, title: &str, size: (i32, i32), _main: bool) -> (HWND, HWND) {
    if let Some(parent) = WORLD.with(|w| w.borrow_mut().next_parent.take()) {
        if let Some(made) = window_in(parent, name, title, size) {
            return made;
        }
    }
    let place = Place { x: 0, y: 0, w: size.0, h: size.1, anchor: "", dock: "none", within: size, phone: "read" };
    let make = |kind: &str, window: u32| Ctl::new(window, kind, name, "", title, place);
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let hwnd = alloc(&mut w, make("form", 0));
        // a slot used before: nothing of the window that had it
        w.results.remove(&hwnd.0);
        let area = alloc(&mut w, make("area", hwnd.0));
        w.lives.insert(hwnd.0, Live::default());
        w.at = hwnd.0;
        w.making = 0;
        (hwnd, area)
    })
}

/// The next window a form makes goes inside `parent` - a panel of another window, or a window's inside (its
/// `area`) - as `create_in` asks: WinForms' UserControl put on a form ([`window_in`]).
pub fn set_next_parent(parent: HWND) {
    WORLD.with(|w| w.borrow_mut().next_parent = Some(parent));
}

/// A form held inside `parent` (a panel, a held form's panel, or a window's inside): its handle and its inside's,
/// as [`window`] gives. Its controls are its own - their ids under a name of its own (`panel/text`), so the same
/// ids in the window, or in another held form, are other controls - and they are drawn in the window that holds
/// it: laid out in the panel, kept to its edges as designed (from `size`), cut at its edges, hidden with it, and
/// laid out again as the panel is resized ([`phai_surface::Inside`]). Its timers tick, its events come and its
/// boxes open in that window. None when `parent` is no control.
pub(crate) fn window_in(parent: HWND, name: &str, title: &str, size: (i32, i32)) -> Option<(HWND, HWND)> {
    let window = window_of(parent);
    if window == 0 {
        return None;
    }
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        // the control it fills: a window's inside is the window (0); a held form's inside, or the held form, is
        // what holds that one
        let mut host = parent.0;
        for _ in 0..64 {
            match w.ctls.get((host as usize).wrapping_sub(1)) {
                Some(c) if c.kind == "area" && c.inner != 0 => host = c.inner,
                Some(c) if c.kind == "inner" => host = c.host,
                Some(c) if c.kind == "area" || c.kind == "form" => host = 0,
                _ => break,
            }
            if host == 0 {
                break;
            }
        }
        let host_ctl = w.ctls.get((host as usize).wrapping_sub(1)).filter(|_| host != 0);
        let lies_in = host_ctl.map_or(0, |c| c.inner);
        let base = host_ctl.map_or_else(|| name.to_string(), |c| c.id.clone());
        // its own name, not another held form's of this window
        let taken = |w: &World, id: &str| w.ctls.iter().any(|c| c.window == window && c.kind == "inner" && c.id == id);
        let mut scope = format!("{base}/");
        let mut k = 2;
        while taken(&w, &scope) {
            scope = format!("{base}#{k}/");
            k += 1;
        }
        let place = Place { x: 0, y: 0, w: size.0, h: size.1, anchor: "", dock: "none", within: size, phone: "read" };
        let mut me = Ctl::new(window, "inner", &scope, "", title, place);
        me.inner = lies_in;
        me.host = host;
        let hwnd = alloc(&mut w, me);
        let mut inside = Ctl::new(window, "area", &scope, "", "", place);
        inside.inner = hwnd.0;
        let area = alloc(&mut w, inside);
        w.results.remove(&hwnd.0);
        w.rebuild.insert(window);
        w.at = window;
        w.making = hwnd.0;
        Some((hwnd, area))
    })
}

/// The toolbar of `window` made `h` tall (its bands in more rows, or fewer): the controls docked under it move,
/// the window's form made again once its method has run.
pub(crate) fn set_toolbar_height(window: HWND, h: i32) {
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let mut changed = false;
        for c in w.ctls.iter_mut().filter(|c| c.window == window.0 && c.kind == "toolbar") {
            if c.place.h != h {
                c.place.h = h;
                changed = true;
            }
        }
        if changed {
            w.rebuild.insert(window.0);
        }
    });
}

/// `window`'s form made again once the program's method has run (its toolbar's buttons changed).
pub(crate) fn rebuild(window: HWND) {
    WORLD.with(|w| w.borrow_mut().rebuild.insert(window.0));
}

/// Whether `h` is a form held in another's control ([`window_in`]).
pub(crate) fn is_held(h: HWND) -> bool {
    WORLD.with(|w| w.borrow().ctls.get((h.0 as usize).wrapping_sub(1)).is_some_and(|c| c.kind == "inner"))
}

/// `id` (a control's id as its form names it) as control `h`'s window knows it: under the name of the held form
/// `h` lies in (`panel/text`), or as it is.
pub(crate) fn scoped(h: HWND, id: &str) -> String {
    WORLD.with(|w| {
        let w = w.borrow();
        match w.ctls.get((h.0 as usize).wrapping_sub(1)).map(|c| c.inner).filter(|i| *i != 0).and_then(|i| w.ctls.get(i as usize - 1)) {
            Some(inner) if !id.starts_with(&inner.id) => format!("{}{id}", inner.id),
            _ => id.to_string(),
        }
    })
}

/// What a held form's program keeps (its controls and code) while it is there: let go when it closes or its
/// window does.
pub fn keep_in(hwnd: HWND, keep: Box<dyn std::any::Any>) {
    let window = window_of(hwnd);
    let old = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        w.making = 0;
        w.held.insert(hwnd.0, (window, keep))
    });
    drop(old);
}

/// Tells the form holding `hwnd` (a held form) that it changed: the holding panel's `change` runs - a
/// UserControl raising its own event, as on Windows.
pub fn notify_parent(hwnd: HWND) {
    let host = WORLD.with(|w| w.borrow().ctls.get((hwnd.0 as usize).wrapping_sub(1)).filter(|c| c.kind == "inner").map(|c| c.host));
    if let Some(host) = host.filter(|h| *h != 0) {
        fire(HWND(host), "change");
    }
}

/// Held form `hwnd` taken out of the window holding it (closed): its controls, and the forms held in them, let
/// go - their slots, methods, timers, what they show - and its program with them. The window draws without it.
pub(crate) fn forget_inner(hwnd: HWND) {
    let (ids, kept, window) = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let Some(window) = w.ctls.get((hwnd.0 as usize).wrapping_sub(1)).filter(|c| c.kind == "inner").map(|c| c.window) else {
            return (Vec::new(), Vec::new(), 0);
        };
        // it and the held forms inside it, nested
        let mut forms = vec![hwnd.0];
        let mut k = 0;
        while k < forms.len() {
            let f = forms[k];
            forms.extend((0..w.ctls.len()).filter(|i| w.ctls[*i].kind == "inner" && w.ctls[*i].inner == f).map(|i| i as u32 + 1));
            k += 1;
        }
        let set: HashSet<u32> = forms.iter().copied().collect();
        let mine: Vec<u32> = (0..w.ctls.len()).filter(|i| set.contains(&(*i as u32 + 1)) || (set.contains(&w.ctls[*i].inner) && !w.ctls[*i].kind.is_empty())).map(|i| i as u32 + 1).collect();
        let ids: Vec<(String, u32)> = mine.iter().map(|h| (w.ctls[*h as usize - 1].id.clone(), *h)).collect();
        for h in &mine {
            w.ctls[*h as usize - 1] = Ctl::new(0, "", "", "", "", Place { x: 0, y: 0, w: 0, h: 0, anchor: "", dock: "none", within: (0, 0), phone: "read" });
        }
        w.free.extend(mine.iter().rev());
        let hs: HashSet<u32> = mine.iter().copied().collect();
        w.handlers.retain(|(h, _), _| !hs.contains(h));
        w.later.retain(|(h, _)| !hs.contains(h));
        w.repaint.retain(|h| !hs.contains(h));
        // the timers its code made
        for t in w.timers.iter_mut().filter(|t| set.contains(&t.inner)) {
            t.running = false;
            t.tick = None;
            t.freed = true;
        }
        w.results.retain(|h, _| !hs.contains(h));
        w.button_results.retain(|h, _| !hs.contains(h));
        let kept: Vec<Box<dyn std::any::Any>> = forms.iter().filter_map(|f| w.held.remove(f)).map(|(_, k)| k).collect();
        w.rebuild.insert(window);
        (ids, kept, window)
    });
    if window == 0 {
        return;
    }
    for (_, h) in &ids {
        crate::os::invoke::gone(HWND(*h));
        crate::os::grid::forget(HWND(*h));
        crate::os::tree::forget(HWND(*h));
    }
    // what they showed: nothing of them left in the window's state
    set_at(window);
    with_live(|l| {
        for (id, _) in &ids {
            l.forget(id);
        }
        if l.focus.as_deref().is_some_and(|f| ids.iter().any(|(id, _)| id == f)) {
            l.focus = None;
        }
    });
    drop(kept);
}

/// Button `h`'s DialogResult: clicked, after its method, its window closes with this answer (WinForms'
/// Button.DialogResult).
pub fn set_dialog_result(h: HWND, r: DialogResult) {
    WORLD.with(|w| {
        w.borrow_mut().button_results.insert(h.0, r);
    });
}

/// The window's AcceptButton (Enter) and CancelButton (Escape): pressed where nothing else takes the key,
/// clicked as by the mouse (as Phai's Windows forms do).
pub fn set_default_buttons(hwnd: HWND, accept: Option<HWND>, cancel: Option<HWND>) {
    let window = window_of(hwnd);
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        w.defaults.insert(window, (accept.map(|h| h.0), cancel.map(|h| h.0)));
    });
}

/// A narrow screen stacks a web page's controls; a window here keeps the form's places.
pub fn stack_when_narrow(_area: HWND) {}

/// A control of `kind` in the window whose inside is `area`, at `p`.
pub fn control(area: HWND, kind: &str, id: &str, class: &str, text: &str, p: Place) -> HWND {
    let window = window_of(area);
    // in a held form: its id under the held form's name, the control its own ([`window_in`])
    let id = &scoped(area, id);
    let h = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        w.at = window;
        let inner = w.ctls.get((area.0 as usize).wrapping_sub(1)).map_or(0, |c| c.inner);
        let mut c = Ctl::new(window, kind, id, class, text, p);
        c.inner = inner;
        if inner != 0 {
            // a window shown already makes its form again ([`World::rebuild`])
            w.rebuild.insert(window);
        }
        alloc(&mut w, c)
    });
    with_live(|l| match kind {
        "edit" | "textarea" | "richtext" | "masked" | "number" => {
            l.edits.insert(id.to_string(), phai_surface::Edit::new(text));
        }
        "listbox" | "checkedlist" => {
            l.lists.insert(id.to_string(), phai_surface::List::new(Vec::new()));
        }
        "combo" => {
            l.combos.entry(id.to_string()).or_default();
            l.set_text(id, text);
        }
        "grid" | "list" => {}
        // a web page: what it says on Linux, where none is shown yet
        "browser" => l.set_text(id, crate::text::t(crate::os::ctl::NO_PAGE)),
        _ => l.set_text(id, text),
    });
    // a ListView is a grid that cannot be changed
    if kind == "grid" || kind == "list" {
        crate::os::grid::made(h);
    }
    if kind == "tree" {
        crate::os::tree::made(h);
    }
    h
}

/// A split container's way (`vertical`: side by side), its bar's place as designed, and the controls (their
/// ids) in its first pane and its second.
pub fn set_split(h: HWND, vertical: bool, distance: i32, first: &[&str], second: &[&str]) {
    let Some((_, id)) = ctl_of(h) else { return };
    // the ids its form gives, as its window knows them (in a held form: under its name)
    let (first, second): (Vec<String>, Vec<String>) = (first.iter().map(|s| scoped(h, s)).collect(), second.iter().map(|s| scoped(h, s)).collect());
    with_live(|l| {
        let s = phai_surface::split::Split { vertical, distance, designed: distance, first, second, collapsed: 0, keep: None };
        l.splits.insert(id, s);
    });
}

/// A grid's columns: a heading and a width each (its rows gone).
pub fn set_columns(h: HWND, columns: &[(&str, i32)]) {
    if ctl_of(h).is_some_and(|c| c.0 == "grid" || c.0 == "list") {
        crate::os::grid::set_columns(h, columns);
    }
}

/// A list's or combo's lines.
pub fn set_items(h: HWND, items: &[&str]) {
    let Some((kind, id)) = ctl_of(h) else { return };
    with_live(|l| {
        if kind == "combo" {
            l.set_items(&id, items.iter().map(|s| s.to_string()).collect());
        } else {
            l.lists.insert(id.clone(), phai_surface::List::new(rows(items)));
        }
    });
}

/// Rows of a list from its lines.
pub(crate) fn rows(items: &[&str]) -> Vec<phai_surface::Row> {
    items.iter().enumerate().map(|(i, s)| phai_surface::Row::new(i.to_string(), *s)).collect()
}

/// The hint a text box shows while it is empty (PlaceholderText).
pub fn set_placeholder(h: HWND, hint: &str) {
    with_ctl(h, |c| c.hint = hint.to_string());
}

/// Many lines chosen at once: Ctrl and Shift choose more in every list here.
pub fn set_multi(_h: HWND) {}

/// A text box whose letters are dots.
pub fn set_password(h: HWND) {
    with_ctl(h, |c| c.class = format!("{} password", c.class).trim().to_string());
}

/// A round choice of group `group` in form `window`: choosing it takes the choice from the others.
pub fn set_radio_group(h: HWND, window: &str, group: i32) {
    with_ctl(h, |c| c.group = Some((window.to_string(), group)));
}

/// A check box or round choice on or off (the others of its group off).
pub fn set_checked(h: HWND, on: bool) {
    let Some((_, id)) = ctl_of(h) else { return };
    let others: Vec<String> = if on { group_of(h).into_iter().filter(|o| *o != id).collect() } else { Vec::new() };
    with_live(|l| {
        if on {
            l.checked.insert(id.clone());
        } else {
            l.checked.remove(&id);
        }
        for o in &others {
            l.checked.remove(o);
        }
    });
}

/// The ids of the round choices in `h`'s group (none when it has no group).
pub(crate) fn group_of(h: HWND) -> Vec<String> {
    WORLD.with(|w| {
        let w = w.borrow();
        let Some(c) = w.ctls.get((h.0 as usize).wrapping_sub(1)) else { return Vec::new() };
        let Some(g) = c.group.clone() else { return Vec::new() };
        let (window, inner) = (c.window, c.inner);
        // two of one held form in a window (the same form's name): each its own group
        w.ctls.iter().filter(|c| c.window == window && c.inner == inner && c.group.as_ref() == Some(&g)).map(|c| c.id.clone()).collect()
    })
}

/// A progress bar's or slider's range.
pub fn set_range(h: HWND, min: i32, max: i32) {
    with_ctl(h, |c| c.range = (min, max.max(min)));
}

/// A tab control's tabs (phai-surface's tabs of class `pages`): the first shown; the controls on each
/// page ([`set_page`]) show while its tab is shown.
pub fn set_tabs(h: HWND, _area: HWND, tabs: &[&str]) {
    let Some((_, id)) = ctl_of(h) else { return };
    with_live(|l| {
        l.tabs.insert(id, phai_surface::Tabs { names: tabs.iter().map(|s| s.to_string()).collect(), shown: 0, ..Default::default() });
    });
    show_pages();
}

/// A tab control's tabs' words again (another language), the page shown kept.
pub fn set_tab_names(h: HWND, tabs: &[&str]) {
    let Some((_, id)) = ctl_of(h) else { return };
    with_live(|l| {
        if let Some(t) = l.tabs.get_mut(&id) {
            for (name, words) in t.names.iter_mut().zip(tabs) {
                *name = words.to_string();
            }
        }
    });
}

/// Page `page` of tab control `tabs` shown, as a click on its tab: the controls of the other pages hidden.
/// False when there is no such tab control or page.
pub(crate) fn select_page(tabs: &str, page: usize) -> bool {
    let ok = with_live(|l| match l.tabs.get_mut(tabs) {
        Some(t) if page < t.names.len() => {
            t.shown = page;
            true
        }
        _ => false,
    });
    if ok {
        show_pages();
    }
    ok
}

/// Each control hidden or shown as the program and the pages shown say: hidden by the program, or on a
/// page not shown (or on a tab control that is itself hidden or on a page not shown).
pub(crate) fn show_pages() {
    crate::os::host::fetch(at());
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let window = w.at;
        let World { ctls, lives, .. } = &mut *w;
        if ctls.iter().all(|c| c.window != window || c.page.is_none()) {
            return;
        }
        let live = lives.entry(window).or_default();
        let at: HashMap<&str, usize> = ctls.iter().enumerate().filter(|(_, c)| c.window == window && c.kind != "area").map(|(i, c)| (c.id.as_str(), i)).collect();
        // a page within a page within... a few deep; a tab control on its own page (a form gone wrong) stops
        let off = |c: &Ctl| {
            let mut c = c;
            for _ in 0..8 {
                if c.code_hidden {
                    return true;
                }
                let Some((tabs, page)) = &c.page else { return false };
                if live.tabs.get(tabs).map_or(0, |t| t.shown) != *page {
                    return true;
                }
                match at.get(tabs.as_str()) {
                    Some(i) => c = &ctls[*i],
                    None => return false,
                }
            }
            false
        };
        let hide: Vec<(String, bool)> = ctls.iter().filter(|c| c.window == window && c.kind != "area").map(|c| (c.id.clone(), off(c))).collect();
        for (id, off) in hide {
            if off {
                live.hidden.insert(id);
            } else {
                live.hidden.remove(&id);
            }
        }
    });
}

/// Control `h` shown or hidden by the program (Visible); on a page not shown it stays hidden until its
/// page is.
pub(crate) fn set_visible(h: HWND, on: bool) {
    let Some(paged) = with_ctl(h, |c| {
        c.code_hidden = !on;
        c.page.is_some() || c.kind == "tabs"
    }) else {
        return;
    };
    if paged {
        show_pages();
    } else {
        let Some((_, id)) = ctl_of(h) else { return };
        with_live(|l| {
            if on {
                l.hidden.remove(&id);
            } else {
                l.hidden.insert(id);
            }
        });
    }
}

/// Control `h`'s own font, as the form gives it: its size in points (0: the form's) and whether it is bold.
pub fn set_font(h: HWND, size_pt: i32, bold: bool) {
    with_ctl(h, |c| {
        c.font_size = size_pt.clamp(0, 200);
        c.bold = bold;
    });
}

/// Runs `f` when a link (LinkLabel) is clicked - its `click`, as Windows' NM_CLICK.
pub fn on_link(h: HWND, f: impl FnMut() + 'static) {
    on(h, "click", f)
}

/// Runs `f` when control `h` has `event`: `click` (a button, a check box, a round choice), `change`
/// (a combo's or a list's choice, a check box turned), `input` (words typed in a text box).
pub fn on(h: HWND, event: &str, f: impl FnMut() + 'static) {
    WORLD.with(|w| {
        w.borrow_mut().handlers.insert((h.0, event.to_string()), Some(Box::new(f)));
    });
}

thread_local! {
    /// The key being told to a control's KeyDown ([`key_down`]): its code, Ctrl, Shift, Alt; and whether the
    /// program's method kept it from the control (`e.set_handled()`).
    static KEY_NOW: std::cell::Cell<Option<(u16, bool, bool, bool)>> = const { std::cell::Cell::new(None) };
    static KEY_KEPT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with each key pressed while control `h` has the keyboard - its KeyDown, as on Windows: `e.key` is
/// Windows' code for it (0x26 Up, 0x0D Enter, 0x41 A), `e.set_handled()` keeps it from the control (an arrow in a
/// search box that moves the choice in the list under it, not the caret); `keyup` when it is let go. For a window's
/// own handle: the form's KeyDown and KeyUp ([`set_key_preview`]).
pub fn on_key(h: HWND, event: &str, mut f: impl FnMut(&crate::os::events::KeyEventArgs) + 'static) {
    if !matches!(event, "keydown" | "keyup") {
        return;
    }
    on(h, event, move || {
        // told only by [`key_down`]: a key the program raised itself has no key
        let Some((key, ctrl, shift, alt)) = KEY_NOW.with(|k| k.get()) else { return };
        let a = crate::os::events::KeyEventArgs { key, ctrl, shift, alt, ..Default::default() };
        f(&a);
        if a.handled() {
            KEY_KEPT.with(|k| k.set(true));
        }
    });
}

/// A key pressed while `h` has the keyboard: its KeyDown run, if it has one. (whether it has one, whether the
/// program kept the key from the control).
pub(crate) fn key_down(h: HWND, key: u16, ctrl: bool, shift: bool, alt: bool) -> (bool, bool) {
    key_event(h, "keydown", key, ctrl, shift, alt)
}

/// [`key_down`], or a key let go (`keyup`).
pub(crate) fn key_event(h: HWND, event: &str, key: u16, ctrl: bool, shift: bool, alt: bool) -> (bool, bool) {
    if key == 0 || !has_handler(h, event) {
        return (false, false);
    }
    KEY_NOW.with(|k| k.set(Some((key, ctrl, shift, alt))));
    KEY_KEPT.with(|k| k.set(false));
    // at once, not after another method: what it answers decides whether the control has the key
    run_handler(h, event);
    KEY_NOW.with(|k| k.set(None));
    (true, KEY_KEPT.with(|k| k.replace(false)))
}

/// Whether the program hears `event` of `h`.
pub(crate) fn has_handler(h: HWND, event: &str) -> bool {
    WORLD.with(|w| w.borrow().handlers.contains_key(&(h.0, event.to_string())))
}

/// Runs what `h` does on `event` now, not after another method: what it was told with is there only now.
pub(crate) fn run_handler(h: HWND, event: &str) {
    run_program(|| run_one(&(h.0, event.to_string())));
}

/// Runs `f` with each `event` of the mouse on control `h` - MouseDown, MouseUp, MouseMove (`mousedown`...), its
/// place from the control's top left. A button held, the moves and its letting go are the control's wherever the
/// pointer is, as Windows' Capture.
pub fn on_mouse(h: HWND, event: &str, f: impl FnMut(&crate::os::events::MouseEventArgs) + 'static) {
    crate::os::input::on_mouse(h, event, f);
    heard_anew(h);
}

/// Runs `f` as the wheel turns over control `h` - MouseWheel: `e.delta` 120 a notch, away from the person more
/// than 0, a touchpad's small turns as they are.
pub fn on_wheel(h: HWND, f: impl FnMut(&crate::os::events::MouseEventArgs) + 'static) {
    crate::os::input::on_mouse(h, "wheel", f);
    heard_anew(h);
}

/// Runs `f` with each letter typed in window `h` - its form's KeyPress: in the language typed in. Not for a key
/// its KeyDown kept (`e.set_handled()`), nor with Ctrl or Alt held.
pub fn on_key_press(h: HWND, f: impl FnMut(&crate::os::events::KeyPressEventArgs) + 'static) {
    crate::os::input::on_key_press(h, f);
    heard_anew(h);
}

/// The form hears KeyDown, KeyUp and KeyPress before the control with the keyboard does - KeyPreview. Off, it
/// hears them while no control has it.
pub fn set_key_preview(h: HWND, on: bool) {
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        if on {
            w.key_preview.insert(h.0);
        } else {
            w.key_preview.remove(&h.0);
        }
    });
}

/// Runs `f` once window `h` has closed - FormClosed: what its controls show can still be read.
pub fn on_closed(h: HWND, f: impl FnMut() + 'static) {
    on(h, "closed", f);
}

/// Window `win` has closed: its FormClosed, once.
pub(crate) fn closed(win: u32) {
    if has_handler(HWND(win), "closed") {
        run_handler(HWND(win), "closed");
        WORLD.with(|w| w.borrow_mut().handlers.remove(&(win, "closed".to_string())));
    }
}

/// What the program hears in `h`'s window changed while it may be shown: its form is made again, with it.
fn heard_anew(h: HWND) {
    let win = window_of(h);
    WORLD.with(|w| w.borrow_mut().rebuild.insert(win));
}

/// Control `h`'s Paint is to run: after the program's method that asks, once.
pub(crate) fn repaint(h: HWND) {
    if has_handler(h, "paint") {
        WORLD.with(|w| w.borrow_mut().repaint.insert(h.0));
    }
}

/// The window over the whole of its screen, with no frame and no menu bar - or back as it was, as on Windows.
pub fn set_full_screen(hwnd: HWND, on: bool) {
    let win = window_of(hwnd);
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let changed = if on { win != 0 && w.full.insert(win) } else { w.full.remove(&win) };
        if changed {
            // its bar goes and comes back
            w.rebuild.insert(win);
        }
    });
}

/// Whether the window is in full screen ([`set_full_screen`]).
pub fn is_full_screen(hwnd: HWND) -> bool {
    let win = window_of(hwnd);
    WORLD.with(|w| w.borrow().full.contains(&win))
}

/// Runs what `h` does on `event`, if anything. Raised by the program's own code while one of its methods
/// runs (a tab chosen by `select_tab` in a button's method), it runs once that method is done: the
/// program's methods never run inside one another, as each borrows the program.
pub(crate) fn fire(h: HWND, event: &str) -> bool {
    let key = (h.0, event.to_string());
    let queued = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        if !w.handlers.contains_key(&key) {
            return None;
        }
        if w.firing {
            // a few hundred waiting is a program raising events from its own events without end: no more
            if w.later.len() < LATER_MOST {
                w.later.push(key.clone());
            }
            return Some(true);
        }
        Some(false)
    });
    match queued {
        None => false,
        Some(true) => true,
        Some(false) => {
            run_program(|| run_one(&key));
            true
        }
    }
}

/// Runs `f`, the program's code (a method, a menu's item chosen), then the events it raised itself, in
/// order. Inside another, `f` runs at once (nothing waits on it).
pub(crate) fn run_program(f: impl FnOnce()) {
    if WORLD.with(|w| std::mem::replace(&mut w.borrow_mut().firing, true)) {
        f();
        return;
    }
    // a method that panics leaves nothing half-done here: the next event runs as usual
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            WORLD.with(|w| {
                if let Ok(mut w) = w.try_borrow_mut() {
                    w.firing = false;
                    w.later.clear();
                }
            });
        }
    }
    let _done = Done;
    f();
    // what the method raised, in order; what those raise too, up to a bound
    for _ in 0..LATER_MOST {
        let Some(next) = WORLD.with(|w| {
            let mut w = w.borrow_mut();
            (!w.later.is_empty()).then(|| w.later.remove(0))
        }) else {
            break;
        };
        run_one(&next);
    }
}

/// The most events raised by the program's own code that wait for its method to end ([`fire`]).
const LATER_MOST: usize = 256;

fn run_one(key: &(u32, String)) {
    let Some(mut f) = WORLD.with(|w| w.borrow_mut().handlers.get_mut(key).and_then(Option::take)) else { return };
    f();
    WORLD.with(|w| {
        if let Some(slot) = w.borrow_mut().handlers.get_mut(key) {
            if slot.is_none() {
                *slot = Some(f);
            }
        }
    });
}

/// Runs `f` once the window is on the screen (Shown).
pub fn after_shown(f: impl FnOnce() + 'static) {
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let at = w.at;
        w.after_shown.push((at, Box::new(f)));
    });
}

thread_local! {
    /// The program's clock held at a moment ([`hold_clock`]): a picture's wait, its timers ticking at the moments
    /// the program's time reaches, not at those the machine's clock happens to give.
    static HELD: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// The program's time: the machine's clock, or the moment a picture's wait holds it at ([`hold_clock`]). Timers
/// fall due by it.
pub(crate) fn now() -> std::time::Instant {
    HELD.with(|h| h.get()).unwrap_or_else(std::time::Instant::now)
}

/// Holds the program's clock at `at` (None: the machine's again).
pub(crate) fn hold_clock(at: Option<std::time::Instant>) {
    HELD.with(|h| h.set(at));
}

/// A timer that calls `f` every `ms` milliseconds while it runs.
pub fn timer(ms: u32, on: bool, f: impl FnMut() + 'static) -> crate::os::ctl::Timer {
    let t = WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let (window, inner) = (w.at, w.making);
        let t = TimerState { window, ms: ms.max(1), running: false, next: now(), tick: Some(Box::new(f)), inner, freed: false };
        // a slot a closed window or held form let go, else a new one: windows opened and closed again and
        // again make no more
        match w.timers.iter().position(|t| t.freed) {
            Some(i) => {
                w.timers[i] = t;
                crate::os::ctl::Timer(i)
            }
            None => {
                w.timers.push(t);
                crate::os::ctl::Timer(w.timers.len() - 1)
            }
        }
    });
    if on {
        t.start();
    }
    t
}

/// Closes window `root` (or the window a control `root` is in): the main window closing ends the program.
pub fn close(root: HWND) {
    // a held form: taken out of the window holding it, the window going on
    if is_held(root) {
        forget_inner(root);
        return;
    }
    // work other threads hand it from now on is refused
    crate::os::invoke::gone(root);
    let window = window_of(root);
    WORLD.with(|w| w.borrow_mut().quitting.insert(window));
}

/// The key in `live.text` of the window's title when the program has changed it ([`set_title`]).
pub(crate) const TITLE: &str = "__title";

/// Sets the window's answer and closes it - a button with a DialogResult, clicked (as on Windows). The main
/// window closing ends the program.
pub fn close_with(hwnd: HWND, r: DialogResult) {
    let window = window_of(hwnd);
    WORLD.with(|w| {
        w.borrow_mut().results.insert(window, r);
    });
    close(hwnd);
}

/// The answer window `hwnd` gave ([`close_with`]), or `Cancel` when it closed any other way, as on Windows.
pub fn take_result(hwnd: HWND) -> DialogResult {
    WORLD.with(|w| w.borrow_mut().results.remove(&hwnd.0)).unwrap_or(DialogResult::Cancel)
}

/// The words in the window's title bar: what the program set last, else the form's.
pub fn title(hwnd: HWND) -> String {
    let Some(form) = with_ctl(hwnd, |c| c.text.clone()) else { return String::new() };
    // a held form has no title bar: its title is its own (the window's is not changed by it)
    if is_held(hwnd) {
        return form;
    }
    with_live(|l| l.text.get(TITLE).cloned()).unwrap_or(form)
}

/// BackColor and ForeColor of one control alone, as on Windows: CSS colours, words that are not one left out.
pub fn set_colors(hwnd: HWND, background: Option<&str>, color: Option<&str>) {
    let css = |c: Option<&str>| c.filter(|c| phai_theme::parse_color(c).is_some()).unwrap_or("").to_string();
    set_own_decl(hwnd, "background", &css(background));
    set_own_decl(hwnd, "color", &css(color));
}

/// Changes the words in the window's title bar.
pub fn set_title(hwnd: HWND, s: &str) {
    if is_held(hwnd) {
        with_ctl(hwnd, |c| c.text = s.to_string());
        return;
    }
    if with_ctl(hwnd, |_| ()).is_some() {
        with_live(|l| l.set_text(TITLE, s));
    }
}

/// Shows window `hwnd` (made by its form's `make`) beside `owner` and returns at once - WinForms' `Show()`:
/// a window of its own, its controls its own (the same ids as another window's are other controls). `keep` (its
/// form's program and controls) is kept while it is open and let go when it closes.
pub fn show(owner: HWND, hwnd: HWND, keep: Box<dyn std::any::Any>) {
    crate::os::host::open(owner, hwnd, false, Some(keep));
}

/// Shows window `hwnd` over `owner` and waits until it closes, `owner` (and the program's other windows) taking
/// no clicks or keys meanwhile - WinForms' `ShowDialog()`: the program's code here waits as it does for a
/// message box, the windows going on. The answer of the button that closed it ([`close_with`]), or `Cancel`.
pub fn show_dialog(owner: HWND, hwnd: HWND) -> DialogResult {
    crate::os::host::open(owner, hwnd, true, None);
    take_result(hwnd)
}

/// A window that cannot be shown on Linux yet (Phai DB Studio's diagram, drawn with Windows' painter): the person
/// is told so in words, and the program's code goes on as after Cancel.
pub fn second_window(title: &str) {
    message_box(HWND(0), &crate::text::tf("\"{0}\" is not on Linux yet.", &[&title]), title, MessageBoxButtons::Ok, MessageBoxIcon::Information);
}

/// The main window is to close, and with it the program ([`crate::os::app::exit_app`]).
pub(crate) fn quit() {
    // every window: with `shutdown_on_last_window` the main one's closing alone would not end it
    for win in crate::os::host::open_windows() {
        WORLD.with(|w| w.borrow_mut().quitting.insert(win));
    }
}

/// The words of a message box's buttons, and what each answers: the last is the main one.
pub(crate) fn answers(buttons: MessageBoxButtons) -> Vec<(DialogResult, &'static str)> {
    use DialogResult as D;
    match buttons {
        MessageBoxButtons::Ok => vec![(D::Ok, "OK")],
        MessageBoxButtons::OkCancel => vec![(D::Cancel, "Cancel"), (D::Ok, "OK")],
        MessageBoxButtons::YesNo => vec![(D::No, "No"), (D::Yes, "Yes")],
        MessageBoxButtons::YesNoCancel => vec![(D::Cancel, "Cancel"), (D::No, "No"), (D::Yes, "Yes")],
        MessageBoxButtons::RetryCancel => vec![(D::Cancel, "Cancel"), (D::Retry, "Retry")],
        MessageBoxButtons::AbortRetryIgnore => vec![(D::Ignore, "Ignore"), (D::Retry, "Retry"), (D::Abort, "Abort")],
    }
}

/// A notice or a question over the window (phai-surface's dialog), answered as on Windows: the program's
/// code waits for the button pressed (Escape and the dialog's × are its Cancel, No or Ignore), the window
/// going on meanwhile. Where it cannot wait (a test's window run on the program's own thread, before the
/// window is shown) it is shown and answers at once: `Ok` for OK alone, else `None`.
pub fn message_box<O>(_owner: O, text: &str, caption: &str, buttons: MessageBoxButtons, _icon: MessageBoxIcon) -> DialogResult {
    let list = answers(buttons);
    let cancel = list.iter().position(|(r, _)| matches!(r, DialogResult::Cancel | DialogResult::No | DialogResult::Ignore)).or(Some(0));
    let d = phai_surface::Dialog {
        title: caption.to_string(),
        message: text.to_string(),
        buttons: list.iter().map(|(r, w)| (format!("{r:?}"), crate::text::t(w).to_string())).collect(),
        cancel,
        ..Default::default()
    };
    if let Some((id, _)) = crate::os::host::wait_for_answer(d.clone()) {
        return list.iter().find(|(r, _)| format!("{r:?}") == id).map_or(DialogResult::Cancel, |(r, _)| *r);
    }
    with_live(|l| l.dialog = Some(d));
    if buttons == MessageBoxButtons::Ok {
        DialogResult::Ok
    } else {
        DialogResult::None
    }
}

/// Words asked for - VB's InputBox: a line to type in under `prompt`, `default` in it, OK and Cancel. The
/// words typed, or `None` when cancelled (Escape, ×) or where the program cannot wait (as [`message_box`]).
pub fn input_box(prompt: &str, default: &str) -> Option<String> {
    // what it holds chosen, so typing replaces it, as Windows' InputBox
    let mut line = phai_surface::Edit::new(default);
    line.anchor = Some(0);
    line.caret = line.text.len();
    let d = phai_surface::Dialog {
        message: prompt.to_string(),
        input: Some(line),
        buttons: vec![("cancel".into(), crate::text::t("Cancel").to_string()), ("ok".into(), crate::text::t("OK").to_string())],
        cancel: Some(0),
        ..Default::default()
    };
    let (id, d) = crate::os::host::wait_for_answer(d)?;
    (id == "ok").then(|| d.input.map(|e| e.text).unwrap_or_default())
}

/// The form's pages: a control on page `page` of tab control `tabs` (its id), shown while that page is.
pub fn set_page(h: HWND, tabs: &str, page: usize) {
    let tabs = &scoped(h, tabs);
    let Some(id) = with_ctl(h, |c| {
        c.page = Some((tabs.to_string(), page));
        c.id.clone()
    }) else {
        return;
    };
    // as the form is made, each control is looked at once (the tab control may come later: page 0 first)
    with_live(|l| {
        if l.tabs.get(tabs).map_or(0, |t| t.shown) != page {
            l.hidden.insert(id);
        }
    });
}

/// Runs the window made last until it closes - phai-app's window, on Phai Desktop a Wayland
/// client; on Windows a window of its own.
pub fn run() {
    crate::os::host::run();
}
