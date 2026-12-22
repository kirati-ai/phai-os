//! `ssh-*` (docs/ipc.md, docs/ssh-access.md): SSH access, asked by แผงควบคุม › ระบบ on the Server's
//! screen; the Server's /phai/ pages call the same `phai_ssh::access` in this process (web.rs). Every
//! change carries the person's own login and password, checked here (`Allowed::local`: the group wheel
//! and /etc/shadow) before anything is done; phaid's socket is root's alone (main.rs's `peer_uid`).
//!
//! - `ssh-state`: `{on, here, host, keys: [{kind, kind_words, name, fingerprint, works}], max,
//!   drives: [mount points], pubs: [{file, fingerprint}]}`.
//! - `ssh-on` (`login`, `password` or `confirmed`) / `ssh-off` (`login`): phai-ssh linked or not, `phai-init reload`,
//!   `phai-fw refresh phai-ssh`: the state and `note`.
//! - `ssh-key-make` (`login`, `password`, `passphrase`, `to`: one of `drives`): `{fingerprint, private, public}`.
//! - `ssh-key-add` (`login`, `password`, and `file`: one of `pubs`, or `text`: a public key's line).
//! - `ssh-key-remove` (`login`, `fingerprint`): no password, as turning off (it only closes the door).
//!
//! A refusal is `refused (English) | Thai`, as disk.rs's are; a password, passphrase or key is
//! never in an answer or the log.

use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use phai_ssh::access::{self, Allowed, Denied, Machine, State};
use std::path::PathBuf;

fn refused(d: &Denied) -> Fault {
    Fault::new(Code::Failed, format!("refused ({}) | {}", d.en(), d.th()))
}

/// The state as JSON, with the drives and the `.pub` files on them.
pub fn state_value(s: &State, drives: &[PathBuf]) -> Value {
    let keys = s
        .keys
        .iter()
        .map(|k| {
            Value::object([
                ("kind", Value::from(k.kind.as_str())),
                ("kind_words", Value::from(phai_ssh::authorized::kind_words(&k.kind))),
                ("name", Value::from(k.name.as_str())),
                ("fingerprint", Value::from(k.fingerprint.as_str())),
                ("works", Value::from(k.works)),
            ])
        })
        .collect();
    let pubs = access::pub_files(drives)
        .into_iter()
        .map(|p| {
            // the fingerprint of what a file holds, when it is a key root's rules take (16 KiB read at most)
            let fp = std::fs::metadata(&p).ok().filter(|m| m.len() <= phai_ssh::authorized::PASTED_MAX as u64).and_then(|_| std::fs::read_to_string(&p).ok()).and_then(|t| access::fingerprint_of_line(&t));
            Value::object([("file", Value::from(p.to_string_lossy().as_ref())), ("fingerprint", Value::from(fp.unwrap_or_default().as_str()))])
        })
        .collect();
    Value::object([
        ("on", Value::from(s.on)),
        ("here", Value::from(s.here)),
        ("host", Value::from(s.host.as_deref().unwrap_or(""))),
        ("keys", Value::Array(keys)),
        ("password", Value::from(s.password)),
        ("max", Value::from(access::MAX_KEYS as u64)),
        ("drives", Value::Array(drives.iter().map(|d| Value::from(d.to_string_lossy().as_ref())).collect())),
        ("pubs", Value::Array(pubs)),
    ])
}

/// One `ssh-*` command on `m`, the USB drives being `drives`.
pub fn command_on(req: &Request, m: &Machine, drives: &[PathBuf]) -> Result<Value, Fault> {
    command_as(req, m, drives, None)
}

