//! `phaid`: the one daemon of a Phai machine (docs/blueprint.md 2.2, milestone ก2).
//!
//! It listens on `/run/phaid.sock` (root only), answers the commands of docs/ipc.md and refuses
//! every other one. It also answers the admin pages of docs/admin.md over HTTP (port 80) and the
//! machine's name on the LAN by mDNS (`web`). OpenRC's supervise-daemon starts it and starts it again if it stops
//! (`/etc/init.d/phaid`). Console words are English (CLAUDE.md).

use phai_ipc::status::{self, Daemon};
use phai_ipc::{Code, Fault, Request};
use phai_json::Value;

/// What answers `status` (the machine now) and what does `backup` and `restore` (the real
/// work, or a stand-in in the tests).
#[cfg_attr(not(unix), allow(dead_code))]
struct Work<'a> {
    machine: &'a dyn Fn() -> Result<Value, String>,
    job: &'a dyn Fn(&Request) -> Result<Value, Fault>,
    /// phai-link's commands (`link`).
    office: &'a dyn Fn(&Request) -> Result<Value, Fault>,
    /// The directory's commands (`dir`).
    dir: &'a dyn Fn(&Request) -> Result<Value, Fault>,
    /// เพิ่มบริการ's commands (`services`).
    services: &'a dyn Fn(&Request) -> Result<Value, Fault>,
    /// The network cards' settings (`net`).
    net: &'a dyn Fn(&Request) -> Result<Value, Fault>,
    /// The machine's name (`hostname`).
    host: &'a dyn Fn(&Request) -> Result<Value, Fault>,
    programs: &'a dyn Fn(&Request) -> Result<Value, Fault>,
    disk: &'a dyn Fn(&Request) -> Result<Value, Fault>,
    /// SSH access (`ssh-*`, ssh_access.rs).
    ssh: &'a dyn Fn(&Request) -> Result<Value, Fault>,
}

/// The reply to one request's body: what the protocol and the command make of it.
#[cfg_attr(not(unix), allow(dead_code))]
fn answer(body: &str, work: &Work) -> String {
    let req = match phai_ipc::parse_request(body) {
        Ok(r) => r,
        Err((id, fault)) => return phai_ipc::reply_err(id, &fault),
    };
    match run(&req, work) {
        Ok(data) => phai_ipc::reply_ok(Some(req.id), data),
        Err(fault) => phai_ipc::reply_err(Some(req.id), &fault),
    }
}

/// One command of docs/ipc.md section 5. `parse_request` has refused every other name already;
/// the last arm stays so a name added to the list without its code is an error, never a guess.
#[cfg_attr(not(unix), allow(dead_code))]
fn run(req: &Request, work: &Work) -> Result<Value, Fault> {
    match req.cmd.as_str() {
        "ping" => Ok(Value::Object(vec![])),
        "version" => Ok(Value::object([("phaid", Value::from(env!("CARGO_PKG_VERSION"))), ("protocol", Value::from(phai_ipc::VERSION))])),
        "status" => (work.machine)().map_err(|e| Fault::new(Code::Failed, e)),
        "history" => Ok(history::json()),
        "backup" | "restore" | "update" => (work.job)(req),
        "office-pin" | "office-machines" | "office-remove" | "office-join" | "office-sign-in" | "office-password" | "office-leave" | "office-find" | "office-sign-out" | "cert-revoke" | "cert-issue" | "ca-step" => (work.office)(req),
        "dir-show" | "dir-change" | "dir-access" => (work.dir)(req),
        "services" | "service-on" | "service-off" => (work.services)(req),
        "net-set" => (work.net)(req),
        "set-hostname" => (work.host)(req),
        "program-remove" => (work.programs)(req),
        // the backups' keys share the recovery key the disk page makes and keeps (disk.rs)
        "disk-state" | "disk-recovery-key" | "disk-recovery-kept" | "disk-recovery-save" | "disk-encrypt" | "disk-decrypt" | "disk-recovery-new" | "disk-cancel" | "backup-keys" | "backup-recovery-set" => (work.disk)(req),
        "ssh-state" | "ssh-on" | "ssh-off" | "ssh-key-make" | "ssh-key-add" | "ssh-key-remove" | "ssh-door" => (work.ssh)(req),
        other => Err(Fault::new(Code::UnknownCommand, format!("no command {other:?}"))),
    }
}

