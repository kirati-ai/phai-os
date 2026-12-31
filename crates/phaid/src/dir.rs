//! `phaid`'s directory (docs/directory.md): the commands `dir-show`, `dir-change` and
//! `dir-access` (docs/ipc.md 5).
//!
//! - The directory is `/var/lib/phai/directory.json` (in every backup), written through a new
//!   file renamed over the old one. A file that is not right is not used: phaid says why and
//!   refuses changes until it is put right (or restored), rather than start again empty and
//!   lose the office.
//! - Each change is a line of `/var/lib/phai/directory.log`: the time, who, what (never a
//!   password). At 1 MiB it moves to `directory.log.1`, the one before that is dropped.
//! - After each change, /etc/passwd, /etc/group and /etc/shadow get the directory's lines (ids
//!   20000-59999; every other line kept), each through a new file with the old one's mode and
//!   owner; each share's folders (the share and those its rules name) are made (0750) and given
//!   the POSIX ACLs of their rights (phai_directory::acl). `/etc/phai/no-directory-sync`
//!   leaves the system's files alone (a Desktop, or a test).

#![cfg_attr(not(unix), allow(dead_code))]

use phai_directory::{linux, Change, Directory};
use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Where the directory's files are and where Linux's are.
pub struct Place {
    pub file: PathBuf,
    pub log: PathBuf,
    /// The folder holding passwd, group and shadow; None: leave them alone.
    pub etc: Option<PathBuf>,
}

impl Place {
    pub fn machine() -> Place {
        Place {
            file: "/var/lib/phai/directory.json".into(),
            log: "/var/lib/phai/directory.log".into(),
            etc: (!Path::new("/etc/phai/no-directory-sync").exists()).then(|| "/etc".into()),
        }
    }
}

const LOG_MAX: u64 = 1 << 20;

static HERE: Mutex<Option<Result<Directory, String>>> = Mutex::new(None);

fn fault(m: impl Into<String>) -> Fault {
    Fault::new(Code::Failed, m)
}

/// Writes through `path.new`, with `like`'s mode and owner if it exists (shadow stays 0640
/// root:shadow), then renames it over `path`.
pub(crate) fn write_over(path: &Path, text: &str, mode: u32) -> io::Result<()> {
    // a new machine has no /var/lib/phai yet (Phai Server's CD, 2026-12-08: the first person
    // added was refused "No such file or directory")
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("new");
    // The new file is the owner's alone from its first byte (0600, whatever the umask), and only
    // given the old file's mode below, after it is whole: /etc/shadow.new and smb-users.new hold
    // every password's hash, and a file made 0644 first could be opened by anyone in the moment
    // before (the audit's HIGH-03). A .new left by a stop midway is removed; create_new never
    // follows a link someone put in its place.
    let _ = std::fs::remove_file(&tmp);
    {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        match std::fs::metadata(path) {
            Ok(m) => {
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(m.mode() & 0o7777))?;
                std::os::unix::fs::chown(&tmp, Some(m.uid()), Some(m.gid()))?;
            }
            Err(_) => std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?,
        }
    }
    let _ = mode;
    std::fs::rename(&tmp, path)
}

fn load(place: &Place) -> Result<Directory, String> {
    let mut d = match std::fs::read_to_string(&place.file) {
        Ok(t) => Directory::parse(&t).map_err(|e| format!("{}: {e}", place.file.display()))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Directory::new(),
        Err(e) => return Err(format!("{}: {e}", place.file.display())),
    };
    if let Some(etc) = &place.etc {
        let passwd = std::fs::read_to_string(etc.join("passwd")).unwrap_or_default();
        let group = std::fs::read_to_string(etc.join("group")).unwrap_or_default();
        let names = linux::names(&passwd, &group);
        d.reserve(names.iter().map(String::as_str));
    }
    Ok(d)
}

fn audit(place: &Place, now: u64, by: &str, what: &str) {
    if std::fs::metadata(&place.log).is_ok_and(|m| m.len() >= LOG_MAX) {
        let _ = std::fs::rename(&place.log, place.log.with_extension("log.1"));
    }
    let line = format!("{now} {} {}\n", by.replace(char::is_whitespace, "_"), what.replace('\n', " "));
    let written = std::fs::OpenOptions::new().create(true).append(true).open(&place.log).and_then(|mut f| f.write_all(line.as_bytes()));
    if let Err(e) = written {
        eprintln!("phaid: {}: {e}", place.log.display());
    }
}

/// Alone at this machine's list of users until it is let go (phai_sys::account::alone); a test's own `etc` is nobody else's. Never held
/// while a role's user is made: that takes it itself.
pub(crate) fn alone(etc: &Path) -> Option<std::fs::File> {
    #[cfg(unix)]
    if etc == Path::new("/etc") {
        return phai_sys::account::alone();
    }
    let _ = etc;
    None
}

/// Puts the directory's lines into Linux's files, and makes a new share's folder.
fn sync(place: &Place, d: &Directory, c: &Change, now: u64) -> Result<(), String> {
    let Some(etc) = &place.etc else { return Ok(()) };
    let read = |n: &str| std::fs::read_to_string(etc.join(n)).map_err(|e| format!("{}/{n}: {e}", etc.display()));
    let users = alone(etc);
    let (passwd, group, shadow) = (read("passwd")?, read("group")?, read("shadow").unwrap_or_default());
    let w = |n: &str, t: String, mode| write_over(&etc.join(n), &t, mode).map_err(|e| format!("{}/{n}: {e}", etc.display()));
    // shadow before passwd: it needs the old passwd to know which of its lines were ours
    w("shadow", linux::shadow(&shadow, &passwd, d, now), 0o640)?;
    w("group", linux::group(&group, d), 0o644)?;
    w("passwd", linux::passwd(&passwd, d), 0o644)?;
    drop(users);
    let _ = c;
    acls(d, now)
}

