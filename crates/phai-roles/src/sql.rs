//! Sql: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in sql_ui.rs, which Phai Studio writes from sql.phf.
//!
//! Phai SQL, the management program of Phai Server's เซิร์ฟเวอร์ฐานข้อมูล role (phai-sql-server from
//! ../phai-sql, the MySQL protocol; blueprint 7.1 decision 50, role 4; docs/sql.md). It shows whether
//! the role is on and answering, the databases (each `.phdb` file of /var/lib/phai-sql: its size,
//! when it changed, its tables) and the users with their roles, and adds a user or gives one a new
//! password through phai-sql's own `server::set_user` (its users live in `_users.phdb`, read with
//! phai-sql's own reader: no second reader of the format here). Turning the role on and off is
//! phaid's (`service-on name=sql`), which makes the user phai-sql the first time.
//!
//! What it bears:
//! - The role never on: no folder, no user phai-sql; the window says to turn it on first, and saves
//!   no user before (the folder belongs to phai-sql, made by the service).
//! - The server starting, stopped or dead: it knocks on 127.0.0.1:3306 (0.2 s) every few seconds
//!   and says which.
//! - No users: nobody can log in (phai-sql refuses every name), said in the list's own words.
//! - Many databases: at most 500 listed, "และอีก N" for the rest; each file's tables are counted
//!   only when its size or time has changed (the counts kept between looks, for files still there).
//! - A file that is not a database phai-sql reads (broken, or encrypted with a key): its row says
//!   so; nothing else stops.
//! - Passwords: typed twice, 8 to 128 characters, never kept: the boxes are emptied after saving,
//!   on a new user and on choosing another. The users' file written as root is given back to the
//!   user phai-sql at once, so the server can still write it.
//! - The office's machines (ฐ2): one switch, `ให้เครื่องในออฟฟิศเข้าได้`, through phaid (`service-on name=sql
//!   office=yes`: TLS required, the machine's own certificate, the firewall open to the office's
//!   networks only). Each user says where it may log in from (`เข้าจาก`): this machine only, as a
//!   new user is, or the office's machines too. A user made before hosts were kept may come in from
//!   anywhere (phai-sql's rule), so turning the office on while there are such users asks again,
//!   naming them. A user's role and where it logs in from can change without a new password.

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use crate::sql_ui::{clicked, SqlEvents, FORM};
use phai_app::Program;
use phai_surface::{Control, Form, List, Live, Row};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};

/// The role's folder of `.phdb` files (one file, one database) and its users' file.
pub const DIR: &str = "/var/lib/phai-sql";
pub const USERS_FILE: &str = "_users.phdb";
/// The role is on: its runlevel link.
const ON: &str = "/etc/runlevels/default/phai-sql";
/// Where it is knocked on (it listens here in both ways: 127.0.0.1, or 0.0.0.0 for the office).
pub const ADDR: &str = "127.0.0.1:3306";
/// The office switch, written by phaid (crates/phaid/src/sql.rs).
pub const CONF: &str = "/etc/phai/sql.conf";
/// Where a user may log in from, phai-sql's two hosts, in the combo's order.
pub const FROM: [(&str, &str); 2] = [("localhost", "เครื่องนี้เท่านั้น"), ("%", "เครื่องนี้และเครื่องในออฟฟิศ")];
pub const SOCKET: &str = "/run/phai-sql/phai-sql.sock";
const LOOK_EVERY: Duration = Duration::from_secs(3);
/// The most databases listed; the rest are counted.
pub const MAX_LISTED: usize = 500;
/// The roles phai-sql knows, in the combo's order: its word, and what it may do in Thai.
pub const ROLES: [(&str, &str); 3] = [("owner", "เจ้าของ: อ่านและแก้ได้ทุกอย่าง"), ("ai", "AI: อ่านเฉพาะตารางที่ให้สิทธิ์"), ("guest", "ผู้อ่าน: อ่านเฉพาะตารางที่ให้สิทธิ์")];

/// One database: its file's name without `.phdb`, its bytes, when it changed, how many tables
/// (None: the file could not be read as a database).
#[derive(Debug, Clone, PartialEq)]
pub struct Db {
    pub name: String,
    pub bytes: u64,
    pub changed: Option<SystemTime>,
    pub tables: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub role: String,
    /// `localhost` or `%` (phai-sql's hosts).
    pub host: String,
}

impl User {
    pub fn new(name: &str, role: &str, host: &str) -> User {
        User { name: name.into(), role: role.into(), host: host.into() }
    }
}

/// `office = yes` in sql.conf's text, as phaid reads it.
pub fn office_in(conf: &str) -> bool {
    conf.lines().filter_map(|l| l.split('#').next()?.split_once('=')).any(|(k, v)| k.trim() == "office" && matches!(v.trim(), "yes" | "true" | "1" | "on"))
}

/// What the window knows of the machine (read, or given in tests and pictures).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// The role is turned on (its runlevel link).
    pub on: bool,
    /// The server takes a connection on 127.0.0.1:3306.
    pub answers: bool,
    /// The data folder is there (the role has been on once).
    pub folder: bool,
    pub dbs: Vec<Db>,
    /// Databases beyond those listed.
    pub more: usize,
    pub users: Vec<User>,
    /// The users' file could not be read: why.
    pub users_error: Option<String>,
    /// `phai-sql-server --version`'s first words.
    pub version: String,
    /// The office's machines may come in (sql.conf).
    pub office: bool,
    /// This machine's name, as the office reaches it.
    pub name: String,
}

