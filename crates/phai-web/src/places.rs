//! Who holds the server's connections (docs/web.md): [`USUAL`] places for everyone, and [`EXTRA`]
//! beside them where a request is heard and only the admin pages (`/phai/`) are answered at once,
//! so a full web server can still be managed. While there is room no address is counted against;
//! from [`CROWDED`] on, one that holds [`PER_ADDRESS`] gets no more.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Connections answered at once, a thread each.
pub const USUAL: usize = 256;
/// Places beside them: a request's head is read there; `/phai/` is answered, others wait.
pub const EXTRA: usize = 64;
/// At most this many wait in the extra places, so some are always left to hear a request for `/phai/`.
pub const WAITING: usize = 40;
/// From this many connections on, each address is held to [`PER_ADDRESS`] (three quarters).
pub const CROWDED: usize = USUAL / 4 * 3;
/// A browser opens about 6 to a site; an office behind one address (NAT) has many browsers.
pub const PER_ADDRESS: usize = 64;
/// Requests for `/phai/` at once from one address (phaid answers 32 in all).
pub const PHAI_PER_ADDRESS: usize = 4;

#[derive(Default)]
struct Held {
    usual: usize,
    extra: usize,
    waiting: usize,
    by: HashMap<IpAddr, usize>,
    phai: HashMap<IpAddr, usize>,
}

/// The places; one for the whole server.
#[derive(Default)]
pub struct Places {
    held: Mutex<Held>,
    changed: Condvar,
}

/// Why a connection got no place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum No {
    /// Every place is held: it may be tried again when one is given back.
    Full,
    /// Its address holds as many as it may while the server is crowded.
    Address,
}

/// One connection's place, given back when dropped (a thread that panics too).
pub struct Seat {
    places: Arc<Places>,
    ip: IpAddr,
    usual: Mutex<bool>,
}

fn less(m: &mut HashMap<IpAddr, usize>, ip: IpAddr) {
    if let Some(n) = m.get_mut(&ip) {
        *n -= 1;
        // forgotten at none: the map never grows past the places
        if *n == 0 {
            m.remove(&ip);
        }
    }
}

impl Places {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A place for a connection from `ip`. This machine's own programs (loopback) are not held to
    /// [`PER_ADDRESS`]: a proxy or tunnel of the office's in front brings everyone from there.
    pub fn come(self: &Arc<Places>, ip: IpAddr) -> Result<Seat, No> {
        let mut h = self.lock();
        let all = h.usual + h.extra;
        if all >= CROWDED && !ip.is_loopback() && h.by.get(&ip).is_some_and(|n| *n >= PER_ADDRESS) {
            return Err(No::Address);
        }
        if all >= USUAL + EXTRA {
            return Err(No::Full);
        }
        // those already waiting go before one that comes now
        let usual = h.usual < USUAL && (h.usual + h.waiting < USUAL || h.extra >= EXTRA);
        if !usual && h.extra >= EXTRA {
            return Err(No::Full);
        }
        if usual {
            h.usual += 1;
        } else {
            h.extra += 1;
        }
        *h.by.entry(ip).or_insert(0) += 1;
        Ok(Seat { places: self.clone(), ip, usual: Mutex::new(usual) })
    }

    /// Connections now held, usual and extra.
    pub fn now(&self) -> (usize, usize) {
        let h = self.lock();
        (h.usual, h.extra)
    }
}

impl Seat {
    /// For a request that is not for `/phai/`: a usual place, waited for at most `wait` when this
    /// one is extra. False: none came, or too many wait already (then at once).
    pub fn settle(&self, wait: Duration) -> bool {
        let mut mine = self.usual.lock().unwrap_or_else(|e| e.into_inner());
        if *mine {
            return true;
        }
        let until = Instant::now() + wait;
        let mut h = self.places.lock();
        if h.usual >= USUAL {
            if h.waiting >= WAITING {
                return false;
            }
            h.waiting += 1;
            while h.usual >= USUAL {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    h.waiting -= 1;
                    return false;
                }
                h = self.places.changed.wait_timeout(h, left).unwrap_or_else(|e| e.into_inner()).0;
            }
            h.waiting -= 1;
        }
        h.usual += 1;
        h.extra -= 1;
        *mine = true;
        true
    }

    /// For a request for `/phai/`: one of its address's [`PHAI_PER_ADDRESS`], waited for at most
    /// `wait`; held until the answer is dropped.
    pub fn phai(&self, wait: Duration) -> Option<Phai<'_>> {
        let until = Instant::now() + wait;
        let mut h = self.places.lock();
        while h.phai.get(&self.ip).is_some_and(|n| *n >= PHAI_PER_ADDRESS) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            h = self.places.changed.wait_timeout(h, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        *h.phai.entry(self.ip).or_insert(0) += 1;
        Some(Phai(self))
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let usual = *self.usual.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = self.places.lock();
        if usual {
            h.usual -= 1;
        } else {
            h.extra -= 1;
        }
        less(&mut h.by, self.ip);
        drop(h);
        self.places.changed.notify_all();
    }
}

