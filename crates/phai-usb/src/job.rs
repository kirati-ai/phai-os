//! The writing, done by a second run of this program that has the administrator's rights; the window never has them.
//!
//! The window gives it one word on its command line ([`Job::word`]: which image, which stick, all of who the stick is) and
//! hears how it goes over a connection of this machine to itself. The second run believes nothing it is given: phai-stick looks
//! at the image again, asks the stick again who it is, and refuses every disk that is not a USB stick.
//!
//! What if...
//! - another program connects first: it does not have the word's 32 random hexadecimal digits and is let go;
//! - the window is closed or killed: the connection ends, the second run stops, and the stick starts no machine;
//! - the second run dies, or the person says No to Windows: the window says so, it does not wait for ever;
//! - the stick's own name holds quotes or spaces (the stick wrote it): the word is hexadecimal alone.

use phai_stick::{Disk, Error, Step};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The first word of the second run's command line.
pub const FLAG: &str = "--write-the-stick";
/// No line between the two is longer.
const LINE: u64 = 2000;

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub image: PathBuf,
    pub disk: Disk,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Step(Step, u64, u64),
    /// Written and read back; whether the OS has let the stick go already.
    Done(bool),
    Stopped,
    /// The person said No when asked for the administrator.
    SaidNo,
    /// What went wrong, in words people read.
    Failed(String),
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

impl Job {
    /// One word of hexadecimal: nothing in it can be read as another argument. None: a path that is no Unicode.
    pub fn word(&self, port: u16, key: &str) -> Option<String> {
        let d = &self.disk;
        let parts = [self.image.to_str()?, &d.path, &d.name, &d.serial, &d.bytes.to_string(), &d.sector.to_string(), &port.to_string(), key];
        (!parts.iter().any(|p| p.contains('\0'))).then(|| hex(parts.join("\0").as_bytes()))
    }

    pub fn read(word: &str) -> Option<(Job, u16, String)> {
        let s = String::from_utf8(unhex(word)?).ok()?;
        let p: Vec<&str> = s.split('\0').collect();
        let [image, path, name, serial, bytes, sector, port, key] = p[..] else { return None };
        // What the disk says of itself besides is asked of it again, never taken from here.
        let disk = Disk {
            path: path.into(),
            name: name.into(),
            serial: serial.into(),
            bytes: bytes.parse().ok()?,
            sector: sector.parse().ok()?,
            usb: false,
            removable: false,
            read_only: true,
            system: true,
            volumes: vec![],
        };
        Some((Job { image: image.into(), disk }, port.parse().ok()?, key.into()))
    }
}

impl Told {
    fn line(&self) -> String {
        match self {
            Told::Step(s, at, len) => format!("{} {at} {len}", match s { Step::Checking => "check", Step::Writing => "write", Step::ReadingBack => "read" }),
            Told::Done(gone) => format!("done {}", u8::from(*gone)),
            Told::Stopped => "stopped".into(),
            Told::SaidNo => "no".into(),
            Told::Failed(why) => format!("failed {}", hex(why.as_bytes())),
        }
    }

    fn read(line: &str) -> Option<Told> {
        let p: Vec<&str> = line.trim_end().split(' ').collect();
        Some(match p[..] {
            [s @ ("check" | "write" | "read"), at, len] => {
                let step = match s { "check" => Step::Checking, "write" => Step::Writing, _ => Step::ReadingBack };
                Told::Step(step, at.parse().ok()?, len.parse().ok()?)
            }
            ["done", gone] => Told::Done(gone == "1"),
            ["stopped"] => Told::Stopped,
            ["failed", why] => Told::Failed(String::from_utf8(unhex(why)?).ok()?),
            _ => return None,
        })
    }
}

