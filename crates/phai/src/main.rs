//! `phai`: the command on a Phai machine.
//!
//! Its words are English by default, because the Linux text console cannot draw Thai (Phai
//! Suite learned this). `--th` gives Thai, for a terminal that can draw it (SSH from a desktop).
//!
//! `phai status` asks `phaid` through its socket (docs/ipc.md). Where `phaid` cannot be asked (it
//! is not running, or the user is not root and may not open the socket) the files are read here
//! instead, and the last line says so.

mod dir;
mod exe;
mod office;
mod screen;

use phai_ipc::status::{self, Daemon};
use phai_sys::{duration_en, duration_th, Machine};
use std::process::ExitCode;

const USAGE: &str = "\
phai - Phai Server

Usage:
  phai status [--th]   what this machine is doing now
  phai status --json   the same, as JSON (docs/ipc.md, status)
  phai status --clean  how many pieces of each cleanliness level (blueprint 2.8), as the
                       thanks page counts them
  phai backup [--to DIR]
                       back up this machine's settings and files (etc, root, home, srv,
                       var/lib/phai) into one file in DIR (/var/backups/phai), sealed for
                       this machine's key and its recovery key (docs/backup-format.md 6);
                       --nightly: labelled -nightly, and only the last 7 kept (cron runs it)
  phai restore FILE [--to DIR] [--root DIR]
                       check FILE, back up the machine as it is now into DIR (FILE's
                       folder), then put FILE's files back under DIR of --root (/)
  phai restore FILE --check
                       only check FILE (docs/backup-format.md); nothing is written
  phai restore FILE --recovery
                       a sealed backup from another machine (or one whose keys are lost):
                       asks for its recovery key, the 48 digits on paper
  phai update FILE [--check]
                       check FILE (docs/update-format.md), back up, then apply it; phaid
                       starts again afterwards. --check only checks
  phai pin             this boot's PIN of the admin pages (http://NAME.local/phai/): it
                       installs from the CD, or sets a new password for an admin
  phai office          the machines that joined this office (a Server)
  phai office pin [--new | --cancel]
                       the PIN a Desktop joins with: 6 digits, 10 minutes, void after
                       3 wrong tries; --new makes another, --cancel closes it
  phai office remove NAME
                       let a machine go: it must join with a new PIN
  phai join ADDRESS PIN [--name NAME]
                       join this Desktop to the office at ADDRESS (port 7419) with the PIN
                       its Server shows
  phai leave           leave the office: the Server is told, its people locked here
  phai dir             the office's directory: people, groups, shares and their rights
  phai dir OP key=value ...
                       one change (docs/directory.md): add-person login= display=
                       [password=-], set-person, set-password, remove-person, add-group,
                       set-group, remove-group, add-member group= member=, remove-member,
                       add-share name= display= [dir=], remove-share, grant share= [path=]
                       who= level=none|read|read-write|manage|deny (password=- reads stdin),
                       set-policy who=GROUP|* [password_min=8-64] [lock_minutes=1-1440]
                       [deny_programs=foot,firefox] (none set: the policy goes)
  phai dir access LOGIN SHARE [PATH]
                       what LOGIN may do there
  phai find [TYPE] [--json]  the Phai machines on this network (mDNS, 2 seconds); TYPE another
                       DNS-SD service, e.g. _smb._tcp (the machines sharing folders)
  phai versions [--json]
                       Phai's programs from their own repositories on this machine (phs,
                       phai-sql...), each with its version and the commit it was built from
  phai qr TEXT         draw TEXT as a QR code on the console
  phai issue [ROWS COLS]
                       the login screen (/etc/issue) for this boot, with the admin page's
                       QR code and PIN once there is an address
  phai ask COMMAND [key=value ...]
                       send one command to phaid and print its reply (for checking phaid);
                       a value - is read from standard input (a password)
  phai exe FILE        open a Windows program (.exe, .msi) on Phai Desktop (through Wine)
  phai wine-prepare [wayland|x11]  set Wine up as Phai Desktop runs it (its driver; Thai menus)
  phai --version
  phai --help
";

/// Output piped into a program that stops reading (`phai status | head`) ends `phai` quietly, as
/// every Unix command does, instead of Rust's "failed printing to stdout" panic.
#[cfg(unix)]
fn default_sigpipe() {
    extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
    }
    // SAFETY: SIGPIPE (13) back to SIG_DFL (0) before anything else runs; no handler is installed.
    unsafe {
        signal(13, 0);
    }
}

