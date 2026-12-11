//! An X11 client connection: the setup, requests written to a buffer, and the server's
//! messages read without blocking, with replies matched to their requests.
//!
//! **Sequence numbers.** The server numbers our requests from 1 and puts the low 16 bits of the
//! last one it processed on every reply, error and event. The connection keeps the full 64-bit
//! number: the number read last (`last_read`) plus the 16-bit distance to the wire value. That is
//! exact while fewer than 65536 requests lie between what was read last and what comes next, so
//! the connection never lets more than [`SYNC_EVERY`] requests without a reply go out in a row:
//! it then sends a GetInputFocus of its own and swallows the reply (as the protocol's own
//! "round trip" idiom). Replies come in the order of their requests, so a reply always answers
//! the oldest request still waiting; one that does not is a broken stream.
//!
//! **Bounds.** A message longer than [`MAX_MESSAGE`] is a broken stream; one call of
//! [`Conn::read_events`] reads at most [`READ_BUDGET`] bytes (the descriptor stays readable, so
//! a level-triggered poll calls again); at most [`MAX_OUT`] bytes wait to be written.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use crate::proto::{self, ReplyKind};
pub use crate::proto::{Attributes, Geometry, Property, Reply, Setup, XError, XEvent};

/// The longest server message accepted (a reply's length is the server's word; a garbage one
/// must not make us allocate gigabytes).
pub const MAX_MESSAGE: usize = 8 << 20;
/// Bytes read by one call of [`Conn::read_events`] at most.
pub const READ_BUDGET: usize = 1 << 20;
/// Bytes waiting to be written at most; more means the server stopped reading.
pub const MAX_OUT: usize = 16 << 20;
/// The buffer is written out without waiting for [`Conn::flush`] once this much waits.
pub const AUTO_FLUSH: usize = 64 << 10;
/// Requests without a reply sent in a row before the connection adds a GetInputFocus.
pub const SYNC_EVERY: u32 = 16384;
/// Events kept aside while a blocking round trip waits for its replies.
pub const MAX_QUEUE: usize = 65536;
/// How long the setup and a blocking round trip wait for the server.
pub const WAIT: Duration = Duration::from_secs(10);

/// What went wrong with the connection.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The server closed the connection.
    Closed,
    /// The server refused the setup (Failed or Authenticate), with its reason.
    Refused(String),
    /// The server's bytes do not follow the protocol (or it stopped reading ours).
    Protocol(String),
    /// The server did not answer in time ([`WAIT`]).
    Timeout,
    /// Another window manager holds SubstructureRedirect on the root (BadAccess).
    OtherWm,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "X11: {e}"),
            Error::Closed => write!(f, "X11: the server closed the connection"),
            Error::Refused(r) => write!(f, "X11: the server refused the connection: {r}"),
            Error::Protocol(r) => write!(f, "X11: protocol error: {r}"),
            Error::Timeout => write!(f, "X11: the server did not answer"),
            Error::OtherWm => write!(f, "X11: another window manager is running"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

/// One message from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The reply to the request whose sequence number is `seq` (as the request method returned).
    Reply { seq: u64, reply: Reply },
    /// An error about the request `seq` (its reply, if it had one, never comes).
    Error(XError),
    /// An event; `seq` is the last request the server had processed, `sent` is true when a
    /// client made it with SendEvent.
    X { seq: u64, sent: bool, ev: XEvent },
}

/// The connection's stream: Send, so a connection may be set up on one thread (Xwayland answers
/// its window manager only after its compositor has answered it) and used on another.
trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// An X11 client connection.
pub struct Conn {
    stream: Box<dyn Stream>,
    info: Setup,
    inbuf: Vec<u8>,
    in_at: usize,
    out: Vec<u8>,
    out_at: usize,
    /// The sequence number of the last request written to the buffer.
    sent: u64,
    /// The full sequence number of the last message read.
    last_read: u64,
    since_reply: u32,
    pending: VecDeque<(u64, ReplyKind)>,
    queue: VecDeque<Event>,
    next_id: u32,
    eof: bool,
    dead: bool,
    broken: Option<Error>,
    fd: Option<i32>,
}

