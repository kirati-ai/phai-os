//! Fingers on a touch screen made into what the program already understands, as Chrome and
//! Windows' own controls take them: a tap is a click, a finger moved scrolls (and flings on when let
//! go quickly), a long press is the right button, two fingers drawn apart or together zoom. Pure: the
//! window gives it each contact's down, move and up with the time, and each frame; it says what
//! happened. Windows (WM_POINTER) uses it; Phai Desktop's wl_touch can too. Batch 3 of Phai
//! Browser's Windows functions (the owner, 2026-12-10: "มันต้องได้ ทุกอย่าง ทุก ฟังก์ชั่นใน windows").

use std::time::{Duration, Instant};

/// What the fingers did, in the window's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    /// The pointer is at (x, y) (before a click, so the program knows where).
    Move(i32, i32),
    /// A button down (true) or up, evdev's codes as phai-app's: 0x110 left, 0x111 right.
    Button(u32, bool),
    /// Scrolled at (x, y): across and down in pixels, as the wheel's (down positive: the page moves up).
    Scroll(i32, i32, f32, f32),
    /// Zoom by steps at (x, y): positive larger (as Ctrl with the wheel turned away).
    Zoom(i32, i32, i32),
}

/// How far a finger may wander and still tap (pixels at 100 %; times the screen's scale).
const SLOP: f32 = 10.0;
/// Held this long without moving: the right button (Windows' press and hold).
const LONG_PRESS: Duration = Duration::from_millis(600);
/// The fingers' distance changed by this much: one zoom step.
const PINCH_STEP: f32 = 1.15;
/// A fling slows by this much a frame (of 16 ms) and stops below MIN_FLING pixels a frame.
const FLING_DECAY: f32 = 0.95;
const MIN_FLING: f32 = 0.5;
/// At most this many fingers are followed (a palm on the screen is not a hundred contacts).
const MOST: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// One finger down, not moved far yet: a tap or a long press to come.
    Pending,
    /// Moving the page.
    Pan,
    /// Two fingers: zooming.
    Pinch { from: f32 },
    /// The long press already gave its right click: nothing more until all are lifted.
    Done,
}

/// The fingers on the screen now and what they are doing.
#[derive(Debug)]
pub struct Touch {
    scale: f32,
    /// Each finger: its id and where it is.
    contacts: Vec<(u32, f32, f32)>,
    mode: Mode,
    start: (f32, f32, Instant),
    /// The last move of the panning finger, and its speed (pixels a frame of 16 ms).
    last: (f32, f32, Instant),
    speed: (f32, f32),
    /// Flinging on after the finger left: where, the speed now, when the last frame was.
    fling: Option<(i32, i32, f32, f32, Instant)>,
}

impl Touch {
    /// For a screen of `scale` (1 is 100 %).
    pub fn new(scale: f32) -> Touch {
        let now = Instant::now();
        Touch { scale: scale.max(0.5), contacts: Vec::new(), mode: Mode::Done, start: (0.0, 0.0, now), last: (0.0, 0.0, now), speed: (0.0, 0.0), fling: None }
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale.max(0.5);
    }

    fn slop(&self) -> f32 {
        SLOP * self.scale
    }

