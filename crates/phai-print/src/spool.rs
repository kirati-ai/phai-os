//! The print server's queue on disk (blueprint 10.2, พม1): every job a person sends is on the disk
//! before the server says it has it, so a power cut loses nothing that was accepted.
//!
//! In the spool folder (`/var/spool/phai-print`), for job `N`:
//!
//! - `N.doc`: the document, written as `N.doc.part` and renamed only when whole and synced;
//! - `N.attrs`: the Job Template attributes the person chose (IPP bytes, passed on to the printer);
//! - `N.job`: what the job is (`key = value` lines), written whole by a rename, never in place;
//! - `last-id`: the last job number given, so numbers never come back after old jobs are cleared.
//!
//! When a job finishes its document is deleted at once; its `N.job` stays as the record of who
//! printed what, until it is older than `keep_secs` or more than `keep_finished` records are kept.
//! Opening the spool clears what a power cut left half written and puts a job that was being sent
//! back in the queue, to be sent again.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Pending,
    Processing,
    Completed,
    Canceled,
    Aborted,
}

impl State {
    /// job-state (RFC 8011 5.3.7).
    pub fn ipp(self) -> i32 {
        match self {
            State::Pending => 3,
            State::Processing => 5,
            State::Canceled => 7,
            State::Aborted => 8,
            State::Completed => 9,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            State::Pending => "pending",
            State::Processing => "processing",
            State::Completed => "completed",
            State::Canceled => "canceled",
            State::Aborted => "aborted",
        }
    }

    pub fn from_word(w: &str) -> Option<State> {
        [State::Pending, State::Processing, State::Completed, State::Canceled, State::Aborted].into_iter().find(|s| s.word() == w)
    }

    pub fn finished(self) -> bool {
        matches!(self, State::Completed | State::Canceled | State::Aborted)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: u32,
    pub queue: String,
    pub state: State,
    /// Who sent it: the person signed in (พม3, when print-server.conf's `allow` asks for a sign-in),
    /// else requesting-user-name as the job came.
    pub user: String,
    pub name: String,
    pub format: String,
    pub size: u64,
    pub created: u64,
    /// When it finished (0 while it has not).
    pub done: u64,
    /// Why it is where it is, a keyword or a short English line (shown in the window and logs).
    pub reason: String,
    /// The printer's own job-id once the printer took it (0 before).
    pub remote: i32,
    pub tries: u32,
    /// Pages the printer said it printed (job-impressions-completed, RFC 8011 5.3.18), 0 when it
    /// has not said: who printed how many (พม3).
    pub pages: u32,
    /// The person signed in when it was sent (`user` is then theirs too); false: a name the
    /// sender gave, unchecked.
    pub signed: bool,
}

/// A line of text from the network made safe for one `key = value` line.
pub fn one_line(s: &str, max: usize) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect::<String>().trim().to_string()
}

impl Job {
    pub fn new(id: u32, queue: &str, user: &str, name: &str, format: &str, size: u64, now: u64) -> Job {
        Job {
            id,
            queue: queue.into(),
            state: State::Pending,
            user: one_line(user, 255),
            name: one_line(name, 255),
            format: one_line(format, 127),
            size,
            created: now,
            done: 0,
            reason: String::new(),
            remote: 0,
            tries: 0,
            pages: 0,
            signed: false,
        }
    }

    fn to_text(&self) -> String {
        format!(
            "queue = {}\nstate = {}\nuser = {}\nname = {}\nformat = {}\nsize = {}\ncreated = {}\ndone = {}\nreason = {}\nremote = {}\ntries = {}\npages = {}\nsigned = {}\n",
            self.queue,
            self.state.word(),
            one_line(&self.user, 255),
            one_line(&self.name, 255),
            one_line(&self.format, 127),
            self.size,
            self.created,
            self.done,
            one_line(&self.reason, 255),
            self.remote,
            self.tries,
            self.pages,
            if self.signed { "yes" } else { "no" }
        )
    }

    /// A job's record `N.job` read back (งานพิมพ์ไผ่'s window reads them so); None when it is not one.
    pub fn parse(id: u32, text: &str) -> Option<Job> {
        let mut j = Job::new(id, "", "", "", "", 0, 0);
        let mut state = None;
        for line in text.lines() {
            let Some((k, v)) = line.split_once(" = ").or_else(|| line.split_once('=')) else { continue };
            let v = v.trim();
            match k.trim() {
                "queue" => j.queue = v.into(),
                "state" => state = State::from_word(v),
                "user" => j.user = v.into(),
                "name" => j.name = v.into(),
                "format" => j.format = v.into(),
                "size" => j.size = v.parse().ok()?,
                "created" => j.created = v.parse().ok()?,
                "done" => j.done = v.parse().ok()?,
                "reason" => j.reason = v.into(),
                "remote" => j.remote = v.parse().ok()?,
                "tries" => j.tries = v.parse().ok()?,
                // written since พม3; a record without them is an older one's
                "pages" => j.pages = v.parse().unwrap_or(0),
                "signed" => j.signed = v == "yes",
                _ => {}
            }
        }
        j.state = state?;
        (!j.queue.is_empty()).then_some(j)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// One job's document.
    pub job_bytes: u64,
    /// The documents waiting, all together.
    pub spool_bytes: u64,
    /// How many jobs may wait.
    pub pending: usize,
    /// How long a finished job's record is kept.
    pub keep_secs: u64,
    /// How many finished jobs' records are kept at most.
    pub keep_finished: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { job_bytes: 200 << 20, spool_bytes: 2 << 30, pending: 500, keep_secs: 90 * 86400, keep_finished: 1000 }
    }
}

