use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
struct Fake {
    installed: bool,
    pauses: AtomicU64,
    backups_made: AtomicU64,
    install_started: Mutex<Option<(String, String, Person)>>,
    powered: Mutex<Option<Power>>,
    logged: Mutex<Vec<String>>,
    /// A real directory behind the page, and the changes it was sent.
    dir: Mutex<phai_directory::Directory>,
    changes: Mutex<Vec<String>>,
    /// The shared folders' service: None where this machine has none.
    files: Mutex<Option<bool>>,
    /// This machine's own people: (login, shown name, password, an owner); `Fake::new` gives one
    /// owner and one person who is not.
    accounts: Mutex<Vec<(String, String, String, bool)>>,
    /// The passwords set with the PIN.
    resets: Mutex<Vec<(String, String)>>,
    /// Each admin's second step (secret, the step used last), as phaid keeps it.
    two_steps: Mutex<Vec<(String, Vec<u8>, Option<u64>)>>,
    /// Each person's recovery codes not used yet (the fake keeps the codes themselves).
    spares: Mutex<Vec<(String, Vec<String>)>>,
    /// How many times random was asked: each answer differs, as the kernel's.
    rolls: AtomicU64,
    /// What the site was asked, and what it answers (None: no site).
    site_asked: Mutex<Vec<SiteAsk>>,
    site_says: Mutex<Option<Response>>,
    /// HTTPS beside HTTP (phaid: unless /etc/phai/no-https), and the authority's certificate.
    https: bool,
    ca: Option<Vec<u8>>,
    /// SSH access on, and the `ssh-*` commands the pages sent (cmd and login).
    ssh_on: Mutex<bool>,
    ssh_asked: Mutex<Vec<String>>,
}

/// The owner's second step in the tests (RFC 6238's own secret).
const SECRET: &[u8] = b"12345678901234567890";

/// One of the owner's recovery codes.
const PAPER: &str = "K7QM-4XNP";

impl Fake {
    fn new(installed: bool) -> Fake {
        let accounts = vec![("rung".into(), "รุ่ง".into(), OWNER_PASSWORD.into(), true), ("noi".into(), "น้อย".into(), "password1".into(), false)];
        let two_steps = Mutex::new(vec![("rung".to_string(), SECRET.to_vec(), None)]);
        Fake { installed, accounts: Mutex::new(accounts), two_steps, spares: Mutex::new(vec![("rung".into(), vec![PAPER.into(), "ABCD-EFGH".into()])]), ..Fake::default() }
    }
}

impl Work for Fake {
    fn https(&self) -> bool {
        self.https
    }
    fn ca(&self) -> Option<Vec<u8>> {
        self.ca.clone()
    }
    fn status(&self) -> Result<Status, String> {
        Ok(Status {
            machine: phai_sys::Machine {
                os: phai_sys::OsRelease { name: "Phai Server 0.1.0".into(), id: "phai".into(), version: "0.1.0".into() },
                hostname: "phai".into(),
                memory: phai_sys::Memory { total_kib: 2_030_000, available_kib: 1_900_000, in_use_kib: 110_000 },
                uptime_seconds: 3725,
                load: [0.01, 0.05, 0.0],
            },
            phaid_rss_kib: 650,
            installed_on: if self.installed { Some("/dev/sda".into()) } else { None },
        })
    }
    fn backups(&self) -> Vec<BackupFile> {
        vec![BackupFile { name: "phai-backup-phai-20261201-201500.tar".into(), bytes: 52_500_000 }, BackupFile { name: "phai-backup-phai-20261201-201510-pre-restore.tar".into(), bytes: 1_000 }]
    }
    fn backup(&self) -> Result<BackupDone, String> {
        if self.backups_made.fetch_add(1, Ordering::SeqCst) == 0 {
            Ok(BackupDone { name: "x.tar".into(), files: 474, bytes: 52_012_345, ms: 1300 })
        } else {
            Err("busy: a backup or restore is already running".into())
        }
    }
    fn disks(&self) -> Vec<Disk> {
        vec![Disk { path: "/dev/sda".into(), bytes: 8_589_934_592, model: "VBOX HARDDISK".into() }]
    }
    fn start_install(&self, disk: &str, hostname: &str, person: &Person) -> Result<(), String> {
        *self.install_started.lock().unwrap() = Some((disk.into(), hostname.into(), person.clone()));
        Ok(())
    }
    fn install_progress(&self) -> Option<Progress> {
        self.install_started.lock().unwrap().as_ref().map(|_| Progress { step: 3, steps: 12, finished: None })
    }
    fn power(&self, what: Power) -> Result<(), String> {
        *self.powered.lock().unwrap() = Some(what);
        Ok(())
    }
    fn packages(&self) -> String {
        "busybox-1.37.0-r30 x86_64 {busybox} (GPL-2.0-only) [installed]\nmusl-1.2.5-r21 x86_64 {musl} (MIT) [installed]\n".into()
    }
    fn random(&self) -> [u8; 16] {
        let n = self.rolls.fetch_add(1, Ordering::SeqCst);
        phai_crypto::md::hmac_sha1(b"the kernel's", &n.to_be_bytes())[..16].try_into().unwrap()
    }
    fn two_step(&self, login: &str) -> Option<(Vec<u8>, Option<u64>)> {
        self.two_steps.lock().unwrap().iter().find(|t| t.0 == login).map(|t| (t.1.clone(), t.2))
    }
    fn site(&self, ask: &SiteAsk) -> Option<Response> {
        self.site_asked.lock().unwrap().push(ask.clone());
        self.site_says.lock().unwrap().clone()
    }
    fn two_step_keep(&self, login: &str, kept: Option<(&[u8], u64)>) -> Result<(), String> {
        let mut t = self.two_steps.lock().unwrap();
        t.retain(|x| x.0 != login);
        if let Some((secret, used)) = kept {
            t.push((login.to_string(), secret.to_vec(), Some(used)));
        }
        Ok(())
    }
    fn code(&self, login: &str, typed: &str, now: u64) -> Result<phai_second::Was, String> {
        if let Some((secret, last)) = self.two_step(login) {
            if let Some(step) = phai_crypto::otp::check(&secret, typed, now, last) {
                return self.two_step_keep(login, Some((&secret, step))).map(|_| phai_second::Was::Phone);
            }
        }
        let mut all = self.spares.lock().unwrap();
        let Some(mine) = all.iter_mut().find(|s| s.0 == login).map(|s| &mut s.1) else { return Ok(phai_second::Was::Wrong) };
        let plain = phai_second::spare::plain;
        match mine.iter().position(|c| plain(typed).is_some() && plain(c) == plain(typed)) {
            Some(i) => {
                mine.remove(i);
                Ok(phai_second::Was::Spare(mine.len()))
            }
            None => Ok(phai_second::Was::Wrong),
        }
    }
    fn spares_left(&self, login: &str) -> Option<usize> {
        self.spares.lock().unwrap().iter().find(|s| s.0 == login).map(|s| s.1.len())
    }
    fn spares_keep(&self, login: &str, codes: &[String]) -> Result<(), String> {
        let mut all = self.spares.lock().unwrap();
        all.retain(|s| s.0 != login);
        all.push((login.into(), codes.to_vec()));
        Ok(())
    }
    fn pause(&self, d: Duration) {
        self.pauses.fetch_add(d.as_secs(), Ordering::SeqCst);
    }
    fn log(&self, line: &str) {
        self.logged.lock().unwrap().push(line.into());
    }
    fn directory(&self) -> Result<phai_json::Value, String> {
        Ok(phai_directory::shown(&self.dir.lock().unwrap(), NOW))
    }
    fn directory_change(&self, change: &str, by: &str) -> Result<String, String> {
        self.changes.lock().unwrap().push(format!("{by} {change}"));
        let v = phai_json::parse(change).map_err(|e| e.to_string())?;
        let c = phai_directory::change_from_value(&v, &|p| format!("$6$t${}", p.len()))?;
        self.dir.lock().unwrap().apply(&c, NOW).map_err(|e| format!("refused ({e}) | {}", e.thai()))?;
        Ok(c.describe())
    }
    fn services(&self) -> Result<phai_json::Value, String> {
        let f = *self.files.lock().unwrap();
        Ok(phai_json::parse(&format!(r#"{{"services":[{{"name":"files","service":"phai-smb","on":{},"here":{}}}]}}"#, f == Some(true), f.is_some())).unwrap())
    }
    fn sign_in(&self, login: &str, password: &str) -> Result<Signed, Refused> {
        let accounts = self.accounts.lock().unwrap();
        let a = accounts.iter().find(|a| a.0 == login && a.2 == password).ok_or(Refused::Wrong)?;
        Ok(Signed { login: a.0.clone(), display: a.1.clone(), admin: a.3 })
    }
    fn admins(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self.accounts.lock().unwrap().iter().filter(|a| a.3).map(|a| (a.0.clone(), a.1.clone())).collect();
        let d = self.dir.lock().unwrap();
        out.extend(d.admins(NOW).into_iter().map(|l| (l.to_string(), d.people[l].display.clone())));
        out
    }
    fn reset_password(&self, login: &str, password: &str) -> Result<(), String> {
        self.resets.lock().unwrap().push((login.into(), password.into()));
        if let Some(a) = self.accounts.lock().unwrap().iter_mut().find(|a| a.0 == login) {
            a.2 = password.into();
        }
        Ok(())
    }
    fn ssh(&self, cmd: &str, login: &str, _args: Vec<(String, phai_json::Value)>) -> Result<phai_json::Value, String> {
        let mut on = self.ssh_on.lock().unwrap();
        match cmd {
            "ssh-state" => {}
            "ssh-on" | "ssh-off" => {
                *on = cmd == "ssh-on";
                self.ssh_asked.lock().unwrap().push(format!("{cmd} {login}"));
            }
            "ssh-key-add" => self.ssh_asked.lock().unwrap().push(format!("{cmd} {login}")),
            other => return Err(format!("refused (no {other}) | ไม่มี")),
        }
        Ok(phai_json::parse(&format!(r#"{{"on":{on},"here":true,"host":"SHA256:h","keys":[],"max":16,"drives":[],"pubs":[]}}"#)).unwrap())
    }
    fn service_switch(&self, name: &str, on: bool) -> Result<(), String> {
        assert_eq!(name, "files");
        let mut f = self.files.lock().unwrap();
        if f.is_none() {
            return Err("/etc/phai/services/phai-smb: not on this machine".into());
        }
        *f = Some(on);
        Ok(())
    }
}

const NOW: u64 = 1_796_000_000;
const PIN: &str = "123456";
const OWNER_PASSWORD: &str = "bamboo-2026";

fn admin(installed: bool) -> Admin<Fake> {
    Admin::new(Fake::new(installed), PIN.into())
}

fn request(method: &str, path: &str, cookie: Option<&str>, body: &str) -> Request {
    let mut headers = vec![("host".to_string(), "phai.local".to_string())];
    if let Some(c) = cookie {
        headers.push(("cookie".into(), format!("phai_session={c}")));
    }
    if method == "POST" {
        headers.push(("content-type".into(), "application/x-www-form-urlencoded".into()));
    }
    // the target as a browser sends it, its query too
    let target = path.to_string();
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    Request { method: method.into(), target, path: path.into(), query: query.into(), minor: 1, headers, body: body.as_bytes().to_vec() }
}

fn text(r: &Response) -> String {
    String::from_utf8(r.body.clone()).unwrap()
}

/// Signs in: with the owner's name and password on an installed machine, with the PIN on the CD;
/// the session token.
fn sign_in(a: &Admin<Fake>) -> String {
    if !a.work().installed {
        return session_of(&a.handle(&request("POST", "/phai/login", None, &format!("pin={PIN}")), NOW));
    }
    // the password, then the phone's code (a code counts once: the last used forgotten, so a test may sign in twice)
    a.work().two_step_keep("rung", Some((SECRET, 0))).unwrap();
    let half = a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW);
    assert_eq!(half.header("location"), Some("/phai/login"), "the code is asked next");
    let h = session_of(&half);
    session_of(&a.handle(&request("POST", "/phai/login", Some(&h), &format!("way=code&code={}&button=sign_in", phai_crypto::otp::totp(SECRET, NOW))), NOW))
}

/// The token a sign-in's answer sets.
fn session_of(r: &Response) -> String {
    assert_eq!(r.status, 303, "{}", text(r));
    let c = r.header("set-cookie").unwrap();
    assert!(c.contains("HttpOnly") && c.contains("SameSite=Strict") && c.contains("Path=/phai/"));
    c.split(';').next().unwrap().split_once('=').unwrap().1.to_string()
}

/// The words of a page a person reads: tags, entities and the given data values taken out.
fn words(html: &str, data: &[&str]) -> Vec<String> {
    let mut s = String::new();
    let mut in_tag = false;
    let mut in_style = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                s.push(' ');
            }
            c if !in_tag && !in_style => s.push(c),
            _ => {}
        }
        if s.ends_with("<style") {
            in_style = true;
        }
    }
    for d in data {
        s = s.replace(d, " ");
    }
    for e in ["&amp;", "&lt;", "&gt;", "&quot;", "&#39;"] {
        s = s.replace(e, " ");
    }
    s.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// English a page may hold: names and units (docs/admin.md 5), languages among the names, and the licence's
/// own name (GNU GPL รุ่น 2 หรือใหม่กว่า · GPL-2.0-or-later, Thai first, on the thanks page); SSH and USB, names
/// as PIN is (การเข้าดูแลเครื่องทาง SSH).
const ALLOWED: [&str; 19] = ["GNU", "GPL", "Rust", "C", "Phai", "Server", "PIN", "SSH", "USB", "MiB", "KiB", "MB", "GB", "KB", "http", "phai", "var", "backups", "License"];

fn thai_only(html: &str, data: &[&str]) {
    assert!(html.contains("<html lang=\"th\">"), "lang=th");
    let english: Vec<String> = words(html, data).into_iter().filter(|w| !ALLOWED.contains(&w.as_str())).collect();
    assert!(english.is_empty(), "English on a page: {english:?}");
}

#[test]
fn every_page_is_thai() {
    let a = admin(false);
    let data = ["busybox 1.37.0-r30", "GPL-2.0-only", "GPL-2.0-or-later", "musl 1.2.5-r21", "Alpine Linux (aports)", "Phai Server 0.1.0", "phai.local", "/dev/sda", "VBOX HARDDISK", "/var/log/phaid.log", "/var/backups/phai", "phai restore", "/run/phai/install.log", "phai-install", "phaid", "LICENSE", "MIT", "busybox", "musl", "(root)", "rung"];
    let s = sign_in(&a);
    for (method, path, body) in [
        ("GET", "/phai/", ""),
        ("GET", "/phai/backup", ""),
        ("POST", "/phai/backup", ""),
        ("POST", "/phai/backup", ""),
        ("GET", "/phai/install", ""),
        ("POST", "/phai/install", "disk=/dev/sda&hostname=bad name&erase=yes"),
        ("GET", "/phai/power", ""),
        ("POST", "/phai/power", "do=shutdown"),
        ("GET", "/phai/nothing", ""),
        ("GET", "/phai/thanks", ""),
    ] {
        let r = a.handle(&request(method, path, Some(&s), body), NOW);
        if r.status != 303 {
            thai_only(&text(&r), &data);
        }
    }
    let progress = [Progress { step: 3, steps: 12, finished: None }, Progress { step: 12, steps: 12, finished: Some(Ok(74)) }, Progress { step: 5, steps: 12, finished: Some(Err(())) }];
    for p in progress {
        thai_only(&page("กำลังติดตั้ง", "", &Who { signed_in: true, recovering: false, on_cd: true, name: String::new() }, &progress::body(&p), None), &data);
    }
    let r = a.handle(&request("POST", "/phai/login", None, "pin=000000"), NOW);
    thai_only(&text(&r), &data);
    thai_only(&text(&a.handle(&request("GET", "/phai/login", None, ""), NOW)), &data);
    // an installed machine: the name and password, the PIN's page, the office only
    let a = admin(true);
    for (path, body) in [("/phai/login", ""), ("/phai/login?pin", "")] {
        thai_only(&text(&a.handle(&request("GET", path, None, body), NOW)), &data);
    }
    thai_only(&text(&a.handle(&request("POST", "/phai/login", None, "login=rung&password=x"), NOW)), &data);
    let s = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("pin={PIN}")), NOW));
    thai_only(&text(&a.handle(&request("GET", "/phai/recover", Some(&s), ""), NOW)), &data);
    thai_only(&text(&a.handle(&request("POST", "/phai/recover", Some(&s), "op=reset&login=rung&password=a&again=a"), NOW)), &data);
    thai_only(&page("ตั้งรหัสผ่านใหม่", "/phai/recover", &Who { signed_in: false, recovering: true, on_cd: false, name: String::new() }, &recover::body(&[], None, &[]), None), &data);
    thai_only(&text(&a.handle_from(&request("GET", "/phai/", None, ""), NOW, "8.8.8.8".parse().unwrap())), &data);
}

