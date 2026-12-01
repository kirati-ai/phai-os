//! `phai`: the command on a Phai machine.
//!
//! Its words are English by default, because the Linux text console cannot draw Thai (Phai
//! Suite learned this). `--th` gives Thai, for a terminal that can draw it (SSH from a desktop).
//!
//! `phai status` asks `phaid` through its socket (docs/ipc.md). Where `phaid` cannot be asked (it
//! is not running, or the user is not root and may not open the socket) the files are read here
//! instead, and the last line says so.

use phai_ipc::status::{self, Daemon};
use phai_sys::{duration_en, duration_th, Machine};
use std::process::ExitCode;

const USAGE: &str = "\
phai - Phai Server

Usage:
  phai status [--th]   what this machine is doing now
  phai status --json   the same, as JSON (docs/ipc.md, status)
  phai backup [--to DIR]
                       back up this machine's settings and files (etc, root, home, srv,
                       var/lib/phai) into one file in DIR (/var/backups/phai)
  phai restore FILE [--to DIR] [--root DIR]
                       check FILE, back up the machine as it is now into DIR (FILE's
                       folder), then put FILE's files back under DIR of --root (/)
  phai restore FILE --check
                       only check FILE (docs/backup-format.md); nothing is written
  phai ask COMMAND     send one command to phaid and print its reply (for checking phaid)
  phai --version
  phai --help
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let thai = args.iter().any(|a| a == "--th");
    let json = args.iter().any(|a| a == "--json");
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--th" && *a != "--json").collect();
    match words.as_slice() {
        [] | ["--help"] | ["-h"] | ["help"] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        ["--version"] | ["-V"] => {
            println!("phai {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["status"] => status(thai, json),
        ["ask", cmd] => ask(cmd),
        ["backup", rest @ ..] => match options(rest, &["--to"], &[]) {
            Ok((free, args)) if free.is_empty() => job("backup", args, thai, json),
            Ok(_) => usage_error("phai backup takes no file; use --to DIR"),
            Err(e) => usage_error(&e),
        },
        ["restore", rest @ ..] => match options(rest, &["--to", "--root"], &["--check"]) {
            Ok((free, mut args)) if free.len() == 1 => {
                args.push(("file".to_string(), phai_json::Value::from(absolute(free[0]).as_str())));
                job("restore", args, thai, json)
            }
            Ok(_) => usage_error("phai restore needs exactly one backup FILE"),
            Err(e) => usage_error(&e),
        },
        [other, ..] => {
            eprintln!("phai: unknown command {other:?}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn usage_error(why: &str) -> ExitCode {
    eprintln!("phai: {why}\n\n{USAGE}");
    ExitCode::from(2)
}

/// A path as phaid must get it: phaid's working folder is not this one.
fn absolute(p: &str) -> String {
    match std::env::current_dir() {
        Ok(d) if !p.starts_with('/') => d.join(p).to_string_lossy().into_owned(),
        _ => p.to_string(),
    }
}

/// Splits `words` into free words and phaid's arguments: `--x VALUE` for each of `valued`
/// (sent as "x"), `--y` alone for each of `flags` (sent as true).
fn options<'a>(words: &[&'a str], valued: &[&str], flags: &[&str]) -> Result<(Vec<&'a str>, Vec<(String, phai_json::Value)>), String> {
    let mut free = vec![];
    let mut args = vec![];
    let mut it = words.iter();
    while let Some(w) = it.next() {
        if valued.contains(w) {
            let v = it.next().ok_or_else(|| format!("{w} needs a value"))?;
            args.push((w[2..].to_string(), phai_json::Value::from(absolute(v).as_str())));
        } else if flags.contains(w) {
            args.push((w[2..].to_string(), phai_json::Value::Bool(true)));
        } else if w.starts_with("--") {
            return Err(format!("unknown option {w}"));
        } else {
            free.push(*w);
        }
    }
    Ok((free, args))
}

#[cfg_attr(not(unix), allow(dead_code))]
fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1u64 << 20) as f64)
}

