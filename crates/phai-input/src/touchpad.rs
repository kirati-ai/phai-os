//! A laptop's touchpad (the owner's Acer Swift Go 14, 2026-12-05): its evdev events (a finger's
//! place on the pad, how many fingers, the pad's own click) as what a person means: the pointer
//! moved, a tap as a left click, a two-finger tap as a right click, two fingers moving as the
//! wheel, the pad pressed down as its button (with two fingers on it, the right one). From the
//! kernel's input documentation (event-codes.rst: BTN_TOUCH, BTN_TOOL_FINGER, BTN_TOOL_DOUBLETAP;
//! a touchpad is INPUT_PROP_POINTER) and the single-touch axes ABS_X and ABS_Y every touchpad
//! driver reports beside its multitouch slots.

use crate::{BTN_LEFT, BTN_RIGHT};

// input-event-codes.h (the same numbers as evdev.rs, which is Linux-only; this file tests anywhere)
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;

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
}

struct Ev {
    kind: u16,
    code: u16,
    value: i32,
}

/// A tap: shorter than this and not moving further than a fortieth of the pad.
const TAP_MS: u64 = 180;

impl Touchpad {
    pub fn new(x_range: (i32, i32), y_range: (i32, i32)) -> Touchpad {
        Touchpad { x_range, y_range, ..Touchpad::default() }
    }

    /// Pad units to screen pixels: the pad's width is about 1400 pixels of travel (a laptop's
    /// screen crossed in about two strokes), the same in both directions.
    fn k(&self) -> f64 {
        1400.0 / (self.x_range.1 - self.x_range.0).max(1) as f64
    }

    /// An event (evdev's type, code and value) at `ms` milliseconds: what it means, if anything.
    pub fn event(&mut self, kind: u16, code: u16, value: i32, ms: u64) -> Vec<Act> {
        let e = Ev { kind, code, value };
        let mut out = Vec::new();
        match (e.kind, e.code) {
            (EV_ABS, ABS_X) => self.at.0 = Some(e.value),
            (EV_ABS, ABS_Y) => self.at.1 = Some(e.value),
            (EV_KEY, BTN_TOOL_FINGER) if e.value == 1 => self.fingers = 1,
            (EV_KEY, BTN_TOOL_DOUBLETAP) if e.value == 1 => self.fingers = 2,
            (EV_KEY, BTN_TOOL_TRIPLETAP) if e.value == 1 => self.fingers = 3,
            (EV_KEY, BTN_TOUCH) => {
                if e.value == 1 {
                    self.touch_at = Some(ms);
                    self.travelled = 0.0;
                    self.clicked = false;
                    self.most_fingers = self.fingers.max(1);
                    self.last = None;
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
                    let b = if self.fingers >= 2 { BTN_RIGHT } else { BTN_LEFT };
                    self.held = Some(b);
                    self.clicked = true;
                    out.push(Act::Button(b, true));
                } else if e.value == 0 {
                    if let Some(b) = self.held.take() {
                        out.push(Act::Button(b, false));
                    }
                }
            }
            (EV_SYN, _) => {
                self.most_fingers = self.most_fingers.max(self.fingers);
                if let (Some(x), Some(y)) = self.at {
                    if self.touch_at.is_some() || self.held.is_some() {
                        if let Some((lx, ly)) = self.last {
                            let (dx, dy) = ((x - lx) as f64, (y - ly) as f64);
                            self.travelled += dx.abs() + dy.abs();
                            if self.fingers >= 2 {
                                // two fingers: the wheel, a notch for each 1/20 of the pad
                                self.scroll += dy / ((self.y_range.1 - self.y_range.0).max(1) as f64 / 20.0);
                                let notches = self.scroll.trunc();
                                if notches != 0.0 {
                                    self.scroll -= notches;
                                    out.push(Act::Scroll(notches));
                                }
                            } else if dx != 0.0 || dy != 0.0 {
                                out.push(Act::Move(dx * self.k(), dy * self.k()));
                            }
                        }
                        self.last = Some((x, y));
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
