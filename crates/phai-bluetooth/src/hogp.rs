//! HID over GATT, the host's side (HOGP 1.0, on GATT: Core Vol 3 Part G 4): over one LE link's
//! ATT channel, without a socket - PDUs in ([`Hogp::input`]), PDUs out ([`Hogp::pop_out`]), the
//! clock given. In order: exchange the MTU; find the primary services (HID 0x1812, every
//! instance up to MAX_HID_SERVICES; Battery 0x180F; Device Information 0x180A); their
//! characteristics; the Report characteristics' descriptors (Client Characteristic
//! Configuration 0x2902, Report Reference 0x2908); read the Report Map (long, by Read Blob), HID
//! Information, every Report Reference, PnP ID and the battery level; put the device in Report
//! Protocol; turn on notifications of every input report; then [`HogpEvent::Ready`]. After
//! that each notification is an input report for the kernel (its Report ID put first when the
//! map numbers its reports), and the kernel's output, GET_REPORT and SET_REPORT go back as
//! writes and reads. One request at a time, as ATT allows; a request unanswered for 30 s ends it.

use crate::att::{self, err, prop, uuid, Characteristic, Pdu, Request, Service, Uuid};
use crate::uhid;
use std::collections::VecDeque;

/// The most HID service instances used on one device (a keyboard with a touchpad has two).
pub const MAX_HID_SERVICES: usize = 4;
/// The most Report characteristics kept per HID service.
pub const MAX_REPORTS: usize = 32;
/// The most requests discovery may send before the device is given up as looping.
pub const MAX_STEPS: u32 = 1024;
/// The most of the kernel's reads and writes waiting for the device.
pub const MAX_QUEUE: usize = 64;
/// The wait before asking again after the link was asked to be encrypted.
pub const SECURITY_RETRY: u64 = 500;

/// Report Reference's report types (HOGP 1.0 / HIDS 1.0, 3.6.2).
pub const REPORT_INPUT: u8 = 1;
pub const REPORT_OUTPUT: u8 = 2;
pub const REPORT_FEATURE: u8 = 3;

