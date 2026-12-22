//! `phai-rc`: Phai's OpenRC (docs/blueprint.md 2.8, ร3; docs/init.md 2).
//!
//! Alpine's packages bring their services as OpenRC scripts (`#!/sbin/openrc-run`, in
//! /etc/init.d): sh with a `depend()` and variables (`command`, `command_args`, `pidfile`,
//! `supervisor`...) or functions (`start`, `stop`...). What such a script may use is OpenRC's
//! documented interface, openrc-run(8): its variables, its phases (start_pre, start, start_post,
//! stop_pre, stop, stop_post, status, extra commands), and a small set of shell functions
//! (ebegin, eend, einfo, ewarn, eerror, yesno, checkpath, ...). Phai writes that interface itself:
//! [`PRELUDE`] is the shell side, written here from the manual page (not OpenRC's code); the
//! work behind it (daemons started and stopped, pid files, supervision, checkpath) is Rust.
//!
//! What is decided on text is here and tested anywhere: [`parse_depend`], [`runlevel_change`],
//! the action [`plan`] for a script.

/// The shell functions and default phases every script runs with (openrc-run(8)). `$PHAI_RC`
/// is this program, for the work done in Rust.
pub const PRELUDE: &str = r#"
RC_SVCNAME="$SVCNAME"; export RC_SVCNAME SVCNAME
_ind=""
ebegin() { printf ' * %s%s ...\n' "$_ind" "$*"; }
eend() { _r=${1:-0}; [ $# -gt 0 ] && shift; [ "$_r" -eq 0 ] || { [ $# -gt 0 ] && printf ' * %s%s\n' "$_ind" "$*" >&2; }; return "$_r"; }
ewend() { _r=${1:-0}; [ $# -gt 0 ] && shift; [ "$_r" -eq 0 ] || { [ $# -gt 0 ] && printf ' * %s%s\n' "$_ind" "$*" >&2; }; return "$_r"; }
einfo() { printf ' * %s%s\n' "$_ind" "$*"; }
einfon() { printf ' * %s%s' "$_ind" "$*"; }
ewarn() { printf ' * %s%s\n' "$_ind" "$*" >&2; }
eerror() { printf ' * %s%s\n' "$_ind" "$*" >&2; }
veinfo() { [ "${EINFO_VERBOSE:-NO}" = YES ] && einfo "$@"; return 0; }
vebegin() { [ "${EINFO_VERBOSE:-NO}" = YES ] && ebegin "$@"; return 0; }
veend() { eend "$@"; }
vewarn() { [ "${EINFO_VERBOSE:-NO}" = YES ] && ewarn "$@"; return 0; }
eindent() { _ind="$_ind  "; }
eoutdent() { _ind="${_ind%  }"; }
yesno() { case "$1" in [Yy][Ee][Ss]|[Tt][Rr][Uu][Ee]|[Oo][Nn]|1) return 0;; [Nn][Oo]|[Ff][Aa][Ll][Ss][Ee]|[Oo][Ff][Ff]|0|'') return 1;; *) _v=$(eval echo "\$$1" 2>/dev/null); case "$_v" in [Yy][Ee][Ss]|[Tt][Rr][Uu][Ee]|[Oo][Nn]|1) return 0;; esac; return 1;; esac; }
get_bootparam() { for _w in $(cat /proc/cmdline); do case "$_w" in "$1"|"$1"=*) return 0;; esac; done; return 1; }
checkpath() { "$PHAI_RC" checkpath "$@"; }
service_set_value() { mkdir -p "/run/phai-rc/$SVCNAME/values"; printf '%s' "$2" > "/run/phai-rc/$SVCNAME/values/$1"; }
service_get_value() { cat "/run/phai-rc/$SVCNAME/values/$1" 2>/dev/null; }
mark_service_started() { :; }
mark_service_stopped() { :; }
service_started() { "$PHAI_RC" started "${1:-$SVCNAME}"; }
service_stopped() { ! "$PHAI_RC" started "${1:-$SVCNAME}"; }
service_inactive() { return 1; }
is_older_than() { return 1; }
# mountinfo(8): `--quiet PATH...` is 0 when every PATH is a mount point (/proc/mounts), as
# Alpine's modloop and localmount ask; without --quiet the mount points named, or all of them
mountinfo() { _q=; while [ "${1#-}" != "$1" ]; do [ "$1" = --quiet ] || [ "$1" = -q ] && _q=1; shift; done; if [ $# -eq 0 ]; then [ -n "$_q" ] || cut -d' ' -f2 /proc/mounts; return 0; fi; for _m in "$@"; do _m="${_m%/}"; [ -z "$_m" ] && _m=/; cut -d' ' -f2 /proc/mounts | grep -qxF -- "$_m" || return 1; [ -n "$_q" ] || echo "$_m"; done; return 0; }
need() { :; }; use() { :; }; want() { :; }; after() { :; }; before() { :; }; provide() { :; }; keyword() { :; }; config() { :; }
depend() { :; }
start_pre() { :; }; start_post() { :; }; stop_pre() { :; }; stop_post() { :; }
# the daemon's pid file: the script's own; with a supervisor and none given, the supervisor's
# (the name supervise-daemon(8) uses, so OpenRC's and Phai's read each other's)
_pidfile() {
  if [ -n "$pidfile" ]; then echo "$pidfile"
  elif [ "${supervisor:-}" = supervise-daemon ]; then echo "/run/supervise-$SVCNAME.pid"
  else echo "/run/$SVCNAME.pid"; fi
}
start() {
  [ -n "$command" ] || { eerror "$SVCNAME has no command"; return 1; }
  ebegin "Starting ${name:-$SVCNAME}"
  "$PHAI_RC" daemon start "$SVCNAME" "$(_pidfile)" "${supervisor:-}" "${command_background:-no}" "${command_user:-}" "${directory:-}" "${output_log:-}" "${error_log:-}" "${respawn_delay:-}" "${respawn_max:-}" "${umask:-}" -- "$command" $command_args $command_args_background
  eend $?
}
stop() {
  ebegin "Stopping ${name:-$SVCNAME}"
  "$PHAI_RC" daemon stop "$SVCNAME" "$(_pidfile)" "${retry:-${stopsig:-TERM}/5}"
  eend $?
}
status() {
  # openrc-run(8): stopped (3) when never started; for a daemon that was started, crashed (32)
  # when its process is gone; otherwise started (0)
  if ! "$PHAI_RC" started "$SVCNAME"; then einfo "status: stopped"; return 3; fi
  if [ -n "$command" ] && [ -n "${pidfile:-}${supervisor:-}" -o "${command_background:-no}" = yes -o "${command_background:-no}" = true ]; then
    if "$PHAI_RC" daemon status "$SVCNAME" "$(_pidfile)"; then einfo "status: started"; return 0; fi
    eerror "status: crashed"; return 32
  fi
  einfo "status: started"; return 0
}
"#;

/// What a `depend()` declares (openrc-run(8), "Dependencies").
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Depend {
    pub need: Vec<String>,
    pub use_: Vec<String>,
    pub want: Vec<String>,
    pub after: Vec<String>,
    pub before: Vec<String>,
    pub provide: Vec<String>,
    pub keyword: Vec<String>,
}

/// The shell that prints a script's depend() as lines ("need net", "after firewall"...).
pub fn depend_shell(script: &str) -> String {
    format!(
        "{PRELUDE}\nfor _k in need use want after before provide keyword config; do eval \"$_k() {{ echo $_k \\\"\\$@\\\"; }}\"; done\n. '{}'\ndepend\n",
        script.replace('\'', "")
    )
}

/// Reads those lines.
pub fn parse_depend(out: &str) -> Depend {
    let mut d = Depend::default();
    for l in out.lines() {
        let mut w = l.split_whitespace();
        let Some(k) = w.next() else { continue };
        let v: Vec<String> = w.map(str::to_string).collect();
        match k {
            "need" => d.need.extend(v),
            "use" => d.use_.extend(v),
            "want" => d.want.extend(v),
            "after" => d.after.extend(v),
            "before" => d.before.extend(v),
            "provide" => d.provide.extend(v),
            "keyword" => d.keyword.extend(v),
            _ => {}
        }
    }
    d
}

/// The phases an action runs (openrc-run(8)): None for an action the script does not have.
pub fn plan(action: &str, extra: &[String]) -> Option<Vec<&'static str>> {
    Some(match action {
        "start" => vec!["start_pre", "start", "start_post"],
        "stop" => vec!["stop_pre", "stop", "stop_post"],
        "status" => vec!["status"],
        "restart" => vec!["stop_pre", "stop", "stop_post", "start_pre", "start", "start_post"],
        a if extra.iter().any(|e| e == a) => vec![],
        _ => return None,
    })
}

/// The commands a script adds (`extra_commands`, `extra_started_commands`), read from its text.
pub fn extra_commands(script_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in script_text.lines() {
        let l = l.trim();
        for key in ["extra_commands=", "extra_started_commands=", "extra_stopped_commands="] {
            if let Some(v) = l.strip_prefix(key) {
                out.extend(v.trim_matches(|c| c == '"' || c == '\'').split_whitespace().map(str::to_string));
            }
        }
    }
    out
}

/// What `rc-update add|del NAME LEVEL` does to /etc/runlevels: the link to make or take away.
pub fn runlevel_change(op: &str, name: &str, level: &str) -> Result<(String, Option<String>), String> {
    let ok = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && s != "." && s != "..";
    if !ok(name) || !ok(level) {
        return Err("names are letters, digits, '-', '_' and '.'".into());
    }
    let link = format!("/etc/runlevels/{level}/{name}");
    match op {
        "add" => Ok((link, Some(format!("/etc/init.d/{name}")))),
        "del" | "delete" => Ok((link, None)),
        _ => Err(format!("rc-update: unknown {op} (add or del)")),
    }
}

/// Phai's firewall program: after `rc-update add|del NAME`, `phai-fw refresh NAME` opens or closes
/// the ports that are `on NAME` in /etc/phai/firewall.conf (SSH's 22: docs/security.md, closed by
/// default). phai-fw decides whether anything changes; a link to phai-fw itself changes nothing.
pub const PHAI_FW: &str = "/usr/local/bin/phai-fw";

/// The command rc-update runs after changing `name`'s link, if any.
pub fn firewall_refresh(name: &str) -> Option<[String; 3]> {
    (name != "phai-fw").then(|| [PHAI_FW.to_string(), "refresh".to_string(), name.to_string()])
}

/// `checkpath`'s arguments (openrc-run(8): -d dir, -f file, -p pipe, -D/-F truncate, -m mode,
/// -o owner[:group], -W writable test, -q quiet).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CheckPath {
    pub kind: char,
    pub truncate: bool,
    pub mode: Option<u32>,
    pub owner: Option<String>,
    pub writable_test: bool,
    pub paths: Vec<String>,
}

