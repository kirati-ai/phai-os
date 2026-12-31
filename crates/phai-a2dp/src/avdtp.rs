//! AVDTP 1.3's signalling, pure: bytes and the time in, bytes and events out. It asks (initiator) and answers
//! (acceptor) both, for a source of sound or, in tests, for a speaker.

/// Default signalling command timeout in milliseconds (AVDTP 6.2 leaves it to the program).
pub const SIGNAL_TIMEOUT_MS: u64 = 5_000;
/// Maximum reassembly buffer size for incoming fragmented signals.
pub const MAX_REASSEMBLY_LEN: usize = 1024;
/// Minimum valid signalling MTU.
pub const MIN_MTU: usize = 48;

/// AVDTP signal identifiers (AVDTP 1.3, Section 8.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Signal {
    Discover = 0x01,
    GetCapabilities = 0x02,
    SetConfiguration = 0x03,
    GetConfiguration = 0x04,
    Reconfigure = 0x05,
    Open = 0x06,
    Start = 0x07,
    Close = 0x08,
    Suspend = 0x09,
    Abort = 0x0A,
    SecurityControl = 0x0B,
    GetAllCapabilities = 0x0C,
    DelayReport = 0x0D,
}

impl Signal {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v & 0x3F {
            0x01 => Some(Self::Discover),
            0x02 => Some(Self::GetCapabilities),
            0x03 => Some(Self::SetConfiguration),
            0x04 => Some(Self::GetConfiguration),
            0x05 => Some(Self::Reconfigure),
            0x06 => Some(Self::Open),
            0x07 => Some(Self::Start),
            0x08 => Some(Self::Close),
            0x09 => Some(Self::Suspend),
            0x0A => Some(Self::Abort),
            0x0B => Some(Self::SecurityControl),
            0x0C => Some(Self::GetAllCapabilities),
            0x0D => Some(Self::DelayReport),
            _ => None,
        }
    }
}

/// AVDTP error codes (AVDTP 1.3, Section 8.20.6).
pub mod err {
    pub const BAD_HEADER_FORMAT: u8 = 0x01;
    pub const BAD_LENGTH: u8 = 0x11;
    pub const BAD_ACP_SEID: u8 = 0x12;
    pub const SEP_IN_USE: u8 = 0x13;
    pub const SEP_NOT_IN_USE: u8 = 0x14;
    pub const BAD_SERV_CATEGORY: u8 = 0x17;
    pub const BAD_PAYLOAD_FORMAT: u8 = 0x18;
    pub const NOT_SUPPORTED_COMMAND: u8 = 0x19;
    pub const INVALID_CAPABILITIES: u8 = 0x1A;
    pub const BAD_RECOVERY_TYPE: u8 = 0x22;
    pub const BAD_MEDIA_TRANSPORT_FORMAT: u8 = 0x23;
    pub const BAD_STATE: u8 = 0x31;
}

/// AVDTP packet types (2-bit field in byte 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PacketType {
    Single = 0,
    Start = 1,
    Continue = 2,
    End = 3,
}

/// AVDTP message types (2-bit field in byte 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MsgType {
    Command = 0,
    GeneralReject = 1,
    Accept = 2,
    Reject = 3,
}

/// Stream End Point (SEP) state (AVDTP 1.3, Section 9.1), in the order they are come through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SepState {
    Idle,
    Configured,
    Open,
    Streaming,
    Closing,
    Aborting,
}

/// One parsed AVDTP signalling message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub label: u8,
    pub msg_type: MsgType,
    pub signal: Option<Signal>,
    pub raw_signal: u8,
    pub payload: Vec<u8>,
}

