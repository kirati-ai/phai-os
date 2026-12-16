//! A LUKS2 device as a whole (LUKS2 section 4): formatted (4.1), keyslots added (4.2), opened
//! (4.3) and revoked (4.4).
//!
//! Opening a keyslot: the passphrase through its KDF gives the area key; the area, decrypted
//! with XTS-AES in 512-byte sectors, is merged by the AF splitter into a candidate volume key;
//! the candidate is right only when PBKDF2 of it matches the keyslot's digest.
//!
//! What it must bear: a header written by an attacker may ask for a KDF that would take hours
//! or more memory than the machine has. [`Limits`] caps both, and a keyslot over them is
//! skipped with the reason kept, not run.

use crate::header::{Header, BIN_SIZE};
use crate::meta::{self, member_mut, n, s, Kdf, Meta};
use crate::{base64, same, Disk, Error, Result, Secret};
use phai_crypto::aes::Xts;
use phai_crypto::argon2::{self, Kind};
use phai_crypto::pbkdf2::{pbkdf2, Hash};
use phai_json::Value;
use std::time::{Duration, Instant};

/// The most a header may make this machine spend to try one keyslot.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Argon2's memory, KiB.
    pub max_argon2_kib: u32,
    pub max_argon2_time: u32,
    pub max_pbkdf2_iterations: u32,
}

impl Default for Limits {
    /// 4 GiB of memory (cryptsetup's own ceiling), 1000 passes, 100 million PBKDF2 rounds (a
    /// minute or so on a slow machine).
    fn default() -> Limits {
        Limits { max_argon2_kib: 4 * 1024 * 1024, max_argon2_time: 1000, max_pbkdf2_iterations: 100_000_000 }
    }
}

impl Limits {
    /// The default, with Argon2's memory at most 3/4 of this machine's (/proc/meminfo's
    /// MemTotal): a keyslot asking more is refused before anything is allocated, never left to
    /// the kernel's out-of-memory killer (at boot, that would be the initramfs).
    pub fn for_this_machine() -> Limits {
        let mut l = Limits::default();
        if let Ok(m) = std::fs::read_to_string("/proc/meminfo") {
            if let Some(kib) = m.lines().find(|x| x.starts_with("MemTotal:")).and_then(|x| x.split_whitespace().nth(1)).and_then(|x| x.parse::<u64>().ok()) {
                l.max_argon2_kib = (kib * 3 / 4).min(l.max_argon2_kib as u64) as u32;
            }
        }
        l
    }
}

/// The KDF a new keyslot is made with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NewKdf {
    Argon2id { time: u32, memory_kib: u32, cpus: u32 },
    Pbkdf2 { hash: Hash, iterations: u32 },
}

impl NewKdf {
    /// Argon2id's costs measured on this machine (4.2: "benchmarked according to user needs"):
    /// `memory_kib` at most (halved while one pass alone takes more than a quarter of the
    /// target), at least 4 passes, as many as fit in `target`.
    pub fn bench_argon2id(target: Duration, memory_kib: u32, cpus: u32) -> Result<NewKdf> {
        let cpus = cpus.max(1);
        let mut mem = memory_kib.max(64 * 1024);
        loop {
            let p = argon2::Params { kind: Kind::Id, time: 1, memory_kib: mem, lanes: cpus, out_len: 32 };
            let t0 = Instant::now();
            argon2::hash(&p, b"phai-luks bench", &[0x5a; 32], &[], &[], mem).map_err(|e| Error::Kdf(e.to_string()))?;
            let one = t0.elapsed().max(Duration::from_millis(1));
            if one * 4 > target && mem > 64 * 1024 {
                mem /= 2;
                continue;
            }
            let time = (target.as_secs_f64() / one.as_secs_f64()).floor().clamp(4.0, 1000.0) as u32;
            return Ok(NewKdf::Argon2id { time, memory_kib: mem, cpus });
        }
    }

    /// PBKDF2-`hash` rounds that take about `target` here, at least 1000.
    pub fn bench_pbkdf2(hash: Hash, target: Duration) -> NewKdf {
        let rounds = 20_000u32;
        let t0 = Instant::now();
        let mut out = [0u8; 32];
        pbkdf2(hash, b"phai-luks bench", &[0x5a; 32], rounds, &mut out);
        let el = t0.elapsed().max(Duration::from_micros(100));
        let it = (rounds as f64 * target.as_secs_f64() / el.as_secs_f64()).clamp(1000.0, 100_000_000.0) as u32;
        NewKdf::Pbkdf2 { hash, iterations: it }
    }
}

