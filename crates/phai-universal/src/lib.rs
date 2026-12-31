//! ป่าไผ่ · Phai Universal, what works below its window (blueprint 2.9): programs of other families found in the family's own signed lists, installed for the
//! person alone (no root, nothing outside their home), opened in a room of their own (phai-bundle, phai-box), brought up to date, taken away whole.
//!
//! The parts, so that each may be changed without the others: `family` (which families, as data), `lists` (their signed lists brought and read),
//! `catalogue` (programs as a person looks for them), `entry` (a program's name, picture and command line), `programs` (install, open, update, remove),
//! `rescue` (what was saved where the person does not look, brought to their documents).
//! The window (its form from Phai Studio) and the command only ask these.
//!
//! Where things are, all in the person's home: `~/.local/share/phai-universal/` (`programs/NAME.json`, `boxes/NAME`, `pool`, `packages`, `icons`), the entries the desktop
//! shows in `~/.local/share/applications/phai-universal.NAME.N.desktop`, each program's own home in `~/.local/share/phai-boxes/NAME`, lists in `~/.cache/phai-universal/`.

#![forbid(unsafe_code)]

pub mod catalogue;
pub mod entry;
pub mod family;
pub mod lend;
pub mod lists;
pub mod programs;
pub mod rescue;
pub mod tried;

use phai_bundle::BundleError;
use phai_update::web;
use std::path::{Path, PathBuf};

/// Why it was not done.
#[derive(Debug)]
pub enum Trouble {
    Web(web::Trouble),
    Package(String, BundleError),
    /// Nobody gives these.
    Lacks(Vec<String>),
    /// Bytes needed, and free.
    Room(u64, u64),
    /// For another kind of machine.
    Machine(String),
    Unknown(String),
    /// No program a person opens is in it.
    NoProgram(String),
    /// It is open now: it is neither taken off nor replaced under its windows, where what is not saved yet would be lost.
    Open(String),
    /// Another install or removal is going on.
    Busy,
    /// The lists have never been brought.
    NoLists,
    Disk(String),
    Stopped,
}

impl From<web::Trouble> for Trouble {
    fn from(t: web::Trouble) -> Trouble {
        match t {
            web::Trouble::Stopped => Trouble::Stopped,
            web::Trouble::Disk(m) => Trouble::Disk(m),
            t => Trouble::Web(t),
        }
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Web(web::Trouble::Nothing(m)) => write!(f, "not there: {m}"),
            Trouble::Web(t) => write!(f, "{t}"),
            Trouble::Package(n, e) => write!(f, "{n}: {e}"),
            Trouble::Lacks(l) => write!(f, "needs what is not to be had: {}", l.join(", ")),
            Trouble::Room(need, free) => write!(f, "needs {} MiB, {} MiB free", need >> 20, free >> 20),
            Trouble::Machine(a) => write!(f, "made for another kind of machine ({a})"),
            Trouble::Unknown(n) => write!(f, "{n}: no such program"),
            Trouble::NoProgram(n) => write!(f, "{n}: no program to open in it"),
            Trouble::Open(n) => write!(f, "{n} is open: close it first"),
            Trouble::Busy => write!(f, "another program is being installed or removed"),
            Trouble::NoLists => write!(f, "no list of programs yet: phai-universal refresh"),
            Trouble::Disk(m) => write!(f, "{m}"),
            Trouble::Stopped => write!(f, "stopped"),
        }
    }
}

impl Trouble {
    /// For the person.
    pub fn thai(&self) -> String {
        match self {
            Trouble::Web(web::Trouble::Offline(_)) => "ต่ออินเทอร์เน็ตไม่ได้ ตรวจสายแลนหรือ Wi-Fi แล้วกดใหม่".into(),
            Trouble::Web(web::Trouble::Forged(_)) => "ไฟล์ที่ได้มาไม่ตรงกับลายเซ็นของผู้ทำ จึงไม่ติดตั้ง".into(),
            Trouble::Web(t) => format!("แหล่งโปรแกรมไม่มีไฟล์นี้ให้แล้ว กด “โหลดรายชื่อใหม่” แล้วลองอีกครั้ง ({t})"),
            Trouble::Package(_, BundleError::Io(e)) => format!("เขียนลงดิสก์ไม่ได้ ({e})"),
            Trouble::Package(n, BundleError::NotYet(k)) => format!("ยังติดตั้งไฟล์แบบ {k} ไม่ได้ ({n})"),
            Trouble::Package(n, e) => format!("ไฟล์โปรแกรมใช้ไม่ได้ ({n}: {e})"),
            Trouble::Lacks(l) => format!("โปรแกรมนี้ต้องใช้ของที่แหล่งโปรแกรมไม่มี: {}", l.join(", ")),
            Trouble::Room(need, free) => format!("พื้นที่ไม่พอ ต้องใช้ {} เหลืออยู่ {}", size(*need), size(*free)),
            Trouble::Machine(a) => format!("โปรแกรมนี้ทำมาสำหรับเครื่องแบบอื่น ({a})"),
            Trouble::Unknown(n) => format!("ไม่มีโปรแกรมชื่อ {n}"),
            Trouble::NoProgram(n) => format!("ใน {n} ไม่มีโปรแกรมให้เปิด"),
            Trouble::Open(n) => format!("{n} เปิดอยู่ บันทึกงานและปิดก่อน แล้วลองอีกครั้ง"),
            Trouble::Busy => "กำลังติดตั้งหรือถอนอีกโปรแกรมอยู่ รอให้เสร็จก่อน".into(),
            Trouble::NoLists => "ยังไม่มีรายชื่อโปรแกรม ต่ออินเทอร์เน็ตแล้วกด “โหลดรายชื่อใหม่”".into(),
            Trouble::Disk(m) => format!("เขียนลงดิสก์ไม่ได้ ({m})"),
            Trouble::Stopped => "หยุดแล้ว ครั้งหน้าโหลดต่อจากเดิม".into(),
        }
    }
}

