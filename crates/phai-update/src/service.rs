//! `phai-update serve`: the one that installs, on both editions (docs/update-format.md 8). It runs as root and
//! listens on a socket of this machine alone; the windows run as the person, look for updates and bring them, then
//! hand the file's bytes over here. It takes them only from the machine's administrators (root, or the group
//! wheel, by the kernel's word), never opens a path it is told, and believes the file for its signature alone.
//!
//! Asking: the file's size (8 bytes, little-endian), then its bytes. Answers, a line each: `checking`, `backup`,
//! `applying`, then `done VERSION` or `error WORDS`.

use crate::{install, Doing, Error, MAX_FILE, STATE_DIR};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

pub const SOCKET: &str = "/run/phai-update.sock";

/// An update a power cut stopped, finished; phaid asks too, so one waits for the other.
pub fn resume_machine() -> Result<Option<String>, Error> {
    let state = Path::new(STATE_DIR);
    if !state.join("state").exists() {
        return Ok(None);
    }
    let held = std::fs::File::create(state.join("lock")).map_err(|e| Error::Io(e.to_string()))?;
    held.lock().map_err(|e| Error::Io(e.to_string()))?;
    crate::resume(Path::new("/"), state)
}

/// Listens for good. One asker at a time: an install is one at a time anyway.
pub fn serve() -> std::io::Result<()> {
    match resume_machine() {
        Ok(Some(v)) => eprintln!("phai-update: finished the update to {v} that was stopped"),
        Ok(None) => {}
        Err(e) => eprintln!("phai-update: finishing a stopped update: {e}"),
    }
    // under the lock, as an install is: phaid may be at one
    if let Ok(held) = std::fs::create_dir_all(STATE_DIR).and_then(|()| std::fs::File::create(Path::new(STATE_DIR).join("lock"))) {
        if held.lock().is_ok() {
            crate::firewall::renew(Path::new(STATE_DIR));
        }
    }
    // the start after a new kernel, and a kernel a power cut left waiting
    std::thread::spawn(|| {
        let state = Path::new(STATE_DIR);
        crate::kernel::watch(state);
        let held = std::fs::File::create(state.join("lock")).and_then(|f| f.lock().map(|()| f));
        match held.map(|_f| crate::kernel::take_waiting(state)) {
            Ok(Ok(Some(p))) => eprintln!("phai-update: the new kernel ({}) is tried at the next start", p.letter() as char),
            Ok(Err(e)) => eprintln!("phai-update: the new kernel is not put in: {e}"),
            _ => {}
        }
    });
    let _ = std::fs::remove_file(SOCKET);
    let l = UnixListener::bind(SOCKET)?;
    // anyone may knock; who they are is asked of the kernel below
    std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o666))?;
    for s in l.incoming() {
        match s {
            Ok(s) => {
                let read = |p| std::fs::read_to_string(p).unwrap_or_default();
                let may = phai_sys::peer::uid(&s).is_some_and(|u| phai_sys::peer::administers(u, &read("/etc/passwd"), &read("/etc/group")));
                if let Some(v) = answer(s, may, &|d, said| install(d, said).map(|(u, _, _)| u.manifest.version)) {
                    eprintln!("phai-update: updated to {v}; starting again");
                    restart();
                }
            }
            Err(e) => {
                eprintln!("phai-update: {e}");
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
    Ok(())
}

type Install<'a> = &'a dyn Fn(&[u8], &dyn Fn(Doing)) -> Result<String, Error>;

/// One asker heard and answered; the version when it was installed.
fn answer(mut s: UnixStream, may: bool, install: Install) -> Option<String> {
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(30)));
    let r = take(&mut s, may).and_then(|data| {
        install(&data, &|d| {
            // the window may be closed by now: the install goes on
            let _ = s.try_clone().and_then(|mut s| {
                s.write_all(match d {
                    Doing::Checking => b"checking\n",
                    Doing::BackingUp => b"backup\n",
                    Doing::Applying => b"applying\n",
                })
            });
        })
    });
    let _ = s.write_all(match &r {
        Ok(v) => format!("done {v}\n"),
        Err(e) => format!("error {}\n", e.to_string().replace('\n', " ")),
    }
    .as_bytes());
    r.ok()
}