/// Each database file's tables, kept between looks: (bytes, time) it was counted at, and the count.
pub type Counts = BTreeMap<String, (u64, Option<SystemTime>, Option<usize>)>;

/// The databases of `dir`: `.phdb` files, not the users' file (`_` first) nor phai-sql's own
/// temporary ones (`-alter-`), by name; at most [`MAX_LISTED`], the rest counted. Tables counted
/// through `count` only for a file new or changed since `counts` had it.
pub fn databases(entries: &[(String, u64, Option<SystemTime>)], counts: &mut Counts, count: impl Fn(&str) -> Option<usize>) -> (Vec<Db>, usize) {
    let mut names: Vec<&(String, u64, Option<SystemTime>)> = entries.iter().filter(|(n, _, _)| n.ends_with(".phdb") && !n.starts_with('_') && !n.contains("-alter-") && n.len() > 5).collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    let more = names.len().saturating_sub(MAX_LISTED);
    names.truncate(MAX_LISTED);
    counts.retain(|k, _| names.iter().any(|(n, _, _)| n == k));
    let dbs = names
        .into_iter()
        .map(|(file, bytes, changed)| {
            let tables = match counts.get(file) {
                Some((b, c, t)) if b == bytes && c == changed => *t,
                _ => {
                    let t = count(file);
                    counts.insert(file.clone(), (*bytes, *changed, t));
                    t
                }
            };
            Db { name: file.trim_end_matches(".phdb").to_string(), bytes: *bytes, changed: *changed, tables }
        })
        .collect();
    (dbs, more)
}

fn size_words(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} B"),
    }
}

/// A time as the office reads it, in Thai time (UTC+7, as the server's `--time-zone`).
fn when_words(t: SystemTime) -> String {
    let s = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) + 7 * 3600;
    let (days, rest) = (s.div_euclid(86400), s.rem_euclid(86400));
    // civil from days (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02} {:02}:{:02}", rest / 3600, rest % 3600 / 60)
}

pub fn db_rows(dbs: &[Db], more: usize) -> Vec<Row> {
    let mut rows: Vec<Row> = dbs
        .iter()
        .map(|d| {
            let tables = match d.tables {
                Some(n) => format!("{n} ตาราง"),
                None => "อ่านไม่ได้ (เสียหรือเข้ารหัสไว้)".into(),
            };
            let when = d.changed.map(|t| format!(" · แก้ล่าสุด {}", when_words(t))).unwrap_or_default();
            Row::new(d.name.as_str(), d.name.as_str()).more(format!("{tables} · {}{when}", size_words(d.bytes))).icon(if d.tables.is_some() { "disk" } else { "cancel" })
        })
        .collect();
    if more > 0 {
        rows.push(Row::new("_more", format!("และอีก {more} ฐานข้อมูล")).more("แสดง 500 ฐานข้อมูลแรกตามชื่อ"));
    }
    rows
}

fn role_words(role: &str) -> &'static str {
    ROLES.iter().find(|r| r.0 == role).map(|r| r.1).unwrap_or("ผู้อ่าน: อ่านเฉพาะตารางที่ให้สิทธิ์")
}

fn from_words(host: &str) -> &'static str {
    if host == "localhost" {
        "เข้าจากเครื่องนี้เท่านั้น"
    } else {
        "เข้าจากเครื่องในออฟฟิศได้ด้วย"
    }
}

pub fn user_rows(users: &[User]) -> Vec<Row> {
    users.iter().map(|u| Row::new(u.name.as_str(), u.name.as_str()).more(format!("{} · {}", role_words(&u.role), from_words(&u.host))).icon(if u.role == "owner" { "key" } else { "user" })).collect()
}

/// The users who may come in from the office's machines.
pub fn from_anywhere(users: &[User]) -> Vec<&str> {
    users.iter().filter(|u| u.host != "localhost").map(|u| u.name.as_str()).collect()
}

/// How the office's machines reach it, under the switch.
pub fn reach_words(s: &Seen) -> String {
    if !s.on {
        return String::new();
    }
    if !s.office {
        return "เครื่องอื่นในออฟฟิศเข้าไม่ได้ เปิดได้ที่ช่องข้างบน (ผ่าน TLS เท่านั้น)".into();
    }
    // which users may come in is on each user's row
    format!("เครื่องในออฟฟิศต่อที่ {}:3306 ด้วย TLS · ใบรับรองของเครื่องนี้ http://{}/phai/phai-ca.crt", s.name, s.name)
}