/// One `ssh-*` command; `page`: the admin the Server's /phai/ pages signed in (their password and phone's
/// code), whose password the page asked again when the command lets someone in (lib.rs's `/phai/ssh`).
fn command_as(req: &Request, m: &Machine, drives: &[PathBuf], page: Option<&str>) -> Result<Value, Fault> {
    let text = |name: &str| crate::text_arg(req, name);
    if req.cmd == "ssh-state" {
        return Ok(state_value(&access::state(m), drives));
    }
    // closing the door asks no password of an administrator; letting someone in asks it, or the screen's
    // word that its session had it typed within 15 minutes (`confirmed`: the socket is root's alone)
    let login = text("login").unwrap_or_default();
    let confirmed = crate::arg(req, "confirmed").and_then(Value::as_bool) == Some(true);
    let who = match page {
        Some(l) => Ok(Allowed::vouched(l)),
        None if confirmed || matches!(req.cmd.as_str(), "ssh-off" | "ssh-key-remove") => Allowed::member(m, login),
        None => Allowed::local(m, login, text("password").unwrap_or_default()),
    }
    .map_err(|d| refused(&d))?;
    match req.cmd.as_str() {
        "ssh-on" | "ssh-off" => {
            let (s, note) = access::switch(m, &who, req.cmd == "ssh-on").map_err(|d| refused(&d))?;
            let mut v = state_value(&s, drives);
            if let Value::Object(o) = &mut v {
                o.push(("note".into(), Value::from(note.as_str())));
            }
            Ok(v)
        }
        "ssh-key-make" => {
            let to = PathBuf::from(text("to").unwrap_or_default());
            let made = access::make_key(m, &who, text("passphrase").unwrap_or_default(), &to, drives).map_err(|d| refused(&d))?;
            Ok(Value::object([
                ("fingerprint", Value::from(made.fingerprint.as_str())),
                ("private", Value::from(made.private.to_string_lossy().as_ref())),
                ("public", Value::from(made.public.to_string_lossy().as_ref())),
            ]))
        }
        "ssh-key-add" => {
            let k = match (text("file"), text("text")) {
                (Some(f), _) => access::add_key_file(m, &who, &PathBuf::from(f), drives),
                (None, Some(t)) => access::add_key_text(m, &who, t),
                (None, None) => return Err(Fault::new(Code::BadArgs, "ssh-key-add needs file or text")),
            }
            .map_err(|d| refused(&d))?;
            Ok(Value::object([("fingerprint", Value::from(k.fingerprint.as_str())), ("name", Value::from(k.name.as_str()))]))
        }
        "ssh-key-remove" => {
            let k = access::remove_key(m, &who, text("fingerprint").unwrap_or_default()).map_err(|d| refused(&d))?;
            Ok(Value::object([("fingerprint", Value::from(k.fingerprint.as_str())), ("name", Value::from(k.name.as_str()))]))
        }
        other => Err(Fault::new(Code::UnknownCommand, format!("no command {other:?}"))),
    }
}

/// A command of the admin pages (web.rs): `login` the admin they signed in; a refusal as its text.
#[cfg(unix)]
pub fn for_page(cmd: &str, login: &str, args: Vec<(String, Value)>) -> Result<Value, String> {
    let mut args = args;
    if cmd != "ssh-state" {
        args.push(("login".into(), Value::from(login)));
    }
    let req = Request { id: 0, cmd: cmd.to_string(), args };
    let drives: Vec<PathBuf> = crate::disk::usb_drives().into_iter().map(PathBuf::from).collect();
    command_as(&req, &Machine::this(), &drives, (cmd != "ssh-state").then_some(login)).map_err(|f| f.message)
}

#[cfg(not(unix))]
#[allow(dead_code)]
pub fn for_page(cmd: &str, _login: &str, _args: Vec<(String, Value)>) -> Result<Value, String> {
    Err(format!("{cmd}: Linux only"))
}

/// The commands on this machine: "/", the USB drives mounted now.
#[cfg(unix)]
pub fn command(req: &Request) -> Result<Value, Fault> {
    let drives: Vec<PathBuf> = crate::disk::usb_drives().into_iter().map(PathBuf::from).collect();
    command_on(req, &Machine::this(), &drives)
}

