//! The pointer and the keyboard: what the desktop says (a pointer over a top window, buttons, keys,
//! modifiers) made into X's events, sent to the window under the pointer or with the focus, or to
//! who holds a grab. Passive grabs (a key or a button asked for beforehand), grabs that hold events
//! back until allowed, entering and leaving, focus, and keys that repeat.
//!
//! The pointer is only known while it is over an X window: Wayland tells no more, so nothing of what
//! is done in other programs reaches an X one.

use crate::cursor::Cursor;
use crate::server::*;
use crate::window::mask;
use crate::wire::*;
use std::collections::VecDeque;
use std::rc::Rc;

/// Events held back by a grab, at most.
const MOST_HELD: usize = 1024;
/// Passive grabs on one window.
const MOST_PASSIVE: usize = 2048;

/// What the desktop said.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Said {
    /// Over top window `0`, at this place from its outer corner.
    Over(u32, i32, i32),
    Left,
    Button(u8, bool),
    /// An X key code; whether it is the server's own repeat.
    Key(u8, bool, bool),
}

/// A key or a button asked for beforehand.
#[derive(Clone)]
pub struct Passive {
    pub client: usize,
    pub key: bool,
    /// 0: any.
    pub detail: u8,
    /// 0x8000: any.
    pub mods: u16,
    pub grab: Rc<Grab>,
}

#[derive(Clone, Default, Debug)]
pub struct Grab {
    pub client: usize,
    pub window: u32,
    pub owner_events: bool,
    pub mask: u32,
    pub cursor: Option<Rc<Cursor>>,
    pub time: u32,
    /// Began with a button press nobody grabbed: ends with the last button.
    pub implicit: bool,
    /// Began with this passive key (its release ends it) or button.
    pub by: Option<u8>,
    /// An XInput 2 grab, with its event mask.
    pub xi: Option<u32>,
    pub sync_own: bool,
    pub sync_other: bool,
}

pub struct Input {
    pub x: i32,
    pub y: i32,
    /// The top window under the pointer (0: none) and the window in it.
    pub top: u32,
    pub over: u32,
    pub down: u32,
    pub keys: [u8; 32],
    pub mods: u8,
    pub depressed: u8,
    pub latched: u8,
    pub locked: u8,
    pub group: u8,
    pub focus: u32,
    pub revert: u8,
    pub focus_time: u32,
    pub pointer: Option<Rc<Grab>>,
    pub keyboard: Option<Rc<Grab>>,
    pub pointer_time: u32,
    pub keyboard_time: u32,
    /// Held back: the pointer's events, the keyboard's.
    held_pointer: bool,
    held_keys: bool,
    /// Let one more event through, then hold again.
    once_pointer: bool,
    once_keys: bool,
    held: VecDeque<Said>,
    /// What set off the passive grab that holds, to be done again.
    trigger: Option<Said>,
    hinted: Option<(usize, u32)>,
    pub cursor_serial: u32,
    pub cursor_told: u32,
    /// How often a cursor's colours were changed.
    pub recolored: u32,
    pub repeat: Option<(u8, u32)>,
    /// Milliseconds before the first repeat and between them; 0: none.
    pub repeat_after: u32,
    pub repeat_every: u32,
}

impl Default for Input {
    fn default() -> Input {
        Input {
            x: 0, y: 0, top: 0, over: ROOT, down: 0, keys: [0; 32], mods: 0, depressed: 0, latched: 0, locked: 0, group: 0, focus: 1, revert: 0, focus_time: 0, pointer: None, keyboard: None, pointer_time: 0, keyboard_time: 0,
            held_pointer: false, held_keys: false, once_pointer: false, once_keys: false, held: VecDeque::new(), trigger: None, hinted: None, cursor_serial: 0, cursor_told: 0, recolored: 0, repeat: None, repeat_after: 400, repeat_every: 33,
        }
    }
}

impl Input {
    pub fn hinted_off(&mut self) {
        self.hinted = None;
    }
    /// The state events carry: modifiers, buttons 1 to 5, the keyboard's group.
    pub fn state(&self) -> u16 {
        self.mods as u16 | ((self.down & 0x1f) << 8) as u16 | (self.group as u16 & 3) << 13
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    KeyPress = 2,
    KeyRelease = 3,
    ButtonPress = 4,
    ButtonRelease = 5,
    Motion = 6,
}

/// An event of a device, before it is known whose it is.
#[derive(Clone, Copy)]
pub struct Dev {
    pub kind: Kind,
    pub detail: u8,
    pub repeat: bool,
}

impl Dev {
    fn mask(&self, down: u32) -> u32 {
        match self.kind {
            Kind::KeyPress => mask::KEY_PRESS,
            Kind::KeyRelease => mask::KEY_RELEASE,
            Kind::ButtonPress => mask::BUTTON_PRESS,
            Kind::ButtonRelease => mask::BUTTON_RELEASE,
            Kind::Motion => mask::MOTION | if down != 0 { mask::BUTTON_MOTION | (down & 0x1f) << 8 } else { 0 },
        }
    }
    fn key(&self) -> bool {
        matches!(self.kind, Kind::KeyPress | Kind::KeyRelease)
    }
}

impl Server {
    // ------------------------------------------------------------------ what the desktop says

