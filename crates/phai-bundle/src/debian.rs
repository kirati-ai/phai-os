//! What a family of Debian's kind has to give: its signed list (`InRelease`), the packages (`Packages`), and of those the ones a program
//! needs, chosen as Debian Policy 7 says (Depends, Pre-Depends, `a | b`, Provides). Text in, plain data out; nothing here goes to the network.
//!
//! What if: a list that names a file twice, or none (the first, or refused); a package that needs what nobody has (said by name); a ring of
//! needs (each taken once); a name with something in it no package has (passed over); a hundred thousand packages (one pass, looked up by name).

use crate::versions::Way;
use crate::{deb::About, BundleError};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::BufRead;

/// One file of the signed list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// The signed list, its signature already checked (`pgp::text`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Release {
    pub suite: String,
    pub codename: String,
    pub version: String,
    /// As written: `Sat, 21 Nov 2026 09:15:44 UTC`.
    pub date: String,
    pub files: Vec<Listed>,
}

/// 64 hexadecimal digits as 32 bytes.
pub fn sum(s: &str) -> Option<[u8; 32]> {
    digits(s)
}

pub fn digits<const N: usize>(s: &str) -> Option<[u8; N]> {
    let mut out = [0; N];
    if s.len() != 2 * N || !s.is_ascii() {
        return None;
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

impl Release {
    pub fn read(text: &str) -> Release {
        let (mut r, mut sums) = (Release::default(), false);
        for l in text.lines() {
            if let Some(l) = l.strip_prefix(' ') {
                if let (true, [hash, size, name]) = (sums, &l.split_whitespace().collect::<Vec<_>>()[..]) {
                    if let (Some(sha256), Ok(size)) = (sum(hash), size.parse()) {
                        r.files.push(Listed { name: (*name).into(), size, sha256 });
                    }
                }
                continue;
            }
            let (k, v) = l.split_once(':').unwrap_or((l, ""));
            sums = k == "SHA256";
            match k {
                "Suite" => r.suite = v.trim().into(),
                "Codename" => r.codename = v.trim().into(),
                "Version" => r.version = v.trim().into(),
                "Date" => r.date = v.trim().into(),
                _ => {}
            }
        }
        r
    }

    /// What it is a list of: Debian names each by its code (`trixie-updates`), Ubuntu gives all of a release one code and tells them apart by the suite (`resolute-updates`).
    pub fn of(&self) -> &str {
        if !self.codename.is_empty() && self.suite.starts_with(&self.codename) { &self.suite } else { &self.codename }
    }

    pub fn file(&self, name: &str) -> Option<&Listed> {
        self.files.iter().find(|f| f.name == name)
    }

    /// When it was made, as a number that grows with time (YYYYMMDDhhmmss); 0 when it cannot be read.
    pub fn when(&self) -> u64 {
        let w: Vec<&str> = self.date.split([' ', ':', ',']).filter(|s| !s.is_empty()).collect();
        let [_, d, m, y, h, min, s, ..] = w[..] else { return 0 };
        let Some(m) = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|x| *x == m) else { return 0 };
        [y, d, h, min, s].iter().map(|x| x.parse::<u64>()).collect::<Result<Vec<_>, _>>().map_or(0, |n| (((n[0] * 100 + m as u64 + 1) * 100 + n[1]) * 100 + n[2]) * 10_000 + n[3] * 100 + n[4])
    }
}

/// A package on offer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// Its first line.
    pub about: String,
    pub needs: Vec<String>,
    pub gives: Vec<String>,
    /// Bytes to bring, and on the disk.
    pub size: u64,
    pub unpacked: u64,
    /// SHA-256 or SHA-512, by its length.
    pub sum: Vec<u8>,
    pub file: String,
    /// In every Debian (`Priority: required`): the first of several that give the same.
    pub required: bool,
    /// Which of the places it is from.
    pub from: usize,
}

/// The longest line read, and the most packages of one list.
const LINE: usize = 1 << 20;
const MOST: usize = 400_000;

#[derive(Debug, Default)]
pub struct Index {
    pub all: Vec<Package>,
    /// How its versions are ordered.
    pub way: Way,
    by: HashMap<String, usize>,
    given: HashMap<String, Vec<(usize, String)>>,
}

