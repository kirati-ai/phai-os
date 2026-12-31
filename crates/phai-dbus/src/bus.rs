//! A client of a bus over its Unix socket: the NUL byte, `AUTH EXTERNAL` with our uid, `BEGIN`
//! ("Authentication Protocol"), then `Hello` for our unique name; method calls, each waiting for
//! the reply with its serial (signals that come meanwhile are kept, the newest 64).

use crate::message::{Message, ERROR, METHOD_RETURN};
use crate::{Error, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

extern "C" {
    fn getuid() -> u32;
}

/// How long a call waits for its reply unless told otherwise.
pub const WAIT: Duration = Duration::from_secs(25);

/// The other end of the line for a thread that only tells: its own serials, from the middle of them on.
pub(crate) struct Writer {
    s: UnixStream,
    serial: u32,
}

impl Writer {
    pub fn send(&mut self, m: Message) -> Result<(), Error> {
        self.serial = self.serial.wrapping_add(1).max(1 << 31);
        self.s.write_all(&Message { serial: self.serial, ..m }.encode()).map_err(io)
    }
}

/// What [`Bus::next_raw`] says when its time is over.
pub(crate) const LATE: &str = "no answer in time";

pub struct Bus {
    s: UnixStream,
    serial: u32,
    buf: Vec<u8>,
    /// Our name on the bus (":1.42").
    pub unique_name: String,
    /// Messages that were not the reply waited for (signals), newest last.
    pub other: Vec<Message>,
}

fn io(e: std::io::Error) -> Error {
    Error::Io(e.to_string())
}

impl Bus {
    /// The system bus (DBUS_SYSTEM_BUS_ADDRESS, else /run/dbus/system_bus_socket).
    pub fn system() -> Result<Bus, Error> {
        let path = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok().and_then(|a| crate::address_path(&a)).unwrap_or_else(|| crate::SYSTEM_BUS.into());
        Bus::connect(&path)
    }

    /// The bus at a socket's path, logged in.
    pub fn connect(path: &str) -> Result<Bus, Error> {
        let mut s = UnixStream::connect(path).map_err(|e| Error::Io(format!("{path}: {e}")))?;
        s.set_read_timeout(Some(Duration::from_secs(10))).map_err(io)?;
        // SAFETY: getuid(2) cannot fail and touches no memory.
        let uid = unsafe { getuid() };
        s.write_all(b"\0").map_err(io)?;
        s.write_all(crate::auth_line(uid).as_bytes()).map_err(io)?;
        let mut line = vec![];
        let mut one = [0u8; 1];
        while !line.ends_with(b"\r\n") {
            if line.len() > 512 || s.read(&mut one).map_err(io)? == 0 {
                return Err(Error::Io("the bus closed while logging in".into()));
            }
            line.push(one[0]);
        }
        let line = String::from_utf8_lossy(&line).trim().to_string();
        if !line.starts_with("OK ") {
            return Err(Error::Io(format!("the bus did not let us in: {line}")));
        }
        s.write_all(b"BEGIN\r\n").map_err(io)?;
        let mut bus = Bus { s, serial: 0, buf: vec![], unique_name: String::new(), other: vec![] };
        let r = bus.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", vec![])?;
        bus.unique_name = r.first().and_then(Value::as_str).unwrap_or_default().to_string();
        Ok(bus)
    }

    /// For who only tells and answers; no call is made by it, and none here while it is in use.
    pub(crate) fn writer(&self) -> Result<Writer, Error> {
        Ok(Writer { s: self.s.try_clone().map_err(io)?, serial: 1 << 31 })
    }

    /// A message sent; its serial.
    pub fn send(&mut self, mut m: Message) -> Result<u32, Error> {
        self.serial = self.serial.wrapping_add(1).max(1);
        m.serial = self.serial;
        self.s.write_all(&m.encode()).map_err(io)?;
        Ok(m.serial)
    }

    /// The next message's bytes, waiting until `deadline`.
    pub fn next_raw(&mut self, deadline: Instant) -> Result<Vec<u8>, Error> {
        loop {
            if let Some(n) = Message::length(&self.buf)? {
                if self.buf.len() >= n {
                    return Ok(self.buf.drain(..n).collect());
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Io(LATE.into()));
            }
            self.s.set_read_timeout(Some(left.max(Duration::from_millis(1)))).map_err(io)?;
            let mut chunk = [0u8; 16384];
            match self.s.read(&mut chunk) {
                Ok(0) => return Err(Error::Io("the bus closed".into())),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
                Err(e) => return Err(io(e)),
            }
        }
    }

    /// A method called and its reply's values (an error reply as Error::Remote).
    pub fn call(&mut self, dest: &str, path: &str, iface: &str, member: &str, args: Vec<Value>) -> Result<Vec<Value>, Error> {
        self.call_within(dest, path, iface, member, args, WAIT)
    }

    /// As `call`, waiting at most `wait` (joining a Wi-Fi network takes seconds).
    pub fn call_within(&mut self, dest: &str, path: &str, iface: &str, member: &str, args: Vec<Value>, wait: Duration) -> Result<Vec<Value>, Error> {
        let serial = self.send(Message::call(dest, path, iface, member, args))?;
        let deadline = Instant::now() + wait;
        loop {
            let raw = self.next_raw(deadline)?;
            let m = Message::decode(&raw)?;
            if m.reply_serial == Some(serial) && matches!(m.kind, METHOD_RETURN | ERROR) {
                if m.kind == ERROR {
                    let message = m.body.first().and_then(Value::as_str).unwrap_or_default().to_string();
                    return Err(Error::Remote { name: m.error_name.unwrap_or_default(), message });
                }
                return Ok(m.body);
            }
            self.other.push(m);
            if self.other.len() > 64 {
                self.other.remove(0);
            }
        }
    }

    /// One property (org.freedesktop.DBus.Properties.Get), inside its variant.
    pub fn property(&mut self, dest: &str, path: &str, iface: &str, name: &str) -> Result<Value, Error> {
        let r = self.call(dest, path, "org.freedesktop.DBus.Properties", "Get", vec![Value::str(iface), Value::str(name)])?;
        r.into_iter().next().map(|v| v.inner().clone()).ok_or_else(|| Error::wire("Get gave nothing"))
    }

    /// A property set (org.freedesktop.DBus.Properties.Set).
    pub fn set_property(&mut self, dest: &str, path: &str, iface: &str, name: &str, v: Value) -> Result<(), Error> {
        self.call(dest, path, "org.freedesktop.DBus.Properties", "Set", vec![Value::str(iface), Value::str(name), Value::Variant(Box::new(v))]).map(|_| ())
    }

    /// Every object a service has, with their interfaces and properties
    /// (org.freedesktop.DBus.ObjectManager.GetManagedObjects: `a{oa{sa{sv}}}`).
    pub fn managed_objects(&mut self, dest: &str, path: &str) -> Result<Value, Error> {
        let r = self.call(dest, path, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", vec![])?;
        r.into_iter().next().ok_or_else(|| Error::wire("GetManagedObjects gave nothing"))
    }
}
