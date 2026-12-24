//! Wrong passwords counted, so that guessing at the shared folders' door is slow (docs/name-rules.md): for each address, and
//! for each name it tried.
//!
//! What if...
//! - many connections guess at once: a try is counted before its password is looked at ([`Tries::begin`]) and taken back when
//!   it was right, so all of them together have the same few;
//! - Windows first offers the name of its own user, which nobody here has: that name is held, not the next one the person types;
//! - someone with a right password signs in between guesses at another's: only their own try is taken back;
//! - an IPv6 client changes its address: its /64 is counted, which is one line's;
//! - very many addresses: at most [`ADDRESSES`] are remembered, the oldest forgotten first; at most [`FROM_ONE`] names each.
use std::net::{IpAddr, Ipv6Addr};
use std::sync::Mutex;

/// Wrong ones let through for one name from one address in [`WINDOW`] seconds.
pub const OF_A_NAME: u32 = 10;
/// The same for all names together.
pub const FROM_ONE: u32 = 60;
pub const WINDOW: u64 = 300;
const ADDRESSES: usize = 4096;

struct Seen {
    from: IpAddr,
    since: u64,
    names: Vec<(String, u32)>,
}

#[derive(Default)]
pub struct Tries(Mutex<Vec<Seen>>);

/// The address as it is counted.
fn line_of(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(a) => IpAddr::V6(Ipv6Addr::from(u128::from(a) >> 64 << 64)),
        v4 => v4,
    }
}

impl Tries {
    /// A try for `name` (as [`phai_sys::login::typed`] gives it; "" for all that is nobody's) from `ip` at `now` (seconds).
    /// False: too many wrong ones, and this one is not looked at.
    pub fn begin(&self, ip: IpAddr, name: &str, now: u64) -> bool {
        let from = line_of(ip);
        let mut t = self.0.lock().unwrap_or_else(|e| e.into_inner());
        t.retain(|s| now.saturating_sub(s.since) < WINDOW);
        let i = t.iter().position(|s| s.from == from).unwrap_or_else(|| {
            if t.len() >= ADDRESSES {
                t.remove(0);
            }
            t.push(Seen { from, since: now, names: Vec::new() });
            t.len() - 1
        });
        let s = &mut t[i];
        if s.names.iter().map(|n| n.1).sum::<u32>() >= FROM_ONE {
            return false;
        }
        match s.names.iter_mut().find(|n| n.0 == name) {
            Some(n) if n.1 >= OF_A_NAME => return false,
            Some(n) => n.1 += 1,
            None => s.names.push((name.to_string(), 1)),
        }
        true
    }

    /// The try [`Tries::begin`] counted was right.
    pub fn right(&self, ip: IpAddr, name: &str) {
        let from = line_of(ip);
        let mut t = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = t.iter_mut().find(|s| s.from == from) {
            if let Some(n) = s.names.iter_mut().find(|n| n.0 == name) {
                n.1 = n.1.saturating_sub(1);
            }
            s.names.retain(|n| n.1 > 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn a_name_is_held_after_ten_wrong_ones_and_let_go_after_the_window() {
        let (t, a) = (Tries::default(), ip("192.168.0.5"));
        for _ in 0..OF_A_NAME {
            assert!(t.begin(a, "kirati", 100));
        }
        assert!(!t.begin(a, "kirati", 100 + WINDOW - 1));
        assert!(!t.begin(ip("::ffff:192.168.0.5"), "kirati", 101), "the same address, written as IPv6");
        assert!(t.begin(a, "noi", 101), "another person at the same computer");
        assert!(t.begin(ip("192.168.0.6"), "kirati", 101), "the person at their own computer");
        assert!(t.begin(a, "kirati", 100 + WINDOW));
    }

    #[test]
    fn a_right_one_takes_back_only_itself() {
        let (t, a) = (Tries::default(), ip("192.168.0.5"));
        for _ in 0..500 {
            assert!(t.begin(a, "noi", 1));
            t.right(a, "noi");
        }
        for i in 0..OF_A_NAME {
            assert!(t.begin(a, "kirati", 1), "{i}");
            assert!(t.begin(a, "noi", 1));
            t.right(a, "noi");
        }
        assert!(!t.begin(a, "kirati", 1));
    }

    #[test]
    fn many_names_and_many_addresses_stay_bounded() {
        let (t, a) = (Tries::default(), ip("2001:db8::1"));
        let let_in = (0..1000).filter(|i| t.begin(ip(&format!("2001:db8::{i:x}")), &format!("n{i}"), 1)).count();
        assert_eq!(let_in, FROM_ONE as usize);
        assert!(!t.begin(a, "x", 1));
        for i in 0..ADDRESSES as u32 + 100 {
            t.begin(IpAddr::V4(i.into()), "x", 1);
        }
        assert_eq!(t.0.lock().unwrap().len(), ADDRESSES);
    }
}