/// The state line.
pub fn state_words(s: &Seen) -> String {
    let ver = if s.version.is_empty() { String::new() } else { format!(" · {}", s.version) };
    if !s.on {
        return if s.folder { format!("ปิดอยู่ ฐานข้อมูลและผู้ใช้ยังอยู่ครบ กด เปิดใช้ เพื่อให้โปรแกรมเข้าใช้ได้{ver}") } else { format!("ยังไม่ได้เปิดใช้ กด เปิดใช้ แล้วตั้งผู้ใช้แรก{ver}") };
    }
    if !s.answers {
        return format!("เปิดแล้ว แต่ยังไม่ตอบที่ {ADDR} (กำลังเริ่ม หรือดูบันทึกใน Phai Logs){ver}");
    }
    let users = if s.users.is_empty() { "ยังไม่มีผู้ใช้".to_string() } else { format!("ผู้ใช้ {} คน", s.users.len()) };
    if s.office {
        // --require-tls: this machine's programs without TLS come by the socket
        return format!("ทำงานอยู่ · โปรแกรมบนเครื่องนี้ใช้ {SOCKET} · {users}{ver}");
    }
    format!("ทำงานอยู่ · ใช้ได้จากเครื่องนี้ที่ {ADDR} และ {SOCKET} · {users}{ver}")
}

/// A user name phai-sql and MySQL's clients take without quoting: 1 to 32 of a-z A-Z 0-9 _ . -,
/// a letter first. Err: why, in Thai.
pub fn name_ok(name: &str) -> Result<(), String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("ใส่ชื่อผู้ใช้ก่อน เช่น erp".into());
    }
    if n.len() > 32 || !n.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) || !n.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
        return Err(format!("ชื่อ {n} ใช้ไม่ได้: ใช้ a-z 0-9 _ . - ขึ้นต้นด้วยตัวอักษร ไม่เกิน 32 ตัว"));
    }
    Ok(())
}

/// A password typed twice: 8 to 128 characters, the same both times.
pub fn password_ok(p: &str, again: &str) -> Result<(), String> {
    let n = p.chars().count();
    if n < 8 {
        return Err("รหัสผ่านต้องยาวอย่างน้อย 8 ตัว".into());
    }
    if n > 128 {
        return Err("รหัสผ่านยาวเกิน 128 ตัว".into());
    }
    if p != again {
        return Err("รหัสผ่านสองช่องไม่ตรงกัน".into());
    }
    Ok(())
}

impl Seen {
    #[cfg(unix)]
    pub fn read(counts: &mut Counts) -> Seen {
        let dir = std::path::Path::new(DIR);
        let folder = dir.is_dir();
        let entries: Vec<(String, u64, Option<SystemTime>)> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .take(100_000)
                    .filter_map(|e| {
                        let m = e.metadata().ok().filter(|m| m.is_file())?;
                        Some((e.file_name().to_string_lossy().into_owned(), m.len(), m.modified().ok()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (dbs, more) = databases(&entries, counts, |file| phai_sql::Database::open(dir.join(file)).ok().map(|d| d.tables().iter().filter(|t| made_by_people(&t.name)).count()));
        let (users, users_error) = match read_users(&dir.join(USERS_FILE)) {
            Ok(u) => (u, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        let on = std::fs::symlink_metadata(ON).is_ok();
        let answers = on && ADDR.parse().ok().is_some_and(|a| std::net::TcpStream::connect_timeout(&a, Duration::from_millis(200)).is_ok());
        let office = office_in(&std::fs::read_to_string(CONF).unwrap_or_default());
        let name = std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty()).unwrap_or_else(|| "phai".into());
        Seen { on, answers, folder, dbs, more, users, users_error, version: String::new(), office, name }
    }

    /// An office's Server as an example (a picture of the window on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        let t = |s: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
        Seen {
            on: true,
            answers: true,
            folder: true,
            dbs: vec![
                Db { name: "erp".into(), bytes: 25_800_000, changed: t(1_796_820_000), tables: Some(87) },
                Db { name: "hr".into(), bytes: 1_300_000, changed: t(1_796_700_000), tables: Some(12) },
                Db { name: "old_stock".into(), bytes: 4096, changed: t(1_790_000_000), tables: None },
            ],
            more: 0,
            users: vec![User::new("admin", "owner", "localhost"), User::new("erp", "owner", "%"), User::new("helper", "ai", "localhost")],
            users_error: None,
            version: "PhaiSQL 0.1.0".into(),
            office: true,
            name: "office-srv".into(),
        }
    }
}

/// A table people made, not one phai-sql keeps for itself (`sqlite_sequence` for AUTO_INCREMENT,
/// `_phai_settings`), so the count is what SHOW TABLES lists.
pub fn made_by_people(table: &str) -> bool {
    !table.to_ascii_lowercase().starts_with("sqlite_") && !table.starts_with("_phai")
}

/// The users in `_users.phdb`, by name (none when the file is not there yet).
pub fn read_users(path: &std::path::Path) -> Result<Vec<User>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let db = phai_sql::Database::open(path).map_err(|e| e.to_string())?;
    let has = |col: &str| db.table("users").is_some_and(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(col)));
    // a file from before roles: owners; from before hosts: anywhere (phai-sql's own reading of them)
    let sql = format!("SELECT name, {}, {} FROM users ORDER BY name", if has("role") { "role" } else { "'owner'" }, if has("host") { "host" } else { "'%'" });
    let r = db.query(&sql, &[]).map_err(|e| e.to_string())?;
    Ok(r.rows
        .into_iter()
        .take(10_000)
        .filter_map(|row| match (row.first(), row.get(1), row.get(2)) {
            (Some(phai_sql::Value::Text(n)), Some(phai_sql::Value::Text(r)), h) => {
                let host = if matches!(h, Some(phai_sql::Value::Text(h)) if h == "localhost") { "localhost" } else { "%" };
                Some(User::new(n, r, host))
            }
            _ => None,
        })
        .collect())
}

/// The version phai-sql-server says, once (its first line's first words).
#[cfg(unix)]
fn version() -> String {
    std::process::Command::new("/usr/local/bin/phai-sql-server")
        .arg("--version")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).split(" (").next().unwrap_or("").replace(" Server", "").trim().to_string())
        .unwrap_or_default()
}

