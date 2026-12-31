//! The part of asking for a name that needs no kernel: an address written in numbers, a line of hosts(5) and of resolv.conf(5), the question
//! and the answer of DNS, and which address to try first. No memory is asked for and nothing here can panic: every byte comes from others.
//!
//! RFC 1035 4.1 and 4.1.4 (message, compression), RFC 1034 3.6.2 (aliases), RFC 3596 2 (AAAA), RFC 5452 9 (what an answer must agree
//! in), RFC 6724 2.1, 3 and 6 (order), RFC 6761 6.3 (localhost), POSIX inet_addr() (the numbers of IPv4), RFC 4007 11 (`%` and the card).
//! Tried on every system by tests/names.rs, which takes this file in as it stands.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Addr {
    pub six: bool,
    /// An IPv4 address stands in the last four, as `::ffff:a.b.c.d`.
    pub b: [u8; 16],
    /// The number of the card, for an address that means something on one link only.
    pub scope: u32,
}
impl Addr {
    pub const NONE: Addr = Addr { six: false, b: [0; 16], scope: 0 };
    pub fn v4(a: [u8; 4]) -> Addr {
        Addr { six: false, b: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, a[0], a[1], a[2], a[3]], scope: 0 }
    }
    pub fn v6(b: [u8; 16]) -> Addr {
        Addr { six: true, b, scope: 0 }
    }
    pub fn four(&self) -> [u8; 4] {
        [self.b[12], self.b[13], self.b[14], self.b[15]]
    }
}

/// What was found, in the order it came; more than fits is left out.
pub struct List {
    pub a: [Addr; 48],
    pub n: usize,
}
impl List {
    pub const NEW: List = List { a: [Addr::NONE; 48], n: 0 };
    pub fn push(&mut self, x: Addr) {
        if self.all().contains(&x) {
            return;
        }
        if let Some(p) = self.a.get_mut(self.n) {
            *p = x;
            self.n += 1;
        }
    }
    pub fn all(&self) -> &[Addr] {
        self.a.get(..self.n).unwrap_or(&[])
    }
}

// ---- numbers

/// `1.2.3.4`, and inet_addr()'s shorter ones: `127.1`, `0x7f.1`, `017700000001`. The whole of `s`, or nothing.
pub fn four(s: &[u8]) -> Option<Addr> {
    let mut part = [0u32; 4];
    let mut n = 0;
    for w in s.split(|&c| c == b'.') {
        let (base, digits) = match w {
            [b'0', b'x' | b'X', rest @ ..] => (16, rest),
            [b'0', rest @ ..] if !rest.is_empty() => (8, rest),
            _ => (10, w),
        };
        if digits.is_empty() {
            return None;
        }
        let mut v = 0u32;
        for &c in digits {
            v = v.checked_mul(base)?.checked_add((c as char).to_digit(base)?)?;
        }
        *part.get_mut(n)? = v;
        n += 1;
    }
    // the last fills all that is left
    let (lead, last) = (part.get(..n.checked_sub(1)?)?, *part.get(n - 1)?);
    if lead.iter().any(|&p| p > 255) || (last as u64) >> (8 * (5 - n)) != 0 {
        return None;
    }
    let mut v = last;
    for (i, p) in lead.iter().enumerate() {
        v |= p << (24 - 8 * i as u32);
    }
    Some(Addr::v4(v.to_be_bytes()))
}

/// RFC 4291 2.2: eight groups, one `::`, an IPv4 address at the end.
pub fn six(s: &[u8]) -> Option<Addr> {
    let mut out = [0u8; 16];
    let (mut at, mut gap) = (0usize, None);
    let mut rest = s;
    if let [b':', b':', r @ ..] = rest {
        gap = Some(0);
        rest = r;
    }
    while !rest.is_empty() {
        let end = rest.iter().position(|&c| c == b':').unwrap_or(rest.len());
        let (w, after) = rest.split_at_checked(end)?;
        // (not `contains`: core's memchr is a function of its own, and nothing of core's is linked)
        if w.iter().any(|&c| c == b'.') {
            if !after.is_empty() || w.split(|&c| c == b'.').count() != 4 {
                return None;
            }
            // here only the plain form: no 0x, no leading nought
            if w.split(|&c| c == b'.').any(|p| p.len() > 1 && p.first() == Some(&b'0')) {
                return None;
            }
            out.get_mut(at..at + 4)?.copy_from_slice(&four(w)?.four());
            at += 4;
            break;
        }
        if w.is_empty() || w.len() > 4 {
            return None;
        }
        let mut v = 0u16;
        for &c in w {
            v = v << 4 | (c as char).to_digit(16)? as u16;
        }
        out.get_mut(at..at + 2)?.copy_from_slice(&v.to_be_bytes());
        at += 2;
        rest = match after {
            [] => after,
            [b':', b':', r @ ..] if gap.is_none() => {
                gap = Some(at);
                r
            }
            [b':', r @ ..] if !r.is_empty() && r.first() != Some(&b':') => r,
            _ => return None,
        };
    }
    match gap {
        None if at == 16 => {}
        Some(g) if at < 16 => {
            // what stands after `::` goes to the end
            let moved = at - g;
            for i in 1..=moved {
                let v = *out.get(at - i)?;
                *out.get_mut(at - i)? = 0;
                *out.get_mut(16 - i)? = v;
            }
        }
        _ => return None,
    }
    Some(Addr::v6(out))
}

