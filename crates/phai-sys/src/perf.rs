//! The machine's counters from proc(5) (CPU time, memory, network and disk bytes) and what they make over time:
//! [`Perf`], the last minute a second (จัดการเซิร์ฟเวอร์'s performance page), and [`Hour`], the last hour a minute
//! (the dashboard's charts at /phai/, kept by phaid). Lifted from phai-display's server.rs (2026-12-16).
//!
//! What if: the first reading has nothing to compare with (no rate yet); a counter goes back (a card removed, a
//! counter wrapped: saturating, 0 for that step); the machine sleeps or phaid stops for minutes (those minutes are
//! empty, never made up); the clock is set back (a new minute begins, nothing filled); a gap of more than an hour
//! (the hour starts empty); it runs for months (each series stays at most its length).

/// How many seconds the graphs show.
pub const PERF_SECONDS: usize = 60;
/// How many readings are kept: two more than shown, for a graph that flows between readings draws one coming in at
/// the right and one going out at the left.
pub const PERF_KEPT: usize = PERF_SECONDS + 2;

/// The counters read once a second from /proc (proc(5)): CPU time, memory, network and disk bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Raw {
    /// /proc/stat's first line: time busy and in all, in clock ticks.
    pub cpu_busy: u64,
    pub cpu_total: u64,
    pub cpus: usize,
    /// The cores those are in (0: the kernel does not say): an i5-14400 has 16 processors in 10 cores.
    pub cores: usize,
    pub mem_used_kib: u64,
    pub mem_total_kib: u64,
    /// /proc/net/dev, every interface but lo: bytes received and sent.
    pub rx: u64,
    pub tx: u64,
    /// /proc/diskstats, whole disks only: bytes read and written (sectors of 512).
    pub read: u64,
    pub written: u64,
}

/// CPU time from /proc/stat: (busy, total, the number of CPUs). Busy is all but idle and iowait.
pub fn parse_cpu(stat: &str) -> Option<(u64, u64, usize)> {
    let first = stat.lines().next()?;
    let v: Vec<u64> = first.strip_prefix("cpu ")?.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    // user nice system idle iowait irq softirq steal (guest is counted in user already)
    let total: u64 = v.iter().take(8).sum();
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    let cpus = stat.lines().filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit)).count();
    Some((total - idle, total, cpus.max(1)))
}

/// Bytes received and sent on every interface but the loopback, from /proc/net/dev.
pub fn parse_net(dev: &str) -> (u64, u64) {
    let mut rx = 0;
    let mut tx = 0;
    for l in dev.lines().skip(2) {
        let Some((name, rest)) = l.split_once(':') else { continue };
        if name.trim() == "lo" {
            continue;
        }
        let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if v.len() >= 9 {
            rx += v[0];
            tx += v[8];
        }
    }
    (rx, tx)
}

/// Bytes read and written by whole disks (sd, vd, hd, nvme, mmcblk; not their partitions, loop or
/// ram), from /proc/diskstats: fields 6 and 10 are sectors of 512 bytes.
pub fn parse_disk(stats: &str) -> (u64, u64) {
    let whole = |n: &str| {
        let sd = ["sd", "vd", "hd", "xvd"].iter().any(|p| n.strip_prefix(p).is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_lowercase())));
        let nv = n.starts_with("nvme") && !n.contains('p');
        let mmc = n.strip_prefix("mmcblk").is_some_and(|r| r.chars().all(|c| c.is_ascii_digit()));
        sd || nv || mmc
    };
    let mut r = 0;
    let mut w = 0;
    for l in stats.lines() {
        let v: Vec<&str> = l.split_whitespace().collect();
        if v.len() >= 10 && whole(v[2]) {
            r += v[5].parse::<u64>().unwrap_or(0) * 512;
            w += v[9].parse::<u64>().unwrap_or(0) * 512;
        }
    }
    (r, w)
}

/// How many cores the lists of processors sharing one name; 0 when there is none.
pub fn count_cores(lists: impl Iterator<Item = String>) -> usize {
    lists.map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect::<std::collections::BTreeSet<_>>().len()
}

/// The machine's cores, as /sys/devices/system/cpu/cpuN/topology says; looked at once, for they do not change.
fn cores() -> usize {
    static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CORES.get_or_init(|| {
        let folders = std::fs::read_dir("/sys/devices/system/cpu").into_iter().flatten().flatten().take(4096);
        count_cores(folders.filter_map(|e| std::fs::read_to_string(e.path().join("topology/thread_siblings_list")).ok()))
    })
}

