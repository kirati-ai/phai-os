//! GIF, read from its specification (GIF89a, CompuServe 1990, which also reads GIF87a): the
//! logical screen, colour tables, the graphic control extension (delay, transparency, disposal),
//! interlaced rows, variable-length LZW (appendix F) and the NETSCAPE2.0 loop count that every
//! browser follows.
//!
//! Damaged files are read as far as they go, as browsers do: a frame whose data ends early
//! shows what was decoded and the rest stays as it was; a file cut between frames has the frames
//! before the cut. Only a file with no frame at all is refused.

use crate::anim::{Blend, Dispose, Patch};
use crate::{Error, Limits};

fn le16(b: &[u8], at: usize) -> usize {
    u16::from_le_bytes([b[at], b[at + 1]]) as usize
}

/// Where one frame's parts are in the file.
#[derive(Clone)]
struct FrameAt {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    interlaced: bool,
    /// the local colour table's bytes, if it has one
    table: Option<(usize, usize)>,
    /// the LZW minimum code size's place; the data's sub-blocks follow it
    data: usize,
    delay_ms: u32,
    transparent: Option<u8>,
    dispose: Dispose,
}

/// A GIF read: its screen, its frames' places, and the frames handed out one by one.
pub(crate) struct Gif<'a> {
    bytes: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub loops: u32,
    global: Option<(usize, usize)>,
    frames: Vec<FrameAt>,
    next: usize,
}

/// Skips a run of sub-blocks (each a length byte and that many bytes, ended by a zero) from
/// `at`; gives where they end, or None when the file ends first.
fn skip_blocks(b: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let n = *b.get(at)? as usize;
        at += 1;
        if n == 0 {
            return Some(at);
        }
        at += n;
        if at > b.len() {
            return None;
        }
    }
}

pub fn is_gif(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")
}