    pub fn say(&mut self, s: Said) {
        let key = matches!(s, Said::Key(..));
        if key && self.input.held_keys || !key && self.input.held_pointer {
            // the pointer's way is told short: only its last place
            if let (Said::Over(t, ..), Some(Said::Over(u, ..))) = (s, self.input.held.back()) {
                if t == *u {
                    self.input.held.pop_back();
                }
            }
            if self.input.held.len() < MOST_HELD {
                self.input.held.push_back(s);
            }
            return;
        }
        self.done(s, 0);
    }

    /// `past`: a window whose passive grab, and those above it, are passed over (an event replayed).
    fn done(&mut self, s: Said, past: u32) {
        match s {
            Said::Over(top, x, y) => {
                let (wx, wy) = self.windows.get(&top).map_or((0, 0), |w| (w.x, w.y));
                let moved = (wx + x, wy + y) != (self.input.x, self.input.y) || top != self.input.top;
                (self.input.x, self.input.y, self.input.top) = (wx + x, wy + y, top);
                self.pointer_again();
                if moved {
                    self.xi_raw(17, 0);
                    self.device(Dev { kind: Kind::Motion, detail: 0, repeat: false }, past);
                }
            }
            Said::Left => {
                self.input.top = 0;
                self.pointer_again();
            }
            Said::Button(b, down) => {
                if b == 0 || b > 31 {
                    return;
                }
                let bit = 1 << (b - 1);
                if past == 0 && (self.input.down & bit != 0) == down {
                    return;
                }
                self.input.hinted = None;
                let kind = if down { Kind::ButtonPress } else { Kind::ButtonRelease };
                if past == 0 {
                    self.xi_raw(if down { 15 } else { 16 }, b as u32);
                }
                // the event's state is the one before it
                if down && past != 0 {
                    self.input.down &= !bit;
                }
                self.button(Dev { kind, detail: b, repeat: false }, bit, past);
            }
            Said::Key(k, down, repeat) => {
                let (i, bit) = (k as usize / 8, 1 << (k % 8));
                if past == 0 && !repeat && (self.input.keys[i] & bit != 0) == down {
                    return;
                }
                if past == 0 {
                    self.xi_raw(if down { 13 } else { 14 }, k as u32);
                }
                if down {
                    self.input.keys[i] |= bit;
                } else {
                    self.input.keys[i] &= !bit;
                }
                if !repeat {
                    self.input.repeat = (down && self.input.repeat_after > 0 && self.xkb.map.repeats(k)).then(|| (k, self.now.wrapping_add(self.input.repeat_after)));
                }
                self.input.hinted = None;
                let kind = if down { Kind::KeyPress } else { Kind::KeyRelease };
                self.key(Dev { kind, detail: k, repeat }, past);
            }
        }
    }

    /// The modifiers and the group in use, as the desktop numbers them.
    pub fn modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        let was = (self.input.depressed, self.input.latched, self.input.locked, self.input.group);
        let i = &mut self.input;
        (i.depressed, i.latched, i.locked, i.group) = (depressed as u8, latched as u8, locked as u8, group.min(3) as u8);
        i.mods = i.depressed | i.latched | i.locked;
        self.xkb_state_told(was);
    }

    /// The keyboard went to another program: every key let go, none repeats.
    pub fn keyboard_left(&mut self) {
        self.input.repeat = None;
        for k in 8..=255u8 {
            if self.input.keys[k as usize / 8] & 1 << (k % 8) != 0 {
                self.say(Said::Key(k, false, false));
            }
        }
    }

    /// Keys that repeat; when the next one is due (a time of [`Server::now`]).
    pub fn repeat(&mut self) -> Option<u32> {
        let every = self.input.repeat_every.max(1);
        for _ in 0..4 {
            let (k, at) = self.input.repeat?;
            if (self.now.wrapping_sub(at) as i32) < 0 {
                return Some(at);
            }
            // held up for long: no burst after it
            let next = if self.now.wrapping_sub(at) > 4 * every { self.now } else { at };
            self.input.repeat = Some((k, next.wrapping_add(every)));
            self.say(Said::Key(k, false, true));
            self.say(Said::Key(k, true, true));
        }
        self.input.repeat.map(|r| r.1)
    }

