//! Packages of the RPM families (openSUSE first): the file (LSB Core 5.0, chapter 25, "Package File Format"; its payload is cpio's "new ASCII" archive),
//! and their site's list (`repodata/primary.xml`), said again in the words `debian::Index` reads, so one engine chooses for every family.

use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};

use crate::deb::About;
use crate::place::Place;
use crate::BundleError;
use phai_tar::Kind;

const LEAD: [u8; 4] = [0xED, 0xAB, 0xEE, 0xDB];
const HEADER: [u8; 4] = [0x8E, 0xAD, 0xE8, 0x01];
/// The most of a header: its entries, and its bytes (rpm's own readers take 64 K and 256 MB; a kernel's package has 5 MB).
const ENTRIES: u32 = 1 << 16;
const STORE: u32 = 64 << 20;

/// A header's things by their numbers.
struct Header {
    index: Vec<[u32; 4]>,
    store: Vec<u8>,
}

fn be(b: &[u8]) -> u32 {
    b.iter().take(4).fold(0, |n, x| n << 8 | u32::from(*x))
}

impl Header {
    fn read(r: &mut impl Read, padded: bool) -> Result<Header, BundleError> {
        let mut h = [0; 16];
        r.read_exact(&mut h)?;
        let (n, size) = (be(&h[8..]), be(&h[12..]));
        if h[..4] != HEADER {
            return Err(BundleError::BadFormat("no header where one should be"));
        }
        if n > ENTRIES || size > STORE {
            return Err(BundleError::Limit("a header"));
        }
        let take = |r: &mut dyn Read, n: u64| -> Result<Vec<u8>, BundleError> {
            let mut b = vec![];
            r.take(n).read_to_end(&mut b)?;
            if b.len() as u64 == n { Ok(b) } else { Err(BundleError::BadFormat("cut short")) }
        };
        let index = take(r, u64::from(n) * 16)?.chunks_exact(16).map(|e| [be(e), be(&e[4..]), be(&e[8..]), be(&e[12..])]).collect();
        let store = take(r, u64::from(size))?;
        if padded {
            take(r, u64::from(size.wrapping_neg() % 8))?;
        }
        Ok(Header { index, store })
    }

    fn at(&self, tag: u32, kinds: &[u32]) -> Option<(&[u8], u32)> {
        let e = self.index.iter().find(|e| e[0] == tag && kinds.contains(&e[1]))?;
        Some((self.store.get(e[2] as usize..)?, e[3]))
    }

    /// Strings: one (6), several (8), one in several languages, the first without any (9).
    fn words(&self, tag: u32) -> Vec<String> {
        let Some((b, n)) = self.at(tag, &[6, 8, 9]) else { return vec![] };
        b.split(|c| *c == 0).take(n.min(ENTRIES) as usize).map(|w| String::from_utf8_lossy(w).into_owned()).collect()
    }

    fn word(&self, tag: u32) -> String {
        self.words(tag).into_iter().next().unwrap_or_default()
    }

    fn numbers(&self, tag: u32) -> Vec<u32> {
        self.at(tag, &[4]).map_or(vec![], |(b, n)| b.chunks_exact(4).take(n.min(ENTRIES) as usize).map(be).collect())
    }
}

fn headers(r: &mut impl Read) -> Result<Header, BundleError> {
    let mut lead = [0; 96];
    r.read_exact(&mut lead)?;
    if lead[..4] != LEAD || lead[4] != 3 {
        return Err(BundleError::BadFormat("not an .rpm of today's form"));
    }
    // 0: a program; 1: its source
    if lead[7] != 0 {
        return Err(BundleError::BadFormat("the source of a program, not the program"));
    }
    Header::read(r, true)?;
    Header::read(r, false)
}

/// What the package says of itself; its scripts are told of and never run.
pub fn look(r: &mut impl Read) -> Result<About, BundleError> {
    let h = headers(r)?;
    let epoch = h.numbers(1003).first().filter(|e| **e > 0).map_or(String::new(), |e| format!("{e}:"));
    let (names, flags, versions) = (h.words(1049), h.numbers(1048), h.words(1050));
    let needs = names.iter().enumerate().filter_map(|(i, n)| need(n, flags.get(i).map_or("", |f| sign(*f)), versions.get(i).map_or("", |v| v))).collect();
    Ok(About {
        name: h.word(1000),
        version: format!("{epoch}{}-{}", h.word(1001), h.word(1002)),
        arch: match &h.word(1022)[..] {
            "x86_64" => "amd64".into(),
            "aarch64" => "arm64".into(),
            "noarch" => "all".into(),
            o => o.into(),
        },
        about: h.word(1004),
        unpacked: h.numbers(1009).first().map_or(0, |n| u64::from(*n)),
        needs,
        scripts: [(1023, "before it is put"), (1024, "after it is put"), (1025, "before it is taken off"), (1026, "after it is taken off")]
            .into_iter()
            .filter(|(t, _)| !h.word(*t).is_empty())
            .map(|(_, w)| (w.to_owned(), vec![]))
            .collect(),
        ..About::default()
    })
}

