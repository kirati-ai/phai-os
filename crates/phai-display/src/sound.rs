//! The sound, as the menu bar shows it: PipeWire's default output through `wpctl` (WirePlumber's
//! own tool), run as the person whose session it is.

/// The volume from `wpctl get-volume @DEFAULT_AUDIO_SINK@`: "Volume: 0.40" or "Volume: 0.40 [MUTED]";
/// (percent, muted). None when there is no output (no sound card, or PipeWire not running).
pub fn parse_volume(text: &str) -> Option<(u8, bool)> {
    let rest = text.trim().strip_prefix("Volume:")?.trim();
    let num = rest.split_whitespace().next()?;
    let v: f32 = num.parse().ok()?;
    Some(((v * 100.0).round().clamp(0.0, 150.0) as u8, rest.contains("[MUTED]")))
}

/// What the sound is to become: the last word on each of the two. Values, never "a step more" or "the other way": a bar
/// dragged and a key held ask faster than `wpctl` answers, and what is asked meanwhile is only the newest of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Want {
    pub level: Option<u8>,
    pub mute: Option<bool>,
}

impl Want {
    /// `newer` asked after this.
    pub fn then(self, newer: Want) -> Want {
        Want { level: newer.level.or(self.level), mute: newer.mute.or(self.mute) }
    }

    /// What `wpctl` is run with, one after the other: the level before a mute taken off, so that nothing is heard at the old one.
    pub fn runs(self) -> Vec<Vec<String>> {
        let own = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let level = self.level.map(|p| own(&["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{}%", p.min(100))]));
        let mute = self.mute.map(|m| own(&["set-mute", "@DEFAULT_AUDIO_SINK@", if m { "1" } else { "0" }]));
        level.into_iter().chain(mute).collect()
    }

    /// What is shown at once, before `wpctl` has done it.
    pub fn shown(self, (pct, muted): (u8, bool)) -> (u8, bool) {
        (self.level.unwrap_or(pct), self.mute.unwrap_or(muted))
    }
}

/// The bar set to `pct`: heard at once, muted before or not.
pub fn set(pct: u8, (_, muted): (u8, bool)) -> Want {
    Want { level: Some(pct.min(100)), mute: muted.then_some(false) }
}

/// A step of 5 % from `now`, never above 100 % (one louder than that already comes down to it); louder is heard, muted before or not.
pub fn louder(up: bool, now: (u8, bool)) -> Want {
    let level = if up { now.0.saturating_add(5).min(100) } else { now.0.min(100).saturating_sub(5) };
    Want { level: Some(level), mute: (up && now.1).then_some(false) }
}

pub fn toggle_mute((_, muted): (u8, bool)) -> Want {
    Want { level: None, mute: Some(!muted) }
}

/// What a sound key asks for: 5 % a press, and again for as long as it is held; the mute key once a press.
pub fn key(code: u16, value: i32, now: (u8, bool)) -> Option<Want> {
    use phai_input::events::{KEY_MUTE, KEY_VOLUMEDOWN, KEY_VOLUMEUP};
    match (code, value) {
        (KEY_MUTE, 1) => Some(toggle_mute(now)),
        (KEY_VOLUMEUP, 1 | 2) => Some(louder(true, now)),
        (KEY_VOLUMEDOWN, 1 | 2) => Some(louder(false, now)),
        _ => None,
    }
}

/// Sound keys pressed while the session's sound is still starting (some seconds after the sign-in): kept, in their order, and
/// done when it is there. One pressed long before is forgotten: nobody expects it any more.
#[derive(Default)]
pub struct Early(Vec<(u16, i32, std::time::Instant)>);

impl Early {
    const KEPT: std::time::Duration = std::time::Duration::from_secs(10);
    /// A key held down repeats some 25 times a second.
    const MOST: usize = 64;

    pub fn keep(&mut self, code: u16, value: i32, now: std::time::Instant) {
        self.0.retain(|k| now.duration_since(k.2) < Self::KEPT);
        if is_key(code) && value != 0 && self.0.len() < Self::MOST {
            self.0.push((code, value, now));
        }
    }

    pub fn waiting(&self, now: std::time::Instant) -> bool {
        self.0.iter().any(|k| now.duration_since(k.2) < Self::KEPT)
    }

    pub fn take(&mut self, now: std::time::Instant) -> Vec<(u16, i32)> {
        std::mem::take(&mut self.0).into_iter().filter(|k| now.duration_since(k.2) < Self::KEPT).map(|k| (k.0, k.1)).collect()
    }
}