/// The kernel's report type (uhid) as HID over GATT numbers it.
pub fn report_type(uhid_type: u8) -> u8 {
    match uhid_type {
        uhid::FEATURE_REPORT => REPORT_FEATURE,
        uhid::OUTPUT_REPORT => REPORT_OUTPUT,
        _ => REPORT_INPUT,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub handle: u16,
    pub props: u8,
    /// Its Report ID and type, once its Report Reference is read (type 0: not known; unused).
    pub id: u8,
    pub kind: u8,
    pub ccc: Option<u16>,
    reference: Option<u16>,
    /// The last handle of the characteristic (where its descriptors end).
    end: u16,
    /// Notifications turned on.
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HidService {
    pub start: u16,
    pub end: u16,
    pub map: Vec<u8>,
    map_handle: Option<u16>,
    info_handle: Option<u16>,
    mode: Option<(u16, u8)>,
    decls: Vec<u16>,
    pub country: u8,
    pub reports: Vec<Report>,
    /// The map has Report ID items: reports are numbered.
    pub numbered: bool,
    /// Why it cannot be used (no map, a map too large or broken).
    pub failed: Option<String>,
}

/// PnP ID (Device Information 0x2A50): source (1 Bluetooth SIG, 2 USB), vendor, product, version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pnp {
    pub source: u8,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HogpEvent {
    /// Everything read and notifications on: [`Hogp::services`] holds the maps.
    Ready,
    /// An input report for HID service `svc`, its ID first when numbered.
    Input { svc: usize, data: Vec<u8> },
    /// The battery's level in percent.
    Battery(u8),
    /// The kernel's GET_REPORT (`data`) or SET_REPORT (`data` None) answered; `err` an errno.
    Reply { svc: usize, id: u32, err: u16, data: Option<Vec<u8>> },
    /// The device wants the link encrypted (`mitm` false) or encrypted with a key a person
    /// checked (`mitm` true, for Insufficient Authentication): raise the socket's security.
    Elevate { mitm: bool },
    /// The link is of no use any more: close it. `lost`: the device refused its keys (it was
    /// unpaired on its side).
    Failed { reason: String, lost: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Svc {
    Hid(usize),
    Battery,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Job {
    Mtu,
    Services { start: u16 },
    Chars { svc: Svc, start: u16, end: u16 },
    Descs { svc: Svc, report: usize, start: u16, end: u16 },
    ReadMap { svc: usize, offset: u16 },
    ReadInfo { svc: usize },
    ReadRef { svc: usize, report: usize },
    ReadPnp,
    ReadBattery,
    Enable { svc: Svc, report: usize },
    GetReport { svc: usize, report: usize, id: u32 },
    SetReport { svc: usize, report: usize, id: u32, value: Vec<u8> },
    Output { handle: u16, value: Vec<u8> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    Mtu,
    Services,
    Chars,
    Descs,
    Reads,
    Enable,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Default)]
struct Battery {
    start: u16,
    end: u16,
    level: Option<(u16, u8, u16)>,
    decls: Vec<u16>,
    ccc: Option<u16>,
}

pub struct Hogp {
    pub mtu: u16,
    phase: Phase,
    waiting: Option<(Job, Request, u64)>,
    not_before: u64,
    queue: VecDeque<Job>,
    hid: Vec<HidService>,
    battery: Option<Battery>,
    info: Option<(u16, u16)>,
    pnp_handle: Option<u16>,
    pub pnp: Option<Pnp>,
    elevated: bool,
    steps: u32,
    out: VecDeque<Vec<u8>>,
    events: Vec<HogpEvent>,
    /// Notifications that came before the reports were ready, dropped (counted for the log).
    pub early: u32,
}

fn le16(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

impl Hogp {
    /// A client for a link just opened: its first request (the MTU) is waiting in pop_out.
    pub fn new(now: u64) -> Hogp {
        let mut h = Hogp {
            mtu: att::DEFAULT_MTU,
            phase: Phase::Mtu,
            waiting: None,
            not_before: 0,
            queue: VecDeque::from([Job::Mtu]),
            hid: vec![],
            battery: None,
            info: None,
            pnp_handle: None,
            pnp: None,
            elevated: false,
            steps: 0,
            out: VecDeque::new(),
            events: vec![],
            early: 0,
        };
        h.pump(now);
        h
    }

    pub fn pop_out(&mut self) -> Option<Vec<u8>> {
        self.out.pop_front()
    }

    pub fn take_events(&mut self) -> Vec<HogpEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn ready(&self) -> bool {
        self.phase == Phase::Ready
    }

    pub fn failed(&self) -> bool {
        self.phase == Phase::Failed
    }

    /// The HID services found (those with `failed` None are usable once Ready).
    pub fn services(&self) -> &[HidService] {
        &self.hid
    }

    /// When [`Hogp::tick`] must run next.
    pub fn next_deadline(&self) -> Option<u64> {
        if self.phase == Phase::Failed {
            return None;
        }
        let w = self.waiting.as_ref().map(|w| w.2 + att::TIMEOUT);
        let r = (self.waiting.is_none() && !self.queue.is_empty() && self.not_before > 0).then_some(self.not_before);
        w.into_iter().chain(r).min()
    }

    /// Time passes: a request unanswered too long ends the link; a delayed retry goes.
    pub fn tick(&mut self, now: u64) {
        if let Some((_, _, at)) = &self.waiting {
            if now >= at + att::TIMEOUT {
                self.fail("the device stopped answering (ATT timeout)", false);
                return;
            }
        }
        self.pump(now);
    }

    /// The link is gone: what waits is answered (the kernel's reads and writes with EIO).
    pub fn close(&mut self) {
        self.fail("the link closed", false);
    }

    fn fail(&mut self, reason: &str, lost: bool) {
        if self.phase == Phase::Failed {
            return;
        }
        self.phase = Phase::Failed;
        // the kernel's questions still waiting get their answer: it is not coming
        let jobs: Vec<Job> = self.waiting.take().map(|w| w.0).into_iter().chain(self.queue.drain(..)).collect();
        for j in jobs {
            self.refuse(&j);
        }
        self.events.push(HogpEvent::Failed { reason: reason.to_string(), lost });
    }

    /// A kernel's request that will not be done, answered with EIO.
    fn refuse(&mut self, j: &Job) {
        match j {
            Job::GetReport { svc, id, .. } => self.events.push(HogpEvent::Reply { svc: *svc, id: *id, err: uhid::EIO, data: Some(vec![]) }),
            Job::SetReport { svc, id, .. } => self.events.push(HogpEvent::Reply { svc: *svc, id: *id, err: uhid::EIO, data: None }),
            _ => {}
        }
    }

    /// Requests sent while none waits; phases advanced as each one's work ends.
    fn pump(&mut self, now: u64) {
        while self.waiting.is_none() && self.phase != Phase::Failed {
            if self.not_before > now {
                return;
            }
            let Some(job) = self.queue.pop_front() else {
                if !self.advance() {
                    return;
                }
                continue;
            };
            let Some(req) = self.request(&job) else { continue };
            if self.phase < Phase::Ready {
                self.steps += 1;
                if self.steps > MAX_STEPS {
                    self.fail("the device's services do not end (too many requests)", false);
                    return;
                }
            }
            self.out.push_back(req.encode());
            self.waiting = Some((job, req, now));
        }
    }

    /// The request a job sends; None when it has nothing left to do.
    fn request(&self, job: &Job) -> Option<Request> {
        Some(match job {
            Job::Mtu => Request::ExchangeMtu(att::OUR_MTU),
            Job::Services { start } => Request::ReadByGroupType { start: *start, end: 0xFFFF, uuid: Uuid::U16(uuid::PRIMARY_SERVICE) },
            Job::Chars { start, end, .. } => Request::ReadByType { start: *start, end: *end, uuid: Uuid::U16(uuid::CHARACTERISTIC) },
            Job::Descs { start, end, .. } => Request::FindInformation { start: *start, end: *end },
            Job::ReadMap { svc, offset } => {
                let h = self.hid.get(*svc)?.map_handle?;
                if *offset == 0 {
                    Request::Read(h)
                } else {
                    Request::ReadBlob { handle: h, offset: *offset }
                }
            }
            Job::ReadInfo { svc } => Request::Read(self.hid.get(*svc)?.info_handle?),
            Job::ReadRef { svc, report } => Request::Read(self.hid.get(*svc)?.reports.get(*report)?.reference?),
            Job::ReadPnp => Request::Read(self.pnp_handle?),
            Job::ReadBattery => Request::Read(self.battery.as_ref()?.level?.0),
            Job::Enable { svc: Svc::Hid(s), report } => Request::Write { handle: self.hid.get(*s)?.reports.get(*report)?.ccc?, value: vec![1, 0] },
            Job::Enable { .. } => Request::Write { handle: self.battery.as_ref()?.ccc?, value: vec![1, 0] },
            Job::GetReport { svc, report, .. } => Request::Read(self.hid.get(*svc)?.reports.get(*report)?.handle),
            Job::SetReport { svc, report, value, .. } => Request::Write { handle: self.hid.get(*svc)?.reports.get(*report)?.handle, value: self.cut(value) },
            Job::Output { handle, value } => Request::Write { handle: *handle, value: self.cut(value) },
        })
    }

    /// A value cut to what one write carries (ATT_MTU - 3).
    fn cut(&self, v: &[u8]) -> Vec<u8> {
        v[..v.len().min(self.mtu as usize - 3)].to_vec()
    }

    /// The next phase's work queued; false when there is none (ready, or failed).
    fn advance(&mut self) -> bool {
        match self.phase {
            Phase::Mtu => {
                self.phase = Phase::Services;
                self.queue.push_back(Job::Services { start: 1 });
            }
            Phase::Services => {
                if self.hid.is_empty() {
                    self.fail("the device has no HID service", false);
                    return false;
                }
                self.phase = Phase::Chars;
                for (i, s) in self.hid.iter().enumerate() {
                    self.queue.push_back(Job::Chars { svc: Svc::Hid(i), start: s.start, end: s.end });
                }
                if let Some(b) = &self.battery {
                    self.queue.push_back(Job::Chars { svc: Svc::Battery, start: b.start, end: b.end });
                }
                if let Some((s, e)) = self.info {
                    self.queue.push_back(Job::Chars { svc: Svc::Info, start: s, end: e });
                }
            }
            Phase::Chars => {
                self.phase = Phase::Descs;
                for (i, s) in self.hid.iter_mut().enumerate() {
                    // a characteristic ends where the next one is declared
                    for r in s.reports.iter_mut() {
                        let decl_next = s.decls.iter().copied().filter(|d| *d > r.handle).min();
                        r.end = decl_next.map_or(s.end, |d| d - 1);
                    }
                    for (j, r) in s.reports.iter().enumerate() {
                        if r.end > r.handle {
                            self.queue.push_back(Job::Descs { svc: Svc::Hid(i), report: j, start: r.handle + 1, end: r.end });
                        }
                    }
                }
                if let Some(b) = &self.battery {
                    if let Some((h, props, _)) = b.level {
                        let end = b.decls.iter().copied().filter(|d| *d > h).min().map_or(b.end, |d| d - 1);
                        if props & prop::NOTIFY != 0 && end > h {
                            self.queue.push_back(Job::Descs { svc: Svc::Battery, report: 0, start: h + 1, end });
                        }
                    }
                }
            }
            Phase::Descs => {
                self.phase = Phase::Reads;
                for (i, s) in self.hid.iter_mut().enumerate() {
                    if s.map_handle.is_none() {
                        s.failed = Some("the HID service has no Report Map".into());
                        continue;
                    }
                    self.queue.push_back(Job::ReadMap { svc: i, offset: 0 });
                    if s.info_handle.is_some() {
                        self.queue.push_back(Job::ReadInfo { svc: i });
                    }
                    for (j, r) in s.reports.iter().enumerate() {
                        if r.reference.is_some() {
                            self.queue.push_back(Job::ReadRef { svc: i, report: j });
                        }
                    }
                }
                if self.pnp_handle.is_some() {
                    self.queue.push_back(Job::ReadPnp);
                }
                if self.battery.as_ref().and_then(|b| b.level).is_some_and(|l| l.1 & prop::READ != 0) {
                    self.queue.push_back(Job::ReadBattery);
                }
            }
            Phase::Reads => {
                self.phase = Phase::Enable;
                for (i, s) in self.hid.iter().enumerate() {
                    if s.failed.is_some() {
                        continue;
                    }
                    // Report Protocol (HIDS 3.5): a device left in Boot Protocol by another host
                    // sends reports the map does not describe
                    if let Some((h, props)) = s.mode {
                        if props & prop::WRITE_NO_RSP != 0 {
                            self.out.push_back(Request::WriteCommand { handle: h, value: vec![1] }.encode());
                        }
                    }
                    for (j, r) in s.reports.iter().enumerate() {
                        if r.kind == REPORT_INPUT && r.ccc.is_some() && r.props & (prop::NOTIFY | prop::INDICATE) != 0 {
                            self.queue.push_back(Job::Enable { svc: Svc::Hid(i), report: j });
                        }
                    }
                }
                if self.battery.as_ref().is_some_and(|b| b.ccc.is_some()) {
                    self.queue.push_back(Job::Enable { svc: Svc::Battery, report: 0 });
                }
            }
            Phase::Enable => {
                if self.hid.iter().all(|s| s.failed.is_some()) {
                    let why = self.hid.iter().find_map(|s| s.failed.clone()).unwrap_or_default();
                    self.fail(&why, false);
                    return false;
                }
                self.phase = Phase::Ready;
                self.events.push(HogpEvent::Ready);
                return !self.queue.is_empty();
            }
            Phase::Ready | Phase::Failed => return false,
        }
        true
    }

    /// One PDU from the device.
    pub fn input(&mut self, b: &[u8], now: u64) {
        if self.phase == Phase::Failed {
            return;
        }
        let Ok(pdu) = att::decode(b) else { return };
        match pdu {
            Pdu::Notify { handle, value } => self.notified(handle, value),
            Pdu::Indicate { handle, value } => {
                self.out.push_back(Request::Confirm.encode());
                self.notified(handle, value);
            }
            Pdu::Request { opcode, body } => {
                if opcode == att::op::MTU_REQ && body.len() >= 2 {
                    // the device's own exchange: the MTU is the smaller of the two
                    self.mtu = le16(&body, 0).clamp(att::DEFAULT_MTU, att::OUR_MTU);
                }
                self.out.push_back(att::answer_request(opcode, &body, att::OUR_MTU));
            }
            Pdu::Command(_) | Pdu::Unexpected(_) => {}
            reply => {
                let Some((job, req, _)) = self.waiting.take() else { return };
                if let Pdu::Error { request, .. } = &reply {
                    if *request != req.opcode() {
                        // an error for something else: not this request's answer
                        self.waiting = Some((job, req, now));
                        return;
                    }
                }
                self.answer(job, req, reply, now);
            }
        }
        self.pump(now);
    }

    fn notified(&mut self, handle: u16, value: Vec<u8>) {
        if self.phase != Phase::Ready {
            self.early = self.early.saturating_add(1);
            return;
        }
        if let Some(b) = &self.battery {
            if b.level.is_some_and(|l| l.0 == handle) {
                if let Some(&v) = value.first() {
                    self.events.push(HogpEvent::Battery(v.min(100)));
                }
                return;
            }
        }
        for (i, s) in self.hid.iter().enumerate() {
            if s.failed.is_some() {
                continue;
            }
            if let Some(r) = s.reports.iter().find(|r| r.handle == handle && r.kind == REPORT_INPUT) {
                let mut data = Vec::with_capacity(value.len() + 1);
                if s.numbered && r.id != 0 {
                    data.push(r.id);
                }
                data.extend_from_slice(&value[..value.len().min(uhid::DATA_MAX - data.len())]);
                self.events.push(HogpEvent::Input { svc: i, data });
                return;
            }
        }
    }

    fn security(code: u8) -> bool {
        matches!(code, err::INSUFFICIENT_AUTHENTICATION | err::INSUFFICIENT_ENCRYPTION | err::INSUFFICIENT_KEY_SIZE)
    }

    fn answer(&mut self, job: Job, req: Request, reply: Pdu, now: u64) {
        if let Pdu::Error { code, .. } = reply {
            if Self::security(code) {
                if !self.elevated {
                    self.elevated = true;
                    self.events.push(HogpEvent::Elevate { mitm: code == err::INSUFFICIENT_AUTHENTICATION });
                    self.not_before = now + SECURITY_RETRY;
                    self.queue.push_front(job);
                } else {
                    self.fail("the device refused this computer's keys (unpaired on the device?)", true);
                }
                return;
            }
        }
        let expect = match req {
            Request::ExchangeMtu(_) => att::op::MTU_RSP,
            Request::FindInformation { .. } => att::op::FIND_INFO_RSP,
            Request::ReadByType { .. } => att::op::READ_BY_TYPE_RSP,
            Request::ReadByGroupType { .. } => att::op::READ_BY_GROUP_RSP,
            Request::Read(_) => att::op::READ_RSP,
            Request::ReadBlob { .. } => att::op::READ_BLOB_RSP,
            Request::Write { .. } => att::op::WRITE_RSP,
            Request::WriteCommand { .. } | Request::Confirm => 0,
        };
        let code = match &reply {
            Pdu::Error { code, .. } => Some(*code),
            Pdu::Mtu(_) if expect == att::op::MTU_RSP => None,
            Pdu::Information(_) if expect == att::op::FIND_INFO_RSP => None,
            Pdu::ByType(_) if expect == att::op::READ_BY_TYPE_RSP => None,
            Pdu::ByGroup(_) if expect == att::op::READ_BY_GROUP_RSP => None,
            Pdu::Read(_) if expect == att::op::READ_RSP => None,
            Pdu::ReadBlob(_) if expect == att::op::READ_BLOB_RSP => None,
            Pdu::Written if expect == att::op::WRITE_RSP => None,
            _ => {
                self.refuse(&job);
                self.fail("the device answered a request with another's reply", false);
                return;
            }
        };
        match job {
            Job::Mtu => {
                if let Pdu::Mtu(m) = reply {
                    self.mtu = m.clamp(att::DEFAULT_MTU, att::OUR_MTU);
                }
                // an error (an old device): the MTU stays 23
            }
            Job::Services { start } => {
                let Pdu::ByGroup(list) = reply else { return };
                let mut last = start;
                for (s, e, v) in list {
                    if s < last || e < s {
                        // going backwards: a broken server; what was found is kept
                        return;
                    }
                    last = e;
                    let Some(svc) = Service::parse(s, e, &v) else { continue };
                    if svc.uuid.is(uuid::HID) && self.hid.len() < MAX_HID_SERVICES {
                        self.hid.push(HidService { start: s, end: e, ..Default::default() });
                    } else if svc.uuid.is(uuid::BATTERY) && self.battery.is_none() {
                        self.battery = Some(Battery { start: s, end: e, ..Default::default() });
                    } else if svc.uuid.is(uuid::DEVICE_INFORMATION) && self.info.is_none() {
                        self.info = Some((s, e));
                    }
                }
                if last < 0xFFFF {
                    self.queue.push_front(Job::Services { start: last + 1 });
                }
            }
            Job::Chars { svc, start, end } => {
                let Pdu::ByType(list) = reply else { return };
                let mut last = start;
                for (decl, v) in list {
                    if decl < last || decl > end {
                        return;
                    }
                    last = decl;
                    let Some(c) = Characteristic::parse(decl, &v) else { continue };
                    if c.value <= decl || c.value > end {
                        continue;
                    }
                    self.characteristic(svc, c);
                }
                if last < end {
                    self.queue.push_front(Job::Chars { svc, start: last + 1, end });
                }
            }
            Job::Descs { svc, report, end, start } => {
                let Pdu::Information(list) = reply else { return };
                let mut last = start;
                for (h, t) in list {
                    if h < last || h > end {
                        return;
                    }
                    last = h;
                    match svc {
                        Svc::Hid(i) => {
                            if let Some(r) = self.hid.get_mut(i).and_then(|s| s.reports.get_mut(report)) {
                                if t.is(uuid::CCCD) {
                                    r.ccc = Some(h);
                                } else if t.is(uuid::REPORT_REFERENCE) {
                                    r.reference = Some(h);
                                }
                            }
                        }
                        _ => {
                            if let Some(b) = self.battery.as_mut().filter(|_| t.is(uuid::CCCD)) {
                                b.ccc = Some(h);
                            }
                        }
                    }
                }
                if last < end {
                    self.queue.push_front(Job::Descs { svc, report, start: last + 1, end });
                }
            }
            Job::ReadMap { svc, offset } => {
                let mtu = self.mtu;
                let Some(s) = self.hid.get_mut(svc) else { return };
                let part = match reply {
                    Pdu::Read(v) | Pdu::ReadBlob(v) => v,
                    // a blob read past the end: the map is whole
                    Pdu::Error { code: err::INVALID_OFFSET | err::ATTRIBUTE_NOT_LONG, .. } if offset > 0 => vec![],
                    _ => {
                        s.failed = Some(format!("the Report Map could not be read (ATT error 0x{:02x})", code.unwrap_or(0)));
                        return;
                    }
                };
                if s.map.len() + part.len() > uhid::DESCRIPTOR_MAX {
                    s.failed = Some("the Report Map is larger than the kernel takes (4096 bytes)".into());
                    s.map.clear();
                    return;
                }
                s.map.extend_from_slice(&part);
                if part.len() + 1 >= mtu as usize && s.map.len() < 0xFFFF {
                    // a full reply: there may be more
                    self.queue.push_front(Job::ReadMap { svc, offset: s.map.len() as u16 });
                } else {
                    match uhid::check_descriptor(&s.map) {
                        Ok(d) => s.numbered = d.numbered,
                        Err(e) => {
                            s.failed = Some(format!("the Report Map does not read: {}", e.0));
                            s.map.clear();
                        }
                    }
                }
            }
            Job::ReadInfo { svc } => {
                if let (Pdu::Read(v), Some(s)) = (reply, self.hid.get_mut(svc)) {
                    if v.len() >= 4 {
                        s.country = v[2];
                    }
                }
            }
            Job::ReadRef { svc, report } => {
                if let Some(r) = self.hid.get_mut(svc).and_then(|s| s.reports.get_mut(report)) {
                    if let Pdu::Read(v) = reply {
                        if v.len() >= 2 && (REPORT_INPUT..=REPORT_FEATURE).contains(&v[1]) {
                            r.id = v[0];
                            r.kind = v[1];
                        }
                    }
                }
            }
            Job::ReadPnp => {
                if let Pdu::Read(v) = reply {
                    if v.len() >= 7 {
                        self.pnp = Some(Pnp { source: v[0], vendor: le16(&v, 1), product: le16(&v, 3), version: le16(&v, 5) });
                    }
                }
            }
            Job::ReadBattery => {
                if let Some(&v) = if let Pdu::Read(v) = &reply { v.first() } else { None } {
                    self.events.push(HogpEvent::Battery(v.min(100)));
                }
            }
            Job::Enable { svc, report } => {
                if code.is_none() {
                    if let Svc::Hid(i) = svc {
                        if let Some(r) = self.hid.get_mut(i).and_then(|s| s.reports.get_mut(report)) {
                            r.enabled = true;
                        }
                    }
                }
            }
            Job::GetReport { svc, report, id } => {
                let numbered = self.hid.get(svc).is_some_and(|s| s.numbered);
                let rid = self.hid.get(svc).and_then(|s| s.reports.get(report)).map_or(0, |r| r.id);
                match reply {
                    Pdu::Read(v) => {
                        let mut data = vec![];
                        if numbered && rid != 0 {
                            data.push(rid);
                        }
                        data.extend_from_slice(&v);
                        self.events.push(HogpEvent::Reply { svc, id, err: 0, data: Some(data) });
                    }
                    _ => self.events.push(HogpEvent::Reply { svc, id, err: uhid::EIO, data: Some(vec![]) }),
                }
            }
            Job::SetReport { svc, id, .. } => {
                self.events.push(HogpEvent::Reply { svc, id, err: if code.is_none() { 0 } else { uhid::EIO }, data: None });
            }
            Job::Output { .. } => {}
        }
    }

    fn characteristic(&mut self, svc: Svc, c: Characteristic) {
        match svc {
            Svc::Hid(i) => {
                let Some(s) = self.hid.get_mut(i) else { return };
                s.decls.push(c.decl);
                if c.uuid.is(uuid::REPORT) {
                    if s.reports.len() < MAX_REPORTS {
                        s.reports.push(Report { handle: c.value, props: c.props, id: 0, kind: 0, ccc: None, reference: None, end: c.value, enabled: false });
                    }
                } else if c.uuid.is(uuid::REPORT_MAP) {
                    s.map_handle.get_or_insert(c.value);
                } else if c.uuid.is(uuid::HID_INFORMATION) {
                    s.info_handle.get_or_insert(c.value);
                } else if c.uuid.is(uuid::PROTOCOL_MODE) {
                    s.mode.get_or_insert((c.value, c.props));
                }
            }
            Svc::Battery => {
                if let Some(b) = self.battery.as_mut() {
                    b.decls.push(c.decl);
                    if c.uuid.is(uuid::BATTERY_LEVEL) && b.level.is_none() {
                        b.level = Some((c.value, c.props, c.decl));
                    }
                }
            }
            Svc::Info => {
                if c.uuid.is(uuid::PNP_ID) {
                    self.pnp_handle.get_or_insert(c.value);
                }
            }
        }
    }

    fn find(&self, svc: usize, rnum: u8, kind: u8) -> Option<usize> {
        let s = self.hid.get(svc).filter(|s| s.failed.is_none())?;
        s.reports.iter().position(|r| r.kind == kind && r.id == rnum)
    }

    fn queue_user(&mut self, j: Job, now: u64) -> bool {
        if self.phase != Phase::Ready || self.queue.len() >= MAX_QUEUE {
            return false;
        }
        self.queue.push_back(j);
        self.pump(now);
        true
    }

    /// The kernel's GET_REPORT: false when it cannot be asked (answer EIO now).
    pub fn get_report(&mut self, svc: usize, id: u32, rnum: u8, uhid_type: u8, now: u64) -> bool {
        let Some(report) = self.find(svc, rnum, report_type(uhid_type)) else { return false };
        self.queue_user(Job::GetReport { svc, report, id }, now)
    }

    /// The kernel's SET_REPORT; `data` without its Report ID.
    pub fn set_report(&mut self, svc: usize, id: u32, rnum: u8, uhid_type: u8, data: Vec<u8>, now: u64) -> bool {
        let Some(report) = self.find(svc, rnum, report_type(uhid_type)) else { return false };
        self.queue_user(Job::SetReport { svc, report, id, value: data }, now)
    }

    /// An output report (a keyboard's lights), `data` without its Report ID: a write without an
    /// answer when the report allows one, else a write (only the newest of a report kept
    /// waiting). False when there is no such report.
    pub fn output(&mut self, svc: usize, rnum: u8, uhid_type: u8, data: Vec<u8>, now: u64) -> bool {
        let Some(i) = self.find(svc, rnum, report_type(uhid_type)) else { return false };
        if self.phase != Phase::Ready {
            return false;
        }
        let r = &self.hid[svc].reports[i];
        let handle = r.handle;
        if r.props & prop::WRITE_NO_RSP != 0 {
            self.out.push_back(Request::WriteCommand { handle, value: self.cut(&data) }.encode());
            return true;
        }
        if let Some(Job::Output { value, .. }) = self.queue.iter_mut().find(|j| matches!(j, Job::Output { handle: h, .. } if *h == handle)) {
            *value = data;
            return true;
        }
        self.queue_user(Job::Output { handle, value: data }, now)
    }
}
