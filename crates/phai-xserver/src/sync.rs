//! SYNC: counters, alarms on them, fences, and waiting for either. One counter is the server's own:
//! SERVERTIME.

use crate::server::*;
use crate::wire::*;

pub const OP: u8 = 136;
pub const EVENT: u8 = 88;
pub const ERROR: u8 = 146;
const SERVERTIME: u32 = 0x53;
const MOST: usize = 4096;

#[derive(Clone)]
pub struct Alarm {
    client: usize,
    /// 0 rising past, 1 falling past, 2 at least, 3 at most.
    test: u8,
    counter: u32,
    value: i64,
    delta: i64,
    events: bool,
    /// 0 active, 1 inactive.
    state: u8,
}

/// What a client waits for: its requests rest until one of these holds.
pub struct Wait {
    counters: Vec<(u32, u8, i64)>,
    fences: Vec<u32>,
}

fn met(test: u8, now: i64, value: i64) -> bool {
    if test == 0 || test == 2 {
        now >= value
    } else {
        now <= value
    }
}

fn wide(w: Wr, v: i64) -> Wr {
    w.u32((v >> 32) as u32).u32(v as u32)
}

fn i64_of(r: &mut Rd) -> R<i64> {
    let (hi, lo) = (r.u32()?, r.u32()?);
    Ok(((hi as u64) << 32 | lo as u64) as i64)
}

impl Server {
    fn counter(&self, id: u32) -> Option<i64> {
        match self.res.get(&id) {
            Some(Res::Counter(v)) => Some(*v),
            _ if id == SERVERTIME => Some(self.now as i64),
            _ => None,
        }
    }

    /// Whether a client still has to wait.
    pub fn waits(&self, w: &Wait) -> bool {
        let counted = w.counters.iter().any(|(c, t, v)| self.counter(*c).is_none_or(|n| met(*t, n, *v)));
        let fenced = w.fences.iter().any(|f| !matches!(self.res.get(f), Some(Res::Fence(false))));
        !counted && !fenced
    }

    /// Alarms on a counter looked at, after it changed.
    fn counted(&mut self, id: u32, was: i64, now: i64) {
        for k in self.alarms.clone() {
            let Some(Res::Alarm(a)) = self.res.get_mut(&k) else { continue };
            if a.counter != id || a.state != 0 || !met(a.test, now, a.value) || a.test == 0 && was >= a.value || a.test == 1 && was <= a.value {
                continue;
            }
            let at = a.value;
            // the next value it rings at: past what the counter says now
            if a.delta == 0 {
                a.state = 1;
            } else {
                let steps = (now as i128 - a.value as i128).div_euclid(a.delta as i128) + 1;
                let next = a.value as i128 + steps * a.delta as i128;
                match i64::try_from(next) {
                    Ok(n) if steps > 0 => a.value = n,
                    _ => a.state = 1,
                }
            }
            let (c, on, state) = (a.client, a.events, a.state);
            if on {
                let e = wide(wide(ev(EVENT + 1, 1).u32(k), now), at).u32(self.now).u8(state);
                self.send(c, e);
            }
        }
    }

    /// Time went on: alarms on the server's own counter.
    pub fn sync_time(&mut self, was: u32) {
        if !self.alarms.is_empty() {
            self.counted(SERVERTIME, was as i64, self.now as i64);
        }
    }

    /// Whether anyone waits for the server's own counter, so that time has to be told as it goes.
    pub fn clocked(&self) -> bool {
        self.alarms.iter().any(|k| matches!(self.res.get(k), Some(Res::Alarm(a)) if a.counter == SERVERTIME && a.state == 0))
            || self.clients.iter().flatten().any(|c| c.wait.as_ref().is_some_and(|w| w.counters.iter().any(|c| c.0 == SERVERTIME)))
    }

    fn alarm_list(&mut self, a: &mut Alarm, r: &mut Rd) -> R {
        let bits = r.u32()?;
        for i in (0..6).filter(|i| bits & 1 << i != 0) {
            match i {
                0 => {
                    a.counter = r.u32()?;
                    if a.counter != 0 && self.counter(a.counter).is_none() {
                        return bad(ERROR, a.counter);
                    }
                }
                1 => {
                    let relative = r.u32()? == 1;
                    if relative && bits & 4 != 0 {
                        // the value follows, and is counted from now
                        a.value = i64_of(&mut Rd::new(r.peek(8)?))?.wrapping_add(self.counter(a.counter).unwrap_or(0));
                        r.skip(8)?;
                    }
                    if relative {
                        continue;
                    }
                    if bits & 4 != 0 {
                        a.value = i64_of(r)?;
                    }
                }
                2 if bits & 2 != 0 => {}
                2 => a.value = i64_of(r)?,
                3 => {
                    a.test = r.u32()? as u8;
                    if a.test > 3 {
                        return bad(VALUE, a.test as u32);
                    }
                }
                4 => a.delta = i64_of(r)?,
                _ => a.events = r.u32()? != 0,
            }
        }
        a.state = (a.counter == 0) as u8;
        if a.delta != 0 && (a.test % 2 == 0) != (a.delta > 0) {
            return bad(MATCH, 0);
        }
        Ok(())
    }

