//! The dashboard's charts (/phai/, docs/decisions.md 2026-12-16): the last hour of the machine a minute, read by phaid
//! itself every 5 s ([`phai_sys::perf::Hour`]: at most 60 values a series, however long phaid runs) and answered to
//! the `history` command (docs/ipc.md). Nothing of the hour is written to disk: phaid started again begins an empty
//! hour. Beside it: the office's people signed in today by the hour, counted from the directory's log (which survives
//! a restart), and the last [`NIGHTS`] nightly backups, each night's result kept in [`NIGHTS_FILE`].

use phai_json::Value;
use phai_sys::perf::Hour;
use std::path::Path;
use std::sync::Mutex;

/// Each nightly backup's result, a line a night (`DATE UNIX ok|fail BYTES MS WHY`), the last [`NIGHTS`] nights.
pub const NIGHTS_FILE: &str = "/var/lib/phai/nightly.log";
/// Nights shown and kept.
pub const NIGHTS: usize = phai_backup::NIGHTS;
/// The most of a log read for today's sign-ins (the directory's log turns over at 1 MiB, so two files).
const LOG_READ: u64 = 2 << 20;
/// The most of a failure's words kept.
const WHY_MOST: usize = 200;

static HOUR: Mutex<Option<(Hour, u64, u32, u64)>> = Mutex::new(None);

/// How often the machine is read.
#[cfg_attr(not(unix), allow(dead_code))]
pub const EVERY_SECONDS: u64 = 5;

/// The minute now (seconds since 1970 / 60).
#[cfg(unix)]
fn minute_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 60).unwrap_or(0)
}

/// One reading, `secs` after the last.
pub fn add(now: phai_sys::perf::Raw, secs: f64, minute: u64) {
    let mut g = HOUR.lock().unwrap_or_else(|e| e.into_inner());
    let e = g.get_or_insert_with(|| (Hour::default(), minute, 0, 0));
    e.0.add(now, secs, minute);
    e.1 = minute;
    e.2 = now.cpus as u32;
    e.3 = now.mem_total_kib;
}

/// The reading thread (Linux).
#[cfg(unix)]
pub fn start() {
    let _ = std::thread::Builder::new().name("history".into()).stack_size(128 << 10).spawn(|| {
        let mut last = std::time::Instant::now();
        loop {
            add(phai_sys::perf::read_raw(), last.elapsed().as_secs_f64(), minute_now());
            last = std::time::Instant::now();
            std::thread::sleep(std::time::Duration::from_secs(EVERY_SECONDS));
        }
    });
}

