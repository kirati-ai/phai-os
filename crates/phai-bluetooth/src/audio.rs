//! Sound to paired speakers and headphones (A2DP), without its sockets: which speaker is connected and when, AVDTP's
//! talk with it ([`phai_a2dp::avdtp`]), and the person's sound program at the other side ([`phai_a2dp::wire`]), whose
//! packets go to the speaker as they come. Bytes and the time in, [`Io`] out, as [`crate::hid`].
//!
//! A speaker mostly comes by itself when it is turned on. It is given [`LET_IT_BEGIN`] to open the channel and choose; then this
//! side does. One that is not there is asked a few times and then left alone: paging takes the radio from everything else.

use crate::core::{Core, Device, Event as CoreEvent};
use crate::hid::{HidEvent, InputState};
use crate::kind::Group;
use crate::mgmt::Status;
use crate::{Address, AddressType};
use phai_a2dp::a2dp::{select_config, SbcCaps, MEDIA_HEADER_LEN};
use phai_a2dp::avdtp::{Event, SepState, Session, Signal};
use phai_a2dp::sbc::Config;
use phai_a2dp::wire::{Say, Tell};
use std::collections::{BTreeMap, VecDeque};

pub use phai_a2dp::a2dp::AVDTP_PSM as PSM;

/// The service class of what plays sound: Audio Sink (A2DP 5.3).
pub const AUDIO_SINK: u16 = 0x110B;
/// How long a speaker has to open and choose by itself before this side does.
pub const LET_IT_BEGIN: u64 = 1_500;
/// From the first channel to ready.
pub const SETUP: u64 = 12_000;
/// How long after each failure in a row it is asked again; after the last, not until it comes or a person asks.
pub const AGAIN: [u64; 3] = [3_000, 10_000, 30_000];
/// The most media packets held while the radio is busy (some 150 ms of sound): past that the oldest go, or the sound
/// would come later and later behind the picture.
pub const QUEUE: usize = 12;
/// The most speakers looked after.
pub const MAX_SPEAKERS: usize = 16;
/// This side's stream end point.
const SEID: u8 = 1;

/// Service categories (AVDTP 8.21) and the media codec's bytes (A2DP 4.3.1).
const MEDIA_TRANSPORT: u8 = 1;
const MEDIA_CODEC: u8 = 7;
const NOT_SUPPORTED_CODEC_TYPE: u8 = 0xC2;

pub type LinkId = u32;
type Key = (u16, Address);

#[derive(Debug, Clone, PartialEq)]
pub enum Io {
    /// A channel to `peer` on [`PSM`] from adapter `local`: signalling the first, the sound the second.
    Connect { link: LinkId, local: Address, peer: Address },
    Send { link: LinkId, data: Vec<u8> },
    Close { link: LinkId },
}

struct Dev {
    local: Address,
    name: String,
    /// The signalling channel, and whether it is open.
    link: Option<(LinkId, bool)>,
    /// The sound's channel.
    media: Option<(LinkId, bool)>,
    session: Session,
    /// The speaker's stream end points not asked yet, and the one in use.
    seps: VecDeque<u8>,
    peer: u8,
    config: Option<Config>,
    mtu: usize,
    ready: bool,
    streaming: bool,
    /// It opened the channel: this side begins at this time if it has not.
    begin_at: Option<u64>,
    /// Setting up must be done by.
    until: Option<u64>,
    /// Asked again at.
    again: Option<u64>,
    failures: usize,
    /// It refused to rest: left started, though nothing is sent.
    restless: bool,
    /// It has no key for this machine any more.
    lost: bool,
}

/// Whether a paired device is one sound goes to over classic Bluetooth.
pub fn is_speaker(d: &Device) -> bool {
    d.paired && d.address_type() == AddressType::BrEdr && (d.uuids.contains(&AUDIO_SINK) || d.kind.group() == Group::Audio)
}

