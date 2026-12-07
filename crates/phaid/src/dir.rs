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
fn write_over(path: &Path, text: &str, mode: u32) -> io::Result<()> {
    let tmp = path.with_extension("new");
    {
        let mut f = std::fs::File::create(&tmp)?;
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

/// Puts the directory's lines into Linux's files, and makes a new share's folder.
fn sync(place: &Place, d: &Directory, c: &Change, now: u64) -> Result<(), String> {
    let Some(etc) = &place.etc else { return Ok(()) };
    let read = |n: &str| std::fs::read_to_string(etc.join(n)).map_err(|e| format!("{}/{n}: {e}", etc.display()));
    let (passwd, group, shadow) = (read("passwd")?, read("group")?, read("shadow").unwrap_or_default());
    let w = |n: &str, t: String, mode| write_over(&etc.join(n), &t, mode).map_err(|e| format!("{}/{n}: {e}", etc.display()));
    // shadow before passwd: it needs the old passwd to know which of its lines were ours
    w("shadow", linux::shadow(&shadow, &passwd, d, now), 0o640)?;
    w("group", linux::group(&group, d), 0o644)?;
    w("passwd", linux::passwd(&passwd, d), 0o644)?;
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

fn hash(password: &str) -> String {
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
            let c = phai_directory::change_from_value(&v, &hash).map_err(|e| Fault::new(Code::BadArgs, e))?;
            let by = crate::text_arg(req, "by").unwrap_or("root");
            let before = d.clone();
            d.apply(&c, now).map_err(|e| fault(format!("refused ({e}) | {}", e.thai())))?;
            if let Err(e) = write_over(&place.file, &d.to_text(), 0o600) {
                *d = before;
                return Err(fault(format!("{}: {e}; nothing changed", place.file.display())));
            }
            audit(place, now, by, &c.describe());
            let synced = sync(place, d, &c, now);
            if let Err(e) = &synced {
                eprintln!("phaid: directory: {e}");
            }
            let mut out = vec![("done", Value::from(c.describe().as_str()))];
            if let Err(e) = synced {
                out.push(("system", Value::from(format!("kept, but the system's files were not updated: {e}").as_str())));
            }
            Ok(Value::object(out))
        }
        other => Err(Fault::new(Code::UnknownCommand, format!("no command {other:?}"))),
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
