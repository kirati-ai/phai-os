//! The keys a pairing leaves (mgmt-api.txt: New Link Key, New Long Term Key, New Identity Resolving
//! Key and the Load commands that give them back), their bytes on the wire, and Phai's store of
//! them: /var/lib/phai/bluetooth/<adapter>/<device>, one text file per device, root only (0600 in a
//! 0700 folder). The kernel forgets every key when the machine stops; loading them again at start
//! is what keeps a mouse or headphones paired across restarts.

use crate::addr::{Address, AddressType, Random};
use std::io;
use std::path::{Path, PathBuf};

/// Where Phai keeps Bluetooth's keys and the adapters' settings.
pub const STORE: &str = "/var/lib/phai/bluetooth";

/// A classic (BR/EDR) link key: 25 bytes in Load Link Keys and New Link Key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkKey {
    pub address: Address,
    pub address_type: AddressType,
    /// 0x00 combination, 0x01 local unit, 0x02 remote unit, 0x03 debug combination, 0x04/0x05
    /// unauthenticated/authenticated from P-192, 0x06 changed combination, 0x07/0x08
    /// unauthenticated/authenticated from P-256 (HCI Link Key Notification's types).
    pub key_type: u8,
    pub value: [u8; 16],
    pub pin_len: u8,
}

pub const LINK_KEY_LEN: usize = 25;

impl LinkKey {
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.address.0);
        out.push(self.address_type as u8);
        out.push(self.key_type);
        out.extend_from_slice(&self.value);
        out.push(self.pin_len);
    }

    pub fn decode(b: &[u8]) -> Option<LinkKey> {
        if b.len() < LINK_KEY_LEN {
            return None;
        }
        Some(LinkKey { address: Address::from_wire(b), address_type: AddressType::from_u8(b[6])?, key_type: b[7], value: b[8..24].try_into().ok()?, pin_len: b[24] })
    }

    /// What the kernel accepts in Load Link Keys (one bad key refuses them all): a classic address,
    /// a known key type, and never a debug key (it is anyone's).
    pub fn valid(&self) -> bool {
        self.address_type == AddressType::BrEdr && self.key_type <= 0x08 && self.key_type != 0x03
    }
}

/// An LE long term key: 36 bytes in Load Long Term Keys and New Long Term Key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LongTermKey {
    pub address: Address,
    pub address_type: AddressType,
    /// 0x00 unauthenticated, 0x01 authenticated (legacy pairing), 0x02/0x03 unauthenticated/
    /// authenticated from P-256 (LE Secure Connections), 0x04 debug from P-256.
    pub key_type: u8,
    /// Which side uses it: 1 when this machine starts the encryption ("Master"/"Initiator").
    pub initiator: u8,
    pub enc_size: u8,
    pub ediv: u16,
    pub rand: [u8; 8],
    pub value: [u8; 16],
}

pub const LTK_LEN: usize = 36;

impl LongTermKey {
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.address.0);
        out.push(self.address_type as u8);
        out.push(self.key_type);
        out.push(self.initiator);
        out.push(self.enc_size);
        out.extend_from_slice(&self.ediv.to_le_bytes());
        out.extend_from_slice(&self.rand);
        out.extend_from_slice(&self.value);
    }

    pub fn decode(b: &[u8]) -> Option<LongTermKey> {
        if b.len() < LTK_LEN {
            return None;
        }
        Some(LongTermKey {
            address: Address::from_wire(b),
            address_type: AddressType::from_u8(b[6])?,
            key_type: b[7],
            initiator: b[8],
            enc_size: b[9],
            ediv: u16::from_le_bytes([b[10], b[11]]),
            rand: b[12..20].try_into().ok()?,
            value: b[20..36].try_into().ok()?,
        })
    }

    /// What the kernel accepts in Load Long Term Keys: an LE address (a random one only when
    /// static, an identity), Initiator 0 or 1, a key type it knows and not a debug key, and an
    /// encryption key size the specification allows (7 to 16 bytes).
    pub fn valid(&self) -> bool {
        le_identity(self.address, self.address_type) && self.initiator <= 1 && self.key_type <= 0x03 && (7..=16).contains(&self.enc_size)
    }
}

/// An LE identity resolving key: 23 bytes in Load Identity Resolving Keys; New Identity Resolving
/// Key carries one after the random address the device used while pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Irk {
    pub address: Address,
    pub address_type: AddressType,
    pub value: [u8; 16],
}

pub const IRK_LEN: usize = 23;

impl Irk {
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.address.0);
        out.push(self.address_type as u8);
        out.extend_from_slice(&self.value);
    }

    pub fn decode(b: &[u8]) -> Option<Irk> {
        if b.len() < IRK_LEN {
            return None;
        }
        Some(Irk { address: Address::from_wire(b), address_type: AddressType::from_u8(b[6])?, value: b[7..23].try_into().ok()? })
    }

    pub fn valid(&self) -> bool {
        le_identity(self.address, self.address_type)
    }
}

