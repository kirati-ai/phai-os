//! Sealed backups (docs/backup-format.md section 6): the ustar archive encrypted as one stream of
//! 64 KiB chunks with XChaCha20-Poly1305, under a data key made for each backup and wrapped for
//! the machine key and the recovery key in four fixed slots. [`Sealer`] writes it, [`Opener`]
//! reads it and refuses a changed, moved, cut or lengthened file, [`rewrap`] writes the slots
//! again in place, and [`Keyring`] is `/var/lib/phai-backup/keys`.

use phai_crypto::chacha::{xopen, xseal};
use phai_crypto::Sha256;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const MAGIC: &[u8; 16] = b"PHAI-BACKUP-SEAL";
pub const VERSION: u8 = 1;
/// log2 of [`CHUNK`].
pub const CHUNK_LOG2: u8 = 16;
pub const CHUNK: usize = 1 << CHUNK_LOG2;
pub const SLOTS: usize = 4;
pub const SLOT: usize = 96;
/// The fixed header: magic, version, chunk size, slots, 0, the nonce prefix.
pub const FIXED: usize = 36;
pub const HEADER: usize = FIXED + SLOTS * SLOT;
/// The bytes each chunk adds: its length and its tag.
pub const PER_CHUNK: usize = 4 + 16;
const LAST: u32 = 0x8000_0000;
/// A sealed backup's name ends in this, in place of `.tar`.
pub const SUFFIX: &str = ".tar.sealed";
/// Where `phaid` keeps the keys: outside every source, so a restore never replaces them.
pub const KEYS: &str = "/var/lib/phai-backup/keys";

/// Whose key a slot is wrapped for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Machine = 1,
    Recovery = 2,
}

impl Kind {
    fn from_byte(b: u8) -> Option<Kind> {
        match b {
            1 => Some(Kind::Machine),
            2 => Some(Kind::Recovery),
            _ => None,
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Kind::Machine => "machine",
            Kind::Recovery => "recovery",
        }
    }
}

/// A wrapping key: zeroed when dropped, never printed.
#[derive(Clone)]
pub struct Key {
    pub kind: Kind,
    pub id: [u8; 8],
    key: [u8; 32],
}

impl Drop for Key {
    fn drop(&mut self) {
        // zeroed, and the write kept by handing it to black_box (volatile writes would need unsafe)
        self.key = [0; 32];
        std::hint::black_box(&self.key);
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Key({} {})", self.kind.word(), phai_crypto::hex(&self.id))
    }
}

/// A key's id: the first 8 bytes of SHA-256("phai-backup key id" || key).
pub fn key_id(key: &[u8; 32]) -> [u8; 8] {
    let mut h = Sha256::new();
    h.update(b"phai-backup key id");
    h.update(key);
    let d = h.finish();
    let mut id = [0u8; 8];
    id.copy_from_slice(&d[..8]);
    id
}

impl Key {
    pub fn new(kind: Kind, key: [u8; 32]) -> Key {
        Key { kind, id: key_id(&key), key }
    }
    /// A new machine key from the kernel's random.
    pub fn machine() -> io::Result<Key> {
        let mut k = [0u8; 32];
        phai_sys::random::fill(&mut k)?;
        Ok(Key::new(Kind::Machine, k))
    }
    /// The recovery key's wrapping key, from its 48 digits (phai_crypto::recovery::backup_key).
    pub fn recovery(digits: &[u8]) -> Key {
        Key::new(Kind::Recovery, phai_crypto::recovery::backup_key(digits))
    }
    pub fn id_hex(&self) -> String {
        phai_crypto::hex(&self.id)
    }
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

// ---------------------------------------------------------------- the key file

/// `/var/lib/phai-backup/keys`: `machine ID HEX` and `recovery ID HEX` lines.
#[derive(Debug, Clone, Default)]
pub struct Keyring {
    pub keys: Vec<Key>,
}

/// More lines than this is not a key file Phai wrote.
const MAX_KEYS: usize = 64;

impl Keyring {
    pub fn parse(text: &str) -> Result<Keyring, String> {
        let mut keys = vec![];
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let w: Vec<&str> = line.split_whitespace().collect();
            let kind = match w.first() {
                Some(&"machine") => Kind::Machine,
                Some(&"recovery") => Kind::Recovery,
                _ => return Err(format!("line {}: not a key", n + 1)),
            };
            let (Some(id), Some(k), 3) = (w.get(1), w.get(2).and_then(|h| unhex32(h)), w.len()) else {
                return Err(format!("line {}: not KIND ID KEY", n + 1));
            };
            let key = Key::new(kind, k);
            if key.id_hex() != *id {
                return Err(format!("line {}: the id does not match the key", n + 1));
            }
            keys.push(key);
            if keys.len() > MAX_KEYS {
                return Err(format!("more than {MAX_KEYS} keys"));
            }
        }
        Ok(Keyring { keys })
    }

