use super::*;
use phai_sound::pulse::{Client as Asker, Wire};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CARDS: &str = "00-00: HDA Analog : HDA Analog : playback 1 : capture 1\n01-03: HDMI 0 : HDMI 0 : playback 1\n";

#[derive(Default)]
struct Pipes(std::rc::Rc<RefCell<Vec<String>>>);
impl Host for Pipes {
    fn make_pipe(&mut self, file: &str) -> bool {
        let good = file.strip_prefix("/run/user/1000/").is_some_and(|f| !f.contains('/'));
        if good {
            self.0.borrow_mut().push(file.into());
        }
        good
    }
    fn remove_pipe(&mut self, file: &str) {
        self.0.borrow_mut().retain(|f| f != file);
    }
}

fn server() -> Server {
    let mut s = Server::new(Box::new(Pipes::default()), Kept::default());
    s.cards(CARDS);
    s
}

/// A program at the server's door, by hand.
struct Prog {
    id: u32,
    tag: u32,
}

impl Prog {
    fn new(s: &mut Server, version: u32, file: &str) -> Prog {
        let mut p = Prog { id: s.connect(Peer { pid: 1, file: file.into() }).unwrap(), tag: 0 };
        p.ask(s, cmd::AUTH, |t| {
            t.u32(version).bytes(&[0; 256]);
        })
        .unwrap();
        p.ask(s, cmd::SET_CLIENT_NAME, |t| {
            t.props(&[("application.name", file)]);
        })
        .unwrap();
        p
    }
    fn send(&mut self, s: &mut Server, c: u32, f: impl FnOnce(&mut Tags)) -> u32 {
        self.tag += 1;
        let mut t = Tags::command(c, self.tag);
        f(&mut t);
        s.receive(self.id, &t.packet());
        self.tag
    }
    /// All that came: commands (their number, tag, the rest) and sound (its channel).
    fn came(&self, s: &mut Server) -> Vec<(u32, u32, Vec<u8>)> {
        let b = s.outbox(self.id).to_vec();
        s.sent(self.id, b.len());
        let (mut at, mut out) = (0, vec![]);
        while at < b.len() {
            let w = |i: usize| u32::from_be_bytes(b[at + i * 4..at + i * 4 + 4].try_into().unwrap());
            let (len, ch) = (w(0) as usize, w(1));
            let p = &b[at + 20..at + 20 + len];
            if ch == COMMAND {
                let mut r = Reader::new(p);
                out.push((r.u32().unwrap(), r.u32().unwrap(), r.rest().to_vec()));
            } else {
                out.push((u32::MAX, ch, p.to_vec()));
            }
            at += 20 + len;
        }
        out
    }
    fn ask(&mut self, s: &mut Server, c: u32, f: impl FnOnce(&mut Tags)) -> Result<Vec<u8>, u32> {
        let tag = self.send(s, c, f);
        for (c, t, b) in self.came(s) {
            if t == tag {
                return if c == cmd::REPLY { Ok(b) } else { Err(Reader::new(&b).u32().unwrap()) };
            }
        }
        panic!("no answer")
    }
    /// (channel, index, first request)
    fn play(&mut self, s: &mut Server, before: u32, sink: Option<&str>) -> (u32, u32, u32) {
        let b = self
            .ask(s, cmd::CREATE_PLAYBACK_STREAM, |t| {
                t.sample_spec(3, 2, 48_000).channel_map(&[1, 2]).u32(DEFAULT).string(sink).u32(DEFAULT).bool(false).u32(38_400).u32(before).u32(DEFAULT).u32(0).volume(&[NORM; 2]);
                (0..7).for_each(|_| { t.bool(false); });
                t.bool(false).bool(false).props(&[("media.name", "x")]);
                (0..7).for_each(|_| { t.bool(false); });
                t.u8(0);
            })
            .unwrap();
        let mut r = Reader::new(&b);
        (r.u32().unwrap(), r.u32().unwrap(), r.u32().unwrap())
    }
    fn record(&mut self, s: &mut Server, source: Option<&str>) -> Result<(u32, u32), u32> {
        let b = self.ask(s, cmd::CREATE_RECORD_STREAM, |t| {
            t.sample_spec(3, 1, 48_000).channel_map(&[0]).u32(DEFAULT).string(source).u32(DEFAULT).bool(false).u32(960);
            (0..9).for_each(|_| { t.bool(false); });
            t.props(&[("media.name", "ears")]).u32(DEFAULT);
            (0..3).for_each(|_| { t.bool(false); });
            t.u8(0).volume(&[NORM]);
            (0..5).for_each(|_| { t.bool(false); });
        })?;
        let mut r = Reader::new(&b);
        Ok((r.u32().unwrap(), r.u32().unwrap()))
    }
}

