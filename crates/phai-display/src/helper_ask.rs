//! ให้ช่างเข้าดูแล · Let a helper in, at the screen (docs/ssh-access.md): what is known of the door, asked of phaid
//! (`ssh-door`) on a thread; the card that asks อนุญาต (helper_ask.phf); the bar's words while a helper is in
//! (share_bar.phf, as a remote helper's); the page's part (the `door_*` controls of control_panel.phf). The rules
//! are phai_ssh::door's; main_door.rs joins this to the desktop.
//!
//! What if... the card comes up under the pointer just as the person presses: a press counts only once the card has
//! been seen for a second; Enter does nothing to it. The login or lock screen is up: no card, the request waits. A
//! person who is not one of the machine's owners is at the screen: no card. phaid does not answer: said, and asked
//! again. phai-display itself starts again while the door is open: asked once as someone signs in.

use crate::canvas::Rect;
use crate::helper_ask_ui::{HelperAskEvents, FORM};
use crate::share::Bar;
use crate::shell;
use phai_json::Value;
use phai_ssh::door::{Asked, Guest, Shown};
use phai_surface::{Live, Painter};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// A press on the page or the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorAct {
    /// The switch: open the door, or shut it.
    Switch,
    /// ให้ออกเดี๋ยวนี้.
    Out,
    Allow(u64),
    Refuse(u64),
}

/// How long the card has been there before a press counts.
const SEEN: Duration = Duration::from_secs(1);
/// How often phaid is asked while the door is open.
const EVERY: Duration = Duration::from_secs(1);

pub struct HelperAsk {
    act: Option<bool>,
}

impl HelperAskEvents for HelperAsk {}

type Said = Result<Shown, String>;

/// The door as last heard, and the one question on its way.
#[derive(Default)]
pub struct Door {
    pub shown: Shown,
    /// What went wrong, for the page ("English | Thai" already in the person's language).
    pub note: String,
    /// The address the helper is told.
    pub address: String,
    /// The person's own press on its way, not only a look.
    pub busy: bool,
    rx: Option<Receiver<Said>>,
    next: Option<(DoorAct, String)>,
    asked: Option<Instant>,
    /// The request on the card, since when.
    card: Option<(u64, Instant)>,
}

/// phaid's answer read.
pub fn read(v: &Value) -> Shown {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    Shown {
        open: v.get("open").and_then(Value::as_bool).unwrap_or(false),
        left: n(v, "left"),
        ask: v.get("ask").and_then(|a| Some(Asked { id: s(a, "id").parse().ok()?, from: s(a, "from"), code: s(a, "code"), left: n(a, "left") })),
        guest: v.get("guest").map(|g| Guest { from: s(g, "from"), left: n(g, "left") }),
    }
}

/// Minutes left, never 0 while there are seconds.
fn minutes(secs: u64) -> u64 {
    secs.div_ceil(60)
}

/// What a person sees of it: the minutes, not the seconds, so the screen is drawn again only when it changes.
fn seen(s: &Shown) -> (bool, u64, Option<(u64, String)>, Option<(String, u64)>) {
    (s.open, minutes(s.left), s.ask.as_ref().map(|a| (a.id, a.code.clone())), s.guest.as_ref().map(|g| (g.from.clone(), minutes(g.left))))
}

impl Door {
    /// Asked at the next turn, whatever the clock says (the page opened, someone signed in).
    pub fn look(&mut self) {
        self.asked = None;
        self.address = address();
        self.next.get_or_insert((DoorAct::Allow(0), String::new()));
    }

    /// `a` pressed by `login`; อนุญาต only after the password was typed ([`crate::confirm`]).
    pub fn act(&mut self, a: DoorAct, login: &str) {
        self.note.clear();
        self.busy = true;
        self.next = Some((a, login.to_string()));
        if let DoorAct::Allow(id) | DoorAct::Refuse(id) = a {
            // answered: the card goes at once, not a second later
            self.shown.ask.take_if(|k| k.id == id);
        }
    }

