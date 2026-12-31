//! The client side of the Wayland wire, on phai-wayland's tables: objects by id with their
//! interface, requests and events by name, file descriptors beside the bytes (Wayland's
//! protocol, "Wire Format"). The compositor's side is phai-wayland's server.rs.

use std::collections::HashMap;
use std::io;
use std::os::unix::io::RawFd;
use std::os::unix::net::UnixStream;

use phai_wayland::protocol::{interface, Interface};
use phai_wayland::{decode, encode, header, socket, Arg, Message};

/// One event as it came: the object, its interface's name, the event's name, the arguments and the
/// descriptors that came with it.
#[derive(Debug)]
pub struct Event {
    pub object: u32,
    pub interface: &'static str,
    pub name: &'static str,
    pub args: Vec<Arg>,
    pub fds: Vec<RawFd>,
}

impl Event {
    pub fn uint(&self, i: usize) -> u32 {
        match self.args.get(i) {
            Some(Arg::Uint(v)) | Some(Arg::Object(v)) | Some(Arg::NewId(v)) => *v,
            Some(Arg::Int(v)) => *v as u32,
            _ => 0,
        }
    }
    pub fn int(&self, i: usize) -> i32 {
        match self.args.get(i) {
            Some(Arg::Int(v)) => *v,
            Some(Arg::Uint(v)) => *v as i32,
            _ => 0,
        }
    }
    pub fn fixed(&self, i: usize) -> f64 {
        match self.args.get(i) {
            Some(Arg::Fixed(f)) => f.to_f64(),
            _ => 0.0,
        }
    }
    pub fn string(&self, i: usize) -> &str {
        match self.args.get(i) {
            Some(Arg::String(Some(s))) => s,
            _ => "",
        }
    }
}

/// Request `name` of object `obj` (an `iface`) sent down `stream`: the request's place among the interface's.
pub fn send_request(stream: &UnixStream, iface: &Interface, obj: u32, name: &str, args: Vec<Arg>, fds: &[RawFd]) -> io::Result<usize> {
    let op = iface.requests.iter().position(|r| r.name == name).ok_or_else(|| io::Error::other(format!("{} has no request {name}", iface.name)))?;
    let mut out = Vec::new();
    encode(&Message { object: obj, opcode: op as u16, args }, &iface.requests[op].signature(), &mut out).map_err(|e| io::Error::other(format!("{}.{name}: {e}", iface.name)))?;
    let mut sent = 0;
    while sent < out.len() {
        sent += socket::send(stream, &out[sent..], if sent == 0 { fds } else { &[] })?;
    }
    Ok(op)
}

/// A connection to the compositor.
pub struct Wl {
    pub stream: UnixStream,
    buf: Vec<u8>,
    fds: Vec<RawFd>,
    next: u32,
    objects: HashMap<u32, &'static Interface>,
}

impl Wl {
    /// Connects to `$WAYLAND_DISPLAY` (wayland-0) under `$XDG_RUNTIME_DIR`.
    pub fn connect() -> io::Result<Wl> {
        let name = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
        let path = if name.starts_with('/') { std::path::PathBuf::from(&name) } else { socket::display_path(&name).ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set"))? };
        Wl::over(UnixStream::connect(path)?)
    }

    /// Over a stream that is open.
    pub fn over(stream: UnixStream) -> io::Result<Wl> {
        let mut objects = HashMap::new();
        objects.insert(1, interface("wl_display").ok_or_else(|| io::Error::other("no wl_display"))?);
        Ok(Wl { stream, buf: Vec::new(), fds: Vec::new(), next: 2, objects })
    }

    /// A new object of `iface`: its id, to pass as a new_id.
    pub fn new_id(&mut self, iface: &str) -> u32 {
        let id = self.next;
        self.next += 1;
        if let Some(i) = interface(iface) {
            self.objects.insert(id, i);
        }
        id
    }

    /// Sends request `name` of object `obj` with `args` (descriptors in `fds`, in order).
    pub fn call(&mut self, obj: u32, name: &str, args: Vec<Arg>, fds: &[RawFd]) -> io::Result<()> {
        let iface = *self.objects.get(&obj).ok_or_else(|| io::Error::other(format!("no object {obj}")))?;
        let op = send_request(&self.stream, iface, obj, name, args, fds)?;
        if iface.requests[op].destructor {
            self.objects.remove(&obj);
        }
        Ok(())
    }

    /// Forgets an object the compositor said it is done with (wl_display.delete_id).
    pub fn forget(&mut self, id: u32) {
        self.objects.remove(&id);
    }

    /// Reads what has come (waiting at most as the stream's read timeout says) and decodes every
    /// whole event; `Ok(None)` when the compositor closed the connection.
    pub fn read(&mut self) -> io::Result<Option<Vec<Event>>> {
        let mut chunk = vec![0u8; 8192];
        match socket::recv(&self.stream, &mut chunk, &mut self.fds) {
            Ok(0) => return Ok(None),
            Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e),
        }
        let mut out = Vec::new();
        loop {
            let Ok((obj, op, len)) = header(&self.buf) else { break };
            if self.buf.len() < len {
                break;
            }
            let Some(iface) = self.objects.get(&obj).copied() else {
                self.buf.drain(..len);
                continue;
            };
            let Some(desc) = iface.events.get(op as usize) else {
                self.buf.drain(..len);
                continue;
            };
            let sig = desc.signature();
            let (m, used) = decode(&self.buf, &sig).map_err(|e| io::Error::other(format!("{}.{}: {e}", iface.name, desc.name)))?;
            self.buf.drain(..used);
            let n_fds = sig.iter().filter(|t| matches!(t, phai_wayland::ArgType::Fd)).count();
            let fds: Vec<RawFd> = self.fds.drain(..n_fds.min(self.fds.len())).collect();
            // an object the compositor made (wl_data_device.data_offer's wl_data_offer): known from
            // here on, so its own events that follow in the same read are not dropped
            for (arg, d) in m.args.iter().zip(desc.args) {
                if let (Arg::NewId(id), Some(name)) = (arg, d.interface) {
                    if let Some(i) = interface(name) {
                        self.objects.insert(*id, i);
                    }
                }
            }
            out.push(Event { object: obj, interface: iface.name, name: desc.name, args: m.args, fds });
        }
        Ok(Some(out))
    }
}
