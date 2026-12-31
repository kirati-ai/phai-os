//! The pretend speaker: AVDTP's accepting end ([`phai_a2dp::avdtp::Session`]), or the choosing one when it called the host
//! itself, and what it heard, decoded and measured. SBC and AVDTP are the crate's under test, so what only the two of them
//! together get wrong is not seen here: that is `phai-a2dp`'s own independent judge's work, and a real speaker's.

use phai_a2dp::a2dp::{select_config, SbcCaps};
use phai_a2dp::avdtp::{Event, SepState, Session, Signal};

/// The longest packet it takes: what many speakers say.
pub const MTU: u16 = 895;
const SEID: u8 = 5;
/// Media transport; SBC at 44.1 and 48 kHz, every mode, 16 blocks, 8 subbands, loudness, bitpool 2 to 53.
const CAPS: [u8; 10] = [1, 0, 7, 6, 0, 0, 0x3f, 0x15, 2, 53];
/// The most sound kept, in samples: ten seconds.
const KEEP: usize = 960_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// Seconds of sound that is not silence.
    pub seconds: f64,
    /// The tone at the left and the right.
    pub hz: [f64; 2],
    /// The loudest sample, of 32768.
    pub peak: u16,
    /// Packets missing.
    pub gaps: u64,
}

pub struct Speaker {
    session: Session,
    dec: phai_a2dp::a2dp::Speaker,
    pcm: Vec<i16>,
    /// It called the host: it asks and chooses.
    pub chooses: bool,
    opens: bool,
    peer: u8,
    broken: u64,
    log: Vec<String>,
}

impl Default for Speaker {
    fn default() -> Speaker {
        Speaker { session: Session::new(SEID, CAPS.to_vec(), MTU.into()), dec: phai_a2dp::a2dp::Speaker::new(), pcm: vec![], chooses: false, opens: false, peer: 0, broken: 0, log: vec![] }
    }
}

impl Speaker {
    /// A new link: nothing left of the one before.
    pub fn connected(&mut self) {
        *self = Speaker::default();
    }

    /// The signalling channel is open.
    pub fn signalling(&mut self, now: u64) {
        if self.chooses {
            let _ = self.session.send_command(Signal::Discover, 0, &[], now);
        }
    }

    pub fn signal(&mut self, p: &[u8], now: u64) {
        self.session.on_packet(p);
        for e in self.session.take_events() {
            match e {
                Event::ReplyAccept { signal: Signal::Discover, payload, .. } => {
                    // a source, free
                    if let Some(s) = payload.chunks_exact(2).find(|s| s[0] & 2 == 0 && s[1] & 0xf8 == 0) {
                        self.peer = s[0] >> 2;
                        let _ = self.session.send_command(Signal::GetCapabilities, self.peer, &[self.peer << 2], now);
                    }
                }
                Event::ReplyAccept { signal: Signal::GetCapabilities, payload, .. } => {
                    let theirs = payload.windows(10).find(|w| w[..6] == [1, 0, 7, 6, 0, 0]).and_then(|w| SbcCaps::from_bytes(&w[6..]));
                    if let Ok(c) = select_config(SbcCaps::source_default(), theirs) {
                        let mut p = vec![self.peer << 2, SEID << 2, 1, 0, 7, 6, 0, 0];
                        p.extend_from_slice(&SbcCaps::of(c).to_bytes());
                        let _ = self.session.send_command(Signal::SetConfiguration, self.peer, &p, now);
                    }
                }
                Event::ReplyAccept { signal: Signal::SetConfiguration, .. } => {
                    let _ = self.session.send_command(Signal::Open, self.peer, &[self.peer << 2], now);
                }
                Event::ReplyAccept { signal: Signal::Open, .. } => self.opens = true,
                Event::StateChanged { .. } => self.log.push(format!("speaker: {:?}", self.session.state)),
                Event::ReplyReject { signal, error, .. } => self.log.push(format!("speaker: the host refused {signal:?} (0x{error:02x})")),
                _ => {}
            }
        }
    }

    /// Its packets, and whether it opens the sound's channel now.
    pub fn says(&mut self) -> (Vec<Vec<u8>>, bool) {
        (self.session.take_packets(), std::mem::take(&mut self.opens))
    }

    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    pub fn media(&mut self, p: &[u8]) {
        // sound outside of Streaming, or a packet it cannot read, is a fault of the host's
        if !self.streaming() || self.dec.feed_packet(p, &mut self.pcm).is_none() {
            self.broken += 1;
        }
        if self.pcm.len() > KEEP {
            let over = self.pcm.len() - KEEP;
            self.pcm.drain(..over);
        }
    }

    pub fn streaming(&self) -> bool {
        self.session.state == SepState::Streaming
    }

    /// Listening from the start again.
    pub fn clear(&mut self) {
        self.pcm.clear();
        (self.dec.gaps, self.broken) = (0, 0);
    }

    /// What it heard since; None: nothing but silence.
    pub fn heard(&self) -> Option<Heard> {
        let c = SbcCaps::from_bytes(self.session.configured.as_deref()?.get(6..10)?)?.one()?;
        let (rate, n) = (f64::from(c.sample_rate.hz()), c.channel_mode.channels());
        let loud = |f: &[i16]| f.iter().any(|s| s.unsigned_abs() > 300);
        let first = self.pcm.chunks_exact(n).position(loud)?;
        let last = self.pcm.chunks_exact(n).rposition(loud)?;
        let part = &self.pcm[first * n..(last + 1) * n];
        // upward crossings of zero, from the first to the last
        let hz = [0, n - 1].map(|ch| {
            let up: Vec<usize> = part.chunks_exact(n).zip(part.chunks_exact(n).skip(1)).enumerate().filter(|(_, (a, b))| a[ch] < 0 && b[ch] >= 0).map(|(i, _)| i).collect();
            match up[..] {
                [a, .., b] => (up.len() - 1) as f64 * rate / (b - a) as f64,
                _ => 0.0,
            }
        });
        Some(Heard { seconds: (last + 1 - first) as f64 / rate, hz, peak: part.iter().map(|s| s.unsigned_abs()).max()?, gaps: self.dec.gaps + self.broken })
    }
}
