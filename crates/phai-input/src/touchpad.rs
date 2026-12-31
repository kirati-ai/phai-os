//! A laptop's touchpad (the owner's Acer Swift Go 14, 2026-12-05): its evdev events (a finger's
//! place on the pad, how many fingers, the pad's own click) as what a person means: the pointer
//! moved, a tap as a left click, a two-finger tap as a right click, two fingers moving as the
//! wheel, the pad pressed down as its button (with two fingers on it, the right one). From the
//! kernel's input documentation (event-codes.rst: BTN_TOUCH, BTN_TOOL_FINGER, BTN_TOOL_DOUBLETAP;
//! a touchpad is INPUT_PROP_POINTER) and the single-touch axes ABS_X and ABS_Y every touchpad
//! driver reports beside its multitouch slots.

use crate::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};

// input-event-codes.h (the same numbers as evdev.rs, which is Linux-only; this file tests anywhere)
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;

/// Each finger's own place, where the pad tells it (multitouch, type B: which finger, then what of it).
pub const ABS_MT_SLOT: u16 = 0x2f;
pub const ABS_MT_POSITION_X: u16 = 0x35;
pub const ABS_MT_POSITION_Y: u16 = 0x36;
pub const ABS_MT_TRACKING_ID: u16 = 0x39;

pub const BTN_TOUCH: u16 = 0x14a;
pub const BTN_TOOL_FINGER: u16 = 0x145;
pub const BTN_TOOL_DOUBLETAP: u16 = 0x14d;
pub const BTN_TOOL_TRIPLETAP: u16 = 0x14e;

/// What the pad means, in the order it happened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// The pointer moved by this many screen pixels.
    Move(f64, f64),
    /// A button pressed (true) or let go (false).
    Button(u16, bool),
    /// The wheel: notches, down when positive (as REL_WHEEL's negative).
    Scroll(f64),
}

/// A touchpad's state: its size (the axes' ranges), where the finger was, how many touch.
#[derive(Debug, Clone, Default)]
pub struct Touchpad {
    pub x_range: (i32, i32),
    pub y_range: (i32, i32),
    at: (Option<i32>, Option<i32>),
    last: Option<(i32, i32)>,
    fingers: u8,
    most_fingers: u8,
    /// When the touch began (ms) and how far it went (pad units), for a tap.
    touch_at: Option<u64>,
    travelled: f64,
    /// The pad's click held: which button it became.
    held: Option<u16>,
    /// This touch pressed the pad: its end is not also a tap.
    clicked: bool,
    scroll: f64,
    /// The first two fingers' places now and at the last report, where the pad tells them.
    slot: usize,
    slots: [(Option<i32>, Option<i32>); 2],
    before: [Option<(i32, i32)>; 2],
    /// The last moves (when, pixels): a finger slips as it presses, and the press is where it was.
    trail: Vec<(u64, f64, f64)>,
    /// How far the finger went since the pad was pressed, while that is still the press itself.
    pressing: Option<(f64, f64)>,
}

struct Ev {
    kind: u16,
    code: u16,
    value: i32,
}

/// A tap: shorter than this and not moving further than a fortieth of the pad.
const TAP_MS: u64 = 180;
/// So long before a press, and so many pixels, is the press's own slip and no movement.
const SLIP_MS: u64 = 100;
const SLIP: f64 = 24.0;

impl Touchpad {
    pub fn new(x_range: (i32, i32), y_range: (i32, i32)) -> Touchpad {
        Touchpad { x_range, y_range, ..Touchpad::default() }
    }

    /// Pad units to screen pixels: the pad's width is about 1400 pixels of travel (a laptop's
    /// screen crossed in about two strokes), the same in both directions.
    fn k(&self) -> f64 {
        1400.0 / (self.x_range.1 - self.x_range.0).max(1) as f64
    }

    /// So many fingers from now on. The place told may be another finger's: nothing moved by it.
    fn now(&mut self, fingers: u8) {
        if self.fingers != fingers {
            (self.fingers, self.last, self.before) = (fingers, None, [None; 2]);
        }
    }

