//! A decoded picture as it is kept: its three planes of samples (one frame; a field is every
//! other row of it) and what later pictures need of its macroblocks for direct prediction
//! (8.4.1.2.1: the motion vectors, reference indices and pictures, intra or not, field or frame).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mv {
    pub x: i16,
    pub y: i16,
}

impl Mv {
    pub const ZERO: Mv = Mv { x: 0, y: 0 };
    pub fn new(x: i32, y: i32) -> Mv {
        Mv { x: x.clamp(-32768, 32767) as i16, y: y.clamp(-32768, 32767) as i16 }
    }
}

/// The motion of one macroblock, kept with its picture.
#[derive(Clone, Copy, Debug)]
pub struct MbMotion {
    /// [list][4x4 block in raster order within the macroblock]
    pub mv: [[Mv; 16]; 2],
    /// [list][8x8 block]; -1 when the list is not used.
    pub ref_idx: [[i8; 4]; 2],
    /// [list][8x8 block]: which picture was referred (`ref_id`), 0 for none.
    pub ref_pic: [[u32; 4]; 2],
    pub intra: bool,
    pub field: bool,
}

impl Default for MbMotion {
    fn default() -> Self {
        MbMotion { mv: [[Mv::ZERO; 16]; 2], ref_idx: [[-1; 4]; 2], ref_pic: [[0; 4]; 2], intra: true, field: false }
    }
}

/// The identity of a reference picture: its frame store and which of it (0 the frame, 1 the top
/// field, 2 the bottom field).
pub fn ref_id(store: u32, structure: u8) -> u32 {
    (store << 2) | structure as u32
}

/// How a picture was coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Coding {
    #[default]
    Frame,
    Mbaff,
    /// Two fields (or one): `motion` holds the top field's macroblocks, then the bottom field's.
    Fields,
}

/// Bands of samples and pieces of motion of pictures no one needs any more, used again by the next ones: a new
/// buffer of some megabytes for every picture costs the system its pages again and again.
#[derive(Default)]
pub struct Pool {
    bands: std::sync::Mutex<Vec<Box<[u16]>>>,
    motion: std::sync::Mutex<Vec<Box<[MbMotion]>>>,
}

/// What a pool keeps at most: bands (three planes of a few pictures of the largest size) and pieces of motion.
const POOL_BANDS: usize = 4096;
const POOL_MOTION: usize = 1024;

impl Pool {
    /// `n` bands of `len` samples, with whatever samples they held.
    fn bands(&self, n: usize, len: usize) -> Vec<Box<[u16]>> {
        let mut out = Vec::with_capacity(n);
        {
            let mut p = self.bands.lock().unwrap_or_else(|e| e.into_inner());
            let mut i = p.len();
            while i > 0 && out.len() < n {
                i -= 1;
                if p[i].len() == len {
                    out.push(p.swap_remove(i));
                }
            }
        }
        while out.len() < n {
            out.push(vec![0; len].into());
        }
        out
    }

    /// The piece of motion the macroblocks give.
    pub fn motion(&self, n: usize, of: impl Iterator<Item = MbMotion>) -> Box<[MbMotion]> {
        let old = {
            let mut p = self.motion.lock().unwrap_or_else(|e| e.into_inner());
            p.iter().rposition(|m| m.len() == n).map(|i| p.swap_remove(i))
        };
        match old {
            Some(mut b) => {
                for (d, m) in b.iter_mut().zip(of) {
                    *d = m;
                }
                b
            }
            None => of.collect(),
        }
    }

