//! การเข้าดูแลเครื่องทาง SSH · SSH access (แผงควบคุม › ระบบ; docs/ssh-access.md): the page's state, its
//! steps, and the work behind its buttons. The work is `phai_ssh::access`'s, asked of phaid (`ssh-*`) on
//! both editions; phaid checks the group wheel, and the person's own password for what lets someone in
//! (or this session's word that it was typed in the last 15 minutes, confirm.rs).
//!
//! The page: on or off with its switch, the machine's fingerprint, root's keys; สร้างกุญแจใหม่ (a USB
//! drive and the key's passphrase twice), เพิ่มจากไฟล์ (a .pub found on the USB drives), เอาออก (the key
//! chosen) and the switch each open a step in the keys' place that asks for the person's own password;
//! ยืนยัน does it on a thread, ยกเลิก goes back. The passwords typed are taken off the page as soon as
//! they are sent and never kept; the private key is never on the screen.

use phai_json::Value;
use phai_surface::{Live, Row};

/// A button of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshAct {
    Switch,
    Make,
    Add,
    Remove,
    Go,
    Back,
    /// The keys' part of the page (ใช้กุญแจ SSH), and back to the simple one.
    Keys,
    Home,
}

/// What the page is asking now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Start,
    /// Turn it on (true) or off.
    Switch(bool),
    Make,
    Add,
    Remove,
}

/// SSH access as last read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub on: bool,
    pub here: bool,
    pub host: String,
    /// People may come in by password too (sshd_config, the Server's own window).
    pub password: bool,
    /// (fingerprint, kind in words, name, phai-ssh lets it in)
    pub keys: Vec<(String, String, String, bool)>,
    pub drives: Vec<String>,
    /// (file, fingerprint: empty when it is not a key root's rules take)
    pub pubs: Vec<(String, String)>,
}

/// What the page shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub seen: Option<Seen>,
    pub step: Step,
    pub note: String,
    pub busy: bool,
    /// The person may change it (one of the machine's owners).
    pub may: bool,
    /// The step asks for the person's password: it lets someone in and the password was not typed
    /// in the last 15 minutes of this session (confirm.rs).
    pub ask_password: bool,
    /// The keys' part shows, not the simple one (ให้ช่างเข้าดูแล, helper_ask.rs).
    pub keys: bool,
    pub door: crate::helper_ask::Page,
}

/// The page's controls ([`refresh`] hides those its step does not use).
pub const PAGE: &[&str] = &[
    "g_ssh", "t_s0", "ssh_line0", "ssh_switch", "ssh_line1", "t_s1", "ssh_host", "sec_ssh_keys", "ssh_keys", "ssh_make", "ssh_add", "ssh_remove", "sec_ssh_step", "ssh_what", "ssh_drive", "ssh_pubs", "ssh_phrase", "ssh_phrase2", "ssh_phrase_note", "ssh_pass", "ssh_go", "ssh_back", "ssh_note", "ssh_home",
    // the simple part (helper_ask::PAGE)
    "g_door", "t_door", "door_line0", "door_switch", "door_line1", "door_tell", "door_cmd", "door_host", "door_out", "door_keys", "door_note",
];

/// The JSON of phaid's `ssh-state` (and of the changes, which answer with it) read.
pub fn seen_from(v: &Value) -> Seen {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let list = |k: &str| v.get(k).and_then(Value::as_array).map(<[Value]>::to_vec).unwrap_or_default();
    Seen {
        on: v.get("on").and_then(Value::as_bool).unwrap_or(false),
        here: v.get("here").and_then(Value::as_bool).unwrap_or(false),
        host: s(v, "host"),
        password: v.get("password").and_then(Value::as_bool).unwrap_or(false),
        keys: list("keys").iter().map(|k| (s(k, "fingerprint"), s(k, "kind_words"), s(k, "name"), k.get("works").and_then(Value::as_bool).unwrap_or(false))).collect(),
        drives: list("drives").iter().filter_map(|d| d.as_str().map(str::to_string)).collect(),
        pubs: list("pubs").iter().map(|p| (s(p, "file"), s(p, "fingerprint"))).collect(),
    }
}

