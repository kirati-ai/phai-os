//! SSH access (การเข้าดูแลเครื่องทาง SSH · SSH access; docs/ssh-access.md): the machine's administrator
//! lets a helper in by SSH, as root, with a key only. Asked from แผงควบคุม › ระบบ (phai-display on the
//! Desktop, which runs as root and has no phaid; phaid's `ssh-*` commands on the Server) and from the
//! Server's /phai/ pages. Everything a change does is here, once, for all of them:
//!
//! - **On / off**: phai-ssh linked into the default runlevel (or the link taken away), its service file
//!   written when the machine has none (a Desktop), `phai-init reload` to start or stop it, then
//!   `phai-fw refresh phai-ssh`, so port 22 is open exactly while it runs (firewall.conf's `on phai-ssh`).
//!   In by key only: with no sshd_config (a Desktop) one is written that says so, and one that says
//!   nothing of passwords (the package's own, on an installed Server) is made to say no, as sshd's
//!   default is yes. Only a person's own choice (`PasswordAuthentication yes`, from the Server's window) is left.
//! - **Root's keys** (/root/.ssh/authorized_keys, at most [`MAX_KEYS`]): a key made here (Ed25519 from the
//!   kernel's random bytes; its private half written only to a USB drive, sealed with the person's
//!   passphrase in OpenSSH's own format, never kept on the machine and never shown), a `.pub` read from a
//!   USB drive (checked by `authorized::check_with` under [`Rules::ROOT`]), a key taken away by its
//!   fingerprint.
//! - **Who may**: every change is asked by a person in the group wheel, with their own password typed
//!   again and checked against /etc/shadow ([`Allowed::local`]); a wrong one waits longer each time.
//! - **The log** (/var/log/phai-ssh-access.log): who, what, which key's fingerprint; never a password,
//!   a passphrase or a private key.
//!
//! What if... (each answered in the code below and its tests)
//! - someone at the screen of an unlocked machine: they need the person's own password;
//! - a script or another program: phaid's socket is root's only, and phai-display does this in its own
//!   process; the Server's pages ask for the password again too;
//! - a malicious `.pub` on a stick: at most 16 KiB read, one line, a known kind, the key inside whole and
//!   of the kind outside, RSA 3072 bits or more, a point on its curve, its name without control
//!   characters; a link or a path out of the drive is refused;
//! - the drive is pulled out half way: the files are read back, and on any failure the half-written
//!   files are removed and the key is not installed;
//! - the same name on the stick: never written over (a number is added);
//! - the 17th key: refused; the same key twice: refused;
//! - the machine has no phai-ssh: on is refused, said;
//! - phai-init or phai-fw cannot be run (a machine still on OpenRC): the link is made, and the answer says
//!   it starts at the next boot.

use crate::authorized::{self, Key, Refused, Rules};
use crate::keys::{fingerprint_of, HostKey};
use std::path::{Path, PathBuf};

/// The most keys root's authorized_keys holds through SSH access.
pub const MAX_KEYS: usize = 16;

/// The shortest passphrase for a key made here.
pub const PASSPHRASE_MIN: usize = 8;

/// The service's name (its runlevel link, its file in /etc/phai/services, firewall.conf's `on`).
pub const SERVICE: &str = "phai-ssh";

/// The service file written on a machine that has none (the Desktop's CD carries none).
pub const SERVICE_FILE: &str = "# Phai's SSH (ร6), turned on by SSH access (แผงควบคุม › ระบบ)\nrun = /usr/local/bin/phai-ssh\n# port 22 is open only while this service is linked in a runlevel (firewall.conf's `on phai-ssh`)\nbefore = /usr/local/bin/phai-fw refresh phai-ssh\n";

/// sshd_config written when a machine has none, as SSH access turns on: nobody in by password.
pub const KEY_ONLY_CONFIG: &str = "# Written by SSH access (แผงควบคุม › ระบบ): in by key only, root by key only\nPermitRootLogin prohibit-password\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n";