    /// Which window is under the pointer worked out again, the change told.
    pub fn pointer_again(&mut self) {
        let (x, y) = (self.input.x, self.input.y);
        let mut w = ROOT;
        if let Some(t) = self.windows.get(&self.input.top).filter(|t| t.seen && t.parent == ROOT && t.takes(x - t.x - t.bw, y - t.y - t.bw)) {
            w = self.input.top;
            let (mut ox, mut oy) = (t.x + t.bw, t.y + t.bw);
            while let Some(k) = self.child_at(w, x - ox, y - oy) {
                let v = &self.windows[&k];
                ox += v.x + v.bw;
                oy += v.y + v.bw;
                w = k;
            }
        }
        let was = std::mem::replace(&mut self.input.over, w);
        if was != w {
            self.input.hinted = None;
            self.crossing(was, w, 0);
        }
    }

    // ------------------------------------------------------------------ whose event it is

    fn button(&mut self, d: Dev, bit: u32, past: u32) {
        let press = d.kind == Kind::ButtonPress;
        if press && self.input.pointer.is_none() {
            // asked for beforehand: the outermost window first
            if let Some(g) = self.passive(false, d.detail, self.input.over, past) {
                self.hold_pointer(&g);
                self.input.trigger = Some(Said::Button(d.detail, true));
                self.device(d, 0);
                self.input.down |= bit;
                return;
            }
            let took = self.device(d, 0);
            self.input.down |= bit;
            if let Some((c, w, xi)) = took {
                let m = self.windows.get(&w).map_or(0, |w| w.mask_of(c));
                let g = Grab { client: c, window: w, owner_events: m & mask::OWNER_GRAB_BUTTON != 0, mask: m, time: self.now, implicit: true, xi, ..Default::default() };
                self.input.pointer = Some(Rc::new(g));
            }
            return;
        }
        if press {
            self.device(d, 0);
            self.input.down |= bit;
            return;
        }
        self.device(d, 0);
        self.input.down &= !bit;
        if self.input.down == 0 && self.input.pointer.as_ref().is_some_and(|g| g.implicit || g.by.is_some()) {
            self.let_pointer_go();
        }
    }

    fn key(&mut self, d: Dev, past: u32) {
        if d.kind == Kind::KeyPress && self.input.keyboard.is_none() {
            let f = self.input.focus;
            let from = if f <= 1 || self.inside(self.input.over, f) { self.input.over } else { f };
            if f != 0 {
                if let Some(g) = self.passive(true, d.detail, from, past) {
                    self.hold_keyboard(&g);
                    self.input.trigger = Some(Said::Key(d.detail, true, d.repeat));
                }
            }
        }
        self.device(d, 0);
        if d.kind == Kind::KeyRelease && !d.repeat && self.input.keyboard.as_ref().is_some_and(|g| g.by == Some(d.detail)) {
            self.let_keyboard_go();
        }
    }

    /// A passive grab for this on the way from the root to `at`, but not at `past` or above it.
    fn passive(&self, key: bool, detail: u8, at: u32, past: u32) -> Option<Rc<Grab>> {
        let mut way = vec![];
        let mut w = at;
        while let Some(v) = self.windows.get(&w) {
            if w == past {
                break;
            }
            way.push(w);
            w = v.parent;
        }
        let mods = self.input.mods as u16;
        way.iter().rev().find_map(|w| self.windows[w].passive.iter().find(|p| p.key == key && (p.detail == 0 || p.detail == detail) && (p.mods == 0x8000 || p.mods == mods))).map(|p| {
            let mut g = (*p.grab).clone();
            (g.by, g.time) = (Some(detail), self.now);
            Rc::new(g)
        })
    }

    /// An event to whom it belongs; who took it, by which window, and how (an XInput 2 mask).
    fn device(&mut self, d: Dev, _past: u32) -> Option<(usize, u32, Option<u32>)> {
        let grab = if d.key() { self.input.keyboard.clone() } else { self.input.pointer.clone() };
        let (from, stop) = self.start(&d);
        let took = match &grab {
            None => self.walk(&d, from, stop, None),
            Some(g) => {
                let own = if g.owner_events { self.walk(&d, from, stop, Some(g.client)) } else { None };
                own.or_else(|| {
                    if !self.windows.contains_key(&g.window) {
                        return None;
                    }
                    match g.xi {
                        Some(m) if m & 1 << d.kind as u32 != 0 => self.xi_device(g.client, g.window, &d),
                        None if g.mask & d.mask(self.input.down) != 0 || d.key() => self.core_event(g.client, g.window, &d, g.mask),
                        _ => return None,
                    }
                    Some((g.client, g.window, g.xi))
                })
            }
        };
        // a grab that holds events back lets this one through, then holds
        if d.key() && std::mem::take(&mut self.input.once_keys) {
            self.input.held_keys = true;
        }
        if !d.key() && d.kind != Kind::Motion && std::mem::take(&mut self.input.once_pointer) {
            self.input.held_pointer = true;
        }
        took
    }

