//! The speaker side against a pretend speaker made of AVDTP's other end: it is asked, or chooses by itself; it refuses,
//! goes quiet, closes, disappears; and the person's program at the other side.

use super::*;
use phai_a2dp::a2dp::{parse_media_packet, Source};
use phai_a2dp::avdtp::err;

const HERE: Address = Address([1, 0, 0, 0, 0, 0x5c]);
const JBL: Address = Address([2, 0, 0, 0, 0, 0x10]);
/// 44.1 and 48 kHz, every mode; 16 blocks, 8 subbands, loudness; bitpool 2 to 53.
const CAPS: [u8; 10] = [1, 0, 7, 6, 0, 0, 0x3f, 0x15, 2, 53];

struct Rig {
    a: Audio,
    speaker: Session,
    /// The channels as the speaker has them: signalling, sound.
    signal: Option<LinkId>,
    sound: Option<LinkId>,
    heard: Vec<Signal>,
    now: u64,
}

impl Rig {
    fn new() -> Rig {
        let mut a = Audio::new();
        a.adapters.insert(0, HERE);
        a.know(0, JBL, HERE, "ลำโพงในครัว".into());
        Rig { a, speaker: Session::new(5, CAPS.to_vec(), 672), signal: None, sound: None, heard: vec![], now: 1000 }
    }

    /// Everything asked of the sockets carried out until nothing more comes of it.
    fn run(&mut self) {
        for _ in 0..200 {
            let Some(io) = self.a.pop_io() else { return };
            match io {
                Io::Connect { link, local, peer } => {
                    assert_eq!((local, peer), (HERE, JBL));
                    if self.signal.is_none() { self.signal = Some(link) } else { self.sound = Some(link) }
                    self.a.link_up(link, 672, self.now);
                }
                Io::Send { link, data } => {
                    assert_eq!(Some(link), self.signal);
                    self.heard.extend(Signal::from_u8(data[1] & 0x3f).filter(|_| data[0] & 3 == 0));
                    self.speaker.on_packet(&data);
                    self.answer();
                }
                Io::Close { link } => {
                    if self.signal == Some(link) {
                        self.signal = None;
                        self.speaker.channel_closed();
                    }
                    if self.sound == Some(link) {
                        self.sound = None;
                    }
                }
            }
        }
        panic!("it never ends");
    }

    /// What the speaker has to say, said.
    fn answer(&mut self) {
        for p in self.speaker.take_packets() {
            if let Some(l) = self.signal {
                self.a.link_data(l, &p, self.now);
            }
        }
    }

    fn says(&mut self, sig: Signal, payload: &[u8]) {
        self.speaker.send_command(sig, SEID, payload, self.now).unwrap();
        self.answer();
        self.run();
    }

    fn at(&mut self, ms: u64) {
        self.now += ms;
        self.a.tick(self.now);
        self.run();
    }

    fn told(&mut self) -> Vec<Tell> {
        std::iter::from_fn(|| self.a.pop_tell()).map(|t| Tell::parse(&t).unwrap()).collect()
    }

    fn connected() -> Rig {
        let mut r = Rig::new();
        r.a.ask(0, JBL, r.now).unwrap();
        r.run();
        assert_eq!(r.a.state(0, JBL), Some(InputState::Ready));
        r
    }
}

#[test]
fn a_speaker_is_asked_chosen_for_and_played_to() {
    let mut r = Rig::connected();
    use Signal::*;
    assert_eq!(r.heard, [Discover, GetCapabilities, SetConfiguration, Open]);
    assert_eq!(r.a.take_events(), [HidEvent::Ready(0, JBL)]);
    // what the speaker was given: 48 kHz, joint stereo, bitpool 51 at most
    assert_eq!(r.speaker.configured.as_deref(), Some(&[1, 0, 7, 6, 0, 0, 0x11, 0x15, 2, 51][..]));
    r.a.client_open(r.now);
    let Some(Tell::Speaker { config, mtu, name, .. }) = r.told().pop() else { panic!() };
    assert_eq!((mtu, name.as_str(), config.bitpool), (672, "ลำโพงในครัว", 51));
    // not started until there is sound
    assert_eq!(r.speaker.state, SepState::Open);
    assert!(r.a.client_input(b"play", r.now));
    r.run();
    assert_eq!((r.speaker.state, r.told()), (SepState::Streaming, vec![Tell::Go]));
    let mut s = Source::new(config, mtu, 7).unwrap();
    let p = s.build_packet(&vec![100i16; s.frames_per_packet() * config.pcm_len()]);
    assert!(r.a.client_input(&p, r.now));
    let (link, got) = r.a.media().unwrap();
    assert_eq!((Some(link), parse_media_packet(got).unwrap().0), (r.sound, 0), "as it came, on the sound's channel");
    r.a.sent();
    assert!(r.a.media().is_none());
    // and rests
    r.a.client_input(b"rest", r.now);
    r.run();
    assert_eq!((r.speaker.state, r.told()), (SepState::Open, vec![Tell::Hold]));
}

