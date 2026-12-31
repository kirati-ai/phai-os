//! Ssh: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in ssh_ui.rs, which Phai Studio writes from ssh.phf.
//!
//! Phai SSH (รีโมทคำสั่งไผ่), who may come into this machine by SSH and how: every account that may
//! log in (root and the people's accounts with a shell) with the ways open to it, decided by
//! phai-ssh's own rules (`phai_ssh::auth`: Policy::methods, Policy::allowed) on the same files it
//! reads, so the window says what phai-ssh will do; passwords on or off (PasswordAuthentication)
//! and how root may log in (PermitRootLogin). phai-ssh reads sshd_config at each connection, so a
//! change holds from the next one, with nothing restarted.
//!
//! What it bears:
//! - No sshd_config: OpenSSH's defaults (phai-ssh's too) shown; the first change writes the file.
//! - The rest of the file kept: comments, other settings, every `Match` block (phaid writes
//!   ฐานข้อมูลไผ่'s there); a setting changed in its first line before the first `Match` (the
//!   first value wins), or added just before the first `Match`; `Key=value` read too.
//! - A change after which nobody could log in by SSH (passwords off and no key anywhere; root
//!   barred when only root can come in): refused, the box put back, why said.
//! - A locked or empty password, an account with no shell, AllowUsers/DenyUsers/groups: each
//!   row says so, as phai-ssh decides.
//! - Thousands of accounts: one pass over each file; the list scrolls. Files read again every 2 s.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::ssh_ui::{clicked, SshEvents, FORM};
use phai_ssh::auth::{self, Policy, RootLogin, User};
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::Program;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const LOOK_EVERY: Duration = Duration::from_secs(2);
pub const CONFIG: &str = "/etc/ssh/sshd_config";
pub const ROOT: [&str; 3] = ["ห้ามเข้า", "เข้าด้วยกุญแจเท่านั้น", "เข้าด้วยรหัสผ่านได้ด้วย"];

/// What the window knows: the files phai-ssh reads, and each account's number of keys.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub config: String,
    pub passwd: String,
    pub group: String,
    pub shadow: String,
    pub keys: HashMap<String, usize>,
    /// phai-ssh is turned on (linked in a runlevel; port 22 is open only then): off, nobody comes in at all.
    pub on: bool,
}

/// Is phai-ssh linked in a runlevel under `root` (/etc/runlevels), as phai-fw asks before it opens port 22?
#[cfg_attr(not(unix), allow(dead_code))]
fn turned_on(root: &std::path::Path) -> bool {
    std::fs::read_dir(root).is_ok_and(|d| d.flatten().any(|l| l.path().join("phai-ssh").symlink_metadata().is_ok()))
}

/// The keys in an authorized_keys file that phai-ssh takes (lines with options it skips).
pub fn count_keys(text: &str) -> usize {
    text.lines().map(str::trim).filter(|l| ["ssh-", "ecdsa-", "sk-"].iter().any(|p| l.starts_with(p))).count()
}

/// Whether an account is one people log in with: root, or a person's (uid 1000 up) with a shell.
fn login_account(u: &User) -> bool {
    let shell_ok = !u.shell.is_empty() && !u.shell.ends_with("nologin") && !u.shell.ends_with("false");
    (u.uid == 0 || (1000..65534).contains(&u.uid)) && shell_ok
}

