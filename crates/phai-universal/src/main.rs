//! `phai-universal`: ป่าไผ่'s window (universal.phf from Phai Studio), and its command. As the person, never root.
//!
//! No words, or a FILE.deb: the window. `--picture OUT.png [here|updates] [--search W] [--at NAME] [--home DIR] [--light] [--scale 2]` draws it to a file.
//! `refresh` (the families' lists), `find WORDS`, `install [--network] NAME|FILE.deb`, `list`, `open NAME [N] [FILE...]`, `update`, `network NAME on|off`,
//! `remove NAME`; `--th` before them: in Thai.

#![forbid(unsafe_code)]

mod universal;
mod universal_ui;
mod work;

use phai_universal::family::{self, Family};
use phai_universal::programs::{self, What};
use phai_universal::{catalogue, lists, size, Home, Trouble, Work};
use std::cell::Cell;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

/// Says each new thing on a line, and the size as it grows by tenths.
fn say(th: bool) -> impl Fn(Work) {
    let last = Cell::new((String::new(), u32::MAX));
    move |w| {
        let kind = match &w {
            Work::List(n, ..) => format!("list {n}"),
            Work::Choosing => "choosing".into(),
            Work::Bringing(..) => "bringing".into(),
            Work::Placing(..) => "placing".into(),
            Work::Finishing => "finishing".into(),
        };
        let now = (kind, w.part() / 100);
        let (kind, tenth) = last.take();
        if (&kind, tenth) != (&now.0, now.1) {
            println!("{}", if th { w.thai() } else { format!("{:3} % {}", w.part() / 10, now.0) });
        }
        last.set(now);
    }
}

