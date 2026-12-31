//! `phai-bluetooth serve`: the one program that owns Bluetooth, on Linux. It moves bytes
//! between the kernel and [`Daemon`] and does nothing else: the mgmt control channel, HID's
//! L2CAP channels (its own, and those devices open to PSM 0x11 and 0x13), /dev/uhid devices,
//! speakers' two channels (PSM 0x19), the sound program of whoever is signed in, and the control socket's clients, all in
//! one poll(2). It runs until killed; the kernel
//! destroys the uhid devices when their descriptors close, and a socket file left behind is
//! taken over at the next start (one that still answers means another owner runs: it stops).

use crate::audio::{self, Io as SoundIo};
use crate::control;
use crate::core::Options;
use crate::daemon::Daemon;
use crate::hid::{Io, LinkId, LinkKind, UhidId};
use crate::link::{self, L2cap, PollFd, Seq, Uhid, POLLERR, POLLHUP, POLLIN, POLLNVAL, POLLOUT};
use crate::mgmt::MAX_PACKET;
use crate::socket::Socket;
use crate::{hidp, uhid};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Instant;

/// Where the control socket is.
pub const SOCKET: &str = "/run/phai-bluetooth.sock";
/// The most bytes read from one client in one wake (the others get their turn).
const CLIENT_READ: usize = 64 * 1024;
/// The longest sleep with nothing due.
const MAX_SLEEP: u64 = 60_000;

struct Link {
    sock: L2cap,
    kind: LinkKind,
    up: bool,
}

#[derive(Clone, Copy)]
enum Slot {
    Mgmt,
    Listener,
    Hid(u16),
    Link(LinkId),
    Uhid(UhidId),
    Client(u32),
    Speaker(audio::LinkId),
    SoundListener,
    Sound,
}

struct Channel {
    sock: L2cap,
    up: bool,
}

/// Whether a control socket at `path` answers (another owner runs).
pub fn running(path: &Path) -> bool {
    UnixStream::connect(path).is_ok()
}

