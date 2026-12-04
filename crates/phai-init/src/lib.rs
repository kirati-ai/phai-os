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
/// log = /var/log/sshd.log         # where its output goes (this is the default)
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Service {
    pub name: String,
    pub run: String,
    pub before: Vec<String>,
    pub env: Vec<(String, String)>,
    pub wait: Option<String>,
    pub once: bool,
    pub log: String,
}

impl Service {
    pub fn parse(name: &str, text: &str) -> Result<Service, String> {
        let mut s = Service { name: name.into(), log: format!("/var/log/{name}.log"), ..Service::default() };
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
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
                "once" => s.once = matches!(v, "yes" | "true" | "1"),
                "log" => s.log = v.into(),
                _ => return Err(format!("{name} line {}: unknown key {k}", n + 1)),
            }
        }
        if s.run.is_empty() {
            return Err(format!("{name}: no run line"));
        }
        Ok(s)
    }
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
pub const BUILTINS: [&str; 18] = [
    "devfs", "dmesg", "mdev", "hwdrivers", "hwclock", "modules", "sysctl", "hostname", "bootmisc", "fsck", "root", "localmount", "seedrng", "networking", "local", "killprocs", "mount-ro", "savecache",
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
    const FIRST: [&str; 16] =
        ["devfs", "dmesg", "mdev", "hwdrivers", "hwclock", "modules", "sysctl", "hostname", "fsck", "root", "localmount", "bootmisc", "syslog", "seedrng", "phai-fw", "nftables"];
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

#[cfg(test)]
mod tests;