/// Whether `d` is the Low Energy face of a speaker whose classic one is in the list too: most speakers show both, under one
/// name and two addresses, and the sound goes to the classic one only. One that is paired stays, so that it can be forgotten.
pub fn is_twin(d: &Device, all: &[&Device]) -> bool {
    let low = |d: &Device| d.address_type() != AddressType::BrEdr;
    !d.paired && !d.saved && low(d) && d.name.is_some() && all.iter().any(|o| !low(o) && o.name == d.name && o.kind.group() == Group::Audio)
}

/// The service capabilities in `b` (category, length, value), up to one cut short.
fn categories(b: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let (c, n) = (*b.get(at)?, usize::from(*b.get(at + 1)?));
        let v = b.get(at + 2..at + 2 + n)?;
        at += 2 + n;
        Some((c, v))
    })
}

/// SBC's four bytes among a stream end point's capabilities: media type audio (0), codec type SBC (0).
fn sbc(b: &[u8]) -> Option<SbcCaps> {
    categories(b).find_map(|(c, v)| (c == MEDIA_CODEC && v.len() >= 6 && v[0] >> 4 == 0 && v[1] == 0).then(|| SbcCaps::from_bytes(&v[2..6]))?)
}

/// This side's capabilities, or one configuration of them, as they are sent.
fn capabilities(c: SbcCaps) -> Vec<u8> {
    let mut v = vec![MEDIA_TRANSPORT, 0, MEDIA_CODEC, 6, 0, 0];
    v.extend_from_slice(&c.to_bytes());
    v
}

/// A configuration the speaker chose: sound's transport and one SBC way, nothing else.
fn acceptable(b: &[u8]) -> Result<(), (u8, u8)> {
    if let Some((c, _)) = categories(b).find(|(c, _)| ![MEDIA_TRANSPORT, MEDIA_CODEC].contains(c)) {
        return Err((c, phai_a2dp::avdtp::err::INVALID_CAPABILITIES));
    }
    sbc(b).and_then(SbcCaps::one).map(|_| ()).ok_or((MEDIA_CODEC, NOT_SUPPORTED_CODEC_TYPE))
}

/// The state a stream is in once `signal` is accepted: refused there already, somebody else brought it there.
fn reached_by(signal: Signal) -> SepState {
    match signal {
        Signal::Open => SepState::Open,
        Signal::Start => SepState::Streaming,
        Signal::Suspend | Signal::Close | Signal::Abort => SepState::Aborting,
        _ => SepState::Configured,
    }
}

fn session(mtu: usize) -> Session {
    let mut s = Session::new(SEID, capabilities(SbcCaps::source_default()), mtu);
    s.source = true;
    s.check = acceptable;
    s
}

#[derive(Default)]
pub struct Audio {
    devs: BTreeMap<Key, Dev>,
    /// The adapters that are on, and their addresses.
    adapters: BTreeMap<u16, Address>,
    next_link: LinkId,
    io: VecDeque<Io>,
    events: VecDeque<HidEvent>,
    /// The speaker the sound goes to.
    active: Option<Key>,
    client: bool,
    wants: bool,
    tells: VecDeque<Vec<u8>>,
    queue: VecDeque<Vec<u8>>,
    dropped: u64,
}

impl Audio {
    pub fn new() -> Audio {
        Audio::default()
    }

    pub fn pop_io(&mut self) -> Option<Io> {
        self.io.pop_front()
    }

    pub fn take_events(&mut self) -> Vec<HidEvent> {
        self.events.drain(..).collect()
    }

    /// Media packets thrown away since the last asking: the radio could not take them in time.
    pub fn take_dropped(&mut self) -> u64 {
        std::mem::take(&mut self.dropped)
    }

    pub fn state(&self, index: u16, a: Address) -> Option<InputState> {
        let d = self.devs.get(&(index, a))?;
        Some(match () {
            _ if d.lost => InputState::Lost,
            _ if d.ready => InputState::Ready,
            _ if d.link.is_some() => InputState::Connecting,
            _ if d.again.is_some() => InputState::Waiting,
            _ => InputState::Off,
        })
    }