pub fn serve(path: &Path, opts: Options) -> Result<(), String> {
    let start = Instant::now();
    let clock = || start.elapsed().as_millis() as u64 + 1;
    let mut mgmt = Socket::open().map_err(|e| if Socket::no_bluetooth(&e) { "this kernel has no Bluetooth".to_string() } else { format!("mgmt: {e}") })?;

    if path.exists() {
        if running(path) {
            return Err(format!("{}: another phai-bluetooth serve runs", path.display()));
        }
        let _ = std::fs::remove_file(path);
    }
    // root only: the file made 0600 from the start, not changed after
    let listener = link::with_umask(0o177, || UnixListener::bind(path)).map_err(|e| format!("{}: {e}", path.display()))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;

    let mut hid_listen: Vec<(u16, L2cap)> = vec![];
    for psm in [hidp::PSM_CONTROL, hidp::PSM_INTERRUPT] {
        match L2cap::listen(psm, hidp::BT_SECURITY_MEDIUM) {
            Ok(s) => hid_listen.push((psm, s)),
            // EADDRINUSE: bluetoothd (BlueZ) holds it; two owners must not run together
            Err(e) => eprintln!("phai-bluetooth: HID's PSM 0x{psm:04x} cannot be listened on ({e}); devices that reconnect by themselves will not be taken"),
        }
    }

    match L2cap::listen(audio::PSM, hidp::BT_SECURITY_MEDIUM) {
        Ok(s) => hid_listen.push((audio::PSM, s)),
        Err(e) => eprintln!("phai-bluetooth: PSM 0x{:04x} cannot be listened on ({e}); speakers that come by themselves will not be taken", audio::PSM),
    }
    let sound_listener = listen_for_sound();

    let mut d = Daemon::new(opts, clock());
    let mut channels: HashMap<audio::LinkId, Channel> = HashMap::new();
    let mut sound: Option<Seq> = None;
    let mut said_dropped = 0;
    let mut links: HashMap<LinkId, Link> = HashMap::new();
    let mut uhids: HashMap<UhidId, Uhid> = HashMap::new();
    let mut clients: HashMap<u32, UnixStream> = HashMap::new();
    let mut buf = vec![0u8; MAX_PACKET];
    let mut ubuf = vec![0u8; uhid::EVENT_LEN];
    eprintln!("phai-bluetooth: serving on {}", path.display());

    loop {
        // the daemon's work, and what it asks of the sockets, until nothing more comes of it
        for _ in 0..8 {
            let now = clock();
            d.pump(now);
            let mut any = false;
            while let Some(io) = d.hid.pop_io() {
                any = true;
                run_io(io, &mut d, &mut links, &mut uhids, now);
            }
            while let Some(io) = d.audio.pop_io() {
                any = true;
                run_sound_io(io, &mut d, &mut channels, now);
            }
            if !any {
                break;
            }
        }
        while let Some(t) = d.audio.pop_tell() {
            // it reads them at once or it is not there: a few short lines never fill a socket
            if sound.as_mut().is_some_and(|s| !matches!(s.send(&t), Ok(true))) {
                sound = None;
                d.audio.client_close(clock());
            }
        }
        // the speaker's channel is full: the next packet waits until it can be written
        let mut radio_full = false;
        while let Some((id, p)) = d.audio.media() {
            match channels.get_mut(&id).map(|c| c.sock.send(p)) {
                Some(Ok(true)) => d.audio.sent(),
                Some(Ok(false)) => {
                    radio_full = true;
                    break;
                }
                r => {
                    let why = r.and_then(|r| r.err()).map_or("the channel is gone".into(), |e| e.to_string());
                    channels.remove(&id);
                    d.audio.link_closed(id, &why, clock());
                }
            }
        }
        // sound the radio could not take: said once in ten seconds, not for each packet
        if clock() >= said_dropped + 10_000 {
            let n = d.audio.take_dropped();
            if n > 0 {
                said_dropped = clock();
                eprintln!("phai-bluetooth: the radio was behind: {n} packets of sound left out");
            }
        }
        for l in d.take_log() {
            eprintln!("phai-bluetooth: {l}");
        }
        let mut mgmt_blocked = false;
        while let Some(p) = d.core.pop_out() {
            match mgmt.send(&p) {
                Ok(true) => {}
                Ok(false) => {
                    d.core.unpop_out(p);
                    mgmt_blocked = true;
                    break;
                }
                Err(e) => return Err(format!("mgmt: {e}")),
            }
        }
        // clients: what waits written; the done ones closed
        let ids: Vec<u32> = clients.keys().copied().collect();
        for id in ids {
            let mut gone = false;
            if let (Some(c), Some(s)) = (d.client(id), clients.get_mut(&id)) {
                while !c.pending().is_empty() {
                    match s.write(c.pending()) {
                        Ok(0) => {
                            gone = true;
                            break;
                        }
                        Ok(n) => c.consume(n),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => {
                            gone = true;
                            break;
                        }
                    }
                }
                gone |= c.done();
            }
            if gone {
                clients.remove(&id);
                d.client_close(id, clock());
            }
        }

        // the poll set
        let mut fds: Vec<PollFd> = vec![];
        let mut slots: Vec<Slot> = vec![];
        let mut add = |fd: i32, events: i16, s: Slot, fds: &mut Vec<PollFd>| {
            fds.push(PollFd { fd, events, revents: 0 });
            slots.push(s);
        };
        add(mgmt.fd(), POLLIN | if mgmt_blocked { POLLOUT } else { 0 }, Slot::Mgmt, &mut fds);
        add(listener.as_raw_fd(), POLLIN, Slot::Listener, &mut fds);
        for (psm, s) in &hid_listen {
            add(s.fd(), POLLIN, Slot::Hid(*psm), &mut fds);
        }
        for (id, l) in &links {
            // HIDP's channels are the kernel's to read: only their end is watched
            let ev = if !l.up { POLLOUT } else if l.kind.reads() { POLLIN } else { 0 };
            add(l.sock.fd(), ev, Slot::Link(*id), &mut fds);
        }
        for (id, u) in &uhids {
            add(u.fd(), POLLIN, Slot::Uhid(*id), &mut fds);
        }
        let full = radio_full.then(|| d.audio.media().map(|m| m.0)).flatten();
        for (id, c) in &channels {
            add(c.sock.fd(), if !c.up { POLLOUT } else if full == Some(*id) { POLLIN | POLLOUT } else { POLLIN }, Slot::Speaker(*id), &mut fds);
        }
        if let Some(l) = &sound_listener {
            add(l.fd(), POLLIN, Slot::SoundListener, &mut fds);
        }
        if let Some(s) = &sound {
            add(s.fd(), POLLIN, Slot::Sound, &mut fds);
        }
        for (id, s) in &clients {
            let out = d.client(*id).is_some_and(|c| c.waiting() > 0);
            add(s.as_raw_fd(), POLLIN | if out { POLLOUT } else { 0 }, Slot::Client(*id), &mut fds);
        }
        let now = clock();
        let wait = d.deadline().map_or(MAX_SLEEP, |t| t.saturating_sub(now)).min(MAX_SLEEP);
        link::poll_all(&mut fds, wait as i32).map_err(|e| format!("poll: {e}"))?;

        for (pfd, slot) in fds.iter().zip(slots.iter()) {
            let r = pfd.revents;
            if r == 0 {
                continue;
            }
            let now = clock();
            match *slot {
                Slot::Mgmt => {
                    while let Some(n) = mgmt.recv(&mut buf).map_err(|e| format!("mgmt: {e}"))? {
                        d.core.feed(&buf[..n], clock());
                    }
                }
                Slot::Listener => loop {
                    match listener.accept() {
                        Ok((s, _)) => {
                            let uid = link::peer_uid(s.as_raw_fd());
                            let mut s = s;
                            if uid != Some(0) && uid != Some(link::euid()) {
                                let _ = s.write_all(b"error permission root only\n");
                                continue;
                            }
                            if s.set_nonblocking(true).is_err() {
                                continue;
                            }
                            match d.client_open() {
                                Some(id) => {
                                    clients.insert(id, s);
                                }
                                None => {
                                    let _ = s.write_all(format!("error busy at most {} clients\n", control::MAX_CLIENTS).as_bytes());
                                }
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                },
                Slot::Hid(psm) => {
                    let Some((_, l)) = hid_listen.iter().find(|x| x.0 == psm) else { continue };
                    // a burst of connections is taken a few at a time per wake
                    for _ in 0..8 {
                        match l.accept() {
                            Ok(Some((sock, peer, local))) if psm == audio::PSM => {
                                if let Some(id) = d.audio.accepted(local, peer, sock.mtu(), now) {
                                    channels.insert(id, Channel { sock, up: true });
                                }
                            }
                            Ok(Some((sock, peer, local))) => {
                                let kind = if psm == hidp::PSM_CONTROL { LinkKind::Control } else { LinkKind::Interrupt };
                                if let Some(id) = d.hid.accepted(local, peer, psm, now) {
                                    links.insert(id, Link { sock, kind, up: true });
                                }
                                // refused: dropped, which closes the channel
                            }
                            Ok(None) => break,
                            Err(e) => {
                                eprintln!("phai-bluetooth: accept on PSM 0x{psm:04x}: {e}");
                                break;
                            }
                        }
                    }
                }
                Slot::Link(id) => {
                    let mut closed: Option<String> = None;
                    if let Some(l) = links.get_mut(&id) {
                        if !l.up {
                            match l.sock.connect_result() {
                                Ok(()) if r & (POLLOUT | POLLHUP | POLLERR) != 0 => {
                                    l.up = true;
                                    d.hid.link_up(id, now);
                                }
                                Ok(()) => {}
                                Err(e) => closed = Some(e.to_string()),
                            }
                        } else {
                            if l.kind.reads() && r & POLLIN != 0 {
                                // at most a burst per wake: a flood cannot starve the rest
                                for _ in 0..64 {
                                    match l.sock.recv(&mut buf) {
                                        Ok(Some(n)) => d.hid.link_data(id, &buf[..n], now),
                                        Ok(None) => break,
                                        Err(e) => {
                                            closed = Some(e.to_string());
                                            break;
                                        }
                                    }
                                    if d.hid.link_kind(id).is_none() {
                                        break;
                                    }
                                }
                            }
                            if closed.is_none() && r & (POLLHUP | POLLERR | POLLNVAL) != 0 && !(l.kind.reads() && r & POLLIN != 0) {
                                closed = Some(l.sock.connect_result().err().map_or("the channel closed".into(), |e| e.to_string()));
                            }
                        }
                    }
                    if let Some(why) = closed {
                        links.remove(&id);
                        d.hid.link_closed(id, &why, now);
                    }
                }
                Slot::Speaker(id) => {
                    let mut closed: Option<String> = None;
                    if let Some(c) = channels.get_mut(&id) {
                        if !c.up {
                            match c.sock.connect_result() {
                                Ok(()) if r & (POLLOUT | POLLHUP | POLLERR) != 0 => {
                                    c.up = true;
                                    d.audio.link_up(id, c.sock.mtu(), now);
                                }
                                Ok(()) => {}
                                Err(e) => closed = Some(e.to_string()),
                            }
                        } else if r & POLLIN != 0 {
                            for _ in 0..64 {
                                match c.sock.recv(&mut buf) {
                                    Ok(Some(n)) => d.audio.link_data(id, &buf[..n], now),
                                    Ok(None) => break,
                                    Err(e) => {
                                        closed = Some(e.to_string());
                                        break;
                                    }
                                }
                                if !d.audio.has_link(id) {
                                    break;
                                }
                            }
                        } else if r & (POLLHUP | POLLERR | POLLNVAL) != 0 {
                            closed = Some(c.sock.connect_result().err().map_or("the channel closed".into(), |e| e.to_string()));
                        }
                    }
                    if let Some(why) = closed {
                        channels.remove(&id);
                        d.audio.link_closed(id, &why, now);
                    }
                }
                Slot::SoundListener => {
                    while let Some(Ok(Some(s))) = sound_listener.as_ref().map(|l| l.accept()) {
                        // whoever signed in last has the speaker
                        sound = Some(s);
                        d.audio.client_open(now);
                    }
                }
                Slot::Sound => {
                    for _ in 0..64 {
                        let Some(s) = &mut sound else { break };
                        let ok = match s.recv(&mut buf) {
                            Ok(None) => break,
                            Ok(Some(n)) => d.audio.client_input(&buf[..n], now),
                            Err(_) => false,
                        };
                        if !ok {
                            sound = None;
                            d.audio.client_close(now);
                        }
                    }
                }
                Slot::Uhid(id) => {
                    let mut failed = None;
                    if let Some(u) = uhids.get_mut(&id) {
                        for _ in 0..64 {
                            match u.read(&mut ubuf) {
                                Ok(Some(n)) if n > 0 => d.hid.uhid_event(id, &ubuf[..n], now),
                                Ok(_) => break,
                                Err(e) => {
                                    failed = Some(e.to_string());
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(why) = failed {
                        uhids.remove(&id);
                        d.hid.uhid_failed(id, &why, now);
                    }
                }
                Slot::Client(id) => {
                    let mut gone = r & (POLLERR | POLLNVAL) != 0;
                    if r & (POLLIN | POLLHUP) != 0 {
                        let mut got = 0;
                        let mut tmp = [0u8; 4096];
                        while got < CLIENT_READ {
                            let Some(s) = clients.get_mut(&id) else { break };
                            match s.read(&mut tmp) {
                                Ok(0) => {
                                    gone = true;
                                    break;
                                }
                                Ok(n) => {
                                    got += n;
                                    d.client_input(id, &tmp[..n], now);
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                                Err(_) => {
                                    gone = true;
                                    break;
                                }
                            }
                        }
                    }
                    if gone {
                        clients.remove(&id);
                        d.client_close(id, now);
                    }
                }
            }
        }
    }
}

/// Where the sound program of whoever is signed in comes: root and the group `audio`, whose members have the sound card too.
/// None, said in the log: this machine then has no sound over Bluetooth, and all else works.
fn listen_for_sound() -> Option<Seq> {
    let path = Path::new(phai_a2dp::wire::SOCKET);
    let _ = std::fs::remove_file(path);
    // 0660 from the start; root's own group until it is given
    let r = Seq::listen(path, 0o117).and_then(|s| match link::group("audio") {
        Some(g) => std::os::unix::fs::chown(path, None, Some(g)).map(|()| s),
        None => Ok(s),
    });
    r.map_err(|e| eprintln!("phai-bluetooth: {}: {e}; no sound to speakers", path.display())).ok()
}

/// One of the speakers' requests carried out; trouble told back.
fn run_sound_io(io: SoundIo, d: &mut Daemon, channels: &mut HashMap<audio::LinkId, Channel>, now: u64) {
    match io {
        SoundIo::Connect { link, local, peer } => match L2cap::connect(local, peer, crate::AddressType::BrEdr, audio::PSM, 0, hidp::BT_SECURITY_MEDIUM) {
            Ok(sock) => {
                channels.insert(link, Channel { sock, up: false });
            }
            Err(e) => d.audio.link_closed(link, &e.to_string(), now),
        },
        SoundIo::Send { link, data } => {
            if let Some(Err(e)) = channels.get_mut(&link).map(|c| c.sock.send(&data)) {
                channels.remove(&link);
                d.audio.link_closed(link, &e.to_string(), now);
            }
        }
        SoundIo::Close { link } => {
            channels.remove(&link);
        }
    }
}

/// One of HID's requests carried out; trouble told back to it.
fn run_io(io: Io, d: &mut Daemon, links: &mut HashMap<LinkId, Link>, uhids: &mut HashMap<UhidId, Uhid>, now: u64) {
    match io {
        Io::Connect { link, local, peer, peer_type, kind } => match L2cap::connect(local, peer, peer_type, kind.psm(), kind.cid(), kind.security()) {
            Ok(sock) => {
                links.insert(link, Link { sock, kind, up: false });
            }
            Err(e) => d.hid.link_closed(link, &e.to_string(), now),
        },
        Io::Send { link, data } => {
            let r = links.get_mut(&link).map(|l| l.sock.send(&data));
            match r {
                Some(Err(e)) => {
                    links.remove(&link);
                    d.hid.link_closed(link, &e.to_string(), now);
                }
                // a full socket drops the packet: ATT and SDP ask one thing at a time, so their
                // own timeouts end a link that cannot be written
                Some(Ok(false)) => eprintln!("phai-bluetooth: a packet dropped on a full channel"),
                _ => {}
            }
        }
        Io::Close { link } => {
            links.remove(&link);
        }
        Io::Elevate { link, level } => {
            if let Some(l) = links.get(&link) {
                if let Err(e) = l.sock.set_security(level) {
                    eprintln!("phai-bluetooth: raising a link's security: {e}");
                }
            }
        }
        Io::HidpAdd { ctrl, intr, req } => {
            let r = match (links.get(&ctrl), links.get(&intr)) {
                (Some(c), Some(i)) => link::hidp_add(&c.sock, &i.sock, &req).map_err(|e| e.to_string()),
                _ => Err("its channels closed first".to_string()),
            };
            d.hid.hidp_done(ctrl, r, now);
        }
        Io::UhidCreate { uhid: id, event } => match Uhid::open().and_then(|mut u| u.write(&event).map(|_| u)) {
            Ok(u) => {
                uhids.insert(id, u);
            }
            Err(e) => d.hid.uhid_failed(id, &e.to_string(), now),
        },
        Io::UhidWrite { uhid: id, event } => {
            let r = uhids.get_mut(&id).map(|u| u.write(&event));
            if let Some(Err(e)) = r {
                uhids.remove(&id);
                d.hid.uhid_failed(id, &e.to_string(), now);
            }
        }
        Io::UhidDestroy { uhid: id } => {
            if let Some(mut u) = uhids.remove(&id) {
                let _ = u.write(&uhid::destroy());
            }
        }
    }
}