impl<'a> Gif<'a> {
    /// Reads the file's layout (no pixels yet).
    pub fn new(bytes: &'a [u8], limits: &Limits) -> Result<Gif<'a>, Error> {
        if !is_gif(bytes) {
            return Err(Error::Bad("not a GIF"));
        }
        if bytes.len() < 13 {
            return Err(Error::Short);
        }
        let (mut width, mut height) = (le16(bytes, 6), le16(bytes, 8));
        let flags = bytes[10];
        let mut at = 13;
        let mut global = None;
        if flags & 0x80 != 0 {
            let n = 3 << ((flags & 7) + 1);
            if at + n > bytes.len() {
                return Err(Error::Short);
            }
            global = Some((at, n));
            at += n;
        }
        let mut frames = Vec::new();
        let (mut delay_ms, mut transparent, mut dispose) = (0, None, Dispose::Keep);
        let mut loops = 1;
        // the layout is read until the trailer, a block of a kind GIF has not, or the end
        while let Some(&kind) = bytes.get(at) {
            match kind {
                0x21 => {
                    let Some(&label) = bytes.get(at + 1) else { break };
                    let body = at + 2;
                    if label == 0xF9 && bytes.get(body) == Some(&4) && body + 5 < bytes.len() {
                        let p = bytes[body + 1];
                        dispose = match (p >> 2) & 7 {
                            2 => Dispose::Clear,
                            3 => Dispose::Previous,
                            _ => Dispose::Keep,
                        };
                        delay_ms = le16(bytes, body + 2) as u32 * 10;
                        transparent = (p & 1 != 0).then_some(bytes[body + 4]);
                    } else if label == 0xFF && bytes.get(body) == Some(&11) && body + 12 <= bytes.len() {
                        let id = &bytes[body + 1..body + 12];
                        // NETSCAPE2.0 (and ANIMEXTS1.0): sub-block 1, then the loop count
                        if (id == b"NETSCAPE2.0" || id == b"ANIMEXTS1.0") && bytes.get(body + 12) == Some(&3) && bytes.get(body + 13) == Some(&1) && body + 16 <= bytes.len() {
                            let n = le16(bytes, body + 14) as u32;
                            // 0 is for ever; n more times after the first, as browsers play it
                            loops = if n == 0 { 0 } else { n.saturating_add(1) };
                        }
                    }
                    let Some(end) = skip_blocks(bytes, body) else { break };
                    at = end;
                }
                0x2C => {
                    if at + 10 > bytes.len() {
                        break;
                    }
                    let (x, y, w, h) = (le16(bytes, at + 1), le16(bytes, at + 3), le16(bytes, at + 5), le16(bytes, at + 7));
                    let p = bytes[at + 9];
                    at += 10;
                    let mut table = None;
                    if p & 0x80 != 0 {
                        let n = 3 << ((p & 7) + 1);
                        if at + n > bytes.len() {
                            break;
                        }
                        table = Some((at, n));
                        at += n;
                    }
                    let data = at;
                    // the LZW code size, then the data; a frame cut inside its data is kept
                    let end = bytes.get(at).and_then(|_| skip_blocks(bytes, at + 1));
                    if at < bytes.len() {
                        frames.push(FrameAt { x, y, w, h, interlaced: p & 0x40 != 0, table, data, delay_ms, transparent, dispose });
                    }
                    (delay_ms, transparent, dispose) = (0, None, Dispose::Keep);
                    match end {
                        Some(e) => at = e,
                        None => break,
                    }
                }
                _ => break, // 0x3B, the trailer, or something that is not GIF
            }
        }
        let Some(first) = frames.first() else { return Err(Error::Short) };
        // a screen of no size takes its first frame's (as browsers do)
        if width == 0 || height == 0 {
            (width, height) = (first.x + first.w, first.y + first.h);
        }
        if width == 0 || height == 0 {
            return Err(Error::Bad("GIF of no size"));
        }
        if width * height > limits.pixels.min(crate::MOST_PIXELS) {
            return Err(Error::Bad("GIF larger than allowed"));
        }
        Ok(Gif { bytes, width, height, loops, global, frames, next: 0 })
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// The next frame's pixels, or None after the last.
    pub fn next_patch(&mut self, limits: &Limits) -> Option<Result<Patch, Error>> {
        let f = self.frames.get(self.next)?.clone();
        self.next += 1;
        Some(self.patch(&f, limits))
    }

    fn patch(&self, f: &FrameAt, limits: &Limits) -> Result<Patch, Error> {
        let b = self.bytes;
        // only the part on the canvas is kept, so a 65535 x 65535 frame on a small screen costs
        // the screen's memory; its indices are still decoded, so it may not pass the limit
        if f.w.checked_mul(f.h).is_none_or(|n| n > limits.pixels.min(crate::MOST_PIXELS)) {
            return Err(Error::Bad("GIF frame larger than allowed"));
        }
        let (vw, vh) = (f.w.min(self.width.saturating_sub(f.x)), f.h.min(self.height.saturating_sub(f.y)));
        let mut colours = [[0u8, 0, 0, 255]; 256];
        if let Some((at, n)) = f.table.or(self.global) {
            for (i, c) in b[at..at + n].as_chunks::<3>().0.iter().enumerate().take(256) {
                colours[i] = [c[0], c[1], c[2], 255];
            }
        }
        if let Some(t) = f.transparent {
            colours[t as usize] = [0, 0, 0, 0];
        }
        // the n-th row in the file is row `order[n]` of the frame (interlaced: four passes)
        let order: Vec<usize> = if f.interlaced {
            (0..f.h).step_by(8).chain((4..f.h).step_by(8)).chain((2..f.h).step_by(4)).chain((1..f.h).step_by(2)).collect()
        } else {
            (0..f.h).collect()
        };
        let mut rgba = vec![0u8; vw * vh * 4];
        if vw > 0 {
            lzw(b, f.data, f.w * f.h, |pos, run| {
                let (mut n, mut x) = (pos / f.w, pos % f.w);
                let mut run = run;
                while !run.is_empty() {
                    let take = run.len().min(f.w - x);
                    let y = order[n];
                    if y < vh && x < vw {
                        let row = &run[..take.min(vw - x)];
                        let at = (y * vw + x) * 4;
                        for (d, &k) in rgba[at..at + row.len() * 4].as_chunks_mut::<4>().0.iter_mut().zip(row) {
                            d.copy_from_slice(&colours[k as usize]);
                        }
                    }
                    run = &run[take..];
                    (n, x) = (n + 1, 0);
                }
            })?;
        }
        Ok(Patch { x: f.x, y: f.y, w: vw, h: vh, rgba, blend: Blend::Over, dispose: f.dispose, delay_ms: f.delay_ms })
    }
}

/// GIF's LZW (appendix F): codes of 3 to 12 bits, least significant bit first, packed in
/// sub-blocks after the minimum code size at `at`. Hands out at most `most` indices, in runs,
/// each with the place of its first index. Data that ends early or a code that cannot be stops
/// the decoding where it is (browsers show that much).
fn lzw(b: &[u8], at: usize, most: usize, mut out: impl FnMut(usize, &[u8])) -> Result<(), Error> {
    let min = *b.get(at).ok_or(Error::Short)? as u32;
    if !(1..=11).contains(&min) {
        return Err(Error::Bad("GIF code size"));
    }
    let clear = 1u32 << min;
    let eoi = clear + 1;
    // each code's string: its last byte, the code before it, its length and its first byte
    let mut suffix = [0u8; 4096];
    let mut prefix = [0u16; 4096];
    let mut len = [0u16; 4096];
    let mut first = [0u8; 4096];
    for c in 0..clear as usize {
        (suffix[c], len[c], first[c]) = (c as u8, 1, c as u8);
    }
    let (mut size, mut next) = (min + 1, clear + 2);
    let mut prev: Option<u32> = None;
    let (mut buf, mut bits) = (0u32, 0u32);
    let (mut block, mut left) = (at + 1, 0usize);
    let mut done = 0usize;
    let mut string = [0u8; 4096];
    'codes: while done < most {
        while bits < size {
            if left == 0 {
                let Some(&n) = b.get(block) else { break 'codes };
                if n == 0 {
                    break 'codes;
                }
                left = n as usize;
                block += 1;
            }
            let Some(&byte) = b.get(block) else { break 'codes };
            block += 1;
            left -= 1;
            buf |= (byte as u32) << bits;
            bits += 8;
        }
        let code = buf & ((1 << size) - 1);
        buf >>= size;
        bits -= size;
        if code == clear {
            (size, next, prev) = (min + 1, clear + 2, None);
            continue;
        }
        if code == eoi {
            break;
        }
        let Some(p) = prev else {
            if code >= clear {
                break; // the first code after a clear must be a colour
            }
            out(done, &[code as u8]);
            done += 1;
            prev = Some(code);
            continue;
        };
        let k = if code < next {
            first[code as usize]
        } else if code == next {
            first[p as usize]
        } else {
            break; // a code not yet made: the data is broken here
        };
        if next < 4096 {
            let n = next as usize;
            (prefix[n], suffix[n], len[n], first[n]) = (p as u16, k, len[p as usize] + 1, first[p as usize]);
            next += 1;
            if next == 1 << size && size < 12 {
                size += 1;
            }
        }
        // the string of `code`, written back to front
        let l = len[code as usize] as usize;
        let mut c = code as usize;
        for i in (0..l).rev() {
            string[i] = suffix[c];
            c = prefix[c] as usize;
        }
        let take = l.min(most - done);
        out(done, &string[..take]);
        done += take;
        prev = Some(code);
    }
    Ok(())
}