fn flat(v: i16, frames: usize) -> Vec<u8> {
    (0..frames * 2).flat_map(|_| v.to_le_bytes()).collect()
}
fn mixed(s: &mut Server, n: usize) -> Vec<[f32; 2]> {
    let o = s.in_use();
    let mut b = vec![[0.0; 2]; n];
    s.mix(o, &mut b);
    s.now += n as u64 * 1_000_000 / 48_000;
    s.heard(o, 0);
    b
}

/// phai-sound's own client at this server: the two sides of the protocol against each other.
struct Line {
    s: Arc<Mutex<Server>>,
    id: u32,
    heard: Arc<Mutex<Vec<[f32; 2]>>>,
}
// SAFETY: a test's server is used by one thread; `Rc` inside it never crosses to another.
unsafe impl Send for Line {}
impl Read for Line {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let mut s = self.s.lock().unwrap();
        if s.outbox(self.id).is_empty() {
            // time goes on while the program waits
            let x = mixed(&mut s, 480);
            self.heard.lock().unwrap().extend(x);
        }
        let n = s.outbox(self.id).len().min(b.len());
        if n == 0 {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        b[..n].copy_from_slice(&s.outbox(self.id)[..n]);
        s.sent(self.id, n);
        Ok(n)
    }
}
impl Write for Line {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let mut s = self.s.lock().unwrap();
        s.receive(self.id, b);
        assert_eq!(s.dead(self.id), None);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Wire for Line {
    fn wait_at_most(&mut self, _: Option<Duration>) {}
}

#[test]
fn phai_s_own_client_plays_every_sample_once() {
    let mut s = server();
    let id = s.connect(Peer::default()).unwrap();
    let o = s.in_use();
    s.opened(o, 48_000);
    let (s, heard) = (Arc::new(Mutex::new(s)), Arc::new(Mutex::new(vec![])));
    let mut c = Asker::start(Line { s: s.clone(), id, heard: heard.clone() }, 48_000, "เพลง", &[]).unwrap();
    let song: Vec<f32> = (0..48_000).flat_map(|i| [(i as f32 * 0.05).sin() * 0.5, (i as f32 * 0.03).sin() * 0.25]).collect();
    song.chunks(2 * 1111).for_each(|b| c.write(b).unwrap());
    c.drain(Duration::from_secs(5)).unwrap();
    let h = heard.lock().unwrap();
    let first = h.iter().position(|f| f[0] != 0.0).unwrap() - 1;
    let same = h[first..first + 48_000].iter().flatten().zip(&song).all(|(a, b)| a == b);
    assert!(same, "every sample, in its place, to the last bit");
    assert_eq!(s.lock().unwrap().output(o).unwrap().gaps, 0);
    assert!(h.len() < first + 48_000 + 1500, "told of the end soon after it");
}

/// Each version's questions about everything are answered, and the answers read to their end by the same version's layout.
#[test]
fn answers_have_the_shape_of_their_version() {
    for v in 13..=40 {
        let mut s = server();
        let mut p = Prog::new(&mut s, v, "/usr/bin/a");
        let v = v.min(VERSION);
        if v >= 22 {
            p.play(&mut s, 0, None);
            p.record(&mut s, None).unwrap();
        }
        let b = p.ask(&mut s, cmd::GET_SINK_INFO_LIST, |_| {}).unwrap();
        let mut r = Reader::new(&b);
        for (name, words) in [("phai.card0.dev0", "ลำโพง (HDA Analog)"), ("phai.card1.dev3", "จอ (HDMI 0)")] {
            assert!(r.u32().is_some());
            assert_eq!((r.string(), r.string()), (Some(Some(name)), Some(Some(words))), "{v}");
            assert!(r.sample_spec().is_some() && r.channel_map().is_some() && r.u32().is_some() && r.volume() == Some(vec![NORM; 2]) && r.bool() == Some(false));
            assert!(r.u32().is_some() && r.string().is_some() && r.usec().is_some() && r.string().is_some() && r.u32().is_some() && r.props().is_some() && r.usec().is_some());
            if v >= 15 {
                assert!(r.volume_one().is_some() && r.u32() == Some(2) && r.u32() == Some(65537) && r.u32() == Some(DEFAULT));
            }
            if v >= 16 {
                assert_eq!((r.u32(), r.string()), (Some(0), Some(None)));
            }
            if v >= 21 {
                assert!(r.u8() == Some(1) && r.format().is_some());
            }
        }
        assert!(r.rest().is_empty(), "{v}");
        for c in [cmd::GET_SERVER_INFO, cmd::GET_SOURCE_INFO_LIST, cmd::GET_CLIENT_INFO_LIST, cmd::GET_SINK_INPUT_INFO_LIST, cmd::GET_SOURCE_OUTPUT_INFO_LIST, cmd::GET_MODULE_INFO_LIST, cmd::GET_CARD_INFO_LIST, cmd::STAT] {
            p.ask(&mut s, c, |_| {}).unwrap();
        }
        assert_eq!(p.ask(&mut s, cmd::EXTENSION, |t| { t.u32(0).string(Some("module-stream-restore")); }), Err(err::NOEXTENSION));
        assert_eq!(p.ask(&mut s, 999, |_| {}), Err(err::COMMAND));
    }
}

#[test]
fn asked_for_prebuffered_run_dry_and_ended() {
    let mut s = server();
    let o = s.in_use();
    s.opened(o, 48_000);
    let mut p = Prog::new(&mut s, 35, "/usr/bin/a");
    let (ch, _, first) = p.play(&mut s, 19_200, None);
    assert_eq!(first, 38_400);
    s.receive(p.id, &packet(ch, &flat(1000, 4000)));
    mixed(&mut s, 480);
    assert!(p.came(&mut s).is_empty(), "too little to begin");
    s.receive(p.id, &packet(ch, &flat(1000, 2000)));
    let x = mixed(&mut s, 480);
    assert_eq!(x[400][0], 1000.0 / 32768.0);
    assert_eq!(p.came(&mut s).iter().map(|c| c.0).collect::<Vec<_>>(), [cmd::STARTED, ]);
    let mut asked = 0;
    for _ in 0..12 {
        mixed(&mut s, 480);
        for (c, _, b) in p.came(&mut s) {
            let mut r = Reader::new(&b);
            assert_eq!(r.u32(), Some(ch));
            match c {
                cmd::REQUEST => asked += r.u32().unwrap(),
                cmd::UNDERFLOW => assert_eq!(r.i64(), Some(24_000)),
                _ => panic!("{c}"),
            }
        }
    }
    assert!((24_000 - 3840..=24_000).contains(&asked), "as much as was played: {asked}");
    // the time it is told
    s.receive(p.id, &packet(ch, &flat(1000, 6000)));
    mixed(&mut s, 480);
    s.heard(o, 960);
    let b = p.ask(&mut s, cmd::GET_PLAYBACK_LATENCY, |t| { t.u32(ch).time((5, 6)); }).unwrap();
    let mut r = Reader::new(&b);
    assert_eq!((r.usec(), r.usec(), r.bool(), r.time()), (Some(25_000), Some(0), Some(true), Some((5, 6))), "960 in the card and 240 in the limiter");
    r.time();
    assert_eq!((r.i64(), r.i64()), (Some(48_000), Some(24_000 + 1920)));
    // the end: told when it was heard, not before
    let tag = p.send(&mut s, cmd::DRAIN_PLAYBACK_STREAM, |t| { t.u32(ch); });
    let mut b = vec![[0.0; 2]; 6000];
    s.mix(o, &mut b);
    s.heard(o, 6000);
    let done = |v: Vec<(u32, u32, Vec<u8>)>| v.iter().any(|c| (c.0, c.1) == (cmd::REPLY, tag));
    assert!(!done(p.came(&mut s)));
    s.heard(o, 6000 - 5520 - 239);
    assert!(!done(p.came(&mut s)));
    s.heard(o, 6000 - 5520 - 240);
    assert!(done(p.came(&mut s)));
    // nothing there: answered at once when the card rests
    s.stopped(o);
    p.ask(&mut s, cmd::DRAIN_PLAYBACK_STREAM, |t| { t.u32(ch); }).unwrap();
    assert!(!s.active(o));
}

#[test]
fn programs_together_and_one_gone() {
    let mut s = server();
    let o = s.in_use();
    s.opened(o, 48_000);
    let (mut a, mut b) = (Prog::new(&mut s, 35, "/a"), Prog::new(&mut s, 35, "/b"));
    let ((ca, ia, _), (cb, _, _)) = (a.play(&mut s, 0, None), b.play(&mut s, 0, None));
    s.receive(a.id, &packet(ca, &flat(20_000, 9000)));
    s.receive(b.id, &packet(cb, &flat(20_000, 9000)));
    let x = mixed(&mut s, 2000);
    assert!(x.iter().all(|f| f[0].abs() <= 1.0) && x[1500][0] > 0.99, "past full together, and held: {}", x[1500][0]);
    // a dies: b alone, with no step on the way
    s.left(a.id);
    let y = mixed(&mut s, 2000);
    let step = x[1500..].iter().chain(&y).collect::<Vec<_>>().windows(2).map(|w| (w[0][0] - w[1][0]).abs()).fold(0.0, f32::max);
    assert!(step < 0.01, "{step}");
    // the limiter lets go slowly
    s.receive(b.id, &packet(cb, &flat(20_000, 100_000)));
    let y = mixed(&mut s, 96_000);
    assert!((y[95_999][0] - 20_000.0 / 32768.0).abs() < 1e-3, "{}", y[95_999][0]);
    assert_eq!((s.streams.len(), s.clients.len()), (1, 1));
    assert!(b.ask(&mut s, cmd::KILL_SINK_INPUT, |t| { t.u32(ia); }) == Err(err::NOENTITY));
    drop(a.came(&mut s));
}

#[test]
fn volumes_and_who_gave_them() {
    let mut s = server();
    let mut p = Prog::new(&mut s, 35, "/usr/bin/a");
    let (_, i, _) = p.play(&mut s, 0, None);
    s.keep = false;
    // its own volume is its own affair
    p.ask(&mut s, cmd::SET_SINK_INPUT_VOLUME, |t| { t.u32(i).volume(&[NORM / 2; 2]); }).unwrap();
    assert!(!s.keep && s.kept.programs.is_empty());
    assert_eq!(s.control(&Want::Volume { percent: 25, of: Of::Stream(i) }, false), "{\"ok\":true}\n");
    assert!(s.keep);
    assert_eq!(s.kept.program("/usr/bin/a"), Some((NORM / 4, false)));
    let (_, i, _) = p.play(&mut s, 0, None);
    assert_eq!(s.state().streams.iter().find(|x| x.id == i).unwrap().volume, 25, "as it was left");
    // the output, by the control way and by the protocol
    s.control(&Want::Volume { percent: 40, of: Of::InUse }, false);
    assert_eq!(s.state().volume(), Some((40, false)));
    p.ask(&mut s, cmd::SET_SINK_VOLUME, |t| { t.u32(DEFAULT).string(None).volume(&[NORM, NORM / 2]); }).unwrap();
    s.control(&Want::Volume { percent: 50, of: Of::InUse }, false);
    s.control(&Want::Mute { on: true, of: Of::InUse }, false);
    let o = s.output(s.in_use()).unwrap();
    assert_eq!((o.volume, o.muted), ([NORM / 2, NORM / 4], true), "one side stays quieter");
    assert_eq!(s.kept.output("phai.card0.dev0"), Some(([NORM / 2, NORM / 4], true)));
    assert_eq!((0..=200).filter(|p| percent(of_percent(*p)) != *p).count(), 0, "a percent stays itself");
    let mut n = Server::new(Box::new(Pipes::default()), Kept::default());
    n.cards(CARDS);
    n.take_over("Audio/Sink:node.name:phai.card0.dev0={\"channelVolumes\":[0.262144, 0.262144]}\n");
    assert_eq!(n.state().volume(), Some((64, false)), "what WirePlumber kept");
}

/// The choice, an output that goes and comes, streams moved with it and told.
#[test]
fn outputs_come_and_go() {
    let mut s = server();
    let name = |s: &Server| s.output(s.in_use()).unwrap().name.clone();
    assert_eq!(name(&s), "phai.card0.dev0", "the speakers before the screen");
    let mut p = Prog::new(&mut s, 35, "/a");
    p.ask(&mut s, cmd::SUBSCRIBE, |t| { t.u32(0xFFFF); }).unwrap();
    let (ch, i, _) = p.play(&mut s, 0, None);
    let (_, fixed, _) = p.play(&mut s, 0, Some("phai.card0.dev0"));
    p.came(&mut s);
    s.control(&Want::Output("phai.card1.dev3".into()), false);
    assert_eq!(name(&s), "phai.card1.dev3");
    let c = p.came(&mut s);
    let moved: Vec<_> = c.iter().filter(|c| c.0 == cmd::PLAYBACK_STREAM_MOVED).collect();
    let mut r = Reader::new(&moved[0].2);
    assert_eq!((moved.len(), r.u32(), r.u32(), r.string()), (1, Some(ch), Some(s.in_use()), Some(Some("phai.card1.dev3"))));
    assert!(c.iter().any(|c| c.0 == cmd::SUBSCRIBE_EVENT));
    let at = |s: &Server, i: u32| s.output(s.streams[&i].output).unwrap().name.clone();
    assert_eq!(at(&s, fixed), "phai.card0.dev0", "one put there by name stays");
    // the screen is pulled out, and put in again
    s.cards("00-00: HDA Analog : HDA Analog : playback 1\n");
    assert_eq!((name(&s), at(&s, i)), ("phai.card0.dev0".into(), "phai.card0.dev0".into()));
    s.cards(CARDS);
    assert_eq!((name(&s), at(&s, i)), ("phai.card1.dev3".into(), "phai.card1.dev3".into()));
    // nothing at all: time goes on
    s.cards("");
    assert_eq!((name(&s), at(&s, i), at(&s, fixed), s.outputs.len()), (NOTHING.into(), NOTHING.into(), NOTHING.into(), 1));
    s.cards(CARDS);
    assert_eq!((s.outputs.len(), at(&s, fixed)), (2, "phai.card0.dev0".into()));
    // by hand to the other, and back with the rest
    s.control(&Want::Move { stream: i, output: Some("phai.card0.dev0".into()) }, false);
    assert_eq!(at(&s, i), "phai.card0.dev0");
    s.control(&Want::Move { stream: i, output: None }, false);
    assert_eq!(at(&s, i), "phai.card1.dev3");
    assert!(s.control(&Want::Output("nowhere".into()), true).contains("no such output"));
}

/// The Bluetooth speaker's way (phai-sound's speaker.rs), word for word.
#[test]
fn a_pipe_for_the_bluetooth_speaker() {
    let pipes = Pipes::default();
    let made = pipes.0.clone();
    let mut s = Server::new(Box::new(pipes), Kept::default());
    s.cards(CARDS);
    let mut p = Prog::new(&mut s, 13, "/usr/bin/phai-sound");
    let load = |p: &mut Prog, s: &mut Server, n: &str, a: &str| p.ask(s, cmd::LOAD_MODULE, |t| { t.string(Some(n)).string(Some(a)); });
    let args = phai_sound::speaker::module_args("ลำโพงครัว", "/run/user/1000/phai-bluetooth.pcm", 44_100, 2);
    let b = load(&mut p, &mut s, "module-pipe-sink", &args).unwrap();
    let m = Reader::new(&b).u32().unwrap();
    assert_eq!(*made.borrow(), ["/run/user/1000/phai-bluetooth.pcm"]);
    let o = s.outputs.iter().find(|o| o.name == phai_sound::speaker::SINK).unwrap();
    assert_eq!((o.words.as_str(), o.rate), ("ลำโพงครัว", 44_100));
    assert_ne!(o.id, s.in_use(), "used only when chosen");
    p.ask(&mut s, cmd::SET_DEFAULT_SINK, |t| { t.string(Some(phai_sound::speaker::SINK)); }).unwrap();
    assert_eq!(s.output(s.in_use()).unwrap().name, phai_sound::speaker::SINK);
    assert_eq!(load(&mut p, &mut s, "module-pipe-sink", &args), Err(err::INVALID), "one of a name");
    p.ask(&mut s, cmd::UNLOAD_MODULE, |t| { t.u32(m); }).unwrap();
    assert!(made.borrow().is_empty());
    assert_eq!(s.output(s.in_use()).unwrap().name, "phai.card0.dev0");
    // no way to write a file in the home from a program shut in a box
    for f in ["/home/a/.profile", "/run/user/1000/a/b", "x"] {
        assert_eq!(load(&mut p, &mut s, "module-pipe-sink", &format!("file={f}")), Err(err::MODINITFAILED));
    }
    for bad in ["", "file", "file='", "file=/run/user/1000/a rate=x", "file=/run/user/1000/a rate=1", "file=/run/user/1000/a channels=0", "file=/run/user/1000/a sink_name='a b'"] {
        assert_eq!(load(&mut p, &mut s, "module-pipe-sink", bad), Err(err::INVALID), "{bad}");
    }
    assert_eq!(load(&mut p, &mut s, "module-null-sink", ""), Err(err::NOENTITY));
    for i in 0..9 {
        let r = load(&mut p, &mut s, "module-pipe-sink", &format!("sink_name=s{i} file=/run/user/1000/f{i}"));
        assert_eq!(r.is_ok(), i < 8);
    }
}

/// A program hears silence until root allows it; the answer holds for the program, not for another.
#[test]
fn who_may_listen() {
    let mut s = server();
    let (mut a, mut b) = (Prog::new(&mut s, 35, "/usr/bin/spy"), Prog::new(&mut s, 35, "/usr/bin/call"));
    let ((_, ia), (_, ib)) = (a.record(&mut s, None).unwrap(), b.record(&mut s, None).unwrap());
    let mic = s.inputs[0].id;
    assert!(s.listened(mic) && !s.allowed(mic), "the microphone is not opened for nobody");
    let level = |s: &mut Server, p: &Prog| {
        s.microphone(mic, &[[0.5; 2]; 480], 48_000);
        let c: Vec<u8> = p.came(s).into_iter().filter(|c| c.0 == u32::MAX).flat_map(|c| c.2).collect();
        assert_eq!(c.len(), 960);
        i16::from_le_bytes([c[100], c[101]])
    };
    assert_eq!(level(&mut s, &a), 0);
    b.came(&mut s);
    let yes = |id| Want::Listen { id, allow: true };
    assert!(s.control(&yes(ia), false).contains("only the desktop"));
    assert_eq!(level(&mut s, &a), 0);
    b.came(&mut s);
    s.control(&yes(ib), true);
    assert_eq!(level(&mut s, &b), 16_384);
    a.came(&mut s);
    assert_eq!(level(&mut s, &a), 0, "the other still hears nothing");
    b.came(&mut s);
    let (_, again) = b.record(&mut s, None).unwrap();
    assert_eq!(s.state().listeners.iter().find(|l| l.id == again).unwrap().allowed, Some(true));
    s.control(&Want::Listen { id: ib, allow: false }, true);
    assert!(!s.allowed(mic));
    // what plays is as private as the microphone, and never stands in for one
    let of = |s: &Server, id| s.state().listeners.iter().find(|l| l.id == id).unwrap().allowed;
    let (_, m) = a.record(&mut s, Some("phai.card0.dev0.monitor")).unwrap();
    assert_eq!(of(&s, m), None);
    s.control(&yes(m), true);
    assert_eq!((of(&s, m), of(&s, ia)), (Some(true), None), "a yes to what plays is no yes to the microphone");
    let (_, mic_again) = a.record(&mut s, None).unwrap();
    assert_eq!(of(&s, mic_again), None);
    let (_, m) = b.record(&mut s, Some("phai.card0.dev0.monitor")).unwrap();
    assert_eq!(of(&s, m), None, "nor a no");
    s.cards("00-00: HDA Analog : HDA Analog : playback 1\n");
    assert!(a.came(&mut s).iter().any(|c| c.0 == cmd::RECORD_STREAM_KILLED));
    assert_eq!(a.record(&mut s, None), Err(err::NOENTITY));
}

#[test]
fn what_plays_recorded() {
    let mut s = server();
    let mut p = Prog::new(&mut s, 35, "/a");
    let (_, l) = p.record(&mut s, Some("@DEFAULT_MONITOR@")).unwrap();
    s.control(&Want::Listen { id: l, allow: true }, true);
    let o = s.in_use();
    assert!(s.active(o), "silence is recorded too");
    s.opened(o, 48_000);
    s.control(&Want::Volume { percent: 10, of: Of::InUse }, false);
    let (ch, _, _) = p.play(&mut s, 0, None);
    s.receive(p.id, &packet(ch, &flat(8000, 960)));
    mixed(&mut s, 960);
    let c: Vec<u8> = p.came(&mut s).into_iter().filter(|c| c.0 == u32::MAX).flat_map(|c| c.2).collect();
    assert_eq!((c.len(), &c[1000..1002]), (1920, &8000i16.to_le_bytes()[..]), "whatever the speakers' volume");
}

/// A format offered as mpv and GStreamer do.
#[test]
fn formats_offered() {
    let f = |p: &[(&'static str, &'static str)]| chosen(&(1, p.to_vec()), None);
    let s = f(&[("format.sample_format", "\"s16le\""), ("format.rate", "44100"), ("format.channels", "6"), ("format.channel_map", "\"front-left,front-right,front-center,lfe,rear-left,rear-right\"")]).unwrap();
    assert_eq!((s.format, s.rate, s.map), (Format::S16Le, 44_100, vec![1, 2, 3, 7, 5, 6]));
    let s = f(&[("format.sample_format", "[\"float32le\",\"s16le\"]"), ("format.rate", "{\"min\":8000,\"max\":44100}")]).unwrap();
    assert_eq!((s.format, s.rate, s.map), (Format::F32Le, 44_101, vec![1, 2]));
    for bad in [&[("format.rate", "\"x\"")][..], &[("format.channels", "999")], &[("format.channels", "0")], &[("format.sample_format", "\"ac3\"")], &[("format.rate", "0")]] {
        assert_eq!(f(bad), None, "{bad:?}");
    }
    assert_eq!(chosen(&(3, vec![]), None), None, "AC-3 as it is");
}

/// One that never reads: no more of its is read, and in the end it is let go; the others hear nothing of it.
#[test]
fn one_that_never_reads() {
    let mut s = server();
    let o = s.in_use();
    s.opened(o, 48_000);
    let (mut a, mut b) = (Prog::new(&mut s, 35, "/a"), Prog::new(&mut s, 35, "/b"));
    a.ask(&mut s, cmd::SUBSCRIBE, |t| { t.u32(0xFFFF); }).unwrap();
    let mut n = 0;
    while s.hungry(a.id) {
        a.send(&mut s, cmd::GET_SINK_INFO_LIST, |_| {});
        n += 1;
        assert!(n < 1000);
    }
    let held = s.outbox(a.id).len();
    for i in 0..5000 {
        s.control(&Want::Volume { percent: i % 100, of: Of::InUse }, false);
    }
    assert_eq!(s.outbox(a.id).len(), held, "news is left out");
    // a runner that read on all the same
    while s.dead(a.id).is_none() {
        a.send(&mut s, cmd::GET_SINK_INFO_LIST, |_| {});
        assert!(s.outbox(a.id).len() <= STUCK + SLOW);
    }
    b.ask(&mut s, cmd::STAT, |_| {}).unwrap();
    s.left(a.id);
    for i in 0..200 {
        assert_eq!(s.connect(Peer::default()).is_some(), i < CLIENTS - 1, "{i}");
    }
}

/// No more than there is room for: streams, sound held.
#[test]
fn limits() {
    let mut s = server();
    let mut all: Vec<(Prog, Vec<u32>)> = vec![];
    for i in 0..5 {
        let mut p = Prog::new(&mut s, 35, "/a");
        let n = if i < 4 { STREAMS_EACH } else { 0 };
        let ch = (0..n).map(|_| p.play(&mut s, 0, None).0).collect();
        all.push((p, ch));
    }
    let b = all[4].0.ask(&mut s, cmd::CREATE_PLAYBACK_STREAM, |t| {
        t.sample_spec(3, 2, 48_000).channel_map(&[1, 2]).u32(DEFAULT).string(None).u32(DEFAULT).bool(false).u32(DEFAULT).u32(DEFAULT).u32(DEFAULT).u32(0).volume(&[NORM; 2]);
        (0..9).for_each(|_| { t.bool(false); });
        t.props(&[("", ""); 0]);
        (0..7).for_each(|_| { t.bool(false); });
        t.u8(0);
    });
    assert_eq!(b, Err(err::TOOLARGE));
    let much = flat(1, 1 << 20);
    for (p, ch) in &all {
        for c in ch {
            s.receive(p.id, &packet(*c, &much));
        }
    }
    let held: usize = s.streams.values().map(|s| s.play.holds()).sum();
    assert!(held <= ROOM && held > ROOM - (8 << 20), "{held}");
}

fn dice(seed: u64) -> impl FnMut(u64) -> u64 {
    let mut x = seed | 1;
    move |n| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) % n.max(1)
    }
}

