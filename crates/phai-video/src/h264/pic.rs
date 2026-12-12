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

#[derive(Clone, Debug, Default)]
pub struct Picture {
    /// Luma size (whole macroblocks) and chroma size of the frame.
    pub w: usize,
    pub h: usize,
    pub cw: usize,
    pub ch: usize,
    pub width_mbs: usize,
    pub height_mbs: usize,
    pub planes: [Vec<u16>; 3],
    pub motion: Vec<MbMotion>,
    pub coding: Coding,
}

impl Picture {
    /// A picture of the given size filled with mid-grey.
    pub fn new(width_mbs: usize, height_mbs: usize, cw_mb: usize, ch_mb: usize, depth_y: u32, depth_c: u32) -> Picture {
        let w = width_mbs * 16;
        let h = height_mbs * 16;
        let cw = width_mbs * cw_mb;
        let ch = height_mbs * ch_mb;
        let gy = 1u16 << (depth_y - 1);
        let gc = 1u16 << (depth_c - 1);
        Picture {
            w,
            h,
            cw,
            ch,
            width_mbs,
            height_mbs,
            planes: [vec![gy; w * h], vec![gc; cw * ch], vec![gc; cw * ch]],
            motion: vec![MbMotion::default(); width_mbs * height_mbs],
            coding: Coding::Frame,
        }
    }

    /// A picture to decode into: the same as `new` but its samples start at 0, given by the
    /// allocator without being written (every macroblock decoded writes its own samples; one
    /// lost in a broken stream shows black rather than grey).
    pub fn blank(width_mbs: usize, height_mbs: usize, cw_mb: usize, ch_mb: usize) -> Picture {
        let (w, h, cw, ch) = (width_mbs * 16, height_mbs * 16, width_mbs * cw_mb, height_mbs * ch_mb);
        Picture {
            w,
            h,
            cw,
            ch,
            width_mbs,
            height_mbs,
            planes: [vec![0; w * h], vec![0; cw * ch], vec![0; cw * ch]],
            motion: vec![MbMotion::default(); width_mbs * height_mbs],
            coding: Coding::Frame,
        }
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
/// macroblock row each, every band given once when its samples are final (decoded and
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
    /// log2 of a band's rows in each plane (16 luma rows; a chroma macroblock's height).
    shift: [u32; 3],
    bands: [Vec<std::sync::OnceLock<Box<[u16]>>>; 3],
    /// The motion in pieces of `mchunk` macroblocks (a row of macroblocks, of pairs in MBAFF;
    /// all of them for fields), each given once its macroblocks are decoded.
    mchunk: usize,
    motion: Vec<std::sync::OnceLock<Box<[MbMotion]>>>,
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
    pub fn empty(width_mbs: usize, height_mbs: usize, cw_mb: usize, ch_mb: usize, coding: Coding) -> SharedPic {
        let cells = || (0..height_mbs).map(|_| std::sync::OnceLock::new()).collect::<Vec<_>>();
        let chh = ch_mb.max(1).next_power_of_two();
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
            shift: [4, chh.trailing_zeros(), chh.trailing_zeros()],
            bands: [cells(), cells(), cells()],
            mchunk,
            motion: (0..(width_mbs * height_mbs).div_ceil(mchunk)).map(|_| std::sync::OnceLock::new()).collect(),
            wait: std::sync::Mutex::new(()),
            cv: std::sync::Condvar::new(),
        }
    }

    /// A picture given whole.
    pub fn whole(mut p: Picture) -> SharedPic {
        let hm = p.height_mbs.max(1);
        let s = SharedPic::empty(p.width_mbs, p.height_mbs, p.cw / p.width_mbs.max(1), p.ch / hm, p.coding);
        s.give_all(&mut p);
        s
    }

    fn stride(&self, c: usize) -> usize {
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

    /// Gives macroblock row `b` of every plane from the picture being decoded (once; a band
    /// given before is kept).
    pub fn give_band(&self, p: &Picture, b: usize) {
        self.put_band(p, b);
        self.wake();
    }

    fn put_band(&self, p: &Picture, b: usize) {
        for c in 0..3 {
            let Some(cell) = self.bands[c].get(b) else { continue };
            if cell.get().is_some() {
                continue;
            }
            let n = (1usize << self.shift[c]) * self.stride(c);
            let v: Box<[u16]> = match p.planes[c].get(b * n..(b + 1) * n) {
                Some(s) => s.into(),
                None => vec![0; n].into(),
            };
            let _ = cell.set(v);
        }
    }

    /// Gives every band not given yet and the motion: the picture is done.
    pub fn give_all(&self, p: &mut Picture) {
        for b in 0..self.height_mbs {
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
        self.wake();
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
    pub fn to_picture(&self) -> Picture {
        let mut planes: [Vec<u16>; 3] = [Vec::with_capacity(self.w * self.h), Vec::with_capacity(self.cw * self.ch), Vec::with_capacity(self.cw * self.ch)];
        for (c, pl) in planes.iter_mut().enumerate() {
            for b in 0..self.height_mbs {
                pl.extend_from_slice(self.band(c, b));
            }
        }
        Picture { w: self.w, h: self.h, cw: self.cw, ch: self.ch, width_mbs: self.width_mbs, height_mbs: self.height_mbs, planes, motion: (0..self.motion_len()).map(|i| self.motion_at(i).copied().unwrap_or_default()).collect(), coding: self.coding }
    }
}