#[test]
fn the_status_page() {
    let a = admin(true);
    let r = a.handle(&request("GET", "/phai/", None, ""), NOW);
    assert_eq!(r.status, 200);
    let t = text(&r);
    assert!(t.contains("<h1 id=\"fine\" class=\"phai-label heading\" dir=\"auto\"><svg") && t.contains("ปกติ</h1>") && !t.contains("id=\"warn\""), "the big word with its icon: {t}");
    assert!(t.contains("<table id=\"facts\"") && t.contains("ชื่อเครื่อง</th><td dir=\"auto\">"), "the facts a table: {t}");
    assert!(t.contains("<img id=\"qr\" class=\"phai-picture\" src=\"/phai/qr.svg\"") && t.contains("http://phai.local/phai/"), "{t}");
    assert!(t.contains("action=\"/phai/thanks\"") && t.contains("value=\"thanks\""), "ขอบคุณ posts to the thanks page");
    let thanks = a.handle(&request("POST", "/phai/thanks", None, "button=thanks"), NOW);
    assert_eq!((thanks.status, thanks.header("location")), (303, Some("/phai/thanks")));
    assert!(t.contains("1 ชั่วโมง 2 นาที"), "uptime in Thai: {t}");
    assert!(t.contains("ใช้ 107 จาก 1982 MiB (5%)"));
    assert!(t.contains("ดิสก์ /dev/sda"));
    assert!(t.contains("<meta http-equiv=\"refresh\" content=\"30\">"));
    assert!(!t.contains("/phai/backup"), "no menu of work before signing in");
    let qr = a.handle(&request("GET", "/phai/qr.svg", None, ""), NOW);
    assert_eq!(qr.header("content-type"), Some("image/svg+xml"));
    assert!(text(&qr).starts_with("<svg"));
    assert_eq!(a.handle(&request("GET", "/", None, ""), NOW).header("location"), Some("/phai/"));
    assert_eq!(a.handle(&request("GET", "/phai/style.css", None, ""), NOW).status, 200);
}

#[test]
fn the_pin() {
    let a = admin(false);
    let wrong = a.handle(&request("POST", "/phai/login", None, "pin=654321"), NOW);
    assert_eq!(wrong.status, 403);
    assert!(text(&wrong).contains("PIN ไม่ถูกต้อง"));
    assert!(wrong.header("set-cookie").is_none());
    assert_eq!(a.work().pauses.load(Ordering::SeqCst), 1, "every try takes a second");
    let s = sign_in(&a);
    assert_eq!(s, hex(&Fake::default().random()), "128 random bits: the first the kernel gave");
    assert!(a.work().logged.lock().unwrap().iter().any(|l| l.contains("the PIN was used")), "every use of the PIN is in the log");
    let page = a.handle(&request("GET", "/phai/backup", Some(&s), ""), NOW);
    assert_eq!(page.status, 200);
    // the session ends after 8 hours
    let later = a.handle(&request("GET", "/phai/backup", Some(&s), ""), NOW + SESSION_SECONDS + 1);
    assert_eq!((later.status, later.header("location")), (303, Some("/phai/login")));
    // signing out ends it at once
    let s = sign_in(&a);
    let out = a.handle(&request("POST", "/phai/logout", Some(&s), ""), NOW);
    assert!(out.header("set-cookie").unwrap().contains("Max-Age=0"));
    assert_eq!(a.handle(&request("GET", "/phai/backup", Some(&s), ""), NOW).status, 303);
}

#[test]
fn ten_wrong_pins_close_signing_in() {
    let a = admin(true);
    for _ in 0..WRONG_TRIES {
        a.handle(&request("POST", "/phai/login", None, "pin=000000"), NOW);
    }
    let r = a.handle(&request("POST", "/phai/login", None, &format!("pin={PIN}")), NOW + 60);
    assert_eq!(r.status, 403, "even the right PIN waits out the lock");
    assert!(text(&r).contains("อีก 9 นาที"), "{}", text(&r));
    assert_eq!(a.work().logged.lock().unwrap().len(), 1);
    let r = a.handle(&request("POST", "/phai/login", None, &format!("pin={PIN}")), NOW + LOCK_SECONDS + 1);
    assert_eq!(r.status, 303);
    // the lock is the PIN's alone: an admin's own password still lets them in meanwhile
    for _ in 0..WRONG_TRIES {
        a.handle(&request("POST", "/phai/login", None, "pin=000000"), NOW + LOCK_SECONDS + 2);
    }
    assert_eq!(a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW + LOCK_SECONDS + 3).status, 303);
}