    /// Where an event looks for its window first, and where it stops.
    fn start(&self, d: &Dev) -> (u32, u32) {
        if !d.key() {
            return (self.input.over, 0);
        }
        match self.input.focus {
            0 => (0, 0),
            1 => (self.input.over, 0),
            f if self.inside(self.input.over, f) => (self.input.over, f),
            f => (f, f),
        }
    }

    fn walk(&mut self, d: &Dev, from: u32, stop: u32, only: Option<usize>) -> Option<(usize, u32, Option<u32>)> {
        let mut m = d.mask(self.input.down);
        let mut w = from;
        while w != 0 {
            let v = self.windows.get(&w)?;
            let xi: Vec<(usize, u32)> = v.xi.iter().filter(|x| x.mask & 1 << d.kind as u32 != 0 && x.pointer != d.key() && only.is_none_or(|o| o == x.client)).map(|x| (x.client, x.mask)).collect();
            let core: Vec<(usize, u32)> = v.masks.iter().filter(|k| k.1 & m != 0 && only.is_none_or(|o| o == k.0)).copied().collect();
            let (dont, parent) = (v.dont, v.parent);
            for (c, _) in &xi {
                self.xi_device(*c, w, d);
            }
            if let Some((c, k)) = xi.first() {
                return Some((*c, w, Some(*k)));
            }
            for (c, k) in &core {
                self.core_event(*c, w, d, *k);
            }
            if !core.is_empty() {
                // a press belongs to the one client that may ask for presses
                let c = core.iter().find(|k| k.1 & mask::BUTTON_PRESS != 0).unwrap_or(&core[0]).0;
                return Some((c, w, None));
            }
            if w == stop {
                break;
            }
            m &= !dont;
            if m == 0 {
                break;
            }
            w = parent;
        }
        None
    }

    /// The child of `w` the pointer is in.
    pub fn child_of(&self, w: u32) -> u32 {
        let mut k = self.input.over;
        while let Some(v) = self.windows.get(&k) {
            if v.parent == w {
                return k;
            }
            k = v.parent;
        }
        0
    }

    fn core_event(&mut self, c: usize, w: u32, d: &Dev, m: u32) {
        let mut detail = d.detail;
        if d.kind == Kind::Motion && m & mask::MOTION_HINT != 0 {
            if self.input.hinted == Some((c, w)) {
                return;
            }
            self.input.hinted = Some((c, w));
            detail = 1;
        }
        if d.kind == Kind::KeyRelease && d.repeat && self.client(c).is_some_and(|c| c.xkb.detectable) {
            return;
        }
        let (x, y) = self.at(w);
        let i = &self.input;
        let e = ev(d.kind as u8, detail).u32(self.now).u32(ROOT).u32(w).u32(self.child_of(w)).i16(i.x).i16(i.y).i16(i.x - x).i16(i.y - y).u16(i.state()).u8(1);
        self.send(c, e);
    }

    // ------------------------------------------------------------------ entering, leaving, focus

    /// The pointer went from one window to another: `mode` 0, or 1 and 2 when a grab begins and ends.
    pub fn crossing(&mut self, from: u32, to: u32, mode: u8) {
        self.path(from, to, |s, w, inside, detail| s.enter(w, inside, detail, mode));
    }

    /// Each window told on the way from `from` to `to`: left or entered, and how it lies to the others.
    fn path(&mut self, from: u32, to: u32, mut tell: impl FnMut(&mut Server, u32, bool, u8)) {
        if from == to {
            return;
        }
        let up = |s: &Server, mut w: u32, end: u32| {
            let mut v = vec![];
            while let Some(k) = s.windows.get(&w) {
                w = k.parent;
                if w == end || w == 0 {
                    break;
                }
                v.push(w);
            }
            v
        };
        if self.inside(to, from) {
            let way = up(self, to, from);
            tell(self, from, false, 2);
            way.into_iter().rev().for_each(|w| tell(self, w, true, 1));
            tell(self, to, true, 0);
        } else if self.inside(from, to) {
            let way = up(self, from, to);
            tell(self, from, false, 0);
            way.into_iter().for_each(|w| tell(self, w, false, 1));
            tell(self, to, true, 2);
        } else {
            let mut common = from;
            while common != 0 && !self.inside(to, common) {
                common = self.windows.get(&common).map_or(0, |w| w.parent);
            }
            let (a, b) = (up(self, from, common), up(self, to, common));
            tell(self, from, false, 3);
            a.into_iter().for_each(|w| tell(self, w, false, 4));
            b.into_iter().rev().for_each(|w| tell(self, w, true, 4));
            tell(self, to, true, 3);
        }
    }