fn run(chosen: Option<&'static Family>, args: &[&str], th: bool) -> Result<(), Trouble> {
    let (h, never) = (Home::mine()?, AtomicBool::new(false));
    let f = chosen.unwrap_or(&family::DEBIAN);
    match args {
        [] => {
            let f = chosen.unwrap_or_else(|| programs::last(&h));
            window(h, f, None)
        }
        [p] if family::is_file(p) => {
            let f = family::of_file(std::path::Path::new(p), Some(chosen.unwrap_or_else(|| programs::last(&h))));
            window(h, f, work::file(p))
        }
        ["refresh"] => lists::refresh(&h, f, &say(th), &never),
        ["find", words @ ..] => {
            let all = lists::apps(&h, f)?;
            for i in catalogue::find(&all, &words.join(" "), None).into_iter().take(30) {
                println!("{}\t{}\t{}", all[i].package, all[i].shown(), all[i].says());
            }
            Ok(())
        }
        ["install", "--network", what] => install(&h, chosen, what, true, th, &never),
        ["install", what] => install(&h, chosen, what, false, th, &never),
        ["list"] => {
            for p in programs::installed(&h) {
                println!("{}\t{}\t{}\t{}\t{}", p.name, p.title(), p.version, size(p.size), if p.network { "network" } else { "no network" });
            }
            Ok(())
        }
        ["update"] => {
            for f in programs::families(&h) {
                lists::refresh(&h, f, &say(th), &never)?;
                let i = lists::index(&h, f)?;
                for (p, plan) in programs::newer(&h, f, &i) {
                    println!("{}: {} -> {}", p.name, p.version, plan.version);
                    match programs::install(&h, f, &plan, None, p.network, &say(th), &never) {
                        Err(e @ Trouble::Open(_)) => eprintln!("phai-universal: {}", if th { e.thai() } else { e.to_string() }),
                        r => drop(r?),
                    }
                }
            }
            Ok(())
        }
        ["network", name, on @ ("on" | "off")] => programs::network(&h, name, *on == "on"),
        ["remove", name] => programs::remove(&h, name).map(|moved| {
            if let Some(at) = moved {
                println!("{}{}", if th { "ย้ายไฟล์ที่บันทึกไว้ไปที่ " } else { "what was saved is in " }, at.display());
            }
        }),
        ["open", name, more @ ..] => {
            let (n, files) = match more.split_first().and_then(|(n, f)| Some((n.parse::<usize>().ok()?, f))) {
                Some(x) => x,
                None => (0, more),
            };
            // files as they are named from anywhere: the program starts in the person's home
            let files: Vec<String> = files.iter().filter_map(|f| std::fs::canonicalize(f).ok()?.to_str().map(str::to_owned)).collect();
            open(&h, name, n, files)
        }
        // the desktop, when the last window of a program is gone: it may take a moment more to end
        ["gather", name] => {
            for _ in 0..50 {
                if !programs::is_open(std::path::Path::new("/proc"), name) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
            // whoever started this may read it only when it has ended: never more than a pipe holds
            for f in programs::gather(&h, name)?.iter().take(12) {
                println!("{}", f.display());
            }
            Ok(())
        }
        // what phai-bundle starts by this program's own name: one of the box's programs that makes a list
        #[cfg(target_os = "linux")]
        ["make-list", folder, program, more @ ..] => Err(Trouble::Disk(phai_bundle::run::enter(std::path::Path::new(folder), "", false, true, &[], program, more))),
        // what `open` starts when a file is lent: the program in place of this one
        ["enter", name, n, files @ ..] => enter(&h, name, n.parse().unwrap_or(0), &files.iter().map(|f| f.to_string()).collect::<Vec<_>>()),
        _ => Err(Trouble::Disk("phai-universal [--th] [--family debian|ubuntu|opensuse] refresh | find WORDS | install [--network] NAME|FILE.deb|FILE.rpm|FILE.AppImage | list | open NAME [N] [FILE...] | update | network NAME on|off | remove NAME".into())),
    }
}

/// Opens a program. A file of the person's that it would not see is lent to it, and this waits to write back what is saved.
fn open(h: &Home, name: &str, n: usize, files: Vec<String>) -> Result<(), Trouble> {
    let p = programs::one(h, name)?;
    // what was left there when the machine went off, or by one ended without its windows
    let _ = programs::gather(h, name);
    let (own, home) = (h.home.join(".local/share/phai-boxes").join(name).join("home"), h.home.to_string_lossy().into_owned());
    let folders = std::fs::read_to_string(h.home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let seen = phai_box::room::work_folders(&home, &folders);
    if files.iter().all(|f| seen.iter().any(|s| std::path::Path::new(f).starts_with(s))) {
        return enter(h, name, n, &files);
    }
    std::fs::create_dir_all(&own).map_err(|e| Trouble::Disk(format!("{}: {e}", own.display())))?;
    let (mut lent, files) = phai_universal::lend::lend(&own, &h.lent(name), &home, p.title(), &files, &seen);
    if lent.is_empty() {
        return enter(h, name, n, &files);
    }
    let gone = |e: std::io::Error| Trouble::Disk(e.to_string());
    let a_while = || std::thread::sleep(std::time::Duration::from_millis(400));
    #[cfg(target_os = "linux")]
    phai_box::adopt();
    let started = std::env::current_exe().and_then(|me| std::process::Command::new(me).arg("enter").arg(name).arg(n.to_string()).args(&files).spawn());
    let ended = started.and_then(|mut c| loop {
        if let Some(s) = c.try_wait()? {
            break Ok(s);
        }
        a_while();
        lent.sync(false);
    });
    // a program that goes on behind its first process has not ended yet
    #[cfg(target_os = "linux")]
    while phai_box::others() {
        a_while();
        lent.sync(false);
    }
    lent.end();
    match ended.map_err(gone)? {
        s if s.success() => Ok(()),
        s => Err(Trouble::Disk(format!("{name}: {s}"))),
    }
}

/// The program in place of this one. Comes back only to say why not.
fn enter(h: &Home, name: &str, n: usize, files: &[String]) -> Result<(), Trouble> {
    let (at, network, line) = programs::start(h, name, n, files)?;
    #[cfg(target_os = "linux")]
    {
        let more: Vec<&str> = line[1..].iter().map(|a| &a[..]).collect();
        Err(Trouble::Disk(phai_bundle::run::run(&at, &programs::entry_name(name, n), network, files, &line[0], &more)))
    }
    #[cfg(not(target_os = "linux"))]
    {
        println!("{} {network} {line:?}", at.display());
        Ok(())
    }
}

fn install(h: &Home, chosen: Option<&'static Family>, what: &str, network: bool, th: bool, never: &AtomicBool) -> Result<(), Trouble> {
    let file = family::is_file(what) || what.contains('/');
    let f = if file { family::of_file(std::path::Path::new(what), chosen) } else { chosen.unwrap_or(&family::DEBIAN) };
    let say = say(th);
    if lists::when(h, f).is_none() {
        lists::refresh(h, f, &say, never)?;
    }
    say(Work::Choosing);
    let i = lists::index(h, f)?;
    let what = if file { What::File(what.into()) } else { What::Named(what.into()) };
    let plan = programs::plan(h, &i, &what)?;
    drop(i);
    let app = lists::apps(h, f)?.into_iter().find(|a| a.package == plan.name);
    let p = programs::install(h, f, &plan, app.as_ref(), network, &say, never)?;
    if th {
        println!("ติดตั้งแล้ว: {} {} · {} · โหลดมา {}", p.title(), p.version, size(p.size), size(plan.bring));
    } else {
        println!("installed: {} {}, {}, brought {}", p.name, p.version, size(p.size), size(plan.bring));
    }
    Ok(())
}

fn window(h: Home, f: &'static Family, file: Option<std::path::PathBuf>) -> Result<(), Trouble> {
    let mut u = universal::Universal::new(h, f, true, file);
    #[cfg(unix)]
    let ran = phai_ui::drawn::run("ป่าไผ่ · Phai Universal", "phai-universal", &mut u).map_err(|e| e.to_string());
    #[cfg(not(unix))]
    let ran = phai_ui::drawn::Program::tick(&mut u).then_some(()).ok_or_else(|| "its window opens on Phai Desktop; here: --picture OUT.png".to_string());
    ran.map_err(Trouble::Disk)
}

/// The window drawn to a file, from what is on the disk.
fn picture(args: &[String]) -> Result<(), Trouble> {
    let after = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1));
    let has = |k: &str| args.iter().any(|a| a == k);
    let h = match after("--home") {
        Some(d) => Home::at(std::path::Path::new(d)),
        None => Home::mine()?,
    };
    if let Some(s) = after("--scale").and_then(|s| s.parse().ok()) {
        phai_ui::drawn::set_scale(s);
    }
    if has("--light") {
        phai_surface::look::set(Some(&phai_surface::look::Look { mode: phai_surface::look::Mode::Light, ..Default::default() }), 12, None);
    }
    let mut u = universal::Universal::new(h, after("--family").and_then(|n| family::of(n)).unwrap_or(&family::DEBIAN), false, None);
    if has("here") {
        u.show(universal::Page::Here);
    }
    if has("updates") {
        u.show(universal::Page::Updates);
    }
    u.still();
    if let Some(w) = after("--search") {
        u.search(w);
    }
    if let Some(n) = after("--at") {
        u.look_at(n);
    }
    if has("--busy") {
        u.told(work::Told::Now(Work::Bringing(18 << 20, 42 << 20, "libgtk-3-0t64".into())));
    }
    let out = args.get(1).ok_or_else(|| Trouble::Disk("--picture OUT.png".into()))?;
    phai_ui::drawn::save_png(&phai_ui::drawn::picture_scaled(&mut u, None), std::path::Path::new(out)).map_err(|e| Trouble::Disk(format!("{out}: {e}")))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--picture") {
        return match picture(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("phai-universal: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let mut args: Vec<&str> = args.iter().map(|a| &a[..]).collect();
    let th = args.first() == Some(&"--th");
    if th {
        args.remove(0);
    }
    let mut f = None;
    if args.first() == Some(&"--family") {
        let Some(of) = args.get(1).and_then(|n| family::of(n)) else {
            eprintln!("phai-universal: --family {}", family::ALL.iter().map(|f| f.id).collect::<Vec<_>>().join("|"));
            return ExitCode::FAILURE;
        };
        f = Some(of);
        args.drain(..2);
    }
    match run(f, &args, th) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let words = if th { e.thai() } else { e.to_string() };
            eprintln!("phai-universal: {}", catalogue::plain(&words, 2000));
            ExitCode::FAILURE
        }
    }
}
