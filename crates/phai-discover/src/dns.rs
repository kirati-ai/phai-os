//! DNS messages (RFC 1035 4.1), with mDNS's two uses of the class's top bit (RFC 6762 5.4 and
//! 10.2). Names are read with compression pointers (4.1.4) and written without them, which every
//! reader accepts.

use std::net::{Ipv4Addr, Ipv6Addr};

pub const TYPE_A: u16 = 1;
/// RFC 1035 3.3.1: the canonical name of an alias.
pub const TYPE_CNAME: u16 = 5;
pub const TYPE_PTR: u16 = 12;
/// RFC 1035 3.3.9: where a domain's mail goes.
pub const TYPE_MX: u16 = 15;
pub const TYPE_TXT: u16 = 16;
pub const TYPE_AAAA: u16 = 28;
pub const TYPE_SRV: u16 = 33;
pub const TYPE_ANY: u16 = 255;
pub const CLASS_IN: u16 = 1;

/// A domain name as its labels, compared without regard to ASCII case (RFC 1035 2.3.3).
#[derive(Debug, Clone, Eq)]
pub struct Name(pub Vec<String>);

impl Name {
    /// `a.b.local` (a trailing dot is allowed). Labels may hold any UTF-8 but a dot (RFC 6763 4.3
    /// instance names); each is at most 63 bytes.
    pub fn new(text: &str) -> Name {
        Name(text.trim_end_matches('.').split('.').filter(|l| !l.is_empty()).map(str::to_string).collect())
    }

    /// `instance` as one label, then `rest`'s labels (an instance name may hold dots, RFC 6763 4.3).
    pub fn with_instance(instance: &str, rest: &Name) -> Name {
        let mut labels = vec![instance.to_string()];
        labels.extend(rest.0.iter().cloned());
        Name(labels)
    }

    pub fn to_text(&self) -> String {
        self.0.join(".")
    }

    fn write(&self, out: &mut Vec<u8>) {
        for l in &self.0 {
            let b = l.as_bytes();
            let n = b.len().min(63);
            out.push(n as u8);
            out.extend_from_slice(&b[..n]);
        }
        out.push(0);
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Name) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| a.eq_ignore_ascii_case(b))
    }
}

/// A question (4.1.2). `unicast` is mDNS's QU bit (RFC 6762 5.4).
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub name: Name,
    pub qtype: u16,
    pub unicast: bool,
}

/// What a record holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    A(Ipv4Addr),
    /// RFC 3596 2.2: an IPv6 address.
    Aaaa(Ipv6Addr),
    Ptr(Name),
    /// RFC 1035 3.3.1: the name this one is an alias of.
    Cname(Name),
    /// RFC 2782.
    Srv { priority: u16, weight: u16, port: u16, target: Name },
    /// RFC 1035 3.3.14: strings of at most 255 bytes each.
    Txt(Vec<Vec<u8>>),
    /// RFC 1035 3.3.9: the lower preference is tried first.
    Mx { preference: u16, exchange: Name },
    Other(u16, Vec<u8>),
}

impl Data {
    pub fn rtype(&self) -> u16 {
        match self {
            Data::A(_) => TYPE_A,
            Data::Aaaa(_) => TYPE_AAAA,
            Data::Ptr(_) => TYPE_PTR,
            Data::Cname(_) => TYPE_CNAME,
            Data::Srv { .. } => TYPE_SRV,
            Data::Txt(_) => TYPE_TXT,
            Data::Mx { .. } => TYPE_MX,
            Data::Other(t, _) => *t,
        }
    }
}

/// A resource record (4.1.3). `flush` is mDNS's cache-flush bit (RFC 6762 10.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub name: Name,
    pub flush: bool,
    pub ttl: u32,
    pub data: Data,
}

/// A message: the header's id and flags, then its four sections.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Message {
    pub id: u16,
    pub flags: u16,
    pub questions: Vec<Question>,
    pub answers: Vec<Record>,
    pub authority: Vec<Record>,
    pub additional: Vec<Record>,
}

