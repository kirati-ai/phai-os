//! Mail waiting to go out of the office (docs/mail.md ม3): `ROOT/.queue/ID` is the message (a hard
//! link of the file the boxes got, or the file alone), `ROOT/.queue/ID.env` its envelope as text:
//!
//! ```text
//! phai-queue 1
//! from somchai@example.co.th
//! made 1797130801
//! tries 2
//! next 1797131701
//! warned no
//! to waiting friend@example.com
//! to done other@example.org 250 2.0.0 Ok
//! to failed nobody@example.net 550 5.1.1 No such user
//! ```
//!
//! The envelope is written whole into `ID.env.new`, synced and renamed over the old one, so a
//! machine that stops halfway leaves the old envelope or the new, never half of one. A message
//! without an envelope (stopped between the two) is removed after a day; an envelope without its
//! message is removed at once.
//!
//! What it bears: thousands of messages (one directory read and one small file each per look,
//! nothing kept in memory between looks), envelopes edited by hand or broken (read what is right,
//! a broken one put aside as `ID.env.bad`), the clock moved back (`next` far ahead is brought
//! within the schedule's longest wait).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const QUEUE: &str = ".queue";
/// How long a message is tried before it is given up and its sender told (RFC 5321 4.5.4.1: 4-5 days).
pub const GIVE_UP: u64 = 5 * 86400;
/// After this long still waiting, the sender is told once that it is late (RFC 3464 "delayed").
pub const WARN_AFTER: u64 = 4 * 3600;
/// Waits between tries (RFC 5321 4.5.4.1: at least 30 minutes after the first few).
const WAITS: [u64; 6] = [5 * 60, 15 * 60, 30 * 60, 3600, 2 * 3600, 4 * 3600];
/// At most this many recipients in one envelope (smtp::MAX_RECIPIENTS).
const MAX_TO: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rcpt {
    pub addr: String,
    pub state: State,
    /// What the other side last said (or why it could not be reached).
    pub said: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    /// The sender (never empty: a bounce is never queued to go out).
    pub from: String,
    pub made: u64,
    pub tries: u32,
    pub next: u64,
    pub warned: bool,
    pub to: Vec<Rcpt>,
}

/// Seconds to wait after the `tries`-th try.
pub fn wait_after(tries: u32) -> u64 {
    WAITS[(tries.saturating_sub(1) as usize).min(WAITS.len() - 1)]
}

fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(500).collect()
}

impl Entry {
    pub fn new(id: &str, from: &str, to: &[String], now: u64) -> Entry {
        Entry {
            id: id.to_string(),
            from: from.to_string(),
            made: now,
            tries: 0,
            next: now,
            warned: false,
            to: to.iter().map(|a| Rcpt { addr: a.clone(), state: State::Waiting, said: String::new() }).collect(),
        }
    }

    pub fn text(&self) -> String {
        let mut t = format!("phai-queue 1\nfrom {}\nmade {}\ntries {}\nnext {}\nwarned {}\n", one_line(&self.from), self.made, self.tries, self.next, if self.warned { "yes" } else { "no" });
        for r in &self.to {
            let st = match r.state {
                State::Waiting => "waiting",
                State::Done => "done",
                State::Failed => "failed",
            };
            t += &format!("to {st} {}", one_line(&r.addr).replace(' ', ""));
            if !r.said.is_empty() {
                t += &format!(" {}", one_line(&r.said));
            }
            t.push('\n');
        }
        t
    }

    pub fn parse(id: &str, text: &str, now: u64) -> Option<Entry> {
        let mut lines = text.lines();
        if lines.next()? != "phai-queue 1" {
            return None;
        }
        let mut e = Entry { id: id.to_string(), from: String::new(), made: now, tries: 0, next: now, warned: false, to: Vec::new() };
        for l in lines {
            let (k, v) = l.split_once(' ').unwrap_or((l, ""));
            match k {
                "from" => e.from = v.trim().to_string(),
                "made" => e.made = v.parse().ok()?,
                "tries" => e.tries = v.parse().ok()?,
                "next" => e.next = v.parse().ok()?,
                "warned" => e.warned = v == "yes",
                "to" => {
                    let mut it = v.splitn(3, ' ');
                    let state = match it.next()? {
                        "waiting" => State::Waiting,
                        "done" => State::Done,
                        "failed" => State::Failed,
                        _ => return None,
                    };
                    let addr = it.next()?.to_string();
                    if addr.is_empty() || !addr.contains('@') {
                        return None;
                    }
                    if e.to.len() < MAX_TO {
                        e.to.push(Rcpt { addr, state, said: it.next().unwrap_or("").to_string() });
                    }
                }
                _ => {}
            }
        }
        if e.from.is_empty() || e.to.is_empty() {
            return None;
        }
        // the clock moved back: never wait longer than the schedule says
        if e.next > now + WAITS[WAITS.len() - 1] {
            e.next = now;
        }
        if e.made > now {
            e.made = now;
        }
        Some(e)
    }

