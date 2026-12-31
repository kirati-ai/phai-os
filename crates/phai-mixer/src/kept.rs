//! What a person left: each output's volume and mute, the outputs they chose (the newest first), and the volume they gave a
//! program. One line each in `~/.local/state/phai-mixer/kept`:
//!
//! ```text
//! output phai.card0.dev0 41000 41000 on
//! prefer phai.card1.dev3
//! program org.mozilla.firefox 30000 off
//! ```
//!
//! A name's spaces and control characters are written `%XX`. A line that cannot be read is left out, the rest stands.

use crate::play::LOUDEST;

/// The most of each kind kept; the one unused longest goes first.
const MOST: usize = 64;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Kept {
    pub outputs: Vec<(String, [u32; 2], bool)>,
    pub prefer: Vec<String>,
    pub programs: Vec<(String, u32, bool)>,
}

fn words(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if c == '%' || c.is_whitespace() || c.is_control() {
            let mut b = [0; 4];
            c.encode_utf8(&mut b).bytes().for_each(|b| o.push_str(&format!("%{b:02X}")));
        } else {
            o.push(c);
        }
    }
    o
}

fn name(s: &str) -> Option<String> {
    let mut o = Vec::new();
    let mut b = s.bytes();
    while let Some(c) = b.next() {
        o.push(if c == b'%' {
            let h = [b.next()?, b.next()?];
            u8::from_str_radix(std::str::from_utf8(&h).ok()?, 16).ok()?
        } else {
            c
        });
    }
    String::from_utf8(o).ok().filter(|s| !s.is_empty() && s.len() <= 512)
}

/// `v` put first in `l`, in place of the one `same`.
fn first<T>(l: &mut Vec<T>, v: T, same: impl Fn(&T) -> bool) {
    l.retain(|x| !same(x));
    l.insert(0, v);
    l.truncate(MOST);
}

impl Kept {
    pub fn parse(text: &str) -> Kept {
        let mut k = Kept::default();
        let on = |s: &str| match s {
            "on" => Some(false),
            "off" => Some(true),
            _ => None,
        };
        let vol = |s: &str| s.parse::<u32>().ok().map(|v| v.min(LOUDEST));
        for l in text.lines() {
            let f: Vec<&str> = l.split(' ').collect();
            let _ = (|| -> Option<()> {
                match f[..] {
                    ["output", n, l, r, m] if k.outputs.len() < MOST => k.outputs.push((name(n)?, [vol(l)?, vol(r)?], on(m)?)),
                    ["prefer", n] if k.prefer.len() < MOST => k.prefer.push(name(n)?),
                    ["program", n, v, m] if k.programs.len() < MOST => k.programs.push((name(n)?, vol(v)?, on(m)?)),
                    _ => {}
                }
                Some(())
            })();
        }
        k
    }

    pub fn text(&self) -> String {
        let on = |m: bool| if m { "off" } else { "on" };
        let mut t = String::new();
        self.outputs.iter().for_each(|(n, [l, r], m)| t += &format!("output {} {l} {r} {}\n", words(n), on(*m)));
        self.prefer.iter().for_each(|n| t += &format!("prefer {}\n", words(n)));
        self.programs.iter().for_each(|(n, v, m)| t += &format!("program {} {v} {}\n", words(n), on(*m)));
        t
    }

    pub fn output(&self, n: &str) -> Option<([u32; 2], bool)> {
        self.outputs.iter().find(|o| o.0 == n).map(|o| (o.1, o.2))
    }
    pub fn keep_output(&mut self, n: &str, volume: [u32; 2], muted: bool) {
        first(&mut self.outputs, (n.into(), volume, muted), |o| o.0 == n);
    }
    pub fn choose(&mut self, n: &str) {
        first(&mut self.prefer, n.into(), |o| o == n);
    }
    pub fn program(&self, n: &str) -> Option<(u32, bool)> {
        self.programs.iter().find(|o| o.0 == n).map(|o| (o.1, o.2))
    }
    pub fn keep_program(&mut self, n: &str, volume: u32, muted: bool) {
        first(&mut self.programs, (n.into(), volume, muted), |o| o.0 == n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_and_read() {
        let mut k = Kept::default();
        k.keep_output("phai.card0.dev0", [41_000, 40_000], false);
        k.keep_output("ลำโพง 100%\n", [0, 0], true);
        k.choose("a");
        k.choose("b");
        k.choose("a");
        k.keep_program("org.mozilla.firefox", 30_000, true);
        assert_eq!(k.prefer, ["a", "b"]);
        assert_eq!(Kept::parse(&k.text()), k);
        assert_eq!(k.text().lines().count(), 5);
        assert_eq!((k.output("phai.card0.dev0"), k.output("x"), k.program("org.mozilla.firefox")), (Some(([41_000, 40_000], false)), None, Some((30_000, true))));
        for i in 0..1000 {
            k.keep_program(&i.to_string(), 1, false);
        }
        assert_eq!((k.programs.len(), k.program("999").is_some(), k.program("1")), (64, true, None));
    }

    #[test]
    fn a_damaged_file() {
        let k = Kept::parse("output a 1 2 on\noutput b x 2 on\noutput %4 1 1 on\noutput %FF 1 1 on\nprefer\nprefer \n\u{0}\nprogram p 4294967295 off\nprogram p 1 maybe\n");
        assert_eq!((k.outputs.len(), k.prefer.len(), k.programs), (1, 0, vec![("p".to_string(), LOUDEST, true)]));
    }
}