/// Commas' parts, without the spaces around them.
fn list(v: &str) -> Vec<String> {
    v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// `name[:arch] [(how version)]`.
fn one(s: &str) -> (&str, Option<(&str, &str)>) {
    let (name, rest) = s.split_once('(').map_or((s, ""), |(n, r)| (n, r));
    let name = name.trim().split(':').next().unwrap_or("");
    let ask = rest.trim_end().strip_suffix(')').map(str::trim).and_then(|r| {
        let at = r.find(|c: char| !"<>=".contains(c))?;
        Some((&r[..at], r[at..].trim()))
    });
    (name, ask)
}

/// A name a file may have under the site: no way out of it, nothing a request would read otherwise.
fn plain(file: &str) -> bool {
    !file.starts_with('/') && file.split('/').all(|p| !p.is_empty() && p != "." && p != "..") && file.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._-+~%:".contains(&b))
}

impl Index {
    pub fn of(way: Way) -> Index {
        Index { way, ..Index::default() }
    }

    /// The packages of one `Packages` file more; of two of one name the higher version stays.
    pub fn add(&mut self, from: usize, mut r: impl BufRead) -> Result<(), BundleError> {
        let (mut p, mut line) = (Package { from, ..Package::default() }, vec![]);
        loop {
            line.clear();
            let n = std::io::Read::take(&mut r, LINE as u64).read_until(b'\n', &mut line)?;
            if n == LINE {
                return Err(BundleError::Limit("a line of the list of packages"));
            }
            let l = String::from_utf8_lossy(&line);
            let l = l.trim_end();
            if l.is_empty() {
                let whole = std::mem::replace(&mut p, Package { from, ..Package::default() });
                if !whole.name.is_empty() && whole.size > 0 && !whole.sum.is_empty() && plain(&whole.file) {
                    self.put(whole)?;
                }
                if n == 0 {
                    return Ok(());
                }
                continue;
            }
            let Some((k, v)) = l.split_once(": ").filter(|_| !l.starts_with([' ', '\t'])) else { continue };
            match k {
                "Package" => p.name = v.into(),
                "Version" => p.version = v.into(),
                "Description" => p.about = v.into(),
                // what must be there before it goes first
                "Pre-Depends" => p.needs.splice(0..0, list(v)).for_each(drop),
                "Depends" => p.needs.extend(list(v)),
                "Provides" => p.gives = list(v),
                "Priority" => p.required = v == "required",
                "Size" => p.size = v.parse().unwrap_or(0),
                "Installed-Size" => p.unpacked = v.parse::<u64>().unwrap_or(0).saturating_mul(1024),
                "SHA256" => p.sum = sum(v).map(Vec::from).unwrap_or_default(),
                "SHA512" => p.sum = digits::<64>(v).map(Vec::from).unwrap_or_default(),
                "Filename" => p.file = v.trim_start_matches("./").into(),
                _ => {}
            }
        }
    }

    fn put(&mut self, p: Package) -> Result<(), BundleError> {
        if let Some(&i) = self.by.get(&p.name) {
            if self.way.compare(&p.version, &self.all[i].version).is_gt() {
                self.gives(i, false);
                self.all[i] = p;
                self.gives(i, true);
            }
            return Ok(());
        }
        if self.all.len() >= MOST {
            return Err(BundleError::Limit("the number of packages"));
        }
        self.by.insert(p.name.clone(), self.all.len());
        self.all.push(p);
        self.gives(self.all.len() - 1, true);
        Ok(())
    }

    fn gives(&mut self, i: usize, on: bool) {
        for g in &self.all[i].gives {
            let (name, ask) = one(g);
            let all = self.given.entry(name.to_owned()).or_default();
            all.retain(|x| x.0 != i);
            if on {
                all.push((i, ask.map(|a| a.1.to_owned()).unwrap_or_default()));
            }
        }
    }

    pub fn get(&self, name: &str) -> Option<&Package> {
        self.by.get(name).map(|i| &self.all[*i])
    }

    /// Whether `have` (a package by its place) is what `s` (one choice) asks for.
    fn meets(&self, i: usize, s: &str) -> bool {
        let (name, ask) = one(s);
        let p = &self.all[i];
        let right = |v: &str| ask.is_none_or(|(how, want)| self.way.holds(v, how, want));
        // what is given without a version answers only who asks for none (Policy 7.5)
        p.name == name && right(&p.version) || self.given.get(name).is_some_and(|g| g.iter().any(|(j, v)| *j == i && if v.is_empty() { ask.is_none() } else { right(v) }))
    }

    /// All that `first` packages and `needs` ask for, each once, those of the packages' own order first. What nobody gives is in the second list.
    pub fn whole(&self, first: &[&str], needs: &[String], own: Option<&About>) -> (Vec<&Package>, Vec<String>) {
        let (mut have, mut order, mut lacks) = (HashSet::new(), vec![], vec![]);
        let mut left: VecDeque<String> = first.iter().map(|s| (*s).to_owned()).chain(needs.iter().cloned()).collect();
        while let Some(need) = left.pop_front() {
            let choices: Vec<&str> = need.split('|').map(str::trim).collect();
            if choices.iter().any(|c| USELESS.contains(&one(c).0)) || own.is_some_and(|a| choices.iter().any(|c| one(c).0 == a.name)) {
                continue;
            }
            let of = |c: &str| {
                let (name, _) = one(c);
                let mut given: Vec<usize> = self.given.get(name).into_iter().flatten().map(|g| g.0).filter(|i| self.meets(*i, c)).collect();
                // the one every Debian has, else the smallest
                given.sort_by_key(|i| (!self.all[*i].required, self.all[*i].unpacked, *i));
                self.by.get(name).copied().filter(|i| self.meets(*i, c)).into_iter().chain(given).collect::<Vec<_>>()
            };
            let all: Vec<usize> = choices.iter().flat_map(|c| of(c)).collect();
            if all.iter().any(|i| have.contains(i)) {
                continue;
            }
            match all.first() {
                Some(&i) => {
                    have.insert(i);
                    order.push(i);
                    left.extend(self.all[i].needs.iter().cloned());
                }
                None => {
                    if !lacks.contains(&need) {
                        lacks.push(need);
                    }
                }
            }
        }
        (order.into_iter().map(|i| &self.all[i]).collect(), lacks)
    }
}

/// In every Debian, so named by no package that needs them (Policy 3.8): the links at the top (`/lib`); the C library's `C.UTF-8`, without
/// which a program takes a Thai letter for three signs (nano, 2026-12-30); and what a program's own starting script may call.
pub fn always(way: Way) -> &'static [&'static str] {
    match way {
        Way::Debian => &["base-files", "libc-bin", "dash", "coreutils", "sed", "grep", "debianutils", "findutils"],
        Way::Rpm => &["filesystem", "glibc-locale-base", "bash-sh", "coreutils", "sed", "grep", "findutils"],
    }
}