/// The machine's files, under `root` ("/" on the machine; a folder in tests), and what a change runs.
pub struct Machine {
    pub root: PathBuf,
    /// `n` random bytes from the kernel (`server::random` on Linux).
    pub random: fn(usize) -> Vec<u8>,
    /// A program run after a change (`phai-init reload`, `phai-fw refresh phai-ssh`): its output, or why not.
    pub run: fn(&[&str]) -> Result<String, String>,
    /// Seconds since 1970 (the log's time, the key's date, shadow's expiry).
    pub now: fn() -> u64,
    /// Waits after a wrong password ([`Allowed::local`]); tests do not wait.
    pub pause: fn(std::time::Duration),
}

impl Machine {
    /// The machine itself (Linux): "/", the kernel's random bytes, programs run for real.
    #[cfg(target_os = "linux")]
    pub fn this() -> Machine {
        Machine { root: PathBuf::from("/"), random: crate::server::random, run: run_program, now: now_secs, pause: std::thread::sleep }
    }

    fn at(&self, p: &str) -> PathBuf {
        self.root.join(p.trim_start_matches('/'))
    }

    fn read(&self, p: &str) -> String {
        std::fs::read_to_string(self.at(p)).unwrap_or_default()
    }
}

/// Seconds since 1970 by the machine's clock.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A program run with a short PATH, its output or why not.
pub fn run_program(argv: &[&str]) -> Result<String, String> {
    let (prog, args) = argv.split_first().ok_or("nothing to run")?;
    let o = std::process::Command::new(prog).args(args).env("PATH", "/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin").output().map_err(|e| format!("{prog}: {e}"))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        Err(format!("{prog}: {}", String::from_utf8_lossy(&o.stderr).trim()))
    }
}

/// Why a change was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denied {
    /// The person is not one of the machine's administrators (the group wheel).
    NotAdmin,
    /// Their password, typed again, is not theirs.
    WrongPassword,
    /// A key not let in, or not found.
    Key(Refused),
    /// The passphrase is shorter than [`PASSPHRASE_MIN`].
    ShortPassphrase,
    /// No such USB drive, or the file is not on one.
    NoDrive,
    /// This machine has no phai-ssh.
    NoProgram,
    /// Something failed on the machine (English, for the log).
    Failed(String),
}

impl Denied {
    pub fn th(&self) -> String {
        match self {
            Denied::NotAdmin => "ต้องเป็นผู้ดูแลเครื่องจึงจะเปลี่ยนได้".into(),
            Denied::WrongPassword => "รหัสผ่านไม่ถูก ลองใหม่อีกครั้ง".into(),
            Denied::Key(r) => r.th().into(),
            Denied::ShortPassphrase => format!("รหัสผ่านของกุญแจต้องยาวอย่างน้อย {PASSPHRASE_MIN} ตัว"),
            Denied::NoDrive => "ไม่พบ USB เสียบ USB แล้วลองอีกครั้ง".into(),
            Denied::NoProgram => "เครื่องนี้ไม่มีโปรแกรม SSH ของไผ่ (phai-ssh) อัปเดตเครื่องก่อน".into(),
            Denied::Failed(_) => "ทำไม่สำเร็จ ลองอีกครั้ง".into(),
        }
    }

    pub fn en(&self) -> String {
        match self {
            Denied::NotAdmin => "Only the machine's administrators may change this".into(),
            Denied::WrongPassword => "Wrong password: try again".into(),
            Denied::Key(r) => r.en().into(),
            Denied::ShortPassphrase => format!("The key's passphrase needs at least {PASSPHRASE_MIN} characters"),
            Denied::NoDrive => "No USB drive: put one in and try again".into(),
            Denied::NoProgram => "This machine has no phai-ssh: update it first".into(),
            Denied::Failed(e) => format!("Failed: {e}"),
        }
    }
}

