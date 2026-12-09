//! A crontab, read by POSIX.1-2017's `crontab` (XCU, "crontab", INPUT FILES): five fields of time
//! (minute 0-59, hour 0-23, day of the month 1-31, month 1-12, day of the week 0-6 with Sunday 0),
//! each `*`, a number, a range `a-b` or a list of them; then the command, where `%` ends the
//! command line and the rest, its `%`s made newlines, is the command's standard input.
//!
//! The extensions every cron of Linux reads (cronie's crontab(5), BusyBox crond):
//! - steps: `*/15`, `1-30/2`, `5/10` (from 5 to the end, every 10);
//! - names of months and days, three letters, any case: `jan`-`dec`, `sun`-`sat`; 7 is Sunday too;
//! - `@yearly` (`@annually`), `@monthly`, `@weekly`, `@daily` (`@midnight`), `@hourly`, `@reboot`;
//! - `NAME=value` lines, setting the environment of the jobs after them.
//!
//! The day of the month and the day of the week, as cronie's crontab(5) says: when both are
//! restricted (neither starts with `*`) a day matching either runs the job; otherwise both must
//! match. (BusyBox decides "restricted" by whether every day is in the field, so `*/2` in one of
//! them makes it look at both, OR; here, as in cronie, `*/2` is not restricted, AND.)

use crate::cal::Wall;

/// The longest line read (POSIX's {LINE_MAX} is at least 2048).
pub const MAX_LINE: usize = 4096;

/// When a job runs: at the minutes its schedule matches, or once when the machine starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    At(Schedule),
    Reboot,
}

/// The five fields as sets: bit n is value n.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub minute: u64,
    pub hour: u32,
    /// days 1-31
    pub dom: u32,
    /// months 1-12
    pub month: u16,
    /// 0-6, Sunday 0
    pub dow: u8,
    /// the field starts with `*` (not restricted, for the day rule)
    pub dom_star: bool,
    pub dow_star: bool,
    /// the minute or the hour starts with `*`: a job that runs again and again, which runs while
    /// the clock repeats itself (moved back a little, or summer time ending)
    pub wildcard: bool,
}

impl Schedule {
    /// Whether this wall-clock minute is one of the schedule's.
    pub fn matches(&self, w: &Wall) -> bool {
        self.minute >> w.minute & 1 == 1 && self.hour >> w.hour & 1 == 1 && self.month >> w.month & 1 == 1 && self.day(w)
    }

    /// The day rule (see the top of this file).
    pub fn day(&self, w: &Wall) -> bool {
        let dom = self.dom >> w.day & 1 == 1;
        let dow = self.dow >> w.weekday & 1 == 1;
        if !self.dom_star && !self.dow_star {
            dom || dow
        } else {
            dom && dow
        }
    }
}

/// One job of a crontab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// its line in the file, from 1
    pub line: usize,
    pub when: When,
    /// the schedule as written (`0 2 * * *`, `@daily`)
    pub spec: String,
    /// the command line given to `sh -c`
    pub command: String,
    /// what the command reads on its standard input (the text after the first `%`)
    pub stdin: Option<String>,
    /// the `NAME=value` lines above it, in order
    pub env: Vec<(String, String)>,
}

/// A line that could not be read; the others still are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Reads a crontab: its jobs, and a problem for each line that is neither a job, a `NAME=value`,
/// a comment nor blank.
pub fn parse(text: &str) -> (Vec<Job>, Vec<Problem>) {
    let mut jobs = Vec::new();
    let mut problems = Vec::new();
    let mut env: Vec<(String, String)> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let line = raw.trim_start_matches([' ', '\t']).trim_end_matches(['\r', ' ', '\t']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if raw.len() > MAX_LINE {
            problems.push(Problem { line: n, message: format!("longer than {MAX_LINE} characters") });
            continue;
        }
        if line.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            match env_line(line) {
                Ok((k, v)) => {
                    env.retain(|(name, _)| *name != k);
                    env.push((k, v));
                }
                Err(m) => problems.push(Problem { line: n, message: m }),
            }
            continue;
        }
        match job_line(line) {
            Ok((when, spec, rest)) => {
                let (command, stdin) = percent(rest);
                if command.trim().is_empty() {
                    problems.push(Problem { line: n, message: "no command after the time".into() });
                    continue;
                }
                jobs.push(Job { line: n, when, spec, command, stdin, env: env.clone() });
            }
            Err(m) => problems.push(Problem { line: n, message: m }),
        }
    }
    (jobs, problems)
}

/// `NAME = value`, the value maybe in matching quotes.
fn env_line(line: &str) -> Result<(String, String), String> {
    let Some((k, v)) = line.split_once('=') else {
        return Err("neither a job (five times and a command) nor NAME=value".into());
    };
    let k = k.trim_end_matches([' ', '\t']);
    if k.is_empty() || !k.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("neither a job (five times and a command) nor NAME=value".into());
    }
    if k == "LOGNAME" || k == "USER" {
        return Err(format!("{k} is the crontab's owner and cannot be changed"));
    }
    let mut v = v.trim_matches([' ', '\t']);
    for q in ['"', '\''] {
        if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
            v = &v[1..v.len() - 1];
        }
    }
    Ok((k.to_string(), v.to_string()))
}

