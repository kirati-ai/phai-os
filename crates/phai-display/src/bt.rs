//! แผงควบคุม > บลูทูธ's link to `phai-bluetooth serve`, the owner of Bluetooth, through its
//! control socket (`/run/phai-bluetooth.sock`, desktop/docs/bluetooth.md): one thread holds the
//! connection, watches the owner's events, asks the adapters and the devices again when they
//! change, and carries the page's requests one at a time. The page never owns Bluetooth itself:
//! the owner keeps the keys and the keyboards connected while no page is open.
//!
//! What if: the service is not running (yet, or stopped, or the machine has no Bluetooth): the
//! state says so and the thread tries again every 5 s; it stops mid-answer: the request is
//! answered as an error and the link is made again; it floods events: the lists are asked again
//! at most every 300 ms, and an `overflow` asks everything again; a line never ends: lines over
//! 64 KiB are passed over; requests come faster than answers: they wait in order; the page asks
//! for something while the link is down: answered at once as not done.

use phai_bluetooth::client::{AdapterLine, DeviceLine, EventLine};
use std::sync::mpsc::{Receiver, Sender};

pub const SOCKET: &str = "/run/phai-bluetooth.sock";

/// What the thread tells phai-display.
#[derive(Debug, Clone)]
pub enum Msg {
    /// Connected to the owner (true), or it cannot be reached and why.
    Up(Result<(), String>),
    /// The adapters and every adapter's devices, as the owner sees them now.
    Lists(Vec<AdapterLine>, Vec<DeviceLine>),
    Event(EventLine),
    /// A request's answer: the request and Ok, or the error's code and words.
    Answer(String, Result<(), (String, String)>),
}

/// The link's two ends for phai-display: requests in, what happened out.
pub struct Link {
    pub tx: Sender<String>,
    pub rx: Receiver<Msg>,
}

/// The thread started (on Linux; elsewhere it answers that there is no Bluetooth).
pub fn start(path: &str) -> Link {
    let (tx, req_rx) = std::sync::mpsc::channel::<String>();
    let (msg_tx, rx) = std::sync::mpsc::channel::<Msg>();
    let path = path.to_string();
    std::thread::Builder::new()
        .name("bluetooth".into())
        .spawn(move || run(&path, req_rx, msg_tx))
        .ok();
    Link { tx, rx }
}

#[cfg(not(unix))]
fn run(_: &str, reqs: Receiver<String>, out: Sender<Msg>) {
    let _ = out.send(Msg::Up(Err("บลูทูธใช้ได้บน Phai OS".into())));
    for r in reqs {
        let _ = out.send(Msg::Answer(r, Err(("no-bluetooth".into(), String::new()))));
    }
}

/// Lines out of a byte stream: whole lines only, a line over `MAX` bytes passed over.
#[derive(Default)]
pub struct Lines {
    buf: Vec<u8>,
    skipping: bool,
}

pub const MAX: usize = 64 * 1024;

impl Lines {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut out = vec![];
        for &b in bytes {
            if b == b'\n' {
                if !self.skipping {
                    let l = String::from_utf8_lossy(&self.buf);
                    out.push(l.strip_suffix('\r').unwrap_or(&l).to_string());
                }
                self.buf.clear();
                self.skipping = false;
            } else if !self.skipping {
                if self.buf.len() >= MAX {
                    self.buf.clear();
                    self.skipping = true;
                } else {
                    self.buf.push(b);
                }
            }
        }
        out
    }
}

/// What one connection is doing: the request whose answer is being read (with its lines so
/// far), and what waits.
#[derive(Default)]
pub struct Talk {
    pub asking: Option<(String, Vec<String>)>,
    pub waiting: std::collections::VecDeque<String>,
    /// The lists' own requests (`list`, `devices hciN`) are asked for this.
    pub refresh: bool,
    pub adapters: Vec<AdapterLine>,
    pub devices: Vec<DeviceLine>,
    /// Adapters still to ask `devices` of in this refresh.
    pub todo: Vec<u16>,
}

