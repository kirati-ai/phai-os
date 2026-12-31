//! XInput 2.2, as far as toolkits use it: one master pointer and one master keyboard with a device
//! behind each; events selected by window; grabs. No smooth scrolling is told: the wheel is buttons 4
//! to 7, which every toolkit reads. Of XInput 1 only what tells a program its version.

use crate::input::{Dev, Grab, Kind, Passive};
use crate::server::*;
use crate::wire::*;
use std::rc::Rc;

pub const OP: u8 = 134;
pub const EVENT: u8 = 69;
pub const ERROR: u8 = 137;
const POINTER: u16 = 2;
const KEYBOARD: u16 = 3;

/// What a client asked of a window, of the pointer or the keyboard.
pub struct XiMask {
    pub client: usize,
    pub pointer: bool,
    pub mask: u32,
    /// As it was said, for XIGetSelectedEvents.
    pub device: u16,
}

#[derive(Default)]
pub struct Xi {
    labels: Vec<u32>,
    axes: [u32; 2],
}

fn fp16(v: i32) -> u32 {
    (v << 16) as u32
}

impl Server {
    pub fn xi_start(&mut self) {
        self.xi.labels = ["Button Left", "Button Middle", "Button Right", "Button Wheel Up", "Button Wheel Down", "Button Horiz Wheel Left", "Button Horiz Wheel Right"].iter().map(|n| self.atom(n.as_bytes())).collect();
        self.xi.axes = [self.atom(b"Rel X"), self.atom(b"Rel Y")];
    }

    /// The head of an XInput 2 event.
    fn xi_head(&self, kind: u16, device: u16) -> Wr {
        ev(35, OP).u32(0).u16(kind).u16(device).u32(self.now)
    }

    fn xi_send(&mut self, c: usize, mut w: Wr) {
        let n = (w.0.len().max(32) as u32 - 32) / 4;
        w.0[4..8].copy_from_slice(&n.to_le_bytes());
        self.send(c, w);
    }

    fn xi_mods(&self, w: Wr) -> Wr {
        let i = &self.input;
        w.u32(i.depressed as u32).u32(i.latched as u32).u32(i.locked as u32).u32(i.mods as u32).bytes(&[0, 0, i.group, i.group])
    }

