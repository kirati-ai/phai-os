//! LoginWifi (เลือก Wi-Fi on the login page and the lock screen; the owner, 2026-12-28: "น่าจะมีปุ่มเลือก wifi ด้วย"): an office
//! person's first sign-in asks the Server, so the network must be there before anyone is in. The form itself is in
//! login_wifi_ui.rs, which Phai Studio writes from login_wifi.phf; this file fills it and says what a press or a key chose, main.rs
//! carries it out through phai-wifi.
//!
//! Whoever stands at the machine can join a network here, as on other systems' lock screens; they cannot see a password kept
//! before, nor forget a network or turn Wi-Fi off under the person whose session it is.

use crate::canvas::Rect;
use crate::login_wifi_ui::{LoginWifiEvents, FORM};
use crate::shell;
use phai_surface::edit::Edit;
use phai_surface::list::{self, List, Row};
use phai_surface::{Live, Painter};

/// The form's events (none: main.rs handles a press by [`Card::hit`]).
#[derive(Default)]
pub struct LoginWifi {}

impl LoginWifiEvents for LoginWifi {}

/// A Wi-Fi password is 63 letters at most, or 64 hex digits (IEEE 802.11).
const MOST_PASS: usize = 64;

/// A network as the card lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Net {
    pub id: String,
    pub name: String,
    /// Its signal and kind in words.
    pub words: String,
    /// It has a password.
    pub locked: bool,
    /// Its password is kept already.
    pub known: bool,
    pub connected: bool,
}

/// What a press or a key chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Net(usize),
    Eye,
    Join,
    /// Wi-Fi is off: on.
    PowerOn,
    Scan,
    /// ปิด, Escape, or a press off the card.
    Close,
    /// The card, nothing on it.
    Card,
}

/// The card as it is now.
#[derive(Debug, Clone, Default)]
pub struct Card {
    pub nets: Vec<Net>,
    /// Wi-Fi is on; None: not known yet.
    pub on: Option<bool>,
    /// The network chosen, by its id: the list may come back in another order.
    pub chosen: Option<String>,
    pub pass: String,
    pub show: bool,
    /// What is happening, or what went wrong.
    pub note: String,
    /// Something is being done: เชื่อมต่อ waits.
    pub busy: bool,
    /// The first row shown.
    pub top: usize,
}

impl Card {
    /// What is there now. The one chosen stays chosen while it is there; else the one connected, else the strongest.
    pub fn fill(&mut self, on: Option<bool>, nets: Vec<Net>, note: String, busy: bool) {
        (self.on, self.nets, self.note, self.busy) = (on, nets, note, busy);
        if self.chosen_net().is_none() {
            let first = self.nets.iter().find(|n| n.connected).or(self.nets.first()).map(|n| n.id.clone());
            // another network than the password was typed for
            if first != self.chosen {
                self.chosen = first;
                self.forget_typed();
            }
        }
        self.top = self.top.min(self.nets.len().saturating_sub(1));
    }

    pub fn chosen_net(&self) -> Option<&Net> {
        self.nets.iter().find(|n| Some(&n.id) == self.chosen.as_ref())
    }

    pub fn choose(&mut self, i: usize) {
        let Some(n) = self.nets.get(i) else { return };
        if self.chosen.as_ref() != Some(&n.id) {
            self.chosen = Some(n.id.clone());
            self.forget_typed();
        }
    }

    pub fn forget_typed(&mut self) {
        self.pass.clear();
        self.show = false;
    }

    /// The one chosen asks for a password.
    pub fn asks(&self) -> bool {
        self.on == Some(true) && self.chosen_net().is_some_and(|n| n.locked && !n.known && !n.connected)
    }

    pub fn can_join(&self) -> bool {
        self.on == Some(true) && !self.busy && self.chosen_net().is_some_and(|n| !n.connected) && (!self.asks() || self.pass.chars().count() >= 8)
    }

    pub fn type_char(&mut self, c: char) {
        if self.asks() && !self.busy && !c.is_control() && self.pass.chars().count() < MOST_PASS {
            self.pass.push(c);
        }
    }

    pub fn back(&mut self) {
        if !self.busy {
            self.pass.pop();
        }
    }