    fn enter(&mut self, w: u32, inside: bool, detail: u8, mode: u8) {
        let Some(v) = self.windows.get(&w) else { return };
        let (bit, code) = if inside { (mask::ENTER, 7) } else { (mask::LEAVE, 8) };
        let grab = self.input.pointer.clone();
        let mine = |c: usize| match &grab {
            Some(g) => g.client == c && g.owner_events,
            None => true,
        };
        let mut to: Vec<usize> = v.masks.iter().filter(|m| m.1 & bit != 0 && mine(m.0)).map(|m| m.0).collect();
        let mut xi: Vec<usize> = v.xi.iter().filter(|x| x.pointer && x.mask & 1 << code != 0 && mine(x.client)).map(|x| x.client).collect();
        if let Some(g) = grab.filter(|g| g.window == w) {
            if g.xi.is_none() && g.mask & bit != 0 && !to.contains(&g.client) {
                to.push(g.client);
            }
            if g.xi.is_some_and(|m| m & 1 << code != 0) && !xi.contains(&g.client) {
                xi.push(g.client);
            }
        }
        if to.is_empty() && xi.is_empty() {
            return;
        }
        let (ox, oy) = self.at(w);
        let focus = self.input.focus == 1 || self.input.focus > 1 && self.inside(w, self.input.focus);
        let child = if detail == 2 || detail == 1 || detail == 4 { self.child_of(w) } else { 0 };
        let i = &self.input;
        let e = ev(code, detail).u32(self.now).u32(ROOT).u32(w).u32(child).i16(i.x).i16(i.y).i16(i.x - ox).i16(i.y - oy).u16(i.state()).u8(mode).u8(2 | focus as u8);
        for c in to {
            self.send(c, e.clone());
            self.keys_told(c, w);
        }
        for c in xi {
            self.xi_cross(c, w, code as u16, mode, detail, child, focus);
        }
    }

    /// KeymapNotify, for who asked, after entering or getting the focus.
    fn keys_told(&mut self, c: usize, w: u32) {
        if self.windows.get(&w).is_some_and(|v| v.mask_of(c) & mask::KEYMAP_STATE != 0) {
            let mut b = [0u8; 32];
            b.copy_from_slice(&self.input.keys);
            b[0] = 11;
            self.send_raw(c, &b);
        }
    }

    fn focus_event(&mut self, w: u32, inside: bool, detail: u8, mode: u8) {
        let Some(v) = self.windows.get(&w) else { return };
        let code = if inside { 9 } else { 10 };
        let to: Vec<usize> = v.masks.iter().filter(|m| m.1 & mask::FOCUS_CHANGE != 0).map(|m| m.0).collect();
        let xi: Vec<usize> = v.xi.iter().filter(|x| !x.pointer && x.mask & 1 << code != 0).map(|x| x.client).collect();
        for c in to {
            self.send(c, ev(code, detail).u32(w).u8(mode));
            if inside {
                self.keys_told(c, w);
            }
        }
        for c in xi {
            self.xi_cross(c, w, code as u16, mode, detail, 0, true);
        }
    }

    fn focus_path(&mut self, from: u32, to: u32, mode: u8) {
        let real = |w: u32| w > 1;
        match (real(from), real(to)) {
            (true, true) => self.path(from, to, |s, w, inside, detail| s.focus_event(w, inside, detail, mode)),
            (true, false) => {
                self.path(from, ROOT, |s, w, inside, detail| {
                    if !inside {
                        s.focus_event(w, false, if detail == 0 { 3 } else { 4 }, mode);
                    }
                });
                self.focus_event(ROOT, true, if to == 1 { 6 } else { 7 }, mode);
            }
            (false, true) => {
                self.focus_event(ROOT, false, if from == 1 { 6 } else { 7 }, mode);
                self.path(ROOT, to, |s, w, inside, detail| {
                    if inside {
                        s.focus_event(w, true, if detail == 0 { 3 } else { 4 }, mode);
                    }
                });
            }
            _ => {}
        }
    }

    pub fn set_focus(&mut self, w: u32, revert: u8, time: u32) -> R {
        if revert > 2 {
            return bad(VALUE, revert as u32);
        }
        if w > 1 && !self.win(w)?.seen {
            return bad(MATCH, w);
        }
        let t = if time == 0 { self.now } else { time };
        if (t.wrapping_sub(self.now) as i32) > 0 || (t.wrapping_sub(self.input.focus_time) as i32) < 0 {
            return Ok(());
        }
        let was = std::mem::replace(&mut self.input.focus, w);
        (self.input.revert, self.input.focus_time) = (revert, t);
        self.focus_path(was, w, if self.input.keyboard.is_some() { 3 } else { 0 });
        Ok(())
    }