fn accounts(passwd: &str) -> Vec<User> {
    passwd.lines().take(100_000).filter_map(|l| l.split(':').next().and_then(|n| auth::find_user(l, n))).filter(login_account).collect()
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let r = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let (config, passwd, group, shadow) = (r(CONFIG), r("/etc/passwd"), r("/etc/group"), r("/etc/shadow"));
        let policy = auth::policy(&config);
        let keys = accounts(&passwd)
            .into_iter()
            .map(|u| {
                let file = if policy.authorized_keys.starts_with('/') { policy.authorized_keys.clone() } else { format!("{}/{}", u.home.trim_end_matches('/'), policy.authorized_keys) };
                (u.name, count_keys(&r(&file)))
            })
            .collect();
        Seen { config, passwd, group, shadow, keys, on: turned_on(std::path::Path::new("/etc/runlevels")) }
    }

    /// root with a key, two people (one with a key), a service account; passwords on (a picture on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        Seen {
            config: "# Phai Server\nPermitRootLogin prohibit-password\nPasswordAuthentication yes\n\nMatch Group phai-sql-ssh\n    AllowTcpForwarding local\n    PermitOpen 127.0.0.1:3306 localhost:3306\n".into(),
            passwd: "root:x:0:0:root:/root:/bin/sh\nphai-ntp:x:101:101::/var/empty:/sbin/nologin\nsomchai:x:1000:1000:สมชาย:/home/somchai:/bin/sh\nmalee:x:1001:1001:มาลี:/home/malee:/bin/sh\n".into(),
            group: "root:x:0:\nsomchai:x:1000:\nmalee:x:1001:\nwheel:x:10:somchai\n".into(),
            shadow: "root:*:20000:0:::::\nsomchai:$6$s$h:20000:0:99999:7:::\nmalee:$6$s$h:20000:0:99999:7:::\n".into(),
            keys: HashMap::from([("root".into(), 1), ("somchai".into(), 2), ("malee".into(), 0)]),
            on: true,
        }
    }

    pub fn policy(&self) -> Policy {
        auth::policy(&self.config)
    }
}

/// The ways one account can come in today: Err with why not, in Thai.
fn ways(s: &Seen, p: &Policy, u: &User) -> Result<Vec<String>, String> {
    let groups = auth::groups_of(&s.group, u);
    if !p.allowed(u, &groups, "") {
        return Err("ห้ามเข้า (ตามรายชื่อที่อนุญาตในไฟล์ตั้งค่า)".into());
    }
    if u.uid == 0 && p.root == RootLogin::No {
        return Err("ห้ามผู้ดูแลเข้า".into());
    }
    let methods = p.methods(u);
    let keys = s.keys.get(&u.name).copied().unwrap_or(0);
    let mut w = Vec::new();
    if methods.contains(&"publickey") && keys > 0 {
        w.push(format!("กุญแจ {keys} อัน"));
    }
    let hash = auth::shadow_hash(&s.shadow, &u.name).unwrap_or_default();
    if methods.contains(&"password") && !auth::locked(&hash) && !hash.is_empty() {
        w.push("รหัสผ่าน".into());
    }
    if w.is_empty() {
        let why = if keys == 0 { "ยังไม่มีกุญแจ" } else { "ปิดการใช้กุญแจ" };
        return Err(format!("ยังเข้าไม่ได้: {why} และใช้รหัสผ่านไม่ได้"));
    }
    Ok(w)
}

/// The rows: each account, the ways it can come in or why not.
pub fn rows(s: &Seen) -> Vec<Row> {
    let p = s.policy();
    accounts(&s.passwd)
        .iter()
        .map(|u| {
            let title = if u.uid == 0 { "root · ผู้ดูแลเครื่อง".to_string() } else { u.name.clone() };
            let (more, icon) = match ways(s, &p, u) {
                Ok(w) if !s.on => (format!("จะเข้าได้ด้วย{} เมื่อเปิด SSH", w.join(" หรือ")), "lock"),
                Ok(w) => (format!("เข้าได้ด้วย{}", w.join(" หรือ")), "key"),
                Err(e) => (e, "lock"),
            };
            Row::new(u.name.clone(), title).more(more).icon(icon)
        })
        .collect()
}

/// How many accounts can come in.
pub fn can_come_in(s: &Seen) -> usize {
    let p = s.policy();
    accounts(&s.passwd).iter().filter(|u| ways(s, &p, u).is_ok()).count()
}

pub fn state_words(s: &Seen) -> String {
    if !s.on {
        return "SSH ปิดอยู่ ยังไม่มีใครเข้าได้ · เปิดได้ในตั้งค่าไผ่ หัวข้อ SSH".into();
    }
    let p = s.policy();
    let n = can_come_in(s);
    let how = if p.password { "ใช้รหัสผ่านหรือกุญแจ" } else { "ใช้กุญแจเท่านั้น" };
    if n == 0 {
        format!("ยังไม่มีบัญชีไหนเข้าด้วย SSH ได้ · {how}")
    } else {
        format!("เข้าได้ {n} บัญชี · {how}")
    }
}

