//! `phai-init`: Phai's init (docs/blueprint.md 2.8, ร3; the design is docs/init.md).
//!
//! What is decided here, on text, testable anywhere:
//! - [`Service`]: a service file of Phai's (/etc/phai/services/NAME);
//! - [`inittab_respawns`]: the `respawn` lines of /etc/inittab (the gettys), kept as they are;
//! - [`Step`]: what each name in Alpine's runlevels becomes: a builtin step of phai-init, a
//!   Phai service, or Alpine's own OpenRC script run through openrc-run;
//! - [`Backoff`]: when a service that ended is started again, and when it is given up on.
//!
//! [`sys`] (Linux) is PID 1 itself.

#[cfg(target_os = "linux")]
pub mod sys;

use std::time::Duration;

pub const SERVICES: &str = "/etc/phai/services";
pub const RUNLEVELS: &str = "/etc/runlevels";
pub const STATE: &str = "/run/phai-init";

/// A service file: `key = value` lines.
///
/// ```text
/// # /etc/phai/services/sshd
/// before = ssh-keygen -A          # run first (each line); the service waits for them
/// run = /usr/sbin/sshd -D -e      # the program, in the foreground (sh -c "exec ...")
/// env = LANG=C.UTF-8              # more environment (each line)
/// wait = /dev/dri/card0           # wait up to 10 s for this path before starting
/// once = yes                      # a task: run once at boot, not kept running
/// once = background               # a long task: started, not waited for, not started again
/// log = /var/log/sshd.log         # where its output goes (this is the default)
/// user = nobody                   # run as this person (before lines still run as root)
/// ready = /run/sshd.pid           # it is ready when this path exists (the boot waits for it)
/// after = syslog phaid            # start after these (each line: names apart by spaces)
/// #: stays = the rules stay: off     # (once) a stop leaves what it did in place, and says this
/// #: status = /usr/local/bin/x status # asked what is really so: its words and exit code are the status
/// ```
///
/// docs/services.md is the whole of it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Service {
    pub name: String,
    pub run: String,
    pub before: Vec<String>,
    pub env: Vec<(String, String)>,
    pub wait: Option<String>,
    pub once: bool,
    /// `once = background`: a task the boot does not wait for and no time limit stops (phai-luks's
    /// encrypt-run, which moves a whole disk while it is used); ended, it is done.
    pub background: bool,
    pub log: String,
    pub user: Option<String>,
    pub ready: Option<String>,
    pub after: Vec<String>,
    /// A task whose work outlives it (the firewall's rules in the kernel): said when someone asks
    /// to stop it, with how to undo the work on purpose.
    pub stays: Option<String>,
    /// The command that looks at what the service did, for `status NAME`.
    pub status: Option<String>,
}

impl Service {
    /// Why asking this service to stop changes nothing, None when a stop does stop it. A task that
    /// has ended has nothing to stop, and nothing undoes its work: said, never shown as stopped.
    /// `running` is whether its process is there now; a task with `stays` is let finish.
    pub fn not_stopped(&self, running: bool) -> Option<String> {
        match &self.stays {
            Some(s) => Some(s.clone()),
            None if self.once && !running => Some("a task that has ended: nothing runs, and what it did is not undone".into()),
            None => None,
        }
    }

    pub fn parse(name: &str, text: &str) -> Result<Service, String> {
        let mut s = Service { name: name.into(), log: format!("/var/log/{name}.log"), ..Service::default() };
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            // a key that only adds something is written after "#:", so a phai-init that does not
            // know it reads a comment and starts the service all the same (a firewall's file it
            // refused would be a boot without a firewall); one unknown here is passed over too
            if let Some((k, v)) = line.strip_prefix("#:").and_then(|l| l.split_once('=')) {
                match k.trim() {
                    "stays" => s.stays = Some(v.trim().into()),
                    "status" => s.status = Some(v.trim().into()),
                    _ => {}
                }
                continue;
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line.split_once('=').ok_or_else(|| format!("{name} line {}: no '='", n + 1))?;
            let (k, v) = (k.trim(), v.trim());
            match k {
                "run" => s.run = v.into(),
                "before" => s.before.push(v.into()),
                "env" => {
                    let (ek, ev) = v.split_once('=').ok_or_else(|| format!("{name} line {}: env needs NAME=VALUE", n + 1))?;
                    s.env.push((ek.trim().into(), ev.trim().into()));
                }
                "wait" => s.wait = Some(v.into()),
                "once" => {
                    s.background = v == "background";
                    s.once = s.background || matches!(v, "yes" | "true" | "1");
                }
                "log" => s.log = v.into(),
                "user" => s.user = Some(v.into()),
                "ready" => s.ready = Some(v.into()),
                "after" => s.after.extend(v.split_whitespace().map(str::to_string)),
                _ => return Err(format!("{name} line {}: unknown key {k}", n + 1)),
            }
        }
        if s.run.is_empty() {
            return Err(format!("{name}: no run line"));
        }
        if !s.once {
            s.stays = None; // a service that runs is stopped by a stop
        }
        Ok(s)
    }
}

