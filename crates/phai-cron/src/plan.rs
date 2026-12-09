//! What runs when: each minute's jobs, the clock moved forward or back, summer time, and the jobs
//! caught up after the machine was off. Pure: the clock and the local offset are given, so every
//! case is tested on any machine.

use crate::cal::wall;
use crate::tab::{Schedule, When};

/// How far the clock may move at once and still be "the time going on": a sleep that overslept,
/// a small correction by phai-ntp, summer time. Further is the clock being set (at boot, by
/// hand) or the machine waking after hours: nothing missed is run then (the folders that are
/// caught up have their own way, `catch_up`).
pub const JUMP: i64 = 180;

/// How long a search for a schedule's next (or last) minute goes: 8 years and a day, enough for
/// `0 0 29 2 *` across a century year that is not a leap year (2100).
const SEARCH_DAYS: i64 = 8 * 366 + 1;

/// What a tick saw of the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// the first tick, or a minute or more forward within JUMP
    On,
    /// not yet a new minute
    Still,
    /// back by up to JUMP minutes
    BackALittle,
    /// more than JUMP minutes either way: started afresh from now
    Jumped,
}

/// A job due now, and the wall-clock minute it is due for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    pub job: usize,
    pub at: i64,
}

/// The planner's memory between ticks.
#[derive(Debug, Clone, Default)]
pub struct Planner {
    /// the last UTC minute handled
    last: Option<i64>,
    /// the highest wall-clock minute handled: a fixed job never runs twice for one
    high: i64,
}

impl Planner {
    /// The jobs due at UTC minute `now`, each at most once, in the order of `jobs`. `local`
    /// gives the wall-clock minute of a UTC minute.
    pub fn tick(&mut self, now: i64, local: &dyn Fn(i64) -> i64, jobs: &[&When]) -> (Vec<Due>, Moved) {
        let mut out: Vec<Due> = Vec::new();
        let take = |i: usize, at: i64, out: &mut Vec<Due>| {
            if !out.iter().any(|d| d.job == i) {
                out.push(Due { job: i, at });
            }
        };
        let every = |m: i64, wild_only: bool, fixed_only: bool, out: &mut Vec<Due>| {
            let w = wall(m);
            for (i, j) in jobs.iter().enumerate() {
                if let When::At(s) = j {
                    if (!wild_only || s.wildcard) && (!fixed_only || !s.wildcard) && s.matches(&w) {
                        take(i, m, out);
                    }
                }
            }
        };
        let moved = match self.last {
            None => Moved::Jumped,
            Some(last) if now == last => Moved::Still,
            Some(last) if now > last && now - last <= JUMP => Moved::On,
            Some(last) if now < last && last - now <= JUMP => Moved::BackALittle,
            Some(_) => Moved::Jumped,
        };
        match moved {
            Moved::Still => {}
            Moved::Jumped => {
                let l = local(now);
                every(l, false, false, &mut out);
                self.high = l;
            }
            Moved::BackALittle => {
                // the clock repeats minutes already handled: what runs again and again runs, a
                // fixed job waits until the clock is past where it was
                let l = local(now);
                if l > self.high {
                    every(l, false, false, &mut out);
                    self.high = l;
                } else {
                    every(l, true, false, &mut out);
                }
            }
            Moved::On => {
                let last = self.last.unwrap_or(now - 1);
                for m in last + 1..=now {
                    let l = local(m);
                    if l > self.high {
                        // summer time starting: the wall clock skips minutes; their fixed jobs
                        // (02:30 when 02:00-02:59 never comes) run now, as cronie does
                        if l - self.high > 1 && l - self.high <= JUMP {
                            for g in self.high + 1..l {
                                every(g, false, true, &mut out);
                            }
                        }
                        every(l, false, false, &mut out);
                        self.high = l;
                    } else {
                        // summer time ending (or the clock moved back before): the hour again
                        every(l, true, false, &mut out);
                    }
                }
            }
        }
        if moved != Moved::Still {
            self.last = Some(now);
        }
        (out, moved)
    }
}

/// The first wall-clock minute after `from` that the schedule matches; None if it never does
/// (`0 0 30 2 *`).
pub fn next(s: &Schedule, from: i64) -> Option<i64> {
    let mut m = from + 1;
    let end = from.div_euclid(1440) + SEARCH_DAYS;
    loop {
        let d = m.div_euclid(1440);
        if d > end {
            return None;
        }
        let w = wall(d * 1440);
        if s.month >> w.month & 1 == 1 && s.day(&w) {
            for t in m - d * 1440..1440 {
                if s.hour >> (t / 60) & 1 == 1 && s.minute >> (t % 60) & 1 == 1 {
                    return Some(d * 1440 + t);
                }
            }
        }
        m = (d + 1) * 1440;
    }
}

/// The last wall-clock minute at or before `at` that the schedule matches.
pub fn last(s: &Schedule, at: i64) -> Option<i64> {
    let mut m = at;
    let end = at.div_euclid(1440) - SEARCH_DAYS;
    loop {
        let d = m.div_euclid(1440);
        if d < end {
            return None;
        }
        let w = wall(d * 1440);
        if s.month >> w.month & 1 == 1 && s.day(&w) {
            for t in (0..=m - d * 1440).rev() {
                if s.hour >> (t / 60) & 1 == 1 && s.minute >> (t % 60) & 1 == 1 {
                    return Some(d * 1440 + t);
                }
            }
        }
        m = d * 1440 - 1;
    }
}

/// What to do at start for a folder that is caught up (daily, weekly, monthly).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatchUp {
    /// its time came while the machine was off: run it once, a little after start
    Run,
    /// nothing missed
    Nothing,
    /// no stamp yet (a new machine), or one from a clock that was far ahead: write one for now,
    /// run nothing
    Stamp,
}

/// `stamp`: the wall-clock minute the job last started; `now`: the wall-clock minute now.
pub fn catch_up(s: &Schedule, stamp: Option<i64>, now: i64) -> CatchUp {
    match stamp {
        None => CatchUp::Stamp,
        Some(t) if t > now + 1440 => CatchUp::Stamp,
        Some(t) => match last(s, now) {
            Some(due) if t < due => CatchUp::Run,
            _ => CatchUp::Nothing,
        },
    }
}
