//! A family's lists: brought, believed for their signature alone, kept, and read.
//!
//! `InRelease` is believed when one of the keys this program carries signed it, when it is of the suite asked for, and when it is not older than the one held (an old list,
//! signed as well, would bring back programs with holes since mended). What it names is believed for its SHA-256; packages for the SHA-256 in those.

use crate::catalogue::{self, App};
use crate::family::{Family, Source, ARCH};
use crate::{disk, folder, fresh, Home, Trouble, Work};
use phai_bundle::debian::{digits, Index, Listed, Release};
use phai_bundle::{pgp, rpm, versions, xz::XzReader, xz::DICTIONARY};
use phai_update::web::{self, Site, Wanted, Way};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

/// The most a signed list, and an opened list of packages or of programs, may be.
const SIGNED: usize = 8 << 20;
const OPENED: u64 = 1 << 30;
const ICON: u64 = 1 << 20;
const ICONS: usize = 50_000;

fn at(h: &Home, f: &Family, s: &Source) -> PathBuf {
    h.cache.join(f.id).join(s.name)
}

/// What a signed list says, once it is believed.
pub fn believed(s: &Source, message: &str, held: u64) -> Result<Release, Trouble> {
    let no = |why: String| Trouble::Web(web::Trouble::Forged(format!("{}{}: {why}", s.url, s.suite)));
    let keys: Vec<_> = s.keys.iter().flat_map(|k| pgp::keys(k)).collect();
    let r = Release::read(&pgp::text(message, &keys).ok_or_else(|| no("not signed by its makers".into()))?);
    if r.of() != s.codename {
        return Err(no(format!("a list of {:?}, not of {}", r.of(), s.codename)));
    }
    if r.when() == 0 || r.when() < held {
        return Err(no(format!("older than the one here ({} before {held})", r.when())));
    }
    Ok(r)
}

/// One of the files `repomd.xml` names: its kind, its place under the suite, its bytes, its SHA-256 or SHA-512.
type Named = (String, String, u64, Vec<u8>);

/// What `repomd.xml` says (createrepo's form), once the signature beside it is believed: when it was made as the other family writes it, and its files.
pub fn believed_apart(s: &Source, message: &[u8], signature: &str, held: u64) -> Result<(u64, Vec<Named>), Trouble> {
    let no = |why: String| Trouble::Web(web::Trouble::Forged(format!("{}{}: {why}", s.url, s.suite)));
    let keys: Vec<_> = s.keys.iter().flat_map(|k| pgp::keys(k)).collect();
    if !pgp::apart(message, signature, &keys) {
        return Err(no("not signed by its makers".into()));
    }
    let broken = |e: std::io::Error| no(e.to_string());
    let (mut t, mut when, mut of, mut all) = (rpm::Tags::new(message), 0, vec![], vec![]);
    let (mut kind, mut place, mut size, mut sum) = (String::new(), String::new(), 0, vec![]);
    while let Some((tag, text)) = t.next().map_err(broken)? {
        match tag.split([' ', '\n']).next().unwrap_or("") {
            "data" => (kind, place, size, sum) = (rpm::attribute(tag, "type").unwrap_or_default(), String::new(), 0, vec![]),
            "distro" => of.extend(rpm::attribute(tag, "cpeid")),
            "location" => place = rpm::attribute(tag, "href").unwrap_or_default(),
            "/revision" => when = text.trim().parse().unwrap_or(0),
            "/size" => size = text.trim().parse().unwrap_or(0),
            "/checksum" => sum = digits::<64>(text.trim()).map(Vec::from).or(digits::<32>(text.trim()).map(Vec::from)).unwrap_or_default(),
            "/data" => {
                let fine = place.starts_with("repodata/") && !place.contains("..") && place.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b));
                if fine && size > 0 && !sum.is_empty() {
                    all.push((kind.clone(), place.clone(), size, sum.clone()));
                }
            }
            _ => {}
        }
    }
    if of != [s.codename] {
        return Err(no(format!("a list of {of:?}, not of {}", s.codename)));
    }
    let when = stamp(when);
    if when == 0 || when < held {
        return Err(no(format!("older than the one here ({when} before {held})")));
    }
    Ok((when, all))
}

/// Seconds since 1970 as YYYYMMDDhhmmss; 0 stays.
fn stamp(t: u64) -> u64 {
    if t == 0 || t > 253_402_300_799 {
        return 0;
    }
    let (y, m, d) = phai_sys::tz::civil_from_days((t / 86400) as i64);
    let s = t % 86400;
    (y as u64 * 10000 + u64::from(m) * 100 + u64::from(d)) * 1_000_000 + s / 3600 * 10000 + s / 60 % 60 * 100 + s % 60
}

