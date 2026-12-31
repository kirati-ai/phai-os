//! The installer's two pages after the person (docs/phai-security-draft.md, ห0; the owner, 2026-12-31): the second key, a
//! code from the phone's authenticator app (setup_two_step.phf, page 11), and ten recovery codes to write down
//! (setup_recovery.phf, page 12: shown, then one of them typed back from the paper). A server cannot go on without
//! them; the desktop may leave them for later.
//!
//! What if: the person goes back and changes their login (a new secret and new codes: the old label would name
//! another); goes back and changes nothing (what was done holds, and is not asked again); the machine's clock is
//! wrong (the right code never matches: with a second code the clock's error is found, [`Second::clock`]); the same
//! code is typed twice; the kernel gives no random bytes (said, nothing made up).

use phai_surface::Live;

/// The second key as the installer has it, in memory only until the install starts.
#[derive(Debug, Clone, Default)]
pub struct Second {
    /// Whose it is: login and machine, as the QR says them.
    whose: (String, String),
    pub secret: Vec<u8>,
    /// The step of the code that was right: set up.
    pub used: Option<u64>,
    pub code: String,
    /// The recovery codes, and that one was typed back.
    pub codes: Vec<String>,
    pub written: bool,
    /// Page 12: the codes hidden and the `ask`th (from 0) asked.
    pub asking: bool,
    pub ask: usize,
    pub typed: String,
    /// The code typed before this one, that was not right: with the next the clock's error can be found.
    before: String,
    /// The machine's clock is this many seconds behind the phone's (negative: ahead), and ยืนยัน is แก้นาฬิกา.
    pub drift: Option<i64>,
    /// ไว้ทีหลัง (the desktop only).
    pub later: bool,
    qr: Option<phai_surface::painted::Painted>,
}

/// The QR (`side` modules a side, R G B A each), drawn at the screen's own pixels whatever its scale.
struct Qr {
    side: usize,
    px: Vec<u8>,
}

/// It on white, `n` pixels a side: every module the same whole number of them, with the quiet zone around (ISO/IEC 18004:
/// four modules).
fn drawn(q: &Qr, n: usize) -> Vec<u8> {
    let k = (n / (q.side + 8)).max(1);
    let from = n.saturating_sub(q.side * k) / 2;
    let mut out = vec![255u8; n * n * 4];
    for (i, o) in out.chunks_exact_mut(4).enumerate() {
        if let (Some(x), Some(y)) = ((i % n).checked_sub(from).map(|v| v / k).filter(|v| *v < q.side), (i / n).checked_sub(from).map(|v| v / k).filter(|v| *v < q.side)) {
            o.copy_from_slice(&q.px[(y * q.side + x) * 4..][..4]);
        }
    }
    out
}

impl phai_surface::painted::Paints for Qr {
    fn draw(&self, p: &mut dyn phai_surface::Painter, r: phai_surface::Rect) {
        // the size the painter takes as made for the screen: not scaled again
        let n = (r.w.min(r.h) as f32 * p.scale()).round().clamp(1.0, 4096.0) as usize;
        p.image(&drawn(self, n), n, n, r);
    }
}

impl Second {
    /// The secret, the QR and the codes made for `login` on `machine` from 128 random bytes; nothing when they are made.
    pub fn begin(&mut self, login: &str, machine: &str, issuer: &str, rnd: &[u8; 128]) {
        let whose = (login.to_string(), machine.to_string());
        if self.whose == whose && !self.secret.is_empty() {
            return;
        }
        *self = Second { whose, secret: rnd[..20].to_vec(), codes: phai_second::spare::codes(&rnd[20..120]), ask: usize::from(rnd[127]) % 10, ..Second::default() };
        let uri = phai_second::uri(&format!("{issuer} · {machine}"), login, &self.secret);
        self.qr = phai_qr::encode(uri.as_bytes(), phai_qr::Level::L).ok().map(|c| {
            let (side, px) = c.to_rgba(0);
            phai_surface::painted::Painted::new(Qr { side, px: px.to_vec() })
        });
    }

