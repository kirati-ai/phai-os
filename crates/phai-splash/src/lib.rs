//! phai-splash's parts that test anywhere: the lines phai-init sends, and the bar that moves
//! smoothly toward them and never goes back.

/// A line from phai-init (`phai_init::splash_line`).
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// How far the boot is (0 to 1), what it is doing in Thai, and the step's own name.
    Progress(f32, String, String),
    /// All steps are done: the bar fills; the splash waits for phai-display.
    Done,
    /// phai-display is taking the screen.
    Quit,
}

pub fn parse(line: &str) -> Option<Msg> {
    let line = line.trim_end_matches(['\r', '\n']);
    match line {
        "done" => return Some(Msg::Done),
        "quit" => return Some(Msg::Quit),
        _ => {}
    }
    let (n, rest) = line.split_once('\t')?;
    let n: u32 = n.trim().parse().ok()?;
    let (words, step) = rest.split_once('\t').unwrap_or((rest, ""));
    Some(Msg::Progress((n.min(1000) as f32) / 1000.0, words.trim().to_string(), step.trim().to_string()))
}

/// The bar as shown: it eases toward what phai-init said, a quarter of the way each 1/15 s, and
/// never goes back.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bar {
    pub shown: f32,
    pub target: f32,
}

impl Bar {
    pub fn aim(&mut self, k: f32) {
        self.target = self.target.max(k.clamp(0.0, 1.0));
    }

    /// `dt` seconds later.
    pub fn step(&mut self, dt: f32) {
        let f = (dt * 4.0).clamp(0.0, 1.0);
        let next = self.shown + (self.target - self.shown) * f;
        // close enough: there
        self.shown = if (self.target - next).abs() < 0.002 { self.target } else { next.max(self.shown) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_from_phai_init() {
        assert_eq!(parse("457\tกำลังเตรียมดิสก์\n"), Some(Msg::Progress(0.457, "กำลังเตรียมดิสก์".into(), String::new())));
        assert_eq!(parse(&phai_init::splash_line(0.5, "x", "localmount")), Some(Msg::Progress(0.5, "x".into(), "localmount".into())));
        assert_eq!(parse("done\n"), Some(Msg::Done));
        assert_eq!(parse("quit"), Some(Msg::Quit));
        assert_eq!(parse("5000\tmore than all"), Some(Msg::Progress(1.0, "more than all".into(), String::new())));
        for bad in ["", "abc", "12", "-3\tx", "\t"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_bar_eases_and_never_goes_back() {
        let mut b = Bar::default();
        b.aim(0.5);
        let mut last = 0.0;
        for _ in 0..60 {
            b.step(1.0 / 30.0);
            assert!(b.shown >= last && b.shown <= 0.5);
            last = b.shown;
        }
        assert_eq!(b.shown, 0.5, "there within two seconds");
        b.aim(0.2);
        b.step(0.1);
        assert_eq!((b.target, b.shown), (0.5, 0.5), "a lower aim is ignored");
    }
}