/// What each country's language is written with, from which the room makes the person's (`run::language`): a program's own menus are in Thai only then.
/// `localedef` calls `gzip` for its table of letters. Taken where the family has them.
pub const TONGUES: [&str; 3] = ["locales", "glibc-i18ndata", "gzip"];

/// The most of one package's words in all languages.
const WORDS: u64 = 64 << 20;

/// What a package draws or reads with that Debian only recommends, as a desktop of its own has it already: without Wayland's part Qt finds no screen (kcalc), without the reader of SVG GTK draws a broken picture for most icons (evince, 2026-12-30).
const RECOMMENDED: [(&str, &str); 8] = [
    ("adwaita-icon-theme", "gdk-pixbuf-loader-rsvg"), ("libQt6Gui6", "qt6-wayland"), ("libQt5Gui5", "libqt5-qtwayland"), ("libQt6Svg6", "qt6-imageformats"),
    ("adwaita-icon-theme", "librsvg2-common"), ("libqt6gui6", "qt6-wayland"), ("libqt5gui5t64", "qtwayland5"), ("libqt6svg6", "qt6-svg-plugins")];

/// What draws letters for a program with windows, by the names of the three families; and the small pictures among letters (emoji) by theirs. The machine
/// has none of its own, and without them they are boxes (GIMP's page of welcome, 2026-12-30). About 10 MB, once for all programs of a family.
const DRAWS: [&str; 8] = ["libgtk-3-0t64", "libgtk-3-0", "libgtk-4-1", "libqt6gui6", "libqt5gui5t64", "libQt6Gui6", "libQt5Gui5", "libpangocairo-1.0-0"];
const PICTURES: [&str; 2] = ["fonts-noto-color-emoji", "google-noto-coloremoji-fonts"];

