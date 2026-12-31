//! Names of the network: getaddrinfo of POSIX.1-2024. /etc/hosts first, then the servers of /etc/resolv.conf by DNS (`ask` has the part
//! that needs no kernel and the papers it is from).
//!
//! How the servers are asked: the first at once, the next 0.3 s later while the earlier may still answer, the same one again after a second,
//! `attempts` times each, and `timeout` seconds in all, as our programs had it from musl (resolv.conf(5) means that for each asking: twice as long to
//! wait without a network). A server that refuses, or cannot, gives way at
//! once. Each is asked from a socket of its own, connected, so the kernel drops what others send (RFC 5452 9.2), on a port the kernel picks at
//! random, with a random number in every question.
//!
//! # Safety
//! The names of POSIX: strings that end in 0, `hints` an addrinfo or null, `out` a place for one pointer. Descriptors opened here are closed
//! here and nobody else sees them; what is given to the kernel is this file's own memory with its true length.
use crate::ask::*;
use crate::heap::{free, malloc};
use crate::sys::*;

const NONAME: c_int = -2;
const AGAIN: c_int = -3;
const FAIL: c_int = -4;
const NODATA: c_int = -5;
const FAMILY: c_int = -6;
const SOCKTYPE: c_int = -7;
const SERVICE: c_int = -8;
const MEMORY: c_int = -10;

const PASSIVE: c_int = 1;
const CANONNAME: c_int = 2;
const NUMERICHOST: c_int = 4;
const V4MAPPED: c_int = 8;
const INET: c_int = 2;
const INET6: c_int = 10;
const STREAM: c_int = 1;
const DGRAM: c_int = 2;

/// `struct addrinfo` of 64-bit Linux, and after it the address it points to. Each is one piece of the heap, so that any part of the list may
/// be given back, as POSIX says.
#[repr(C)]
pub struct Info {
    flags: c_int,
    family: c_int,
    socktype: c_int,
    protocol: c_int,
    len: c_uint,
    addr: P,
    canon: *mut c_char,
    next: *mut Info,
    room: [u8; 28],
}

/// A sockaddr_in or sockaddr_in6 (ip(7), ipv6(7)) and its length.
fn sockaddr(a: &Addr, port: u16) -> ([u8; 28], usize) {
    let (mut o, port, scope) = ([0u8; 28], port.to_be_bytes(), a.scope.to_ne_bytes());
    let mut put = |at: usize, v: &[u8]| {
        for (p, c) in o.iter_mut().skip(at).zip(v) {
            *p = *c;
        }
    };
    put(2, &port);
    if a.six {
        put(0, &(INET6 as u16).to_ne_bytes());
        put(8, &a.b);
        put(24, &scope);
        (o, 28)
    } else {
        put(0, &(INET as u16).to_ne_bytes());
        put(4, &a.four());
        (o, 16)
    }
}

/// The lines of a small file of text. A line longer than the room for it is cut before the word that does not fit.
struct Lines {
    fd: c_int,
    b: [u8; 512],
    at: usize,
    n: usize,
}
impl Lines {
    unsafe fn of(path: S) -> Option<Lines> {
        // openat, O_RDONLY | O_CLOEXEC
        let fd = k!(257, -100isize, path, 0o2000000);
        (fd >= 0).then_some(Lines { fd: fd as c_int, b: [0; 512], at: 0, n: 0 })
    }
    unsafe fn byte(&mut self) -> Option<u8> {
        if self.at >= self.n {
            let r = loop {
                let r = k!(0, self.fd, self.b.as_mut_ptr(), self.b.len());
                if r != -4 {
                    break r;
                }
            };
            if r <= 0 {
                return None;
            }
            (self.at, self.n) = (0, r as usize);
        }
        self.at += 1;
        self.b.get(self.at - 1).copied()
    }
    unsafe fn next<'a>(&mut self, line: &'a mut [u8; 1024]) -> Option<&'a [u8]> {
        let (mut n, mut any, mut cut) = (0, false, false);
        while let Some(c) = self.byte() {
            any = true;
            if c == b'\n' {
                break;
            }
            match line.get_mut(n) {
                Some(p) => {
                    *p = c;
                    n += 1;
                }
                None => cut = true,
            }
        }
        while cut && n > 0 && !matches!(line.get(n - 1), Some(b' ' | b'\t')) {
            n -= 1;
        }
        if any {
            line.get(..n)
        } else {
            None
        }
    }
}
impl Drop for Lines {
    fn drop(&mut self) {
        // SAFETY: opened by `of`.
        unsafe { k!(3, self.fd) };
    }
}