/// The QR bit: the message is a response.
pub const FLAG_RESPONSE: u16 = 0x8000;
/// The AA bit, which every mDNS response sets (RFC 6762 18.4).
pub const FLAG_AUTHORITATIVE: u16 = 0x0400;

impl Message {
    pub fn is_response(&self) -> bool {
        self.flags & FLAG_RESPONSE != 0
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(512);
        for v in [self.id, self.flags, self.questions.len() as u16, self.answers.len() as u16, self.authority.len() as u16, self.additional.len() as u16] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        for q in &self.questions {
            q.name.write(&mut out);
            out.extend_from_slice(&q.qtype.to_be_bytes());
            out.extend_from_slice(&(CLASS_IN | if q.unicast { 0x8000 } else { 0 }).to_be_bytes());
        }
        for r in self.answers.iter().chain(&self.authority).chain(&self.additional) {
            r.name.write(&mut out);
            out.extend_from_slice(&r.data.rtype().to_be_bytes());
            out.extend_from_slice(&(CLASS_IN | if r.flush { 0x8000 } else { 0 }).to_be_bytes());
            out.extend_from_slice(&r.ttl.to_be_bytes());
            let mut rdata = Vec::new();
            match &r.data {
                Data::A(ip) => rdata.extend_from_slice(&ip.octets()),
                Data::Aaaa(ip) => rdata.extend_from_slice(&ip.octets()),
                Data::Ptr(n) | Data::Cname(n) => n.write(&mut rdata),
                Data::Srv { priority, weight, port, target } => {
                    for v in [priority, weight, port] {
                        rdata.extend_from_slice(&v.to_be_bytes());
                    }
                    target.write(&mut rdata);
                }
                Data::Txt(strings) => {
                    for s in strings {
                        let n = s.len().min(255);
                        rdata.push(n as u8);
                        rdata.extend_from_slice(&s[..n]);
                    }
                    if strings.is_empty() {
                        rdata.push(0); // RFC 6763 6.1: an empty TXT is one empty string
                    }
                }
                Data::Mx { preference, exchange } => {
                    rdata.extend_from_slice(&preference.to_be_bytes());
                    exchange.write(&mut rdata);
                }
                Data::Other(_, b) => rdata.extend_from_slice(b),
            }
            out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
            out.extend_from_slice(&rdata);
        }
        out
    }
}