    /// A turn: true when something a person sees changed.
    pub fn tick(&mut self, now: Instant, en: bool) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.rx {
            let r = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => Err("the work stopped".into()),
            };
            self.rx = None;
            changed = std::mem::take(&mut self.busy);
            match r {
                Ok(s) => {
                    // a look sent before the person's press says what was
                    if self.next.is_none() {
                        changed |= seen(&s) != seen(&self.shown);
                        self.shown = s;
                    }
                }
                Err(e) if changed => {
                    let (eng, th) = e.split_once(" | ").map(|(a, b)| (a.trim_start_matches("refused (").trim_end_matches(')').to_string(), b.to_string())).unwrap_or((e.clone(), "ทำไม่สำเร็จ ลองอีกครั้ง".into()));
                    self.note = if en { eng } else { th };
                }
                Err(_) => {}
            }
            self.busy = self.next.is_some();
        }
        match (&self.shown.ask, &self.card) {
            (Some(a), Some((id, _))) if a.id == *id => {}
            (Some(a), _) => self.card = Some((a.id, now)),
            (None, _) => self.card = None,
        }
        let due = self.shown.open && self.asked.is_none_or(|t| now.saturating_duration_since(t) >= EVERY);
        if self.next.is_some() || due {
            self.asked = Some(now);
            let args = words(self.next.take(), self.shown.open);
            let (tx, rx) = channel();
            self.rx = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(ask(args).map(|v| read(&v)));
            });
        }
        changed
    }

    /// May a press on the card count now?
    pub fn ready(&self, now: Instant) -> bool {
        self.card.is_some_and(|(_, t)| now.saturating_duration_since(t) >= SEEN)
    }
}

/// `ssh-door`'s arguments for a press (none: only a look).
fn words(a: Option<(DoorAct, String)>, open: bool) -> Vec<(String, Value)> {
    let (what, id, login) = match a {
        None | Some((DoorAct::Allow(0), _)) => ("state", None, String::new()),
        Some((DoorAct::Switch, l)) if !open => ("open", None, l),
        Some((DoorAct::Switch | DoorAct::Out, l)) => ("shut", None, l),
        Some((DoorAct::Allow(id), l)) => ("allow", Some(id), l),
        Some((DoorAct::Refuse(id), l)) => ("refuse", Some(id), l),
    };
    let mut v = vec![("do".to_string(), Value::from(what)), ("login".into(), Value::from(login.as_str()))];
    if let Some(id) = id {
        v.push(("id".into(), Value::from(id.to_string().as_str())));
    }
    if what == "allow" {
        // typed in this session's last 15 minutes: main_door.rs asks for it before this
        v.push(("confirmed".into(), Value::from(true)));
    }
    v
}

fn ask(args: Vec<(String, Value)>) -> Result<Value, String> {
    #[cfg(unix)]
    {
        phai_ipc::call_with("ssh-door", args, Some(Duration::from_secs(30))).map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Err("on Linux only".into())
    }
}

/// This machine's address on the office's network: the one its way out has (nothing is sent), else any it has.
fn address() -> String {
    let out = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| {
        s.connect("192.0.2.1:9")?;
        s.local_addr()
    });
    match out {
        Ok(a) if !a.ip().is_loopback() && !a.ip().is_unspecified() => a.ip().to_string(),
        _ => {
            let said = std::process::Command::new("ip").args(["-4", "-o", "addr"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            crate::server::addresses(&said).first().map(|(_, a)| a.split('/').next().unwrap_or("").to_string()).unwrap_or_default()
        }
    }
}

// ---- the page's part ----

/// The page's controls.
pub const PAGE: &[&str] = &["g_door", "t_door", "door_line0", "door_switch", "door_line1", "door_tell", "door_cmd", "door_host", "door_out", "door_keys", "door_note"];

/// What the page shows of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub shown: Shown,
    pub address: String,
    pub note: String,
    pub busy: bool,
}