    pub fn to_text(&self) -> String {
        let mut s = String::from("# Phai's backup keys (docs/backup-format.md 6.1): never copy this file anywhere\n");
        for k in &self.keys {
            s.push_str(&format!("{} {} {}\n", k.kind.word(), k.id_hex(), phai_crypto::hex(&k.key)));
        }
        s
    }

    /// The file, or no keys when it is not there yet.
    pub fn load(path: &Path) -> io::Result<Keyring> {
        match fs::read_to_string(path) {
            Ok(t) => Keyring::parse(&t).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Keyring::default()),
            Err(e) => Err(e),
        }
    }

    /// Written whole (a part file renamed when synced), 0600 in a 0700 folder.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            }
        }
        crate::write_whole(path, |w| w.write_all(self.to_text().as_bytes()))
    }

    /// The file's keys, a machine key made and saved first when there is none. Made under the
    /// file's lock and looked for again there: two programs at once (phaid's backup, the database
    /// role's copy) never each make one, where the one written last would leave the other's
    /// backups sealed for a key nobody has.
    pub fn with_machine(path: &Path) -> io::Result<Keyring> {
        let k = Keyring::load(path)?;
        if k.machine().is_some() {
            return Ok(k);
        }
        Keyring::change(path, |k| {
            if k.machine().is_none() {
                k.keys.insert(0, Key::machine()?);
            }
            Ok(())
        })
    }

    /// The file read, changed by `f` and saved, all under its lock (`.keys.lock` beside it, held
    /// until saved), so two changes at once never lose one; nothing saved when `f` fails.
    pub fn change(path: &Path, f: impl FnOnce(&mut Keyring) -> io::Result<()>) -> io::Result<Keyring> {
        let dir = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let lock = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(format!(".{name}.lock")))?;
        lock.lock()?;
        let mut k = Keyring::load(path)?;
        f(&mut k)?;
        k.save(path)?;
        Ok(k)
    }

    pub fn machine(&self) -> Option<&Key> {
        self.keys.iter().find(|k| k.kind == Kind::Machine)
    }
    /// The newest recovery key (the last line).
    pub fn recovery(&self) -> Option<&Key> {
        self.keys.iter().rev().find(|k| k.kind == Kind::Recovery)
    }
    /// What new backups are wrapped for: the machine key, then the newest recovery key.
    pub fn sealing(&self) -> Vec<Key> {
        self.machine().into_iter().chain(self.recovery()).cloned().collect()
    }
    /// The recovery key set to `key`: every other recovery line removed.
    pub fn set_recovery(&mut self, key: Key) {
        self.keys.retain(|k| k.kind != Kind::Recovery);
        self.keys.push(key);
    }
}

// ---------------------------------------------------------------- sealing

fn fixed_header(prefix: &[u8; 16]) -> [u8; FIXED] {
    let mut f = [0u8; FIXED];
    f[..16].copy_from_slice(MAGIC);
    f[16] = VERSION;
    f[17] = CHUNK_LOG2;
    f[18] = SLOTS as u8;
    f[20..36].copy_from_slice(prefix);
    f
}