    pub fn xi_device(&mut self, c: usize, win: u32, d: &Dev) {
        // a repeat is one more press, with no release between
        if d.kind == Kind::KeyRelease && d.repeat {
            return;
        }
        let key = matches!(d.kind, Kind::KeyPress | Kind::KeyRelease);
        let dev = if key { KEYBOARD } else { POINTER };
        let (ox, oy) = self.at(win);
        let (x, y) = (self.input.x, self.input.y);
        let w = self.xi_head(d.kind as u16, dev).u32(d.detail as u32).u32(ROOT).u32(win).u32(self.child_of(win));
        let w = w.u32(fp16(x)).u32(fp16(y)).u32(fp16(x - ox)).u32(fp16(y - oy)).u16(1).u16(!key as u16).u16(dev + 2).u16(0).u32((d.repeat as u32) << 16);
        let mut w = self.xi_mods(w).u32(self.input.down << 1);
        if !key {
            // both places, from the screen's corner
            w = w.u32(3).u32(x as u32).u32(0).u32(y as u32).u32(0);
        }
        self.xi_send(c, w);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn xi_cross(&mut self, c: usize, win: u32, kind: u16, mode: u8, detail: u8, child: u32, focus: bool) {
        let dev = if kind >= 9 { KEYBOARD } else { POINTER };
        let (ox, oy) = self.at(win);
        let (x, y) = (self.input.x, self.input.y);
        let w = self.xi_head(kind, dev).u16(dev + 2).u8(mode).u8(detail).u32(ROOT).u32(win).u32(child);
        let w = w.u32(fp16(x)).u32(fp16(y)).u32(fp16(x - ox)).u32(fp16(y - oy)).u8(1).u8(focus as u8).u16(1);
        let w = self.xi_mods(w).u32(self.input.down << 1);
        self.xi_send(c, w);
    }

    /// A raw event (13 key press .. 17 motion) to who asked the root for them.
    pub fn xi_raw(&mut self, kind: u16, detail: u32) {
        let Some(r) = self.windows.get(&ROOT) else { return };
        if r.xi.is_empty() {
            return;
        }
        let key = kind < 15;
        let to: Vec<usize> = r.xi.iter().filter(|x| x.mask & 1 << kind != 0 && x.pointer != key).map(|x| x.client).collect();
        let dev = if key { KEYBOARD } else { POINTER };
        for c in to {
            let mut w = self.xi_head(kind, dev).u32(detail).u16(dev + 2).u16(!key as u16).u32(0).u32(0);
            if !key {
                let (x, y) = (self.input.x as u32, self.input.y as u32);
                w = w.u32(3).u32(x).u32(0).u32(y).u32(0).u32(x).u32(0).u32(y).u32(0);
            }
            self.xi_send(c, w);
        }
    }

    fn one_device(&self, b: Wr, id: u16) -> Wr {
        let (kind, attached, name): (u16, u16, &str) = match id {
            2 => (1, 3, "Virtual core pointer"),
            3 => (2, 2, "Virtual core keyboard"),
            4 => (3, 2, "phai-pointer"),
            _ => (4, 3, "phai-keyboard"),
        };
        let pointer = id % 2 == 0;
        let b = b.u16(id).u16(kind).u16(attached).u16(if pointer { 3 } else { 1 }).u16(name.len() as u16).u8(1).u8(0).bytes(name.as_bytes()).pad();
        if !pointer {
            let b = b.u16(0).u16(2 + 248).u16(5).u16(248);
            return (8..=255u32).fold(b, |b, k| b.u32(k));
        }
        let n = self.xi.labels.len() as u16;
        let mut b = b.u16(1).u16(2 + 1 + n).u16(4).u16(n).u32(self.input.down << 1);
        for l in &self.xi.labels {
            b = b.u32(*l);
        }
        for (i, (most, now)) in [(self.w, self.input.x), (self.h, self.input.y)].into_iter().enumerate() {
            b = b.u16(2).u16(11).u16(4).u16(i as u16).u32(self.xi.axes[i]).u32(0).u32(0).u32(most as u32).u32(0).u32(now as u32).u32(0).u32(1).u8(1).zeros(3);
        }
        b
    }

    fn xi_known(&self, id: u16) -> R<bool> {
        match id {
            0..=5 => Ok(id % 2 == 0),
            _ => bad(ERROR, id as u32),
        }
    }

    pub fn xinput(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        // a mask of any length: events past the first word are none of ours
        fn masks(r: &mut Rd, n: usize) -> R<u32> {
            let v = r.take(n * 4)?;
            Ok(v.first_chunk::<4>().map_or(0, |b| u32::from_le_bytes(*b)))
        }
        let cursor = |s: &Server, id: u32| if id == 0 { Ok(None) } else { s.cursor_of(id).map(Some) };
        match op {
            // XInput 1: GetExtensionVersion, ListInputDevices
            1 => self.reply(c, 1, Wr::default().u16(2).u16(2).u8(1)),
            2 => self.reply(c, 2, Wr::default().u8(0)),
            40 => {
                let (w, _dev) = (r.u32()?, r.u16()?);
                self.win(w)?;
                self.input.hinted_off();
                let (ox, oy) = self.at(w);
                let (x, y) = (self.input.x, self.input.y);
                let b = Wr::default().u32(ROOT).u32(self.child_of(w)).u32(fp16(x)).u32(fp16(y)).u32(fp16(x - ox)).u32(fp16(y - oy)).u8(1).u8(0).u16(1);
                let b = self.xi_mods(b).u32(self.input.down << 1);
                self.reply(c, 0, b);
            }
            // the pointer is not moved by programs; no devices are added or joined
            41 | 43 | 44 | 57 | 58 | 61 => {}
            42 => {
                let (w, cur) = (r.u32()?, r.u32()?);
                let k = cursor(self, cur)?;
                self.win_mut(w)?.cursor = k;
            }
            45 => self.reply(c, 0, Wr::default().u8(1).u8(0).u16(POINTER)),
            46 => {
                let (w, n) = (r.u32()?, r.u16()? as usize);
                r.skip(2)?;
                self.win(w)?;
                for _ in 0..n {
                    let (dev, len) = (r.u16()?, r.u16()? as usize);
                    let m = masks(&mut r, len)?;
                    self.xi_known(dev)?;
                    // the devices behind the masters are heard through them
                    let which: &[bool] = match dev {
                        0 | 1 => &[true, false],
                        2 | 4 => &[true],
                        _ => &[false],
                    };
                    let v = &mut self.win_mut(w)?.xi;
                    v.retain(|x| !(x.client == c && x.device == dev));
                    for p in which {
                        if m != 0 {
                            v.push(XiMask { client: c, pointer: *p, mask: m, device: dev });
                        }
                    }
                }
                // one client's masks for one device are one: said for all and for itself
                self.xi_joined(w, c);
            }
            47 => {
                let (a, b) = (r.u16()?, r.u16()?);
                if a < 2 {
                    return bad(VALUE, a as u32);
                }
                let v = (a, b).min((2, 2));
                if let Some(c) = self.client(c) {
                    c.xi = v;
                }
                self.reply(c, 0, Wr::default().u16(v.0).u16(v.1));
            }
            48 => {
                let dev = r.u16()?;
                self.xi_known(dev)?;
                let ids: Vec<u16> = match dev {
                    0 => vec![2, 3, 4, 5],
                    1 => vec![2, 3],
                    d => vec![d],
                };
                let b = ids.iter().fold(Wr::default().u16(ids.len() as u16).zeros(22), |b, id| self.one_device(b, *id));
                self.reply(c, 0, b);
            }
            49 => {
                let (w, t) = (r.u32()?, r.u32()?);
                self.set_focus(w, 2, t)?;
            }
            50 => {
                let f = self.input.focus;
                self.reply(c, 0, Wr::default().u32(f));
            }
            51 => {
                let (w, t, cur, dev, mode, paired, owner) = (r.u32()?, r.u32()?, r.u32()?, r.u16()?, r.u8()?, r.u8()?, r.u8()?);
                r.skip(1)?;
                let n = r.u16()? as usize;
                let m = masks(&mut r, n)?;
                self.win(w)?;
                let pointer = self.xi_known(dev)?;
                let g = Grab { client: c, window: w, owner_events: owner != 0, cursor: cursor(self, cur)?, xi: Some(m), sync_own: mode == 0, sync_other: paired == 0, ..Default::default() };
                let s = self.grab(!pointer, g, t);
                self.reply(c, 0, Wr::default().u8(s));
            }
            52 => {
                r.u32()?;
                if self.xi_known(r.u16()?)? {
                    if self.input.pointer.as_ref().is_some_and(|g| g.client == c) {
                        self.let_pointer_go();
                    }
                } else if self.input.keyboard.as_ref().is_some_and(|g| g.client == c) {
                    self.let_keyboard_go();
                }
            }
            53 => {
                r.u32()?;
                let pointer = self.xi_known(r.u16()?)?;
                let mode = r.u8()?;
                let m = match (mode, pointer) {
                    (0..=2, true) => mode,
                    (0..=2, false) => mode + 3,
                    (3, true) => 3,
                    (3, false) => 0,
                    (4, _) => 6,
                    (5, _) => 7,
                    _ => return Ok(()),
                };
                self.allow(c, m)?;
            }
            54 => {
                let (_t, w, cur, detail, _dev, mods, n) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u16()?, r.u16()? as usize, r.u16()? as usize);
                let (kind, mode, paired, owner) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?);
                r.skip(2)?;
                let m = masks(&mut r, n)?;
                self.win(w)?;
                let mut failed = vec![];
                for _ in 0..mods {
                    let v = r.u32()?;
                    // what has nothing here (entering, touches) is taken and never happens
                    if kind > 1 {
                        continue;
                    }
                    let g = Grab { client: c, window: w, owner_events: owner != 0, cursor: cursor(self, cur)?, xi: Some(m), sync_own: mode == 0, sync_other: paired == 0, ..Default::default() };
                    let p = Passive { client: c, key: kind == 1, detail: detail as u8, mods: if v >> 31 != 0 { 0x8000 } else { v as u16 }, grab: Rc::new(g) };
                    if detail > 255 || self.grab_later(p).is_err() {
                        failed.push(v);
                    }
                }
                let b = failed.iter().fold(Wr::default().u16(failed.len() as u16).zeros(22), |b, v| b.u32(*v).u8(1).zeros(3));
                self.reply(c, 0, b);
            }
            55 => {
                let (w, detail, _dev, mods, kind) = (r.u32()?, r.u32()?, r.u16()?, r.u16()? as usize, r.u8()?);
                r.skip(3)?;
                self.win(w)?;
                for _ in 0..mods {
                    let v = r.u32()?;
                    if kind < 2 {
                        self.ungrab_later(c, kind == 1, detail as u8, if v >> 31 != 0 { 0x8000 } else { v as u16 }, w)?;
                    }
                }
            }
            56 => self.reply(c, 0, Wr::default().u16(0)),
            59 => self.reply(c, 0, Wr::default().zeros(24)),
            60 => {
                let w = r.u32()?;
                let mut v: Vec<(u16, u32)> = self.win(w)?.xi.iter().filter(|x| x.client == c).map(|x| (x.device, x.mask)).collect();
                v.dedup();
                let b = v.iter().fold(Wr::default().u16(v.len() as u16).zeros(22), |b, (d, m)| b.u16(*d).u16(1).u32(*m));
                self.reply(c, 0, b);
            }
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    /// Several masks of one client on one window: events are sent once, so of two that say the same
    /// device only the joined one answers.
    fn xi_joined(&mut self, w: u32, c: usize) {
        let Some(v) = self.windows.get_mut(&w) else { return };
        for p in [true, false] {
            let all = v.xi.iter().filter(|x| x.client == c && x.pointer == p).fold(0, |a, x| a | x.mask);
            let mut first = true;
            v.xi.retain_mut(|x| {
                if x.client != c || x.pointer != p {
                    return true;
                }
                x.mask = all;
                std::mem::take(&mut first)
            });
        }
    }
}
