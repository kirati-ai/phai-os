//! Work from another thread on the window's - WinForms' `Invoke` and `BeginInvoke`, the same [`Invoker`] and
//! [`Work`] as on Windows (`crate::invoke` there). A worker thread that has read a file or asked a server hands
//! what it found to the window this way; the program's thread runs it, with the program and its controls, at
//! the window's next tick (the window ticks 60 times a second, and [`crate::drawn::wake`] wakes it at once
//! where the system can).
//!
//! What if: the window is gone (its program not there to run it): `post` says `false` and the work is dropped;
//! the program is in one of its methods when the work comes: it waits for the next tick, never runs inside
//! it; `send` from the program's own thread runs the work there and then (it would wait on itself);
//! thousands posted at once: run in the order posted, at most [`MOST_A_TICK`] a tick so the window keeps
//! drawing, the rest at the next.

use std::any::Any;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Mutex;

use crate::os::form::WORLD;
use crate::os::win::HWND;

/// Work for the window's thread, given the window's program state and its controls.
pub type Work = Box<dyn FnOnce(&mut dyn Any, &dyn Any) + Send>;

/// Work handed over and not yet run: the window's token, the work, and who waits for it to have run.
static QUEUE: Mutex<VecDeque<(u64, Work, Option<mpsc::Sender<()>>)>> = Mutex::new(VecDeque::new());

/// The windows that take work now, by token. A token is never used twice: a handle is a window's number on
/// its own thread (another thread's first window has the same number), a token is the window's alone.
static OPEN: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

static NEXT: AtomicU64 = AtomicU64::new(1);

/// The most pieces of work run in one tick.
pub const MOST_A_TICK: usize = 256;

fn open(token: u64) -> bool {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|o| o.contains(&token))
}

thread_local! {
    /// The windows whose handed work runs now (its program taken out of [`WORLD`]'s invokers meanwhile), with their
    /// tokens: an `Invoker` made inside that work (a build started from a menu) is the window's still.
    static RUNNING: std::cell::RefCell<Vec<(u32, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The token of window `hwnd` of this thread (0: it takes no work).
fn token_of(hwnd: HWND) -> u64 {
    let here = WORLD.with(|w| w.try_borrow().ok().and_then(|w| w.invokers.get(&hwnd.0).map(|(t, _)| *t)));
    here.or_else(|| RUNNING.with(|r| r.borrow().iter().rev().find(|(h, _)| *h == hwnd.0).map(|(_, t)| *t))).unwrap_or(0)
}

/// A window, for other threads to hand it work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invoker {
    window: u32,
    token: u64,
}

impl Invoker {
    /// Window `hwnd`'s, on the thread it was made on (where its program runs).
    pub fn new(hwnd: HWND) -> Invoker {
        Invoker { window: hwnd.0, token: token_of(hwnd) }
    }

    pub fn hwnd(self) -> HWND {
        HWND(self.window)
    }

    /// Runs `f` on the window's thread, later; returns at once. `false` when the window is gone.
    pub fn begin_invoke(self, f: impl FnOnce() + Send + 'static) -> bool {
        self.post(Box::new(move |_, _| f()))
    }

    /// Runs `f` on the window's thread and waits until it has run.
    pub fn invoke(self, f: impl FnOnce() + Send + 'static) {
        self.send(Box::new(move |_, _| f()))
    }

    /// Hands `work` to the window, to run when its thread next looks; `false` when it is gone.
    pub fn post(self, work: Work) -> bool {
        if !open(self.token) {
            return false;
        }
        QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_back((self.token, work, None));
        crate::drawn::wake();
        true
    }

    /// Hands `work` to the window and waits until it has run (or the window has gone). On the program's own
    /// thread it runs at once.
    pub fn send(self, work: Work) {
        if self.token != 0 && token_of(HWND(self.window)) == self.token {
            run_one(self.window, work);
            return;
        }
        if !open(self.token) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_back((self.token, work, Some(tx)));
        crate::drawn::wake();
        // the sender dropped unrun (the window gone) ends the wait too
        let _ = rx.recv();
    }
}

/// What runs work for window `hwnd` with its program and controls - the code Studio writes calls it as the
/// window is made. `run` gives the work back when it cannot run it now (one of the program's methods runs).
pub fn serve(hwnd: HWND, run: impl FnMut(Work) -> Option<Work> + 'static) {
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(token);
    let old = WORLD.with(|w| w.borrow_mut().invokers.insert(hwnd.0, (token, Box::new(run))));
    if let Some((t, _)) = old {
        forget(t);
    }
}

/// Window `hwnd` has closed: what waits for it is dropped, and no more is taken.
pub(crate) fn gone(hwnd: HWND) {
    if let Some((t, _)) = WORLD.with(|w| w.borrow_mut().invokers.remove(&hwnd.0)) {
        forget(t);
    }
}

fn forget(token: u64) {
    if let Some(o) = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        o.remove(&token);
    }
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).retain(|(t, _, _)| *t != token);
}

/// Runs `work` for window `h` here (the program's thread); given back when it cannot run now.
fn run_one(h: u32, work: Work) -> Option<Work> {
    let Some((token, mut run)) = WORLD.with(|w| w.borrow_mut().invokers.remove(&h)) else {
        // no program for it on this thread: dropped
        return None;
    };
    RUNNING.with(|r| r.borrow_mut().push((h, token)));
    let back = run(work);
    RUNNING.with(|r| r.borrow_mut().pop());
    WORLD.with(|w| {
        w.borrow_mut().invokers.entry(h).or_insert((token, run));
    });
    back
}

/// The work handed over since the last tick for this thread's windows, run here (the window's tick): true
/// when any ran. Work that cannot run yet goes back to the front, in its order; other threads' stays.
pub(crate) fn run_waiting() -> bool {
    let mine: Vec<(u64, u32)> = WORLD.with(|w| w.borrow().invokers.iter().map(|(h, (t, _))| (*t, *h)).collect());
    if mine.is_empty() {
        return false;
    }
    let window_of = |t: u64| mine.iter().find(|(m, _)| *m == t).map(|(_, h)| *h);
    let mut ran = false;
    for _ in 0..MOST_A_TICK {
        let next = {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            q.iter().position(|(t, _, _)| window_of(*t).is_some()).and_then(|i| q.remove(i))
        };
        let Some((token, work, done)) = next else { break };
        let Some(h) = window_of(token) else { break };
        // as one of the program's methods: what it raises runs after it, not inside it
        let mut back = None;
        crate::os::form::run_program(|| back = run_one(h, work));
        match back {
            Some(back) => {
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_front((token, back, done));
                break;
            }
            None => {
                ran = true;
                if let Some(d) = done {
                    let _ = d.send(());
                }
            }
        }
    }
    ran
}

/// Whether work waits to be run for this thread's windows.
pub(crate) fn waiting() -> bool {
    let mine: Vec<u64> = WORLD.with(|w| w.try_borrow().map(|w| w.invokers.values().map(|(t, _)| *t).collect()).unwrap_or_default());
    !mine.is_empty() && QUEUE.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(t, _, _)| mine.contains(t))
}
