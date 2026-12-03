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
}

/// The services a Phai Server runs, by their OpenRC names, with the names people read.
pub const SERVICES: [(&str, &str); 6] = [("phaid", "ไผ่ (phaid)"), ("sshd", "เข้าจากที่อื่น (SSH)"), ("chronyd", "นาฬิกา (chrony)"), ("crond", "งานตามเวลา (cron)"), ("syslog", "บันทึกระบบ (syslog)"), ("networking", "เครือข่าย")];

/// How the network is set (ifupdown's /etc/network/interfaces): each interface and "อัตโนมัติ
/// (DHCP)" or "กำหนดเอง" with its address.
pub fn network_mode(interfaces: &str) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let mut cur: Option<(String, String)> = None;
    for l in interfaces.lines().map(str::trim) {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.len() >= 4 && w[0] == "iface" && w[1] != "lo" {
            if let Some(c) = cur.take() {
                v.push(c);
            }
            let mode = if w[3] == "dhcp" { "อัตโนมัติ (DHCP)".to_string() } else { "กำหนดเอง".to_string() };
            cur = Some((w[1].to_string(), mode));
        } else if w.len() >= 2 && w[0] == "address" {
            if let Some(c) = cur.as_mut() {
                c.1 = format!("กำหนดเอง {}", w[1]);
            }
        }
    }
    if let Some(c) = cur {
        v.push(c);
    }
    v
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
                ("เครื่อง".into(), format!("{} · {}", m.hostname, m.os.name)),
                ("เปิดมาแล้ว".into(), phai_sys::duration_th(m.uptime_seconds)),
                ("หน่วยความจำ".into(), format!("ใช้ {used} MiB จาก {total} MiB")),
                ("งานในเครื่อง".into(), format!("{:.2} {:.2} {:.2}", m.load[0], m.load[1], m.load[2])),
            ];
            if let Some(p) = daemon {
                d.version = p.version.clone();
                d.facts.push(("ไผ่ (phaid)".into(), format!("รุ่น {} ใช้ {} MiB", p.version, p.rss_kib / 1024)));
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
        if !std::path::Path::new(&format!("/etc/init.d/{svc}")).exists() {
            continue;
        }
        let on = std::process::Command::new("rc-service").args([svc, "status"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
        if !on && (svc == "phaid" || svc == "networking") {
            d.warnings.push(format!("{th} ไม่ได้ทำงาน"));
        }
        d.services.push((th.to_string(), on));
    }
    if d.ok == Some(true) && !d.warnings.is_empty() {
        d.ok = Some(false);
    }
    let ip = std::process::Command::new("ip").args(["-4", "-o", "addr"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    d.network = network_mode(&std::fs::read_to_string("/etc/network/interfaces").unwrap_or_default());
    for (i, a) in addresses(&ip) {
        d.network.push((format!("ที่อยู่ของ {i}"), a));
    }
    let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
    d.name_time = vec![
        ("ชื่อเครื่อง".into(), hostname.clone()),
        ("หาในวงแลน".into(), format!("{hostname}.local")),
        ("เขตเวลา".into(), std::fs::read_to_string("/etc/timezone").unwrap_or_default().trim().to_string()),
    ];
    d.users = people(&std::fs::read_to_string("/etc/passwd").unwrap_or_default()).into_iter().map(|(n, full)| (full, format!("ชื่อเข้าระบบ {n}"))).collect();
    let keys = std::fs::read_to_string("/root/.ssh/authorized_keys").unwrap_or_default().lines().filter(|l| l.starts_with("ssh-") || l.starts_with("ecdsa-")).count();
    d.users.push(("กุญแจ SSH ของผู้ดูแล".into(), format!("{keys} กุญแจ")));
    let mut b: Vec<String> = std::fs::read_dir("/var/backups/phai").into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".phai-backup") || n.contains(".tar")).collect();
    b.sort();
    b.reverse();
    d.backups = b;
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machine_from_its_files() {
        let ifs = "auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet dhcp\n\nauto eth1\niface eth1 inet static\n    address 192.168.1.10/24\n    gateway 192.168.1.1\n";
        assert_eq!(network_mode(ifs), vec![("eth0".into(), "อัตโนมัติ (DHCP)".into()), ("eth1".into(), "กำหนดเอง 192.168.1.10/24".into())]);
        let pw = "root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000:รุ่ง กิตติคุณ:/home/rung:/bin/sh\nphai:x:1001:1001::/home/phai:/bin/sh\nnobody:x:65534:65534:nobody:/:/sbin/nologin\n";
        assert_eq!(people(pw), vec![("rung".into(), "รุ่ง กิตติคุณ".into()), ("phai".into(), "phai".into())]);
        let ip = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever\n2: eth0    inet 10.0.2.15/24 brd 10.0.2.255 scope global eth0\\       valid_lft forever\n";
        assert_eq!(addresses(ip), vec![("eth0".into(), "10.0.2.15/24".into())]);
    }
}
