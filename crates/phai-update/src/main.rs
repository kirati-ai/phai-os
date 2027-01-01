//! `phai-update`: make, check and (for tests) apply Phai's update files (docs/update-format.md).
//! On a machine, `phai update FILE` asks `phaid`, which backs up first. Console words are English.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
phai-update - Phai's signed updates (docs/update-format.md)

Usage:
  phai-update keygen KEY            make a key pair from the kernel's random; KEY (a new file, never
                                    one that is there) gets the secret (hex), the public key is printed
  phai-update paper KEY OUT.html    the key on a page to print and keep (a QR code and its 64 digits),
                                    for the day the USB stick is lost (docs/update-format.md 3)
  phai-update pubkey KEY            print the public key of the secret in KEY
  phai-update make --key KEY --product server --version V [--from V] [--news FILE] --out FILE ROOT
                                    sign every file under ROOT (laid out as on the machine); FILE says
                                    what is new, a line each: `th TITLE | DETAIL`, `en ...`
  phai-update list --key KEY --out releases.phl FILE...
                                    sign the website's list of these updates (docs/update-format.md 7)
  phai-update look                  what the website has for this machine, and what is new in it
  phai-update look --brief LANG     the same for a program: the version, `new` or `later`, then the titles;
                                    nothing when there is nothing new (the desktop asks it now and then)
  phai-update later VERSION         say no more of VERSION for a week (the person's own ~/.cache/phai-update)
  phai-update fetch DIR             bring the newest one to DIR, going on from what is there
  phai-update send FILE             hand FILE to this machine's updater (its administrators may)
  phai-update serve                 the updater: installs what it is handed (a service, root)
  phai-update check FILE [--keys DIR]
                                    check FILE against the keys in DIR (/etc/phai/update-keys)
  phai-update apply FILE [--root DIR] [--state DIR] [--stop-after N]
                                    apply without phaid and without a backup (tests: N renames,
                                    then stop as a power cut would)
  phai-update resume [--root DIR] [--state DIR]
                                    finish an update the journal says was being applied
  phai-update bios-next             the next start stops at the machine's own setup, once (Phai Kernel; root)
";

fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn read_seed(path: &str) -> Result<[u8; 32], String> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let t = t.trim();
    if t.len() != 64 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{path}: not 64 hex digits"));
    }
    let mut s = [0u8; 32];
    for i in 0..32 {
        s[i] = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    Ok(s)
}

/// The release key on one printed page: a QR code of its 64 hex digits (what `keygen` wrote), the digits
/// themselves in groups of eight for a person to type, and its public key to check it by. Thai first.
fn paper(seed: &[u8; 32], made: &str) -> Result<String, String> {
    let secret = phai_crypto::hex(seed);
    let public = phai_crypto::hex(&phai_crypto::ed25519::public_key(seed));
    let qr = phai_qr::encode(secret.as_bytes(), phai_qr::Level::Q).map_err(|e| format!("QR: {e:?}"))?.to_svg(4);
    let groups = |h: &str| h.as_bytes().chunks(8).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ");
    Ok(format!(
        "<!DOCTYPE html>\n<html lang=\"th\"><head><meta charset=\"utf-8\"><title>กุญแจออกรุ่นของไผ่ · Phai release key</title>\n\
<style>body{{font-family:'Noto Sans Thai','Leelawadee UI',sans-serif;max-width:640px;margin:24px auto;color:#111}}\
.qr svg{{width:260px;height:260px}} code{{font-size:18px;letter-spacing:1px}} .warn{{border:2px solid #111;padding:10px 14px}}</style></head><body>\n\
<h1>กุญแจออกรุ่นของไผ่ · Phai release key</h1>\n\
<p class=\"warn\"><b>เก็บกระดาษนี้ในที่ปลอดภัย แยกจาก USB</b> ใครได้กระดาษนี้ ส่งอัปเดตให้ทุกเครื่องไผ่ได้ ห้ามถ่ายรูปส่งต่อ ห้ามเก็บในคอม</p>\n\
<div class=\"qr\">{qr}</div>\n<p>กุญแจลับ (secret) 64 ตัว:<br><code>{}</code></p>\n\
<p>กุญแจสาธารณะ (public) ใช้ตรวจว่าใช่ตัวนี้:<br><code>{}</code></p>\n<p>ทำเมื่อ {made}</p>\n\
<p>ถ้า USB หาย: สแกน QR หรือพิมพ์ 64 ตัวข้างบน (ไม่มีช่องว่าง) ลงไฟล์ <code>update-release.key</code> แล้ว\
<code>phai-update pubkey update-release.key</code> ต้องได้กุญแจสาธารณะตรงกับบรรทัดข้างบน</p>\n</body></html>\n",
        groups(&secret),
        groups(&public)
    ))
}