#[test]
fn a_radio_that_falls_behind_loses_the_oldest_sound() {
    let mut r = Rig::connected();
    r.a.client_open(r.now);
    r.a.client_input(b"play", r.now);
    r.run();
    for n in 0..40u8 {
        let mut p = vec![0x80; 100];
        p[3] = n;
        assert!(r.a.client_input(&p, r.now));
    }
    assert_eq!((r.a.queue.len(), r.a.media().unwrap().1[3], r.a.take_dropped()), (QUEUE, 40 - QUEUE as u8, 40 - QUEUE as u64));
    // longer than the channel takes, or no packet at all: not passed on
    assert!(!r.a.client_input(&[0x80; 673], r.now));
    assert!(!r.a.client_input(b"\x01\x02", r.now));
    // the program gone: nothing of its is left, and the speaker rests
    r.a.client_close(r.now);
    r.run();
    assert!(r.a.media().is_none() && r.a.pop_tell().is_none());
    assert_eq!(r.speaker.state, SepState::Open);
}

#[test]
fn a_speaker_that_comes_by_itself_chooses_by_itself() {
    let mut r = Rig::new();
    r.signal = r.a.accepted(HERE, JBL, 672, r.now);
    assert!(r.signal.is_some());
    r.says(Signal::Discover, &[]);
    // this side is a source
    assert!(matches!(&r.speaker.take_events()[..], [Event::ReplyAccept { payload, .. }] if payload[..] == [SEID << 2, 0x00]));
    // what cannot be done is refused with its category
    r.says(Signal::SetConfiguration, &[SEID << 2, 5 << 2, 1, 0, 7, 6, 0, 2, 0x80, 1, 0, 0]);
    assert!(matches!(r.speaker.take_events()[..], [Event::ReplyReject { error: NOT_SUPPORTED_CODEC_TYPE, .. }]), "AAC");
    r.says(Signal::SetConfiguration, &[SEID << 2, 5 << 2, 1, 0, 7, 6, 0, 0, 0x21, 0x15, 2, 35]);
    r.says(Signal::Open, &[SEID << 2]);
    r.sound = r.a.accepted(HERE, JBL, 895, r.now);
    assert_eq!((r.sound.is_some(), r.a.state(0, JBL)), (true, Some(InputState::Ready)));
    // its own time to begin is over, and nothing was asked of it
    r.at(LET_IT_BEGIN + 1);
    assert!(r.heard.is_empty());
    r.a.client_open(r.now);
    assert!(matches!(&r.told()[..], [Tell::Speaker { config, mtu: 895, .. }] if config.bitpool == 35 && config.sample_rate.hz() == 44_100));
    r.a.client_input(b"play", r.now);
    r.run();
    assert_eq!(r.heard, [Signal::Start]);
    // a third channel has no meaning
    assert_eq!(r.a.accepted(HERE, JBL, 672, r.now), None);
}

#[test]
fn a_speaker_that_opens_and_waits_is_asked() {
    let mut r = Rig::new();
    r.signal = r.a.accepted(HERE, JBL, 672, r.now);
    r.at(LET_IT_BEGIN);
    assert_eq!(r.a.state(0, JBL), Some(InputState::Ready));
}

#[test]
fn both_calling_at_once_end_with_one_call() {
    let mut r = Rig::new();
    r.a.ask(0, JBL, r.now).unwrap();
    let Some(Io::Connect { link, .. }) = r.a.pop_io() else { panic!() };
    r.signal = r.a.accepted(HERE, JBL, 672, r.now);
    assert_eq!(r.a.pop_io(), Some(Io::Close { link }));
    r.a.link_up(link, 672, r.now);
    r.at(LET_IT_BEGIN);
    assert_eq!(r.a.state(0, JBL), Some(InputState::Ready));
}

