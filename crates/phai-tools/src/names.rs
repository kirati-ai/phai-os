//! People and groups by name and number, from /etc/passwd and /etc/group.

use std::collections::HashMap;

pub struct Person {
    pub name: Vec<u8>,
    pub uid: u32,
    pub gid: u32,
}

#[derive(Default)]
pub struct Names {
    pub people: Vec<Person>,
    /// Each group's name, number and the people named in it.
    pub groups: Vec<(Vec<u8>, u32, Vec<Vec<u8>>)>,
    by_uid: HashMap<u32, usize>,
    by_gid: HashMap<u32, usize>,
}

fn number(b: &[u8]) -> Option<u32> {
    if b.is_empty() || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    // the last number is "leave it" to chown(2), and nobody's
    std::str::from_utf8(b).ok()?.parse().ok().filter(|&n| n != u32::MAX)
}

impl Names {
    pub fn read() -> Names {
        let f = |p: &str| std::fs::read(p).unwrap_or_default();
        Names::parse(&f("/etc/passwd"), &f("/etc/group"))
    }

    pub fn parse(passwd: &[u8], group: &[u8]) -> Names {
        let mut n = Names::default();
        for l in passwd.split(|&b| b == b'\n') {
            let f: Vec<&[u8]> = l.split(|&b| b == b':').collect();
            if let (true, Some(uid), Some(gid)) = (f.len() >= 4 && !f[0].is_empty(), f.get(2).and_then(|v| number(v)), f.get(3).and_then(|v| number(v))) {
                n.by_uid.entry(uid).or_insert(n.people.len());
                n.people.push(Person { name: f[0].to_vec(), uid, gid });
            }
        }
        for l in group.split(|&b| b == b'\n') {
            let f: Vec<&[u8]> = l.split(|&b| b == b':').collect();
            if let (true, Some(gid)) = (f.len() >= 3 && !f[0].is_empty(), f.get(2).and_then(|v| number(v))) {
                let of = f.get(3).map_or(Vec::new(), |m| m.split(|&b| b == b',').filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect());
                n.by_gid.entry(gid).or_insert(n.groups.len());
                n.groups.push((f[0].to_vec(), gid, of));
            }
        }
        n
    }

    pub fn person(&self, uid: u32) -> Option<&[u8]> {
        self.by_uid.get(&uid).map(|&i| self.people[i].name.as_slice())
    }
    pub fn group(&self, gid: u32) -> Option<&[u8]> {
        self.by_gid.get(&gid).map(|&i| self.groups[i].0.as_slice())
    }
    pub fn person_named(&self, name: &[u8]) -> Option<&Person> {
        self.people.iter().find(|p| p.name == name)
    }
    /// The number a name or a number stands for: the name first, as POSIX has it (somebody may be called 1000).
    pub fn uid(&self, s: &[u8]) -> Option<u32> {
        self.person_named(s).map(|p| p.uid).or_else(|| number(s))
    }
    pub fn gid(&self, s: &[u8]) -> Option<u32> {
        self.groups.iter().find(|g| g.0 == s).map(|g| g.1).or_else(|| number(s))
    }
    pub fn person_or_number(&self, uid: u32) -> Vec<u8> {
        self.person(uid).map_or_else(|| uid.to_string().into_bytes(), <[u8]>::to_vec)
    }
    pub fn group_or_number(&self, gid: u32) -> Vec<u8> {
        self.group(gid).map_or_else(|| gid.to_string().into_bytes(), <[u8]>::to_vec)
    }

    /// `OWNER`, `OWNER:GROUP`, `OWNER:` (that person's own group), `:GROUP`; what is wrong, said.
    pub fn owner(&self, spec: &[u8]) -> Result<(Option<u32>, Option<u32>), String> {
        let (u, g) = match spec.iter().position(|&b| b == b':') {
            Some(i) => (&spec[..i], Some(&spec[i + 1..])),
            None => (spec, None),
        };
        let uid = match u {
            b"" => None,
            _ => Some(self.uid(u).ok_or_else(|| format!("no person called '{}'", crate::util::shown(u)))?),
        };
        let gid = match g {
            None => None,
            Some(b"") => match (uid, self.people.iter().find(|p| Some(p.uid) == uid)) {
                (None, _) => None,
                (_, Some(p)) => Some(p.gid),
                (Some(_), None) => return Err(format!("the group of '{}' is not known", crate::util::shown(u))),
            },
            Some(g) => Some(self.gid(g).ok_or_else(|| format!("no group called '{}'", crate::util::shown(g)))?),
        };
        Ok((uid, gid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners() {
        let n = Names::parse(b"root:x:0:0:root:/root:/bin/sh\nbroken\n1000:x:7:8::/:/\nmalee:x:1001:50::/:/\n", b"root:x:0:root\nstaff:x:50:malee,somchai\n");
        assert_eq!(n.owner(b"root:staff"), Ok((Some(0), Some(50))));
        assert_eq!(n.owner(b"malee:"), Ok((Some(1001), Some(50))));
        assert_eq!(n.owner(b":staff"), Ok((None, Some(50))));
        assert_eq!(n.owner(b"1000"), Ok((Some(7), None)), "a name of digits is a name first");
        assert_eq!(n.owner(b"12:34"), Ok((Some(12), Some(34))));
        assert_eq!(n.owner(b":"), Ok((None, None)));
        for bad in [&b"nobody"[..], b"root:nobody", b"4294967295", b"99999999999", b"12:", b"-1"] {
            assert!(n.owner(bad).is_err());
        }
        assert_eq!(n.groups[1].2, [b"malee".to_vec(), b"somchai".to_vec()]);
    }
}
