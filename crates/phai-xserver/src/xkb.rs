//! XKB: the keyboard's map told in full (types, keysyms by group and level, names), its state, and
//! repeats told apart. A program may ask all; what it sets is taken and not used, for the keyboard
//! is the desktop's.

use crate::keymap::Map;
use crate::server::*;
use crate::wire::*;

pub const OP: u8 = 133;
pub const EVENT: u8 = 68;
const DEVICE: u8 = 3;

/// Virtual modifiers, by the names toolkits look for, and the real one each is.
const VMODS: [(&str, u8); 4] = [("NumLock", 0x10), ("Alt", 8), ("Meta", 8), ("Super", 0x40)];
const LEDS: [(&str, u8); 3] = [("Caps Lock", 2), ("Num Lock", 0x10), ("Scroll Lock", 0)];

#[derive(Default)]
pub struct Xkb {
    pub map: Map,
    text: String,
}

/// What a client asked to hear, by event, each with its details.
#[derive(Default)]
pub struct PerClient {
    pub on: [u32; 12],
    pub detectable: bool,
}

impl Xkb {
    /// The lamps lit, as bits in [`LEDS`]' order.
    pub fn leds(&self, locked: u8) -> u32 {
        LEDS.iter().enumerate().filter(|(_, l)| l.1 & locked != 0).fold(0, |a, (i, _)| a | 1 << i)
    }

    fn vmods(&self, k: u8) -> u16 {
        let real = self.map.keys[k as usize].mods & !7;
        VMODS.iter().enumerate().filter(|(_, v)| v.1 & real != 0).fold(0, |a, (i, _)| a | 1 << i)
    }

    /// The map's parts asked for (GetMap's answer from its second byte's fields on).
    fn parts(&self, present: u16) -> Wr {
        let m = &self.map;
        let on = |b: u16| present & b != 0;
        let keys: Vec<u8> = (8..=255).collect();
        let n = keys.len() as u8;
        let vm: Vec<(u8, u16)> = keys.iter().map(|k| (*k, self.vmods(*k))).filter(|v| v.1 != 0).collect();
        let mm: Vec<(u8, u8)> = keys.iter().map(|k| (*k, m.keys[*k as usize].mods)).filter(|v| v.1 != 0).collect();
        // a key that is a modifier says what it does; the rest do nothing
        let acts: Vec<(u8, usize)> = keys.iter().map(|k| (*k, if m.keys[*k as usize].mods != 0 { m.keys[*k as usize].groups.iter().map(|g| g.1.len()).max().unwrap_or(0) * m.keys[*k as usize].groups.len() } else { 0 })).collect();
        let width = |k: u8| m.keys[k as usize].groups.iter().map(|g| g.1.len()).max().unwrap_or(0);
        let total = |on: bool, n: usize| if on { n as u16 } else { 0 };
        let syms: usize = keys.iter().map(|k| width(*k) * m.keys[*k as usize].groups.len()).sum();
        let first = |on: bool| if on { 8 } else { 0 };
        let count = |on: bool| if on { n } else { 0 };
        let mut w = Wr::default().zeros(2).u8(8).u8(255).u16(present).u8(0).u8(if on(1) { m.types.len() as u8 } else { 0 }).u8(m.types.len() as u8);
        w = w.u8(first(on(2))).u16(total(on(2), syms)).u8(count(on(2)));
        w = w.u8(first(on(16))).u16(total(on(16), acts.iter().map(|a| a.1).sum())).u8(count(on(16)));
        w = w.u8(first(on(32))).u8(count(on(32))).u8(0);
        w = w.u8(first(on(8))).u8(count(on(8))).u8(0);
        w = w.u8(first(on(4))).u8(count(on(4))).u8(if on(4) { mm.len() as u8 } else { 0 });
        w = w.u8(first(on(128))).u8(count(on(128))).u8(if on(128) { vm.len() as u8 } else { 0 });
        w = w.u8(0).u16(if on(64) { (1 << VMODS.len()) - 1 } else { 0 });
        if on(1) {
            for t in &m.types {
                w = w.u8(t.mods).u8(t.mods).u16(0).u8(t.levels).u8(t.map.len() as u8).u8(0).u8(0);
                for (mods, l) in &t.map {
                    w = w.u8(1).u8(*mods).u8(*l).u8(*mods).u16(0).zeros(2);
                }
            }
        }
        if on(2) {
            for k in &keys {
                let (g, wide) = (&m.keys[*k as usize].groups, width(*k));
                for i in 0..4 {
                    w = w.u8(g.get(i).map_or(0, |g| g.0));
                }
                w = w.u8(g.len() as u8).u8(wide as u8).u16((wide * g.len()) as u16);
                for g in g {
                    for l in 0..wide {
                        w = w.u32(g.1.get(l).copied().unwrap_or(0));
                    }
                }
            }
        }
        if on(16) {
            for (_, n) in &acts {
                w = w.u8(*n as u8);
            }
            w = w.pad();
            for (k, n) in &acts {
                let mods = m.keys[*k as usize].mods;
                // SetMods, or LockMods for what stays
                let kind = if mods & 0x12 != 0 { 3 } else { 1 };
                for _ in 0..*n {
                    w = w.bytes(&[kind, 0, mods, mods, 0, 0, 0, 0]);
                }
            }
        }
        if on(64) {
            for v in VMODS {
                w = w.u8(v.1);
            }
            w = w.pad();
        }
        if on(4) {
            for (k, v) in &mm {
                w = w.u8(*k).u8(*v);
            }
            w = w.pad();
        }
        if on(128) {
            for (k, v) in &vm {
                w = w.u8(*k).u8(0).u16(*v);
            }
        }
        w
    }
}