    /// The arrows: the network before or after the one chosen.
    pub fn step(&mut self, down: bool, w: i32, h: i32) {
        let Some(last) = self.nets.len().checked_sub(1) else { return };
        let at = self.nets.iter().position(|n| Some(&n.id) == self.chosen.as_ref());
        let to = match (at, down) {
            (None, _) => 0,
            (Some(i), true) => (i + 1).min(last),
            (Some(i), false) => i.saturating_sub(1),
        };
        self.choose(to);
        self.with_list(w, h, |r, l| list::keep_chosen_in_view(r, l));
    }

    /// The wheel over the card.
    pub fn scroll(&mut self, w: i32, h: i32, lines: i32) {
        self.with_list(w, h, |r, l| list::scroll_in(r, l, lines));
    }

    fn with_list(&mut self, w: i32, h: i32, f: impl FnOnce(phai_surface::Rect, &mut List)) {
        let mut live = self.live(true);
        if let (Some(r), Some(l)) = (place_in(w, h, &live, "nets"), live.lists.get_mut("nets")) {
            f(r, l);
            self.top = l.top;
        }
    }

    pub fn live(&self, thai: bool) -> Live {
        let mut live = Live { css: crate::login_wifi_ui::sheet(), ..Live::default() };
        crate::login_wifi_ui::set_language(&mut live, &phai_surface::words::language());
        let rows = self.nets.iter().map(|n| {
            let icon = if n.connected { "ok" } else if n.locked { "key" } else { "wifi" };
            Row::new(&n.id, &n.name).more(&n.words).icon(icon)
        });
        let mut l = List::new(rows.collect());
        l.chosen = self.nets.iter().position(|n| Some(&n.id) == self.chosen.as_ref());
        l.top = self.top;
        live.lists.insert("nets".into(), l);
        live.text.insert("note".into(), self.note.clone());
        live.edits.insert("pass".into(), Edit::new(self.pass.as_str()));
        if self.show {
            live.shown.insert("pass".into());
        }
        if self.asks() {
            live.focus = Some("pass".into());
            live.typing = Some(if thai { "lang-th" } else { "lang-en" }.into());
        } else {
            live.hidden.insert("pass".into());
        }
        let off = self.on == Some(false);
        live.hidden.insert(if off { "join" } else { "power" }.into());
        if off {
            live.hidden.insert("scan".into());
        }
        if !self.can_join() {
            live.off.insert("join".into());
        }
        if self.busy {
            live.off.insert("power".into());
        }
        live
    }

    pub fn draw(&self, p: &mut dyn Painter, w: i32, h: i32, thai: bool) {
        phai_surface::draw(p, &FORM, shell::to_surface(area(w, h)), &self.live(thai), None);
    }

    /// What a press at (x, y) chose.
    pub fn hit(&self, w: i32, h: i32, x: i32, y: i32) -> Press {
        if !area(w, h).contains(x, y) {
            return Press::Close;
        }
        let live = self.live(true);
        if self.asks() && place_in(w, h, &live, "pass").is_some_and(|r| phai_surface::eye_rect(r).contains(x, y)) {
            return Press::Eye;
        }
        if let (Some(r), Some(l)) = (place_in(w, h, &live, "nets"), live.lists.get("nets")) {
            if let Some(i) = list::hit(r, l, x, y) {
                return Press::Net(i);
            }
        }
        match FORM.hit(shell::to_surface(area(w, h)), &live, x, y).map(|c| c.id) {
            Some("join") if self.can_join() => Press::Join,
            Some("power") if !self.busy => Press::PowerOn,
            Some("scan") => Press::Scan,
            Some("close") => Press::Close,
            _ => Press::Card,
        }
    }
}

/// Above the keys at the page's bottom right corner; on a screen too small, from its top left.
pub fn area(w: i32, h: i32) -> Rect {
    let (fw, fh) = (FORM.size[0], FORM.size[1]);
    Rect::new((w - fw - 18).max(0), (h - fh - 64).max(0), fw.min(w.max(0)), fh.min(h.max(0)))
}

