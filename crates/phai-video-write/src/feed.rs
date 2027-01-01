//! How a screen is handed to the writer: what phai-display sends `phai-capture` on its standard input.
//!
//! First [`MAGIC`] and the screen's width and height; then, for each picture shown, the part of it that changed, when,
//! and its rows (B, G, R, X); the time now and then, when nothing changes; and the end. Numbers are little endian.
//! Input that ends before the end is a film that ends there.

use std::io::{self, Read};

pub const MAGIC: [u8; 8] = *b"PHAIREC1";

/// What comes, one after another.
#[derive(Debug, PartialEq, Eq)]
pub enum Msg {
    /// At this time (milliseconds from the start) this part of the screen came to look like this.
    Part { ms: u32, x: u16, y: u16, w: u16, h: u16, px: Vec<u8> },
    /// Nothing changed until now.
    Time(u32),
    /// Over.
    End(u32),
}

pub fn head(w: u32, h: u32) -> Vec<u8> {
    let mut v = MAGIC.to_vec();
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&h.to_le_bytes());
    v
}

/// The start of a part's message: its `w` x `h` x 4 bytes follow.
pub fn part_head(ms: u32, x: u16, y: u16, w: u16, h: u16) -> Vec<u8> {
    let mut v = Vec::with_capacity(13 + w as usize * h as usize * 4);
    v.push(1);
    v.extend_from_slice(&ms.to_le_bytes());
    for n in [x, y, w, h] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    v
}

pub fn time(ms: u32) -> Vec<u8> {
    let mut v = vec![2];
    v.extend_from_slice(&ms.to_le_bytes());
    v
}

pub fn end(ms: u32) -> Vec<u8> {
    let mut v = time(ms);
    v[0] = 3;
    v
}

fn four(r: &mut impl Read) -> io::Result<[u8; 4]> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(b)
}

/// The screen's size, from the head.
pub fn read_head(r: &mut impl Read) -> io::Result<(u32, u32)> {
    let mut m = [0; 8];
    r.read_exact(&mut m)?;
    if m != MAGIC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a screen's feed"));
    }
    Ok((u32::from_le_bytes(four(r)?), u32::from_le_bytes(four(r)?)))
}

/// The next message of a `w` x `h` screen; None: the input ended. Nothing larger than the screen is read.
pub fn read(r: &mut impl Read, w: u32, h: u32) -> io::Result<Option<Msg>> {
    let mut kind = [0];
    if r.read(&mut kind)? == 0 {
        return Ok(None);
    }
    let ms = u32::from_le_bytes(four(r)?);
    match kind[0] {
        1 => {
            let (a, b) = (four(r)?, four(r)?);
            let n = |v: &[u8; 4], i: usize| u16::from_le_bytes([v[i], v[i + 1]]);
            let (x, y, pw, ph) = (n(&a, 0), n(&a, 2), n(&b, 0), n(&b, 2));
            if pw == 0 || ph == 0 || x as u32 + pw as u32 > w || y as u32 + ph as u32 > h {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "a part outside the screen"));
            }
            let mut px = vec![0; pw as usize * ph as usize * 4];
            r.read_exact(&mut px)?;
            Ok(Some(Msg::Part { ms, x, y, w: pw, h: ph, px }))
        }
        2 => Ok(Some(Msg::Time(ms))),
        3 => Ok(Some(Msg::End(ms))),
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "a message of no kind")),
    }
}