impl Server {
    pub fn xkb_start(&mut self) {}

    pub fn xkb_window_gone(&mut self, _w: u32) {}

    /// The keyboard's map, as the desktop gave it.
    pub fn keymap(&mut self, text: &str) {
        if text == self.xkb.text {
            return;
        }
        let Some(m) = Map::parse(text) else { return };
        (self.xkb.map, self.xkb.text) = (m, text.to_string());
        let now = self.now;
        for c in 1..self.clients.len() {
            let Some(cl) = self.client(c) else { continue };
            let (new, map) = (cl.xkb.on[0], cl.xkb.on[1]);
            if new != 0 {
                self.send(c, ev(EVENT, 0).u32(now).bytes(&[DEVICE, DEVICE, 8, 255, 8, 255, OP, 0]).u16(1));
            }
            if map != 0 {
                let n = self.xkb.map.types.len() as u8;
                self.send(c, ev(EVENT, 1).u32(now).bytes(&[DEVICE, 0]).u16(0xff).bytes(&[8, 255, 0, n, 8, 248, 8, 248, 8, 248, 8, 248, 8, 248, 8, 248]).u16(15));
            }
            // MappingNotify: modifiers, then the keyboard
            self.send(c, ev(34, 0).bytes(&[0, 0, 0]));
            self.send(c, ev(34, 0).bytes(&[1, 8, 248]));
        }
    }

    /// Modifiers or the group changed from `was` (down, latched, locked, group).
    pub fn xkb_state_told(&mut self, was: (u8, u8, u8, u8)) {
        let i = &self.input;
        let mut changed = 0u32;
        for (bit, on) in [(1, was.0 | was.1 | was.2 != i.mods), (2, was.0 != i.depressed), (4, was.1 != i.latched), (8, was.2 != i.locked), (0x90, was.3 != i.group)] {
            if on {
                changed |= bit;
            }
        }
        if changed == 0 {
            return;
        }
        if changed & 1 != 0 {
            changed |= 0x1f00;
        }
        let e = ev(EVENT, 2).u32(self.now).bytes(&[DEVICE, i.mods, i.depressed, i.latched, i.locked, i.group]).u16(0).u16(0).bytes(&[i.group, i.mods, i.mods, i.mods, i.mods, i.mods]).u16(((i.down & 0x1f) << 8) as u16).u16(changed as u16).zeros(4);
        let (lamps, before) = (self.xkb.leds(i.locked), self.xkb.leds(was.2));
        let l = ev(EVENT, 4).u32(self.now).bytes(&[DEVICE, 0, 0, 0]).u32(lamps).u32(lamps ^ before);
        for c in 1..self.clients.len() {
            let Some(on) = self.client(c).map(|c| c.xkb.on) else { continue };
            if on[2] & changed != 0 {
                self.send(c, e.clone());
            }
            if on[4] & (lamps ^ before) != 0 {
                self.send(c, l.clone());
            }
        }
    }

