//! How clean a machine is (docs/blueprint.md 2.8): each piece's level, counted the same way by
//! the thanks page (`/phai/thanks`) and `phai status --clean`, so the two give the same numbers.
//!
//! | level | what |
//! |---|---|
//! | 1 | Phai's own, Rust written from specifications (`phai*` in /usr/local/bin and /usr/local/sbin) |
//! | 2 | someone else's free program written in Rust, used as a separate program |
//! | 3 | someone else's free program in C / C++ (or run by an interpreter written in C) |
//! | 4 | a binary its maker does not publish the source of (firmware, microcode) |

/// Alpine packages (by their aports origin) written in Rust: level 2. Only those checked to be
/// Rust; any other is level 3 until it is checked (2.8: the status is checked before choosing).
pub const RUST_ORIGINS: [&str; 9] = ["librsvg", "uutils-coreutils", "uutils", "ripgrep", "fd", "bat", "eza", "rav1e", "alacritty"];

/// One package of the machine: its name, the aports origin it is built from, its licence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub name: String,
    pub origin: String,
    pub license: String,
}

/// A package's level (2, 3 or 4; Phai's own programs are not packages and are level 1).
pub fn level(p: &Piece) -> u8 {
    let firmware = p.origin == "linux-firmware" || p.name.starts_with("linux-firmware") || p.name.ends_with("-ucode") || p.origin.ends_with("-ucode");
    if firmware {
        4
    } else if RUST_ORIGINS.contains(&p.origin.as_str()) || RUST_ORIGINS.contains(&p.name.as_str()) {
        2
    } else {
        3
    }
}

/// Whether a licence expression includes a GPL (GPL, LGPL, AGPL): rule 7 counts them.
pub fn is_gpl(license: &str) -> bool {
    license.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.').any(|w| w.contains("GPL"))
}

/// The installed packages from apk's database (/lib/apk/db/installed: a blank line between
/// packages, `P:` the name, `o:` the origin, `L:` the licence).
pub fn parse_apk_db(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut cur = Piece { name: String::new(), origin: String::new(), license: String::new() };
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if !cur.name.is_empty() {
                if cur.origin.is_empty() {
                    cur.origin = cur.name.clone();
                }
                out.push(cur.clone());
            }
            cur = Piece { name: String::new(), origin: String::new(), license: String::new() };
            continue;
        }
        match line.split_once(':') {
            Some(("P", v)) => cur.name = v.into(),
            Some(("o", v)) => cur.origin = v.into(),
            Some(("L", v)) => cur.license = v.into(),
            _ => {}
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The packages from either apk's database or `apk list --installed`'s text (`name-1.2-r3 arch
/// {origin} (licence) [installed]` a line), whichever it is.
pub fn parse_apk_db_or_list(text: &str) -> Vec<Piece> {
    if text.lines().any(|l| l.starts_with("P:")) {
        return parse_apk_db(text);
    }
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((nv, rest)) = line.split_once(' ') else { continue };
        let origin = rest.split_once('{').and_then(|(_, r)| r.split_once('}')).map(|(o, _)| o.to_string()).unwrap_or_default();
        let license = rest.split_once('(').and_then(|(_, r)| r.rsplit_once(')')).map(|(l, _)| l.to_string()).unwrap_or_default();
        let mut parts = nv.rsplitn(3, '-');
        let (Some(rel), Some(ver), Some(name)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if !rel.starts_with('r') || !ver.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        out.push(Piece { name: name.into(), origin: if origin.is_empty() { name.into() } else { origin }, license });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Phai's own programs among file names (those of /usr/local/bin and /usr/local/sbin).
pub fn phai_programs(names: &[String]) -> Vec<String> {
    let mut v: Vec<String> = names.iter().filter(|n| n.starts_with("phai")).cloned().collect();
    v.sort();
    v.dedup();
    v
}

/// Phai's own programs on this machine.
pub fn phai_programs_here() -> Vec<String> {
    let mut names = Vec::new();
    for d in ["/usr/local/bin", "/usr/local/sbin"] {
        if let Ok(rd) = std::fs::read_dir(d) {
            names.extend(rd.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()));
        }
    }
    phai_programs(&names)
}

/// How many pieces of each level, and how many under a GPL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Levels {
    pub phai: usize,
    pub rust: usize,
    pub c: usize,
    pub binary: usize,
    pub gpl: usize,
}

pub fn count(pieces: &[Piece], phai: usize) -> Levels {
    let mut l = Levels { phai, ..Levels::default() };
    for p in pieces {
        match level(p) {
            2 => l.rust += 1,
            4 => l.binary += 1,
            _ => l.c += 1,
        }
        if is_gpl(&p.license) {
            l.gpl += 1;
        }
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "C:Q1abc=\nP:musl\nV:1.2.5-r10\no:musl\nL:MIT\n\nP:busybox\nV:1.37.0-r0\no:busybox\nL:GPL-2.0-only\n\nP:linux-firmware-intel\nV:2025-r0\no:linux-firmware\nL:custom:multiple\n\nP:intel-ucode\nV:2025-r0\no:intel-ucode\nL:custom\n\nP:librsvg\nV:2.60-r0\no:librsvg\nL:LGPL-2.1-or-later\n\nP:nftables\nV:1.1-r0\nL:GPL-2.0-only\n";

    #[test]
    fn levels_from_apk_s_database() {
        let p = parse_apk_db(DB);
        assert_eq!(p.len(), 6);
        assert_eq!(p.iter().find(|x| x.name == "nftables").map(|x| x.origin.as_str()), Some("nftables"), "no o: line: the origin is the name");
        let l = count(&p, phai_programs(&["phai".into(), "phaid".into(), "phai-init".into(), "foot".into(), "phai".into()]).len());
        assert_eq!(l, Levels { phai: 3, rust: 1, c: 3, binary: 2, gpl: 3 });
        assert!(is_gpl("LGPL-2.1-or-later") && is_gpl("GPL-2.0-only AND MIT") && !is_gpl("MIT") && !is_gpl("custom:multiple"));
        // the same machine as `apk list --installed` prints it: the same pieces
        let list = "musl-1.2.5-r10 x86_64 {musl} (MIT) [installed]\nbusybox-1.37.0-r0 x86_64 {busybox} (GPL-2.0-only) [installed]\nlinux-firmware-intel-2025-r0 x86_64 {linux-firmware} (custom:multiple) [installed]\nintel-ucode-2025-r0 x86_64 {intel-ucode} (custom) [installed]\nlibrsvg-2.60-r0 x86_64 {librsvg} (LGPL-2.1-or-later) [installed]\nnftables-1.1-r0 x86_64 {nftables} (GPL-2.0-only) [installed]\n";
        assert_eq!(parse_apk_db_or_list(list), p);
        assert_eq!(parse_apk_db_or_list(DB), p);
    }
}
