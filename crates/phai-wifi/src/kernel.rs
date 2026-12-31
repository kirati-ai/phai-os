//! Phai Kernel's own Wi-Fi, asked through /dev/phai-wifi (phai-kernel's `phai_iwm::desk`): one order a write, its state a read. The kernel
//! never gets the password: the key WPA2 makes of name and password (IEEE 802.11, J.4.1) is made here. A network that let us in is
//! remembered as iwd's profile is (iwd.network(5), read by root alone), so what one of the two knows the other does.

use crate::{profile_text, Net, Station};
use phai_crypto::pbkdf2::{pbkdf2, Hash};
use phai_dbus::Error;

pub const DOOR: &str = "/dev/phai-wifi";
/// The device's path here: the kernel drives one card.
const CARD: &str = "wlan0";

/// The state as it was read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// "connected", "connecting", "disconnected", "off"; "" where there is no card.
    pub state: String,
    pub scanning: bool,
    /// The network wanted.
    pub on: Option<String>,
    /// How many joins were asked, and what came of the last.
    pub asked: u32,
    pub said: String,
    /// Name, signal, channel, whether with a password; the strongest of each name alone, strongest first.
    pub nets: Vec<(String, i32, u8, bool)>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// A name; bytes that are no UTF-8 cannot be shown nor asked for by a person.
fn unhex(s: &str) -> Option<String> {
    let b: Option<Vec<u8>> = s.as_bytes().chunks(2).map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()).collect();
    String::from_utf8(b?).ok().filter(|n| !n.is_empty() && !n.chars().any(char::is_control))
}