    pub fn waiting(&self) -> impl Iterator<Item = &Rcpt> {
        self.to.iter().filter(|r| r.state == State::Waiting)
    }

    /// After a try: the next one scheduled, or none left.
    pub fn tried(&mut self, now: u64) {
        self.tries += 1;
        self.next = now + wait_after(self.tries);
    }

    pub fn expired(&self, now: u64) -> bool {
        now.saturating_sub(self.made) >= GIVE_UP
    }
}

pub fn dir(root: &Path) -> PathBuf {
    root.join(QUEUE)
}

fn env_path(root: &Path, id: &str) -> PathBuf {
    dir(root).join(format!("{id}.env"))
}

pub fn message_path(root: &Path, id: &str) -> PathBuf {
    dir(root).join(id)
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && !id.contains(['/', '\\', '\0']) && !id.ends_with(".env") && !id.ends_with(".new") && !id.ends_with(".bad")
}

/// The queue's folder, private.
pub fn make(root: &Path) -> io::Result<PathBuf> {
    let d = dir(root);
    match fs::create_dir(&d) {
        Ok(()) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&d, fs::Permissions::from_mode(0o700))?;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    Ok(d)
}

/// The envelope written whole, then moved into place.
pub fn save(root: &Path, e: &Entry) -> io::Result<()> {
    if !id_ok(&e.id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a queue id"));
    }
    let to = env_path(root, &e.id);
    let tmp = dir(root).join(format!("{}.env.new", e.id));
    let mut f = fs::File::create(&tmp)?;
    f.write_all(e.text().as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, &to)?;
    if let Ok(d) = fs::File::open(dir(root)) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// A message (already written at `file`) put into the queue for `to`: linked, then its envelope.
pub fn add(root: &Path, file: &Path, id: &str, from: &str, to: &[String], now: u64) -> io::Result<()> {
    if !id_ok(id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a queue id"));
    }
    make(root)?;
    let m = message_path(root, id);
    fs::hard_link(file, &m)?;
    if let Err(e) = save(root, &Entry::new(id, from, to, now)) {
        let _ = fs::remove_file(&m);
        return Err(e);
    }
    Ok(())
}

pub fn load(root: &Path, id: &str, now: u64) -> Option<Entry> {
    let text = fs::read_to_string(env_path(root, id)).ok()?;
    match Entry::parse(id, &text, now) {
        Some(e) => Some(e),
        None => {
            let _ = fs::rename(env_path(root, id), dir(root).join(format!("{id}.env.bad")));
            None
        }
    }
}

/// The message and its envelope gone (every recipient done or failed and the sender told).
pub fn remove(root: &Path, id: &str) {
    let _ = fs::remove_file(env_path(root, id));
    let _ = fs::remove_file(message_path(root, id));
}

/// The ids in the queue, oldest name first. Messages without an envelope a day old, and
/// envelopes without a message, are cleared on the way.
pub fn ids(root: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir(root)) else { return Vec::new() };
    let mut msgs = Vec::new();
    let mut envs = std::collections::HashSet::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_suffix(".env") {
            envs.insert(id.to_string());
        } else if name.ends_with(".new") {
            // a write stopped halfway: the envelope before it stays
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 3600);
            if old {
                let _ = fs::remove_file(e.path());
            }
        } else if id_ok(&name) {
            msgs.push((name, e.metadata().and_then(|m| m.modified()).ok()));
        }
    }
    let mut out = Vec::new();
    for (id, mtime) in msgs {
        if envs.remove(&id) {
            out.push(id);
        } else if mtime.and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 86400) {
            let _ = fs::remove_file(message_path(root, &id));
        }
    }
    for id in envs {
        let _ = fs::remove_file(env_path(root, &id));
    }
    out.sort();
    out
}
