//! Water-drop springs (the owner, 2026-12-03: "ทุกอย่างในหน้า desktop อยากให้มันเด้งดึ๋ง เหมือนหยดน้ำ",
//! "ตอนเม้าส์ over ให้มันเด้งดึ๋งๆ"): a thing under the pointer swells past its size, swings back and
//! settles, as a drop of water does; when the pointer leaves it springs back the same way. A damped
//! spring (Hooke's law with damping), stepped with semi-implicit Euler.

/// One spring: where it is (0 at rest, 1 full), how fast it moves, where it is going.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spring {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
}

/// Stiffness and damping: about 2.7 swings a second, under-damped so it overshoots by about 20 %.
pub const STIFFNESS: f32 = 280.0;
pub const DAMPING: f32 = 12.0;

impl Spring {
    /// Moves on by `dt` seconds (in steps of at most 1/120 s, so a slow frame stays steady).
    pub fn step(&mut self, mut dt: f32) {
        while dt > 0.0 {
            let h = dt.min(1.0 / 120.0);
            let force = STIFFNESS * (self.target - self.pos) - DAMPING * self.vel;
            self.vel += force * h;
            self.pos += self.vel * h;
            dt -= h;
        }
    }

    /// Still: at its target and not moving (then it is set exactly there).
    pub fn settled(&mut self) -> bool {
        if (self.pos - self.target).abs() < 0.002 && self.vel.abs() < 0.01 {
            self.pos = self.target;
            self.vel = 0.0;
            true
        } else {
            false
        }
    }
}

/// The springs of the screen, by name ("dock3", "desk1", "light2.0"...).
#[derive(Debug, Clone, Default)]
pub struct Springs {
    pub all: std::collections::HashMap<String, Spring>,
}

impl Springs {
    /// Points the spring `key` at `target`, making it when it is new.
    pub fn aim(&mut self, key: &str, target: f32) {
        let s = self.all.entry(key.to_string()).or_default();
        s.target = target;
    }

    /// Every spring not named in `on` heads back to rest.
    pub fn rest_all_but(&mut self, on: &[String]) {
        for (k, s) in self.all.iter_mut() {
            if !on.contains(k) && !k.starts_with('@') {
                s.target = 0.0;
            }
        }
    }

    /// Moves them all on; true while any still moves. Springs at rest are dropped.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        self.all.retain(|k, s| {
            s.step(dt);
            let still = s.settled();
            moving |= !still;
            !(still && s.target == 0.0) || k.starts_with('@')
        });
        moving
    }

    /// Every spring at its target at once, for people who turned animations off
    /// (`phai_ui::sys::motion_on`): what would swell is simply bigger, nothing swings. True while
    /// one moved (drawn once more), as [`Springs::step`].
    pub fn jump(&mut self) -> bool {
        let mut moved = false;
        self.all.retain(|k, s| {
            moved |= s.pos != s.target || s.vel != 0.0;
            s.pos = s.target;
            s.vel = 0.0;
            s.target != 0.0 || k.starts_with('@')
        });
        moved
    }

    /// Puts `key` at `pos` at once (a toast that just appeared starts above the screen).
    pub fn set(&mut self, key: &str, pos: f32) {
        let s = self.all.entry(key.to_string()).or_default();
        s.pos = pos;
        s.vel = 0.0;
    }

    /// Where `key` is now: 0 at rest; past 1 while it overshoots.
    pub fn get(&self, key: &str) -> f32 {
        self.all.get(key).map(|s| s.pos).unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Like a drop: it passes its target, comes back, and settles within half a second.
    #[test]
    fn it_overshoots_and_settles() {
        let mut s = Spring { target: 1.0, ..Spring::default() };
        let mut most: f32 = 0.0;
        let mut t = 0.0;
        while t < 0.6 {
            s.step(1.0 / 60.0);
            most = most.max(s.pos);
            t += 1.0 / 60.0;
        }
        assert!(most > 1.08 && most < 1.4, "overshoots by {most}");
        assert!((s.pos - 1.0).abs() < 0.03, "settled at {}", s.pos);
        let mut all = Springs::default();
        all.aim("dock1", 1.0);
        assert!(all.step(0.016));
        assert!(all.get("dock1") > 0.0 && all.get("dock2") == 0.0);
        all.rest_all_but(&[]);
        for _ in 0..120 {
            all.step(0.016);
        }
        assert!(all.all.is_empty(), "back at rest and dropped");
    }

    /// Animations turned off: there at once, no swing; once there, nothing more to draw.
    #[test]
    fn with_animations_off_it_jumps() {
        let mut all = Springs::default();
        all.aim("dock1", 1.0);
        all.aim("@toast", 0.0);
        all.set("@toast", -1.0);
        assert!(all.jump());
        assert_eq!((all.get("dock1"), all.get("@toast")), (1.0, 0.0));
        assert!(!all.jump(), "still: nothing to draw again");
        all.rest_all_but(&[]);
        assert!(all.jump());
        assert_eq!(all.get("dock1"), 0.0);
        assert!(!all.all.contains_key("dock1") && all.all.contains_key("@toast"), "at rest: dropped; '@' kept");
    }
}