/// Either; `%` and a card after an IPv6 one, whose number `card` knows (0: there is none).
pub fn number(s: &[u8], card: &dyn Fn(&[u8]) -> u32) -> Option<Addr> {
    let Some(p) = s.iter().position(|&c| c == b'%') else { return four(s).or_else(|| six(s)) };
    let mut a = six(s.get(..p)?)?;
    let c = s.get(p + 1..)?;
    let mut v = Some(0u32);
    for &d in c {
        v = v.and_then(|v| v.checked_mul(10)?.checked_add((d as char).to_digit(10)?));
    }
    a.scope = match v {
        Some(v) if !c.is_empty() => v,
        _ => card(c),
    };
    (a.scope != 0).then_some(a)
}

// ---- the two files

fn words(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|c| matches!(c, b' ' | b'\t' | b'\r' | 0x0b | 0x0c)).filter(|w| !w.is_empty())
}
fn bare(name: &[u8]) -> &[u8] {
    match name {
        [r @ .., b'.'] => r,
        _ => name,
    }
}
fn same(a: &[u8], b: &[u8]) -> bool {
    bare(a).eq_ignore_ascii_case(bare(b))
}
/// The address of a line of /etc/hosts that has this name.
pub fn hosts(line: &[u8], name: &[u8], card: &dyn Fn(&[u8]) -> u32) -> Option<Addr> {
    let mut w = words(line.split(|&c| c == b'#').next()?);
    let a = w.next()?;
    if w.any(|n| same(n, name)) {
        number(a, card)
    } else {
        None
    }
}
/// `localhost` and every name under it are this machine and are asked of nobody (RFC 6761 6.3).
pub fn localhost(name: &[u8]) -> bool {
    let n = bare(name);
    n.len().checked_sub(9).and_then(|p| n.split_at_checked(p)).is_some_and(|(a, b)| b.eq_ignore_ascii_case(b"localhost") && (a.is_empty() || a.ends_with(b".")))
}

