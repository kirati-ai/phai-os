//! `phai-cron`: Phai's cron (in BusyBox crond's place).
//!
//!   phai-cron run                 run the jobs of /etc/crontabs at their times (phai-init's service)
//!   phai-cron check [FILE...]     read crontabs and say each problem (/etc/crontabs/* when none given)
//!   phai-cron next FILE [N]       each job's next N times by this machine's clock (3 when not given)
//!   phai-cron status              what the running phai-cron knows (/run/phai-cron.status)

use phai_cron::{cal, person_name, plan, tab, CRONTABS, MAX_FILE};
use std::process::ExitCode;

const STATUS: &str = "/run/phai-cron.status";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("run") => run(),
        Some("check") => check(&args[1..]),
        Some("next") if args.len() >= 2 => next(&args[1], args.get(2).and_then(|n| n.parse().ok()).unwrap_or(3)),
        Some("status") => match std::fs::read_to_string(STATUS) {
            Ok(s) => {
                print!("{s}");
                Ok(())
            }
            Err(_) => Err("phai-cron is not running (no /run/phai-cron.status)".into()),
        },
        _ => {
            eprintln!("usage: phai-cron run | check [FILE...] | next FILE [N] | status");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-cron: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Minutes since 1970-01-01 00:00 UTC, now.
fn utc_minute() -> i64 {
    unix_now().div_euclid(60)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The wall-clock minute of a UTC minute, by /etc/localtime.
fn local(utc: i64) -> i64 {
    utc + i64::from(phai_sys::tz::local_offset(utc * 60)).div_euclid(60)
}

/// The crontabs of /etc/crontabs, by name.
fn crontab_files() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(CRONTABS).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| person_name(n)).map(|n| format!("{CRONTABS}/{n}")).collect();
    v.sort();
    v
}