/// The firewall's service. When its step at the boot fails, for whatever reason (its file cannot be
/// read, its program is not there), phai-init has every port closed by [`CLOSE`] before going on.
pub const FIREWALL: &str = "phai-fw";
/// Leaves rules that keep people out as they are, or else closes every port; fails when it cannot.
pub const CLOSE: &str = "/usr/local/bin/phai-fw close";

/// What brings the network up: not started when no rule could be put in at all.
pub fn needs_the_firewall(name: &str) -> bool {
    matches!(name, "networking" | "iwd" | "phai-wifi")
}

/// Who a service runs as (`user =`), from /etc/passwd's and /etc/group's texts (passwd(5),
/// group(5)): uid, gid, every group it is in (its own first), and its home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunAs {
    pub uid: u32,
    pub gid: u32,
    pub groups: Vec<u32>,
    pub home: String,
}

pub fn run_as(passwd: &str, group: &str, name: &str) -> Option<RunAs> {
    let f: Vec<&str> = passwd.lines().find(|l| l.split(':').next() == Some(name))?.split(':').collect();
    let (uid, gid) = (f.get(2)?.parse().ok()?, f.get(3)?.parse().ok()?);
    let mut groups = vec![gid];
    for g in group.lines() {
        let gf: Vec<&str> = g.split(':').collect();
        if gf.len() >= 4 && gf[3].split(',').any(|m| m.trim() == name) {
            if let Ok(n) = gf[2].parse::<u32>() {
                if !groups.contains(&n) {
                    groups.push(n);
                }
            }
        }
    }
    Some(RunAs { uid, gid, groups, home: f.get(5).unwrap_or(&"/").to_string() })
}

/// The order with each service after those its `after =` names, when they are in the same
/// runlevel (one in an earlier runlevel is started already): a name moves to just after the last
/// of them; the rest keep their places. A loop of afters is left as it was (and said, by the
/// caller, from what this returns as its second part).
pub fn order_after(names: Vec<String>, after: &dyn Fn(&str) -> Vec<String>) -> (Vec<String>, Vec<String>) {
    let mut v = names;
    let mut looped = Vec::new();
    // at most as many passes as names: each pass places every name after its afters
    for _ in 0..v.len() {
        let mut moved = false;
        for name in v.clone() {
            let i = v.iter().position(|n| *n == name).unwrap_or(0);
            let last = after(&name).iter().filter_map(|a| v.iter().position(|n| n == a)).max();
            if let Some(j) = last.filter(|j| *j > i) {
                let n = v.remove(i);
                v.insert(j, n);
                moved = true;
            }
        }
        if !moved {
            return (v, looped);
        }
    }
    // still moving after every pass: a loop
    for name in &v {
        let i = v.iter().position(|n| n == name).unwrap_or(0);
        if after(name).iter().filter_map(|a| v.iter().position(|n| n == a)).any(|j| j > i) {
            looped.push(name.clone());
        }
    }
    (v, looped)
}

