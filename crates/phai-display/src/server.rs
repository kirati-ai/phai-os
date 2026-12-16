//! จัดการเซิร์ฟเวอร์ (blueprint 7.1 decision 42): what Phai Server's own screen shows of the
//! machine, read from phaid (`status`, docs/ipc.md) and the system's files. The reading runs in a
//! thread of its own (`gather`), the drawing is in shell.rs.

/// One look at the machine, for the pages.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServerData {
    /// phaid answered and nothing is wrong (None: phaid did not answer).
    pub ok: Option<bool>,
    /// What is wrong, in Thai, when not ok.
    pub warnings: Vec<String>,
    /// ภาพรวม's rows: (what, value).
    pub facts: Vec<(String, String)>,
    /// The services and whether each runs: (Thai name, running).
    pub services: Vec<(String, bool)>,
    pub network: Vec<(String, String)>,
    pub name_time: Vec<(String, String)>,
    pub users: Vec<(String, String)>,
    /// The backup files, newest first.
    pub backups: Vec<String>,
    pub version: String,
    /// ออฟฟิศ: None when phai-link does not run here.
    pub office: Option<Office>,
    /// เพิ่มบริการ: each of shell::SERVER_ROLES on or off as phaid's `services` says; None for a
    /// role phaid cannot turn on yet (or when it did not answer).
    pub roles: Vec<Option<bool>>,
    /// แชร์ไฟล์: the directory's shares as the page lists them (phaid's `dir-show`).
    pub shares: Vec<ShareRow>,
}

/// A share on the แชร์ไฟล์ page: its name to type, the name people see, its folder, and who may
/// use it (the rules of the whole share, in Thai; rules of folders inside it counted).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShareRow {
    pub name: String,
    pub display: String,
    pub dir: String,
    pub who: String,
}

/// แชร์ไฟล์'s rows from `dir-show`: who in a rule shown by the name people see (a group's, a
/// person's; ทุกคน for everyone), each with its level in Thai, deny rules first as they win.
pub fn share_rows(dir: &phai_json::Value) -> Vec<ShareRow> {
    let list = |k: &str| dir.get(k).and_then(|v| v.as_array()).unwrap_or(&[]);
    let s = |v: &phai_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let shown = |who: &str| -> String {
        if who == phai_directory::EVERYONE {
            return "ทุกคน".into();
        }
        for k in ["groups", "people"] {
            let key = if k == "groups" { "name" } else { "login" };
            if let Some(g) = list(k).iter().find(|g| g.get(key).and_then(|x| x.as_str()) == Some(who)) {
                let d = s(g, "display");
                return if d.is_empty() { who.to_string() } else { d };
            }
        }
        who.to_string()
    };
    list("shares")
        .iter()
        .map(|sh| {
            let rules = list_of(sh, "rules");
            let whole: Vec<&phai_json::Value> = rules.iter().filter(|r| s(r, "path").is_empty()).collect();
            let mut parts: Vec<(bool, String)> = whole
                .iter()
                .map(|r| {
                    let level = s(r, "level");
                    let th = match level.as_str() {
                        "read" => "อ่าน",
                        "read-write" => "อ่านเขียน",
                        "manage" => "จัดการ",
                        "deny" => "ห้าม",
                        _ => "ไม่มีสิทธิ์",
                    };
                    (level != "deny", format!("{} {th}", shown(&s(r, "who"))))
                })
                .collect();
            parts.sort_by_key(|p| p.0);
            let mut who: Vec<String> = parts.into_iter().map(|p| p.1).collect();
            if who.is_empty() {
                who.push("ยังไม่มีใครใช้ได้".into());
            }
            let inner = rules.len() - whole.len();
            if inner > 0 {
                who.push(format!("สิทธิ์ของโฟลเดอร์ย่อย {inner} ข้อ"));
            }
            ShareRow { name: s(sh, "name"), display: s(sh, "display"), dir: s(sh, "dir"), who: who.join(" · ") }
        })
        .collect()
}

fn list_of<'a>(v: &'a phai_json::Value, k: &str) -> &'a [phai_json::Value] {
    v.get(k).and_then(|x| x.as_array()).unwrap_or(&[])
}