/// A sound key, whatever became of it: no program below is given it too.
pub fn is_key(code: u16) -> bool {
    (113..=115).contains(&code)
}

pub fn get_volume() -> Vec<String> {
    ["get-volume", "@DEFAULT_AUDIO_SINK@"].iter().map(|s| s.to_string()).collect()
}

/// The sockets an ended session left in the person's runtime folder, taken away before the next one starts: a
/// program killed leaves its socket behind, [`session_line`]'s wait then ended at once, WirePlumber found nobody
/// behind it and ended, and the whole session had no sound (2026-12-27). Only names of the folder itself: a link is
/// taken away, never followed.
pub fn clear_sockets(runtime: &std::path::Path) {
    for name in ["bus", "pipewire-0", "pipewire-0-manager", "pulse/native"] {
        let _ = std::fs::remove_file(runtime.join(name));
    }
}

/// The shell line that starts one program of the person's sound session (`n`: its place:
/// dbus-daemon 0, pipewire 1, wireplumber 2, pipewire-pulse 3). PipeWire's clients wait for its
/// socket (`runtime`/pipewire-0, up to 10 s): WirePlumber started a fixed 2 s after PipeWire found
/// no PipeWire on a slow machine, said "Failed to connect to PipeWire" and ended, and with no
/// session manager nothing linked Firefox's sound to the speaker (the test VM, build15, 2026-12-04).
/// PipeWire itself waits for the bus, and for `chime`, the program that plays the sign-in sound straight to the card (4 s at most):
/// the card is one program's at a time, and a PipeWire that finds it taken may have no sound for the whole session.
pub fn session_line(n: usize, prog: &str, args: &[&str], runtime: &str, chime: Option<u32>) -> String {
    let run = format!("exec {prog} {}", args.join(" "));
    if n >= 2 {
        format!("i=0; while [ ! -S {runtime}/pipewire-0 ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done; {}", run.trim_end())
    } else if n == 1 {
        let chime = chime.map(|p| format!("i=0; while kill -0 {p} 2>/dev/null && [ $i -lt 80 ]; do sleep 0.05; i=$((i+1)); done; ")).unwrap_or_default();
        format!("i=0; while [ ! -S {runtime}/bus ] && [ $i -lt 20 ]; do sleep 0.05; i=$((i+1)); done; {chime}{}", run.trim_end())
    } else {
        run.trim_end().to_string()
    }
}

/// Where phai-display writes the cards for PipeWire (read by every PipeWire it starts).
pub const CARDS_CONF: &str = "/etc/pipewire/pipewire.conf.d/50-phai-cards.conf";