    fn led_map(w: Wr, i: usize) -> Wr {
        let m = LEDS[i].1;
        // lit by the modifiers locked
        w.bytes(&[0, 0, 0, if m == 0 { 0 } else { 4 }, m, m]).u16(0).u32(0)
    }

    fn xkb_names(&mut self, which: u32) -> Wr {
        let which = which & 0x1bf7;
        let on = |b: u32| which & b != 0;
        let types: Vec<(String, Vec<String>)> = self.xkb.map.types.iter().map(|t| (t.name.clone(), t.names.clone())).collect();
        let groups = self.xkb.map.groups.clone();
        let levels: usize = types.iter().map(|t| t.1.len()).sum();
        let mut w = Wr::default().u32(which).u8(8).u8(255).u8(types.len() as u8).u8(if on(1 << 12) { ((1u16 << groups.len()) - 1) as u8 } else { 0 });
        w = w.u16(if on(1 << 11) { (1 << VMODS.len()) - 1 } else { 0 }).u8(8).u8(248).u32(if on(1 << 8) { 7 } else { 0 }).u8(0).u8(0).u16(levels as u16).zeros(4);
        for (bit, name) in [(1, "phai"), (2, ""), (4, "phai"), (8, "phai"), (0x10, "phai"), (0x20, "phai")] {
            if on(bit) {
                w = w.u32(self.atom(name.as_bytes()));
            }
        }
        let name = |s: &mut Server, n: &str| if n.is_empty() { 0 } else { s.atom(n.as_bytes()) };
        if on(0x40) {
            for t in &types {
                w = w.u32(name(self, &t.0));
            }
        }
        if on(0x80) {
            for t in &types {
                w = w.u8(t.1.len() as u8);
            }
            w = w.pad();
            for n in types.iter().flat_map(|t| &t.1) {
                w = w.u32(name(self, n));
            }
        }
        if on(1 << 8) {
            for l in LEDS {
                w = w.u32(name(self, l.0));
            }
        }
        if on(1 << 11) {
            for v in VMODS {
                w = w.u32(name(self, v.0));
            }
        }
        if on(1 << 12) {
            for g in &groups {
                w = w.u32(name(self, g));
            }
        }
        if on(1 << 9) {
            for k in &self.xkb.map.keys[8..] {
                w = w.bytes(&k.name);
            }
        }
        w
    }