fn slot_aad(fixed: &[u8; FIXED], kind: u8, id: &[u8; 8]) -> Vec<u8> {
    let mut a = fixed.to_vec();
    a.push(kind);
    a.extend_from_slice(id);
    a
}

/// One slot, the data key wrapped for `k`.
fn wrap(fixed: &[u8; FIXED], k: &Key, data_key: &[u8; 32]) -> io::Result<[u8; SLOT]> {
    let mut nonce = [0u8; 24];
    phai_sys::random::fill(&mut nonce)?;
    let sealed = xseal(&k.key, &nonce, &slot_aad(fixed, k.kind as u8, &k.id), data_key);
    let mut s = [0u8; SLOT];
    s[0] = k.kind as u8;
    s[8..16].copy_from_slice(&k.id);
    s[16..40].copy_from_slice(&nonce);
    s[40..88].copy_from_slice(&sealed);
    Ok(s)
}

fn chunk_nonce(prefix: &[u8], n: u64) -> [u8; 24] {
    let mut nonce = [0u8; 24];
    nonce[..16].copy_from_slice(prefix);
    nonce[16..].copy_from_slice(&n.to_be_bytes());
    nonce
}

/// Writes a sealed stream into `out`; [`Sealer::finish`] writes the last chunk. Bytes written
/// after finishing, or a sealer dropped unfinished, leave a file [`Opener`] refuses as cut short.
pub struct Sealer<W: Write> {
    out: W,
    data_key: [u8; 32],
    fixed: [u8; FIXED],
    buf: Vec<u8>,
    n: u64,
    finished: bool,
}

impl<W: Write> Drop for Sealer<W> {
    fn drop(&mut self) {
        self.data_key = [0; 32];
        std::hint::black_box(&self.data_key);
    }
}

impl<W: Write> Sealer<W> {
    /// The header, the data key wrapped for each of `wraps` (1 to 4).
    pub fn new(mut out: W, wraps: &[Key]) -> io::Result<Sealer<W>> {
        if wraps.is_empty() || wraps.len() > SLOTS {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("a sealed backup is wrapped for 1 to {SLOTS} keys, not {}", wraps.len())));
        }
        let mut data_key = [0u8; 32];
        phai_sys::random::fill(&mut data_key)?;
        let mut prefix = [0u8; 16];
        phai_sys::random::fill(&mut prefix)?;
        let fixed = fixed_header(&prefix);
        let mut head = fixed.to_vec();
        for i in 0..SLOTS {
            match wraps.get(i) {
                Some(k) => head.extend_from_slice(&wrap(&fixed, k, &data_key)?),
                None => head.extend_from_slice(&[0u8; SLOT]),
            }
        }
        out.write_all(&head)?;
        Ok(Sealer { out, data_key, fixed, buf: Vec::with_capacity(CHUNK), n: 0, finished: false })
    }

    fn chunk(&mut self, last: bool) -> io::Result<()> {
        let len = self.buf.len() as u32 | if last { LAST } else { 0 };
        let mut aad = self.fixed.to_vec();
        aad.extend_from_slice(&len.to_be_bytes());
        let sealed = xseal(&self.data_key, &chunk_nonce(&self.fixed[20..36], self.n), &aad, &self.buf);
        self.out.write_all(&len.to_be_bytes())?;
        self.out.write_all(&sealed)?;
        self.n += 1;
        self.buf.clear();
        Ok(())
    }

    /// The last chunk (perhaps empty), then flushed.
    pub fn finish(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.chunk(true)?;
        self.finished = true;
        self.out.flush()
    }
}

