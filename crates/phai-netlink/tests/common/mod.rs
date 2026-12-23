//! A model IP stack for the tests: links, addresses and routes in vectors, the errors rtnetlink(7) gives.
#![allow(dead_code)]

use phai_netlink::route::*;
use phai_netlink::*;

#[derive(Default)]
pub struct Model {
    pub generation: u64,
    pub links: Vec<Link>,
    pub addrs: Vec<Address>,
    pub routes: Vec<Route>,
}

impl Model {
    pub fn new() -> Model {
        let eth = |index: u32, name: &[u8]| Link {
            index,
            name: name.to_vec(),
            kind: 1,
            flags: 0x1002,
            mtu: 1500,
            mac: Some([0x52, 0x54, 0, 0x12, 0x34, index as u8]),
            broadcast: Some([0xff; 6]),
            operstate: 2,
        };
        let lo = Link { index: 1, name: b"lo".to_vec(), kind: 772, flags: 0x49, mtu: 65536, mac: None, broadcast: None, operstate: 0 };
        Model { generation: 1, links: vec![lo, eth(2, b"eth0"), eth(3, b"eth1")], addrs: vec![], routes: vec![] }
    }
}

impl Stack for Model {
    fn generation(&self) -> u64 {
        self.generation
    }
    fn link(&self, i: usize) -> Option<Link> {
        self.links.get(i).cloned()
    }
    fn link_by_index(&self, index: u32) -> Option<Link> {
        self.links.iter().find(|l| l.index == index).cloned()
    }
    fn set_link(&mut self, index: u32, c: LinkChange) -> Result<(), i32> {
        let l = self.links.iter_mut().find(|l| l.index == index).ok_or(ENODEV)?;
        if let Some(up) = c.up {
            l.flags = if up { l.flags | 1 } else { l.flags & !1 };
        }
        if let Some(m) = c.mtu {
            if !(68..=65536).contains(&m) {
                return Err(EINVAL);
            }
            l.mtu = m;
        }
        self.generation += 1;
        Ok(())
    }
    fn address(&self, i: usize) -> Option<Address> {
        self.addrs.get(i).cloned()
    }
    fn add_address(&mut self, a: &Address, how: Create) -> Result<(), i32> {
        self.link_by_index(a.index).ok_or(ENODEV)?;
        let same = |x: &Address| x.index == a.index && x.local == a.local && x.prefix == a.prefix;
        if let Some(x) = self.addrs.iter_mut().find(|x| same(x)) {
            if how.excl || !how.replace {
                return Err(EEXIST);
            }
            *x = a.clone();
        } else {
            if !how.create {
                return Err(ENOENT);
            }
            self.addrs.push(a.clone());
        }
        self.generation += 1;
        Ok(())
    }
    fn del_address(&mut self, a: &Address) -> Result<(), i32> {
        let n = self.addrs.len();
        self.addrs.retain(|x| !(x.index == a.index && x.local == a.local && x.prefix == a.prefix));
        if self.addrs.len() == n {
            return Err(EADDRNOTAVAIL);
        }
        self.generation += 1;
        Ok(())
    }
    fn route(&self, i: usize) -> Option<Route> {
        self.routes.get(i).cloned()
    }
    fn add_route(&mut self, r: &Route, how: Create) -> Result<(), i32> {
        if let Some(o) = r.oif {
            self.link_by_index(o).ok_or(ENODEV)?;
        }
        let same = |x: &Route| x.table == r.table && x.dst == r.dst && x.dst_len == r.dst_len && x.priority == r.priority;
        if let Some(x) = self.routes.iter_mut().find(|x| same(x)) {
            if how.excl || !how.replace {
                return Err(EEXIST);
            }
            *x = r.clone();
        } else {
            if !how.create {
                return Err(ENOENT);
            }
            self.routes.push(r.clone());
        }
        self.generation += 1;
        Ok(())
    }
    fn del_route(&mut self, r: &Route) -> Result<(), i32> {
        let n = self.routes.len();
        self.routes.retain(|x| {
            !(x.dst == r.dst
                && x.dst_len == r.dst_len
                && (r.table == 0 || x.table == r.table)
                && (r.gateway.is_none() || x.gateway == r.gateway)
                && (r.oif.is_none() || x.oif == r.oif)
                && (r.priority == 0 || x.priority == r.priority))
        });
        if self.routes.len() == n {
            return Err(3); // ESRCH
        }
        self.generation += 1;
        Ok(())
    }
}

/// Every answer waiting, read with a big buffer: each message's (type, flags, seq, error or payload).
pub fn drain(s: &mut Socket, m: &Model) -> Vec<(Header, Vec<u8>)> {
    let mut out = vec![];
    while let Ok(r) = s.recv(m, 1 << 16) {
        assert!(!r.truncated);
        for x in Messages::new(&r.bytes) {
            let x = x.expect("the kernel side writes only whole messages");
            out.push((x.header, x.payload.to_vec()));
        }
    }
    out
}

pub fn errno_of(payload: &[u8]) -> i32 {
    -parse_error(payload).unwrap().0
}