/// `phai-init status` as JSON (`phai-init status --json`, for phaid and จัดการเซิร์ฟเวอร์): from
/// the status file's text, `{"up":SECONDS,"services":[{"name","state","kind","pid","restarts"}]}`.
pub fn status_json(text: &str) -> String {
    let esc = |s: &str| {
        s.chars()
            .flat_map(|c| match c {
                '"' => vec!['\\', '"'],
                '\\' => vec!['\\', '\\'],
                c if (c as u32) < 0x20 => vec![' '],
                c => vec![c],
            })
            .collect::<String>()
    };
    let mut lines = text.lines();
    let up = lines.next().and_then(|l| l.split(" up ").nth(1)).and_then(|r| r.split_whitespace().next()).unwrap_or("0");
    let mut out = format!("{{\"up\":{},\"services\":[", up.parse::<f64>().unwrap_or(0.0));
    let mut first = true;
    for l in lines {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.len() < 7 || w[3] != "pid" || w[5] != "restarts" {
            continue;
        }
        if !first {
            out.push(',');
        }
        first = false;
        let pid = w[4].parse::<u32>().map(|p| p.to_string()).unwrap_or_else(|_| "null".into());
        out += &format!("{{\"name\":\"{}\",\"state\":\"{}\",\"kind\":\"{}\",\"pid\":{pid},\"restarts\":{}}}", esc(w[0]), esc(w[1]), esc(w[2]), w[6].parse::<u32>().unwrap_or(0));
    }
    out + "]}"
}

/// A service's state and kind from the status file's text.
pub fn state_of<'a>(text: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    text.lines().skip(1).find_map(|l| {
        let mut w = l.split_whitespace();
        (w.next() == Some(name)).then(|| w.next().zip(w.next())).flatten()
    })
}

/// What the file of a task's last run says (`tasks/NAME`: a number that grows with each run, then
/// ok or failed) when it is not `before` any more: whether that run went well.
pub fn task_ended(before: &str, now: &str) -> Option<bool> {
    let mut w = now.split_whitespace();
    let (_, how) = (w.next()?, w.next()?);
    (now != before).then_some(how == "ok")
}

/// inittab(5) as BusyBox reads it: `id:runlevels:action:process`; the `respawn` lines with
/// their terminal (the id names the tty) and command.
pub fn inittab_respawns(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(4, ':').collect();
            (f.len() == 4 && f[2] == "respawn").then(|| (f[0].to_string(), f[3].to_string()))
        })
        .collect()
}

/// The boot steps phai-init does itself, in place of OpenRC's scripts of the same names.
pub const BUILTINS: [&str; 19] = [
    "devfs", "dmesg", "mdev", "hwdrivers", "hwclock", "modules", "sysctl", "hostname", "bootmisc", "fsck", "root", "swap", "localmount", "seedrng", "networking", "local", "killprocs", "mount-ro", "savecache",
];

/// What a name in a runlevel becomes.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Builtin(String),
    Phai(Service),
    /// Alpine's /etc/init.d/NAME, through openrc-run.
    OpenRc(String),
}

/// Decides a runlevel's name: a Phai service file wins, then a builtin, then Alpine's script.
pub fn step(name: &str, service_file: Option<&str>) -> Result<Step, String> {
    if let Some(text) = service_file {
        return Service::parse(name, text).map(Step::Phai);
    }
    if BUILTINS.contains(&name) {
        return Ok(Step::Builtin(name.into()));
    }
    Ok(Step::OpenRc(name.into()))
}

/// The order a runlevel's names run in: OpenRC orders by its scripts' depend(); here the
/// order of its builtins is fixed (what OpenRC's dependencies give), everything else after them
/// by name.
pub fn order(level: &str, names: &[String]) -> Vec<String> {
    // modloop (the live CD's kernel modules and firmware, a squashfs on the CD) after the /dev
    // mount and before anything that loads a driver, as Alpine's script asks (`after dev-mount;
    // before ... hwdrivers modules hwclock dev`)
    // swap after the root is read-write (a hibernation image left in it is set aside then: it can
    // no longer be restored) and before localmount, as Alpine's script asks (`after root; before
    // localmount`)
    const FIRST: [&str; 18] =
        ["devfs", "dmesg", "modloop", "mdev", "hwdrivers", "hwclock", "modules", "sysctl", "hostname", "fsck", "root", "swap", "localmount", "bootmisc", "syslog", "seedrng", "phai-fw", "nftables"];
    let mut out: Vec<String> = FIRST.iter().filter(|n| names.iter().any(|x| x == *n)).map(|n| n.to_string()).collect();
    let mut rest: Vec<String> = names.iter().filter(|n| !FIRST.contains(&n.as_str())).cloned().collect();
    rest.sort();
    // networking after the firewall; local last, as OpenRC's `after *`
    if let Some(i) = rest.iter().position(|n| n == "networking") {
        let n = rest.remove(i);
        rest.insert(0, n);
    }
    if let Some(i) = rest.iter().position(|n| n == "local") {
        let n = rest.remove(i);
        rest.push(n);
    }
    if level == "shutdown" {
        // killprocs before mount-ro
        out.retain(|n| n != "killprocs" && n != "mount-ro");
        rest.retain(|n| n != "killprocs" && n != "mount-ro");
        out.extend(rest);
        for n in ["killprocs", "mount-ro"] {
            if names.iter().any(|x| x == n) {
                out.push(n.into());
            }
        }
        return out;
    }
    out.extend(rest);
    out
}