pub struct Conf {
    pub servers: [Addr; 3],
    pub n: usize,
    search: [u8; 1024],
    search_n: usize,
    pub ndots: u32,
    pub timeout: u32,
    pub attempts: u32,
}
impl Conf {
    pub const NEW: Conf = Conf { servers: [Addr::NONE; 3], n: 0, search: [0; 1024], search_n: 0, ndots: 1, timeout: 5, attempts: 2 };
    /// One line of /etc/resolv.conf. The last `search` or `domain` counts.
    pub fn line(&mut self, line: &[u8], card: &dyn Fn(&[u8]) -> u32) {
        if matches!(line.first(), Some(b'#' | b';')) {
            return;
        }
        let mut w = words(line);
        match w.next() {
            Some(b"nameserver") => {
                if let Some(a) = w.next().and_then(|a| number(a, card)) {
                    if let Some(p) = self.servers.get_mut(self.n) {
                        *p = a;
                        self.n += 1;
                    }
                }
            }
            Some(b"search" | b"domain") => {
                self.search_n = 0;
                for d in w.take(6) {
                    let end = self.search_n + d.len() + 1;
                    let Some(p) = self.search.get_mut(self.search_n..end) else { break };
                    if let Some((l, p)) = p.split_last_mut() {
                        for (p, d) in p.iter_mut().zip(d) {
                            *p = *d;
                        }
                        *l = b' ';
                    }
                    self.search_n = end;
                }
            }
            Some(b"options") => {
                for o in w {
                    let Some(c) = o.iter().position(|&c| c == b':') else { continue };
                    let mut v = Some(0u32);
                    for &d in o.get(c + 1..).unwrap_or(&[]) {
                        v = v.and_then(|v| Some(v.saturating_mul(10).saturating_add((d as char).to_digit(10)?)));
                    }
                    match (o.get(..c), v) {
                        (Some(b"ndots"), Some(v)) => self.ndots = v.min(15),
                        (Some(b"timeout"), Some(v)) => self.timeout = v.clamp(1, 30),
                        (Some(b"attempts"), Some(v)) => self.attempts = v.clamp(1, 5),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    pub fn search(&self) -> impl Iterator<Item = &[u8]> {
        words(self.search.get(..self.search_n).unwrap_or(&[]))
    }
}

// ---- DNS

/// A name as it goes over the wire (a length before each label), in small letters: a dot inside a label is no end of one.
#[derive(Clone, Copy)]
pub struct Name {
    b: [u8; 255],
    n: usize,
}
impl Name {
    const EMPTY: Name = Name { b: [0; 255], n: 0 };
    pub fn wire(&self) -> &[u8] {
        self.b.get(..self.n).unwrap_or(&[])
    }
    fn label(&mut self, l: &[u8]) -> Option<()> {
        let p = self.b.get_mut(self.n..self.n + 1 + l.len())?;
        let (first, p) = p.split_first_mut()?;
        *first = l.len() as u8;
        for (p, c) in p.iter_mut().zip(l) {
            *p = c.to_ascii_lowercase();
        }
        self.n += 1 + l.len();
        Some(())
    }
    /// `name`, and `under` it when there is one. None: it can be no name of DNS (RFC 1035 2.3.4: 63 a label, 255 in all).
    pub fn of(name: &[u8], under: &[u8]) -> Option<Name> {
        let mut o = Name::EMPTY;
        for part in [bare(name), bare(under)] {
            if part.is_empty() {
                continue;
            }
            for l in part.split(|&c| c == b'.') {
                if l.is_empty() || l.len() > 63 {
                    return None;
                }
                o.label(l)?;
            }
        }
        if o.n == 0 {
            return None;
        }
        o.label(&[])?;
        Some(o)
    }
    /// The name at `at` of a message, and where what follows it begins. A pointer leads only back, before all that was read of the name,
    /// so there is no going round.
    fn read(m: &[u8], at: usize) -> Option<(Name, usize)> {
        let mut o = Name::EMPTY;
        let (mut p, mut first, mut end) = (at, at, None);
        loop {
            let l = *m.get(p)? as usize;
            match l >> 6 {
                0 => {
                    o.label(m.get(p + 1..p + 1 + l)?)?;
                    p += 1 + l;
                    if l == 0 {
                        return Some((o, end.unwrap_or(p)));
                    }
                }
                3 => {
                    let to = (l & 63) << 8 | *m.get(p + 1)? as usize;
                    if to >= first {
                        return None;
                    }
                    end = end.or(Some(p + 2));
                    first = to;
                    p = to;
                }
                _ => return None,
            }
        }
    }
}

pub const A: u16 = 1;
const CNAME: u16 = 5;
pub const AAAA: u16 = 28;

/// The question, recursion asked for. Its length; 0 never: 12 + 255 + 4 fit.
pub fn question(id: u16, name: &Name, kind: u16, out: &mut [u8; 272]) -> usize {
    let [a, b] = id.to_be_bytes();
    let [k, l] = kind.to_be_bytes();
    let (head, tail) = ([a, b, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0], [k, l, 0, 1]);
    let all = head.iter().chain(name.wire()).chain(&tail);
    let mut n = 0;
    for (p, c) in out.iter_mut().zip(all) {
        *p = *c;
        n += 1;
    }
    n
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Said {
    /// Another's answer, or to another question: as if it had not come.
    NotOurs,
    /// The addresses were put on the list; there may be none (the name is there, but not with this kind).
    Yes,
    /// There is no such name.
    NoName,
    /// Too long for UDP: ask again by TCP.
    Cut,
    /// The server cannot, or its answer is broken: ask another.
    Failed,
}

fn two(m: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*m.get(at)?, *m.get(at + 1)?]))
}

/// The answer `m` to our question.
pub fn answer(m: &[u8], id: u16, name: &Name, kind: u16, out: &mut List) -> Said {
    // RFC 5452 9.1: id and question; who sent it and to which port, the socket has seen to.
    let (Some(i), Some(flags), Some(1), Some(count)) = (two(m, 0), two(m, 2), two(m, 4), two(m, 6)) else { return Said::NotOurs };
    let Some((q, at)) = Name::read(m, 12) else { return Said::NotOurs };
    if i != id || flags >> 15 != 1 || q.wire() != name.wire() || two(m, at) != Some(kind) || two(m, at + 2) != Some(1) {
        return Said::NotOurs;
    }
    if flags & 0x0200 != 0 {
        return Said::Cut;
    }
    match flags & 0x780f {
        0 => {}
        3 => return Said::NoName,
        _ => return Said::Failed,
    }
    read_answers(m, at + 4, count, q, kind, out).unwrap_or(Said::Failed)
}
fn read_answers(m: &[u8], start: usize, count: u16, name: Name, kind: u16, out: &mut List) -> Option<Said> {
    let mut want = name;
    // Each round either follows one alias or takes the addresses of the name it ended at. Records of other names are not looked at:
    // nobody asked for them.
    for _ in 0..=16 {
        let mut at = start;
        let mut alias = None;
        let mut found = 0;
        for _ in 0..count {
            let (owner, p) = Name::read(m, at)?;
            let (k, class, len) = (two(m, p)?, two(m, p + 2)?, two(m, p + 8)? as usize);
            let data = m.get(p + 10..p + 10 + len)?;
            at = p + 10 + len;
            if class != 1 || owner.wire() != want.wire() {
                continue;
            }
            match (k, data) {
                (CNAME, _) => {
                    let (to, end) = Name::read(m, p + 10)?;
                    if end != at {
                        return None;
                    }
                    alias = Some(to);
                }
                (A, &[a, b, c, d]) if kind == A => {
                    out.push(Addr::v4([a, b, c, d]));
                    found += 1;
                }
                (AAAA, d) if kind == AAAA => {
                    let mut b = [0; 16];
                    if d.len() != 16 {
                        return None;
                    }
                    for (p, c) in b.iter_mut().zip(d) {
                        *p = *c;
                    }
                    out.push(Addr::v6(b));
                    found += 1;
                }
                (A, _) if kind == A => return None,
                _ => {}
            }
        }
        match alias {
            Some(to) if found == 0 => want = to,
            _ => return Some(Said::Yes),
        }
    }
    None
}

// ---- RFC 6724

/// Section 2.1's table: (precedence, label).
pub fn policy(b: &[u8; 16]) -> (u8, u8) {
    let zero = |n: usize| b.iter().take(n).all(|&c| c == 0);
    match b {
        _ if zero(15) && b[15] == 1 => (50, 0),
        [_, _, _, _, _, _, _, _, _, _, 0xff, 0xff, ..] if zero(10) => (35, 4),
        _ if zero(12) => (1, 3),
        [0x20, 0x02, ..] => (30, 2),
        [0x20, 0x01, 0, 0, ..] => (5, 5),
        [0xfc | 0xfd, ..] => (3, 13),
        [0xfe, c, ..] if c & 0xc0 == 0xc0 => (1, 11),
        [0x3f, 0xfe, ..] => (1, 12),
        _ => (40, 1),
    }
}
/// Section 3.1 and 3.2: 2 of a link, 5 of a site, 14 of the world.
pub fn scope(a: &Addr) -> u8 {
    match (a.six, &a.b) {
        (false, [.., 127, _, _, _] | [.., 169, 254, _, _]) => 2,
        (false, _) => 14,
        (_, [0xff, c, ..]) => c & 15,
        (_, [0xfe, c, ..]) if c & 0xc0 == 0x80 => 2,
        (_, [0xfe, c, ..]) if c & 0xc0 == 0xc0 => 5,
        (_, b) if b.iter().take(15).all(|&c| c == 0) && b[15] == 1 => 2,
        _ => 14,
    }
}
/// How far source and destination are alike, in bits: the network's half only (section 2.2: not the interface's).
fn alike(a: &[u8; 16], b: &[u8; 16]) -> u32 {
    let (a, b) = (u128::from_be_bytes(*a), u128::from_be_bytes(*b));
    (a ^ b).leading_zeros().min(64)
}
/// True when `a` is to be tried before `b`, each with the address we would come from (None: there is no way there). Section 6, but for
/// rules 3, 4 and 7, of which a socket does not tell (an address on its way out is not chosen by the kernel when there is another). Rule 9
/// for IPv6 alone, as it allows: servers turn IPv4 addresses round so that not all go to one.
pub fn before(a: &(Addr, Option<Addr>), b: &(Addr, Option<Addr>)) -> bool {
    let rank = |x: &(Addr, Option<Addr>)| {
        let (d, s) = (&x.0, x.1.as_ref());
        let ((precedence, label), far) = (policy(&d.b), scope(d));
        let near = s.is_some_and(|s| scope(s) == far);
        let kin = s.is_some_and(|s| policy(&s.b).1 == label);
        (s.is_some(), near, kin, precedence, core::cmp::Reverse(far))
    };
    match rank(a).cmp(&rank(b)) {
        core::cmp::Ordering::Equal if a.0.six && b.0.six => {
            let n = |x: &(Addr, Option<Addr>)| x.1.as_ref().map_or(0, |s| alike(&s.b, &x.0.b));
            n(a) > n(b)
        }
        o => o.is_gt(),
    }
}