/// `phai backup` and `phai restore`: phaid does the work (it is root's); this prints the result.
#[cfg(unix)]
fn job(cmd: &str, args: Vec<(String, phai_json::Value)>, thai: bool, json: bool) -> ExitCode {
    use phai_json::Value;
    if !json {
        let checking = args.iter().any(|(n, _)| n == "check");
        let doing = match (cmd, checking, thai) {
            ("backup", _, false) => "Backing up",
            ("backup", _, true) => "กำลังสำรองข้อมูล",
            (_, true, false) => "Checking",
            (_, true, true) => "กำลังตรวจไฟล์สำรอง",
            (_, false, false) => "Checking, backing up what is there now, then restoring",
            (_, false, true) => "กำลังตรวจ สำรองของที่มีอยู่ตอนนี้ก่อน แล้วจึงกู้คืน",
        };
        eprintln!("{doing}...");
    }
    let v = match phai_ipc::call_with(cmd, args, None) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("phai: {e}");
            return ExitCode::FAILURE;
        }
    };
    if json {
        println!("{}", v.to_json());
        return ExitCode::SUCCESS;
    }
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let secs = format!("{:.1}", n(&v, "ms") as f64 / 1000.0);
    let print_backup = |b: &Value, label: &str| {
        if thai {
            println!("{label}  {}", s(b, "file"));
            println!("ไฟล์        {} ไฟล์ ({}) โฟลเดอร์ {} ลิงก์ {}; ไฟล์สำรอง {}", n(b, "files"), mib(n(b, "bytes")), n(b, "dirs"), n(b, "links"), mib(n(b, "size")));
        } else {
            println!("{label}  {}", s(b, "file"));
            println!("Files     {} ({}), {} folders, {} links; the backup is {}", n(b, "files"), mib(n(b, "bytes")), n(b, "dirs"), n(b, "links"), mib(n(b, "size")));
        }
        let none = vec![];
        let skipped = b.get("skipped").and_then(Value::as_array).unwrap_or(&none);
        for x in skipped {
            let (p, w) = (s(x, "path"), s(x, "why"));
            if thai {
                println!("ไม่ได้สำรอง  {p} ({w})");
            } else {
                println!("Skipped   {p} ({w})");
            }
        }
        for c in b.get("changed").and_then(Value::as_array).unwrap_or(&none) {
            let c = c.as_str().unwrap_or("");
            if thai {
                println!("เปลี่ยนระหว่างสำรอง  {c}");
            } else {
                println!("Changed   {c} (shorter while being read; the rest is zeros)");
            }
        }
    };
    if cmd == "backup" {
        print_backup(&v, if thai { "ไฟล์สำรอง  " } else { "Backup  " });
        println!("{}", if thai { format!("ใช้เวลา      {secs} วินาที") } else { format!("Took      {secs} s") });
    } else if v.get("before").is_none() {
        if thai {
            println!("ตรวจแล้วถูกต้อง  {} (สำรองเมื่อ {} จากเครื่อง {})", s(&v, "file"), s(&v, "made"), s(&v, "host"));
            println!("ไฟล์        {} ไฟล์ ({}) โฟลเดอร์ {} ลิงก์ {}", n(&v, "files"), mib(n(&v, "bytes")), n(&v, "dirs"), n(&v, "links"));
        } else {
            println!("Good      {} (made {} on {})", s(&v, "file"), s(&v, "made"), s(&v, "host"));
            println!("Files     {} ({}), {} folders, {} links; every sha256 matches", n(&v, "files"), mib(n(&v, "bytes")), n(&v, "dirs"), n(&v, "links"));
        }
    } else {
        let before = v.get("before").cloned().unwrap_or(Value::Null);
        print_backup(&before, if thai { "สำรองก่อนกู้" } else { "Before  " });
        if thai {
            println!("กู้คืนแล้ว   {} ไฟล์ ({}) โฟลเดอร์ {} ลิงก์ {} จาก {} ใน {secs} วินาที", n(&v, "files"), mib(n(&v, "bytes")), n(&v, "dirs"), n(&v, "links"), s(&v, "file"));
        } else {
            println!("Restored  {} files ({}), {} folders, {} links from {} in {secs} s", n(&v, "files"), mib(n(&v, "bytes")), n(&v, "dirs"), n(&v, "links"), s(&v, "file"));
        }
    }
    ExitCode::SUCCESS
}