/// The page made to show `s`, in English when `en`; what the person typed and chose stays.
pub fn refresh(l: &mut Live, s: &Shown, en: bool) {
    let t = |th: &str, e: &str| if en { e.to_string() } else { th.to_string() };
    let seen = s.seen.clone().unwrap_or_default();
    if !s.keys {
        l.hidden.extend(PAGE.iter().filter(|id| !crate::helper_ask::PAGE.contains(id)).map(|id| id.to_string()));
        crate::helper_ask::refresh(l, &s.door, s.may, &seen.host, seen.on, en);
        return;
    }
    let mut show: Vec<&str> = vec!["g_ssh", "t_s0", "ssh_line0", "ssh_line1", "t_s1", "ssh_host", "ssh_note"];
    l.set_text(
        "ssh_line0",
        match (s.seen.is_some(), seen.on) {
            (false, _) => t("กำลังอ่าน…", "Reading…"),
            (true, true) if seen.password => t("เปิดอยู่ เข้าได้ด้วยกุญแจหรือรหัสผ่าน พอร์ต 22 เปิด", "On: by key or password, port 22 open"),
            (true, true) => t("เปิดอยู่ เข้าได้ด้วยกุญแจเท่านั้น พอร์ต 22 เปิด", "On: by key only, port 22 open"),
            (true, false) => t("ปิดอยู่ ไม่มีใครเข้าเครื่องนี้ทาง SSH ได้", "Off: nobody can come into this computer by SSH"),
        },
    );
    if seen.on {
        l.checked.insert("ssh_switch".into());
    } else {
        l.checked.remove("ssh_switch");
    }
    let host = if seen.host.is_empty() { t("ลายนิ้วมือของเครื่อง: จะมีเมื่อเปิดครั้งแรก", "This computer's fingerprint: made when first turned on") } else { format!("{} {}", t("ลายนิ้วมือของเครื่อง:", "This computer's fingerprint:"), seen.host) };
    l.set_text("ssh_host", host);
    // the keys, each with its kind, name and fingerprint
    let keys = l.lists.entry("ssh_keys".into()).or_default();
    let was = keys.chosen.and_then(|i| keys.rows.get(i)).map(|r| r.id.clone());
    keys.rows = seen
        .keys
        .iter()
        .enumerate()
        .map(|(i, (fp, kind, name, works))| {
            let id = if fp.is_empty() { format!("line{i}") } else { fp.clone() };
            let title = if name.is_empty() { kind.clone() } else { format!("{name} · {kind}") };
            let more = if *works { fp.clone() } else if en { format!("{fp} (not used by Phai)") } else { format!("{fp} (ไผ่ไม่ใช้)") };
            Row::new(&id, &title).more(&more).icon("key")
        })
        .collect();
    keys.chosen = was.and_then(|w| keys.rows.iter().position(|r| r.id == w));
    let pubs = l.lists.entry("ssh_pubs".into()).or_default();
    let was = pubs.chosen.and_then(|i| pubs.rows.get(i)).map(|r| r.id.clone());
    pubs.rows = seen
        .pubs
        .iter()
        .map(|(file, fp)| {
            let name = std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let more = if fp.is_empty() { format!("{file} · {}", t("ไม่ใช่กุญแจที่รับได้", "not a key that is taken")) } else { format!("{file} · {fp}") };
            Row::new(file, &name).more(&more).icon("usb")
        })
        .collect();
    pubs.chosen = was.and_then(|w| pubs.rows.iter().position(|r| r.id == w)).or(if pubs.rows.len() == 1 { Some(0) } else { None });
    let drives = if seen.drives.is_empty() { vec![t("ไม่พบ USB", "No USB drive")] } else { seen.drives.clone() };
    l.set_items("ssh_drive", drives);
    // the first drive chosen until another is (a combo with nothing chosen shows its designed words)
    if let Some(c) = l.combos.get_mut("ssh_drive") {
        if c.chosen.is_none_or(|i| i >= c.items.len()) {
            c.chosen = Some(0);
        }
    }
    let n = seen.keys.len();
    l.set_text("sec_ssh_keys", if en { format!("Keys that may come in ({n} of {})", phai_ssh::access::MAX_KEYS) } else { format!("กุญแจที่เข้าเครื่องได้ ({n} จาก {})", phai_ssh::access::MAX_KEYS) });
    match s.step {
        Step::Start => {
            show.extend(["sec_ssh_keys", "ssh_keys", "ssh_home"]);
            if s.may && !s.busy && s.seen.is_some() {
                show.extend(["ssh_switch", "ssh_make", "ssh_add"]);
                if !seen.keys.is_empty() {
                    show.push("ssh_remove");
                }
            }
        }
        step => {
            let (head, what) = match step {
                Step::Switch(true) => (t("เปิดการเข้าดูแลทาง SSH", "Turn SSH access on"), t("เปิดพอร์ต 22 กุญแจในรายการเข้าเครื่องนี้ได้ในฐานะผู้ดูแล (root)", "Port 22 opens: the keys listed may come in as root")),
                Step::Switch(false) => (t("ปิดการเข้าดูแลทาง SSH", "Turn SSH access off"), t("ปิดพอร์ต 22 ไม่มีใครเข้าทาง SSH ได้ กุญแจยังอยู่สำหรับครั้งหน้า", "Port 22 closes: nobody can come in. The keys stay for next time")),
                Step::Remove => (t("เอากุญแจออก", "Remove a key"), String::new()),
                Step::Make => (t("สร้างกุญแจใหม่ลง USB", "Make a key on a USB drive"), String::new()),
                _ => (t("เพิ่มกุญแจจากไฟล์ .pub", "Add a key from a .pub file"), String::new()),
            };
            l.set_text("sec_ssh_step", head);
            show.push("sec_ssh_step");
            if !what.is_empty() {
                l.set_text("ssh_what", what);
                show.push("ssh_what");
            }
            if step == Step::Remove {
                let chosen = l.chosen("ssh_keys").map(|r| format!("{} ({})", r.words, r.id));
                l.set_text("ssh_what", format!("{} {}", t("จะเอาออก:", "To remove:"), chosen.unwrap_or_default()));
                show.push("ssh_what");
            }
            if step == Step::Make {
                show.extend(["ssh_drive", "ssh_phrase", "ssh_phrase2", "ssh_phrase_note"]);
            }
            if step == Step::Add {
                show.push("ssh_pubs");
            }
            if !s.busy {
                show.extend(["ssh_go", "ssh_back"]);
                if s.ask_password {
                    show.push("ssh_pass");
                }
            }
        }
    }
    let note = if !s.may && s.note.is_empty() { t("เฉพาะเจ้าของเครื่อง (กลุ่ม wheel) เปลี่ยนการเข้าทาง SSH ได้", "Only the computer's owners (the group wheel) may change SSH access") } else { s.note.clone() };
    l.set_text("ssh_note", note);
    for id in PAGE {
        if !show.contains(id) {
            l.hidden.insert(id.to_string());
        }
    }
}

