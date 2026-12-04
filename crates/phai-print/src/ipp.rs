//! IPP messages (RFC 8010 3: the encoding; RFC 8011: the operations and attributes).

pub const OPERATION: u8 = 0x01;
pub const JOB: u8 = 0x02;
pub const END: u8 = 0x03;
pub const PRINTER: u8 = 0x04;
pub const UNSUPPORTED_GROUP: u8 = 0x05;

pub const INTEGER: u8 = 0x21;
pub const BOOLEAN: u8 = 0x22;
pub const ENUM: u8 = 0x23;
pub const TEXT: u8 = 0x41;
pub const NAME: u8 = 0x42;
pub const KEYWORD: u8 = 0x44;
pub const URI: u8 = 0x45;
pub const CHARSET: u8 = 0x47;
pub const LANGUAGE: u8 = 0x48;
pub const MIME: u8 = 0x49;
pub const RESOLUTION: u8 = 0x32;

pub const PRINT_JOB: u16 = 0x0002;
pub const VALIDATE_JOB: u16 = 0x0004;
pub const GET_PRINTER_ATTRIBUTES: u16 = 0x000B;

/// One attribute: its name and its values (value tag, bytes); a 1setOf has several.
#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub name: String,
    pub values: Vec<(u8, Vec<u8>)>,
}

impl Attr {
    pub fn new(tag: u8, name: &str, value: &[u8]) -> Attr {
        Attr { name: name.into(), values: vec![(tag, value.to_vec())] }
    }

    pub fn text(&self) -> Vec<String> {
        self.values.iter().map(|(_, v)| String::from_utf8_lossy(v).into_owned()).collect()
    }

    pub fn int(&self) -> Option<i32> {
        self.values.first().and_then(|(_, v)| v.as_slice().try_into().ok()).map(i32::from_be_bytes)
    }
}

/// A request or a response (RFC 8010 3.1.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub version: (u8, u8),
    /// The operation-id of a request, the status-code of a response.
    pub code: u16,
    pub request_id: u32,
    pub groups: Vec<(u8, Vec<Attr>)>,
    /// What follows end-of-attributes-tag: the document, for Print-Job.
    pub data: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub struct Bad;

impl Message {
    /// A request with the operation attributes every request starts with (RFC 8011 4.1.4):
    /// attributes-charset, attributes-natural-language, printer-uri.
    pub fn request(op: u16, id: u32, printer_uri: &str) -> Message {
        Message {
            version: (2, 0),
            code: op,
            request_id: id,
            groups: vec![(
                OPERATION,
                vec![Attr::new(CHARSET, "attributes-charset", b"utf-8"), Attr::new(LANGUAGE, "attributes-natural-language", b"th"), Attr::new(URI, "printer-uri", printer_uri.as_bytes())],
            )],
            data: Vec::new(),
        }
    }

    pub fn op(&mut self, a: Attr) -> &mut Message {
        self.groups[0].1.push(a);
        self
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![self.version.0, self.version.1];
        b.extend_from_slice(&self.code.to_be_bytes());
        b.extend_from_slice(&self.request_id.to_be_bytes());
        for (tag, attrs) in &self.groups {
            b.push(*tag);
            for a in attrs {
                for (i, (vt, v)) in a.values.iter().enumerate() {
                    b.push(*vt);
                    let name = if i == 0 { a.name.as_bytes() } else { b"" }; // additional values: no name
                    b.extend_from_slice(&(name.len() as u16).to_be_bytes());
                    b.extend_from_slice(name);
                    b.extend_from_slice(&(v.len() as u16).to_be_bytes());
                    b.extend_from_slice(v);
                }
            }
        }
        b.push(END);
        b.extend_from_slice(&self.data);
        b
    }

    pub fn parse(b: &[u8]) -> Result<Message, Bad> {
        let get = |at: usize, n: usize| b.get(at..at + n).ok_or(Bad);
        let head = get(0, 8)?;
        let mut m = Message {
            version: (head[0], head[1]),
            code: u16::from_be_bytes([head[2], head[3]]),
            request_id: u32::from_be_bytes([head[4], head[5], head[6], head[7]]),
            groups: Vec::new(),
            data: Vec::new(),
        };
        let mut p = 8;
        loop {
            let tag = *b.get(p).ok_or(Bad)?;
            p += 1;
            if tag == END {
                m.data = b[p..].to_vec();
                return Ok(m);
            }
            if tag <= 0x0F {
                m.groups.push((tag, Vec::new()));
                continue;
            }
            // an attribute value: value-tag, name-length, name, value-length, value
            let nl = u16::from_be_bytes(get(p, 2)?.try_into().unwrap()) as usize;
            let name = String::from_utf8_lossy(get(p + 2, nl)?).into_owned();
            p += 2 + nl;
            let vl = u16::from_be_bytes(get(p, 2)?.try_into().unwrap()) as usize;
            let value = get(p + 2, vl)?.to_vec();
            p += 2 + vl;
            let group = &mut m.groups.last_mut().ok_or(Bad)?.1;
            if nl == 0 {
                group.last_mut().ok_or(Bad)?.values.push((tag, value)); // another value of the last
            } else {
                group.push(Attr { name, values: vec![(tag, value)] });
            }
        }
    }

    pub fn attr(&self, name: &str) -> Option<&Attr> {
        self.groups.iter().flat_map(|(_, a)| a).find(|a| a.name == name)
    }

    /// successful-ok and the other successful-ok-* codes (RFC 8011 B.1.2: 0x0000-0x00FF).
    pub fn ok(&self) -> bool {
        self.code < 0x0100
    }
}
