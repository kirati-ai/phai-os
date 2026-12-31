//! The second key of the people who look after a machine (docs/decisions.md 2026-12-16 and 2026-12-31;
//! docs/phai-security-draft.md, ห0): a code from their phone after the password (TOTP, RFC 6238), and ten recovery codes
//! on paper for a phone that is lost. One place for all who ask or make it: the installer, the machine's own screen
//! (phai-display) and the admin pages (phaid), which are separate programs, so each change is made under a lock.
//!
//! Three files of /etc/phai, root's alone (0600), written whole through a file beside them, carried by the backups:
//! - `two-step`: `login<TAB>BASE32 secret<TAB>last step`; a code counts once, so the step used last is kept.
//! - `second.wrong`: `login<TAB>N TIME`: wrong codes in a row, there only while there are some ([`Place::check`]).
//! - `recovery`: `login<TAB>SALT TAG TAG...` ([`Spares`]): tags of the codes not used yet, never the codes.
//!
//! What if: a file is missing (nobody has one), too long or with broken lines (at most 64 KiB and 1,024 lines read; a
//! broken line is skipped, and kept out when the file is written again); a name with a tab or a line break (refused:
//! it would split a line); two programs at once (one at a time, by the lock); the power cut while writing (the old file
//! or the new, never half); a code that cannot be kept as used (refused: it could be used again).

#![forbid(unsafe_code)]

pub mod clock;
pub mod spare;

use phai_crypto::otp;
use spare::Spares;
use std::io::Write;
use std::path::{Path, PathBuf};

const MOST_BYTES: usize = 64 << 10;
const MOST_LINES: usize = 1024;

/// A login that can have a line.
fn name_ok(login: &str) -> bool {
    !login.is_empty() && login.len() <= 32 && !login.contains(['\t', '\n', '\r'])
}

/// Each line of `text` as (login, the rest).
fn lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let text = if text.len() > MOST_BYTES { &text[..text.floor_char_boundary(MOST_BYTES)] } else { text };
    text.lines().take(MOST_LINES).filter_map(|l| l.split_once('\t')).filter(|(l, _)| name_ok(l))
}

/// The rest of a line of `two-step`: the secret and the step used last.
fn phone(rest: &str) -> Option<(Vec<u8>, Option<u64>)> {
    let (secret, last) = rest.split_once('\t').unwrap_or((rest, ""));
    let secret = otp::from_base32(secret).filter(|s| (10..=64).contains(&s.len()))?;
    Some((secret, last.trim().parse().ok()))
}

/// The rest of a line of `second.wrong`: how many wrong in a row, and when the last was.
fn tried(rest: &str) -> Option<(u32, u64)> {
    let (n, at) = rest.split_once(' ')?;
    Some((n.parse().ok()?, at.trim().parse().ok()?))
}

/// The line of a phone's key, as the file has it.
pub fn phone_line(login: &str, secret: &[u8], used: u64) -> String {
    format!("{login}\t{}\t{used}\n", otp::base32(secret))
}

/// The line of a person's recovery codes, as the file has it.
pub fn spare_line(login: &str, s: &Spares) -> String {
    format!("{login}\t{}\n", s.text())
}

/// The address an authenticator app reads from a QR (Key Uri Format): `login` as the label, `issuer` (the machine), the
/// secret in base32. SHA-1, 6 digits and 30 s are what every app takes when nothing is said, so the QR stays small.
pub fn uri(issuer: &str, login: &str, secret: &[u8]) -> String {
    fn enc(s: &str) -> String {
        s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_') { String::from(b as char) } else { format!("%{b:02X}") }).collect()
    }
    format!("otpauth://totp/{}?secret={}&issuer={}", enc(login), otp::base32(secret), enc(issuer))
}

/// The secret as people type it: base32 in groups of four.
pub fn grouped(secret: &[u8]) -> String {
    otp::base32(secret).as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

/// What a typed code was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Was {
    /// The phone's code, now used.
    Phone,
    /// A recovery code, now used up; how many are left.
    Spare(usize),
    /// Neither.
    Wrong,
    /// Too many wrong ones in a row: the phone's codes are not looked at for this many seconds more (a recovery code is).
    Wait(u64),
}

/// Wrong codes in a row before each next one waits.
pub const FREE: u32 = 5;

/// The wait after `wrong` in a row: 30 s, doubled each time, 15 minutes at most. One who has the password then gets about 100
/// tries a day at three right numbers in a million (RFC 4226 7.3); without it a day of a try a second is one chance in four.
fn wait(wrong: u32) -> u64 {
    if wrong < FREE { 0 } else { (30u64 << (wrong - FREE).min(5)).min(900) }
}