/// A change asked of `phai_ssh::access`, with what it needs.
#[derive(Debug, Clone)]
enum Job {
    State,
    Switch(bool),
    Make { drive: String, passphrase: String },
    AddFile(String),
    Remove(String),
}

/// The page's work: its state, and the one job running.
#[derive(Default)]
pub struct Ssh {
    pub shown: Shown,
    rx: Option<std::sync::mpsc::Receiver<Result<(Seen, [String; 2]), String>>>,
}

/// Every password box of the page emptied.
fn forget(l: &mut Live) {
    for id in ["ssh_pass", "ssh_phrase", "ssh_phrase2"] {
        if let Some(e) = l.edits.get_mut(id) {
            // written over before it goes
            let n = e.text.len();
            e.text.clear();
            e.text.extend(std::iter::repeat_n(' ', n));
        }
        l.edits.remove(id);
    }
}

impl Ssh {
    /// The page opened: back to its start, the state asked.
    pub fn open(&mut self, may: bool, l: &mut Live) {
        forget(l);
        self.shown.step = Step::Start;
        self.shown.note.clear();
        self.shown.may = may;
        self.shown.keys = false;
        self.run(Job::State, "", "");
    }

    /// The state read again, when nothing is being done.
    pub fn look(&mut self) {
        if self.rx.is_none() && !self.shown.busy {
            self.run(Job::State, "", "");
        }
    }