/// How long a service asked to stop (or restart) has to end after SIGTERM before its process
/// group is sent SIGKILL: a program that ignores SIGTERM never stays beside its new copy.
pub const STOP_GRACE: Duration = Duration::from_secs(10);

/// What phai-init does when a service's process has ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ended {
    /// It was asked to stop: it stays stopped.
    Leave,
    /// A `once` task finished.
    Done,
    /// It was asked to restart: started again at once, not counted as a fall and no longer wait
    /// (2026-12-13: three restarts in a row waited 2 s, then 4 s, and ten in a minute would have
    /// left phaid stopped as broken).
    Restart,
    /// It fell by itself: started again after this long, counted.
    Again(Duration),
    /// It fell ten times in a minute: left stopped, shown as broken.
    GiveUp,
}

/// A service's process ended at `now` (seconds); `stopped` it was asked to stop, `restarting` it
/// was asked to restart (its old process is what ended), `once` it is a task.
pub fn ended(stopped: bool, restarting: bool, once: bool, backoff: &mut Backoff, now: f64) -> Ended {
    if stopped {
        Ended::Leave
    } else if restarting {
        Ended::Restart
    } else if once {
        Ended::Done
    } else {
        match backoff.ended(now) {
            Some(d) => Ended::Again(d),
            None => Ended::GiveUp,
        }
    }
}

/// When an ended service is started again: 1 s, doubling to 30 s; given up after it ended ten
/// times within a minute (then it is shown as broken, not started forever).
#[derive(Debug, Clone, Default)]
pub struct Backoff {
    ends: Vec<f64>,
    pub given_up: bool,
}

impl Backoff {
    /// It ended at `now` (seconds); how long to wait before starting it again, or None.
    pub fn ended(&mut self, now: f64) -> Option<Duration> {
        self.ends.retain(|t| now - t < 60.0);
        self.ends.push(now);
        if self.ends.len() >= 10 {
            self.given_up = true;
            return None;
        }
        let n = self.ends.len() as u32 - 1;
        Some(Duration::from_secs((1u64 << n.min(5)).min(30)))
    }

    pub fn reset(&mut self) {
        self.ends.clear();
        self.given_up = false;
    }
}

/// The modules for these modalias strings that are worth asking for (sysfs's modalias files):
/// unique, in a steady order.
pub fn modaliases<'a>(found: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut v: Vec<String> = found.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    v.sort();
    v.dedup();
    v
}

/// /etc/modules and modules-load.d: a module name a line (and its options), # for comments.
pub fn module_lines(text: &str) -> Vec<Vec<String>> {
    text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty()).map(|l| l.split_whitespace().map(str::to_string).collect()).collect()
}

/// Where each boot step's time at the last boot is kept (`NAME SECONDS` lines), so the boot
/// screen's bar moves evenly (desktop/HANDOFF.md, the boot screen).
pub const BOOT_TIMES: &str = "/var/lib/phai/boot-times";

/// The boot screen's pipe (phai-splash reads `PERCENT<TAB>WORDS`, `done` and `quit` from it).
pub const SPLASH_FIFO: &str = "/run/phai-init/splash";

/// While phai-splash shows: `PID WIDTH HEIGHT PERCENT` (its screen and scale); gone when it ends.
pub const SPLASH_PID: &str = "/run/phai-init/splash.pid";

/// The machine going down with its screen (the owner, 2026-12-08: "ฉันไม่ชอบหน้าดำๆ"): phai-init
/// makes this file before it stops the services, and starts `phai-splash --down`; phai-display,
/// told to stop while it is there, gives its screen to the splash instead of closing it (when the
/// last program holding the card closes it, the kernel shows its text console: tty1's login text).
pub const SPLASH_DOWN: &str = "/run/phai-init/down";