#[cfg(not(unix))]
fn job(_cmd: &str, _args: Vec<(String, phai_json::Value)>, _thai: bool, _json: bool) -> ExitCode {
    eprintln!("phai: phaid runs on Linux");
    ExitCode::FAILURE
}

/// Where the status came from: `phaid`, or these files because `phaid` could not be asked.
enum Source {
    Phaid(Option<Daemon>),
    Files(String),
}

#[cfg(unix)]
fn ask_phaid() -> Result<(Machine, Option<Daemon>), String> {
    let v = phai_ipc::call("status").map_err(|e| e.to_string())?;
    status::from_value(&v).ok_or_else(|| "phaid's status is not in the shape of docs/ipc.md".to_string())
}

#[cfg(not(unix))]
fn ask_phaid() -> Result<(Machine, Option<Daemon>), String> {
    Err("phaid runs on Linux".to_string())
}

/// `phai ask COMMAND`: the reply's JSON on stdout; a refusal's code and message on stderr, exit 1.
#[cfg(unix)]
fn ask(cmd: &str) -> ExitCode {
    match phai_ipc::call(cmd) {
        Ok(v) => {
            println!("{}", v.to_json());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("phai: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn ask(_cmd: &str) -> ExitCode {
    eprintln!("phai: phaid runs on Linux");
    ExitCode::FAILURE
}

fn status(thai: bool, json: bool) -> ExitCode {
    let (m, source) = match ask_phaid() {
        Ok((m, d)) => (m, Source::Phaid(d)),
        Err(why) => match Machine::read() {
            Ok(m) => (m, Source::Files(why)),
            Err(e) => {
                eprintln!("phai: {e}");
                return ExitCode::FAILURE;
            }
        },
    };
    if json {
        let daemon = match &source {
            Source::Phaid(d) => d.as_ref(),
            Source::Files(_) => None,
        };
        println!("{}", status::to_value(&m, daemon).to_json());
        return ExitCode::SUCCESS;
    }
    let mib = |kib: u64| kib / 1024;
    // phai-install writes this on the disk it installs (crates/phai-install install.rs).
    let disk = std::fs::read_to_string("/etc/phai/installed").ok().map(|t| phai_sys::parse_status(&t).get("disk").cloned().unwrap_or_default());
    if thai {
        println!("เครื่อง      {} ({})", m.hostname, m.os.name);
        println!("เปิดมาแล้ว   {}", duration_th(m.uptime_seconds));
        println!("หน่วยความจำ  ใช้ {} จาก {} MiB ({}%)", mib(m.memory.used_kib()), mib(m.memory.total_kib), m.memory.used_percent());
        println!("งานที่รอ     {:.2} {:.2} {:.2}", m.load[0], m.load[1], m.load[2]);
        match &disk {
            Some(d) => println!("ติดตั้ง      ลงดิสก์ {d} แล้ว"),
            None => println!("ติดตั้ง      ยังไม่ได้ลงดิสก์ (รันจากแผ่น; phai-install disk)"),
        }
        match &source {
            Source::Phaid(Some(d)) => println!("phaid        รุ่น {} ใช้หน่วยความจำ {} KiB", d.version, d.rss_kib),
            Source::Phaid(None) => {}
            Source::Files(why) => println!("phaid        ถามไม่ได้ ({why}) อ่านจากไฟล์ของเครื่องแทน"),
        }
    } else {
        println!("Machine   {} ({})", m.hostname, m.os.name);
        println!("Up        {}", duration_en(m.uptime_seconds));
        println!("Memory    {} of {} MiB used ({}%)", mib(m.memory.used_kib()), mib(m.memory.total_kib), m.memory.used_percent());
        println!("Load      {:.2} {:.2} {:.2}", m.load[0], m.load[1], m.load[2]);
        match &disk {
            Some(d) => println!("Disk      installed on {d}"),
            None => println!("Disk      running from the CD, not installed (phai-install disk)"),
        }
        match &source {
            Source::Phaid(Some(d)) => println!("phaid     {} running, {} KiB", d.version, d.rss_kib),
            Source::Phaid(None) => {}
            Source::Files(why) => println!("phaid     not asked ({why}); read from this machine's files"),
        }
    }
    ExitCode::SUCCESS
}