    /// A window is no longer seen: grabs on it end, the focus goes where it was said to.
    pub fn hidden(&mut self, w: u32) {
        let seen = |s: &Server, w: u32| s.windows.get(&w).is_some_and(|w| w.seen);
        if self.input.pointer.as_ref().is_some_and(|g| !seen(self, g.window)) {
            self.let_pointer_go();
        }
        if self.input.keyboard.as_ref().is_some_and(|g| !seen(self, g.window)) {
            self.let_keyboard_go();
        }
        let f = self.input.focus;
        if f > 1 && !seen(self, f) {
            let mut to = match self.input.revert {
                0 => 0,
                1 => 1,
                _ => self.windows.get(&f).map_or(1, |w| w.parent),
            };
            while to > 1 && !seen(self, to) {
                to = self.windows.get(&to).map_or(1, |w| w.parent);
            }
            if self.input.revert == 2 {
                self.input.revert = 0;
            }
            self.input.focus = to;
            self.focus_path(f, to, 0);
        }
        let _ = w;
    }

    pub fn input_window_gone(&mut self, w: u32) {
        let i = &mut self.input;
        if i.over == w {
            i.over = ROOT;
        }
        if i.top == w {
            i.top = 0;
        }
        if i.hinted.is_some_and(|h| h.1 == w) {
            i.hinted = None;
        }
        if i.pointer.as_ref().is_some_and(|g| g.window == w) {
            self.let_pointer_go();
        }
        if self.input.keyboard.as_ref().is_some_and(|g| g.window == w) {
            self.let_keyboard_go();
        }
    }

    pub fn input_gone(&mut self, c: usize) {
        if self.input.pointer.as_ref().is_some_and(|g| g.client == c) {
            self.let_pointer_go();
        }
        if self.input.keyboard.as_ref().is_some_and(|g| g.client == c) {
            self.let_keyboard_go();
        }
        if self.input.hinted.is_some_and(|h| h.0 == c) {
            self.input.hinted = None;
        }
    }

    // ------------------------------------------------------------------ grabs

    fn hold_pointer(&mut self, g: &Rc<Grab>) {
        let from = self.input.pointer.as_ref().map_or(self.input.over, |g| g.window);
        self.input.pointer = Some(g.clone());
        self.input.pointer_time = g.time;
        self.input.once_pointer = g.sync_own && g.by.is_some();
        self.input.held_pointer = g.sync_own && g.by.is_none();
        self.input.held_keys |= g.sync_other;
        self.crossing(from, g.window, 1);
    }

    fn hold_keyboard(&mut self, g: &Rc<Grab>) {
        let from = self.input.keyboard.as_ref().map_or(self.input.focus, |g| g.window);
        self.input.keyboard = Some(g.clone());
        self.input.keyboard_time = g.time;
        self.input.once_keys = g.sync_own && g.by.is_some();
        self.input.held_keys = g.sync_own && g.by.is_none();
        self.input.held_pointer |= g.sync_other;
        self.focus_path(from, g.window, 1);
    }

    pub fn let_pointer_go(&mut self) {
        let Some(g) = self.input.pointer.take() else { return };
        self.input.trigger = None;
        self.input.once_pointer = false;
        if !g.implicit {
            let over = self.input.over;
            self.crossing(g.window, over, 2);
        }
        self.let_events(true, g.sync_other);
    }

    pub fn let_keyboard_go(&mut self) {
        let Some(g) = self.input.keyboard.take() else { return };
        self.input.once_keys = false;
        let f = self.input.focus;
        self.focus_path(g.window, f, 2);
        self.let_events(g.sync_other, true);
    }

    /// Events held back let through.
    fn let_events(&mut self, pointer: bool, keys: bool) {
        self.input.held_pointer &= !pointer;
        self.input.held_keys &= !keys;
        // each looked at once: what is held again meanwhile goes back in its order
        for _ in 0..self.input.held.len() {
            let Some(s) = self.input.held.pop_front() else { break };
            let held = if matches!(s, Said::Key(..)) { self.input.held_keys } else { self.input.held_pointer };
            if held {
                self.input.held.push_back(s);
            } else {
                self.done(s, 0);
            }
        }
    }

