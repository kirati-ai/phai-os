//! The messages on the wire: each is its length (4 bytes, little-endian, the tag and payload), a tag
//! (1 byte) and its fields one after another - numbers little-endian, words as their UTF-8 length
//! (4 bytes) then the bytes, pictures as width, height and their B G R A bytes. docs/webview.md is
//! this as a table, for an engine written apart.

use std::io::{self, Read, Write};

use crate::{Button, Command, Event, Key, Mouse};

/// The largest message read (a 4K page's picture is 33 MB): a longer one means the stream is not
/// what it should be.
pub const MAX: usize = 128 << 20;

pub(crate) struct Out(Vec<u8>);

impl Out {
    fn new(tag: u8) -> Out {
        Out(vec![0, 0, 0, 0, tag])
    }
    fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn i32(mut self, v: i32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn f32(mut self, v: f32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn str(mut self, s: &str) -> Self {
        self = self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    fn bytes(mut self, b: &[u8]) -> Self {
        self = self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
        self
    }
    fn done(mut self) -> Vec<u8> {
        let n = (self.0.len() - 4) as u32;
        self.0[..4].copy_from_slice(&n.to_le_bytes());
        self.0
    }
}

pub(crate) struct In<'a>(&'a [u8]);

fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "phai-webview: a message is shorter than its fields")
}

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(bad());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> io::Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> io::Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn bytes(&mut self) -> io::Result<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    fn str(&mut self) -> io::Result<String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "phai-webview: words not UTF-8"))
    }
}

/// One message's tag and payload, or none at the end of the stream.
fn frame(r: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let n = u32::from_le_bytes(len) as usize;
    if n == 0 || n > MAX {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("phai-webview: a message of {n} bytes")));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    Ok(Some(buf))
}

fn button(b: Button) -> u8 {
    match b {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::Back => 3,
        Button::Forward => 4,
    }
}

fn button_of(v: u8) -> Button {
    match v {
        1 => Button::Middle,
        2 => Button::Right,
        3 => Button::Back,
        4 => Button::Forward,
        _ => Button::Left,
    }
}

fn mods(k: &Key) -> u8 {
    (k.ctrl as u8) | (k.shift as u8) << 1 | (k.alt as u8) << 2 | (k.meta as u8) << 3
}

impl Command {
    /// The command as it goes on the wire.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Command::Open(u) => Out::new(1).str(u),
            Command::Resize { width, height, scale } => Out::new(2).u32(*width).u32(*height).f32(*scale),
            Command::Mouse(m) => match m {
                Mouse::Move { x, y } => Out::new(3).u8(0).i32(*x).i32(*y).u8(0),
                Mouse::Down { x, y, button: b } => Out::new(3).u8(1).i32(*x).i32(*y).u8(button(*b)),
                Mouse::Up { x, y, button: b } => Out::new(3).u8(2).i32(*x).i32(*y).u8(button(*b)),
                Mouse::Leave => Out::new(3).u8(3).i32(0).i32(0).u8(0),
            },
            Command::Wheel { x, y, dx, dy } => Out::new(4).i32(*x).i32(*y).f32(*dx).f32(*dy),
            Command::Key(k) => Out::new(5).u8(k.down as u8).str(&k.key).u8(mods(k)),
            Command::Text(s) => Out::new(6).str(s),
            Command::Back => Out::new(7),
            Command::Forward => Out::new(8),
            Command::Reload => Out::new(9),
            Command::Stop => Out::new(10),
            Command::Eval { id, script } => Out::new(11).u32(*id).str(script),
            Command::Post(s) => Out::new(12).str(s),
            Command::Focus(f) => Out::new(13).u8(*f as u8),
            Command::Answer { id, ok, text } => Out::new(14).u32(*id).u8(*ok as u8).str(text),
            Command::TrustHost(h) => Out::new(15).str(h),
            Command::Quit => Out::new(16),
        }
        .done()
    }

    fn decode(buf: &[u8]) -> io::Result<Command> {
        let mut i = In(buf);
        Ok(match i.u8()? {
            1 => Command::Open(i.str()?),
            2 => Command::Resize { width: i.u32()?, height: i.u32()?, scale: i.f32()? },
            3 => {
                let (kind, x, y, b) = (i.u8()?, i.i32()?, i.i32()?, button_of(i.u8()?));
                Command::Mouse(match kind {
                    0 => Mouse::Move { x, y },
                    1 => Mouse::Down { x, y, button: b },
                    2 => Mouse::Up { x, y, button: b },
                    _ => Mouse::Leave,
                })
            }
            4 => Command::Wheel { x: i.i32()?, y: i.i32()?, dx: i.f32()?, dy: i.f32()? },
            5 => {
                let down = i.u8()? != 0;
                let key = i.str()?;
                let m = i.u8()?;
                Command::Key(Key { down, key, ctrl: m & 1 != 0, shift: m & 2 != 0, alt: m & 4 != 0, meta: m & 8 != 0 })
            }
            6 => Command::Text(i.str()?),
            7 => Command::Back,
            8 => Command::Forward,
            9 => Command::Reload,
            10 => Command::Stop,
            11 => Command::Eval { id: i.u32()?, script: i.str()? },
            12 => Command::Post(i.str()?),
            13 => Command::Focus(i.u8()? != 0),
            14 => Command::Answer { id: i.u32()?, ok: i.u8()? != 0, text: i.str()? },
            15 => Command::TrustHost(i.str()?),
            16 => Command::Quit,
            t => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("phai-webview: command {t} not known"))),
        })
    }

    /// Reads one command (an engine's side); none at the end of the stream.
    pub fn read(r: &mut impl Read) -> io::Result<Option<Command>> {
        frame(r)?.map(|b| Command::decode(&b)).transpose()
    }

    /// Writes it and flushes.
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        w.write_all(&self.encode())?;
        w.flush()
    }
}