    fn event(&mut self, e: HidEvent) {
        if self.events.len() >= 64 {
            self.events.pop_front();
        }
        self.events.push_back(e);
    }

    fn new_link(&mut self) -> LinkId {
        // of the 2^32 a few are open: the next is never one of them
        self.next_link = self.next_link.wrapping_add(1).max(1);
        self.next_link
    }

    fn key_of(&self, link: LinkId) -> Option<Key> {
        self.devs.iter().find(|(_, d)| [d.link, d.media].iter().flatten().any(|l| l.0 == link)).map(|(k, _)| *k)
    }

    /// Whether `link` is still wanted (one closed here may have more packets waiting).
    pub fn has_link(&self, link: LinkId) -> bool {
        self.key_of(link).is_some()
    }

    // ---- what the core says ----

    fn register(&mut self, index: u16, a: Address, core: &Core) -> bool {
        let Some(&local) = self.adapters.get(&index) else { return false };
        let Some(dev) = core.device(index, a).filter(|d| is_speaker(d)) else { return self.devs.contains_key(&(index, a)) };
        if !self.devs.contains_key(&(index, a)) && self.devs.len() >= MAX_SPEAKERS {
            self.event(HidEvent::Failed(index, a, format!("more than {MAX_SPEAKERS} speakers: this one is not connected")));
            return false;
        }
        self.know(index, a, local, dev.label());
        true
    }

    fn know(&mut self, index: u16, a: Address, local: Address, name: String) {
        let d = self.devs.entry((index, a)).or_insert_with(|| Dev {
            local,
            name: String::new(),
            link: None,
            media: None,
            session: session(672),
            seps: VecDeque::new(),
            peer: 0,
            config: None,
            mtu: 0,
            ready: false,
            streaming: false,
            begin_at: None,
            until: None,
            again: None,
            failures: 0,
            restless: false,
            lost: false,
        });
        (d.local, d.name) = (local, name);
    }

    pub fn on_core(&mut self, e: &CoreEvent, core: &Core, now: u64) {
        match e {
            CoreEvent::AdapterAdded(i) | CoreEvent::AdapterChanged(i) => {
                let Some(a) = core.adapter(*i) else { return };
                if a.powered() && self.adapters.insert(*i, a.address).is_none() {
                    let paired: Vec<Address> = core.devices(*i).iter().filter(|d| is_speaker(d)).map(|d| d.address).collect();
                    // one after another: the radio pages one at a time
                    for (n, addr) in paired.into_iter().enumerate() {
                        if self.register(*i, addr, core) {
                            self.soon((*i, addr), now + LET_IT_BEGIN * (n as u64 + 1));
                        }
                    }
                } else if !a.powered() {
                    self.adapter_off(*i, now);
                }
            }
            CoreEvent::AdapterRemoved(i) => {
                self.adapter_off(*i, now);
                self.devs.retain(|k, _| k.0 != *i);
            }
            CoreEvent::Paired(i, a) | CoreEvent::Connected(i, a) => {
                if self.register(*i, *a, core) {
                    if let Some(d) = self.devs.get_mut(&(*i, *a)) {
                        d.failures = 0;
                        d.lost &= !matches!(e, CoreEvent::Paired(..));
                    }
                    self.soon((*i, *a), now + LET_IT_BEGIN);
                }
            }
            CoreEvent::Disconnected(i, a, reason) => {
                let key = (*i, *a);
                self.end(key, now);
                if let Some(d) = self.devs.get_mut(&key) {
                    // 1: out of reach, and may come back; 4: its key is gone; the rest somebody meant
                    d.lost |= reason.0 == 4;
                    d.again = (reason.0 == 1).then_some(now + AGAIN[1]);
                }
            }
            CoreEvent::PairFailed(i, a, st) if *st == Status::AUTH_FAILED => {
                self.end((*i, *a), now);
                if let Some(d) = self.devs.get_mut(&(*i, *a)) {
                    (d.lost, d.again) = (true, None);
                }
            }
            CoreEvent::Forgotten(i, a) => {
                self.end((*i, *a), now);
                self.devs.remove(&(*i, *a));
            }
            _ => {}
        }
    }