/// The requests the link makes itself, never reported as answers.
fn own(r: &str) -> bool {
    r == "watch on" || r == "list" || r.starts_with("devices ")
}

impl Talk {
    /// One line from the owner: what to tell phai-display.
    pub fn line(&mut self, l: &str) -> Vec<Msg> {
        let mut out = vec![];
        if l.starts_with("event ") {
            if let Some(e) = phai_bluetooth::client::event_line(l) {
                // anything but a question closing may change what the lists say
                if !matches!(e, EventLine::RequestClosed(..)) {
                    self.refresh = true;
                }
                out.push(Msg::Event(e));
            }
            return out;
        }
        let Some((req, lines)) = self.asking.as_mut() else { return out };
        match phai_bluetooth::client::end_line(l) {
            None => lines.push(l.to_string()),
            Some(end) => {
                let (req, lines) = (req.clone(), std::mem::take(lines));
                self.asking = None;
                if req == "list" {
                    self.adapters = lines.iter().filter_map(|x| phai_bluetooth::client::adapter_line(x)).collect();
                    self.devices.clear();
                    self.todo = self.adapters.iter().map(|a| a.index).collect();
                    if self.todo.is_empty() {
                        out.push(Msg::Lists(self.adapters.clone(), vec![]));
                    }
                } else if let Some(i) = req.strip_prefix("devices hci").and_then(|i| i.parse::<u16>().ok()) {
                    self.devices.extend(lines.iter().filter_map(|x| phai_bluetooth::client::device_line(x)).filter(|d| d.index == i));
                    if self.todo.is_empty() {
                        out.push(Msg::Lists(self.adapters.clone(), self.devices.clone()));
                    }
                } else if !own(&req) {
                    // a done request may change the lists (power, pair, forget...)
                    self.refresh = true;
                    out.push(Msg::Answer(req, end));
                }
            }
        }
        out
    }

    /// The next request to write, if none is being answered: the page's first, then the lists'.
    pub fn next(&mut self, lists_due: bool) -> Option<String> {
        if self.asking.is_some() {
            return None;
        }
        let r = if let Some(i) = self.todo.first().copied() {
            self.todo.remove(0);
            format!("devices hci{i}")
        } else if let Some(r) = self.waiting.pop_front() {
            r
        } else if self.refresh && lists_due {
            self.refresh = false;
            "list".to_string()
        } else {
            return None;
        };
        self.asking = Some((r.clone(), vec![]));
        Some(r)
    }
}