/// Why a message could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadMessage(pub &'static str);

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8, BadMessage> {
        let v = *self.b.get(self.at).ok_or(BadMessage("short"))?;
        self.at += 1;
        Ok(v)
    }

    fn u16(&mut self) -> Result<u16, BadMessage> {
        Ok(u16::from_be_bytes([self.u8()?, self.u8()?]))
    }

    fn u32(&mut self) -> Result<u32, BadMessage> {
        Ok(u32::from_be_bytes([self.u8()?, self.u8()?, self.u8()?, self.u8()?]))
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], BadMessage> {
        let s = self.b.get(self.at..self.at + n).ok_or(BadMessage("short"))?;
        self.at += n;
        Ok(s)
    }

    /// A name at the reader's place, following pointers (4.1.4); a pointer must go backwards, so
    /// a loop cannot happen, and the whole name is at most 255 bytes.
    fn name(&mut self) -> Result<Name, BadMessage> {
        let mut labels = Vec::new();
        let mut at = self.at;
        let mut jumped = false;
        let mut total = 0;
        loop {
            let len = *self.b.get(at).ok_or(BadMessage("short name"))? as usize;
            match len & 0xC0 {
                0x00 => {
                    if len == 0 {
                        at += 1;
                        break;
                    }
                    let l = self.b.get(at + 1..at + 1 + len).ok_or(BadMessage("short label"))?;
                    total += len + 1;
                    if total > 255 {
                        return Err(BadMessage("a name over 255 bytes"));
                    }
                    labels.push(String::from_utf8_lossy(l).into_owned());
                    at += 1 + len;
                }
                0xC0 => {
                    let lo = *self.b.get(at + 1).ok_or(BadMessage("short pointer"))? as usize;
                    let to = (len & 0x3F) << 8 | lo;
                    if to >= at {
                        return Err(BadMessage("a pointer that does not go back"));
                    }
                    if !jumped {
                        self.at = at + 2;
                        jumped = true;
                    }
                    at = to;
                }
                _ => return Err(BadMessage("a label type not in RFC 1035")),
            }
        }
        if !jumped {
            self.at = at;
        }
        Ok(Name(labels))
    }

    fn record(&mut self) -> Result<Record, BadMessage> {
        let name = self.name()?;
        let rtype = self.u16()?;
        let class = self.u16()?;
        let ttl = self.u32()?;
        let len = self.u16()? as usize;
        let end = self.at + len;
        if end > self.b.len() {
            return Err(BadMessage("short record"));
        }
        let data = match rtype {
            TYPE_A if len == 4 => {
                let b = self.bytes(4)?;
                Data::A(Ipv4Addr::new(b[0], b[1], b[2], b[3]))
            }
            TYPE_AAAA if len == 16 => {
                let b: [u8; 16] = self.bytes(16)?.try_into().map_err(|_| BadMessage("short record"))?;
                Data::Aaaa(Ipv6Addr::from(b))
            }
            TYPE_PTR => Data::Ptr(self.name()?),
            TYPE_CNAME => Data::Cname(self.name()?),
            TYPE_MX if len >= 3 => Data::Mx { preference: self.u16()?, exchange: self.name()? },
            TYPE_SRV if len >= 7 => Data::Srv { priority: self.u16()?, weight: self.u16()?, port: self.u16()?, target: self.name()? },
            TYPE_TXT => {
                let mut strings = Vec::new();
                while self.at < end {
                    let n = self.u8()? as usize;
                    strings.push(self.bytes(n)?.to_vec());
                }
                Data::Txt(strings)
            }
            _ => Data::Other(rtype, self.bytes(len)?.to_vec()),
        };
        if self.at != end {
            return Err(BadMessage("record data of the wrong length"));
        }
        Ok(Record { name, flush: class & 0x8000 != 0, ttl, data })
    }
}

/// The question of a unicast DNS message (RFC 1035 4.1.2) without reading the rest: its name,
/// type and class as they are (no mDNS bits), and where the question ends. For a server that
/// answers or passes messages on as bytes.
pub fn question(b: &[u8]) -> Result<(Name, u16, u16, usize), BadMessage> {
    let mut r = Reader { b, at: 12 };
    if b.len() < 12 || u16::from_be_bytes([b[4], b[5]]) != 1 {
        return Err(BadMessage("not one question"));
    }
    let name = r.name()?;
    let qtype = r.u16()?;
    let class = r.u16()?;
    Ok((name, qtype, class, r.at))
}

/// Where each record's TTL is in a message, as byte offsets, so the TTLs can be lowered in place
/// (RFC 1035 4.1.3) without writing the message again: a record's data may hold pointers into
/// the message (CNAME, MX, SOA...), which would break if it were re-encoded. The EDNS OPT record
/// (type 41, RFC 6891 6.1.3) is left out: its "TTL" is flags.
pub fn ttl_places(b: &[u8]) -> Result<Vec<usize>, BadMessage> {
    let mut r = Reader { b, at: 0 };
    r.u16()?;
    r.u16()?;
    let q = r.u16()?;
    let n = r.u16()? as usize + r.u16()? as usize + r.u16()? as usize;
    for _ in 0..q {
        r.name()?;
        r.u16()?;
        r.u16()?;
    }
    let mut out = Vec::new();
    for _ in 0..n {
        r.name()?;
        let rtype = r.u16()?;
        r.u16()?;
        if rtype != 41 {
            out.push(r.at);
        }
        r.u32()?;
        let len = r.u16()? as usize;
        r.bytes(len)?;
    }
    Ok(out)
}