    /// Everything kept is let go (pictures of another size come).
    pub fn clear(&self) {
        self.bands.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.motion.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// A picture being decoded. Its planes are in bands, as `SharedPic` keeps them (a macroblock row each, or a row of
/// pairs when macroblocks can be field ones, so a macroblock's rows are always all in one band); a band given to
/// the others is moved there, and empty here from then on.
#[derive(Debug, Default)]
pub struct Picture {
    /// Luma size (whole macroblocks) and chroma size of the frame.
    pub w: usize,
    pub h: usize,
    pub cw: usize,
    pub ch: usize,
    pub width_mbs: usize,
    pub height_mbs: usize,
    /// log2 of a band's rows in each plane.
    pub shift: [u32; 3],
    pub planes: [Vec<Box<[u16]>>; 3],
    /// Of a field picture only (a frame's is given row by row from its macroblocks).
    pub motion: Vec<MbMotion>,
    pub coding: Coding,
}

/// log2 of the rows of a band of each plane.
fn shifts(coding: Coding, chh: usize) -> [u32; 3] {
    let two = (coding != Coding::Frame) as u32;
    let c = chh.max(1).next_power_of_two().trailing_zeros() + two;
    [4 + two, c, c]
}

impl Picture {
    /// A picture of the given size filled with mid-grey.
    pub fn new(width_mbs: usize, height_mbs: usize, cw_mb: usize, ch_mb: usize, depth_y: u32, depth_c: u32) -> Picture {
        let mut p = Picture::blank(&Pool::default(), width_mbs, height_mbs, cw_mb, ch_mb, Coding::Frame);
        for (c, pl) in p.planes.iter_mut().enumerate() {
            let grey = 1u16 << (if c == 0 { depth_y } else { depth_c } - 1);
            for b in pl {
                b.fill(grey);
            }
        }
        p
    }

    /// A picture to decode into. A frame's samples are whatever its buffers held (every macroblock decoded writes
    /// its own; those of one lost are blackened when the picture ends: `blacken`), any other's start at 0.
    pub fn blank(pool: &Pool, width_mbs: usize, height_mbs: usize, cw_mb: usize, ch_mb: usize, coding: Coding) -> Picture {
        let (w, cw) = (width_mbs * 16, width_mbs * cw_mb);
        let chh = ch_mb.max(1).next_power_of_two();
        let shift = shifts(coding, chh);
        let n = (height_mbs * 16).div_ceil(1 << shift[0]);
        let mut planes = [w, cw, cw].map(|_| Vec::new());
        for (c, pl) in planes.iter_mut().enumerate() {
            *pl = pool.bands(n, (if c == 0 { w } else { cw }) << shift[c]);
            if coding != Coding::Frame {
                for b in pl {
                    b.fill(0);
                }
            }
        }
        let motion = if coding == Coding::Fields { vec![MbMotion::default(); width_mbs * height_mbs] } else { Vec::new() };
        Picture { w, h: height_mbs * 16, cw, ch: height_mbs * chh, width_mbs, height_mbs, shift, planes, motion, coding }
    }

    /// The samples of a frame macroblock never decoded, made 0 (a broken stream shows black there, the same on any
    /// number of threads).
    pub fn blacken(&mut self, mbx: usize, mby: usize) {
        for c in 0..3 {
            let (stride, mw) = if c == 0 { (self.w, 16) } else { (self.cw, self.cw / self.width_mbs.max(1)) };
            let Some(band) = self.planes[c].get_mut(mby) else { continue };
            for row in band.chunks_exact_mut(stride.max(1)) {
                if let Some(s) = row.get_mut(mbx * mw..(mbx + 1) * mw) {
                    s.fill(0);
                }
            }
        }
    }

    /// The band holding row `y` of plane `c`, where that row starts in it, and the plane's samples from one row to
    /// the next.
    #[inline(always)]
    pub fn band_of(&mut self, c: usize, y: usize) -> (&mut [u16], usize, usize) {
        let stride = if c == 0 { self.w } else { self.cw };
        let sh = self.shift[c];
        (&mut self.planes[c][y >> sh], (y & ((1 << sh) - 1)) * stride, stride)
    }

    #[inline(always)]
    pub fn sample(&self, c: usize, x: usize, y: usize) -> u16 {
        let stride = if c == 0 { self.w } else { self.cw };
        let sh = self.shift[c];
        self.planes[c][y >> sh][(y & ((1 << sh) - 1)) * stride + x]
    }

    /// The motion of macroblock `addr` of the picture as coded in `structure` (0 frame, 1 top
    /// field, 2 bottom field; for field coding the field's own addresses).
    pub fn motion_of(&self, structure: u8, addr: usize) -> &MbMotion {
        let half = self.motion.len() / 2;
        let i = if structure == 2 && self.coding == Coding::Fields { half + addr } else { addr };
        &self.motion[i.min(self.motion.len() - 1)]
    }
}

/// A decoded picture as other pictures, the output and the decoded picture buffer see it, while
/// it may still be decoded on another thread (frame threads): its planes in bands of one
/// macroblock row each (of pairs unless every macroblock is a frame one), every band given once when its samples are final (decoded and
/// deblocked, nothing later changes them), and its motion once the picture is done. Whoever
/// reads a band or the motion not yet given waits for it. A band is never changed after it is
/// given, so every reader sees the same samples on any number of threads.
pub struct SharedPic {
    pub w: usize,
    pub h: usize,
    pub cw: usize,
    pub ch: usize,
    pub width_mbs: usize,
    pub height_mbs: usize,
    pub coding: Coding,
    /// log2 of a band's rows in each plane (16 luma rows and a chroma macroblock's height, or twice that).
    shift: [u32; 3],
    bands: [Vec<std::sync::OnceLock<Box<[u16]>>>; 3],
    /// The motion in pieces of `mchunk` macroblocks (a row of macroblocks, of pairs in MBAFF;
    /// all of them for fields), each given once its macroblocks are decoded.
    mchunk: usize,
    motion: Vec<std::sync::OnceLock<Box<[MbMotion]>>>,
    /// Where its buffers go when the last one reading it is done.
    pool: std::sync::Arc<Pool>,
    /// Everything given.
    done: std::sync::atomic::AtomicBool,
    wait: std::sync::Mutex<()>,
    cv: std::sync::Condvar,
}

impl std::fmt::Debug for SharedPic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SharedPic {}x{}", self.w, self.h)
    }
}

