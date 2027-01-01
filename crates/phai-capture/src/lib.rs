//! บันทึกจอไผ่ · Phai Capture: a screen's feed (`phai_video_write::feed`) made into a film.
//!
//! It opens no screen and asks no one: phai-display alone has the screen, and starts this when the person at the machine
//! asks for a film. It runs as that person, and writes one new file, the one it is told.
#![forbid(unsafe_code)]

use phai_video_write::feed::{self, Msg};
use phai_video_write::vp9::Encoder;
use phai_video_write::webm::WebmWriter;
use std::io::{self, Read, Seek, Write};

/// A player can start from a place this often (milliseconds), where anything changed.
const KEY_EVERY: u32 = 4000;
/// A still screen has a frame this often, so a film cut short ends near where it was.
const STILL_EVERY: u32 = 1000;

/// What a film came to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Made {
    pub frames: u32,
    pub ms: u32,
    /// The feed broke off before its end: the film is whole up to there.
    pub cut: bool,
}

/// Reads the feed to its end and writes it as a WebM film.
pub fn film<W: Write + Seek>(r: &mut impl Read, out: W) -> io::Result<Made> {
    let (w, h) = feed::read_head(r)?;
    let mut e = Encoder::new(w, h).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no film has this size"))?;
    let mut f = WebmWriter::new(out, w, h, None)?;
    let mut made = Made::default();
    // the last frame's time, the last key frame's
    let (mut last, mut key) = (None::<u32>, 0u32);
    loop {
        let msg = match feed::read(r, w, h) {
            Ok(Some(m)) => m,
            Ok(None) => {
                made.cut = true;
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                made.cut = true;
                break;
            }
            Err(e) => return Err(e),
        };
        let (ms, over) = match msg {
            Msg::Part { ms, x, y, w, h, px } => {
                e.put(x as usize, y as usize, w as usize, h as usize, &px);
                // a part drawn again as it was is no new frame
                if last.is_some() && !e.has_change() {
                    continue;
                }
                (ms, false)
            }
            Msg::Time(ms) if last.is_some_and(|l| ms >= l.saturating_add(STILL_EVERY)) => (ms, false),
            Msg::Time(_) => continue,
            Msg::End(ms) => (ms, true),
        };
        if over && last.is_none() {
            break;
        }
        // time goes forward, by a millisecond at least
        let ms = last.map_or(0, |l| ms.max(l.saturating_add(1)));
        let as_key = last.is_none() || ms.saturating_sub(key) >= KEY_EVERY && e.has_change();
        let (bytes, info) = e.packet(as_key);
        if info.key {
            key = ms;
        }
        f.write_video(ms as u64, info.key, &bytes)?;
        (last, made.frames, made.ms) = (Some(ms), made.frames + 1, ms);
        if over {
            break;
        }
    }
    f.finish()?;
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn part(ms: u32, x: u16, y: u16, w: u16, h: u16, c: u8) -> Vec<u8> {
        let mut v = feed::part_head(ms, x, y, w, h);
        v.extend(std::iter::repeat_n(c, w as usize * h as usize * 4));
        v
    }

    /// The frames of a film as Phai's own player reads them: their times and a place's luma.
    fn watch(film: &[u8], at: usize) -> Vec<(u64, u16)> {
        let mut d = phai_video::vp9::Decoder::new();
        let mut out = vec![];
        for (ms, bytes) in blocks(film) {
            for f in d.decode(&bytes).unwrap() {
                out.push((ms, f.planes[0][at]));
            }
        }
        out
    }

    /// The simple blocks of a film, by the writer's own plain shape (every size 8 bytes long or given).
    fn blocks(b: &[u8]) -> Vec<(u64, Vec<u8>)> {
        fn size(b: &[u8], i: &mut usize) -> usize {
            let n = b[*i].leading_zeros() as usize + 1;
            let mut v = (b[*i] as usize) & ((1 << (8 - n)) - 1);
            for k in 1..n {
                v = v << 8 | b[*i + k] as usize;
            }
            *i += n;
            v
        }
        let (mut i, mut out, mut base) = (0, vec![], 0u64);
        while i < b.len() {
            let n = b[i].leading_zeros() as usize + 1;
            let id = b[i..i + n].iter().fold(0u32, |a, &x| a << 8 | x as u32);
            i += n;
            let s = size(b, &mut i);
            match id {
                0x18538067 | 0x1F43B675 => {}
                0xE7 => {
                    base = b[i..i + s].iter().fold(0, |a, &x| a << 8 | x as u64);
                    i += s;
                }
                0xA3 => {
                    out.push(((base as i64 + i16::from_be_bytes([b[i + 1], b[i + 2]]) as i64) as u64, b[i + 4..i + s].to_vec()));
                    i += s;
                }
                _ => i += s,
            }
        }
        out
    }

    #[test]
    fn a_feed_becomes_a_film() {
        let mut v = feed::head(64, 48);
        v.extend(part(5, 0, 0, 64, 48, 0));
        v.extend(part(16, 8, 8, 16, 16, 255));
        v.extend(part(20, 8, 8, 16, 16, 255)); // as it was: no frame
        v.extend(feed::time(500)); // too soon to say
        v.extend(feed::time(1100));
        v.extend(part(5200, 8, 8, 16, 16, 128)); // a key frame by now
        v.extend(feed::end(5900));
        let mut out = Cursor::new(vec![]);
        let made = film(&mut &v[..], &mut out).unwrap();
        assert_eq!(made, Made { frames: 5, ms: 5900, cut: false });
        let seen = watch(out.get_ref(), 9 * 64 + 9);
        assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 16, 1100, 5200, 5900]);
        for (s, want) in seen.iter().zip([16u16, 235, 235, 126, 126]) {
            assert!(s.1.abs_diff(want) <= 3, "{seen:?}");
        }
    }

    /// The display gone half way through a part: what came before it is a film.
    #[test]
    fn a_feed_cut_short_is_a_film_up_to_there() {
        let mut v = feed::head(64, 48);
        v.extend(part(0, 0, 0, 64, 48, 9));
        v.extend(part(30, 0, 0, 64, 48, 200));
        let all = v.len();
        v.extend(part(60, 0, 0, 64, 48, 90));
        for cut in [all, all + 1, all + 9, v.len() - 1] {
            let mut out = Cursor::new(vec![]);
            let made = film(&mut &v[..cut], &mut out).unwrap();
            assert_eq!((made.frames, made.cut), (2, true), "cut at {cut}");
            assert_eq!(watch(out.get_ref(), 0).len(), 2);
        }
    }

    /// What is no feed is refused, and no more is taken for a part than a screen holds.
    #[test]
    fn what_is_no_feed_is_refused() {
        let go = |v: &[u8]| film(&mut &v[..], Cursor::new(vec![])).is_err();
        assert!(go(b"hello, this is not one"));
        assert!(go(&feed::head(0, 48)));
        assert!(go(&feed::head(u32::MAX, u32::MAX)));
        let with = |m: Vec<u8>| [feed::head(64, 48), m].concat();
        assert!(go(&with(part(0, 60, 0, 8, 1, 0))));
        assert!(go(&with(feed::part_head(0, 0, 0, 65535, 65535))));
        assert!(go(&with(vec![9, 0, 0, 0, 0])));
        // nothing shown, nothing written but the head
        assert_eq!(film(&mut &with(feed::end(10))[..], Cursor::new(vec![])).unwrap().frames, 0);
    }
}