/// Written by `phai-splash --down` when its first picture is made (phai-init waits for it, at most
/// 3 s, before stopping the services).
pub const SPLASH_READY: &str = "/run/phai-init/splash.ready";

/// Written by `phai-splash --down` when the screen is its own (phai-display waits for it, at most
/// 2 s, before closing its card).
pub const SPLASH_SHOWN: &str = "/run/phai-init/splash.shown";

/// What the shutdown screen says, in Thai: `how` is `poweroff`, `reboot` or `halt`.
pub fn down_words(how: &str) -> &'static str {
    match how {
        "reboot" => "กำลังเริ่มเครื่องใหม่",
        _ => "กำลังปิดเครื่อง",
    }
}

/// The same in English: the shutdown screen of a machine whose person chose English, and of the
/// installer's CD after English was chosen on its language page ([`INSTALLER_LANGUAGE`]). Console words.
pub fn down_words_en(how: &str) -> &'static str {
    match how {
        "reboot" => "Restarting",
        _ => "Shutting down",
    }
}

/// [`down_words`] or [`down_words_en`].
pub fn down_words_in(how: &str, english: bool) -> &'static str {
    if english {
        down_words_en(how)
    } else {
        down_words(how)
    }
}

/// The language chosen on the installer's language page on the CD (`en` or `th`), written by phai-display
/// as it is chosen, so the restart after ยกเลิกการติดตั้ง speaks it (the owner, 2026-12-21: what the person sees
/// after choosing English is English). In /run: gone at the next boot, where the CD asks again.
pub const INSTALLER_LANGUAGE: &str = "/run/phai-installer-language";

/// What [`SPLASH_PID`] holds: the splash's pid, its screen's size and its scale in percent.
pub fn parse_splash_pid(text: &str) -> Option<(u32, usize, usize, u16)> {
    let mut f = text.split_whitespace().map(|v| v.parse::<u64>().ok());
    let (pid, w, h, pct) = (f.next()??, f.next()??, f.next()??, f.next()??);
    (w > 0 && h > 0 && pct > 0).then_some((pid as u32, w as usize, h as usize, pct as u16))
}

/// What the boot screen says while a step runs, in Thai (the owner: "ด้านล่างก็มีสถานะ บอกว่ากำลัง
/// ทำอะไรอยู่").
pub fn splash_words(step: &str) -> &'static str {
    match step {
        "devfs" | "dmesg" | "mdev" | "sysctl" | "hostname" => "กำลังเตรียมเครื่อง",
        "hwdrivers" | "modules" | "modloop" => "กำลังโหลดไดรเวอร์",
        "fsck" | "root" | "swap" | "localmount" | "bootmisc" | "seedrng" => "กำลังเตรียมดิสก์",
        "hwclock" | "phai-ntp" | "chronyd" => "กำลังตั้งเวลา",
        "networking" | "phai-dhcp" | "phai-fw" => "กำลังเตรียมเครือข่าย",
        "iwd" | "phai-wifi" => "กำลังเตรียม Wi-Fi",
        "phai-bluetooth" | "bluetooth" => "กำลังเตรียมบลูทูธ",
        "dbus" => "กำลังเริ่มบริการ",
        "syslog" | "crond" | "phai-cron" | "acpid" | "local" => "กำลังเริ่มบริการ",
        "alsa" | "pipewire" | "sound" => "กำลังเตรียมเสียง",
        "phai-display" => "กำลังเปิดหน้าเข้าสู่ระบบ",
        _ => "กำลังเริ่มระบบ",
    }
}

/// The same in English: what the boot screen says on the installer's CD, where no language has been
/// chosen yet and Thai cannot be assumed (the owner, 2026-12-21: "ตรงโหลด driver เอาเป็น ภาษาอังกฤษ"), and
/// on a machine whose person chose English. Console words, so plain ASCII.
pub fn splash_words_en(step: &str) -> &'static str {
    match step {
        "devfs" | "dmesg" | "mdev" | "sysctl" | "hostname" => "Preparing the computer",
        "hwdrivers" | "modules" | "modloop" => "Loading drivers",
        "fsck" | "root" | "swap" | "localmount" | "bootmisc" | "seedrng" => "Preparing the disks",
        "hwclock" | "phai-ntp" | "chronyd" => "Setting the clock",
        "networking" | "phai-dhcp" | "phai-fw" => "Preparing the network",
        "iwd" | "phai-wifi" => "Preparing Wi-Fi",
        "phai-bluetooth" | "bluetooth" => "Preparing Bluetooth",
        "dbus" | "syslog" | "crond" | "phai-cron" | "acpid" | "local" => "Starting services",
        "alsa" | "pipewire" | "sound" => "Preparing sound",
        "phai-display" => "Opening the screen",
        _ => "Starting the system",
    }
}

