//! What the Bluetooth service and a person's sound program say to each other on
//! /run/phai-bluetooth-sound.sock (one packet each, SOCK_SEQPACKET). The service, which runs as root,
//! tells which speaker is there and how it wants its sound; the person's program makes the sound into
//! media packets and hands them over whole. So nothing of the sound is taken apart by a root program.

use crate::a2dp::{MEDIA_HEADER_LEN, SbcCaps};
use crate::sbc::Config;

/// Where the service listens (root and the group `audio`).
pub const SOCKET: &str = "/run/phai-bluetooth-sound.sock";
/// The longest packet either side sends: L2CAP's largest.
pub const MAX_PACKET: usize = 65_535;
/// The longest speaker's name passed on.
pub const MAX_NAME: usize = 248;

/// From the service.
#[derive(Debug, Clone, PartialEq)]
pub enum Tell {
    /// A speaker is ready for sound made this way, in packets of at most `mtu` bytes.
    Speaker { config: Config, mtu: usize, address: String, name: String },
    /// It takes sound now: send.
    Go,
    /// It does not (it was asked to rest, or rests by itself).
    Hold,
    /// It is no longer there.
    Gone,
}

/// From the person's program.
#[derive(Debug, Clone, PartialEq)]
pub enum Say<'a> {
    /// There is sound to play: start the speaker.
    Play,
    /// There has been none for a while: let it rest.
    Rest,
    /// A media packet, whole (RTP version 2).
    Media(&'a [u8]),
}

impl Tell {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Tell::Speaker { config, mtu, address, name } => {
                let c = SbcCaps::of(*config).to_bytes();
                let name: String = name.chars().filter(|c| !c.is_control()).collect();
                format!("speaker {:02x}{:02x}{:02x}{:02x} {mtu} {address} {name}", c[0], c[1], c[2], c[3]).into_bytes()
            }
            Tell::Go => b"go".to_vec(),
            Tell::Hold => b"hold".to_vec(),
            Tell::Gone => b"gone".to_vec(),
        }
    }

    pub fn parse(b: &[u8]) -> Option<Tell> {
        let s = std::str::from_utf8(b).ok()?;
        match s {
            "go" => return Some(Tell::Go),
            "hold" => return Some(Tell::Hold),
            "gone" => return Some(Tell::Gone),
            _ => {}
        }
        let mut w = s.strip_prefix("speaker ")?.splitn(4, ' ');
        let caps = u32::from_str_radix(w.next().filter(|h| h.len() == 8)?, 16).ok()?.to_be_bytes();
        let config = SbcCaps::from_bytes(&caps)?.one()?;
        let mtu: usize = w.next()?.parse().ok().filter(|m| (MEDIA_HEADER_LEN + config.frame_length()..=MAX_PACKET).contains(m))?;
        let address = w.next()?.to_string();
        Some(Tell::Speaker { config, mtu, address, name: w.next().unwrap_or("").to_string() })
    }
}

impl Say<'_> {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Say::Play => b"play".to_vec(),
            Say::Rest => b"rest".to_vec(),
            Say::Media(p) => p.to_vec(),
        }
    }

    /// A media packet is known by RTP's version, which no word's first letter has.
    pub fn parse(b: &[u8]) -> Option<Say<'_>> {
        match b {
            b"play" => Some(Say::Play),
            b"rest" => Some(Say::Rest),
            [v, ..] if v >> 6 == 2 && b.len() > MEDIA_HEADER_LEN => Some(Say::Media(b)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_is_read_back() {
        let config = Config::high_quality_44100();
        for t in [
            Tell::Speaker { config, mtu: 895, address: "00:11:22:33:44:55".into(), name: "ลำโพง ห้องนั่งเล่น 4".into() },
            Tell::Speaker { config, mtu: 672, address: "00:11:22:33:44:55".into(), name: String::new() },
            Tell::Go,
            Tell::Hold,
            Tell::Gone,
        ] {
            assert_eq!(Tell::parse(&t.encode()), Some(t));
        }
        let mut p = vec![0x80u8; 200];
        assert_eq!(Say::parse(&p), Some(Say::Media(&p)));
        p[0] = 0x40;
        assert_eq!(Say::parse(&p), None, "another version of RTP");
        assert_eq!(Say::parse(&[0x80; 13]), None, "a header with no sound");
        assert_eq!((Say::parse(b"play"), Say::parse(b"rest"), Say::parse(b"")), (Some(Say::Play), Some(Say::Rest), None));
    }

    #[test]
    fn a_name_cannot_break_the_line_and_bad_words_are_refused() {
        let t = Tell::Speaker { config: Config::high_quality_44100(), mtu: 672, address: "a".into(), name: "x\ngone\0".into() };
        assert!(matches!(Tell::parse(&t.encode()), Some(Tell::Speaker { name, .. }) if name == "xgone"));
        for b in ["speaker", "speaker ", "speaker 2115 672 a b", "speaker ffffffff 672 a b", "speaker 21150235 40 a b", "speaker 21150235 99999 a b", "speaker 21150235 672"] {
            assert_eq!(Tell::parse(b.as_bytes()), None, "{b}");
        }
        assert_eq!(Tell::parse(&[0xff, 0xfe]), None);
    }
}