/// The page made to show `p`; `host` the machine's fingerprint, `keys_on` SSH by key is on too.
pub fn refresh(l: &mut Live, p: &Page, may: bool, host: &str, keys_on: bool, en: bool) {
    let t = |th: &str, e: &str| if en { e.to_string() } else { th.to_string() };
    let s = &p.shown;
    let mut show = vec!["g_door", "t_door", "door_line0", "door_line1", "door_keys", "door_note"];
    let (head, more) = match (&s.guest, s.open) {
        (Some(g), _) => (t("ช่างกำลังดูแลเครื่องนี้", "A helper is looking after this computer"), if en { format!("From the computer {} · {} minutes left, then it closes by itself", g.from, minutes(g.left)) } else { format!("จากคอมพิวเตอร์ {} · เหลืออีก {} นาที แล้วปิดเอง", g.from, minutes(g.left)) }),
        (None, true) => (t("รอช่างขอเข้า", "Waiting for the helper"), if en { format!("If nobody asks in {} minutes, it closes by itself", minutes(s.left)) } else { format!("ถ้าไม่มีใครขอเข้าใน {} นาที ปิดให้เอง", minutes(s.left)) }),
        (None, false) => (t("ปิดอยู่", "Off"), t("เปิดเมื่อจะให้ช่างเข้ามาดูแลเครื่อง ช่างขอเข้า แล้วคุณกดอนุญาตที่จอนี้", "Turn it on to let a helper in: they ask, and you press Allow on this screen")),
    };
    l.set_text("door_line0", if p.busy && !s.open { t("กำลังเปิด…", "Opening…") } else { head });
    l.set_text("door_line1", more);
    if s.open {
        l.checked.insert("door_switch".into());
        show.extend(["door_tell", "door_cmd"]);
        l.set_text("door_cmd", if p.address.is_empty() { t("เครื่องนี้ยังไม่ได้ต่อเครือข่าย", "This computer is not on a network yet") } else { format!("ssh root@{}", p.address) });
        if !host.is_empty() {
            show.push("door_host");
            l.set_text("door_host", format!("{} {host}", t("ครั้งแรก ssh จะถามลายนิ้วมือ ต้องเป็น", "The first time, ssh asks about a fingerprint: it must be")));
        }
    } else {
        l.checked.remove("door_switch");
    }
    if may && !p.busy {
        show.push("door_switch");
        if s.guest.is_some() {
            show.push("door_out");
        }
    }
    let note = if !may {
        t("เฉพาะเจ้าของเครื่อง (กลุ่ม wheel) เปลี่ยนได้", "Only the computer's owners (the group wheel) may change this")
    } else if !p.note.is_empty() {
        p.note.clone()
    } else if keys_on {
        t("ทางเข้าด้วยกุญแจ SSH เปิดอยู่ด้วย", "The way in by SSH key is on too")
    } else {
        String::new()
    };
    l.set_text("door_note", note);
    for id in PAGE {
        if !show.contains(id) {
            l.hidden.insert(id.to_string());
        }
    }
}

// ---- the card and the bar ----

/// Where the card stands: the middle of the screen, a little above.
pub fn area(w: i32, h: i32) -> Rect {
    let (fw, fh) = (FORM.size[0], FORM.size[1]);
    Rect::new(((w - fw) / 2).max(0), ((h - fh) * 2 / 5).max(0), fw, fh)
}

pub fn live(a: &Asked, ready: bool) -> Live {
    let mut l = Live { css: crate::helper_ask_ui::sheet(), ..Live::default() };
    crate::helper_ask_ui::set_language(&mut l, &phai_surface::words::language());
    let en = l.english();
    l.text.insert("from".into(), format!("{} {}", if en { "From the computer" } else { "จากคอมพิวเตอร์" }, a.from));
    l.text.insert("code".into(), a.code.clone());
    if !ready {
        l.off.insert("allow".into());
        l.off.insert("refuse".into());
    }
    l
}

