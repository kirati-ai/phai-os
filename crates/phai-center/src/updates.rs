//! The page อัปเดต: looks on Phai's website and the flash drives when a person asks (never by itself), says what
//! is new, brings the update and hands it to the machine's updater (`phai-update serve`, docs/update-format.md 8).
//! The waits run on a thread of their own, each saying what it is doing.

use phai_update::releases::{Release, Releases};
use phai_update::web::{Site, Trouble};
use phai_update::{compare_versions, Doing, News};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// One update file found on a flash drive or in Downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub file: PathBuf,
    /// What it is when it reads and its signature is good; why not otherwise.
    pub read: Result<About, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    pub product: String,
    pub version: String,
    /// The lowest version it starts from.
    pub from: Option<String>,
    pub made: String,
    pub size: u64,
    pub news: News,
}

/// What may be installed, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub made: String,
    pub size: u64,
    /// Each version new to this machine, newest first, with what is new in it.
    pub news: Vec<(String, News)>,
    pub at: At,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    File(PathBuf),
    Web(Site, Release),
}

/// What is going on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Work {
    Idle,
    Looking,
    Fetching(u64, u64),
    Installing(Option<Doing>),
}

/// What the thread says.
#[derive(Debug)]
pub enum Said {
    Looked(Vec<Found>, Result<(Site, Releases), Trouble>),
    Now(Work),
    /// The version installed, or why not (Thai).
    Ended(Result<String, String>),
}

/// The newest of what was found for a machine of `product` at `now`; a file at hand before the website's when
/// both have the same version.
pub fn offer(found: &[Found], web: Option<&(Site, Releases)>, product: &str, now: &str) -> Option<Offer> {
    let newer = |v: &str, from: &Option<String>| compare_versions(v, now).is_gt() && from.as_deref().is_none_or(|f| compare_versions(now, f).is_ge());
    let file = found
        .iter()
        .filter_map(|f| f.read.as_ref().ok().filter(|a| a.product == product && newer(&a.version, &a.from)).map(|a| (f, a)))
        .max_by(|a, b| compare_versions(&a.1.version, &b.1.version))
        .map(|(f, a)| Offer { version: a.version.clone(), made: a.made.clone(), size: a.size, news: vec![(a.version.clone(), a.news.clone())], at: At::File(f.file.clone()) });
    let web = web.and_then(|(site, list)| {
        let r = list.newest(product, now)?;
        Some(Offer { version: r.version.clone(), made: r.made.clone(), size: r.size, news: list.since(r, now).into_iter().map(|x| (x.version.clone(), x.news.clone())).collect(), at: At::Web(site.clone(), r.clone()) })
    });
    match (file, web) {
        (Some(f), Some(w)) if compare_versions(&w.version, &f.version).is_gt() => Some(w),
        (f, w) => f.or(w),
    }
}

/// Why the website gave nothing, for the person.
pub fn trouble(t: &Trouble) -> String {
    match t {
        Trouble::Offline(_) => "ต่อเว็บอัปเดตไม่ได้ ตรวจสายแลนหรือ Wi-Fi แล้วกดใหม่".into(),
        Trouble::Nothing(_) => "เว็บอัปเดตยังไม่มีรุ่นให้ติดตั้ง".into(),
        Trouble::Forged(_) => "ข้อมูลจากเว็บไม่ผ่านการตรวจลายเซ็นของไผ่ จึงไม่ใช้".into(),
        Trouble::Disk(m) => format!("เก็บไฟล์อัปเดตไม่ได้: {m}"),
        Trouble::Stopped => "หยุดแล้ว ครั้งหน้าโหลดต่อจากเดิม".into(),
    }
}

/// `2026-12-19T09:00:00Z` as `19 ธ.ค. 2569` (the day in Thailand); empty when it is not a time.
pub fn day(made: &str) -> String {
    let n = |r: std::ops::Range<usize>| made.get(r).and_then(|s| s.parse::<u32>().ok());
    let (Some(mut y), Some(mut m), Some(mut d)) = (n(0..4), n(5..7), n(8..10)) else { return String::new() };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return String::new();
    }
    if n(11..13).is_some_and(|h| h >= 17) {
        let last = match m {
            4 | 6 | 9 | 11 => 30,
            2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
            2 => 28,
            _ => 31,
        };
        d += 1;
        if d > last {
            (d, m) = (1, m + 1);
        }
        if m > 12 {
            (m, y) = (1, y + 1);
        }
    }
    const MONTHS: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];
    format!("{d} {} {}", MONTHS[m as usize - 1], y + 543)
}

/// The thread's end in the window: what it says, and the word that stops it.
pub struct Job {
    pub said: Receiver<Said>,
    pub stop: Arc<AtomicBool>,
}