/// The local date (`YYYY-MM-DD`) of `unix`, `offset` seconds east of UTC.
fn date(unix: u64, offset: i64) -> String {
    let (y, m, d) = phai_sys::tz::civil_from_days((unix as i64 + offset).div_euclid(86400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// The office's people signed in at a Phai Desktop today (the local day of `now`), by the hour: each person counted
/// once an hour, read from the directory's log (`UNIX BY LOGIN signed in`, BY ending `(link)`; the admin pages' and
/// refused lines are not counted). Hours still to come are None. A line that is not this shape is skipped.
pub fn people_today(log: &str, now: u64, offset: i64) -> [Option<u32>; 24] {
    let start = ((now as i64 + offset).div_euclid(86400) * 86400 - offset) as u64;
    let mut seen: Vec<std::collections::HashSet<&str>> = vec![Default::default(); 24];
    for line in log.lines() {
        let mut w = line.splitn(3, ' ');
        let (Some(t), Some(by), Some(what)) = (w.next(), w.next(), w.next()) else { continue };
        let Ok(t) = t.parse::<u64>() else { continue };
        let Some(login) = what.strip_suffix(" signed in") else { continue };
        if !by.ends_with("(link)") || login.contains(' ') || t < start || t > now || t - start >= 86400 {
            continue;
        }
        seen[((t - start) / 3600) as usize].insert(login);
    }
    let hour_now = ((now - start) / 3600) as usize;
    std::array::from_fn(|h| (h <= hour_now).then(|| seen[h].len() as u32))
}

/// The end of a file, at most `most` bytes, cut to whole lines.
fn tail(path: &Path, most: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(most);
    let mut b = Vec::new();
    if f.seek(SeekFrom::Start(from)).is_err() || f.take(most).read_to_end(&mut b).is_err() {
        return String::new();
    }
    let s = String::from_utf8_lossy(&b).into_owned();
    match (from > 0, s.find('\n')) {
        (true, Some(i)) => s[i + 1..].to_string(),
        _ => s,
    }
}

/// Today's sign-ins on this machine: the directory's log and the one it turned over from.
fn people_here(now: u64) -> [Option<u32>; 24] {
    let log = crate::dir::Place::machine().log;
    let text = tail(&log.with_extension("log.1"), LOG_READ / 2) + &tail(&log, LOG_READ / 2);
    people_today(&text, now, phai_sys::tz::local_offset(now as i64) as i64)
}

/// One night's result.
#[derive(Debug, Clone, PartialEq)]
pub struct Night {
    pub date: String,
    pub at: u64,
    pub ok: bool,
    pub bytes: u64,
    pub ms: u64,
    pub why: String,
}

/// The nights in `text`, oldest first, one a date (the latest line of it), at most [`NIGHTS`]; a line not of this
/// shape is skipped.
pub fn read_nights(text: &str) -> Vec<Night> {
    let mut out: Vec<Night> = Vec::new();
    for line in text.lines() {
        let w: Vec<&str> = line.splitn(6, ' ').collect();
        let [date, at, ok, bytes, ms, rest @ ..] = w.as_slice() else { continue };
        let (Ok(at), Ok(bytes), Ok(ms)) = (at.parse(), bytes.parse(), ms.parse()) else { continue };
        if date.len() != 10 || !date.bytes().all(|b| b.is_ascii_digit() || b == b'-') || !matches!(*ok, "ok" | "fail") {
            continue;
        }
        let n = Night { date: date.to_string(), at, ok: *ok == "ok", bytes, ms, why: rest.first().unwrap_or(&"").to_string() };
        out.retain(|o| o.date != n.date);
        out.push(n);
    }
    out.sort_by(|a, b| a.date.cmp(&b.date));
    let cut = out.len().saturating_sub(NIGHTS);
    out.drain(..cut);
    out
}

/// `nights` with `n` (its date's earlier result replaced), as the file's text.
pub fn write_nights(mut nights: Vec<Night>, n: Night) -> String {
    let why: String = n.why.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(WHY_MOST).collect();
    nights.retain(|o| o.date != n.date);
    nights.push(Night { why, ..n });
    nights.sort_by(|a, b| a.date.cmp(&b.date));
    let cut = nights.len().saturating_sub(NIGHTS);
    nights.drain(..cut);
    nights.iter().map(|n| format!("{} {} {} {} {} {}\n", n.date, n.at, if n.ok { "ok" } else { "fail" }, n.bytes, n.ms, n.why)).collect()
}

/// A nightly backup ended (`backup` with `nightly`): its result written to `file` (0644 is enough: no secret in it,
/// only sizes and the error's words; written whole and moved into place, so a power cut leaves the old or the new).
pub fn night_done(file: &Path, now: u64, result: &Result<Value, phai_ipc::Fault>) {
    let n = match result {
        Ok(v) => Night { date: String::new(), at: now, ok: true, bytes: v.get("size").and_then(Value::as_u64).unwrap_or(0), ms: v.get("ms").and_then(Value::as_u64).unwrap_or(0), why: String::new() },
        Err(e) => Night { date: String::new(), at: now, ok: false, bytes: 0, ms: 0, why: e.message.clone() },
    };
    let n = Night { date: date(now, phai_sys::tz::local_offset(now as i64) as i64), ..n };
    let text = write_nights(read_nights(&tail(file, 64 << 10)), n);
    let tmp = file.with_extension("log.new");
    if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, file)) {
        eprintln!("phaid: {}: {e}", file.display());
    }
}

fn nights_json(nights: &[Night]) -> Value {
    Value::Array(
        nights
            .iter()
            .map(|n| Value::object([("date", Value::from(n.date.as_str())), ("ok", Value::from(n.ok)), ("bytes", Value::from(n.bytes)), ("ms", Value::from(n.ms)), ("why", Value::from(n.why.as_str()))]))
            .collect(),
    )
}

fn people_json(p: &[Option<u32>; 24]) -> Value {
    Value::Array(p.iter().map(|x| x.map(|n| Value::from(n as u64)).unwrap_or(Value::Null)).collect())
}

/// What `history` answers.
pub fn json() -> Value {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut v = hour_json();
    if let Value::Object(m) = &mut v {
        m.push(("people".into(), people_json(&people_here(now))));
        m.push(("nights".into(), nights_json(&read_nights(&tail(Path::new(NIGHTS_FILE), 64 << 10)))));
    }
    v
}

fn hour_json() -> Value {
    let g = HOUR.lock().unwrap_or_else(|e| e.into_inner());
    let Some((h, minute, cpus, total)) = g.as_ref() else {
        return Value::object([("minutes", Value::Array(vec![])), ("cpu", Value::Array(vec![])), ("mem", Value::Array(vec![])), ("net", Value::Array(vec![])), ("cpus", Value::from(0u64)), ("mem_total_kib", Value::from(0u64))]);
    };
    let n = h.cpu.len() as u64;
    // the closed minutes end with the one before the minute being summed
    let first = minute.saturating_sub(n);
    let num = |x: f64| if x.is_finite() { Value::from(x) } else { Value::Null };
    Value::object([
        ("minutes", Value::Array((0..n).map(|i| Value::from(first + i)).collect())),
        ("cpu", Value::Array(h.cpu.iter().map(|x| num(*x as f64)).collect())),
        ("mem", Value::Array(h.mem.iter().map(|x| num(*x as f64)).collect())),
        ("net", Value::Array(h.net.iter().map(|x| num(*x)).collect())),
        ("cpus", Value::from(*cpus as u64)),
        ("mem_total_kib", Value::from(*total)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer: closed minutes only, named by their minute, a minute with no reading null.
    #[test]
    fn the_hour_as_json() {
        let a = phai_sys::perf::Raw { cpu_busy: 0, cpu_total: 0, cpus: 4, cores: 4, mem_used_kib: 200, mem_total_kib: 800, rx: 0, tx: 0, read: 0, written: 0 };
        let at = |i: u64| phai_sys::perf::Raw { cpu_busy: i * 25, cpu_total: i * 100, rx: i * 10, ..a };
        add(at(0), 5.0, 1000);
        add(at(1), 5.0, 1000);
        add(at(2), 5.0, 1001);
        add(at(3), 5.0, 1003);
        let j = json().to_json();
        assert!(j.contains("\"minutes\":[1000,1001,1002]"), "{j}");
        assert!(j.contains("\"cpu\":[0.25,0.25,null]") && j.contains("\"cpus\":4") && j.contains("\"mem_total_kib\":800"), "{j}");
    }

    /// Office people by the hour of today (Thailand, +7): each person once an hour; the admin pages', refused,
    /// yesterday's and odd lines not counted; hours to come null.
    #[test]
    fn people_by_the_hour() {
        let off = 7 * 3600;
        // 2026-12-17 00:00 in Thailand
        let day = 1_797_440_400u64;
        let day = day - (day + off as u64) % 86400;
        let at = |h: u64, m: u64| day + h * 3600 + m * 60;
        let log = [
            format!("{} desk-1(link) somchai signed in", at(8, 1)),
            format!("{} desk-2(link) somchai signed in", at(8, 40)),
            format!("{} desk-2(link) suda signed in", at(8, 59)),
            format!("{} desk-1(link) suda signed in", at(9, 0)),
            format!("{} page rung signed in to the admin pages", at(9, 5)),
            format!("{} desk-1(link) sign-in of wichai refused: wrong", at(9, 6)),
            format!("{} desk-1(link) somchai signed in", day - 60),
            "garbage line".to_string(),
            format!("x desk-1(link) a signed in"),
            format!("{} desk-1 somchai signed in", at(9, 7)),
        ]
        .join("\n");
        let p = people_today(&log, at(9, 30), off);
        assert_eq!(&p[7..11], &[Some(0), Some(2), Some(1), None], "{p:?}");
        assert_eq!(p[0], Some(0));
        // a line from the future (the clock set back) is not counted
        assert_eq!(people_today(&format!("{} d(link) a signed in", at(10, 0)), at(9, 30), off)[10], None);
    }

    /// Each night kept once (the latest result of a date), the last 7, oldest first; a failure keeps its words on
    /// one line and short; a broken file loses only its broken lines.
    #[test]
    fn the_last_nights() {
        let n = |d: u32, ok: bool| Night { date: format!("2026-12-{d:02}"), at: d as u64, ok, bytes: d as u64 * 10, ms: 5, why: String::new() };
        let mut text = String::new();
        for d in 1..=9 {
            text = write_nights(read_nights(&text), n(d, true));
        }
        let failed = Night { why: format!("disk full\n{}", "x".repeat(500)), ..n(9, false) };
        text = write_nights(read_nights(&text), failed);
        text.push_str("not a night\n2026-12-10 1 maybe 0 0\n");
        let got = read_nights(&text);
        assert_eq!(got.iter().map(|n| n.date.as_str()).collect::<Vec<_>>(), (3..=9).map(|d| format!("2026-12-{d:02}")).collect::<Vec<_>>());
        let last = got.last().unwrap();
        assert!(!last.ok && last.why.starts_with("disk full x") && last.why.chars().count() == WHY_MOST, "{last:?}");
        assert!(got[0].ok && got[0].bytes == 30);
        // the file the dashboard reads written and read back by night_done
        let dir = std::env::temp_dir().join(format!("phaid-nights-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("nightly.log");
        night_done(&f, 1_797_400_000, &Ok(Value::object([("size", Value::from(1234u64)), ("ms", Value::from(9u64))])));
        night_done(&f, 1_797_400_100, &Err(phai_ipc::Fault::new(phai_ipc::Code::Failed, "no room")));
        let back = read_nights(&std::fs::read_to_string(&f).unwrap());
        assert_eq!(back.len(), 1, "one night, the later result: {back:?}");
        assert!(!back[0].ok && back[0].why == "no room");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