/// The processors in people's words: "10 แกน 16 เธรด"; "4 แกน" when each is a core; "16 เธรด" when the cores are not known.
pub fn cores_words(cores: usize, cpus: usize) -> String {
    match cores {
        0 => format!("{cpus} เธรด"),
        c if c >= cpus => format!("{cpus} แกน"),
        c => format!("{c} แกน {cpus} เธรด"),
    }
}

/// The machine's counters now (Linux).
pub fn read_raw() -> Raw {
    let f = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let (cpu_busy, cpu_total, cpus) = parse_cpu(&f("/proc/stat")).unwrap_or((0, 0, 1));
    let mem = crate::parse_meminfo(&f("/proc/meminfo")).ok();
    let (rx, tx) = parse_net(&f("/proc/net/dev"));
    let (read, written) = parse_disk(&f("/proc/diskstats"));
    Raw { cpu_busy, cpu_total, cpus, cores: cores(), mem_used_kib: mem.as_ref().map(|m| m.used_kib()).unwrap_or(0), mem_total_kib: mem.as_ref().map(|m| m.total_kib).unwrap_or(0), rx, tx, read, written }
}

/// The last minute, a value a second: CPU and memory as 0..1, the rest in bytes a second. Each value goes half the way from the
/// one before to what was read ([`soft`]): a graph and the figure beside it rise and come down over some seconds together. With
/// the bare readings a figure ran for one second and stood still as its graph flowed on (the owner, 2027-01-01: "ตัวเลขวิ่งปื๊ดเดียว
/// แล้วหยุด มันควรจะสัมพันธ์กัน"). What lasts is shown in full within four seconds; a peak of one second is shown half as high.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Perf {
    pub cpu: Vec<f32>,
    pub mem: Vec<f32>,
    pub rx: Vec<f64>,
    pub tx: Vec<f64>,
    pub read: Vec<f64>,
    pub written: Vec<f64>,
    pub last: Option<Raw>,
    pub cpus: usize,
    pub cores: usize,
    pub mem_used_kib: u64,
    pub mem_total_kib: u64,
}

impl Perf {
    /// Adds what changed since the last reading `secs` seconds ago.
    pub fn add(&mut self, now: Raw, secs: f64) {
        if let Some(p) = self.last {
            let secs = secs.max(0.001);
            let dt = now.cpu_total.saturating_sub(p.cpu_total).max(1) as f32;
            let busy = now.cpu_busy.saturating_sub(p.cpu_busy) as f32 / dt;
            let was = self.cpu.last().copied().unwrap_or(busy);
            push(&mut self.cpu, was + (busy - was) * SOFT as f32);
            soft(&mut self.rx, now.rx.saturating_sub(p.rx) as f64 / secs);
            soft(&mut self.tx, now.tx.saturating_sub(p.tx) as f64 / secs);
            soft(&mut self.read, now.read.saturating_sub(p.read) as f64 / secs);
            soft(&mut self.written, now.written.saturating_sub(p.written) as f64 / secs);
        }
        push(&mut self.mem, if now.mem_total_kib > 0 { now.mem_used_kib as f32 / now.mem_total_kib as f32 } else { 0.0 });
        self.cpus = now.cpus;
        self.cores = now.cores;
        self.mem_used_kib = now.mem_used_kib;
        self.mem_total_kib = now.mem_total_kib;
        self.last = Some(now);
    }
}

/// How far of the way to a new reading a value goes in one second.
const SOFT: f64 = 0.5;

/// A rate's next value; under a byte a second it is nothing (half of half never gets there).
fn soft(v: &mut Vec<f64>, x: f64) {
    let was = v.last().copied().unwrap_or(x);
    let now = was + (x - was) * SOFT;
    push(v, if now < 1.0 { 0.0 } else { now });
}

fn push<T>(v: &mut Vec<T>, x: T) {
    v.push(x);
    if v.len() > PERF_KEPT {
        v.remove(0);
    }
}


/// How many minutes [`Hour`] keeps.
pub const HOUR_MINUTES: usize = 60;