    /// Two fingers on the pad as it is pressed: a thumb low on it presses while the other finger points, which is the left
    /// button; two side by side are the right one.
    fn thumb_presses(&self) -> bool {
        let y = |i: usize| self.slots.get(i).and_then(|s: &(Option<i32>, Option<i32>)| s.1);
        let (Some(a), Some(b)) = (y(0), y(1)) else { return false };
        let h = (self.y_range.1 - self.y_range.0).max(1);
        a.max(b) - self.y_range.0 > h * 7 / 10 && (a - b).abs() > h / 4
    }

    /// How far the hand went since the last report: of two fingers the one that went further, since the one that holds the pad
    /// down stays.
    fn went(&mut self) -> Option<(f64, f64)> {
        let mut best: Option<(i32, i32)> = None;
        for (s, was) in self.slots.iter().zip(&mut self.before) {
            let now = s.0.zip(s.1);
            if let (Some(n), Some(w)) = (now, *was) {
                let d = (n.0 - w.0, n.1 - w.1);
                if best.is_none_or(|b| d.0.abs() + d.1.abs() > b.0.abs() + b.1.abs()) {
                    best = Some(d);
                }
            }
            *was = now;
        }
        let at = self.at.0.zip(self.at.1);
        let one = at.zip(self.last).map(|(n, l)| (n.0 - l.0, n.1 - l.1));
        self.last = at.or(self.last);
        // the finger whose place is told alone is of the first two, or the pad tells no slots
        let d = if self.fingers >= 2 { best.or(one) } else { one };
        d.map(|d| (d.0 as f64, d.1 as f64))
    }

