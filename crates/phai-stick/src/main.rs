//! `phai-stick`: Phai's install stick from the command line (console English); its window comes from Phai Studio.
//! - `phai-stick list`: the USB sticks that may be written, and why each other disk is not
//! - `phai-stick look IMAGE`: what an image is
//! - `phai-stick write IMAGE --to DISK --erase SERIAL [--sha256 HEX]`: the stick erased and made; both words as `list` gives
//!   them, so a number typed wrong is no other disk's

use phai_stick::{image, list, make, open, refuse, Error, Step};
use std::fs::File;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        eprintln!("phai-stick: {e}");
        std::process::exit(1);
    }
}

fn run(args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    match args {
        ["list"] => {
            for d in list()? {
                let why = refuse(&d).map_or("may be written; ALL ON IT WILL BE LOST".into(), |e| e.to_string());
                println!("{}  {} MiB  {}  serial {}  {}\n    {why}", d.path, d.bytes >> 20, d.name, or_none(&d.serial), d.volumes.join(" "));
            }
            Ok(())
        }
        ["look", file] => {
            let i = image::look(&mut File::open(file)?)?;
            println!("{}: {:?}, {} bytes", i.label, i.edition, i.bytes);
            Ok(())
        }
        ["write", file, "--to", to, "--erase", serial, rest @ ..] => {
            let sum = match rest {
                [] => None,
                ["--sha256", hex] => Some(unhex(hex).ok_or("--sha256 takes 64 hexadecimal digits")?),
                _ => return Err("too many words".into()),
            };
            let d = list()?.into_iter().find(|d| d.path == *to).ok_or("no such disk: see phai-stick list")?;
            if let Some(e) = refuse(&d) {
                return Err(e.into());
            }
            if or_none(&d.serial) != *serial {
                return Err(Error::Changed.into());
            }
            let mut f = File::open(file)?;
            println!("{}: {}", d.path, image::look(&mut f)?.label);
            let mut held = open(&d)?;
            let mut last = None;
            let made = make(&mut f, sum, &mut held, |step, at, len| {
                let now = (step, at * 100 / len.max(1));
                if last.is_none_or(|l: (Step, u64)| l.0 != now.0 || l.1 / 10 != now.1 / 10) {
                    println!("{:?} {}%", now.0, now.1);
                    last = Some(now);
                }
                true
            })?;
            #[cfg(windows)]
            if let Err(e) = held.eject() {
                println!("the stick is right, but Windows still holds it ({e}): take it off by its own icon");
            }
            println!("done, every byte read back: {}", phai_crypto::hex(&made));
            Ok(())
        }
        _ => Err("usage: phai-stick list | look IMAGE | write IMAGE --to DISK --erase SERIAL [--sha256 HEX]".into()),
    }
}

fn or_none(serial: &str) -> &str {
    if serial.is_empty() { "none" } else { serial }
}

fn unhex(s: &str) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}
