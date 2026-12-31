//! An AppImage of type 2 (AppImage Specification, draft): a program for Linux with a SquashFS appended, whose `AppRun` starts what is in it. Its own starting part
//! mounts the image; here nothing of it is run: the image is read and laid down in the box at `/opt/NAME`, and what opens it is a line of our own.
//!
//! It brings what its maker added and expects the rest of any system: `NEEDS`, by Debian's names.

use std::io::{self, Read, Seek, SeekFrom};

use crate::deb::About;
use crate::place::Place;
use crate::squash::{Node, Squash};
use crate::BundleError;
use phai_tar::Kind;

/// What its makers are told to leave out, as every desktop has it: the C library, what draws, letters, sound, and GTK with NSS that Electron's programs load.
const NEEDS: [&str; 34] = [
    "bash", "libc6", "libstdc++6", "libgcc-s1", "zlib1g", "libgl1", "libegl1", "libgles2", "libopengl0", "libgbm1", "libdrm2", "libx11-6", "libx11-xcb1", "libxcb1", "libxext6", "libxrender1", "libice6", "libsm6",
    "libwayland-client0", "libwayland-cursor0", "libwayland-egl1", "libxkbcommon0", "libfontconfig1", "libfreetype6", "libharfbuzz0b", "libfribidi0", "libexpat1", "libgpg-error0", "libcom-err2",
    "libasound2t64 | libasound2", "libglib2.0-0t64 | libglib2.0-0", "libgtk-3-0t64 | libgtk-3-0", "libnss3", "shared-mime-info",
];
const WORDS: u64 = 1 << 20;
const PICTURE: u64 = 16 << 20;

/// Its machine by Debian's name, and where the image begins: after the ELF's last section and the table of them.
fn image<R: Read + Seek>(r: &mut R) -> Result<(&'static str, u64), BundleError> {
    let mut h = [0; 64];
    r.seek(SeekFrom::Start(0))?;
    r.read_exact(&mut h)?;
    let n = |b: &[u8]| b.iter().rev().fold(0u64, |n, x| n << 8 | u64::from(*x));
    if &h[..4] != b"\x7FELF" || h[5] != 1 || &h[8..10] != b"AI" {
        return Err(BundleError::BadFormat("not an AppImage"));
    }
    if h[10] != 2 {
        return Err(BundleError::NotYet("an AppImage of the first type"));
    }
    let long = h[4] == 2;
    let arch = match n(&h[18..20]) {
        62 => "amd64",
        183 => "arm64",
        3 => "i386",
        40 => "armhf",
        _ => "another",
    };
    let (table, each, count) = if long { (n(&h[40..48]), n(&h[58..60]), n(&h[60..62])) } else { (n(&h[32..36]), n(&h[46..48]), n(&h[48..50])) };
    let after = table.checked_add(each * count).ok_or(BundleError::BadFormat("an ELF's table of sections"))?;
    let mut end = after;
    if each >= if long { 64 } else { 40 } {
        r.seek(SeekFrom::Start(table))?;
        let mut t = vec![];
        r.take(each * count).read_to_end(&mut t)?;
        for s in t.chunks_exact(each as usize) {
            // a section of nothing (8) has a length and no bytes
            let (kind, at, size) = if long { (n(&s[4..8]), n(&s[24..32]), n(&s[32..40])) } else { (n(&s[4..8]), n(&s[16..20]), n(&s[20..24])) };
            if kind != 8 {
                end = end.max(at.saturating_add(size));
            }
        }
    }
    for at in [end, after] {
        let mut m = [0; 4];
        r.seek(SeekFrom::Start(at))?;
        if crate::read_up_to(r, &mut m)? == 4 && &m == b"hsqs" {
            return Ok((arch, at));
        }
    }
    Err(BundleError::BadFormat("an AppImage whose files are not a SquashFS"))
}

/// The one entry for a desktop at the image's top: its name without the end, and its text.
fn entry<R: Read + Seek>(s: &mut Squash<R>) -> Result<(String, String), BundleError> {
    let root = s.root()?.node;
    let mut names: Vec<String> = s.list(&root)?.into_iter().map(|e| e.0).filter(|e| e.ends_with(".desktop")).collect();
    names.sort();
    for f in names {
        if let Some(t) = s.read(&f, WORDS)? {
            return Ok((f.trim_end_matches(".desktop").to_owned(), String::from_utf8_lossy(&t).into_owned()));
        }
    }
    Err(BundleError::BadFormat("an AppImage with no entry for a desktop"))
}

fn key<'a>(text: &'a str, k: &str) -> &'a str {
    text.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('[')).find_map(|l| l.split_once('=').filter(|x| x.0.trim() == k)).map_or("", |x| x.1.trim())
}

/// A name a box and a command may have: `org.gimp.GIMP.Stable` is `org.gimp.gimp.stable`.
fn name(entry: &str) -> String {
    let s: String = entry.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+') { c.to_ascii_lowercase() } else { '-' }).take(60).collect();
    s.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_owned()
}

fn day(t: u32) -> String {
    let (y, m, d) = phai_sys::tz::civil_from_days(i64::from(t / 86_400));
    format!("{y}.{m:02}.{d:02}")
}

fn open<R: Read + Seek>(r: &mut R) -> Result<(Squash<&mut R>, &'static str, String, String), BundleError> {
    let (arch, at) = image(r)?;
    let mut s = Squash::open(r, at)?;
    let (id, text) = entry(&mut s)?;
    let name = name(&id);
    if name.is_empty() {
        return Err(BundleError::BadFormat("an AppImage without a name"));
    }
    Ok((s, arch, name, text))
}

