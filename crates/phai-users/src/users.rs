//! Users: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in users_ui.rs, which Phai Studio writes from users.phf.
//!
//! The people of this machine (passwd(5)), the owners marked (group wheel), and เพิ่มผู้ใช้: a
//! new person with a password, in the groups a person needs for sound, the screen, the network
//! and discs (as the installer makes the first one, but not wheel: owners are the owner's choice).
//! Only the password's SHA-512 crypt hash leaves this program (`chpasswd -e`).

use crate::users_ui::{clicked, UsersEvents, FORM};
use phai_ui::drawn::Program;
use phai_surface::{Control, Form, List, Live, Row};

/// The group whose people reach ฐานข้อมูลไผ่ through SSH (phaid's sql.rs makes it; owners always may).
pub const SQL_SSH: &str = "phai-sql-ssh";

/// The members of group `name` in /etc/group's text; None when there is no such group.
pub fn members<'a>(group: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let l = group.lines().find(|l| l.split(':').next() == Some(name))?;
    Some(l.split(':').nth(3).unwrap_or("").split(',').map(str::trim).filter(|m| !m.is_empty()).collect())
}

/// The groups a new person is put in (phai-install's USER_GROUPS without wheel).
pub const GROUPS: [&str; 4] = ["audio", "video", "netdev", "cdrom"];

/// One person of the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub login: String,
    pub full: String,
    pub uid: u32,
    pub owner: bool,
    /// In the group phai-sql-ssh: reaches the database through SSH.
    pub sql_ssh: bool,
}

/// The people from /etc/passwd's and /etc/group's texts: uid 1000-59999 with a shell that is not
/// nologin or false (as phai-display's login page counts them).
pub fn people(passwd: &str, group: &str) -> Vec<Person> {
    let wheel = members(group, "wheel").unwrap_or_default();
    let ssh = members(group, SQL_SSH).unwrap_or_default();
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let uid: u32 = f.get(2)?.parse().ok()?;
            let shell = *f.get(6)?;
            if !(1000..60000).contains(&uid) || shell.ends_with("nologin") || shell.ends_with("false") {
                return None;
            }
            let full = f[4].split(',').next().unwrap_or("");
            Some(Person { login: f[0].into(), full: if full.is_empty() { f[0].into() } else { full.into() }, uid, owner: wheel.contains(&f[0]), sql_ssh: ssh.contains(&f[0]) })
        })
        .collect()
}

/// What is wrong with a new person's answers, in Thai; Ok when they can be made.
pub fn check(full: &str, login: &str, pw: &str, pw2: &str, passwd: &str) -> Result<(), &'static str> {
    if full.trim().is_empty() {
        return Err("ใส่ชื่อที่แสดง");
    }
    if !phai_install::answers::full_name_ok(full.trim()) {
        return Err("ชื่อที่แสดงยาวเกินไป หรือมีเครื่องหมาย : หรือ ,");
    }
    if !phai_install::answers::user_ok(login) {
        return Err("ชื่อเข้าใช้: อังกฤษตัวเล็กขึ้นต้น ตามด้วยตัวเล็ก ตัวเลข - หรือ _ ไม่เกิน 32 ตัว");
    }
    if passwd.lines().any(|l| l.split(':').next() == Some(login)) {
        return Err("มีชื่อเข้าใช้นี้ในเครื่องแล้ว");
    }
    if pw.chars().count() < 4 {
        return Err("รหัสผ่านต้องยาวอย่างน้อย 4 ตัว");
    }
    if pw != pw2 {
        return Err("รหัสผ่านสองช่องไม่ตรงกัน");
    }
    Ok(())
}

/// One command to run: its words, and what goes to its standard input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub args: Vec<String>,
    pub input: Option<String>,
}

/// The commands that make a person (Alpine's busybox adduser, chpasswd -e with the hash,
/// addgroup), in order.
pub fn steps(full: &str, login: &str, hash: &str) -> Vec<Step> {
    let s = |v: &[&str]| Step { args: v.iter().map(|x| x.to_string()).collect(), input: None };
    // the home the person's alone from the start (BusyBox makes it 0755); its folders come at the first login
    let home = format!("/home/{login}");
    let mut v = vec![s(&["adduser", "-D", "-g", full.trim(), "-s", "/bin/sh", login]), s(&["chmod", "700", &home]), Step { input: Some(format!("{login}:{hash}\n")), ..s(&["chpasswd", "-e"]) }];
    for g in GROUPS {
        v.push(s(&["addgroup", login, g]));
    }
    v
}