    /// The QR on the page.
    pub fn show(&self, live: &mut Live) {
        if let Some(q) = &self.qr {
            live.painted.insert("qr".into(), q.clone());
        }
    }

    /// All of it done.
    pub fn done(&self) -> bool {
        self.used.is_some() && self.written
    }

    /// The phone's code typed, at `now`. Err: what to say.
    pub fn confirm(&mut self, now: u64, en: bool) -> Result<(), String> {
        let code = std::mem::take(&mut self.code);
        if let Some(step) = phai_crypto::otp::check(&self.secret, &code, now, None) {
            (self.used, self.before, self.drift) = (Some(step), String::new(), None);
            return Ok(());
        }
        let before = std::mem::replace(&mut self.before, code);
        self.drift = phai_second::clock::off(&self.secret, &before, &self.before, now, MADE);
        Err(match self.drift {
            Some(d) if en => format!("This computer's clock is off by {}", apart(d, en)),
            Some(d) => format!("รหัสถูก แต่นาฬิกาเครื่องนี้คลาดไป {}", apart(d, en)),
            None if en => "Not right. Wait for the next number, then type it".into(),
            None => "ยังไม่ตรง รอให้แอปเปลี่ยนเลข แล้วพิมพ์เลขใหม่".into(),
        })
    }

    /// The clock was put right: the last code typed stands to be looked at again.
    pub fn clock_right(&mut self) {
        (self.drift, self.code) = (None, std::mem::take(&mut self.before));
    }

    /// The recovery code typed back is the one asked.
    pub fn typed_back(&mut self) -> bool {
        use phai_second::spare::plain;
        let right = plain(&self.typed).is_some() && plain(&self.typed) == self.codes.get(self.ask).and_then(|c| plain(c));
        self.written |= right;
        if right {
            self.typed.clear();
        }
        right
    }

    /// The lines of the installer's answers: the phone's secret and the recovery codes' tags, never the codes. Empty when it
    /// was left for later.
    pub fn answers(&self, salt: [u8; 16]) -> Result<String, &'static str> {
        let (Some(used), true) = (self.used, self.written) else { return Ok(String::new()) };
        let spares = phai_second::spare::Spares::of(&self.codes, salt).ok_or("no memory for the recovery codes")?;
        Ok(format!("two_step = {} {used}\nrecovery = {}\n", phai_crypto::otp::base32(&self.secret), spares.text()))
    }
}

/// When this was written (2026-12-31): no clock is right that says an earlier day.
const MADE: u64 = 1_798_675_200;