/// The last hour, a value a minute (the average of the readings in it), oldest first, at most [`HOUR_MINUTES`]:
/// CPU and memory 0..1, the network's bytes received and sent together a second. A minute with no reading is
/// NaN (a chart draws nothing there).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hour {
    pub cpu: Vec<f32>,
    pub mem: Vec<f32>,
    pub net: Vec<f64>,
    /// The minute being summed (seconds since 1970 / 60), and its sums: cpu, mem, net, how many.
    minute: Option<u64>,
    sum: (f64, f64, f64, u32),
    last: Option<Raw>,
}

impl Hour {
    /// A reading `now`, `secs` after the last, in `minute` (the clock's seconds / 60).
    pub fn add(&mut self, now: Raw, secs: f64, minute: u64) {
        match self.minute {
            Some(m) if minute == m => {}
            Some(m) => {
                self.close();
                // minutes with no reading between (asleep, stopped): empty; set back: none
                let gap = minute.saturating_sub(m).saturating_sub(1).min(HOUR_MINUTES as u64);
                for _ in 0..gap {
                    self.push(f32::NAN, f32::NAN, f64::NAN);
                }
                self.minute = Some(minute);
            }
            None => self.minute = Some(minute),
        }
        let mem = if now.mem_total_kib > 0 { now.mem_used_kib as f64 / now.mem_total_kib as f64 } else { 0.0 };
        if let Some(p) = self.last {
            let secs = secs.max(0.001);
            let dt = now.cpu_total.saturating_sub(p.cpu_total).max(1) as f64;
            let cpu = now.cpu_busy.saturating_sub(p.cpu_busy) as f64 / dt;
            let net = (now.rx.saturating_sub(p.rx) + now.tx.saturating_sub(p.tx)) as f64 / secs;
            self.sum = (self.sum.0 + cpu, self.sum.1 + mem, self.sum.2 + net, self.sum.3 + 1);
        }
        self.last = Some(now);
    }

    fn close(&mut self) {
        let (c, m, n, k) = std::mem::take(&mut self.sum);
        if k == 0 {
            self.push(f32::NAN, f32::NAN, f64::NAN);
        } else {
            let k = k as f64;
            self.push((c / k) as f32, (m / k) as f32, n / k);
        }
    }