impl<W: Write> Write for Sealer<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.finished {
            return Err(io::Error::other("written after the sealed backup was finished"));
        }
        if data.is_empty() {
            return Ok(0);
        }
        if self.buf.len() == CHUNK {
            self.chunk(false)?;
        }
        let n = data.len().min(CHUNK - self.buf.len());
        self.buf.extend_from_slice(&data[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

// ---------------------------------------------------------------- opening

/// Why a sealed backup did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// It does not start with [`MAGIC`].
    NotSealed,
    /// None of the keys given opens it; which kinds of key would.
    NoKey(Vec<Kind>),
    /// Its header or a chunk is not what was written.
    Damaged(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotSealed => f.write_str("not a sealed backup"),
            Refused::NoKey(kinds) => {
                let k: Vec<&str> = kinds.iter().map(|k| k.word()).collect();
                write!(f, "sealed for another key (it opens with the {} key)", k.join(" or the "))
            }
            Refused::Damaged(m) => f.write_str(m),
        }
    }
}

fn damaged(m: impl Into<String>) -> Refused {
    Refused::Damaged(m.into())
}

/// The slots read from a header: (slot index, kind, id, the slot's bytes), and the fixed part.
fn read_header(head: &[u8; HEADER]) -> Result<([u8; FIXED], Vec<(usize, Kind, [u8; 8])>), Refused> {
    if &head[..16] != MAGIC {
        return Err(Refused::NotSealed);
    }
    if head[16] != VERSION || head[17] != CHUNK_LOG2 || head[18] as usize != SLOTS || head[19] != 0 {
        return Err(damaged(format!("an unknown sealed backup (version {}, chunk 2^{}, {} slots)", head[16], head[17], head[18])));
    }
    let mut fixed = [0u8; FIXED];
    fixed.copy_from_slice(&head[..FIXED]);
    let mut filled = vec![];
    for i in 0..SLOTS {
        let s = &head[FIXED + i * SLOT..FIXED + (i + 1) * SLOT];
        if s[0] == 0 {
            if s.iter().any(|&b| b != 0) {
                return Err(damaged(format!("slot {i} is empty but not zero")));
            }
            continue;
        }
        let kind = Kind::from_byte(s[0]).ok_or_else(|| damaged(format!("slot {i} has an unknown kind {}", s[0])))?;
        if s[1..8].iter().chain(&s[88..96]).any(|&b| b != 0) {
            return Err(damaged(format!("slot {i}'s zero bytes are not zero")));
        }
        let mut id = [0u8; 8];
        id.copy_from_slice(&s[8..16]);
        filled.push((i, kind, id));
    }
    if filled.is_empty() {
        return Err(damaged("no slot is filled"));
    }
    Ok((fixed, filled))
}

/// The data key, from the first slot one of `keys` opens; which slot.
fn unwrap(head: &[u8; HEADER], keys: &[Key]) -> Result<([u8; 32], usize, [u8; FIXED]), Refused> {
    let (fixed, filled) = read_header(head)?;
    for (i, kind, id) in &filled {
        let Some(k) = keys.iter().find(|k| k.kind == *kind && k.id == *id) else { continue };
        let s = &head[FIXED + i * SLOT..FIXED + (i + 1) * SLOT];
        let nonce: [u8; 24] = s[16..40].try_into().expect("24 bytes");
        let Some(mut dk) = xopen(&k.key, &nonce, &slot_aad(&fixed, *kind as u8, id), &s[40..88]) else {
            return Err(damaged(format!("the {} key's slot does not open: the header was changed", kind.word())));
        };
        let mut out = [0u8; 32];
        out.copy_from_slice(&dk);
        dk.fill(0);
        return Ok((out, *i, fixed));
    }
    let mut kinds: Vec<Kind> = filled.iter().map(|f| f.1).collect();
    kinds.dedup();
    Err(Refused::NoKey(kinds))
}

/// Reads a sealed stream; every chunk is checked before a byte of it is given. A changed, moved,
/// cut or lengthened file is an `InvalidData` error.
pub struct Opener<R: Read> {
    input: R,
    data_key: [u8; 32],
    fixed: [u8; FIXED],
    plain: Vec<u8>,
    pos: usize,
    n: u64,
    done: bool,
    ended: bool,
}