#[test]
fn an_unknown_caller_or_adapter_is_not_taken() {
    let mut r = Rig::new();
    assert_eq!(r.a.accepted(HERE, Address([9; 6]), 672, 1), None);
    assert_eq!(r.a.accepted(Address([9; 6]), JBL, 672, 1), None);
}

#[test]
fn places_that_are_taken_or_not_sbc_are_passed_over() {
    for (answers, ok) in [
        // in use; video; a source; AAC; then SBC
        (vec![vec![2 << 2 | 2, 8, 3 << 2, 0x18, 4 << 2, 0, 6 << 2, 8, 5 << 2, 8], vec![1, 0, 7, 8, 0, 2, 1, 1, 1, 1, 1, 1], CAPS.to_vec()], true),
        (vec![vec![6 << 2, 8], vec![1, 0, 7, 8, 0, 2, 1, 1, 1, 1, 1, 1]], false),
        (vec![vec![]], false),
        // lengths past the end
        (vec![vec![5 << 2, 8], vec![7, 200, 0, 0]], false),
    ] {
        let mut r = Rig::new();
        r.a.ask(0, JBL, r.now).unwrap();
        let Some(Io::Connect { link, .. }) = r.a.pop_io() else { panic!() };
        r.a.link_up(link, 672, r.now);
        for a in answers {
            let Some(Io::Send { data, .. }) = r.a.pop_io() else { panic!() };
            let mut b = vec![data[0] | 2, data[1]];
            b.extend(a);
            r.a.link_data(link, &b, r.now);
        }
        let next = r.a.pop_io();
        match ok {
            true => assert!(matches!(next, Some(Io::Send { data, .. }) if data[1] == 3 && data[2] == 5 << 2)),
            false => assert_eq!((next, r.a.state(0, JBL)), (Some(Io::Close { link }), Some(InputState::Waiting))),
        }
    }
}

#[test]
fn one_that_is_not_there_is_asked_a_few_times_only() {
    let mut r = Rig::new();
    r.a.ask(0, JBL, r.now).unwrap();
    let mut calls = 0;
    for _ in 0..200 {
        while let Some(io) = r.a.pop_io() {
            if let Io::Connect { link, .. } = io {
                calls += 1;
                r.a.link_closed(link, "Host is down", r.now);
            }
        }
        r.now += 1000;
        r.a.tick(r.now);
    }
    assert_eq!((calls, r.a.next_deadline()), (1 + AGAIN.len(), None));
    // a person asks again: from the start
    r.a.ask(0, JBL, r.now).unwrap();
    assert!(matches!(r.a.pop_io(), Some(Io::Connect { .. })));
}

#[test]
fn one_that_falls_silent_is_let_go() {
    let mut r = Rig::new();
    r.a.ask(0, JBL, r.now).unwrap();
    let Some(Io::Connect { link, .. }) = r.a.pop_io() else { panic!() };
    r.a.link_up(link, 672, r.now);
    let t = r.a.next_deadline().unwrap();
    r.a.tick(t);
    assert!(std::iter::from_fn(|| r.a.pop_io()).any(|io| io == Io::Close { link }));
    assert_eq!(r.a.state(0, JBL), Some(InputState::Waiting));
    // and one that never opens its channel
    let mut r = Rig::new();
    r.a.ask(0, JBL, r.now).unwrap();
    r.a.tick(r.now + SETUP);
    assert!(matches!(r.a.take_events()[..], [HidEvent::Failed(..)]));
}

#[test]
fn the_sound_is_told_when_the_speaker_goes_and_when_it_closes_the_stream() {
    let mut r = Rig::connected();
    r.a.client_open(r.now);
    r.a.client_input(b"play", r.now);
    r.run();
    r.told();
    // it rests by itself (a button on it): held, then started again, since there is sound
    r.says(Signal::Suspend, &[SEID << 2]);
    assert_eq!((r.told(), r.speaker.take_events().len() > 0), (vec![Tell::Hold, Tell::Go], true));
    // it closes the stream: the signalling stays, and after a while this side opens another
    r.says(Signal::Close, &[SEID << 2]);
    assert_eq!((r.told(), r.sound), (vec![Tell::Gone], None));
    r.speaker.channel_closed();
    r.at(2 * LET_IT_BEGIN);
    assert!(matches!(r.told()[..], [Tell::Speaker { .. }, Tell::Go]));
    // out of reach
    let l = r.signal.unwrap();
    r.a.link_closed(l, "timed out", r.now);
    r.run();
    assert_eq!((r.told(), r.a.state(0, JBL)), (vec![Tell::Gone], Some(InputState::Waiting)));
}