pub struct Users {
    live: Live,
    pub people: Vec<Person>,
    /// The group phai-sql-ssh is on this machine (its box shown only then).
    sql_group: bool,
    /// Whether the commands are run (false in tests and pictures).
    pub real: bool,
}

/// What a person's row says after the login: their roles (ฟ6), in words.
pub fn roles(p: &Person, sql_group: bool) -> String {
    let mut v = vec![p.login.clone()];
    if p.owner {
        v.push("เจ้าของเครื่อง".into());
    }
    if sql_group && (p.owner || p.sql_ssh) {
        v.push("เข้าฐานข้อมูลผ่าน SSH".into());
    }
    v.join(" · ")
}

/// The last box: Enter there is เพิ่มผู้ใช้ (Tab between the boxes is phai-app's, Studio's
/// Form::tab; the password boxes draw dots themselves, class "password").
const LAST_BOX: &str = "pw2";

impl Users {
    pub fn new(passwd: &str, group: &str) -> Users {
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::users_ui::sheet();
        // the first box has the keyboard
        live.focus = Some("full".into());
        let mut u = Users { live, people: Vec::new(), sql_group: false, real: true };
        u.show(people(passwd, group), group);
        u
    }

    /// Person `i` chosen in the list, as a click does.
    pub fn choose(&mut self, i: usize) {
        if let Some(l) = self.live.lists.get_mut("list") {
            l.chosen = (i < l.rows.len()).then_some(i);
        }
        self.quiet();
    }

    /// The box under the list for the person chosen: hidden without the group, off with no one
    /// chosen, ticked and off for an owner (owners always may, by wheel).
    fn quiet(&mut self) {
        if !self.sql_group {
            self.live.hidden.insert("sql_ssh".into());
            return;
        }
        self.live.hidden.remove("sql_ssh");
        match self.live.lists.get("list").and_then(|l| l.chosen).and_then(|i| self.people.get(i)) {
            Some(p) => {
                if p.owner || p.sql_ssh {
                    self.live.checked.insert("sql_ssh".into());
                } else {
                    self.live.checked.remove("sql_ssh");
                }
                if p.owner {
                    self.live.off.insert("sql_ssh".into());
                } else {
                    self.live.off.remove("sql_ssh");
                }
            }
            None => {
                self.live.checked.remove("sql_ssh");
                self.live.off.insert("sql_ssh".into());
            }
        }
    }

    /// The people in the list (Studio's list: their picture, name, and login name with
    /// "เจ้าของเครื่อง" for an owner).
    fn show(&mut self, people: Vec<Person>, group: &str) {
        self.sql_group = members(group, SQL_SSH).is_some();
        let rows = people.iter().map(|a| Row::new(a.login.as_str(), a.full.as_str()).more(roles(a, self.sql_group)).icon("user")).collect();
        // the one chosen stays chosen (by login) when the list is read again
        let was = self.live.lists.get("list").and_then(|l| l.chosen).and_then(|i| self.people.get(i)).map(|p| p.login.clone());
        let mut l = List::new(rows);
        l.chosen = was.and_then(|w| people.iter().position(|p| p.login == w));
        self.live.lists.insert("list".into(), l);
        self.people = people;
        self.quiet();
    }

    fn text(&self, id: &str) -> String {
        self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default()
    }

    fn say(&mut self, s: &str) {
        self.live.set_text("said", s);
    }

    /// The passwords typed are forgotten (the boxes emptied).
    fn forget(&mut self) {
        for id in ["pw", "pw2"] {
            if let Some(e) = self.live.edits.get_mut(id) {
                *e = phai_surface::edit::Edit::new("");
            }
        }
    }
}