/// Fragment an AVDTP signalling message into L2CAP packets honoring `mtu` (>= 48).
pub fn encode_packets(
    label: u8,
    msg_type: MsgType,
    raw_signal: u8,
    payload: &[u8],
    mtu: usize,
) -> Vec<Vec<u8>> {
    let mtu = mtu.max(MIN_MTU);
    let lbl = (label & 0x0F) << 4;
    let mt = msg_type as u8;
    let sig_byte = raw_signal & 0x3F;

    if payload.len() + 2 <= mtu {
        let mut p = Vec::with_capacity(payload.len() + 2);
        p.push(lbl | ((PacketType::Single as u8) << 2) | mt);
        p.push(sig_byte);
        p.extend_from_slice(payload);
        return vec![p];
    }

    let nosp = (1 + (payload.len() - (mtu - 3)).div_ceil(mtu - 1)).min(255) as u8;
    let mut out = Vec::new();
    let first_take = (mtu - 3).min(payload.len());
    let mut start = Vec::with_capacity(3 + first_take);
    start.push(lbl | ((PacketType::Start as u8) << 2) | mt);
    start.push(nosp);
    start.push(sig_byte);
    start.extend_from_slice(&payload[..first_take]);
    out.push(start);

    let mut off = first_take;
    while off < payload.len() {
        let chunk = (mtu - 1).min(payload.len() - off);
        let is_end = off + chunk == payload.len();
        let pt = if is_end { PacketType::End } else { PacketType::Continue };
        let mut pkt = Vec::with_capacity(1 + chunk);
        pkt.push(lbl | ((pt as u8) << 2) | mt);
        pkt.extend_from_slice(&payload[off..off + chunk]);
        out.push(pkt);
        off += chunk;
    }
    out
}

/// Bounded incoming signalling fragment reassembler.
#[derive(Default)]
pub struct Reassembler {
    active: Option<(u8, MsgType, u8, u8)>, // (label, msg_type, raw_signal, expected_remaining)
    buf: Vec<u8>,
}

impl Reassembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.active = None;
        self.buf.clear();
    }

    /// Feed one L2CAP signalling packet. Returns `Ok(Some(msg))` when complete.
    pub fn feed(&mut self, pkt: &[u8]) -> Result<Option<Message>, u8> {
        let Some(&h0) = pkt.first() else {
            return Err(err::BAD_LENGTH);
        };
        let label = (h0 >> 4) & 0x0F;
        let pt = (h0 >> 2) & 0x03;
        let msg_type = match h0 & 0x03 {
            0 => MsgType::Command,
            1 => MsgType::GeneralReject,
            2 => MsgType::Accept,
            _ => MsgType::Reject,
        };
        match pt {
            0 => {
                // Single packet resets any incomplete fragment sequence.
                self.reset();
                let Some(&sig_byte) = pkt.get(1) else {
                    return Err(err::BAD_LENGTH);
                };
                if pkt.len() - 2 > MAX_REASSEMBLY_LEN {
                    return Err(err::BAD_LENGTH);
                }
                let raw_signal = sig_byte & 0x3F;
                Ok(Some(Message {
                    label,
                    msg_type,
                    signal: Signal::from_u8(raw_signal),
                    raw_signal,
                    payload: pkt[2..].to_vec(),
                }))
            }
            1 => {
                // Start packet.
                self.reset();
                if pkt.len() < 3 {
                    return Err(err::BAD_LENGTH);
                }
                let nosp = pkt[1];
                if nosp < 2 {
                    return Err(err::BAD_HEADER_FORMAT);
                }
                let raw_signal = pkt[2] & 0x3F;
                let data = &pkt[3..];
                if data.len() > MAX_REASSEMBLY_LEN {
                    return Err(err::BAD_LENGTH);
                }
                self.buf.extend_from_slice(data);
                self.active = Some((label, msg_type, raw_signal, nosp - 1));
                Ok(None)
            }
            2 | 3 => {
                // Continue or End packet.
                let Some((exp_label, exp_mt, raw_signal, rem)) = self.active else {
                    return Err(err::BAD_HEADER_FORMAT);
                };
                if label != exp_label || msg_type != exp_mt || rem == 0 {
                    self.reset();
                    return Err(err::BAD_HEADER_FORMAT);
                }
                let data = &pkt[1..];
                if self.buf.len() + data.len() > MAX_REASSEMBLY_LEN {
                    self.reset();
                    return Err(err::BAD_LENGTH);
                }
                self.buf.extend_from_slice(data);
                let new_rem = rem - 1;
                if pt == 3 {
                    let payload = std::mem::take(&mut self.buf);
                    self.active = None;
                    Ok(Some(Message {
                        label,
                        msg_type,
                        signal: Signal::from_u8(raw_signal),
                        raw_signal,
                        payload,
                    }))
                } else {
                    self.active = Some((exp_label, exp_mt, raw_signal, new_rem));
                    Ok(None)
                }
            }
            _ => unreachable!(),
        }
    }
}