fn place_in(w: i32, h: i32, live: &Live, id: &str) -> Option<phai_surface::Rect> {
    let i = FORM.controls.iter().position(|c| c.id == id)?;
    Some(FORM.layout_live(shell::to_surface(area(w, h)), live)[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: i32 = 1366;
    const H: i32 = 768;

    fn net(id: &str, locked: bool, known: bool, connected: bool) -> Net {
        Net { id: id.into(), name: format!("net {id}"), words: "แรง".into(), locked, known, connected }
    }

    fn card() -> Card {
        let mut c = Card::default();
        c.fill(Some(true), vec![net("a", true, false, false), net("b", false, false, false), net("c", true, true, false)], String::new(), false);
        c
    }

    fn at(c: &Card, id: &str) -> Press {
        let r = place_in(W, H, &c.live(true), id).unwrap();
        c.hit(W, H, r.x + r.w / 2, r.y + r.h / 2)
    }

    /// A password is asked only where one is needed, and เชื่อมต่อ waits until it can be one.
    #[test]
    fn a_password_only_where_it_is_needed() {
        let mut c = card();
        assert!(c.asks() && !c.can_join());
        assert_eq!(at(&c, "join"), Press::Card, "nothing typed");
        "12345678".chars().for_each(|k| c.type_char(k));
        assert_eq!(at(&c, "join"), Press::Join);
        c.choose(1);
        assert!(c.pass.is_empty(), "what was typed was for the other");
        assert!(!c.asks() && c.can_join(), "an open one");
        c.type_char('x');
        assert!(c.pass.is_empty());
        c.choose(2);
        assert!(!c.asks() && c.can_join(), "its password is kept");
        (0..500).for_each(|_| c.step(false, W, H));
        (0..500).for_each(|_| c.type_char('ก'));
        assert_eq!(c.pass.chars().count(), MOST_PASS);
    }

    /// The list comes back in another order, or without the one chosen: what was typed never goes to another network.
    #[test]
    fn what_is_typed_stays_with_its_network() {
        let mut c = card();
        "12345678".chars().for_each(|k| c.type_char(k));
        c.fill(Some(true), vec![net("b", false, false, false), net("a", true, false, false)], String::new(), false);
        assert_eq!((c.chosen.as_deref(), c.pass.as_str()), (Some("a"), "12345678"));
        c.fill(Some(true), vec![net("z", true, false, false)], String::new(), false);
        assert_eq!((c.chosen.as_deref(), c.pass.as_str()), (Some("z"), ""));
        c.fill(Some(true), vec![], String::new(), false);
        assert!(c.chosen.is_none() && !c.can_join());
        c.step(true, W, H);
    }

    /// Off: only เปิด Wi-Fi. Busy: nothing is asked twice. Off the card: it closes.
    #[test]
    fn its_keys() {
        let mut c = card();
        c.fill(Some(false), vec![], String::new(), false);
        assert_eq!(at(&c, "power"), Press::PowerOn);
        c.busy = true;
        assert_eq!(at(&c, "power"), Press::Card);
        let mut c = card();
        c.choose(1);
        c.busy = true;
        assert_eq!(at(&c, "join"), Press::Card);
        assert_eq!((at(&c, "scan"), at(&c, "close")), (Press::Scan, Press::Close));
        assert_eq!(c.hit(W, H, 5, 5), Press::Close);
        for (w, h) in [(720, 400), (320, 200), (0, 0)] {
            let a = area(w, h);
            assert!(a.x >= 0 && a.y >= 0 && a.right() <= w.max(0) && a.bottom() <= h.max(0), "{w}x{h}: {a:?}");
            c.scroll(w, h, 3);
        }
    }

    /// An office's hundreds of networks: the arrows keep the chosen one in sight, the wheel stops at the end.
    #[test]
    fn many_networks() {
        let mut c = Card::default();
        c.fill(Some(true), (0..400).map(|n| net(&n.to_string(), true, false, false)).collect(), String::new(), false);
        (0..399).for_each(|_| c.step(true, W, H));
        assert_eq!(c.chosen.as_deref(), Some("399"));
        assert!(c.top > 300);
        c.scroll(W, H, -10_000);
        assert_eq!(c.top, 0);
        c.scroll(W, H, 10_000);
        assert!(c.top < 400);
    }
}