/// PipeWire's settings for each sound output in /proc/asound/pcm (the kernel's ALSA lines,
/// "CC-DD: id : name : playback N : capture N"): one ALSA sink each, the first card's first output
/// preferred. WirePlumber finds cards through udev, which Phai does not run (mdev), so without this
/// PipeWire has only its Dummy Output. None when there is no output.
pub fn pipewire_cards(pcm: &str) -> Option<String> {
    let mut nodes = String::new();
    let mut n = 0;
    for line in pcm.lines() {
        let fields: Vec<&str> = line.split(" : ").collect();
        let Some((cd, id)) = fields.first().and_then(|f| f.split_once(": ")) else { continue };
        if !fields.iter().any(|f| f.trim().starts_with("playback")) {
            continue;
        }
        let Some((c, d)) = cd.split_once('-') else { continue };
        let (Ok(c), Ok(d)) = (c.trim().parse::<u32>(), d.trim().parse::<u32>()) else { continue };
        let name: String = fields.get(1).unwrap_or(&id).trim().chars().filter(|ch| *ch != '"' && *ch != '\\').collect();
        let hdmi = name.to_ascii_uppercase().contains("HDMI") || name.to_ascii_uppercase().contains("DP");
        let thai = if hdmi { format!("จอ ({name})") } else { format!("ลำโพง ({name})") };
        // the analog output of the first card first, HDMI after
        let prio = if hdmi { 1000 } else { 2000 } - (c * 10 + d.min(9)) as i32;
        nodes += &format!(
            "    {{ factory = adapter
        args = {{
            factory.name = api.alsa.pcm.sink
            node.name = \"phai.card{c}.dev{d}\"
            node.description = \"{thai}\"
            media.class = \"Audio/Sink\"
            api.alsa.path = \"hw:{c},{d}\"
            priority.session = {prio}
            priority.driver = {prio}
        }}
    }}
"
        );
        n += 1;
    }
    (n > 0).then(|| format!("# Written by phai-display from /proc/asound/pcm at each start: the sound outputs for PipeWire
context.objects = [
{nodes}]
"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_before_the_sound_is_there() {
        use phai_input::events::{KEY_MUTE, KEY_VOLUMEDOWN};
        let (t, s) = (std::time::Instant::now(), std::time::Duration::from_secs);
        let mut e = super::Early::default();
        assert!(!e.waiting(t));
        e.keep(KEY_VOLUMEDOWN, 1, t);
        e.keep(KEY_VOLUMEDOWN, 0, t);
        e.keep(30, 1, t);
        e.keep(KEY_MUTE, 1, t + s(3));
        assert!(e.waiting(t + s(4)));
        assert_eq!(e.take(t + s(4)), [(KEY_VOLUMEDOWN, 1), (KEY_MUTE, 1)], "in their order; no key let go, no other key");
        assert_eq!(e.take(t + s(4)), [], "once");
        e.keep(KEY_MUTE, 1, t);
        assert!(!e.waiting(t + s(10)));
        assert_eq!(e.take(t + s(10)), [], "too long ago");
        for _ in 0..1000 {
            e.keep(KEY_VOLUMEDOWN, 2, t);
        }
        assert_eq!(e.take(t).len(), 64);
    }

    #[test]
    fn wpctl_volume_lines() {
        assert_eq!(parse_volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]\n"), Some((100, true)));
        assert_eq!(parse_volume("Volume: 0.0731"), Some((7, false)));
        assert_eq!(parse_volume("Object not found\n"), None);
        assert_eq!(parse_volume(""), None);
    }

    #[test]
    fn the_keyboards_sound_keys() {
        let now = (40, false);
        assert_eq!((key(113, 1, now), key(113, 2, now), key(113, 0, now)), (Some(toggle_mute(now)), None, None));
        assert_eq!((key(115, 1, now), key(115, 2, now), key(115, 0, now)), (Some(louder(true, now)), Some(louder(true, now)), None));
        assert_eq!((key(114, 1, now), key(116, 1, now)), (Some(louder(false, now)), None));
        assert!(is_key(113) && is_key(115) && !is_key(116) && !is_key(112));
    }

    /// Everything asked while `wpctl` is at work comes to its last word, and the bar shows it at once.
    #[test]
    fn asked_faster_than_it_is_done() {
        let mut shown = (40, false);
        let mut next = Want::default();
        for w in [set(41, shown), set(55, shown), set(73, shown)] {
            next = next.then(w);
            shown = w.shown(shown);
        }
        assert_eq!((shown, next), ((73, false), Want { level: Some(73), mute: None }));
        // Three presses are three steps, though the first is not done yet.
        for _ in 0..3 {
            let w = key(115, 1, shown).unwrap();
            next = next.then(w);
            shown = w.shown(shown);
        }
        assert_eq!((shown.0, next.level), (88, Some(88)));
        // Mute and mute again is as it was; a level set in between is not lost.
        for _ in 0..2 {
            let w = toggle_mute(shown);
            next = next.then(w);
            shown = w.shown(shown);
        }
        assert_eq!((shown, next), ((88, false), Want { level: Some(88), mute: Some(false) }));
        let runs: Vec<String> = next.runs().iter().map(|r| r.join(" ")).collect();
        assert_eq!(runs, ["set-volume @DEFAULT_AUDIO_SINK@ 88%", "set-mute @DEFAULT_AUDIO_SINK@ 0"]);
        assert!(Want::default().runs().is_empty());
        // The ends, and a muted one: louder is heard, softer stays silent.
        assert_eq!((louder(true, (98, false)).level, louder(false, (3, false)).level, louder(true, (130, false)).level, louder(false, (130, false)).level), (Some(100), Some(0), Some(100), Some(95)));
        assert_eq!((louder(true, (0, true)).mute, louder(false, (50, true)).mute, set(20, (50, true)).mute), (Some(false), None, Some(false)));
    }

    #[test]
    fn cards_from_proc_asound() {
        // the test VM's HDA card, and a PC with analog, HDMI and a capture-only device
        let vm = "00-00: STAC92xx Analog : STAC92xx Analog : playback 1 : capture 1
";
        let c = pipewire_cards(vm).unwrap();
        assert!(c.contains("api.alsa.path = \"hw:0,0\"") && c.contains("ลำโพง (STAC92xx Analog)") && c.contains("priority.session = 2000"), "{c}");
        let pc = "00-00: ALC887-VD Analog : ALC887-VD Analog : playback 1 : capture 1
00-02: ALC887-VD Alt Analog : ALC887-VD Alt Analog : capture 1
01-03: HDMI 0 : HDMI 0 : playback 1
";
        let c = pipewire_cards(pc).unwrap();
        assert!(c.contains("hw:0,0") && c.contains("hw:1,3") && !c.contains("hw:0,2"), "capture-only left out");
        assert!(c.contains("จอ (HDMI 0)") && c.contains("priority.session = 987"), "HDMI after the speakers: {c}");
        assert_eq!(pipewire_cards(""), None);
    }

    #[test]
    fn an_ended_sessions_sockets_are_taken_away() {
        let d = std::env::temp_dir().join(format!("phai-display-sockets-{}", std::process::id()));
        std::fs::create_dir_all(d.join("pulse")).unwrap();
        for n in ["bus", "pipewire-0", "pipewire-0-manager", "pipewire-0.lock", "wayland-0", "pulse/native"] {
            std::fs::write(d.join(n), "").unwrap();
        }
        clear_sockets(&d);
        clear_sockets(&d); // nothing there: no trouble
        let mut left: Vec<String> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["pipewire-0.lock", "pulse", "wayland-0"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn pipewire_clients_wait_for_its_socket() {
        let pw = session_line(1, "/usr/bin/pipewire", &[], "/run/user/1000", None);
        assert!(pw.contains("[ ! -S /run/user/1000/bus ]") && !pw.contains("kill") && pw.ends_with("; exec /usr/bin/pipewire"), "{pw}");
        let pw = session_line(1, "/usr/bin/pipewire", &[], "/run/user/1000", Some(77));
        assert!(pw.contains("while kill -0 77 2>/dev/null && [ $i -lt 80 ]") && pw.ends_with("; exec /usr/bin/pipewire"), "the sign-in sound first, never for ever: {pw}");
        let wp = session_line(2, "/usr/bin/wireplumber", &[], "/run/user/1000", Some(77));
        assert!(wp.contains("[ ! -S /run/user/1000/pipewire-0 ]"), "{wp}");
        assert!(wp.ends_with("; exec /usr/bin/wireplumber"), "{wp}");
        assert!(wp.contains("-lt 100") && wp.contains("sleep 0.1"), "at most 10 s");
        assert_eq!(session_line(0, "/usr/bin/dbus-daemon", &["--session", "--nofork"], "/r", Some(77)), "exec /usr/bin/dbus-daemon --session --nofork");
    }
}

/// The longest the machine waits for the shutdown sound (เสียงตอนปิดเครื่อง, the ranat's, 1.95 s), from its
/// start, before it powers off or restarts. Longer than the sound by what a real sound card asleep takes to
/// wake (2 s cut it, and on the owner's machine nothing was heard: 2026-12-22).
pub const GOODBYE_MAX: std::time::Duration = std::time::Duration::from_millis(4500);

/// Waits until `done` says so or `max` has passed, looking every 20 ms: whether it was done in time. A sound
/// stuck on a device that never answers costs `max`, never more.
pub fn wait_at_most(mut done: impl FnMut() -> bool, max: std::time::Duration) -> bool {
    let t0 = std::time::Instant::now();
    loop {
        if done() {
            return true;
        }
        if t0.elapsed() >= max {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20).min(max.saturating_sub(t0.elapsed())));
    }
}

#[cfg(test)]
mod goodbye_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// What if the sound never ends (a stuck device): the wait ends at its limit; one that ends sooner
    /// is not waited for longer.
    #[test]
    fn the_shutdown_sound_never_holds_the_machine() {
        let t0 = Instant::now();
        assert!(!wait_at_most(|| false, Duration::from_millis(150)));
        let took = t0.elapsed();
        assert!(took >= Duration::from_millis(150) && took < Duration::from_millis(400), "{took:?}");
        let mut n = 0;
        let t0 = Instant::now();
        assert!(wait_at_most(|| { n += 1; n >= 3 }, GOODBYE_MAX));
        assert!(t0.elapsed() < Duration::from_millis(500));
        assert!(wait_at_most(|| true, Duration::ZERO));
        assert!(GOODBYE_MAX >= Duration::from_millis(1950 + 2000) && GOODBYE_MAX <= Duration::from_secs(5), "the whole sound, and never long");
    }
}
