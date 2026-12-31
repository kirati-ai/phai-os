// Copyright (c) 2026 Phai Family by Monrak Net (Kirati Kittikhun)
//! What is drawn again when the pointer stands on something that swells: only its own place, and only while it moves.
//!
//! Until 2026-12-28 the whole screen was drawn at every turn for as long as the pointer rested on a button, moving or not: on the
//! owner's Dell the open program panel held 2.6 of its 4 processors, and everything after it was slow.

use crate::canvas::Rect;
use crate::spring::Springs;
use std::collections::HashMap;

#[derive(Default)]
pub struct Hover {
    /// What was lit last time.
    on: Vec<String>,
    /// Where each thing that may still move is.
    areas: HashMap<String, Rect>,
}

impl Hover {
    /// Moves the springs on by `dt`: those of `on`, which stand in `area`, to full, the rest back. What is to be drawn again: None when
    /// all stands still. A spring nobody hovered (a toast that drops in) may be anywhere: `screen`.
    pub fn step(&mut self, springs: &mut Springs, on: Vec<String>, area: Rect, dt: f32, screen: Rect) -> Option<Rect> {
        for k in &on {
            springs.aim(k, 1.0);
        }
        springs.rest_all_but(&on);
        for k in &on {
            // a window moved under the pointer: both its places
            let a = self.areas.entry(k.clone()).or_insert(area);
            if *a != area {
                *a = if self.on.contains(k) { a.union(&area) } else { area };
            }
        }
        // Those that move now, their last step to rest included.
        let mut out: Option<Rect> = None;
        let mut add = |r: Rect| out = Some(out.map_or(r, |o: Rect| o.union(&r)));
        for (k, _) in springs.all.iter().filter(|(_, s)| s.pos != s.target || s.vel != 0.0) {
            add(self.areas.get(k).copied().unwrap_or(screen));
        }
        // Something lit or no longer lit without a spring of its own.
        if on != self.on {
            for k in on.iter().chain(&self.on) {
                add(self.areas.get(k).copied().unwrap_or(screen));
            }
        }
        springs.step(dt);
        self.areas.retain(|k, _| springs.all.contains_key(k) || on.contains(k));
        self.on = on;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0, y: 0, w: 1366, h: 768 };
    const PANEL: Rect = Rect { x: 300, y: 100, w: 700, h: 500 };
    const DT: f32 = 1.0 / 60.0;

    fn on(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    /// The pointer resting on a button: drawn while it swells, then nothing, however long it rests; the same when it leaves.
    #[test]
    fn a_pointer_at_rest_draws_nothing() {
        let (mut h, mut s) = (Hover::default(), Springs::default());
        let mut drawn = 0;
        for turn in 0..600 {
            match h.step(&mut s, on(&["app3"]), PANEL, DT, SCREEN) {
                Some(r) => {
                    assert_eq!(r, PANEL, "only its own place");
                    drawn += 1;
                    assert!(turn < 120, "still drawn after 2 s");
                }
                None => assert_eq!(s.get("app3"), 1.0, "it stopped before it was full"),
            }
        }
        assert!(drawn > 10, "it never swelled: {drawn}");
        let last = (0..600).filter(|_| h.step(&mut s, vec![], Rect::default(), DT, SCREEN).is_some_and(|r| r == PANEL)).count();
        assert!((10..120).contains(&last), "back at rest after {last}");
        assert!(s.all.is_empty() && h.areas.is_empty(), "nothing is kept");
    }

    /// From one thing to another: both places are drawn.
    #[test]
    fn from_one_to_another() {
        let (mut h, mut s) = (Hover::default(), Springs::default());
        let dock = Rect { x: 0, y: 700, w: 1366, h: 68 };
        h.step(&mut s, on(&["app3"]), PANEL, DT, SCREEN);
        assert_eq!(h.step(&mut s, on(&["dock1"]), dock, DT, SCREEN), Some(PANEL.union(&dock)));
    }

    /// A toast's spring is nobody's hover: it may be anywhere.
    #[test]
    fn a_toast_draws_the_screen_until_it_stands() {
        let (mut h, mut s) = (Hover::default(), Springs::default());
        s.set("@toast", 0.0);
        s.aim("@toast", 1.0);
        assert_eq!(h.step(&mut s, vec![], Rect::default(), DT, SCREEN), Some(SCREEN));
        assert!((0..200).any(|_| h.step(&mut s, vec![], Rect::default(), DT, SCREEN).is_none()));
    }

    /// Thousands of things passed over: nothing piles up.
    #[test]
    fn nothing_piles_up() {
        let (mut h, mut s) = (Hover::default(), Springs::default());
        for n in 0..5000 {
            h.step(&mut s, vec![format!("k{n}")], PANEL, DT, SCREEN);
            assert!(h.areas.len() < 200);
        }
    }
}
