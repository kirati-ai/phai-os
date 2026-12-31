//! The remote device's side of L2CAP's signalling channel on BR/EDR (Core Vol 3 Part A 4):
//! Information, Connection, Configuration and Disconnection, Basic mode only. The host opens
//! channels; this side accepts the PSMs the device serves and refuses the rest.

pub const CID_SIGNALING: u16 = 0x0001;
pub const CID_ATT: u16 = 0x0004;
pub const CID_LE_SIGNALING: u16 = 0x0005;
pub const CID_SMP: u16 = 0x0006;
/// The first dynamically allocated channel id (2.1).
pub const CID_DYN_START: u16 = 0x0040;

/// Signalling command codes (4, Table 4.2).
pub const COMMAND_REJECT: u8 = 0x01;
pub const CONN_REQ: u8 = 0x02;
pub const CONN_RSP: u8 = 0x03;
pub const CONF_REQ: u8 = 0x04;
pub const CONF_RSP: u8 = 0x05;
pub const DISCONN_REQ: u8 = 0x06;
pub const DISCONN_RSP: u8 = 0x07;
pub const ECHO_REQ: u8 = 0x08;
pub const ECHO_RSP: u8 = 0x09;
pub const INFO_REQ: u8 = 0x0a;
pub const INFO_RSP: u8 = 0x0b;
pub const CONN_PARAM_UPDATE_RSP: u8 = 0x13;

/// Connection Response results (4.3).
pub const RESULT_SUCCESS: u16 = 0x0000;
pub const RESULT_PSM_NOT_SUPPORTED: u16 = 0x0002;
pub const RESULT_NO_RESOURCES: u16 = 0x0004;

/// One signalling command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sig {
    pub code: u8,
    pub id: u8,
    pub data: Vec<u8>,
}

impl Sig {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = vec![self.code, self.id];
        v.extend_from_slice(&(self.data.len() as u16).to_le_bytes());
        v.extend_from_slice(&self.data);
        v
    }
}

/// The commands in one C-frame (BR/EDR may carry several, 4). A command whose length runs past
/// the frame ends the reading.
pub fn parse_frame(b: &[u8]) -> Vec<Sig> {
    let mut v = Vec::new();
    let mut at = 0;
    while at + 4 <= b.len() {
        let len = u16::from_le_bytes([b[at + 2], b[at + 3]]) as usize;
        let Some(data) = b.get(at + 4..at + 4 + len) else { break };
        v.push(Sig { code: b[at], id: b[at + 1], data: data.to_vec() });
        at += 4 + len;
    }
    v
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

/// One channel the host opened to this device.
#[derive(Debug, Clone)]
pub struct Chan {
    pub psm: u16,
    /// This side's end (the host writes to it).
    pub local: u16,
    /// The host's end (this side writes to it).
    pub remote: u16,
    /// The host's Configuration Request answered.
    pub conf_in: bool,
    /// This side's Configuration Request answered by the host.
    pub conf_out: bool,
}

impl Chan {
    pub fn open(&self) -> bool {
        self.conf_in && self.conf_out
    }
}

/// The channels of one ACL link, as the remote device sees them.
#[derive(Debug, Default)]
pub struct Signaling {
    pub chans: Vec<Chan>,
    next_id: u8,
    /// The longest packet this side takes, said when it is not 672.
    pub mtu: Option<u16>,
    /// The PSMs this device answers.
    pub psms: Vec<u16>,
}

/// What a signalling frame from the host led to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Signalling commands to send back (each its own C-frame).
    pub replies: Vec<Sig>,
    /// Channels that became open (both configurations done): their psm and local id.
    pub opened: Vec<(u16, u16)>,
    /// Channels closed (psm, local id).
    pub closed: Vec<(u16, u16)>,
}

/// More channels than this on one link are refused (a HID device has 3 at most: SDP, control,
/// interrupt).
pub const MAX_CHANS: usize = 16;

impl Signaling {
    pub fn new(psms: &[u16]) -> Signaling {
        Signaling { chans: Vec::new(), next_id: 1, mtu: None, psms: psms.to_vec() }
    }