#[test]
fn work_needs_a_session_and_this_site() {
    let a = admin(false);
    for path in ["/phai/backup", "/phai/install", "/phai/power"] {
        assert_eq!(a.handle(&request("GET", path, None, ""), NOW).header("location"), Some("/phai/login"), "{path}");
        assert_eq!(a.handle(&request("POST", path, None, "do=shutdown&sure=yes"), NOW).status, 403, "{path}");
    }
    assert!(a.work().powered.lock().unwrap().is_none());
    let s = sign_in(&a);
    let mut r = request("POST", "/phai/power", Some(&s), "do=shutdown&sure=yes");
    r.headers.push(("origin".into(), "http://evil.example".into()));
    assert_eq!(a.handle(&r, NOW).status, 403, "a form on another site");
    assert!(a.work().powered.lock().unwrap().is_none());
    let mut r = request("POST", "/phai/power", Some(&s), "do=shutdown&sure=yes");
    r.headers.push(("origin".into(), "http://phai.local".into()));
    assert_eq!(a.handle(&r, NOW).status, 200);
    assert_eq!(*a.work().powered.lock().unwrap(), Some(Power::ShutDown));
}

#[test]
fn power_asks_once_more() {
    let a = admin(true);
    let s = sign_in(&a);
    let r = a.handle(&request("POST", "/phai/power", Some(&s), "do=restart"), NOW);
    assert!(text(&r).contains("แน่ใจไหม"));
    assert!(a.work().powered.lock().unwrap().is_none());
    a.handle(&request("POST", "/phai/power", Some(&s), "do=restart&sure=yes"), NOW);
    assert_eq!(*a.work().powered.lock().unwrap(), Some(Power::Restart));
}

#[test]
fn backups_from_the_page() {
    let a = admin(true);
    let s = sign_in(&a);
    let t = text(&a.handle(&request("GET", "/phai/backup", Some(&s), ""), NOW));
    assert!(t.contains("2 ธ.ค. 2569 03:15") && t.contains("52 MB"), "UTC 20:15 is 03:15 the next day in Thailand: {t}");
    assert!(t.contains("2 ธ.ค. 2569 03:15 (ก่อนกู้คืน)"));
    let t = text(&a.handle(&request("POST", "/phai/backup", Some(&s), ""), NOW));
    assert!(t.contains("สำรองเสร็จแล้ว 474 ไฟล์ 52 MB ใช้เวลา 1.3 วินาที"), "{t}");
    let t = text(&a.handle(&request("POST", "/phai/backup", Some(&s), ""), NOW));
    assert!(t.contains("กำลังสำรองหรือกู้คืนอยู่แล้ว"));
    assert!(a.work().logged.lock().unwrap().iter().any(|l| l.contains("busy")), "the English goes to the log");
}

#[test]
fn installing_from_the_cd_only() {
    let done = admin(true);
    let s = sign_in(&done);
    assert!(text(&done.handle(&request("GET", "/phai/install", Some(&s), ""), NOW)).contains("ติดตั้งลงดิสก์แล้ว"));
    assert!(!text(&done.handle(&request("GET", "/phai/", Some(&s), ""), NOW)).contains("/phai/install\""));

    let cd = admin(false);
    let s = sign_in(&cd);
    let t = text(&cd.handle(&request("GET", "/phai/install", Some(&s), ""), NOW));
    assert!(t.contains("value=\"/dev/sda\" checked") && t.contains("/dev/sda · 8.6 GB<br><small>VBOX HARDDISK</small>"), "{t}");
    // the screen installer's order on both editions: the disk, this machine, the person
    let (d, m, p) = (t.find("name=\"disk\"").unwrap(), t.find("name=\"hostname\"").unwrap(), t.find("name=\"full_name\"").unwrap());
    assert!(d < m && m < p && t.find("name=\"login\"").unwrap() > p && t.contains("name=\"again\""), "{t}");
    assert!(t.contains("value=\"phai-server\""), "the screen's name for a Server");
    let person = "&full_name=%E0%B8%AA%E0%B8%A1%E0%B8%8A%E0%B8%B2%E0%B8%A2&login=somchai&password=abcd&again=abcd";
    for (body, why) in [
        (format!("disk=/dev/sdz&hostname=phai&erase=yes{person}"), "เลือกดิสก์ก่อน"),
        (format!("disk=/dev/sda&hostname=phai{person}"), "ติ๊กยืนยันก่อน"),
        (format!("disk=/dev/sda&hostname=-bad&erase=yes{person}"), "ชื่อเครื่อง: ภาษาอังกฤษ"),
        (format!("disk=/dev/sda&hostname=&erase=yes{person}"), "ตั้งชื่อเครื่องก่อน"),
        ("disk=/dev/sda&hostname=phai&erase=yes&login=somchai&password=abcd&again=abcd".to_string(), "ใส่ชื่อก่อน"),
        ("disk=/dev/sda&hostname=phai&erase=yes&full_name=a&login=root&password=abcd&again=abcd".to_string(), "ชื่อเข้าระบบ: ภาษาอังกฤษตัวเล็ก"),
        ("disk=/dev/sda&hostname=phai&erase=yes&full_name=a&login=somchai&password=abc&again=abc".to_string(), "รหัสผ่านอย่างน้อย 4 ตัว"),
        ("disk=/dev/sda&hostname=phai&erase=yes&full_name=a&login=somchai&password=abcd&again=abce".to_string(), "รหัสผ่านสองช่องไม่ตรงกัน"),
    ] {
        let t = text(&cd.handle(&request("POST", "/phai/install", Some(&s), &body), NOW));
        assert!(t.contains(why), "{body}");
        assert!(!t.contains("abcd") && !t.contains("abce"), "a password never comes back in the page");
    }
    // what was typed stays after a problem (the person's name, the login, the machine's name, the tick)
    let t = text(&cd.handle(&request("POST", "/phai/install", Some(&s), "disk=/dev/sda&hostname=office-1&erase=yes&full_name=%3Cb%3E&login=somchai&password=ab&again=ab"), NOW));
    assert!(t.contains("value=\"office-1\"") && t.contains("value=\"somchai\"") && t.contains("value=\"&lt;b&gt;\"") && t.contains("name=\"erase\" id=\"erase\" value=\"on\" checked"), "{t}");
    assert!(cd.work().install_started.lock().unwrap().is_none());
    let r = cd.handle(&request("POST", "/phai/install", Some(&s), &format!("disk=%2Fdev%2Fsda&hostname=office-1&erase=yes{person}")), NOW);
    assert_eq!(r.header("location"), Some("/phai/install/progress"));
    let person = Person { full_name: "สมชาย".into(), login: "somchai".into(), password: "abcd".into() };
    assert_eq!(*cd.work().install_started.lock().unwrap(), Some(("/dev/sda".into(), "office-1".into(), person)));
    assert!(!format!("{:?}", Person { password: "abcd".into(), ..Person::default() }).contains("abcd"), "Debug hides the password");
    let t = text(&cd.handle(&request("GET", "/phai/install/progress", Some(&s), ""), NOW));
    assert!(t.contains("ขั้นที่ 3 จาก 12") && t.contains("<progress max=\"100\" value=\"25\">") && t.contains("content=\"2\""));
    assert_eq!(cd.handle(&request("GET", "/phai/install", Some(&s), ""), NOW).header("location"), Some("/phai/install/progress"), "while it runs");
}

#[test]
fn install_log() {
    let log = "[1/12] Partition table\ndisk /dev/sda (8192 MiB)\n[2/12] File systems\n[12/12] Boot loader\nPhai Server 0.1.0 is on /dev/sda (1 min 14 s). Take the CD out and restart.\n";
    assert_eq!(parse_install_log(log, None), Progress { step: 12, steps: 12, finished: None });
    assert_eq!(parse_install_log(log, Some(true)).finished, Some(Ok(74)));
    assert_eq!(parse_install_log("[5/12] x\nphai-install: copying\n", Some(false)), Progress { step: 5, steps: 12, finished: Some(Err(())) });
}

#[test]
fn small_helpers() {
    assert_eq!(escape("<a href=\"x\">'&'</a>"), "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;");
    assert_eq!(new_pin([0; 16]), "000000");
    assert_eq!(new_pin([255; 16]).len(), 6);
    assert_eq!(backup_time("phai-backup-my-host-2-20261231-165959.tar"), Some(("31 ธ.ค. 2569 23:59".into(), false)));
    assert_eq!(backup_time("phai-backup-my-host-20261231-170000-2.tar"), Some(("1 ม.ค. 2570 00:00".into(), false)), "a new year in Thailand");
    assert_eq!(backup_time("phai-backup-h-20240228-200000.tar").unwrap().0, "29 ก.พ. 2567 03:00", "a leap day");
    assert_eq!(days_from_civil(1970, 1, 1), 0);
    assert_eq!(days_from_civil(2026, 12, 2), 20_789);
    assert_eq!(backup_time("other.tar"), None);
    // sealed (docs/backup-format.md 6): the same time from its name
    assert_eq!(backup_time("phai-backup-my-host-20261231-170000-nightly.tar.sealed"), Some(("1 ม.ค. 2570 00:00".into(), false)));
    assert_eq!(backup_time("phai-backup-h-20261201-201510-pre-restore.tar.sealed").map(|t| t.1), Some(true));
    assert_eq!(backup_time("phai-backup-h-20261201-201510.sealed"), None);
    assert!(good_hostname("phai-1") && !good_hostname("phai_1") && !good_hostname("") && !good_hostname(&"a".repeat(64)));
    assert_eq!(size_text(999), "999 ไบต์");
}

#[test]
fn the_wrong_method() {
    let a = admin(true);
    assert_eq!(a.handle(&request("DELETE", "/phai/", None, ""), NOW).status, 405);
    let head = a.handle(&request("HEAD", "/phai/", None, ""), NOW);
    assert_eq!(head.status, 200);
}