/// Reads a message.
pub fn parse(b: &[u8]) -> Result<Message, BadMessage> {
    let mut r = Reader { b, at: 0 };
    let id = r.u16()?;
    let flags = r.u16()?;
    let counts = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
    let mut m = Message { id, flags, ..Message::default() };
    for _ in 0..counts[0] {
        let name = r.name()?;
        let qtype = r.u16()?;
        let class = r.u16()?;
        m.questions.push(Question { name, qtype, unicast: class & 0x8000 != 0 });
    }
    for (count, section) in [(counts[1], 0), (counts[2], 1), (counts[3], 2)] {
        for _ in 0..count {
            let rec = r.record()?;
            match section {
                0 => m.answers.push(rec),
                1 => m.authority.push(rec),
                _ => m.additional.push(rec),
            }
        }
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_as_bytes() {
        // A standard query for phai.local A with the QU bit: header, then 4 p h a i 5 l o c a l 0
        let m = Message { id: 0, flags: 0, questions: vec![Question { name: Name::new("phai.local"), qtype: TYPE_A, unicast: true }], ..Default::default() };
        let b = m.to_bytes();
        assert_eq!(&b[..12], &[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&b[12..], b"\x04phai\x05local\x00\x00\x01\x80\x01");
        assert_eq!(parse(&b).unwrap(), m);
    }

    #[test]
    fn aaaa_as_bytes() {
        // RFC 3596 2.2: type 28, the 16 bytes of the address in network order
        let ip: Ipv6Addr = "2001:db8::1".parse().unwrap();
        let m = Message { answers: vec![Record { name: Name::new("p.local"), flush: true, ttl: 120, data: Data::Aaaa(ip) }], ..Default::default() };
        let b = m.to_bytes();
        let at = 12 + b"plocal ".len();
        assert_eq!(&b[at..at + 10], &[0, 28, 0x80, 1, 0, 0, 0, 120, 0, 16]);
        assert_eq!(&b[at + 10..], &ip.octets());
        assert_eq!(parse(&b).unwrap(), m);
    }

    #[test]
    fn records_round_trip() {
        let m = Message {
            id: 7,
            flags: FLAG_RESPONSE | FLAG_AUTHORITATIVE,
            answers: vec![
                Record { name: Name::new("phai.local"), flush: true, ttl: 120, data: Data::A(Ipv4Addr::new(192, 168, 56, 101)) },
                Record { name: Name::new("phai.local"), flush: true, ttl: 120, data: Data::Aaaa("fe80::a00:27ff:fe4e:66a1".parse().unwrap()) },
                Record { name: Name::new("_phai._tcp.local"), flush: false, ttl: 4500, data: Data::Ptr(Name::with_instance("Phai Server phai", &Name::new("_phai._tcp.local"))) },
            ],
            additional: vec![
                Record { name: Name::new("x._phai._tcp.local"), flush: true, ttl: 120, data: Data::Srv { priority: 0, weight: 0, port: 80, target: Name::new("phai.local") } },
                Record { name: Name::new("x._phai._tcp.local"), flush: true, ttl: 4500, data: Data::Txt(vec![b"path=/phai/".to_vec(), b"v=0.1.0".to_vec()]) },
            ],
            ..Default::default()
        };
        assert_eq!(parse(&m.to_bytes()).unwrap(), m);
    }

    #[test]
    fn compression_pointers() {
        // RFC 1035 4.1.4's example shape: F.ISI.ARPA at 20, FOO.F.ISI.ARPA pointing back to it
        let mut b = vec![0, 1, 0x84, 0, 0, 0, 0, 2, 0, 0, 0, 0];
        b.extend_from_slice(b"\x01F\x03ISI\x04ARPA\x00"); // at 12
        b.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 10, 0, 0, 1]);
        b.extend_from_slice(b"\x03FOO\xC0\x0C"); // FOO + pointer to 12
        b.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 10, 0, 2, 0xC0, 0x0C]);
        let m = parse(&b).unwrap();
        assert_eq!(m.answers[0].name, Name::new("f.isi.arpa"), "case does not matter");
        assert_eq!(m.answers[1].name.to_text(), "FOO.F.ISI.ARPA");
        assert_eq!(m.answers[1].data, Data::Ptr(Name::new("F.ISI.ARPA")));
    }

    #[test]
    fn the_question_and_the_ttls_in_place() {
        // RFC 1035 4.1.4's shape again: an answer whose PTR data points back into the message
        let mut b = vec![0, 1, 0x84, 0, 0, 1, 0, 2, 0, 0, 0, 1];
        b.extend_from_slice(b"\x01F\x03ISI\x04ARPA\x00\x00\x01\x00\x01"); // the question, 12..28
        b.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 10, 0, 0, 1]); // A, TTL at 34
        b.extend_from_slice(b"\x03FOO\xC0\x0C"); // FOO.F.ISI.ARPA
        b.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 20, 0, 2, 0xC0, 0x0C]); // PTR, TTL at 54
        b.extend_from_slice(&[0, 0, 41, 0x10, 0, 0, 0, 0x80, 0, 0, 0]); // EDNS OPT: not a TTL
        let (name, qtype, class, end) = question(&b).unwrap();
        assert_eq!((name.to_text().as_str(), qtype, class, end), ("F.ISI.ARPA", 1, 1, 28));
        assert_eq!(ttl_places(&b).unwrap(), vec![34, 54]);
        assert_eq!(&b[54..58], &[0, 0, 0, 20]);
        // two questions, or none: not one question
        b[5] = 2;
        assert!(question(&b).is_err());
        assert!(ttl_places(&b[..40]).is_err());
    }

    #[test]
    fn bad_messages_are_refused() {
        assert!(parse(&[0; 5]).is_err());
        // a pointer to itself
        let mut b = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        b.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1]);
        assert_eq!(parse(&b), Err(BadMessage("a pointer that does not go back")));
        // a count bigger than what is there
        assert!(parse(&[0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1]).is_err());
        // an A record of five bytes is kept as other data, not misread
        let mut b = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
        b.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 1, 0, 5, 1, 2, 3, 4, 5]);
        assert_eq!(parse(&b).unwrap().answers[0].data, Data::Other(1, vec![1, 2, 3, 4, 5]));
        // and an AAAA of 15 bytes the same way (RFC 3596 2.2: 16 bytes)
        let mut b = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
        b.extend_from_slice(&[0, 28, 0, 1, 0, 0, 0, 1, 0, 15]);
        b.extend_from_slice(&[7; 15]);
        assert_eq!(parse(&b).unwrap().answers[0].data, Data::Other(28, vec![7; 15]));
    }

    #[test]
    fn mail_exchanges() {
        // a response for example.co.th MX: the exchange's name points back into the question
        let mut b = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        for l in ["example", "co", "th"] {
            b.push(l.len() as u8);
            b.extend_from_slice(l.as_bytes());
        }
        b.extend_from_slice(&[0, 0, 15, 0, 1]);
        // answer: name = pointer to 12; MX; IN; ttl 300; rdata: 10, "mx" + pointer to 12
        b.extend_from_slice(&[0xc0, 12, 0, 15, 0, 1, 0, 0, 1, 44, 0, 7, 0, 10, 2, b'm', b'x', 0xc0, 12]);
        let m = parse(&b).unwrap();
        assert_eq!(m.answers[0].data, Data::Mx { preference: 10, exchange: Name::new("mx.example.co.th") });
        let back = parse(&m.to_bytes()).unwrap();
        assert_eq!(back.answers[0].data, m.answers[0].data);
    }

    #[test]
    fn a_cname_whose_name_points_back_into_the_message() {
        // www.example.com CNAME example.com (a pointer to offset 16), then example.com A 192.0.2.1
        let mut b = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
        b.extend_from_slice(b"\x03www\x07example\x03com\x00\x00\x01\x00\x01");
        b.extend_from_slice(&[0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xC0, 16]);
        b.extend_from_slice(&[0xC0, 16, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, 1]);
        let m = parse(&b).unwrap();
        assert_eq!(m.answers[0].data, Data::Cname(Name::new("example.com")));
        assert_eq!(m.answers[1].name, Name::new("example.com"));
        assert_eq!(parse(&m.to_bytes()).unwrap().answers, m.answers);
        // a CNAME whose data runs past its length is refused
        let mut bad = b.clone();
        bad[12 + 21 + 11] = 1;
        assert!(parse(&bad).is_err());
    }
}
