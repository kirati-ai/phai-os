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

/// The host key (phai_ssh::access::host_key, which SSH access also calls as it turns on), said in
/// the log when it was made now.
#[cfg(target_os = "linux")]
fn host_key() -> Result<phai_ssh::keys::HostKey, String> {
    let m = phai_ssh::access::Machine::this();
    let before = phai_ssh::access::state(&m).host;
    let k = phai_ssh::access::host_key(&m)?;
    if before.is_none() {
        eprintln!("phai-ssh: a new host key in {}: {}", phai_ssh::access::HOST_KEYS[1], k.fingerprint());
    }
    Ok(k)
}

/// The door shut, or nobody opened it after a start for it alone: phai-ssh stops itself then. `by`: who had opened it.
#[cfg(target_os = "linux")]
fn door_over(by: &str) {
    static ENDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let m = phai_ssh::access::Machine::this();
    let only = phai_ssh::access::door_only(&m);
    // a start with nothing to shut says nothing; the stop is asked for once
    if (by.is_empty() && !only) || (only && ENDED.swap(true, std::sync::atomic::Ordering::SeqCst)) {
        return;
    }
    phai_ssh::access::door_end(&m, if by.is_empty() { "phai-ssh" } else { by });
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
    let cfg = Arc::new(phai_ssh::server::Config { host: key, sftp_program: me, guard: phai_ssh::guard::Guard::new(), door: phai_ssh::door::Live::new() });
    // the door to a helper let in at the screen; before any other thread (it sets the umask for a moment)
    if port == 22 {
        cfg.door.run(door_over).map_err(|e| format!("{}: {e}", phai_ssh::door::SOCKET))?;
    }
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