fn main() -> ExitCode {
    #[cfg(unix)]
    default_sigpipe();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let thai = args.iter().any(|a| a == "--th");
    let json = args.iter().any(|a| a == "--json");
    let clean = args.iter().any(|a| a == "--clean");
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--th" && *a != "--json" && *a != "--clean").collect();
    match words.as_slice() {
        [] | ["--help"] | ["-h"] | ["help"] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        ["--version"] | ["-V"] => {
            println!("phai {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["status"] if clean => status_clean(thai),
        ["status"] => status(thai, json),
        ["ask", cmd, rest @ ..] => ask(cmd, rest),
        ["update", rest @ ..] => match options(rest, &[], &["--check"]) {
            Ok((free, mut args)) if free.len() == 1 => {
                args.push(("file".to_string(), phai_json::Value::from(absolute(free[0]).as_str())));
                job("update", args, thai, json)
            }
            Ok(_) => usage_error("phai update needs exactly one update FILE"),
            Err(e) => usage_error(&e),
        },
        ["pin"] => pin(),
        ["versions"] => {
            let text = versions_in(std::path::Path::new(VERSIONS_DIR));
            if json {
                let rows = parse_versions(&text).into_iter().map(|(n, v, c)| phai_json::Value::object([("name", phai_json::Value::from(n.as_str())), ("version", phai_json::Value::from(v.as_str())), ("commit", phai_json::Value::from(c.as_str()))])).collect();
                println!("{}", phai_json::Value::Array(rows).to_json());
            } else {
                for (n, v, c) in parse_versions(&text) {
                    println!("{n:<16} {v:<10} {c}");
                }
            }
            ExitCode::SUCCESS
        }
        ["dir", rest @ ..] => dir::run(rest, thai, json),
        ["office"] => office::call("office-machines", vec![], thai, json),
        ["office", "pin", rest @ ..] => match options(rest, &[], &["--new", "--cancel"]) {
            Ok((free, args)) if free.is_empty() => office::call("office-pin", args, thai, json),
            Ok(_) => usage_error("phai office pin takes only --new or --cancel"),
            Err(e) => usage_error(&e),
        },
        ["office", "remove", name] => office::call("office-remove", vec![("name".into(), phai_json::Value::from(*name))], thai, json),
        ["join", rest @ ..] => match join_words(rest) {
            Some(args) => office::call("office-join", args, thai, json),
            None => usage_error("phai join needs ADDRESS and PIN, and --name NAME if any"),
        },
        ["leave"] => office::call("office-leave", vec![], thai, json),
        ["exe", file] => exe::run(file),
        ["wine-prepare"] => exe::prepare(None),
        ["wine-prepare", g] => exe::prepare(Some(g)),
        // binfmt_misc hands an executable Windows program (MZ) here as `phai FILE` (exe.rs)
        [file] if exe::is_windows_program(file) => exe::run(file),
        ["find"] => find("_phai._tcp", json),
        // another DNS-SD type: `phai find _smb._tcp` lists the machines that share folders
        ["find", kind] if kind.starts_with('_') && (kind.ends_with("._tcp") || kind.ends_with("._udp")) => find(kind, json),
        ["issue"] => issue(25, 80),
        ["issue", rows, cols] => issue(rows.parse().unwrap_or(25), cols.parse().unwrap_or(80)),
        ["qr", text] => match phai_qr::encode(text.as_bytes(), phai_qr::Level::L) {
            Ok(c) => {
                for line in c.to_console(2) {
                    println!("{line}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("phai: {e}");
                ExitCode::FAILURE
            }
        },
        ["backup", rest @ ..] => match options(rest, &["--to"], &["--nightly"]) {
            Ok((free, args)) if free.is_empty() => job("backup", args, thai, json),
            Ok(_) => usage_error("phai backup takes no file; use --to DIR"),
            Err(e) => usage_error(&e),
        },
        ["restore", rest @ ..] => match options(rest, &["--to", "--root"], &["--check", "--recovery"]) {
            Ok((free, mut args)) if free.len() == 1 => {
                args.push(("file".to_string(), phai_json::Value::from(absolute(free[0]).as_str())));
                if let Some(i) = args.iter().position(|(n, _)| n == "recovery") {
                    // the key is asked here, read from the terminal (or a pipe), never an argument
                    // that a process list would show
                    match ask_recovery(thai) {
                        Some(k) => args[i].1 = phai_json::Value::from(k.as_str()),
                        None => return usage_error("no recovery key was typed"),
                    }
                }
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

/// `phai issue`: the login screen on standard output (`phai.start` writes it to /etc/issue).
fn issue(rows: usize, cols: usize) -> ExitCode {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let os = phai_sys::parse_release(std::fs::read_to_string("/etc/phai-release").ok().as_deref(), &read("/etc/os-release"));
    let alpine = read("/etc/alpine-release").trim().to_string();
    #[cfg(unix)]
    let ip = phai_discover::net::addresses().first().map(|(ip, _, _)| ip.to_string());
    #[cfg(not(unix))]
    let ip: Option<String> = None;
    let pin = std::fs::read_to_string("/run/phai/pin").ok().map(|p| p.trim().to_string()).filter(|p| p.len() == 6);
    let s = screen::Screen {
        logo: read("/etc/phai/logo.txt").lines().map(str::to_string).collect(),
        name: if os.name.is_empty() { "Phai Server".into() } else { os.name },
        base: format!("Alpine Linux {alpine}"),
        host: read("/etc/hostname").trim().to_string(),
        ip,
        pin,
        on_cd: !std::path::Path::new("/etc/phai/installed").exists(),
        rows,
        cols,
    };
    print!("{}", s.issue());
    ExitCode::SUCCESS
}

/// `phai pin`: the PIN `phaid` made at boot (docs/admin.md 3), root only.
fn pin() -> ExitCode {
    match std::fs::read_to_string("/run/phai/pin") {
        Ok(p) => {
            println!("{}", p.trim());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("phai: /run/phai/pin: {e} (phaid makes it; root may read it)");
            ExitCode::FAILURE
        }
    }
}

/// `phai find`: Phai machines answering `_phai._tcp` by mDNS.
#[cfg(unix)]
fn find(kind: &str, json: bool) -> ExitCode {
    match phai_discover::net::browse(kind, std::time::Duration::from_secs(2)) {
        Ok(found) => {
            if json {
                let list = found.iter().map(|f| phai_json::Value::object([
                    ("name", phai_json::Value::from(f.instance.as_str())),
                    ("host", phai_json::Value::from(f.host.as_str())),
                    ("address", f.addr.map(|a| phai_json::Value::from(a.to_string().as_str())).unwrap_or(phai_json::Value::Null)),
                    ("address6", f.addr6_text().map(|a| phai_json::Value::from(a.as_str())).unwrap_or(phai_json::Value::Null)),
                    ("port", phai_json::Value::from(u64::from(f.port))),
                    ("txt", phai_json::Value::Array(f.txt.iter().map(|t| phai_json::Value::from(t.as_str())).collect())),
                ])).collect();
                println!("{}", phai_json::Value::Array(list).to_json());
            } else if found.is_empty() {
                println!("{}", if kind == "_phai._tcp" { "No Phai machine answered.".to_string() } else { format!("No machine answered for {kind}.") });
            } else {
                for f in &found {
                    let also = match (f.addr, f.addr6_text()) {
                        (Some(_), Some(v6)) => format!("  {v6}"),
                        _ => String::new(),
                    };
                    println!("{:<28} {:<20} {}{also}  {}", f.instance, f.host, f.place(), f.txt.join(" "));
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("phai: mDNS: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn find(_kind: &str, _json: bool) -> ExitCode {
    eprintln!("phai find runs on Linux");
    ExitCode::FAILURE
}

/// Where the CD's build writes each program's version (server/tools/iso-build.sh `stamp`).
const VERSIONS_DIR: &str = "/usr/share/phai";

/// The `*.version` files in `dir` joined, in name order; at most 64 files of 4 KiB each read.
fn versions_in(dir: &std::path::Path) -> String {
    let mut names: Vec<std::path::PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "version")).collect();
    names.sort();
    names.truncate(64);
    names.iter().filter_map(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b[..b.len().min(4096)]).into_owned()).collect::<Vec<_>>().join("\n")
}

/// Lines `NAME VERSION COMMIT` (what `stamp` writes); other lines are skipped, a word cut to 64 characters.
fn parse_versions(text: &str) -> Vec<(String, String, String)> {
    let cut = |w: &str| w.chars().filter(|c| !c.is_control()).take(64).collect::<String>();
    text.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w.len() == 3).then(|| (cut(w[0]), cut(w[1]), cut(w[2])))
        })
        .collect()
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

/// `ADDRESS PIN [--name NAME]` as `office-join`'s arguments (a name is not a path, so not
/// through [`options`]).
fn join_words(words: &[&str]) -> Option<Vec<(String, phai_json::Value)>> {
    let mut free = vec![];
    let mut args = vec![];
    let mut it = words.iter();
    while let Some(w) = it.next() {
        match *w {
            "--name" => args.push(("name".to_string(), phai_json::Value::from(*it.next()?))),
            w if w.starts_with("--") => return None,
            w => free.push(w),
        }
    }
    let [address, pin] = free[..] else { return None };
    args.push(("address".into(), phai_json::Value::from(address)));
    args.push(("pin".into(), phai_json::Value::from(pin)));
    Some(args)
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

/// The recovery key, one line from standard input after a prompt on standard error.
fn ask_recovery(thai: bool) -> Option<String> {
    eprint!("{}", if thai { "กุญแจกู้คืน (ตัวเลข 48 ตัว): " } else { "Recovery key (48 digits): " });
    let mut line = String::new();
    // a key and its dashes are 55 characters: more is not a key
    std::io::BufRead::read_line(&mut std::io::BufReader::new(std::io::Read::take(std::io::stdin(), 512)), &mut line).ok()?;
    let t = line.trim().to_string();
    (!t.is_empty()).then_some(t)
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
            ("update", true, false) => "Checking the update",
            ("update", true, true) => "กำลังตรวจชุดอัปเดต",
            ("update", false, false) => "Checking the update, backing up, then updating",
            ("update", false, true) => "กำลังตรวจชุดอัปเดต สำรองข้อมูล แล้วจึงอัปเดต",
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
    if cmd == "update" {
        if let Some(before) = v.get("before") {
            print_backup(before, if thai { "สำรองก่อนอัปเดต" } else { "Before  " });
        }
        let (ver, from, files, key) = (s(&v, "version"), s(&v, "from"), n(&v, "files"), s(&v, "key"));
        match (v.get("before").is_some(), thai) {
            (true, false) => println!("Updated   {from} to {ver}: {files} files, signed by key {key}, in {secs} s; phaid starts again"),
            (true, true) => println!("อัปเดตแล้ว  จาก {from} เป็น {ver}: {files} ไฟล์ ลงลายเซ็นด้วยกุญแจ {key} ใช้เวลา {secs} วินาที"),
            (false, false) => println!("Good      {} updates {from} to {ver}: {files} files, signed by key {key}", s(&v, "file")),
            (false, true) => println!("ถูกต้อง     {} อัปเดตจาก {from} เป็น {ver}: {files} ไฟล์ ลงลายเซ็นด้วยกุญแจ {key}", s(&v, "file")),
        }
        return ExitCode::SUCCESS;
    }
    if cmd == "backup" {
        print_backup(&v, if thai { "ไฟล์สำรอง  " } else { "Backup  " });
        let sealed = v.get("sealed").and_then(Value::as_bool) == Some(true);
        println!("{}", match (sealed, thai) {
            (true, true) => "เข้ารหัสแล้ว  เปิดได้ด้วยกุญแจของเครื่องนี้ หรือกุญแจกู้คืน",
            (true, false) => "Sealed    opens with this machine's key or the recovery key",
            (false, true) => "ไม่ได้เข้ารหัส",
            (false, false) => "Not sealed",
        });
        for r in v.get("sealed_old").and_then(Value::as_array).map(|a| a.to_vec()).unwrap_or_default() {
            println!("{}  {}", if thai { "เข้ารหัสไฟล์สำรองเก่าแล้ว" } else { "Sealed an older one" }, r.as_str().unwrap_or(""));
        }
        for r in v.get("seal_failed").and_then(Value::as_array).map(|a| a.to_vec()).unwrap_or_default() {
            println!("{}  {}", if thai { "เข้ารหัสไฟล์สำรองเก่าไม่ได้" } else { "Could not seal" }, r.as_str().unwrap_or(""));
        }
        for r in v.get("removed").and_then(Value::as_array).map(|a| a.to_vec()).unwrap_or_default() {
            println!("{}  {}", if thai { "ลบของเก่าเกิน 7 คืน" } else { "Removed" }, r.as_str().unwrap_or(""));
        }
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

/// `key=value` words as a command's arguments: true/false as themselves, digits as a number,
/// `-` read from `stdin` (one line), anything else as text.
fn ask_args(words: &[&str], stdin: &mut dyn FnMut() -> String) -> Result<Vec<(String, phai_json::Value)>, String> {
    words
        .iter()
        .map(|w| {
            let (k, v) = w.split_once('=').ok_or_else(|| format!("{w:?} is not key=value"))?;
            let v = match v {
                "true" => phai_json::Value::Bool(true),
                "false" => phai_json::Value::Bool(false),
                "-" => phai_json::Value::from(stdin().trim_end_matches(['\r', '\n'])),
                n if !n.is_empty() && n.len() < 16 && n.bytes().all(|b| b.is_ascii_digit()) => phai_json::Value::from(n.parse::<u64>().map_err(|e| e.to_string())?),
                t => phai_json::Value::from(t),
            };
            Ok((k.to_string(), v))
        })
        .collect()
}

/// `phai ask COMMAND [key=value ...]`: the reply's JSON on stdout; a refusal's code and message on
/// stderr, exit 1.
#[cfg(unix)]
fn ask(cmd: &str, words: &[&str]) -> ExitCode {
    let args = match ask_args(words, &mut || {
        let mut l = String::new();
        let _ = std::io::stdin().read_line(&mut l);
        l
    }) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("phai: {e}");
            return ExitCode::FAILURE;
        }
    };
    match phai_ipc::call_with(cmd, args, None) {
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
fn ask(_cmd: &str, _words: &[&str]) -> ExitCode {
    let _ = ask_args;
    eprintln!("phai: phaid runs on Linux");
    ExitCode::FAILURE
}

/// `phai status --clean`: each level's count (phai_sys::clean, the thanks page's own counting).
fn status_clean(thai: bool) -> ExitCode {
    use phai_sys::clean;
    let pieces = clean::parse_apk_db(&std::fs::read_to_string("/lib/apk/db/installed").unwrap_or_default());
    let phai = clean::phai_programs_here();
    let l = clean::count(&pieces, phai.len());
    let rows: [(&str, &str, usize); 4] = [
        ("Level 1  Phai's own, Rust from specifications", "ระดับ 1  ของไผ่ Rust เขียนจากสเปก", l.phai),
        ("Level 2  others' free programs in Rust", "ระดับ 2  โปรแกรมเสรีของคนอื่นที่เป็น Rust", l.rust),
        ("Level 3  others' free programs in C / C++", "ระดับ 3  โปรแกรมเสรีของคนอื่นที่เป็น C / C++", l.c),
        ("Level 4  binaries without source (firmware)", "ระดับ 4  โปรแกรมที่ผู้ผลิตไม่เปิดซอร์ส (เฟิร์มแวร์)", l.binary),
    ];
    for (en, th, n) in rows {
        println!("{:<48} {n:>4}", if thai { th } else { en });
    }
    println!("{:<48} {:>4}", if thai { "ในนั้นใช้สัญญาตระกูล GPL" } else { "Of them under a GPL" }, l.gpl);
    ExitCode::SUCCESS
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
        println!("เครื่อง      {} ({})", m.hostname, phai_sys::thai_first(&m.os.name));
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

#[cfg(test)]
mod ask_tests {
    use super::ask_args;

    /// `phai ask office-sign-in login=somchai password=-`: the password from standard input only.
    #[test]
    fn ask_arguments() {
        let mut stdin = || "ความลับ\r\n".to_string();
        let a = ask_args(&["login=somchai", "password=-", "new=true", "n=12", "pin=012345678901234567"], &mut stdin).unwrap();
        let j: Vec<String> = a.iter().map(|(k, v)| format!("{k}={}", v.to_json())).collect();
        assert_eq!(j, ["login=\"somchai\"", "password=\"ความลับ\"", "new=true", "n=12", "pin=\"012345678901234567\""]);
        assert!(ask_args(&["nokey"], &mut stdin).is_err());
        assert!(ask_args(&[], &mut stdin).unwrap().is_empty());
    }
}

#[cfg(test)]
mod versions_tests {
    use super::*;

    /// The CD's version files read: one program a line, anything else skipped, nothing odd let through.
    #[test]
    fn versions_read() {
        let v = parse_versions("phai-phs 0.2.0 ad0fee02232b\nphai-sql 0.2.0 363c314abcd0+changes\n\ngarbage\nx 1 2 3\nevil\u{1b}[2J 1 2\n");
        assert_eq!(v.len(), 3);
        assert_eq!(v[1], ("phai-sql".into(), "0.2.0".into(), "363c314abcd0+changes".into()));
        assert_eq!(v[2].0, "evil[2J", "no terminal control from a file");
        let dir = std::env::temp_dir().join(format!("phai-versions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("phai-sql.version"), "phai-sql 0.2.0 b\n").unwrap();
        std::fs::write(dir.join("phai-phs.version"), "phai-phs 0.2.0 a\n").unwrap();
        std::fs::write(dir.join("other.txt"), "x 1 2\n").unwrap();
        let names: Vec<String> = parse_versions(&versions_in(&dir)).into_iter().map(|r| r.0).collect();
        assert_eq!(names, ["phai-phs", "phai-sql"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
