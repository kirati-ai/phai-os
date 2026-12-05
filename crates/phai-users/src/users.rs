//! Users: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in users_ui.rs, which Phai Studio writes from users.phf.
//!
//! The people of this machine (passwd(5)), the owners marked (group wheel), and เพิ่มผู้ใช้: a
//! new person with a password, in the groups a person needs for sound, the screen, the network
//! and discs (as the installer makes the first one, but not wheel: owners are the owner's choice).
//! Only the password's SHA-512 crypt hash leaves this program (`chpasswd -e`).

use crate::users_ui::{clicked, UsersEvents, FORM};
use phai_app::Program;
use phai_surface::{Control, Form, Live, Painter, Rect, DIM, EMERALD, TEXT};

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
    let mut v = vec![s(&["adduser", "-D", "-g", full.trim(), "-s", "/bin/sh", login]), Step { input: Some(format!("{login}:{hash}\n")), ..s(&["chpasswd", "-e"]) }];
    for g in GROUPS {
        v.push(s(&["addgroup", login, g]));
    }
    v
}

pub struct Users {
    live: Live,
    pub people: Vec<Person>,
    /// What was typed in the two password boxes; the boxes themselves hold only dots.
    secret: [String; 2],
}

/// The boxes in the order Tab goes through them.
const BOXES: [&str; 4] = ["full", "login", "pw", "pw2"];

/// The dot a password box shows for each character.
const DOT: char = '•';

impl Users {
    pub fn new(passwd: &str, group: &str) -> Users {
        let mut live = Live::default();
        // the first box has the keyboard
        live.focus = Some(BOXES[0].into());
        Users { live, people: people(passwd, group), secret: Default::default() }
    }

    fn text(&self, id: &str) -> String {
        match id {
            "pw" => self.secret[0].clone(),
            "pw2" => self.secret[1].clone(),
            _ => self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default(),
        }
    }

    fn say(&mut self, s: &str) {
        self.live.set_text("said", s);
    }

    /// The passwords typed are forgotten (the boxes emptied).
    fn forget(&mut self) {
        self.secret = Default::default();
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
        self.people = people(&std::fs::read_to_string("/etc/passwd").unwrap_or_default(), &group);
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

    /// Tab goes to the next box (Studio's forms have no Tab yet: asked in
    /// phai-studio/docs/requests.md); Enter too, and in the last box it is เพิ่มผู้ใช้.
    fn key(&mut self, k: phai_app::Key) {
        let at = self.live.focus.as_deref().and_then(|f| BOXES.iter().position(|b| *b == f));
        match (k, at) {
            (phai_app::Key::Enter, Some(i)) if i == BOXES.len() - 1 => {
                if let Some(c) = FORM.get("add") {
                    UsersEvents::add(self, c);
                }
            }
            (phai_app::Key::Tab | phai_app::Key::Enter, i) => {
                let next = i.map_or(0, |i| (i + 1) % BOXES.len());
                self.live.focus = Some(BOXES[next].into());
            }
            _ => {}
        }
    }

    /// A password box never holds the password: after each change the letters typed are moved
    /// here and the box keeps a dot for each, its caret at the end (a dot taken away takes the
    /// last letter away). Phai Studio's Edit has no class "password" yet (asked in
    /// phai-studio/docs/requests.md); when it has, this goes.
    fn typed(&mut self, id: &str) {
        let k = match id {
            "pw" => 0,
            "pw2" => 1,
            _ => return,
        };
        let Some(e) = self.live.edits.get_mut(id) else { return };
        let kept = e.text.chars().filter(|c| *c == DOT).count();
        let s = &mut self.secret[k];
        while s.chars().count() > kept {
            s.pop();
        }
        s.extend(e.text.chars().filter(|c| *c != DOT));
        let n = s.chars().count();
        *e = phai_surface::edit::Edit::new(DOT.to_string().repeat(n));
        e.caret = e.text.len();
    }

    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        // the people, one row each
        if let Some(r) = FORM.rect(area, "list") {
            for (i, a) in self.people.iter().enumerate().take(4) {
                let y = r.y + i as i32 * 36;
                p.icon("user", r.x + 2, y + 6, EMERALD);
                p.text(&a.full, 15.0, r.x + 36, y + 24, TEXT, false);
                let what = if a.owner { format!("{} · เจ้าของเครื่อง", a.login) } else { a.login.clone() };
                let w = p.width(&what, 12.0, false) as i32;
                p.text(&what, 12.0, r.x + r.w - w - 4, y + 23, DIM, false);
            }
            if self.people.len() > 4 {
                p.text(&format!("และอีก {} คน", self.people.len() - 4), 12.0, r.x + 36, r.y + 4 * 36 + 8, DIM, false);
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
        assert_eq!((st[1].args.join(" "), st[1].input.as_deref()), ("chpasswd -e".to_string(), Some("somjai:$6$salt$hash\n")));
        assert!(st.iter().all(|s| !s.args.contains(&"wheel".to_string())));
        assert_eq!(st.len(), 2 + GROUPS.len());
    }

    /// Typing into a password box: the box holds dots only, the program the letters.
    #[test]
    fn a_password_box_holds_only_dots() {
        let mut u = Users::new(PASSWD, GROUP);
        let put = |u: &mut Users, t: &str| {
            u.live.edits.insert("pw".into(), phai_surface::edit::Edit::new(t));
            Program::typed(u, "pw");
            (u.live.edits["pw"].text.clone(), u.text("pw"))
        };
        assert_eq!(put(&mut u, "ไ"), ("•".to_string(), "ไ".to_string()));
        assert_eq!(put(&mut u, "•ผ่"), ("•••".to_string(), "ไผ่".to_string()));
        assert_eq!(put(&mut u, "••"), ("••".to_string(), "ไผ".to_string()), "Backspace takes the last away");
        assert_eq!(put(&mut u, ""), (String::new(), String::new()));
    }

    #[test]
    fn tab_and_enter_go_through_the_boxes() {
        let mut u = Users::new(PASSWD, GROUP);
        assert_eq!(u.live.focus.as_deref(), Some("full"));
        Program::key(&mut u, phai_app::Key::Tab);
        Program::key(&mut u, phai_app::Key::Enter);
        assert_eq!(u.live.focus.as_deref(), Some("pw"));
        Program::key(&mut u, phai_app::Key::Tab);
        // Enter in the last box adds: here the answers are empty, so it says what is missing
        Program::key(&mut u, phai_app::Key::Enter);
        assert_eq!(u.live.text.get("said").map(String::as_str), Some("ใส่ชื่อที่แสดง"));
    }

    /// What is typed is not drawn: two different passwords of the same length look the same.
    #[test]
    fn the_password_boxes_show_dots() {
        let draw = |pw: &str| {
            let mut u = Users::new(PASSWD, GROUP);
            u.live.edits.insert("pw".into(), phai_surface::edit::Edit::new(pw));
            Program::typed(&mut u, "pw");
            let pic = phai_app::picture(&mut u, None);
            let r = FORM.rect(Rect::new(0, 0, pic.w as i32, pic.h as i32), "pw").unwrap();
            (r.y..r.y + r.h).flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y))).map(|(x, y)| pic.px[y as usize * pic.w + x as usize]).collect::<Vec<u32>>()
        };
        let (a, b, none) = (draw("ลับมาก"), draw("abcdef"), draw(""));
        assert!(a == b, "six letters, six dots, whatever they are");
        assert!(a != none, "the dots are there");
    }
}
