//! The LUKS2 JSON metadata (LUKS2 section 3) read as types and checked.
//!
//! The JSON itself is kept whole ([`Meta::json`]): objects and fields Phai does not know (tokens
//! of other programs, new flags) stay as they were when the header is written again (3: "Objects
//! that are not recognized ... are still maintained"). The typed view is read from it on every
//! change, so the two never disagree.
//!
//! Distrusted, since the header is plain bytes on a disk anyone holding it can write (1.2):
//! every keyslot area must lie inside the keyslots area and not overlap another, a keyslot's
//! area must hold its split key, names are decimal numbers, 64-bit values are decimal strings
//! (3), stripes are 4000 (3.2.4), sizes and costs have upper bounds, and a digest or token
//! names only keyslots and segments that exist.

use crate::header::BIN_SIZE;
use crate::{base64, Error, Result};
use phai_crypto::argon2::Kind;
use phai_crypto::pbkdf2::Hash;
use phai_json::Value;

/// The largest key a keyslot may hold (bytes): far above any cipher's (AES-256-XTS is 64).
pub const MAX_KEY: usize = 512;

/// How a keyslot's passphrase becomes its area key (3.2.5).
#[derive(Debug, Clone, PartialEq)]
pub enum Kdf {
    Pbkdf2 { hash: Hash, iterations: u32, salt: Vec<u8> },
    Argon2 { kind: Kind, time: u32, memory_kib: u32, cpus: u32, salt: Vec<u8> },
}

/// A keyslot's binary area (3.2.3, type raw).
#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    pub offset: u64,
    pub size: u64,
    pub encryption: String,
    pub key_size: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Keyslot {
    pub id: u32,
    /// "luks2", or another type Phai keeps but does not open ("reencrypt").
    pub kind: String,
    pub key_size: usize,
    /// The area's place, whatever its type (to keep others from overlapping it).
    pub area_offset: u64,
    pub area_size: u64,
    /// For luks2 keyslots: the area's cipher, the AF splitter and the KDF.
    pub area: Option<Area>,
    pub af_hash: Option<Hash>,
    pub stripes: usize,
    pub kdf: Option<Kdf>,
    /// 0 ignore unless named, 1 normal, 2 high (3.2).
    pub priority: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Digest {
    pub id: u32,
    pub keyslots: Vec<u32>,
    pub segments: Vec<u32>,
    pub hash: Hash,
    pub iterations: u32,
    pub salt: Vec<u8>,
    pub digest: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub id: u32,
    /// "crypt", "linear", or a type Phai does not activate.
    pub kind: String,
    pub offset: u64,
    /// None for "dynamic": up to the device's end.
    pub size: Option<u64>,
    pub iv_tweak: u64,
    pub encryption: String,
    pub sector_size: u32,
    pub integrity: bool,
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub json_size: u64,
    pub keyslots_size: u64,
    pub flags: Vec<String>,
    /// Mandatory requirements (3.5): any this program does not know makes the device read-only.
    pub requirements: Vec<String>,
}

/// Requirements Phai knows: its own encryption in progress (docs/disk-encryption.md, ข4).
pub const KNOWN_REQUIREMENTS: [&str; 1] = ["phai-encrypt-v1"];

#[derive(Debug, Clone)]
pub struct Meta {
    pub json: Value,
    pub keyslots: Vec<Keyslot>,
    pub digests: Vec<Digest>,
    pub segments: Vec<Segment>,
    pub config: Config,
}

fn bad(s: impl Into<String>) -> Error {
    Error::Corrupt(s.into())
}

/// A decimal string-uint64 (3).
pub fn u64_str(v: Option<&Value>, what: &str) -> Result<u64> {
    let s = v.and_then(Value::as_str).ok_or_else(|| bad(format!("{what} missing or not a string")))?;
    if s.is_empty() || s.len() > 20 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad(format!("{what} is not a decimal number: {s:?}")));
    }
    s.parse::<u64>().map_err(|_| bad(format!("{what} out of range")))
}

fn int(v: Option<&Value>, what: &str, max: u64) -> Result<u64> {
    let n = v.and_then(Value::as_u64).ok_or_else(|| bad(format!("{what} missing or not a whole number")))?;
    if n > max {
        return Err(bad(format!("{what} too large: {n}")));
    }
    Ok(n)
}