/// What runs is 0755, the rest 0644: the place says it (bin, sbin, init.d), or the file itself (a script's first line, a Linux program).
/// The disk it is packed on does not know (Windows), and cron passes over a daily job that may not run.
fn mode_of(rel: &str, data: &[u8]) -> u32 {
    let runs = rel.contains("/bin/") || rel.contains("/sbin/") || rel.starts_with("etc/init.d/") || data.starts_with(b"#!") || data.starts_with(b"\x7fELF");
    if runs { 0o755 } else { 0o644 }
}

fn files_under(root: &Path) -> Result<Vec<(String, u32, Vec<u8>)>, String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, u32, Vec<u8>)>) -> Result<(), String> {
        let mut entries: Vec<_> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out)?;
            } else {
                let rel = p.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
                let data = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
                out.push((rel.clone(), mode_of(&rel, &data), data));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

/// A news file: `LANG WORDS` a line; `#` and blank lines are passed over. The line that is neither, when one is.
fn news_in(text: &str) -> Result<phai_update::News, usize> {
    let lines = text.trim_start_matches('\u{feff}').lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'));
    lines.map(|(i, l)| phai_update::News::line(l).ok_or(i + 1)).collect::<Result<_, _>>().map(phai_update::News)
}

/// Where the person's ไว้ทีหลัง is kept.
fn later_file() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(std::path::PathBuf::from).filter(|h| h.is_absolute()).map(|h| h.join(".cache/phai-update/later"))
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The site's newest update for this machine.
fn newest() -> Result<(phai_update::web::Site, phai_update::releases::Releases, phai_update::releases::Release, String), String> {
    let site = phai_update::web::Site::of_machine().ok_or_else(|| format!("{}: not an address", phai_update::web::CONF))?;
    let list = site.releases(&phai_update::trusted_keys(Path::new(phai_update::KEYS_DIR))).map_err(|e| e.to_string())?;
    let (product, now) = phai_update::machine();
    let r = list.newest(&product, &now).cloned().ok_or_else(|| format!("{product} {now} is the newest"))?;
    Ok((site, list, r, now))
}

fn now_iso() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    phai_backup::iso_time(s)
}