impl<R: Read> Drop for Opener<R> {
    fn drop(&mut self) {
        self.data_key = [0; 32];
        self.plain.fill(0);
        std::hint::black_box(&self.data_key);
    }
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}

impl<R: Read> Opener<R> {
    pub fn new(mut input: R, keys: &[Key]) -> Result<Opener<R>, Refused> {
        let mut head = [0u8; HEADER];
        let got = read_full(&mut input, &mut head).map_err(|e| damaged(format!("reading the header: {e}")))?;
        if got < 16 || &head[..16] != MAGIC {
            return Err(Refused::NotSealed);
        }
        if got < HEADER {
            return Err(damaged("the header is cut short"));
        }
        let (data_key, _, fixed) = unwrap(&head, keys)?;
        Ok(Opener { input, data_key, fixed, plain: Vec::with_capacity(CHUNK), pos: 0, n: 0, done: false, ended: false })
    }

    fn bad(&self, m: String) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, m)
    }

    fn next_chunk(&mut self) -> io::Result<()> {
        let mut len = [0u8; 4];
        if read_full(&mut self.input, &mut len)? < 4 {
            return Err(self.bad(format!("the sealed backup is cut short (before chunk {})", self.n)));
        }
        let word = u32::from_be_bytes(len);
        let last = word & LAST != 0;
        let size = (word & !LAST) as usize;
        if size > CHUNK || (!last && size != CHUNK) {
            return Err(self.bad(format!("chunk {} has a wrong length ({size})", self.n)));
        }
        let mut sealed = vec![0u8; size + 16];
        if read_full(&mut self.input, &mut sealed)? < sealed.len() {
            return Err(self.bad(format!("the sealed backup is cut short (in chunk {})", self.n)));
        }
        let mut aad = self.fixed.to_vec();
        aad.extend_from_slice(&len);
        let plain = xopen(&self.data_key, &chunk_nonce(&self.fixed[20..36], self.n), &aad, &sealed)
            .ok_or_else(|| self.bad(format!("chunk {} does not open: the backup was changed or damaged", self.n)))?;
        self.plain.fill(0);
        self.plain = plain;
        self.pos = 0;
        self.n += 1;
        self.done = last;
        Ok(())
    }
}