    /// A button pressed by `login` (the person signed in).
    pub fn act(&mut self, a: SshAct, l: &mut Live, login: &str) {
        self.act_in(a, l, login);
        // letting someone in asks the password, unless it was typed in this session's last 15 minutes;
        // closing the door (off, remove) never does
        let lets_in = matches!(self.shown.step, Step::Switch(true) | Step::Make | Step::Add);
        if a != SshAct::Go {
            self.shown.ask_password = lets_in && !crate::confirm::fresh(login);
            if self.shown.ask_password && self.shown.step != Step::Make {
                l.focus = Some("ssh_pass".into());
            }
        }
    }

    fn act_in(&mut self, a: SshAct, l: &mut Live, login: &str) {
        let en = l.english();
        let t = |th: &str, e: &str| if en { e.to_string() } else { th.to_string() };
        if self.shown.busy {
            return;
        }
        self.shown.note.clear();
        match a {
            SshAct::Switch => {
                let on = self.shown.seen.as_ref().is_some_and(|s| s.on);
                // the switch shows what is, until the change is confirmed
                self.shown.step = Step::Switch(!on);
            }
            SshAct::Make => {
                self.shown.step = Step::Make;
                l.focus = Some("ssh_phrase".into());
                if self.shown.seen.as_ref().is_some_and(|s| s.drives.is_empty()) {
                    self.shown.note = t("เสียบ USB ที่จะเก็บกุญแจ แล้วกดสร้างกุญแจใหม่อีกครั้ง", "Put in the USB drive to keep the key on, then press Make a key again");
                    self.shown.step = Step::Start;
                }
            }
            SshAct::Add => {
                self.shown.step = Step::Add;
                self.run(Job::State, "", "");
            }
            SshAct::Remove => {
                if l.chosen("ssh_keys").is_none() {
                    self.shown.note = t("เลือกกุญแจที่จะเอาออกก่อน", "Choose the key to remove first");
                } else {
                    self.shown.step = Step::Remove;
                }
            }
            SshAct::Keys => self.shown.keys = true,
            SshAct::Home => {
                forget(l);
                self.shown.keys = false;
                self.shown.step = Step::Start;
            }
            SshAct::Back => {
                forget(l);
                self.shown.step = Step::Start;
            }
            SshAct::Go => {
                let pass = if self.shown.ask_password { l.edits.get("ssh_pass").map(|e| e.text.clone()).unwrap_or_default() } else { String::new() };
                if self.shown.ask_password && pass.is_empty() {
                    self.shown.note = t("ใส่รหัสผ่านของคุณ", "Type your password");
                    l.focus = Some("ssh_pass".into());
                    return;
                }
                let job = match self.shown.step {
                    Step::Start => return,
                    Step::Switch(on) => Job::Switch(on),
                    Step::Remove => match l.chosen("ssh_keys") {
                        Some(r) => Job::Remove(r.id.clone()),
                        None => return,
                    },
                    Step::Add => match l.chosen("ssh_pubs") {
                        Some(r) => Job::AddFile(r.id.clone()),
                        None => {
                            self.shown.note = t("เลือกไฟล์ .pub ก่อน", "Choose a .pub file first");
                            return;
                        }
                    },
                    Step::Make => {
                        let p1 = l.edits.get("ssh_phrase").map(|e| e.text.clone()).unwrap_or_default();
                        let p2 = l.edits.get("ssh_phrase2").map(|e| e.text.clone()).unwrap_or_default();
                        let drive = self.shown.seen.as_ref().and_then(|s| s.drives.get(l.combos.get("ssh_drive").and_then(|c| c.chosen).unwrap_or(0)).cloned());
                        let why = if p1.chars().count() < phai_ssh::access::PASSPHRASE_MIN {
                            Some(t("รหัสผ่านของกุญแจต้องยาวอย่างน้อย 8 ตัว", "The key's passphrase needs at least 8 characters"))
                        } else if p1 != p2 {
                            Some(t("รหัสผ่านของกุญแจสองช่องไม่ตรงกัน", "The two passphrases are not the same"))
                        } else if !pass.is_empty() && p1 == pass {
                            Some(t("ตั้งรหัสผ่านของกุญแจให้ต่างจากรหัสผ่านของคุณ", "Make the key's passphrase different from your password"))
                        } else if drive.is_none() {
                            Some(t("ไม่พบ USB เสียบ USB แล้วลองอีกครั้ง", "No USB drive: put one in and try again"))
                        } else {
                            None
                        };
                        if let Some(w) = why {
                            self.shown.note = w;
                            return;
                        }
                        Job::Make { drive: drive.unwrap_or_default(), passphrase: p1 }
                    }
                };
                // the passwords are not kept on the screen
                forget(l);
                l.focus = None;
                let doing = match &job {
                    Job::Switch(true) => t("กำลังเปิด…", "Turning on…"),
                    Job::Switch(false) => t("กำลังปิด…", "Turning off…"),
                    Job::Make { .. } => t("กำลังสร้างกุญแจและบันทึกลง USB…", "Making the key and writing it to the USB drive…"),
                    Job::AddFile(_) => t("กำลังเพิ่มกุญแจ…", "Adding the key…"),
                    _ => t("กำลังเอากุญแจออก…", "Removing the key…"),
                };
                self.shown.note = doing;
                self.run(job, login, &pass);
            }
        }
    }