pub fn read(text: &str) -> State {
    let mut s = State::default();
    for l in text.lines() {
        let (word, rest) = l.split_once(' ').unwrap_or((l, ""));
        match word {
            "state" => s.state = rest.into(),
            "scanning" => s.scanning = rest == "1",
            "on" => s.on = unhex(rest),
            "asked" => {
                let (n, said) = rest.split_once(' ').unwrap_or((rest, ""));
                (s.asked, s.said) = (n.parse().unwrap_or(0), said.into());
            }
            "net" => {
                let f: Vec<&str> = rest.split(' ').collect();
                if let [name, signal, channel, kind] = f[..] {
                    if let (Some(name), Ok(signal), Ok(channel)) = (unhex(name), signal.parse(), channel.parse()) {
                        if !s.nets.iter().any(|n| n.0 == name) {
                            s.nets.push((name, signal, channel, kind == "psk"));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    s
}

/// The state as the page and the console show it. `known`: the profile's path of a remembered network.
pub fn shown(s: &State, known: impl Fn(&str) -> Option<String>) -> (Vec<Station>, Vec<Net>) {
    if s.state.is_empty() {
        return (vec![], vec![]);
    }
    let path = |n: &str| format!("{CARD}/{}", hex(n.as_bytes()));
    let here = |n: &str| s.state == "connected" && s.on.as_deref() == Some(n);
    let mut nets: Vec<Net> = s
        .nets
        .iter()
        .map(|(n, signal, _, psk)| Net {
            path: path(n),
            name: n.clone(),
            kind: if *psk { "psk" } else { "open" }.into(),
            connected: here(n),
            known: known(n),
            device: CARD.into(),
            dbm: Some(*signal),
        })
        .collect();
    nets.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.dbm.cmp(&a.dbm)).then(a.name.cmp(&b.name)));
    let st = Station { path: CARD.into(), iface: CARD.into(), powered: s.state != "off", state: s.state.clone(), connected: s.on.as_deref().map(path), scanning: s.scanning };
    (vec![st], nets)
}

/// The order that joins `name`: the key made here, 4,096 rounds twice.
pub fn join_order(name: &str, pass: &str) -> Result<Vec<u8>, &'static str> {
    if !(1..=32).contains(&name.len()) {
        return Err("a network's name has 1 to 32 bytes");
    }
    // The same rules as the profile's.
    profile_text(pass)?;
    let mut key = [0u8; 32];
    if pass.len() == 64 {
        for (b, p) in key.iter_mut().zip(pass.as_bytes().chunks(2)) {
            *b = std::str::from_utf8(p).ok().and_then(|p| u8::from_str_radix(p, 16).ok()).ok_or("a key has 64 hex digits")?;
        }
    } else if pass.is_ascii() {
        pbkdf2(Hash::Sha1, pass.as_bytes(), name.as_bytes(), 4096, &mut key);
    } else {
        return Err("a WPA2 password has only ASCII characters");
    }
    let mut hexed = hex(&key);
    let line = format!("join {} {hexed}\n", hex(name.as_bytes())).into_bytes();
    phai_crypto::zeroize(&mut key);
    let mut b = std::mem::take(&mut hexed).into_bytes();
    phai_crypto::zeroize(&mut b);
    Ok(line)
}

/// What came of a join, in the names iwd's errors have, so that `error_words` says both alike.
pub fn said_error(said: &str) -> Error {
    let remote = |n: &str| Error::Remote { name: format!("os.phai.Wifi.{n}"), message: said.into() };
    match said.split(' ').next().unwrap_or("") {
        "password" => remote("Password"),
        "not-heard" => remote("NotFound"),
        "open" | "too-new" | "other-kind" | "changed" => remote("NotSupported"),
        "no-answer" | "refused" | "put-out" | "gone" => Error::Io(format!("the access point did not let us in in time ({said})")),
        "broken" | "fell" => remote("Broken"),
        _ => remote("Failed"),
    }
}

/// A remembered password, from its profile's text.
pub fn pass_of(profile: &str) -> Option<&str> {
    profile.lines().find_map(|l| l.strip_prefix("Passphrase=").or_else(|| l.strip_prefix("PreSharedKey=")))
}

/// Joining the remembered network once the machine is on: the kernel keeps to it from then on by itself, so this ends with the first
/// network anybody joined, and a person who leaves it is not led back.
#[derive(Debug, Default)]
pub struct Auto {
    done: bool,
    tries: u32,
    next: u64,
}

/// What is to be done now.
#[derive(Debug, PartialEq)]
pub enum Do {
    Nothing,
    Scan,
    Join(String),
}

pub const AUTO_GAP_S: u64 = 30;
/// The first tries come sooner: an access point that still holds this machine's last connection (it was switched off by its button)
/// refuses the first asking, and takes the next one a few seconds after (the owner's new PC, 2026-12-31: 30 s without its network).
pub const AUTO_SOON_S: u64 = 8;
pub const AUTO_SOON: u32 = 4;
pub const AUTO_TRIES: u32 = 20;

impl Auto {
    /// Wi-Fi was turned on again (airplane mode ended: 2026-12-28, the Dell stayed without its network): as when the machine came on.
    pub fn again(&mut self) {
        *self = Auto::default();
    }

    pub fn look(&mut self, s: &State, known: impl Fn(&str) -> bool, now: u64) -> Do {
        // A join asked for by someone else than us.
        if s.state == "connected" || (s.state == "connecting" && self.tries == 0) || s.state == "off" {
            self.done = true;
        }
        if self.done || s.state != "disconnected" || s.scanning || now < self.next {
            return Do::Nothing;
        }
        if self.tries >= AUTO_TRIES {
            self.done = true;
            return Do::Nothing;
        }
        self.next = now + if self.tries < AUTO_SOON { AUTO_SOON_S } else { AUTO_GAP_S };
        match s.nets.iter().find(|n| n.3 && known(&n.0)) {
            Some(n) => {
                self.tries += 1;
                Do::Join(n.0.clone())
            }
            // Looked for again only while there is something to look for.
            None if known("") => {
                self.tries += 1;
                Do::Scan
            }
            None => Do::Nothing,
        }
    }
}

#[cfg(unix)]
pub use door::Door;

#[cfg(unix)]
mod door {
    use super::*;
    use crate::{profile_file, STORAGE};
    use std::time::{Duration, Instant};

    /// Root's folder: nobody else can say it.
    const TURNED_ON: &str = "/run/phai-wifi.on";

    /// The kernel's own, with the profiles on the disk.
    pub struct Door;

    fn profile(name: &str) -> String {
        format!("{STORAGE}/{}", profile_file(name, "psk"))
    }

    impl Door {
        pub fn there() -> bool {
            std::path::Path::new(DOOR).exists()
        }

        /// Told by who turns the card on or off: the watcher looks every 2 s and may miss a card that was off for one.
        pub fn turned(on: bool) {
            let _ = if on { std::fs::write(TURNED_ON, "") } else { std::fs::remove_file(TURNED_ON) };
        }

        /// Whether the card was turned on since this was last asked.
        pub fn was_turned_on() -> bool {
            std::path::Path::new(TURNED_ON).exists() && std::fs::remove_file(TURNED_ON).is_ok()
        }

        pub fn state() -> Result<State, Error> {
            std::fs::read_to_string(DOOR).map(|t| read(&t)).map_err(no)
        }

        pub fn look() -> Result<(Vec<Station>, Vec<Net>), Error> {
            Ok(shown(&Door::state()?, |n| Some(profile(n)).filter(|f| std::path::Path::new(f).exists())))
        }

        /// Whether a network is remembered; "": any.
        pub fn known(name: &str) -> bool {
            match name {
                "" => std::fs::read_dir(STORAGE).is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "psk"))),
                n => std::path::Path::new(&profile(n)).exists(),
            }
        }

        pub fn order(line: &[u8]) -> Result<(), Error> {
            use std::io::Write;
            // One write whole: an order in two is none.
            let mut f = std::fs::OpenOptions::new().write(true).open(DOOR).map_err(no)?;
            match f.write(line) {
                Ok(n) if n == line.len() => Ok(()),
                Ok(_) => Err(Error::Io("half an order".into())),
                Err(e) => Err(no(e)),
            }
        }

        /// Joined, or why not. The password: `pass`, else the remembered one; kept once it let us in.
        pub fn join(name: &str, kind: &str, pass: Option<&str>) -> Result<(), Error> {
            if kind != "psk" {
                return Err(said_error("open"));
            }
            let kept = std::fs::read_to_string(profile(name)).ok();
            let pass = pass.or(kept.as_deref().and_then(pass_of)).ok_or(Error::Remote { name: "os.phai.Wifi.NoAgent".into(), message: String::new() })?;
            let mut line = join_order(name, pass).map_err(|e| Error::Remote { name: "os.phai.Wifi.Password".into(), message: e.into() })?;
            let before = Door::state()?.asked;
            let r = Door::order(&line);
            phai_crypto::zeroize(&mut line);
            r?;
            let from = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(200));
                let s = Door::state()?;
                let ours = s.asked == before.wrapping_add(1);
                if s.asked != before && !ours {
                    return Err(Error::Remote { name: "os.phai.Wifi.Aborted".into(), message: "another was asked for".into() });
                }
                match s.state.as_str() {
                    "connected" if ours => break,
                    "disconnected" | "off" if ours => return Err(said_error(&s.said)),
                    _ if from.elapsed() > Duration::from_secs(90) => {
                        let _ = Door::order(b"leave\n");
                        return Err(said_error("no-answer"));
                    }
                    _ => {}
                }
            }
            if let Ok(text) = profile_text(pass) {
                let f = profile(name);
                crate::write_private(&f, &text).map_err(|e| Error::Io(format!("{f}: {e}")))?;
            }
            Ok(())
        }

        pub fn forget(name: &str) -> Result<(), Error> {
            if Door::state()?.on.as_deref() == Some(name) {
                Door::order(b"leave\n")?;
            }
            match std::fs::remove_file(profile(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(no(e)),
                _ => Ok(()),
            }
        }
    }

    fn no(e: std::io::Error) -> Error {
        let name = match e.kind() {
            std::io::ErrorKind::PermissionDenied => "AccessDenied",
            std::io::ErrorKind::WouldBlock => "Busy",
            _ => "Failed",
        };
        Error::Remote { name: format!("os.phai.Wifi.{name}"), message: e.to_string() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error_words;

    const STATE: &str = "state connected\nscanning 0\non e0b89ae0b989e0b8b2e0b899\nasked 2 \nnet 686f6d65 -40 6 psk\nnet e0b89ae0b989e0b8b2e0b899 -64 1 psk\nnet 686f6d65 -70 36 psk\nnet 63616665 -80 11 open\nnet 0a41 -50 1 psk\nnet ff -50 1 psk\nnet 6 1\nnew thing\n";

    #[test]
    fn the_state_is_read_and_shown() {
        let s = read(STATE);
        assert_eq!((s.on.as_deref(), s.asked, s.said.as_str(), s.nets.len()), (Some("บ้าน"), 2, "", 3));
        let (st, nets) = shown(&s, |n| (n == "home").then(|| "file".into()));
        assert_eq!((st[0].iface.as_str(), st[0].state.as_str(), st[0].powered), ("wlan0", "connected", true));
        let names: Vec<_> = nets.iter().map(|n| (n.name.as_str(), n.connected, n.dbm, n.kind.as_str(), n.known.is_some())).collect();
        assert_eq!(names, [("บ้าน", true, Some(-64), "psk", false), ("home", false, Some(-40), "psk", true), ("cafe", false, Some(-80), "open", false)]);
        assert_eq!(st[0].connected.as_ref(), Some(&nets[0].path));
        // No card: nothing, so the page says there is none.
        assert_eq!(shown(&read(""), |_| None), (vec![], vec![]));
    }

    #[test]
    fn the_order_holds_the_key_and_no_password() {
        // IEEE 802.11, J.4.2, the first vector.
        assert_eq!(join_order("IEEE", "password").unwrap(), b"join 49454545 f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e\n");
        let key = "F4".repeat(32);
        assert_eq!(join_order("a", &key).unwrap(), format!("join 61 {}\n", key.to_lowercase()).into_bytes());
        for (n, p) in [("", "password"), (&*"x".repeat(33), "password"), ("a", "short"), ("a", "รหัสผ่านภาษาไทย"), ("a", "pass\nword"), ("a", &*"x".repeat(65))] {
            assert!(join_order(n, p).is_err(), "{n:?} {p:?}");
        }
        assert_eq!(pass_of(&profile_text("a = b c d").unwrap()), Some("a = b c d"));
    }

    #[test]
    fn why_not_in_words() {
        for (said, words) in [("password", "รหัสผ่านไม่ถูก"), ("not-heard", "ไม่พบเครือข่าย"), ("too-new", "ยังต่อไม่ได้"), ("refused 17", "เราเตอร์ไม่ตอบ"), ("broken", "การ์ด Wi-Fi")] {
            assert!(error_words(&said_error(said)).contains(words), "{said}");
        }
    }

    #[test]
    fn a_remembered_network_is_joined_once_the_machine_is_on() {
        let away = read("state disconnected\nscanning 0\nasked 0 \n");
        let near = read("state disconnected\nscanning 0\nasked 0 \nnet 686f6d65 -40 6 psk\n");
        let known = |n: &str| n.is_empty() || n == "home";
        let mut a = Auto::default();
        assert_eq!(a.look(&away, known, 0), Do::Scan);
        assert_eq!(a.look(&near, known, 2), Do::Nothing);
        assert_eq!(a.look(&near, known, 30), Do::Join("home".into()));
        assert_eq!(a.look(&read("state connecting\nscanning 0\n"), known, 32), Do::Nothing);
        assert_eq!(a.look(&near, known, 60), Do::Join("home".into()), "not let in at first");
        assert_eq!(a.look(&read(STATE), known, 62), Do::Nothing);
        // A person left it.
        assert_eq!(a.look(&near, known, 200), Do::Nothing);
        // Airplane mode, and back.
        assert_eq!(a.look(&read("state off\nscanning 0\n"), known, 300), Do::Nothing);
        a.again();
        assert_eq!(a.look(&read("state disconnected\nscanning 1\nasked 0 \n"), known, 302), Do::Nothing);
        assert_eq!(a.look(&near, known, 304), Do::Join("home".into()), "at once, no gap to wait for");
        // None remembered: nothing is looked for, for ever.
        let mut a = Auto::default();
        assert!((0..500).all(|t| a.look(&near, |_| false, t) == Do::Nothing));
        // A person's own join is let be; so is a card turned off.
        for s in ["state connecting\n", "state off\n"] {
            let mut a = Auto::default();
            assert_eq!(a.look(&read(s), known, 0), Do::Nothing);
            assert_eq!(a.look(&near, known, 100), Do::Nothing);
        }
        let mut a = Auto::default();
        assert_eq!((0..100_000).filter(|t| a.look(&away, known, *t) != Do::Nothing).count(), AUTO_TRIES as usize);
        // The first tries sooner, then every half minute.
        let mut a = Auto::default();
        let at: Vec<u64> = (0..200).filter(|t| a.look(&away, known, *t) != Do::Nothing).collect();
        assert_eq!(at, [0, 8, 16, 24, 32, 62, 92, 122, 152, 182]);
    }
}