#[test]
fn people_and_groups_page() {
    let a = admin(true);
    assert_eq!(a.handle(&request("GET", "/phai/people", None, ""), NOW).status, 303, "signed in first");
    assert_eq!(a.handle(&request("POST", "/phai/people", None, "op=add-group&name=x&display=x"), NOW).status, 403);
    let c = sign_in(&a);
    let page = text(&a.handle(&request("GET", "/phai/people", Some(&c), ""), NOW));
    assert!(page.contains("ผู้ใช้และกลุ่ม") && page.contains("ยังไม่มีผู้ดูแลออฟฟิศ"), "a new directory says it needs an admin");
    let post = |body: &str| text(&a.handle(&request("POST", "/phai/people", Some(&c), body), NOW));
    // a person, with Thai and a tag in the shown name: shown as text, never as HTML
    let p = post("op=add-person&display=%E0%B8%AA%E0%B8%A1%E0%B8%8A%E0%B8%B2%E0%B8%A2+%3Cb%3E&login=somchai&password=12345678&extra=1");
    assert!(p.contains("บันทึกแล้ว") && p.contains("สมชาย &lt;b&gt;") && !p.contains("สมชาย <b>"), "{p}");
    assert_eq!(a.work.changes.lock().unwrap()[0], r#"rung(page) {"op":"add-person","display":"สมชาย <b>","login":"somchai","password":"12345678"}"#, "unknown fields dropped, the admin named");
    // a new administrator: the admin's own password asked once (docs/security.md 4 ข้อ 10); nothing changed before it
    let p = post("op=add-member&group=admins&member=somchai");
    assert!(p.contains("เพิ่มผู้ดูแล") && p.contains("name=\"password\"") && p.contains("name=\"member\" value=\"somchai\""), "{p}");
    assert!(post("op=add-member&group=admins&member=somchai&button=sure&password=wrong").contains("รหัสผ่านไม่ถูกต้อง"));
    assert!(a.work().admins().iter().all(|(l, _)| l != "somchai"), "not an admin yet");
    let p = post(&format!("op=add-member&group=admins&member=somchai&button=sure&password={OWNER_PASSWORD}"));
    assert!(p.contains("บันทึกแล้ว"), "{p}");
    assert!(a.work().admins().iter().any(|(l, _)| l == "somchai"));
    // within 15 minutes: not asked again; everyday work never is
    post("op=add-group&display=x&name=other");
    assert!(post("op=add-member&group=admins&member=other").contains("บันทึกแล้ว"));
    post("op=add-group&display=%E0%B8%9D%E0%B9%88%E0%B8%B2%E0%B8%A2%E0%B8%82%E0%B8%B2%E0%B8%A2&name=sales");
    post("op=add-member&group=sales&member=somchai");
    post("op=add-share&display=Docs&name=Docs");
    let p = post("op=grant&share=Docs&path=&who=sales&level=read-write");
    assert!(p.contains("อ่านเขียน") && !p.contains("ยังไม่มีผู้ดูแลออฟฟิศ"));
    // a policy for sales, shown in Thai; out of range refused in Thai
    assert!(p.contains("ยังไม่มีนโยบาย"));
    let p = post("op=set-policy&who=sales&password_min=12&lock_minutes=10&deny_programs=foot");
    assert!(p.contains("บันทึกแล้ว") && p.contains("รหัสผ่านอย่างน้อย 12 ตัว") && p.contains("ล็อกจอเมื่อไม่ใช้ 10 นาที") && p.contains("ห้ามใช้ foot"), "{p}");
    assert!(post("op=set-policy&who=sales&lock_minutes=0").contains("ทำไม่ได้"));
    let p = post("op=set-policy&who=sales");
    assert!(p.contains("ยังไม่มีนโยบาย"), "an empty one takes it away");
    post("op=set-policy&who=sales&lock_minutes=5");
    // refused: the Thai half only
    let p = post("op=set-person&login=somchai&enabled=false");
    assert!(p.contains("ทำไม่ได้: ออฟฟิศจะไม่เหลือผู้ดูแลเลย") && !p.contains("refused"), "{p}");
    assert!(post("op=set-person&login=somchai&enabled=maybe").contains("ทำไม่ได้"));
    // a delete is asked again, with what goes with it; nothing changed yet
    let p = post("op=remove-group&name=sales");
    assert!(p.contains("ลบกลุ่ม") && p.contains("สิทธิ์อ่านเขียน ใน Docs/") && p.contains("นโยบายของกลุ่มนี้") && p.contains("value=\"sure\"") && p.contains("name=\"op\" value=\"remove-group\""), "{p}");
    assert!(a.work.dir.lock().unwrap().groups.contains_key("sales"));
    let p = post("op=remove-group&name=sales&sure=yes");
    assert!(p.contains("บันทึกแล้ว") && !a.work.dir.lock().unwrap().groups.contains_key("sales"));
    assert!(a.work.dir.lock().unwrap().shares["Docs"].rules.is_empty(), "its rights went with it");
    assert!(a.work.dir.lock().unwrap().policies.is_empty(), "its policy too");
    // the menu has the page for someone signed in
    assert!(page.contains("href=\"/phai/people\""));

    // the Studio form: a row chosen, then the button under its list
    assert!(post("button=disable").contains("เลือกคนในรายการก่อน"));
    assert!(post("button=add_group&group_display=%E0%B8%9A%E0%B8%B1%E0%B8%8D%E0%B8%8A%E0%B8%B5&group_name=acct").contains("บันทึกแล้ว"));
    // the member box: the people first (somchai is the only one), then the groups
    let p = post("groups=acct&member=0&button=add_member");
    assert!(p.contains("บันทึกแล้ว") && a.work.dir.lock().unwrap().groups["acct"].people.iter().any(|p| p == "somchai"), "{p}");
    assert!(post("groups=nosuch&member=0&button=add_member").contains("เลือกกลุ่มในรายการก่อน"), "a row that is not there is no choice");
    // everyone may read Docs, then that right taken away from its row
    assert!(post("button=grant&rule_share=0&rule_path=&rule_who=0&rule_level=0").contains("บันทึกแล้ว"));
    assert_eq!(a.work.dir.lock().unwrap().shares["Docs"].rules.len(), 1);
    assert!(post("rules=Docs%09%09*&button=remove_rule").contains("บันทึกแล้ว"));
    assert!(a.work.dir.lock().unwrap().shares["Docs"].rules.is_empty());
    // a delete from the form is asked again; ไม่ลบ goes back; ลบ does it
    let p = post("groups=acct&button=remove_group");
    assert!(p.contains("ลบกลุ่ม") && p.contains("name=\"name\" value=\"acct\"") && a.work.dir.lock().unwrap().groups.contains_key("acct"), "{p}");
    assert_eq!(a.handle(&request("POST", "/phai/people", Some(&c), "op=remove-group&name=acct&button=cancel"), NOW).status, 303);
    assert!(a.work.dir.lock().unwrap().groups.contains_key("acct"));
    assert!(post("op=remove-group&name=acct&button=sure").contains("บันทึกแล้ว"));
    assert!(!a.work.dir.lock().unwrap().groups.contains_key("acct"));
}

#[test]
fn people_page_change_json() {
    let f = |pairs: &[(&str, &str)]| people::change_json(&pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>());
    assert_eq!(f(&[("op", "set-person"), ("login", "a"), ("enabled", "true"), ("display", "")]).unwrap(), r#"{"op":"set-person","login":"a","enabled":true}"#);
    assert!(f(&[("login", "a")]).is_err());
    assert_eq!(f(&[("op", "grant"), ("who", "a"), ("who", "b")]).unwrap(), r#"{"op":"grant","who":"b"}"#, "one value per key");
    // a policy: numbers, programs as a list, blank fields left out
    assert_eq!(f(&[("op", "set-policy"), ("who", "sales"), ("password_min", "12"), ("lock_minutes", ""), ("deny_programs", "Foot,  firefox")]).unwrap(), r#"{"op":"set-policy","who":"sales","password_min":12,"deny_programs":["foot","firefox"]}"#);
    assert!(f(&[("op", "set-policy"), ("who", "*"), ("lock_minutes", "ten")]).is_err());
}

#[test]
fn the_shared_folders_page() {
    let a = admin(true);
    assert_eq!(a.handle(&request("GET", "/phai/shares", None, ""), NOW).status, 303, "signed in first");
    assert_eq!(a.handle(&request("POST", "/phai/shares", None, "do=on"), NOW).status, 403);
    let c = sign_in(&a);
    let get = || text(&a.handle(&request("GET", "/phai/shares", Some(&c), ""), NOW));
    let post = |body: &str| text(&a.handle(&request("POST", "/phai/shares", Some(&c), body), NOW));
    // a machine without the service
    assert!(get().contains("เครื่องนี้ยังไม่มีบริการแชร์ไฟล์"));
    let p = post("do=on");
    assert!(p.contains("ทำไม่สำเร็จ") && a.work.logged.lock().unwrap().iter().any(|l| l.contains("not on this machine")), "{p}");
    // off, then on: the address for each kind of computer, by the machine's name
    *a.work.files.lock().unwrap() = Some(false);
    let p = get();
    assert!(p.contains("ปิดอยู่") && p.contains("value=\"turn_on\"") && p.contains("href=\"/phai/shares\" class=\"here\""), "{p}");
    let p = post("do=on");
    assert!(p.contains("เปิดแชร์ไฟล์แล้ว") && p.contains(r"\\phai ในช่องที่อยู่") && p.contains("smb://phai.local"), "{p}");
    assert_eq!(*a.work.files.lock().unwrap(), Some(true));
    // off is asked again; nothing changed until sure
    let p = post("do=off");
    assert!(p.contains("คนที่เปิดไฟล์อยู่จะหลุด") && p.contains("value=\"sure\"") && p.contains("name=\"do\" value=\"off\""), "{p}");
    assert_eq!(*a.work.files.lock().unwrap(), Some(true));
    assert_eq!(a.handle(&request("POST", "/phai/shares", Some(&c), "do=off&button=cancel"), NOW).status, 303, "cancel: back to the page, still on");
    assert_eq!(*a.work.files.lock().unwrap(), Some(true));
    assert_eq!(a.handle(&request("POST", "/phai/shares", Some(&c), "button=sure"), NOW).status, 303, "a crafted sure without its step presses nothing");
    assert_eq!(*a.work.files.lock().unwrap(), Some(true));
    assert!(post("do=off&button=sure").contains("ปิดแชร์ไฟล์แล้ว"));
    assert!(post("do=on&button=turn_on").contains("เปิดแชร์ไฟล์แล้ว"));
    assert!(post("do=off&sure=yes").contains("ปิดแชร์ไฟล์แล้ว"), "the page before it was a form");
    assert_eq!(*a.work.files.lock().unwrap(), Some(false));
    // anything else is no change
    assert_eq!(a.handle(&request("POST", "/phai/shares", Some(&c), "do=rm"), NOW).status, 303);
    // the shares, who may use them in Thai, a name with a tag shown as text
    let people = |body: &str| text(&a.handle(&request("POST", "/phai/people", Some(&c), body), NOW));
    people("op=add-group&display=%E0%B8%9D%E0%B9%88%E0%B8%B2%E0%B8%A2%E0%B8%82%E0%B8%B2%E0%B8%A2&name=sales");
    people("op=add-share&display=Docs+%3Cb%3E&name=docs");
    people("op=grant&share=docs&path=&who=sales&level=read-write");
    people("op=grant&share=docs&path=&who=*&level=read");
    let p = get();
    assert!(p.contains("Docs &lt;b&gt; (docs)") && (p.contains("ทุกคน อ่าน · ฝ่ายขาย อ่านเขียน") || p.contains("ฝ่ายขาย อ่านเขียน · ทุกคน อ่าน")), "{p}");
    assert!(!p.contains("Docs <b>"));
}

#[test]
fn an_admin_signs_in_with_their_own_password() {
    let a = admin(true);
    let page = text(&a.handle(&request("GET", "/phai/login", None, ""), NOW));
    assert!(page.contains("name=\"login\"") && page.contains("name=\"password\"") && !page.contains("name=\"pin\""), "a name and a password: {page}");
    assert!(page.contains("value=\"forgot\""), "the PIN is the way back from a forgotten password");
    let pin = text(&a.handle(&request("POST", "/phai/login", None, "way=password&button=forgot"), NOW));
    assert!(pin.contains("name=\"pin\"") && !pin.contains("name=\"password\""), "{pin}");
    assert!(text(&a.handle(&request("GET", "/phai/login?pin", None, ""), NOW)).contains("name=\"pin\""), "?pin still works");
    // wrong: one answer for a wrong password and a name that is not there; what was typed stays, escaped
    for body in ["login=rung&password=bamboo", "login=nobody&password=bamboo-2026", "login=%3Cb%3E&password=x", "login=rung&password=", "login=&password=x"] {
        let r = a.handle(&request("POST", "/phai/login", None, body), NOW);
        assert_eq!(r.status, 403, "{body}");
        assert!(text(&r).contains("ชื่อหรือรหัสผ่านไม่ถูกต้อง") && r.header("set-cookie").is_none(), "{body}");
    }
    assert!(text(&a.handle(&request("POST", "/phai/login", None, "login=%3Cb%3E&password=x"), NOW)).contains("value=\"&lt;b&gt;\""));
    assert_eq!(a.work().pauses.load(Ordering::SeqCst), 6, "every try takes a second, an empty one too");
    // a person who is not an admin is told so, only once the password was right
    let r = a.handle(&request("POST", "/phai/login", None, "login=noi&password=password1"), NOW);
    assert!(r.status == 403 && text(&r).contains("ไม่ได้เป็นผู้ดูแลเครื่องนี้"));
    // a very long password is not sent on
    let long = format!("login=rung&password={}", "a".repeat(1025));
    assert!(text(&a.handle(&request("POST", "/phai/login", None, &long), NOW)).contains("ชื่อหรือรหัสผ่านไม่ถูกต้อง"));
    // right: every page, the admin's name in the header, their name on what they change
    let s = sign_in(&a);
    let page = text(&a.handle(&request("GET", "/phai/backup", Some(&s), ""), NOW));
    assert!(page.contains("title=\"เข้าระบบอยู่ในชื่อ รุ่ง\">") && page.contains("ออกจากระบบ</button>") && page.contains("href=\"/phai/people\"") && !page.contains("/phai/recover"), "{page}");
    assert!(a.work().logged.lock().unwrap().iter().any(|l| l == "phaid: rung signed in to the admin pages"));
}

/// The second step (docs/decisions.md 2026-12-16): a right password alone opens nothing; the phone's code then does,
/// once; wrong codes end the step after five; an admin with no code sets one up from a QR first; a new password with
/// the PIN clears it (a lost phone).
#[test]
fn the_phones_code_after_the_password() {
    let a = admin(true);
    let half = a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW);
    let h = session_of(&half);
    assert_eq!(half.header("location"), Some("/phai/login"));
    // nothing opens with the password alone
    for p in ["/phai/power", "/phai/backup", "/phai/people"] {
        assert_eq!(a.handle(&request("GET", p, Some(&h), ""), NOW).header("location"), Some("/phai/login"), "{p}");
    }
    let page = text(&a.handle(&request("GET", "/phai/login", Some(&h), ""), NOW));
    assert!(page.contains("name=\"code\"") && !page.contains("name=\"password\""), "{page}");
    // a wrong code: said, counted, the step goes on
    let r = a.handle(&request("POST", "/phai/login", Some(&h), "way=code&code=000000&button=sign_in"), NOW);
    assert!(r.status == 403 && text(&r).contains("รหัสไม่ถูกต้อง") && r.header("set-cookie").is_none());
    // right: in, every page
    let code = phai_crypto::otp::totp(SECRET, NOW);
    let s = session_of(&a.handle(&request("POST", "/phai/login", Some(&h), &format!("way=code&code={code}&button=sign_in")), NOW));
    assert_ne!(s, h, "a new session for the admin");
    assert_eq!(a.handle(&request("GET", "/phai/power", Some(&s), ""), NOW).status, 200);
    assert_eq!(a.handle(&request("GET", "/phai/power", Some(&h), ""), NOW).status, 303, "the half session ended");
    // the same code again (watched over a shoulder): refused
    let h2 = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW));
    let r = a.handle(&request("POST", "/phai/login", Some(&h2), &format!("way=code&code={code}&button=sign_in")), NOW);
    assert_eq!(r.status, 403, "a code counts once");
    // five wrong: the step ends, the password is asked again
    for _ in 0..3 {
        a.handle(&request("POST", "/phai/login", Some(&h2), "way=code&code=111111&button=sign_in"), NOW);
    }
    let r = a.handle(&request("POST", "/phai/login", Some(&h2), "way=code&code=111111&button=sign_in"), NOW);
    assert!(text(&r).contains("ใส่รหัสผิด 5 ครั้ง") && text(&r).contains("name=\"password\""), "{}", text(&r));
    let next = phai_crypto::otp::totp(SECRET, NOW + 30);
    assert_eq!(a.handle(&request("POST", "/phai/login", Some(&h2), &format!("way=code&code={next}&button=sign_in")), NOW + 30).status, 403, "ended: even a right code");
    // the step lasts 5 minutes
    let h3 = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW));
    let late = phai_crypto::otp::totp(SECRET, NOW + STEP_SECONDS + 60);
    assert_eq!(a.handle(&request("POST", "/phai/login", Some(&h3), &format!("way=code&code={late}&button=sign_in")), NOW + STEP_SECONDS + 60).status, 403);

    // no code yet: the QR first, for that session only
    a.work().two_step_keep("rung", None).unwrap();
    let e = a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW);
    assert_eq!(e.header("location"), Some("/phai/two-step"));
    let e = session_of(&e);
    let page = text(&a.handle(&request("GET", "/phai/two-step", Some(&e), ""), NOW));
    assert!(page.contains("src=\"/phai/two-step.svg\"") && page.contains("name=\"code\""), "{page}");
    let qr = a.handle(&request("GET", "/phai/two-step.svg", Some(&e), ""), NOW);
    assert!(qr.status == 200 && qr.header("cache-control") == Some("no-store") && text(&qr).starts_with("<svg"));
    assert_eq!(a.handle(&request("GET", "/phai/two-step.svg", None, ""), NOW).status, 404, "nobody else's QR");
    assert_eq!(a.handle(&request("GET", "/phai/backup", Some(&e), ""), NOW).header("location"), Some("/phai/two-step"));
    // the secret on the page is the one the QR carries: its code confirms it
    let grouped = page.split("class=\"phai-label mono\" dir=\"auto\">").nth(1).and_then(|r| r.split('<').next()).unwrap().to_string();
    let secret = phai_crypto::otp::from_base32(&grouped).unwrap();
    assert_eq!(secret.len(), 20);
    let r = a.handle(&request("POST", "/phai/two-step", Some(&e), "code=999999"), NOW);
    assert!(r.status == 403 && text(&r).contains("รหัสไม่ถูกต้อง") && text(&r).contains(&grouped), "the same secret shown again");
    let s = session_of(&a.handle(&request("POST", "/phai/two-step", Some(&e), &format!("code={}", phai_crypto::otp::totp(&secret, NOW))), NOW));
    assert_eq!(a.handle(&request("GET", "/phai/backup", Some(&s), ""), NOW).status, 200);
    assert_eq!(a.work().two_step("rung").map(|t| t.0), Some(secret), "kept for the next sign-in");
    assert!(a.work().logged.lock().unwrap().iter().any(|l| l == "phaid: rung signed in to the admin pages (the second step set up)"));
}