    fn adapter_off(&mut self, index: u16, now: u64) {
        self.adapters.remove(&index);
        for k in self.devs.keys().filter(|k| k.0 == index).copied().collect::<Vec<_>>() {
            self.end(k, now);
            if let Some(d) = self.devs.get_mut(&k) {
                d.again = None;
            }
        }
    }

    fn soon(&mut self, key: Key, at: u64) {
        if let Some(d) = self.devs.get_mut(&key).filter(|d| d.link.is_none() && !d.lost) {
            d.again = Some(d.again.map_or(at, |a| a.min(at)));
        }
    }

    /// A person asked for it. Err: it is not a speaker paired here.
    pub fn connect(&mut self, index: u16, a: Address, core: &Core, now: u64) -> Result<(), &'static str> {
        if !self.register(index, a, core) {
            return Err("not a paired input device or speaker");
        }
        self.ask(index, a, now)
    }

    fn ask(&mut self, index: u16, a: Address, now: u64) -> Result<(), &'static str> {
        let Some(d) = self.devs.get_mut(&(index, a)) else { return Err("not a paired input device or speaker") };
        if d.lost {
            return Err("the device forgot its pairing: forget it and pair again");
        }
        d.failures = 0;
        if d.link.is_none() {
            self.page((index, a), now);
        }
        Ok(())
    }

    // ---- the channels ----

    fn page(&mut self, key: Key, now: u64) {
        let link = self.new_link();
        let Some(d) = self.devs.get_mut(&key).filter(|d| d.link.is_none()) else { return };
        d.link = Some((link, false));
        (d.again, d.until) = (None, Some(now + SETUP));
        self.io.push_back(Io::Connect { link, local: d.local, peer: key.1 });
    }

    /// All of a speaker's channels closed, and the sound told.
    fn end(&mut self, key: Key, _now: u64) {
        let Some(d) = self.devs.get_mut(&key) else { return };
        for l in [d.media.take(), d.link.take()].into_iter().flatten() {
            self.io.push_back(Io::Close { link: l.0 });
        }
        let was = std::mem::take(&mut d.ready);
        d.streaming = false;
        d.session.channel_closed();
        let _ = d.session.take_events();
        (d.begin_at, d.until, d.config, d.restless) = (None, None, None, false);
        d.seps.clear();
        if was {
            self.event(HidEvent::Down(key.0, key.1));
            self.pick();
        }
    }

    fn failed(&mut self, key: Key, why: &str, now: u64) {
        self.end(key, now);
        let Some(d) = self.devs.get_mut(&key) else { return };
        d.again = AGAIN.get(d.failures).map(|w| now + w);
        d.failures += 1;
        self.event(HidEvent::Failed(key.0, key.1, why.to_string()));
    }

    /// A channel the speaker opened to [`PSM`]. None: not taken.
    pub fn accepted(&mut self, local: Address, peer: Address, mtu: usize, now: u64) -> Option<LinkId> {
        let index = self.adapters.iter().find(|(_, a)| **a == local).map(|(i, _)| *i)?;
        let key = (index, peer);
        let id = self.new_link();
        let d = self.devs.get_mut(&key).filter(|d| !d.lost)?;
        match d.link {
            Some((_, true)) => {
                // the second channel is the sound's, once the stream is opened by it
                if d.media.is_some() || d.session.state != SepState::Open {
                    return None;
                }
                d.media = Some((id, true));
                d.mtu = mtu;
                self.readied(key, now);
            }
            ours => {
                // both began at once: its channel is open already, ours is not
                if let Some((l, _)) = ours {
                    self.io.push_back(Io::Close { link: l });
                }
                d.link = Some((id, true));
                d.session = session(mtu);
                (d.again, d.begin_at, d.until) = (None, Some(now + LET_IT_BEGIN), Some(now + SETUP));
            }
        }
        Some(id)
    }

    pub fn link_up(&mut self, link: LinkId, mtu: usize, now: u64) {
        let Some(key) = self.key_of(link) else { return };
        let Some(d) = self.devs.get_mut(&key) else { return };
        if d.media.is_some_and(|m| m.0 == link) {
            d.media = Some((link, true));
            d.mtu = mtu;
            self.readied(key, now);
        } else {
            d.link = Some((link, true));
            d.session = session(mtu);
            self.begin(key, now);
        }
    }

    pub fn link_closed(&mut self, link: LinkId, why: &str, now: u64) {
        let Some(key) = self.key_of(link) else { return };
        // it is closed already: only the other one is left to close
        if let Some(d) = self.devs.get_mut(&key) {
            d.link = d.link.filter(|l| l.0 != link);
            d.media = d.media.filter(|l| l.0 != link);
        }
        self.failed(key, why, now);
    }

    pub fn link_data(&mut self, link: LinkId, data: &[u8], now: u64) {
        let Some(key) = self.key_of(link) else { return };
        let Some(d) = self.devs.get_mut(&key).filter(|d| d.link.is_some_and(|l| l.0 == link)) else { return };
        d.session.on_packet(data);
        self.work(key, now);
    }

    // ---- AVDTP ----

    fn begin(&mut self, key: Key, now: u64) {
        if let Some(d) = self.devs.get_mut(&key) {
            d.begin_at = None;
        }
        self.command(key, Signal::Discover, 0, &[], now);
    }

    fn command(&mut self, key: Key, sig: Signal, seid: u8, payload: &[u8], now: u64) {
        let Some(d) = self.devs.get_mut(&key) else { return };
        let _ = d.session.send_command(sig, seid, payload, now);
        self.send(key);
    }

    fn send(&mut self, key: Key) {
        let Some(d) = self.devs.get_mut(&key) else { return };
        let packets = d.session.take_packets();
        if let Some((link, true)) = d.link {
            self.io.extend(packets.into_iter().map(|data| Io::Send { link, data }));
        }
    }

    /// The next stream end point asked what it can do; none left: this speaker has nothing for us.
    fn next_sep(&mut self, key: Key, now: u64) {
        let Some(d) = self.devs.get_mut(&key) else { return };
        match d.seps.pop_front() {
            Some(s) => {
                d.peer = s;
                self.command(key, Signal::GetCapabilities, s, &[s << 2], now);
            }
            None => self.failed(key, "the speaker has no free place for SBC sound", now),
        }
    }

    /// What came of a packet, or of the time: answers sent, the next step taken.
    fn work(&mut self, key: Key, now: u64) {
        self.send(key);
        let events = match self.devs.get_mut(&key) {
            Some(d) => d.session.take_events(),
            None => return,
        };
        for e in events {
            if self.devs.get(&key).is_none_or(|d| d.link.is_none()) {
                return;
            }
            match e {
                Event::ReplyAccept { signal, payload, .. } => self.accepted_command(key, signal, &payload, now),
                // both ends asked at once and the other's asking was taken: this refusal means nothing
                Event::ReplyReject { signal, .. } if self.devs.get(&key).is_some_and(|d| d.session.state >= reached_by(signal)) => {}
                Event::ReplyReject { signal: Signal::GetCapabilities | Signal::SetConfiguration, .. } => self.next_sep(key, now),
                Event::ReplyReject { signal: Signal::Suspend, .. } => {
                    // it stays started: not asked again and again
                    if let Some(d) = self.devs.get_mut(&key) {
                        d.restless = true;
                    }
                }
                Event::ReplyReject { signal, error, .. } => return self.failed(key, &format!("the speaker refused {signal:?} (0x{error:02x})"), now),
                Event::CloseChannel => return self.failed(key, "the speaker did not answer", now),
                _ => {}
            }
        }
        self.settle(key, now);
    }

    fn accepted_command(&mut self, key: Key, signal: Signal, payload: &[u8], now: u64) {
        let link = self.new_link();
        let Some(d) = self.devs.get_mut(&key) else { return };
        if matches!(signal, Signal::Discover | Signal::GetCapabilities) && d.session.state != SepState::Idle {
            // it has chosen meanwhile
            return;
        }
        match signal {
            Signal::Discover => {
                // two bytes each (8.6.2): free, audio, a sink
                d.seps = payload.chunks_exact(2).filter(|s| s[0] & 2 == 0 && s[1] >> 4 == 0 && s[1] & 8 != 0).map(|s| s[0] >> 2).collect();
                self.next_sep(key, now);
            }
            Signal::GetCapabilities => match select_config(SbcCaps::source_default(), sbc(payload)) {
                Ok(c) => {
                    d.config = Some(c);
                    let peer = d.peer;
                    let mut p = vec![peer << 2, SEID << 2];
                    p.extend(capabilities(SbcCaps::of(c)));
                    self.command(key, Signal::SetConfiguration, peer, &p, now);
                }
                Err(_) => self.next_sep(key, now),
            },
            Signal::SetConfiguration => {
                let peer = d.peer;
                self.command(key, Signal::Open, peer, &[peer << 2], now);
            }
            Signal::Open if d.media.is_none() => {
                d.media = Some((link, false));
                self.io.push_back(Io::Connect { link, local: d.local, peer: key.1 });
            }
            _ => {}
        }
    }

    /// The stream's state, whoever changed it, made known to the sound.
    fn settle(&mut self, key: Key, now: u64) {
        let Some(d) = self.devs.get_mut(&key) else { return };
        if d.session.state != SepState::Idle {
            d.begin_at = None;
        }
        // configured by the speaker
        if let Some(c) = d.session.configured.as_deref().and_then(sbc).and_then(SbcCaps::one) {
            (d.config, d.peer) = (Some(c), d.session.peer_seid);
        }
        if d.session.state == SepState::Idle && (d.ready || d.media.is_some_and(|m| m.1)) {
            // it closed the stream and may open another; the signalling stays
            if let Some((l, _)) = d.media.take() {
                self.io.push_back(Io::Close { link: l });
            }
            (d.ready, d.streaming, d.config) = (false, false, None);
            (d.begin_at, d.until) = (Some(now + 2 * LET_IT_BEGIN), Some(now + SETUP));
            self.event(HidEvent::Down(key.0, key.1));
            self.pick();
            return;
        }
        let on = d.ready && d.session.state == SepState::Streaming;
        if on != d.streaming {
            d.streaming = on;
            if self.active == Some(key) {
                self.queue.clear();
                self.tell(if on { Tell::Go } else { Tell::Hold });
            }
        }
        self.drive(now);
    }

    fn readied(&mut self, key: Key, now: u64) {
        let Some(d) = self.devs.get_mut(&key) else { return };
        let Some(c) = d.config.filter(|c| d.mtu >= MEDIA_HEADER_LEN + c.frame_length()) else {
            return self.failed(key, "the speaker takes no packet as long as one frame of sound", now);
        };
        let _ = c;
        (d.ready, d.until, d.begin_at, d.failures) = (true, None, None, 0);
        self.event(HidEvent::Ready(key.0, key.1));
        // the one that came last is the one a person has just turned on
        self.choose(Some(key));
        self.settle(key, now);
    }

    // ---- the person's sound program ----

    fn tell(&mut self, t: Tell) {
        if self.client {
            self.tells.push_back(t.encode());
        }
    }

    fn pick(&mut self) {
        if self.active.is_some_and(|k| self.devs.get(&k).is_some_and(|d| d.ready)) {
            return;
        }
        let next = self.devs.iter().find(|(_, d)| d.ready).map(|(k, _)| *k);
        self.choose(next);
    }

    fn choose(&mut self, key: Option<Key>) {
        self.queue.clear();
        self.active = key;
        match key.and_then(|k| Some((k, self.devs.get(&k)?))) {
            Some((k, d)) => {
                let (t, on) = (d.config.map(|config| Tell::Speaker { config, mtu: d.mtu, address: k.1.to_string(), name: d.name.clone() }), d.streaming);
                if let Some(t) = t {
                    self.tell(t);
                }
                if on {
                    self.tell(Tell::Go);
                }
            }
            None => self.tell(Tell::Gone),
        }
    }

    /// The speaker started when there is sound for it, and rested when there is none.
    fn drive(&mut self, now: u64) {
        for k in self.devs.keys().copied().collect::<Vec<_>>() {
            let Some(d) = self.devs.get(&k).filter(|d| d.ready) else { continue };
            let want = self.active == Some(k) && self.client && self.wants;
            let peer = d.peer;
            // a command still unanswered is waited for: this is run again when the answer comes
            match (want, d.session.state) {
                (true, SepState::Open) => self.command(k, Signal::Start, peer, &[peer << 2], now),
                (false, SepState::Streaming) if !d.restless => self.command(k, Signal::Suspend, peer, &[peer << 2], now),
                _ => {}
            }
        }
    }

    /// The person's program came (the one before it, if any, is let go by the socket's side).
    pub fn client_open(&mut self, now: u64) {
        self.tells.clear();
        (self.client, self.wants) = (true, false);
        if self.active.is_some() {
            self.choose(self.active);
        }
        self.drive(now);
    }

    pub fn client_close(&mut self, now: u64) {
        self.tells.clear();
        self.queue.clear();
        (self.client, self.wants) = (false, false);
        self.drive(now);
    }

    /// One packet of its. False: not one it may send.
    pub fn client_input(&mut self, b: &[u8], now: u64) -> bool {
        match Say::parse(b) {
            Some(Say::Play) => self.wants = true,
            Some(Say::Rest) => self.wants = false,
            Some(Say::Media(p)) => {
                let Some(d) = self.active.and_then(|k| self.devs.get(&k)) else { return true };
                if p.len() > d.mtu {
                    return false;
                }
                if d.streaming {
                    if self.queue.len() >= QUEUE {
                        self.queue.pop_front();
                        self.dropped += 1;
                    }
                    self.queue.push_back(p.to_vec());
                }
                return true;
            }
            None => return false,
        }
        self.drive(now);
        true
    }

    /// What waits to be told to it.
    pub fn pop_tell(&mut self) -> Option<Vec<u8>> {
        self.tells.pop_front()
    }

    /// The next media packet and its channel; [`Audio::sent`] when the channel took it.
    pub fn media(&self) -> Option<(LinkId, &[u8])> {
        let (link, true) = self.active.and_then(|k| self.devs.get(&k)?.media)? else { return None };
        Some((link, self.queue.front()?))
    }

    pub fn sent(&mut self) {
        self.queue.pop_front();
    }

    // ---- time ----

    pub fn next_deadline(&self) -> Option<u64> {
        self.devs.values().flat_map(|d| [d.begin_at, d.until, d.again, d.session.deadline()]).flatten().min()
    }

    pub fn tick(&mut self, now: u64) {
        let due = |t: Option<u64>| t.is_some_and(|t| t <= now);
        for k in self.devs.keys().copied().collect::<Vec<_>>() {
            let Some(d) = self.devs.get_mut(&k) else { continue };
            if due(d.until) {
                self.failed(k, "timed out", now);
            } else if due(d.begin_at) {
                self.begin(k, now);
            } else if due(d.again) {
                d.again = None;
                if d.link.is_none() && !d.lost {
                    self.page(k, now);
                }
            } else if due(d.session.deadline()) {
                d.session.tick(now);
                self.work(k, now);
            }
        }
    }
}

#[cfg(test)]
#[path = "tests_audio.rs"]
mod tests;