/// What went wrong, and what to do about it.
pub fn thai(e: &Error) -> String {
    match e {
        Error::Refused(_) => "ไผ่ไม่เขียนดิสก์นี้ เพราะไม่ใช่ USB แบบแท่ง หรือเขียนไม่ได้".into(),
        Error::Changed => "USB ไม่ใช่ตัวที่เลือกไว้แล้ว เลือกใหม่อีกครั้ง".into(),
        Error::InUse => "มีโปรแกรมใช้ USB นี้อยู่ ปิดไฟล์และหน้าต่างที่เปิดจาก USB แล้วลองใหม่".into(),
        Error::NotAllowed => "การเขียน USB ต้องใช้สิทธิ์ผู้ดูแลเครื่อง".into(),
        Error::TooSmall { image, disk } => format!("USB เล็กไป มีที่ {} ต้องใช้ {}", size(*disk), size(*image)),
        Error::NotPhai(_) => "ไฟล์นี้ไม่ใช่แผ่นติดตั้งของไผ่ หรือโหลดมาไม่ครบ ลองโหลดใหม่".into(),
        Error::WrongSum => "ไฟล์เปลี่ยนไประหว่างทำ หรือเสียหาย ลองโหลดใหม่".into(),
        Error::Differs(_) => "USB นี้เสีย หรือมีที่น้อยกว่าที่บอก อ่านกลับมาไม่ตรงกับที่เขียน ใช้อันอื่น".into(),
        Error::Stopped => "หยุดแล้ว".into(),
        Error::Io { doing: "reading the image", .. } => "อ่านไฟล์แผ่นติดตั้งไม่ได้ ไฟล์ถูกย้ายหรือเสียหาย".into(),
        Error::Io { .. } => "เขียนหรืออ่าน USB ไม่ได้ อาจหลุดหรือเสีย ถอดแล้วเสียบใหม่ หรือใช้อันอื่น".into(),
    }
}

/// A size as the stick's own package writes it.
pub fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 10.0 { format!("{gb:.0} GB") } else { format!("{gb:.1} GB") }
}

/// The work itself; `told` answers false to stop.
pub fn work(job: &Job, mut told: impl FnMut(Told) -> bool) -> Told {
    let made = (|| {
        let mut f = std::fs::File::open(&job.image).map_err(|e| Error::Io { doing: "reading the image", at: 0, why: e.to_string() })?;
        // Before the stick is opened: a wrong file never costs what is on it.
        phai_stick::image::look(&mut f)?;
        let mut held = phai_stick::open(&job.disk)?;
        phai_stick::make(&mut f, None, &mut held, |s, at, len| told(Told::Step(s, at, len)))?;
        #[cfg(windows)]
        return Ok(held.eject().is_ok());
        #[cfg(not(windows))]
        Ok(true)
    })();
    match made {
        Ok(gone) => Told::Done(gone),
        Err(Error::Stopped) => Told::Stopped,
        Err(e) => Told::Failed(thai(&e)),
    }
}

/// The second run: `work` done, each step told to the window that asked. Whether the window could be reached at all.
pub fn second(port: u16, key: &str, work: impl FnOnce(&mut dyn FnMut(Told) -> bool) -> Told) -> io::Result<()> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(5))?;
    s.set_nodelay(true)?;
    writeln!(s, "{key}")?;
    let stop = Arc::new(AtomicBool::new(false));
    // The window never writes: its end of the connection closed means stop.
    let (mut hears, stops) = (s.try_clone()?, stop.clone());
    std::thread::spawn(move || {
        let _ = hears.read(&mut [0u8; 1]);
        stops.store(true, SeqCst);
    });
    let last = {
        let mut tell = |t: Told| writeln!(s, "{}", t.line()).is_ok() && !stop.load(SeqCst);
        work(&mut tell)
    };
    writeln!(s, "{}", last.line())
}

/// The window's hold on the work: `stop` ends it.
#[derive(Clone, Default)]
pub struct Stop {
    asked: Arc<AtomicBool>,
    to: Arc<Mutex<Option<TcpStream>>>,
}

impl Stop {
    pub fn stop(&self) {
        self.asked.store(true, SeqCst);
        if let Some(s) = &*self.to.lock().unwrap_or_else(|e| e.into_inner()) {
            let _ = s.shutdown(Shutdown::Write);
        }
    }
}

/// How the second run is started: given its word, it answers whether that run is still alive each time it is asked.
pub type Alive = Box<dyn FnMut() -> bool>;

pub enum Start {
    Runs(Alive),
    SaidNo,
    Failed(String),
}

/// On a thread of its own: the second run started, and all it tells passed on. The last thing told is never a step.
pub fn first(job: &Job, stop: &Stop, tell: &Sender<Told>, start: impl FnOnce(&str) -> Start) {
    let last = hear(job, stop, tell, start).unwrap_or_else(|e| Told::Failed(format!("เริ่มเขียนไม่ได้: {e}")));
    let _ = tell.send(last);
}