/// RPMSENSE_LESS, GREATER and EQUAL.
fn sign(flags: u32) -> &'static str {
    match flags >> 1 & 7 {
        1 => "<<",
        2 => ">>",
        4 => "=",
        5 => "<=",
        6 => ">=",
        _ => "",
    }
}

/// The package's files into the box.
pub fn unpack(r: &mut impl Read, into: &mut Place) -> Result<(), BundleError> {
    let h = headers(r)?;
    if !matches!(&h.word(1124)[..], "cpio" | "") {
        return Err(BundleError::NotYet("an .rpm packed otherwise than with cpio"));
    }
    let mut head = [0; 6];
    r.read_exact(&mut head)?;
    let from = io::Cursor::new(head).chain(r);
    let most = into.limits.total;
    let from: Box<dyn Read + '_> = match head {
        [0x28, 0xB5, 0x2F, 0xFD, ..] => Box::new(phai_gzip::ZstdReader::new(from)),
        [0x1F, 0x8B, ..] => Box::new(phai_gzip::GzipReader::new(from)),
        [0xFD, b'7', b'z', b'X', b'Z', 0] => Box::new(crate::xz::XzReader::new(from, crate::xz::DICTIONARY, most)),
        [b'0', b'7', b'0', b'7', b'0', _] => Box::new(from),
        _ => return Err(BundleError::BadFormat("packed in a way not known")),
    };
    cpio(from.take(most.saturating_add(most / 4).saturating_add(64 << 20)), into)
}

/// The "new ASCII" archive: 6 bytes of magic, 13 numbers of 8 hexadecimal digits, the name, the bytes; name and bytes padded to 4.
fn cpio(mut r: impl Read, into: &mut Place) -> Result<(), BundleError> {
    // one file under several names: each is told, the bytes come with the last
    let (mut same, mut waiting): (HashMap<u32, Vec<String>>, usize) = (HashMap::new(), 0);
    loop {
        let mut h = [0; 110];
        r.read_exact(&mut h)?;
        if &h[..6] == b"07070X" {
            return Err(BundleError::NotYet("an .rpm with files over 4 GB"));
        }
        if &h[..5] != b"07070" || !matches!(h[5], b'1' | b'2') {
            return Err(BundleError::BadFormat("no name where one should be"));
        }
        let mut n = [0u32; 13];
        for (n, d) in n.iter_mut().zip(h[6..].chunks_exact(8)) {
            *n = std::str::from_utf8(d).ok().filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|d| u32::from_str_radix(d, 16).ok()).ok_or(BundleError::BadFormat("a number"))?;
        }
        let (ino, mode, links, size, long) = (n[0], n[1], n[4], u64::from(n[6]), n[11] as usize);
        if !(2..=4096).contains(&long) {
            return Err(BundleError::BadFormat("a name's length"));
        }
        let mut name = vec![0; long + (4 - (110 + long) % 4) % 4];
        r.read_exact(&mut name)?;
        let name = String::from_utf8(name[..long - 1].to_vec()).map_err(|_| BundleError::BadFormat("a name that is not UTF-8"))?;
        if name == "TRAILER!!!" {
            break;
        }
        let mut body = (&mut r).take(size);
        match mode & 0o170000 {
            0o040000 => into.entry(Kind::Directory, &name, "", mode, 0, &mut body)?,
            0o120000 => {
                if size > 4096 {
                    return Err(BundleError::BadFormat("a link's length"));
                }
                let mut to = String::new();
                (&mut body).read_to_string(&mut to)?;
                into.entry(Kind::Symlink, &name, &to, mode, 0, &mut io::empty())?;
            }
            0o100000 if links > 1 && size == 0 => {
                waiting += 1;
                if waiting > into.limits.entries {
                    return Err(BundleError::Limit("files' names"));
                }
                same.entry(ino).or_default().push(name);
            }
            0o100000 => {
                into.entry(Kind::File, &name, "", mode & 0o7777, size, &mut body)?;
                for other in same.remove(&ino).unwrap_or_default() {
                    into.entry(Kind::HardLink, &other, &name, 0, 0, &mut io::empty())?;
                }
            }
            _ => into.entry(Kind::Other(b'?'), &name, "", 0, 0, &mut io::empty())?,
        }
        io::copy(&mut body, &mut io::sink())?;
        let mut pad = [0; 3];
        r.read_exact(&mut pad[..(4 - size as usize % 4) % 4])?;
    }
    // files of no bytes under several names
    for all in same.into_values() {
        into.entry(Kind::File, &all[0], "", 0o644, 0, &mut io::empty())?;
        for other in &all[1..] {
            into.entry(Kind::HardLink, other, &all[0], 0, 0, &mut io::empty())?;
        }
    }
    Ok(())
}