mod apps;
mod backup_keys;
mod desk;
mod desk_centre;
mod dir;
mod disk;
mod acme;
mod ca_move;
mod files;
mod firewall;
mod history;
mod hostname;
mod link;
mod mail;
mod net;
mod office_fs;
mod per_address;
mod print;
mod remove;
mod services;
mod site;
mod sql;
mod ssh_access;
mod vpn;
#[cfg(unix)]
mod web;
#[cfg(unix)]
mod https;

/// `phaid`'s own part of `status`: from `/proc/self/status` (`VmRSS: 1100 kB`).
pub(crate) fn daemon_now(proc_self_status: &str) -> Daemon {
    let rss_kib = phai_sys::parse_status(&proc_self_status.replace(':', "="))
        .get("VmRSS")
        .and_then(|v| v.split_whitespace().next().and_then(|n| n.parse().ok()))
        .unwrap_or(0);
    Daemon { version: env!("CARGO_PKG_VERSION").to_string(), pid: std::process::id(), rss_kib }
}

/// The machine now, as `status` data.
#[cfg_attr(not(unix), allow(dead_code))]
fn machine_now() -> Result<Value, String> {
    let m = phai_sys::Machine::read().map_err(|e| e.to_string())?;
    let me = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    Ok(status::to_value(&m, Some(&daemon_now(&me))))
}

/// One backup or restore at a time; a second one is told so.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg_attr(not(unix), allow(dead_code))]
fn arg<'a>(req: &'a Request, name: &str) -> Option<&'a Value> {
    req.args.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

#[cfg_attr(not(unix), allow(dead_code))]
fn text_arg<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    arg(req, name).and_then(Value::as_str)
}

#[cfg_attr(not(unix), allow(dead_code))]
fn report_value(r: &phai_backup::Report) -> Value {
    let skipped = r.skipped.iter().map(|s| Value::object([("path", Value::from(s.path.as_str())), ("why", Value::from(s.why.as_str()))])).collect();
    Value::object([
        ("file", Value::from(r.file.to_string_lossy().as_ref())),
        ("files", Value::from(r.files)),
        ("dirs", Value::from(r.dirs)),
        ("links", Value::from(r.links)),
        ("bytes", Value::from(r.bytes)),
        ("size", Value::from(r.size)),
        ("skipped", Value::Array(skipped)),
        ("changed", Value::Array(r.changed.iter().map(|c| Value::from(c.as_str())).collect())),
        ("sealed", Value::from(r.file.to_string_lossy().ends_with(phai_backup::seal::SUFFIX))),
        ("sealed_old", Value::Array(r.sealed_old.iter().map(|p| Value::from(p.to_string_lossy().as_ref())).collect())),
        ("seal_failed", Value::Array(r.seal_failed.iter().map(|c| Value::from(c.as_str())).collect())),
    ])
}

/// `data` with `ms`, the milliseconds since `started`, added.
#[cfg_attr(not(unix), allow(dead_code))]
fn with_ms(data: Value, started: std::time::Instant) -> Value {
    match data {
        Value::Object(mut m) => {
            m.push(("ms".to_string(), Value::from(started.elapsed().as_millis() as u64)));
            Value::Object(m)
        }
        other => other,
    }
}

