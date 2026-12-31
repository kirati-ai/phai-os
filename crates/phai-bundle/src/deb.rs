//! A Debian package (deb(5)): an `ar` of `debian-binary`, `control.tar*` (what it says of itself) and `data.tar*` (its files).

use std::io::{Read, Seek};

use crate::{ar, place::Place, xz, BundleError};

/// The most of `control.tar` that is read, and of one file in it.
const CONTROL: u64 = 16 << 20;
const FIELDS: u64 = 1 << 20;

/// What a package says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub name: String,
    pub version: String,
    pub maker: String,
    pub arch: String,
    pub about: String,
    pub unpacked: u64,
    /// Each a choice of packages, as written: `libc6 (>= 2.34)`, `a | b`. `Pre-Depends` first.
    pub needs: Vec<String>,
    /// Its scripts, which are never run, and what each would touch.
    pub scripts: Vec<(String, Vec<&'static str>)>,
}

/// The packed stream of a member by the name's end.
fn open<'a, R: Read + 'a>(name: &str, stem: &str, r: R, most: u64) -> Result<Box<dyn Read + 'a>, BundleError> {
    Ok(match name.strip_prefix(stem) {
        Some("") => Box::new(r),
        Some(".gz") => Box::new(phai_gzip::GzipReader::new(r)),
        Some(".xz") => Box::new(xz::XzReader::new(r, xz::DICTIONARY, most)),
        Some(".zst") => Box::new(phai_gzip::ZstdReader::new(r)),
        _ => return Err(BundleError::BadFormat("packed in a way not known")),
    })
}

fn member<R: Read + Seek>(r: &mut R, stem: &str) -> Result<ar::ArMember, BundleError> {
    let all = ar::list(r)?;
    // The order is the format's own (deb(5)): the version first; names beginning with `_` in between are to be passed over.
    match all.first() {
        Some(m) if m.name == "debian-binary" && m.size <= 16 => {
            let mut v = String::new();
            ar::open_member(r, m)?.read_to_string(&mut v)?;
            if !v.starts_with("2.") {
                return Err(BundleError::BadFormat("a .deb of another version"));
            }
        }
        _ => return Err(BundleError::BadFormat("no debian-binary")),
    }
    all.into_iter().find(|m| m.name.starts_with(stem)).ok_or(BundleError::BadFormat("a part of the .deb is missing"))
}

pub fn look<R: Read + Seek>(r: &mut R) -> Result<About, BundleError> {
    let m = member(r, "control.tar")?;
    let from = open(&m.name, "control.tar", ar::open_member(r, &m)?, CONTROL)?;
    let mut tar = phai_tar::Reader::of_others(from.take(CONTROL));
    let mut about = None;
    let mut scripts = vec![];
    while let Some(h) = tar.next_header()? {
        let name = String::from_utf8_lossy(&h.path).trim_start_matches("./").to_owned();
        if h.kind != phai_tar::Kind::File || !matches!(&name[..], "control" | "preinst" | "postinst" | "prerm" | "postrm" | "config") {
            continue;
        }
        if h.size > FIELDS {
            return Err(BundleError::Limit("a file of the package's own words"));
        }
        let mut b = vec![];
        tar.read_to_end(&mut b)?;
        let text = String::from_utf8_lossy(&b);
        if name == "control" {
            about = Some(fields(&text));
        } else {
            scripts.push((name, touches(&text)));
        }
    }
    let mut about = about.filter(|a| !a.name.is_empty()).ok_or(BundleError::BadFormat("it does not say its name"))?;
    about.scripts = scripts;
    Ok(about)
}

/// A control file's fields (deb-control(5)): a line beginning with a space goes on with the one before.
pub fn fields(text: &str) -> About {
    let mut all: Vec<(String, String)> = vec![];
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some((_, v)) = all.last_mut() {
                v.push('\n');
                v.push_str(line.trim());
            }
        } else if let Some((k, v)) = line.split_once(':') {
            all.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
        }
    }
    let get = |k: &str| all.iter().find(|f| f.0 == k).map(|f| f.1.clone()).unwrap_or_default();
    let list = |k: &str| get(k).split(',').map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty()).collect::<Vec<_>>();
    About {
        name: get("package"),
        version: get("version"),
        maker: get("maintainer"),
        arch: get("architecture"),
        about: get("description"),
        unpacked: get("installed-size").parse().unwrap_or(0u64).saturating_mul(1024),
        needs: [list("pre-depends"), list("depends")].concat(),
        scripts: vec![],
    }
}

/// What a script speaks of, for a person to know; it is never run.
fn touches(text: &str) -> Vec<&'static str> {
    [
        ("systemctl", "services"),
        ("invoke-rc.d", "services"),
        ("adduser", "a user of the system"),
        ("useradd", "a user of the system"),
        ("setcap", "a program's rights"),
        ("update-alternatives", "which program a command starts"),
        ("ldconfig", "the libraries' list"),
        ("apt-key", "where programs are trusted from"),
        ("sources.list", "where programs come from"),
        ("curl ", "the network"),
        ("wget ", "the network"),
    ]
    .iter()
    .filter(|(word, _)| text.contains(word))
    .map(|w| w.1)
    .fold(vec![], |mut v, w| {
        if !v.contains(&w) {
            v.push(w);
        }
        v
    })
}

/// The package's files into the box.
pub fn unpack<R: Read + Seek>(r: &mut R, into: &mut Place) -> Result<(), BundleError> {
    let m = member(r, "data.tar")?;
    let most = into.limits.total;
    let from = open(&m.name, "data.tar", ar::open_member(r, &m)?, most.saturating_add(most / 4).saturating_add(64 << 20))?;
    into.tar(phai_tar::Reader::of_others(from))
}