/// A person allowed to change SSH access: one of the machine's administrators, whose password was
/// typed again for what lets someone in (on, a key made or added), at most 15 minutes before in the
/// same session (docs/security.md 4 ข้อ 10). Only [`Allowed::local`], [`Allowed::vouched`] and
/// [`Allowed::member`] make one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    login: String,
}

/// Wrong passwords in a row, for the growing wait.
static WRONG: std::sync::Mutex<u32> = std::sync::Mutex::new(0);

impl Allowed {
    /// `login` is in the group wheel (/etc/group, its primary group or a member) and `password` is
    /// theirs (/etc/shadow: not locked, not expired, the hash checked). A wrong password waits 1 s,
    /// then 2, 4, up to 8 s, so guessing at the screen is slow; a right one resets the wait.
    pub fn local(m: &Machine, login: &str, password: &str) -> Result<Allowed, Denied> {
        let passwd = m.read("/etc/passwd");
        let user = crate::auth::find_user(&passwd, login).filter(|u| !login.is_empty() && u.uid != 0);
        let admin = user.as_ref().is_some_and(|u| crate::auth::groups_of(&m.read("/etc/group"), u).iter().any(|g| g == "wheel"));
        let shadow = m.read("/etc/shadow");
        let entry = crate::auth::shadow_entry(&shadow, login);
        let today = (m.now)() / 86_400;
        let usable = entry.as_ref().filter(|e| !crate::auth::locked(&e.hash) && !e.expired(today) && e.hash.starts_with('$'));
        // the hash is checked even when there is none to check, so the time does not tell who is real
        let hash = usable.map(|e| e.hash.as_str()).unwrap_or(crate::auth::STAND_IN_HASH);
        let right = password.len() <= 1024 && phai_crypto::shacrypt::verify(password.as_bytes(), hash) && usable.is_some();
        if !right {
            let n = {
                let mut w = WRONG.lock().unwrap_or_else(|e| e.into_inner());
                *w = w.saturating_add(1);
                *w
            };
            (m.pause)(std::time::Duration::from_secs(1u64 << (n - 1).min(3)));
            return Err(Denied::WrongPassword);
        }
        *WRONG.lock().unwrap_or_else(|e| e.into_inner()) = 0;
        if !admin {
            return Err(Denied::NotAdmin);
        }
        Ok(Allowed { login: login.to_string() })
    }

    /// A person the caller has itself checked the same way: an administrator whose password it has
    /// just checked again (the Server's pages, through the office's directory). Never for a person
    /// whose password was not asked for this change.
    pub fn vouched(login: &str) -> Allowed {
        Allowed { login: login.to_string() }
    }

    /// One of the machine's administrators (the group wheel), with no password asked now: for what
    /// only closes the door (turning it off, removing a key), or when the screen's session had the
    /// password typed within 15 minutes (the owner, 2026-12-21: "ถ้าเข้าเป็นผู้ดูแลเครื่องแล้ว ทำไมต้องใส่
    /// password อีก").
    pub fn member(m: &Machine, login: &str) -> Result<Allowed, Denied> {
        let user = crate::auth::find_user(&m.read("/etc/passwd"), login).filter(|u| !login.is_empty() && u.uid != 0);
        match user {
            Some(u) if crate::auth::groups_of(&m.read("/etc/group"), &u).iter().any(|g| g == "wheel") => Ok(Allowed { login: login.to_string() }),
            _ => Err(Denied::NotAdmin),
        }
    }

    pub fn login(&self) -> &str {
        &self.login
    }
}

/// SSH access now.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// phai-ssh is linked in the default runlevel (so it runs, and port 22 is open).
    pub on: bool,
    /// The machine has phai-ssh.
    pub here: bool,
    /// The host key's fingerprint (SHA256:...), the one phai-ssh shows; None before its first start.
    pub host: Option<String>,
    /// root's keys.
    pub keys: Vec<Key>,
    /// People may come in by their password too (sshd_config says so): the pages must not say "by key only".
    pub password: bool,
}