    /// AllowEvents.
    pub fn allow(&mut self, c: usize, mode: u8) -> R {
        let pg = self.input.pointer.clone().filter(|g| g.client == c);
        let kg = self.input.keyboard.clone().filter(|g| g.client == c);
        match mode {
            0 if pg.is_some() => self.let_events(true, false),
            1 if pg.is_some() => {
                self.input.once_pointer = true;
                self.let_events(true, false);
            }
            3 if kg.is_some() => self.let_events(false, true),
            4 if kg.is_some() => {
                self.input.once_keys = true;
                self.let_events(false, true);
            }
            2 | 5 => {
                let Some(g) = (if mode == 2 { pg } else { kg }).filter(|g| g.by.is_some()) else { return Ok(()) };
                let t = self.input.trigger.take();
                let held = std::mem::take(&mut self.input.held);
                if mode == 2 {
                    self.let_pointer_go();
                } else {
                    self.let_keyboard_go();
                }
                if let Some(t) = t {
                    self.done(t, g.window);
                }
                self.input.held = held;
                self.let_events(mode == 2, mode == 5);
            }
            6 => self.let_events(pg.is_some() || kg.is_some(), pg.is_some() || kg.is_some()),
            7 if pg.is_some() || kg.is_some() => {
                (self.input.once_pointer, self.input.once_keys) = (true, true);
                self.let_events(true, true);
            }
            8.. => return bad(VALUE, mode as u32),
            _ => {}
        }
        Ok(())
    }

    /// A grab asked for now: 0 given, else why not.
    pub fn grab(&mut self, key: bool, g: Grab, time: u32) -> u8 {
        let (held, last) = if key { (&self.input.keyboard, self.input.keyboard_time) } else { (&self.input.pointer, self.input.pointer_time) };
        if held.as_ref().is_some_and(|h| h.client != g.client && !h.implicit) {
            return 1;
        }
        if !self.windows.get(&g.window).is_some_and(|w| w.seen) {
            return 3;
        }
        if (if key { self.input.held_keys } else { self.input.held_pointer }) && held.as_ref().is_none_or(|h| h.client != g.client) {
            return 4;
        }
        let t = if time == 0 { self.now } else { time };
        if (t.wrapping_sub(self.now) as i32) > 0 || (t.wrapping_sub(last) as i32) < 0 {
            return 2;
        }
        let g = Rc::new(Grab { time: t, ..g });
        if key {
            self.hold_keyboard(&g);
        } else {
            self.hold_pointer(&g);
        }
        0
    }

    /// A passive grab put on a window: another client's for the same is refused.
    pub fn grab_later(&mut self, p: Passive) -> R {
        let w = self.win_mut(p.grab.window)?;
        let meets = |q: &Passive| q.key == p.key && (q.detail == p.detail || q.detail == 0 || p.detail == 0) && (q.mods == p.mods || q.mods == 0x8000 || p.mods == 0x8000);
        if w.passive.iter().any(|q| q.client != p.client && meets(q)) {
            return bad(ACCESS, p.grab.window);
        }
        w.passive.retain(|q| !(q.client == p.client && q.key == p.key && (q.detail, q.mods) == (p.detail, p.mods)));
        if w.passive.len() >= MOST_PASSIVE {
            return bad(ALLOC, p.grab.window);
        }
        w.passive.push(p);
        Ok(())
    }

    pub fn ungrab_later(&mut self, c: usize, key: bool, detail: u8, mods: u16, w: u32) -> R {
        self.win_mut(w)?.passive.retain(|q| !(q.client == c && q.key == key && (detail == 0 || q.detail == detail) && (mods == 0x8000 || q.mods == mods)));
        Ok(())
    }

    // ------------------------------------------------------------------ requests