/// `backup` and `restore` (docs/ipc.md section 5, docs/backup-format.md).
#[cfg_attr(not(unix), allow(dead_code))]
fn job_now(req: &Request) -> Result<Value, Fault> {
    let Ok(_one) = BUSY.try_lock() else { return Err(Fault::new(Code::Failed, "busy: a backup, restore or update is already running")) };
    let started = std::time::Instant::now();
    match req.cmd.as_str() {
        "backup" => {
            let nightly = arg(req, "nightly").and_then(Value::as_bool) == Some(true);
            let r = backup_now(req, nightly, started);
            if nightly {
                // each night's result for the dashboard (history.rs), a failure too
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                history::night_done(std::path::Path::new(history::NIGHTS_FILE), now, &r);
            }
            r
        }
        "restore" => restore_now(req, started),
        "update" => update_now(req, started),
        other => Err(Fault::new(Code::UnknownCommand, format!("no command {other:?}"))),
    }
}

/// `backup`: one now, or the nightly one (labelled, the oldest pruned).
#[cfg_attr(not(unix), allow(dead_code))]
fn backup_now(req: &Request, nightly: bool, started: std::time::Instant) -> Result<Value, Fault> {
    let failed = |e: phai_backup::Error| Fault::new(Code::Failed, e.to_string());
    let to = text_arg(req, "to").unwrap_or(phai_backup::DEFAULT_DEST);
    let mut o = phai_backup::Options::machine(to).map_err(failed)?;
    if nightly {
        o.label = "-nightly".into();
    }
    let r = phai_backup::backup(&o).map_err(failed)?;
    let mut v = report_value(&r);
    if nightly {
        // the last 7 nights are kept (milestone ก7)
        let gone = phai_backup::prune(std::path::Path::new(to), "-nightly", phai_backup::NIGHTS).map_err(|e| Fault::new(Code::Failed, format!("{to}: {e}")))?;
        if let Value::Object(m) = &mut v {
            m.push(("removed".into(), Value::Array(gone.iter().map(|p| Value::from(p.to_string_lossy().as_ref())).collect())));
        }
    }
    Ok(with_ms(v, started))
}

/// `restore` (or its check).
#[cfg_attr(not(unix), allow(dead_code))]
fn restore_now(req: &Request, started: std::time::Instant) -> Result<Value, Fault> {
    let failed = |e: phai_backup::Error| Fault::new(Code::Failed, e.to_string());
    let file = std::path::PathBuf::from(text_arg(req, "file").unwrap_or_default());
    // the machine's keys, and a recovery key typed for a backup from another machine
    let keys = backup_keys::opening(std::path::Path::new(phai_backup::seal::KEYS), text_arg(req, "recovery"))?;
    if arg(req, "check").and_then(Value::as_bool) == Some(true) {
        let c = phai_backup::check_with(&file, &keys).map_err(failed)?;
        let data = Value::object([
            ("file", Value::from(file.to_string_lossy().as_ref())),
            ("made", Value::from(c.info.made.as_str())),
            ("host", Value::from(c.info.host.as_str())),
            ("files", Value::from(c.files.len() as u64)),
            ("dirs", Value::from(c.dirs)),
            ("links", Value::from(c.links)),
            ("bytes", Value::from(c.bytes)),
            ("sealed", Value::from(phai_backup::seal::is_sealed(&file).unwrap_or(false))),
        ]);
        return Ok(with_ms(data, started));
    }
    let root = std::path::PathBuf::from(text_arg(req, "root").unwrap_or("/"));
    let to = match text_arg(req, "to") {
        Some(t) => std::path::PathBuf::from(t),
        None => file.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| phai_backup::DEFAULT_DEST.into()),
    };
    // the backup made first is sealed for this machine's own keys
    let seal_for = phai_backup::seal::Keyring::with_machine(std::path::Path::new(phai_backup::seal::KEYS)).map_err(|e| Fault::new(Code::Failed, format!("{}: {e}", phai_backup::seal::KEYS)))?.sealing();
    let r = phai_backup::restore_with(&file, &root, &to, phai_backup::now(), &keys, &seal_for).map_err(failed)?;
    let data = Value::object([
        ("file", Value::from(file.to_string_lossy().as_ref())),
        ("before", report_value(&r.before)),
        ("files", Value::from(r.files)),
        ("dirs", Value::from(r.dirs)),
        ("links", Value::from(r.links)),
        ("bytes", Value::from(r.bytes)),
    ]);
    Ok(with_ms(data, started))
}