const LINK: &str = "/etc/runlevels/default/phai-ssh";
const SERVICE_PATH: &str = "/etc/phai/services/phai-ssh";
const PROGRAM: &str = "/usr/local/bin/phai-ssh";
const KEYS: &str = "/root/.ssh/authorized_keys";
const CONFIG: &str = "/etc/ssh/sshd_config";
/// The log of every change.
pub const LOG: &str = "/var/log/phai-ssh-access.log";
/// The host keys phai-ssh uses, the first that is there (OpenSSH's, then Phai's own).
pub const HOST_KEYS: [&str; 2] = ["/etc/ssh/ssh_host_ed25519_key", "/etc/phai/ssh_host_ed25519_key"];

/// Written while phai-ssh runs only for a helper let in at the screen (door.rs): SSH access itself is off, so no
/// key and no password is taken. On the disk, so a machine that lost its power shuts the way in as it starts.
const DOOR_ONLY: &str = "/etc/phai/ssh-door-only";

/// phai-ssh runs only for the door.
pub fn door_only(m: &Machine) -> bool {
    m.at(DOOR_ONLY).exists()
}

/// The owner opens the door to a helper: phai-ssh started for it alone when SSH access is off. It lets nobody in
/// by itself, so the administrator's password is asked at อนุญาต, not here. The caller then says `open` to phai-ssh.
pub fn door_start(m: &Machine, who: &Allowed) -> Result<(), Denied> {
    if std::fs::symlink_metadata(m.at(LINK)).is_err() {
        if !m.at(PROGRAM).is_file() {
            return Err(Denied::NoProgram);
        }
        let mark = m.at(DOOR_ONLY);
        let _ = std::fs::create_dir_all(mark.parent().unwrap());
        let _ = std::fs::remove_file(&mark);
        write_new(&mark, b"", 0o600).map_err(|e| Denied::Failed(format!("{DOOR_ONLY}: {e}")))?;
        if let Err(e) = start(m) {
            let _ = std::fs::remove_file(m.at(LINK));
            return Err(e);
        }
    }
    log(m, &who.login, "the door is open to a helper");
    Ok(())
}

/// The door shut: phai-ssh stopped and port 22 closed when they were there only for it. The mark stays, so no key
/// is taken in the moment before it stops, and one cut off half way is finished at the next start; turning SSH
/// access on takes it away.
pub fn door_end(m: &Machine, by: &str) {
    log(m, by, "the door is shut");
    if door_only(m) {
        let _ = std::fs::remove_file(m.at(LINK));
        if m.at("/usr/local/bin/phai-fw").is_file() {
            let _ = (m.run)(&["phai-fw", "refresh", SERVICE]);
        }
        let _ = (m.run)(&["phai-init", "reload"]);
    }
}

/// A line of the log about the door: `by` who, or phai-ssh itself.
pub fn log_door(m: &Machine, by: &str, what: &str) {
    log(m, by, what);
}

/// What SSH access is now.
pub fn state(m: &Machine) -> State {
    State {
        on: !door_only(m) && std::fs::symlink_metadata(m.at(LINK)).is_ok(),
        here: m.at(PROGRAM).is_file(),
        host: HOST_KEYS.iter().find_map(|p| HostKey::from_openssh(&m.read(p))).map(|k| k.fingerprint()),
        keys: authorized::list(&m.read(KEYS)),
        password: crate::auth::policy(&m.read(CONFIG)).password,
    }
}

/// Does this sshd_config itself say, for everyone (before any `Match`), whether passwords let people in?
fn says_password(config: &str) -> bool {
    config
        .lines()
        .map(|l| l.trim().split(|c: char| c.is_whitespace() || c == '=').next().unwrap_or("").to_ascii_lowercase())
        .take_while(|k| k != "match")
        .any(|k| k == "passwordauthentication")
}