impl<R: Read> Read for Opener<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.pos == self.plain.len() {
            if self.done {
                if !self.ended {
                    let mut one = [0u8; 1];
                    if read_full(&mut self.input, &mut one)? != 0 {
                        return Err(self.bad("bytes follow the sealed backup's last chunk".into()));
                    }
                    self.ended = true;
                }
                return Ok(0);
            }
            self.next_chunk()?;
        }
        let n = buf.len().min(self.plain.len() - self.pos);
        buf[..n].copy_from_slice(&self.plain[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Does the file start as a sealed backup.
pub fn is_sealed(path: &Path) -> io::Result<bool> {
    let mut f = File::open(path)?;
    let mut m = [0u8; 16];
    Ok(read_full(&mut f, &mut m)? == 16 && &m == MAGIC)
}

/// The slots of `path` written again in place: the machine key's slot (opened by `machine`) kept
/// as it is in slot 0, `recovery`'s wrap in slot 1 (or emptied), slots 2 and 3 emptied. Slot 0 is
/// never written, so a write cut short leaves a backup its machine still opens.
pub fn rewrap(path: &Path, machine: &Key, recovery: Option<&Key>) -> Result<(), String> {
    let mut f = OpenOptions::new().read(true).write(true).open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut head = [0u8; HEADER];
    if read_full(&mut f, &mut head).map_err(|e| e.to_string())? < HEADER {
        return Err(format!("{}: the header is cut short", path.display()));
    }
    let (mut data_key, slot, fixed) = unwrap(&head, std::slice::from_ref(machine)).map_err(|e| format!("{}: {e}", path.display()))?;
    if slot != 0 {
        data_key.fill(0);
        return Err(format!("{}: the machine key is not in slot 0 (not written by phaid)", path.display()));
    }
    let mut rest = vec![0u8; (SLOTS - 1) * SLOT];
    if let Some(r) = recovery {
        rest[..SLOT].copy_from_slice(&wrap(&fixed, r, &data_key).map_err(|e| e.to_string())?);
    }
    data_key.fill(0);
    f.seek(SeekFrom::Start((FIXED + SLOT) as u64)).map_err(|e| e.to_string())?;
    f.write_all(&rest).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| format!("{}: {e}", path.display()))
}

/// The name a plain backup gets when sealed (`x.tar` to `x.tar.sealed`).
pub fn sealed_name(plain: &Path) -> PathBuf {
    let mut s = plain.as_os_str().to_os_string();
    s.push(".sealed");
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> (Key, Key) {
        (Key::new(Kind::Machine, [7; 32]), Key::recovery(&phai_crypto::recovery::from_bytes(&[3; 16])))
    }

    fn sealed(data: &[u8], wraps: &[Key]) -> Vec<u8> {
        let mut out = vec![];
        let mut s = Sealer::new(&mut out, wraps).unwrap();
        // in odd pieces, as a tar writer gives them
        for piece in data.chunks(7_777) {
            s.write_all(piece).unwrap();
        }
        s.finish().unwrap();
        drop(s);
        out
    }

    fn opened(file: &[u8], keys: &[Key]) -> Result<Vec<u8>, String> {
        let mut o = Opener::new(file, keys).map_err(|e| e.to_string())?;
        let mut v = vec![];
        o.read_to_end(&mut v).map_err(|e| e.to_string())?;
        Ok(v)
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn sealed_and_opened() {
        let (m, r) = keys();
        for n in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK + 5] {
            let d = data(n);
            let f = sealed(&d, &[m.clone(), r.clone()]);
            // the header, then chunks of 64 KiB, the last one holding what is left (a full one when
            // n is a multiple, an empty one only for nothing at all)
            assert_eq!(f.len(), HEADER + n + n.div_ceil(CHUNK).max(1) * PER_CHUNK, "{n} bytes");
            assert_eq!(opened(&f, std::slice::from_ref(&m)).unwrap(), d, "the machine key opens {n} bytes");
            assert_eq!(opened(&f, std::slice::from_ref(&r)).unwrap(), d, "the recovery key opens {n} bytes");
        }
        // nothing of the plain bytes shows
        let words = "ยอดยกมา 1,000 บาท root:$6$secret".repeat(3000);
        let f = sealed(words.as_bytes(), std::slice::from_ref(&m));
        assert!(!f.windows(12).any(|w| w == &words.as_bytes()[..12]));
        // two seals of the same bytes differ (a data key and nonces of their own)
        assert_ne!(sealed(b"x", std::slice::from_ref(&m)), sealed(b"x", std::slice::from_ref(&m)));
    }

    #[test]
    fn the_wrong_key_says_which_would() {
        let (m, r) = keys();
        let f = sealed(b"abc", std::slice::from_ref(&m));
        assert_eq!(Opener::new(&f[..], std::slice::from_ref(&r)).err(), Some(Refused::NoKey(vec![Kind::Machine])));
        let other = Key::new(Kind::Machine, [8; 32]);
        assert_eq!(Opener::new(&f[..], &[other]).err(), Some(Refused::NoKey(vec![Kind::Machine])));
        assert_eq!(Opener::new(&f[..], &[]).err(), Some(Refused::NoKey(vec![Kind::Machine])));
        assert_eq!(Opener::new(&b"not a backup at all"[..], std::slice::from_ref(&m)).err(), Some(Refused::NotSealed));
        assert_eq!(Opener::new(&f[..10], std::slice::from_ref(&m)).err(), Some(Refused::NotSealed));
        assert!(matches!(Opener::new(&f[..HEADER - 1], std::slice::from_ref(&m)).err(), Some(Refused::Damaged(_))));
        assert!(Sealer::new(vec![], &[]).is_err(), "wrapped for no key");
        assert!(Sealer::new(vec![], &[m.clone(), m.clone(), m.clone(), m.clone(), m.clone()]).is_err(), "five keys");
    }

    #[test]
    fn every_changed_byte_is_refused() {
        let (m, r) = keys();
        let d = data(2 * CHUNK + 100);
        let f = sealed(&d, &[m.clone(), r.clone()]);
        // every byte of the header and the first chunk's start, and a sample through the rest
        let places: Vec<usize> = (0..HEADER + 64).chain((HEADER + 64..f.len()).step_by(997)).chain([f.len() - 1]).collect();
        for &i in &places {
            for flip in [0x01u8, 0x80] {
                let mut g = f.clone();
                g[i] ^= flip;
                for k in [&m, &r] {
                    if let Ok(v) = opened(&g, std::slice::from_ref(k)) {
                        // a flipped byte in the other key's slot leaves this key's own path whole
                        let other_slot = (FIXED..HEADER).contains(&i) && (i - FIXED) / SLOT != if k.kind == Kind::Machine { 0 } else { 1 };
                        // another key's slot: a key checks only its own (6.3), and a slot cannot be
                        // made without its key, so a changed one only stops its own key
                        assert!(other_slot, "byte {i} ^ {flip:#x} opened with the {} key", k.kind.word());
                        assert_eq!(v, d);
                    }
                }
            }
        }
    }

    #[test]
    fn cut_lengthened_or_moved_is_refused() {
        let (m, _) = keys();
        let d = data(3 * CHUNK + 10);
        let f = sealed(&d, std::slice::from_ref(&m));
        let one = CHUNK + PER_CHUNK;
        assert_eq!(f.len(), HEADER + 3 * one + 10 + PER_CHUNK, "three full chunks and a last of 10");
        // cut at the chunks' edges and inside them: never the whole bytes back
        for cut in [HEADER, HEADER + 1, HEADER + 4, HEADER + one, HEADER + 2 * one, HEADER + 3 * one, f.len() - 1] {
            assert!(opened(&f[..cut], std::slice::from_ref(&m)).is_err(), "cut at {cut}");
        }
        // one byte more, or a whole chunk again
        let mut g = f.clone();
        g.push(0);
        assert!(opened(&g, std::slice::from_ref(&m)).unwrap_err().contains("follow"));
        let mut g = f.clone();
        g.extend_from_slice(&f[HEADER..HEADER + one]);
        assert!(opened(&g, std::slice::from_ref(&m)).is_err());
        // chunks 1 and 2 swapped
        let mut g = f[..HEADER + one].to_vec();
        g.extend_from_slice(&f[HEADER + 2 * one..HEADER + 3 * one]);
        g.extend_from_slice(&f[HEADER + one..HEADER + 2 * one]);
        g.extend_from_slice(&f[HEADER + 3 * one..]);
        assert!(opened(&g, std::slice::from_ref(&m)).is_err());
        // the last chunk taken off: the full one before it says it is not the last
        let g = &f[..HEADER + 3 * one];
        assert!(opened(g, std::slice::from_ref(&m)).is_err());
        // a chunk from another backup made with the same key
        let h = sealed(&d, std::slice::from_ref(&m));
        let mut g = f[..HEADER].to_vec();
        g.extend_from_slice(&h[HEADER..]);
        assert!(opened(&g, std::slice::from_ref(&m)).is_err());
        // a header from another backup on these chunks
        let mut g = h[..HEADER].to_vec();
        g.extend_from_slice(&f[HEADER..]);
        assert!(opened(&g, std::slice::from_ref(&m)).is_err());
    }

    #[test]
    fn rewrapped_in_place() {
        let (m, r) = keys();
        let dir = std::env::temp_dir().join(format!("phai-seal-rewrap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("b.tar.sealed");
        let d = data(CHUNK + 3);
        fs::write(&p, sealed(&d, std::slice::from_ref(&m))).unwrap();
        assert!(is_sealed(&p).unwrap());
        // the recovery key added, then a new one in its place
        rewrap(&p, &m, Some(&r)).unwrap();
        assert_eq!(opened(&fs::read(&p).unwrap(), std::slice::from_ref(&r)).unwrap(), d);
        let r2 = Key::recovery(&phai_crypto::recovery::from_bytes(&[4; 16]));
        rewrap(&p, &m, Some(&r2)).unwrap();
        assert!(opened(&fs::read(&p).unwrap(), std::slice::from_ref(&r)).is_err(), "the old paper no longer opens it");
        assert_eq!(opened(&fs::read(&p).unwrap(), std::slice::from_ref(&r2)).unwrap(), d);
        assert_eq!(opened(&fs::read(&p).unwrap(), std::slice::from_ref(&m)).unwrap(), d);
        // emptied
        rewrap(&p, &m, None).unwrap();
        assert_eq!(Opener::new(&fs::read(&p).unwrap()[..], std::slice::from_ref(&r2)).err(), Some(Refused::NoKey(vec![Kind::Machine])));
        // not this machine's
        assert!(rewrap(&p, &Key::new(Kind::Machine, [9; 32]), Some(&r)).is_err());
        assert_eq!(sealed_name(Path::new("x/a.tar")), PathBuf::from("x/a.tar.sealed"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_key_file() {
        let (m, r) = keys();
        let mut ring = Keyring { keys: vec![m.clone(), r.clone()] };
        let text = ring.to_text();
        let back = Keyring::parse(&text).unwrap();
        assert_eq!(back.keys.len(), 2);
        assert_eq!(back.machine().unwrap().id, m.id);
        assert_eq!(back.recovery().unwrap().id, r.id);
        assert_eq!(back.sealing().iter().map(|k| k.kind).collect::<Vec<_>>(), vec![Kind::Machine, Kind::Recovery]);
        // a new recovery key replaces the old line
        let r2 = Key::recovery(&phai_crypto::recovery::from_bytes(&[4; 16]));
        ring.set_recovery(r2.clone());
        assert_eq!(ring.keys.iter().filter(|k| k.kind == Kind::Recovery).count(), 1);
        assert_eq!(ring.recovery().unwrap().id, r2.id);
        // a changed key no longer matches its id; strange lines are refused
        let bad = text.replace(&phai_crypto::hex(&[7; 32]), &phai_crypto::hex(&[6; 32]));
        assert!(Keyring::parse(&bad).unwrap_err().contains("id"));
        assert!(Keyring::parse("machine 00 11").is_err());
        assert!(Keyring::parse("master 0011223344556677 00").is_err());
        assert!(Keyring::parse(&format!("{}\n", text.lines().nth(1).unwrap()).repeat(65)).is_err(), "too many");
        assert!(Keyring::parse("").unwrap().keys.is_empty());
        // printed, a key shows only its kind and id
        assert!(!format!("{m:?}").contains(&phai_crypto::hex(&[7; 32])));
        // the file: made with a machine key once, kept after
        let dir = std::env::temp_dir().join(format!("phai-seal-keys-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("keys");
        let a = Keyring::with_machine(&path).unwrap();
        let b = Keyring::with_machine(&path).unwrap();
        assert_eq!(a.machine().unwrap().id, b.machine().unwrap().id);
        assert!(b.recovery().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Eight at once asking for the machine key of a file with none: one key made, every one given it.
    #[test]
    fn one_machine_key_however_many_ask() {
        let d = std::env::temp_dir().join(format!("phai-seal-race-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let path = d.join("keys");
        let ids: Vec<String> = (0..8)
            .map(|_| {
                let p = path.clone();
                std::thread::spawn(move || Keyring::with_machine(&p).unwrap().machine().unwrap().id_hex())
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        assert!(ids.iter().all(|i| *i == ids[0]), "{ids:?}");
        assert_eq!(Keyring::load(&path).unwrap().machine().unwrap().id_hex(), ids[0]);
        let _ = fs::remove_dir_all(&d);
    }
}
