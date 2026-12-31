//! RANDR 1.5 and XINERAMA: one screen, one output, its size the desktop's. A program may ask; what
//! it sets is refused, for the screen is the desktop's.

use crate::server::*;
use crate::wire::*;

pub const OP: u8 = 135;
pub const EVENT: u8 = 86;
pub const ERROR: u8 = 142;
const CRTC: u32 = 0x50;
const OUTPUT: u32 = 0x51;
const MODE: u32 = 0x52;
const NAME: &[u8] = b"PHAI-1";

pub struct Randr {
    /// (the client, the window, what it asked for).
    pub watch: Vec<(usize, u32, u16)>,
    time: u32,
    pub hz: u32,
}

impl Default for Randr {
    fn default() -> Randr {
        Randr { watch: vec![], time: 1, hz: 60 }
    }
}

impl Server {
    pub fn randr_changed(&mut self) {
        self.randr.time = self.now;
        let (t, w, h, mm) = (self.now, self.w as u16, self.h as u16, self.mm);
        for (c, win, m) in self.randr.watch.clone() {
            if m & 1 != 0 {
                self.send(c, ev(EVENT, 1).u32(t).u32(t).u32(ROOT).u32(win).u16(0).u16(0).u16(w).u16(h).u16(mm.0 as u16).u16(mm.1 as u16));
            }
            if m & 2 != 0 {
                self.send(c, ev(EVENT + 1, 0).u32(t).u32(win).u32(CRTC).u32(MODE).u16(1).u16(0).i16(0).i16(0).u16(w).u16(h));
            }
            if m & 4 != 0 {
                self.send(c, ev(EVENT + 1, 1).u32(t).u32(t).u32(win).u32(OUTPUT).u32(CRTC).u32(MODE).u16(1).u8(0).u8(0));
            }
        }
    }

    pub fn randr_request(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        let (t, w, h) = (self.randr.time, self.w as u16, self.h as u16);
        let mm = (self.mm.0 as u32, self.mm.1 as u32);
        let output = |r: &mut Rd| match r.u32()? {
            OUTPUT => Ok(()),
            o => bad(ERROR, o),
        };
        let crtc = |r: &mut Rd| match r.u32()? {
            CRTC => Ok(()),
            o => bad(ERROR + 1, o),
        };
        match op {
            0 => self.reply(c, 0, Wr::default().u32(1).u32(5)),
            2 => {
                let now = self.now;
                self.reply(c, 3, Wr::default().u32(now).u32(t).u32(ROOT).u16(0));
            }
            4 => {
                let (win, m) = (r.u32()?, r.u16()?);
                self.win(win)?;
                self.randr.watch.retain(|x| (x.0, x.1) != (c, win));
                if m != 0 {
                    self.randr.watch.push((c, win, m));
                }
            }
            5 => {
                self.win(r.u32()?)?;
                let hz = self.randr.hz as u16;
                let b = Wr::default().u32(ROOT).u32(t).u32(t).u16(1).u16(0).u16(1).u16(hz).u16(2).zeros(2);
                self.reply(c, 1, b.u16(w).u16(h).u16(mm.0 as u16).u16(mm.1 as u16).u16(1).u16(hz));
            }
            6 => {
                self.win(r.u32()?)?;
                self.reply(c, 0, Wr::default().u16(w).u16(h).u16(w).u16(h));
            }
            8 | 25 => {
                self.win(r.u32()?)?;
                let name = format!("{w}x{h}");
                let b = Wr::default().u32(t).u32(t).u16(1).u16(1).u16(1).u16(name.len() as u16).zeros(8).u32(CRTC).u32(OUTPUT);
                let b = b.u32(MODE).u16(w).u16(h).u32(w as u32 * h as u32 * self.randr.hz).u16(w).u16(w).u16(w).u16(0).u16(h).u16(h).u16(h).u16(name.len() as u16).u32(0);
                self.reply(c, 0, b.bytes(name.as_bytes()));
            }
            9 => {
                output(&mut r)?;
                let b = Wr::default().u32(t).u32(CRTC).u32(mm.0).u32(mm.1).u8(0).u8(0).u16(1).u16(1).u16(1).u16(0).u16(NAME.len() as u16);
                self.reply(c, 0, b.u32(CRTC).u32(MODE).bytes(NAME));
            }
            10 => {
                output(&mut r)?;
                self.reply(c, 0, Wr::default().u16(0));
            }
            11 => {
                output(&mut r)?;
                return bad(crate::wire::NAME, r.u32()?);
            }
            15 => {
                output(&mut r)?;
                self.reply(c, 0, Wr::default());
            }
            16 => return bad(ACCESS, 0),
            20 => {
                crtc(&mut r)?;
                let b = Wr::default().u32(t).i16(0).i16(0).u16(w).u16(h).u32(MODE).u16(1).u16(1).u16(1).u16(1);
                self.reply(c, 0, b.u32(OUTPUT).u32(OUTPUT));
            }
            21 => {
                crtc(&mut r)?;
                r.skip(8)?;
                let (x, y, mode) = (r.i16()?, r.i16()?, r.u32()?);
                let same = (x, y, mode) == (0, 0, MODE);
                self.reply(c, if same { 0 } else { 3 }, Wr::default().u32(t));
            }
            22 | 23 => {
                crtc(&mut r)?;
                self.reply(c, 0, Wr::default().u16(0));
            }
            27 => {
                crtc(&mut r)?;
                let one = |b: Wr| [1u32 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 16].iter().fold(b, |b, v| b.u32(*v));
                self.reply(c, 0, one(one(Wr::default()).u8(0).zeros(3)).zeros(4).zeros(8));
            }
            28 => {
                crtc(&mut r)?;
                self.reply(c, 0, Wr::default().u32(t).zeros(24));
            }
            29 => {
                crtc(&mut r)?;
                self.reply(c, 3, Wr::default().u32(t));
            }
            31 => {
                self.win(r.u32()?)?;
                self.reply(c, 0, Wr::default().u32(OUTPUT));
            }
            32 => {
                self.win(r.u32()?)?;
                self.reply(c, 0, Wr::default().u32(t).u16(0));
            }
            42 => {
                self.win(r.u32()?)?;
                let name = self.atom(NAME);
                let b = Wr::default().u32(t).u32(1).u32(1).zeros(12);
                self.reply(c, 0, b.u32(name).u8(1).u8(1).u16(1).i16(0).i16(0).u16(w).u16(h).u32(mm.0).u32(mm.1).u32(OUTPUT));
            }
            // what would change the screen: taken, not done
            7 | 12 | 13 | 14 | 17 | 18 | 19 | 24 | 26 | 30 | 43 | 44 => {}
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    pub fn xinerama_request(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        let (w, h) = (self.w as u32, self.h as u32);
        match op {
            0 => self.reply(c, 0, Wr::default().u16(1).u16(1)),
            1 | 2 => {
                let win = r.u32()?;
                self.win(win)?;
                self.reply(c, 1, Wr::default().u32(win));
            }
            3 => {
                let (win, k) = (r.u32()?, r.u32()?);
                self.win(win)?;
                if k != 0 {
                    return bad(MATCH, k);
                }
                self.reply(c, 0, Wr::default().u32(w).u32(h).u32(win).u32(0));
            }
            4 => self.reply(c, 0, Wr::default().u32(1)),
            5 => self.reply(c, 0, Wr::default().u32(1).zeros(20).i16(0).i16(0).u16(w as u16).u16(h as u16)),
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }
}