/// The users' file (and the journal phai-sql keeps beside it) given to the user phai-sql: the
/// window writes it as root, the server must still write it.
#[cfg(unix)]
fn give_back(dir: &std::path::Path) -> Result<(), String> {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let ids = passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.first() == Some(&"phai-sql") && f.len() > 3).then(|| (f[2].parse::<u32>().ok(), f[3].parse::<u32>().ok()))
    });
    let Some((Some(uid), Some(gid))) = ids else { return Err("ไม่มีผู้ใช้ phai-sql ในเครื่อง (เปิดใช้ก่อน)".into()) };
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        if e.file_name().to_string_lossy().starts_with(USERS_FILE) {
            std::os::unix::fs::chown(e.path(), Some(uid), Some(gid)).map_err(|err| format!("{}: {err}", e.path().display()))?;
        }
    }
    Ok(())
}

/// Where `name` may log in from, and its role when given, set in the users' file: phai-sql's own
/// `set_host` (crate-private in phai-sql, so its two statements are lifted here, the same SQL on
/// phai-sql's own engine), then the file given back to phai-sql.
#[cfg(unix)]
fn set_host_role(name: &str, host: &str, role: Option<&str>) -> Result<(), String> {
    let dir = std::path::Path::new(DIR);
    host_role_in(dir, name, host, role)?;
    give_back(dir)
}