fn run(args: &[String]) -> Result<(), String> {
    let path_or = |name: &str, default: &str| PathBuf::from(value(args, name).unwrap_or(default));
    match args.first().map(String::as_str) {
        Some("keygen") if args.len() == 2 => {
            // a key that is there is never written over: a release key lost that way cannot be made again
            if Path::new(&args[1]).exists() {
                return Err(format!("{}: there is a key there already; it is never written over", args[1]));
            }
            // the kernel's random (phai_sys::random, getrandom(2) or RtlGenRandom): never zeros or a guess
            let mut seed = [0u8; 32];
            phai_sys::random::fill(&mut seed).map_err(|e| format!("no random bytes: {e}"))?;
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&args[1]).map_err(|e| format!("{}: {e}", args[1]))?;
            use std::io::Write;
            f.write_all(format!("{}\n", phai_crypto::hex(&seed)).as_bytes()).map_err(|e| format!("{}: {e}", args[1]))?;
            println!("{}", phai_crypto::hex(&phai_crypto::ed25519::public_key(&seed)));
            Ok(())
        }
        Some("paper") if args.len() == 3 => {
            let seed = read_seed(&args[1])?;
            std::fs::write(&args[2], paper(&seed, &now_iso())?).map_err(|e| format!("{}: {e}", args[2]))?;
            println!("{}: print it, keep it where the USB stick is not", args[2]);
            Ok(())
        }
        Some("pubkey") if args.len() == 2 => {
            println!("{}", phai_crypto::hex(&phai_crypto::ed25519::public_key(&read_seed(&args[1])?)));
            Ok(())
        }
        Some("make") => {
            let key = read_seed(value(args, "--key").ok_or("--key KEY")?)?;
            let product = value(args, "--product").unwrap_or("server");
            let version = value(args, "--version").ok_or("--version V")?;
            let out = value(args, "--out").ok_or("--out FILE")?;
            let root = args.last().filter(|_| args.len() % 2 == 0).ok_or("the ROOT folder comes last")?;
            let files = files_under(Path::new(root))?;
            let news = match value(args, "--news") {
                Some(f) => news_in(&std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?).map_err(|n| format!("{f} line {n}: LANG WORDS"))?,
                None => phai_update::News::default(),
            };
            let file = phai_update::make_with(&key, product, version, value(args, "--from"), &now_iso(), news, &files).map_err(|e| e.to_string())?;
            std::fs::write(out, &file).map_err(|e| format!("{out}: {e}"))?;
            println!("{out}: {product} {version}, {} files, {} bytes, key {}", files.len(), file.len(), &phai_crypto::hex(&phai_crypto::ed25519::public_key(&key))[..16]);
            Ok(())
        }
        Some("list") => {
            let key = read_seed(value(args, "--key").ok_or("--key KEY")?)?;
            let out = value(args, "--out").ok_or("--out FILE")?;
            let trusted = [phai_crypto::ed25519::public_key(&key)];
            let mut list = Vec::new();
            for f in args[1..].iter().filter(|a| a.ends_with(".phu")) {
                let data = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
                let u = phai_update::read(&data, &trusted).map_err(|e| format!("{f}: {e}"))?;
                let name = Path::new(f).file_name().unwrap_or_default().to_string_lossy();
                if u.manifest.news.0.is_empty() {
                    return Err(format!("{f}: says nothing of what is new (make it with --news)"));
                }
                list.push(phai_update::releases::Release::of(&name, &data, &u.manifest));
            }
            let l = phai_update::releases::Releases { made: now_iso(), list };
            std::fs::write(out, l.sign(&key).map_err(|e| e.to_string())?).map_err(|e| format!("{out}: {e}"))?;
            println!("{out}: {} updates", l.list.len());
            Ok(())
        }
        Some("look") if args.get(1).is_some_and(|a| a == "--brief") => {
            use phai_update::web::{Site, Trouble, CONF};
            let site = Site::of_machine().ok_or_else(|| format!("{CONF}: not an address"))?;
            let list = match site.releases(&phai_update::trusted_keys(Path::new(phai_update::KEYS_DIR))) {
                Ok(l) => l,
                Err(Trouble::Nothing(_)) => return Ok(()),
                Err(e) => return Err(e.to_string()),
            };
            let (product, now) = phai_update::machine();
            let later = later_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
            print!("{}", phai_update::releases::brief(&list, &product, &now, args.get(2).map_or("th", |l| l), &later, unix_now()));
            Ok(())
        }
        Some("later") if args.len() == 2 => {
            let f = later_file().ok_or("HOME is not set")?;
            let said = phai_update::releases::later(&args[1], unix_now()).ok_or_else(|| format!("{}: not a version", args[1]))?;
            f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&f, said)).map_err(|e| format!("{}: {e}", f.display()))
        }
        Some("look") => {
            let (site, list, r, now) = newest()?;
            println!("{} {} (this machine: {now}), {} bytes, from {}", r.product, r.version, r.size, site.host);
            for x in list.since(&r, &now) {
                println!("{}:", x.version);
                x.news.of("en").iter().for_each(|(t, d)| println!("  - {t}{}{d}", if d.is_empty() { "" } else { ": " }));
            }
            Ok(())
        }
        Some("fetch") if args.len() == 2 => {
            let (site, _, r, _) = newest()?;
            let p = site.fetch(&r, Path::new(&args[1]), &|a, b| println!("{a} of {b} bytes"), &std::sync::atomic::AtomicBool::new(false)).map_err(|e| e.to_string())?;
            println!("{}", p.display());
            Ok(())
        }
        #[cfg(unix)]
        Some("send") if args.len() == 2 => {
            let data = std::fs::read(&args[1]).map_err(|e| format!("{}: {e}", args[1]))?;
            let v = phai_update::service::ask(&data, &|d| println!("{d:?}"))?;
            println!("updated to {v}; start the machine again to use all of it");
            Ok(())
        }
        #[cfg(unix)]
        Some("serve") => phai_update::service::serve().map_err(|e| format!("{}: {e}", phai_update::service::SOCKET)),
        Some("check") if args.len() >= 2 => {
            let keys = phai_update::trusted_keys(&path_or("--keys", phai_update::KEYS_DIR));
            let data = std::fs::read(&args[1]).map_err(|e| format!("{}: {e}", args[1]))?;
            let u = phai_update::read(&data, &keys).map_err(|e| e.to_string())?;
            println!("{}: {} {} (from {}), made {}, {} files, all signed and whole", args[1], u.manifest.product, u.manifest.version, u.manifest.from.as_deref().unwrap_or("any"), u.manifest.made, u.files.len());
            Ok(())
        }
        Some("apply") if args.len() >= 2 => {
            let keys = phai_update::trusted_keys(&path_or("--keys", phai_update::KEYS_DIR));
            let data = std::fs::read(&args[1]).map_err(|e| format!("{}: {e}", args[1]))?;
            let u = phai_update::read(&data, &keys).map_err(|e| e.to_string())?;
            let stop = value(args, "--stop-after").map(|n| n.parse::<usize>().map_err(|_| "--stop-after N")).transpose()?;
            phai_update::apply(&u, &path_or("--root", "/"), &path_or("--state", phai_update::STATE_DIR), stop).map_err(|e| e.to_string())?;
            println!("{} {}", if stop.is_some() { "stopped while applying" } else { "applied" }, u.manifest.version);
            Ok(())
        }
        Some("resume") => {
            match phai_update::resume(&path_or("--root", "/"), &path_or("--state", phai_update::STATE_DIR)).map_err(|e| e.to_string())? {
                Some(v) => println!("finished the update to {v}"),
                None => println!("no update was being applied"),
            }
            Ok(())
        }
        #[cfg(unix)]
        Some("bios-next") if args.len() == 1 => phai_update::kernel::ask_setup(Path::new(phai_update::STATE_DIR)).map_err(|e| e.to_string()),
        _ => Err(USAGE.trim_end().into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-update: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2027-01-01, 1.5.7 tried before it went out: the daily jobs came without their right to run, and cron passed over them.
    #[test]
    fn what_runs_keeps_its_right_to_run() {
        for (rel, data) in [("usr/local/bin/phai", &b""[..]), ("etc/init.d/phaid", b""), ("etc/periodic/daily/phai-logs", b"#!/bin/sh\n"), ("etc/local.d/phai.start", b"#!/bin/sh\n"), ("usr/lib/phai/helper", b"\x7fELF\x02")] {
            assert_eq!(super::mode_of(rel, data), 0o755, "{rel}");
        }
        for (rel, data) in [("etc/phai-release", &b"NAME=x\n"[..]), ("etc/phai/services/phaid", b"# a service\n"), ("boot/phai-kernel.efi", b"MZ"), ("etc/empty", b"")] {
            assert_eq!(super::mode_of(rel, data), 0o644, "{rel}");
        }
    }


    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phai-update-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&d);
        d
    }

    #[test]
    fn a_key_is_made_once_and_never_written_over() {
        let k = temp("key");
        let ks = k.to_string_lossy().into_owned();
        run(&["keygen".into(), ks.clone()]).unwrap();
        let first = std::fs::read_to_string(&k).unwrap();
        assert_eq!(first.trim().len(), 64);
        assert_ne!(first.trim(), "0".repeat(64));
        let again = run(&["keygen".into(), ks.clone()]);
        assert!(again.unwrap_err().contains("never written over"));
        assert_eq!(std::fs::read_to_string(&k).unwrap(), first, "the key that was there is kept as it was");
        // two keys made are never the same
        let k2 = temp("key2");
        run(&["keygen".into(), k2.to_string_lossy().into_owned()]).unwrap();
        assert_ne!(std::fs::read_to_string(&k2).unwrap(), first);
        let _ = (std::fs::remove_file(&k), std::fs::remove_file(&k2));
    }

    #[test]
    fn the_paper_holds_the_key_and_what_checks_it() {
        let seed = [7u8; 32];
        let page = paper(&seed, "2026-12-15T00:00:00Z").unwrap();
        let secret = phai_crypto::hex(&seed);
        let public = phai_crypto::hex(&phai_crypto::ed25519::public_key(&seed));
        // the digits in groups of eight, so a person can type them back
        assert!(page.contains(&format!("{} {}", &secret[..8], &secret[8..16])));
        assert!(page.contains(&public[..8]));
        assert!(page.contains("<svg"), "the QR code");
        assert!(page.contains("กุญแจออกรุ่นของไผ่"));
        // the QR carries exactly the 64 digits a key file holds
        let qr = phai_qr::encode(secret.as_bytes(), phai_qr::Level::Q).unwrap().to_svg(4);
        assert!(page.contains(&qr));
    }
}