fn start(work: impl FnOnce(&Sender<Said>, &AtomicBool) + Send + 'static) -> Job {
    let (tx, said) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    std::thread::spawn(move || work(&tx, &s));
    Job { said, stop }
}

/// Looks at `dirs` and the website.
pub fn look_for(dirs: Vec<PathBuf>, keys: Vec<[u8; 32]>) -> Job {
    start(move |tx, _| {
        let found = look(&dirs, &keys);
        let web = Site::of_machine().ok_or_else(|| Trouble::Nothing(phai_update::web::CONF.into())).and_then(|s| s.releases(&keys).map(|l| (s, l)));
        let _ = tx.send(Said::Looked(found, web));
    })
}

/// Brings the offer when it is on the website, then has it installed.
pub fn install(o: Offer) -> Job {
    start(move |tx, stop| {
        let _ = tx.send(Said::Ended(bring(&o, tx, stop).and_then(|f| hand_over(&f, tx))));
    })
}

/// Where the website's update is kept: the person's own cache, gone on from when it was stopped.
fn cache() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()).ok_or("ไม่พบโฟลเดอร์ของผู้ใช้")?;
    Ok(home.join(".cache/phai-update"))
}

fn bring(o: &Offer, tx: &Sender<Said>, stop: &AtomicBool) -> Result<PathBuf, String> {
    match &o.at {
        At::File(f) => Ok(f.clone()),
        At::Web(site, r) => site.fetch(r, &cache()?, &|a, b| drop(tx.send(Said::Now(Work::Fetching(a, b)))), stop).map_err(|t| trouble(&t)),
    }
}

#[cfg(unix)]
fn hand_over(f: &std::path::Path, tx: &Sender<Said>) -> Result<String, String> {
    let _ = tx.send(Said::Now(Work::Installing(None)));
    let data = std::fs::read(f).map_err(|e| format!("อ่านไฟล์อัปเดตไม่ได้: {e}"))?;
    let v = phai_update::service::ask(&data, &|d| drop(tx.send(Said::Now(Work::Installing(Some(d))))));
    if v.is_ok() && cache().is_ok_and(|c| f.starts_with(c)) {
        // installed: the copy brought from the website is not needed again
        let _ = std::fs::remove_file(f);
    }
    v.map_err(|e| refusal(&e))
}

#[cfg(not(unix))]
fn hand_over(_: &std::path::Path, _: &Sender<Said>) -> Result<String, String> {
    Err(refusal("not here"))
}

/// The updater's words (English, for the log) as a person reads them.
pub fn refusal(e: &str) -> String {
    let th = if e.contains("administrators") {
        "บัญชีนี้ติดตั้งอัปเดตไม่ได้ ให้เจ้าของเครื่องเข้าระบบแล้วติดตั้ง"
    } else if e.starts_with("busy") {
        "กำลังติดตั้งอัปเดตอยู่แล้ว รอให้เสร็จก่อน"
    } else if e.contains("backup before updating failed") {
        "สำรองข้อมูลก่อนอัปเดตไม่สำเร็จ จึงยังไม่ได้เปลี่ยนอะไร"
    } else if e.starts_with(phai_update_socket()) {
        "ตัวติดตั้งอัปเดตไม่ได้ทำงาน ลองเริ่มเครื่องใหม่"
    } else {
        "ติดตั้งไม่สำเร็จ"
    };
    format!("{th} ({e})")
}

fn phai_update_socket() -> &'static str {
    "/run/phai-update.sock"
}

/// The `.phu` files in `dirs`, each read with the trusted `keys`.
pub fn look(dirs: &[PathBuf], keys: &[[u8; 32]]) -> Vec<Found> {
    let mut out = Vec::new();
    for d in dirs {
        let Ok(entries) = std::fs::read_dir(d) else { continue };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("phu"))).collect();
        files.sort();
        for f in files.into_iter().take(50) {
            let big = std::fs::metadata(&f).is_ok_and(|m| m.len() > phai_update::MAX_FILE);
            let read = if big { Err("too big".to_string()) } else { std::fs::read(&f).map_err(|e| e.to_string()) };
            let read = read.and_then(|b| {
                let m = phai_update::read(&b, keys).map_err(|e| e.to_string())?.manifest;
                Ok(About { product: m.product, version: m.version, from: m.from, made: m.made, size: b.len() as u64, news: m.news })
            });
            out.push(Found { file: f, read });
        }
    }
    out
}

/// Asks the thread to stop (a download; an install goes on to its end).
pub fn stop(j: &Job) {
    j.stop.store(true, Ordering::Relaxed);
}