/// The two statements of phai-sql's `set_host` (and its role's) on the users' file in `dir`.
pub fn host_role_in(dir: &std::path::Path, name: &str, host: &str, role: Option<&str>) -> Result<(), String> {
    let d = phai_sql::Database::open_writable(dir.join(USERS_FILE)).map_err(|e| e.to_string())?;
    if !d.table("users").is_some_and(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case("host"))) {
        d.execute("ALTER TABLE users ADD COLUMN host TEXT NOT NULL DEFAULT '%'", &[]).map_err(|e| e.to_string())?;
    }
    let text = |t: &str| phai_sql::Value::Text(t.to_string());
    d.execute("UPDATE users SET host = ?1 WHERE name = ?2", &[text(host), text(name)]).map_err(|e| e.to_string())?;
    if let Some(r) = role {
        d.execute("UPDATE users SET role = ?1 WHERE name = ?2", &[text(r), text(name)]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_host_role(_: &str, _: &str, _: Option<&str>) -> Result<(), String> {
    Ok(())
}

pub struct Sql {
    live: Live,
    pub seen: Seen,
    real: bool,
    counts: Counts,
    looked: Instant,
    job: Option<std::sync::mpsc::Receiver<String>>,
    /// ปิดใช้ was pressed once.
    confirm: bool,
    /// The office switch was pressed once while some users may come in from anywhere.
    confirm_office: bool,
}

impl Sql {
    pub fn new(seen: Seen, real: bool) -> Sql {
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::sql_ui::sheet();
        live.set_items("role", ROLES.iter().map(|r| r.1.to_string()).collect());
        live.choose("role", Some(0));
        live.set_items("from", FROM.iter().map(|f| f.1.to_string()).collect());
        live.choose("from", Some(0));
        let mut s = Sql { live, seen, real, counts: Counts::new(), looked: Instant::now(), job: None, confirm: false, confirm_office: false };
        #[cfg(unix)]
        if real {
            s.seen.version = version();
        }
        s.show(true);
        s
    }

    fn text(&self, id: &str) -> String {
        self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default()
    }

    fn set_box(&mut self, id: &str, t: &str) {
        self.live.edits.insert(id.into(), phai_surface::edit::Edit::new(t));
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    /// The passwords never stay in the boxes longer than they must.
    fn forget_passwords(&mut self) {
        self.set_box("pass", "");
        self.set_box("again", "");
    }

    fn show(&mut self, boxes: bool) {
        self.live.set_text("state", state_words(&self.seen));
        self.live.set_text("toggle", if self.confirm { "ยืนยันปิด" } else if self.seen.on { "ปิดใช้" } else { "เปิดใช้" });
        let chosen_db = self.live.chosen("dbs").map(|r| r.id.clone());
        let mut dbs = List::new(db_rows(&self.seen.dbs, self.seen.more));
        dbs.chosen = chosen_db.and_then(|id| dbs.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("dbs".into(), dbs);
        let chosen_user = self.live.chosen("users").map(|r| r.id.clone());
        let mut users = List::new(user_rows(&self.seen.users));
        users.chosen = chosen_user.and_then(|id| users.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("users".into(), users);
        if let Some(e) = &self.seen.users_error {
            self.say(format!("อ่านไฟล์ผู้ใช้ไม่ได้: {e}"));
        }
        if boxes {
            self.set_box("user", "");
            self.live.choose("role", Some(0));
            // a new user: this machine only, until the owner says otherwise
            self.live.choose("from", Some(0));
            self.forget_passwords();
        }
        if self.seen.office {
            self.live.checked.insert("office".into());
        } else {
            self.live.checked.remove("office");
        }
        self.live.set_text("reach", reach_words(&self.seen));
        self.live.off.clear();
        if !self.seen.folder {
            for id in ["user", "role", "from", "pass", "again", "save", "new"] {
                self.live.off.insert(id.into());
            }
        }
        if !self.seen.on {
            self.live.off.insert("office".into());
        }
    }

    fn read_again(&mut self) {
        #[cfg(unix)]
        if self.real {
            let version = std::mem::take(&mut self.seen.version);
            self.seen = Seen::read(&mut self.counts);
            self.seen.version = version;
        }
        self.show(false);
    }
}

impl SqlEvents for Sql {
    fn toggle(&mut self, _sender: &Control) {
        if self.job.is_some() {
            self.say("กำลังทำอยู่ รอสักครู่");
            return;
        }
        let on = !self.seen.on;
        if !on && !self.confirm {
            self.confirm = true;
            self.say("กด ยืนยันปิด: โปรแกรมที่ใช้ฐานข้อมูลจะเข้าไม่ได้ ข้อมูลยังอยู่ครบ");
            self.show(false);
            return;
        }
        self.confirm = false;
        self.say(if on { "กำลังเปิดใช้…" } else { "กำลังปิดใช้…" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let _ = tx.send(if real { turn(on) } else { String::new() });
        });
        if !real {
            self.seen.on = on;
            self.seen.answers = on;
            self.seen.folder = true;
        }
        self.show(false);
    }

    /// The office's machines let in or kept out, through phaid; letting them in while some users
    /// may come in from anywhere asks again, naming them.
    fn office(&mut self, _sender: &Control) {
        if self.job.is_some() {
            self.say("กำลังทำอยู่ รอสักครู่");
            return self.show(false);
        }
        if !self.seen.on {
            self.say("กด เปิดใช้ ก่อน");
            return self.show(false);
        }
        let want = !self.seen.office;
        let anywhere: Vec<String> = from_anywhere(&self.seen.users).into_iter().map(String::from).collect();
        if want && !anywhere.is_empty() && !self.confirm_office {
            self.confirm_office = true;
            let names = if anywhere.len() > 5 { format!("{} และอีก {} คน", anywhere[..5].join(", "), anywhere.len() - 5) } else { anywhere.join(", ") };
            self.say(format!("{names} จะเข้าจากเครื่องในออฟฟิศได้ กดอีกครั้งเพื่อยืนยัน"));
            return self.show(false);
        }
        self.confirm_office = false;
        self.say(if want { "กำลังเปิดให้เครื่องในออฟฟิศเข้า…" } else { "กำลังปิดไม่ให้เครื่องในออฟฟิศเข้า…" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let _ = tx.send(if real { turn_office(want) } else { String::new() });
        });
        if !real {
            self.seen.office = want;
        }
        self.show(false);
    }

    fn new_user(&mut self, _sender: &Control) {
        if let Some(l) = self.live.lists.get_mut("users") {
            l.chosen = None;
        }
        self.show(true);
        self.live.focus = Some("user".into());
        self.say(if self.seen.users.is_empty() { "ตั้งผู้ใช้แรกเป็นเจ้าของ แล้วกด บันทึก" } else { "ใส่ชื่อ บทบาท และรหัสผ่านสองครั้ง แล้วกด บันทึก" });
    }

    fn save(&mut self, _sender: &Control) {
        if !self.seen.folder {
            return self.say("กด เปิดใช้ ก่อน แล้วค่อยตั้งผู้ใช้");
        }
        let name = self.text("user").trim().to_string();
        if let Err(why) = name_ok(&name) {
            return self.say(why);
        }
        let (pass, again) = (self.text("pass"), self.text("again"));
        let role = ROLES[self.live.chosen_index("role").unwrap_or(0).min(ROLES.len() - 1)].0;
        let host = FROM[self.live.chosen_index("from").unwrap_or(0).min(FROM.len() - 1)].0;
        let had = self.seen.users.iter().any(|u| u.name == name);
        // a user there already, no password typed: its role and where it logs in from only
        let keep_password = had && pass.is_empty() && again.is_empty();
        if !keep_password {
            if let Err(why) = password_ok(&pass, &again) {
                self.forget_passwords();
                return self.say(why);
            }
        }
        let r = if !self.real {
            Ok(())
        } else if keep_password {
            set_host_role(&name, host, Some(role))
        } else {
            set_user(&name, &pass, role).and_then(|_| set_host_role(&name, host, None).map_err(|e| format!("ตั้งรหัสผ่านแล้ว แต่ตั้ง เข้าจาก ไม่ได้: {e}")))
        };
        self.forget_passwords();
        if let Err(why) = r {
            self.read_again();
            return self.say(format!("ตั้งผู้ใช้ไม่ได้: {why}"));
        }
        if !self.real {
            self.seen.users.retain(|u| u.name != name);
            self.seen.users.push(User::new(&name, role, host));
            self.seen.users.sort_by(|a, b| a.name.cmp(&b.name));
        }
        self.read_again();
        if let Some(i) = self.live.lists.get("users").and_then(|l| l.rows.iter().position(|r| r.id == name)) {
            if let Some(l) = self.live.lists.get_mut("users") {
                l.chosen = Some(i);
            }
        }
        let words = ROLES.iter().find(|r| r.0 == role).map(|r| r.1.split(':').next().unwrap_or("")).unwrap_or("");
        let from = from_words(host);
        self.say(if keep_password {
            format!("เปลี่ยน {name} ({words}) {from} แล้ว รหัสผ่านเดิม")
        } else if had {
            format!("ตั้งรหัสผ่านใหม่ของ {name} ({words}) แล้ว {from}")
        } else {
            format!("เพิ่ม {name} ({words}) แล้ว {from}")
        });
    }
}

/// phai-sql's own way of adding a user, then the file given back to phai-sql.
#[cfg(unix)]
fn set_user(name: &str, pass: &str, role: &str) -> Result<(), String> {
    let dir = std::path::Path::new(DIR);
    phai_sql::server::set_user(dir, name, pass, phai_sql::server::UserRole::parse(role)).map_err(|e| e.to_string())?;
    give_back(dir)
}

#[cfg(not(unix))]
fn set_user(_: &str, _: &str, _: &str) -> Result<(), String> {
    Ok(())
}

/// phaid turns the role on or off (as จัดการเซิร์ฟเวอร์ does): its answer in Thai.
#[cfg(unix)]
fn turn(on: bool) -> String {
    let cmd = if on { "service-on" } else { "service-off" };
    match phai_ipc::call_with(cmd, vec![("name".into(), phai_json::Value::from("sql"))], Some(Duration::from_secs(30))) {
        Ok(_) if on => "เปิดใช้แล้ว ตั้งผู้ใช้ให้โปรแกรมที่จะใช้ฐานข้อมูลข้างล่าง".into(),
        Ok(_) => "ปิดใช้แล้ว ฐานข้อมูลและผู้ใช้ยังอยู่ครบ".into(),
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn(_: bool) -> String {
    String::new()
}

/// phaid lets the office's machines in or keeps them out (`service-on name=sql office=...`: the
/// service file, the certificate, the firewall, the server started again): its answer in Thai.
#[cfg(unix)]
fn turn_office(office: bool) -> String {
    let args = vec![("name".into(), phai_json::Value::from("sql")), ("office".into(), phai_json::Value::from(office))];
    match phai_ipc::call_with("service-on", args, Some(Duration::from_secs(60))) {
        Ok(_) if office => "เครื่องในออฟฟิศเข้าได้แล้ว ผ่าน TLS เท่านั้น".into(),
        Ok(_) => "เครื่องในออฟฟิศเข้าไม่ได้แล้ว เหลือเฉพาะเครื่องนี้".into(),
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn_office(_: bool) -> String {
    String::new()
}

impl Program for Sql {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        if c.id != "toggle" {
            self.confirm = false;
        }
        if c.id != "office" {
            self.confirm_office = false;
        }
        clicked(self, c);
    }

    /// A user chosen: its name, role and where it logs in from in the boxes, to change them or give
    /// it a new password.
    fn chose(&mut self, id: &str, _index: usize) {
        if id != "users" {
            return;
        }
        let Some(u) = self.live.chosen("users").and_then(|r| self.seen.users.iter().find(|u| u.name == r.id)).cloned() else { return };
        self.set_box("user", &u.name);
        self.live.choose("role", Some(ROLES.iter().position(|r| r.0 == u.role).unwrap_or(2)));
        self.live.choose("from", Some(FROM.iter().position(|f| f.0 == u.host).unwrap_or(1)));
        self.forget_passwords();
        self.live.focus = Some("pass".into());
        // short: the line beside the buttons is 350 wide
        self.say(format!("แก้ {} แล้วกด บันทึก รหัสผ่านเว้นว่างได้", u.name));
    }

    /// Enter in a password box saves.
    fn key(&mut self, k: phai_app::Key) {
        if k == phai_app::Key::Enter && matches!(self.live.focus.as_deref(), Some("pass") | Some("again")) {
            if let Some(c) = FORM.get("save") {
                SqlEvents::save(self, c);
            }
        }
    }

    fn tick(&mut self) -> bool {
        let mut again = false;
        if let Some(rx) = &self.job {
            if let Ok(words) = rx.try_recv() {
                self.job = None;
                self.read_again();
                if !words.is_empty() {
                    self.say(words);
                }
                again = true;
            }
        }
        if self.real && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            let before = (self.seen.on, self.seen.answers, self.seen.folder, self.seen.dbs.clone(), self.seen.users.clone());
            self.read_again();
            again |= before != (self.seen.on, self.seen.answers, self.seen.folder, self.seen.dbs.clone(), self.seen.users.clone());
        }
        again
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Sql {
        Sql::new(Seen::example(), false)
    }

    #[test]
    fn the_databases_and_users() {
        let w = example();
        let dbs = &w.live.lists["dbs"].rows;
        assert_eq!(dbs.iter().map(|r| r.words.as_str()).collect::<Vec<_>>(), ["erp", "hr", "old_stock"]);
        assert_eq!(dbs[0].more, "87 ตาราง · 24.6 MB · แก้ล่าสุด 2026-12-09 19:40");
        assert!(dbs[2].more.starts_with("อ่านไม่ได้"));
        let users = &w.live.lists["users"].rows;
        assert_eq!(users.iter().map(|r| r.words.as_str()).collect::<Vec<_>>(), ["admin", "erp", "helper"]);
        assert_eq!(users[2].more, "AI: อ่านเฉพาะตารางที่ให้สิทธิ์ · เข้าจากเครื่องนี้เท่านั้น");
        assert_eq!(users[1].more, "เจ้าของ: อ่านและแก้ได้ทุกอย่าง · เข้าจากเครื่องในออฟฟิศได้ด้วย");
        assert_eq!(w.live.text["state"], "ทำงานอยู่ · โปรแกรมบนเครื่องนี้ใช้ /run/phai-sql/phai-sql.sock · ผู้ใช้ 3 คน · PhaiSQL 0.1.0");
        assert_eq!(w.live.text["reach"], "เครื่องในออฟฟิศต่อที่ office-srv:3306 ด้วย TLS · ใบรับรองของเครื่องนี้ http://office-srv/phai/phai-ca.crt");
        assert!(w.live.checked.contains("office"));
    }

    #[test]
    fn the_state_line() {
        let mut s = Seen::default();
        assert!(state_words(&s).starts_with("ยังไม่ได้เปิดใช้"));
        s.folder = true;
        assert!(state_words(&s).starts_with("ปิดอยู่ ฐานข้อมูลและผู้ใช้ยังอยู่ครบ"));
        s.on = true;
        assert!(state_words(&s).starts_with("เปิดแล้ว แต่ยังไม่ตอบ"));
        s.answers = true;
        assert!(state_words(&s).contains("ยังไม่มีผู้ใช้") && state_words(&s).contains("127.0.0.1:3306"));
        assert!(reach_words(&s).starts_with("เครื่องอื่นในออฟฟิศเข้าไม่ได้"));
        s.office = true;
        assert!(!state_words(&s).contains("127.0.0.1:3306"), "TLS is required on TCP then: the socket for this machine");
        s.on = false;
        assert_eq!(reach_words(&s), "");
    }

    #[test]
    fn the_switch_file() {
        assert!(!office_in("") && !office_in("office = no") && !office_in("# office = yes"));
        assert!(office_in("# the database role\noffice = yes\n") && office_in("office=on"));
    }

    /// Letting the office in asks again while some users may come in from anywhere, naming them;
    /// keeping it out does not ask; off while the role is off.
    #[test]
    fn the_office_switch() {
        let mut s = Seen::example();
        s.office = false;
        let mut w = Sql::new(s, false);
        assert!(!w.live.checked.contains("office") && !w.live.off.contains("office"));
        let c = FORM.get("office").unwrap();
        w.clicked(c);
        assert_eq!(w.live.text["said"], "erp จะเข้าจากเครื่องในออฟฟิศได้ กดอีกครั้งเพื่อยืนยัน");
        assert!(!w.seen.office);
        // another click in between: asked again from the start
        w.clicked(FORM.get("new").unwrap());
        w.clicked(c);
        assert!(!w.seen.office);
        w.clicked(c);
        assert!(w.seen.office && w.live.checked.contains("office"));
        w.job = None;
        w.clicked(c);
        assert!(!w.seen.office, "kept out at once");
        // nobody from anywhere: no question
        let mut s = Seen::example();
        s.office = false;
        s.users.iter_mut().for_each(|u| u.host = "localhost".into());
        let mut w = Sql::new(s, false);
        w.clicked(FORM.get("office").unwrap());
        assert!(w.seen.office);
        let mut s = Seen::example();
        s.on = false;
        assert!(Sql::new(s, false).live.off.contains("office"));
    }

    /// Only databases are listed: not the users' file, phai-sql's temporary files or others; at most
    /// 500, the rest counted; a file's tables counted again only when it changed.
    #[test]
    fn databases_from_the_folder() {
        let t = |s: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
        let mut e: Vec<(String, u64, Option<SystemTime>)> = vec![("erp.phdb".into(), 100, t(1)), ("_users.phdb".into(), 9, t(1)), ("12-alter-x.phdb".into(), 9, t(1)), ("notes.txt".into(), 9, t(1)), (".phdb".into(), 1, t(1)), ("a.phdb".into(), 5, t(1))];
        let opened = std::cell::Cell::new(0);
        let count = |_: &str| {
            opened.set(opened.get() + 1);
            Some(3)
        };
        let mut counts = Counts::new();
        let (dbs, more) = databases(&e, &mut counts, count);
        assert_eq!((dbs.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), more), (vec!["a", "erp"], 0));
        assert_eq!(opened.get(), 2);
        // nothing changed: nothing opened again
        databases(&e, &mut counts, count);
        assert_eq!(opened.get(), 2);
        // erp grew: only it again
        e[0].1 = 200;
        databases(&e, &mut counts, count);
        assert_eq!(opened.get(), 3);
        // thousands
        let many: Vec<_> = (0..1200).map(|i| (format!("db{i:04}.phdb"), 1, t(1))).collect();
        let mut counts = Counts::new();
        let (dbs, more) = databases(&many, &mut counts, |_| Some(0));
        assert_eq!((dbs.len(), more, counts.len()), (500, 700, 500));
        assert_eq!(db_rows(&dbs, more).last().unwrap().words, "และอีก 700 ฐานข้อมูล");
    }

    #[test]
    fn only_the_tables_people_made() {
        assert!(made_by_people("goods") && made_by_people("phai_notes"));
        assert!(!made_by_people("sqlite_sequence") && !made_by_people("SQLITE_STAT1") && !made_by_people("_phai_settings"));
    }

    #[test]
    fn names_and_passwords() {
        assert!(name_ok("erp").is_ok() && name_ok("erp_app.2-x").is_ok());
        assert!(name_ok("").unwrap_err().contains("ใส่ชื่อ"));
        for bad in ["2erp", "ผู้ใช้", "a b", "x'; DROP", &"a".repeat(33)] {
            assert!(name_ok(bad).is_err(), "{bad}");
        }
        assert!(password_ok("1234567", "1234567").unwrap_err().contains("8 ตัว"));
        assert!(password_ok("12345678", "12345679").unwrap_err().contains("ไม่ตรงกัน"));
        assert!(password_ok("รหัสผ่านไทยยาว", "รหัสผ่านไทยยาว").is_ok());
        assert!(password_ok(&"x".repeat(129), &"x".repeat(129)).is_err());
    }

    /// A user added and one given a new password from the boxes; the passwords never stay.
    #[test]
    fn a_user_from_the_boxes() {
        let mut w = example();
        WebLike::new_user(&mut w);
        w.set_box("user", "shop");
        w.live.choose("role", Some(2));
        w.set_box("pass", "short");
        w.set_box("again", "short");
        SqlEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.live.text["said"].contains("8 ตัว"));
        assert_eq!((w.text("pass"), w.text("again")), (String::new(), String::new()), "emptied after a refusal too");
        w.set_box("pass", "a-long-secret");
        w.set_box("again", "a-long-secret");
        SqlEvents::save(&mut w, FORM.get("save").unwrap());
        assert_eq!(w.live.text["said"], "เพิ่ม shop (ผู้อ่าน) แล้ว เข้าจากเครื่องนี้เท่านั้น");
        assert!(w.seen.users.contains(&User::new("shop", "guest", "localhost")), "a new user: this machine only");
        assert_eq!(w.text("pass"), "");
        // chosen: its name and role in the boxes, a new password asked for
        let i = w.live.lists["users"].rows.iter().position(|r| r.id == "erp").unwrap();
        w.live.lists.get_mut("users").unwrap().chosen = Some(i);
        w.chose("users", i);
        assert_eq!((w.text("user"), w.live.chosen_index("role"), w.live.chosen_index("from")), ("erp".to_string(), Some(0), Some(1)));
        w.set_box("pass", "another-secret");
        w.set_box("again", "another-secret");
        SqlEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.live.text["said"].starts_with("ตั้งรหัสผ่านใหม่ของ erp"), "{}", w.live.text["said"]);
        // no password typed: its role and where it logs in from only
        w.live.choose("from", Some(0));
        w.live.choose("role", Some(1));
        SqlEvents::save(&mut w, FORM.get("save").unwrap());
        assert_eq!(w.live.text["said"], "เปลี่ยน erp (AI) เข้าจากเครื่องนี้เท่านั้น แล้ว รหัสผ่านเดิม");
        assert!(w.seen.users.contains(&User::new("erp", "ai", "localhost")));
        // a new user still needs one
        w.set_box("user", "nopass");
        SqlEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.live.text["said"].contains("8 ตัว"));
    }

    /// Never on: the boxes are off and saving says to turn it on first.
    #[test]
    fn never_on() {
        let mut w = Sql::new(Seen::default(), false);
        assert!(w.live.off.contains("save") && w.live.off.contains("pass"));
        assert_eq!(w.live.text["toggle"], "เปิดใช้");
        SqlEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.live.text["said"].contains("เปิดใช้ ก่อน"));
        SqlEvents::toggle(&mut w, FORM.get("toggle").unwrap());
        assert!(w.seen.folder && !w.live.off.contains("save"));
    }

    /// The users' file read with phai-sql's own reader, written by phai-sql's own set_user.
    #[test]
    fn users_read_from_phai_sqls_file() {
        let dir = std::env::temp_dir().join(format!("phai-roles-sql-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_users(&dir.join(USERS_FILE)), Ok(vec![]));
        phai_sql::server::set_user(&dir, "erp", "a-long-secret", Some(phai_sql::server::UserRole::Owner)).unwrap();
        phai_sql::server::set_user(&dir, "bot", "a-long-secret", phai_sql::server::UserRole::parse("ai")).unwrap();
        // made before hosts were kept: anywhere, as phai-sql reads it
        assert_eq!(read_users(&dir.join(USERS_FILE)).unwrap(), vec![User::new("bot", "ai", "%"), User::new("erp", "owner", "%")]);
        host_role_in(&dir, "erp", "localhost", None).unwrap();
        host_role_in(&dir, "bot", "%", Some("guest")).unwrap();
        assert_eq!(read_users(&dir.join(USERS_FILE)).unwrap(), vec![User::new("bot", "guest", "%"), User::new("erp", "owner", "localhost")]);
        // a new password keeps the host
        phai_sql::server::set_user(&dir, "erp", "another-secret", None).unwrap();
        assert_eq!(read_users(&dir.join(USERS_FILE)).unwrap()[1], User::new("erp", "owner", "localhost"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// new_user without a control (the tests' shorthand).
    trait WebLike {
        fn new_user(&mut self);
    }
    impl WebLike for Sql {
        fn new_user(&mut self) {
            SqlEvents::new_user(self, FORM.get("new").unwrap());
        }
    }
}