/// Each share's folders (the share and each a rule names, made if missing, 0750 root) get the
/// ACL its rules make (phai_directory::acl), as their access ACL and their default one. Made
/// again after every change: a person's groups or state change what every folder says.
fn acls(d: &Directory, now: u64) -> Result<(), String> {
    let mut failed = vec![];
    for (name, share) in &d.shares {
        for f in phai_directory::acl::folders(d, name) {
            let dir = if f.is_empty() { share.dir.clone() } else { format!("{}/{f}", share.dir) };
            let done = (|| -> Result<(), String> {
                // the folders above a share are passed through by everyone (0755: /srv/share
                // made 0750 kept every person out of every share, found on Alpine); the share's
                // own folders are 0750 root, and the ACL says who else
                if let Some(up) = std::path::Path::new(&share.dir).parent() {
                    let mut b = std::fs::DirBuilder::new();
                    b.recursive(true);
                    #[cfg(unix)]
                    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o755);
                    b.create(up).map_err(|e| e.to_string())?;
                }
                let mut b = std::fs::DirBuilder::new();
                b.recursive(true);
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o750);
                b.create(&dir).map_err(|e| e.to_string())?;
                let x = phai_directory::acl::to_xattr(&phai_directory::acl::entries(d, name, &f, now)?);
                set_acl(&dir, "system.posix_acl_access", &x)?;
                set_acl(&dir, "system.posix_acl_default", &x)
            })();
            if let Err(e) = done {
                failed.push(format!("{dir}: {e}"));
            }
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

#[cfg(unix)]
fn set_acl(path: &str, name: &str, value: &[u8]) -> Result<(), String> {
    use std::ffi::CString;
    extern "C" {
        fn setxattr(path: *const i8, name: *const i8, value: *const u8, size: usize, flags: i32) -> i32;
    }
    let p = CString::new(path).map_err(|_| "a NUL in the path".to_string())?;
    let n = CString::new(name).unwrap();
    // SAFETY: both strings are NUL-terminated and live through the call; the kernel reads
    // `value.len()` bytes from `value`.
    let r = unsafe { setxattr(p.as_ptr().cast(), n.as_ptr().cast(), value.as_ptr(), value.len(), 0) };
    if r != 0 {
        return Err(format!("{name}: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_acl(_path: &str, _name: &str, _value: &[u8]) -> Result<(), String> {
    Ok(())
}

pub(crate) fn hash(password: &str) -> String {
    let mut r = [0u8; 16];
    crate::link::urandom(&mut r);
    phai_crypto::shacrypt::sha512_crypt(password.as_bytes(), phai_crypto::shacrypt::salt(&r).as_bytes(), None)
}

/// One command, with the directory at `place`.
pub fn command_at(req: &Request, place: &Place, now: u64) -> Result<Value, Fault> {
    let mut here = HERE.lock().unwrap();
    if !matches!(&*here, Some(Ok(_))) {
        *here = Some(load(place));
    }
    let d = match here.as_mut().unwrap() {
        Ok(d) => d,
        Err(why) => {
            let why = why.clone();
            *here = None; // read again next time: it may have been put right
            return Err(fault(format!("the directory is not used until its file is right: {why}")));
        }
    };
    match req.cmd.as_str() {
        "dir-show" => Ok(phai_directory::shown(d, now)),
        "dir-access" => {
            let t = |n| crate::text_arg(req, n).unwrap_or_default();
            let level = d.access(t("login"), t("share"), t("path"), now);
            Ok(Value::object([("level", Value::from(level.word())), ("thai", Value::from(level.thai()))]))
        }
        "dir-change" => {
            let v = phai_json::parse(crate::text_arg(req, "change").unwrap_or_default()).map_err(|e| Fault::new(Code::BadArgs, format!("change: {e}")))?;
            // a new password as long as the person's policy asks (a new person: everyone's)
            if let (Some("add-person" | "set-password"), Some(login), Some(pw)) = (v.get("op").and_then(Value::as_str), v.get("login").and_then(Value::as_str), v.get("password").and_then(Value::as_str)) {
                if let Err(e) = d.password_ok(login, pw) {
                    return Err(Fault::new(Code::BadArgs, format!("refused ({e}) | {}", e.thai())));
                }
            }
            let c = phai_directory::change_from_value(&v, &hash).map_err(|e| Fault::new(Code::BadArgs, e))?;
            let by = crate::text_arg(req, "by").unwrap_or("root");
            let done = keep(d, place, &[c], by, now)?;
            // the shared folders' sign-in follows: a new password, or the person gone
            let login = v.get("login").and_then(Value::as_str).unwrap_or_default();
            let kept = match v.get("op").and_then(Value::as_str) {
                Some("add-person" | "set-password") => v.get("password").and_then(Value::as_str).map(|pw| smb_password(place, login, Some(pw))),
                Some("remove-person") => Some(smb_password(place, login, None)),
                _ => None,
            };
            if let Some(Err(e)) = kept {
                eprintln!("phaid: smb-users: {e}");
            }
            // the person gone: their phone's code and recovery codes too (phai-second)
            if let (Some("remove-person"), Some(etc)) = (v.get("op").and_then(Value::as_str), place.etc.as_deref()) {
                if let Err(e) = phai_second::Place::at(etc.join("phai")).forget(login) {
                    eprintln!("phaid: the second key of {login}: {e}");
                }
            }
            Ok(done)
        }
        other => Err(Fault::new(Code::UnknownCommand, format!("no command {other:?}"))),
    }
}

/// Applies `changes` together (all or none), writes the file, logs each and syncs the system.
fn keep(d: &mut Directory, place: &Place, changes: &[Change], by: &str, now: u64) -> Result<Value, Fault> {
    let before = d.clone();
    for c in changes {
        if let Err(e) = d.apply(c, now) {
            *d = before;
            return Err(fault(format!("refused ({e}) | {}", e.thai())));
        }
    }
    if let Err(e) = write_over(&place.file, &d.to_text(), 0o600) {
        *d = before;
        return Err(fault(format!("{}: {e}; nothing changed", place.file.display())));
    }
    let mut synced = Ok(());
    for c in changes {
        audit(place, now, by, &c.describe());
        synced = synced.and(sync(place, d, c, now));
    }
    if let Err(e) = &synced {
        eprintln!("phaid: directory: {e}");
    }
    let done: Vec<String> = changes.iter().map(Change::describe).collect();
    let mut out = vec![("done", Value::from(done.join("; ").as_str()))];
    if let Err(e) = synced {
        out.push(("system", Value::from(format!("kept, but the system's files were not updated: {e}").as_str())));
    }
    Ok(Value::object(out))
}

/// The shared folders' sign-in (phai-smb, docs/smb.md ส6): each person's NT hash (MD4 of the
/// password in UTF-16LE, [MS-NLMP] 3.3.1) in `etc/phai/smb-users`, root only, a line each
/// (`login:hex`); set when phaid sets a password, the line dropped when the person is removed. The
/// hash is as good as the password to an SMB client, so the file is 0600 and never leaves the
/// machine (backups hold /etc/phai: they are the owner's).
pub(crate) fn smb_password(place: &Place, login: &str, password: Option<&str>) -> Result<(), String> {
    let Some(etc) = &place.etc else { return Ok(()) };
    if login.is_empty() || login.contains([':', '\n', '\r']) {
        return Err(format!("{login:?}: not a login"));
    }
    let path = etc.join("phai").join("smb-users");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = old.lines().filter(|l| !l.is_empty() && l.split(':').next() != Some(login)).map(str::to_string).collect();
    if let Some(pw) = password {
        let utf16: Vec<u8> = pw.encode_utf16().flat_map(u16::to_le_bytes).collect();
        lines.push(format!("{login}:{}", phai_crypto::hex(&phai_crypto::md::md4(&utf16))));
    }
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    if text == old {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    write_over(&path, &text, 0o600).map_err(|e| format!("{}: {e}", path.display()))
}

// ---------------------------------------------------------------- sign-ins from Desktops

/// Wrong passwords allowed for one name in [`TRY_WINDOW`] seconds, from all machines together.
const TRIES: u32 = 5;
const TRY_WINDOW: u64 = 60;
/// Names remembered at once; old ones go first, and if all are new, more wait.
const TRY_NAMES: usize = 4096;

static WRONG: Mutex<Vec<(String, u64, u32)>> = Mutex::new(Vec::new());

/// Whether `login` may try now.
fn may_try(login: &str, now: u64) -> bool {
    let mut w = WRONG.lock().unwrap();
    w.retain(|(_, start, _)| now.saturating_sub(*start) < TRY_WINDOW);
    !w.iter().any(|(n, _, count)| n == login && *count >= TRIES)
}

/// One more wrong try for `login` (not counted when the table is full of names tried just now:
/// the Server's own speed, a few ms a try, still holds a guesser back).
fn wrong(login: &str, now: u64) {
    let mut w = WRONG.lock().unwrap();
    if let Some(e) = w.iter_mut().find(|(n, _, _)| n == login) {
        e.2 += 1;
    } else if w.len() < TRY_NAMES {
        w.push((login.to_string(), now, 1));
    }
}

fn no(why: phai_directory::sign::No) -> Value {
    Value::object([("ok", Value::from(false)), ("why", Value::from(why.word()))])
}

// ---------------------------------------------------------------- the admin pages (docs/admin.md 3)

/// This machine's own owners, as the installer makes its person (group `wheel`), from passwd(5)
/// and group(5): (login, shown name). Never root or a system account (uid under 1000), nor an
/// office id (the directory's people are its own), nor an account that cannot sign in.
pub fn owners(passwd: &str, group: &str) -> Vec<(String, String)> {
    let wheel: Option<Vec<&str>> = group.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.first() == Some(&"wheel") && f.len() >= 3);
    let Some(wheel) = wheel else { return Vec::new() };
    let members: Vec<&str> = wheel.get(3).map(|m| m.split(',').map(str::trim).filter(|m| !m.is_empty()).collect()).unwrap_or_default();
    let mut out: Vec<(String, String)> = Vec::new();
    for line in passwd.lines() {
        let f: Vec<&str> = line.split(':').collect();
        let [login, _, uid, gid, gecos, _, shell] = f[..] else { continue };
        let Ok(uid) = uid.parse::<u32>() else { continue };
        let ours = uid >= 1000 && !(phai_directory::FIRST_ID..=phai_directory::LAST_ID).contains(&uid) && uid != 65534;
        let can_sign_in = !shell.ends_with("nologin") && !shell.ends_with("/false") && !shell.is_empty();
        if ours && can_sign_in && (members.contains(&login) || gid == wheel[2]) && !out.iter().any(|(l, _)| l == login) {
            out.push((login.to_string(), gecos.split(',').next().unwrap_or("").trim().to_string()));
        }
    }
    out
}

/// `login`'s line of shadow(5) with `hash` in it and its last change `today` (days since 1970);
/// `None` when it has no line.
pub fn set_shadow(shadow: &str, login: &str, hash: &str, today: u64) -> Option<String> {
    let mut found = false;
    let mut out = String::with_capacity(shadow.len() + hash.len());
    for line in shadow.lines() {
        let mut f: Vec<String> = line.split(':').map(str::to_string).collect();
        if f.first().map(String::as_str) == Some(login) && f.len() >= 3 && !found {
            found = true;
            f[1] = hash.to_string();
            f[2] = today.to_string();
            out += &f.join(":");
        } else {
            out += line;
        }
        out.push('\n');
    }
    found.then_some(out)
}

fn etc_of(place: &Place) -> PathBuf {
    place.etc.clone().unwrap_or_else(|| "/etc".into())
}

/// Checks a name and password for the admin pages: the office's directory when the name is there,
/// this machine's own people when it is not. Wrong ones are counted for the name with the
/// Desktops' sign-ins ([`may_try`]), and every try is a line of the directory's log.
pub fn page_sign_in(place: &Place, login: &str, password: &str, now: u64) -> Result<phai_admin::Signed, phai_admin::Refused> {
    use phai_admin::{Refused, Signed};
    use phai_directory::sign::No;
    let by = "page";
    let Some(login) = phai_sys::login::typed(login) else {
        // the same time as a name that is there
        let _ = phai_crypto::shacrypt::verify(password.as_bytes(), phai_directory::sign::NOBODY);
        return Err(Refused::Wrong);
    };
    let login = login.as_str();
    if !may_try(login, now) {
        audit(place, now, by, &format!("sign-in of {login} held: too many wrong passwords"));
        return Err(Refused::TooFast);
    }
    // the directory, when it holds the name (one that cannot be read: this machine's people only)
    let office = with_directory(place, |d| d.people.contains_key(login).then(|| d.sign_in(login, password, now))).ok().flatten();
    let r = match office {
        Some(Ok(a)) => Ok(Signed { admin: a.groups.iter().any(|(g, _, _)| g == phai_directory::ADMINS), login: a.login, display: a.display }),
        Some(Err(No::Off)) => Err(Refused::Off),
        Some(Err(_)) => Err(Refused::Wrong),
        None => {
            let etc = etc_of(place);
            let read = |n: &str| std::fs::read_to_string(etc.join(n)).unwrap_or_default();
            let (passwd, group, shadow) = (read("passwd"), read("group"), read("shadow"));
            let owner = owners(&passwd, &group).into_iter().find(|(l, _)| l == login);
            let hash = shadow.lines().find(|l| l.split(':').next() == Some(login)).and_then(|l| l.split(':').nth(1)).filter(|h| h.starts_with('$'));
            let right = phai_crypto::shacrypt::verify(password.as_bytes(), hash.unwrap_or(phai_directory::sign::NOBODY)) && hash.is_some();
            let display = passwd.lines().find(|l| l.split(':').next() == Some(login)).and_then(|l| l.split(':').nth(4)).map(|g| g.split(',').next().unwrap_or("").to_string()).unwrap_or_default();
            if right {
                Ok(Signed { login: login.to_string(), display, admin: owner.is_some() })
            } else {
                Err(Refused::Wrong)
            }
        }
    };
    match &r {
        Ok(s) => audit(place, now, by, &format!("{login} signed in to the admin pages{}", if s.admin { "" } else { " (not an admin: not let in)" })),
        Err(why) => {
            if *why == Refused::Wrong {
                wrong(login, now);
            }
            audit(place, now, by, &format!("sign-in of {login} to the admin pages refused: {why:?}"));
        }
    }
    r
}

/// The people the admin pages let in now: the office's admins who are turned on, then this
/// machine's owners.
pub fn page_admins(place: &Place, now: u64) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = with_directory(place, |d| d.admins(now).into_iter().map(|l| (l.to_string(), d.people[l].display.clone())).collect()).unwrap_or_default();
    let etc = etc_of(place);
    let read = |n: &str| std::fs::read_to_string(etc.join(n)).unwrap_or_default();
    for o in owners(&read("passwd"), &read("group")) {
        if !out.iter().any(|(l, _)| *l == o.0) {
            out.push(o);
        }
    }
    out
}

/// A new password for one of [`page_admins`], set with the PIN at the machine: through the
/// directory for an office person (its policy and the shared folders' sign-in follow), in
/// shadow(5) for one of this machine's owners. Errors: `refused (English) | Thai`, or English.
pub fn page_reset(place: &Place, login: &str, password: &str, now: u64) -> Result<(), String> {
    let login = phai_sys::login::typed(login).ok_or("nobody's name")?;
    let login = login.as_str();
    if !page_admins(place, now).iter().any(|(l, _)| l == login) {
        return Err(format!("{login} is not an admin"));
    }
    let office = with_directory(place, |d| d.people.contains_key(login)).unwrap_or(false);
    if office {
        let change = Value::object([("op", Value::from("set-password")), ("login", Value::from(login)), ("password", Value::from(password))]).to_json();
        let req = Request { id: 0, cmd: "dir-change".into(), args: vec![("change".into(), Value::from(change.as_str())), ("by".into(), Value::from("pin(page)"))] };
        return command_at(&req, place, now).map(|_| ()).map_err(|f| f.message);
    }
    let path = etc_of(place).join("shadow");
    let shadow = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = set_shadow(&shadow, login, &hash(password), now / 86400).ok_or_else(|| format!("{login} has no line in {}", path.display()))?;
    write_over(&path, &text, 0o640).map_err(|e| format!("{}: {e}", path.display()))?;
    audit(place, now, "pin(page)", &format!("a new password for {login} (this machine's own account)"));
    Ok(())
}

/// The directory as it is, read if it was not yet.
fn with_directory<T>(place: &Place, f: impl FnOnce(&mut Directory) -> T) -> Result<T, String> {
    let mut here = HERE.lock().unwrap();
    if !matches!(&*here, Some(Ok(_))) {
        *here = Some(load(place));
    }
    match here.as_mut().unwrap() {
        Ok(d) => Ok(f(d)),
        Err(why) => {
            let why = why.clone();
            *here = None;
            Err(why)
        }
    }
}

/// A Desktop's `{"do":"sign-in"}` (docs/link.md, "บริการ"): `{"ok":true,"account":{..}}` or
/// `{"ok":false,"why":"wrong|off|too-fast"}`. Each try is a line of the log, with the machine.
pub fn sign_in_at(place: &Place, login: &str, password: &str, machine: &str, now: u64) -> Value {
    use phai_directory::sign::No;
    let by = format!("{machine}(link)");
    let Some(login) = phai_sys::login::typed(login) else {
        // the same time as a name that is there
        let _ = phai_crypto::shacrypt::verify(password.as_bytes(), phai_directory::sign::NOBODY);
        audit(place, now, &by, &format!("sign-in of {} refused: nobody's name", phai_sys::login::for_log(login)));
        return no(No::Wrong);
    };
    let login = login.as_str();
    if !may_try(login, now) {
        audit(place, now, &by, &format!("sign-in of {login} held: too many wrong passwords"));
        return no(No::TooFast);
    }
    let r = with_directory(place, |d| d.sign_in(login, password, now));
    match r {
        Ok(Ok(a)) => {
            audit(place, now, &by, &format!("{login} signed in"));
            let token = new_token(place, login, machine, now);
            Value::object([("ok", Value::from(true)), ("account", a.to_value()), ("token", Value::from(token.as_str()))])
        }
        Ok(Err(why)) => {
            if why == No::Wrong {
                wrong(login, now);
            }
            audit(place, now, &by, &format!("sign-in of {login} refused: {}", why.word()));
            no(why)
        }
        Err(e) => {
            eprintln!("phaid: directory: {e}");
            Value::object([("ok", Value::from(false)), ("why", Value::from("server"))])
        }
    }
}

/// A Desktop's `{"do":"password"}`: `login` sets a new password with the old one; their
/// must-change ends. `{"ok":true}` or `{"ok":false,"why":"wrong|off|too-fast|short|server"}`.
pub fn new_password_at(place: &Place, login: &str, old: &str, new: &str, machine: &str, now: u64) -> Value {
    let checked = sign_in_at(place, login, old, machine, now);
    if checked.get("ok").and_then(Value::as_bool) != Some(true) {
        return checked;
    }
    let login = phai_sys::login::typed(login).unwrap_or_default();
    let login = login.as_str();
    // the person's policy: at least 8, more if their groups ask
    match with_directory(place, |d| d.password_ok(login, new)) {
        Ok(Err(phai_directory::Refused::Short(least))) => return Value::object([("ok", Value::from(false)), ("why", Value::from("short")), ("min", Value::from(least as u64))]),
        Ok(_) => {}
        Err(e) => {
            eprintln!("phaid: directory: {e}");
            return Value::object([("ok", Value::from(false)), ("why", Value::from("server"))]);
        }
    }
    let changes = [Change::SetPassword { login: login.into(), hash: hash(new) }, Change::SetPerson { login: login.into(), display: None, enabled: None, expires: None, must_change: Some(false) }];
    let by = format!("{login}@{machine}(link)");
    match with_directory(place, |d| keep(d, place, &changes, &by, now)) {
        Ok(Ok(_)) => {
            if let Err(e) = smb_password(place, login, Some(new)) {
                eprintln!("phaid: smb-users: {e}");
            }
            Value::object([("ok", Value::from(true))])
        }
        Ok(Err(e)) => {
            eprintln!("phaid: directory: {}", e.message);
            Value::object([("ok", Value::from(false)), ("why", Value::from("server"))])
        }
        Err(e) => {
            eprintln!("phaid: directory: {e}");
            Value::object([("ok", Value::from(false)), ("why", Value::from("server"))])
        }
    }
}

// ---------------------------------------------------------------- tokens for file sessions

/// A token lives this long after the sign-in that made it.
const TOKEN_SECONDS: u64 = 24 * 3600;
/// Tokens kept at once; the oldest goes first.
const TOKENS: usize = 4096;

/// (token, login, machine, until)
static SESSIONS: Mutex<Option<Vec<(String, String, String, u64)>>> = Mutex::new(None);

fn sessions_file(place: &Place) -> PathBuf {
    place.file.with_file_name("link-sessions")
}

fn with_sessions<T>(place: &Place, now: u64, f: impl FnOnce(&mut Vec<(String, String, String, u64)>) -> (T, bool)) -> T {
    let mut s = SESSIONS.lock().unwrap();
    let list = s.get_or_insert_with(|| {
        std::fs::read_to_string(sessions_file(place))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split(' ').collect();
                (f.len() == 4 && f[0].len() == 64).then(|| (f[0].to_string(), f[1].to_string(), f[2].to_string(), f[3].parse().unwrap_or(0)))
            })
            .collect()
    });
    let before = list.len();
    list.retain(|e| e.3 > now);
    let (out, changed) = f(list);
    if changed || list.len() != before {
        let text: String = list.iter().map(|(t, l, m, u)| format!("{t} {l} {m} {u}\n")).collect();
        if let Err(e) = write_over(&sessions_file(place), &text, 0o600) {
            eprintln!("phaid: {}: {e}", sessions_file(place).display());
        }
    }
    out
}

/// A new token for `login` at `machine`.
fn new_token(place: &Place, login: &str, machine: &str, now: u64) -> String {
    let mut r = [0u8; 32];
    crate::link::urandom(&mut r);
    let token: String = r.iter().map(|b| format!("{b:02x}")).collect();
    with_sessions(place, now, |list| {
        if list.len() >= TOKENS {
            list.sort_by_key(|e| e.3);
            list.remove(0);
        }
        list.push((token.clone(), login.to_string(), machine.to_string(), now + TOKEN_SECONDS));
        ((), true)
    });
    token
}

/// Whose `token` is, if it is good and was given to `machine`.
pub fn token_owner(place: &Place, token: &str, machine: &str, now: u64) -> Option<String> {
    with_sessions(place, now, |list| (list.iter().find(|e| e.0 == token && e.2 == machine).map(|e| e.1.clone()), false))
}

fn drop_token(place: &Place, token: &str, machine: &str, now: u64) -> bool {
    with_sessions(place, now, |list| {
        let n = list.len();
        list.retain(|e| !(e.0 == token && e.2 == machine));
        (list.len() != n, list.len() != n)
    })
}

/// What a file session needs of `login`: their uid, their groups' gids (19999 first), and the
/// shares they have any right in (name, shown name, folder); None if they may not sign in now.
pub fn for_files(place: &Place, login: &str, now: u64) -> Option<(u32, Vec<u32>, Vec<(String, String, PathBuf)>)> {
    use phai_directory::Level;
    with_directory(place, |d| {
        if !d.active(login, now) {
            return None;
        }
        let uid = d.people.get(login)?.uid;
        let mut gids = vec![phai_directory::OFFICE_GID];
        gids.extend(d.groups_of(login).filter_map(|g| d.groups.get(g)).map(|g| g.gid));
        let shares = d
            .shares
            .values()
            .filter(|s| std::iter::once("").chain(s.rules.iter().map(|r| r.path.as_str())).any(|p| !matches!(d.access(login, &s.name, p, now), Level::None | Level::Deny)))
            .map(|s| (s.name.clone(), s.display.clone(), PathBuf::from(&s.dir)))
            .collect();
        Some((uid, gids, shares))
    })
    .ok()
    .flatten()
}

/// Whether `login` may still sign in (asked before each file request).
pub fn still_active(place: &Place, login: &str, now: u64) -> bool {
    with_directory(place, |d| d.active(login, now)).unwrap_or(false)
}

/// Where the directory is: the machine's, or a test's.
pub(crate) fn place() -> Place {
    #[cfg(test)]
    if let Some(p) = TEST_PLACE.lock().unwrap().as_ref() {
        return Place { file: p.file.clone(), log: p.log.clone(), etc: p.etc.clone() };
    }
    Place::machine()
}

#[cfg(test)]
static TEST_PLACE: Mutex<Option<Place>> = Mutex::new(None);

/// Tests that use the one directory (HERE) take turns.
#[cfg(test)]
pub static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub fn set_test_place(p: Option<Place>) {
    *TEST_PLACE.lock().unwrap() = p;
}

#[cfg(test)]
pub fn clear_tries() {
    WRONG.lock().unwrap().clear();
}

/// What a joined Desktop asks over phai-link, one JSON message, one answer.
pub fn link_request(m: &Value, machine: &str) -> Value {
    let t = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("");
    let (place, now) = (place(), crate::link::now());
    match t("do") {
        "sign-in" => sign_in_at(&place, t("login"), t("password"), machine, now),
        "password" => new_password_at(&place, t("login"), t("old"), t("new"), machine, now),
        "sign-out" => Value::object([("ok", Value::from(drop_token(&place, t("token"), machine, now)))]),
        _ => Value::object([("ok", Value::from(false)), ("why", Value::from("unknown"))]),
    }
}

pub fn command(req: &Request) -> Result<Value, Fault> {
    command_at(req, &Place::machine(), crate::link::now())
}

#[cfg(test)]
pub fn forget() {
    *HERE.lock().unwrap() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(cmd: &str, args: Vec<(&str, &str)>) -> Request {
        Request { id: 1, cmd: cmd.into(), args: args.into_iter().map(|(n, v)| (n.to_string(), Value::from(v))).collect() }
    }

    /// A directory with its own small /etc, changed through the commands as `phai dir` would.
    #[test]
    fn changes_files_log_and_the_system_lines() {
        let root = std::env::temp_dir().join(format!("phaid-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let etc = root.join("etc");
        std::fs::create_dir_all(&etc).unwrap();
        std::fs::write(etc.join("passwd"), "root:x:0:0:root:/root:/bin/sh\npostfix:x:100:101::/var/spool:/sbin/nologin\n").unwrap();
        std::fs::write(etc.join("group"), "root:x:0:root\n").unwrap();
        std::fs::write(etc.join("shadow"), "root:*:0:0:99999:7:::\n").unwrap();
        let place = Place { file: root.join("directory.json"), log: root.join("directory.log"), etc: Some(etc.clone()) };
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        forget();
        let change = |j: &str| command_at(&req("dir-change", vec![("change", j), ("by", "somchai")]), &place, 86400 * 100);
        change(r#"{"op":"add-person","login":"somchai","display":"สมชาย","password":"รหัสผ่านยาวๆ"}"#).unwrap();
        change(r#"{"op":"add-member","group":"admins","member":"somchai"}"#).unwrap();
        change(r#"{"op":"add-person","login":"somying","display":"สมหญิง"}"#).unwrap();
        change(r#"{"op":"add-group","name":"sales","display":"ฝ่ายขาย"}"#).unwrap();
        change(r#"{"op":"add-member","group":"sales","member":"somying"}"#).unwrap();
        let share_dir = root.join("srv").join("Docs").to_string_lossy().replace('\\', "/");
        let share_dir = if share_dir.starts_with('/') { share_dir } else { format!("/{share_dir}") };
        let _ = change(&format!(r#"{{"op":"add-share","name":"Docs","display":"เอกสาร","dir":"{share_dir}"}}"#));
        let refused = change(r#"{"op":"remove-person","login":"somchai"}"#).unwrap_err();
        assert!(refused.message.starts_with("refused (that would leave the office with no admin) | ทำไม่ได้"), "{}", refused.message);
        assert_eq!(change(r#"{"op":"add-person","login":"postfix","display":"x"}"#).unwrap_err().message.split(" | ").next(), Some("refused (\"postfix\" belongs to the system)"));
        assert_eq!(change(r#"{"op":"add-person","login":"x","display":"x","password":"short"}"#).unwrap_err().code, Code::BadArgs);

        // the file, read again from scratch, is the same directory
        forget();
        let shown = command_at(&req("dir-show", vec![]), &place, 86400 * 100).unwrap();
        assert_eq!(shown.get("admins").unwrap().to_json(), r#"["somchai"]"#);
        assert!(!std::fs::read_to_string(&place.file).unwrap().contains("รหัสผ่าน"), "a password is never kept");
        // the log: who and what, never the password
        let log = std::fs::read_to_string(&place.log).unwrap();
        assert_eq!(log.lines().count(), 6, "{log}");
        assert!(log.lines().next().unwrap().ends_with(" somchai add person somchai (สมชาย) with a password"));
        assert!(!log.contains("รหัสผ่าน"));
        // the system's files: theirs kept, ours added
        let passwd = std::fs::read_to_string(etc.join("passwd")).unwrap();
        assert!(passwd.starts_with("root:x:0:0:root:/root:/bin/sh\npostfix:"));
        assert!(passwd.contains("somchai:x:20001:19999:สมชาย:/home/somchai:/sbin/nologin\n"));
        let shadow = std::fs::read_to_string(etc.join("shadow")).unwrap();
        assert!(shadow.contains("somchai:$6$") && shadow.contains("somying:*:0:"), "{shadow}");
        let group = std::fs::read_to_string(etc.join("group")).unwrap();
        assert!(group.contains("admins:x:20000:somchai\n") && group.contains("sales:x:20003:somying\n"), "{group}");
        // the password checks against the hash the system's login reads
        let h = shadow.lines().find(|l| l.starts_with("somchai:")).unwrap().split(':').nth(1).unwrap();
        assert!(phai_crypto::shacrypt::verify("รหัสผ่านยาวๆ".as_bytes(), h));

        // a damaged file: refused until put right, never started again empty
        std::fs::write(&place.file, "{broken").unwrap();
        forget();
        assert!(command_at(&req("dir-show", vec![]), &place, 0).unwrap_err().message.starts_with("the directory is not used until its file is right"));
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod write_over_tests {
    #[test]
    fn a_new_machine_gets_its_folder() {
        let root = std::env::temp_dir().join(format!("phaid-write-over-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let file = root.join("var").join("lib").join("phai").join("directory.json");
        super::write_over(&file, "{}", 0o600).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A `.new` left by a stop midway does not stop the next write, and is not written through.
    #[test]
    fn a_stale_new_file_is_replaced() {
        let root = std::env::temp_dir().join(format!("phaid-write-over-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("shadow");
        std::fs::write(root.join("shadow.new"), "half of an earlier write").unwrap();
        super::write_over(&file, "root:x:1::::::\n", 0o640).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "root:x:1::::::\n");
        assert!(!root.join("shadow.new").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The new file is never open to others while it is written (HIGH-03), and a link put at
    /// `.new` is not followed; the file ends with the old one's mode.
    #[cfg(unix)]
    #[test]
    fn the_new_file_is_private_from_its_first_byte() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("phaid-write-over-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("shadow");
        std::fs::write(&file, "old\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        let elsewhere = root.join("elsewhere");
        std::fs::write(&elsewhere, "keep\n").unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("shadow.new")).unwrap();
        // a umask that would make 0644 files
        super::write_over(&file, "new\n", 0o600).unwrap();
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "keep\n", "the link was not written through");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new\n");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod smb_users_tests {
    use super::*;

    /// The shared folders' passwords follow the directory's: set, changed, dropped; MS-NLMP
    /// 4.2.2.1.2's NTOWFv1("Password") is a4f49c406510bdcab6824ee7c30fd852.
    #[test]
    fn smb_users_follow_passwords() {
        let etc = std::env::temp_dir().join(format!("phaid-smb-users-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&etc);
        let place = Place { file: etc.join("d.json"), log: etc.join("d.log"), etc: Some(etc.clone()) };
        let file = etc.join("phai").join("smb-users");
        smb_password(&place, "somchai", Some("Password")).unwrap();
        smb_password(&place, "mana", Some("ไผ่-2026")).unwrap();
        let t = std::fs::read_to_string(&file).unwrap();
        assert!(t.starts_with("somchai:a4f49c406510bdcab6824ee7c30fd852\nmana:"), "{t}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // a new password: one line still, the new hash
        smb_password(&place, "somchai", Some("other")).unwrap();
        let t = std::fs::read_to_string(&file).unwrap();
        assert_eq!(t.matches("somchai:").count(), 1);
        assert!(!t.contains("a4f49c40"));
        // removed: gone, the others kept
        smb_password(&place, "somchai", None).unwrap();
        let t = std::fs::read_to_string(&file).unwrap();
        assert!(!t.contains("somchai") && t.starts_with("mana:") && t.ends_with('\n'));
        // a login that would break the file is refused
        for bad in ["", "a:b", "a\nb"] {
            assert!(smb_password(&place, bad, Some("x")).is_err(), "{bad:?}");
        }
        // no system files to keep (etc None): nothing written
        assert_eq!(smb_password(&Place { file: etc.join("x"), log: etc.join("y"), etc: None }, "x", Some("y")), Ok(()));
        let _ = std::fs::remove_dir_all(&etc);
    }
}

#[cfg(test)]
mod page_tests {
    use super::*;

    fn req(cmd: &str, args: Vec<(&str, &str)>) -> Request {
        Request { id: 1, cmd: cmd.into(), args: args.into_iter().map(|(n, v)| (n.to_string(), Value::from(v))).collect() }
    }

    #[test]
    fn this_machines_owners() {
        let passwd = "root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000:รุ่ง,,,:/home/rung:/bin/sh\nnoi:x:1001:1001:น้อย:/home/noi:/bin/sh\n\
svc:x:1002:1002::/var/svc:/sbin/nologin\nboss:x:1003:10:หัวหน้า:/home/boss:/bin/ash\nsomchai:x:20001:20001:สมชาย:/home/somchai:/bin/sh\nbroken:x:abc:10::/:/bin/sh\nnobody:x:65534:65534:nobody:/:/bin/sh\n";
        let group = "root:x:0:root\nwheel:x:10:root,rung, svc ,somchai,nobody\nrung:x:1000:\n";
        // root, a system account, an account that cannot sign in, an office id and nobody never
        assert_eq!(owners(passwd, group), vec![("rung".to_string(), "รุ่ง".to_string()), ("boss".to_string(), "หัวหน้า".to_string())], "a member, and one whose own group is wheel");
        assert!(owners(passwd, "root:x:0:root\n").is_empty(), "no wheel, no owners");
        assert!(owners(passwd, "wheel:x\n").is_empty(), "a wheel line cut short");
        assert!(owners("", group).is_empty());
    }

    #[test]
    fn a_new_hash_in_shadow() {
        let shadow = "root:*:0:0:99999:7:::\nrung:$6$old$x:19000:0:99999:7:::\nnoi:!:19000::::::\n";
        let t = set_shadow(shadow, "rung", "$6$new$y", 20432).unwrap();
        assert_eq!(t, "root:*:0:0:99999:7:::\nrung:$6$new$y:20432:0:99999:7:::\nnoi:!:19000::::::\n");
        assert_eq!(set_shadow(shadow, "nobody", "$6$a$b", 1), None);
        assert_eq!(set_shadow("rung:x\n", "rung", "$6$a$b", 1), None, "a line cut short is not written into");
        assert_eq!(set_shadow("rung:$6$a:1\nrung:$6$b:1\n", "rung", "$6$c$d", 2).unwrap(), "rung:$6$c$d:2\nrung:$6$b:1\n", "the first line only");
    }

    /// The admin pages' sign-in on a machine with an office directory and its own owner.
    #[test]
    fn signing_in_to_the_admin_pages() {
        use phai_admin::Refused;
        let root = std::env::temp_dir().join(format!("phaid-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let etc = root.join("etc");
        std::fs::create_dir_all(&etc).unwrap();
        std::fs::write(etc.join("passwd"), "root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000:รุ่ง:/home/rung:/bin/sh\nnoi:x:1001:1001:น้อย:/home/noi:/bin/sh\n").unwrap();
        std::fs::write(etc.join("group"), "root:x:0:root\nwheel:x:10:root,rung\n").unwrap();
        std::fs::write(etc.join("shadow"), format!("root:*:0:0:99999:7:::\nrung:{}:19000:0:99999:7:::\nnoi:{}:19000:0:99999:7:::\n", hash("bamboo-2026"), hash("password1"))).unwrap();
        // 0640, as Alpine's own: write_over keeps the mode it finds (the assertion below checks
        // that, so the test's file starts as a real one does, not at the umask's 0644)
        #[cfg(unix)]
        std::fs::set_permissions(etc.join("shadow"), std::os::unix::fs::PermissionsExt::from_mode(0o640)).unwrap();
        let place = Place { file: root.join("directory.json"), log: root.join("directory.log"), etc: Some(etc.clone()) };
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        forget();
        clear_tries();
        let now = 86400 * 20432;
        let change = |j: &str| command_at(&req("dir-change", vec![("change", j), ("by", "test")]), &place, now).unwrap();
        change(r#"{"op":"add-person","login":"somchai","display":"สมชาย","password":"รหัสผ่านยาวๆ"}"#);
        change(r#"{"op":"add-member","group":"admins","member":"somchai"}"#);
        change(r#"{"op":"add-person","login":"somying","display":"สมหญิง","password":"รหัสผ่านของสมหญิง"}"#);
        change(r#"{"op":"add-person","login":"mana","display":"มานะ","password":"รหัสผ่านของมานะ"}"#);
        change(r#"{"op":"add-member","group":"admins","member":"mana"}"#);
        change(r#"{"op":"set-person","login":"mana","enabled":false}"#);
        let sign = |l: &str, p: &str| page_sign_in(&place, l, p, now).map(|s| (s.login, s.display, s.admin));
        // the office's admin, a person who is not one, this machine's owner and its other person
        assert_eq!(sign("somchai", "รหัสผ่านยาวๆ"), Ok(("somchai".into(), "สมชาย".into(), true)));
        assert_eq!(sign("somying", "รหัสผ่านของสมหญิง"), Ok(("somying".into(), "สมหญิง".into(), false)));
        assert_eq!(sign("rung", "bamboo-2026"), Ok(("rung".into(), "รุ่ง".into(), true)));
        assert_eq!(sign("noi", "password1"), Ok(("noi".into(), "น้อย".into(), false)));
        // wrong, a name nobody has, root, a name Linux does not take: all the same answer
        for (l, p) in [("somchai", "x"), ("rung", "bamboo"), ("nobody", "bamboo-2026"), ("root", ""), ("../etc", "x"), ("", "x")] {
            assert_eq!(sign(l, p), Err(Refused::Wrong), "{l}");
        }
        assert_eq!(sign("mana", "รหัสผ่านของมานะ"), Err(Refused::Off), "turned off: said only to who knew the password");
        assert_eq!(sign("mana", "x"), Err(Refused::Wrong));
        // the admins now: the office's turned on, then this machine's owner
        assert_eq!(page_admins(&place, now), vec![("somchai".to_string(), "สมชาย".to_string()), ("rung".to_string(), "รุ่ง".to_string())]);
        // five wrong in a minute hold that name, even with the right password; others go on
        clear_tries();
        for _ in 0..5 {
            assert_eq!(sign("rung", "guess"), Err(Refused::Wrong));
        }
        assert_eq!(sign("rung", "bamboo-2026"), Err(Refused::TooFast));
        assert_eq!(sign("somchai", "รหัสผ่านยาวๆ").map(|s| s.2), Ok(true));
        assert_eq!(page_sign_in(&place, "rung", "bamboo-2026", now + 60).map(|s| s.admin), Ok(true), "a minute later");
        let log = std::fs::read_to_string(&place.log).unwrap();
        assert!(log.contains(" page rung signed in to the admin pages") && log.contains("sign-in of rung held") && !log.contains("bamboo"), "every try in the log, never a password");
        // a new password with the PIN: this machine's owner in shadow, the office's in the directory
        clear_tries();
        page_reset(&place, "rung", "new-bamboo", now).unwrap();
        let shadow = std::fs::read_to_string(etc.join("shadow")).unwrap();
        assert!(shadow.starts_with("root:*:0:0:99999:7:::\nrung:$6$") && shadow.contains(":20432:0:99999:7:::\nnoi:"), "{shadow}");
        assert_eq!(sign("rung", "new-bamboo").map(|s| s.2), Ok(true));
        assert_eq!(sign("rung", "bamboo-2026"), Err(Refused::Wrong));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(etc.join("shadow")).unwrap().permissions().mode() & 0o777, 0o640);
        }
        page_reset(&place, "somchai", "ไผ่ใหม่ปี2026", now).unwrap();
        assert_eq!(sign("somchai", "ไผ่ใหม่ปี2026").map(|s| s.2), Ok(true));
        assert!(page_reset(&place, "somchai", "short", now).unwrap_err().contains(" | "), "the office's policy, in Thai too");
        assert!(page_reset(&place, "noi", "new-password", now).is_err(), "only an admin's");
        assert!(page_reset(&place, "somying", "new-password", now).is_err());
        assert!(std::fs::read_to_string(&place.log).unwrap().contains("pin(page)"));
        // the one rule of names (docs/name-rules.md), at the pages, at a Desktop's sign-in and at a new password
        change(r#"{"op":"add-person","login":"kirati","display":"กีรติ","password":"รหัสของกีรติ"}"#);
        change(r#"{"op":"add-member","group":"admins","member":"kirati"}"#);
        for (given, is) in phai_sys::login::TRICKS {
            clear_tries();
            assert_eq!(sign(given, "รหัสของกีรติ").ok().map(|s| s.0).as_deref(), *is, "{given:?}");
            let v = sign_in_at(&place, given, "รหัสของกีรติ", "desk-1", now);
            assert_eq!(v.get("ok").and_then(Value::as_bool), Some(is.is_some()), "{given:?}");
            assert_eq!(page_reset(&place, given, "รหัสของกีรติ", now).is_ok(), is.is_some(), "{given:?}");
        }
        // however it is written, it is one name to the counter
        clear_tries();
        for l in ["kirati", "Kirati", "KIRATI", "kIrati", "kirAti"] {
            assert_eq!(sign(l, "guess"), Err(Refused::Wrong));
        }
        assert_eq!(sign("KIRATi", "รหัสของกีรติ"), Err(Refused::TooFast));
        assert!(std::fs::read_to_string(&place.log).unwrap().lines().all(|l| !l.starts_with("root")), "no name wrote a line of its own");
        forget();
        clear_tries();
        let _ = std::fs::remove_dir_all(&root);
    }
}