/// phai-ssh's host key: OpenSSH's when it is there (clients see the key they already know), else
/// Phai's own, made the first time (0600, never over one). Lifted from phai-ssh's main.rs, which
/// calls it at its start; SSH access calls it as it turns on, so the fingerprint is shown at once.
pub fn host_key(m: &Machine) -> Result<HostKey, String> {
    for path in HOST_KEYS {
        let p = m.at(path);
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // as sshd: a host key anyone but root may read, or change, is not used (it may be known)
            if meta.file_type().is_symlink() || (m.root == Path::new("/") && meta.uid() != 0) || meta.mode() & 0o077 != 0 {
                return Err(format!("{path}: readable or writable by others than root (chmod 600, chown root): not used"));
            }
        }
        #[cfg(not(unix))]
        if meta.file_type().is_symlink() {
            return Err(format!("{path}: a link: not used"));
        }
        if let Ok(t) = std::fs::read_to_string(&p) {
            return HostKey::from_openssh(&t).ok_or_else(|| format!("{path}: not an unencrypted ed25519 key"));
        }
    }
    let seed: [u8; 32] = (m.random)(32).try_into().map_err(|_| "no random bytes")?;
    let k = HostKey::from_seed(seed);
    let check = u32::from_be_bytes((m.random)(4).try_into().map_err(|_| "no random bytes")?);
    let path = m.at(HOST_KEYS[1]);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    write_new(&path, k.to_openssh("phai-ssh host key", check).as_bytes(), 0o600).map_err(|e| format!("{}: {e}", HOST_KEYS[1]))?;
    Ok(k)
}