/// What a person who must wait is told, in Thai (the admin pages, the screen).
pub fn wait_words(secs: u64) -> String {
    let (n, unit) = if secs < 60 { (secs.max(1), "วินาที") } else { (secs.div_ceil(60), "นาที") };
    format!("ผิดหลายครั้ง รออีก {n} {unit} หรือใช้รหัสกู้คืน")
}

/// Where the files are.
#[derive(Debug, Clone)]
pub struct Place(PathBuf);

impl Place {
    /// This machine's: /etc/phai.
    pub fn here() -> Place {
        Place("/etc/phai".into())
    }

    /// The files in `dir`.
    pub fn at(dir: impl Into<PathBuf>) -> Place {
        Place(dir.into())
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }

    /// `login`'s phone: its secret and the step used last. None: not set up.
    pub fn phone(&self, login: &str) -> Option<(Vec<u8>, Option<u64>)> {
        lines(&self.read("two-step")).find(|(l, _)| *l == login).and_then(|(_, r)| phone(r))
    }

    /// `login`'s recovery codes not used yet. None: they were never given any.
    pub fn spares(&self, login: &str) -> Option<Spares> {
        lines(&self.read("recovery")).find(|(l, _)| *l == login).and_then(|(_, r)| Spares::parse(r))
    }

    /// `login` has a second key, so their password alone opens nothing: a line of either file is theirs, even a broken one.
    /// A file that is there and cannot be read: yes, for nobody knows.
    pub fn has(&self, login: &str) -> bool {
        ["two-step", "recovery"].iter().any(|f| match std::fs::read(self.0.join(f)) {
            Ok(b) => lines(&String::from_utf8_lossy(&b)).any(|(l, _)| l == login),
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        })
    }

    /// Keeps `login`'s phone (None: cleared, to be set up again).
    pub fn keep_phone(&self, login: &str, kept: Option<(&[u8], u64)>) -> Result<(), String> {
        let _one = self.lock()?;
        self.put_phone(login, kept)
    }

    /// Keeps `login`'s recovery codes, in place of those before.
    pub fn keep_spares(&self, login: &str, kept: Option<&Spares>) -> Result<(), String> {
        let _one = self.lock()?;
        self.put_spares(login, kept)
    }

    /// `typed` as `login`'s code at `now`: the phone's, or a recovery code; either counts once, kept as used before this says
    /// so. Wrong ones in a row are counted for each person, for every program together, and past [`FREE`] the next waits.
    /// Err: it could not be kept (nobody is let in then).
    pub fn check(&self, login: &str, typed: &str, now: u64) -> Result<Was, String> {
        let _one = self.lock()?;
        let (wrong, at) = lines(&self.read("second.wrong")).find(|(l, _)| *l == login).and_then(|(_, r)| tried(r)).unwrap_or((0, 0));
        // a clock put back since: waited from now, never for the years between
        let more = (at + wait(wrong)).saturating_sub(now).min(wait(wrong));
        if let Some((secret, last)) = self.phone(login).filter(|_| more == 0) {
            if let Some(step) = otp::check(&secret, typed, now, last) {
                self.put_phone(login, Some((&secret, step)))?;
                self.wrongs(login, 0, now)?;
                return Ok(Was::Phone);
            }
        }
        // eight letters: the memory-hard check is not run for six digits
        if spare::plain(typed).is_some() {
            if let Some(mut s) = self.spares(login) {
                if let Some(i) = s.find(typed) {
                    s.tags.remove(i);
                    self.put_spares(login, Some(&s))?;
                    self.wrongs(login, 0, now)?;
                    return Ok(Was::Spare(s.tags.len()));
                }
            }
        }
        if more > 0 {
            return Ok(Was::Wait(more));
        }
        self.wrongs(login, wrong.saturating_add(1), now)?;
        Ok(Was::Wrong)
    }

    /// `login`'s wrong codes in a row, the last at `now`; 0 takes the line away.
    fn wrongs(&self, login: &str, n: u32, now: u64) -> Result<(), String> {
        if n == 0 && !lines(&self.read("second.wrong")).any(|(l, _)| l == login) {
            return Ok(());
        }
        self.put("second.wrong", login, (n > 0).then(|| format!("{login}\t{n} {now}\n")), |r| tried(r).is_some())
    }