/// What is not needed by name and yet belongs with `all`: of `RECOMMENDED`, `PICTURES`, and the packages of words in `lang` ("th"), by Debian's names for them: `firefox-esr-l10n-th`, `libreoffice-l10n-th` for each part of it, `hunspell-th`.
pub fn beside(i: &Index, all: &[&Package], lang: &str) -> Vec<String> {
    let there = |n: &str| all.iter().any(|p| p.name == n);
    let mut out: Vec<String> = RECOMMENDED.iter().filter(|(of, n)| there(of) && !there(n) && i.get(n).is_some()).map(|x| x.1.to_owned()).collect();
    if DRAWS.iter().any(|d| there(d)) {
        out.extend(PICTURES.iter().find(|n| i.get(n).is_some()).filter(|n| !there(n)).map(|n| (*n).to_owned()));
    }
    if lang.is_empty() || lang == "en" {
        return out;
    }
    // openSUSE keeps the words of all languages of a package beside it, in one of their own; those of the largest are left to be asked for
    if i.way == Way::Rpm {
        out.extend(all.iter().map(|p| format!("{}-lang", p.name)).filter(|n| i.get(n).is_some_and(|p| p.unpacked < WORDS) && !there(n)));
        return out;
    }
    for p in all {
        let maker = p.name.split('-').next().unwrap_or(&p.name);
        let dictionary = if p.name.starts_with("libhunspell-") { format!("hunspell-{lang}") } else { String::new() };
        for n in [format!("{}-l10n-{lang}", p.name), format!("{maker}-l10n-{lang}"), dictionary] {
            if i.get(&n).is_some() && !out.contains(&n) && !there(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// Named by packages, and of no use in a box: it has no start-up, no users to add, no message bus, no questions from install scripts.
const USELESS: [&str; 17] = [
    "systemd", "systemd-sysv", "default-logind", "logind", "libpam-systemd", "udev", "init-system-helpers", "dbus", "dbus-user-session", "default-dbus-session-bus", "dbus-session-bus", "default-dbus-system-bus",
    "dbus-system-bus", "adduser", "passwd", "debconf", "ucf",
];

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "Package: app\nVersion: 2.0-1\nDepends: libone (>= 1.2), mail | sender, ring-a, nothing (>= 3)\nPre-Depends: base\nDescription: An app\n more of it\nSize: 10\nInstalled-Size: 3\nSHA256: aa00000000000000000000000000000000000000000000000000000000000000\nFilename: pool/a/app_2.0-1.deb\n\n\
        Package: libone\nVersion: 1.3\nSize: 1\nSHA256: bb00000000000000000000000000000000000000000000000000000000000000\nFilename: pool/l/one.deb\n\n\
        Package: smtp\nVersion: 1\nProvides: sender, thing (= 4)\nSize: 1\nSHA256: cc00000000000000000000000000000000000000000000000000000000000000\nFilename: pool/s/smtp.deb\n\n\
        Package: base\nVersion: 1\nSize: 1\nSHA256: dd00000000000000000000000000000000000000000000000000000000000000\nFilename: pool/b/base.deb\n\n\
        Package: ring-a\nVersion: 1\nDepends: ring-b:any\nSize: 1\nSHA256: ee00000000000000000000000000000000000000000000000000000000000000\nFilename: pool/r/a.deb\n\n\
        Package: ring-b\nVersion: 1\nDepends: ring-a\nSize: 1\nSHA256: ff00000000000000000000000000000000000000000000000000000000000000\nFilename: pool/r/b.deb\n\n\
        Package: out\nVersion: 1\nSize: 1\nSHA256: ff00000000000000000000000000000000000000000000000000000000000000\nFilename: ../../etc/x.deb";

    fn index() -> Index {
        let mut i = Index::default();
        i.add(0, LIST.as_bytes()).unwrap();
        i
    }

    #[test]
    fn a_program_and_all_it_needs() {
        let i = index();
        assert_eq!(i.all.len(), 6, "the one whose file lies outside is not there");
        let app = i.get("app").unwrap();
        assert_eq!((&app.about[..], app.unpacked, &app.needs[0][..]), ("An app", 3072, "base"));
        assert!(beside(&i, &i.whole(&["app"], &[], None).0, "th").is_empty());
        let mut more = index();
        for n in ["app-l10n-th", "libqt6gui6", "qt6-wayland", "fonts-noto-color-emoji"] {
            more.add(0, format!("Package: {n}\nVersion: 1\nSize: 1\nSHA256: {:x<64}\nFilename: pool/a/{n}.deb\n\n", "").replace('x', "e").as_bytes()).unwrap();
        }
        let of = |lang| beside(&more, &more.whole(&["app", "libqt6gui6"], &[], None).0, lang);
        assert_eq!((of("th"), of("en")), (vec!["qt6-wayland".to_owned(), "fonts-noto-color-emoji".into(), "app-l10n-th".into()], vec!["qt6-wayland".to_owned(), "fonts-noto-color-emoji".into()]));
        assert!(beside(&more, &more.whole(&["app"], &[], None).0, "en").is_empty(), "a program without windows brings no pictures");
        let (all, lacks) = i.whole(&["base", "app"], &[], None);
        assert_eq!(all.iter().map(|p| &p.name[..]).collect::<Vec<_>>(), ["base", "app", "libone", "smtp", "ring-a", "ring-b"]);
        assert_eq!(lacks, ["nothing (>= 3)"]);
        let need = |s: &str| i.whole(&[], &[s.to_owned()], None).0.len();
        assert_eq!((need("libone (>= 1.4)"), need("libone (<< 2)"), need("thing (>= 4)"), need("thing (>= 5)"), need("sender (>= 1)"), need("sender")), (0, 1, 1, 0, 0, 1));
    }

    #[test]
    fn the_newer_of_two_places() {
        let mut i = index();
        i.add(1, "Package: libone\nVersion: 1.3+deb13u1\nSize: 2\nSHA256: 1100000000000000000000000000000000000000000000000000000000000000\nFilename: u/one.deb\n\nPackage: smtp\nVersion: 0.9\nSize: 2\nSHA256: 1100000000000000000000000000000000000000000000000000000000000000\nFilename: u/smtp.deb\n".as_bytes()).unwrap();
        assert_eq!((i.get("libone").unwrap().from, i.get("smtp").unwrap().from, i.all.len()), (1, 0, 6));
        assert_eq!(i.whole(&[], &["sender".into()], None).0.len(), 1);
    }

    #[test]
    fn a_signed_list() {
        let r = Release::read("Origin: X\nCodename: trixie\nVersion: 13.8\nDate: Sat, 21 Nov 2026 09:15:44 UTC\nMD5Sum:\n 3e498904a30e240573dac8ddac594e6f 5 a\nSHA256:\n aa00000000000000000000000000000000000000000000000000000000000000 7 main/binary-amd64/Packages.xz\n bad 7 b\n");
        assert_eq!((&r.codename[..], r.files.len(), r.when()), ("trixie", 1, 20_261_121_091_544));
        assert_eq!(r.file("main/binary-amd64/Packages.xz").unwrap().size, 7);
        assert_eq!(Release::read("Date: x").when(), 0);
    }

    /// Against tools/deb-get.py's own choice, when Debian's list is on this computer.
    #[test]
    fn galculator_as_the_other_reader_chose() {
        let at = std::path::Path::new("D:/fork-try/debian");
        let Ok(f) = std::fs::File::open(at.join("index/Packages")) else { return };
        let mut i = Index::default();
        let t = std::time::Instant::now();
        i.add(0, std::io::BufReader::new(f)).unwrap();
        println!("{} packages read in {:?}", i.all.len(), t.elapsed());
        for name in ["hello", "nano", "galculator"] {
            let (all, lacks) = i.whole(&[always(Way::Debian)[0], always(Way::Debian)[1], name], &[], None);
            assert!(lacks.is_empty(), "{lacks:?}");
            let mut ours: Vec<String> = all.iter().map(|p| p.file.rsplit('/').next().unwrap().replace("%3a", "_").replace(':', "_")).collect();
            let list = std::fs::read_to_string(at.join(format!("{name}.list"))).unwrap();
            let mut theirs: Vec<String> = list.lines().map(str::to_owned).collect();
            // that reader knows neither versions nor what is of no use, and passes over what every Debian has
            ours.retain(|f| !always(Way::Debian).iter().chain(&["mawk", "libacl1", "libattr1", "libselinux1", "libpcre2-8-0", "libgmp10", "libssl3t64", "libzstd1", "openssl-provider-legacy", "zlib1g"]).any(|n| f.starts_with(&format!("{n}_"))));
            let more: Vec<_> = ours.iter().filter(|f| !theirs.contains(f)).collect();
            assert!(more.is_empty(), "{name}: {more:?}");
            theirs.retain(|f| !ours.contains(f));
            println!("{name}: {} and what every Debian has; not taken: {theirs:?}", ours.len());
        }
    }

    #[test]
    fn whose_list_it_is() {
        let of = |suite: &str, code: &str| Release::read(&format!("Origin: X\nSuite: {suite}\nCodename: {code}\n")).of().to_owned();
        assert_eq!([of("stable-updates", "trixie-updates"), of("stable", "trixie"), of("resolute", "resolute"), of("resolute-updates", "resolute"), of("", "x"), of("x", "")], ["trixie-updates", "trixie", "resolute", "resolute-updates", "x", ""]);
    }
}
