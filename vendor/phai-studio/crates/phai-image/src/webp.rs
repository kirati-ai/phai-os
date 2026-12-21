//! WebP, read from its specification (RFC 9649): the RIFF container with its simple (VP8, VP8L)
//! and extended (VP8X) forms, alpha for lossy pictures (ALPH: raw or lossless-compressed, with
//! its three prediction filters), animation (ANIM, ANMF), and the ICC profile and EXIF chunks.
//! The pictures inside are VP8 key frames (vp8.rs) and VP8L (vp8l.rs).

use crate::anim::{Blend, Dispose, Patch};
use crate::{vp8, vp8l, Error, Image, Limits};

fn le24(b: &[u8]) -> usize {
    b[0] as usize | (b[1] as usize) << 8 | (b[2] as usize) << 16
}

pub fn is_webp(b: &[u8]) -> bool {
    b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP"
}

/// A RIFF list's chunks: each one's name and body.
type Chunks<'a> = Vec<([u8; 4], &'a [u8])>;

/// The chunks of a RIFF list from `data`; a chunk cut short ends the list there.
fn chunks(data: &[u8]) -> Chunks<'_> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= data.len() {
        let id = [data[at], data[at + 1], data[at + 2], data[at + 3]];
        let size = u32::from_le_bytes([data[at + 4], data[at + 5], data[at + 6], data[at + 7]]) as usize;
        let Some(body) = data.get(at + 8..(at + 8).saturating_add(size)) else {
            // the last chunk of a cut file: what there is of it (its decoder says if it is enough)
            out.push((id, &data[at + 8..]));
            break;
        };
        out.push((id, body));
        at += 8 + size + (size & 1);
    }
    out
}

/// The chunks of a WebP file, after its RIFF header.
fn file_chunks(b: &[u8]) -> Result<Chunks<'_>, Error> {
    if !is_webp(b) {
        return Err(Error::Bad("not a WebP"));
    }
    let riff = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
    let end = riff.saturating_add(8).min(b.len());
    if end < 12 {
        return Err(Error::Bad("WebP RIFF size"));
    }
    Ok(chunks(&b[12..end]))
}

/// The alpha plane of a lossy picture from its ALPH chunk (RFC 9649 2.7.1.2), into `rgba`.
fn alpha(data: &[u8], w: usize, h: usize, rgba: &mut [u8]) -> Result<(), Error> {
    let hdr = *data.first().ok_or(Error::Short)?;
    let (method, filter, pre, reserved) = (hdr & 3, (hdr >> 2) & 3, (hdr >> 4) & 3, hdr >> 6);
    if method > 1 || pre > 1 || reserved != 0 {
        return Err(Error::Bad("WebP alpha header"));
    }
    let mut a: Vec<u8> = if method == 0 {
        data.get(1..1 + w * h).ok_or(Error::Short)?.to_vec()
    } else {
        let mut b = vp8l::Bits::new(&data[1..]);
        vp8l::read_stream(&mut b, w, h)?.into_iter().map(|p| (p >> 8) as u8).collect()
    };
    // the filters (2.7.1.2): each value was stored as its difference from a prediction
    if filter != 0 {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let pred = match (x, y) {
                    (0, 0) => 0,
                    (_, 0) => a[i - 1],
                    (0, _) => a[i - w],
                    _ => match filter {
                        1 => a[i - 1],
                        2 => a[i - w],
                        _ => (a[i - 1] as i32 + a[i - w] as i32 - a[i - w - 1] as i32).clamp(0, 255) as u8,
                    },
                };
                a[i] = a[i].wrapping_add(pred);
            }
        }
    }
    for (px, v) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(a) {
        px[3] = v;
    }
    Ok(())
}

/// One picture: a VP8L chunk, or a VP8 chunk with an optional ALPH before it.
fn picture(vp8: Option<&[u8]>, vp8l: Option<&[u8]>, alph: Option<&[u8]>, most: usize) -> Result<Image, Error> {
    if let Some(d) = vp8l {
        let (width, height, rgba) = vp8l::decode(d, most)?;
        return Ok(Image { width, height, rgba });
    }
    let d = vp8.ok_or(Error::Bad("WebP without a picture"))?;
    let planes = vp8::decode_planes(d, most)?;
    let mut rgba = vp8::to_rgba(&planes);
    if let Some(a) = alph {
        alpha(a, planes.w, planes.h, &mut rgba)?;
    }
    Ok(Image { width: planes.w, height: planes.h, rgba })
}

