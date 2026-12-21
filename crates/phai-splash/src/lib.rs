//! phai-splash's parts that test anywhere: the lines phai-init sends, and the bar that moves
//! smoothly toward them and never goes back.

/// A line from phai-init (`phai_init::splash_line`).
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// How far the boot is (0 to 1), what it is doing in Thai, and the step's own name.
    Progress(f32, String, String),
    /// The same for a step about to run, with where the bar is when it ends and the seconds it is
    /// expected to take (`phai_init::splash_step_line`).
    Step(f32, String, String, f32, f32),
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
    let mut f = rest.split('\t');
    let (words, step) = (f.next().unwrap_or("").trim().to_string(), f.next().unwrap_or("").trim().to_string());
    let k = (n.min(1000) as f32) / 1000.0;
    if let (Some(to), Some(ms)) = (f.next().and_then(|v| v.trim().parse::<u32>().ok()), f.next().and_then(|v| v.trim().parse::<u32>().ok())) {
        return Some(Msg::Step(k, words, step, (to.min(1000) as f32) / 1000.0, (ms.clamp(20, 600_000) as f32) / 1000.0));
    }
    Some(Msg::Progress(k, words, step))
}

/// The bar as shown: it eases toward what phai-init said, a quarter of the way each 1/15 s, and
/// never goes back. While a step runs it goes on by itself toward the step's end: four fifths of the
/// way in the time the step took last boot, then slower and slower, never past it, so it is never
/// still and never says a step is done before it is.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bar {
    pub shown: f32,
    pub target: f32,
    /// The step running: from, to, its expected seconds, the seconds since it began.
    run: Option<(f32, f32, f32, f32)>,
}

/// phai-display is ready for the screen: the bar fills in this many seconds first, so the person
/// sees it reach the end.
pub const FILL_SECS: f32 = 0.35;

impl Bar {
    pub fn aim(&mut self, k: f32) {
        self.target = self.target.max(k.clamp(0.0, 1.0));
        self.run = None;
    }

    /// A step begins at `from` and ends at `to`, expected to take `secs`.
    pub fn run(&mut self, from: f32, to: f32, secs: f32) {
        self.aim(from);
        let from = self.target;
        self.run = (to > from).then_some((from, to.min(1.0), secs.max(0.02), 0.0));
    }

    /// The last of the way, `dt` seconds later, the whole bar in [`FILL_SECS`]; true when full.
    pub fn fill(&mut self, dt: f32) -> bool {
        self.aim(1.0);
        self.shown = (self.shown + dt.max(0.0) / FILL_SECS).min(1.0);
        self.shown >= 1.0
    }

    /// `dt` seconds later.
    pub fn step(&mut self, dt: f32) {
        if let Some((from, to, secs, gone)) = self.run.as_mut() {
            *gone += dt.max(0.0);
            // 1 - e^-1.61 = 0.8 at the expected time
            self.target = self.target.max(*from + (*to - *from) * (1.0 - (-1.61 * *gone / *secs).exp()));
        }
        let f = (dt * 4.0).clamp(0.0, 1.0);
        let next = self.shown + (self.target - self.shown) * f;
        // close enough: there
        self.shown = if (self.target - next).abs() < 0.002 { self.target } else { next.max(self.shown) };
    }
}

/// Whether the boot screen speaks English: on the installer's CD (`live`), where no language has been
/// chosen yet and Thai cannot be assumed (the owner, 2026-12-21: "ตรงโหลด driver เอาเป็น ภาษาอังกฤษ"), or on a
/// machine whose person chose English (`language` 1 in /etc/phai/desktop.conf); else Thai.
pub fn english(live: bool, language: u8) -> bool {
    live || language == 1
}

/// Whether the shutdown screen speaks English: as the person chose on the installer's language page on the
/// CD (`chosen`, phai-init's [`phai_init::INSTALLER_LANGUAGE`]: `en` or `th`), so a restart after English
/// was chosen is English and after Thai is Thai (the owner, 2026-12-21); nothing chosen: as [`english`].
pub fn english_down(live: bool, language: u8, chosen: Option<&str>) -> bool {
    match chosen.map(str::trim) {
        Some("en") => true,
        Some("th") => false,
        _ => english(live, language),
    }
}

/// What the screen says for a line from phai-init: its own words `said` (Thai), or in English the
/// words for its step's name (phai-init's [`phai_init::splash_words_en`]). Nothing said: None.
pub fn words(said: &str, step: &str, english: bool) -> Option<String> {
    if said.is_empty() && step.is_empty() {
        return None;
    }
    Some(if english { phai_init::splash_words_en(step).to_string() } else if said.is_empty() { phai_init::splash_words(step).to_string() } else { said.to_string() })
}

