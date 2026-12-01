//! `phai`: the command on a Phai machine.
//!
//! Its words are English by default, because the Linux text console cannot draw Thai (Phai
//! Suite learned this). `--th` gives Thai, for a terminal that can draw it (SSH from a desktop).

use phai_sys::{duration_en, duration_th, Machine};
use std::process::ExitCode;

const USAGE: &str = "\
phai - Phai Server

Usage:
  phai status [--th]   what this machine is doing now
  phai --version
  phai --help
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let thai = args.iter().any(|a| a == "--th");
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--th").collect();
    match words.as_slice() {
        [] | ["--help"] | ["-h"] | ["help"] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        ["--version"] | ["-V"] => {
            println!("phai {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["status"] => status(thai),
        [other, ..] => {
            eprintln!("phai: unknown command {other:?}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn status(thai: bool) -> ExitCode {
    let m = match Machine::read() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("phai: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mib = |kib: u64| kib / 1024;
    if thai {
        println!("เครื่อง      {} ({})", m.hostname, m.os.name);
        println!("เปิดมาแล้ว   {}", duration_th(m.uptime_seconds));
        println!(
            "หน่วยความจำ  ใช้ {} จาก {} MiB ({}%)",
            mib(m.memory.used_kib()),
            mib(m.memory.total_kib),
            m.memory.used_percent()
        );
        println!("งานที่รอ     {:.2} {:.2} {:.2}", m.load[0], m.load[1], m.load[2]);
    } else {
        println!("Machine   {} ({})", m.hostname, m.os.name);
        println!("Up        {}", duration_en(m.uptime_seconds));
        println!(
            "Memory    {} of {} MiB used ({}%)",
            mib(m.memory.used_kib()),
            mib(m.memory.total_kib),
            m.memory.used_percent()
        );
        println!("Load      {:.2} {:.2} {:.2}", m.load[0], m.load[1], m.load[2]);
    }
    ExitCode::SUCCESS
}