/// Bytes as a person reads them.
pub fn size(b: u64) -> String {
    let (kib, mib) = (b as f64 / 1024.0, b as f64 / 1_048_576.0);
    match b {
        0..1_048_576 => format!("{kib:.0} KB"),
        1_048_576..104_857_600 => format!("{mib:.1} MB"),
        104_857_600..1_073_741_824 => format!("{mib:.0} MB"),
        _ => format!("{:.1} GB", mib / 1024.0),
    }
}

/// What is being done now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Work {
    /// A family's list: which place, bytes there, of how many (0: not known yet).
    List(&'static str, u64, u64),
    /// The lists being read, and what a program needs chosen.
    Choosing,
    /// Bytes brought of all, and what is coming.
    Bringing(u64, u64, String),
    /// Packages laid down of all, and which.
    Placing(usize, usize, String),
    Finishing,
}

impl Work {
    pub fn thai(&self) -> String {
        match self {
            Work::List(n, _, 0) => format!("กำลังตรวจลายเซ็นของรายชื่อโปรแกรม ({n})"),
            Work::List(n, a, b) => format!("กำลังโหลดรายชื่อโปรแกรม ({n}) {} จาก {}", size(*a), size(*b)),
            Work::Choosing => "กำลังดูว่าโปรแกรมนี้ต้องใช้อะไรบ้าง".into(),
            Work::Bringing(a, b, n) => format!("กำลังโหลด {n} · {} จาก {}", size(*a), size(*b)),
            Work::Placing(a, b, n) => format!("กำลังติดตั้ง {n} · {a} จาก {b} ส่วน"),
            Work::Finishing => "กำลังใส่ไอคอนและเก็บกวาด".into(),
        }
    }
    /// 0 to 1000, of the whole.
    pub fn part(&self) -> u32 {
        let of = |a: u64, b: u64| a.saturating_mul(1000).checked_div(b).unwrap_or(0).min(1000) as u32;
        match self {
            Work::List(_, a, b) => of(*a, *b),
            Work::Choosing => 0,
            Work::Bringing(a, b, _) => of(*a, *b) * 7 / 10,
            Work::Placing(a, b, _) => 700 + of(*a as u64, *b as u64) * 28 / 100,
            Work::Finishing => 990,
        }
    }
}

/// Where this person's things are.
#[derive(Debug, Clone)]
pub struct Home {
    pub home: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    /// The language the person reads: "th".
    pub lang: String,
}

impl Home {
    /// Where it is written down which of the person's files a program is lent (`lend`).
    pub fn lent(&self, name: &str) -> PathBuf {
        self.data.join("lent").join(name)
    }

    pub fn at(home: &Path) -> Home {
        Home { home: home.into(), data: home.join(".local/share/phai-universal"), cache: home.join(".cache/phai-universal"), lang: "th".into() }
    }
    /// The person's who runs this. Root's is nobody's: a stranger's program is a person's, never the machine's.
    pub fn mine() -> Result<Home, Trouble> {
        let h = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()).ok_or_else(|| Trouble::Disk("HOME is not set".into()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0) {
                return Err(Trouble::Disk("not as root: a program from elsewhere is a person's".into()));
            }
        }
        // Thai where the desktop says none
        let said = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|v| !v.is_empty())).unwrap_or_default();
        let lang = said.split(['_', '.', '@']).next().filter(|l| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase())).unwrap_or("th").to_owned();
        Ok(Home { lang, ..Home::at(&h) })
    }
    pub fn programs(&self) -> PathBuf {
        self.data.join("programs")
    }
    pub fn boxes(&self) -> PathBuf {
        self.data.join("boxes")
    }
    pub fn pool(&self) -> PathBuf {
        self.data.join("pool")
    }
    pub fn packages(&self) -> PathBuf {
        self.data.join("packages")
    }
    pub fn icons(&self) -> PathBuf {
        self.data.join("icons")
    }
    pub fn entries(&self) -> PathBuf {
        self.home.join(".local/share/applications")
    }
}

pub(crate) fn disk(p: &Path) -> impl Fn(std::io::Error) -> Trouble {
    let p = p.display().to_string();
    move |e| Trouble::Disk(format!("{p}: {e}"))
}

pub(crate) fn folder(p: &Path) -> Result<(), Trouble> {
    std::fs::create_dir_all(p).map_err(disk(p))
}

/// A file made new, whole on the disk, then given its name.
pub(crate) fn fresh(p: &Path, b: &[u8]) -> Result<(), Trouble> {
    use std::io::Write;
    let new = PathBuf::from(format!("{}.new", p.display()));
    let go = || {
        let mut f = std::fs::File::create(&new)?;
        f.write_all(b)?;
        f.sync_all()?;
        std::fs::rename(&new, p)
    };
    go().map_err(disk(p))
}
