//! One look at one queued message (docs/mail.md ม3): its waiting recipients grouped by domain,
//! each domain tried through [`Net`], what each recipient got written back, the sender told what
//! failed (and, once, what is late), the message removed when nothing waits. The network is behind
//! [`Net`], so all of this is tested without one.

use crate::book::{Book, Lookup};
use crate::client::Outcome;
use crate::dsn::{self, Failed, Report};
use crate::queue::{self, Entry, State, WARN_AFTER};
use crate::settings::Settings;
use crate::smtp::Store;
use std::collections::BTreeMap;
use std::path::Path;

/// The way to other servers.
pub trait Net {
    /// `rcpts` (all at `domain`) given `message` from `from`: one outcome for each, in order.
    fn deliver(&self, domain: &str, from: &str, rcpts: &[String], message: &Path) -> Vec<Outcome>;
}

pub struct Work<'a> {
    pub root: &'a Path,
    pub settings: &'a Settings,
    pub book: &'a Book,
    pub store: &'a dyn Store,
    pub now: u64,
    pub offset: i32,
    pub log: &'a dyn Fn(&str),
}

fn domain_of(a: &str) -> String {
    a.rsplit_once('@').map(|(_, d)| d.trim_end_matches('.').to_ascii_lowercase()).unwrap_or_default()
}

/// What became of the message: the log's lines are written as it goes.
#[derive(Debug, PartialEq)]
pub enum After {
    /// Every recipient done or failed: removed.
    Finished,
    /// Some still wait; tried again at this time.
    Waiting(u64),
    /// Not due yet, or not readable.
    Untouched,
}

/// Tries `id` when it is due (or `force`).
pub fn work(w: &Work, id: &str, net: &dyn Net, force: bool) -> After {
    let Some(mut e) = queue::load(w.root, id, w.now) else { return After::Untouched };
    if !force && e.next > w.now {
        return After::Waiting(e.next);
    }
    let before: Vec<State> = e.to.iter().map(|r| r.state).collect();
    if w.settings.send_out {
        let mut by_domain: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, r) in e.to.iter().enumerate() {
            if r.state == State::Waiting {
                by_domain.entry(domain_of(&r.addr)).or_default().push(i);
            }
        }
        let msg = queue::message_path(w.root, id);
        for (domain, idx) in by_domain {
            let rcpts: Vec<String> = idx.iter().map(|&i| e.to[i].addr.clone()).collect();
            let out = net.deliver(&domain, &e.from, &rcpts, &msg);
            for (k, &i) in idx.iter().enumerate() {
                let r = &mut e.to[i];
                match out.get(k).cloned().unwrap_or(Outcome::Later("no answer".into(), 0)) {
                    Outcome::Sent(said) => {
                        r.state = State::Done;
                        r.said = said;
                        (w.log)(&format!("ส่งออก {id} <{}> -> <{}>: {}", e.from, r.addr, r.said));
                    }
                    Outcome::Never(said, _) => {
                        r.state = State::Failed;
                        r.said = said;
                        (w.log)(&format!("ส่งออกไม่ได้ {id} <{}> -> <{}>: {}", e.from, r.addr, r.said));
                    }
                    Outcome::Later(said, _) => {
                        r.said = said;
                        (w.log)(&format!("ส่งออกยังไม่ได้ {id} <{}> -> <{}>: {} (ลองใหม่)", e.from, r.addr, r.said));
                    }
                }
            }
        }
        e.tried(w.now);
    }
    if e.expired(w.now) {
        for r in e.to.iter_mut().filter(|r| r.state == State::Waiting) {
            r.state = State::Failed;
            if !w.settings.send_out {
                r.said = "sending out of the office was turned off (send-out = no) for 5 days".into();
            } else {
                r.said = format!("gave up after 5 days; last: {}", if r.said.is_empty() { "no answer" } else { &r.said });
            }
        }
    }
    // the sender told of each newly failed recipient, in one message
    let newly: Vec<usize> = (0..e.to.len()).filter(|&i| before[i] != State::Failed && e.to[i].state == State::Failed).collect();
    if !newly.is_empty() && !tell(w, &e, &newly, false) {
        // the sender could not be told (no room on the disk): kept, and tried (and told) again
        for &i in &newly {
            e.to[i].state = State::Waiting;
        }
        if e.expired(w.now) {
            e.next = w.now + queue::wait_after(1);
        }
    }
    if e.waiting().next().is_none() {
        queue::remove(w.root, id);
        return After::Finished;
    }
    if !e.warned && w.now.saturating_sub(e.made) >= WARN_AFTER {
        let late: Vec<usize> = (0..e.to.len()).filter(|&i| e.to[i].state == State::Waiting).collect();
        e.warned = tell(w, &e, &late, true);
    }
    if let Err(err) = queue::save(w.root, &e) {
        (w.log)(&format!("the queue: {id}: {err}"));
    }
    After::Waiting(e.next)
}

/// A notification into the sender's box (the sender is always the office's: submission's rule).
fn tell(w: &Work, e: &Entry, which: &[usize], delayed: bool) -> bool {
    let (local, domain) = e.from.rsplit_once('@').unwrap_or((&e.from, ""));
    let boxes = match w.book.lookup(local, &domain.trim_end_matches('.').to_ascii_lowercase()) {
        Lookup::Boxes(b) => b,
        _ => {
            (w.log)(&format!("no box for <{}>: the notification of {} is dropped", e.from, e.id));
            return true;
        }
    };
    let msg = std::fs::read(queue::message_path(w.root, &e.id)).unwrap_or_default();
    let failed: Vec<Failed> = which
        .iter()
        .map(|&i| {
            let r = &e.to[i];
            let code = r.said.get(..3).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0);
            Failed { addr: &r.addr, said: &r.said, code }
        })
        .collect();
    let token = format!("{}.{}", e.id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', ""), if delayed { "late" } else { "fail" });
    let report = Report {
        host: &w.settings.hostname,
        sender: &e.from,
        delayed,
        failed: &failed,
        header: dsn::header_of(&msg),
        arrived: e.made as i64,
        now: w.now as i64,
        offset: w.offset,
        token: &token,
    };
    let mut body = b"Return-Path: <>\r\n".to_vec();
    body.extend_from_slice(&dsn::build(&report));
    let done = w.store.draft().and_then(|mut d| {
        d.write(&body).map_err(|e| e.to_string())?;
        d.finish(&boxes, None)
    });
    match done {
        Ok(name) => {
            (w.log)(&format!("แจ้ง <{}> ว่า{} {}: {name}", e.from, if delayed { "ยังส่งไม่ถึง" } else { "ส่งไม่ถึง" }, e.id));
            true
        }
        Err(err) => {
            (w.log)(&format!("cannot tell <{}> about {}: {err}", e.from, e.id));
            false
        }
    }
}