    /// This side's configuration for the host's channel `remote`: Basic mode, and its MTU if it has one of its own (5.1).
    fn configure(&mut self, remote: u16) -> Sig {
        let id = self.id();
        let mut data = remote.to_le_bytes().to_vec();
        data.extend_from_slice(&0u16.to_le_bytes());
        if let Some(m) = self.mtu {
            data.extend_from_slice(&[0x01, 2]);
            data.extend_from_slice(&m.to_le_bytes());
        }
        Sig { code: CONF_REQ, id, data }
    }

    /// This side opens a channel to the host's `psm` (Connection Request, 4.2).
    pub fn connect(&mut self, psm: u16) -> Sig {
        let (id, local) = (self.id(), self.free_cid());
        self.chans.push(Chan { psm, local, remote: 0, conf_in: false, conf_out: false });
        let mut data = psm.to_le_bytes().to_vec();
        data.extend_from_slice(&local.to_le_bytes());
        Sig { code: CONN_REQ, id, data }
    }

    fn id(&mut self) -> u8 {
        let i = self.next_id;
        self.next_id = if self.next_id == 0xff { 1 } else { self.next_id + 1 };
        i
    }

    pub fn by_psm(&self, psm: u16) -> Option<&Chan> {
        self.chans.iter().find(|c| c.psm == psm && c.open())
    }

    pub fn by_local(&self, cid: u16) -> Option<&Chan> {
        self.chans.iter().find(|c| c.local == cid)
    }

    fn free_cid(&self) -> u16 {
        (CID_DYN_START..=0xffff).find(|c| !self.chans.iter().any(|ch| ch.local == *c)).unwrap_or(CID_DYN_START)
    }

    /// One C-frame from the host.
    pub fn frame(&mut self, b: &[u8]) -> Outcome {
        let mut out = Outcome::default();
        for s in parse_frame(b) {
            self.command(s, &mut out);
        }
        out
    }

    fn reject(id: u8) -> Sig {
        // reason 0x0000: Command not understood (4.1)
        Sig { code: COMMAND_REJECT, id, data: vec![0, 0] }
    }