    /// `job` on a thread; [`Ssh::tick`] takes its answer.
    fn run(&mut self, job: Job, login: &str, password: &str) {
        if self.rx.is_some() {
            return;
        }
        let state = matches!(job, Job::State);
        self.shown.busy = !state;
        let (tx, rx) = std::sync::mpsc::channel();
        self.rx = Some(rx);
        let (login, password) = (login.to_string(), password.to_string());
        std::thread::spawn(move || {
            let _ = tx.send(work(job, &login, &password));
        });
    }

    /// The job's answer, when it came: true when the page changed.
    pub fn tick(&mut self, en: bool) -> bool {
        let Some(rx) = &self.rx else { return false };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("the work stopped".into()),
        };
        self.rx = None;
        let was_busy = self.shown.busy;
        self.shown.busy = false;
        match r {
            Ok((seen, said)) => {
                self.shown.seen = Some(seen);
                if was_busy {
                    self.shown.step = Step::Start;
                    let [th, eng] = said;
                    self.shown.note = if en { eng } else { th };
                }
            }
            Err(e) => {
                // "refused (English) | Thai": the half in the desktop's language
                let (eng, th) = e.split_once(" | ").map(|(a, b)| (a.trim_start_matches("refused (").trim_end_matches(')').to_string(), b.to_string())).unwrap_or((e.clone(), "ทำไม่สำเร็จ ลองอีกครั้ง".into()));
                self.shown.note = if en { eng } else { th };
            }
        }
        true
    }
}