fn string<'a>(v: Option<&'a Value>, what: &str) -> Result<&'a str> {
    v.and_then(Value::as_str).ok_or_else(|| bad(format!("{what} missing or not a string")))
}

fn b64(v: Option<&Value>, what: &str, max: usize) -> Result<Vec<u8>> {
    let s = string(v, what)?;
    let b = base64::decode(s).ok_or_else(|| bad(format!("{what} is not base64")))?;
    if b.len() > max {
        return Err(bad(format!("{what} too long")));
    }
    Ok(b)
}

fn hash(v: Option<&Value>, what: &str) -> Result<Hash> {
    let s = string(v, what)?;
    Hash::from_name(s).ok_or_else(|| Error::Unsupported(format!("hash {s}")))
}

/// An object's members whose names are decimal numbers (3): (number, value).
fn numbered<'a>(obj: &'a Value, what: &str) -> Result<Vec<(u32, &'a Value)>> {
    let members = obj.as_object().ok_or_else(|| bad(format!("{what} is not an object")))?;
    let mut out = Vec::with_capacity(members.len());
    for (k, v) in members {
        if k.is_empty() || k.len() > 9 || !k.bytes().all(|b| b.is_ascii_digit()) || (k.len() > 1 && k.starts_with('0')) {
            return Err(bad(format!("{what} member {k:?} is not a decimal number")));
        }
        let n: u32 = k.parse().unwrap();
        if out.iter().any(|(m, _)| *m == n) {
            return Err(bad(format!("{what} {n} twice")));
        }
        out.push((n, v));
    }
    Ok(out)
}