    pub fn sync_request(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        match op {
            0 => self.reply(c, 0, Wr::default().u8(3).u8(1)),
            1 => {
                let b = wide(Wr::default().u32(1).zeros(20).u32(SERVERTIME), 4).u16(10).bytes(b"SERVERTIME");
                self.reply(c, 0, b);
            }
            2 => {
                let id = self.new_id(c, r.u32()?)?;
                let v = i64_of(&mut r)?;
                self.add(id, Res::Counter(v));
            }
            3 | 4 => {
                let id = r.u32()?;
                let v = i64_of(&mut r)?;
                let Some(Res::Counter(n)) = self.res.get_mut(&id) else { return bad(ERROR, id) };
                let was = *n;
                *n = if op == 3 { v } else { n.checked_add(v).ok_or(XErr(VALUE, v as u32))? };
                let now = *n;
                self.counted(id, was, now);
            }
            5 => {
                let id = r.u32()?;
                let Some(v) = self.counter(id) else { return bad(ERROR, id) };
                self.reply(c, 0, wide(Wr::default(), v));
            }
            6 => {
                let id = r.u32()?;
                if !matches!(self.res.get(&id), Some(Res::Counter(_))) {
                    return bad(ERROR, id);
                }
                self.free(id);
            }
            7 => {
                let mut w = Wait { counters: vec![], fences: vec![] };
                if r.left() == 0 || r.left() > 28 * 1024 {
                    return bad(LENGTH, 0);
                }
                while r.left() > 0 {
                    let (id, kind) = (r.u32()?, r.u32()?);
                    let v = i64_of(&mut r)?;
                    let test = r.u32()?;
                    r.skip(8)?;
                    let Some(now) = self.counter(id) else { return bad(ERROR, id) };
                    if test > 3 {
                        return bad(VALUE, test);
                    }
                    w.counters.push((id, test as u8, if kind == 1 { now.wrapping_add(v) } else { v }));
                }
                if let Some(c) = self.client(c) {
                    c.wait = Some(w);
                }
            }
            8 => {
                let id = self.new_id(c, r.u32()?)?;
                if self.alarms.len() >= MOST {
                    return bad(ALLOC, id);
                }
                let mut a = Alarm { client: c, test: 2, counter: 0, value: 0, delta: 1, events: true, state: 0 };
                self.alarm_list(&mut a, &mut r)?;
                self.alarms.push(id);
                self.add(id, Res::Alarm(a));
                self.alarm_now(id);
            }
            9 => {
                let id = r.u32()?;
                let Some(Res::Alarm(a)) = self.res.get(&id) else { return bad(ERROR + 1, id) };
                let mut a = a.clone();
                self.alarm_list(&mut a, &mut r)?;
                self.res.insert(id, Res::Alarm(a));
                self.alarm_now(id);
            }
            10 => {
                let id = r.u32()?;
                let Some(Res::Alarm(a)) = self.res.get(&id) else { return bad(ERROR + 1, id) };
                let b = wide(Wr::default().u32(a.counter).u32(0), a.value).u32(a.test as u32);
                let b = wide(b, a.delta).u8(a.events as u8).u8(a.state).u16(0);
                self.reply(c, 0, b);
            }
            11 => {
                let id = r.u32()?;
                if !matches!(self.res.get(&id), Some(Res::Alarm(_))) {
                    return bad(ERROR + 1, id);
                }
                self.free(id);
            }
            12 => {}
            13 => self.reply(c, 0, Wr::default().u32(0)),
            14 => {
                let (d, id, on) = (r.u32()?, r.u32()?, r.u8()? != 0);
                if !self.windows.contains_key(&d) {
                    self.target(d, false)?;
                }
                self.new_id(c, id)?;
                self.add(id, Res::Fence(on));
            }
            15..=18 => {
                let id = r.u32()?;
                let Some(Res::Fence(f)) = self.res.get_mut(&id) else { return bad(ERROR + 2, id) };
                match op {
                    15 => *f = true,
                    16 if !*f => return bad(MATCH, id),
                    16 => *f = false,
                    17 => self.free(id),
                    _ => {
                        let on = *f as u8;
                        self.reply(c, 0, Wr::default().u8(on));
                    }
                }
            }
            19 => {
                let fences = r.u32s()?;
                if fences.len() > 1024 {
                    return bad(LENGTH, 0);
                }
                if let Some(f) = fences.iter().find(|f| !matches!(self.res.get(f), Some(Res::Fence(_)))) {
                    return bad(ERROR + 2, *f);
                }
                if let Some(c) = self.client(c) {
                    c.wait = (!fences.is_empty()).then_some(Wait { counters: vec![], fences });
                }
            }
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    /// A new alarm whose test already holds rings at once.
    fn alarm_now(&mut self, id: u32) {
        let Some(Res::Alarm(a)) = self.res.get(&id) else { return };
        let (counter, test) = (a.counter, a.test);
        if let (Some(v), 2 | 3) = (self.counter(counter), test) {
            self.counted(counter, v, v);
        }
    }
}