/// What the screen says of a step that did not start, as phai-init said it (`said`) or in English.
pub fn failed_words(said: &str, step: &str, english: bool) -> String {
    if english {
        phai_init::splash_fail_words(step, true)
    } else {
        said.to_string()
    }
}

/// The trouble page's title: the desktop did not come after the boot (`late` false), or the boot
/// itself took too long.
pub fn trouble_title(late: bool, english: bool) -> &'static str {
    match (late, english) {
        (false, false) => "เข้าเดสก์ท็อปไม่สำเร็จ",
        (false, true) => "The desktop did not start",
        (true, false) => "เริ่มระบบนานผิดปกติ",
        (true, true) => "Starting is taking too long",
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

    /// The restart after ยกเลิกการติดตั้ง speaks the language chosen on the CD's language page.
    #[test]
    fn the_restart_speaks_the_language_chosen() {
        // the CD: English chosen, Thai chosen, nothing chosen yet (English, as its boot)
        assert!(english_down(true, 0, Some("en\n")));
        assert!(!english_down(true, 0, Some("th")));
        assert!(english_down(true, 0, None));
        // an installed machine: its person's language; a stray word in the file changes nothing
        assert!(!english_down(false, 0, None) && english_down(false, 1, None));
        assert!(!english_down(false, 0, Some("xx")) && english_down(true, 0, Some("")));
    }

    /// The installer's CD speaks English while the drivers load (no language chosen yet); an installed
    /// machine its person's language, Thai unless English was chosen.
    #[test]
    fn the_cd_boots_in_english() {
        assert!(english(true, 0) && english(true, 1) && english(false, 1) && !english(false, 0));
        let Some(Msg::Step(_, said, step, _, _)) = parse(&phai_init::splash_step_line(&["hwdrivers".to_string()], 0, &[])) else { panic!("not a step") };
        assert_eq!(words(&said, &step, true).as_deref(), Some("Loading drivers"));
        assert_eq!(words(&said, &step, false).as_deref(), Some("กำลังโหลดไดรเวอร์"));
        assert_eq!(words("", "", true), None, "nothing said: the words stay");
        let Some(Msg::Failed(said, step)) = parse(&phai_init::splash_fail_line("networking")) else { panic!("not a fail") };
        assert_eq!(failed_words(&said, &step, true), "networking did not start; going on");
        assert_eq!(failed_words(&said, &step, false), said);
        assert_eq!(trouble_title(false, true), "The desktop did not start");
        assert_eq!(trouble_title(true, false), "เริ่มระบบนานผิดปกติ");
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

    /// The drivers, 5 s of a 6 s boot: the bar is past half way before they are done, never still,
    /// never at their end while they run on, and full before the desktop takes the screen.
    #[test]
    fn the_bar_moves_while_a_step_runs() {
        let steps: Vec<String> = ["devfs", "hwdrivers", "networking"].iter().map(|s| s.to_string()).collect();
        let last = vec![("devfs".to_string(), 0.1), ("hwdrivers".to_string(), 5.0), ("networking".to_string(), 0.9)];
        let Some(Msg::Step(from, words, step, to, secs)) = parse(&phai_init::splash_step_line(&steps, 1, &last)) else { panic!("not a step") };
        assert_eq!((words.as_str(), step.as_str(), secs), ("กำลังโหลดไดรเวอร์", "hwdrivers", 5.0));
        let mut b = Bar::default();
        b.run(from, to, secs);
        let mut seen = vec![0.0];
        for _ in 0..150 {
            b.step(1.0 / 30.0);
            seen.push(b.shown);
        }
        assert!(seen.windows(2).all(|w| w[1] > w[0]), "moves at each picture");
        assert!(b.shown > 0.5 && b.shown < to, "{} of {to}", b.shown);
        // ten times as long as last time: still short of the end
        for _ in 0..1500 {
            b.step(1.0 / 30.0);
        }
        assert!(b.shown <= to);
        let mut n = 0;
        while !b.fill(1.0 / 30.0) {
            n += 1;
            assert!(n < 12, "full in {FILL_SECS} s");
        }
        // a step that ends where it begins, and a broken line, harm nothing
        b.run(0.5, 0.5, 0.0);
        b.step(1.0);
        assert_eq!(b.shown, 1.0);
        assert_eq!(parse("25\tก\tx\tbad\t3\n"), Some(Msg::Progress(0.025, "ก".into(), "x".into())));
    }
}