    /// A person gone: their lines go too, so a new person given the same name later never takes the old phone's codes. No
    /// file, nothing to do.
    pub fn forget(&self, login: &str) -> Result<(), String> {
        if self.0.join("two-step").exists() {
            self.keep_phone(login, None)?;
        }
        if self.0.join("recovery").exists() {
            self.keep_spares(login, None)?;
        }
        let _one = if self.0.join("second.wrong").exists() { self.lock()? } else { return Ok(()) };
        self.wrongs(login, 0, 0)?;
        Ok(())
    }

    fn put_phone(&self, login: &str, kept: Option<(&[u8], u64)>) -> Result<(), String> {
        self.put("two-step", login, kept.map(|(s, used)| phone_line(login, s, used)), |r| phone(r).is_some())
    }

    fn put_spares(&self, login: &str, kept: Option<&Spares>) -> Result<(), String> {
        self.put("recovery", login, kept.map(|s| spare_line(login, s)), |r| Spares::parse(r).is_some())
    }

    /// `file` with `login`'s line made `line` (None: taken away); the other good lines as they were.
    fn put(&self, file: &str, login: &str, line: Option<String>, good: impl Fn(&str) -> bool) -> Result<(), String> {
        if !name_ok(login) {
            return Err(format!("not a name for the second key: {login:?}"));
        }
        let mut out: String = lines(&self.read(file)).filter(|(l, r)| *l != login && good(r)).map(|(l, r)| format!("{l}\t{r}\n")).collect();
        out += &line.unwrap_or_default();
        let at = self.0.join(file);
        write_whole(&at, &out).map_err(|e| format!("{}: {e}", at.display()))
    }

    /// One change at a time, whichever program makes it; let go when dropped.
    fn lock(&self) -> Result<std::fs::File, String> {
        let at = self.0.join("second.lock");
        let said = |e: std::io::Error| format!("{}: {e}", at.display());
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let f = o.open(&at).map_err(said)?;
        f.lock().map_err(said)?;
        Ok(f)
    }
}