/// The lists of a family of `.rpm`: openSUSE's list of packages is said again as Debian writes one, once for each time it comes new.
fn refresh_rpm(h: &Home, f: &Family, s: &Source, said: &dyn Fn(Work), stop: &AtomicBool) -> Result<(), Trouble> {
    let dir = at(h, f, s);
    folder(&dir)?;
    let site = Site::parse(s.url).ok_or_else(|| Trouble::Unknown(s.url.into()))?;
    let mut way = Way::sent_on();
    said(Work::List(s.name, 0, 0));
    let message = site.small(&mut way, &format!("{}/repodata/repomd.xml", s.suite), SIGNED)?;
    let signature = site.small(&mut way, &format!("{}/repodata/repomd.xml.asc", s.suite), 1 << 16)?;
    let held = std::fs::read_to_string(dir.join("when")).ok().and_then(|w| w.trim().parse().ok()).unwrap_or(0);
    let (when, all) = believed_apart(s, &message, &String::from_utf8_lossy(&signature), held)?;
    let mut bring = |kind: &str, to: &str, most: u64| -> Result<PathBuf, Trouble> {
        let Some((_, place, size, sum)) = all.iter().find(|n| n.0 == kind) else { return Err(Trouble::Web(web::Trouble::Nothing(kind.into()))) };
        if *size > most {
            return Err(Trouble::Web(web::Trouble::Forged(format!("{place}: {size} bytes"))));
        }
        let to = dir.join(to);
        site.bring(&mut way, &Wanted { file: &format!("{}/{place}", s.suite), size: *size, sum }, &to, &|a, b| said(Work::List(s.name, a, b)), stop)?;
        Ok(to)
    };
    // what was said again already is not brought once more, nor kept in two forms
    let mark = pgp::hex(&all.iter().find(|n| n.0 == "primary").map_or(vec![], |n| n.3.clone()));
    let primary = if std::fs::read_to_string(dir.join("Packages.of")).is_ok_and(|m| m == mark) && dir.join("Packages").is_file() { None } else { Some(bring("primary", "primary.xml.zst", 256 << 20)?) };
    bring("appdata", "appdata.xml.gz", 64 << 20)?;
    let icons = bring("appdata-icons", "oss.icons.tar.gz", 64 << 20)?;
    unpack_icons(&icons, &dir.join("oss.icons"))?;
    if let Some(primary) = primary {
        said(Work::Choosing);
        let (new, from) = (dir.join("Packages.new"), std::fs::File::open(&primary).map_err(disk(&primary))?);
        let mut out = BufWriter::with_capacity(1 << 16, std::fs::File::create(&new).map_err(disk(&new))?);
        let xml = BufReader::with_capacity(1 << 16, phai_gzip::ZstdReader::new(BufReader::new(from)).take(OPENED));
        rpm::list(xml, &format!("{}/", s.suite), if ARCH == "arm64" { "aarch64" } else { "x86_64" }, &mut out).map_err(|e| Trouble::Package(primary.display().to_string(), e))?;
        out.flush().map_err(disk(&new))?;
        let to = dir.join("Packages");
        std::fs::rename(&new, &to).map_err(disk(&to))?;
        fresh(&dir.join("Packages.of"), mark.as_bytes())?;
        let _ = std::fs::remove_file(&primary);
    }
    fresh(&dir.join("version"), s.codename.rsplit(':').next().unwrap_or("").as_bytes())?;
    fresh(&dir.join("when"), when.to_string().as_bytes())
}

/// Brings what is new of a family's lists.
pub fn refresh(h: &Home, f: &Family, said: &dyn Fn(Work), stop: &AtomicBool) -> Result<(), Trouble> {
    for s in f.sources {
        if f.way == versions::Way::Rpm {
            refresh_rpm(h, f, s, said, stop)?;
            continue;
        }
        let dir = at(h, f, s);
        folder(&dir)?;
        let site = Site::parse(s.url).ok_or_else(|| Trouble::Unknown(s.url.into()))?;
        let mut way = Way::sent_on();
        said(Work::List(s.name, 0, 0));
        let message = site.small(&mut way, &format!("{}/InRelease", s.suite), SIGNED)?;
        let held = std::fs::read_to_string(dir.join("when")).ok().and_then(|w| w.trim().parse().ok()).unwrap_or(0);
        let r = believed(s, &String::from_utf8_lossy(&message), held)?;
        let mut bring = |name: &str, to: &str| -> Result<PathBuf, Trouble> {
            let Some(Listed { size, sha256, .. }) = r.file(name) else { return Err(Trouble::Web(web::Trouble::Nothing(name.into()))) };
            // by its hash, so that a list changed over there while it comes is still the one signed
            let (folder, _) = name.rsplit_once('/').unwrap_or(("", ""));
            let file = format!("{}/{folder}/by-hash/SHA256/{}", s.suite, pgp::hex(sha256));
            let to = dir.join(to);
            site.bring(&mut way, &Wanted { file: &file, size: *size, sum: sha256 }, &to, &|a, b| said(Work::List(s.name, a, b)), stop)?;
            Ok(to)
        };
        for part in f.parts {
            bring(&format!("{part}/binary-{ARCH}/Packages.xz"), &format!("{part}.Packages.xz"))?;
            if s.words {
                bring(&format!("{part}/dep11/Components-{ARCH}.yml.xz"), &format!("{part}.Components.yml.xz"))?;
                let icons = bring(&format!("{part}/dep11/icons-64x64.tar.gz"), &format!("{part}.icons.tar.gz"))?;
                unpack_icons(&icons, &dir.join(format!("{part}.icons")))?;
            }
        }
        fresh(&dir.join("version"), r.version.as_bytes())?;
        fresh(&dir.join("when"), r.when().to_string().as_bytes())?;
    }
    Ok(())
}