fn read_crontab(path: &str) -> Result<String, String> {
    let m = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
    if m.len() > MAX_FILE {
        return Err(format!("{path}: larger than {} KiB, not read", MAX_FILE / 1024));
    }
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

fn check(files: &[String]) -> Result<(), String> {
    let files = if files.is_empty() { crontab_files() } else { files.to_vec() };
    let mut bad = 0;
    for f in &files {
        match read_crontab(f) {
            Ok(text) => {
                let (jobs, problems) = tab::parse(&text);
                println!("{f}: {} jobs", jobs.len());
                for p in &problems {
                    println!("{f}: {p}");
                }
                bad += problems.len();
            }
            Err(e) => {
                println!("{e}");
                bad += 1;
            }
        }
    }
    if bad > 0 {
        return Err(format!("{bad} problems"));
    }
    Ok(())
}

fn next(file: &str, n: usize) -> Result<(), String> {
    let (jobs, problems) = tab::parse(&read_crontab(file)?);
    for p in &problems {
        println!("{file}: {p} (skipped)");
    }
    let now = local(utc_minute());
    for j in &jobs {
        println!("{}  {}", j.spec, j.command);
        match &j.when {
            tab::When::Reboot => println!("    when the machine starts"),
            tab::When::At(s) => {
                let mut at = now;
                for _ in 0..n {
                    match plan::next(s, at) {
                        Some(m) => {
                            println!("    {}", cal::text(m));
                            at = m;
                        }
                        None => {
                            println!("    never (no such day)");
                            break;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn run() -> Result<(), String> {
    Err("phai-cron runs its jobs on Linux".into())
}

#[cfg(unix)]
fn run() -> Result<(), String> {
    daemon::run()
}

#[cfg(unix)]
mod daemon {
    use super::{local, read_crontab, unix_now, utc_minute, STATUS};
    use phai_cron::{cal, file_refused, kept_output, key, parse_mark, person_name, plan, proc_start, tab, CRONTABS, MAX_LOG};
    use std::collections::{HashMap, HashSet};
    use std::io::{Read, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    extern "C" {
        fn setsid() -> i32;
        fn setgroups(n: usize, list: *const u32) -> i32;
        fn setgid(gid: u32) -> i32;
        fn setuid(uid: u32) -> i32;
        fn clock_nanosleep(clock: i32, flags: i32, req: *const Timespec, rem: *mut Timespec) -> i32;
    }

    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }

    /// Sleeps `secs` seconds of the machine's own time (CLOCK_MONOTONIC), which setting the clock
    /// does not move. std's sleep (musl's relative clock_nanosleep on CLOCK_REALTIME) is not moved
    /// by setting the clock either, as Linux promises and the VM showed (2026-12-09, a std build:
    /// the clock set back 97 s, the next tick on time); this says it in the code, not in a promise.
    fn sleep_monotonic(secs: u64) {
        const CLOCK_MONOTONIC: i32 = 1;
        const EINTR: i32 = 4;
        let mut req = Timespec { tv_sec: secs as i64, tv_nsec: 0 };
        let mut rem = Timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: clock_nanosleep(3) with two Timespecs of this process; it returns the error
        // number itself (EINTR: a signal came; sleep the rest).
        while unsafe { clock_nanosleep(CLOCK_MONOTONIC, 0, &req, &mut rem) } == EINTR {
            req = Timespec { tv_sec: rem.tv_sec, tv_nsec: rem.tv_nsec };
        }
    }

    const RUN: &str = "/run/phai-cron";
    /// one file a running job: `PID START` (so a job still running from before a restart is seen)
    const RUNNING: &str = "/run/phai-cron/running";
    /// made at the first start of a boot (/run is new each boot): @reboot runs once a boot
    const BOOTED: &str = "/run/phai-cron/booted";
    /// one file a caught-up job: when it last started (unix seconds)
    const STAMPS: &str = "/var/lib/phai-cron";
    const LOG: &str = "/var/log/phai-cron.log";
    const PATH_ROOT: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
    const PATH_PERSON: &str = "/usr/local/bin:/usr/bin:/bin";
    /// a caught-up job waits this long after start, so it does not slow the boot
    const CATCH_UP_AFTER: i64 = 5;

    #[derive(Clone)]
    struct Entry {
        person: String,
        who: phai_init::RunAs,
        job: tab::Job,
        key: String,
    }

    struct Shared {
        log: Mutex<()>,
        /// each job's last start (wall-clock minute) and how it ended (None: running)
        last: Mutex<HashMap<String, (i64, Option<String>)>>,
        running: Mutex<HashSet<String>>,
        /// what the status lists (person, time, key, command), held while the status is written,
        /// so the loop and a job that ends write it one at a time
        table: Mutex<Vec<[String; 4]>>,
    }

    fn log(sh: &Shared, line: &str) {
        let _g = sh.log.lock().unwrap_or_else(|e| e.into_inner());
        if std::fs::metadata(LOG).is_ok_and(|m| m.len() >= MAX_LOG) {
            let _ = std::fs::rename(LOG, format!("{LOG}.old"));
        }
        let t = unix_now();
        let stamp = format!("{}:{:02}", cal::text(local(t.div_euclid(60))), t.rem_euclid(60));
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG) {
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o640));
            let _ = writeln!(f, "{stamp} {line}");
        }
    }

    /// What says the files changed: each crontab's name, time, size and inode, and /etc/passwd's.
    fn signature() -> Vec<(String, i64, u64, u64)> {
        let mut v: Vec<(String, i64, u64, u64)> = std::fs::read_dir(CRONTABS)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((e.file_name().to_string_lossy().into_owned(), m.mtime(), m.len(), m.ino()))
            })
            .collect();
        for f in ["/etc/passwd", "/etc/group"] {
            if let Ok(m) = std::fs::metadata(f) {
                v.push((f.into(), m.mtime(), m.len(), m.ino()));
            }
        }
        v.sort();
        v
    }

    fn load(sh: &Shared) -> Vec<Entry> {
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
        let mut out = Vec::new();
        let mut files = 0;
        let mut names: Vec<String> = std::fs::read_dir(CRONTABS).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names {
            let path = format!("{CRONTABS}/{name}");
            if name == "cron.update" {
                // BusyBox's crontab leaves it to wake crond; phai-cron sees the change itself
                let _ = std::fs::remove_file(&path);
                continue;
            }
            if !person_name(&name) {
                continue;
            }
            let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
            if !m.file_type().is_file() {
                log(sh, &format!("{path}: not a plain file, not used"));
                continue;
            }
            let Some(who) = phai_init::run_as(&passwd, &group, &name) else {
                log(sh, &format!("{path}: there is no person {name}, not used"));
                continue;
            };
            if let Some(why) = file_refused(m.mode() & 0o7777, m.uid(), who.uid) {
                log(sh, &format!("{path}: not used: {why}"));
                continue;
            }
            let text = match read_crontab(&path) {
                Ok(t) => t,
                Err(e) => {
                    log(sh, &e);
                    continue;
                }
            };
            let (jobs, problems) = tab::parse(&text);
            for p in problems {
                log(sh, &format!("{path}: {p} (skipped)"));
            }
            files += 1;
            for job in jobs {
                let key = key(&name, &job.spec, &job.command);
                out.push(Entry { person: name.clone(), who: who.clone(), job, key });
            }
        }
        log(sh, &format!("{} jobs in {files} crontabs", out.len()));
        out
    }

    pub fn run() -> Result<(), String> {
        for d in [RUN, RUNNING, STAMPS] {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d).map_err(|e| format!("{d}: {e}"))?;
        }
        let sh = Arc::new(Shared { log: Mutex::new(()), last: Mutex::new(HashMap::new()), running: Mutex::new(HashSet::new()), table: Mutex::new(Vec::new()) });
        log(&sh, &format!("phai-cron {} started", env!("CARGO_PKG_VERSION")));
        let mut entries = load(&sh);
        set_table(&entries, &sh);
        let mut sig = signature();
        let mut planner = plan::Planner::default();
        // the minute it starts in is not run (it may have run before a restart), as cronie does
        let whens: Vec<&tab::When> = entries.iter().map(|e| &e.job.when).collect();
        planner.tick(utc_minute(), &local, &whens);
        if !std::path::Path::new(BOOTED).exists() {
            let _ = std::fs::write(BOOTED, b"");
            for e in entries.iter().filter(|e| e.job.when == tab::When::Reboot) {
                launch(e, &sh);
            }
        }
        let mut pending: Vec<(String, i64)> = Vec::new();
        catch_up(&entries, &sh, &mut pending);
        // at once, so `phai-cron status` (and จัดการเซิร์ฟเวอร์) sees it running before its first minute
        write_status(&sh);
        loop {
            // to the first second of the next minute
            let wait = 61 - unix_now().rem_euclid(60) as u64;
            sleep_monotonic(wait.min(61));
            let now = utc_minute();
            let s = signature();
            if s != sig {
                entries = load(&sh);
                set_table(&entries, &sh);
                sig = s;
            }
            let whens: Vec<&tab::When> = entries.iter().map(|e| &e.job.when).collect();
            let (due, moved) = planner.tick(now, &local, &whens);
            match moved {
                plan::Moved::Jumped => {
                    log(&sh, &format!("the clock moved to {}: what fell between is not run", cal::text(local(now))));
                    // after a sleep of hours (a laptop's lid) the daily folder may be due
                    catch_up(&entries, &sh, &mut pending);
                }
                plan::Moved::BackALittle => log(&sh, &format!("the clock moved back to {}: fixed times wait until it is past where it was", cal::text(local(now)))),
                _ => {}
            }
            for d in due {
                launch(&entries[d.job], &sh);
            }
            let ready: Vec<String> = pending.iter().filter(|(_, at)| *at <= now).map(|(k, _)| k.clone()).collect();
            pending.retain(|(_, at)| *at > now);
            for k in ready {
                if let Some(e) = entries.iter().find(|e| e.key == k) {
                    log(&sh, &format!("{}: catching up {} (its time came while the machine was off)", e.person, e.job.command));
                    launch(e, &sh);
                }
            }
            write_status(&sh);
        }
    }

    /// The caught-up folders (daily, weekly, monthly) whose time came while the machine was off,
    /// to run CATCH_UP_AFTER minutes from now.
    fn catch_up(entries: &[Entry], sh: &Shared, pending: &mut Vec<(String, i64)>) {
        let now = utc_minute();
        for e in entries.iter().filter(|e| tab::catch_up_dir(&e.job.command)) {
            let tab::When::At(s) = &e.job.when else { continue };
            let path = format!("{STAMPS}/{}", e.key);
            let stamp = std::fs::read_to_string(&path).ok().and_then(|t| t.trim().parse::<i64>().ok()).map(|u| local(u.div_euclid(60)));
            match plan::catch_up(s, stamp, local(now)) {
                plan::CatchUp::Run => {
                    if !pending.iter().any(|(k, _)| *k == e.key) {
                        pending.push((e.key.clone(), now + CATCH_UP_AFTER));
                    }
                }
                plan::CatchUp::Stamp => {
                    let _ = std::fs::write(&path, unix_now().to_string());
                }
                plan::CatchUp::Nothing => {}
            }
        }
        if !pending.is_empty() {
            log(sh, &format!("{} jobs to catch up in {CATCH_UP_AFTER} minutes", pending.len()));
        }
    }

    fn set_table(entries: &[Entry], sh: &Shared) {
        let rows = entries.iter().map(|e| [e.person.clone(), e.job.spec.clone(), e.key.clone(), e.job.command.replace(['\t', '\n'], " ")]).collect();
        *sh.table.lock().unwrap_or_else(|e| e.into_inner()) = rows;
    }

    /// /run/phai-cron.status, written whole and renamed into place: each minute, and when a job
    /// ends (so it never says "running" for up to a minute after the end)
    fn write_status(sh: &Shared) {
        let table = sh.table.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = String::from("# person\ttime\tlast start\tlast end\tcommand\n");
        {
            let last = sh.last.lock().unwrap_or_else(|e| e.into_inner());
            for [person, spec, key, command] in table.iter() {
                let (start, end) = match last.get(key) {
                    Some((t, Some(r))) => (cal::text(*t), r.clone()),
                    Some((t, None)) => (cal::text(*t), "running".into()),
                    None => ("-".into(), "-".into()),
                };
                s += &format!("{person}\t{spec}\t{start}\t{end}\t{command}\n");
            }
        }
        let tmp = format!("{STATUS}.new");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, STATUS);
        }
    }

    /// Starts a job unless it is still running (in this phai-cron, or from one before a restart).
    fn launch(e: &Entry, sh: &Arc<Shared>) {
        if sh.running.lock().unwrap_or_else(|x| x.into_inner()).contains(&e.key) {
            log(sh, &format!("{}: still running, this turn is skipped: {}", e.person, e.job.command));
            return;
        }
        let mark = format!("{RUNNING}/{}", e.key);
        if let Some((pid, start)) = std::fs::read_to_string(&mark).ok().and_then(|t| parse_mark(&t)) {
            let alive = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|s| proc_start(&s)) == Some(start);
            if alive {
                log(sh, &format!("{}: still running from before (pid {pid}), this turn is skipped: {}", e.person, e.job.command));
                return;
            }
        }
        sh.running.lock().unwrap_or_else(|x| x.into_inner()).insert(e.key.clone());
        // its start in the status at once (the status is written right after the launches)
        sh.last.lock().unwrap_or_else(|x| x.into_inner()).insert(e.key.clone(), (local(utc_minute()), None));
        if tab::catch_up_dir(&e.job.command) {
            let _ = std::fs::write(format!("{STAMPS}/{}", e.key), unix_now().to_string());
        }
        let (e, sh) = (e.clone(), sh.clone());
        std::thread::spawn(move || {
            run_job(&e, &sh);
            sh.running.lock().unwrap_or_else(|x| x.into_inner()).remove(&e.key);
            write_status(&sh);
        });
    }

    fn run_job(e: &Entry, sh: &Shared) {
        let t0 = Instant::now();
        let result = match tab::run_parts(&e.job.command) {
            Some(dir) => {
                let mut files: Vec<String> = std::fs::read_dir(dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|f| tab::run_parts_name(&f.file_name().to_string_lossy()))
                    .filter(|f| std::fs::metadata(f.path()).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0))
                    .map(|f| f.path().to_string_lossy().into_owned())
                    .collect();
                files.sort();
                log(sh, &format!("{}: {} ({} files)", e.person, e.job.command, files.len()));
                let mut worst = String::from("exit 0");
                for f in files {
                    let t = Instant::now();
                    let (r, out, total) = one(Command::new(&f), e, None);
                    log(sh, &format!("{}: {f} ended, {r}, {}", e.person, took(t)));
                    output(sh, &out, total);
                    if r != "exit 0" {
                        worst = r;
                    }
                }
                worst
            }
            None => {
                log(sh, &format!("{}: {}", e.person, e.job.command));
                let mut c = Command::new("/bin/sh");
                c.arg("-c").arg(&e.job.command);
                let (r, out, total) = one(c, e, e.job.stdin.as_deref());
                output(sh, &out, total);
                r
            }
        };
        log(sh, &format!("{}: ended, {result}, {}: {}", e.person, took(t0), e.job.command));
        sh.last.lock().unwrap_or_else(|x| x.into_inner()).insert(e.key.clone(), (local(utc_minute()), Some(result)));
    }

    fn took(t: Instant) -> String {
        let s = t.elapsed().as_secs_f64();
        if s < 60.0 {
            format!("{s:.1} s")
        } else {
            format!("{} min {} s", s as u64 / 60, s as u64 % 60)
        }
    }

    /// The job's output in the log, at most MAX_OUTPUT bytes of it; `total`: how much it wrote.
    fn output(sh: &Shared, out: &[u8], total: usize) {
        if out.is_empty() {
            return;
        }
        let (text, cut) = kept_output(out);
        let mut block = String::new();
        for l in text.lines() {
            block += &format!("    | {l}\n");
        }
        if cut || total > out.len() {
            block += &format!("    | (cut: {total} bytes in all)\n");
        }
        log(sh, &format!("output:\n{}", block.trim_end()));
    }

    /// Runs one program as the crontab's person, in its home, in a session of its own (so a
    /// restart of phai-cron does not stop it), and reads what it writes.
    fn one(mut c: Command, e: &Entry, stdin: Option<&str>) -> (String, Vec<u8>, usize) {
        let root = e.who.uid == 0;
        c.env_clear()
            .env("HOME", &e.who.home)
            .env("LOGNAME", &e.person)
            .env("USER", &e.person)
            .env("SHELL", "/bin/sh")
            .env("PATH", if root { PATH_ROOT } else { PATH_PERSON });
        for (k, v) in &e.job.env {
            c.env(k, v);
        }
        c.current_dir(if std::path::Path::new(&e.who.home).is_dir() { e.who.home.as_str() } else { "/" });
        c.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let (uid, gid, groups) = (e.who.uid, e.who.gid, e.who.groups.clone());
        // SAFETY: between fork and exec only async-signal-safe calls (setsid, setgroups, setgid,
        // setuid) on values made before the fork; groups, then gid, then uid, so it cannot be
        // root again.
        unsafe {
            c.pre_exec(move || {
                setsid();
                if uid != 0 && (setgroups(groups.len(), groups.as_ptr()) != 0 || setgid(gid) != 0 || setuid(uid) != 0) {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = match c.spawn() {
            Ok(ch) => ch,
            Err(err) => return (format!("could not start ({err})"), Vec::new(), 0),
        };
        let mark = format!("{RUNNING}/{}", e.key);
        if let Some(start) = std::fs::read_to_string(format!("/proc/{}/stat", child.id())).ok().and_then(|s| proc_start(&s)) {
            let _ = std::fs::write(&mark, format!("{} {start}\n", child.id()));
        }
        if let (Some(text), Some(mut w)) = (stdin.map(str::to_string), child.stdin.take()) {
            std::thread::spawn(move || {
                let _ = w.write_all(text.as_bytes());
            });
        }
        let kept = Arc::new(Mutex::new(Vec::new()));
        let readers: Vec<_> = [child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>), child.stderr.take().map(|o| Box::new(o) as Box<dyn Read + Send>)]
            .into_iter()
            .flatten()
            .map(|mut r| {
                let kept = kept.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 8192];
                    let mut total = 0usize;
                    while let Ok(n) = r.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        total += n;
                        let mut k = kept.lock().unwrap_or_else(|x| x.into_inner());
                        // keep a little past the limit so kept_output can say how much there was
                        if k.len() <= phai_cron::MAX_OUTPUT {
                            k.extend_from_slice(&buf[..n]);
                        }
                    }
                    total
                })
            })
            .collect();
        let status = child.wait();
        let total: usize = readers.into_iter().map(|t| t.join().unwrap_or(0)).sum();
        let _ = std::fs::remove_file(&mark);
        let out = std::mem::take(&mut *kept.lock().unwrap_or_else(|x| x.into_inner()));
        let r = match status {
            Ok(s) => match (s.code(), s.signal()) {
                (Some(c), _) => format!("exit {c}"),
                (None, Some(sig)) => format!("ended by signal {sig}"),
                _ => "ended".into(),
            },
            Err(err) => format!("lost ({err})"),
        };
        (r, out, total)
    }
}