/// One line of the log: the time (UTC), who, what. Never a secret.
fn log(m: &Machine, who: &str, what: &str) {
    use std::io::Write;
    let line: String = format!("{} {} {}", iso_time((m.now)()), who, what).chars().filter(|c| !c.is_control()).collect();
    let path = m.at(LOG);
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    // kept small: past 1 MiB the older half goes
    if std::fs::metadata(&path).is_ok_and(|md| md.len() > 1 << 20) {
        if let Ok(t) = std::fs::read_to_string(&path) {
            let keep = t.char_indices().find(|(i, c)| *i >= t.len() / 2 && *c == '\n').map(|(i, _)| i + 1).unwrap_or(0);
            let _ = std::fs::write(&path, &t[keep..]);
        }
    }
    let mut o = std::fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    if let Ok(mut f) = o.open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

/// 2026-12-21T09:30:00Z from seconds since 1970 (the civil calendar of Howard Hinnant's days_from_civil, backwards).
pub fn iso_time(secs: u64) -> String {
    let (y, mo, d) = civil(secs / 86_400);
    let s = secs % 86_400;
    format!("{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

fn civil(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(mo <= 2), mo, d)
}

/// SSH access turned on or off.
pub fn switch(m: &Machine, who: &Allowed, on: bool) -> Result<(State, String), Denied> {
    // turned on for good, or off: no longer only for a helper at the door
    let link = m.at(LINK);
    let notes = if on {
        let notes = start(m)?;
        let _ = std::fs::remove_file(m.at(DOOR_ONLY));
        notes
    } else {
        if std::fs::symlink_metadata(&link).is_ok() {
            std::fs::remove_file(&link).map_err(|e| Denied::Failed(format!("{LINK}: {e}")))?;
        }
        reload(m)
    };
    let s = state(m);
    log(m, &who.login, &format!("ssh {} (host key {})", if on { "on" } else { "off" }, s.host.as_deref().unwrap_or("none yet")));
    Ok((s, notes.join("; ")))
}

/// phai-ssh made ready and linked into the default runlevel, then started.
fn start(m: &Machine) -> Result<Vec<String>, Denied> {
    let failed = |e: String| Denied::Failed(e);
    let link = m.at(LINK);
    if !m.at(PROGRAM).is_file() {
        return Err(Denied::NoProgram);
    }
    let file = m.at(SERVICE_PATH);
    if !file.is_file() {
        std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| failed(format!("{SERVICE_PATH}: {e}")))?;
        std::fs::write(&file, SERVICE_FILE).map_err(|e| failed(format!("{SERVICE_PATH}: {e}")))?;
    }
    // a machine with no sshd_config (a Desktop): phai-ssh's defaults would let people in by password
    let config = m.at(CONFIG);
    if !config.exists() {
        std::fs::create_dir_all(config.parent().unwrap()).map_err(|e| failed(format!("{CONFIG}: {e}")))?;
        write_new(&config, KEY_ONLY_CONFIG.as_bytes(), 0o644).map_err(|e| failed(format!("{CONFIG}: {e}")))?;
    } else {
        // one that says nothing of passwords lets them in too: no is written first (the first value
        // wins); one that cannot be read leaves the door shut
        let text = std::fs::read_to_string(&config).map_err(|e| failed(format!("{CONFIG}: {e}")))?;
        if !says_password(&text) {
            let part = config.with_file_name(".sshd_config.part");
            let _ = std::fs::remove_file(&part);
            let new = format!("# SSH access (ตั้งค่าไผ่ › ระบบ): in by key only\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n\n{text}");
            write_new(&part, new.as_bytes(), 0o644).map_err(|e| failed(format!("{CONFIG}: {e}")))?;
            std::fs::rename(&part, &config).map_err(|e| failed(format!("{CONFIG}: {e}")))?;
        }
    }
    host_key(m).map_err(failed)?;
    if std::fs::symlink_metadata(&link).is_err() {
        std::fs::create_dir_all(link.parent().unwrap()).map_err(|e| failed(format!("{LINK}: {e}")))?;
        symlink(&Path::new("/etc/init.d").join(SERVICE), &link).map_err(|e| failed(format!("{LINK}: {e}")))?;
    }
    Ok(reload(m))
}

/// phai-init and phai-fw told; what they could not do.
fn reload(m: &Machine) -> Vec<String> {
    // phai-init starts or stops it; then the firewall opens or closes 22 (only where phai-fw is on)
    let mut notes = vec![];
    if let Err(e) = (m.run)(&["phai-init", "reload"]) {
        notes.push(format!("{e} (it takes effect at the next start)"));
    }
    if m.at("/usr/local/bin/phai-fw").is_file() {
        if let Err(e) = (m.run)(&["phai-fw", "refresh", SERVICE]) {
            notes.push(e);
        }
    }
    notes
}

/// root's keys changed: written whole through a file beside it, 0600, /root/.ssh 0700.
fn write_keys(m: &Machine, text: &str) -> Result<(), Denied> {
    let file = m.at(KEYS);
    let dir = file.parent().unwrap().to_path_buf();
    match std::fs::symlink_metadata(&dir) {
        Ok(md) if md.file_type().is_symlink() || !md.is_dir() => return Err(Denied::Failed("/root/.ssh is not a folder".into())),
        Ok(_) => {}
        Err(_) => std::fs::create_dir_all(&dir).map_err(|e| Denied::Failed(format!("/root/.ssh: {e}")))?,
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let part = dir.join(".authorized_keys.part");
    let _ = std::fs::remove_file(&part);
    write_new(&part, text.as_bytes(), 0o600).map_err(|e| Denied::Failed(format!("{}: {e}", part.display())))?;
    std::fs::rename(&part, &file).map_err(|e| Denied::Failed(format!("{KEYS}: {e}")))
}

/// A key's line added to root's keys under [`Rules::ROOT`]; the key as listed.
fn add_line(m: &Machine, who: &Allowed, line: &str, name: &str, how: &str) -> Result<Key, Denied> {
    let text = m.read(KEYS);
    let out = authorized::add_with(&text, line, name, Rules::ROOT).map_err(Denied::Key)?;
    write_keys(m, &out)?;
    let key = authorized::list(&out).pop().ok_or_else(|| Denied::Failed("the key is not there after writing".into()))?;
    log(m, &who.login, &format!("key added ({how}): {} {} {}", key.kind, key.fingerprint, key.name));
    Ok(key)
}

/// A key pasted (the Server's pages): checked and added.
pub fn add_key_text(m: &Machine, who: &Allowed, text: &str) -> Result<Key, Denied> {
    add_line(m, who, text, "", "typed")
}

/// Whether `file` is inside one of `drives` (after links are followed), and the drive it is on.
fn on_drive<'a>(file: &Path, drives: &'a [PathBuf]) -> Option<&'a PathBuf> {
    let real = std::fs::canonicalize(file).ok()?;
    drives.iter().find(|d| std::fs::canonicalize(d).is_ok_and(|d| real.starts_with(&d) && real != d))
}