pub fn parse_checkpath(args: &[String]) -> Result<CheckPath, String> {
    // getopt_long's forms, as OpenRC reads them: a value joined to its letter (`-m755`, dbus's
    // script, Alpine 3.24) or after `=` (`--mode=0755`), and letters together (`-dq`)
    let mut v = Vec::new();
    for a in args {
        if let Some((k, val)) = a.split_once('=').filter(|(k, _)| k.starts_with("--")) {
            v.extend([k.to_string(), val.to_string()]);
        } else if a.len() > 2 && a.starts_with('-') && !a.starts_with("--") {
            let mut rest = &a[1..];
            while let Some(ch) = rest.chars().next() {
                rest = &rest[ch.len_utf8()..];
                v.push(format!("-{ch}"));
                if matches!(ch, 'm' | 'o') {
                    if !rest.is_empty() {
                        v.push(rest.to_string());
                    }
                    break;
                }
            }
        } else {
            v.push(a.clone());
        }
    }
    let args = &v[..];
    let mut c = CheckPath { kind: 'f', ..CheckPath::default() };
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let take = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i).cloned().ok_or_else(|| format!("checkpath: {a} needs a value"))
        };
        match a {
            "-d" | "--directory" => c.kind = 'd',
            "-D" | "--directory-truncate" => {
                c.kind = 'd';
                c.truncate = true;
            }
            "-f" | "--file" => c.kind = 'f',
            "-F" | "--file-truncate" => {
                c.kind = 'f';
                c.truncate = true;
            }
            "-p" | "--pipe" => c.kind = 'p',
            "-m" | "--mode" => c.mode = Some(u32::from_str_radix(&take(&mut i)?, 8).map_err(|_| "checkpath: mode is octal")?),
            "-o" | "--owner" => c.owner = Some(take(&mut i)?),
            "-W" | "--writable" => c.writable_test = true,
            "-q" | "--quiet" | "-s" | "--symlinks" => {}
            p if !p.starts_with('-') => c.paths.push(p.into()),
            other => return Err(format!("checkpath: unknown {other}")),
        }
        i += 1;
    }
    if c.paths.is_empty() {
        return Err("checkpath: no path".into());
    }
    Ok(c)
}