pub fn draw(p: &mut dyn Painter, w: i32, h: i32, a: &Asked, ready: bool) {
    phai_surface::draw(p, &FORM, shell::to_surface(area(w, h)), &live(a, ready), None);
}

/// A press at (x, y): Some(Some(true)) อนุญาต, Some(Some(false)) ไม่อนุญาต, Some(None) elsewhere on the card, None off it.
pub fn hit(w: i32, h: i32, a: &Asked, ready: bool, x: i32, y: i32) -> Option<Option<bool>> {
    let r = area(w, h);
    if !r.contains(x, y) {
        return None;
    }
    let id = FORM.hit(shell::to_surface(r), &live(a, ready), x, y).map(|c| c.id);
    let pressed = HelperAsk { act: match id { Some("allow") => Some(true), Some("refuse") => Some(false), _ => None } };
    Some(pressed.act.filter(|_| ready))
}

/// The bar while a helper is in.
pub fn bar(g: &Guest, en: bool) -> Bar {
    let left = minutes(g.left);
    Bar {
        words: Some(if en { (format!("Helper {} is on this computer", g.from), format!("{left} minutes left, then it closes by itself")) } else { (format!("ช่าง {} กำลังดูแลเครื่องนี้", g.from), format!("เหลืออีก {left} นาที แล้วปิดเอง")) }),
        ..Bar::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked() -> Asked {
        Asked { id: 7, from: "192.168.0.105".into(), code: "482 913".into(), left: 100 }
    }

    #[test]
    fn phaid_s_answer_read() {
        let v = phai_json::parse(r#"{"open":true,"left":299,"ask":{"id":"7","from":"192.168.0.105","code":"482 913","left":100},"guest":{"from":"192.168.0.105","left":3100}}"#).unwrap();
        let s = read(&v);
        assert_eq!((s.open, s.left, s.ask, s.guest), (true, 299, Some(asked()), Some(Guest { from: "192.168.0.105".into(), left: 3100 })));
        assert_eq!(read(&phai_json::parse(r#"{"open":false,"left":0}"#).unwrap()), Shown::default());
        assert_eq!(read(&phai_json::parse("[]").unwrap()), Shown::default());
    }

    /// Every press goes through `input`, where the card and the helper's bar take theirs first: a touchpad's went
    /// round it, to the window below, and อนุญาต could not be pressed on a laptop (the owner's, 2026-12-23).
    #[test]
    fn a_touchpads_press_reaches_the_card() {
        let main = include_str!("main.rs");
        assert_eq!(main.matches("self.button(").count(), 1, "a press that does not come from `input` misses the card and the bar");
        let input = main.split("fn input(&mut self, kind: Kind, e: evdev::Event) {").nth(1).unwrap().split("\n        fn ").next().unwrap();
        let (card, button) = (input.find("self.door_input(&e)").unwrap(), input.find("self.button(").unwrap());
        assert!(input.find("self.share_input(&e)").unwrap() < button && card < button);
        let pad = main.split("fn pad(&mut self").nth(1).unwrap().split("\n        }\n").next().unwrap();
        assert!(pad.contains("Act::Button(b, down) => self.input(Kind::Mouse"));
    }

    /// Each button does its own thing, and nothing for the card's first second.
    #[test]
    fn a_press_counts_once_the_card_was_seen() {
        for (w, h) in [(1280, 800), (3840, 2160), (400, 280)] {
            for (id, want) in [("allow", true), ("refuse", false)] {
                let i = FORM.controls.iter().position(|c| c.id == id).unwrap();
                let r = FORM.layout_live(shell::to_surface(area(w, h)), &live(&asked(), true))[i];
                let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
                assert_eq!(hit(w, h, &asked(), true, x, y), Some(Some(want)), "{id} at {w}");
                assert_eq!(hit(w, h, &asked(), false, x, y), Some(None), "too soon");
            }
            assert_eq!(hit(w, h, &asked(), true, area(w, h).x - 1, 0), None);
        }
        let t = Instant::now();
        let mut d = Door { shown: Shown { open: true, left: 9, ask: Some(asked()), guest: None }, asked: Some(t), ..Door::default() };
        d.tick(t, false);
        assert!(!d.ready(t) && d.ready(t + SEEN));
        // another request in its place starts its own second
        d.rx = None;
        d.shown.ask = Some(Asked { id: 8, ..asked() });
        d.asked = Some(t + SEEN);
        d.tick(t + SEEN, false);
        assert!(!d.ready(t + SEEN));
        d.act(DoorAct::Refuse(8), "rung");
        assert!(d.shown.ask.is_none() && d.busy, "the card goes as it is answered");
    }

    #[test]
    fn each_press_is_its_word() {
        let of = |a, open| {
            let v = words(a, open);
            let s = |k: &str| v.iter().find(|(n, _)| n == k).and_then(|(_, v)| v.as_str()).unwrap_or("").to_string();
            (s("do"), s("id"), s("login"), v.iter().any(|(k, _)| k == "confirmed"))
        };
        let w = |a: &str, b: &str, c: &str, d| (a.to_string(), b.to_string(), c.to_string(), d);
        let r = "rung".to_string();
        assert_eq!(of(None, true), w("state", "", "", false));
        assert_eq!(of(Some((DoorAct::Switch, r.clone())), false), w("open", "", "rung", false));
        assert_eq!(of(Some((DoorAct::Switch, r.clone())), true), w("shut", "", "rung", false));
        assert_eq!(of(Some((DoorAct::Out, r.clone())), true), w("shut", "", "rung", false));
        assert_eq!(of(Some((DoorAct::Allow(7), r.clone())), true), w("allow", "7", "rung", true));
        assert_eq!(of(Some((DoorAct::Refuse(7), r)), true), w("refuse", "7", "rung", false));
    }

    #[test]
    fn the_page_says_what_is() {
        let thai = |s: &str| s.chars().any(|c| ('\u{0E01}'..='\u{0E5B}').contains(&c));
        let page = |p: &Page, may, keys, en| {
            let mut l = Live::default();
            refresh(&mut l, p, may, "SHA256:h", keys, en);
            l
        };
        let mut p = Page { address: "192.168.0.113".into(), ..Page::default() };
        let l = page(&p, true, true, false);
        assert!(l.hidden.contains("door_cmd") && l.hidden.contains("door_out") && !l.hidden.contains("door_switch"));
        assert!(l.text["door_note"].contains("กุญแจ SSH เปิดอยู่"), "never said shut while keys come in");
        p.shown = Shown { open: true, left: 241, ..Shown::default() };
        let l = page(&p, true, false, false);
        assert_eq!(l.text["door_cmd"], "ssh root@192.168.0.113");
        assert!(l.checked.contains("door_switch") && l.text["door_line1"].contains("5 นาที") && l.text["door_host"].contains("SHA256:h"));
        p.shown.guest = Some(Guest { from: "192.168.0.105".into(), left: 3100 });
        for en in [false, true] {
            let l = page(&p, true, true, en);
            assert!(!l.hidden.contains("door_out") && l.text["door_line1"].contains("52"));
            for id in ["door_line0", "door_line1", "door_cmd", "door_host", "door_note"] {
                assert!(!en || !thai(&l.text[id]), "{id}: {}", l.text[id]);
            }
        }
        let l = page(&p, false, false, false);
        assert!(l.hidden.contains("door_switch") && l.hidden.contains("door_out") && l.text["door_note"].contains("wheel"));
    }
}
