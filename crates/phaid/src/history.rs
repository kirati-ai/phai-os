//! The dashboard's charts (/phai/, docs/decisions.md 2026-12-16): the last hour of the machine a minute, read by phaid
//! itself every 5 s ([`phai_sys::perf::Hour`]: at most 60 values a series, however long phaid runs) and answered to
//! the `history` command (docs/ipc.md). Nothing is written to disk: phaid started again begins an empty hour.

use phai_json::Value;
use phai_sys::perf::Hour;
use std::sync::Mutex;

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

/// What `history` answers.
pub fn json() -> Value {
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
        let a = phai_sys::perf::Raw { cpu_busy: 0, cpu_total: 0, cpus: 4, mem_used_kib: 200, mem_total_kib: 800, rx: 0, tx: 0, read: 0, written: 0 };
        let at = |i: u64| phai_sys::perf::Raw { cpu_busy: i * 25, cpu_total: i * 100, rx: i * 10, ..a };
        add(at(0), 5.0, 1000);
        add(at(1), 5.0, 1000);
        add(at(2), 5.0, 1001);
        add(at(3), 5.0, 1003);
        let j = json().to_json();
        assert!(j.contains("\"minutes\":[1000,1001,1002]"), "{j}");
        assert!(j.contains("\"cpu\":[0.25,0.25,null]") && j.contains("\"cpus\":4") && j.contains("\"mem_total_kib\":800"), "{j}");
    }
}