/// A request for `/phai/` being answered.
pub struct Phai<'a>(&'a Seat);

impl Drop for Phai<'_> {
    fn drop(&mut self) {
        less(&mut self.0.places.lock().phai, self.0.ip);
        self.0.places.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: usize) -> IpAddr {
        IpAddr::from([10, 0, (n >> 8) as u8, n as u8])
    }

    /// With room, one address may hold more than PER_ADDRESS (an office behind one address);
    /// crowded, it gets no more while others do.
    #[test]
    fn an_address_is_held_back_only_when_crowded() {
        let p = Arc::new(Places::default());
        let mut one: Vec<Seat> = (0..CROWDED).map(|_| p.come(ip(1)).ok().expect("room")).collect();
        assert_eq!(p.come(ip(1)).err(), Some(No::Address));
        let others: Vec<Seat> = (0..PER_ADDRESS).map(|_| p.come(ip(2)).ok().expect("another address")).collect();
        assert_eq!(p.come(ip(2)).err(), Some(No::Address));
        assert_eq!(p.now(), (USUAL, 0));
        let own = p.come(IpAddr::from([127, 0, 0, 1])).ok().expect("this machine's own");
        // under the line again: no address is counted against
        one.truncate(CROWDED - 1 - PER_ADDRESS - 1);
        assert!(p.come(ip(2)).is_ok());
        drop((one, others, own));
        assert_eq!(p.now(), (0, 0));
        let h = p.lock();
        assert!(h.by.is_empty() && h.phai.is_empty() && h.waiting == 0, "nothing left behind");
    }

    /// Full: `/phai/` is still heard, others wait for a place or are told in time.
    #[test]
    fn the_admin_pages_have_places_when_full() {
        let p = Arc::new(Places::default());
        let mut full: Vec<Seat> = (0..USUAL).map(|n| p.come(ip(n)).ok().unwrap()).collect();
        assert!(full.iter().all(|s| s.settle(Duration::ZERO)));
        let admin = p.come(ip(900)).ok().expect("an extra place");
        assert!(admin.phai(Duration::ZERO).is_some());
        let t = Instant::now();
        assert!(!admin.settle(Duration::from_millis(50)), "no usual place");
        assert!(t.elapsed() >= Duration::from_millis(50));
        // one that waits has the place given back, before one that comes later
        let waits = Arc::new(p.come(ip(901)).ok().unwrap());
        let w = waits.clone();
        let t = std::thread::spawn(move || w.settle(Duration::from_secs(20)));
        while p.lock().waiting == 0 {
            std::thread::yield_now();
        }
        full.pop();
        assert!(t.join().unwrap());
        assert_eq!(p.now(), (USUAL, 1));
        // every extra place held: full; a place that comes back is had
        let extra: Vec<Seat> = (0..EXTRA - 1).map(|n| p.come(ip(1000 + n)).ok().unwrap()).collect();
        assert_eq!(p.come(ip(2000)).err(), Some(No::Full));
        drop(extra);
        assert!(p.come(ip(2000)).is_ok());
    }

    /// No more than WAITING wait: the others are told at once, so extra places are left.
    #[test]
    fn those_who_wait_leave_room() {
        let p = Arc::new(Places::default());
        let full: Vec<Seat> = (0..USUAL).map(|n| p.come(ip(n)).ok().unwrap()).collect();
        let t: Vec<_> = (0..WAITING)
            .map(|n| {
                let s = p.come(ip(1000 + n)).ok().unwrap();
                std::thread::spawn(move || s.settle(Duration::from_secs(20)))
            })
            .collect();
        while p.lock().waiting < WAITING {
            std::thread::yield_now();
        }
        let late = p.come(ip(3000)).ok().unwrap();
        let began = Instant::now();
        assert!(!late.settle(Duration::from_secs(20)) && began.elapsed() < Duration::from_secs(5), "told at once");
        assert!(late.phai(Duration::ZERO).is_some());
        drop(full);
        assert!(t.into_iter().all(|t| t.join().unwrap()));
    }

    /// One address cannot hold all of phaid's places.
    #[test]
    fn the_admin_pages_by_address() {
        let p = Arc::new(Places::default());
        let s: Vec<Seat> = (0..PHAI_PER_ADDRESS + 1).map(|_| p.come(ip(1)).ok().unwrap()).collect();
        let mut held: Vec<Phai> = s[1..].iter().map(|s| s.phai(Duration::ZERO).unwrap()).collect();
        assert!(s[0].phai(Duration::from_millis(20)).is_none());
        let other = p.come(ip(2)).ok().unwrap();
        assert!(other.phai(Duration::ZERO).is_some());
        held.pop();
        assert!(s[0].phai(Duration::ZERO).is_some());
    }
}
