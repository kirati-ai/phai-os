//! `phai-update`: make, check and (for tests) apply Phai's update files (docs/update-format.md).
//! On a machine, `phai update FILE` asks `phaid`, which backs up first. Console words are English.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
phai-update - Phai's signed updates (docs/update-format.md)

Usage:
  phai-update keygen KEY            make a key pair from /dev/urandom; KEY gets the secret (hex),
                                    the public key is printed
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
            let mut seed = [0u8; 32];
            use std::io::Read;
            std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut seed)).map_err(|e| format!("/dev/urandom: {e} (make the key on Linux)"))?;
            if seed == [0; 32] {
                return Err("no random bytes".into());
            }
            std::fs::write(&args[1], format!("{}\n", phai_crypto::hex(&seed))).map_err(|e| format!("{}: {e}", args[1]))?;
            println!("{}", phai_crypto::hex(&phai_crypto::ed25519::public_key(&seed)));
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