/// An LE identity address: public, or random and static.
fn le_identity(a: Address, t: AddressType) -> bool {
    match t {
        AddressType::LePublic => true,
        AddressType::LeRandom => a.random() == Random::Static,
        AddressType::BrEdr => false,
    }
}

/// The most keys of each kind one Load command can carry (its parameters' length is 16 bits).
pub const MAX_LINK_KEYS: usize = (0xffff - 3) / LINK_KEY_LEN;
pub const MAX_LTKS: usize = (0xffff - 2) / LTK_LEN;
pub const MAX_IRKS: usize = (0xffff - 2) / IRK_LEN;

/// What Phai keeps of one paired device: what a person saw (its name and kind, so the paired list
/// shows it while it is away) and its keys.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    pub address: Address,
    pub name: Option<String>,
    pub class: Option<u32>,
    pub appearance: Option<u16>,
    pub link_key: Option<LinkKey>,
    /// At most one per (address type, initiator).
    pub ltks: Vec<LongTermKey>,
    pub irk: Option<Irk>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn num(s: &str) -> Option<u32> {
    match s.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// A name made safe for one line: no control characters (a device chooses its own name).
pub fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()
}

impl Record {
    pub fn new(address: Address) -> Record {
        Record { address, ..Default::default() }
    }

    /// Whether it holds any key (a record without one is not a pairing).
    pub fn has_keys(&self) -> bool {
        self.link_key.is_some() || !self.ltks.is_empty() || self.irk.is_some()
    }

    /// An LTK put in, replacing the one for the same address type and side.
    pub fn put_ltk(&mut self, k: LongTermKey) {
        self.ltks.retain(|o| (o.address_type, o.initiator) != (k.address_type, k.initiator));
        self.ltks.push(k);
    }

    /// The transports it is paired over, to unpair each: classic for a link key, the LE type for
    /// an LTK or an IRK.
    pub fn transports(&self) -> Vec<AddressType> {
        let mut v = vec![];
        if self.link_key.is_some() {
            v.push(AddressType::BrEdr);
        }
        for t in self.ltks.iter().map(|k| k.address_type).chain(self.irk.map(|k| k.address_type)) {
            if !v.contains(&t) {
                v.push(t);
            }
        }
        v
    }

    /// The file's text: `key = value` lines. Keys' bytes are hex in wire order; numbers are
    /// decimal, the class and appearance hex.
    ///
    ///   link_key = <address type> <key type> <value> <pin length>
    ///   ltk = <address type> <key type> <initiator> <key size> <ediv> <rand> <value>
    ///   irk = <address type> <value>
    pub fn to_text(&self) -> String {
        let mut s = String::from("# Phai Bluetooth: one paired device's keys (root only; phai-bluetooth)\n");
        s += &format!("address = {}\n", self.address);
        if let Some(n) = &self.name {
            s += &format!("name = {}\n", clean_name(n));
        }
        if let Some(c) = self.class {
            s += &format!("class = 0x{c:06x}\n");
        }
        if let Some(a) = self.appearance {
            s += &format!("appearance = 0x{a:04x}\n");
        }
        if let Some(k) = &self.link_key {
            s += &format!("link_key = {} {} {} {}\n", k.address_type.word(), k.key_type, hex(&k.value), k.pin_len);
        }
        for k in &self.ltks {
            s += &format!("ltk = {} {} {} {} {} {} {}\n", k.address_type.word(), k.key_type, k.initiator, k.enc_size, k.ediv, hex(&k.rand), hex(&k.value));
        }
        if let Some(k) = &self.irk {
            s += &format!("irk = {} {}\n", k.address_type.word(), hex(&k.value));
        }
        s
    }

    /// A record read back. Lines it does not know and keys that do not read are left out (a key
    /// spoiled on disk costs that device's pairing, never the others').
    pub fn from_text(address: Address, text: &str) -> Record {
        let mut r = Record::new(address);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let f: Vec<&str> = v.split_whitespace().collect();
            match k {
                "name" if !v.is_empty() => r.name = Some(clean_name(v)),
                "class" => r.class = num(v).filter(|c| *c <= 0xff_ffff),
                "appearance" => r.appearance = num(v).and_then(|a| u16::try_from(a).ok()),
                "link_key" => {
                    if let [t, kt, val, pin] = f[..] {
                        if let (Some(address_type), Ok(key_type), Some(value), Ok(pin_len)) = (AddressType::from_word(t), kt.parse(), unhex::<16>(val), pin.parse()) {
                            r.link_key = Some(LinkKey { address, address_type, key_type, value, pin_len });
                        }
                    }
                }
                "ltk" => {
                    if let [t, kt, ini, size, ediv, rand, val] = f[..] {
                        if let (Some(address_type), Ok(key_type), Ok(initiator), Ok(enc_size), Ok(ediv), Some(rand), Some(value)) =
                            (AddressType::from_word(t), kt.parse(), ini.parse(), size.parse(), ediv.parse(), unhex::<8>(rand), unhex::<16>(val))
                        {
                            r.put_ltk(LongTermKey { address, address_type, key_type, initiator, enc_size, ediv, rand, value });
                        }
                    }
                }
                "irk" => {
                    if let [t, val] = f[..] {
                        if let (Some(address_type), Some(value)) = (AddressType::from_word(t), unhex::<16>(val)) {
                            r.irk = Some(Irk { address, address_type, value });
                        }
                    }
                }
                _ => {}
            }
        }
        r
    }
}

