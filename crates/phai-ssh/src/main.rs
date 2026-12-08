//! `phai-ssh`: Phai's SSH server.
//!
//!   phai-ssh [--port N]        listen (port 22) and serve each client in a thread of its own
//!   phai-ssh --fingerprint     the host key's fingerprint, as `ssh` shows it on first contact
//!   phai-ssh --sftp            the SFTP server on stdin/stdout (started by phai-ssh itself)
//!
//! The host key: OpenSSH's /etc/ssh/ssh_host_ed25519_key when it is there (clients see the key
//! they already know); otherwise /etc/phai/ssh_host_ed25519_key, made on the first start.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-ssh: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn run(_: &[String]) -> Result<(), String> {
    Err("phai-ssh serves on Linux".into())
}

#[cfg(target_os = "linux")]
fn host_key() -> Result<phai_ssh::keys::HostKey, String> {
    use phai_ssh::keys::HostKey;
    use std::os::unix::fs::MetadataExt;
    for path in ["/etc/ssh/ssh_host_ed25519_key", "/etc/phai/ssh_host_ed25519_key"] {
        let Ok(m) = std::fs::symlink_metadata(path) else { continue };
        // as sshd: a host key anyone but root may read, or change, is not used (it may be known)
        if m.file_type().is_symlink() || m.uid() != 0 || m.mode() & 0o077 != 0 {
            return Err(format!("{path}: readable or writable by others than root (chmod 600, chown root): not used"));
        }
        if let Ok(t) = std::fs::read_to_string(path) {
            return HostKey::from_openssh(&t).ok_or_else(|| format!("{path}: not an unencrypted ed25519 key"));
        }
    }
    let seed: [u8; 32] = phai_ssh::server::random(32).try_into().unwrap();
    let k = HostKey::from_seed(seed);
    let check = u32::from_be_bytes(phai_ssh::server::random(4).try_into().unwrap());
    let path = "/etc/phai/ssh_host_ed25519_key";
    let _ = std::fs::create_dir_all("/etc/phai");
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(|e| format!("{path}: {e}"))?;
        f.write_all(k.to_openssh("phai-ssh host key", check).as_bytes()).map_err(|e| e.to_string())?;
    }
    eprintln!("phai-ssh: a new host key in {path}: {}", k.fingerprint());
    Ok(k)
}

#[cfg(target_os = "linux")]
fn run(args: &[String]) -> Result<(), String> {
    use std::sync::Arc;
    if args.iter().any(|a| a == "--sftp") {
        return phai_ssh::sftp::serve().map_err(|e| e.to_string());
    }
    let key = host_key()?;
    if args.iter().any(|a| a == "--fingerprint") {
        println!("ED25519 key fingerprint is {}", key.fingerprint());
        return Ok(());
    }
    let port: u16 = args.iter().position(|a| a == "--port").and_then(|i| args.get(i + 1)).and_then(|p| p.parse().ok()).unwrap_or(22);
    let me = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "/usr/local/bin/phai-ssh".into());
    let cfg = Arc::new(phai_ssh::server::Config { host: key, sftp_program: me, guard: phai_ssh::guard::Guard::new() });
    let listener = std::net::TcpListener::bind(("::", port)).or_else(|_| std::net::TcpListener::bind(("0.0.0.0", port))).map_err(|e| format!("port {port}: {e}"))?;
    eprintln!("phai-ssh: listening on port {port}, host key {}", cfg.host.fingerprint());
    // Children are waited for by each session's own thread; none are left as zombies.
    let live = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for s in listener.incoming() {
        let Ok(s) = s else { continue };
        // At most 100 clients at once in all; per address, the guard's limits (MaxStartups and
        // PerSourcePenalties in sshd's words): a refused connection is closed at once, unread.
        if live.load(std::sync::atomic::Ordering::SeqCst) >= 100 {
            continue;
        }
        let Ok(peer) = s.peer_addr() else { continue };
        let ticket = match cfg.guard.admit(peer.ip(), phai_ssh::server::now()) {
            Ok(t) => t,
            Err(why) => {
                // said once a minute at most per kind, so a flood does not fill the log
                static SAID: std::sync::Mutex<[u64; 3]> = std::sync::Mutex::new([0; 3]);
                let (i, what) = match why {
                    phai_ssh::guard::Refused::Penalised(_) => (0, "shut out for failed logins"),
                    phai_ssh::guard::Refused::TooMany => (1, "too many connections waiting to log in"),
                    phai_ssh::guard::Refused::Busy => (2, "busy"),
                };
                let now = phai_ssh::server::now();
                let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
                if now >= said[i] + 60 {
                    said[i] = now;
                    eprintln!("phai-ssh {peer}: refused: {what}");
                }
                continue;
            }
        };
        let cfg = cfg.clone();
        let live = live.clone();
        live.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(move || {
            // A panic in one connection ends that connection only (its ticket is given back as
            // it is dropped, unwinding included).
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| phai_ssh::server::serve(s, cfg, ticket)));
            live.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        });
    }
    Ok(())
}