/// Reads with WouldBlock and Interrupted waited out, until `deadline`.
fn read_blocking<S: Read + ?Sized>(s: &mut S, buf: &mut [u8], deadline: Instant) -> Result<(), Error> {
    let mut got = 0;
    while got < buf.len() {
        match s.read(&mut buf[got..]) {
            Ok(0) => return Err(Error::Closed),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                if Instant::now() >= deadline {
                    return Err(Error::Timeout);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => return Err(Error::Io(e)),
        }
    }
    Ok(())
}

fn write_blocking<S: Write + ?Sized>(s: &mut S, mut buf: &[u8], deadline: Instant) -> Result<(), Error> {
    while !buf.is_empty() {
        match s.write(buf) {
            Ok(0) => return Err(Error::Closed),
            Ok(n) => buf = &buf[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                if Instant::now() >= deadline {
                    return Err(Error::Timeout);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => return Err(Error::Io(e)),
        }
    }
    loop {
        match s.flush() {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) => return Err(Error::Io(e)),
        }
    }
}

/// The setup handshake on any stream: the request, then the whole reply.
fn handshake<S: Read + Write + ?Sized>(s: &mut S) -> Result<Setup, Error> {
    let deadline = Instant::now() + WAIT;
    let mut req = Vec::with_capacity(12);
    proto::setup_request(&mut req);
    write_blocking(s, &req, deadline)?;
    let mut head = [0u8; 8];
    read_blocking(s, &mut head, deadline)?;
    let mut reply = vec![0u8; proto::setup_reply_len(&head)];
    reply[..8].copy_from_slice(&head);
    read_blocking(s, &mut reply[8..], deadline)?;
    match proto::parse_setup_reply(&reply) {
        Some(proto::SetupReply::Success(setup)) => Ok(setup),
        Some(proto::SetupReply::Refused(reason)) => Err(Error::Refused(reason)),
        None => Err(Error::Protocol("the setup reply does not hold together".into())),
    }
}

impl Conn {
    /// Connection setup (byte order `'l'`, protocol 11.0, no authorization), blocking for at
    /// most [`WAIT`]; reads the setup reply (root window, its depth and visual, the screen's
    /// size, the resource-id base and mask, the maximum request length).
    ///
    /// A `std::os::unix::net::UnixStream` (Xwayland's `-wm` socket) is set non-blocking after
    /// the setup, so [`Conn::read_events`] never waits; any other stream must not block on
    /// reads when nothing is there (it returns `WouldBlock`), as the tests' streams do.
    pub fn setup<S: Read + Write + Send + 'static>(stream: S) -> Result<Conn, Error> {
        let mut stream = stream;
        #[allow(unused_mut)]
        let mut fd = None;
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            use std::os::unix::net::UnixStream;
            let any: &mut dyn std::any::Any = &mut stream;
            if let Some(u) = any.downcast_mut::<UnixStream>() {
                u.set_nonblocking(false)?;
                u.set_read_timeout(Some(WAIT))?;
                u.set_write_timeout(Some(WAIT))?;
                fd = Some(u.as_raw_fd());
            }
        }
        let info = handshake(&mut stream)?;
        #[cfg(unix)]
        {
            use std::os::unix::net::UnixStream;
            let any: &mut dyn std::any::Any = &mut stream;
            if let Some(u) = any.downcast_mut::<UnixStream>() {
                u.set_read_timeout(None)?;
                u.set_write_timeout(None)?;
                u.set_nonblocking(true)?;
            }
        }
        Ok(Conn {
            stream: Box::new(stream),
            info,
            inbuf: Vec::with_capacity(64 << 10),
            in_at: 0,
            out: Vec::with_capacity(64 << 10),
            out_at: 0,
            sent: 0,
            last_read: 0,
            since_reply: 0,
            pending: VecDeque::new(),
            queue: VecDeque::new(),
            next_id: 0,
            eof: false,
            dead: false,
            broken: None,
            fd,
        })
    }

    /// What the setup reply said.
    pub fn info(&self) -> &Setup {
        &self.info
    }

    /// The root window of the (first) screen.
    pub fn root(&self) -> u32 {
        self.info.root
    }

    /// The descriptor to poll, when the connection was made on a `UnixStream`.
    pub fn fd(&self) -> Option<i32> {
        self.fd
    }

    /// True when bytes wait to be written (poll for writable, then [`Conn::flush`]).
    pub fn wants_write(&self) -> bool {
        self.out.len() > self.out_at
    }

    /// The sequence number of the last request sent.
    pub fn last_sent(&self) -> u64 {
        self.sent
    }

    /// The events kept aside by [`Conn::roundtrip`], which the next [`Conn::read_events`]
    /// returns first.
    pub fn queued(&self) -> impl Iterator<Item = &Event> {
        self.queue.iter()
    }

    /// Requests whose reply has not come yet.
    pub fn pending_replies(&self) -> usize {
        self.pending.len()
    }

    /// A new resource id from the setup's base and mask; `None` when they are used up.
    pub fn new_id(&mut self) -> Option<u32> {
        let mask = self.info.resource_id_mask;
        let shift = mask.trailing_zeros();
        let next = self.next_id.checked_add(1)?;
        let bits = next.checked_shl(shift)?;
        if bits & !mask != 0 || (bits >> shift) != next {
            return None;
        }
        self.next_id = next;
        Some(self.info.resource_id_base | bits)
    }

    /// Writes as much of the buffer as the stream takes now (never waits).
    pub fn flush(&mut self) -> Result<(), Error> {
        if let Some(e) = self.broken.take() {
            self.dead = true;
            return Err(e);
        }
        if self.dead {
            return Err(Error::Closed);
        }
        match self.write_out() {
            Ok(()) => Ok(()),
            Err(e) => {
                self.dead = true;
                Err(e)
            }
        }
    }

    fn write_out(&mut self) -> Result<(), Error> {
        while self.out_at < self.out.len() {
            match self.stream.write(&self.out[self.out_at..]) {
                Ok(0) => return Err(Error::Closed),
                Ok(n) => self.out_at += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(Error::Io(e)),
            }
        }
        if self.out_at == self.out.len() {
            self.out.clear();
            self.out_at = 0;
        } else if self.out_at > self.out.len() / 2 {
            self.out.drain(..self.out_at);
            self.out_at = 0;
        }
        match self.stream.flush() {
            Ok(()) => Ok(()),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(()),
            Err(e) => Err(Error::Io(e)),
        }
    }

    /// Appends one request; returns its sequence number.
    fn push(&mut self, kind: Option<ReplyKind>, encode: impl FnOnce(&mut Vec<u8>)) -> u64 {
        match kind {
            None => {
                if self.since_reply >= SYNC_EVERY {
                    self.push(Some(ReplyKind::Sync), proto::get_input_focus);
                }
                self.since_reply += 1;
            }
            Some(_) => self.since_reply = 0,
        }
        self.sent += 1;
        if self.dead || self.broken.is_some() {
            return self.sent;
        }
        encode(&mut self.out);
        if let Some(k) = kind {
            self.pending.push_back((self.sent, k));
        }
        if self.out.len() - self.out_at >= AUTO_FLUSH {
            if let Err(e) = self.write_out() {
                self.broken = Some(e);
            } else if self.out.len() - self.out_at > MAX_OUT {
                self.broken = Some(Error::Protocol("the X server stopped reading".into()));
            }
        }
        self.sent
    }

    // ----- requests (each returns its sequence number) -----

    /// CreateWindow.
    #[allow(clippy::too_many_arguments)]
    pub fn create_window(&mut self, depth: u8, wid: u32, parent: u32, x: i16, y: i16, w: u16, h: u16, border: u16, class: u16, visual: u32, values: &[(u32, u32)]) -> u64 {
        self.push(None, |b| proto::create_window(b, depth, wid, parent, x, y, w, h, border, class, visual, values))
    }
    /// ChangeWindowAttributes (`values`: bits of [`crate::proto::cw`]).
    pub fn change_window_attributes(&mut self, window: u32, values: &[(u32, u32)]) -> u64 {
        self.push(None, |b| proto::change_window_attributes(b, window, values))
    }
    /// GetWindowAttributes; the reply is [`Reply::Attributes`].
    pub fn get_window_attributes(&mut self, window: u32) -> u64 {
        self.push(Some(ReplyKind::Attributes), |b| proto::one_resource(b, proto::op::GET_WINDOW_ATTRIBUTES, window))
    }
    /// DestroyWindow.
    pub fn destroy_window(&mut self, window: u32) -> u64 {
        self.push(None, |b| proto::one_resource(b, proto::op::DESTROY_WINDOW, window))
    }
    /// MapWindow.
    pub fn map_window(&mut self, window: u32) -> u64 {
        self.push(None, |b| proto::one_resource(b, proto::op::MAP_WINDOW, window))
    }
    /// UnmapWindow.
    pub fn unmap_window(&mut self, window: u32) -> u64 {
        self.push(None, |b| proto::one_resource(b, proto::op::UNMAP_WINDOW, window))
    }
    /// ConfigureWindow (`values`: bits of [`crate::proto::config`], x and y sign-extended).
    pub fn configure_window(&mut self, window: u32, values: &[(u16, u32)]) -> u64 {
        self.push(None, |b| proto::configure_window(b, window, values))
    }
    /// GetGeometry; the reply is [`Reply::Geometry`].
    pub fn get_geometry(&mut self, drawable: u32) -> u64 {
        self.push(Some(ReplyKind::Geometry), |b| proto::one_resource(b, proto::op::GET_GEOMETRY, drawable))
    }
    /// QueryTree; the reply is [`Reply::Tree`].
    pub fn query_tree(&mut self, window: u32) -> u64 {
        self.push(Some(ReplyKind::Tree), |b| proto::one_resource(b, proto::op::QUERY_TREE, window))
    }
    /// InternAtom; the reply is [`Reply::Atom`].
    pub fn intern_atom(&mut self, only_if_exists: bool, name: &str) -> u64 {
        self.push(Some(ReplyKind::Atom), |b| proto::intern_atom(b, only_if_exists, name.as_bytes()))
    }
    /// ChangeProperty in Replace mode. A value longer than the server's maximum request length
    /// allows is cut to fit (whole units of `format`).
    pub fn change_property(&mut self, window: u32, property: u32, kind: u32, format: u8, data: &[u8]) -> u64 {
        let max = (self.info.max_request_length as usize * 4).saturating_sub(24);
        let data = &data[..data.len().min(max)];
        self.push(None, |b| proto::change_property(b, proto::PROP_MODE_REPLACE, window, property, kind, format, data))
    }
    /// ChangeProperty of CARD32s (format 32).
    pub fn change_property32(&mut self, window: u32, property: u32, kind: u32, values: &[u32]) -> u64 {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.change_property(window, property, kind, 32, &bytes)
    }
    /// DeleteProperty.
    pub fn delete_property(&mut self, window: u32, property: u32) -> u64 {
        self.push(None, |b| proto::delete_property(b, window, property))
    }
    /// GetProperty (`kind` 0: any type; offset and length in 4-byte units); the reply is
    /// [`Reply::Property`].
    pub fn get_property(&mut self, window: u32, property: u32, kind: u32, long_offset: u32, long_length: u32) -> u64 {
        self.push(Some(ReplyKind::Property), |b| proto::get_property(b, false, window, property, kind, long_offset, long_length))
    }
    /// GetProperty with delete: the property is deleted when what is returned reaches its end
    /// (`bytes_after` 0), as ICCCM's selection transfers want.
    pub fn get_property_delete(&mut self, window: u32, property: u32, kind: u32, long_offset: u32, long_length: u32) -> u64 {
        self.push(Some(ReplyKind::Property), |b| proto::get_property(b, true, window, property, kind, long_offset, long_length))
    }
    /// GetAtomName; the reply is [`Reply::AtomName`].
    pub fn get_atom_name(&mut self, atom: u32) -> u64 {
        self.push(Some(ReplyKind::AtomName), |b| proto::get_atom_name(b, atom))
    }
    /// GetSelectionOwner; the reply is [`Reply::Owner`].
    pub fn get_selection_owner(&mut self, selection: u32) -> u64 {
        self.push(Some(ReplyKind::Owner), |b| proto::get_selection_owner(b, selection))
    }
    /// ConvertSelection.
    pub fn convert_selection(&mut self, requestor: u32, selection: u32, target: u32, property: u32, time: u32) -> u64 {
        self.push(None, |b| proto::convert_selection(b, requestor, selection, target, property, time))
    }
    /// XFixesQueryVersion (5.0 asked); its reply, and an error, are not reported.
    pub fn xfixes_query_version(&mut self, major_opcode: u8) -> u64 {
        self.push(Some(ReplyKind::Sync), |b| proto::xfixes_query_version(b, major_opcode, 5, 0))
    }
    /// XFixesSelectSelectionInput.
    pub fn xfixes_select_selection_input(&mut self, major_opcode: u8, window: u32, selection: u32, event_mask: u32) -> u64 {
        self.push(None, |b| proto::xfixes_select_selection_input(b, major_opcode, window, selection, event_mask))
    }
    /// SetSelectionOwner.
    pub fn set_selection_owner(&mut self, owner: u32, selection: u32, time: u32) -> u64 {
        self.push(None, |b| proto::set_selection_owner(b, owner, selection, time))
    }
    /// SendEvent.
    pub fn send_event(&mut self, propagate: bool, destination: u32, event_mask: u32, ev: &[u8; 32]) -> u64 {
        self.push(None, |b| proto::send_event(b, propagate, destination, event_mask, ev))
    }
    /// SetInputFocus.
    pub fn set_input_focus(&mut self, revert_to: u8, focus: u32, time: u32) -> u64 {
        self.push(None, |b| proto::set_input_focus(b, revert_to, focus, time))
    }
    /// GetInputFocus; the reply is [`Reply::InputFocus`].
    pub fn get_input_focus(&mut self) -> u64 {
        self.push(Some(ReplyKind::InputFocus), proto::get_input_focus)
    }
    /// QueryExtension; the reply is [`Reply::Extension`].
    pub fn query_extension(&mut self, name: &str) -> u64 {
        self.push(Some(ReplyKind::Extension), |b| proto::query_extension(b, name.as_bytes()))
    }
    /// XResQueryClients; the reply is [`Reply::Clients`] (phai-display stops an Xwayland that has
    /// no client but its window manager, as `-terminate` cannot while the manager is connected).
    pub fn xres_query_clients(&mut self, major_opcode: u8) -> u64 {
        self.push(Some(ReplyKind::Clients), |b| proto::xres_query_clients(b, major_opcode))
    }
    /// CompositeQueryVersion (0.4 asked); its reply, and an error, are not reported (the server
    /// needs a client to say its version before it may use the extension's other requests).
    pub fn composite_query_version(&mut self, major_opcode: u8) -> u64 {
        self.push(Some(ReplyKind::Sync), |b| proto::composite_query_version(b, major_opcode, 0, 4))
    }
    /// CompositeRedirectSubwindows of `window`, manual (what Xwayland's rootless mode needs of its
    /// window manager before it gives X windows their Wayland surfaces).
    pub fn composite_redirect_subwindows(&mut self, major_opcode: u8, window: u32) -> u64 {
        self.push(None, |b| proto::composite_redirect_subwindows(b, major_opcode, window, proto::composite::MANUAL))
    }
    /// KillClient: closes the connection of the client that made `resource`.
    pub fn kill_client(&mut self, resource: u32) -> u64 {
        self.push(None, |b| proto::one_resource(b, proto::op::KILL_CLIENT, resource))
    }
    /// GrabServer (`true`: no other client's request is done until UngrabServer) or UngrabServer.
    pub fn grab_server(&mut self, grab: bool) -> u64 {
        self.push(None, |b| proto::grab_server(b, grab))
    }

    // ----- reading -----

    /// The server's messages read so far, parsed, without blocking: reads what is there (at most
    /// [`READ_BUDGET`] bytes), keeps a partial message for the next call, and returns the whole
    /// ones (empty when nothing waits). Replies come as [`Event::Reply`] with the sequence number
    /// their request method returned; errors as [`Event::Error`].
    ///
    /// When the server closed the connection, the messages before that are returned first and
    /// the next call says [`Error::Closed`].
    pub fn read_events(&mut self) -> Result<Vec<Event>, Error> {
        if let Some(e) = self.broken.take() {
            self.dead = true;
            return Err(e);
        }
        if self.dead {
            return Err(Error::Closed);
        }
        let mut events: Vec<Event> = self.queue.drain(..).collect();
        let mut budget = READ_BUDGET;
        while budget > 0 && !self.eof {
            match self.read_some(budget.min(64 << 10)) {
                Ok(0) => self.eof = true,
                Ok(n) => {
                    budget = budget.saturating_sub(n);
                    if let Err(e) = self.parse_into(&mut events) {
                        self.dead = true;
                        return Err(e);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    self.dead = true;
                    return Err(Error::Io(e));
                }
            }
        }
        if self.eof && events.is_empty() {
            self.dead = true;
            return Err(Error::Closed);
        }
        Ok(events)
    }

    fn read_some(&mut self, max: usize) -> io::Result<usize> {
        if self.in_at > 0 && self.in_at >= self.inbuf.len() / 2 {
            self.inbuf.drain(..self.in_at);
            self.in_at = 0;
        }
        let old = self.inbuf.len();
        self.inbuf.resize(old + max, 0);
        let r = self.stream.read(&mut self.inbuf[old..]);
        let n = *r.as_ref().unwrap_or(&0);
        self.inbuf.truncate(old + n);
        r
    }

    /// Parses every whole message in the input buffer.
    fn parse_into(&mut self, events: &mut Vec<Event>) -> Result<(), Error> {
        loop {
            let avail = self.inbuf.len() - self.in_at;
            if avail < 32 {
                return Ok(());
            }
            let len = proto::message_len(&self.inbuf[self.in_at..]);
            if len > MAX_MESSAGE {
                return Err(Error::Protocol(format!("a message of {len} bytes")));
            }
            if avail < len {
                return Ok(());
            }
            let start = self.in_at;
            self.in_at += len;
            let m = self.inbuf[start..start + len].to_vec();
            if let Some(ev) = self.message(&m)? {
                events.push(ev);
            }
        }
    }

    /// The full sequence number of a wire value (see the module's notes).
    fn widen(&mut self, wire: u16) -> Result<u64, Error> {
        let full = self.last_read + u64::from(wire.wrapping_sub(self.last_read as u16));
        if full > self.sent {
            return Err(Error::Protocol(format!("sequence number {wire} is ahead of the requests sent")));
        }
        self.last_read = full;
        Ok(full)
    }

    fn message(&mut self, m: &[u8]) -> Result<Option<Event>, Error> {
        match m[0] {
            0 => {
                let seq = self.widen(proto::get16(m, 2))?;
                let e = XError { seq, code: m[1], bad: proto::get32(m, 4), minor: proto::get16(m, 8), major: m[10] };
                if let Some(&(front, kind)) = self.pending.front() {
                    if front < seq {
                        return Err(Error::Protocol(format!("request {front} got neither reply nor error")));
                    }
                    if front == seq {
                        self.pending.pop_front();
                        if kind == ReplyKind::Sync {
                            return Ok(None);
                        }
                    }
                }
                Ok(Some(Event::Error(e)))
            }
            1 => {
                let seq = self.widen(proto::get16(m, 2))?;
                let Some((front, kind)) = self.pending.pop_front() else {
                    return Err(Error::Protocol(format!("a reply to request {seq}, which asked for none")));
                };
                if front != seq {
                    return Err(Error::Protocol(format!("a reply to request {seq} where {front} waits")));
                }
                let Some(reply) = proto::parse_reply(kind, m) else {
                    return Err(Error::Protocol(format!("a short reply to request {seq}")));
                };
                if kind == ReplyKind::Sync {
                    return Ok(None);
                }
                Ok(Some(Event::Reply { seq, reply }))
            }
            b => {
                // KeymapNotify carries no sequence number (its bytes are the keys).
                let seq = if b & 0x7f == proto::code::KEYMAP_NOTIFY { self.last_read } else { self.widen(proto::get16(m, 2))? };
                Ok(Some(Event::X { seq, sent: b & 0x80 != 0, ev: proto::parse_event(m) }))
            }
        }
    }

    /// Blocks (at most [`WAIT`]) until the reply or error of request `last` (one that has a
    /// reply) has been read. Returns the replies and errors read meanwhile; the events are kept
    /// for the next [`Conn::read_events`].
    pub fn roundtrip(&mut self, last: u64) -> Result<Vec<Event>, Error> {
        let deadline = Instant::now() + WAIT;
        let mut got = Vec::new();
        loop {
            if let Some(e) = self.broken.take() {
                self.dead = true;
                return Err(e);
            }
            if self.dead || self.eof {
                self.dead = true;
                return Err(Error::Closed);
            }
            if let Err(e) = self.write_out() {
                self.dead = true;
                return Err(e);
            }
            // Replies come in order: once the oldest waiting request is past `last`, it came.
            if self.pending.front().is_none_or(|&(s, _)| s > last) {
                return Ok(got);
            }
            let mut progressed = false;
            match self.read_some(64 << 10) {
                Ok(0) => self.eof = true,
                Ok(_) => {
                    progressed = true;
                    let mut events = Vec::new();
                    if let Err(e) = self.parse_into(&mut events) {
                        self.dead = true;
                        return Err(e);
                    }
                    for ev in events {
                        match ev {
                            Event::X { .. } => {
                                if self.queue.len() >= MAX_QUEUE {
                                    self.dead = true;
                                    return Err(Error::Protocol("too many events while waiting for a reply".into()));
                                }
                                self.queue.push_back(ev);
                            }
                            other => got.push(other),
                        }
                    }
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
                Err(e) => {
                    self.dead = true;
                    return Err(Error::Io(e));
                }
            }
            if !progressed {
                if Instant::now() >= deadline {
                    return Err(Error::Timeout);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}