/// `text` at `path`, root's alone, through a file beside it renamed over it.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("new");
    // one left by a stop midway would keep its own mode
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: &[u8] = b"12345678901234567890";

    fn place(name: &str) -> Place {
        let d = std::env::temp_dir().join(format!("phai-second-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Place::at(d)
    }

    /// Someone with the password tries numbers all day: about a hundred of them, whichever program is asked.
    #[test]
    fn guessing_is_slow() {
        let p = place("guess");
        p.keep_phone("rung", Some((K, 1))).unwrap();
        let t0 = 1_800_000_000u64;
        let bad = |t: u64| if otp::totp(K, t) == "000000" { "111111" } else { "000000" };
        let mut looked = 0;
        for t in (t0..t0 + 86_400).step_by(60) {
            looked += u32::from(p.check("rung", bad(t), t).unwrap() == Was::Wrong);
        }
        assert!((90..=110).contains(&looked), "{looked}");
        // the right number waits as well; another person does not
        let t = t0 + 86_400;
        assert!(matches!(p.check("rung", &otp::totp(K, t), t), Ok(Was::Wait(1..=900))), "{}", p.read("second.wrong"));
        p.keep_phone("noi", Some((K, 1))).unwrap();
        assert_eq!(p.check("noi", &otp::totp(K, t), t), Ok(Was::Phone));
        // the paper does not wait, and ends the waiting
        let codes = spare::codes(&(0..5u8).flat_map(|i| phai_crypto::md::hmac_sha1(b"kernel", &[i])).collect::<Vec<_>>());
        p.keep_spares("rung", Some(&Spares::of(&codes, [5; 16]).unwrap())).unwrap();
        assert_eq!(p.check("rung", &codes[3], t), Ok(Was::Spare(9)));
        assert_eq!(p.check("rung", &otp::totp(K, t), t), Ok(Was::Phone));
        assert_eq!(p.read("second.wrong"), "");
        // a clock put back by years: the wait is minutes still
        for _ in 0..FREE {
            assert_eq!(p.check("rung", bad(t), t), Ok(Was::Wrong));
        }
        assert_eq!(p.check("rung", bad(t), t - 90_000_000), Ok(Was::Wait(30)));
    }

    #[test]
    fn the_phone_line_by_line() {
        let p = place("lines");
        p.forget("rung").unwrap();
        assert!(!p.0.join("two-step").exists(), "no file made for nobody");
        p.keep_phone("rung", Some((K, 59_866_666))).unwrap();
        assert_eq!(p.read("two-step"), format!("rung\t{}\t59866666\n", otp::base32(K)), "the form phaid has kept since 2026-12-16");
        assert_eq!(p.phone("rung"), Some((K.to_vec(), Some(59_866_666))));
        assert_eq!(p.phone("noi"), None);
        assert!(p.has("rung") && !p.has("noi"));
        std::fs::write(p.0.join("recovery"), b"noi\tbroken \xff\n").unwrap();
        assert!(p.has("noi") && p.spares("noi").is_none(), "a broken line is no way in");
        std::fs::remove_file(p.0.join("recovery")).unwrap();
        std::fs::create_dir(p.0.join("recovery")).unwrap();
        assert!(p.has("somchai"), "not to be read: asked");
        std::fs::remove_dir(p.0.join("recovery")).unwrap();
        // another added, the first kept, a broken line dropped, one taken away
        std::fs::write(p.0.join("two-step"), format!("{}broken line\nx\tNOT*B32\t1\n", p.read("two-step"))).unwrap();
        p.keep_phone("noi", Some((&[9u8; 20], 5))).unwrap();
        assert_eq!(p.read("two-step").lines().count(), 2, "{}", p.read("two-step"));
        p.forget("rung").unwrap();
        assert!(p.phone("rung").is_none() && p.phone("noi").is_some());
        for bad in ["", "a\tb", "a\nb", &"x".repeat(33)] {
            assert!(p.keep_phone(bad, Some((K, 1))).is_err(), "{bad:?}");
        }
        // a huge file: only its first 64 KiB, at most 1,024 lines
        let many: String = (0..5000).map(|i| format!("u{i}\t{}\t1\n", otp::base32(K))).collect();
        assert_eq!(lines(&many).count(), MOST_LINES);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(p.0.join("two-step")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&p.0);
    }

    #[test]
    fn each_code_counts_once() {
        let p = place("once");
        let now = 1_798_700_000;
        assert_eq!(p.check("rung", &otp::totp(K, now), now), Ok(Was::Wrong), "not set up: no code is right");
        p.keep_phone("rung", Some((K, 0))).unwrap();
        let codes = spare::codes(&(0..100u8).map(|i| i.wrapping_mul(37)).collect::<Vec<_>>());
        p.keep_spares("rung", Spares::of(&codes[..3], [4; 16]).as_ref()).unwrap();
        assert_eq!(p.check("rung", &otp::totp(K, now), now), Ok(Was::Phone));
        assert_eq!(p.check("rung", &otp::totp(K, now), now), Ok(Was::Wrong), "seen over a shoulder");
        assert_eq!(p.check("noi", &codes[0], now), Ok(Was::Wrong), "another person's");
        assert_eq!(p.check("rung", &codes[1], now), Ok(Was::Spare(2)));
        assert_eq!(p.check("rung", &codes[1], now), Ok(Was::Wrong), "used up");
        assert_eq!(p.check("rung", &codes[0], now), Ok(Was::Spare(1)));
        assert_eq!(p.check("rung", &codes[2], now), Ok(Was::Spare(0)));
        assert_eq!(p.spares("rung").map(|s| s.tags.len()), Some(0), "had them, and used them all");
        p.forget("rung").unwrap();
        assert!(p.phone("rung").is_none() && p.spares("rung").is_none());
        let _ = std::fs::remove_dir_all(&p.0);
    }

    /// The same code from many at once: one is let in.
    #[test]
    fn one_code_in_many_hands() {
        let p = place("many");
        let now = 1_798_700_000;
        p.keep_phone("rung", Some((K, 0))).unwrap();
        let code = otp::totp(K, now);
        let right = std::thread::scope(|s| {
            let all: Vec<_> = (0..8).map(|_| s.spawn(|| p.check("rung", &code, now))).collect();
            all.into_iter().map(|t| t.join().unwrap()).filter(|r| *r == Ok(Was::Phone)).count()
        });
        assert_eq!(right, 1);
        let _ = std::fs::remove_dir_all(&p.0);
    }

    #[test]
    fn what_the_phone_reads() {
        let u = uri("เซิร์ฟเวอร์ไผ่ · office-1", "somchai", K);
        assert!(u.starts_with("otpauth://totp/somchai?secret=GEZDGNBV") && u.is_ascii(), "{u}");
        assert!(u.ends_with("%E0%B9%84%E0%B8%9C%E0%B9%88%20%C2%B7%20office-1"), "{u}");
        assert_eq!(grouped(b"foobar"), "MZXW 6YTB OI");
    }
}