/// Output event from [`Session`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    ReplyAccept { label: u8, signal: Signal, payload: Vec<u8> },
    ReplyReject { label: u8, signal: Signal, error: u8 },
    StateChanged { seid: u8, state: SepState },
    DelayReport { seid: u8, delay_tenths_ms: u16 },
    TimedOut { label: u8, signal: Signal },
    CloseChannel,
}

#[derive(Clone, Debug)]
struct Pending {
    label: u8,
    signal: Signal,
    seid: u8,
    deadline_ms: u64,
    /// The configuration asked for: in force when the other end accepts it.
    config: Option<Vec<u8>>,
}

/// AVDTP 1.3 signalling state machine (supports acting as INT, ACP, or both simultaneously).
pub struct Session {
    pub local_seid: u8,
    /// This end is the source of the sound (its Discover answer says so), else the speaker.
    pub source: bool,
    /// The other end's SEID, from its Set Configuration.
    pub peer_seid: u8,
    /// Looks at a configuration the other end asks for: the category and the error it is refused with (8.20.6).
    pub check: fn(&[u8]) -> Result<(), (u8, u8)>,
    pub state: SepState,
    pub capabilities: Vec<u8>,
    pub configured: Option<Vec<u8>>,
    pub mtu: usize,
    next_label: u8,
    pending: Option<Pending>,
    reasm: Reassembler,
    pub out_packets: Vec<Vec<u8>>,
    pub events: Vec<Event>,
}

impl Session {
    pub fn new(local_seid: u8, capabilities: Vec<u8>, mtu: usize) -> Self {
        Self {
            local_seid: local_seid & 0x3F,
            source: false,
            peer_seid: 0,
            check: |_| Ok(()),
            state: SepState::Idle,
            capabilities,
            configured: None,
            mtu: mtu.max(MIN_MTU),
            next_label: 0,
            pending: None,
            reasm: Reassembler::new(),
            out_packets: Vec::new(),
            events: Vec::new(),
        }
    }

    pub fn take_packets(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.out_packets)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn alloc_label(&mut self) -> u8 {
        let l = self.next_label;
        self.next_label = (self.next_label + 1) & 0x0F;
        l
    }

    fn emit_msg(&mut self, label: u8, mt: MsgType, sig: u8, payload: &[u8]) {
        let pkts = encode_packets(label, mt, sig, payload, self.mtu);
        self.out_packets.extend(pkts);
    }