fn hear(job: &Job, stop: &Stop, tell: &Sender<Told>, start: impl FnOnce(&str) -> Start) -> io::Result<Told> {
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    door.set_nonblocking(true)?;
    let key = hex(&random()?);
    let Some(word) = job.word(door.local_addr()?.port(), &key) else { return Ok(Told::Failed("ชื่อไฟล์นี้อ่านไม่ได้ เปลี่ยนชื่อไฟล์แล้วลองใหม่".into())) };
    let mut alive = match start(&word) {
        Start::Runs(a) => a,
        Start::SaidNo => return Ok(Told::SaidNo),
        Start::Failed(why) => return Ok(Told::Failed(why)),
    };
    let died = || Ok(Told::Failed("ตัวเขียนหยุดไปกลางคัน USB นี้ยังใช้ติดตั้งไม่ได้ ลองใหม่อีกครั้ง".into()));
    let since = Instant::now();
    let mut lines = loop {
        match door.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false)?;
                s.set_read_timeout(Some(Duration::from_secs(2)))?;
                let mut r = BufReader::new(s);
                let mut line = String::new();
                if (&mut r).take(LINE).read_line(&mut line).is_ok() && line.trim_end() == key {
                    // A stick may take long over one piece; that the second run is gone, the connection says by itself.
                    r.get_ref().set_read_timeout(None)?;
                    break r;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if !alive() || since.elapsed() > Duration::from_secs(60) {
                    return died();
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    };
    *stop.to.lock().unwrap_or_else(|e| e.into_inner()) = Some(lines.get_ref().try_clone()?);
    if stop.asked.load(SeqCst) {
        stop.stop();
    }
    loop {
        let mut line = String::new();
        match (&mut lines).take(LINE).read_line(&mut line) {
            Ok(n) if n > 0 => {}
            _ => return died(),
        }
        match Told::read(&line) {
            Some(t @ Told::Step(..)) => {
                let _ = tell.send(t);
            }
            Some(t) => return Ok(t),
            None => return died(),
        }
    }
}

/// From the kernel, as every secret of Phai's.
fn random() -> io::Result<[u8; 16]> {
    let mut b = [0u8; 16];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(alg: *mut u8, to: *mut u8, len: u32, flags: u32) -> i32;
        }
        // SAFETY: writes 16 bytes into `b`, which has them; 2 is BCRYPT_USE_SYSTEM_PREFERRED_RNG, which takes no algorithm.
        if unsafe { BCryptGenRandom(std::ptr::null_mut(), b.as_mut_ptr(), 16, 2) } != 0 {
            return Err(io::Error::other("BCryptGenRandom"));
        }
    }
    #[cfg(not(windows))]
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b)
}