    fn spread(&self) -> f32 {
        match self.contacts.as_slice() {
            [a, b, ..] => ((a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt().max(1.0),
            _ => 1.0,
        }
    }

    fn middle(&self) -> (i32, i32) {
        match self.contacts.as_slice() {
            [a, b, ..] => (((a.1 + b.1) / 2.0) as i32, ((a.2 + b.2) / 2.0) as i32),
            [a] => (a.1 as i32, a.2 as i32),
            [] => (self.start.0 as i32, self.start.1 as i32),
        }
    }

    /// A finger touched at (x, y).
    pub fn down(&mut self, id: u32, x: f32, y: f32, at: Instant) -> Vec<Gesture> {
        // a touch stops a fling, as a hand on a spinning wheel
        self.fling = None;
        if self.contacts.len() >= MOST || self.contacts.iter().any(|c| c.0 == id) {
            return Vec::new();
        }
        self.contacts.push((id, x, y));
        match self.contacts.len() {
            1 => {
                self.mode = Mode::Pending;
                self.start = (x, y, at);
                self.last = (x, y, at);
                self.speed = (0.0, 0.0);
            }
            2 => self.mode = Mode::Pinch { from: self.spread() },
            _ => {}
        }
        Vec::new()
    }

    /// A finger moved to (x, y) (Windows also says so while it is held still).
    pub fn moved(&mut self, id: u32, x: f32, y: f32, at: Instant) -> Vec<Gesture> {
        let Some(c) = self.contacts.iter_mut().find(|c| c.0 == id) else { return Vec::new() };
        (c.1, c.2) = (x, y);
        let mut out = Vec::new();
        match self.mode {
            Mode::Pending => {
                let far = ((x - self.start.0).powi(2) + (y - self.start.1).powi(2)).sqrt() > self.slop();
                if far {
                    self.mode = Mode::Pan;
                    // the page follows from where the finger was first, not from past the slop
                    self.last = (self.start.0, self.start.1, self.last.2);
                    out.extend(self.pan(x, y, at));
                } else if at.duration_since(self.start.2) >= LONG_PRESS {
                    out.extend(self.long_press());
                }
            }
            Mode::Pan if self.contacts.len() == 1 => out.extend(self.pan(x, y, at)),
            Mode::Pinch { from } => {
                let now = self.spread();
                let ratio = now / from;
                let steps = if ratio >= PINCH_STEP {
                    (ratio.ln() / PINCH_STEP.ln()).floor() as i32
                } else if ratio <= 1.0 / PINCH_STEP {
                    -((1.0 / ratio).ln() / PINCH_STEP.ln()).floor() as i32
                } else {
                    0
                };
                if steps != 0 {
                    let (mx, my) = self.middle();
                    out.push(Gesture::Zoom(mx, my, steps));
                    self.mode = Mode::Pinch { from: from * PINCH_STEP.powi(steps) };
                }
            }
            _ => {}
        }
        out
    }

    fn pan(&mut self, x: f32, y: f32, at: Instant) -> Vec<Gesture> {
        let (dx, dy) = (self.last.0 - x, self.last.1 - y);
        let frames = (at.duration_since(self.last.2).as_secs_f32() / 0.016).max(0.25);
        // the speed, smoothed over the last moves (a jitter at the end does not make the fling)
        self.speed = (self.speed.0 * 0.4 + dx / frames * 0.6, self.speed.1 * 0.4 + dy / frames * 0.6);
        self.last = (x, y, at);
        if dx == 0.0 && dy == 0.0 {
            return Vec::new();
        }
        vec![Gesture::Scroll(x as i32, y as i32, dx, dy)]
    }

    fn long_press(&mut self) -> Vec<Gesture> {
        self.mode = Mode::Done;
        let (x, y) = (self.start.0 as i32, self.start.1 as i32);
        vec![Gesture::Move(x, y), Gesture::Button(0x111, true), Gesture::Button(0x111, false)]
    }

    /// A finger left the screen (or Windows took it back: `cancelled`, which is never a click).
    pub fn up(&mut self, id: u32, x: f32, y: f32, at: Instant, cancelled: bool) -> Vec<Gesture> {
        let Some(i) = self.contacts.iter().position(|c| c.0 == id) else { return Vec::new() };
        self.contacts.remove(i);
        let mut out = Vec::new();
        match self.mode {
            Mode::Pending if !cancelled && self.contacts.is_empty() => {
                if at.duration_since(self.start.2) >= LONG_PRESS {
                    out.extend(self.long_press());
                } else {
                    let (x, y) = (x as i32, y as i32);
                    out.extend([Gesture::Move(x, y), Gesture::Button(0x110, true), Gesture::Button(0x110, false)]);
                }
            }
            Mode::Pan if self.contacts.is_empty() && !cancelled => {
                // let go while moving: it flings on; held still at the end: it stops there
                let still = at.duration_since(self.last.2) > Duration::from_millis(80);
                let (vx, vy) = self.speed;
                if !still && (vx.abs() > MIN_FLING * 4.0 || vy.abs() > MIN_FLING * 4.0) {
                    self.fling = Some((x as i32, y as i32, vx, vy, at));
                }
            }
            // one of two fingers lifted: the other goes on panning from where it is
            Mode::Pinch { .. } if self.contacts.len() == 1 => {
                let c = self.contacts[0];
                self.mode = Mode::Pan;
                self.last = (c.1, c.2, at);
                self.speed = (0.0, 0.0);
            }
            _ => {}
        }
        if self.contacts.is_empty() && self.mode != Mode::Pan {
            self.mode = Mode::Done;
        }
        out
    }

    /// Each frame: a fling's next step, and a long press noticed while the finger is held still
    /// (Windows may stop telling of a finger that does not move).
    pub fn frame(&mut self, at: Instant) -> Vec<Gesture> {
        if self.mode == Mode::Pending && self.contacts.len() == 1 && at.duration_since(self.start.2) >= LONG_PRESS {
            return self.long_press();
        }
        let Some((x, y, vx, vy, then)) = self.fling else { return Vec::new() };
        let frames = (at.duration_since(then).as_secs_f32() / 0.016).clamp(0.0, 8.0);
        if frames < 0.5 {
            return Vec::new();
        }
        let decay = FLING_DECAY.powf(frames);
        let (nx, ny) = (vx * decay, vy * decay);
        if nx.abs() < MIN_FLING && ny.abs() < MIN_FLING {
            self.fling = None;
            return Vec::new();
        }
        self.fling = Some((x, y, nx, ny, at));
        // the distance of these frames: the speed's sum over them
        let k = (1.0 - decay) / (1.0 - FLING_DECAY);
        vec![Gesture::Scroll(x, y, vx * k, vy * k)]
    }

    /// Whether anything goes on that needs frames (a fling, a finger that may become a long press).
    pub fn busy(&self) -> bool {
        self.fling.is_some() || (self.mode == Mode::Pending && !self.contacts.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(t0: Instant, n: u64) -> Instant {
        t0 + Duration::from_millis(n)
    }

    #[test]
    fn a_tap_is_a_click_where_it_was() {
        let t0 = Instant::now();
        let mut t = Touch::new(1.0);
        assert!(t.down(1, 100.0, 50.0, t0).is_empty());
        assert!(t.moved(1, 103.0, 52.0, ms(t0, 40)).is_empty(), "a finger's tremble is no scroll");
        let g = t.up(1, 103.0, 52.0, ms(t0, 90), false);
        assert_eq!(g, [Gesture::Move(103, 52), Gesture::Button(0x110, true), Gesture::Button(0x110, false)]);
        assert!(!t.busy());
    }

    #[test]
    fn a_moved_finger_scrolls_from_where_it_touched_and_never_clicks() {
        let t0 = Instant::now();
        let mut t = Touch::new(1.0);
        t.down(1, 100.0, 300.0, t0);
        // up by 40: the page moves up 40 (scrolled down 40, the wheel's way), the slop included
        let g = t.moved(1, 100.0, 260.0, ms(t0, 16));
        assert_eq!(g, [Gesture::Scroll(100, 260, 0.0, 40.0)]);
        let g = t.moved(1, 110.0, 250.0, ms(t0, 32));
        assert_eq!(g, [Gesture::Scroll(110, 250, -10.0, 10.0)], "sideways too");
        // held still before letting go: no fling, no click
        let g = t.up(1, 110.0, 250.0, ms(t0, 300), false);
        assert!(g.is_empty());
        assert!(!t.busy(), "nothing flings on");
    }

    #[test]
    fn let_go_while_moving_it_flings_on_and_stops() {
        let t0 = Instant::now();
        let mut t = Touch::new(1.0);
        t.down(1, 100.0, 600.0, t0);
        for i in 1..=10u64 {
            t.moved(1, 100.0, 600.0 - 30.0 * i as f32, ms(t0, 16 * i));
        }
        t.up(1, 100.0, 300.0, ms(t0, 170), false);
        assert!(t.busy(), "it flings");
        let mut gone = 0.0;
        let mut frames = 0;
        let mut now = ms(t0, 170);
        while t.busy() && frames < 2000 {
            now += Duration::from_millis(16);
            for g in t.frame(now) {
                if let Gesture::Scroll(_, _, _, dy) = g {
                    assert!(dy > 0.0, "on the same way");
                    gone += dy;
                }
            }
            frames += 1;
        }
        assert!(!t.busy() && frames < 2000, "it stops by itself ({frames} frames)");
        assert!(gone > 200.0 && gone < 1000.0, "about 30 px a frame slowing: {gone}");
        // a touch stops a fling at once
        t.down(1, 100.0, 300.0, now);
        t.up(1, 100.0, 300.0, now + Duration::from_millis(50), false);
        assert!(t.frame(now + Duration::from_millis(66)).is_empty());
    }

    #[test]
    fn a_long_press_is_the_right_button_once() {
        let t0 = Instant::now();
        let mut t = Touch::new(1.0);
        t.down(1, 40.0, 40.0, t0);
        assert!(t.frame(ms(t0, 300)).is_empty());
        let g = t.frame(ms(t0, 650));
        assert_eq!(g, [Gesture::Move(40, 40), Gesture::Button(0x111, true), Gesture::Button(0x111, false)]);
        assert!(t.frame(ms(t0, 900)).is_empty(), "once");
        assert!(t.up(1, 40.0, 40.0, ms(t0, 1000), false).is_empty(), "and no click as it is let go");
    }

    #[test]
    fn two_fingers_zoom_by_steps_and_never_click() {
        let t0 = Instant::now();
        let mut t = Touch::new(1.0);
        t.down(1, 100.0, 100.0, t0);
        t.down(2, 200.0, 100.0, ms(t0, 10));
        assert!(t.moved(2, 210.0, 100.0, ms(t0, 20)).is_empty(), "a little: nothing yet");
        let g = t.moved(2, 240.0, 100.0, ms(t0, 30));
        assert_eq!(g, [Gesture::Zoom(170, 100, 2)], "1.4 times apart: two steps larger, about their middle");
        let g = t.moved(2, 160.0, 100.0, ms(t0, 40));
        assert!(matches!(g[..], [Gesture::Zoom(_, _, n)] if n < 0), "together: smaller");
        let mut all = t.up(2, 160.0, 100.0, ms(t0, 50), false);
        all.extend(t.up(1, 100.0, 100.0, ms(t0, 60), false));
        assert!(all.iter().all(|g| !matches!(g, Gesture::Button(..))), "no click after a pinch");
    }

    #[test]
    fn what_if_odd_input() {
        let t0 = Instant::now();
        let mut t = Touch::new(2.0);
        // a finger never seen going up, a move of one never down: nothing
        assert!(t.up(9, 0.0, 0.0, t0, false).is_empty());
        assert!(t.moved(9, 5.0, 5.0, t0).is_empty());
        // the slop grows with the screen's scale: 15 px at 200 % is still a tap
        t.down(1, 0.0, 0.0, t0);
        assert!(t.moved(1, 15.0, 0.0, ms(t0, 10)).is_empty());
        // Windows takes the touch back (a system gesture): no click
        assert!(t.up(1, 15.0, 0.0, ms(t0, 20), true).is_empty());
        // a palm: a hundred contacts, only MOST followed, nothing breaks
        for id in 0..100 {
            t.down(id, id as f32, 0.0, t0);
        }
        assert_eq!(t.contacts.len(), MOST);
        for id in 0..100 {
            t.up(id, 0.0, 0.0, ms(t0, 5), false);
        }
        assert!(t.contacts.is_empty());
        // the same finger down twice: once
        t.down(1, 0.0, 0.0, t0);
        t.down(1, 0.0, 0.0, t0);
        assert_eq!(t.contacts.len(), 1);
    }
}