#[test]
fn a_session_ends_when_its_person_is_no_longer_an_admin() {
    let a = admin(true);
    let s = sign_in(&a);
    assert_eq!(a.handle(&request("GET", "/phai/power", Some(&s), ""), NOW).status, 200);
    a.work().accounts.lock().unwrap()[0].3 = false;
    let r = a.handle(&request("GET", "/phai/power", Some(&s), ""), NOW);
    assert_eq!((r.status, r.header("location")), (303, Some("/phai/login")));
    assert!(a.work().logged.lock().unwrap().iter().any(|l| l.contains("rung is no longer an admin")));
    // made an admin again, the old session stays ended
    a.work().accounts.lock().unwrap()[0].3 = true;
    assert_eq!(a.handle(&request("GET", "/phai/power", Some(&s), ""), NOW).status, 303);
}

#[test]
fn the_pin_on_an_installed_machine_only_sets_a_new_password() {
    let a = admin(true);
    let page = text(&a.handle(&request("GET", "/phai/login?pin", None, ""), NOW));
    assert!(page.contains("name=\"pin\"") && page.contains("ลืมรหัสผ่าน"), "{page}");
    let s = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("pin={PIN}")), NOW));
    let r = a.handle(&request("POST", "/phai/login", None, &format!("pin={PIN}")), NOW);
    assert_eq!(r.header("location"), Some("/phai/recover"));
    // nothing else: every page of work goes to /phai/recover, every change refused
    for path in ["/phai/backup", "/phai/people", "/phai/shares", "/phai/power"] {
        assert_eq!(a.handle(&request("GET", path, Some(&s), ""), NOW).header("location"), Some("/phai/recover"), "{path}");
        assert_eq!(a.handle(&request("POST", path, Some(&s), "do=shutdown&sure=yes&op=add-member&group=admins&member=noi"), NOW).status, 403, "{path}");
    }
    assert!(a.work().powered.lock().unwrap().is_none() && a.work().changes.lock().unwrap().is_empty());
    let page = text(&a.handle(&request("GET", "/phai/recover", Some(&s), ""), NOW));
    assert!(page.contains("รุ่ง (rung)") && !page.contains("noi") && page.contains("href=\"/phai/recover\" class=\"here\""), "only the admins: {page}");
    let post = |body: &str| text(&a.handle(&request("POST", "/phai/recover", Some(&s), body), NOW));
    assert!(post("op=reset&login=rung&password=short&again=short").contains("รหัสผ่านอย่างน้อย 8 ตัว"));
    assert!(post("op=reset&login=rung&password=new-bamboo&again=new-bambo").contains("รหัสผ่านสองช่องไม่ตรงกัน"));
    assert!(post("op=reset&login=noi&password=new-bamboo&again=new-bamboo").contains("เลือกผู้ดูแลก่อน"), "only an admin's password");
    assert!(post("op=first&login=x&display=x&password=new-bamboo&again=new-bamboo").contains("มีผู้ดูแลแล้ว"), "no second first admin");
    assert!(a.work().resets.lock().unwrap().is_empty());
    // done: the PIN's session ends, the admin signs in with the new password
    // the PIN alone is not enough: whoever can stand in the room cannot clear the phone's code (docs/phai-security-draft.md 10)
    for without in ["", "&spare=", "&spare=0000-0000", "&spare=000000"] {
        assert!(post(&format!("op=reset&login=rung&password=new-bamboo&again=new-bamboo{without}")).contains("ต้องใส่รหัสกู้คืน"), "{without}");
    }
    assert!(a.work().resets.lock().unwrap().is_empty() && a.work().two_step("rung").is_some());
    let r = a.handle(&request("POST", "/phai/recover", Some(&s), &format!("op=reset&login=rung&password=new-bamboo&again=new-bamboo&spare={}", PAPER.to_lowercase())), NOW);
    assert!(text(&r).contains("ตั้งรหัสผ่านแล้ว") && r.header("set-cookie").unwrap().contains("Max-Age=0"));
    assert_eq!(*a.work().resets.lock().unwrap(), vec![("rung".to_string(), "new-bamboo".to_string())]);
    assert_eq!(a.handle(&request("GET", "/phai/recover", Some(&s), ""), NOW).header("location"), Some("/phai/login?pin"));
    assert_eq!(a.handle(&request("POST", "/phai/login", None, "login=rung&password=new-bamboo"), NOW).status, 303);
    // an admin is not sent to the PIN's page
    assert_eq!(a.handle(&request("GET", "/phai/recover", None, ""), NOW).header("location"), Some("/phai/login?pin"));
}