/// The second run started with the administrator's rights: Windows asks the person, over `window`.
#[cfg(windows)]
pub fn as_administrator(word: &str, window: isize) -> Start {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};

    /// SHELLEXECUTEINFOW.
    #[repr(C)]
    struct Info {
        size: u32,
        mask: u32,
        window: isize,
        verb: *const u16,
        file: *const u16,
        words: *const u16,
        folder: *const u16,
        show: i32,
        inst: isize,
        list: *mut c_void,
        class: *const u16,
        key: isize,
        hot: u32,
        icon: isize,
        process: RawHandle,
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(i: *mut Info) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(h: RawHandle, ms: u32) -> u32;
    }
    const NO_CLOSE_PROCESS: u32 = 0x40;
    const NO_ASYNC: u32 = 0x100;
    const CANCELLED: i32 = 1223;

    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return Start::Failed(format!("หาโปรแกรมตัวเองไม่พบ: {e}")),
    };
    let z = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, words) = (z("runas".as_ref()), z(exe.as_os_str()), z(format!("{FLAG} {word}").as_ref()));
    let mut i = Info {
        size: std::mem::size_of::<Info>() as u32,
        mask: NO_CLOSE_PROCESS | NO_ASYNC,
        window,
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        words: words.as_ptr(),
        folder: std::ptr::null(),
        show: 0,
        inst: 0,
        list: std::ptr::null_mut(),
        class: std::ptr::null(),
        key: 0,
        hot: 0,
        icon: 0,
        process: std::ptr::null_mut(),
    };
    // SAFETY: the structure as shellapi.h lays it out, its own size said; the three words end with a NUL and live past the call.
    if unsafe { ShellExecuteExW(&mut i) } == 0 {
        let e = io::Error::last_os_error();
        return if e.raw_os_error() == Some(CANCELLED) { Start::SaidNo } else { Start::Failed(format!("Windows เปิดตัวเขียนไม่ได้: {e}")) };
    }
    if i.process.is_null() {
        return Start::Failed("Windows เปิดตัวเขียนไม่ได้".into());
    }
    // SAFETY: NO_CLOSE_PROCESS made the handle this program's, to close once.
    let h = unsafe { OwnedHandle::from_raw_handle(i.process) };
    // SAFETY: the handle is open as long as the closure holds it.
    Start::Runs(Box::new(move || unsafe { WaitForSingleObject(h.as_raw_handle(), 0) } != 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn job() -> Job {
        let disk = Disk { path: r"\\.\PhysicalDrive1".into(), name: "San\"Disk --to x".into(), serial: "04 01".into(), bytes: 62_000_000_000, sector: 512, usb: true, removable: true, read_only: false, system: false, volumes: vec!["E:\\".into()] };
        Job { image: r"C:\ดาวน์โหลด\ไผ่ 1.iso".into(), disk }
    }

    #[test]
    fn the_word_says_all_and_holds_no_quotes() {
        let w = job().word(4242, "ab").unwrap();
        assert!(w.bytes().all(|b| b.is_ascii_hexdigit()));
        let (j, port, key) = Job::read(&w).unwrap();
        assert_eq!((j.image, port, key.as_str()), (job().image, 4242, "ab"));
        assert!(phai_stick::same(&job().disk, &j.disk));
        assert!(phai_stick::refuse(&j.disk).is_some(), "what a stick may be is asked of the stick, not of the word");
        for bad in ["", "zz", "abc", "é0", &w[..w.len() / 2]] {
            assert!(Job::read(bad).is_none(), "{bad}");
        }
    }

    /// A second run in this program, by the same wire.
    fn run(stop: &Stop, work: impl FnOnce(&mut dyn FnMut(Told) -> bool) -> Told + Send + 'static) -> Vec<Told> {
        let (tx, rx) = channel();
        first(&job(), stop, &tx, |w| {
            let (_, port, key) = Job::read(w).unwrap();
            // Another program, there first with a word of its own.
            let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).and_then(|mut s| s.write_all(b"done 1\n"));
            let t = std::thread::spawn(move || second(port, &key, work));
            Start::Runs(Box::new(move || !t.is_finished()))
        });
        drop(tx);
        rx.iter().collect()
    }

    #[test]
    fn each_step_is_heard_and_a_stranger_is_not() {
        let got = run(&Stop::default(), |tell| {
            assert!(tell(Told::Step(Step::Writing, 1, 2)) && tell(Told::Step(Step::ReadingBack, 2, 2)));
            Told::Done(true)
        });
        assert_eq!(got, [Told::Step(Step::Writing, 1, 2), Told::Step(Step::ReadingBack, 2, 2), Told::Done(true)]);
        assert_eq!(run(&Stop::default(), |_| Told::Failed("USB หลุด".into())), [Told::Failed("USB หลุด".into())]);
    }

    #[test]
    fn stop_reaches_the_second_run() {
        let stop = Stop::default();
        stop.stop(); // asked before it has even connected
        let got = run(&stop, |tell| {
            for _ in 0..1000 {
                if !tell(Told::Step(Step::Writing, 0, 1)) {
                    return Told::Stopped;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Told::Done(true)
        });
        assert_eq!(got.last(), Some(&Told::Stopped));
    }

    #[test]
    fn a_second_run_that_dies_or_is_refused_is_told() {
        let (tx, rx) = channel();
        first(&job(), &Stop::default(), &tx, |_| Start::Runs(Box::new(|| false)));
        first(&job(), &Stop::default(), &tx, |_| Start::SaidNo);
        // It connects, and is gone.
        first(&job(), &Stop::default(), &tx, |w| {
            let (_, port, key) = Job::read(w).unwrap();
            let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            writeln!(s, "{key}\nwrite 1 2").unwrap();
            Start::Runs(Box::new(|| true))
        });
        drop(tx);
        let got: Vec<_> = rx.iter().collect();
        assert!(matches!(&got[..], [Told::Failed(_), Told::SaidNo, Told::Step(..), Told::Failed(_)]), "{got:?}");
    }
}