/// How a new device is formatted.
#[derive(Debug, Clone)]
pub struct FormatOptions {
    /// Only "aes-xts-plain64" (LUKS2 4.6's default).
    pub cipher: String,
    /// The volume key's length: 64 for AES-256-XTS, 32 for AES-128-XTS.
    pub key_bytes: usize,
    pub sector_size: u32,
    /// Where the data starts: the headers and keyslots fill what is before it.
    pub data_offset: u64,
    pub hdr_size: u64,
    pub label: String,
    pub subsystem: String,
    pub kdf: NewKdf,
    /// The digest's PBKDF2 rounds.
    pub digest_iterations: u32,
}

impl Default for FormatOptions {
    /// As cryptsetup formats LUKS2 by default: AES-256-XTS, 16 KiB headers, data at 16 MiB.
    fn default() -> FormatOptions {
        FormatOptions {
            cipher: "aes-xts-plain64".into(),
            key_bytes: 64,
            sector_size: 512,
            data_offset: 16 * 1024 * 1024,
            hdr_size: 16384,
            label: String::new(),
            subsystem: String::new(),
            kdf: NewKdf::Argon2id { time: 4, memory_kib: 1024 * 1024, cpus: 4 },
            digest_iterations: 100_000,
        }
    }
}

/// A random UUID (RFC 9562 version 4), lowercase, as LUKS stores it.
pub fn new_uuid() -> Result<String> {
    let mut b = [0u8; 16];
    phai_sys::random::fill(&mut b)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

fn random(n: usize) -> Result<Vec<u8>> {
    let mut v = vec![0u8; n];
    phai_sys::random::fill(&mut v)?;
    Ok(v)
}

/// The AF-split key's sectors in the area: whole 512-byte sectors.
fn split_len(key_size: usize, stripes: usize) -> usize {
    (key_size * stripes).div_ceil(512) * 512
}

/// The area key a passphrase gives through a keyslot's KDF.
fn derive(kdf: &Kdf, passphrase: &[u8], len: usize, limits: &Limits) -> Result<Secret> {
    let mut out = vec![0u8; len];
    match kdf {
        Kdf::Pbkdf2 { hash, iterations, salt } => {
            if *iterations > limits.max_pbkdf2_iterations {
                return Err(Error::Kdf(format!("PBKDF2 asks {iterations} rounds, above the limit {}", limits.max_pbkdf2_iterations)));
            }
            pbkdf2(*hash, passphrase, salt, *iterations, &mut out);
        }
        Kdf::Argon2 { kind, time, memory_kib, cpus, salt } => {
            if *time > limits.max_argon2_time {
                return Err(Error::Kdf(format!("Argon2 asks {time} passes, above the limit {}", limits.max_argon2_time)));
            }
            let p = argon2::Params { kind: *kind, time: *time, memory_kib: *memory_kib, lanes: *cpus, out_len: len as u32 };
            out = argon2::hash(&p, passphrase, salt, &[], &[], limits.max_argon2_kib).map_err(|e| Error::Kdf(e.to_string()))?;
        }
    }
    Ok(Secret::new(out))
}

fn area_cipher(encryption: &str, key: &[u8]) -> Result<Xts> {
    if encryption != "aes-xts-plain64" {
        return Err(Error::Unsupported(format!("cipher {encryption}")));
    }
    Xts::new(key).ok_or_else(|| Error::Unsupported(format!("aes-xts-plain64 with a {}-byte key", key.len())))
}

/// A LUKS2 device's header and metadata, read and checked.
#[derive(Debug, Clone)]
pub struct Luks {
    pub header: Header,
    pub meta: Meta,
}

impl Luks {
    pub fn read(disk: &mut dyn Disk) -> Result<Luks> {
        let header = Header::read(disk)?;
        let meta = Meta::parse(&header.json, header.hdr_size)?;
        Ok(Luks { header, meta })
    }

    /// Changes may be written: no unknown requirement (3.5).
    pub fn writable(&self) -> Result<()> {
        match self.meta.unknown_requirements().first() {
            Some(r) => Err(Error::ReadOnly(r.clone())),
            None => Ok(()),
        }
    }

    /// The JSON written into both headers, after a change to [`Meta::json`]: checked again
    /// first, so a mistake here never reaches the disk.
    pub fn write(&mut self, disk: &mut dyn Disk) -> Result<()> {
        let meta = Meta::from_value(self.meta.json.clone(), self.header.hdr_size)?;
        self.header.json = meta.json.to_json();
        self.header.write(disk)?;
        self.meta = meta;
        Ok(())
    }

    /// The volume key `key` is the one a digest of segment `segment` was made from.
    pub fn verify_key(&self, key: &[u8]) -> bool {
        self.meta.digests.iter().any(|d| {
            let mut out = vec![0u8; d.digest.len()];
            pbkdf2(d.hash, key, &d.salt, d.iterations, &mut out);
            same(&out, &d.digest)
        })
    }

    /// The key keyslot `id` holds, if `passphrase` opens it (4.3).
    pub fn unlock_slot(&self, disk: &mut dyn Disk, id: u32, passphrase: &[u8], limits: &Limits) -> Result<Secret> {
        let ks = self.meta.keyslot(id).ok_or_else(|| Error::Corrupt(format!("no keyslot {id}")))?;
        let (Some(area), Some(kdf), Some(af_hash)) = (&ks.area, &ks.kdf, ks.af_hash) else {
            return Err(Error::Unsupported(format!("keyslot {id} of type {}", ks.kind)));
        };
        let digest = self.meta.digest_of_keyslot(id).ok_or_else(|| Error::Corrupt(format!("keyslot {id} has no digest")))?;
        let area_key = derive(kdf, passphrase, area.key_size, limits)?;
        let cipher = area_cipher(&area.encryption, area_key.bytes())?;
        let len = split_len(ks.key_size, ks.stripes);
        if len as u64 > area.size {
            return Err(Error::Corrupt(format!("keyslot {id}'s area is smaller than its split key")));
        }
        let mut split = vec![0u8; len];
        disk.read_at(area.offset, &mut split)?;
        cipher.decrypt_sectors(0, 512, &mut split);
        let key = phai_crypto::af::merge(af_hash, &split[..ks.key_size * ks.stripes], ks.key_size, ks.stripes);
        split.fill(0);
        let key = Secret::new(key.ok_or_else(|| Error::Corrupt("AF merge".into()))?);
        let mut check = vec![0u8; digest.digest.len()];
        pbkdf2(digest.hash, key.bytes(), &digest.salt, digest.iterations, &mut check);
        if same(&check, &digest.digest) {
            Ok(key)
        } else {
            Err(Error::WrongPassphrase)
        }
    }

    /// The volume key from the first keyslot `passphrase` opens: high priority first, then
    /// normal; priority 0 only when named (3.2). Returns the keyslot too.
    pub fn unlock(&self, disk: &mut dyn Disk, passphrase: &[u8], limits: &Limits) -> Result<(u32, Secret)> {
        let mut order: Vec<_> = self.meta.keyslots.iter().filter(|k| k.kind == "luks2" && k.priority > 0).collect();
        order.sort_by_key(|k| (std::cmp::Reverse(k.priority), k.id));
        let mut last = Error::WrongPassphrase;
        for ks in order {
            match self.unlock_slot(disk, ks.id, passphrase, limits) {
                Ok(key) => return Ok((ks.id, key)),
                Err(Error::WrongPassphrase) => {}
                Err(Error::Io(e)) => return Err(Error::Io(e)),
                // a keyslot this machine cannot try (costs, cipher): the next one may open
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Room in the keyslots area for `size` bytes (aligned to 4096): the first gap.
    fn free_area(&self, size: u64) -> Result<u64> {
        let start = 2 * self.header.hdr_size;
        let end = start + self.meta.config.keyslots_size;
        let mut used: Vec<(u64, u64)> = self.meta.keyslots.iter().map(|k| (k.area_offset, k.area_offset + k.area_size)).collect();
        used.sort();
        let mut at = start;
        for (a, b) in used {
            if a >= at + size {
                break;
            }
            at = at.max(b.div_ceil(4096) * 4096);
        }
        if at + size <= end {
            Ok(at)
        } else {
            Err(Error::NoSpace)
        }
    }

    /// A new keyslot holding `key` behind `passphrase` (4.2), assigned to the digest of `key`.
    /// Returns its number.
    pub fn add_keyslot(&mut self, disk: &mut dyn Disk, key: &Secret, passphrase: &[u8], kdf: NewKdf, priority: Option<u32>) -> Result<u32> {
        self.writable()?;
        let digest_id = self
            .meta
            .digests
            .iter()
            .find(|d| {
                let mut out = vec![0u8; d.digest.len()];
                pbkdf2(d.hash, key.bytes(), &d.salt, d.iterations, &mut out);
                same(&out, &d.digest)
            })
            .map(|d| d.id)
            .ok_or_else(|| Error::Corrupt("the key matches no digest".into()))?;
        let id = (0..32u32).find(|i| self.meta.keyslot(*i).is_none()).ok_or(Error::NoSpace)?;
        let stripes = 4000usize;
        let af_hash = Hash::Sha256;
        let area_key_size = 64usize;
        let area_size = (split_len(key.len(), stripes) as u64).div_ceil(4096) * 4096;
        let offset = self.free_area(area_size)?;

        let salt = random(32)?;
        let kdf_json;
        let kdf_meta;
        match kdf {
            NewKdf::Argon2id { time, memory_kib, cpus } => {
                kdf_json = Value::object([("type", s("argon2id")), ("time", n(time as u64)), ("memory", n(memory_kib as u64)), ("cpus", n(cpus as u64)), ("salt", s(base64::encode(&salt)))]);
                kdf_meta = Kdf::Argon2 { kind: Kind::Id, time, memory_kib, cpus, salt: salt.clone() };
            }
            NewKdf::Pbkdf2 { hash, iterations } => {
                kdf_json = Value::object([("type", s("pbkdf2")), ("hash", s(hash.name())), ("iterations", n(iterations as u64)), ("salt", s(base64::encode(&salt)))]);
                kdf_meta = Kdf::Pbkdf2 { hash, iterations, salt: salt.clone() };
            }
        }
        let limits = Limits { max_argon2_kib: u32::MAX, max_argon2_time: u32::MAX, max_pbkdf2_iterations: u32::MAX };
        let area_key = derive(&kdf_meta, passphrase, area_key_size, &limits)?;
        let mut split = phai_crypto::af::split(af_hash, key.bytes(), stripes, &mut |b: &mut [u8]| {
            phai_sys::random::fill(b).expect("random from the kernel");
        });
        split.resize(split_len(key.len(), stripes), 0);
        area_cipher("aes-xts-plain64", area_key.bytes())?.encrypt_sectors(0, 512, &mut split);
        disk.write_at(offset, &split)?;
        disk.sync()?;

        let mut slot = vec![
            ("type", s("luks2")),
            ("key_size", n(key.len() as u64)),
            ("af", Value::object([("type", s("luks1")), ("stripes", n(stripes as u64)), ("hash", s(af_hash.name()))])),
            (
                "area",
                Value::object([
                    ("type", s("raw")),
                    ("offset", s(offset.to_string())),
                    ("size", s(area_size.to_string())),
                    ("encryption", s("aes-xts-plain64")),
                    ("key_size", n(area_key_size as u64)),
                ]),
            ),
            ("kdf", kdf_json),
        ];
        if let Some(p) = priority {
            slot.push(("priority", n(p as u64)));
        }
        let json = &mut self.meta.json;
        meta::set(member_mut(json, "keyslots").unwrap(), &id.to_string(), Value::object(slot));
        let d = member_mut(member_mut(json, "digests").unwrap(), &digest_id.to_string()).unwrap();
        if let Some(Value::Array(a)) = member_mut(d, "keyslots") {
            a.push(s(id.to_string()));
        }
        self.write(disk)?;
        Ok(id)
    }

    /// Keyslot `id` revoked (4.4): its area overwritten with random bytes first, then its
    /// metadata and every binding to it removed. The last keyslot is kept unless `last_too`.
    pub fn remove_keyslot(&mut self, disk: &mut dyn Disk, id: u32, last_too: bool) -> Result<()> {
        self.writable()?;
        let ks = self.meta.keyslot(id).ok_or_else(|| Error::Corrupt(format!("no keyslot {id}")))?.clone();
        if !last_too && self.meta.keyslots.iter().filter(|k| k.kind == "luks2").count() <= 1 {
            return Err(Error::Unsupported("removing the last keyslot (the data could never be opened again)".into()));
        }
        let mut chunk = vec![0u8; 64 * 1024];
        let mut at = 0u64;
        while at < ks.area_size {
            let n = (ks.area_size - at).min(chunk.len() as u64) as usize;
            phai_sys::random::fill(&mut chunk[..n])?;
            disk.write_at(ks.area_offset + at, &chunk[..n])?;
            at += n as u64;
        }
        disk.sync()?;
        let name = id.to_string();
        let json = &mut self.meta.json;
        meta::remove(member_mut(json, "keyslots").unwrap(), &name);
        for top in ["digests", "tokens"] {
            if let Some(Value::Object(m)) = member_mut(json, top) {
                for (_, obj) in m.iter_mut() {
                    if let Some(Value::Array(a)) = member_mut(obj, "keyslots") {
                        a.retain(|x| x.as_str() != Some(&name));
                    }
                }
            }
        }
        // a token bound to no keyslot any more is dropped (LUKS2 3.6: a token is assigned to
        // keyslots); a digest stays (4.4: the key can still be checked with it)
        if let Some(Value::Object(m)) = member_mut(json, "tokens") {
            m.retain(|(_, t)| t.get("keyslots").and_then(Value::as_array).is_some_and(|a| !a.is_empty()));
        }
        self.write(disk)
    }

    /// A new LUKS2 device on `disk` (4.1, 4.2): a random volume key, its digest, segment 0
    /// from `data_offset` to the device's end, and keyslot 0 behind `passphrase`. Both header
    /// copies and the whole keyslots area are written over first. Returns the device and its key.
    pub fn format(disk: &mut dyn Disk, opts: &FormatOptions, passphrase: &[u8]) -> Result<(Luks, Secret)> {
        if opts.cipher != "aes-xts-plain64" || (opts.key_bytes != 32 && opts.key_bytes != 64) {
            return Err(Error::Unsupported(format!("{} with a {}-byte key", opts.cipher, opts.key_bytes)));
        }
        if ![512, 4096].contains(&opts.sector_size) || opts.data_offset % 4096 != 0 {
            return Err(Error::Unsupported("sector size 512 or 4096, data offset aligned to 4096".into()));
        }
        if !crate::header::SIZES.contains(&opts.hdr_size) || opts.data_offset < 2 * opts.hdr_size + 4096 * 64 {
            return Err(Error::Unsupported("header size or data offset".into()));
        }
        let size = disk.size()?;
        if size < opts.data_offset + 1024 * 1024 {
            return Err(Error::Unsupported(format!("a device of {size} bytes is too small (at least the data offset and 1 MiB)")));
        }
        let keyslots_size = opts.data_offset - 2 * opts.hdr_size;
        // old metadata and keyslots gone first
        let zero = vec![0u8; 1024 * 1024];
        let mut at = 0u64;
        while at < opts.data_offset {
            let n = (opts.data_offset - at).min(zero.len() as u64) as usize;
            disk.write_at(at, &zero[..n])?;
            at += n as u64;
        }
        let key = Secret::random(opts.key_bytes)?;
        let dsalt = random(32)?;
        let mut digest = [0u8; 32];
        pbkdf2(Hash::Sha256, key.bytes(), &dsalt, opts.digest_iterations, &mut digest);
        let json = Value::object([
            ("keyslots", Value::Object(vec![])),
            ("tokens", Value::Object(vec![])),
            (
                "segments",
                Value::object([(
                    "0",
                    Value::object([
                        ("type", s("crypt")),
                        ("offset", s(opts.data_offset.to_string())),
                        ("size", s("dynamic")),
                        ("iv_tweak", s("0")),
                        ("encryption", s(opts.cipher.clone())),
                        ("sector_size", n(opts.sector_size as u64)),
                    ]),
                )]),
            ),
            (
                "digests",
                Value::object([(
                    "0",
                    Value::object([
                        ("type", s("pbkdf2")),
                        ("keyslots", Value::Array(vec![])),
                        ("segments", Value::Array(vec![s("0")])),
                        ("hash", s("sha256")),
                        ("iterations", n(opts.digest_iterations as u64)),
                        ("salt", s(base64::encode(&dsalt))),
                        ("digest", s(base64::encode(&digest))),
                    ]),
                )]),
            ),
            (
                "config",
                Value::object([("json_size", s((opts.hdr_size - BIN_SIZE as u64).to_string())), ("keyslots_size", s(keyslots_size.to_string()))]),
            ),
        ]);
        let mut salts = [[0u8; 64]; 2];
        phai_sys::random::fill(&mut salts[0])?;
        phai_sys::random::fill(&mut salts[1])?;
        let header = Header {
            hdr_size: opts.hdr_size,
            seqid: 0,
            label: opts.label.clone(),
            subsystem: opts.subsystem.clone(),
            uuid: new_uuid()?,
            csum_alg: "sha256".into(),
            salts,
            json: json.to_json(),
            needs_repair: false,
        };
        let meta = Meta::from_value(json, opts.hdr_size)?;
        let mut luks = Luks { header, meta };
        luks.write(disk)?;
        luks.add_keyslot(disk, &key, passphrase, opts.kdf, None)?;
        Ok((luks, key))
    }

    /// The data segment's place: (offset in bytes, length in bytes) on a device of `size` bytes.
    pub fn data_range(&self, size: u64) -> Result<(u64, u64)> {
        let seg = self.meta.data_segment().ok_or_else(|| Error::Corrupt("no data segment".into()))?;
        let len = match seg.size {
            Some(z) => z,
            None => size.checked_sub(seg.offset).ok_or_else(|| Error::Corrupt("data segment starts past the device's end".into()))?,
        };
        if seg.offset.checked_add(len).is_none_or(|e| e > size) {
            return Err(Error::Corrupt("data segment runs past the device's end".into()));
        }
        Ok((seg.offset, len - len % seg.sector_size as u64))
    }
}

/// The device's data mapped through dm-crypt as /dev/mapper/`name` (ข2): the key checked against
/// its digest, the segment's cipher and offsets checked, then one table loaded with the key
/// (DM_SECURE_DATA_FLAG) and made live. Nothing is left behind when a step fails.
#[cfg(target_os = "linux")]
pub fn activate(l: &Luks, disk: &mut dyn Disk, device: &str, name: &str, key: &Secret, readonly: bool) -> Result<String> {
    use crate::dm::{self, sys, Crypt, Target};
    if let Some(r) = l.meta.unknown_requirements().first() {
        return Err(Error::ReadOnly(r.clone()));
    }
    if !l.meta.config.requirements.is_empty() {
        return Err(Error::Unsupported("an encryption in progress (Phai's boot carries it on)".into()));
    }
    let seg = l.meta.data_segment().ok_or_else(|| Error::Corrupt("no data segment".into()))?;
    if seg.kind != "crypt" || seg.integrity {
        return Err(Error::Unsupported(format!("a {} segment{}", seg.kind, if seg.integrity { " with integrity" } else { "" })));
    }
    if seg.encryption != "aes-xts-plain64" {
        return Err(Error::Unsupported(format!("cipher {}", seg.encryption)));
    }
    if !l.verify_key(key.bytes()) {
        return Err(Error::WrongPassphrase);
    }
    let (offset, len) = l.data_range(disk.size()?)?;
    let devnum = sys::dev_of(device)?;
    if sys::status(name)?.is_some() {
        return Err(Error::Unsupported(format!("/dev/mapper/{name} is already there")));
    }
    let params = Crypt {
        cipher: &seg.encryption,
        key,
        iv_offset: seg.iv_tweak,
        device: &devnum,
        offset: offset / 512,
        sector_size: seg.sector_size,
        allow_discards: l.meta.config.flags.iter().any(|f| f == "allow-discards"),
    }
    .params();
    let (_, minor) = sys::create(name, &dm::luks_uuid(&l.header.uuid, name))?;
    let target = Target { start: 0, length: len / 512, kind: "crypt".into() };
    if let Err(e) = sys::load(name, &[(target, params)], true, readonly).and_then(|_| sys::resume(name)) {
        let _ = sys::remove(name);
        return Err(Error::Io(e));
    }
    sys::link_node(name, minor)?;
    Ok(format!("/dev/mapper/{name}"))
}

/// /dev/mapper/`name` taken away (the kernel refuses while it is in use).
#[cfg(target_os = "linux")]
pub fn deactivate(name: &str) -> Result<()> {
    crate::dm::sys::remove(name)?;
    crate::dm::sys::unlink_node(name);
    Ok(())
}
