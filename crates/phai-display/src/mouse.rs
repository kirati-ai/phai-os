//! How the mouse is used, said in the log, to find why a click did nothing on a machine far from us. Off unless the file [`ASKED`] is
//! there: only a stick made for a trial of our own has it, never a CD. It stays in the machine's log and is sent nowhere. No key, no
//! title of a window, no file's name is in it.
//!
//! What if: it moves without end (a line at most every [`REST`]); a press never ends or a release comes alone (each is said by itself).

use std::time::{Duration, Instant};

pub const ASKED: &str = "/etc/phai/watch-mouse";
const REST: Duration = Duration::from_secs(5);

pub struct Watch {
    at: Option<(i32, i32)>,
    /// How far it went since the last line, and since the last press.
    way: u64,
    since_down: u64,
    down: Option<Instant>,
    said: Instant,
}

impl Watch {
    pub fn asked() -> Option<Watch> {
        std::path::Path::new(ASKED).exists().then(Watch::new)
    }

    fn new() -> Watch {
        Watch { at: None, way: 0, since_down: 0, down: None, said: Instant::now() }
    }

    fn step(&mut self, to: (i32, i32)) {
        if let Some(from) = self.at {
            let d = u64::from(from.0.abs_diff(to.0)) + u64::from(from.1.abs_diff(to.1));
            self.way += d;
            self.since_down += d;
        }
        self.at = Some(to);
    }

    pub fn moved(&mut self, to: (i32, i32)) {
        self.step(to);
        if self.said.elapsed() >= REST && self.way > 0 {
            say(&format!("mouse: at {},{}, {} px of way", to.0, to.1, self.way));
            (self.way, self.said) = (0, Instant::now());
        }
    }

    pub fn button(&mut self, code: u16, pressed: bool, at: (i32, i32), on: &str, then: &str) {
        self.step(at);
        if pressed {
            (self.since_down, self.down) = (0, Some(Instant::now()));
        }
        let held = if pressed { None } else { self.down.take().map(|d| d.elapsed()) };
        say(&line(code, pressed, at, on, then, held.map(|h| (h.as_millis(), self.since_down))));
    }
}

fn line(code: u16, pressed: bool, at: (i32, i32), on: &str, then: &str, held: Option<(u128, u64)>) -> String {
    let which = match code {
        phai_input::BTN_LEFT => "left",
        phai_input::BTN_RIGHT => "right",
        _ => "another button",
    };
    let after = held.map_or(String::new(), |(ms, px)| format!(" after {ms} ms and {px} px of way"));
    let then = if then.is_empty() { "nothing changed at once" } else { then };
    format!("mouse: {which} {}{after} at {},{} on {on}: {then}", if pressed { "down" } else { "up" }, at.0, at.1)
}

/// In one write: a log that takes each write as a line keeps it whole.
fn say(s: &str) {
    use std::io::Write;
    let _ = std::io::stderr().write_all(format!("{s}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_is_said_in_one_line() {
        assert_eq!(line(phai_input::BTN_LEFT, true, (698, 732), "the dock's phai-files", "", None), "mouse: left down at 698,732 on the dock's phai-files: nothing changed at once");
        assert_eq!(
            line(phai_input::BTN_LEFT, false, (700, 733), "the dock's phai-files", "a program started", Some((120, 3))),
            "mouse: left up after 120 ms and 3 px of way at 700,733 on the dock's phai-files: a program started"
        );
    }

    #[test]
    fn the_way_is_counted_from_the_press() {
        let mut w = Watch::new();
        w.moved((10, 10));
        w.moved((20, 10));
        w.button(phai_input::BTN_LEFT, true, (20, 10), "", "");
        w.moved((23, 14));
        assert_eq!((w.way, w.since_down), (17, 7));
        // A release without its press, and places as far apart as there are.
        w.button(phai_input::BTN_LEFT, false, (i32::MIN, 0), "", "");
        w.button(phai_input::BTN_LEFT, false, (i32::MAX, 0), "", "");
        assert!(w.down.is_none());
    }
}
