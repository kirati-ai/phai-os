//! `phai-bundle look FILE...`, `phai-bundle unpack FILE... FOLDER` (a package with those it needs, in one new folder), `phai-bundle remove FOLDER`,
//! `phai-bundle run [--network] FOLDER PROGRAM [ARGUMENT...]` (as the person who asks, never root).
//! `--th` before them: in Thai.

#![forbid(unsafe_code)]

use phai_bundle::{known, place, BundleError};
use std::io::{Read, Seek};
use std::path::Path;
use std::process::ExitCode;

fn open(file: &str) -> Result<std::fs::File, BundleError> {
    let mut f = std::fs::File::open(file)?;
    let mut head = vec![];
    f.by_ref().take(16).read_to_end(&mut head)?;
    known(&head)?;
    f.rewind()?;
    Ok(f)
}

/// A package's own words, with nothing in them that a terminal would obey.
fn plain(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

fn look(file: &str, th: bool) -> Result<(), BundleError> {
    let a = phai_bundle::look(&mut open(file)?)?;
    let say = |en: &str, t: &str, v: &str| {
        if !v.is_empty() {
            println!("{}: {}", if th { t } else { en }, plain(v));
        }
    };
    say("Name", "ชื่อ", &a.name);
    say("Version", "รุ่น", &a.version);
    say("About", "เกี่ยวกับ", a.about.lines().next().unwrap_or(""));
    say("Maker", "ผู้ทำแพ็กเกจ", &a.maker);
    say("For", "สำหรับเครื่อง", &a.arch);
    say("Unpacked", "ขนาดเมื่อลงแล้ว", &format!("{:.1} MiB", a.unpacked as f64 / 1_048_576.0));
    say("Needs", "ต้องใช้", &a.needs.join(", "));
    for (name, touches) in &a.scripts {
        say("Script, never run", "สคริปต์ที่จะไม่ถูกรัน", &format!("{name} ({})", touches.join(", ")));
    }
    Ok(())
}

fn run(args: &[&str], th: bool) -> Result<(), String> {
    let said = |e: BundleError| e.to_string();
    match args {
        ["look", files @ ..] if !files.is_empty() => files.iter().try_for_each(|f| look(f, th).map_err(|e| format!("{f}: {e}"))),
        ["unpack", files @ .., folder] if !files.is_empty() => {
            let mut p = place::Place::new(Path::new(folder), place::Limits::default()).map_err(said)?;
            for f in files {
                open(f).and_then(|mut r| phai_bundle::unpack(&mut r, &mut p)).map_err(|e| format!("{f}: {e}"))?;
            }
            let (n, b) = (p.entries, p.bytes);
            p.choose().and_then(|_| p.done()).map_err(said)?;
            if th {
                println!("ลงแล้ว {n} รายการ {b} ไบต์ ที่ {folder}");
            } else {
                println!("{n} entries, {b} bytes, in {folder}");
            }
            Ok(())
        }
        ["remove", folder] => place::remove(Path::new(folder)).map_err(said),
        #[cfg(target_os = "linux")]
        ["run", "--network", folder, program, more @ ..] => Err(phai_bundle::run::run(Path::new(folder), "", true, &[], program, more)),
        #[cfg(target_os = "linux")]
        ["run", folder, program, more @ ..] if !folder.starts_with('-') => Err(phai_bundle::run::run(Path::new(folder), "", false, &[], program, more)),
        // Asked by `run` itself.
        #[cfg(target_os = "linux")]
        ["make-list", folder, program, more @ ..] => Err(phai_bundle::run::enter(Path::new(folder), "", false, true, &[], program, more)),
        _ => Err("phai-bundle [--th] look FILE... | unpack FILE... FOLDER | remove FOLDER | run [--network] FOLDER PROGRAM [ARGUMENT...]".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args: Vec<&str> = args.iter().map(|a| &a[..]).collect();
    let th = args.first() == Some(&"--th");
    if th {
        args.remove(0);
    }
    match run(&args, th) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-bundle: {}", plain(&e));
            ExitCode::FAILURE
        }
    }
}