/// `text` with `key` set to `value`: its first line before the first `Match` replaced, or a
/// line added just before the first `Match` (at the end when there is none). Every other line kept.
pub fn set_key(text: &str, key: &str, value: &str) -> String {
    let key_of = |l: &str| -> Option<String> {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            return None;
        }
        let end = l.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(l.len());
        Some(l[..end].to_ascii_lowercase())
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let first_match = lines.iter().position(|l| key_of(l).as_deref() == Some("match")).unwrap_or(lines.len());
    let new_line = format!("{key} {value}\n");
    let mut out = String::with_capacity(text.len() + new_line.len());
    match lines[..first_match].iter().position(|l| key_of(l).as_deref() == Some(&key.to_ascii_lowercase())) {
        Some(i) => {
            for (j, l) in lines.iter().enumerate() {
                out.push_str(if i == j { &new_line } else { l });
            }
        }
        None => {
            for l in &lines[..first_match] {
                out.push_str(l);
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&new_line);
            if first_match < lines.len() {
                out.push('\n');
            }
            for l in &lines[first_match..] {
                out.push_str(l);
            }
        }
    }
    out
}

fn root_index(r: RootLogin) -> usize {
    match r {
        RootLogin::No => 0,
        RootLogin::ProhibitPassword => 1,
        RootLogin::Yes => 2,
    }
}

pub struct Ssh {
    live: Live,
    pub seen: Seen,
    real: bool,
    looked: Instant,
    /// The settings as last shown: (password, root's index).
    shown: (bool, usize),
}

impl Ssh {
    pub fn new(seen: Seen, real: bool) -> Ssh {
        let mut live = Live::default();
        live.css = crate::ssh_ui::sheet();
        live.set_items("root", ROOT.iter().map(|w| w.to_string()).collect());
        let mut s = Ssh { live, seen, real, looked: Instant::now(), shown: (false, 0) };
        s.show();
        s
    }

    fn show(&mut self) {
        self.live.set_text("state", state_words(&self.seen));
        let top = self.live.lists.get("people").map(|l| l.top).unwrap_or(0);
        let mut list = List::new(rows(&self.seen));
        list.top = top.min(list.rows.len().saturating_sub(1));
        self.live.lists.insert("people".into(), list);
        let p = self.seen.policy();
        self.shown = (p.password, root_index(p.root));
        if p.password {
            self.live.checked.insert("password".into());
        } else {
            self.live.checked.remove("password");
        }
        self.live.choose("root", Some(self.shown.1));
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    /// The settings chosen now, made into the file: refused (and the boxes put back) when nobody could come in.
    fn change(&mut self, password: bool, root: usize) {
        let mut text = self.seen.config.clone();
        if password != self.shown.0 {
            text = set_key(&text, "PasswordAuthentication", if password { "yes" } else { "no" });
        }
        if root != self.shown.1 {
            text = set_key(&text, "PermitRootLogin", ["no", "prohibit-password", "yes"][root]);
        }
        let after = Seen { config: text.clone(), ..self.seen.clone() };
        if can_come_in(&after) == 0 {
            self.show();
            let why = if !password { "ยังไม่มีบัญชีไหนมีกุญแจ ทำกุญแจในกุญแจ SSH ไผ่ก่อน แล้วค่อยปิดรหัสผ่าน" } else { "จะไม่เหลือบัญชีที่เข้าได้" };
            return self.say(format!("เปลี่ยนไม่ได้: แบบนี้จะไม่มีใครเข้าด้วย SSH ได้เลย ({why})"));
        }
        match if self.real { write(&text) } else { Ok(()) } {
            Ok(()) => {
                self.seen.config = text;
                let w = if password != self.shown.0 {
                    if password { "เปิดให้ใช้รหัสผ่านแล้ว" } else { "ปิดรหัสผ่านแล้ว ใช้กุญแจเท่านั้น" }
                } else {
                    ["ห้ามผู้ดูแลเข้าแล้ว", "ผู้ดูแลเข้าได้ด้วยกุญแจเท่านั้นแล้ว", "ผู้ดูแลเข้าด้วยรหัสผ่านได้แล้ว"][root]
                };
                self.show();
                self.say(format!("{w} มีผลตั้งแต่การเข้าครั้งถัดไป"));
            }
            Err(e) => {
                self.show();
                self.say(e);
            }
        }
    }
}

/// sshd_config written whole, then renamed over the old (0644, as sshd's).
#[cfg(unix)]
fn write(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let go = || -> std::io::Result<()> {
        let path = std::path::Path::new(CONFIG);
        std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new("/")))?;
        let tmp = path.with_extension("new");
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    };
    go().map_err(|e| format!("บันทึก {CONFIG} ไม่ได้: {e}"))
}