/// `update` (docs/update-format.md 4): everything checked, a backup made, then applied; phaid
/// starts again afterwards, as its own file may be new.
#[cfg_attr(not(unix), allow(dead_code))]
fn update_now(req: &Request, started: std::time::Instant) -> Result<Value, Fault> {
    let failed = |m: String| Fault::new(Code::Failed, m);
    let file = text_arg(req, "file").unwrap_or_default().to_string();
    let data = std::fs::read(&file).map_err(|e| failed(format!("{file}: {e}")))?;
    let info = |u: &phai_update::Update, now: &str, extra: Vec<(&'static str, Value)>| {
        let mut v = vec![
            ("file", Value::from(file.as_str())),
            ("version", Value::from(u.manifest.version.as_str())),
            ("from", Value::from(now)),
            ("files", Value::from(u.files.len() as u64)),
            ("key", Value::from(&phai_crypto::hex(&u.key)[..16])),
        ];
        v.extend(extra);
        v.push(("ms", Value::from(started.elapsed().as_millis() as u64)));
        Value::object(v)
    };
    if arg(req, "check").and_then(Value::as_bool) == Some(true) {
        let (u, now) = phai_update::for_this_machine(&data).map_err(|e| failed(e.to_string()))?;
        return Ok(info(&u, &now, vec![]));
    }
    // checked, backed up first always (blueprint section 4, ก6), applied; one at a time with phai-update's service
    let (u, now, before) = phai_update::install(&data, &|_| {}).map_err(|e| failed(e.to_string()))?;
    eprintln!("phaid: updated to {} with key {}; starting again", u.manifest.version, &phai_crypto::hex(&u.key)[..16]);
    // the answer goes out first; then the init that runs the machine (phai-init, or OpenRC on the
    // way back) starts the new phaid
    let again = format!("sleep 1; {}", phai_sys::init::restart_command("phaid"));
    let _ = std::process::Command::new("/bin/sh").args(["-c", &again]).env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").spawn();
    Ok(info(&u, &now, vec![("before", report_value(&before))]))
}

#[cfg(unix)]
mod serve {
    use super::{answer, dir, disk, hostname, job_now, link, machine_now, net, remove, services, ssh_access, Work};
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::Duration;

    #[repr(C)]
    struct Ucred {
        pid: i32,
        uid: u32,
        gid: u32,
    }

    extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, value: *mut Ucred, len: *mut u32) -> i32;
        fn umask(mask: u32) -> u32;
    }

    /// Linux's `SOL_SOCKET` and `SO_PEERCRED` (asm-generic/socket.h).
    const SOL_SOCKET: i32 = 1;
    const SO_PEERCRED: i32 = 17;

    /// The user id of the process at the other end of `s` (`SO_PEERCRED`, socket(7)).
    fn peer_uid(s: &UnixStream) -> io::Result<u32> {
        let mut cred = Ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
        let mut len = std::mem::size_of::<Ucred>() as u32;
        // SAFETY: the kernel writes at most `len` bytes into `cred`, a plain C struct of that
        // size that lives for the whole call; `s` keeps the descriptor open.
        let r = unsafe { getsockopt(s.as_raw_fd(), SOL_SOCKET, SO_PEERCRED, &mut cred, &mut len) };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(cred.uid)
    }

    /// The socket at `path`: a stale one removed, made under umask 077 so it is never open to
    /// others, then set to 0600 (docs/ipc.md section 1).
    fn listen(path: &str) -> io::Result<UnixListener> {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        // SAFETY: umask only sets the process's file-creation mask; it cannot fail.
        let old = unsafe { umask(0o077) };
        let l = UnixListener::bind(path);
        // SAFETY: as above, putting the mask back.
        unsafe { umask(old) };
        let l = l?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(l)
    }

    /// Requests on one connection, one reply each, until the other side closes, is silent for
    /// 5 seconds, or sends a frame that is not a frame.
    fn talk(mut s: UnixStream) {
        match peer_uid(&s) {
            Ok(0) => {}
            Ok(uid) => {
                eprintln!("phaid: refused a connection from uid {uid}");
                return;
            }
            Err(e) => {
                eprintln!("phaid: no credentials for a connection: {e}");
                return;
            }
        }
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        loop {
            match phai_ipc::read_frame(&mut s) {
                Ok(None) | Err(_) => return,
                Ok(Some(Err(fault))) => {
                    let _ = phai_ipc::write_frame(&mut s, &phai_ipc::reply_err(None, &fault));
                    return;
                }
                Ok(Some(Ok(body))) => {
                    let work = Work { machine: &machine_now, job: &job_now, office: &link::command, dir: &dir::command, services: &services::command, net: &net::command, host: &hostname::command, programs: &remove::command, disk: &disk::command, ssh: &ssh_access::command };
                    if phai_ipc::write_frame(&mut s, &answer(&body, &work)).is_err() {
                        return;
                    }
                }
            }
        }
    }

    pub fn main(path: &str) -> io::Result<()> {
        let l = listen(path)?;
        eprintln!("phaid {}: listening on {path}", env!("CARGO_PKG_VERSION"));
        crate::services::rename_old_names();
        for conn in l.incoming() {
            match conn {
                // Each connection on its own thread, so `status` answers while a backup runs.
            Ok(s) => {
                if let Err(e) = std::thread::Builder::new().stack_size(256 << 10).spawn(move || talk(s)) {
                    eprintln!("phaid: no thread for a connection: {e}");
                }
            }
                Err(e) => eprintln!("phaid: accept: {e}"),
            }
        }
        Ok(())
    }
}

