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
}
