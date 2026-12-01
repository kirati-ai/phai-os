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
        [other, ..] => {
            eprintln!("phai: unknown command {other:?}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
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
