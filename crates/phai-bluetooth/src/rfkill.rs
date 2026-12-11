//! rfkill: the kernel's switch that keeps radios quiet (Documentation/driver-api/rfkill.rst and
//! Documentation/ABI/stable/sysfs-class-rfkill). Each switch is /sys/class/rfkill/rfkillN with its
//! `type` ("bluetooth"), `name` (an adapter's own is named as the adapter, "hci0"; a laptop's is
//! named by its maker's driver), `soft` (blocked by software: airplane mode, a program; can be
//! undone here) and `hard` (blocked by a switch or a key on the machine: only a person's hand
//! undoes it).

use std::io;
use std::path::{Path, PathBuf};

/// One Bluetooth switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch {
    /// Its folder, "rfkill0".
    pub id: String,
    pub name: String,
    pub soft: bool,
    pub hard: bool,
}

/// How an adapter stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    No,
    /// By software; turning Bluetooth on undoes it.
    Soft,
    /// By a switch or a key on the machine.
    Hard,
}

impl Blocked {
    pub fn english(self) -> &'static str {
        match self {
            Blocked::No => "not blocked",
            Blocked::Soft => "blocked by software (airplane mode); turning Bluetooth on unblocks it",
            Blocked::Hard => "blocked by a switch or key on the machine; turn that switch on",
        }
    }

    pub fn thai(self) -> &'static str {
        match self {
            Blocked::No => "ไม่ถูกปิดกั้น",
            Blocked::Soft => "บลูทูธถูกปิดด้วยโหมดเครื่องบินหรือโปรแกรม เปิดบลูทูธแล้วจะปลดให้เอง",
            Blocked::Hard => "บลูทูธถูกปิดด้วยสวิตช์หรือปุ่มบนเครื่อง ให้เปิดสวิตช์นั้นก่อน",
        }
    }
}

fn read_trim(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// The Bluetooth switches under a sysfs root ("/sys"), in order of their number. A switch's
/// `soft` and `hard` are read; a kernel that has only `state` (0 soft-blocked, 1 on, 2
/// hard-blocked) is read from that.
pub fn read(sys: &Path) -> Vec<Switch> {
    let dir = sys.join("class/rfkill");
    let mut v: Vec<Switch> = std::fs::read_dir(&dir)
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if read_trim(&p.join("type"))? != "bluetooth" {
                        return None;
                    }
                    let flag = |f: &str| read_trim(&p.join(f)).map(|s| s == "1");
                    let state = read_trim(&p.join("state"));
                    let soft = flag("soft").unwrap_or(state.as_deref() == Some("0"));
                    let hard = flag("hard").unwrap_or(state.as_deref() == Some("2"));
                    Some(Switch { id: e.file_name().to_string_lossy().into_owned(), name: read_trim(&p.join("name")).unwrap_or_default(), soft, hard })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|s| (s.id.len(), s.id.clone()));
    v
}

/// The switches that hold an adapter back: its own ("hci<index>") and the machine's (a name not an
/// adapter's: "tpacpi_bluetooth_sw", "asus-bluetooth"). Another adapter's own are not.
pub fn for_adapter(all: &[Switch], index: u16) -> Vec<Switch> {
    let own = format!("hci{index}");
    all.iter().filter(|s| s.name == own || !is_adapter_name(&s.name)).cloned().collect()
}

fn is_adapter_name(n: &str) -> bool {
    n.strip_prefix("hci").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

/// The worst of the switches: hard over soft over none.
pub fn state(sw: &[Switch]) -> Blocked {
    if sw.iter().any(|s| s.hard) {
        Blocked::Hard
    } else if sw.iter().any(|s| s.soft) {
        Blocked::Soft
    } else {
        Blocked::No
    }
}

/// rfkill's event for /dev/rfkill (struct rfkill_event, its first 8 bytes): every Bluetooth switch
/// (RFKILL_TYPE_BLUETOOTH 2) changed (RFKILL_OP_CHANGE_ALL 3) to `soft`.
pub fn change_all_event(soft: bool) -> [u8; 8] {
    [0, 0, 0, 0, 2, 3, soft as u8, 0]
}

/// Each soft-blocked switch unblocked by writing 0 to its `soft`; if that is refused, one
/// CHANGE_ALL written to `dev` (/dev/rfkill) instead. Hard blocks are not touched (they cannot
/// be). Ok(n): how many were soft-blocked.
pub fn unblock(sys: &Path, dev: Option<&Path>, sw: &[Switch]) -> io::Result<usize> {
    let soft: Vec<&Switch> = sw.iter().filter(|s| s.soft).collect();
    let mut failed = None;
    for s in &soft {
        let p: PathBuf = sys.join("class/rfkill").join(&s.id).join("soft");
        if let Err(e) = std::fs::write(&p, "0") {
            failed = Some(e);
        }
    }
    if let Some(e) = failed {
        match dev {
            Some(d) => std::fs::OpenOptions::new().write(true).open(d).and_then(|mut f| io::Write::write_all(&mut f, &change_all_event(false)))?,
            None => return Err(e),
        }
    }
    Ok(soft.len())
}
