//! Connections open at once from each address: one machine cannot hold every slot of a listener.

use std::net::IpAddr;

#[allow(dead_code)] // used by web.rs, which is built on Linux only
/// At most this many of the MAX_CONNECTIONS at once from one address (the admin pages, phaid web.rs): one machine holding every
/// slot open (each up to its deadline) cannot shut the admin pages to everyone else.
pub const PER_ADDRESS: usize = 4;

/// Connections now open, by the address they came from.
#[derive(Default)]
pub struct PerAddress(std::sync::Mutex<std::collections::HashMap<IpAddr, usize>>);

impl PerAddress {
    /// One more from `ip`, unless it has PER_ADDRESS open already. This machine itself is not held
    /// to it: phai-web brings everyone's requests for /phai/ from there, and holds each address to
    /// as many (its places.rs).
    pub fn take(&self, ip: IpAddr) -> bool {
        if ip.is_loopback() {
            return true;
        }
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let n = m.entry(ip).or_insert(0);
        if *n >= PER_ADDRESS {
            return false;
        }
        *n += 1;
        true
    }

    /// One from `ip` closed; an address with none left is forgotten (the map never grows).
    pub fn give(&self, ip: IpAddr) {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = m.get_mut(&ip) {
            *n -= 1;
            if *n == 0 {
                m.remove(&ip);
            }
        }
    }
}

#[cfg(test)]
mod per_address_tests {
    use super::*;
    use std::net::IpAddr;

    #[test]
    fn limits_one_address_cannot_hold_every_slot() {
        let per = PerAddress::default();
        let a: IpAddr = "10.0.0.9".parse().unwrap();
        let b: IpAddr = "10.0.0.10".parse().unwrap();
        assert!((0..PER_ADDRESS).all(|_| per.take(a)));
        assert!(!per.take(a), "a fifth from the same address");
        assert!(per.take(b), "another address still gets in");
        per.give(a);
        assert!(per.take(a), "a slot back once one closed");
        for _ in 0..PER_ADDRESS {
            per.give(a);
        }
        per.give(b);
        let own: IpAddr = "127.0.0.1".parse().unwrap();
        assert!((0..100).all(|_| per.take(own)), "phai-web brings everyone from this machine");
        (0..100).for_each(|_| per.give(own));
        assert!(per.0.lock().unwrap().is_empty(), "closed addresses are forgotten");
    }
}