#[test]
fn a_speaker_that_will_not_rest_is_asked_once() {
    let mut r = Rig::connected();
    r.a.client_open(r.now);
    r.a.client_input(b"play", r.now);
    r.run();
    r.a.client_input(b"rest", r.now);
    let Some(Io::Send { link, data }) = r.a.pop_io() else { panic!() };
    r.a.link_data(link, &[data[0] | 3, data[1], 5 << 2, err::BAD_STATE], r.now);
    assert_eq!(r.a.pop_io(), None);
}

#[test]
fn any_bytes_are_borne() {
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let rounds = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
    let mut r = Rig::new();
    r.a.client_open(1);
    for _ in 0..rounds {
        r.now += rnd() % 700;
        match rnd() % 8 {
            0 => r.a.tick(r.now),
            1 => drop(r.a.ask(0, JBL, r.now)),
            2 => {
                if let Some(l) = r.a.accepted(HERE, JBL, (rnd() % 2000) as usize, r.now) {
                    if r.signal.is_none() { r.signal = Some(l) } else { r.sound = Some(l) }
                }
            }
            3 => {
                let n = (rnd() % 30) as usize;
                let b: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
                r.a.client_input(if rnd() % 2 == 0 { b"play" } else { &b }, r.now);
            }
            _ => {
                let n = (rnd() % 20) as usize;
                let mut b: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
                if n > 2 && rnd() % 4 != 0 {
                    // a likely one: whole, a known signal, this side's place
                    (b[0], b[1], b[2]) = (b[0] & 0xf3, b[1] % 14, SEID << 2);
                }
                if let Some(l) = r.signal {
                    r.a.link_data(l, &b, r.now);
                }
            }
        }
        for _ in 0..50 {
            match r.a.pop_io() {
                Some(Io::Connect { link, .. }) => {
                    if r.signal.is_none() { r.signal = Some(link) } else { r.sound = Some(link) }
                    r.a.link_up(link, 672, r.now);
                }
                Some(Io::Close { link }) => {
                    r.signal = r.signal.filter(|l| *l != link);
                    r.sound = r.sound.filter(|l| *l != link);
                }
                Some(_) => {}
                None => break,
            }
        }
        assert!(r.a.pop_io().is_none(), "it asks for ever");
        while r.a.pop_tell().is_some() {}
        r.a.take_events();
        assert!(r.a.queue.len() <= QUEUE);
    }
}

#[test]
fn both_choosing_at_once_end_with_one_stream() {
    let mut r = Rig::new();
    r.a.ask(0, JBL, r.now).unwrap();
    let Some(Io::Connect { link, .. }) = r.a.pop_io() else { panic!() };
    r.signal = Some(link);
    r.a.link_up(link, 672, r.now);
    // this side has asked what is there; before its answer the speaker chooses
    r.speaker.send_command(Signal::SetConfiguration, SEID, &[SEID << 2, 5 << 2, 1, 0, 7, 6, 0, 0, 0x21, 0x15, 2, 35], r.now).unwrap();
    r.answer();
    r.run();
    r.says(Signal::Open, &[SEID << 2]);
    r.sound = r.a.accepted(HERE, JBL, 672, r.now);
    assert_eq!(r.a.state(0, JBL), Some(InputState::Ready));
    assert_eq!(r.heard, [Signal::Discover]);
    assert!(r.a.pop_io().is_none());
}

#[test]
fn it_may_ask_what_this_side_chose() {
    let mut r = Rig::connected();
    r.speaker.take_events();
    r.says(Signal::GetConfiguration, &[SEID << 2]);
    assert!(matches!(&r.speaker.take_events()[..], [Event::ReplyAccept { payload, .. }] if payload[..] == [1, 0, 7, 6, 0, 0, 0x11, 0x15, 2, 51]));
}