#[cfg(not(unix))]
fn write(_: &str) -> Result<(), String> {
    Ok(())
}

impl SshEvents for Ssh {}

impl Program for Ssh {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::ssh_ui::OWN_SIZE
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }

    /// A box ticked or a choice made becomes a change; the files read again every two seconds.
    fn tick(&mut self) -> bool {
        let now = (self.live.checked.contains("password"), self.live.chosen_index("root").unwrap_or(self.shown.1));
        if now != self.shown {
            // one change at a time: a box first
            if now.0 != self.shown.0 {
                self.change(now.0, self.shown.1);
            } else {
                self.change(self.shown.0, now.1);
            }
            return true;
        }
        #[cfg(unix)]
        if self.real && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            let s = Seen::read();
            if s != self.seen {
                self.seen = s;
                self.show();
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn more(s: &Seen, id: &str) -> String {
        rows(s).into_iter().find(|r| r.id == id).unwrap().more
    }

    /// Each account as phai-ssh decides: root by key only, a person by key or password, one with no key by password.
    #[test]
    fn who_comes_in_and_how() {
        let s = Seen::example();
        let r = rows(&s);
        assert_eq!(r.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["root", "somchai", "malee"], "no service account");
        assert_eq!(more(&s, "root"), "เข้าได้ด้วยกุญแจ 1 อัน");
        assert_eq!(more(&s, "somchai"), "เข้าได้ด้วยกุญแจ 2 อัน หรือรหัสผ่าน");
        assert_eq!(more(&s, "malee"), "เข้าได้ด้วยรหัสผ่าน");
        assert_eq!(state_words(&s), "เข้าได้ 3 บัญชี · ใช้รหัสผ่านหรือกุญแจ");
        // turned off, as after an installation: the window must not say that anyone comes in
        let shut = Seen { on: false, ..s.clone() };
        assert!(state_words(&shut).starts_with("SSH ปิดอยู่"));
        assert_eq!(more(&shut, "malee"), "จะเข้าได้ด้วยรหัสผ่าน เมื่อเปิด SSH");
        let dir = std::env::temp_dir().join(format!("phai-roles-runlevels-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("default")).unwrap();
        assert!(!turned_on(&dir) && !turned_on(&dir.join("none")));
        std::fs::write(dir.join("default/phai-ssh"), "").unwrap();
        assert!(turned_on(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        let off = Seen { config: set_key(&s.config, "PasswordAuthentication", "no"), ..s.clone() };
        assert_eq!(more(&off, "malee"), "ยังเข้าไม่ได้: ยังไม่มีกุญแจ และใช้รหัสผ่านไม่ได้");
        let only = Seen { config: format!("AllowUsers somchai\n{}", s.config), ..s.clone() };
        assert!(more(&only, "malee").starts_with("ห้ามเข้า"));
        let locked = Seen { shadow: s.shadow.replace("malee:$6$s$h", "malee:!$6$s$h"), ..s.clone() };
        assert!(more(&locked, "malee").starts_with("ยังเข้าไม่ได้"));
        assert_eq!(count_keys("# c\nssh-ed25519 AAAA a\nfrom=\"x\" ssh-rsa B\necdsa-sha2-nistp256 C\n\n"), 2);
    }

    /// A setting changed where sshd reads it first; the Match blocks and comments as they were.
    #[test]
    fn the_file_changed_in_one_place() {
        let s = Seen::example();
        let t = set_key(&s.config, "PasswordAuthentication", "no");
        assert_eq!(t, s.config.replace("PasswordAuthentication yes", "PasswordAuthentication no"));
        let t = set_key("#PermitRootLogin yes\nPort 22\nMatch Group g\n    PermitRootLogin yes\n", "PermitRootLogin", "no");
        assert_eq!(t, "#PermitRootLogin yes\nPort 22\nPermitRootLogin no\n\nMatch Group g\n    PermitRootLogin yes\n", "before the Match, its own block untouched");
        assert_eq!(set_key("", "PasswordAuthentication", "no"), "PasswordAuthentication no\n");
        assert_eq!(set_key("Port 22", "PermitRootLogin", "no"), "Port 22\nPermitRootLogin no\n");
        assert_eq!(set_key("passwordauthentication=yes\n", "PasswordAuthentication", "no"), "PasswordAuthentication no\n");
        assert!(!auth::policy(&set_key(&s.config, "PasswordAuthentication", "no")).password, "phai-ssh reads it");
        assert_eq!(auth::policy(&set_key(&s.config, "PermitRootLogin", "no")).root, RootLogin::No);
    }

    /// On a Phai Server, as root (`--ignored`): passwords turned off from the window, then
    /// /root/ssh-off written and /root/ssh-go waited for (60 s at most: the other side asks phai-ssh
    /// meanwhile), then turned on again; sshd_config byte for byte as it was.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn on_the_machine() {
        let before = Seen::read();
        assert!(before.policy().password, "passwords on first");
        let mut w = Ssh::new(before.clone(), true);
        w.live.checked.remove("password");
        w.tick();
        assert!(w.live.text["said"].starts_with("ปิดรหัสผ่านแล้ว"), "{}", w.live.text["said"]);
        assert!(!Seen::read().policy().password);
        std::fs::write("/root/ssh-off", "").unwrap();
        let go = (0..120).any(|_| {
            std::thread::sleep(Duration::from_millis(500));
            std::path::Path::new("/root/ssh-go").exists()
        });
        let _ = std::fs::remove_file("/root/ssh-go");
        let _ = std::fs::remove_file("/root/ssh-off");
        w.live.checked.insert("password".into());
        w.tick();
        assert!(w.live.text["said"].starts_with("เปิดให้ใช้รหัสผ่านแล้ว"));
        let after = Seen::read();
        assert!(go, "the other side answered");
        // what phai-ssh reads is as it was (a line may have been added), then the file put back
        assert_eq!(after.policy(), before.policy());
        std::fs::write(CONFIG, &before.config).unwrap();
    }

    #[test]
    fn the_window() {
        let mut w = Ssh::new(Seen::example(), false);
        assert!(w.live.checked.contains("password"));
        assert_eq!(w.live.chosen_index("root"), Some(1));
        w.live.checked.remove("password");
        w.tick();
        assert_eq!(w.live.text["said"], "ปิดรหัสผ่านแล้ว ใช้กุญแจเท่านั้น มีผลตั้งแต่การเข้าครั้งถัดไป");
        assert!(w.seen.config.contains("PasswordAuthentication no\n") && w.seen.config.contains("Match Group phai-sql-ssh"));
        assert_eq!(more(&w.seen, "malee"), "ยังเข้าไม่ได้: ยังไม่มีกุญแจ และใช้รหัสผ่านไม่ได้");
        w.live.choose("root", Some(0));
        w.tick();
        assert_eq!(w.live.text["said"], "ห้ามผู้ดูแลเข้าแล้ว มีผลตั้งแต่การเข้าครั้งถัดไป");
        // nobody with a key: passwords cannot be turned off
        let mut s = Seen::example();
        s.keys.values_mut().for_each(|k| *k = 0);
        let mut w = Ssh::new(s.clone(), false);
        w.live.checked.remove("password");
        w.tick();
        assert!(w.live.text["said"].starts_with("เปลี่ยนไม่ได้"), "{}", w.live.text["said"]);
        assert!(w.live.checked.contains("password"), "the box put back");
        assert_eq!(w.seen, s, "nothing written");
        // only root can come in: root cannot be barred
        let mut s = Seen::example();
        s.passwd = "root:x:0:0:root:/root:/bin/sh\n".into();
        let mut w = Ssh::new(s, false);
        w.live.choose("root", Some(0));
        w.tick();
        assert!(w.live.text["said"].starts_with("เปลี่ยนไม่ได้"));
        assert_eq!(w.live.chosen_index("root"), Some(1));
    }
}