    pub fn xkb_request(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        if op == 0 {
            self.reply(c, 1, Wr::default().u16(1).u16(0));
            return Ok(());
        }
        let _device = r.u16()?;
        match op {
            1 => {
                let (which, clear, all, map_affect, map) = (r.u16()?, r.u16()?, r.u16()?, r.u16()? as u32, r.u16()? as u32);
                let mut on = self.client(c).map_or([0; 12], |c| c.xkb.on);
                for (i, on) in on.iter_mut().enumerate().filter(|(i, _)| which & 1 << i != 0) {
                    let bit = 1 << i;
                    if clear & bit != 0 {
                        *on = 0;
                    } else if all & bit != 0 {
                        *on = u32::MAX;
                    } else if i == 1 {
                        *on = *on & !map_affect | map & map_affect;
                    } else {
                        let (a, v) = match i {
                            3..=5 => (r.u32()?, r.u32()?),
                            7..=9 => (r.u8()? as u32, r.u8()? as u32),
                            _ => (r.u16()? as u32, r.u16()? as u32),
                        };
                        *on = *on & !a | v & a;
                    }
                }
                if let Some(c) = self.client(c) {
                    c.xkb.on = on;
                }
            }
            4 => {
                let i = &self.input;
                let b = Wr::default().bytes(&[i.mods, i.depressed, i.latched, i.locked, i.group, i.group]).u16(0).u16(0).bytes(&[i.mods; 5]).u8(0).u16(((i.down & 0x1f) << 8) as u16);
                self.reply(c, DEVICE, b);
            }
            6 => {
                let n = self.xkb.map.groups.len() as u8;
                let (after, every) = (self.input.repeat_after as u16, self.input.repeat_every as u16);
                let mut b = Wr::default().bytes(&[1, n, 0, 0, 0, 0, 0, 0]).u16(0).u16(0).u16(after).u16(every).u16(300).u16(300).u16(160).u16(40).u16(30).u16(30).u16(500).u16(0).u16(120).u16(0).u16(0).zeros(2).u32(0).u32(0).u32(1);
                let mut keys = [0u8; 32];
                for k in 8..=255u8 {
                    keys[k as usize / 8] |= (self.xkb.map.repeats(k) as u8) << (k % 8);
                }
                b = b.bytes(&keys);
                self.reply(c, DEVICE, b);
            }
            8 => {
                let (full, partial) = (r.u16()?, r.u16()?);
                let b = self.xkb.parts((full | partial) & 0xff);
                self.reply(c, DEVICE, b);
            }
            10 => {
                let groups = r.u8()? & 0xf;
                let b = Wr::default().u8(groups).u8(0).u16(0).u16(0).u16(0).zeros(16).zeros(4 * groups.count_ones() as usize);
                self.reply(c, DEVICE, b);
            }
            12 => {
                let l = self.xkb.leds(self.input.locked);
                self.reply(c, DEVICE, Wr::default().u32(l));
            }
            13 => {
                r.skip(2)?;
                let which = r.u32()?;
                let mut b = Wr::default().u32(which).u32(7).u8(32).zeros(15);
                for i in (0..32).filter(|i| which & 1 << i != 0) {
                    b = if i < LEDS.len() { Self::led_map(b, i) } else { b.zeros(12) };
                }
                self.reply(c, DEVICE, b);
            }
            15 => {
                r.skip(6)?;
                let a = r.u32()?;
                self.need_atom(a)?;
                let name = self.atom_names[a as usize].clone();
                let i = LEDS.iter().position(|l| l.0.as_bytes() == name);
                let on = i.is_some_and(|i| self.xkb.leds(self.input.locked) & 1 << i != 0);
                let b = Wr::default().u32(a).u8(i.is_some() as u8).u8(on as u8).u8(i.is_some() as u8).u8(i.unwrap_or(0) as u8);
                let b = Self::led_map(b, i.unwrap_or(2)).u8(1);
                self.reply(c, DEVICE, b);
            }
            17 => {
                r.skip(2)?;
                let b = self.xkb_names(r.u32()?);
                self.reply(c, DEVICE, b);
            }
            19 => {
                r.skip(2)?;
                let a = r.u32()?;
                self.reply(c, DEVICE, Wr::default().u32(a).u8(0));
            }
            21 => {
                r.skip(2)?;
                let (change, value) = (r.u32()?, r.u32()?);
                let Some(cl) = self.client(c) else { return Ok(()) };
                if change & 1 != 0 {
                    cl.xkb.detectable = value & 1 != 0;
                }
                let now = cl.xkb.detectable as u32;
                self.reply(c, DEVICE, Wr::default().u32(1).u32(now).u32(0).u32(0));
            }
            22 => self.reply(c, DEVICE, Wr::default()),
            23 => self.reply(c, DEVICE, Wr::default().bytes(&[8, 255, 0, 0])),
            // which device is the core keyboard, asked by Qt and xkbcommon: no buttons, no lamps of its own
            24 => {
                let (what, _all, first, n) = (r.u16()?, r.u8()?, r.u8()?, r.u8()?);
                let b = Wr::default().u16(0).u16(0).u16(what & 0x1f).u16(0).bytes(&[first, n, 0, 0, 0, 0]).u16(0x400).u16(0x400).zeros(2).u32(0).u16(0);
                self.reply(c, DEVICE, b);
            }
            3 => self.bells = self.bells.saturating_add(1),
            // what would change the keyboard
            5 | 7 | 9 | 11 | 14 | 16 | 18 | 20 | 25 => {}
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }
}