/// The number of the card of this name (SIOCGIFINDEX, netdevice(7)); 0: none.
fn card(name: &[u8]) -> u32 {
    let mut q = [0u8; 40];
    if name.is_empty() || name.len() > 15 {
        return 0;
    }
    for (p, c) in q.iter_mut().zip(name) {
        *p = *c;
    }
    // SAFETY: an ifreq is 40 bytes.
    unsafe {
        let s = k!(41, INET, DGRAM | 0o2000000, 0);
        if s < 0 {
            return 0;
        }
        let r = k!(16, s, 0x8933, q.as_mut_ptr());
        k!(3, s);
        match q {
            [_, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, a, b, c, d, ..] if r == 0 => u32::from_ne_bytes([a, b, c, d]),
            _ => 0,
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn if_nametoindex(name: S) -> c_uint {
    let i = card(core::slice::from_raw_parts(name as *const u8, crate::mem::strlen(name as _)));
    if i == 0 {
        set_errno(19); // ENODEV
    }
    i
}

/// Milliseconds since the machine began.
unsafe fn now() -> i64 {
    let mut t = [0i64; 2];
    crate::time::clock_gettime(1, t.as_mut_ptr() as P);
    t[0] * 1000 + t[1] / 1_000_000
}
unsafe fn number_of_a_question() -> Option<u16> {
    let mut b = [0u8; 2];
    // getrandom, which gives so few bytes whole or not at all
    (k!(318, b.as_mut_ptr(), 2, 0) == 2).then_some(u16::from_ne_bytes(b))
}

/// A question of one kind, and how far it is.
struct Asked {
    kind: u16,
    id: u16,
    /// What came of it; None while it is waited for.
    said: Option<Said>,
}

/// One server asked by TCP (RFC 7766): two bytes of length before each message.
unsafe fn by_tcp(server: &Addr, name: &Name, a: &Asked, until: i64, out: &mut List) -> Said {
    let s = k!(41, if server.six { INET6 } else { INET }, STREAM | 0o2000000 | 0o4000, 0);
    if s < 0 {
        return Said::Failed;
    }
    let room = malloc(65535) as *mut u8;
    let r = if room.is_null() { None } else { talk(s, server, name, a, until, core::slice::from_raw_parts_mut(room, 65535), out) };
    k!(3, s);
    free(room as P);
    // the same server cannot cut twice, and by TCP nobody else can have answered
    match r {
        Some(r @ (Said::Yes | Said::NoName)) => r,
        _ => Said::Failed,
    }
}
unsafe fn ready(s: isize, events: i16, until: i64) -> bool {
    loop {
        let left = until - now();
        let mut p = [s as i32, events as i32];
        if left <= 0 {
            return false;
        }
        match k!(7, p.as_mut_ptr(), 1, left) {
            -4 => {}
            r => return r > 0,
        }
    }
}
unsafe fn talk(s: isize, server: &Addr, name: &Name, a: &Asked, until: i64, room: &mut [u8], out: &mut List) -> Option<Said> {
    let (to, len) = sockaddr(server, 53);
    k!(42, s, to.as_ptr(), len); // connect: under way
    let mut q = [0u8; 272];
    let n = question(a.id, name, a.kind, &mut q);
    let mut whole = [0u8; 274];
    let head = (n as u16).to_be_bytes();
    for (p, c) in whole.iter_mut().zip(head.iter().chain(&q)) {
        *p = *c;
    }
    let mut left = whole.get(..n + 2)?;
    while !left.is_empty() {
        if !ready(s, 4, until) {
            return None;
        }
        match k!(44, s, left.as_ptr(), left.len(), 0x4000, 0, 0) {
            // MSG_NOSIGNAL; EAGAIN, EINTR
            -11 | -4 => {}
            r if r > 0 => left = left.get(r as usize..)?,
            _ => return None,
        }
    }
    let mut size = [0u8; 2];
    read_whole(s, &mut size, until)?;
    let room = room.get_mut(..u16::from_be_bytes(size) as usize)?;
    read_whole(s, room, until)?;
    Some(answer(room, a.id, name, a.kind, out))
}
unsafe fn read_whole(s: isize, mut b: &mut [u8], until: i64) -> Option<()> {
    while !b.is_empty() {
        if !ready(s, 1, until) {
            return None;
        }
        match k!(0, s, b.as_mut_ptr(), b.len()) {
            -11 | -4 => {}
            r if r > 0 => b = b.get_mut(r as usize..)?,
            _ => return None,
        }
    }
    Some(())
}

/// Asks the servers for one name, both kinds at once.
unsafe fn dns(conf: &Conf, name: &Name, kinds: &[u16], out: &mut List) -> c_int {
    let servers = conf.servers.get(..conf.n).unwrap_or(&[]);
    let mut asked = [Asked { kind: 0, id: 0, said: None }, Asked { kind: 0, id: 0, said: None }];
    let mut ours = 0;
    for (a, k) in asked.iter_mut().zip(kinds) {
        let Some(id) = number_of_a_question() else { return FAIL };
        (a.kind, a.id) = (*k, id);
        ours += 1;
    }
    let Some(asked) = asked.get_mut(..ours) else { return FAIL };
    if let [a, b] = asked {
        if a.id == b.id {
            b.id ^= 1;
        }
    }
    let mut socks = [-1isize; 3];
    let begun = now();
    let mut until = begun + conf.timeout as i64 * 1000;
    let (mut sent, all) = (0, servers.len() * conf.attempts as usize);
    let mut next = begun;
    // for each server, how many of its questions may still be answered
    let mut hope = [0i32; 3];
    let mut m = [0u8; 1500];
    while asked.iter().any(|a| a.said.is_none()) {
        let t = now();
        let hopeless = hope.iter().all(|h| *h <= 0);
        if t >= until || (sent == all && hopeless) {
            break;
        }
        if sent < all && (t >= next || hopeless) {
            let i = sent % servers.len().max(1);
            sent += 1;
            next = t + if sent < servers.len() { 300 } else { 1000 };
            let (Some(to), Some(s), Some(h)) = (servers.get(i), socks.get_mut(i), hope.get_mut(i)) else { break };
            if *s < 0 {
                let new = k!(41, if to.six { INET6 } else { INET }, DGRAM | 0o2000000 | 0o4000, 0);
                let (w, len) = sockaddr(to, 53);
                if new >= 0 && k!(42, new, w.as_ptr(), len) < 0 {
                    k!(3, new);
                } else {
                    *s = new;
                }
            }
            if *s >= 0 {
                for a in asked.iter().filter(|a| a.said.is_none()) {
                    let mut q = [0u8; 272];
                    let n = question(a.id, name, a.kind, &mut q);
                    if k!(44, *s, q.as_ptr(), n, 0x4000, 0, 0) > 0 {
                        *h += 1;
                    } else {
                        *h = 0;
                    }
                }
            }
            continue;
        }
        let mut p = [[-1i32, 1]; 3];
        for (p, s) in p.iter_mut().zip(&socks) {
            p[0] = *s as i32;
        }
        let wait = if sent < all { next.min(until) } else { until } - t;
        k!(7, p.as_mut_ptr(), 3, wait.max(1));
        for (i, (s, h)) in socks.iter().zip(&mut hope).enumerate().filter(|(_, (s, _))| **s >= 0) {
            // so many at a time: a server that never stops talking does not keep us past `until`
            for _ in 0..64 {
                let r = k!(45, *s, m.as_mut_ptr(), m.len(), 0, 0, 0);
                if r == -4 {
                    continue;
                }
                if r == -11 {
                    break;
                }
                if r < 0 {
                    // ICMP: nobody answers there
                    *h = 0;
                    break;
                }
                let got = m.get(..r as usize).unwrap_or(&[]);
                let mut none = false;
                for a in asked.iter_mut().filter(|a| a.said.is_none()) {
                    let said = match answer(got, a.id, name, a.kind, out) {
                        Said::NotOurs => continue,
                        Said::Cut => match servers.get(i) {
                            Some(to) => by_tcp(to, name, a, until, out),
                            None => Said::Failed,
                        },
                        said => said,
                    };
                    match said {
                        Said::Yes | Said::NoName => (a.said, none) = (Some(said), said == Said::NoName),
                        _ => *h -= 1,
                    }
                    break;
                }
                // there is no such name, of whatever kind (RFC 8020)
                if none {
                    asked.iter_mut().filter(|a| a.said.is_none()).for_each(|a| a.said = Some(Said::NoName));
                }
            }
        }
        // One kind is there: the other gets a second more, not ten, for some boxes in homes never answer AAAA at all.
        if out.n > 0 {
            until = until.min(now() + 1000);
        }
    }
    for s in socks {
        if s >= 0 {
            k!(3, s);
        }
    }
    if out.n > 0 {
        0
    } else if asked.iter().any(|a| a.said == Some(Said::NoName)) {
        NONAME
    } else if asked.iter().any(|a| a.said.is_none()) {
        AGAIN
    } else {
        NODATA
    }
}

/// hosts, then DNS under the names of the search list.
unsafe fn look(name: &[u8], kinds: &[u16], out: &mut List) -> c_int {
    let mut line = [0u8; 1024];
    let wanted = |a: &Addr| kinds.contains(if a.six { &AAAA } else { &A });
    let mut there = false;
    if let Some(mut f) = Lines::of(c"/etc/hosts".as_ptr()) {
        while let Some(l) = f.next(&mut line) {
            if let Some(a) = hosts(l, name, &card) {
                there = true;
                if wanted(&a) {
                    out.push(a);
                }
            }
        }
    }
    if out.n == 0 && localhost(name) {
        for a in [Addr::v4([127, 0, 0, 1]), Addr::v6([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])] {
            if wanted(&a) {
                out.push(a);
            }
        }
    }
    if out.n > 0 {
        return 0;
    }
    if there {
        return NODATA;
    }
    let mut conf = Conf::NEW;
    if let Some(mut f) = Lines::of(c"/etc/resolv.conf".as_ptr()) {
        while let Some(l) = f.next(&mut line) {
            conf.line(l, &card);
        }
    }
    if conf.n == 0 {
        conf.servers[0] = Addr::v4([127, 0, 0, 1]);
        conf.n = 1;
    }
    let ends = name.last() == Some(&b'.');
    let dots = name.iter().filter(|c| **c == b'.').count();
    let first = ends || dots >= conf.ndots as usize;
    let mut worst = NONAME;
    // As it stands first when it has dots enough, else after the search list; the first name that is there ends it.
    for step in 0..2 {
        if (step == 0) == first {
            if let Some(n) = Name::of(name, b"") {
                match dns(&conf, &n, kinds, out) {
                    NONAME => {}
                    r @ (0 | FAIL | AGAIN) => return r,
                    r => worst = r,
                }
            }
        } else if !ends {
            for d in conf.search() {
                if let Some(n) = Name::of(name, d) {
                    match dns(&conf, &n, kinds, out) {
                        NONAME => {}
                        r @ (0 | FAIL | AGAIN) => return r,
                        r => worst = r,
                    }
                }
            }
        }
    }
    worst
}

/// The address we would come from: a UDP socket is connected, which sends nothing, and says it.
unsafe fn from(to: &Addr) -> Option<Addr> {
    let s = k!(41, if to.six { INET6 } else { INET }, DGRAM | 0o2000000, 0);
    if s < 0 {
        return None;
    }
    let (w, len) = sockaddr(to, 53);
    let (mut o, mut n) = ([0u8; 28], 28u32);
    let good = k!(42, s, w.as_ptr(), len) == 0 && k!(51, s, o.as_mut_ptr(), &mut n as *mut u32) == 0;
    k!(3, s);
    if !good {
        return None;
    }
    if to.six {
        let mut b = [0u8; 16];
        for (p, c) in b.iter_mut().zip(o.iter().skip(8)) {
            *p = *c;
        }
        Some(Addr::v6(b))
    } else {
        Some(Addr::v4([o[4], o[5], o[6], o[7]]))
    }
}
/// RFC 6724 6. At most 48: put in one by one, those alike staying as they came.
unsafe fn sort(l: &mut List) {
    let mut o = [(Addr::NONE, None); 48];
    let mut n = 0;
    for a in l.all() {
        let new = (*a, from(a));
        let at = o.iter().take(n).position(|x| before(&new, x)).unwrap_or(n);
        n += 1;
        let mut carried = new;
        for p in o.iter_mut().take(n).skip(at) {
            carried = core::mem::replace(p, carried);
        }
    }
    for (p, x) in l.a.iter_mut().zip(o.iter().take(n)) {
        *p = x.0;
    }
}

#[no_mangle]
pub unsafe extern "C" fn getaddrinfo(node: S, service: S, hints: *const Info, out: *mut *mut Info) -> c_int {
    *out = null_mut();
    let (flags, family, socktype, protocol) = if hints.is_null() { (0, 0, 0, 0) } else { ((*hints).flags, (*hints).family, (*hints).socktype, (*hints).protocol) };
    if node.is_null() && service.is_null() {
        return NONAME;
    }
    let both = [A, AAAA];
    let kinds: &[u16] = match family {
        0 => &both,
        INET => &[A],
        INET6 => &[AAAA],
        _ => return FAMILY,
    };
    // the kinds of socket each address is given for, with their protocols
    let socks: &[(c_int, c_int)] = match (socktype, protocol) {
        (0, 0) => &[(STREAM, 6), (DGRAM, 17)],
        (0 | STREAM, 6) | (STREAM, 0) => &[(STREAM, 6)],
        (0 | DGRAM, 17) | (DGRAM, 0) => &[(DGRAM, 17)],
        (3, p) => &[(3, p)],
        _ => return SOCKTYPE,
    };
    let bytes = |s: S| core::slice::from_raw_parts(s as *const u8, crate::mem::strlen(s as _));
    // a port by its number; no list of names is kept
    let mut port = 0u32;
    if !service.is_null() {
        let s = bytes(service);
        for &c in s {
            match (c as char).to_digit(10) {
                Some(d) if port <= 65535 => port = port * 10 + d,
                _ => return SERVICE,
            }
        }
        if s.is_empty() || port > 65535 {
            return SERVICE;
        }
    }
    let mut l = List::NEW;
    if node.is_null() {
        // every address of ours to listen on, or this machine to call
        for k in kinds {
            l.push(match (*k == AAAA, flags & PASSIVE != 0) {
                (false, true) => Addr::v4([0; 4]),
                (false, false) => Addr::v4([127, 0, 0, 1]),
                (true, true) => Addr::v6([0; 16]),
                (true, false) => Addr::v6([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
            });
        }
    } else if let Some(a) = number(bytes(node), &card) {
        if a.six == (family == INET6) || family == 0 {
            l.push(a);
        } else if !a.six && flags & V4MAPPED != 0 {
            l.push(Addr::v6(a.b));
        } else {
            return NODATA;
        }
    } else if flags & NUMERICHOST != 0 {
        return NONAME;
    } else {
        let name = bytes(node);
        // nothing longer is a name of DNS, nor is an empty one
        if name.is_empty() || name.len() > 254 {
            return NONAME;
        }
        let mut r = look(name, kinds, &mut l);
        if l.n == 0 && r != AGAIN && family == INET6 && flags & V4MAPPED != 0 {
            r = look(name, &[A], &mut l);
            for a in l.a.iter_mut().take(l.n) {
                a.six = true;
            }
        }
        if l.n == 0 {
            return r;
        }
    }
    if l.n > 1 && (!node.is_null() || flags & PASSIVE == 0) {
        sort(&mut l);
    }
    let (mut first, mut last): (*mut Info, *mut Info) = (null_mut(), null_mut());
    for a in l.all() {
        for &(socktype, protocol) in socks {
            // the first alone has the name, behind it
            let canon = if first.is_null() && flags & CANONNAME != 0 && !node.is_null() { bytes(node) } else { &[] };
            let p = malloc(size_of::<Info>() + canon.len() + 1) as *mut Info;
            if p.is_null() {
                freeaddrinfo(first);
                return MEMORY;
            }
            let (room, len) = sockaddr(a, port as u16);
            let family = if a.six { INET6 } else { INET };
            p.write(Info { flags: 0, family, socktype, protocol, len: len as c_uint, addr: null_mut(), canon: null_mut(), next: null_mut(), room });
            (*p).addr = &raw mut (*p).room as P;
            if !canon.is_empty() {
                let c = p.add(1) as *mut u8;
                core::ptr::copy_nonoverlapping(canon.as_ptr(), c, canon.len());
                c.add(canon.len()).write(0);
                (*p).canon = c as *mut c_char;
            }
            if first.is_null() {
                first = p;
            } else {
                (*last).next = p;
            }
            last = p;
        }
    }
    *out = first;
    0
}

#[no_mangle]
pub unsafe extern "C" fn freeaddrinfo(mut p: *mut Info) {
    while !p.is_null() {
        let next = (*p).next;
        free(p as P);
        p = next;
    }
}

/// The words of musl's programs, so that what people read stays as it was.
#[no_mangle]
pub unsafe extern "C" fn gai_strerror(n: c_int) -> S {
    match n {
        -1 => c"Invalid flags",
        NONAME => c"Name does not resolve",
        AGAIN => c"Try again",
        FAIL => c"Non-recoverable error",
        NODATA => c"Name has no usable address",
        FAMILY => c"Unrecognized address family or invalid length",
        SOCKTYPE => c"Unrecognized socket type",
        SERVICE => c"Unrecognized service",
        MEMORY => c"Out of memory",
        -11 => c"System error",
        -12 => c"Overflow",
        _ => c"Unknown error",
    }
    .as_ptr()
}
