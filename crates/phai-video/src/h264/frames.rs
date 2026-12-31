//! Frame threads: each picture is decoded on a thread of its own as soon as its slice headers
//! are read, while the decoder goes on with the next. What must stay in decoding order stays on
//! the decoder's thread (slice headers, picture order counts, reference lists, marking, the
//! decoded picture buffer and output); a picture's macroblocks wait only for the rows of each
//! reference they read (`SharedPic` gives a frame's rows as they become final: a frame is
//! deblocked row by row behind its decoding), and direct prediction waits for the co-located
//! picture's motion, given when that picture is done. Field pictures are deblocked whole and
//! given when done. The samples are the same on any number of threads: a row is given only when
//! nothing will change it again.

use super::deblock;
use super::dpb::RefPic;
use super::mb::MbInfo;
use super::params::{Pps, Sps};
use super::pic::{Coding, Picture, Pool, SharedPic};
use super::prof;
use super::slice::SliceHeader;
use super::slicedec::{self, MbDone};
use super::{DbkSlice, Error};
use std::sync::{mpsc, Arc, Mutex};

/// One slice for a picture's work.
pub struct SliceJob {
    pub rbsp: Vec<u8>,
    pub h: SliceHeader,
    pub pps: Arc<Pps>,
    pub lists: [Vec<RefPic>; 2],
    pub slice_num: u32,
    pub groups: Option<Arc<Vec<u8>>>,
    pub dbk: DbkSlice,
}

/// What a picture's work needs to begin.
pub struct Start {
    pub sps: Arc<Sps>,
    pub shared: Arc<SharedPic>,
    /// The second field of a frame starts from the first field's frame.
    pub first_field: Option<Arc<SharedPic>>,
    pub coding: Coding,
    pub structure: u8,
    pub cur_poc: [i32; 2],
    pub store_id: u32,
    pub n_mbs: usize,
    /// Sample buffers of pictures no one needs any more.
    pub pool: Arc<Pool>,
    /// Threads for deblocking a field picture whole.
    pub threads: usize,
    /// Macroblock records of pictures done, to be used again.
    pub spare: Arc<Mutex<Vec<Vec<MbInfo>>>>,
}

/// The rows of a frame decoded and deblocked so far (units: macroblock rows, or rows of pairs
/// in MBAFF).
struct Rows {
    /// Macroblocks decoded in each unit row.
    count: Vec<u32>,
    full: u32,
    /// Unit rows decoded from the top without a gap.
    next: usize,
    /// Unit rows deblocked from the top.
    deblocked: usize,
    per_unit: usize,
    w: usize,
    mbaff: bool,
}

struct Hook<'x> {
    rows: &'x mut Rows,
    slices: &'x [DbkSlice],
    sps: &'x Sps,
    shared: &'x SharedPic,
}

impl MbDone for Hook<'_> {
    fn mb_done(&mut self, pic: &mut Picture, mbs: &[MbInfo], addr: usize) {
        let r = &mut *self.rows;
        let u = addr / r.per_unit / r.w.max(1);
        let Some(c) = r.count.get_mut(u) else { return };
        *c += 1;
        if u != r.next || *c < r.full {
            return;
        }
        let ht = r.count.len();
        while r.next < ht && r.count[r.next] >= r.full {
            // the row's motion, for direct prediction in pictures decoded beside this one
            let n = r.w * r.per_unit;
            if self.shared.motion_chunk() == n {
                if let Some(row) = mbs.get(r.next * n..(r.next + 1) * n) {
                    self.shared.give_motion(r.next, self.shared.pool().motion(n, row.iter().map(slicedec::motion_kept)));
                }
            }
            r.next += 1;
        }
        // a row is deblocked once the row below is decoded (whose intra prediction read it
        // before deblocking); the row above it is then final
        while r.deblocked + 1 < r.next {
            let k = r.deblocked;
            {
                prof::stage!(10);
                deblock::deblock_units(pic, mbs, self.slices, self.sps, r.mbaff, k, k + 1);
            }
            r.deblocked += 1;
            if k >= 1 {
                // a frame's macroblock rows are its bands, an MBAFF frame's rows of pairs
                let n = if pic.coding == Coding::Frame { 1 } else { 2 };
                if n == r.per_unit {
                    self.shared.give_band(pic, k - 1);
                }
            }
        }
    }
}

/// A picture being decoded.
pub struct Work {
    st: Start,
    pic: Picture,
    mbs: Vec<MbInfo>,
    slices: Vec<DbkSlice>,
    rows: Option<Rows>,
}