    pub fn input_core(&mut self, c: usize, op: u8, data: u8, mut r: Rd) -> R {
        let cursor = |s: &Server, id: u32| if id == 0 { Ok(None) } else { s.cursor_of(id).map(Some) };
        match op {
            26 | 28 => {
                let (w, m, pm, km, confine, cur) = (r.u32()?, r.u16()? as u32, r.u8()?, r.u8()?, r.u32()?, r.u32()?);
                self.win(w)?;
                if confine != 0 {
                    self.win(confine)?;
                }
                if data > 1 || pm > 1 || km > 1 || m & !0x7ffc != 0 {
                    return bad(VALUE, m);
                }
                let g = Grab { client: c, window: w, owner_events: data == 1, mask: m, cursor: cursor(self, cur)?, sync_own: pm == 0, sync_other: km == 0, ..Default::default() };
                if op == 26 {
                    let t = r.u32()?;
                    r.end()?;
                    let s = self.grab(false, g, t);
                    self.reply(c, s, Wr::default());
                } else {
                    let b = r.u8()?;
                    r.skip(1)?;
                    let mods = r.u16()?;
                    r.end()?;
                    self.grab_later(Passive { client: c, key: false, detail: b, mods, grab: Rc::new(g) })?;
                }
            }
            27 | 32 => {
                r.u32()?;
                if op == 27 && self.input.pointer.as_ref().is_some_and(|g| g.client == c) {
                    self.let_pointer_go();
                }
                if op == 32 && self.input.keyboard.as_ref().is_some_and(|g| g.client == c) {
                    self.let_keyboard_go();
                }
            }
            29 | 34 => {
                let (w, mods) = (r.u32()?, r.u16()?);
                self.ungrab_later(c, op == 34, data, mods, w)?;
            }
            30 => {
                let (cur, _t, m) = (r.u32()?, r.u32()?, r.u16()? as u32);
                let k = cursor(self, cur)?;
                if let Some(g) = self.input.pointer.clone().filter(|g| g.client == c && !g.implicit) {
                    self.input.pointer = Some(Rc::new(Grab { mask: m, cursor: k, ..(*g).clone() }));
                }
            }
            31 => {
                let (w, t, pm, km) = (r.u32()?, r.u32()?, r.u8()?, r.u8()?);
                r.skip(2)?;
                self.win(w)?;
                let g = Grab { client: c, window: w, owner_events: data != 0, mask: mask::KEY_PRESS | mask::KEY_RELEASE, sync_own: km == 0, sync_other: pm == 0, ..Default::default() };
                let s = self.grab(true, g, t);
                self.reply(c, s, Wr::default());
            }
            33 => {
                let (w, mods, k, pm, km) = (r.u32()?, r.u16()?, r.u8()?, r.u8()?, r.u8()?);
                self.win(w)?;
                let g = Grab { client: c, window: w, owner_events: data != 0, mask: mask::KEY_PRESS | mask::KEY_RELEASE, sync_own: km == 0, sync_other: pm == 0, ..Default::default() };
                self.grab_later(Passive { client: c, key: true, detail: k, mods, grab: Rc::new(g) })?;
            }
            35 => {
                r.u32()?;
                self.allow(c, data)?;
            }
            36 => self.grabbed_by = Some(c),
            37 => {
                if self.grabbed_by == Some(c) {
                    self.grabbed_by = None;
                }
            }
            38 => {
                let w = r.u32()?;
                r.end()?;
                self.win(w)?;
                self.input.hinted = None;
                let (ox, oy) = self.at(w);
                let child = self.child_of(w);
                let i = &self.input;
                let b = Wr::default().u32(ROOT).u32(child).i16(i.x).i16(i.y).i16(i.x - ox).i16(i.y - oy).u16(i.state());
                self.reply(c, 1, b);
            }
            39 => self.reply(c, 0, Wr::default().u32(0)),
            40 => self.translate(c, r)?,
            // the pointer is the person's: the desktop does not let a program move it
            41 => {
                let (a, b) = (r.u32()?, r.u32()?);
                for w in [a, b] {
                    if w != 0 {
                        self.win(w)?;
                    }
                }
            }
            42 => {
                let (w, t) = (r.u32()?, r.u32()?);
                r.end()?;
                self.set_focus(w, data, t)?;
            }
            43 => {
                let (f, v) = (self.input.focus, self.input.revert);
                self.reply(c, v, Wr::default().u32(f));
            }
            44 => {
                let k = self.input.keys;
                self.reply(c, 0, Wr::default().bytes(&k));
            }
            // the keyboard's map is the desktop's: a program's own is taken and not used
            100 | 105 | 107 => {}
            102 => {
                let bits = r.u32()?;
                if r.left() != bits.count_ones() as usize * 4 {
                    return bad(LENGTH, 0);
                }
            }
            101 => {
                let (first, n) = (r.u8()?, r.u8()?);
                let last = first as u32 + n as u32;
                if first < 8 || last > 256 {
                    return bad(VALUE, first as u32);
                }
                let per = self.xkb.map.core_width();
                let mut b = Wr::default().zeros(24);
                for k in first as u32..last {
                    for s in self.xkb.map.core_syms(k as u8, per) {
                        b = b.u32(s);
                    }
                }
                self.reply(c, per as u8, b);
            }
            103 => self.reply(c, 1, Wr::default().u32(self.xkb.leds(self.input.locked)).u8(0).u8(50).u16(400).u16(100).zeros(2).bytes(&[0xff; 32])),
            104 => self.bells = self.bells.saturating_add(1),
            106 => self.reply(c, 0, Wr::default().u16(2).u16(1).u16(4)),
            113 => {
                let id = r.u32()?;
                if id == 0 {
                    return Ok(());
                }
                let k = Self::owner(id);
                let there = self.windows.contains_key(&id) || self.res.contains_key(&id);
                match self.client(k).filter(|_| there) {
                    Some(cl) => cl.dead = Some("KillClient".into()),
                    None => return bad(VALUE, id),
                }
            }
            116 | 118 => self.reply(c, 0, Wr::default()),
            117 => self.reply(c, 7, Wr::default().zeros(24).bytes(&[1, 2, 3, 4, 5, 6, 7])),
            _ => {
                let (per, v) = self.xkb.map.modifier_keys();
                self.reply(c, per, Wr::default().zeros(24).bytes(&v));
            }
        }
        Ok(())
    }
}