/// The picture inside a list of chunks (a still file's, or one ANMF frame's).
fn picture_in(list: &[([u8; 4], &[u8])], most: usize) -> Result<Image, Error> {
    let find = |id: &[u8; 4]| list.iter().find(|(i, _)| i == id).map(|(_, d)| *d);
    picture(find(b"VP8 "), find(b"VP8L"), find(b"ALPH"), most)
}

/// A still WebP (or an animated one's first frame).
pub fn decode_with(b: &[u8], limits: &Limits) -> Result<Image, Error> {
    let list = file_chunks(b)?;
    let (first, data) = *list.first().ok_or(Error::Short)?;
    if &first == b"VP8X" {
        if data.len() < 10 {
            return Err(Error::Short);
        }
        if data[0] & 0x02 != 0 {
            let mut a = Anim::new(b, limits)?;
            let mut c = crate::anim::Canvas::new(a.width, a.height, limits)?;
            let p = a.next_patch(limits).ok_or(Error::Bad("WebP animation without a frame"))??;
            return Ok(c.draw(&p).image);
        }
        let (cw, ch) = (le24(&data[4..]) + 1, le24(&data[7..]) + 1);
        let img = picture_in(&list, limits.pixels)?;
        if (img.width, img.height) != (cw, ch) {
            return Err(Error::Bad("WebP picture not the size of its canvas"));
        }
        return Ok(img);
    }
    picture_in(&list, limits.pixels)
}

/// One frame's place in an animated WebP.
struct FrameAt<'a> {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    delay_ms: u32,
    blend: bool,
    clear: bool,
    body: &'a [u8],
}

/// An animated WebP: its canvas, loop count and frames.
pub(crate) struct Anim<'a> {
    pub width: usize,
    pub height: usize,
    pub loops: u32,
    frames: Vec<FrameAt<'a>>,
    next: usize,
}

impl<'a> Anim<'a> {
    pub fn new(b: &'a [u8], limits: &Limits) -> Result<Anim<'a>, Error> {
        let list = file_chunks(b)?;
        let (first, data) = *list.first().ok_or(Error::Short)?;
        if &first != b"VP8X" || data.len() < 10 || data[0] & 0x02 == 0 {
            return Err(Error::Bad("not an animated WebP"));
        }
        let (width, height) = (le24(&data[4..]) + 1, le24(&data[7..]) + 1);
        if width * height > limits.pixels.min(crate::MOST_PIXELS) {
            return Err(Error::Bad("WebP larger than allowed"));
        }
        let mut loops = 0;
        let mut frames = Vec::new();
        for (id, d) in &list[1..] {
            match id {
                b"ANIM" if d.len() >= 6 => loops = u16::from_le_bytes([d[4], d[5]]) as u32,
                b"ANMF" if d.len() >= 16 => {
                    let f = FrameAt { x: le24(&d[0..]) * 2, y: le24(&d[3..]) * 2, w: le24(&d[6..]) + 1, h: le24(&d[9..]) + 1, delay_ms: le24(&d[12..]) as u32, blend: d[15] & 2 == 0, clear: d[15] & 1 != 0, body: &d[16..] };
                    if f.x + f.w > width || f.y + f.h > height {
                        return Err(Error::Bad("WebP frame outside its canvas"));
                    }
                    frames.push(f);
                }
                _ => {}
            }
        }
        if frames.is_empty() {
            return Err(Error::Bad("WebP animation without a frame"));
        }
        Ok(Anim { width, height, loops, frames, next: 0 })
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn next_patch(&mut self, _limits: &Limits) -> Option<Result<Patch, Error>> {
        let f = self.frames.get(self.next)?;
        self.next += 1;
        let list = chunks(f.body);
        Some(picture_in(&list, f.w * f.h).and_then(|img| {
            if (img.width, img.height) != (f.w, f.h) {
                return Err(Error::Bad("WebP frame not the size it says"));
            }
            Ok(Patch { x: f.x, y: f.y, w: f.w, h: f.h, rgba: img.rgba, blend: if f.blend { Blend::OverWebp } else { Blend::Replace }, dispose: if f.clear { Dispose::Clear } else { Dispose::Keep }, delay_ms: f.delay_ms })
        }))
    }
}

/// The ICC profile and EXIF block a WebP carries, if any.
pub(crate) fn metadata(b: &[u8]) -> (Option<&[u8]>, Option<&[u8]>) {
    let Ok(list) = file_chunks(b) else { return (None, None) };
    let find = |id: &[u8; 4]| list.iter().find(|(i, _)| i == id).map(|(_, d)| *d);
    (find(b"ICCP"), find(b"EXIF"))
}