/// เพิ่มบริการ's roles from phaid's answer to `services`, in shell::SERVER_ROLE_NAMES' order: a
/// role is offered only when phaid knows it and its service is on this machine.
pub fn roles(services: &phai_json::Value, names: &[&str]) -> Vec<Option<bool>> {
    let list = services.get("services").and_then(|v| v.as_array()).unwrap_or(&[]);
    names
        .iter()
        .map(|n| {
            let s = list.iter().find(|s| s.get("name").and_then(|x| x.as_str()) == Some(*n))?;
            if s.get("here").and_then(|x| x.as_bool()) != Some(true) {
                return None;
            }
            s.get("on").and_then(|x| x.as_bool())
        })
        .collect()
}

/// What ออฟฟิศ shows: the office's name, the PIN open now (its digits, seconds left, wrong
/// tries), the machines that joined (name, when, in Unix seconds), by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Office {
    pub server: String,
    pub pin: Option<(String, u64, u64)>,
    pub machines: Vec<(String, u64)>,
}

/// ออฟฟิศ from phaid's answers to `office-pin` (looked at) and `office-machines`.
pub fn office(pin: &phai_json::Value, machines: &phai_json::Value) -> Office {
    let n = |v: &phai_json::Value, k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
    let mut m: Vec<(String, u64)> = machines.get("machines").and_then(|a| a.as_array()).unwrap_or(&[]).iter().filter_map(|v| Some((v.get("name")?.as_str()?.to_string(), n(v, "joined")))).collect();
    m.sort();
    Office {
        server: pin.get("server").or_else(|| machines.get("server")).and_then(|s| s.as_str()).unwrap_or("").to_string(),
        pin: pin.get("pin").and_then(|p| p.as_str()).map(|p| (p.to_string(), n(pin, "seconds"), n(pin, "wrong"))),
        machines: m,
    }
}

/// The services a Phai Server runs, by their OpenRC names, with the names people read.
pub const SERVICES: [(&str, &str); 9] = [("phaid", "บริการหลักไผ่ (phaid)"), ("phai-ssh", "เข้าจากที่อื่น (phai-ssh)"), ("phai-ntp", "นาฬิกา (phai-ntp)"), ("chronyd", "นาฬิกา (chrony)"), ("phai-cron", "งานตามเวลา (phai-cron)"), ("crond", "งานตามเวลา (cron)"), ("syslog", "บันทึกระบบ (syslog)"), ("networking", "เครือข่าย"), ("phai-smb", "แชร์ไฟล์ (phai-smb)")];

/// The most cards the เครือข่าย page lists (bridges and VLANs can make many): the rest are
/// counted on one more row, and Phai Network shows them all.
pub const NETWORK_ROWS: usize = 6;

/// The เครือข่าย page's rows: every card (/sys/class/net), its addresses (`v4`: card, address), how
/// /etc/network/interfaces sets it (phai-sys `ifaces`) and its cable; a card with an address but
/// no setting says it loses it at the next boot.
pub fn network_rows(cards: &[phai_sys::ifaces::Card], interfaces: &str, v4: &[(String, String)]) -> Vec<(String, String)> {
    use phai_sys::ifaces::{read, Way};
    let set = read(interfaces);
    let mut rows: Vec<(String, String)> = cards
        .iter()
        .map(|c| {
            let addrs: Vec<&str> = v4.iter().filter(|(n, _)| *n == c.name).map(|(_, a)| a.as_str()).collect();
            let how = match set.iter().find(|s| s.card == c.name) {
                Some(s) if s.way == Some(Way::Dhcp) => "อัตโนมัติ (DHCP)".to_string(),
                Some(s) if matches!(s.way, Some(Way::Fixed { .. })) => "กำหนดเอง".to_string(),
                Some(s) => format!("ตั้งแบบ {}", s.method),
                None if !addrs.is_empty() => "ยังไม่ได้ตั้ง หายเมื่อเริ่มเครื่องใหม่".to_string(),
                None => "ยังไม่ได้ตั้ง".to_string(),
            };
            let cable = match c.link {
                Some(true) => "สายต่ออยู่",
                Some(false) => "ไม่ได้เสียบสาย",
                None => "ปิดอยู่",
            };
            let addr = if addrs.is_empty() { "ยังไม่มีที่อยู่".to_string() } else { addrs.join(", ") };
            (c.name.clone(), format!("{addr} · {how} · {cable}"))
        })
        .collect();
    if rows.len() > NETWORK_ROWS {
        let more = rows.len() - (NETWORK_ROWS - 1);
        rows.truncate(NETWORK_ROWS - 1);
        rows.push(("…".into(), format!("และอีก {more} การ์ด ดูทั้งหมดในเครือข่ายไผ่")));
    }
    rows
}

