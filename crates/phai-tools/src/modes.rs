//! Rights: octal and POSIX's symbolic modes, and how `ls` writes them.

/// One change of a symbolic mode: whose, how, which.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    who: u32,
    /// Nobody named: everybody, less the umask.
    all: bool,
    op: u8,
    perm: u32,
    big_x: bool,
    /// `u=g`: another's rights copied.
    copy: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mode {
    fixed: Option<u32>,
    changes: Vec<Change>,
}

impl Mode {
    /// `644`, `4755`, `u+x,go-w`, `a=rX`, `g=u`, `+t`; None when it is not one.
    pub fn read(s: &[u8]) -> Option<Mode> {
        if !s.is_empty() && s.iter().all(|b| (b'0'..=b'7').contains(b)) {
            let v = s.iter().fold(0u32, |a, b| (a << 3 | u32::from(b - b'0')).min(0o100000));
            return (v <= 0o7777).then_some(Mode { fixed: Some(v), changes: Vec::new() });
        }
        let mut changes = Vec::new();
        for clause in s.split(|&b| b == b',') {
            let named = clause.iter().take_while(|b| b"ugoa".contains(b)).count();
            let who = clause[..named].iter().fold(0, |w, b| {
                w | match b {
                    b'u' => 0o4700,
                    b'g' => 0o2070,
                    b'o' => 0o1007,
                    _ => 0o7777,
                }
            });
            let mut i = named;
            if i == clause.len() {
                return None;
            }
            while i < clause.len() {
                let op = clause[i];
                if !b"+-=".contains(&op) {
                    return None;
                }
                i += 1;
                let mut c = Change { who: if named == 0 { 0o7777 } else { who }, all: named == 0, op, perm: 0, big_x: false, copy: None };
                if let Some(from) = clause.get(i).and_then(|b| b"ugo".iter().position(|x| x == b)) {
                    c.copy = Some(6 - 3 * from as u32);
                    i += 1;
                } else {
                    while let Some(b) = clause.get(i) {
                        match b {
                            b'r' => c.perm |= 0o444,
                            b'w' => c.perm |= 0o222,
                            b'x' => c.perm |= 0o111,
                            b'X' => c.big_x = true,
                            b's' => c.perm |= 0o6000,
                            b't' => c.perm |= 0o1000,
                            _ => break,
                        }
                        i += 1;
                    }
                }
                changes.push(c);
            }
        }
        Some(Mode { fixed: None, changes })
    }

    /// The rights after it, from the rights `now`.
    pub fn on(&self, now: u32, dir: bool, umask: u32) -> u32 {
        if let Some(f) = self.fixed {
            return f;
        }
        let mut m = now & 0o7777;
        for c in &self.changes {
            let mut p = c.perm;
            if let Some(shift) = c.copy {
                p = (m >> shift & 7) * 0o111;
            }
            if c.big_x && (dir || m & 0o111 != 0) {
                p |= 0o111;
            }
            let mut who = c.who;
            // the sticky bit is everybody's: given with o, a or nobody named
            if c.all {
                who &= !(umask & 0o777);
            }
            p &= who;
            m = match c.op {
                b'+' => m | p,
                b'-' => m & !p,
                _ => {
                    let clear = if c.all { 0o7777 } else { c.who };
                    m & !clear | p
                }
            };
        }
        m
    }
}

/// `drwxr-xr-x`.
pub fn text(mode: u32) -> String {
    let kind = match mode & 0o170000 {
        0o140000 => 's',
        0o120000 => 'l',
        0o060000 => 'b',
        0o040000 => 'd',
        0o020000 => 'c',
        0o010000 => 'p',
        0o100000 => '-',
        _ => '?',
    };
    let mut s = String::with_capacity(10);
    s.push(kind);
    for (shift, special, on, off) in [(6, 0o4000, 's', 'S'), (3, 0o2000, 's', 'S'), (0, 0o1000, 't', 'T')] {
        let b = mode >> shift & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(match (b & 1 != 0, mode & special != 0) {
            (true, false) => 'x',
            (false, false) => '-',
            (true, true) => on,
            (false, true) => off,
        });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_letters() {
        for (s, now, dir, umask, want) in [
            ("755", 0o644, false, 0o22, 0o755),
            ("755", 0o4644, false, 0o22, 0o755),
            ("755", 0o2755, true, 0o22, 0o755),
            ("u+x", 0o644, false, 0o22, 0o744),
            ("+x", 0o644, false, 0o77, 0o744),
            ("+w", 0o444, false, 0o22, 0o644),
            ("=rwx", 0o644, false, 0o27, 0o750),
            ("a=", 0o644, false, 0o22, 0),
            ("u=g", 0o755, false, 0o22, 0o555),
            ("g=u", 0o600, false, 0o22, 0o660),
            ("o+u,g-u", 0o600, false, 0o22, 0o606),
            ("u+x-w,g=rw", 0o644, false, 0o22, 0o564),
            ("a+X", 0o644, false, 0o22, 0o644),
            ("a+X", 0o644, true, 0o22, 0o755),
            ("a-x,u+x,a+X", 0o644, false, 0o22, 0o755),
            ("+s", 0o755, false, 0o22, 0o6755),
            ("o+s", 0o755, false, 0o22, 0o755),
            ("+t", 0o755, true, 0o22, 0o1755),
            ("u-s", 0o4755, false, 0o22, 0o755),
            ("g=rx", 0o2755, true, 0o22, 0o755),
            ("g=rx", 0o2755, false, 0o22, 0o755),
            ("g=rxs", 0o755, true, 0o22, 0o2755),
        ] {
            let got = Mode::read(s.as_bytes()).unwrap().on(now, dir, umask);
            assert_eq!(got, want, "{s} on {now:o}: {got:o}, not {want:o}");
        }
        for bad in ["", "999", "10000", "77777777777", "u", "u+q", "+x,", ",", "u+x,g", "x"] {
            assert_eq!(Mode::read(bad.as_bytes()), None, "{bad:?}");
        }
    }

    #[test]
    fn written_out() {
        assert_eq!(text(0o100644), "-rw-r--r--");
        assert_eq!(text(0o104755), "-rwsr-xr-x");
        assert_eq!(text(0o102644), "-rw-r-Sr--");
        assert_eq!(text(0o041777), "drwxrwxrwt");
        assert_eq!(text(0o120777), "lrwxrwxrwx");
    }
}