/// What Phai remembers of an adapter: on or off when last set, and the name a person gave it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AdapterRecord {
    pub powered: Option<bool>,
    pub name: Option<String>,
}

impl AdapterRecord {
    pub fn to_text(&self) -> String {
        let mut s = String::from("# Phai Bluetooth: this adapter's settings (phai-bluetooth)\n");
        if let Some(p) = self.powered {
            s += &format!("powered = {}\n", if p { "yes" } else { "no" });
        }
        if let Some(n) = &self.name {
            s += &format!("name = {}\n", clean_name(n));
        }
        s
    }

    pub fn from_text(text: &str) -> AdapterRecord {
        let mut r = AdapterRecord::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match (k.trim(), v.trim()) {
                ("powered", "yes") => r.powered = Some(true),
                ("powered", "no") => r.powered = Some(false),
                ("name", n) if !n.is_empty() => r.name = Some(clean_name(n)),
                _ => {}
            }
        }
        r
    }
}

/// The store's files: `<root>/<adapter>/<device>` and `<root>/<adapter>/adapter.conf`.
#[derive(Debug, Clone)]
pub struct Store {
    pub root: PathBuf,
}

/// The most devices read back for one adapter: as many link keys as one Load command carries.
pub const MAX_RECORDS: usize = MAX_LTKS / 4;

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Store {
        Store { root: root.into() }
    }

    pub fn adapter_dir(&self, adapter: Address) -> PathBuf {
        self.root.join(adapter.file_name())
    }

    /// The paired devices kept for an adapter, by address. Files that are not a device's (their
    /// name not an address) or hold no key are left out; a folder that cannot be read is none.
    pub fn load(&self, adapter: Address) -> Vec<Record> {
        let mut v: Vec<Record> = std::fs::read_dir(self.adapter_dir(adapter))
            .map(|d| {
                d.flatten()
                    .filter_map(|e| {
                        let a = Address::parse(&e.file_name().into_string().ok()?)?;
                        let text = std::fs::read_to_string(e.path()).ok()?;
                        Some(Record::from_text(a, &text)).filter(Record::has_keys)
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by_key(|r| r.address);
        v.truncate(MAX_RECORDS);
        v
    }

    /// One device's record, if it has a file that reads (keys or not).
    pub fn load_one(&self, adapter: Address, device: Address) -> Option<Record> {
        let text = std::fs::read_to_string(self.adapter_dir(adapter).join(device.file_name())).ok()?;
        Some(Record::from_text(device, &text))
    }

    pub fn save(&self, adapter: Address, r: &Record) -> io::Result<()> {
        write_private(&self.root, &self.adapter_dir(adapter), &r.address.file_name(), &r.to_text())
    }

    /// Its file gone; none there already is no error.
    pub fn remove(&self, adapter: Address, device: Address) -> io::Result<()> {
        match std::fs::remove_file(self.adapter_dir(adapter).join(device.file_name())) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    pub fn load_adapter(&self, adapter: Address) -> AdapterRecord {
        AdapterRecord::from_text(&std::fs::read_to_string(self.adapter_dir(adapter).join("adapter.conf")).unwrap_or_default())
    }

    pub fn save_adapter(&self, adapter: Address, r: &AdapterRecord) -> io::Result<()> {
        write_private(&self.root, &self.adapter_dir(adapter), "adapter.conf", &r.to_text())
    }
}

/// A file written whole or not at all (a new file, then renamed over the old: a machine that
/// stops halfway keeps the old one), readable by root only, in folders only root can enter.
pub(crate) fn write_private(root: &Path, dir: &Path, name: &str, text: &str) -> io::Result<()> {
    make_private_dir(root)?;
    make_private_dir(dir)?;
    let tmp = dir.join(format!(".{name}.new"));
    let file = dir.join(name);
    {
        use std::io::Write;
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let mut f = o.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        // a file left by an older run with wider rights: made private before it holds keys
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, &file)
}

fn make_private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