#[test]
fn the_first_admin_with_the_pin() {
    let a = Admin::new(Fake { installed: true, ..Fake::default() }, PIN.into());
    let s = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("pin={PIN}")), NOW));
    let page = text(&a.handle(&request("GET", "/phai/recover", Some(&s), ""), NOW));
    assert!(page.contains("ยังไม่มีผู้ดูแล") && page.contains("value=\"first\""), "{page}");
    let r = a.handle(&request("POST", "/phai/recover", Some(&s), "op=first&display=%E0%B8%AA%E0%B8%A1%E0%B8%8A%E0%B8%B2%E0%B8%A2&login=somchai&password=12345678&again=12345678"), NOW);
    assert!(text(&r).contains("ตั้งรหัสผ่านแล้ว"), "{}", text(&r));
    let changes = a.work().changes.lock().unwrap().clone();
    assert_eq!(changes, vec![r#"pin(page) {"op":"add-person","display":"สมชาย","login":"somchai","password":"12345678"}"#.to_string(), r#"pin(page) {"op":"add-member","group":"admins","member":"somchai"}"#.to_string()]);
    assert_eq!(a.work().admins(), vec![("somchai".to_string(), "สมชาย".to_string())]);
}

#[test]
fn only_the_office_opens_the_pages() {
    let a = admin(true);
    let from = |ip: &str, path: &str| a.handle_from(&request("GET", path, None, ""), NOW, ip.parse().unwrap());
    for ip in ["8.8.8.8", "100.64.0.1", "2001:db8::1", "::ffff:8.8.8.8", "0.0.0.0", "::"] {
        for path in ["/phai/", "/phai/login", "/phai/qr.svg", "/"] {
            let r = from(ip, path);
            assert!(r.status == 403 && text(&r).contains("เปิดได้จากเครือข่ายในออฟฟิศเท่านั้น"), "{ip} {path}");
        }
        assert_eq!(from(ip, "/phai/style.css").status, 200, "the look, for the refusal's own page");
        let r = a.handle_from(&request("POST", "/phai/login", None, &format!("pin={PIN}")), NOW, ip.parse().unwrap());
        assert!(r.status == 403 && r.header("set-cookie").is_none(), "no PIN tried from {ip}");
    }
    assert_eq!(a.work().pauses.load(Ordering::SeqCst), 0, "nothing tried at all");
    for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.9", "172.31.255.1", "192.168.1.20", "169.254.3.4", "::1", "fd12:3456::1", "fe80::1", "::ffff:192.168.1.20"] {
        assert_eq!(from(ip, "/phai/").status, 200, "{ip}");
    }
    for ip in ["172.32.0.1", "11.0.0.1", "fec0::1"] {
        assert_eq!(from(ip, "/phai/").status, 403, "{ip}");
    }
}

#[test]
fn who_asked() {
    let with = |xff: Option<&str>| {
        let mut r = request("GET", "/phai/", None, "");
        if let Some(v) = xff {
            r.headers.push(("x-forwarded-for".into(), v.into()));
        }
        r
    };
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    // from another machine: its own address, whatever it says
    assert_eq!(asker(ip("8.8.8.8"), &with(Some("192.168.1.2"))), ip("8.8.8.8"));
    // through Phai Web on this machine: the address it names (the last, its own)
    assert_eq!(asker(ip("127.0.0.1"), &with(Some("8.8.8.8"))), ip("8.8.8.8"));
    assert_eq!(asker(ip("127.0.0.1"), &with(Some("192.168.1.2, 8.8.8.8"))), ip("8.8.8.8"));
    assert_eq!(asker(ip("::1"), &with(Some("[fd00::1]"))), ip("fd00::1"));
    assert_eq!(asker(ip("127.0.0.1"), &with(None)), ip("127.0.0.1"));
    assert_eq!(asker(ip("127.0.0.1"), &with(Some("unknown"))), ip("0.0.0.0"), "unreadable is no address");
    assert!(!office_address(ip("0.0.0.0")));
}

#[test]
fn networks_added_by_hand() {
    let (nets, bad) = parse_networks("# the branch office over the VPN\n100.64.0.0/10\n203.0.113.7 # one machine\n2001:db8:1::/48\n\nnot-an-address\n10.0.0.0/33\n");
    assert_eq!(nets, vec![("100.64.0.0".parse().unwrap(), 10), ("203.0.113.7".parse().unwrap(), 32), ("2001:db8:1::".parse().unwrap(), 48)]);
    assert_eq!(bad.len(), 2, "{bad:?}");
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    for (s, inside) in [("100.100.1.1", true), ("100.128.0.1", false), ("203.0.113.7", true), ("203.0.113.8", false), ("2001:db8:1:5::9", true), ("2001:db8:2::1", false), ("::ffff:100.64.0.1", true)] {
        assert_eq!(in_networks(ip(s), &nets), inside, "{s}");
    }
    assert!(in_networks(ip("8.8.8.8"), &[(ip("0.0.0.0"), 0)]), "/0 is everything");
    let many: String = (0..300).map(|i| format!("10.{}.0.0/16\n", i % 256)).collect();
    assert_eq!(parse_networks(&many).0.len(), 256);
}

#[test]
fn sessions_are_kept_to_a_number() {
    let a = admin(false);
    let first = sign_in(&a);
    for _ in 0..MAX_SESSIONS {
        sign_in(&a);
    }
    assert!(a.state.lock().unwrap().sessions.len() <= MAX_SESSIONS);
    // the Fake's random bytes are all the same, so each token is the same; what matters is the count
    let _ = first;
}

/// After ว4 (decision 52): on an installed machine HTTP is sent to HTTPS, a page with 301 and a
/// form with 308, the port dropped and a Host that is no name not repeated; the authority's
/// certificate stays on HTTP; the CD and a machine without HTTPS stay on HTTP; over HTTPS the
/// session cookie is Secure.
#[test]
fn http_goes_to_https_once_installed() {
    let a = admin(true);
    let mut r = request("GET", "/phai/backup?x=1", None, "");
    r.target = "/phai/backup?x=1".into();
    r.headers[0].1 = "office-srv:8080".into();
    let res = a.handle_over(&r, NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Http);
    assert_eq!((res.status, res.header("location")), (301, Some("https://office-srv/phai/backup?x=1")));
    let post = request("POST", "/phai/login", None, "login=rung&password=x");
    let res = a.handle_over(&post, NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Http);
    assert_eq!((res.status, res.header("location")), (308, Some("https://phai.local/phai/login")));
    let mut odd = request("GET", "/phai/", None, "");
    odd.headers[0].1 = "evil.example/x@y".into();
    assert!(a.handle_over(&odd, NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Http).header("location").unwrap().starts_with("https://phai/"), "the machine's own name");
    let ca = request("GET", "/phai/phai-ca.crt", None, "");
    assert_ne!(a.handle_over(&ca, NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Http).status, 301);
    // บร3: /phai/ca and what it loads stay on HTTP (a phone takes the authority before it trusts
    // HTTPS); the rest of the pages go to HTTPS
    for path in ["/phai/ca", "/phai/ca-qr.svg", "/phai/style.css", "/phai/glass.js", "/phai/favicon.svg", "/phai/icon-32.png"] {
        let res = a.handle_over(&request("GET", path, None, ""), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Http);
        assert!(res.status != 301 && res.status != 308, "{path} {}", res.status);
    }
    for path in ["/phai/people", "/phai/login", "/phai/icon-32.png.html"] {
        assert_eq!(a.handle_over(&request("GET", path, None, ""), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Http).status, 301, "{path}");
    }
    // no HTTPS on this machine, or the CD: answered over HTTP as before
    assert_eq!(a.handle_over(&request("GET", "/phai/login", None, ""), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::HttpOnly).status, 200);
    let cd = admin(false);
    assert_eq!(cd.handle_over(&request("GET", "/phai/login", None, ""), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Http).status, 200);
    // over HTTPS: the cookie is Secure, signing out too
    let login = request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}"));
    let res = a.handle_over(&login, NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https);
    let c = res.header("set-cookie").unwrap();
    assert!(c.ends_with("; Secure") && c.contains("HttpOnly"), "{c}");
    let token = session_of(&res);
    let out = a.handle_over(&request("POST", "/phai/logout", Some(&token), ""), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https);
    assert!(out.header("set-cookie").unwrap().ends_with("; Secure"));
    // where HTTP goes, for IPv6 and an address
    assert_eq!(https_location(Some("[fd00::1]:80"), "s", "/phai/"), "https://[fd00::1]/phai/");
    assert_eq!(https_location(Some("192.168.50.1"), "s", "/phai/"), "https://192.168.50.1/phai/");
    assert_eq!(https_location(None, "s", "*"), "https://s/phai/");
}

/// The status page says เตือน and why when the memory is nearly full; the big word ปกติ is gone.
#[test]
fn the_status_page_warns() {
    let mut s = admin(true).work().status().unwrap();
    s.installed_on = None;
    s.machine.memory.total_kib = 1000;
    s.machine.memory.in_use_kib = 950;
    s.machine.load = [0.1, 5.0, 1.0];
    let t = status::body(&s, "http://x<y/phai/", None);
    assert!(t.contains("id=\"warn\"") && !t.contains("id=\"fine\""), "{t}");
    assert!(t.contains("หน่วยความจำใกล้เต็ม<br>เครื่องทำงานหนักมาตลอด 5 นาที"), "{t}");
    assert!(t.contains("รันจากแผ่น ยังไม่ได้ติดตั้ง") && t.contains("http://x&lt;y/phai/"), "the Host escaped: {t}");
}