    fn command(&mut self, s: Sig, out: &mut Outcome) {
        let d = &s.data;
        match s.code {
            INFO_REQ => {
                let Some(kind) = le16(d, 0) else { return out.replies.push(Self::reject(s.id)) };
                let mut data = kind.to_le_bytes().to_vec();
                match kind {
                    // the connectionless MTU (4.10)
                    0x0001 => data.extend_from_slice(&[0, 0, 0x9e, 0x02]),
                    // extended features: none (Basic mode only, no fixed channels past signalling)
                    0x0002 => data.extend_from_slice(&[0, 0, 0, 0, 0, 0]),
                    // fixed channels: signalling only
                    0x0003 => data.extend_from_slice(&[0, 0, 0x02, 0, 0, 0, 0, 0, 0, 0]),
                    // not supported
                    _ => data.extend_from_slice(&1u16.to_le_bytes()),
                }
                out.replies.push(Sig { code: INFO_RSP, id: s.id, data });
            }
            CONN_REQ => {
                let (Some(psm), Some(scid)) = (le16(d, 0), le16(d, 2)) else { return out.replies.push(Self::reject(s.id)) };
                let result = if !self.psms.contains(&psm) {
                    RESULT_PSM_NOT_SUPPORTED
                } else if self.chans.len() >= MAX_CHANS {
                    RESULT_NO_RESOURCES
                } else {
                    RESULT_SUCCESS
                };
                let local = if result == RESULT_SUCCESS {
                    // a host that opens the same psm again: the old channel is gone for it
                    if let Some(i) = self.chans.iter().position(|c| c.remote == scid) {
                        let c = self.chans.remove(i);
                        out.closed.push((c.psm, c.local));
                    }
                    let local = self.free_cid();
                    self.chans.push(Chan { psm, local, remote: scid, conf_in: false, conf_out: false });
                    local
                } else {
                    0
                };
                let mut data = Vec::new();
                data.extend_from_slice(&local.to_le_bytes());
                data.extend_from_slice(&scid.to_le_bytes());
                data.extend_from_slice(&result.to_le_bytes());
                data.extend_from_slice(&0u16.to_le_bytes());
                out.replies.push(Sig { code: CONN_RSP, id: s.id, data });
                if result == RESULT_SUCCESS {
                    let conf = self.configure(scid);
                    out.replies.push(conf);
                }
            }
            CONF_REQ => {
                let Some(dcid) = le16(d, 0) else { return out.replies.push(Self::reject(s.id)) };
                let Some(c) = self.chans.iter_mut().find(|c| c.local == dcid) else {
                    // reason 0x0002: invalid CID in request, with the two ids (4.1)
                    let mut data = vec![2, 0];
                    data.extend_from_slice(&dcid.to_le_bytes());
                    data.extend_from_slice(&0u16.to_le_bytes());
                    return out.replies.push(Sig { code: COMMAND_REJECT, id: s.id, data });
                };
                let flags = le16(d, 2).unwrap_or(0);
                // every option accepted as asked (Basic mode, the host's MTU)
                let mut data = c.remote.to_le_bytes().to_vec();
                data.extend_from_slice(&(flags & 1).to_le_bytes());
                data.extend_from_slice(&RESULT_SUCCESS.to_le_bytes());
                out.replies.push(Sig { code: CONF_RSP, id: s.id, data });
                if flags & 1 == 0 {
                    let was = c.open();
                    c.conf_in = true;
                    if !was && c.open() {
                        out.opened.push((c.psm, c.local));
                    }
                }
            }
            CONF_RSP => {
                let (Some(scid), Some(result)) = (le16(d, 0), le16(d, 4)) else { return };
                if let Some(c) = self.chans.iter_mut().find(|c| c.local == scid) {
                    if result == RESULT_SUCCESS {
                        let was = c.open();
                        c.conf_out = true;
                        if !was && c.open() {
                            out.opened.push((c.psm, c.local));
                        }
                    }
                }
            }
            DISCONN_REQ => {
                let (Some(dcid), Some(scid)) = (le16(d, 0), le16(d, 2)) else { return out.replies.push(Self::reject(s.id)) };
                if let Some(i) = self.chans.iter().position(|c| c.local == dcid && c.remote == scid) {
                    let c = self.chans.remove(i);
                    out.closed.push((c.psm, c.local));
                }
                out.replies.push(Sig { code: DISCONN_RSP, id: s.id, data: d[..4].to_vec() });
            }
            DISCONN_RSP => {
                let Some(dcid) = le16(d, 0) else { return };
                if let Some(i) = self.chans.iter().position(|c| c.remote == dcid) {
                    let c = self.chans.remove(i);
                    out.closed.push((c.psm, c.local));
                }
            }
            ECHO_REQ => out.replies.push(Sig { code: ECHO_RSP, id: s.id, data: d.clone() }),
            CONN_RSP => {
                let (Some(dcid), Some(scid), Some(result)) = (le16(d, 0), le16(d, 2), le16(d, 4)) else { return };
                let Some(i) = self.chans.iter().position(|c| c.local == scid && c.remote == 0) else { return };
                match result {
                    RESULT_SUCCESS => {
                        self.chans[i].remote = dcid;
                        let conf = self.configure(dcid);
                        out.replies.push(conf);
                    }
                    // pending: the host is still asking for its security
                    0x0001 => {}
                    _ => {
                        let c = self.chans.remove(i);
                        out.closed.push((c.psm, c.local));
                    }
                }
            }
            // answers to requests this side never sends, and rejects of them: nothing to do
            COMMAND_REJECT | ECHO_RSP | INFO_RSP => {}
            _ => out.replies.push(Self::reject(s.id)),
        }
    }

    /// This side closes the channel on `psm` (Disconnection Request; it is gone at once here).
    pub fn close(&mut self, psm: u16) -> Option<Sig> {
        let i = self.chans.iter().position(|c| c.psm == psm)?;
        let c = self.chans.remove(i);
        let id = self.id();
        let mut data = c.remote.to_le_bytes().to_vec();
        data.extend_from_slice(&c.local.to_le_bytes());
        Some(Sig { code: DISCONN_REQ, id, data })
    }
}