/// A Desktop (`VARIANT_ID=desktop` in /etc/phai-release): its phaid opens no network port unless asked.
fn network_off_by_default(phai_release: Option<&str>) -> bool {
    phai_sys::edition(phai_release) == "desktop"
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("phaid {}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str);
    // `--socket PATH`, for a test beside the real one.
    let path = value("--socket").unwrap_or(phai_ipc::SOCKET);
    // One phaid for both editions (the owner, 2026-12-21: "ต้องเป็นชุดเดียวกัน"); what differs, and why: a
    // Desktop serves nobody and has no firewall, so by default its phaid opens no port on the network (no
    // admin pages, no phai-link, no mDNS) and answers only its root-only socket.
    let desktop = network_off_by_default(std::fs::read_to_string("/etc/phai-release").ok().as_deref());
    // `--http ADDR` (docs/admin.md 1), `--http none` for no pages; `--no-mdns`.
    let http = match value("--http") {
        Some("none") => None,
        Some(a) => Some(a),
        None if desktop => None,
        None => Some("0.0.0.0:80"),
    };
    #[cfg(unix)]
    {
        // an update a power cut stopped is finished before anything else (docs/update-format.md 4)
        match phai_update::service::resume_machine() {
            Ok(Some(v)) => eprintln!("phaid: finished the update to {v} that was stopped"),
            Ok(None) => {}
            Err(e) => eprintln!("phaid: finishing a stopped update: {e}"),
        }
        // a program taken off that an update brought again goes again
        remove::again();
        web::start(http, !desktop && !args.iter().any(|a| a == "--no-mdns"));
        // `--link ADDR` ("none" for none): phai-link's port (docs/link.md)
        match value("--link") {
            Some("none") => {}
            Some(a) => link::start(a),
            None if desktop => {}
            None => link::start(&format!("[::]:{}", link::PORT)),
        }
        // the dashboard's charts: the last hour, a minute (history.rs)
        history::start();
        // a Desktop in an office keeps its authority fresh (บร3)
        desk::keep_ca();
        // the database role's service file, certificate and firewall line as sql.conf says (docs/sql.md)
        sql::start();
        // the shares of people still signed in, mounted again after phaid started again
        office_fs::restore();
        if let Err(e) = serve::main(path) {
            eprintln!("phaid: {path}: {e}");
            return std::process::ExitCode::FAILURE;
        }
        std::process::ExitCode::SUCCESS
    }
    #[cfg(not(unix))]
    {
        eprintln!("phaid runs on Linux (it would listen on {path}, pages on {http:?})");
        std::process::ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Result<Value, String> {
        Ok(Value::object([("hostname", Value::from("phai"))]))
    }

    fn job(req: &Request) -> Result<Value, Fault> {
        Ok(Value::object([("cmd", Value::from(req.cmd.as_str()))]))
    }

    fn reply(body: &str) -> phai_ipc::Reply {
        phai_ipc::parse_reply(&answer(body, &Work { machine: &data, job: &job, office: &job, dir: &job, services: &job, net: &job, host: &job, programs: &job, disk: &job, ssh: &job })).unwrap()
    }

    /// One phaid, both editions: a Desktop's opens no network port by default, a Server's (or an old
    /// file without the edition) does.
    #[test]
    fn a_desktop_s_phaid_answers_its_socket_alone() {
        assert!(network_off_by_default(Some("NAME=\"Phai Desktop\"\nVARIANT_ID=desktop\n")));
        assert!(!network_off_by_default(Some("VARIANT_ID=server\n")));
        assert!(!network_off_by_default(None));
    }

    #[test]
    fn the_three_commands() {
        assert_eq!(reply(&phai_ipc::request(1, "ping")).result.unwrap(), Value::Object(vec![]));
        let v = reply(&phai_ipc::request(2, "version")).result.unwrap();
        assert_eq!(v.get("phaid").and_then(Value::as_str), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(v.get("protocol").and_then(Value::as_u64), Some(1));
        let r = reply(&phai_ipc::request(3, "status"));
        assert_eq!(r.id, Some(3));
        assert_eq!(r.result.unwrap().get("hostname").and_then(Value::as_str), Some("phai"));
    }

    #[test]
    fn everything_else_is_refused() {
        let r = reply(r#"{"v":1,"id":9,"cmd":"reboot"}"#);
        assert_eq!(r.id, Some(9));
        assert_eq!(r.result.unwrap_err().code, Code::UnknownCommand);
        assert_eq!(reply("{oops").result.unwrap_err().code, Code::BadJson);
        assert_eq!(reply(r#"{"v":1,"id":1,"cmd":"status","args":{"x":1}}"#).result.unwrap_err().code, Code::BadArgs);
        let failing = |_: &str| -> Result<Value, String> { Err("no /proc".into()) };
        let r = phai_ipc::parse_reply(&answer(&phai_ipc::request(4, "status"), &Work { machine: &|| failing(""), job: &job, office: &job, dir: &job, services: &job, net: &job, host: &job, programs: &job, disk: &job, ssh: &job })).unwrap();
        assert_eq!(r.result.unwrap_err(), Fault::new(Code::Failed, "no /proc"));
    }

    #[test]
    fn every_listed_command_has_its_code() {
        for cmd in phai_ipc::COMMANDS {
            let args = phai_ipc::required_args(cmd).iter().map(|a| (a.to_string(), Value::from("x"))).collect();
            let r = reply(&phai_ipc::request_with(1, cmd, args));
            assert!(r.result.is_ok(), "{cmd} answers");
        }
    }

    #[test]
    fn its_own_memory_from_proc() {
        let d = daemon_now("Name:\tphaid\nVmPeak:\t   2000 kB\nVmRSS:\t    1100 kB\nThreads:\t1\n");
        assert_eq!(d.rss_kib, 1100);
        assert_eq!(d.pid, std::process::id());
        assert_eq!(daemon_now("").rss_kib, 0, "no /proc: zero, not a failure");
    }
}

/// A machine's name as its certificate says it (`NAME.local`, บร4), from the name it joined under:
/// letters, digits and hyphens, at most 63, or none.
pub fn machine_dns(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_lowercase();
    (!n.is_empty() && n.len() <= 63 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !n.starts_with('-') && !n.ends_with('-')).then(|| format!("{n}.local"))
}