/// [`splash_words`] or [`splash_words_en`].
pub fn splash_words_in(step: &str, english: bool) -> &'static str {
    if english {
        splash_words_en(step)
    } else {
        splash_words(step)
    }
}

/// What the boot screen says of a step that did not start (the words of [`splash_fail_line`]), in
/// Thai or English.
pub fn splash_fail_words(step: &str, english: bool) -> String {
    let step = step.trim().replace(['\n', '\t'], " ");
    if english {
        format!("{step} did not start; going on")
    } else {
        format!("เริ่ม {step} ไม่สำเร็จ ข้ามไปก่อน")
    }
}

/// The times of the last boot, from [`BOOT_TIMES`]'s text.
pub fn parse_boot_times(text: &str) -> Vec<(String, f64)> {
    text.lines()
        .filter_map(|l| {
            let (n, t) = l.trim().rsplit_once(' ')?;
            let t: f64 = t.parse().ok()?;
            (t.is_finite() && t >= 0.0 && !n.is_empty()).then(|| (n.trim().to_string(), t))
        })
        .collect()
}

pub fn boot_times_text(times: &[(String, f64)]) -> String {
    times.iter().map(|(n, t)| format!("{n} {t:.3}\n")).collect()
}

/// How far the boot is, 0 to 1, when the first `done` of `steps` are done: each step weighs its
/// time at the last boot (at least 20 ms), a step not timed then the mean of those that were (all
/// equal on the first boot). Never goes back as `done` grows; 1 when all are done.
pub fn boot_progress(steps: &[String], done: usize, last: &[(String, f64)]) -> f32 {
    if steps.is_empty() {
        return 1.0;
    }
    let known: Vec<f64> = steps.iter().filter_map(|s| last.iter().find(|(n, _)| n == s).map(|(_, t)| t.max(0.02))).collect();
    let mean = if known.is_empty() { 1.0 } else { known.iter().sum::<f64>() / known.len() as f64 };
    let w: Vec<f64> = steps.iter().map(|s| last.iter().find(|(n, _)| n == s).map(|(_, t)| t.max(0.02)).unwrap_or(mean)).collect();
    let total: f64 = w.iter().sum();
    (w.iter().take(done.min(steps.len())).sum::<f64>() / total).clamp(0.0, 1.0) as f32
}

/// The steps that did not start at this boot, one name a line (phai-display tells the person).
pub const FAILED: &str = "/run/phai-init/failed";

/// The boot screen's line for a step that did not start (the owner, 2026-12-05: "ถ้าโหลดไม่ผ่าน
/// แล้วทำยังไง?"): said in Thai, the boot going on without it.
pub fn splash_fail_line(step: &str) -> String {
    let step = step.trim().replace(['\n', '\t'], " ");
    format!("fail\t{}\t{step}\n", splash_fail_words(&step, false))
}

/// A line for the boot screen's pipe: how far, what it is doing in Thai, and the step's own name
/// (the owner, 2026-12-05: "ไม่เห็นว่า load อะไรอยุ่บ้างเห้นแค่ %").
pub fn splash_line(progress: f32, words: &str, step: &str) -> String {
    let clean = |s: &str| s.trim().replace(['\n', '\t'], " ");
    format!("{}\t{}\t{}\n", (progress.clamp(0.0, 1.0) * 1000.0).round() as u32, clean(words), clean(step))
}

/// A step of no known time (the first boot, a new service): the bar takes this long over most of it.
pub const STEP_GUESS: f64 = 2.0;