/// Why a job was not taken.
#[derive(Debug)]
pub enum Refuse {
    /// The queue is full (jobs or bytes): try again later.
    Full,
    /// The document is over `job_bytes`.
    TooLarge,
    /// The disk refused (full, failing).
    Io(io::Error),
}

impl From<io::Error> for Refuse {
    fn from(e: io::Error) -> Self {
        Refuse::Io(e)
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Writes `bytes` to `path` whole or not at all: a sibling `.tmp`, synced, then renamed over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", path.extension().and_then(|e| e.to_str()).unwrap_or("")));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    sync_dir(path.parent().unwrap_or(Path::new(".")));
    Ok(())
}

/// The folder's entries reach the disk too (a rename is in the folder, not the file).
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

pub struct Spool {
    dir: PathBuf,
    /// Sorted by id; at most `pending` waiting plus `keep_finished` records.
    jobs: Vec<Job>,
    last: u32,
    /// Ids given out whose documents are still coming in (they count towards the limits).
    receiving: Vec<(u32, u64)>,
    pub limits: Limits,
    pub clock: fn() -> u64,
}

/// Job numbers stay within IPP's integer (RFC 8011 5.3.2: 1 to 2^31-1).
const MAX_ID: u32 = i32::MAX as u32;

impl Spool {
    pub fn open(dir: &Path, limits: Limits) -> io::Result<Spool> {
        fs::create_dir_all(dir)?;
        let mut s = Spool { dir: dir.into(), jobs: Vec::new(), last: 0, receiving: Vec::new(), limits, clock: now };
        let mut files: Vec<(u32, String)> = Vec::new();
        for e in fs::read_dir(dir)? {
            let name = e?.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part") || name.ends_with(".tmp") {
                let _ = fs::remove_file(dir.join(&name)); // a power cut in the middle of writing it
                continue;
            }
            let Some((n, ext)) = name.split_once('.') else { continue };
            let Ok(id) = n.parse::<u32>() else { continue };
            if ext == "job" {
                match fs::read_to_string(dir.join(&name)).ok().and_then(|t| Job::parse(id, &t)) {
                    Some(j) => s.jobs.push(j),
                    None => {
                        let _ = fs::remove_file(dir.join(&name));
                    }
                }
            } else if ext == "doc" || ext == "attrs" {
                files.push((id, name));
            }
        }
        s.jobs.sort_by_key(|j| j.id);
        // a document with no job (taken in but not yet recorded when the power went), or of a
        // finished job (finished, but not yet cleared): nothing will read it again
        for (id, name) in files {
            if s.get(id).is_none_or(|j| j.state.finished()) {
                let _ = fs::remove_file(dir.join(name));
            }
        }
        // a job that was being sent when the machine stopped is sent again, from the start
        let restart: Vec<u32> = s.jobs.iter().filter(|j| j.state == State::Processing).map(|j| j.id).collect();
        for id in restart {
            s.set(id, |j| {
                j.state = State::Pending;
                j.reason = "restarted".into();
            })?;
        }
        // a pending job whose document is gone cannot be printed
        let lost: Vec<u32> = s.jobs.iter().filter(|j| !j.state.finished() && !s.doc_path(j.id).is_file()).map(|j| j.id).collect();
        for id in lost {
            s.set(id, |j| {
                j.state = State::Aborted;
                j.reason = "document-lost".into();
            })?;
        }
        let saved = fs::read_to_string(dir.join("last-id")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        s.last = saved.max(s.jobs.last().map_or(0, |j| j.id));
        s.prune();
        Ok(s)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn doc_path(&self, id: u32) -> PathBuf {
        self.dir.join(format!("{id}.doc"))
    }

    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    pub fn get(&self, id: u32) -> Option<&Job> {
        self.jobs.binary_search_by_key(&id, |j| j.id).ok().map(|i| &self.jobs[i])
    }

    /// The documents waiting or coming in, in bytes, and how many.
    pub fn waiting(&self) -> (u64, usize) {
        let w = self.jobs.iter().filter(|j| !j.state.finished());
        let (mut bytes, mut n) = (0, 0);
        for j in w {
            bytes += j.size;
            n += 1;
        }
        for (_, b) in &self.receiving {
            bytes += b;
            n += 1;
        }
        (bytes, n)
    }

    pub fn accepting(&self) -> bool {
        let (bytes, n) = self.waiting();
        n < self.limits.pending && bytes < self.limits.spool_bytes
    }

    /// A number for a job about to come in; refused when the queue is full. `expect`: its size
    /// when the request said it (Content-Length), so two big jobs at once do not both get in.
    pub fn reserve(&mut self, expect: u64) -> Result<u32, Refuse> {
        if expect > self.limits.job_bytes {
            return Err(Refuse::TooLarge);
        }
        let (bytes, n) = self.waiting();
        if n >= self.limits.pending || bytes.saturating_add(expect) > self.limits.spool_bytes {
            return Err(Refuse::Full);
        }
        let mut id = self.last;
        loop {
            id = if id >= MAX_ID { 1 } else { id + 1 };
            if self.get(id).is_none() && !self.receiving.iter().any(|r| r.0 == id) {
                break;
            }
        }
        write_atomic(&self.dir.join("last-id"), format!("{id}\n").as_bytes())?;
        self.last = id;
        self.receiving.push((id, expect));
        Ok(id)
    }

    /// Takes the document of job `id` from `doc` onto the disk, at most `max` bytes, without the
    /// spool's lock (a slow sender holds no one else up). `N.doc` exists only once it is whole.
    pub fn receive(dir: &Path, id: u32, doc: &mut dyn Read, max: u64) -> Result<u64, Refuse> {
        let part = dir.join(format!("{id}.doc.part"));
        let r = (|| -> Result<u64, Refuse> {
            let mut f = fs::File::create(&part)?;
            let mut buf = vec![0u8; 64 * 1024];
            let mut n = 0u64;
            loop {
                let k = doc.read(&mut buf)?;
                if k == 0 {
                    break;
                }
                n += k as u64;
                if n > max {
                    return Err(Refuse::TooLarge);
                }
                f.write_all(&buf[..k])?;
            }
            f.sync_all()?;
            Ok(n)
        })();
        match r {
            Ok(n) => {
                fs::rename(&part, dir.join(format!("{id}.doc")))?;
                Ok(n)
            }
            Err(e) => {
                let _ = fs::remove_file(&part);
                Err(e)
            }
        }
    }

    /// Records job `job` (its document already received) with its Job Template `attrs`.
    pub fn commit(&mut self, job: Job, attrs: &[u8]) -> io::Result<()> {
        self.receiving.retain(|r| r.0 != job.id);
        write_atomic(&self.dir.join(format!("{}.attrs", job.id)), attrs)?;
        write_atomic(&self.dir.join(format!("{}.job", job.id)), job.to_text().as_bytes())?;
        let at = self.jobs.binary_search_by_key(&job.id, |j| j.id).unwrap_or_else(|i| i);
        self.jobs.insert(at, job);
        Ok(())
    }

    /// A number given by [`Spool::reserve`] whose job did not come (refused, the sender went).
    pub fn abandon(&mut self, id: u32) {
        self.receiving.retain(|r| r.0 != id);
        let _ = fs::remove_file(self.doc_path(id));
        let _ = fs::remove_file(self.dir.join(format!("{id}.doc.part")));
    }

    pub fn attrs(&self, id: u32) -> Vec<u8> {
        fs::read(self.dir.join(format!("{id}.attrs"))).unwrap_or_default()
    }

    /// Changes job `id` and writes it; a job that has just finished loses its document.
    pub fn set(&mut self, id: u32, f: impl FnOnce(&mut Job)) -> io::Result<()> {
        let Ok(i) = self.jobs.binary_search_by_key(&id, |j| j.id) else { return Ok(()) };
        let was = self.jobs[i].state;
        f(&mut self.jobs[i]);
        let j = &mut self.jobs[i];
        if j.state.finished() && !was.finished() {
            j.done = (self.clock)();
        }
        write_atomic(&self.dir.join(format!("{id}.job")), j.to_text().as_bytes())?;
        if j.state.finished() {
            let _ = fs::remove_file(self.doc_path(id));
            let _ = fs::remove_file(self.dir.join(format!("{id}.attrs")));
            if !was.finished() {
                self.prune();
            }
        }
        Ok(())
    }

    /// The next job to send to `queue`: the oldest waiting.
    pub fn next_pending(&self, queue: &str) -> Option<Job> {
        self.jobs.iter().find(|j| j.queue == queue && j.state == State::Pending).cloned()
    }

    /// Records of finished jobs past `keep_secs`, or past `keep_finished` (the oldest first).
    fn prune(&mut self) {
        let now = (self.clock)();
        let mut finished: Vec<u32> = self.jobs.iter().filter(|j| j.state.finished()).map(|j| j.id).collect();
        let too_many = finished.len().saturating_sub(self.limits.keep_finished);
        let mut gone: Vec<u32> = finished.drain(..too_many).collect();
        gone.extend(self.jobs.iter().filter(|j| j.state.finished() && j.done + self.limits.keep_secs < now).map(|j| j.id));
        if gone.is_empty() {
            return;
        }
        gone.sort_unstable();
        gone.dedup();
        for id in &gone {
            let _ = fs::remove_file(self.dir.join(format!("{id}.job")));
        }
        self.jobs.retain(|j| gone.binary_search(&j.id).is_err());
    }
}