impl UsersEvents for Users {
    fn add(&mut self, _sender: &Control) {
        let (full, login, pw, pw2) = (self.text("full"), self.text("login").trim().to_string(), self.text("pw"), self.text("pw2"));
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        if let Err(why) = check(&full, &login, &pw, &pw2, &passwd) {
            self.say(why);
            return;
        }
        let mut rnd = [0u8; 16];
        if std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut rnd)).is_err() {
            self.say("อ่านค่าสุ่มของเครื่องไม่ได้");
            return;
        }
        let salt = phai_crypto::shacrypt::salt(&rnd);
        let hash = phai_crypto::shacrypt::sha512_crypt(pw.as_bytes(), salt.as_bytes(), None);
        self.forget();
        for st in steps(&full, &login, &hash) {
            if let Err(e) = run(&st) {
                self.say(&format!("เพิ่มไม่สำเร็จ ({}): {e}", st.args[0]));
                return;
            }
        }
        for id in ["full", "login"] {
            if let Some(e) = self.live.edits.get_mut(id) {
                *e = phai_surface::edit::Edit::new("");
            }
        }
        let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
        self.show(people(&std::fs::read_to_string("/etc/passwd").unwrap_or_default(), &group), &group);
        self.say(&format!("เพิ่ม {} แล้ว เข้าใช้ได้ที่หน้า login", full.trim()));
    }

    /// The chosen person put in or taken out of phai-sql-ssh (BusyBox's addgroup/delgroup).
    fn sql_ssh(&mut self, _sender: &Control) {
        let Some(p) = self.live.lists.get("list").and_then(|l| l.chosen).and_then(|i| self.people.get(i)).cloned() else { return };
        if p.owner {
            return self.say("เจ้าของเครื่องเข้าฐานข้อมูลผ่าน SSH ได้อยู่แล้ว");
        }
        let want = !p.sql_ssh;
        if self.real {
            let st = Step { args: vec![if want { "addgroup" } else { "delgroup" }.into(), p.login.clone(), SQL_SSH.into()], input: None };
            if let Err(e) = run(&st) {
                self.quiet();
                return self.say(&format!("เปลี่ยนไม่สำเร็จ: {e}"));
            }
            let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
            self.show(people(&std::fs::read_to_string("/etc/passwd").unwrap_or_default(), &group), &group);
        } else if let Some(q) = self.people.iter_mut().find(|q| q.login == p.login) {
            q.sql_ssh = want;
            let (people, group) = (self.people.clone(), format!("{SQL_SSH}:x:108:"));
            self.show(people, &group);
        }
        self.say(&if want { format!("{} เข้าฐานข้อมูลผ่าน SSH ได้แล้ว (ด้วยกุญแจ SSH ของตัวเอง)", p.full) } else { format!("{} เข้าฐานข้อมูลผ่าน SSH ไม่ได้แล้ว", p.full) });
    }
}