#[test]
fn the_backup_page_says_what_is_sealed() {
    let files = [BackupFile { name: "phai-backup-phai-20261216-020000-nightly.tar.sealed".into(), bytes: 1_000_000 }, BackupFile { name: "phai-backup-phai-20261201-201500.tar".into(), bytes: 1_000 }];
    let page = crate::backup::body(&files, None, Some(false));
    assert!(page.contains("· เข้ารหัส") && page.contains("· ยังไม่เข้ารหัส"));
    assert!(page.contains("ยังไม่มีกุญแจกู้คืน"), "the warning shows without a recovery key");
    for r in [Some(true), None] {
        let page = crate::backup::body(&files, None, r);
        assert!(!page.contains("ยังไม่มีกุญแจกู้คืน"), "{r:?}: no warning");
    }
}

/// The pages as a browser gets them, written to PHAI_PAGES_OUT (a folder) to be looked at in a browser at 375 px, 100 %
/// and 200 % (a button's words on one line); the look's files beside them. `cargo test -p phai-admin pages_to_look_at
/// -- --ignored` with the variable set.
#[test]
#[ignore]
fn pages_to_look_at() {
    let Ok(out) = std::env::var("PHAI_PAGES_OUT") else { return };
    let out = std::path::Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let a = admin(true);
    let save = |name: &str, r: &Response| std::fs::write(out.join(name), text(r).replace("/phai/style.css", "style.css").replace("/phai/glass.js", "glass.js").replace("/phai/two-step.svg", "two-step.svg").replace("/phai/favicon.svg", "favicon.svg").replace("/phai/grove.svg", "grove.svg")).unwrap();
    save("style.css", &a.handle(&request("GET", "/phai/style.css", None, ""), NOW));
    save("glass.js", &a.handle(&request("GET", "/phai/glass.js", None, ""), NOW));
    save("favicon.svg", &a.handle(&request("GET", "/phai/favicon.svg", None, ""), NOW));
    save("grove.svg", &a.handle(&request("GET", "/phai/grove.svg", None, ""), NOW));
    save("login.html", &a.handle(&request("GET", "/phai/login", None, ""), NOW));
    let h = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW));
    save("code.html", &a.handle(&request("POST", "/phai/login", Some(&h), "way=code&code=000000&button=sign_in"), NOW));
    a.work().two_step_keep("rung", None).unwrap();
    let e = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW));
    save("two-step.html", &a.handle(&request("GET", "/phai/two-step", Some(&e), ""), NOW));
    save("two-step.svg", &a.handle(&request("GET", "/phai/two-step.svg", Some(&e), ""), NOW));
    // every other page with a note, signed in
    let s = sign_in(&a);
    for (name, path) in [("status.html", "/phai/"), ("backup.html", "/phai/backup"), ("people.html", "/phai/people"), ("shares.html", "/phai/shares"), ("power.html", "/phai/power")] {
        save(name, &a.handle(&request("GET", path, Some(&s), ""), NOW));
    }
    save("recover.html", &a.handle(&request("GET", "/phai/login?pin", None, ""), NOW));
    let cd = admin(false);
    let c = sign_in(&cd);
    save("install.html", &cd.handle(&request("GET", "/phai/install", Some(&c), ""), NOW));
}

/// The site's door (docs/admin.md 6): only an admin's whole session reaches it, it is given that session and
/// nothing that says who someone is, and what it answers is filtered: no cookie, no way elsewhere, no odd status;
/// every answer, its pages' too, carries the guards. phaid's socket knows the session for as long as it lives.
#[test]
fn the_sites_door() {
    let a = admin(true);
    // nobody, a half session (the code not given yet), the PIN's: no site
    assert_eq!(a.handle(&request("GET", "/phai/dash", None, ""), NOW).header("location"), Some("/phai/login"));
    let half = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW));
    assert_eq!(a.handle(&request("GET", "/phai/dash", Some(&half), ""), NOW).header("location"), Some("/phai/login"));
    assert_eq!(a.admin_of(&half, NOW), None, "a half session is nobody to the socket");
    assert!(a.work().site_asked.lock().unwrap().is_empty());
    // an admin: no site yet, said in Thai
    let s = sign_in(&a);
    let r = a.handle(&request("GET", "/phai/dash", Some(&s), ""), NOW);
    assert!(r.status == 503 && text(&r).contains("หน้าภาพรวมยังไม่พร้อม"), "{}", text(&r));
    // the site answers: passed on, its session given, the person's name never
    let mut said = Response::html(200, "<p>ภาพรวม</p>").with("Set-Cookie", "phs=1").with("Server-Timing", "x;dur=1").with("Content-Security-Policy", "default-src *").with("Cache-Control", "no-store");
    *a.work().site_says.lock().unwrap() = Some(said.clone());
    let r = a.handle(&request("GET", "/phai/dash/cpu?h=1", Some(&s), ""), NOW);
    assert!(r.status == 200 && text(&r) == "<p>ภาพรวม</p>");
    assert!(r.header("set-cookie").is_none() && r.header("server-timing").is_none(), "{:?}", r.headers);
    assert_eq!(r.header("cache-control"), Some("no-store"));
    assert_eq!(r.header("content-security-policy"), Some(GUARDS[0].1), "the site cannot loosen the guard");
    let asked = a.work().site_asked.lock().unwrap().last().cloned().unwrap();
    assert_eq!((asked.method.as_str(), asked.target.as_str(), asked.session.as_str()), ("GET", "/phai/dash/cpu?h=1", s.as_str()));
    // the socket's question: who is this session? the admin, while they are one
    assert_eq!(a.admin_of(&s, NOW).map(|w| w.0), Some("rung".to_string()));
    assert_eq!(a.admin_of(&s.to_uppercase().replace('A', "a"), NOW).is_some(), s.to_uppercase().replace('A', "a") == s);
    for bad in ["", "x", &"0".repeat(32), &format!("{s}0"), &s[..31]] {
        assert_eq!(a.admin_of(bad, NOW), None, "{bad:?}");
    }
    // a way out, an odd status: not passed on
    said = Response::new(303).with("Location", "https://elsewhere.example/");
    *a.work().site_says.lock().unwrap() = Some(said);
    assert_eq!(a.handle(&request("GET", "/phai/dash", Some(&s), ""), NOW).status, 502);
    *a.work().site_says.lock().unwrap() = Some(Response::new(303).with("Location", "/phai/dash/backups"));
    assert_eq!(a.handle(&request("POST", "/phai/dash", Some(&s), "a=1"), NOW).header("location"), Some("/phai/dash/backups"));
    *a.work().site_says.lock().unwrap() = Some(Response::new(101));
    assert_eq!(a.handle(&request("GET", "/phai/dash", Some(&s), ""), NOW).status, 502);
    *a.work().site_says.lock().unwrap() = Some(Response::new(200).with("Content-Type", "text/javascript").body(b"alert(1)".to_vec()));
    assert!(a.handle(&request("GET", "/phai/dash/x.js", Some(&s), ""), NOW).header("content-type").is_none(), "no script from the site");
    // /phai/dashboard is not the site
    assert_ne!(a.work().site_asked.lock().unwrap().len(), 0);
    let n = a.work().site_asked.lock().unwrap().len();
    a.handle(&request("GET", "/phai/dashboard", Some(&s), ""), NOW);
    assert_eq!(a.work().site_asked.lock().unwrap().len(), n);
    // its time over: nobody
    let s2 = sign_in(&a);
    assert_eq!(a.admin_of(&s2, NOW + SESSION_SECONDS + 1), None, "ended with its time");
    // no longer an admin: the socket says nobody, at once
    a.work().accounts.lock().unwrap()[0].3 = false;
    assert_eq!(a.admin_of(&s, NOW), None);
    // the guards on phaid's own pages too
    let r = a.handle(&request("GET", "/phai/login", None, ""), NOW);
    for (n, v) in GUARDS {
        assert_eq!(r.header(n), Some(v), "{n}");
    }
}

/// The owner, 2026-12-21: the status page's QR and the address under it are https:// where the
/// machine has HTTPS (HTTP only sends people on), the name as asked without HTTP's port, a Host that
/// is no name never repeated; HTTP stays on the CD and where HTTPS is off.
#[test]
fn the_status_page_gives_https() {
    let ca = b"\x30\x03\x02\x01\x07".to_vec();
    let a = Admin::new(Fake { https: true, ca: Some(ca.clone()), ..Fake::new(true) }, PIN.into());
    let mut r = request("GET", "/phai/", None, "");
    r.headers[0].1 = "192.168.0.108:80".into();
    let page = text(&a.handle_over(&r, NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https));
    assert!(page.contains("https://192.168.0.108/phai/") && !page.contains("http://192.168.0.108"), "{page}");
    // the QR says the same (its picture is the address's modules, so compare with one made from it)
    let mut q = request("GET", "/phai/qr.svg", None, "");
    q.headers[0].1 = "192.168.0.108".into();
    let svg = text(&a.handle_over(&q, NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https));
    assert_eq!(svg, phai_qr::encode(b"https://192.168.0.108/phai/", phai_qr::Level::M).unwrap().to_svg(4));
    // a Host that is no name: the machine's own
    q.headers[0].1 = "evil.example/x@y".into();
    let svg = text(&a.handle_over(&q, NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https));
    assert_eq!(svg, phai_qr::encode(b"https://phai/phai/", phai_qr::Level::M).unwrap().to_svg(4));
    // HTTPS off, or the CD: http:// as asked
    for fake in [Fake { https: false, ..Fake::new(true) }, Fake { https: true, ..Fake::new(false) }] {
        let a = Admin::new(fake, PIN.into());
        let page = text(&a.handle_over(&request("GET", "/phai/", None, ""), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::HttpOnly));
        assert!(page.contains("http://phai.local/phai/") && !page.contains("https://phai.local"), "{page}");
    }
}

