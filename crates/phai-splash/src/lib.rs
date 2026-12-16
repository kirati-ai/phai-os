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
    /// A step did not start: what to say (Thai) and its name; the boot goes on.
    Failed(String, String),
}

/// The boot entry for recovery in `efibootmgr`'s list (`Boot0003* Phai Desktop 0.1.0 (recovery)`):
/// its number, to start it once (`efibootmgr -n 0003`).
pub fn recovery_entry(list: &str) -> Option<String> {
    list.lines().find_map(|l| {
        let rest = l.trim().strip_prefix("Boot")?;
        let (num, label) = rest.split_once(|c: char| c == '*' || c == ' ')?;
        (num.len() == 4 && num.chars().all(|c| c.is_ascii_hexdigit()) && label.contains("(recovery)")).then(|| num.to_string())
    })
}

/// A line from Phai's initramfs to `phai-splash --unlock` (docs/disk-encryption.md ข3): what became
/// of the password last sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The disk is open: the page ends.
    Open,
    /// Not the password; try again.
    Wrong,
    /// Wrong too many times: the next try after this many seconds.
    Wait(u32),
    /// Open, and the boot is making room to encrypt it (ข4): the page says so until `ok`.
    Prepare,
}

pub fn answer(line: &str) -> Option<Answer> {
    let line = line.trim_end_matches(['\r', '\n']);
    match line {
        "ok" => Some(Answer::Open),
        "wrong" => Some(Answer::Wrong),
        "prepare" => Some(Answer::Prepare),
        _ => line.strip_prefix("wait ").and_then(|n| n.trim().parse().ok()).map(|n: u32| Answer::Wait(n.min(3600))),
    }
}

pub fn parse(line: &str) -> Option<Msg> {
    let line = line.trim_end_matches(['\r', '\n']);
    match line {
        "done" => return Some(Msg::Done),
        "quit" => return Some(Msg::Quit),
        _ => {}
    }
    if let Some(rest) = line.strip_prefix("fail\t") {
        let (words, step) = rest.split_once('\t').unwrap_or((rest, ""));
        return Some(Msg::Failed(words.trim().to_string(), step.trim().to_string()));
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

    #[test]
    fn the_initramfs_answers() {
        assert_eq!(answer("ok\n"), Some(Answer::Open));
        assert_eq!(answer("wrong"), Some(Answer::Wrong));
        assert_eq!(answer("wait 16\n"), Some(Answer::Wait(16)));
        assert_eq!(answer("wait 99999"), Some(Answer::Wait(3600)));
        assert_eq!(answer("prepare\n"), Some(Answer::Prepare));
        assert_eq!(answer("wait x"), None);
        assert_eq!(answer("hello"), None);
    }

    use super::*;

    #[test]
    fn lines_from_phai_init() {
        assert_eq!(parse("457\tกำลังเตรียมดิสก์\n"), Some(Msg::Progress(0.457, "กำลังเตรียมดิสก์".into(), String::new())));
        assert_eq!(parse(&phai_init::splash_line(0.5, "x", "localmount")), Some(Msg::Progress(0.5, "x".into(), "localmount".into())));
        assert_eq!(parse("done\n"), Some(Msg::Done));
        assert_eq!(parse("quit"), Some(Msg::Quit));
        assert_eq!(parse("5000\tmore than all"), Some(Msg::Progress(1.0, "more than all".into(), String::new())));
        assert_eq!(parse(&phai_init::splash_fail_line("networking")), Some(Msg::Failed("เริ่ม networking ไม่สำเร็จ ข้ามไปก่อน".into(), "networking".into())));
        for bad in ["", "abc", "12", "-3\tx", "\t"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_recovery_entry_is_found_in_efibootmgr_s_list() {
        let list = "BootCurrent: 0001\nBootOrder: 0001,0003,0000\nBoot0000* UiApp\nBoot0001* Phai Desktop 0.1.0\tHD(1,GPT,...)\nBoot0003* Phai Desktop 0.1.0 (recovery)\tHD(1,GPT,...)\n";
        assert_eq!(recovery_entry(list).as_deref(), Some("0003"));
        assert_eq!(recovery_entry("Boot0001* Phai Desktop\n"), None);
        assert_eq!(recovery_entry(""), None);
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