fn take(s: &mut UnixStream, may: bool) -> Result<Vec<u8>, Error> {
    // refused before anything of theirs is read into memory
    if !may {
        return Err(Error::Io("only the machine's administrators may install updates".into()));
    }
    let cut = |e: std::io::Error| Error::Format(format!("cut short: {e}"));
    let mut n = [0u8; 8];
    s.read_exact(&mut n).map_err(cut)?;
    let n = u64::from_le_bytes(n);
    if n == 0 || n > MAX_FILE {
        return Err(Error::Format(format!("{n} bytes is no update's size")));
    }
    let mut data = Vec::new();
    s.take(n).read_to_end(&mut data).map_err(cut)?;
    if data.len() as u64 != n {
        return Err(Error::Format("cut short".into()));
    }
    Ok(data)
}

/// The services whose files may be new start again (the answer has gone out); the windows and the screen at the
/// machine's next start.
fn restart() {
    let mut cmd = String::from("sleep 1");
    for (file, name) in [("/usr/local/bin/phaid", "phaid"), ("/usr/local/bin/phai-update", "phai-update")] {
        if Path::new(file).exists() {
            cmd += &format!("; {}", phai_sys::init::restart_command(name));
        }
    }
    let _ = std::process::Command::new("/bin/sh").args(["-c", &cmd]).env("PATH", "/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin").spawn();
}

/// Hands `data` over and waits, as the person: each step said as it comes, then the version installed or why not.
pub fn ask(data: &[u8], said: &dyn Fn(Doing)) -> Result<String, String> {
    let mut s = UnixStream::connect(SOCKET).map_err(|e| format!("{SOCKET}: {e}"))?;
    send(&mut s, data, said)
}

fn send(s: &mut UnixStream, data: &[u8], said: &dyn Fn(Doing)) -> Result<String, String> {
    // refused before all is sent: its words are still there to read
    let sent = s.write_all(&(data.len() as u64).to_le_bytes()).and_then(|_| s.write_all(data));
    for l in BufReader::new(s.take(64 * 1024)).lines() {
        let l = l.map_err(|e| e.to_string())?;
        match l.split_once(' ').unwrap_or((&l, "")) {
            ("checking", _) => said(Doing::Checking),
            ("backup", _) => said(Doing::BackingUp),
            ("applying", _) => said(Doing::Applying),
            ("done", v) => return Ok(v.into()),
            ("error", why) => return Err(why.into()),
            _ => return Err(format!("not an answer: {l}")),
        }
    }
    sent.map_err(|e| e.to_string())?;
    Err("the updater went away before it finished; look at /var/log/phai-update.log".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// `data` sent to an answerer that installs with `install`; the steps heard and what came back.
    fn talk(may: bool, data: &[u8], install: impl Fn(&[u8], &dyn Fn(Doing)) -> Result<String, Error> + Send + 'static) -> (Vec<Doing>, Result<String, String>) {
        let (mut a, b) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || answer(b, may, &install));
        let heard = RefCell::new(Vec::new());
        let r = send(&mut a, data, &|d| heard.borrow_mut().push(d));
        drop(a);
        t.join().unwrap();
        (heard.into_inner(), r)
    }

    #[test]
    fn an_update_is_handed_over_and_its_steps_heard() {
        let file = vec![7u8; 300_000];
        let same = file.clone();
        let (heard, r) = talk(true, &file, move |d, said| {
            assert_eq!(d, same);
            [Doing::Checking, Doing::BackingUp, Doing::Applying].into_iter().for_each(said);
            Ok("1.0.1".into())
        });
        assert_eq!((heard.len(), r), (3, Ok("1.0.1".into())));
        let (_, r) = talk(true, &file, |_, _| Err(Error::Busy));
        assert!(r.unwrap_err().starts_with("busy"));
    }

    #[test]
    fn others_and_wrong_sizes_are_refused_before_anything_is_installed() {
        let never = |_: &[u8], _: &dyn Fn(Doing)| -> Result<String, Error> { panic!("installed") };
        assert!(talk(false, &[1; 10], never).1.is_err(), "not an administrator");
        assert!(talk(true, &[], never).1.is_err(), "nothing sent");
        for (n, body) in [(MAX_FILE + 1, &b"x"[..]), (u64::MAX, b"x"), (100, b"short")] {
            let (mut a, b) = UnixStream::pair().unwrap();
            a.write_all(&n.to_le_bytes()).unwrap();
            a.write_all(body).unwrap();
            a.shutdown(std::net::Shutdown::Write).unwrap();
            assert_eq!(answer(b, true, &never), None, "{n}");
        }
    }
}
