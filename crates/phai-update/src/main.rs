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
  phai-update make --key KEY --product server --version V [--from V] --out FILE ROOT
                                    sign every file under ROOT (laid out as on the machine)
  phai-update check FILE [--keys DIR]
                                    check FILE against the keys in DIR (/etc/phai/update-keys)
  phai-update apply FILE [--root DIR] [--state DIR] [--stop-after N]
                                    apply without phaid and without a backup (tests: N renames,
                                    then stop as a power cut would)
  phai-update resume [--root DIR] [--state DIR]
                                    finish an update the journal says was being applied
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
                // what runs is 0755 (bin, sbin, init.d), the rest 0644
                let mode = if rel.contains("/bin/") || rel.contains("/sbin/") || rel.starts_with("etc/init.d/") { 0o755 } else { 0o644 };
                out.push((rel, mode, std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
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
            let file = phai_update::make(&key, product, version, value(args, "--from"), &now_iso(), &files).map_err(|e| e.to_string())?;
            std::fs::write(out, &file).map_err(|e| format!("{out}: {e}"))?;
            println!("{out}: {product} {version}, {} files, {} bytes, key {}", files.len(), file.len(), &phai_crypto::hex(&phai_crypto::ed25519::public_key(&key))[..16]);
            Ok(())
        }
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