/// A `.pub` file on one of the USB `drives` read (at most 16 KiB; a file, on that drive) and added.
pub fn add_key_file(m: &Machine, who: &Allowed, file: &Path, drives: &[PathBuf]) -> Result<Key, Denied> {
    use std::io::Read;
    on_drive(file, drives).ok_or(Denied::NoDrive)?;
    let mut f = std::fs::File::open(file).map_err(|e| Denied::Failed(format!("{}: {e}", file.display())))?;
    if !f.metadata().is_ok_and(|md| md.is_file()) {
        return Err(Denied::Key(Refused::Unreadable));
    }
    let mut bytes = Vec::new();
    f.by_ref().take(authorized::PASTED_MAX as u64 + 1).read_to_end(&mut bytes).map_err(|e| Denied::Failed(e.to_string()))?;
    if bytes.len() > authorized::PASTED_MAX {
        return Err(Denied::Key(Refused::TooLong));
    }
    let text = String::from_utf8(bytes).map_err(|_| Denied::Key(Refused::Unreadable))?;
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    add_line(m, who, &text, &stem, "from a file")
}

/// A key taken away from root's keys by its fingerprint.
pub fn remove_key(m: &Machine, who: &Allowed, fingerprint: &str) -> Result<Key, Denied> {
    let (out, gone) = authorized::remove_fingerprint(&m.read(KEYS), fingerprint).map_err(Denied::Key)?;
    write_keys(m, &out)?;
    log(m, &who.login, &format!("key removed: {} {} {}", gone.kind, gone.fingerprint, gone.name));
    Ok(gone)
}

/// A key made here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub fingerprint: String,
    /// The private key's file on the drive, sealed with the passphrase.
    pub private: PathBuf,
    /// Its `.pub` beside it.
    pub public: PathBuf,
}

/// A file name of letters, digits and hyphens from the machine's name.
fn file_part(name: &str) -> String {
    let s: String = name.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '-' }).take(40).collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "phai".into()
    } else {
        s
    }
}