#[cfg(unix)]
fn run(path: &str, reqs: Receiver<String>, out: Sender<Msg>) {
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};
    let mut said_down: Option<String> = None;
    loop {
        let mut s = match std::os::unix::net::UnixStream::connect(path) {
            Ok(s) => s,
            Err(e) => {
                let why = match e.kind() {
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => "บริการบลูทูธไม่ได้ทำงานอยู่".to_string(),
                    std::io::ErrorKind::PermissionDenied => "ไม่มีสิทธิ์ใช้บริการบลูทูธ".to_string(),
                    _ => format!("ติดต่อบริการบลูทูธไม่ได้ ({e})"),
                };
                if said_down.as_deref() != Some(why.as_str()) {
                    if out.send(Msg::Up(Err(why.clone()))).is_err() {
                        return;
                    }
                    said_down = Some(why);
                }
                // what the page asks while there is no link is answered at once
                let until = Instant::now() + Duration::from_secs(5);
                while let Some(left) = until.checked_duration_since(Instant::now()) {
                    match reqs.recv_timeout(left) {
                        Ok(r) => {
                            if out.send(Msg::Answer(r, Err(("no-bluetooth".into(), String::new())))).is_err() {
                                return;
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                continue;
            }
        };
        let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
        if out.send(Msg::Up(Ok(()))).is_err() {
            return;
        }
        let mut lines = Lines::default();
        let mut talk = Talk { refresh: true, ..Talk::default() };
        talk.waiting.push_back("watch on".into());
        let mut listed = Instant::now() - Duration::from_secs(1);
        let mut buf = [0u8; 8192];
        let gone = 'link: loop {
            loop {
                match reqs.try_recv() {
                    Ok(r) => talk.waiting.push_back(r),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                }
            }
            let due = listed.elapsed() >= Duration::from_millis(300);
            if let Some(r) = talk.next(due) {
                if r == "list" {
                    listed = Instant::now();
                }
                if let Err(e) = s.write_all(format!("{r}\n").as_bytes()) {
                    break 'link e.to_string();
                }
            }
            match s.read(&mut buf) {
                Ok(0) => break 'link "บริการบลูทูธปิดการเชื่อมต่อ".to_string(),
                Ok(n) => {
                    for l in lines.feed(&buf[..n]) {
                        for m in talk.line(&l) {
                            if out.send(m).is_err() {
                                return;
                            }
                        }
                    }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
                Err(e) => break 'link e.to_string(),
            }
        };
        // the request being answered, and those waiting, are answered as not done
        let lost: Vec<String> = talk.asking.take().map(|a| a.0).into_iter().chain(talk.waiting.drain(..)).filter(|r| !own(r)).collect();
        for r in lost {
            let _ = out.send(Msg::Answer(r, Err(("io".into(), gone.clone()))));
        }
        let _ = out.send(Msg::Up(Err(format!("การเชื่อมต่อกับบริการบลูทูธหลุด ({gone})"))));
        said_down = Some(String::new());
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_whole_and_bounded() {
        let mut l = Lines::default();
        assert_eq!(l.feed(b"ok\r\nadap"), ["ok"]);
        assert_eq!(l.feed(b"ter x\n"), ["adapter x"]);
        let long = vec![b'a'; MAX + 10];
        assert!(l.feed(&long).is_empty());
        assert_eq!(l.feed(b"tail\nnext\n"), ["next"], "a line too long is passed over to its end");
    }

    #[test]
    fn a_conversation() {
        let mut t = Talk { refresh: true, ..Talk::default() };
        t.waiting.push_back("watch on".into());
        assert_eq!(t.next(true).as_deref(), Some("watch on"));
        assert!(t.next(true).is_none(), "one at a time");
        assert!(t.line("ok").is_empty(), "its own requests are not reported");
        assert_eq!(t.next(true).as_deref(), Some("list"));
        t.line("adapter hci0 00:1A:7D:DA:71:13 power=on scan=off visible=off connectable=on rfkill=no version=5.0 \"phai\"");
        // an event in the middle of an answer
        let m = t.line("event device-found hci0 11:22:33:44:55:66");
        assert!(matches!(m[..], [Msg::Event(EventLine::Devices(0))]));
        assert!(t.line("ok").is_empty());
        assert_eq!(t.next(true).as_deref(), Some("devices hci0"));
        t.line("device hci0 11:22:33:44:55:66 le-random mouse paired=no saved=no connected=no input=- battery=- rssi=-60 \"Mouse (11:22:33:44:55:66)\"");
        let m = t.line("ok");
        match &m[..] {
            [Msg::Lists(a, d)] => assert_eq!((a.len(), d.len()), (1, 1)),
            _ => panic!("{m:?}"),
        }
        // the page's request, its error, and the lists asked again (the event set refresh)
        t.waiting.push_back("pair 11:22:33:44:55:66".into());
        assert_eq!(t.next(false).as_deref(), Some("pair 11:22:33:44:55:66"));
        let m = t.line("error status 0x05 Authentication Failed");
        assert!(matches!(&m[..], [Msg::Answer(r, Err((c, _)))] if r.starts_with("pair") && c == "status"));
        assert!(t.next(false).is_none(), "the lists wait for their 300 ms");
        assert_eq!(t.next(true).as_deref(), Some("list"));
        // no adapters: the lists are told at once, empty
        let m = t.line("ok");
        assert!(matches!(&m[..], [Msg::Lists(a, d)] if a.is_empty() && d.is_empty()));
        // a line with no request asked is passed over
        assert!(t.line("ok").is_empty());
    }
}