/// Alpine's own OpenRC program for a name phai-rc answers to (links in /usr/local/sbin, first in
/// PATH): used when phai-init is not PID 1 (the way back, OpenRC booted), where Phai's answers
/// would ask a phai-init that is not there.
pub fn openrc_own(name: &str) -> Option<&'static str> {
    match name {
        "rc-service" => Some("/sbin/rc-service"),
        "rc-update" => Some("/sbin/rc-update"),
        "rc-status" => Some("/bin/rc-status"),
        _ => None,
    }
}

/// phai-init's word for a service in OpenRC's, and `status`'s exit code (openrc-run(8): 0 started,
/// 3 stopped): a task that is done is started, as OpenRC says of a script that only did something.
pub fn phai_status(state: &str) -> (&str, i32) {
    match state {
        "running" => ("started", 0),
        "done" => ("started (a task, done)", 0),
        other => (other, 3),
    }
}

/// A signal name or number (`TERM`, `SIGTERM`, `15`) for retry schedules.
pub fn signal(s: &str) -> Option<i32> {
    let s = s.trim_start_matches("SIG");
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    Some(match s {
        "HUP" => 1,
        "INT" => 2,
        "QUIT" => 3,
        "KILL" => 9,
        "USR1" => 10,
        "USR2" => 12,
        "TERM" => 15,
        "CONT" => 18,
        "STOP" => 19,
        _ => return None,
    })
}

/// A stop schedule (`retry`): "TERM/5" or "SIGTERM/30/SIGKILL/5" or a bare "5" (TERM, then KILL).
pub fn retry_schedule(s: &str) -> Vec<(i32, u64)> {
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() == 1 {
        if let Ok(t) = parts[0].parse::<u64>() {
            return vec![(15, t), (9, 5)];
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let sig = signal(parts[i]).unwrap_or(15);
        let t = parts.get(i + 1).and_then(|t| t.parse().ok()).unwrap_or(5);
        out.push((sig, t));
        i += 2;
    }
    if out.is_empty() {
        out.push((15, 5));
    }
    out
}

/// A process's state letter from its /proc/PID/stat (proc(5): after the name in brackets, which
/// may itself hold ')' or spaces). `Z` (zombie) and `X` (dead) have ended: waiting for a stopped
/// daemon must not count them as running (seen 2026-12-08: iwd, stopped under phai-init, stayed
/// a zombie until PID 1 reaped it after the script, so every stop "did not stop" and the next
/// start found it "already started" while nothing ran).
pub fn proc_state(stat: &str) -> Option<char> {
    stat.get(stat.rfind(')')? + 1..)?.trim_start().chars().next()
}

#[cfg(test)]
mod tests;