impl SharedPic {
    /// A picture of the given size (in macroblocks, and a chroma macroblock's size) and coding,
    /// nothing of it given yet.
    pub fn empty(width_mbs: usize, height_mbs: usize, cw_mb: usize, ch_mb: usize, coding: Coding, pool: std::sync::Arc<Pool>) -> SharedPic {
        let chh = ch_mb.max(1).next_power_of_two();
        let shift = shifts(coding, chh);
        let cells = || (0..(height_mbs * 16).div_ceil(1 << shift[0])).map(|_| std::sync::OnceLock::new()).collect::<Vec<_>>();
        let mchunk = match coding {
            Coding::Frame => width_mbs,
            Coding::Mbaff => 2 * width_mbs,
            Coding::Fields => width_mbs * height_mbs,
        }
        .max(1);
        SharedPic {
            w: width_mbs * 16,
            h: height_mbs * 16,
            cw: width_mbs * cw_mb,
            ch: height_mbs * chh,
            width_mbs,
            height_mbs,
            coding,
            shift,
            bands: [cells(), cells(), cells()],
            mchunk,
            motion: (0..(width_mbs * height_mbs).div_ceil(mchunk)).map(|_| std::sync::OnceLock::new()).collect(),
            pool,
            done: std::sync::atomic::AtomicBool::new(false),
            wait: std::sync::Mutex::new(()),
            cv: std::sync::Condvar::new(),
        }
    }

    /// A picture given whole.
    pub fn whole(mut p: Picture) -> SharedPic {
        let hm = p.height_mbs.max(1);
        let s = SharedPic::empty(p.width_mbs, p.height_mbs, p.cw / p.width_mbs.max(1), p.ch / hm, p.coding, Default::default());
        s.give_all(&mut p);
        s
    }

    /// log2 of the rows of a band of plane `c`.
    #[inline(always)]
    pub fn shift(&self, c: usize) -> u32 {
        self.shift[c]
    }

    /// Samples from one row of plane `c` to the next.
    #[inline(always)]
    pub fn stride(&self, c: usize) -> usize {
        if c == 0 {
            self.w
        } else {
            self.cw
        }
    }

    fn wake(&self) {
        drop(self.wait.lock().unwrap_or_else(|e| e.into_inner()));
        self.cv.notify_all();
    }

    /// Gives band `b` of every plane from the picture being decoded, which no longer has it (once; a band
    /// given before is kept).
    pub fn give_band(&self, p: &mut Picture, b: usize) {
        self.put_band(p, b);
        self.wake();
    }

    fn put_band(&self, p: &mut Picture, b: usize) {
        for c in 0..3 {
            let Some(cell) = self.bands[c].get(b) else { continue };
            if cell.get().is_some() {
                continue;
            }
            let n = (1usize << self.shift[c]) * self.stride(c);
            let v = p.planes[c].get_mut(b).map(std::mem::take).filter(|s| s.len() == n).unwrap_or_else(|| vec![0; n].into());
            let _ = cell.set(v);
        }
    }