fn id_list(v: Option<&Value>, what: &str) -> Result<Vec<u32>> {
    let a = v.and_then(Value::as_array).ok_or_else(|| bad(format!("{what} missing or not an array")))?;
    let mut out = Vec::new();
    for x in a {
        let s = x.as_str().ok_or_else(|| bad(format!("{what} holds a non-string")))?;
        let n = s.parse::<u32>().map_err(|_| bad(format!("{what} holds {s:?}")))?;
        if n.to_string() != s {
            return Err(bad(format!("{what} holds {s:?}")));
        }
        out.push(n);
    }
    Ok(out)
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn parse_kdf(v: &Value) -> Result<Kdf> {
    let t = string(v.get("type"), "kdf type")?;
    let salt = b64(v.get("salt"), "kdf salt", 1024)?;
    match t {
        "pbkdf2" => Ok(Kdf::Pbkdf2 {
            hash: hash(v.get("hash"), "kdf hash")?,
            iterations: int(v.get("iterations"), "kdf iterations", u32::MAX as u64)?.max(1) as u32,
            salt,
        }),
        "argon2i" | "argon2id" => Ok(Kdf::Argon2 {
            kind: if t == "argon2i" { Kind::I } else { Kind::Id },
            time: int(v.get("time"), "kdf time", u32::MAX as u64)? as u32,
            memory_kib: int(v.get("memory"), "kdf memory", u32::MAX as u64)? as u32,
            cpus: int(v.get("cpus"), "kdf cpus", 0xff_ffff)? as u32,
            salt,
        }),
        other => Err(Error::Unsupported(format!("kdf {other}"))),
    }
}

impl Meta {
    /// The metadata of a header whose binary part says `hdr_size`.
    pub fn parse(json_text: &str, hdr_size: u64) -> Result<Meta> {
        let json = phai_json::parse(json_text).map_err(|e| bad(format!("{e}")))?;
        Meta::from_value(json, hdr_size)
    }

    pub fn from_value(json: Value, hdr_size: u64) -> Result<Meta> {
        for top in ["keyslots", "tokens", "segments", "digests", "config"] {
            if json.get(top).and_then(Value::as_object).is_none() {
                return Err(bad(format!("no {top} object")));
            }
        }
        let c = json.get("config").unwrap();
        let requirements = match c.get("requirements") {
            None => Vec::new(),
            // cryptsetup writes {"mandatory": [...]}; the specification an array
            Some(r) if r.as_array().is_some() => strings(Some(r)),
            Some(r) => strings(r.get("mandatory")),
        };
        let config = Config {
            json_size: u64_str(c.get("json_size"), "config json_size")?,
            keyslots_size: u64_str(c.get("keyslots_size"), "config keyslots_size")?,
            flags: strings(c.get("flags")),
            requirements,
        };
        if config.json_size != hdr_size - BIN_SIZE as u64 {
            return Err(bad("config json_size does not match the binary header"));
        }
        if config.keyslots_size % 4096 != 0 || config.keyslots_size > 1 << 40 {
            return Err(bad("config keyslots_size not aligned to 4096 bytes or too large"));
        }
        let ks_start = 2 * hdr_size;
        let ks_end = ks_start + config.keyslots_size;

        let mut keyslots = Vec::new();
        for (id, v) in numbered(json.get("keyslots").unwrap(), "keyslot")? {
            let kind = string(v.get("type"), "keyslot type")?.to_string();
            let key_size = int(v.get("key_size"), "keyslot key_size", MAX_KEY as u64)? as usize;
            let a = v.get("area").ok_or_else(|| bad(format!("keyslot {id} has no area")))?;
            let area_offset = u64_str(a.get("offset"), "area offset")?;
            let area_size = u64_str(a.get("size"), "area size")?;
            if area_offset < ks_start || area_offset.checked_add(area_size).is_none_or(|e| e > ks_end) {
                return Err(bad(format!("keyslot {id}'s area lies outside the keyslots area")));
            }
            let priority = match v.get("priority") {
                None => 1,
                p => int(p, "keyslot priority", 2)? as u32,
            };
            let mut ks = Keyslot { id, kind, key_size, area_offset, area_size, area: None, af_hash: None, stripes: 0, kdf: None, priority };
            if ks.kind == "luks2" {
                if key_size == 0 {
                    return Err(bad(format!("keyslot {id} has key_size 0")));
                }
                let atype = string(a.get("type"), "area type")?;
                if atype != "raw" {
                    return Err(bad(format!("keyslot {id}'s area is {atype}, not raw")));
                }
                ks.area = Some(Area {
                    offset: area_offset,
                    size: area_size,
                    encryption: string(a.get("encryption"), "area encryption")?.to_string(),
                    key_size: int(a.get("key_size"), "area key_size", MAX_KEY as u64)? as usize,
                });
                let af = v.get("af").ok_or_else(|| bad(format!("keyslot {id} has no af")))?;
                if string(af.get("type"), "af type")? != "luks1" {
                    return Err(Error::Unsupported("an AF type other than luks1".into()));
                }
                ks.stripes = int(af.get("stripes"), "af stripes", 4000)? as usize;
                if ks.stripes != 4000 {
                    return Err(bad(format!("keyslot {id} has {} stripes (4000 only)", ks.stripes)));
                }
                ks.af_hash = Some(hash(af.get("hash"), "af hash")?);
                if (key_size * ks.stripes) as u64 > area_size {
                    return Err(bad(format!("keyslot {id}'s area is smaller than its split key")));
                }
                ks.kdf = Some(parse_kdf(v.get("kdf").ok_or_else(|| bad(format!("keyslot {id} has no kdf")))?)?);
            }
            keyslots.push(ks);
        }
        keyslots.sort_by_key(|k| k.area_offset);
        for w in keyslots.windows(2) {
            if w[0].area_offset + w[0].area_size > w[1].area_offset {
                return Err(bad(format!("keyslots {} and {} overlap", w[0].id, w[1].id)));
            }
        }
        keyslots.sort_by_key(|k| k.id);

        let mut segments = Vec::new();
        for (id, v) in numbered(json.get("segments").unwrap(), "segment")? {
            let kind = string(v.get("type"), "segment type")?.to_string();
            let offset = u64_str(v.get("offset"), "segment offset")?;
            let size = match v.get("size").and_then(Value::as_str) {
                Some("dynamic") => None,
                _ => Some(u64_str(v.get("size"), "segment size")?),
            };
            let mut s = Segment { id, kind, offset, size, iv_tweak: 0, encryption: String::new(), sector_size: 512, integrity: v.get("integrity").is_some(), flags: strings(v.get("flags")) };
            if s.kind == "crypt" {
                s.iv_tweak = u64_str(v.get("iv_tweak"), "segment iv_tweak")?;
                s.encryption = string(v.get("encryption"), "segment encryption")?.to_string();
                s.sector_size = int(v.get("sector_size"), "segment sector_size", 4096)? as u32;
                if ![512, 1024, 2048, 4096].contains(&s.sector_size) {
                    return Err(bad(format!("segment {id}'s sector_size {}", s.sector_size)));
                }
            }
            if offset % 512 != 0 || s.size.is_some_and(|z| z % s.sector_size as u64 != 0) {
                return Err(bad(format!("segment {id} not aligned to its sectors")));
            }
            segments.push(s);
        }

        let mut digests = Vec::new();
        for (id, v) in numbered(json.get("digests").unwrap(), "digest")? {
            let t = string(v.get("type"), "digest type")?;
            if t != "pbkdf2" {
                return Err(Error::Unsupported(format!("digest type {t}")));
            }
            let d = Digest {
                id,
                keyslots: id_list(v.get("keyslots"), "digest keyslots")?,
                segments: id_list(v.get("segments"), "digest segments")?,
                hash: hash(v.get("hash"), "digest hash")?,
                iterations: int(v.get("iterations"), "digest iterations", u32::MAX as u64)?.max(1) as u32,
                salt: b64(v.get("salt"), "digest salt", 1024)?,
                digest: b64(v.get("digest"), "digest", 1024)?,
            };
            if d.digest.is_empty() {
                return Err(bad("an empty digest"));
            }
            for k in &d.keyslots {
                if !keyslots.iter().any(|s| s.id == *k) {
                    return Err(bad(format!("digest {id} names keyslot {k}, which does not exist")));
                }
            }
            for s in &d.segments {
                if !segments.iter().any(|x| x.id == *s) {
                    return Err(bad(format!("digest {id} names segment {s}, which does not exist")));
                }
            }
            digests.push(d);
        }
        for (id, v) in numbered(json.get("tokens").unwrap(), "token")? {
            string(v.get("type"), "token type")?;
            for k in id_list(v.get("keyslots"), "token keyslots")? {
                if !keyslots.iter().any(|s| s.id == k) {
                    return Err(bad(format!("token {id} names keyslot {k}, which does not exist")));
                }
            }
        }
        Ok(Meta { json, keyslots, digests, segments, config })
    }

    /// Requirements this program does not know (3.5): the device is read-only while any is set.
    pub fn unknown_requirements(&self) -> Vec<String> {
        self.config.requirements.iter().filter(|r| !KNOWN_REQUIREMENTS.contains(&r.as_str())).cloned().collect()
    }

    pub fn keyslot(&self, id: u32) -> Option<&Keyslot> {
        self.keyslots.iter().find(|k| k.id == id)
    }

    /// The digest a keyslot is assigned to.
    pub fn digest_of_keyslot(&self, id: u32) -> Option<&Digest> {
        self.digests.iter().find(|d| d.keyslots.contains(&id))
    }

    /// The segment that holds the data: the one crypt segment without backup flags.
    pub fn data_segment(&self) -> Option<&Segment> {
        self.segments.iter().filter(|s| !s.flags.iter().any(|f| f.starts_with("backup-"))).min_by_key(|s| s.id)
    }
}

/// Helpers to change the JSON: a member of an object set (added or replaced) or removed.
pub fn set(obj: &mut Value, name: &str, v: Value) {
    if let Value::Object(m) = obj {
        if let Some(slot) = m.iter_mut().find(|(k, _)| k == name) {
            slot.1 = v;
        } else {
            m.push((name.to_string(), v));
        }
    }
}

pub fn remove(obj: &mut Value, name: &str) {
    if let Value::Object(m) = obj {
        m.retain(|(k, _)| k != name);
    }
}

pub fn member_mut<'a>(obj: &'a mut Value, name: &str) -> Option<&'a mut Value> {
    match obj {
        Value::Object(m) => m.iter_mut().find(|(k, _)| k == name).map(|(_, v)| v),
        _ => None,
    }
}