impl Event {
    /// The event as it goes on the wire.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Event::Ready { engine } => Out::new(1).str(engine),
            Event::Frame { width, height, bgra } => Out::new(2).u32(*width).u32(*height).bytes(bgra),
            Event::Url(s) => Out::new(3).str(s),
            Event::Title(s) => Out::new(4).str(s),
            Event::Loading(b) => Out::new(5).u8(*b as u8),
            Event::Cursor(s) => Out::new(6).str(s),
            Event::Message(s) => Out::new(7).str(s),
            Event::EvalDone { id, result } => Out::new(8).u32(*id).str(result),
            Event::NewWindow(s) => Out::new(9).str(s),
            Event::Dialog { id, kind, text, value } => Out::new(10).u32(*id).u8(*kind as u8).str(text).str(value),
            Event::Status(s) => Out::new(11).str(s),
            Event::Log(s) => Out::new(12).str(s),
            Event::Failed(s) => Out::new(13).str(s),
            Event::Gone => Out::new(14),
        }
        .done()
    }

    fn decode(buf: &[u8]) -> io::Result<Event> {
        let mut i = In(buf);
        Ok(match i.u8()? {
            1 => Event::Ready { engine: i.str()? },
            2 => {
                let (width, height) = (i.u32()?, i.u32()?);
                let bgra = i.bytes()?.to_vec();
                if bgra.len() != width as usize * height as usize * 4 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "phai-webview: a picture's bytes do not fit its size"));
                }
                Event::Frame { width, height, bgra }
            }
            3 => Event::Url(i.str()?),
            4 => Event::Title(i.str()?),
            5 => Event::Loading(i.u8()? != 0),
            6 => Event::Cursor(i.str()?),
            7 => Event::Message(i.str()?),
            8 => Event::EvalDone { id: i.u32()?, result: i.str()? },
            9 => Event::NewWindow(i.str()?),
            10 => Event::Dialog {
                id: i.u32()?,
                kind: match i.u8()? {
                    1 => crate::DialogKind::Confirm,
                    2 => crate::DialogKind::Prompt,
                    _ => crate::DialogKind::Alert,
                },
                text: i.str()?,
                value: i.str()?,
            },
            11 => Event::Status(i.str()?),
            12 => Event::Log(i.str()?),
            13 => Event::Failed(i.str()?),
            14 => Event::Gone,
            t => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("phai-webview: event {t} not known"))),
        })
    }

    /// Reads one event (a program's side); none at the end of the stream.
    pub fn read(r: &mut impl Read) -> io::Result<Option<Event>> {
        frame(r)?.map(|b| Event::decode(&b)).transpose()
    }

    /// Writes it and flushes.
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        w.write_all(&self.encode())?;
        w.flush()
    }
}