    /// Gives every band not given yet and the motion: the picture is done.
    pub fn give_all(&self, p: &mut Picture) {
        for b in 0..self.bands[0].len() {
            self.put_band(p, b);
        }
        let m = std::mem::take(&mut p.motion);
        for (k, cell) in self.motion.iter().enumerate() {
            if cell.get().is_none() {
                let part: Box<[MbMotion]> = match m.get(k * self.mchunk..((k + 1) * self.mchunk).min(m.len())) {
                    Some(v) if v.len() == self.mchunk.min(self.width_mbs * self.height_mbs - k * self.mchunk) => v.into(),
                    _ => vec![MbMotion::default(); self.mchunk].into(),
                };
                let _ = cell.set(part);
            }
        }
        self.done.store(true, std::sync::atomic::Ordering::Release);
        self.wake();
    }

    /// Gives black for whatever was not given (the thread decoding it stopped), so that no one
    /// waits for ever.
    pub fn give_rest(&self) {
        for c in 0..3 {
            let n = (1usize << self.shift[c]) * self.stride(c);
            for cell in &self.bands[c] {
                if cell.get().is_none() {
                    let _ = cell.set(vec![0; n].into());
                }
            }
        }
        for cell in &self.motion {
            if cell.get().is_none() {
                let _ = cell.set(vec![MbMotion::default(); self.mchunk].into());
            }
        }
        self.done.store(true, std::sync::atomic::Ordering::Release);
        self.wake();
    }

    /// Whether all of it is given: nobody waits for any of it any more.
    pub fn is_done(&self) -> bool {
        self.done.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Band `b` of plane `c`, waiting until it is given.
    #[inline]
    pub fn band(&self, c: usize, b: usize) -> &[u16] {
        let cell = &self.bands[c][b];
        if let Some(v) = cell.get() {
            return v;
        }
        let mut g = self.wait.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(v) = cell.get() {
                return v;
            }
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Row `y` of plane `c` (0 to the plane's height - 1), waiting until it is final.
    #[inline]
    pub fn row(&self, c: usize, y: usize) -> &[u16] {
        let s = self.stride(c);
        let sh = self.shift[c];
        let o = (y & ((1 << sh) - 1)) * s;
        &self.band(c, y >> sh)[o..o + s]
    }

    /// The macroblocks a piece of motion holds (a frame's row, a row of pairs).
    pub fn motion_chunk(&self) -> usize {
        self.mchunk
    }

    /// The motion's buffers of pictures done.
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// Gives piece `k` of the motion (once).
    pub fn give_motion(&self, k: usize, m: Box<[MbMotion]>) {
        if let Some(cell) = self.motion.get(k) {
            let _ = cell.set(m);
            self.wake();
        }
    }

    /// How many macroblocks' motion the picture keeps.
    pub fn motion_len(&self) -> usize {
        self.width_mbs * self.height_mbs
    }

    /// The motion of macroblock `i` (in the order `Picture::motion` keeps), waiting until it is
    /// decoded.
    pub fn motion_at(&self, i: usize) -> Option<&MbMotion> {
        if i >= self.motion_len() {
            return None;
        }
        let cell = &self.motion[i / self.mchunk];
        let part = match cell.get() {
            Some(v) => v,
            None => {
                let mut g = self.wait.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(v) = cell.get() {
                        break v;
                    }
                    g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                }
            }
        };
        part.get(i % self.mchunk)
    }

    /// The picture whole again (for the second field of a frame), once it is done.
    pub fn to_picture(&self, pool: &Pool) -> Picture {
        let mut p = Picture::blank(pool, self.width_mbs, self.height_mbs, self.cw / self.width_mbs.max(1), self.ch / self.height_mbs.max(1), self.coding);
        for (c, pl) in p.planes.iter_mut().enumerate() {
            for (b, d) in pl.iter_mut().enumerate() {
                d.copy_from_slice(self.band(c, b));
            }
        }
        p.motion = (0..self.motion_len()).map(|i| self.motion_at(i).copied().unwrap_or_default()).collect();
        p
    }
}

impl Drop for SharedPic {
    /// The last one reading it is done: its buffers for the next pictures.
    fn drop(&mut self) {
        let mut p = self.pool.bands.lock().unwrap_or_else(|e| e.into_inner());
        for cell in self.bands.iter_mut().flatten() {
            if p.len() < POOL_BANDS {
                p.extend(cell.take());
            }
        }
        drop(p);
        let mut p = self.pool.motion.lock().unwrap_or_else(|e| e.into_inner());
        for cell in &mut self.motion {
            if p.len() < POOL_MOTION {
                p.extend(cell.take());
            }
        }
    }
}
