//! phai-cron: Phai's cron, in BusyBox crond's place (blueprint 2.8, "everything but the kernel is
//! Rust"). It reads the crontabs of /etc/crontabs (one a person, named by their login) as POSIX's
//! `crontab` writes them, runs each job at its minutes as that person, and catches up Alpine's
//! daily, weekly and monthly folders when the machine was off at their time, as anacron does.
//!
//! - `tab`: a crontab read (the five fields, `%`, `NAME=value`, `@daily`...);
//! - `cal`: wall-clock minutes and their dates;
//! - `plan`: what is due each minute, the clock moved, summer time, catching up;
//! - here: the small rules of the files and processes the daemon (main.rs) keeps.

pub mod cal;
pub mod plan;
pub mod tab;

#[cfg(test)]
mod tests;

/// Where each person's crontab is, named by their login (BusyBox's and Alpine's place).
pub const CRONTABS: &str = "/etc/crontabs";
/// The largest crontab read: past it the file is refused, not read in part.
pub const MAX_FILE: u64 = 256 * 1024;
/// The most of a run's output kept in the log; the rest is read and dropped, so the job never
/// waits on a full pipe.
pub const MAX_OUTPUT: usize = 64 * 1024;
/// The log is moved to `.old` (one kept) when it reaches this.
pub const MAX_LOG: u64 = 1 << 20;

/// Why a crontab file is not used, or None: it must be written only by its owner, and owned by
/// root or the person it is named after (else anyone who could write it would run commands as
/// that person, root's file as root).
pub fn file_refused(mode: u32, owner: u32, person: u32) -> Option<&'static str> {
    if mode & 0o022 != 0 {
        return Some("others can write it (chmod 600)");
    }
    if owner != 0 && owner != person {
        return Some("it belongs to someone else");
    }
    None
}

/// The start time of a process (field 22 of /proc/PID/stat, in clock ticks since boot): with the
/// pid it names one process, even after the pid is given to another.
pub fn proc_start(stat: &str) -> Option<u64> {
    // the name (field 2) is in parentheses and may hold spaces and ")": read after the last ")"
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// A running mark: `PID START`.
pub fn parse_mark(text: &str) -> Option<(u32, u64)> {
    let mut w = text.split_whitespace();
    Some((w.next()?.parse().ok()?, w.next()?.parse().ok()?))
}

/// A job's name for its marks and stamps: the same job keeps it when the files are read again
/// (its person, time and command; not its line number). FNV-1a, 64 bits, as hex.
pub fn key(person: &str, spec: &str, command: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in person.bytes().chain([0]).chain(spec.bytes()).chain([0]).chain(command.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The output kept of a run: at most MAX_OUTPUT bytes, cut at a character's start, and whether
/// it was cut.
pub fn kept_output(out: &[u8]) -> (String, bool) {
    if out.len() <= MAX_OUTPUT {
        return (String::from_utf8_lossy(out).into_owned(), false);
    }
    let mut end = MAX_OUTPUT;
    while end > 0 && out[end] & 0xc0 == 0x80 {
        end -= 1;
    }
    (String::from_utf8_lossy(&out[..end]).into_owned(), true)
}

/// A login name a crontab may be named after (BusyBox's `cron.update` and editors' leftovers,
/// `root~`, `.root.swp`, are not).
pub fn person_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 32 && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}