/// [`splash_line`] for a boot step about to run, with where the bar will be when it is done and how
/// many seconds it took last time: the bar moves while the step runs (the owner, 2026-12-19: "0% แล้วใช้
/// งานได้เลย น่าจะมี progress bar วิ่งๆ": the drivers are most of a boot, and the bar stood at 0 % through them).
pub fn splash_step_line(steps: &[String], done: usize, last: &[(String, f64)]) -> String {
    let step = steps.get(done).map(String::as_str).unwrap_or("");
    let secs = last.iter().find(|(n, _)| n == step).map_or(STEP_GUESS, |(_, t)| t.clamp(0.02, 600.0));
    let line = splash_line(boot_progress(steps, done, last), splash_words(step), step);
    format!("{}\t{}\t{}\n", line.trim_end_matches('\n'), (boot_progress(steps, done + 1, last) * 1000.0).round() as u32, (secs * 1000.0).round() as u64)
}

/// What a folder everyone writes in (/tmp, /var/tmp) needs so that nothing put there runs set-uid
/// or opens a device through a node made there (nosuid, nodev; the security audit of 2026-12-10,
/// item 15): read from /proc/self/mountinfo (proc(5)).
#[derive(Debug, PartialEq)]
pub enum Sticky {
    /// It is a mount of its own with nosuid and nodev already (fstab said so, or done before).
    Fine,
    /// Not a mount of its own (a folder of the root's file system): bound onto itself first, then
    /// [`Sticky::Remount`] as the bound mount's options say.
    Bind,
    /// Its own mount, remounted with nosuid and nodev added, keeping read-only and noexec when it
    /// has them (a bind remount sets the mount's flags to exactly those given).
    Remount { ro: bool, noexec: bool },
}

pub fn sticky_plan(mountinfo: &str, path: &str) -> Sticky {
    // the last line for the path is the mount on top (one mounted over another comes later)
    let top = mountinfo.lines().filter_map(|l| {
        let f: Vec<&str> = l.split(' ').collect();
        (f.len() > 5 && f[4] == path).then(|| f[5].split(',').map(str::to_string).collect::<Vec<String>>())
    });
    let Some(opts) = top.last() else { return Sticky::Bind };
    let has = |o: &str| opts.iter().any(|x| x == o);
    if has("nosuid") && has("nodev") {
        Sticky::Fine
    } else {
        Sticky::Remount { ro: has("ro"), noexec: has("noexec") }
    }
}

/// A swap line of /etc/fstab (fstab(5): `SPEC FILE swap OPTIONS ...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapLine {
    /// `UUID=...`, `LABEL=...`, a device or a swap file.
    pub spec: String,
    /// `pri=N` (0..=32767).
    pub pri: Option<i32>,
    /// `discard`: the swap's freed pages told to the disk (an SSD).
    pub discard: bool,
}

/// The swap lines of fstab's text that are turned on at boot: type `swap`, not `noauto`; comments,
/// short lines and other file systems left out.
pub fn fstab_swaps(text: &str) -> Vec<SwapLine> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 3 || f[2] != "swap" {
                return None;
            }
            let opts: Vec<&str> = f.get(3).map(|o| o.split(',').collect()).unwrap_or_default();
            if opts.contains(&"noauto") {
                return None;
            }
            let pri = opts.iter().find_map(|o| o.strip_prefix("pri=")).and_then(|p| p.parse::<i32>().ok()).filter(|p| (0..=0x7fff).contains(p));
            let discard = opts.iter().any(|o| *o == "discard" || o.starts_with("discard="));
            Some(SwapLine { spec: f[0].replace("\\040", " "), pri, discard })
        })
        .collect()
}

/// A line of /etc/fstab that init mounts itself: a device of /dev by its path or a partition by its PARTUUID, one type, and options that are flags of mount(2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountLine {
    pub spec: String,
    pub target: String,
    pub fstype: String,
    /// MS_RDONLY 1, MS_NOSUID 2, MS_NODEV 4, MS_NOEXEC 8, MS_NOATIME 1024, MS_RELATIME 1 << 21 (linux/mount.h).
    pub flags: u64,
}