/// People's accounts in /etc/passwd (uid 1000 to 59999), with their names.
pub fn people(passwd: &str) -> Vec<(String, String)> {
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let uid: u32 = f.get(2)?.parse().ok()?;
            ((1000..60000).contains(&uid)).then(|| (f[0].to_string(), f.get(4).map(|n| n.split(',').next().unwrap_or("")).filter(|n| !n.is_empty()).unwrap_or(f[0]).to_string()))
        })
        .collect()
}

/// The addresses in `ip -4 -o addr` lines: (interface, address/prefix), loopback left out.
pub fn addresses(ip: &str) -> Vec<(String, String)> {
    ip.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let k = w.iter().position(|x| *x == "inet")?;
            let addr = w.get(k + 1)?;
            (w.get(1)? != &"lo").then(|| (w[1].to_string(), addr.to_string()))
        })
        .collect()
}

/// Reads it all (as root, on the Server): phaid's status, the services, the files.
#[cfg(unix)]
pub fn gather() -> ServerData {
    use phai_ipc::status;
    let mut d = ServerData::default();
    match phai_ipc::call("status").ok().and_then(|v| status::from_value(&v)) {
        Some((m, daemon)) => {
            let used = m.memory.used_kib() / 1024;
            let total = m.memory.total_kib / 1024;
            d.facts = vec![
                ("เครื่อง".into(), format!("{} · {}", m.hostname, phai_sys::thai_first(&m.os.name))),
                ("เปิดมาแล้ว".into(), phai_sys::duration_th(m.uptime_seconds)),
                ("หน่วยความจำ".into(), format!("ใช้ {used} MiB จาก {total} MiB")),
                ("งานในเครื่อง".into(), format!("{:.2} {:.2} {:.2}", m.load[0], m.load[1], m.load[2])),
            ];
            if let Some(p) = daemon {
                d.version = p.version.clone();
                d.facts.push(("บริการหลักไผ่ (phaid)".into(), format!("รุ่น {} ใช้ {} MiB", p.version, p.rss_kib / 1024)));
            }
            d.ok = Some(true);
        }
        None => {
            d.ok = None;
            d.warnings.push("ถาม phaid ไม่ได้ (ยังไม่ได้เริ่ม หรือหยุดอยู่)".into());
        }
    }
    let disk = std::process::Command::new("df").args(["-P", "/"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    if let Some(pct) = disk.lines().nth(1).and_then(|l| l.split_whitespace().nth(4)).and_then(|p| p.trim_end_matches('%').parse::<u32>().ok()) {
        d.facts.push(("ดิสก์".into(), format!("ใช้ไป {pct}%")));
        if pct >= 90 {
            d.warnings.push(format!("ดิสก์ใกล้เต็ม ({pct}%)"));
        }
    }
    for (svc, th) in SERVICES {
        // phai-init when it runs the machine, else OpenRC (phai_sys::init); a service this
        // machine does not have is not shown (chronyd where phai-ntp keeps the time)
        let Some(on) = phai_sys::init::service_up(svc) else { continue };
        if !on && (svc == "phaid" || svc == "networking") {
            d.warnings.push(format!("{th} ไม่ได้ทำงาน"));
        }
        d.services.push((th.to_string(), on));
    }
    if d.ok == Some(true) && !d.warnings.is_empty() {
        d.ok = Some(false);
    }
    let ip = std::process::Command::new("ip").args(["-4", "-o", "addr"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    d.network = network_rows(&phai_sys::ifaces::cards(), &std::fs::read_to_string("/etc/network/interfaces").unwrap_or_default(), &addresses(&ip));
    let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
    d.name_time = vec![
        ("ชื่อเครื่อง".into(), hostname.clone()),
        ("หาในวงแลน".into(), format!("{hostname}.local")),
        ("เขตเวลา".into(), std::fs::read_to_string("/etc/timezone").unwrap_or_default().trim().to_string()),
    ];
    d.users = people(&std::fs::read_to_string("/etc/passwd").unwrap_or_default()).into_iter().map(|(n, full)| (full, format!("ชื่อเข้าระบบ {n}"))).collect();
    // the keys phai-ssh lets in (options and other kinds are not counted), as กุญแจ SSH ไผ่ lists them
    let keys = std::fs::read_to_string("/root/.ssh/authorized_keys").unwrap_or_default().lines().filter(|l| l.starts_with("ssh-ed25519 ") || l.starts_with("ssh-rsa ")).count();
    d.users.push(("กุญแจ SSH ของผู้ดูแล".into(), format!("{keys} กุญแจ")));
    let mut b: Vec<String> = std::fs::read_dir("/var/backups/phai").into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| backup_listed(n)).collect();
    b.sort();
    b.reverse();
    d.backups = b;
    let look = phai_ipc::call_with("office-pin", vec![("look".into(), phai_json::Value::from(true))], None);
    let machines = phai_ipc::call("office-machines");
    if let (Ok(p), Ok(m)) = (look, machines) {
        d.office = Some(office(&p, &m));
    }
    if let Ok(dir) = phai_ipc::call("dir-show") {
        d.shares = share_rows(&dir);
    }
    d.roles = match phai_ipc::call("services") {
        Ok(v) => roles(&v, &crate::shell::SERVER_ROLE_NAMES),
        Err(_) => vec![None; crate::shell::SERVER_ROLE_NAMES.len()],
    };
    d
}

/// How many seconds the graphs keep.
pub const PERF_SECONDS: usize = 60;

/// The counters read once a second from /proc (proc(5)): CPU time, memory, network and disk bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Raw {
    /// /proc/stat's first line: time busy and in all, in clock ticks.
    pub cpu_busy: u64,
    pub cpu_total: u64,
    pub cpus: usize,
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

/// The machine's counters now (Linux).
pub fn read_raw() -> Raw {
    let f = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let (cpu_busy, cpu_total, cpus) = parse_cpu(&f("/proc/stat")).unwrap_or((0, 0, 1));
    let mem = phai_sys::parse_meminfo(&f("/proc/meminfo")).ok();
    let (rx, tx) = parse_net(&f("/proc/net/dev"));
    let (read, written) = parse_disk(&f("/proc/diskstats"));
    Raw { cpu_busy, cpu_total, cpus, mem_used_kib: mem.as_ref().map(|m| m.used_kib()).unwrap_or(0), mem_total_kib: mem.as_ref().map(|m| m.total_kib).unwrap_or(0), rx, tx, read, written }
}

/// The last minute, a value a second: CPU and memory as 0..1, the rest in bytes a second.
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
    pub mem_used_kib: u64,
    pub mem_total_kib: u64,
}

impl Perf {
    /// Adds what changed since the last reading `secs` seconds ago.
    pub fn add(&mut self, now: Raw, secs: f64) {
        if let Some(p) = self.last {
            let secs = secs.max(0.001);
            let dt = now.cpu_total.saturating_sub(p.cpu_total).max(1) as f32;
            push(&mut self.cpu, now.cpu_busy.saturating_sub(p.cpu_busy) as f32 / dt);
            push(&mut self.rx, now.rx.saturating_sub(p.rx) as f64 / secs);
            push(&mut self.tx, now.tx.saturating_sub(p.tx) as f64 / secs);
            push(&mut self.read, now.read.saturating_sub(p.read) as f64 / secs);
            push(&mut self.written, now.written.saturating_sub(p.written) as f64 / secs);
        }
        push(&mut self.mem, if now.mem_total_kib > 0 { now.mem_used_kib as f32 / now.mem_total_kib as f32 } else { 0.0 });
        self.cpus = now.cpus;
        self.mem_used_kib = now.mem_used_kib;
        self.mem_total_kib = now.mem_total_kib;
        self.last = Some(now);
    }
}

fn push<T>(v: &mut Vec<T>, x: T) {
    v.push(x);
    if v.len() > PERF_SECONDS {
        v.remove(0);
    }
}

/// Bytes a second as people read them: "0 B/s", "12.5 KB/s", "3.2 MB/s".
pub fn rate(b: f64) -> String {
    if b < 1000.0 {
        format!("{} B/s", b.round() as u64)
    } else if b < 1_000_000.0 {
        format!("{:.1} KB/s", b / 1000.0)
    } else if b < 1_000_000_000.0 {
        format!("{:.1} MB/s", b / 1_000_000.0)
    } else {
        format!("{:.2} GB/s", b / 1_000_000_000.0)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_shares_in_thai() {
        let v = phai_json::parse(r#"{"people":[{"login":"somchai","display":"สมชาย"}],"groups":[{"name":"sales","display":"ฝ่ายขาย"}],
            "shares":[{"name":"docs","display":"เอกสาร","dir":"/srv/docs","rules":[{"path":"","who":"*","level":"read"},{"path":"","who":"somchai","level":"deny"},{"path":"ลับ","who":"sales","level":"read-write"}]},
            {"name":"sales","display":"ฝ่ายขาย","dir":"/srv/sales","rules":[{"path":"","who":"sales","level":"read-write"}]},{"name":"empty","display":"","dir":"/srv/e","rules":[]}]}"#).unwrap();
        let r = share_rows(&v);
        assert_eq!(r[0].who, "สมชาย ห้าม · ทุกคน อ่าน · สิทธิ์ของโฟลเดอร์ย่อย 1 ข้อ");
        assert_eq!((r[0].name.as_str(), r[0].display.as_str(), r[0].dir.as_str()), ("docs", "เอกสาร", "/srv/docs"));
        assert_eq!(r[1].who, "ฝ่ายขาย อ่านเขียน");
        assert_eq!(r[2].who, "ยังไม่มีใครใช้ได้");
        assert!(share_rows(&phai_json::parse("{}").unwrap()).is_empty());
    }

    #[test]
    fn the_roles_from_phaids_services() {
        let v = phai_json::parse(r#"{"services":[{"name":"files","service":"phai-smb","on":true,"here":true},{"name":"print","service":"x","on":false,"here":false}]}"#).unwrap();
        assert_eq!(roles(&v, &["files", "print", "web"]), vec![Some(true), None, None]);
        let off = phai_json::parse(r#"{"services":[{"name":"files","service":"phai-smb","on":false,"here":true}]}"#).unwrap();
        assert_eq!(roles(&off, &["files"]), vec![Some(false)]);
        // an older phaid, or a strange answer: nothing offered
        assert_eq!(roles(&phai_json::parse("{}").unwrap(), &["files"]), vec![None]);
    }
    use super::*;

    #[test]
    fn the_machine_from_its_files() {
        let ifs = "auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet dhcp\n\nauto eth1\niface eth1 inet static\n    address 192.168.1.10/24\n    gateway 192.168.1.1\n";
        let card = |n: &str, link: Option<bool>| phai_sys::ifaces::Card { name: n.into(), mac: String::new(), up: link.is_some(), link, wireless: false, device: true };
        let v4 = vec![("eth0".to_string(), "10.0.2.15/24".to_string()), ("eth1".to_string(), "192.168.1.10/24".to_string()), ("eth2".to_string(), "192.168.50.1/24".to_string())];
        let cards = [card("eth0", Some(true)), card("eth1", Some(false)), card("eth2", Some(true)), card("eth3", None)];
        assert_eq!(
            network_rows(&cards, ifs, &v4),
            vec![
                ("eth0".into(), "10.0.2.15/24 · อัตโนมัติ (DHCP) · สายต่ออยู่".into()),
                ("eth1".into(), "192.168.1.10/24 · กำหนดเอง · ไม่ได้เสียบสาย".into()),
                ("eth2".into(), "192.168.50.1/24 · ยังไม่ได้ตั้ง หายเมื่อเริ่มเครื่องใหม่ · สายต่ออยู่".into()),
                ("eth3".into(), "ยังไม่มีที่อยู่ · ยังไม่ได้ตั้ง · ปิดอยู่".into()),
            ]
        );
        // many cards: the page's rows end with how many more
        let many: Vec<_> = (0..40).map(|i| card(&format!("vlan{i}"), Some(true))).collect();
        let r = network_rows(&many, "", &[]);
        assert_eq!(r.len(), NETWORK_ROWS);
        assert_eq!(r[NETWORK_ROWS - 1].1, format!("และอีก {} การ์ด ดูทั้งหมดในเครือข่ายไผ่", 40 - (NETWORK_ROWS - 1)));
        let pw = "root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000:รุ่ง กิตติคุณ:/home/rung:/bin/sh\nphai:x:1001:1001::/home/phai:/bin/sh\nnobody:x:65534:65534:nobody:/:/sbin/nologin\n";
        assert_eq!(people(pw), vec![("rung".into(), "รุ่ง กิตติคุณ".into()), ("phai".into(), "phai".into())]);
        let ip = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever\n2: eth0    inet 10.0.2.15/24 brd 10.0.2.255 scope global eth0\\       valid_lft forever\n";
        assert_eq!(addresses(ip), vec![("eth0".into(), "10.0.2.15/24".into())]);
    }

    /// ออฟฟิศ from phaid's answers: the PIN open or none, the machines by name.
    #[test]
    fn the_office_from_phaid() {
        let pin = phai_json::parse(r#"{"pin":"482915","seconds":540,"wrong":1,"server":"phai-office","port":7419}"#).unwrap();
        let m = phai_json::parse(r#"{"server":"phai-office","key":"ab","machines":[{"name":"sales-1","key":"cd","joined":20},{"name":"acc-01","key":"ef","joined":10},{"key":"no name"}]}"#).unwrap();
        let o = office(&pin, &m);
        assert_eq!(o.server, "phai-office");
        assert_eq!(o.pin, Some(("482915".into(), 540, 1)));
        assert_eq!(o.machines, vec![("acc-01".into(), 10), ("sales-1".into(), 20)]);
        let closed = phai_json::parse(r#"{"pin":null,"server":"phai-office","port":7419}"#).unwrap();
        assert_eq!(office(&closed, &phai_json::parse("{}").unwrap()), Office { server: "phai-office".into(), pin: None, machines: vec![] });
    }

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
        let a = Raw { cpu_busy: 150, cpu_total: 1000, cpus: 2, mem_used_kib: 100, mem_total_kib: 400, rx: 1000, tx: 2000, read: 0, written: 0 };
        p.add(a, 1.0);
        assert!(p.cpu.is_empty() && p.mem == vec![0.25], "the first reading has nothing to compare with");
        p.add(Raw { cpu_busy: 250, cpu_total: 1200, rx: 4000, tx: 2500, read: 4096, written: 512, ..a }, 1.0);
        assert_eq!((p.cpu, p.rx, p.tx, p.read, p.written), (vec![0.5], vec![3000.0], vec![500.0], vec![4096.0], vec![512.0]));
        assert_eq!((rate(512.0), rate(12_500.0), rate(3_200_000.0)), ("512 B/s".to_string(), "12.5 KB/s".to_string(), "3.2 MB/s".to_string()));
        let mut q = Perf::default();
        for i in 0..100u64 {
            q.add(Raw { cpu_busy: i, cpu_total: i * 2, ..a }, 1.0);
        }
        assert_eq!(q.cpu.len(), PERF_SECONDS, "a minute kept");
    }
}

/// A backup's file name as จัดการเซิร์ฟเวอร์ lists it: whole ones, plain (`.tar`) or sealed
/// (`.tar.sealed`, docs/backup-format.md 6); never the `.NAME.part` a backup is being written to.
pub fn backup_listed(name: &str) -> bool {
    name.starts_with("phai-backup-") && (name.ends_with(".tar") || name.ends_with(".tar.sealed"))
}

#[cfg(test)]
mod backup_names {
    #[test]
    fn whole_backups_only() {
        assert!(super::backup_listed("phai-backup-s-20261216-020000-nightly.tar.sealed"));
        assert!(super::backup_listed("phai-backup-s-20261201-020000.tar"));
        assert!(!super::backup_listed(".phai-backup-s-20261216-020000.tar.sealed.part"), "being written");
        assert!(!super::backup_listed("notes.tar"));
    }
}