    fn push(&mut self, cpu: f32, mem: f32, net: f64) {
        for (v, x) in [(&mut self.cpu, cpu), (&mut self.mem, mem)] {
            v.push(x);
            if v.len() > HOUR_MINUTES {
                v.drain(..v.len() - HOUR_MINUTES);
            }
        }
        self.net.push(net);
        if self.net.len() > HOUR_MINUTES {
            self.net.drain(..self.net.len() - HOUR_MINUTES);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The counters of proc(5), and what a second between two readings makes of them.
    #[test]
    fn performance_from_proc() {
        let stat = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 50 0 25 400 25 0 0 0 0 0\ncpu1 50 0 25 400 25 0 0 0 0 0\nintr 1\n";
        assert_eq!(parse_cpu(stat), Some((150, 1000, 2)));
        let dev = "Inter-|   Receive\n face |bytes packets\n    lo: 500 5 0 0 0 0 0 0 500 5 0 0 0 0 0 0\n  eth0: 1000 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0\n";
        assert_eq!(parse_net(dev), (1000, 2000));
        let ds = "   8       0 sda 100 0 2000 10 50 0 4000 20 0 0 0\n   8       1 sda1 90 0 1800 9 40 0 3000 18 0 0 0\n   7       0 loop0 5 0 10 0 0 0 0 0 0 0 0\n 259 0 nvme0n1 1 0 8 0 1 0 8 0 0 0 0\n 259 1 nvme0n1p1 1 0 8 0 1 0 8 0 0 0 0\n";
        assert_eq!(parse_disk(ds), ((2000 + 8) * 512, (4000 + 8) * 512), "whole disks only");
        let mut p = Perf::default();
        let a = Raw { cpu_busy: 150, cpu_total: 1000, cpus: 2, cores: 1, mem_used_kib: 100, mem_total_kib: 400, rx: 1000, tx: 2000, read: 0, written: 0 };
        p.add(a, 1.0);
        assert!(p.cpu.is_empty() && p.mem == vec![0.25], "the first reading has nothing to compare with");
        p.add(Raw { cpu_busy: 250, cpu_total: 1200, rx: 4000, tx: 2500, read: 4096, written: 512, ..a }, 1.0);
        assert_eq!((p.cpu, p.rx, p.tx, p.read, p.written), (vec![0.5], vec![3000.0], vec![500.0], vec![4096.0], vec![512.0]));
        let mut q = Perf::default();
        for i in 0..100u64 {
            q.add(Raw { cpu_busy: i, cpu_total: i * 2, ..a }, 1.0);
        }
        assert_eq!(q.cpu.len(), PERF_KEPT, "a minute kept");
    }

    /// A peak of one second rises at once and comes down over some; what lasts is shown in full soon; nothing stays nothing.
    #[test]
    fn values_change_over_some_seconds() {
        let mut p = Perf::default();
        let (mut raw, mut peak) = (Raw { mem_total_kib: 4, ..Raw::default() }, Vec::new());
        for got in [0, 0, 8000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0u64] {
            (raw.rx, raw.cpu_total) = (raw.rx + got, raw.cpu_total + 100);
            p.add(raw, 1.0);
            peak.push(p.rx.last().copied().unwrap_or(0.0));
        }
        assert_eq!(peak[1..7], [0.0, 4000.0, 2000.0, 1000.0, 500.0, 250.0]);
        assert_eq!(peak[16], 0.0);
        for _ in 0..4 {
            (raw.rx, raw.cpu_busy, raw.cpu_total) = (raw.rx + 1000, raw.cpu_busy + 100, raw.cpu_total + 100);
            p.add(raw, 1.0);
        }
        assert!(*p.rx.last().unwrap() > 930.0 && *p.cpu.last().unwrap() > 0.93);
    }

    /// An hour a minute: the average of each minute's readings; minutes with none empty; the clock set back starts
    /// a new minute; never more than an hour, however long it runs.
    /// An i5-14400: six cores of two processors, four of one.
    #[test]
    fn cores_are_not_processors() {
        let lists = (0..12).map(|n| format!("{},{}\n", n / 2 * 2, n / 2 * 2 + 1)).chain((12..16).map(|n| format!("{n}\n")));
        assert_eq!(count_cores(lists), 10);
        assert_eq!(count_cores(["".to_string(), "\n".into()].into_iter()), 0);
        assert_eq!([(10, 16), (4, 4), (0, 16), (9, 8)].map(|(c, p)| cores_words(c, p)), ["10 แกน 16 เธรด", "4 แกน", "16 เธรด", "8 แกน"]);
    }

    #[test]
    fn an_hour_by_the_minute() {
        let a = Raw { cpu_busy: 0, cpu_total: 0, cpus: 2, cores: 1, mem_used_kib: 100, mem_total_kib: 400, rx: 0, tx: 0, read: 0, written: 0 };
        let mut h = Hour::default();
        let at = |i: u64| Raw { cpu_busy: i * 50, cpu_total: i * 100, rx: i * 1000, tx: i * 1000, ..a };
        h.add(at(0), 5.0, 100);
        h.add(at(1), 1.0, 100);
        h.add(at(2), 1.0, 100);
        assert!(h.cpu.is_empty(), "a minute shows once it is over");
        h.add(at(3), 1.0, 101);
        assert_eq!((h.cpu.clone(), h.mem.clone(), h.net.clone()), (vec![0.5], vec![0.25], vec![2000.0]));
        // asleep for minutes 102..104: at 105, minute 101 is closed (its one reading), then 102-104 empty
        h.add(at(4), 240.0, 105);
        assert_eq!(h.cpu.len(), 2 + 3, "100, 101, then 102-104 empty");
        assert!(h.cpu[..2] == [0.5, 0.5] && h.cpu[2..].iter().all(|v| v.is_nan()), "{:?}", h.cpu);
        // the clock set back: minute 105 closed, a new minute, nothing filled
        h.add(at(5), 1.0, 90);
        assert_eq!(h.cpu.len(), 6);
        // months: at most an hour, a gap of a day is an empty hour
        for m in 0..10_000u64 {
            h.add(at(6 + m), 60.0, 200 + m);
        }
        assert_eq!((h.cpu.len(), h.mem.len(), h.net.len()), (HOUR_MINUTES, HOUR_MINUTES, HOUR_MINUTES));
        h.add(at(20_000), 86_400.0, 200 + 10_000 + 1440);
        assert!(h.cpu.iter().skip(1).all(|v| v.is_nan()) && h.cpu.len() == HOUR_MINUTES);
    }
}
