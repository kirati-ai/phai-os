//! The window's worker: one thread that asks the engine (phai_universal) one thing after another and says what it is doing, so the window never waits.

use phai_bundle::debian::Index;
use phai_universal::catalogue::App;
use phai_universal::family::Family;
use phai_universal::programs::{self, Plan, Program, What};
use phai_universal::{lists, Home, Trouble, Work};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Debug)]
pub enum Ask {
    /// The lists here read.
    Apps,
    /// Another family from now on; its lists read, or brought when there are none.
    Turn(&'static Family),
    /// The lists brought new, then read.
    Refresh,
    Plan(What),
    Install(Box<Plan>, Option<App>, bool),
    Remove(String),
    Network(String, bool),
    Newer,
    UpdateAll,
}

/// What the worker says.
#[derive(Debug)]
pub enum Told {
    Now(Work),
    /// The programs there are, and when their list was made.
    Apps(Vec<App>, Option<u64>),
    Plan(What, Result<Box<Plan>, Trouble>),
    Newer(Vec<(Program, Plan)>),
    /// Done, in words for the person.
    Done(String),
    Failed(Trouble),
}

pub struct Worker {
    ask: Sender<Ask>,
    pub told: Receiver<Told>,
    stop: Arc<AtomicBool>,
}

/// The file or the name a plan is for.
pub fn same(a: &What, b: &What) -> bool {
    match (a, b) {
        (What::Named(a), What::Named(b)) => a == b,
        (What::File(a), What::File(b)) => a == b,
        _ => false,
    }
}

impl Worker {
    pub fn new(h: Home, f: &'static Family) -> Worker {
        let (ask, asked) = channel();
        let (tell, told) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let mut hand = Hand { h, f, index: None, tell, stop: stop.clone() };
        std::thread::spawn(move || {
            let mut next: Vec<Ask> = vec![];
            loop {
                if next.is_empty() {
                    match asked.recv() {
                        Ok(a) => next.push(a),
                        Err(_) => return,
                    }
                }
                next.extend(asked.try_iter());
                let a = next.remove(0);
                // a program passed over quickly in the list: only the last one looked at is worked out
                if matches!(a, Ask::Plan(_)) && next.iter().any(|n| matches!(n, Ask::Plan(_))) {
                    continue;
                }
                let long = matches!(a, Ask::Refresh | Ask::Turn(_) | Ask::Install(..) | Ask::UpdateAll);
                let did = hand.go(a);
                if long {
                    // "stop" was for this one
                    hand.stop.store(false, Ordering::Relaxed);
                }
                if hand.tell.send(did.unwrap_or_else(Told::Failed)).is_err() {
                    return;
                }
            }
        });
        Worker { ask, told, stop }
    }

    pub fn ask(&self, a: Ask) {
        let _ = self.ask.send(a);
    }

    /// What is being brought stops; what came is kept, to go on from.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct Hand {
    h: Home,
    f: &'static Family,
    /// All the family's packages, read when first needed.
    index: Option<Index>,
    tell: Sender<Told>,
    stop: Arc<AtomicBool>,
}

impl Hand {
    fn index(&mut self) -> Result<&Index, Trouble> {
        if self.index.is_none() {
            self.index = Some(lists::index(&self.h, self.f)?);
        }
        Ok(self.index.as_ref().expect("read above"))
    }

    /// What is newer, of every family whose programs are here; one family's packages are held at a time.
    fn newer(&mut self) -> Result<Vec<(&'static Family, Program, Plan)>, Trouble> {
        let mut all = vec![];
        for f in programs::families(&self.h) {
            let h = self.h.clone();
            let new = if f.id == self.f.id {
                programs::newer(&h, f, self.index()?)
            } else if lists::when(&h, f).is_some() {
                programs::newer(&h, f, &lists::index(&h, f)?)
            } else {
                continue;
            };
            all.extend(new.into_iter().map(|(p, n)| (f, p, n)));
        }
        Ok(all)
    }

    fn apps(&self) -> Result<Told, Trouble> {
        Ok(Told::Apps(lists::apps(&self.h, self.f)?, lists::when(&self.h, self.f)))
    }

    fn go(&mut self, a: Ask) -> Result<Told, Trouble> {
        let tell = self.tell.clone();
        let say = move |w: Work| {
            let _ = tell.send(Told::Now(w));
        };
        let stop = self.stop.clone();
        Ok(match a {
            Ask::Apps => self.apps()?,
            Ask::Turn(f) => {
                if f.id != self.f.id {
                    (self.f, self.index) = (f, None);
                    programs::remember(&self.h, f)?;
                }
                if lists::when(&self.h, f).is_none() {
                    lists::refresh(&self.h, f, &say, &stop)?;
                }
                self.apps()?
            }
            Ask::Refresh => {
                lists::refresh(&self.h, self.f, &say, &stop)?;
                self.index = None;
                for f in programs::families(&self.h).into_iter().filter(|f| f.id != self.f.id) {
                    lists::refresh(&self.h, f, &say, &stop)?;
                }
                self.apps()?
            }
            Ask::Plan(w) => {
                let h = self.h.clone();
                let p = self.index().and_then(|i| programs::plan(&h, i, &w)).map(Box::new);
                Told::Plan(w, p)
            }
            Ask::Install(p, app, network) => {
                let p = programs::install(&self.h, self.f, &p, app.as_ref(), network, &say, &stop)?;
                Told::Done(format!("ติดตั้ง {} แล้ว", p.title()))
            }
            Ask::Remove(name) => {
                let title = programs::one(&self.h, &name).map_or_else(|_| name.clone(), |p| p.title().to_owned());
                let moved = programs::remove(&self.h, &name)?;
                Told::Done(match moved.as_deref().map(|p| p.strip_prefix(&self.h.home).unwrap_or(p).display().to_string()) {
                    Some(at) => format!("ถอน {title} แล้ว ย้ายไฟล์ที่บันทึกไว้ไปที่ {at}"),
                    None => format!("ถอน {title} แล้ว ไม่เหลือไฟล์ค้าง"),
                })
            }
            Ask::Network(name, on) => {
                programs::network(&self.h, &name, on)?;
                Told::Done(if on { "ใช้อินเทอร์เน็ตได้ตั้งแต่เปิดครั้งหน้า" } else { "ใช้อินเทอร์เน็ตไม่ได้ตั้งแต่เปิดครั้งหน้า" }.into())
            }
            Ask::Newer => Told::Newer(self.newer()?.into_iter().map(|(_, p, n)| (p, n)).collect()),
            Ask::UpdateAll => {
                let list = self.newer()?;
                let mut open = vec![];
                for (f, p, plan) in &list {
                    match programs::install(&self.h, f, plan, None, p.network, &say, &stop) {
                        Err(Trouble::Open(n)) => open.push(n),
                        r => drop(r?),
                    }
                }
                let left = if open.is_empty() { String::new() } else { format!(" ยังไม่ได้อัปเดต {} เพราะเปิดอยู่", open.join(", ")) };
                Told::Done(format!("อัปเดตแล้ว {} โปรแกรม{left}", list.len() - open.len()))
            }
        })
    }
}

/// A person's own file as they gave it.
pub fn file(a: &str) -> Option<PathBuf> {
    std::fs::canonicalize(a).ok().filter(|p| p.is_file())
}
