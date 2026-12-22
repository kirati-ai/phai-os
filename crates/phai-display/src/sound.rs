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

/// What `wpctl` is asked to do: the arguments after `wpctl`.
pub fn louder(up: bool) -> Vec<String> {
    // a step of 5 %, never above 100 % (-l 1.0)
    let step = if up { "5%+" } else { "5%-" };
    ["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", step].iter().map(|s| s.to_string()).collect()
}

pub fn toggle_mute() -> Vec<String> {
    ["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"].iter().map(|s| s.to_string()).collect()
}

pub fn get_volume() -> Vec<String> {
    ["get-volume", "@DEFAULT_AUDIO_SINK@"].iter().map(|s| s.to_string()).collect()
}

/// Where phai-display writes the cards for PipeWire (read by every PipeWire it starts).
/// The shell line that starts one program of the person's sound session (`n`: its place:
/// dbus-daemon 0, pipewire 1, wireplumber 2, pipewire-pulse 3). PipeWire's clients wait for its
/// socket (`runtime`/pipewire-0, up to 10 s): WirePlumber started a fixed 2 s after PipeWire found
/// no PipeWire on a slow machine, said "Failed to connect to PipeWire" and ended, and with no
/// session manager nothing linked Firefox's sound to the speaker (the test VM, build15, 2026-12-04).
pub fn session_line(n: usize, prog: &str, args: &[&str], runtime: &str) -> String {
    let run = format!("exec {prog} {}", args.join(" "));
    if n >= 2 {
        format!("i=0; while [ ! -S {runtime}/pipewire-0 ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done; {}", run.trim_end())
    } else {
        format!("sleep {n}; {}", run.trim_end())
    }
}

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
    fn wpctl_volume_lines() {
        assert_eq!(parse_volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]\n"), Some((100, true)));
        assert_eq!(parse_volume("Volume: 0.0731"), Some((7, false)));
        assert_eq!(parse_volume("Object not found\n"), None);
        assert_eq!(parse_volume(""), None);
        assert_eq!(louder(true).join(" "), "set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+");
        assert_eq!(toggle_mute().join(" "), "set-mute @DEFAULT_AUDIO_SINK@ toggle");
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
    fn pipewire_clients_wait_for_its_socket() {
        assert_eq!(session_line(1, "/usr/bin/pipewire", &[], "/run/user/1000"), "sleep 1; exec /usr/bin/pipewire");
        let wp = session_line(2, "/usr/bin/wireplumber", &[], "/run/user/1000");
        assert!(wp.contains("[ ! -S /run/user/1000/pipewire-0 ]"), "{wp}");
        assert!(wp.ends_with("; exec /usr/bin/wireplumber"), "{wp}");
        assert!(wp.contains("-lt 100") && wp.contains("sleep 0.1"), "at most 10 s");
        assert_eq!(session_line(0, "/usr/bin/dbus-daemon", &["--session", "--nofork"], "/r"), "sleep 0; exec /usr/bin/dbus-daemon --session --nofork");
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