    /// An event (evdev's type, code and value) at `ms` milliseconds: what it means, if anything.
    pub fn event(&mut self, kind: u16, code: u16, value: i32, ms: u64) -> Vec<Act> {
        let e = Ev { kind, code, value };
        let mut out = Vec::new();
        match (e.kind, e.code) {
            (EV_ABS, ABS_X) => self.at.0 = Some(e.value),
            (EV_ABS, ABS_Y) => self.at.1 = Some(e.value),
            (EV_ABS, ABS_MT_SLOT) => self.slot = usize::try_from(e.value).unwrap_or(usize::MAX),
            (EV_ABS, ABS_MT_POSITION_X | ABS_MT_POSITION_Y | ABS_MT_TRACKING_ID) => {
                if let Some(s) = self.slots.get_mut(self.slot) {
                    match e.code {
                        ABS_MT_POSITION_X => s.0 = Some(e.value),
                        ABS_MT_POSITION_Y => s.1 = Some(e.value),
                        // another finger, or none: nothing of the one before
                        _ => {
                            *s = (None, None);
                            self.before[self.slot] = None;
                        }
                    }
                }
            }
            (EV_KEY, BTN_TOOL_FINGER) if e.value == 1 => self.now(1),
            (EV_KEY, BTN_TOOL_DOUBLETAP) if e.value == 1 => self.now(2),
            (EV_KEY, BTN_TOOL_TRIPLETAP) if e.value == 1 => self.now(3),
            (EV_KEY, BTN_TOUCH) => {
                if e.value == 1 {
                    self.touch_at = Some(ms);
                    self.travelled = 0.0;
                    self.clicked = false;
                    self.most_fingers = self.fingers.max(1);
                    self.last = None;
                    self.trail.clear();
                } else {
                    // a tap: short and still; two fingers, the right button
                    if let Some(t) = self.touch_at.take() {
                        let still = self.travelled < (self.x_range.1 - self.x_range.0).max(1) as f64 / 40.0;
                        if ms.saturating_sub(t) <= TAP_MS && still && self.held.is_none() && !self.clicked {
                            let b = if self.most_fingers >= 2 { BTN_RIGHT } else { BTN_LEFT };
                            out.push(Act::Button(b, true));
                            out.push(Act::Button(b, false));
                        }
                    }
                    self.last = None;
                    self.fingers = 0;
                    self.scroll = 0.0;
                }
            }
            // the pad's own click: with two fingers on it, the right button
            (EV_KEY, BTN_LEFT) => {
                if e.value == 1 {
                    let b = if self.fingers >= 2 && !self.thumb_presses() { BTN_RIGHT } else { BTN_LEFT };
                    self.held = Some(b);
                    self.clicked = true;
                    self.pressing = Some((0.0, 0.0));
                    // back to where it pointed before the finger pressed
                    let slip = self.trail.drain(..).filter(|t| ms.saturating_sub(t.0) <= SLIP_MS).fold((0.0, 0.0), |a, t| (a.0 + t.1, a.1 + t.2));
                    if slip != (0.0, 0.0) && slip.0.abs() + slip.1.abs() <= SLIP {
                        out.push(Act::Move(-slip.0, -slip.1));
                    }
                    out.push(Act::Button(b, true));
                } else if e.value == 0 {
                    self.pressing = None;
                    if let Some(b) = self.held.take() {
                        out.push(Act::Button(b, false));
                    }
                }
            }
            // buttons of their own beside the pad (a pad that is one button has the left alone)
            (EV_KEY, BTN_RIGHT | BTN_MIDDLE) if e.value <= 1 => {
                self.clicked = true;
                out.push(Act::Button(e.code, e.value == 1));
            }
            (EV_SYN, _) => {
                self.most_fingers = self.most_fingers.max(self.fingers);
                if self.touch_at.is_some() || self.held.is_some() {
                    if let Some((dx, dy)) = self.went() {
                        self.travelled += dx.abs() + dy.abs();
                        // while the pad is held down the pointer drags, however many fingers are on it
                        if self.fingers >= 2 && self.held.is_none() {
                            // two fingers: the wheel, a notch for each 1/20 of the pad
                            self.scroll += dy / ((self.y_range.1 - self.y_range.0).max(1) as f64 / 20.0);
                            let notches = self.scroll.trunc();
                            if notches != 0.0 {
                                self.scroll -= notches;
                                out.push(Act::Scroll(notches));
                            }
                        } else if dx != 0.0 || dy != 0.0 {
                            let (dx, dy) = (dx * self.k(), dy * self.k());
                            if let Some(p) = &mut self.pressing {
                                *p = (p.0 + dx, p.1 + dy);
                                if p.0.abs() + p.1.abs() < SLIP / 2.0 {
                                    return out;
                                }
                                self.pressing = None;
                            }
                            if self.held.is_none() {
                                self.trail.retain(|t| ms.saturating_sub(t.0) <= SLIP_MS);
                                self.trail.push((ms, dx, dy));
                            }
                            out.push(Act::Move(dx, dy));
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: u16, code: u16, value: i32) -> (u16, u16, i32) {
        (kind, code, value)
    }

    trait At {
        fn at(&mut self, e: (u16, u16, i32), ms: u64) -> Vec<Act>;
    }
    impl At for Touchpad {
        fn at(&mut self, e: (u16, u16, i32), ms: u64) -> Vec<Act> {
            self.event(e.0, e.1, e.2, ms)
        }
    }

    fn pad() -> Touchpad {
        Touchpad::new((0, 1400), (0, 1000))
    }

    /// One finger down at (x, y), moved by (dx, dy) in `steps`, lifted after `ms`.
    fn stroke(p: &mut Touchpad, fingers: u16, x: i32, y: i32, dx: i32, dy: i32, steps: i32, ms: u64) -> Vec<Act> {
        let mut out = Vec::new();
        out.extend(p.at(ev(EV_KEY, fingers, 1), 0));
        out.extend(p.at(ev(EV_KEY, BTN_TOUCH, 1), 0));
        out.extend(p.at(ev(EV_ABS, ABS_X, x), 0));
        out.extend(p.at(ev(EV_ABS, ABS_Y, y), 0));
        out.extend(p.at(ev(EV_SYN, 0, 0), 0));
        for i in 1..=steps {
            out.extend(p.at(ev(EV_ABS, ABS_X, x + dx * i / steps), 0));
            out.extend(p.at(ev(EV_ABS, ABS_Y, y + dy * i / steps), 0));
            out.extend(p.at(ev(EV_SYN, 0, 0), 0));
        }
        out.extend(p.at(ev(EV_KEY, BTN_TOUCH, 0), ms));
        out.extend(p.at(ev(EV_KEY, fingers, 0), ms));
        out
    }

    #[test]
    fn a_finger_moves_the_pointer_without_jumping() {
        let mut p = pad();
        let acts = stroke(&mut p, BTN_TOOL_FINGER, 700, 500, 140, 0, 4, 400);
        let total: f64 = acts.iter().map(|a| if let Act::Move(x, _) = a { *x } else { 0.0 }).sum();
        assert!((total - 140.0).abs() < 1.0, "a tenth of the pad is 140 pixels: {acts:?}");
        assert!(!acts.iter().any(|a| matches!(a, Act::Button(..))), "a stroke is not a click");
        // the next touch starts where the finger lands: no jump from the last place
        let again = stroke(&mut p, BTN_TOOL_FINGER, 100, 100, 0, 0, 0, 400);
        assert!(!again.iter().any(|a| matches!(a, Act::Move(..))), "{again:?}");
    }

    #[test]
    fn taps_click_and_two_fingers_scroll() {
        let mut p = pad();
        assert_eq!(stroke(&mut p, BTN_TOOL_FINGER, 700, 500, 0, 0, 0, 90), vec![Act::Button(BTN_LEFT, true), Act::Button(BTN_LEFT, false)]);
        assert_eq!(stroke(&mut p, BTN_TOOL_DOUBLETAP, 700, 500, 0, 0, 0, 90), vec![Act::Button(BTN_RIGHT, true), Act::Button(BTN_RIGHT, false)]);
        assert!(stroke(&mut p, BTN_TOOL_FINGER, 700, 500, 0, 0, 0, 600).is_empty(), "a long rest is not a tap");
        let scroll = stroke(&mut p, BTN_TOOL_DOUBLETAP, 700, 200, 0, 300, 6, 500);
        let notches: f64 = scroll.iter().map(|a| if let Act::Scroll(n) = a { *n } else { 0.0 }).sum();
        assert_eq!(notches, 6.0, "three tenths of the pad, six notches: {scroll:?}");
        assert!(!scroll.iter().any(|a| matches!(a, Act::Move(..) | Act::Button(..))));
    }

    #[test]
    fn a_finger_that_joins_or_leaves_moves_nothing() {
        let mut p = pad();
        let mut acts = Vec::new();
        let mut say = |es: &[(u16, u16, i32)], ms: u64| acts.extend(es.iter().flat_map(|e| p.event(e.0, e.1, e.2, ms)));
        say(&[ev(EV_KEY, BTN_TOOL_FINGER, 1), ev(EV_KEY, BTN_TOUCH, 1), ev(EV_ABS, ABS_X, 100), ev(EV_ABS, ABS_Y, 100), ev(EV_SYN, 0, 0)], 0);
        // a second one, and the place told is now the other's, far away
        say(&[ev(EV_KEY, BTN_TOOL_FINGER, 0), ev(EV_KEY, BTN_TOOL_DOUBLETAP, 1), ev(EV_ABS, ABS_X, 900), ev(EV_ABS, ABS_Y, 800), ev(EV_SYN, 0, 0)], 300);
        say(&[ev(EV_KEY, BTN_TOOL_DOUBLETAP, 0), ev(EV_KEY, BTN_TOOL_FINGER, 1), ev(EV_ABS, ABS_X, 100), ev(EV_ABS, ABS_Y, 100), ev(EV_SYN, 0, 0)], 600);
        assert!(acts.is_empty(), "{acts:?}");
    }

    fn places(p: &mut Touchpad, a: (i32, i32), b: Option<(i32, i32)>, ms: u64) -> Vec<Act> {
        let mut es = vec![ev(EV_ABS, ABS_X, a.0), ev(EV_ABS, ABS_Y, a.1), ev(EV_ABS, ABS_MT_SLOT, 0), ev(EV_ABS, ABS_MT_POSITION_X, a.0), ev(EV_ABS, ABS_MT_POSITION_Y, a.1)];
        if let Some(b) = b {
            es.extend([ev(EV_ABS, ABS_MT_SLOT, 1), ev(EV_ABS, ABS_MT_POSITION_X, b.0), ev(EV_ABS, ABS_MT_POSITION_Y, b.1)]);
        }
        es.push(ev(EV_SYN, 0, 0));
        es.iter().flat_map(|e| p.event(e.0, e.1, e.2, ms)).collect()
    }

    /// The owner, 2026-12-28: "ปรับแต่งหน้าต่าง 8 ด้านยังใช้ไม่ได้ บน touchpad": a thumb holds the pad down, another finger drags.
    #[test]
    fn a_thumb_presses_and_a_finger_drags() {
        let mut p = pad();
        for e in [ev(EV_KEY, BTN_TOOL_DOUBLETAP, 1), ev(EV_KEY, BTN_TOUCH, 1)] {
            p.at(e, 0);
        }
        places(&mut p, (700, 950), Some((700, 300)), 0);
        assert_eq!(p.at(ev(EV_KEY, BTN_LEFT, 1), 300), [Act::Button(BTN_LEFT, true)]);
        let mut to = (0.0, 0.0);
        for i in 1..=20 {
            for a in places(&mut p, (700, 950), Some((700 + i * 10, 300 + i * 5)), 300 + i as u64 * 12) {
                let Act::Move(x, y) = a else { panic!("{a:?}") };
                to = (to.0 + x, to.1 + y);
            }
        }
        assert!(to.0 > 185.0 && to.1 > 90.0, "{to:?}");
        assert_eq!(p.at(ev(EV_KEY, BTN_LEFT, 0), 900), [Act::Button(BTN_LEFT, false)]);
    }

    #[test]
    fn one_finger_presses_and_drags_and_a_second_that_lands_goes_on() {
        let mut p = pad();
        for e in [ev(EV_KEY, BTN_TOOL_FINGER, 1), ev(EV_KEY, BTN_TOUCH, 1)] {
            p.at(e, 0);
        }
        places(&mut p, (100, 900), None, 0);
        p.at(ev(EV_KEY, BTN_LEFT, 1), 300);
        assert!(!places(&mut p, (200, 900), None, 320).is_empty());
        p.at(ev(EV_KEY, BTN_TOOL_DOUBLETAP, 1), 340);
        assert!(places(&mut p, (200, 900), Some((600, 300)), 340).is_empty());
        assert_eq!(places(&mut p, (200, 900), Some((650, 300)), 360), [Act::Move(50.0, 0.0)], "the wheel is not turned");
    }

    /// A finger flattens as it presses: the press is where the pointer was, and a little more does not move it.
    #[test]
    fn a_press_stays_where_it_pointed() {
        let mut p = pad();
        for e in [ev(EV_KEY, BTN_TOOL_FINGER, 1), ev(EV_KEY, BTN_TOUCH, 1)] {
            p.at(e, 0);
        }
        let mut sum = 0.0;
        let mut acts = places(&mut p, (700, 500), None, 0);
        acts.extend(places(&mut p, (710, 500), None, 800));
        acts.extend(p.at(ev(EV_KEY, BTN_LEFT, 1), 820));
        acts.extend(places(&mut p, (716, 500), None, 840));
        acts.iter().for_each(|a| if let Act::Move(x, _) = a { sum += x });
        assert_eq!(sum, 0.0, "{acts:?}");
        assert!(acts.contains(&Act::Button(BTN_LEFT, true)));
        // a real drag goes on
        assert!(!places(&mut p, (760, 500), None, 860).is_empty());
    }

    #[test]
    fn a_right_button_of_its_own() {
        let mut p = pad();
        assert_eq!(p.event(EV_KEY, BTN_RIGHT, 1, 0), [Act::Button(BTN_RIGHT, true)]);
        assert_eq!(p.event(EV_KEY, BTN_RIGHT, 0, 90), [Act::Button(BTN_RIGHT, false)]);
    }

    #[test]
    fn the_pads_own_click_and_with_two_fingers_the_right_button() {
        let mut p = pad();
        p.at(ev(EV_KEY, BTN_TOOL_FINGER, 1), 0);
        p.at(ev(EV_KEY, BTN_TOUCH, 1), 0);
        assert_eq!(p.at(ev(EV_KEY, BTN_LEFT, 1), 50), vec![Act::Button(BTN_LEFT, true)]);
        assert_eq!(p.at(ev(EV_KEY, BTN_LEFT, 0), 120), vec![Act::Button(BTN_LEFT, false)]);
        assert!(p.at(ev(EV_KEY, BTN_TOUCH, 0), 130).is_empty(), "a click is not also a tap");
        p.at(ev(EV_KEY, BTN_TOOL_DOUBLETAP, 1), 200);
        p.at(ev(EV_KEY, BTN_TOUCH, 1), 200);
        assert_eq!(p.at(ev(EV_KEY, BTN_LEFT, 1), 250), vec![Act::Button(BTN_RIGHT, true)]);
        assert_eq!(p.at(ev(EV_KEY, BTN_LEFT, 0), 300), vec![Act::Button(BTN_RIGHT, false)]);
    }
}