/// The programs' pictures, each a file; once for each time they come new.
fn unpack_icons(from: &std::path::Path, to: &std::path::Path) -> Result<(), Trouble> {
    let of = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| Ok(format!("{} {:?}", m.len(), m.modified()?))).unwrap_or_default();
    if !of(from).is_empty() && std::fs::read_to_string(to.join(".of")).is_ok_and(|o| o == of(from)) {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(to);
    folder(to)?;
    let mut tar = phai_tar::Reader::of_others(phai_gzip::GzipReader::new(BufReader::new(std::fs::File::open(from).map_err(disk(from))?)).take(OPENED));
    let broken = |e: std::io::Error| Trouble::Disk(format!("{}: {e}", from.display()));
    let mut n = 0;
    while let Some(e) = tar.next_header().map_err(broken)? {
        // openSUSE's are in folders by their size; one size is enough
        let name = String::from_utf8_lossy(&e.path).trim_start_matches("./").trim_start_matches("64x64/").to_owned();
        if e.kind != phai_tar::Kind::File || e.size > ICON || !catalogue::picture(&name) {
            continue;
        }
        n += 1;
        if n > ICONS {
            break;
        }
        let mut b = vec![];
        tar.read_to_end(&mut b).map_err(broken)?;
        std::fs::write(to.join(&name), b).map_err(disk(to))?;
    }
    fresh(&to.join(".of"), of(from).as_bytes())
}

/// When the lists here were made (YYYYMMDDhhmmss of the newest of them: a release's own is of the day it came out); None when one of them is not here, or a file of theirs was taken away since.
pub fn when(h: &Home, f: &Family) -> Option<u64> {
    let whole = |s: &Source| {
        let d = at(h, f, s);
        let words = |p: &str| if f.way == versions::Way::Rpm { d.join("appdata.xml.gz") } else { d.join(format!("{p}.Components.yml.xz")) };
        let list = |p: &str| if f.way == versions::Way::Rpm { d.join("Packages") } else { d.join(format!("{p}.Packages.xz")) };
        f.parts.iter().all(|p| list(p).is_file() && (!s.words || words(p).is_file())).then_some(d)
    };
    f.sources.iter().map(|s| std::fs::read_to_string(whole(s)?.join("when")).ok()?.trim().parse().ok()).collect::<Option<Vec<u64>>>()?.into_iter().max()
}

/// All packages of the family, as the lists here say.
pub fn index(h: &Home, f: &Family) -> Result<Index, Trouble> {
    when(h, f).ok_or(Trouble::NoLists)?;
    let mut i = Index::of(f.way);
    for (n, s) in f.sources.iter().enumerate() {
        if f.way == versions::Way::Rpm {
            let p = at(h, f, s).join("Packages");
            i.add(n, BufReader::with_capacity(1 << 16, std::fs::File::open(&p).map_err(disk(&p))?)).map_err(|e| Trouble::Package(p.display().to_string(), e))?;
            continue;
        }
        for part in f.parts {
            let p = at(h, f, s).join(format!("{part}.Packages.xz"));
            let from = std::fs::File::open(&p).map_err(disk(&p))?;
            i.add(n, BufReader::with_capacity(1 << 16, XzReader::new(BufReader::new(from), DICTIONARY, OPENED))).map_err(|e| Trouble::Package(p.display().to_string(), e))?;
        }
    }
    Ok(i)
}

/// The programs a person may look for.
pub fn apps(h: &Home, f: &Family) -> Result<Vec<App>, Trouble> {
    when(h, f).ok_or(Trouble::NoLists)?;
    let mut all = vec![];
    for s in f.sources.iter().filter(|s| s.words) {
        if f.way == versions::Way::Rpm {
            let p = at(h, f, s).join("appdata.xml.gz");
            let from = phai_gzip::GzipReader::new(BufReader::new(std::fs::File::open(&p).map_err(disk(&p))?)).take(OPENED);
            all.extend(catalogue::read_xml(BufReader::with_capacity(1 << 16, from)).map_err(disk(&p))?);
            continue;
        }
        for part in f.parts {
            let p = at(h, f, s).join(format!("{part}.Components.yml.xz"));
            let from = std::fs::File::open(&p).map_err(disk(&p))?;
            all.extend(catalogue::read(BufReader::with_capacity(1 << 16, XzReader::new(BufReader::new(from), DICTIONARY, OPENED))).map_err(disk(&p))?);
        }
    }
    Ok(all)
}

/// A program's picture out of the family's own.
pub fn icon(h: &Home, f: &Family, name: &str) -> Option<PathBuf> {
    catalogue::picture(name).then_some(())?;
    f.sources.iter().filter(|s| s.words).flat_map(|s| f.parts.iter().map(move |p| at(h, f, s).join(format!("{p}.icons")).join(name))).find(|p| p.is_file())
}
