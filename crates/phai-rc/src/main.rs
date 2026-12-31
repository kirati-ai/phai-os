//! `phai-rc`: Phai's OpenRC commands, one program (called by its own name or as a link):
//!
//!   phai-rc run /etc/init.d/NAME ACTION   as openrc-run: start, stop, restart, status, extras
//!   rc-service NAME ACTION | -l | -e NAME  a service: Phai's ask phai-init, Alpine's run their script
//!   rc-update add|del NAME [LEVEL] | show
//!   rc-status                             every runlevel's services and their state
//!   checkpath ...                         (openrc-run(8)) for the scripts
//!
//! Internal, for the prelude: `phai-rc daemon start|stop|status ...`, `phai-rc supervise ...`,
//! `phai-rc started NAME`.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let me = args.first().map(|a| a.rsplit('/').next().unwrap_or(a).to_string()).unwrap_or_default();
    let rest: Vec<String> = args.iter().skip(1).cloned().collect();
    // as rc-service, rc-update, rc-status (links in /usr/local/sbin): Phai's only under phai-init
    #[cfg(target_os = "linux")]
    if let Some(own) = phai_rc::openrc_own(&me) {
        // not by process 1's name: on Phai Kernel that is the kernel's own and phai-init is its child, so every service asked for went
        // to OpenRC, which had started none (the Dell, 2026-12-29). The services' own scripts look at the same file.
        let under_phai = std::path::Path::new(&format!("{}/ctl", phai_init::STATE)).exists();
        if !under_phai {
            use std::os::unix::process::CommandExt;
            let e = std::process::Command::new(own).args(&rest).exec();
            eprintln!("{me}: {own}: {e}");
            return ExitCode::FAILURE;
        }
    }
    let r: Result<i32, String> = match me.as_str() {
        "rc-service" => linux::rc_service(&rest),
        "rc-update" => linux::rc_update(&rest),
        "rc-status" => linux::rc_status(),
        "checkpath" => linux::checkpath(&rest),
        "openrc-run" => linux::run_script(rest.first().map(String::as_str).unwrap_or(""), rest.get(1).map(String::as_str).unwrap_or("")),
        _ => match rest.first().map(String::as_str) {
            Some("run") => linux::run_script(rest.get(1).map(String::as_str).unwrap_or(""), rest.get(2).map(String::as_str).unwrap_or("")),
            Some("service") => linux::rc_service(&rest[1..]),
            Some("update") => linux::rc_update(&rest[1..]),
            Some("status") => linux::rc_status(),
            Some("checkpath") => linux::checkpath(&rest[1..]),
            Some("daemon") => linux::daemon(&rest[1..]),
            Some("supervise") => linux::supervise(&rest[1..]),
            Some("started") => Ok(if linux::is_started(rest.get(1).map(String::as_str).unwrap_or("")) { 0 } else { 1 }),
            Some("depend") => linux::depend(rest.get(1).map(String::as_str).unwrap_or("")),
            _ => Err("usage: phai-rc run SCRIPT ACTION | service NAME ACTION | update add|del NAME [LEVEL] | status".into()),
        },
    };
    match r {
        Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
        Err(e) => {
            eprintln!("{me}: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod linux {
    fn no() -> Result<i32, String> {
        Err("runs on Linux".into())
    }
    pub fn rc_service(_: &[String]) -> Result<i32, String> {
        no()
    }
    pub fn rc_update(_: &[String]) -> Result<i32, String> {
        no()
    }
    pub fn rc_status() -> Result<i32, String> {
        no()
    }
    pub fn checkpath(_: &[String]) -> Result<i32, String> {
        no()
    }
    pub fn run_script(_: &str, _: &str) -> Result<i32, String> {
        no()
    }
    pub fn daemon(_: &[String]) -> Result<i32, String> {
        no()
    }
    pub fn supervise(_: &[String]) -> Result<i32, String> {
        no()
    }
    pub fn depend(_: &str) -> Result<i32, String> {
        no()
    }
    pub fn is_started(_: &str) -> bool {
        false
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use phai_rc::{extra_commands, firewall_refresh, parse_checkpath, parse_depend, phai_status, plan, retry_schedule, runlevel_change, depend_shell, PRELUDE};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
        fn setsid() -> i32;
        fn setgid(gid: u32) -> i32;
        fn setuid(uid: u32) -> i32;
        fn setgroups(n: usize, list: *const u32) -> i32;
        fn umask(mask: u32) -> u32;
        fn chown(path: *const u8, uid: u32, gid: u32) -> i32;
        fn mkfifo(path: *const u8, mode: u32) -> i32;
        fn getpid() -> i32;
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    }

    const STATE: &str = "/run/phai-rc";
    const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

    fn me() -> String {
        std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "/usr/local/bin/phai-rc".into())
    }

    fn valid(name: &str) -> bool {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(&b)) && name != "." && name != ".."
    }

    /// Started by phai-rc, or by OpenRC (its state, /run/openrc/started: a machine booted by
    /// OpenRC, or the one release both are in the box).
    pub fn is_started(name: &str) -> bool {
        valid(name) && (std::path::Path::new(&format!("{STATE}/started/{name}")).exists() || std::fs::symlink_metadata(format!("/run/openrc/started/{name}")).is_ok())
    }

    fn mark(name: &str, started: bool) {
        let p = format!("{STATE}/started/{name}");
        if started {
            let _ = std::fs::create_dir_all(format!("{STATE}/started"));
            let _ = std::fs::write(p, b"");
        } else {
            let _ = std::fs::remove_file(p);
        }
    }

    /// openrc-run: the script's phases for `action`, in sh with Phai's prelude; the conf.d file
    /// first, as OpenRC reads it.
    pub fn run_script(script: &str, action: &str) -> Result<i32, String> {
        let name = script.rsplit('/').next().unwrap_or("").to_string();
        if !valid(&name) || !script.starts_with('/') {
            return Err(format!("not a script: {script}"));
        }
        let text = std::fs::read_to_string(script).map_err(|e| format!("{script}: {e}"))?;
        let extra = extra_commands(&text);
        let phases = plan(action, &extra).ok_or_else(|| format!("{name}: no action {action} (start, stop, restart, status{}{})", if extra.is_empty() { "" } else { ", " }, extra.join(", ")))?;
        if action == "start" && is_started(&name) {
            println!(" * {name}: already started");
            return Ok(0);
        }
        if action == "stop" && !is_started(&name) {
            println!(" * {name}: already stopped");
            return Ok(0);
        }
        let mut body = format!("{PRELUDE}\n[ -f /etc/conf.d/{name} ] && . /etc/conf.d/{name}\n[ -f /etc/rc.conf ] && . /etc/rc.conf\n. '{script}'\n");
        for p in &phases {
            body.push_str(&format!("{p} || exit $?\n"));
        }
        if phases.is_empty() {
            body.push_str(&format!("{action} || exit $?\n"));
        }
        let status = Command::new("/bin/sh")
            .args(["-c", &body])
            .env("PATH", PATH)
            .env("PHAI_RC", me())
            .env("SVCNAME", &name)
            .env("RC_SVCNAME", &name)
            .env("RC_CMD", action)
            .env("RC_RUNLEVEL", std::fs::read_to_string("/run/openrc/softlevel").unwrap_or_else(|_| "default".into()).trim())
            .status()
            .map_err(|e| format!("sh: {e}"))?;
        let code = status.code().unwrap_or(1);
        match (action, code) {
            ("start" | "restart", 0) => mark(&name, true),
            ("stop", 0) => mark(&name, false),
            _ => {}
        }
        Ok(code)
    }

    pub fn depend(script: &str) -> Result<i32, String> {
        let out = Command::new("/bin/sh").args(["-c", &depend_shell(script)]).env("PATH", PATH).env("PHAI_RC", me()).stderr(Stdio::null()).output().map_err(|e| e.to_string())?;
        let d = parse_depend(&String::from_utf8_lossy(&out.stdout));
        println!("need {}\nuse {}\nafter {}\nbefore {}\nprovide {}", d.need.join(" "), d.use_.join(" "), d.after.join(" "), d.before.join(" "), d.provide.join(" "));
        Ok(0)
    }

    /// There and not ended: a zombie waits only for its parent (PID 1, busy with this very
    /// script) to reap it, so it counts as stopped.
    fn alive(pid: i32) -> bool {
        // SAFETY: kill(2) with signal 0 only asks whether the process is there.
        pid > 0 && unsafe { kill(pid, 0) } == 0 && !std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|t| phai_rc::proc_state(&t)).is_some_and(|c| c == 'Z' || c == 'X')
    }

    fn read_pid(pidfile: &str) -> Option<i32> {
        std::fs::read_to_string(pidfile).ok()?.trim().parse().ok()
    }

    /// user[:group] as numbers, from /etc/passwd and /etc/group.
    fn ids(spec: &str) -> Option<(u32, u32)> {
        let (u, g) = spec.split_once(':').map(|(a, b)| (a, Some(b))).unwrap_or((spec, None));
        let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
        let line = passwd.lines().find(|l| l.split(':').next() == Some(u) || l.split(':').nth(2) == Some(u))?;
        let f: Vec<&str> = line.split(':').collect();
        let uid = f.get(2)?.parse().ok()?;
        let mut gid = f.get(3)?.parse().ok()?;
        if let Some(g) = g.filter(|g| !g.is_empty()) {
            let groups = std::fs::read_to_string("/etc/group").ok()?;
            gid = groups.lines().find_map(|l| {
                let f: Vec<&str> = l.split(':').collect();
                (f.first() == Some(&g) || f.get(2) == Some(&g)).then(|| f.get(2)?.parse().ok()).flatten()
            })?;
        }
        Some((uid, gid))
    }

    struct Spec {
        user: Option<(u32, u32)>,
        dir: String,
        out: String,
        err: String,
        umask: Option<u32>,
        cmd: Vec<String>,
    }

    fn command(s: &Spec, detach: bool) -> Command {
        let mut c = Command::new(&s.cmd[0]);
        c.args(&s.cmd[1..]).stdin(Stdio::null());
        let open = |p: &str| std::fs::OpenOptions::new().create(true).append(true).open(p).ok();
        match open(if s.out.is_empty() { "/dev/null" } else { &s.out }) {
            Some(f) => c.stdout(f),
            None => c.stdout(Stdio::null()),
        };
        match open(if s.err.is_empty() { if s.out.is_empty() { "/dev/null" } else { &s.out } } else { &s.err }) {
            Some(f) => c.stderr(f),
            None => c.stderr(Stdio::null()),
        };
        if !s.dir.is_empty() {
            c.current_dir(&s.dir);
        }
        let (user, mask) = (s.user, s.umask);
        // SAFETY: only async-signal-safe calls between fork and exec: setsid, umask, setgroups,
        // setgid, setuid (groups and gid before uid, so the user cannot keep root).
        unsafe {
            c.pre_exec(move || {
                if detach {
                    setsid();
                }
                if let Some(m) = mask {
                    umask(m);
                }
                if let Some((uid, gid)) = user {
                    let g = [gid];
                    if setgroups(1, g.as_ptr()) != 0 || setgid(gid) != 0 || setuid(uid) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        c
    }

    /// `daemon start NAME PIDFILE SUPERVISOR BG USER DIR OUT ERR RDELAY RMAX UMASK -- CMD...`,
    /// `daemon stop NAME PIDFILE RETRY`, `daemon status NAME PIDFILE`.
    pub fn daemon(a: &[String]) -> Result<i32, String> {
        let get = |i: usize| a.get(i).cloned().unwrap_or_default();
        match a.first().map(String::as_str) {
            Some("start") => {
                let sep = a.iter().position(|x| x == "--").ok_or("daemon start: no --")?;
                let cmd: Vec<String> = a[sep + 1..].to_vec();
                if cmd.is_empty() {
                    return Err("daemon start: no command".into());
                }
                let (name, pidfile, supervisor, bg) = (get(1), get(2), get(3), get(4));
                if let Some(pid) = read_pid(&pidfile).filter(|p| alive(*p)) {
                    eprintln!("{name} is already running ({pid})");
                    return Ok(0);
                }
                let spec = Spec {
                    user: if get(5).is_empty() { None } else { Some(ids(&get(5)).ok_or_else(|| format!("no user {}", get(5)))?) },
                    dir: get(6),
                    out: get(7),
                    err: get(8),
                    umask: u32::from_str_radix(&get(11), 8).ok(),
                    cmd,
                };
                if supervisor == "supervise-daemon" {
                    // A small supervisor of our own: it starts the program and starts it again
                    // when it ends; the pid file holds the supervisor's pid.
                    let mut sup = Command::new(me());
                    sup.args(["supervise", &name, &pidfile, &get(9), &get(10), &get(5), &get(6), &get(7), &get(8), &get(11), "--"]).args(&spec.cmd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                    // SAFETY: setsid(2) only, between fork and exec.
                    unsafe {
                        sup.pre_exec(|| {
                            setsid();
                            Ok(())
                        });
                    }
                    sup.spawn().map_err(|e| e.to_string())?;
                    for _ in 0..50 {
                        if read_pid(&pidfile).is_some_and(alive) {
                            return Ok(0);
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    return Err(format!("{name}: the supervisor did not start"));
                }
                if crate::yes(&bg) {
                    let child = command(&spec, true).spawn().map_err(|e| format!("{}: {e}", spec.cmd[0]))?;
                    std::fs::write(&pidfile, format!("{}\n", child.id())).map_err(|e| format!("{pidfile}: {e}"))?;
                    std::thread::sleep(Duration::from_millis(100));
                    if !alive(child.id() as i32) {
                        return Err(format!("{name} ended at once"));
                    }
                    return Ok(0);
                }
                // A program that puts itself in the background: its own exit tells.
                let st = command(&spec, false).status().map_err(|e| format!("{}: {e}", spec.cmd[0]))?;
                Ok(st.code().unwrap_or(1))
            }
            Some("stop") => {
                let (pidfile, retry) = (get(2), get(3));
                let Some(pid) = read_pid(&pidfile) else { return Ok(0) };
                for (sig, secs) in retry_schedule(if retry.is_empty() { "TERM/5" } else { &retry }) {
                    if !alive(pid) {
                        break;
                    }
                    // SAFETY: kill(2) to the pid the service wrote.
                    unsafe { kill(pid, sig) };
                    let until = Instant::now() + Duration::from_secs(secs);
                    while alive(pid) && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
                if alive(pid) {
                    return Err(format!("{} ({pid}) did not stop", get(1)));
                }
                let _ = std::fs::remove_file(&pidfile);
                Ok(0)
            }
            Some("status") => Ok(if read_pid(&get(2)).is_some_and(alive) { 0 } else { 1 }),
            _ => Err("daemon start|stop|status".into()),
        }
    }

    static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    extern "C" fn on_term(_: i32) {
        STOP.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// The supervisor: `supervise NAME PIDFILE RDELAY RMAX USER DIR OUT ERR UMASK -- CMD...`.
    pub fn supervise(a: &[String]) -> Result<i32, String> {
        let get = |i: usize| a.get(i).cloned().unwrap_or_default();
        let sep = a.iter().position(|x| x == "--").ok_or("supervise: no --")?;
        let spec = Spec {
            user: if get(4).is_empty() { None } else { ids(&get(4)) },
            dir: get(5),
            out: get(6),
            err: get(7),
            umask: u32::from_str_radix(&get(8), 8).ok(),
            cmd: a[sep + 1..].to_vec(),
        };
        let pidfile = get(1);
        // SAFETY: getpid(2); signal(2) with a handler that only stores to an atomic.
        unsafe {
            std::fs::write(&pidfile, format!("{}\n", getpid())).map_err(|e| e.to_string())?;
            signal(15, on_term);
            signal(2, on_term);
        }
        let delay = get(2).parse::<u64>().unwrap_or(1);
        let mut b = phai_init::Backoff::default();
        let begun = Instant::now();
        while !STOP.load(std::sync::atomic::Ordering::SeqCst) {
            let Ok(mut child) = command(&spec, false).spawn() else { break };
            loop {
                if STOP.load(std::sync::atomic::Ordering::SeqCst) {
                    // SAFETY: kill(2) to our own child.
                    unsafe { kill(child.id() as i32, 15) };
                    let until = Instant::now() + Duration::from_secs(10);
                    while child.try_wait().ok().flatten().is_none() && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_file(&pidfile);
                    return Ok(0);
                }
                if child.try_wait().ok().flatten().is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            match b.ended(begun.elapsed().as_secs_f64()) {
                Some(d) => std::thread::sleep(d.max(Duration::from_secs(delay))),
                None => break, // ended ten times in a minute: given up, as phai-init does
            }
        }
        let _ = std::fs::remove_file(&pidfile);
        Ok(1)
    }

    pub fn checkpath(a: &[String]) -> Result<i32, String> {
        let c = parse_checkpath(a)?;
        for p in &c.paths {
            if c.writable_test {
                let ok = std::fs::OpenOptions::new().append(true).open(p).is_ok() || std::fs::metadata(p).is_ok_and(|m| m.is_dir());
                return Ok(if ok { 0 } else { 1 });
            }
            let exists = std::path::Path::new(p).exists();
            match c.kind {
                'd' => {
                    if c.truncate && exists {
                        for e in std::fs::read_dir(p).map_err(|e| e.to_string())?.flatten() {
                            let ep = e.path();
                            let _ = if ep.is_dir() { std::fs::remove_dir_all(&ep) } else { std::fs::remove_file(&ep) };
                        }
                    }
                    std::fs::create_dir_all(p).map_err(|e| format!("{p}: {e}"))?;
                }
                'p' => {
                    if !exists {
                        let cp = std::ffi::CString::new(p.as_str()).map_err(|_| "path")?;
                        // SAFETY: mkfifo(3) with a NUL-terminated path.
                        unsafe { mkfifo(cp.as_ptr() as _, 0o600) };
                    }
                }
                _ => {
                    if !exists || c.truncate {
                        std::fs::write(p, b"").map_err(|e| format!("{p}: {e}"))?;
                    }
                }
            }
            if let Some(m) = c.mode {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).map_err(|e| format!("{p}: {e}"))?;
            }
            if let Some(o) = &c.owner {
                let (uid, gid) = ids(o).ok_or_else(|| format!("checkpath: no owner {o}"))?;
                let cp = std::ffi::CString::new(p.as_str()).map_err(|_| "path")?;
                // SAFETY: chown(2) with a NUL-terminated path.
                unsafe { chown(cp.as_ptr() as _, uid, gid) };
            }
        }
        Ok(0)
    }

    fn phai_service(name: &str) -> bool {
        std::path::Path::new(&format!("{}/{name}", phai_init::SERVICES)).exists() && std::path::Path::new(&format!("{}/status", phai_init::STATE)).exists()
    }

    fn phai_state(name: &str) -> Option<String> {
        let s = std::fs::read_to_string(format!("{}/status", phai_init::STATE)).ok()?;
        s.lines().find_map(|l| {
            let mut w = l.split_whitespace();
            (w.next() == Some(name)).then(|| w.next().unwrap_or("").to_string())
        })
    }

    fn service(name: &str) -> Option<phai_init::Service> {
        phai_init::Service::parse(name, &std::fs::read_to_string(format!("{}/{name}", phai_init::SERVICES)).ok()?).ok()
    }

    /// `once = yes`: run and ended, not a program that stays.
    fn task(name: &str) -> bool {
        service(name).is_some_and(|s| s.once && !s.background)
    }

    pub fn rc_service(a: &[String]) -> Result<i32, String> {
        match a.first().map(String::as_str) {
            Some("-l") | Some("--list") => {
                let mut v: Vec<String> = std::fs::read_dir("/etc/init.d").map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "functions.sh").collect()).unwrap_or_default();
                v.sort();
                println!("{}", v.join("\n"));
                Ok(0)
            }
            Some("-e") | Some("--exists") => Ok(if a.get(1).is_some_and(|n| valid(n) && std::path::Path::new(&format!("/etc/init.d/{n}")).exists()) { 0 } else { 1 }),
            Some(name) if valid(name) => {
                let action = a.get(1).map(String::as_str).unwrap_or("status");
                if phai_service(name) {
                    return match action {
                        "status" => {
                            let s = phai_state(name).unwrap_or_else(|| "stopped".into());
                            let (word, code) = phai_status(&s);
                            println!(" * status: {word}");
                            // what is really so, when the service can say
                            let seen = phai_init::sys::check(name, false).unwrap_or(0);
                            Ok(if seen != 0 { seen } else { code })
                        }
                        "start" | "stop" | "restart" => phai_init::sys::order_service(action, name).map(|_| 0),
                        // a task's work done again (the firewall's rules, one whole for another)
                        "reload" if task(name) => phai_init::sys::order_service("restart", name).map(|_| 0),
                        other => Err(format!("{name}: {other} is not for a Phai service (start, stop, restart, status)")),
                    };
                }
                run_script(&format!("/etc/init.d/{name}"), action)
            }
            _ => Err("usage: rc-service NAME ACTION | -l | -e NAME".into()),
        }
    }

    pub fn rc_update(a: &[String]) -> Result<i32, String> {
        match a.first().map(String::as_str) {
            Some("show") | None => {
                for level in ["sysinit", "boot", "default", "shutdown"] {
                    let mut v: Vec<String> = std::fs::read_dir(format!("/etc/runlevels/{level}")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
                    v.sort();
                    for n in v {
                        println!("{n:>20} | {level}");
                    }
                }
                Ok(0)
            }
            Some(op) => {
                let name = a.get(1).ok_or("rc-update: which service?")?;
                let level = a.get(2).map(String::as_str).unwrap_or("default");
                let (link, target) = runlevel_change(op, name, level)?;
                // a Phai service needs no OpenRC script (docs/services.md 4.3): the link points at
                // its service file when there is no script
                let target = target.map(|t| {
                    let file = format!("{}/{name}", phai_init::SERVICES);
                    if !std::path::Path::new(&t).exists() && std::path::Path::new(&file).exists() {
                        file
                    } else {
                        t
                    }
                });
                match target {
                    Some(t) => {
                        if !std::path::Path::new(&t).exists() {
                            return Err(format!("no service {name} in /etc/init.d or {}", phai_init::SERVICES));
                        }
                        let _ = std::fs::create_dir_all(format!("/etc/runlevels/{level}"));
                        let _ = std::fs::remove_file(&link);
                        std::os::unix::fs::symlink(&t, &link).map_err(|e| format!("{link}: {e}"))?;
                        println!(" * service {name} added to runlevel {level}");
                    }
                    None => {
                        std::fs::remove_file(&link).map_err(|e| format!("{name} is not in {level}: {e}"))?;
                        println!(" * service {name} removed from runlevel {level}");
                        if let Some(why) = service(name).and_then(|s| s.stays) {
                            println!(" * {name} is not run at the next boot; until then {why}");
                        }
                    }
                }
                // the firewall follows: a port `on NAME` opens with the link and closes without it
                if let Some([fw, verb, svc]) = firewall_refresh(name).filter(|_| std::path::Path::new(phai_rc::PHAI_FW).exists()) {
                    match Command::new(&fw).args([&verb, &svc]).status() {
                        Ok(s) if s.success() => {}
                        Ok(s) => eprintln!("rc-update: {fw} {verb} {svc}: {s}"),
                        Err(e) => eprintln!("rc-update: {fw}: {e}"),
                    }
                }
                Ok(0)
            }
        }
    }

    pub fn rc_status() -> Result<i32, String> {
        for level in ["sysinit", "boot", "default"] {
            println!("Runlevel: {level}");
            let mut v: Vec<String> = std::fs::read_dir(format!("/etc/runlevels/{level}")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
            v.sort();
            for n in v {
                let state = if phai_service(&n) { phai_state(&n).unwrap_or_else(|| "stopped".into()) } else if is_started(&n) { "started".into() } else { phai_state(&n).unwrap_or_else(|| "stopped".into()) };
                // done once is not still so: asked, when the service can say
                let look = if state == "done" && phai_init::sys::check(&n, true).is_some_and(|c| c != 0) { format!(", but see: rc-service {n} status") } else { String::new() };
                println!(" {n:<20} [ {state}{look} ]");
            }
        }
        Ok(0)
    }
}

pub fn yes(s: &str) -> bool {
    matches!(s.to_ascii_lowercase().as_str(), "yes" | "true" | "on" | "1")
}