/// What the person is told after a change, in Thai and in English.
fn said(job: &Job, v: &Value) -> [String; 2] {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match job {
        Job::Switch(true) => ["เปิดแล้ว ผู้ช่วยตรวจลายนิ้วมือของเครื่องให้ตรงก่อนเข้าครั้งแรก".into(), "Turned on. The helper checks this computer's fingerprint before coming in the first time".into()],
        Job::Switch(false) => ["ปิดแล้ว พอร์ต 22 ปิด".into(), "Turned off, port 22 closed".into()],
        Job::Make { .. } => [
            format!("สร้างแล้ว {} บันทึกลง {} ส่ง USB ให้ผู้ช่วยพร้อมรหัสผ่านของกุญแจแยกกัน แล้วเก็บ USB ไว้ให้ดี", s("fingerprint"), s("private")),
            format!("Made {}, written to {}. Give the helper the USB drive and the key's passphrase separately, and keep the drive safe", s("fingerprint"), s("private")),
        ],
        Job::AddFile(_) => [format!("เพิ่มแล้ว {} {}", s("name"), s("fingerprint")), format!("Added {} {}", s("name"), s("fingerprint"))],
        Job::Remove(_) => [format!("เอาออกแล้ว {} {}", s("name"), s("fingerprint")), format!("Removed {} {}", s("name"), s("fingerprint"))],
        Job::State => [String::new(), String::new()],
    }
}

/// One job, asked of phaid where it runs, else done here; the state after it.
fn work(job: Job, login: &str, password: &str) -> Result<(Seen, [String; 2]), String> {
    let (cmd, mut args): (&str, Vec<(String, Value)>) = match &job {
        Job::State => ("ssh-state", vec![]),
        Job::Switch(true) => ("ssh-on", vec![]),
        Job::Switch(false) => ("ssh-off", vec![]),
        Job::Make { drive, passphrase } => ("ssh-key-make", vec![("to".into(), Value::from(drive.as_str())), ("passphrase".into(), Value::from(passphrase.as_str()))]),
        Job::AddFile(f) => ("ssh-key-add", vec![("file".into(), Value::from(f.as_str()))]),
        Job::Remove(fp) => ("ssh-key-remove", vec![("fingerprint".into(), Value::from(fp.as_str()))]),
    };
    if !matches!(job, Job::State) {
        args.push(("login".into(), Value::from(login)));
        if !password.is_empty() {
            args.push(("password".into(), Value::from(password)));
        } else if matches!(job, Job::Switch(true) | Job::Make { .. } | Job::AddFile(_)) {
            // typed in this session's last 15 minutes (confirm.rs): said by this root process only
            args.push(("confirmed".into(), Value::from(true)));
        }
    }
    let done = ask(cmd, args)?;
    if !password.is_empty() {
        crate::confirm::remember(login);
    }
    let state = ask("ssh-state", vec![])?;
    Ok((seen_from(&state), said(&job, &done)))
}