/// What fstab's text has mounted at boot: the lines init mounts itself, and whether some other is left for `mount -a`
/// (by label or UUID, over the network, bound, with options of a file system's own).
pub fn fstab_mounts(text: &str) -> (Vec<MountLine>, bool) {
    let mut left = false;
    let lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let opts: Vec<&str> = f.get(3).map(|o| o.split(',').collect()).unwrap_or_default();
            if f.len() < 3 || f[1] == "/" || !f[1].starts_with('/') || f[2] == "swap" || opts.contains(&"noauto") {
                return None;
            }
            let flags = opts.iter().try_fold(0, |all, o| {
                Some(all | match *o {
                    "ro" => 1,
                    "nosuid" => 2,
                    "nodev" => 4,
                    "noexec" => 8,
                    "noatime" => 1024,
                    "relatime" => 1 << 21,
                    "rw" | "defaults" | "auto" => 0,
                    _ => return None,
                })
            });
            // PARTUUID= is what the setup disc of Phai Kernel writes, and its mount(2) finds the partition; where the kernel does not, `mount -a` is left.
            let plain = (f[0].starts_with("/dev/") || f[0].strip_prefix("PARTUUID=").is_some_and(|g| g.len() == 36)) && f[2] != "auto" && f[2].bytes().all(|b| b.is_ascii_alphanumeric());
            let (Some(flags), true) = (flags, plain) else {
                left = true;
                return None;
            };
            Some(MountLine { spec: f[0].replace("\\040", " "), target: f[1].replace("\\040", " "), fstype: f[2].into(), flags })
        })
        .collect();
    (lines, left)
}

/// swapon(2)'s flags for a line (linux/swap.h: SWAP_FLAG_PREFER 0x8000 with the priority in the
/// low 15 bits, SWAP_FLAG_DISCARD 0x10000).
pub fn swap_flags(l: &SwapLine) -> i32 {
    let mut f = 0;
    if let Some(p) = l.pri {
        f |= 0x8000 | (p & 0x7fff);
    }
    if l.discard {
        f |= 0x10000;
    }
    f
}

/// The swaps on now, from /proc/swaps (a heading line, then `NAME TYPE SIZE USED PRIORITY`;
/// spaces in a name written `\040`).
pub fn active_swaps(proc_swaps: &str) -> Vec<String> {
    proc_swaps.lines().skip(1).filter_map(|l| l.split_whitespace().next().map(|n| n.replace("\\040", " "))).collect()
}

/// What /etc/phai/clock says the hardware clock keeps: `local` → Some(true), `utc` → Some(false),
/// nothing said → None (then the disks decide). Alpine's `clock="local"` form is read too. Not
/// Alpine's /etc/conf.d/hwclock itself: it says UTC on every machine, Windows or not.
pub fn hwclock_local(conf: &str) -> Option<bool> {
    let mut said = None;
    for l in conf.lines() {
        let l = l.trim();
        let v = l.strip_prefix("clock=").unwrap_or(l);
        let v = v.split('#').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'');
        said = match v.to_ascii_lowercase().as_str() {
            "local" | "localtime" => Some(true),
            "utc" | "gmt" => Some(false),
            _ => said,
        };
    }
    said
}

pub use phai_sys::board_clock::{disk_worth_reading, windows_volume};

#[cfg(test)]
mod tests;

/// How long one step of going down may take with nothing moving: an OpenRC script's stop has 30 s, every service together 10.
pub const DOWN_MOST_MS: u64 = 90_000;

/// Whether a step of going down hangs ([`Down::hangs`]): a service's script, an unmount or a flush that waits for a disk which
/// no longer answers, or for a file server that is gone. A step that still writes is never cut off, however slow its disk.
#[derive(Default)]
pub struct Down {
    step: u64,
    least_kb: Option<u64>,
    moved_ms: u64,
}

impl Down {
    /// Step number `step` began `gone_ms` ago and `unwritten_kb` still wait for the disks.
    pub fn hangs(&mut self, step: u64, gone_ms: u64, unwritten_kb: u64) -> bool {
        if step != self.step || self.least_kb.is_none() {
            *self = Down { step, least_kb: Some(unwritten_kb), moved_ms: 0 };
        }
        if self.least_kb.is_some_and(|l| unwritten_kb < l) {
            (self.least_kb, self.moved_ms) = (Some(unwritten_kb), gone_ms);
        }
        gone_ms.saturating_sub(self.moved_ms) >= DOWN_MOST_MS
    }
}

/// What is not on the disks yet, in kB: /proc/meminfo's Dirty and Writeback; 0 when it does not say.
pub fn unwritten_kb(meminfo: &str) -> u64 {
    let of = |name: &str| meminfo.lines().find_map(|l| l.strip_prefix(name)).and_then(|v| v.split_whitespace().next()).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
    of("Dirty:").saturating_add(of("Writeback:"))
}