fn run(st: &Step) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    #[cfg(unix)]
    let _users = phai_sys::account::alone();
    let mut c = Command::new(&st.args[0]);
    c.args(&st.args[1..]).stdout(Stdio::null()).stderr(Stdio::piped());
    if st.input.is_some() {
        c.stdin(Stdio::piped());
    }
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    if let (Some(text), Some(mut i)) = (&st.input, child.stdin.take()) {
        i.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

impl Program for Users {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::users_ui::OWN_SIZE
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

    fn chose(&mut self, _id: &str, _i: usize) {
        self.quiet();
    }

    /// Enter in the last box is เพิ่มผู้ใช้ (Tab between boxes is phai-app's).
    fn key(&mut self, k: phai_ui::drawn::Key) {
        if k == phai_ui::drawn::Key::Enter && self.live.focus.as_deref() == Some(LAST_BOX) {
            if let Some(c) = FORM.get("add") {
                UsersEvents::add(self, c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/sh\nsshd:x:22:22:sshd:/dev/null:/sbin/nologin\ntester:x:1000:1000:ไผ่ทดสอบ:/home/tester:/bin/sh\nnoi:x:1001:1001:น้อย:/home/noi:/bin/sh\nnobody:x:65534:65534:nobody:/:/sbin/nologin\n";
    const GROUP: &str = "root:x:0:root\nwheel:x:10:root,tester\naudio:x:18:tester,noi\n";

    #[test]
    fn the_people_and_the_owners() {
        let p = people(PASSWD, GROUP);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].full.as_str(), p[0].owner), ("ไผ่ทดสอบ", true));
        assert_eq!((p[1].login.as_str(), p[1].owner), ("noi", false));
    }

    /// The database through SSH: the box only where the group is, each person's roles in words.
    #[test]
    fn who_reaches_the_database_through_ssh() {
        let mut u = Users::new(PASSWD, GROUP);
        assert!(u.live.hidden.contains("sql_ssh"), "no group here: no box");
        let group = format!("{GROUP}{SQL_SSH}:x:108:\n");
        let mut u2 = Users::new(PASSWD, &group);
        u2.real = false;
        assert!(!u2.live.hidden.contains("sql_ssh") && u2.live.off.contains("sql_ssh"), "no one chosen");
        assert_eq!(u2.live.lists["list"].rows[0].more, "tester · เจ้าของเครื่อง · เข้าฐานข้อมูลผ่าน SSH");
        assert_eq!(u2.live.lists["list"].rows[1].more, "noi");
        u2.live.lists.get_mut("list").unwrap().chosen = Some(1);
        u2.chose("list", 1);
        assert!(!u2.live.off.contains("sql_ssh") && !u2.live.checked.contains("sql_ssh"));
        u2.sql_ssh(FORM.get("sql_ssh").unwrap());
        assert!(u2.people[1].sql_ssh && u2.live.checked.contains("sql_ssh"));
        assert_eq!(u2.live.lists["list"].rows[1].more, "noi · เข้าฐานข้อมูลผ่าน SSH");
        assert_eq!(u2.live.lists["list"].chosen, Some(1), "still chosen");
        // an owner: ticked, and cannot be taken out (wheel)
        u2.live.lists.get_mut("list").unwrap().chosen = Some(0);
        u2.chose("list", 0);
        assert!(u2.live.checked.contains("sql_ssh") && u2.live.off.contains("sql_ssh"));
        assert_eq!(members("a:x:1:b, c,\n", "a"), Some(vec!["b", "c"]));
        assert_eq!(members("a:x:1:\n", "b"), None);
        u.live.hidden.clear();
    }

    #[test]
    fn a_new_person_s_answers_are_checked() {
        assert_eq!(check("สมใจ", "somjai", "ไผ่ไผ่", "ไผ่ไผ่", PASSWD), Ok(()));
        assert!(check("", "somjai", "abcd", "abcd", PASSWD).is_err());
        assert!(check("a:b", "somjai", "abcd", "abcd", PASSWD).is_err());
        assert!(check("สมใจ", "Somjai", "abcd", "abcd", PASSWD).is_err(), "capitals");
        assert!(check("สมใจ", "wheel", "abcd", "abcd", PASSWD).is_err(), "a system name");
        assert_eq!(check("น้อย", "noi", "abcd", "abcd", PASSWD), Err("มีชื่อเข้าใช้นี้ในเครื่องแล้ว"));
        assert!(check("สมใจ", "somjai", "abc", "abc", PASSWD).is_err(), "too short");
        assert_eq!(check("สมใจ", "somjai", "abcd", "abce", PASSWD), Err("รหัสผ่านสองช่องไม่ตรงกัน"));
    }

    #[test]
    fn only_the_hash_leaves_and_no_owner_is_made() {
        let st = steps("สมใจ ใจดี", "somjai", "$6$salt$hash");
        assert_eq!(st[0].args, ["adduser", "-D", "-g", "สมใจ ใจดี", "-s", "/bin/sh", "somjai"]);
        assert_eq!(st[1].args, ["chmod", "700", "/home/somjai"], "the home theirs alone");
        assert_eq!((st[2].args.join(" "), st[2].input.as_deref()), ("chpasswd -e".to_string(), Some("somjai:$6$salt$hash\n")));
        assert!(st.iter().all(|s| !s.args.contains(&"wheel".to_string())));
        assert_eq!(st.len(), 3 + GROUPS.len());
    }

    /// Tab (phai-app's, Studio's Form::tab) goes from box to box; Enter in the last box adds:
    /// here the answers are empty, so it says what is missing. The people are a list.
    #[test]
    fn tab_and_enter_go_through_the_boxes() {
        let mut u = Users::new(PASSWD, GROUP);
        assert_eq!(u.live.focus.as_deref(), Some("full"));
        for _ in 0..3 {
            phai_ui::drawn::key(&mut u, phai_ui::drawn::Key::Tab, None);
        }
        assert_eq!(u.live.focus.as_deref(), Some("pw2"));
        phai_ui::drawn::key(&mut u, phai_ui::drawn::Key::Enter, None);
        assert_eq!(u.live.text.get("said").map(String::as_str), Some("ใส่ชื่อที่แสดง"));
        let rows = &u.live.lists["list"].rows;
        assert_eq!((rows[0].words.as_str(), rows[0].more.as_str()), ("ไผ่ทดสอบ", "tester · เจ้าของเครื่อง"));
    }

    /// What is typed is not drawn (Studio's password box): two different passwords of the same
    /// length look the same, and the program reads the letters themselves.
    #[test]
    fn the_password_boxes_show_dots() {
        let draw = |pw: &str| {
            let mut u = Users::new(PASSWD, GROUP);
            u.live.edits.insert("pw".into(), phai_surface::edit::Edit::new(pw));
            assert_eq!(u.text("pw"), pw);
            let pic = phai_ui::drawn::picture(&mut u, None);
            let r = FORM.rect(phai_surface::Rect::new(0, 0, pic.w as i32, pic.h as i32), "pw").unwrap();
            (r.y..r.y + r.h).flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y))).map(|(x, y)| pic.px[y as usize * pic.w + x as usize]).collect::<Vec<u32>>()
        };
        // a Thai letter with its marks is one dot: ลั บ ม า ก is five, as abcde
        let (a, b, none) = (draw("ลับมาก"), draw("abcde"), draw(""));
        assert!(a == b, "five letters, five dots, whatever they are");
        assert!(a != none, "the dots are there");
    }
}