    /// Send an AVDTP command (Initiator side).
    pub fn send_command(&mut self, sig: Signal, seid: u8, payload: &[u8], now_ms: u64) -> Result<u8, &'static str> {
        if self.pending.is_some() && sig != Signal::Abort {
            return Err("AVDTP: command already in flight");
        }
        let label = self.alloc_label();
        self.emit_msg(label, MsgType::Command, sig as u8, payload);
        if sig == Signal::Abort {
            self.set_state(SepState::Aborting);
        }
        self.pending = Some(Pending {
            label,
            signal: sig,
            seid,
            deadline_ms: now_ms.saturating_add(SIGNAL_TIMEOUT_MS),
            config: (sig == Signal::SetConfiguration).then(|| payload.get(2..).unwrap_or(&[]).to_vec()),
        });
        Ok(label)
    }

    /// When [`Session::tick`] has something to do: the answer waited for is late.
    pub fn deadline(&self) -> Option<u64> {
        self.pending.as_ref().map(|p| p.deadline_ms)
    }

    /// Whether a command waits for its answer.
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    /// Check command timeout. When expired: sends `Abort`, then requests `CloseChannel`.
    pub fn tick(&mut self, now_ms: u64) {
        let expired = self.pending.as_ref().is_some_and(|p| now_ms >= p.deadline_ms);
        if !expired {
            return;
        }
        let p = self.pending.take().unwrap();
        self.events.push(Event::TimedOut { label: p.label, signal: p.signal });
        if p.signal != Signal::Abort {
            let lbl = self.alloc_label();
            self.emit_msg(lbl, MsgType::Command, Signal::Abort as u8, &[p.seid << 2]);
        }
        self.set_state(SepState::Idle);
        self.configured = None;
        self.events.push(Event::CloseChannel);
    }

    /// Notify session that the L2CAP signalling channel was closed in any state.
    pub fn channel_closed(&mut self) {
        self.pending = None;
        self.reasm.reset();
        self.configured = None;
        self.set_state(SepState::Idle);
    }

    fn set_state(&mut self, s: SepState) {
        if self.state != s {
            self.state = s;
            self.events.push(Event::StateChanged { seid: self.local_seid, state: s });
        }
    }

    /// Feed one incoming L2CAP signalling packet (never panics on malformed input).
    pub fn on_packet(&mut self, pkt: &[u8]) {
        let msg = match self.reasm.feed(pkt) {
            Ok(Some(m)) => m,
            Ok(None) => return,
            Err(_) => return,
        };
        match msg.msg_type {
            MsgType::Command => self.handle_command(msg),
            MsgType::Accept => self.handle_accept(msg),
            MsgType::Reject | MsgType::GeneralReject => self.handle_reject(msg),
        }
    }

    fn handle_command(&mut self, msg: Message) {
        let Some(sig) = msg.signal else {
            self.emit_msg(msg.label, MsgType::GeneralReject, msg.raw_signal, &[]);
            return;
        };
        match sig {
            Signal::Discover => {
                // SEP info: [seid<<2 | in_use<<1, media_type<<4 | tsep<<3]
                let in_use = if self.state != SepState::Idle { 1u8 } else { 0u8 };
                let info = [(self.local_seid << 2) | (in_use << 1), if self.source { 0x00 } else { 0x08 }]; // audio; source or sink
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &info);
            }
            Signal::GetCapabilities | Signal::GetAllCapabilities => {
                let Some(&b0) = msg.payload.first() else {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_LENGTH]);
                    return;
                };
                if (b0 >> 2) != self.local_seid {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_ACP_SEID]);
                    return;
                }
                let caps = self.capabilities.clone();
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &caps);
            }
            Signal::SetConfiguration => {
                if msg.payload.len() < 2 {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[0, err::BAD_LENGTH]);
                    return;
                }
                let acp_seid = msg.payload[0] >> 2;
                if acp_seid != self.local_seid {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[0, err::BAD_ACP_SEID]);
                    return;
                }
                if self.state != SepState::Idle {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[0, err::SEP_IN_USE]);
                    return;
                }
                if let Err((category, error)) = (self.check)(&msg.payload[2..]) {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[category, error]);
                    return;
                }
                self.peer_seid = msg.payload[1] >> 2;
                self.configured = Some(msg.payload[2..].to_vec());
                self.set_state(SepState::Configured);
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &[]);
            }
            Signal::GetConfiguration => {
                let Some(&b0) = msg.payload.first() else {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_LENGTH]);
                    return;
                };
                if (b0 >> 2) != self.local_seid {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_ACP_SEID]);
                    return;
                }
                let Some(cfg) = self.configured.clone() else {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_STATE]);
                    return;
                };
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &cfg);
            }
            Signal::Reconfigure => {
                if msg.payload.is_empty() {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[0, err::BAD_LENGTH]);
                    return;
                }
                if (msg.payload[0] >> 2) != self.local_seid {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[0, err::BAD_ACP_SEID]);
                    return;
                }
                if self.state != SepState::Open {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[0, err::BAD_STATE]);
                    return;
                }
                if let Err((category, error)) = (self.check)(&msg.payload[1..]) {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[category, error]);
                    return;
                }
                self.configured = Some(msg.payload[1..].to_vec());
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &[]);
            }
            Signal::Open => {
                let Some(&b0) = msg.payload.first() else {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_LENGTH]);
                    return;
                };
                if (b0 >> 2) != self.local_seid {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_ACP_SEID]);
                    return;
                }
                if self.state != SepState::Configured {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_STATE]);
                    return;
                }
                self.set_state(SepState::Open);
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &[]);
            }
            Signal::Start => {
                let Some(&b0) = msg.payload.first() else {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[0, err::BAD_LENGTH]);
                    return;
                };
                if (b0 >> 2) != self.local_seid {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[b0, err::BAD_ACP_SEID]);
                    return;
                }
                if self.state != SepState::Open {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[b0, err::BAD_STATE]);
                    return;
                }
                self.set_state(SepState::Streaming);
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &[]);
            }
            Signal::Close => {
                let Some(&b0) = msg.payload.first() else {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_LENGTH]);
                    return;
                };
                if (b0 >> 2) != self.local_seid {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_ACP_SEID]);
                    return;
                }
                if !matches!(self.state, SepState::Open | SepState::Streaming) {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_STATE]);
                    return;
                }
                self.configured = None;
                self.set_state(SepState::Idle);
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &[]);
            }
            Signal::Suspend => {
                let Some(&b0) = msg.payload.first() else {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[0, err::BAD_LENGTH]);
                    return;
                };
                if (b0 >> 2) != self.local_seid {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[b0, err::BAD_ACP_SEID]);
                    return;
                }
                if self.state != SepState::Streaming {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[b0, err::BAD_STATE]);
                    return;
                }
                self.set_state(SepState::Open);
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &[]);
            }
            Signal::Abort => {
                self.configured = None;
                self.set_state(SepState::Idle);
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &[]);
            }
            Signal::SecurityControl => {
                // Security Control is refused.
                self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::NOT_SUPPORTED_COMMAND]);
            }
            Signal::DelayReport => {
                if msg.payload.len() < 3 {
                    self.emit_msg(msg.label, MsgType::Reject, sig as u8, &[err::BAD_LENGTH]);
                    return;
                }
                let seid = msg.payload[0] >> 2;
                let delay = u16::from_be_bytes([msg.payload[1], msg.payload[2]]);
                self.events.push(Event::DelayReport { seid, delay_tenths_ms: delay });
                self.emit_msg(msg.label, MsgType::Accept, sig as u8, &[]);
            }
        }
    }

    fn handle_accept(&mut self, msg: Message) {
        let Some(ref p) = self.pending else {
            return; // Duplicate or unsolicited accept ignored.
        };
        if p.label != msg.label || Some(p.signal) != msg.signal {
            return; // Wrong transaction label ignored.
        }
        let p = self.pending.take().unwrap();
        match p.signal {
            Signal::SetConfiguration => {
                self.configured = p.config;
                self.peer_seid = p.seid;
                self.set_state(SepState::Configured);
            }
            Signal::Open => self.set_state(SepState::Open),
            Signal::Start => self.set_state(SepState::Streaming),
            Signal::Suspend => self.set_state(SepState::Open),
            Signal::Close | Signal::Abort => {
                self.configured = None;
                self.set_state(SepState::Idle);
            }
            _ => {}
        }
        self.events.push(Event::ReplyAccept {
            label: p.label,
            signal: p.signal,
            payload: msg.payload,
        });
    }

    fn handle_reject(&mut self, msg: Message) {
        let Some(ref p) = self.pending else {
            return;
        };
        if p.label != msg.label {
            return;
        }
        let p = self.pending.take().unwrap();
        let code = msg.payload.last().copied().unwrap_or(err::BAD_HEADER_FORMAT);
        self.events.push(Event::ReplyReject {
            label: p.label,
            signal: p.signal,
            error: code,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump(a: &mut Session, b: &mut Session) {
        loop {
            let ap = a.take_packets();
            let bp = b.take_packets();
            if ap.is_empty() && bp.is_empty() {
                break;
            }
            for p in ap {
                b.on_packet(&p);
            }
            for p in bp {
                a.on_packet(&p);
            }
        }
    }

    #[test]
    fn full_lifecycle_and_errors() {
        let mut src = Session::new(1, vec![0x01, 0x00, 0x07, 0x06, 0x00, 0x00, 0xFF, 0xFF, 0x02, 0x35], 672);
        let mut snk = Session::new(2, vec![0x01, 0x00, 0x07, 0x06, 0x00, 0x00, 0x21, 0x15, 0x02, 0x35], 672);

        src.send_command(Signal::Discover, 0, &[], 0).unwrap();
        pump(&mut src, &mut snk);
        assert!(matches!(src.take_events().as_slice(), [Event::ReplyAccept { signal: Signal::Discover, .. }]));

        src.send_command(Signal::GetAllCapabilities, 2, &[2 << 2], 10).unwrap();
        pump(&mut src, &mut snk);
        assert!(matches!(src.take_events().as_slice(), [Event::ReplyAccept { signal: Signal::GetAllCapabilities, .. }]));

        // Wrong state: Start before SetConfiguration/Open -> rejected with BAD_STATE.
        src.send_command(Signal::Start, 2, &[2 << 2], 20).unwrap();
        pump(&mut src, &mut snk);
        assert!(matches!(src.take_events().as_slice(), [Event::ReplyReject { signal: Signal::Start, error: err::BAD_STATE, .. }]));

        // SecurityControl refused.
        src.send_command(Signal::SecurityControl, 2, &[2 << 2], 30).unwrap();
        pump(&mut src, &mut snk);
        assert!(matches!(src.take_events().as_slice(), [Event::ReplyReject { signal: Signal::SecurityControl, error: err::NOT_SUPPORTED_COMMAND, .. }]));

        // Normal flow: SetConfiguration -> GetConfiguration -> Open -> Reconfigure -> Start -> Suspend -> Close.
        src.send_command(Signal::SetConfiguration, 2, &[2 << 2, 1 << 2, 0x07, 0x06, 0, 0, 0x21, 0x15, 2, 53], 40).unwrap();
        pump(&mut src, &mut snk);
        assert_eq!(snk.state, SepState::Configured);
        assert_eq!(src.state, SepState::Configured);

        src.send_command(Signal::GetConfiguration, 2, &[2 << 2], 50).unwrap();
        pump(&mut src, &mut snk);
        assert!(src.take_events().iter().any(|e| matches!(e, Event::ReplyAccept { signal: Signal::GetConfiguration, .. })));

        src.send_command(Signal::Open, 2, &[2 << 2], 60).unwrap();
        pump(&mut src, &mut snk);
        assert_eq!(snk.state, SepState::Open);

        src.send_command(Signal::Reconfigure, 2, &[2 << 2, 0x07, 0x06, 0, 0, 0x21, 0x15, 2, 35], 70).unwrap();
        pump(&mut src, &mut snk);

        src.send_command(Signal::Start, 2, &[2 << 2], 80).unwrap();
        pump(&mut src, &mut snk);
        assert_eq!(snk.state, SepState::Streaming);

        src.send_command(Signal::DelayReport, 2, &[2 << 2, 0x05, 0xDC], 85).unwrap();
        pump(&mut src, &mut snk);
        assert!(snk.take_events().iter().any(|e| matches!(e, Event::DelayReport { delay_tenths_ms: 1500, .. })));

        src.send_command(Signal::Suspend, 2, &[2 << 2], 90).unwrap();
        pump(&mut src, &mut snk);
        assert_eq!(snk.state, SepState::Open);

        src.send_command(Signal::Close, 2, &[2 << 2], 100).unwrap();
        pump(&mut src, &mut snk);
        assert_eq!(snk.state, SepState::Idle);
    }

    #[test]
    fn fragmentation_every_mtu_and_timeout_and_labels() {
        let payload: Vec<u8> = (0u8..200).collect();
        for mtu in 48..=220 {
            let pkts = encode_packets(5, MsgType::Command, Signal::SetConfiguration as u8, &payload, mtu);
            let mut r = Reassembler::new();
            let mut got = None;
            for p in pkts {
                assert!(p.len() <= mtu);
                if let Some(m) = r.feed(&p).unwrap() {
                    got = Some(m);
                }
            }
            let m = got.unwrap();
            assert_eq!(m.label, 5);
            assert_eq!(m.payload, payload);
        }

        // Timeout sends Abort then CloseChannel; wrong label and duplicate accept ignored.
        let mut src = Session::new(1, vec![], 672);
        let lbl = src.send_command(Signal::Discover, 0, &[], 1000).unwrap();
        // Wrong label reply ignored.
        src.on_packet(&[((lbl + 1) & 0x0F) << 4 | MsgType::Accept as u8, Signal::Discover as u8]);
        assert!(src.pending.is_some());
        src.tick(1000 + SIGNAL_TIMEOUT_MS - 1);
        assert!(src.pending.is_some());
        src.tick(1000 + SIGNAL_TIMEOUT_MS);
        let evs = src.take_events();
        assert!(evs.iter().any(|e| matches!(e, Event::TimedOut { .. })));
        assert!(evs.iter().any(|e| matches!(e, Event::CloseChannel)));
        // Duplicate accept after timeout ignored cleanly.
        src.on_packet(&[(lbl << 4) | MsgType::Accept as u8, Signal::Discover as u8]);
        assert!(src.take_events().is_empty());
    }

    #[test]
    fn command_by_state_matrix_13x6() {
        let states = [
            SepState::Idle,
            SepState::Configured,
            SepState::Open,
            SepState::Streaming,
            SepState::Closing,
            SepState::Aborting,
        ];
        let signals = [
            Signal::Discover,
            Signal::GetCapabilities,
            Signal::SetConfiguration,
            Signal::GetConfiguration,
            Signal::Reconfigure,
            Signal::Open,
            Signal::Start,
            Signal::Close,
            Signal::Suspend,
            Signal::Abort,
            Signal::SecurityControl,
            Signal::GetAllCapabilities,
            Signal::DelayReport,
        ];
        for &st in &states {
            let mut row = String::new();
            for &sig in &signals {
                let mut snk = Session::new(2, vec![0x01, 0x00], 672);
                snk.state = st;
                if matches!(st, SepState::Configured | SepState::Open | SepState::Streaming) {
                    snk.configured = Some(vec![0x07, 0x06, 0, 0, 0x21, 0x15, 2, 53]);
                }
                let payload: &[u8] = match sig {
                    Signal::Discover => &[],
                    Signal::SetConfiguration => &[2 << 2, 1 << 2, 0x07, 0x06],
                    Signal::DelayReport => &[2 << 2, 0x01, 0x00],
                    _ => &[2 << 2],
                };
                let pkts = encode_packets(1, MsgType::Command, sig as u8, payload, 672);
                for p in pkts { snk.on_packet(&p); }
                let rsp = snk.take_packets();
                assert!(!rsp.is_empty());
                let mt = rsp[0][0] & 0x03;
                row.push(if mt == MsgType::Accept as u8 { 'A' } else { 'R' });
            }
            println!("AVDTP matrix {st:?}: {row}");
        }
    }

    #[test]
    fn fuzz_1m_packets_no_panic_bounded() {
        let mut snk = Session::new(2, vec![0x01, 0x00, 0x07, 0x06, 0, 0, 0x21, 0x15, 2, 53], 672);
        let mut rng: u64 = 0xDEAD_BEEF_CAFE_BABE;
        let mut pkt = [0u8; 64];
        for _ in 0..1_000_000 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let len = (rng as usize) % pkt.len();
            for b in &mut pkt[..len] {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                *b = (rng >> 33) as u8;
            }
            snk.on_packet(&pkt[..len]);
            snk.out_packets.clear();
            snk.events.clear();
            assert!(snk.reasm.buf.len() <= MAX_REASSEMBLY_LEN);
        }
    }
}