/// ดาวน์โหลดใบรับรองของเครื่องนี้ (the owner, 2026-12-21) on the status page and the sign-in page:
/// the authority's public certificate alone, its fingerprint beside the button, short steps for
/// each kind of device; no session needed, nothing typed is read, none of it where there is no
/// authority, and only to the office (as every page but the look's files).
#[test]
fn this_machines_certificate_from_both_pages() {
    let ca = b"\x30\x03\x02\x01\x07".to_vec();
    let a = Admin::new(Fake { https: true, ca: Some(ca.clone()), ..Fake::new(true) }, PIN.into());
    let fp = ca::fingerprint(&ca);
    for path in ["/phai/", "/phai/login"] {
        let page = text(&a.handle_over(&request("GET", path, None, ""), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https));
        assert!(page.contains("value=\"cert\"") && page.contains("ดาวน์โหลดใบรับรองของเครื่องนี้"), "{path}: {page}");
        assert!(page.contains(&fp[..23]) && page.contains(&fp[72..]), "the fingerprint, 8 pairs a line: {path}");
        for kind in ["Windows:", "Android:", "iPhone:", "เดสก์ท็อปไผ่:", "จัดการเซิร์ฟเวอร์ › ใบรับรองไผ่"] {
            assert!(page.contains(kind), "{path} {kind}");
        }
    }
    let got = |path: &str, body: &str| a.handle_over(&request("POST", path, None, body), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https);
    for (path, body) in [("/phai/thanks", "button=cert"), ("/phai/login", "way=password&login=rung&password=wrong&button=cert"), ("/phai/login", "way=pin&pin=000000&button=cert")] {
        let r = got(path, body);
        assert_eq!((r.status, r.header("content-type")), (200, Some("application/x-x509-ca-cert")), "{path} {body}");
        assert_eq!(r.header("content-disposition"), Some("attachment; filename=\"phai-ca.crt\""));
        assert_eq!(r.body, ca, "the certificate's bytes alone");
        assert!(r.header("set-cookie").is_none(), "no session begun: {path}");
    }
    // nothing typed was tried: no PIN pause, no password logged as wrong
    assert_eq!(a.work().pauses.load(Ordering::SeqCst), 0);
    assert!(a.work().logged.lock().unwrap().iter().all(|l| !l.contains("rung") && !l.contains("PIN")), "{:?}", a.work().logged.lock().unwrap());
    // ขอบคุณ still goes on to the thanks page
    assert_eq!(got("/phai/thanks", "button=thanks").status, 303);
    // outside the office: refused, as the pages are
    let far = a.handle_over(&request("POST", "/phai/thanks", None, "button=cert"), NOW, "8.8.8.8".parse().unwrap(), Over::Https);
    assert_eq!(far.status, 403);
    // no authority yet: no button, no fingerprint, and the POST finds nothing
    let none = admin(true);
    let page = text(&none.handle_over(&request("GET", "/phai/login", None, ""), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https));
    assert!(!page.contains("value=\"cert\"") && !page.contains("ลายนิ้วมือ"), "{page}");
    assert_eq!(none.handle_over(&request("POST", "/phai/thanks", None, "button=cert"), NOW, IpAddr::V4(Ipv4Addr::LOCALHOST), Over::Https).status, 404);
}

/// The key pasted stays when the password is missing or wrong, the password alone can be confirmed first, and Enter in a
/// box never turns SSH on or off (2026-12-23: on the first real machine the key was gone each time the password was asked).
#[test]
fn ssh_keeps_the_key_pasted_until_it_is_added() {
    let a = admin(true);
    let s = sign_in(&a);
    let on = |body: &str| text(&a.handle(&request("POST", "/phai/ssh", Some(&s), body), NOW));
    let key = "ssh-ed25519+AAAAtest+a";
    for body in [format!("button=add&pub_text={key}"), format!("button=add&pub_text={key}&password=wrong")] {
        let p = on(&body);
        assert!(p.contains(">ssh-ed25519 AAAAtest a</textarea>") && p.contains("name=\"password\""), "{p}");
        assert!(!p.contains("wrong"), "a password is never written back");
    }
    // a private key pasted by mistake is not written back into the page
    assert!(!on("button=add&pub_text=-----BEGIN+OPENSSH+PRIVATE+KEY-----").contains("PRIVATE KEY"));
    assert!(!on("button=add&pub_text=%3C%2Ftextarea%3E%3Cscript%3E").contains("<script>"));
    assert!(a.work().ssh_asked.lock().unwrap().is_empty(), "nothing done");
    let first = |p: &str| p.split("name=\"button\" value=\"").skip(1).map(|x| x.split('"').next().unwrap().to_string()).find(|b| ["confirm", "add", "turn_on", "turn_off", "remove", "make"].contains(&b.as_str())).unwrap();
    assert_eq!(first(&on("button=")), "confirm", "Enter confirms the password");
    let p = on(&format!("button=confirm&password={OWNER_PASSWORD}&pub_text={key}"));
    assert!(p.contains("ยืนยันแล้ว") && !p.contains("name=\"password\"") && p.contains(">ssh-ed25519 AAAAtest a</textarea>"), "{p}");
    assert_eq!(first(&p), "add", "Enter never moves the switch");
    let p = on(&format!("button=add&pub_text={key}"));
    assert!(p.contains("เพิ่มแล้ว") && !p.contains("AAAAtest a</textarea>"), "{p}");
    assert_eq!(*a.work().ssh_asked.lock().unwrap(), ["ssh-key-add rung"]);
}

/// SSH access on the pages (docs/ssh-access.md): turning on asks the admin's own password once, then not for
/// 15 minutes of that session; turning off never asks; a wrong password does nothing.
#[test]
fn ssh_asks_the_password_to_let_someone_in_once_in_fifteen_minutes() {
    let a = admin(true);
    let s = sign_in(&a);
    let page = text(&a.handle(&request("GET", "/phai/ssh", Some(&s), ""), NOW));
    assert!(page.contains("value=\"turn_on\"") && page.contains("name=\"password\""), "{page}");
    thai_only(&page, &["SHA256:h"]);
    let on = |body: &str, at: u64| text(&a.handle(&request("POST", "/phai/ssh", Some(&s), body), at));
    assert!(on("button=turn_on", NOW).contains("ใส่รหัสผ่านของคุณ"));
    assert!(on("button=turn_on&password=wrong", NOW).contains("รหัสผ่านไม่ถูกต้อง"));
    assert!(a.work().ssh_asked.lock().unwrap().is_empty(), "nothing done");
    assert!(on(&format!("button=turn_on&password={OWNER_PASSWORD}"), NOW).contains("เปิดแล้ว"));
    // off: no password
    let off = on("button=turn_off", NOW + 60);
    assert!(off.contains("ปิดแล้ว") && !off.contains("name=\"password\""), "remembered: no box");
    // on again within 15 minutes: no password
    assert!(on("button=turn_on", NOW + 14 * 60).contains("เปิดแล้ว"));
    on("button=turn_off", NOW + 14 * 60);
    // after 15 minutes: asked again
    assert!(on("button=turn_on", NOW + 15 * 60).contains("ใส่รหัสผ่านของคุณ"));
    assert_eq!(*a.work().ssh_asked.lock().unwrap(), ["ssh-on rung", "ssh-off rung", "ssh-on rung", "ssh-off rung"]);
    // no session: no page
    assert_ne!(a.handle(&request("GET", "/phai/ssh", None, ""), NOW).status, 200);
}

/// A lost phone: a recovery code lets its owner set up the new one, once; the old phone's codes end there.
#[test]
fn a_recovery_code_stands_for_a_lost_phone() {
    let a = admin(true);
    let start = || session_of(&a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW));
    let h = start();
    let page = text(&a.handle(&request("POST", "/phai/login", Some(&h), "way=code&button=forgot"), NOW));
    assert!(page.contains("name=\"spare\"") && page.contains("รหัสกู้คืน"), "{page}");
    let r = a.handle(&request("POST", "/phai/login", Some(&h), "way=spare&spare=0000-0000&button=sign_in"), NOW);
    assert!(r.status == 403 && text(&r).contains("name=\"spare\""), "said on the same page");
    let r = a.handle(&request("POST", "/phai/login", Some(&h), &format!("way=spare&spare={PAPER}&button=sign_in")), NOW);
    assert_eq!(r.header("location"), Some("/phai/two-step"));
    let e = session_of(&r);
    assert_eq!(a.handle(&request("GET", "/phai/backup", Some(&e), ""), NOW).header("location"), Some("/phai/two-step"), "the new phone first");
    let page = text(&a.handle(&request("GET", "/phai/two-step", Some(&e), ""), NOW));
    let grouped = page.split("class=\"phai-label mono\" dir=\"auto\">").nth(1).and_then(|r| r.split('<').next()).unwrap().to_string();
    let secret = phai_crypto::otp::from_base32(&grouped).unwrap();
    let r = a.handle(&request("POST", "/phai/two-step", Some(&e), &format!("code={}", phai_crypto::otp::totp(&secret, NOW))), NOW);
    assert_eq!(r.header("location"), Some("/phai/"), "codes are left: no new ones");
    // the same code again, and the old phone: neither
    for old in [PAPER.to_string(), phai_crypto::otp::totp(SECRET, NOW + 60)] {
        let h = start();
        assert_eq!(a.handle(&request("POST", "/phai/login", Some(&h), &format!("way=code&code={old}&button=sign_in")), NOW + 60).status, 403, "{old}");
    }
}

/// An admin with no recovery codes, or none left, writes ten down before any page opens.
#[test]
fn recovery_codes_are_written_down_first() {
    let a = admin(true);
    for before in [None, Some(Vec::new())] {
        a.work().spares.lock().unwrap().clear();
        if let Some(none_left) = before {
            a.work().spares.lock().unwrap().push(("rung".into(), none_left));
        }
        a.work().two_step_keep("rung", Some((SECRET, 0))).unwrap();
        let h = session_of(&a.handle(&request("POST", "/phai/login", None, &format!("login=rung&password={OWNER_PASSWORD}")), NOW));
        let r = a.handle(&request("POST", "/phai/login", Some(&h), &format!("way=code&code={}&button=sign_in", phai_crypto::otp::totp(SECRET, NOW))), NOW);
        assert_eq!(r.header("location"), Some("/phai/spare"));
        let s = session_of(&r);
        assert_eq!(a.handle(&request("GET", "/phai/power", Some(&s), ""), NOW).header("location"), Some("/phai/spare"));
        assert_eq!(a.handle(&request("POST", "/phai/power", Some(&s), "do=shutdown&sure=yes"), NOW).status, 403);
        let r = a.handle(&request("GET", "/phai/spare", Some(&s), ""), NOW);
        assert_eq!(r.header("cache-control"), Some("no-store"));
        let page = text(&r);
        let codes: Vec<String> = (1..=10).map(|n| page.split(&format!(">{n}. ")).nth(1).unwrap()[..9].to_string()).collect();
        let ask: usize = page.split("พิมพ์ชุดที่ ").nth(1).and_then(|r| r.split(' ').next()).unwrap().parse().unwrap();
        // another of them, or nothing: not the one asked
        for typed in [codes[ask % 10].as_str(), ""] {
            let r = a.handle(&request("POST", "/phai/spare", Some(&s), &format!("typed={typed}")), NOW);
            assert!(r.status == 403 && text(&r).contains("ไม่ตรงกับชุดที่") && text(&r).contains(&codes[0]), "the same codes again");
        }
        assert_eq!(a.work().spares_left("rung").unwrap_or(0), 0, "not kept before they are written down");
        let r = a.handle(&request("POST", "/phai/spare", Some(&s), &format!("typed={}", codes[ask - 1])), NOW);
        let s = session_of(&r);
        assert_eq!(a.handle(&request("GET", "/phai/power", Some(&s), ""), NOW).status, 200);
        assert_eq!(a.work().spares.lock().unwrap()[0].1, codes);
        assert_eq!(a.handle(&request("GET", "/phai/spare", Some(&s), ""), NOW).header("location"), Some("/phai/login"), "shown once");
    }
}