/// How far apart two clocks are, as people say it.
fn apart(secs: i64, en: bool) -> String {
    let m = (secs.unsigned_abs() + 30) / 60;
    let (d, h, m) = (m / 1440, m / 60 % 24, m % 60);
    let say = |n: u64, th: &str, one: &str| if en { format!("{n} {one}{}", if n == 1 { "" } else { "s" }) } else { format!("{n} {th}") };
    match (d, h, m) {
        (2.., _, _) => say(d, "วัน", "day"),
        (_, 0, _) if d == 0 => say(m.max(1), "นาที", "minute"),
        (_, _, 0) => say(d * 24 + h, "ชั่วโมง", "hour"),
        _ => format!("{} {}", say(d * 24 + h, "ชั่วโมง", "hour"), say(m, "นาที", "minute")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = MADE + 20 * 86_400;

    fn made() -> Second {
        let mut s = Second::default();
        s.begin("rung", "office-1", "เซิร์ฟเวอร์ไผ่", &std::array::from_fn(|i| phai_crypto::md::hmac_sha1(b"kernel", &[i as u8])[0]));
        s
    }

    #[test]
    fn made_once_for_one_person() {
        let mut s = made();
        assert_eq!((s.secret.len(), s.codes.len()), (20, 10));
        assert!(s.ask < 10 && !s.done());
        let (secret, codes) = (s.secret.clone(), s.codes.clone());
        s.begin("rung", "office-1", "เซิร์ฟเวอร์ไผ่", &[9; 128]);
        assert_eq!((&s.secret, &s.codes), (&secret, &codes), "gone back and on: the same QR, already scanned");
        s.used = Some(1);
        s.begin("somsri", "office-1", "เซิร์ฟเวอร์ไผ่", &std::array::from_fn(|i| i as u8));
        assert!(s.secret != secret && s.used.is_none(), "another person: their own");
        // the longest names still give a QR
        let long = "ก".repeat(63);
        s.begin(&"x".repeat(32), &long, "เซิร์ฟเวอร์ไผ่", &[1; 128]);
        assert!(s.qr.is_some());
    }

    /// Every module as wide as the next at each scale of a screen, with four of them white around (three of the longest names').
    #[test]
    fn the_qr_at_every_scale() {
        for side in [45, 53, 57] {
            let q = Qr { side, px: (0..side * side).flat_map(|i| [if i % 2 == 0 { 0 } else { 255 }, 0, 0, 255]).collect() };
            for n in [204, 255, 306, 357, 408, 1] {
                let px = drawn(&q, n);
                assert_eq!(px.len(), n * n * 4);
                if n == 1 {
                    continue;
                }
                let k = n / (side + 8);
                let from = (n - side * k) / 2;
                assert!(k >= 3 && from >= 4 * k, "{side} at {n}: {k} pixels, {from} around");
                let at = |x: usize| px[(from * n + x) * 4 + 1];
                assert!((0..from).all(|x| at(x) == 255) && (from..from + side * k).all(|x| at(x) == 0) && (from + side * k..n).all(|x| at(x) == 255));
            }
        }
    }

    #[test]
    fn the_code_the_clock_and_the_paper() {
        let mut s = made();
        let k = s.secret.clone();
        let code = |t: u64| phai_crypto::otp::totp(&k, t);
        assert_eq!(s.answers([1; 16]).unwrap(), "", "left for later: nothing for the installer");
        // the machine seven hours behind: the first right code is refused, the next tells why
        let wrong = NOW - 7 * 3600;
        s.code = code(NOW);
        assert!(s.confirm(wrong, false).unwrap_err().contains("รอให้แอปเปลี่ยนเลข") && s.drift.is_none() && s.code.is_empty());
        s.code = code(NOW + 30);
        let said = s.confirm(wrong + 30, false).unwrap_err();
        assert!(said.contains("คลาดไป 7 ชั่วโมง"), "{said}");
        let fixed = (wrong as i64 + 30 + s.drift.unwrap()) as u64;
        s.clock_right();
        assert_eq!(s.confirm(fixed, false), Ok(()), "the same code, by the clock put right");
        // the paper: the one asked and no other
        s.typed = s.codes[(s.ask + 1) % 10].clone();
        assert!(!s.typed_back() && !s.done());
        s.typed = s.codes[s.ask].to_lowercase();
        assert!(s.typed_back() && s.done());
        let a = s.answers([1; 16]).unwrap();
        assert!(!s.codes.iter().any(|c| a.contains(&c.replace('-', ""))), "never the codes");
        let full = phai_install::answers::parse(&format!("disk = /dev/sda\nerase = yes\nuser = rung\n{a}")).unwrap().user.unwrap();
        assert_eq!(full.phone.unwrap().0, k);
        assert_eq!(full.spares.unwrap().find(&s.codes[4]), Some(4));
    }

    #[test]
    fn how_far_a_clock_is_off() {
        for (s, th, en) in [(7 * 3600, "7 ชั่วโมง", "7 hours"), (-3600, "1 ชั่วโมง", "1 hour"), (90, "2 นาที", "2 minutes"), (20, "1 นาที", "1 minute"), (5 * 3600 + 1800, "5 ชั่วโมง 30 นาที", "5 hours 30 minutes"), (86_400, "24 ชั่วโมง", "24 hours"), (400 * 86_400, "400 วัน", "400 days")] {
            assert_eq!((apart(s, false).as_str(), apart(s, true).as_str()), (th, en));
        }
    }
}