/// The time of a job line and the rest of it (the command, `%`s not read yet).
fn job_line(line: &str) -> Result<(When, String, &str), String> {
    if let Some(at) = line.strip_prefix('@') {
        let (word, rest) = split_blank(at);
        let five = match word.to_ascii_lowercase().as_str() {
            "yearly" | "annually" => "0 0 1 1 *",
            "monthly" => "0 0 1 * *",
            "weekly" => "0 0 * * 0",
            "daily" | "midnight" => "0 0 * * *",
            "hourly" => "0 * * * *",
            "reboot" => return Ok((When::Reboot, "@reboot".into(), rest)),
            _ => return Err(format!("@{word} is not a time (@yearly, @annually, @monthly, @weekly, @daily, @midnight, @hourly, @reboot)")),
        };
        let f: Vec<&str> = five.split(' ').collect();
        return Ok((When::At(schedule([f[0], f[1], f[2], f[3], f[4]])?), format!("@{word}"), rest));
    }
    let mut rest = line;
    let mut f = [""; 5];
    for (i, slot) in f.iter_mut().enumerate() {
        let (w, r) = split_blank(rest);
        if w.is_empty() {
            return Err(format!("only {i} of the five times (minute hour day month weekday)"));
        }
        *slot = w;
        rest = r;
    }
    Ok((When::At(schedule(f)?), f.join(" "), rest))
}

/// The first word and what follows it, blanks between them dropped.
fn split_blank(s: &str) -> (&str, &str) {
    let end = s.find([' ', '\t']).unwrap_or(s.len());
    (&s[..end], s[end..].trim_start_matches([' ', '\t']))
}

/// The five fields read.
pub fn schedule(f: [&str; 5]) -> Result<Schedule, String> {
    let minute = field(f[0], "minute", 0, 59, &[])?;
    let hour = field(f[1], "hour", 0, 23, &[])? as u32;
    let dom = field(f[2], "day of the month", 1, 31, &[])? as u32;
    let month = field(f[3], "month", 1, 12, &MONTHS)? as u16;
    let mut dow = field(f[4], "day of the week", 0, 7, &DAYS)?;
    if dow >> 7 & 1 == 1 {
        dow = (dow | 1) & 0x7f; // 7 is Sunday too
    }
    Ok(Schedule { minute, hour, dom, month, dow: dow as u8, dom_star: f[2].starts_with('*'), dow_star: f[4].starts_with('*'), wildcard: f[0].starts_with('*') || f[1].starts_with('*') })
}

/// One field: a list of `*`, `n`, `a-b`, each maybe `/step`. `names` are the field's words, the
/// first of them `lo` (months from 1, days from 0).
fn field(text: &str, what: &str, lo: u32, hi: u32, names: &[&str]) -> Result<u64, String> {
    let value = |s: &str| -> Result<u32, String> {
        if let Ok(n) = s.parse::<u32>() {
            if (lo..=hi).contains(&n) {
                return Ok(n);
            }
            return Err(format!("{n} is not a {what} ({lo}-{hi})"));
        }
        let l = s.to_ascii_lowercase();
        match names.iter().position(|n| *n == l) {
            Some(i) => Ok(lo + i as u32),
            None => Err(format!("{s:?} is not a {what}")),
        }
    };
    let mut bits = 0u64;
    for item in text.split(',') {
        if item.is_empty() {
            return Err(format!("an empty item in the {what} {text:?}"));
        }
        let (base, step) = match item.split_once('/') {
            Some((b, s)) => match s.parse::<u32>() {
                Ok(n) if n >= 1 && n <= hi.max(1) => (b, Some(n)),
                _ => return Err(format!("{s:?} is not a step for the {what} (1-{hi})")),
            },
            None => (item, None),
        };
        let (a, b) = if base == "*" {
            (lo, hi)
        } else if let Some((x, y)) = base.split_once('-') {
            let (x, y) = (value(x)?, value(y)?);
            if x > y {
                return Err(format!("{base} goes backwards in the {what}"));
            }
            (x, y)
        } else {
            let x = value(base)?;
            // `5/10`: from 5 to the end; `5` alone: 5
            (x, if step.is_some() { hi } else { x })
        };
        let step = step.unwrap_or(1);
        let mut v = a;
        while v <= b {
            bits |= 1 << v;
            v += step;
        }
    }
    Ok(bits)
}

/// The command and its standard input (POSIX: `%` is a newline, and only the first line is the
/// command; `\%` is a `%` itself).
pub fn percent(rest: &str) -> (String, Option<String>) {
    let mut lines: Vec<String> = vec![String::new()];
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'%') => {
                chars.next();
                lines.last_mut().unwrap().push('%');
            }
            '%' => lines.push(String::new()),
            _ => lines.last_mut().unwrap().push(c),
        }
    }
    let command = lines.remove(0);
    if lines.is_empty() {
        return (command, None);
    }
    let mut input = lines.join("\n");
    input.push('\n');
    (command, Some(input))
}

/// The folder of a line that is exactly `run-parts DIR` (DIR absolute): phai-cron runs it itself.
pub fn run_parts(command: &str) -> Option<&str> {
    let mut w = command.split_whitespace();
    match (w.next(), w.next(), w.next()) {
        (Some("run-parts"), Some(dir), None) if dir.starts_with('/') => Some(dir.trim_end_matches('/')).filter(|d| !d.is_empty()),
        _ => None,
    }
}

/// A name run-parts runs (Debian's and BusyBox's rule): letters, digits, `_` and `-` only, so a
/// `.dpkg-old`, `~` or `.apk-new` beside the scripts is not run.
pub fn run_parts_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The folders that are caught up after the machine was off when their time came (anacron's
/// work): Alpine's daily, weekly and monthly. The 15-minute and hourly ones are not.
pub fn catch_up_dir(command: &str) -> bool {
    matches!(run_parts(command), Some("/etc/periodic/daily" | "/etc/periodic/weekly" | "/etc/periodic/monthly"))
}