/// A new key: Ed25519 from the kernel's random bytes, its public half put in root's keys, its private
/// half written to `drive` (one of `drives`) as `phai-<machine>-<date>` sealed with `passphrase`
/// (OpenSSH's format, aes256-ctr under bcrypt_pbkdf), and `.pub` beside it. Read back from the drive
/// and opened with the passphrase before the public half is put in; on any failure nothing stays.
pub fn make_key(m: &Machine, who: &Allowed, passphrase: &str, drive: &Path, drives: &[PathBuf]) -> Result<Made, Denied> {
    if passphrase.chars().count() < PASSPHRASE_MIN {
        return Err(Denied::ShortPassphrase);
    }
    if passphrase.len() > 1024 || passphrase.contains('\n') {
        return Err(Denied::Failed("a passphrase of one line, at most 1024 bytes".into()));
    }
    if !drives.iter().any(|d| d == drive) || !drive.is_dir() {
        return Err(Denied::NoDrive);
    }
    // the 17th is refused before anything is written
    let text = m.read(KEYS);
    if authorized::list(&text).len() >= MAX_KEYS {
        return Err(Denied::Key(Refused::Full));
    }
    let failed = |e: String| Denied::Failed(e);
    let mut seed: [u8; 32] = (m.random)(32).try_into().map_err(|_| failed("no random bytes".into()))?;
    let salt: [u8; 16] = (m.random)(16).try_into().map_err(|_| failed("no random bytes".into()))?;
    let check = u32::from_be_bytes((m.random)(4).try_into().map_err(|_| failed("no random bytes".into()))?);
    let key = HostKey::from_seed(seed);
    phai_crypto::zeroize(&mut seed);
    let host = file_part(&m.read("/etc/hostname"));
    let (y, mo, d) = civil((m.now)() / 86_400);
    let comment = format!("phai-{host}-{y:04}{mo:02}{d:02}");
    let sealed = key.to_openssh_sealed(&comment, passphrase.as_bytes(), &salt, crate::keys::ROUNDS, check).ok_or_else(|| failed("the key could not be sealed".into()))?;
    let public_line = key.public_line(&comment);
    // a name not taken on the drive: phai-host-date, then -2, -3...
    let (private, public) = (1..100)
        .map(|n| if n == 1 { comment.clone() } else { format!("{comment}-{n}") })
        .map(|name| (drive.join(&name), drive.join(format!("{name}.pub"))))
        .find(|(a, b)| std::fs::symlink_metadata(a).is_err() && std::fs::symlink_metadata(b).is_err())
        .ok_or_else(|| failed("99 keys of today on the drive already".into()))?;
    let undo = || {
        let _ = std::fs::remove_file(&private);
        let _ = std::fs::remove_file(&public);
    };
    let written = write_new(&private, sealed.as_bytes(), 0o600).and_then(|_| write_new(&public, format!("{public_line}\n").as_bytes(), 0o644));
    if let Err(e) = written {
        undo();
        return Err(failed(format!("{}: {e}", drive.display())));
    }
    // read back and opened: a drive pulled out half way is not a key made
    let back = std::fs::read_to_string(&private).ok().and_then(|t| HostKey::read_openssh_with(&t, Some(passphrase.as_bytes())).ok());
    if back.map(|k| k.public) != Some(key.public) || std::fs::read_to_string(&public).ok().as_deref().map(str::trim) != Some(public_line.as_str()) {
        undo();
        return Err(failed("the files on the drive are not the same when read back".into()));
    }
    match add_line(m, who, &public_line, &comment, "made here") {
        Ok(k) => Ok(Made { fingerprint: k.fingerprint, private, public }),
        Err(e) => {
            undo();
            Err(e)
        }
    }
}

/// The `.pub` files on the USB `drives` (at their top and one folder down), at most 50, for the
/// person to choose from.
pub fn pub_files(drives: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    let look = |dir: &Path, out: &mut Vec<PathBuf>| {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten().take(1000) {
            let p = e.path();
            if out.len() < 50 && p.extension().is_some_and(|x| x == "pub") && e.file_type().is_ok_and(|t| t.is_file()) {
                out.push(p);
            }
        }
    };
    for d in drives {
        look(d, &mut out);
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten().take(100) {
                if e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.') {
                    look(&e.path(), &mut out);
                }
            }
        }
    }
    out.sort();
    out
}

/// The fingerprint of a public key line (for showing a file before it is added).
pub fn fingerprint_of_line(line: &str) -> Option<String> {
    authorized::check_with(line, Rules::ROOT).ok().map(|(_, blob, _)| fingerprint_of(&blob))
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn symlink(_target: &Path, link: &Path) -> std::io::Result<()> {
    std::fs::write(link, "")
}

/// A new file of `mode` (never over one: create_new, so not through a link either), synced.
fn write_new(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut f = o.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(test)]
mod tests;
