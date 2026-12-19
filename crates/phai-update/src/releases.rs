//! The list of releases a website gives (docs/update-format.md 7): which versions there are for each product,
//! their files, and what is new in each, signed whole with the same key as the updates themselves. Nothing of
//! it is believed before its signature is checked, wherever it came from.

use crate::{compare_versions, good_version, hex, seal, unhex, unseal, Error, Manifest, News, MAX_FILE};
use phai_json::Value;
use std::cmp::Ordering;

/// The list's file, beside the updates it names.
pub const LIST: &str = "releases.phl";
/// The list may be at most this big, and name at most this many releases.
pub const MAX_LIST: usize = 1 << 20;
const MOST: usize = 500;

/// One update in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub product: String,
    pub version: String,
    /// The lowest version it starts from.
    pub from: Option<String>,
    pub made: String,
    /// Its file's name, beside the list.
    pub file: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub news: News,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Releases {
    /// When the list was made (UTC).
    pub made: String,
    pub list: Vec<Release>,
}

/// A file's name that stays beside the list: letters, digits, `.`, `_`, `-`, not starting with a dot, `.phu`.
fn good_name(n: &str) -> bool {
    n.len() <= 120 && n.ends_with(".phu") && !n.starts_with('.') && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl Release {
    /// The release `file` (named `name`, its manifest `m`) is.
    pub fn of(name: &str, file: &[u8], m: &Manifest) -> Release {
        Release { product: m.product.clone(), version: m.version.clone(), from: m.from.clone(), made: m.made.clone(), file: name.into(), size: file.len() as u64, sha256: phai_crypto::Sha256::digest(file), news: m.news.clone() }
    }

    fn check(&self) -> Result<(), Error> {
        let bad = |m: &str| Err(Error::Manifest(format!("release {} {}: {m}", self.product, self.version)));
        if !good_version(&self.version) || self.from.as_deref().is_some_and(|f| !good_version(f)) {
            return bad("not a version");
        }
        if !matches!(self.product.as_str(), "server" | "desktop") {
            return bad("not a product");
        }
        if !good_name(&self.file) {
            return bad("not a file name");
        }
        if self.size == 0 || self.size > MAX_FILE {
            return bad("a size no update has");
        }
        self.news.check()
    }

    /// Whether a machine of `product` at `current` can take it.
    pub fn fits(&self, product: &str, current: &str) -> bool {
        self.product == product && compare_versions(&self.version, current) == Ordering::Greater && self.from.as_deref().is_none_or(|f| compare_versions(current, f) != Ordering::Less)
    }
}

impl Releases {
    /// The newest one a machine of `product` at `current` can take.
    pub fn newest(&self, product: &str, current: &str) -> Option<&Release> {
        self.list.iter().filter(|r| r.fits(product, current)).max_by(|a, b| compare_versions(&a.version, &b.version))
    }

    /// The versions between `current` and `r`, newest first, `r` first: what is new in each is new to the machine.
    pub fn since(&self, r: &Release, current: &str) -> Vec<&Release> {
        let mut v: Vec<&Release> = Vec::new();
        for x in self.list.iter().filter(|x| x.product == r.product && compare_versions(&x.version, current) == Ordering::Greater && compare_versions(&x.version, &r.version) != Ordering::Greater) {
            // a full update and a short one of the same version say the same
            if !v.iter().any(|y| y.version == x.version) {
                v.push(x);
            }
        }
        v.sort_by(|a, b| compare_versions(&b.version, &a.version));
        v
    }

    pub fn to_json(&self) -> String {
        let list = self.list.iter().map(|r| {
            let mut o = vec![("product".to_string(), Value::from(r.product.as_str())), ("version".into(), Value::from(r.version.as_str()))];
            if let Some(f) = &r.from {
                o.push(("from".into(), Value::from(f.as_str())));
            }
            o.push(("made".into(), Value::from(r.made.as_str())));
            o.push(("file".into(), Value::from(r.file.as_str())));
            o.push(("size".into(), Value::from(r.size)));
            o.push(("sha256".into(), Value::from(hex(&r.sha256).as_str())));
            o.push(("news".into(), Value::Array(r.news.0.iter().map(|(l, w)| Value::object([("lang", Value::from(l.as_str())), ("text", Value::from(w.as_str()))])).collect())));
            Value::Object(o)
        });
        Value::object([("format", Value::from(1u64)), ("made", Value::from(self.made.as_str())), ("releases", Value::Array(list.collect()))]).to_json()
    }

    fn from_json(text: &str) -> Result<Releases, Error> {
        let bad = |m: &str| Error::Manifest(format!("the list of releases: {m}"));
        let v = phai_json::parse(text).map_err(|_| bad("not JSON"))?;
        if v.get("format").and_then(Value::as_u64) != Some(1) {
            return Err(bad("format is not 1"));
        }
        let rows = v.get("releases").and_then(Value::as_array).ok_or_else(|| bad("no releases"))?;
        if rows.len() > MOST {
            return Err(bad("too many releases"));
        }
        let mut list = Vec::with_capacity(rows.len());
        for r in rows {
            let word = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| bad(&format!("a release with no {k}")));
            let mut news = News::default();
            for n in r.get("news").and_then(Value::as_array).unwrap_or(&[]) {
                let (Some(l), Some(t)) = (n.get("lang").and_then(Value::as_str), n.get("text").and_then(Value::as_str)) else { return Err(bad("news with no lang or text")) };
                news.0.push((l.into(), t.into()));
            }
            let x = Release {
                product: word("product")?,
                version: word("version")?,
                from: r.get("from").and_then(Value::as_str).map(str::to_string),
                made: word("made")?,
                file: word("file")?,
                size: r.get("size").and_then(Value::as_u64).ok_or_else(|| bad("a release with no size"))?,
                sha256: unhex::<32>(&word("sha256")?).ok_or_else(|| bad("a SHA-256 that is not 64 hex digits"))?,
                news,
            };
            x.check()?;
            list.push(x);
        }
        Ok(Releases { made: v.get("made").and_then(Value::as_str).unwrap_or("").into(), list })
    }

    /// The signed list's bytes.
    pub fn sign(&self, seed: &[u8; 32]) -> Result<Vec<u8>, Error> {
        let text = self.to_json();
        Releases::from_json(&text)?; // the same rules as reading
        Ok(seal(seed, text.into_bytes()))
    }

    /// A signed list read: a trusted signature over all of it first.
    pub fn read(file: &[u8], trusted: &[[u8; 32]]) -> Result<Releases, Error> {
        if file.len() > MAX_LIST {
            return Err(Error::Format("a list of releases that is too big".into()));
        }
        let (body, _) = unseal(file, trusted)?;
        Releases::from_json(std::str::from_utf8(body).map_err(|_| Error::Manifest("the list of releases: not UTF-8".into()))?)
    }
}

/// How long ไว้ทีหลัง holds.
const LATER: u64 = 7 * 86_400;

/// What ไว้ทีหลัง to `version` at `now` (Unix time) keeps: `VERSION TIME`.
pub fn later(version: &str, now: u64) -> Option<String> {
    good_version(version).then(|| format!("{version} {now}\n"))
}

/// The newest release for a machine of `product` at `current`, for a program that says it: its version, `later` when
/// the kept `later` says so of this very version within a week (a clock set back does not hold it longer), else
/// `new`, then the titles of what is new in each version since, newest first. Empty when nothing is newer.
pub fn brief(list: &Releases, product: &str, current: &str, lang: &str, kept: &str, now: u64) -> String {
    let Some(r) = list.newest(product, current) else { return String::new() };
    let held = kept.trim().split_once(' ').is_some_and(|(v, t)| v == r.version && t.parse::<u64>().is_ok_and(|t| now.checked_sub(t).is_some_and(|d| d < LATER)));
    let mut out = format!("{}\n{}\n", r.version, if held { "later" } else { "new" });
    for (title, _) in list.since(r, current).iter().flat_map(|x| x.news.of(lang)).take(20) {
        out += title;
        out.push('\n');
    }
    out
}