impl Work {
    pub fn new(st: Start) -> Work {
        let sh = &st.shared;
        let pic = match &st.first_field {
            Some(f) => f.to_picture(&st.pool),
            None => Picture::blank(&st.pool, sh.width_mbs, sh.height_mbs, sh.cw / sh.width_mbs.max(1), sh.ch / sh.height_mbs.max(1), st.coding),
        };
        let n = st.n_mbs;
        let mbs = {
            let mut pool = st.spare.lock().unwrap_or_else(|e| e.into_inner());
            match pool.iter().position(|v| v.len() == n) {
                Some(i) => {
                    let mut v = pool.swap_remove(i);
                    for m in &mut v {
                        m.slice = 0;
                    }
                    v
                }
                None => vec![MbInfo::default(); n],
            }
        };
        let rows = (st.structure == 0).then(|| {
            let mbaff = st.coding == Coding::Mbaff;
            let per_unit = if mbaff { 2 } else { 1 };
            let w = sh.width_mbs.max(1);
            let ht = n / per_unit / w;
            Rows { count: vec![0; ht], full: (w * per_unit) as u32, next: 0, deblocked: 0, per_unit, w, mbaff }
        });
        Work { st, pic, mbs, slices: Vec::new(), rows }
    }

    /// Decodes one slice of the picture.
    pub fn slice(&mut self, job: &SliceJob) -> Result<(), Error> {
        prof::stage!(1);
        self.slices.push(job.dbk);
        let st = &self.st;
        let mut hook = self.rows.as_mut().map(|rows| Hook { rows, slices: &self.slices, sps: &st.sps, shared: &st.shared });
        slicedec::decode_slice(&mut slicedec::SliceInput {
            sps: &st.sps,
            pps: &job.pps,
            h: &job.h,
            rbsp: &job.rbsp,
            pic: &mut self.pic,
            mbs: &mut self.mbs,
            slice_num: job.slice_num,
            structure: st.structure,
            lists: &job.lists,
            cur_poc: st.cur_poc,
            store_id: st.store_id,
            groups: job.groups.as_deref().map(|g| g.as_slice()),
            done: hook.as_mut().map(|h| h as &mut dyn MbDone),
        })
        .map(|_| ())
    }

    /// Ends the picture: what is left deblocked, its motion kept, all of it given.
    pub fn finish(mut self) {
        let st = &self.st;
        if self.pic.coding == Coding::Frame {
            let w = self.pic.width_mbs.max(1);
            for (a, _) in self.mbs.iter().enumerate().filter(|(_, m)| m.slice == 0) {
                self.pic.blacken(a % w, a / w);
            }
        }
        {
            prof::stage!(6);
            match &self.rows {
                Some(r) => deblock::deblock_units(&mut self.pic, &self.mbs, &self.slices, &st.sps, r.mbaff, r.deblocked, r.count.len()),
                None => deblock::deblock_picture(&mut self.pic, &self.mbs, &self.slices, &st.sps, st.structure, false, st.threads),
            }
        }
        {
            prof::stage!(8);
            match &self.rows {
                Some(r) => {
                    let n = r.w * r.per_unit;
                    for (k, row) in self.mbs.chunks(n).enumerate().skip(r.next) {
                        st.shared.give_motion(k, st.pool.motion(row.len(), row.iter().map(slicedec::motion_kept)));
                    }
                }
                None => slicedec::keep_motion(&mut self.pic, &self.mbs, st.structure),
            }
        }
        st.shared.give_all(&mut self.pic);
        let mut pool = st.spare.lock().unwrap_or_else(|e| e.into_inner());
        if pool.len() < 4 {
            pool.push(std::mem::take(&mut self.mbs));
        }
    }
}

/// Gives what is not given yet when its thread ends however it ends, so no one waits for ever.
struct GiveRest(Arc<SharedPic>);

impl Drop for GiveRest {
    fn drop(&mut self) {
        self.0.give_rest();
    }
}

/// Where a picture is decoded.
pub enum Runner {
    /// On the decoder's own thread.
    Here(Box<Work>),
    /// On a thread of its own, sent its slices.
    Thread(mpsc::Sender<SliceJob>),
}

/// Starts a picture's work on a thread of its own; its first error comes back when it ends.
pub fn spawn(st: Start) -> (Runner, std::thread::JoinHandle<Option<Error>>) {
    let (tx, rx) = mpsc::channel::<SliceJob>();
    let shared = st.shared.clone();
    let handle = std::thread::Builder::new()
        .name("h264 picture".into())
        .spawn(move || {
            let _rest = GiveRest(shared);
            let mut w = Work::new(st);
            let mut err = None;
            for job in rx {
                if let Err(e) = w.slice(&job) {
                    err.get_or_insert(e);
                }
            }
            w.finish();
            err
        })
        .expect("a thread for an H.264 picture");
    (Runner::Thread(tx), handle)
}
