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

/// The groups a new person is put in (phai-install's USER_GROUPS without wheel).
pub const GROUPS: [&str; 4] = ["audio", "video", "netdev", "cdrom"];

/// One person of the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub login: String,
    pub full: String,
    pub uid: u32,
    pub owner: bool,
}

/// The people from /etc/passwd's and /etc/group's texts: uid 1000-59999 with a shell that is not
/// nologin or false (as phai-display's login page counts them).
pub fn people(passwd: &str, group: &str) -> Vec<Person> {
    let wheel: Vec<&str> = group.lines().find(|l| l.starts_with("wheel:")).and_then(|l| l.split(':').nth(3)).map(|m| m.split(',').map(str::trim).collect()).unwrap_or_default();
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
            Some(Person { login: f[0].into(), full: if full.is_empty() { f[0].into() } else { full.into() }, uid, owner: wheel.contains(&f[0]) })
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
        let mut u = Users { live, people: Vec::new() };
        u.show(people(passwd, group));
        u
    }

    /// The people in the list (Studio's list: their picture, name, and login name with
    /// "เจ้าของเครื่อง" for an owner).
    fn show(&mut self, people: Vec<Person>) {
        let rows = people.iter().map(|a| Row::new(a.login.as_str(), a.full.as_str()).more(if a.owner { format!("{} · เจ้าของเครื่อง", a.login) } else { a.login.clone() }).icon("user")).collect();
        self.live.lists.insert("list".into(), List::new(rows));
        self.people = people;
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
        self.show(people(&std::fs::read_to_string("/etc/passwd").unwrap_or_default(), &group));
        self.say(&format!("เพิ่ม {} แล้ว เข้าใช้ได้ที่หน้า login", full.trim()));
    }
}

fn run(st: &Step) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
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

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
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