/// phaid's answer: the one way on both editions (phaid runs on each, its socket root's alone).
fn ask(cmd: &str, args: Vec<(String, Value)>) -> Result<Value, String> {
    #[cfg(unix)]
    {
        let wait = if cmd == "ssh-key-make" { 120 } else { 30 };
        phai_ipc::call_with(cmd, args, Some(std::time::Duration::from_secs(wait))).map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Err(format!("{cmd}: on Linux only"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen() -> Seen {
        Seen {
            on: true,
            here: true,
            host: "SHA256:host".into(),
            password: false,
            keys: vec![("SHA256:aaa".into(), "Ed25519".into(), "ช่างสมชาย".into(), true), ("SHA256:bbb".into(), "RSA".into(), "".into(), false)],
            drives: vec!["/media/rung/USB".into()],
            pubs: vec![("/media/rung/USB/helper.pub".into(), "SHA256:ccc".into())],
        }
    }

    fn page(s: &Shown) -> Live {
        let mut l = Live::default();
        refresh(&mut l, s, false);
        l
    }

    #[test]
    fn each_step_shows_its_own_parts() {
        let mut s = Shown { seen: Some(seen()), may: true, keys: true, ..Default::default() };
        let l = page(&s);
        assert!(l.checked.contains("ssh_switch"));
        for id in ["ssh_switch", "ssh_keys", "ssh_make", "ssh_add", "ssh_remove"] {
            assert!(!l.hidden.contains(id), "{id}");
        }
        for id in ["ssh_pass", "ssh_go", "ssh_phrase", "ssh_pubs", "sec_ssh_step"] {
            assert!(l.hidden.contains(id), "{id}");
        }
        assert_eq!(l.lists["ssh_keys"].rows.len(), 2);
        assert!(l.text["sec_ssh_keys"].contains("2 จาก 16"));
        assert!(l.text["ssh_host"].contains("SHA256:host"));
        s.step = Step::Make;
        s.ask_password = true;
        let l = page(&s);
        for id in ["ssh_drive", "ssh_phrase", "ssh_phrase2", "ssh_pass", "ssh_go", "ssh_back"] {
            assert!(!l.hidden.contains(id), "{id}");
        }
        assert!(l.hidden.contains("ssh_keys") && l.hidden.contains("ssh_make") && l.hidden.contains("ssh_switch"), "the keys' place is the step's");
        s.step = Step::Add;
        let l = page(&s);
        assert!(!l.hidden.contains("ssh_pubs") && l.hidden.contains("ssh_phrase"));
        assert_eq!(l.lists["ssh_pubs"].chosen, Some(0), "the only file chosen");
        s.step = Step::Switch(false);
        let l = page(&s);
        assert!(l.text["ssh_what"].contains("ปิดพอร์ต 22"));
        // busy: nothing to press
        s.busy = true;
        let l = page(&s);
        assert!(l.hidden.contains("ssh_go") && l.hidden.contains("ssh_pass"));
        // someone who may not: told why, nothing to press
        let s = Shown { seen: Some(seen()), may: false, keys: true, ..Default::default() };
        let l = page(&s);
        assert!(l.hidden.contains("ssh_switch") && l.hidden.contains("ssh_make"));
        assert!(l.text["ssh_note"].contains("wheel"));
    }

    /// The page opens on the simple part; the keys' part is a press away and back.
    #[test]
    fn the_simple_part_first() {
        for id in crate::helper_ask::PAGE {
            assert!(PAGE.contains(id), "{id}");
        }
        let mut ssh = Ssh { shown: Shown { seen: Some(seen()), may: true, ..Default::default() }, rx: None };
        let mut l = page(&ssh.shown);
        for id in ["ssh_switch", "ssh_keys", "ssh_make", "ssh_pass", "ssh_home"] {
            assert!(l.hidden.contains(id), "{id}");
        }
        assert!(!l.hidden.contains("door_switch"));
        ssh.act(SshAct::Keys, &mut l, "rung");
        let mut l = page(&ssh.shown);
        assert!(l.hidden.contains("door_switch") && l.hidden.contains("door_cmd") && !l.hidden.contains("ssh_keys") && !l.hidden.contains("ssh_home"));
        ssh.act(SshAct::Home, &mut l, "rung");
        assert!(!page(&ssh.shown).hidden.contains("door_keys"));
    }

    #[test]
    fn the_password_is_asked_and_never_kept() {
        crate::confirm::forget();
        let both = Shown { seen: Some(Seen { password: true, ..seen() }), keys: true, ..Default::default() };
        assert!(page(&both).text["ssh_line0"].contains("รหัสผ่าน"), "never said by key only when it is not");
        let off = Seen { on: false, ..seen() };
        let mut ssh = Ssh { shown: Shown { seen: Some(off), may: true, keys: true, ..Default::default() }, rx: None };
        let mut l = page(&ssh.shown);
        ssh.act(SshAct::Switch, &mut l, "rung");
        assert_eq!(ssh.shown.step, Step::Switch(true));
        assert!(ssh.shown.ask_password, "turning on asks the password");
        assert!(!page(&ssh.shown).hidden.contains("ssh_pass"));
        ssh.act(SshAct::Go, &mut l, "rung");
        assert!(ssh.shown.note.contains("รหัสผ่าน") && ssh.rx.is_none(), "no password: nothing sent");
        // the key's passphrase checked before anything is sent
        ssh.act(SshAct::Back, &mut l, "rung");
        ssh.act(SshAct::Make, &mut l, "rung");
        for (id, t) in [("ssh_pass", "mine-123"), ("ssh_phrase", "short"), ("ssh_phrase2", "short")] {
            l.edits.entry(id.into()).or_default().text = t.into();
        }
        ssh.act(SshAct::Go, &mut l, "rung");
        assert!(ssh.shown.note.contains("8 ตัว") && ssh.rx.is_none());
        for (id, t) in [("ssh_phrase", "mine-123"), ("ssh_phrase2", "mine-123")] {
            l.edits.entry(id.into()).or_default().text = t.into();
        }
        ssh.act(SshAct::Go, &mut l, "rung");
        assert!(ssh.shown.note.contains("ต่างจากรหัสผ่านของคุณ"), "{}", ssh.shown.note);
        // removing without a key chosen
        ssh.act(SshAct::Back, &mut l, "rung");
        assert!(l.edits.get("ssh_pass").is_none() && l.edits.get("ssh_phrase").is_none(), "the boxes emptied");
        ssh.act(SshAct::Remove, &mut l, "rung");
        assert_eq!(ssh.shown.step, Step::Start);
        // removing a key or turning off closes the door: no password box
        l.lists.get_mut("ssh_keys").unwrap().chosen = Some(0);
        ssh.act(SshAct::Remove, &mut l, "rung");
        assert_eq!(ssh.shown.step, Step::Remove);
        assert!(!ssh.shown.ask_password && page(&ssh.shown).hidden.contains("ssh_pass"));
    }

    /// Every answer has its English (2026-12-23: an English machine said "เปิดแล้ว" after SSH was turned on).
    #[test]
    fn every_answer_in_both_languages() {
        let v = phai_json::parse(r#"{"fingerprint":"SHA256:x","private":"/media/u/k","name":"a"}"#).unwrap();
        let thai = |s: &str| s.chars().any(|c| ('\u{0E01}'..='\u{0E5B}').contains(&c));
        let make = Job::Make { drive: "/media/u".into(), passphrase: "x".into() };
        for j in [Job::Switch(true), Job::Switch(false), make, Job::AddFile("f".into()), Job::Remove("SHA256:x".into())] {
            let [th, en] = said(&j, &v);
            assert!(thai(&th) && !en.is_empty() && !thai(&en), "{th} | {en}");
        }
    }

    #[test]
    fn phaid_s_answer_read() {
        let v = phai_json::parse(r#"{"on":true,"here":true,"host":"SHA256:h","keys":[{"kind":"ssh-ed25519","kind_words":"Ed25519","name":"a","fingerprint":"SHA256:x","works":true}],"max":16,"drives":["/media/u"],"pubs":[{"file":"/media/u/a.pub","fingerprint":""}]}"#).unwrap();
        let s = seen_from(&v);
        assert!(s.on && s.here && s.host == "SHA256:h");
        assert_eq!(s.keys, vec![("SHA256:x".to_string(), "Ed25519".to_string(), "a".to_string(), true)]);
        assert_eq!(s.drives, ["/media/u"]);
        assert_eq!(s.pubs, vec![("/media/u/a.pub".to_string(), String::new())]);
    }
}
