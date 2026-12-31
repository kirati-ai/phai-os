//! `df`: how much room each file system has.

use crate::util::*;
use phai_sys::at::Dir;
use phai_sys::procs::{space, Space};
use std::ffi::OsString;

#[derive(Clone, Debug)]
pub struct Mount {
    pub from: Vec<u8>,
    pub at: Vec<u8>,
    pub kind: Vec<u8>,
    pub options: Vec<u8>,
}

/// `\040` and its like written back.
fn plain_of(s: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let oct = s.get(i + 1..i + 4).filter(|d| s[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
        if let Some(d) = oct {
            v.push(d.iter().fold(0u8, |a, c| a.wrapping_mul(8).wrapping_add(c - b'0')));
            i += 4;
        } else {
            v.push(s[i]);
            i += 1;
        }
    }
    v
}

pub fn mounts(text: &[u8]) -> Vec<Mount> {
    text.split(|&b| b == b'\n')
        .filter_map(|l| {
            let f: Vec<&[u8]> = l.split(|b| matches!(b, b' ' | b'\t')).filter(|f| !f.is_empty()).collect();
            (f.len() >= 4 && !f[0].starts_with(b"#")).then(|| Mount { from: plain_of(f[0]), at: plain_of(f[1]), kind: f[2].to_vec(), options: f[3].to_vec() })
        })
        .collect()
}

/// The mount a file is on: the last put on the highest folder of the same device above it.
pub fn mount_of<'a>(all: &'a [Mount], path: &std::ffi::OsStr) -> std::io::Result<Option<&'a Mount>> {
    let st = Dir::HERE.stat(path, true)?;
    // a disk's own name asks for where that disk is mounted
    if st.kind() == phai_sys::at::S_IFBLK {
        let of = |m: &&Mount| m.from.starts_with(b"/") && Dir::HERE.stat(&os(&m.from), true).is_ok_and(|s| s.rdev == st.rdev && s.kind() == st.kind());
        if let Some(m) = all.iter().rev().find(of) {
            return Ok(Some(m));
        }
    }
    let real = std::fs::canonicalize(path)?;
    let real = bytes(real.as_os_str());
    let above = |m: &&Mount| m.at == b"/" || real == &m.at[..] || real.starts_with(&m.at) && real.get(m.at.len()) == Some(&b'/');
    let same = |m: &&Mount| Dir::HERE.stat(&os(&m.at), true).is_ok_and(|s| s.dev == st.dev);
    Ok(all.iter().rev().filter(above).filter(same).max_by_key(|m| m.at.len()).or_else(|| all.iter().rev().filter(above).max_by_key(|m| m.at.len())))
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("all", 'a'), ("human-readable", 'h'), ("inodes", 'i'), ("portability", 'P'), ("print-type", 'T'), ("type=", 't'), ("block-size=", 'B')];
    let p = options("df", args, &Spec { short: "PkmhTait:B:", long, first: false })?;
    let unit = match p.last_of("kmhB") {
        Some('m') => 1 << 20,
        Some('B') => match size(p.value('B').unwrap_or_default()).filter(|&n| n > 0) {
            Some(n) => n,
            None => {
                say("df", &format!("not a size: '{}'", shown(p.value('B').unwrap_or_default())));
                return Ok(1);
            }
        },
        _ => 1024,
    };
    let people = p.last_of("kmhB") == Some('h');
    let text = match std::fs::read("/proc/mounts") {
        Ok(t) => t,
        Err(e) => {
            say_of("df", b"/proc/mounts", &e);
            return Ok(1);
        }
    };
    let all = mounts(&text);
    let mut code = 0;
    let mut rows: Vec<(&Mount, Space)> = Vec::new();
    let wanted = |m: &Mount| p.value('t').is_none_or(|t| t == &m.kind[..]);
    if p.rest.is_empty() {
        for m in all.iter().filter(|m| wanted(m)) {
            match space(&os(&m.at)) {
                // those that hold nothing (proc, sys) only with -a
                Ok(s) if s.blocks > 0 || p.has('a') => rows.push((m, s)),
                Ok(_) => {}
                // one's own share mounted for another person, one covered by a later mount
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {}
                Err(e) => {
                    say_of("df", &m.at, &e);
                    code = 1;
                }
            }
        }
    }
    for f in &p.rest {
        match mount_of(&all, f).and_then(|m| Ok((m, space(m.map_or(f.as_os_str().to_os_string(), |m| os(&m.at)).as_os_str())?))) {
            Ok((Some(m), s)) if wanted(m) => rows.push((m, s)),
            Ok((Some(_), _)) => {}
            Ok((None, _)) => {
                say("df", &format!("{}: no mount holds it", shown(bytes(f))));
                code = 1;
            }
            Err(e) => {
                say_of("df", bytes(f), &e);
                code = 1;
            }
        }
    }
    let mut out = Out::new("df");
    let inodes = p.has('i');
    let kind = if p.has('T') { "Type       " } else { "" };
    let head = if inodes {
        "    Inodes      Used Available".to_string()
    } else if people {
        "      Size      Used Available".into()
    } else {
        let name = match unit {
            _ if p.has('P') && unit == 1024 => "1024-blocks".to_string(),
            1024 => "1K-blocks".into(),
            0x10_0000 => "1M-blocks".into(),
            n => format!("{n}-blocks"),
        };
        format!(" {name:>9}      Used Available")
    };
    let percent = if p.has('P') { "Capacity" } else { "Use%" };
    out.line(format!("Filesystem           {kind}{} {percent} Mounted on", &head[1..]).as_bytes());
    for (m, s) in rows {
        let n = |blocks: u64| -> String {
            if inodes {
                return if people { human(blocks) } else { blocks.to_string() };
            }
            let b = u128::from(blocks) * u128::from(s.fragment);
            if people {
                human(u64::try_from(b).unwrap_or(u64::MAX))
            } else {
                ((b + u128::from(unit) / 2) / u128::from(unit)).to_string()
            }
        };
        let (total, free, avail) = if inodes { (s.files, s.files_free, s.files_free) } else { (s.blocks, s.free, s.avail) };
        let used = total.saturating_sub(free);
        // of what people may use, and any part of a hundredth is one
        let of = u128::from(used) + u128::from(avail);
        let per = (u128::from(used) * 100).checked_div(of).map_or(0, |v| if u128::from(used) * 100 % of != 0 { v + 1 } else { v });
        let from = shown(&m.from);
        let mut l = format!("{from:<20}");
        if width(&m.from) > 20 && !p.has('P') {
            l.push_str(&format!("\n{:20}", ""));
        }
        if p.has('T') {
            l.push_str(&format!(" {:<10}", shown(&m.kind)));
        }
        l.push_str(&format!(" {:>9} {:>9} {:>9} {per:>3}% {}", n(total), n(used), n(avail), shown(&m.at)));
        out.line(l.as_bytes());
    }
    Ok(out.done(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_read() {
        let m = mounts(b"/dev/sda1 / ext4 rw,relatime 0 0\n/dev/sdb1 /media/my\\040disk vfat ro 0 0\nbroken\n#a b c d\n");
        assert_eq!((m.len(), &m[1].at[..], &m[1].kind[..], &m[0].options[..]), (2, &b"/media/my disk"[..], &b"vfat"[..], &b"rw,relatime"[..]));
        assert_eq!(plain_of(b"a\\04"), b"a\\04");
    }
}