/// A name as `debian::Index` can hold it: `libc.so.6(GLIBC_2.38)(64bit)` has the signs that part a list there.
fn named(n: &str) -> String {
    n.trim().chars().map(|c| match c { '(' => '[', ')' => ']', ':' => '¦', ',' => '‚', '|' => '‖', c if c.is_whitespace() => '_', c => c }).collect()
}

fn asked(name: &str, how: &str, version: &str) -> String {
    let n = named(name);
    if how.is_empty() || version.is_empty() { n } else { format!("{n} ({how} {version})") }
}

/// One need, in the index's words; None for what is rpm's own business and for what is asked only beside another package (`(a if b)`).
fn need(name: &str, how: &str, version: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.starts_with("rpmlib(") || name.starts_with("config(") {
        return None;
    }
    let Some(rich) = name.strip_prefix('(').and_then(|n| n.strip_suffix(')')) else { return Some(asked(name, how, version)) };
    if rich.contains(" if ") || rich.contains(" unless ") {
        return None;
    }
    let term = |t: &str| {
        let w: Vec<&str> = t.trim().trim_start_matches('(').split_whitespace().collect();
        match w[..] {
            [n, how, v, ..] => asked(n, match how { "<" => "<<", ">" => ">>", h => h }, v.trim_end_matches(')')),
            _ => asked(w.first().copied().unwrap_or(""), "", ""),
        }
    };
    let choices: Vec<String> = rich.split(" or ").map(|c| term(c.split(" with ").next().unwrap_or(c).split(" and ").next().unwrap_or(c))).filter(|c| !c.is_empty()).collect();
    Some(choices.join(" | ")).filter(|c| !c.is_empty())
}

/// What stands for a sign in XML.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let end = rest.char_indices().take(10).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| match &rest[..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => n.strip_prefix("#x").and_then(|h| u32::from_str_radix(h, 16).ok()).or_else(|| n.strip_prefix('#')?.parse().ok()).and_then(char::from_u32),
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => out.push('&'),
        }
    }
    out + rest
}

/// XML read tag by tag: what stood before the tag, and the tag with its attributes. What a list of a program's needs may be, no more: a comment or a
/// CDATA with `>` in it is taken as text.
pub struct Tags<R> {
    r: R,
    text: Vec<u8>,
    tag: Vec<u8>,
}

/// The longest tag, or text between two.
const TAG: u64 = 4 << 20;

impl<R: BufRead> Tags<R> {
    pub fn new(r: R) -> Tags<R> {
        Tags { r, text: vec![], tag: vec![] }
    }

    /// The next tag (`name a="1"`, `/name`), the text before it as it is written (`plain`); None at the end.
    pub fn next(&mut self) -> io::Result<Option<(&str, &str)>> {
        self.text.clear();
        self.tag.clear();
        (&mut self.r).take(TAG).read_until(b'<', &mut self.text)?;
        if self.text.pop() != Some(b'<') {
            return Ok(None);
        }
        (&mut self.r).take(TAG).read_until(b'>', &mut self.tag)?;
        if self.tag.pop() != Some(b'>') {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "XML cut short"));
        }
        // no list of today is in other letters; what is not UTF-8 is passed over
        Ok(Some((std::str::from_utf8(&self.tag).unwrap_or(""), std::str::from_utf8(&self.text).unwrap_or(""))))
    }
}

/// An attribute's value in a tag.
pub fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    while let Some(i) = rest.find(name) {
        let before = rest[..i].ends_with(char::is_whitespace);
        rest = &rest[i + name.len()..];
        if let (true, Some(v)) = (before, rest.strip_prefix("=\"")) {
            return v.split_once('"').map(|v| plain(v.0));
        }
    }
    None
}