pub fn s(text: impl Into<String>) -> Value {
    Value::String(text.into())
}

pub fn n(x: u64) -> Value {
    Value::Number(x as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The specification's own example (3.1), with its spaces taken out: read as it says.
    #[test]
    fn the_specifications_example() {
        let text = r#"{"keyslots":{"0":{"type":"luks2","key_size":32,"af":{"type":"luks1","stripes":4000,"hash":"sha256"},"area":{"type":"raw","encryption":"aes-xts-plain64","key_size":32,"offset":"32768","size":"131072"},"kdf":{"type":"argon2i","time":4,"memory":235980,"cpus":2,"salt":"z6vz4xK7cjan92rDA5JF8O6Jk2HouV0O8DMB6GlztVk="}},"1":{"type":"luks2","key_size":32,"af":{"type":"luks1","stripes":4000,"hash":"sha256"},"area":{"type":"raw","encryption":"aes-xts-plain64","key_size":32,"offset":"163840","size":"131072"},"kdf":{"type":"pbkdf2","hash":"sha256","iterations":1774240,"salt":"vWcwY3rx2fKpXW2Q6oSCNf8j5bvdJyEzB6BNXECGDsI="}}},"tokens":{"0":{"type":"luks2-keyring","keyslots":["1"],"key_description":"MyKeyringKeyID"}},"segments":{"0":{"type":"crypt","offset":"4194304","iv_tweak":"0","size":"dynamic","encryption":"aes-xts-plain64","sector_size":512}},"digests":{"0":{"type":"pbkdf2","keyslots":["0","1"],"segments":["0"],"hash":"sha256","iterations":110890,"salt":"G8gqtKhS96IbogHyJLO+t9kmjLkx+DM3HHJqQtgc2Dk=","digest":"C9JWko5m+oYmjg6R0t/98cGGzLr/4UaG3hImSJMivfc="}},"config":{"json_size":"12288","keyslots_size":"4161536","flags":["allow-discards"]}}"#;
        let m = Meta::parse(text, 16384).unwrap();
        assert_eq!(m.keyslots.len(), 2);
        assert_eq!(m.keyslots[0].kdf, Some(Kdf::Argon2 { kind: Kind::I, time: 4, memory_kib: 235980, cpus: 2, salt: base64::decode("z6vz4xK7cjan92rDA5JF8O6Jk2HouV0O8DMB6GlztVk=").unwrap() }));
        assert!(matches!(m.keyslots[1].kdf, Some(Kdf::Pbkdf2 { iterations: 1774240, .. })));
        let seg = m.data_segment().unwrap();
        assert_eq!((seg.offset, seg.size, seg.sector_size, seg.encryption.as_str()), (4194304, None, 512, "aes-xts-plain64"));
        assert_eq!(m.digests[0].keyslots, vec![0, 1]);
        assert_eq!(m.digest_of_keyslot(1).unwrap().iterations, 110890);
        assert_eq!(m.config.flags, vec!["allow-discards"]);
        assert!(m.unknown_requirements().is_empty());

        // each lie refused
        let lies = [
            (r#""offset":"32768""#, r#""offset":"4096""#),                 // area inside the headers
            (r#""size":"131072""#, r#""size":"99999999999""#),             // area past the keyslots area
            (r#""offset":"163840""#, r#""offset":"40960""#),               // overlapping slots
            (r#""stripes":4000"#, r#""stripes":4001"#),
            (r#""json_size":"12288""#, r#""json_size":"12289""#),
            (r#""keyslots":["0","1"]"#, r#""keyslots":["0","7"]"#),        // a keyslot that is not there
            (r#""sector_size":512"#, r#""sector_size":520"#),
            (r#""iv_tweak":"0""#, r#""iv_tweak":"-1""#),
            (r#""key_size":32,"af""#, r#""key_size":4096,"af""#),
            (r#""keyslots":{"0""#, r#""keyslots":{"00""#),
        ];
        for (from, to) in lies {
            let t = text.replacen(from, to, 1);
            assert_ne!(t, text, "{from}");
            assert!(Meta::parse(&t, 16384).is_err(), "{to} was taken");
        }
        // a requirement from the future: read, but read-only
        let t = text.replace(r#""flags":["allow-discards"]"#, r#""flags":[],"requirements":{"mandatory":["online-reencrypt-v9"]}"#);
        assert_eq!(Meta::parse(&t, 16384).unwrap().unknown_requirements(), vec!["online-reencrypt-v9"]);
    }
}