/// The newest release its AppStream words tell of (`<release version="3.0.8"`, the first there): GIMP's says its version nowhere else.
fn released<R: Read + Seek>(s: &mut Squash<R>, text: &str) -> io::Result<Option<String>> {
    for f in ["usr/share/metainfo", "usr/share/appdata"] {
        let Some(i) = s.find(f)?.filter(|i| matches!(i.node, Node::Folder { .. })) else { continue };
        let mut names: Vec<String> = s.list(&i.node)?.into_iter().map(|e| e.0).filter(|n| n.ends_with(".xml")).collect();
        // a program may carry others' words; its own first
        let icon = key(text, "Icon").to_ascii_lowercase();
        names.sort_by_key(|n| (icon.is_empty() || !n.to_ascii_lowercase().contains(&icon), n.len()));
        for n in names.iter().take(4) {
            let Some(b) = s.read(&format!("{f}/{n}"), 32 << 20)? else { continue };
            let t = String::from_utf8_lossy(&b);
            if let Some(v) = t.split("<release ").nth(1).and_then(|r| crate::rpm::attribute(&format!(" {}", r.split('>').next()?), "version")).filter(|v| !v.is_empty() && v.len() <= 60) {
                return Ok(Some(v));
            }
        }
    }
    Ok(None)
}

pub fn look<R: Read + Seek>(r: &mut R) -> Result<About, BundleError> {
    let (mut s, arch, name, text) = open(r)?;
    let version = match key(&text, "X-AppImage-Version") {
        "" => released(&mut s, &text)?.unwrap_or_else(|| if s.made == 0 { "?".into() } else { day(s.made) }),
        v => v.to_owned(),
    };
    let (unpacked, _) = s.weigh(crate::place::Limits::default().entries)?;
    Ok(About {
        version,
        about: key(&text, "Comment").to_owned(),
        arch: arch.into(),
        needs: NEEDS.map(str::to_owned).to_vec(),
        name,
        unpacked,
        ..About::default()
    })
}

/// What its own `Exec` gives the program after the program's name. `env A=B program` keeps only where files go.
fn after(exec: &str) -> String {
    let rest = match exec.strip_prefix('"') {
        Some(e) => e.split_once('"').map_or("", |x| x.1),
        None => exec.split_once(char::is_whitespace).map_or("", |x| x.1),
    };
    if exec.starts_with("env ") || exec.starts_with("/usr/bin/env ") {
        return rest.split_whitespace().filter(|w| w.len() == 2 && w.starts_with('%')).collect::<Vec<_>>().join(" ");
    }
    rest.trim().to_owned()
}

pub fn unpack<R: Read + Seek>(r: &mut R, into: &mut Place) -> Result<(), BundleError> {
    let (mut s, _, name, text) = open(r)?;
    if !matches!(s.find("AppRun")?.map(|i| i.node), Some(Node::File { .. })) {
        return Err(BundleError::BadFormat("an AppImage without its AppRun"));
    }
    let at = format!("opt/{name}");
    s.lay(&at, into)?;
    let mut put = |to: String, mode: u32, b: &[u8]| into.entry(Kind::File, &to, "", mode, b.len() as u64, &mut io::Cursor::new(b));
    // what its own starting part would have said
    put(format!("usr/bin/{name}"), 0o755, format!("#!/bin/sh\nexport APPDIR=/{at}\nexec /{at}/AppRun \"$@\"\n").as_bytes())?;
    let icon = key(&text, "Icon").trim_end_matches(".png").trim_end_matches(".svg").to_owned();
    let own = format!("Exec=/usr/bin/{name} {}", after(key(&text, "Exec")));
    let words: Vec<&str> = text.lines().filter(|l| !l.starts_with("TryExec")).map(|l| if l.starts_with("Exec") && l[4..].trim_start().starts_with('=') { own.trim_end() } else { l }).collect();
    put(format!("usr/share/applications/{name}.desktop"), 0o644, (words.join("\n") + "\n").as_bytes())?;
    if !icon.is_empty() && !icon.contains('/') {
        let hicolor = "usr/share/icons/hicolor";
        let large = ["256x256", "512x512", "128x128", "192x192", "1024x1024", "64x64", "48x48"].map(|z| format!("{hicolor}/{z}/apps/{icon}.png"));
        for from in large.into_iter().chain([format!("{icon}.png"), ".DirIcon".into()]) {
            if let Some(b) = s.read(&from, PICTURE)?.filter(|b| b.starts_with(b"\x89PNG")) {
                put(format!("{hicolor}/256x256/apps/{icon}.png"), 0o644, &b)?;
                break;
            }
        }
        for from in [format!("{hicolor}/scalable/apps/{icon}.svg"), format!("{icon}.svg")] {
            if let Some(b) = s.read(&from, PICTURE)? {
                put(format!("{hicolor}/scalable/apps/{icon}.svg"), 0o644, &b)?;
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_days_and_lines() {
        assert_eq!([name("org.gimp.GIMP.Stable"), name("My App_2"), name("../x"), name("ไผ่")], ["org.gimp.gimp.stable", "my-app-2", "x", ""]);
        assert_eq!([day(0), day(951_782_400), day(1_798_588_800)], ["1970.01.01", "2000.02.29", "2026.12.30"]);
        assert_eq!([after("nvim %F"), after("\"a b\" --x %U"), after("env A=1 p %f"), after("p")], ["%F", "--x %U", "%f", ""]);
        let t = "x=1\n[Desktop Entry]\nName=A\nExec = b c\n[Desktop Action n]\nIcon=z\n";
        assert_eq!((key(t, "Name"), key(t, "Exec"), key(t, "Icon"), key(t, "x")), ("A", "b c", "", ""));
    }
}