/// `primary.xml` as the text of a `Packages` file, `under` being the folder its places are told from. Only what is for this machine (`x86_64`, `aarch64`).
pub fn list(r: impl BufRead, under: &str, arch: &str, out: &mut impl Write) -> Result<(), BundleError> {
    let mut t = Tags::new(r);
    let (mut p, mut needs, mut gives) = (HashMap::<&str, String>::new(), Vec::<String>::new(), Vec::<String>::new());
    let mut into = 0;
    // told by thousands and asked for by no program: what a kernel gives its modules, what a program opens
    let idle = |n: &str| ["ksym(", "ksym-provides(", "kernel(", "kmod(", "modalias(", "debuginfo(", "mimehandler(", "metainfo(", "application(", "locale(", "weakremover(", "product"].iter().any(|i| n.starts_with(i));
    // a library's part of one version is there when the library is: `libc.so.6(GLIBC_2.38)(64bit)` is asked for as `libc.so.6()(64bit)`
    let fewer = |all: &mut Vec<String>| {
        let mut seen = std::collections::HashSet::new();
        for n in all.iter_mut().filter(|n| n.contains(".so") && n.contains("][") && !n.contains(" ")) {
            let (lib, rest) = n.split_once('[').unwrap_or((n, ""));
            *n = format!("{lib}[]{}", rest.split_once(']').map_or("", |r| r.1));
        }
        all.retain(|n| seen.insert(n.clone()));
    };
    let version = |tag: &str| {
        let epoch = attribute(tag, "epoch").filter(|e| e != "0" && !e.is_empty()).map_or(String::new(), |e| e + ":");
        attribute(tag, "ver").map_or(String::new(), |v| format!("{epoch}{v}{}", attribute(tag, "rel").map_or(String::new(), |r| format!("-{r}"))))
    };
    while let Some((tag, text)) = t.next()? {
        let name = tag.split([' ', '/', '\n', '\t']).next().unwrap_or("");
        match name {
            "package" => {
                p.clear();
                needs.clear();
                gives.clear();
            }
            "version" => _ = p.insert("Version", version(tag)),
            "size" => {
                _ = p.insert("Size", attribute(tag, "package").unwrap_or_default());
                _ = p.insert("Installed-Size", attribute(tag, "installed").and_then(|n| n.parse::<u64>().ok()).map_or("0".into(), |n| n.div_ceil(1024).to_string()));
            }
            "checksum" => _ = p.insert("kind", attribute(tag, "type").unwrap_or_default()),
            "location" => _ = p.insert("Filename", attribute(tag, "href").map_or(String::new(), |h| h.strip_prefix("../").map_or(format!("{under}{h}"), str::to_owned))),
            "rpm:provides" => into = 1,
            "rpm:requires" => into = 2,
            "rpm:entry" if into > 0 => {
                let how = match &attribute(tag, "flags").unwrap_or_default()[..] { "EQ" => "=", "GE" => ">=", "LE" => "<=", "GT" => ">>", "LT" => "<<", _ => "" };
                let n = attribute(tag, "name").unwrap_or_default();
                if idle(&n) {
                } else if into == 1 {
                    gives.push(asked(&n, how, &version(tag)));
                } else {
                    needs.extend(need(&n, how, &version(tag)));
                }
            }
            "" => match tag.get(1..).unwrap_or("") {
                "name" => _ = p.insert("Package", named(&plain(text))),
                "arch" => _ = p.insert("arch", text.into()),
                "summary" => _ = p.insert("Description", plain(text).split_whitespace().collect::<Vec<_>>().join(" ")),
                "checksum" => _ = p.insert("sum", text.trim().into()),
                "rpm:provides" | "rpm:requires" => into = 0,
                // a program or a library's starter, which another package may name by its place
                "file" if text.starts_with('/') && (text.contains("/bin/") || text.contains("/sbin/")) => gives.push(named(&plain(text))),
                "package" => {
                    let kind = match p.get("kind").map(|k| &k[..]) { Some("sha256") => "SHA256", Some("sha512") => "SHA512", _ => continue };
                    if !p.get("arch").is_some_and(|a| a == arch || a == "noarch") {
                        continue;
                    }
                    fewer(&mut needs);
                    fewer(&mut gives);
                    for k in ["Package", "Version", "Description", "Size", "Installed-Size", "Filename"] {
                        writeln!(out, "{k}: {}", p.get(k).map_or("", |v| v))?;
                    }
                    writeln!(out, "{kind}: {}", p.get("sum").map_or("", |v| v))?;
                    if !needs.is_empty() {
                        writeln!(out, "Depends: {}", needs.join(", "))?;
                    }
                    if !gives.is_empty() {
                        writeln!(out, "Provides: {}", gives.join(", "))?;
                    }
                    writeln!(out)?;
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debian::Index;
    use crate::versions::Way;

    const LIST: &str = r#"<?xml version="1.0"?><metadata packages="4">
<package type="rpm"><name>raan</name><arch>x86_64</arch><version epoch="0" ver="1.2" rel="3.1"/>
<checksum type="sha512" pkgid="YES">11223344112233441122334411223344112233441122334411223344112233441122334411223344112233441122334411223344112233441122334411223344</checksum>
<summary>a shop &amp; more</summary><description>x</description><size package="10" installed="2049" archive="3"/><location href="../x86_64/raan-1.2-3.1.x86_64.rpm"/>
<format><rpm:provides><rpm:entry name="raan" flags="EQ" epoch="0" ver="1.2" rel="3.1"/></rpm:provides>
<rpm:requires><rpm:entry name="/usr/bin/sh"/><rpm:entry name="rpmlib(CompressedFileNames)" flags="LE" ver="3.0.4"/><rpm:entry name="libc.so.6(GLIBC_2.38)(64bit)"/><rpm:entry name="data" flags="GE" epoch="0" ver="1.2"/><rpm:entry name="(plug if other)"/><rpm:entry name="(none or data &gt;= 1)"/></rpm:requires>
<file>/usr/bin/raan</file></format></package>
<package type="rpm"><name>sh</name><arch>noarch</arch><version epoch="1" ver="5" rel="1"/><checksum type="sha256" pkgid="YES">2222222222222222222222222222222222222222222222222222222222222222</checksum><summary/><size package="1" installed="1"/><location href="noarch/sh.rpm"/><format><file>/usr/bin/sh</file></format></package>
<package type="rpm"><name>glibc</name><arch>x86_64</arch><version epoch="0" ver="2.40" rel="1"/><checksum type="sha256" pkgid="YES">3322222222222222222222222222222222222222222222222222222222222222</checksum><summary>c</summary><size package="1" installed="1"/><location href="c.rpm"/><format><rpm:provides><rpm:entry name="libc.so.6()(64bit)"/><rpm:entry name="libc.so.6(GLIBC_2.38)(64bit)"/><rpm:entry name="ksym(x)" flags="EQ" ver="1"/></rpm:provides></format></package>
<package type="rpm"><name>data</name><arch>noarch</arch><version epoch="0" ver="1.10" rel="1"/><checksum type="sha256" pkgid="YES">4422222222222222222222222222222222222222222222222222222222222222</checksum><summary>d</summary><size package="1" installed="1"/><location href="d.rpm"/><format/></package>
<package type="rpm"><name>other</name><arch>i586</arch><version epoch="0" ver="1" rel="1"/><checksum type="sha256" pkgid="YES">5522222222222222222222222222222222222222222222222222222222222222</checksum><summary>d</summary><size package="1" installed="1"/><location href="o.rpm"/><format/></package></metadata>"#;

    #[test]
    fn a_site_s_list_in_the_index_s_words() {
        let mut text = vec![];
        list(LIST.as_bytes(), "x86_64/", "x86_64", &mut text).unwrap();
        let mut i = Index::of(Way::Rpm);
        i.add(0, &text[..]).unwrap();
        let p = i.get("raan").unwrap();
        assert_eq!((&p.version[..], &p.about[..], p.size, p.unpacked, &p.file[..], p.sum.len()), ("1.2-3.1", "a shop & more", 10, 3072, "x86_64/raan-1.2-3.1.x86_64.rpm", 64));
        assert_eq!(p.needs, ["/usr/bin/sh", "libc.so.6[][64bit]", "data (>= 1.2)", "none | data (>= 1)"]);
        assert_eq!((&i.get("sh").unwrap().version[..], &i.get("glibc").unwrap().file[..]), ("1:5-1", "x86_64/c.rpm"));
        assert!(i.get("other").is_none());
        let (all, lacks) = i.whole(&["raan"], &[], None);
        assert_eq!((all.iter().map(|p| &p.name[..]).collect::<Vec<_>>(), lacks), (vec!["raan", "sh", "glibc", "data"], vec![]));
    }

    #[test]
    fn needs_that_are_sentences() {
        assert_eq!(need("(a >= 3.3 with a < 4)", "", ""), Some("a (>= 3.3)".into()));
        assert_eq!(need("(compat or rpmlib(X))", "", ""), Some("compat | rpmlib[X]".into()));
        assert_eq!((need("(a = 1 if b)", "", ""), need("rpmlib(Y)", "<=", "3"), need("()", "", "")), (None, None, None));
        assert_eq!(need("perl(File::Spec)", "", ""), Some("perl[File¦¦Spec]".into()));
        assert_eq!(plain("&lt;&#x41;&#66;&amp;amp;&nope;&"), "<AB&amp;&nope;&");
    }
}