#[cfg(not(unix))]
#[allow(dead_code)]
pub fn command(req: &Request) -> Result<Value, Fault> {
    Err(Fault::new(Code::Failed, format!("{}: Linux only", req.cmd)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(_: &[&str]) -> Result<String, String> {
        Ok(String::new())
    }

    fn rand(n: usize) -> Vec<u8> {
        static N: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
        vec![N.fetch_add(1, std::sync::atomic::Ordering::SeqCst); n]
    }

    /// The commands through the same checks as the window: a wrong password refused with Thai and
    /// English, a right one turns it on and adds a key; the state lists the stick's `.pub`.
    #[test]
    fn the_commands_ask_the_person_first() {
        let root = std::env::temp_dir().join(format!("phaid-ssh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["etc", "usr/local/bin", "usb"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let hash = phai_crypto::shacrypt::sha512_crypt(b"right one", b"saltsalt", None);
        std::fs::write(root.join("etc/passwd"), "rung:x:1000:1000::/home/rung:/bin/sh\n").unwrap();
        std::fs::write(root.join("etc/group"), "wheel:x:10:rung\n").unwrap();
        std::fs::write(root.join("etc/shadow"), format!("rung:{hash}:20000:0:::::\n")).unwrap();
        std::fs::write(root.join("usr/local/bin/phai-ssh"), "").unwrap();
        let usb = root.join("usb");
        let key = phai_ssh::keys::HostKey::from_seed([4; 32]).public_line("helper");
        std::fs::write(usb.join("helper.pub"), &key).unwrap();
        let m = Machine { root: root.clone(), random: rand, run: ok, now: || 1_797_845_400, pause: |_| {} };
        let drives = vec![usb.clone()];
        let ask = |cmd: &str, args: Vec<(&str, &str)>| {
            let a = args.into_iter().map(|(k, v)| (k.to_string(), Value::from(v))).collect();
            let r = phai_ipc::parse_request(&phai_ipc::request_with(1, cmd, a)).unwrap();
            command_on(&r, &m, &drives)
        };
        let s = ask("ssh-state", vec![]).unwrap();
        assert_eq!(s.get("on").and_then(Value::as_bool), Some(false));
        let pubs = s.get("pubs").and_then(Value::as_array).unwrap();
        assert_eq!(pubs.len(), 1);
        assert!(pubs[0].get("fingerprint").and_then(Value::as_str).unwrap().starts_with("SHA256:"));
        let e = ask("ssh-on", vec![("login", "rung"), ("password", "wrong")]).unwrap_err();
        assert!(e.message.starts_with("refused (Wrong password") && e.message.contains("| รหัสผ่านไม่ถูก"), "{}", e.message);
        assert!(!e.message.contains("wrong"), "the password is never said back");
        let s = ask("ssh-on", vec![("login", "rung"), ("password", "right one")]).unwrap();
        assert_eq!(s.get("on").and_then(Value::as_bool), Some(true));
        let file = usb.join("helper.pub").to_string_lossy().into_owned();
        let k = ask("ssh-key-add", vec![("login", "rung"), ("password", "right one"), ("file", &file)]).unwrap();
        assert_eq!(k.get("name").and_then(Value::as_str), Some("helper"));
        let e = ask("ssh-key-add", vec![("login", "rung"), ("password", "right one")]).unwrap_err();
        assert_eq!(e.code, Code::BadArgs);
        let fp = k.get("fingerprint").and_then(Value::as_str).unwrap().to_string();
        // closing the door: an administrator, no password; someone else refused
        assert!(ask("ssh-key-remove", vec![("login", "nobody"), ("fingerprint", &fp)]).is_err());
        ask("ssh-key-remove", vec![("login", "rung"), ("fingerprint", &fp)]).unwrap();
        let s = ask("ssh-off", vec![("login", "rung")]).unwrap();
        assert_eq!(s.get("on").and_then(Value::as_bool), Some(false));
        // the screen's word that the password was typed within 15 minutes, for an administrator only
        let a = vec![("login".to_string(), Value::from("rung")), ("confirmed".to_string(), Value::from(true))];
        let r = phai_ipc::parse_request(&phai_ipc::request_with(2, "ssh-on", a)).unwrap();
        assert_eq!(command_on(&r, &m, &drives).unwrap().get("on").and_then(Value::as_bool), Some(true));
        let a = vec![("login".to_string(), Value::from("nobody")), ("confirmed".to_string(), Value::from(true))];
        let r = phai_ipc::parse_request(&phai_ipc::request_with(3, "ssh-on", a)).unwrap();
        assert!(command_on(&r, &m, &drives).is_err());
        let s = ask("ssh-off", vec![("login", "rung")]).unwrap();
        assert_eq!(s.get("on").and_then(Value::as_bool), Some(false));
        assert_eq!(s.get("keys").and_then(Value::as_array).map(|k| k.len()), Some(0));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