/// Everything a program can send, whole and broken, in any order and any pieces, with the machine changing under it: no panic,
/// no memory without end, no sound past full, and a program beside it is served all along. `PHAI_FUZZ_ROUNDS` for a long go.
#[test]
fn anything_at_all_from_a_program() {
    let rounds: u64 = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(25);
    for seed in 1..=rounds {
        let mut d = dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut s = server();
        let mut good = Prog::new(&mut s, 35, "/good");
        let mut bad: Vec<Prog> = (0..3).map(|i| Prog::new(&mut s, [13, 21, 35][i], "/bad")).collect();
        for p in &mut bad {
            p.play(&mut s, 0, None);
            let _ = p.record(&mut s, Some("@DEFAULT_MONITOR@"));
        }
        for _ in 0..300 {
            let k = d(3) as usize;
            let c = d(105) as u32;
            let mut t = Tags::command(c, d(1 << 16) as u32);
            // values of any kind, near what is meant
            let small = [0, 1, 2, 3, 5, 9, 14, 20, NORM, DEFAULT, 960, 1 << 20];
            for _ in 0..d(26) {
                match d(12) {
                    0..=3 => drop(t.u32(small[d(12) as usize])),
                    4..=6 => drop(t.bool(d(2) == 0)),
                    7 => drop(t.string([None, Some("phai.card0.dev0"), Some("module-pipe-sink"), Some("file=/run/user/1000/a"), Some("@DEFAULT_SINK@")][d(5) as usize])),
                    8 => drop(t.props(&[("media.name", "\"x\""), ("format.rate", "1"), ("format.channels", "[2]")])),
                    9 => drop(t.volume(&vec![d(1 << 32) as u32; d(33) as usize])),
                    10 => drop(t.sample_spec(d(14) as u8, d(34) as u8, d(400_000) as u32).channel_map(&vec![d(52) as u8; d(33) as usize])),
                    _ => drop(t.u8(d(4) as u8)),
                }
            }
            let mut p = match d(4) {
                // a stream that can be made, of any kind
                0 => {
                    let ch = 1 + d(8) as u8;
                    let mut t = Tags::command(cmd::CREATE_PLAYBACK_STREAM, 7);
                    t.sample_spec(d(13) as u8, ch, 1 + d(384_000) as u32).channel_map(&usual(ch)).u32(DEFAULT).string(None).u32(small[d(12) as usize]).bool(d(4) == 0).u32(small[d(12) as usize]).u32(small[d(12) as usize]).u32(small[d(12) as usize]).u32(0).volume(&vec![d(1 << 18) as u32; ch as usize]);
                    (0..9).for_each(|_| { t.bool(d(2) == 0); });
                    t.props(&[("application.name", "z")]);
                    (0..6).for_each(|_| { t.bool(d(2) == 0); });
                    t.bool(false).u8(0);
                    t.packet()
                }
                1 | 2 => t.packet(),
                _ => {
                    let mut p = packet(d(6) as u32, &(0..d(3000) * 24).map(|_| d(256) as u8).collect::<Vec<_>>());
                    p[19] = d(5) as u8;
                    if d(3) == 0 {
                        p[12..16].copy_from_slice(&((d(100) * 24) as u32).to_be_bytes());
                    }
                    p
                }
            };
            if d(12) == 0 && !p.is_empty() {
                let i = d(p.len() as u64) as usize;
                p[i] ^= 1 << d(8);
            }
            let mut b = &p[..];
            while !b.is_empty() {
                let n = (1 + d(b.len() as u64) as usize).min(b.len());
                s.receive(bad[k].id, &b[..n]);
                b = &b[n..];
            }
            match d(20) {
                0 => s.cards(""),
                1 => s.cards(CARDS),
                2 => {
                    let o = s.in_use();
                    s.stopped(o);
                }
                3 => drop(s.control(&Want::Listen { id: d(60) as u32, allow: true }, true)),
                _ => {}
            }
            for o in s.outputs.iter().map(|o| (o.id, o.rate)).collect::<Vec<_>>() {
                if s.active(o.0) {
                    s.opened(o.0, o.1);
                    let mut x = vec![[0.0; 2]; 1 + d(700) as usize];
                    s.mix(o.0, &mut x);
                    assert!(x.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0), "seed {seed}");
                    s.heard(o.0, d(500) as u32);
                }
            }
            if d(3) > 0 {
                bad.iter().for_each(|p| drop(p.came(&mut s)));
            }
            if s.dead(bad[k].id).is_some() {
                s.left(bad[k].id);
                bad[k] = Prog::new(&mut s, 13 + d(23) as u32, "/bad");
            }
            if s.dead(good.id).is_some() {
                // another may end it (KILL_CLIENT): then it comes again
                s.left(good.id);
                good = Prog::new(&mut s, 35, "/good");
            }
            good.ask(&mut s, cmd::STAT, |_| {}).unwrap();
        }
        assert!(s.clients.len() == 4 && s.streams.len() <= STREAMS && s.modules.len() <= 8);
        bad.iter().chain([&good]).for_each(|p| s.left(p.id));
        s.outputs.iter().map(|o| o.id).collect::<Vec<_>>().into_iter().for_each(|o| s.stopped(o));
        assert!(s.streams.is_empty() && s.records.is_empty() && s.clients.is_empty(), "seed {seed}: nothing is left behind");
    }
}
