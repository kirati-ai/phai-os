//! VP9, profile 0 (8 bits, 4:2:0), written for a screen.
//!
//! A frame is cut into squares of 64. One whose samples are all as in the frame before is one skipped block;
//! where something changed it is split down to 32, 16 or 8, each block coded with the transform of its own size,
//! either from the same place of the frame before (a window growing clear, a colour fading) or from the samples
//! above and left of it (a window over another): whichever is nearer. The frame before is kept in place: a block is read for its
//! own prediction before it is written over, so nothing is copied for what stays the same.
//!
//! Tile columns are written by threads of their own (spec 6.4: nothing crosses them but the samples above).

use phai_video::vp9::decode::{pareto_row, scan_for};
use phai_video::vp9::intra::{self, Edge, DC_PRED, H_PRED, TM_PRED, V_PRED};
use phai_video::vp9::probs::{self, FrameContext};
use phai_video::vp9::{quant, transform};

use crate::bits::{BitWriter, BoolEncoder, Paths};

const ENERGY: [u8; 11] = [0, 1, 2, 3, 3, 4, 4, 5, 5, 5, 5];
const BAND_4X4: [u8; 16] = [0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5];
const BAND_8X8: [u8; 21] = [0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4];
/// The extra bits of the tokens 5 to 10: where each starts, its bits' chances (spec 10.5, 8 bits a sample).
const CATS: [(i32, &[u8]); 6] = [
    (5, &[159]),
    (7, &[165, 145]),
    (11, &[173, 148, 140]),
    (19, &[176, 155, 140, 135]),
    (35, &[180, 157, 141, 134, 130]),
    (67, &[254, 254, 254, 252, 249, 243, 230, 196, 177, 153, 140, 133, 130, 129]),
];
const COUNTER_TO_CONTEXT: [u8; 19] = [2, 3, 4, 1, 3, 9, 0, 9, 9, 5, 5, 9, 5, 9, 9, 9, 9, 9, 6];
/// The widest or tallest screen written.
pub const MAX_SIDE: u32 = 8192;
/// How fine: VP9's quantizer index. 40 keeps small Thai words clean; larger is smaller files.
pub const QUALITY: u8 = 40;

/// The forward transforms: each the inverse's own matrix turned over, so they are each other's inverse by making.
struct Forward {
    /// By size (4, 8, 16, 32) and kind (0 DCT, 1 ADST): n x n, a row a frequency.
    m: [[Vec<f32>; 2]; 4],
}

impl Forward {
    fn new() -> Forward {
        let of = |tx: usize, adst: bool| {
            let n = 4usize << tx;
            if adst && tx == 3 {
                return Vec::new();
            }
            let amp = 1 << 14;
            let mut m = vec![0f32; n * n];
            for k in 0..n {
                let mut t = vec![0i32; n];
                t[k] = amp;
                match (tx, adst) {
                    (0, false) => transform::idct4(&mut t),
                    (0, true) => transform::iadst4(&mut t),
                    (1, false) => transform::idct8(&mut t),
                    (1, true) => transform::iadst8(&mut t),
                    (2, false) => transform::idct16(&mut t),
                    (2, true) => transform::iadst16(&mut t),
                    _ => transform::idct32(&mut t),
                }
                for x in 0..n {
                    m[k * n + x] = t[x] as f32 / amp as f32 * 2.0 / n as f32;
                }
            }
            m
        };
        Forward { m: std::array::from_fn(|tx| [of(tx, false), of(tx, true)]) }
    }

    /// `block` (n x n differences by rows) to its coefficients, scaled as the inverse takes them.
    fn two(&self, block: &mut [f32], tx: usize, kind: u8) {
        match tx {
            0 => self.sized::<4>(block, tx, kind),
            1 => self.sized::<8>(block, tx, kind),
            2 => self.sized::<16>(block, tx, kind),
            _ => self.sized::<32>(block, tx, kind),
        }
    }

    fn sized<const N: usize>(&self, block: &mut [f32], tx: usize, kind: u8) {
        let col = &self.m[tx][(kind == transform::ADST_DCT || kind == transform::ADST_ADST) as usize];
        let row = &self.m[tx][(kind == transform::DCT_ADST || kind == transform::ADST_ADST) as usize];
        let s = (1u32 << (tx as u32 + 4).min(6)) as f32;
        let mut a = [[0f32; N]; N];
        times(col, block, &mut a);
        let mut t = [[0f32; N]; N];
        for (y, r) in a.iter().enumerate() {
            for (x, v) in r.iter().enumerate() {
                t[x][y] = *v;
            }
        }
        times(row, t.as_flattened(), &mut a);
        for (y, out) in block.chunks_exact_mut(N).take(N).enumerate() {
            for (x, o) in out.iter_mut().enumerate() {
                *o = a[x][y] * s;
            }
        }
    }
}

/// out = m * b, all N x N by rows.
#[inline(always)]
fn times<const N: usize>(m: &[f32], b: &[f32], out: &mut [[f32; N]; N]) {
    for (o, m) in out.iter_mut().zip(m.chunks_exact(N)) {
        let mut sum = [0f32; N];
        for (k, b) in m.iter().zip(b.chunks_exact(N)) {
            for (s, v) in sum.iter_mut().zip(b) {
                *s += k * v;
            }
        }
        *o = sum;
    }
}

/// Everything that never changes while writing.
struct Tables {
    fc: FrameContext,
    forward: Forward,
    pareto: Vec<[u8; 8]>,
    partition: Paths,
    intra: Paths,
    inter_mode: Paths,
    token: Paths,
}

/// What the blocks after one need to know of it.
#[derive(Clone, Copy, Default)]
struct Mi {
    skip: bool,
    inter: bool,
    mode: u8,
}

/// What a frame came to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Info {
    pub key: bool,
    pub skipped: usize,
    pub coded: usize,
}

/// A screen of one size, written frame by frame.
pub struct Encoder {
    w: usize,
    h: usize,
    mi_cols: usize,
    mi_rows: usize,
    q: u8,
    dq: [i32; 2],
    threads: usize,
    /// The screen as it is now: B, G, R, X.
    screen: Vec<u8>,
    /// The same as luma and chroma, its edges carried out to whole blocks of 8.
    src: [Vec<u8>; 3],
    /// A frame as a reader has it after the last packet.
    recon: [Vec<u16>; 3],
    /// Blocks of 8 that changed since the last packet, and how far apart each one's lumas are.
    changed: Vec<bool>,
    spread: Vec<u8>,
    begun: bool,
    t: Tables,
}

/// A frame's three planes cut for one tile column: rows of its samples alone.
struct Cut<'a> {
    planes: [Vec<&'a mut [u16]>; 3],
}

impl Encoder {
    /// None: a size no film is written at.
    pub fn new(w: u32, h: u32) -> Option<Encoder> {
        if w < 16 || h < 16 || w > MAX_SIDE || h > MAX_SIDE {
            return None;
        }
        let (w, h) = (w as usize, h as usize);
        let (mi_cols, mi_rows) = (w.div_ceil(8), h.div_ceil(8));
        let y = mi_cols * mi_rows * 64;
        let t = Tables {
            fc: FrameContext::default(),
            forward: Forward::new(),
            pareto: (0..=255u8).map(pareto_row).collect(),
            partition: Paths::new(&probs::PARTITION_TREE),
            intra: Paths::new(&probs::INTRA_MODE_TREE),
            inter_mode: Paths::new(&probs::INTER_MODE_TREE),
            token: Paths::new(&probs::TOKEN_TREE_HIGH),
        };
        let mut e = Encoder {
            w,
            h,
            mi_cols,
            mi_rows,
            q: 0,
            dq: [0; 2],
            threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
            screen: vec![0; w * h * 4],
            src: [vec![16; y], vec![128; y / 4], vec![128; y / 4]],
            recon: [vec![0; y], vec![0; y / 4], vec![0; y / 4]],
            changed: vec![true; mi_cols * mi_rows],
            spread: vec![0; mi_cols * mi_rows],
            begun: false,
            t,
        };
        e.set_quality(QUALITY);
        Some(e)
    }

    /// The quantizer index from the next packet on (1 the finest, 255 the coarsest).
    pub fn set_quality(&mut self, q: u8) {
        self.q = q.max(1);
        self.dq = [quant::dc_q(8, self.q as i32, 0), quant::ac_q(8, self.q as i32, 0)];
    }

    /// How many threads at most (the frame's width says how many can be used).
    pub fn set_threads(&mut self, n: usize) {
        self.threads = n.max(1);
    }

    pub fn size(&self) -> (u32, u32) {
        (self.w as u32, self.h as u32)
    }

    /// A part of the screen as it is now: `w` x `h` at (x, y), rows of B, G, R, X one after another. False:
    /// not inside the screen, or not as many bytes; nothing is taken then.
    pub fn put(&mut self, x: usize, y: usize, w: usize, h: usize, px: &[u8]) -> bool {
        if w == 0 || h == 0 || x >= self.w || y >= self.h || w > self.w - x || h > self.h - y || px.len() != w * h * 4 {
            return false;
        }
        for (r, row) in px.chunks_exact(w * 4).enumerate() {
            let at = ((y + r) * self.w + x) * 4;
            self.screen[at..at + w * 4].copy_from_slice(row);
        }
        self.convert(x, y, w, h);
        true
    }

    /// The blocks of 8 the part touches made into luma and chroma again; those that came out different are marked.
    fn convert(&mut self, x: usize, y: usize, w: usize, h: usize) {
        let (c0, c1) = (x / 8, (x + w).div_ceil(8));
        let (r0, r1) = (y / 8, (y + h).div_ceil(8));
        let (cols, sw, sh) = (self.mi_cols, self.w, self.h);
        let screen = &self.screen[..];
        let n = self.threads.min((r1 - r0).div_ceil(8)).min(8).max(1);
        let band = (r1 - r0).div_ceil(n);
        let [sy, su, sv] = &mut self.src;
        let parts = sy[r0 * cols * 64..r1 * cols * 64]
            .chunks_mut(band * cols * 64)
            .zip(su[r0 * cols * 16..r1 * cols * 16].chunks_mut(band * cols * 16))
            .zip(sv[r0 * cols * 16..r1 * cols * 16].chunks_mut(band * cols * 16))
            .zip(self.changed[r0 * cols..r1 * cols].chunks_mut(band * cols))
            .zip(self.spread[r0 * cols..r1 * cols].chunks_mut(band * cols))
            .enumerate();
        let work = |k: usize, sy: &mut [u8], su: &mut [u8], sv: &mut [u8], changed: &mut [bool], spread: &mut [u8]| {
            let first = r0 + k * band;
            for r in 0..changed.len() / cols {
                for c in c0..c1 {
                    let (ly, lu, lv) = block_of(screen, sw, sh, c * 8, (first + r) * 8);
                    let mut differs = false;
                    for i in 0..8 {
                        let at = (r * 8 + i) * cols * 8 + c * 8;
                        let to = &mut sy[at..at + 8];
                        differs |= to != &ly[i * 8..i * 8 + 8];
                        to.copy_from_slice(&ly[i * 8..i * 8 + 8]);
                    }
                    for i in 0..4 {
                        let at = (r * 4 + i) * cols * 4 + c * 4;
                        for (p, l) in [(&mut *su, &lu), (&mut *sv, &lv)] {
                            let to = &mut p[at..at + 4];
                            differs |= to != &l[i * 4..i * 4 + 4];
                            to.copy_from_slice(&l[i * 4..i * 4 + 4]);
                        }
                    }
                    if differs {
                        changed[r * cols + c] = true;
                        let (lo, hi) = ly.iter().fold((255u8, 0u8), |(a, b), &v| (a.min(v), b.max(v)));
                        spread[r * cols + c] = hi - lo;
                    }
                }
            }
        };
        if n == 1 {
            for (k, ((((a, b), c), d), e)) in parts {
                work(k, a, b, c, d, e);
            }
        } else {
            std::thread::scope(|s| {
                for (k, ((((a, b), c), d), e)) in parts {
                    let work = &work;
                    s.spawn(move || work(k, a, b, c, d, e));
                }
            });
        }
    }

    /// Whether anything changed since the last packet.
    pub fn has_change(&self) -> bool {
        !self.begun || self.changed.iter().any(|&c| c)
    }

    /// The screen as it is now, one packet. The first is a key frame, and any asked for as one (a place a
    /// player can start from).
    pub fn packet(&mut self, key: bool) -> (Vec<u8>, Info) {
        let key = key || !self.begun;
        let log2 = self.tile_log2();
        let tiles = 1usize << log2;
        let sbs = self.mi_cols.div_ceil(8);
        let cuts: Vec<usize> = (0..=tiles).map(|i| (((i * sbs) >> log2) << 3).min(self.mi_cols)).collect();
        let (mi_cols, mi_rows) = (self.mi_cols, self.mi_rows);
        // the planes cut by column, a tile its own
        let mut parts: Vec<Cut> = (0..tiles).map(|_| Cut { planes: std::array::from_fn(|_| Vec::with_capacity(mi_rows * 8)) }).collect();
        for (p, plane) in self.recon.iter_mut().enumerate() {
            let unit = if p == 0 { 8 } else { 4 };
            for row in plane.chunks_mut(mi_cols * unit) {
                let mut rest = row;
                for (t, part) in parts.iter_mut().enumerate() {
                    let (a, b) = rest.split_at_mut((cuts[t + 1] - cuts[t]) * unit);
                    part.planes[p].push(a);
                    rest = b;
                }
            }
        }
        let (src, changed, spread, t, dq) = (&self.src, &self.changed[..], &self.spread[..], &self.t, self.dq);
        let tile = |part: Cut, c0: usize, c1: usize| {
            let mut w = TileWriter {
                bc: BoolEncoder::new(),
                key,
                t,
                dq,
                src,
                changed,
                spread,
                planes: part.planes,
                mi_cols,
                mi_rows,
                c0,
                c1,
                mi: vec![Mi::default(); (c1 - c0) * mi_rows],
                above_part: vec![0; c1 - c0 + 8],
                left_part: [0; 8],
                above_nz: [vec![0; (c1 - c0) * 2 + 16], vec![0; c1 - c0 + 8], vec![0; c1 - c0 + 8]],
                left_nz: [[0; 16]; 3],
                info: Info { key, ..Info::default() },
                work: Work::default(),
            };
            for r in (0..mi_rows).step_by(8) {
                w.left_part = [0; 8];
                w.left_nz = [[0; 16]; 3];
                for c in (c0..c1).step_by(8) {
                    w.partition(r, c, 8);
                }
            }
            (w.bc.finish(), w.info)
        };
        let done: Vec<(Vec<u8>, Info)> = if tiles == 1 {
            parts.into_iter().map(|p| tile(p, 0, mi_cols)).collect()
        } else {
            std::thread::scope(|s| {
                let all: Vec<_> = parts
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let (tile, a, b) = (&tile, cuts[i], cuts[i + 1]);
                        s.spawn(move || tile(p, a, b))
                    })
                    .collect();
                all.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
            })
        };
        let small = compressed_header(key);
        let mut out = self.header(key, log2, small.len());
        out.extend_from_slice(&small);
        let mut info = Info { key, ..Info::default() };
        for (i, (bytes, n)) in done.iter().enumerate() {
            if i + 1 < tiles {
                out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            }
            out.extend_from_slice(bytes);
            info.skipped += n.skipped;
            info.coded += n.coded;
        }
        self.changed.fill(false);
        self.begun = true;
        (out, info)
    }

    /// The frame as a reader has it: a plane's samples, `plane_size` of them.
    pub fn plane(&self, p: usize) -> Vec<u8> {
        let (unit, w, h) = if p == 0 { (8, self.w, self.h) } else { (4, self.w.div_ceil(2), self.h.div_ceil(2)) };
        self.recon[p].chunks(self.mi_cols * unit).take(h).flat_map(|r| r[..w].iter().map(|&v| v as u8)).collect()
    }

    /// The screen's own samples, for a look at how near the film is.
    pub fn source(&self, p: usize) -> Vec<u8> {
        let (unit, w, h) = if p == 0 { (8, self.w, self.h) } else { (4, self.w.div_ceil(2), self.h.div_ceil(2)) };
        self.src[p].chunks(self.mi_cols * unit).take(h).flat_map(|r| r[..w].iter().copied()).collect()
    }

    /// Tile columns, as log2: as many as the threads, no more than the width allows (spec 6.2.12).
    fn tile_log2(&self) -> u32 {
        let (min, max) = self.tile_bounds();
        let threads = usize::BITS - 1 - self.threads.leading_zeros();
        threads.clamp(min, max)
    }

    fn tile_bounds(&self) -> (u32, u32) {
        let sbs = self.mi_cols.div_ceil(8) as u32;
        let mut min = 0;
        while (64u32 << min) < sbs {
            min += 1;
        }
        let mut max = 1;
        while (sbs >> max) >= 4 {
            max += 1;
        }
        (min, (max - 1).max(min))
    }

    /// The uncompressed header (spec 6.2).
    fn header(&self, key: bool, tile_log2: u32, small: usize) -> Vec<u8> {
        let mut w = BitWriter::default();
        w.f(2, 2); // frame_marker
        w.f(2, 0); // profile 0
        w.f(1, 0); // show_existing_frame
        w.f(1, !key as u32); // frame_type
        w.f(1, 1); // show_frame
        w.f(1, 1); // error_resilient_mode: each frame starts from the defaults
        if key {
            w.f(24, 0x49_83_42);
            w.f(3, 2); // BT.709
            w.f(1, 0); // studio range
            w.f(16, self.w as u32 - 1);
            w.f(16, self.h as u32 - 1);
            w.f(1, 0); // shown at its own size
        } else {
            w.f(8, 1); // refresh_frame_flags: the one kept
            for _ in 0..3 {
                w.f(3, 0);
                w.f(1, 0);
            }
            w.f(1, 1); // the size of the first reference
            w.f(1, 0); // shown at its own size
            w.f(1, 0); // allow_high_precision_mv
            w.f(1, 0); // one filter,
            w.f(2, 1); // the plain one (nothing moves between samples)
        }
        w.f(2, 0); // frame_context_idx
        w.f(6, 0); // the loop filter off: words stay sharp
        w.f(3, 0);
        w.f(1, 0);
        w.f(8, self.q as u32);
        w.f(3, 0); // no delta_q
        w.f(1, 0); // no segmentation
        let (min, max) = self.tile_bounds();
        for _ in min..tile_log2 {
            w.f(1, 1);
        }
        if tile_log2 < max {
            w.f(1, 0);
        }
        w.f(1, 0); // one tile row
        w.f(16, small as u32);
        w.finish()
    }
}

/// The compressed header (spec 6.3): the largest transform a block may have, and no probability changed.
fn compressed_header(key: bool) -> Vec<u8> {
    let mut b = BoolEncoder::new();
    b.literal(2, 3); // ALLOW_32X32
    b.literal(1, 0);
    b.literal(4, 0); // the coefficients' of each size: as they are
    let same = if key {
        3 // skip
    } else {
        // skip, inter_mode, is_inter, single_ref, y_mode, partition, the vectors'
        3 + 21 + 4 + 10 + 36 + 48 + 3 + 2 * (1 + 10 + 1 + 10) + 2 * (6 + 3)
    };
    for _ in 0..same {
        b.write(false, 252);
    }
    b.finish()
}

/// The 8 x 8 of the screen at (x, y) as luma and 4 x 4 chroma (BT.709, studio range); past the edge, the edge's.
fn block_of(screen: &[u8], w: usize, h: usize, x: usize, y: usize) -> ([u8; 64], [u8; 16], [u8; 16]) {
    let mut px = [[0i32; 64]; 3];
    let whole = x + 8 <= w;
    for i in 0..8 {
        let row = (y + i).min(h - 1) * w;
        if whole {
            let at = (row + x) * 4;
            for (j, p) in screen[at..at + 32].chunks_exact(4).enumerate() {
                px[0][i * 8 + j] = p[0] as i32;
                px[1][i * 8 + j] = p[1] as i32;
                px[2][i * 8 + j] = p[2] as i32;
            }
        } else {
            for j in 0..8 {
                let at = (row + (x + j).min(w - 1)) * 4;
                for k in 0..3 {
                    px[k][i * 8 + j] = screen[at + k] as i32;
                }
            }
        }
    }
    let mut ly = [0u8; 64];
    for i in 0..64 {
        ly[i] = ((11966 * px[2][i] + 40254 * px[1][i] + 4064 * px[0][i] + (16 << 16) + 32768) >> 16) as u8;
    }
    let (mut u, mut v) = ([0u8; 16], [0u8; 16]);
    for i in 0..4 {
        for j in 0..4 {
            let at = i * 16 + j * 2;
            let sum = |k: usize| px[k][at] + px[k][at + 1] + px[k][at + 8] + px[k][at + 9];
            let (b, g, r) = (sum(0), sum(1), sum(2));
            u[i * 4 + j] = ((-6596 * r - 22189 * g + 28785 * b + (128 << 18) + (1 << 17)) >> 18) as u8;
            v[i * 4 + j] = ((28784 * r - 26145 * g - 2639 * b + (128 << 18) + (1 << 17)) >> 18) as u8;
        }
    }
    (ly, u, v)
}

/// A block's numbers while it is coded.
struct Work {
    f: Box<[f32; 1024]>,
    coef: Box<[i32; 1024]>,
    levels: [Box<[i32; 1024]>; 3],
    eob: [usize; 3],
    cache: Box<[u8; 1024]>,
    /// The block as the frame before has it.
    kept: [Vec<u16>; 3],
}

impl Default for Work {
    fn default() -> Self {
        Work { f: Box::new([0.0; 1024]), coef: Box::new([0; 1024]), levels: std::array::from_fn(|_| Box::new([0; 1024])), eob: [0; 3], cache: Box::new([0; 1024]), kept: std::array::from_fn(|_| Vec::with_capacity(1024)) }
    }
}

struct TileWriter<'a, 'b> {
    bc: BoolEncoder,
    key: bool,
    t: &'a Tables,
    dq: [i32; 2],
    src: &'a [Vec<u8>; 3],
    changed: &'a [bool],
    spread: &'a [u8],
    planes: [Vec<&'b mut [u16]>; 3],
    mi_cols: usize,
    mi_rows: usize,
    /// The tile's columns, in blocks of 8.
    c0: usize,
    c1: usize,
    /// Of this tile alone, as are the contexts above: counted from `c0`.
    mi: Vec<Mi>,
    above_part: Vec<u8>,
    left_part: [u8; 8],
    above_nz: [Vec<u8>; 3],
    left_nz: [[u8; 16]; 3],
    info: Info,
    work: Work,
}

impl TileWriter<'_, '_> {
    /// Over the blocks of 8 in the square at (r, c), those past the frame's edge left out.
    fn all(&self, r: usize, c: usize, n: usize, f: impl Fn(usize) -> bool) -> bool {
        (r..(r + n).min(self.mi_rows)).all(|y| (c..(c + n).min(self.mi_cols)).all(|x| f(y * self.mi_cols + x)))
    }

    /// Whether the square of `n` blocks of 8 is one block.
    fn whole(&self, r: usize, c: usize, n: usize) -> bool {
        if n == 1 {
            return true;
        }
        if !self.key && self.all(r, c, n, |i| !self.changed[i]) {
            return true;
        }
        // plain ground (a window's back, a soft wallpaper) in large blocks; words and edges in small ones
        let calm = match n {
            8 => return false,
            4 => 10,
            _ => 40,
        };
        // (a coded block lies inside the frame; a skipped one may reach past it)
        r + n <= self.mi_rows && c + n <= self.mi_cols && self.all(r, c, n, |i| (self.key || self.changed[i]) && self.spread[i] <= calm) && self.flat(r, c, n, calm as i32 * 2)
    }

    /// The whole square's lumas within `most` of each other.
    fn flat(&self, r: usize, c: usize, n: usize, most: i32) -> bool {
        let (mut lo, mut hi) = (255, 0);
        for y in r * 8..(r + n) * 8 {
            let at = y * self.mi_cols * 8 + c * 8;
            // every other sample says enough
            for &v in self.src[0][at..at + n * 8].iter().step_by(2) {
                lo = lo.min(v as i32);
                hi = hi.max(v as i32);
            }
        }
        hi - lo <= most
    }

    fn partition(&mut self, r: usize, c: usize, n: usize) {
        if r >= self.mi_rows || c >= self.c1 {
            return;
        }
        let half = n >> 1;
        let (has_rows, has_cols) = (r + half < self.mi_rows, c + half < self.mi_cols);
        let bsl = n.trailing_zeros() as usize;
        let boff = 3 - bsl;
        let above = self.above_part[c - self.c0] >> boff & 1;
        let left = self.left_part[r & 7] >> boff & 1;
        let ctx = bsl * 4 + left as usize * 2 + above as usize;
        let p = if self.key { &probs::KF_PARTITION[ctx] } else { &self.t.fc.partition[ctx] };
        let whole = has_rows && has_cols && self.whole(r, c, n);
        if has_rows && has_cols {
            self.bc.tree(&self.t.partition, p, if whole { 0 } else { 3 });
        } else if has_cols {
            self.bc.write(true, p[1]);
        } else if has_rows {
            self.bc.write(true, p[2]);
        }
        if whole {
            self.block(r, c, n);
        } else if n > 1 {
            for (y, x) in [(0, 0), (0, half), (half, 0), (half, half)] {
                self.partition(r + y, c + x, half);
            }
            return;
        }
        let v = 15u8 >> (bsl + 1);
        for i in 0..n {
            self.above_part[c - self.c0 + i] = v;
            self.left_part[(r + i) & 7] = v;
        }
    }

    fn mi_at(&self, r: isize, c: isize) -> Option<Mi> {
        if r < 0 || r >= self.mi_rows as isize || c < self.c0 as isize || c >= self.c1 as isize {
            return None;
        }
        Some(self.mi[r as usize * (self.c1 - self.c0) + c as usize - self.c0])
    }

    /// A square of `n` blocks of 8 (n 1, 2, 4; 8 only when skipped), written.
    fn block(&mut self, r: usize, c: usize, n: usize) {
        let above = self.mi_at(r as isize - 1, c as isize);
        let left = self.mi_at(r as isize, c as isize - 1);
        let still = !self.key && self.all(r, c, n, |i| !self.changed[i]);
        let mut mi = Mi { skip: true, inter: true, mode: 0 };
        self.work.eob = [0; 3];
        if !still {
            mi = self.code(r, c, n, above, left);
        }
        let skip_ctx = above.map_or(0, |m| m.skip as usize) + left.map_or(0, |m| m.skip as usize);
        self.bc.write(mi.skip, self.t.fc.skip[skip_ctx]);
        if self.key {
            let of = |m: Option<Mi>| m.map_or(DC_PRED, |m| m.mode) as usize;
            self.bc.tree(&self.t.intra, &probs::KF_Y_MODE[of(above)][of(left)], mi.mode as usize);
            self.bc.tree(&self.t.intra, &probs::KF_UV_MODE[mi.mode as usize], mi.mode as usize);
        } else {
            let intra = |m: &Mi| !m.inter;
            let ctx = match (&above, &left) {
                (Some(a), Some(l)) if intra(a) && intra(l) => 3,
                (Some(a), Some(l)) => (intra(a) || intra(l)) as usize,
                (Some(e), None) | (None, Some(e)) => 2 * intra(e) as usize,
                (None, None) => 0,
            };
            self.bc.write(mi.inter, self.t.fc.is_inter[ctx]);
            if mi.inter {
                // the frame before, always the same one
                let some = |m: &Option<Mi>| m.is_some_and(|m| m.inter);
                let ctx = if some(&above) || some(&left) { 4 } else { 2 };
                self.bc.write(false, self.t.fc.single_ref[ctx][0]);
                // the same place of it (ZEROMV)
                let near = match n {
                    8 => [(-1, 3), (3, -1)],
                    4 => [(-1, 1), (1, -1)],
                    _ => [(-1, 0), (0, -1)],
                };
                let count: usize = near.iter().filter_map(|&(y, x)| self.mi_at(r as isize + y, c as isize + x)).map(|m| if m.inter { 3 } else { 9 }).sum();
                let ctx = COUNTER_TO_CONTEXT[count].min(6) as usize;
                self.bc.tree(&self.t.inter_mode, &self.t.fc.inter_mode[ctx], 2);
            } else {
                let group = [1, 2, 3][n.trailing_zeros() as usize];
                self.bc.tree(&self.t.intra, &self.t.fc.y_mode[group], mi.mode as usize);
                self.bc.tree(&self.t.intra, &self.t.fc.uv_mode[mi.mode as usize], mi.mode as usize);
            }
        }
        let tx = (n.trailing_zeros() as usize + 1).min(3);
        for p in 0..3 {
            let (tx, unit) = if p == 0 { (tx, 2) } else { (tx - 1, 1) };
            let (x4, y4, n4) = ((c - self.c0) * unit, r * unit, n * unit);
            if !mi.skip {
                let kind = if mi.inter || p > 0 || tx == 3 { transform::DCT_DCT } else { KIND[mi.mode as usize] };
                self.tokens(p, x4, y4, tx, kind, mi.inter);
            }
            let nz = (!mi.skip && self.work.eob[p] > 0) as u8;
            self.above_nz[p][x4..x4 + n4].fill(nz);
            for i in 0..n4 {
                self.left_nz[p][(y4 + i) & 15] = nz;
            }
        }
        if mi.skip {
            self.info.skipped += 1;
        } else {
            self.info.coded += 1;
        }
        let w = self.c1 - self.c0;
        for y in r..(r + n).min(self.mi_rows) {
            let x = c - self.c0;
            self.mi[y * w + x..y * w + (x + n).min(w)].fill(mi);
        }
    }

    /// How the block is predicted, its coefficients (in `work`) and its samples as a reader will have them.
    fn code(&mut self, r: usize, c: usize, n: usize, above: Option<Mi>, left: Option<Mi>) -> Mi {
        let (x, y, size) = ((c - self.c0) * 8, r * 8, n * 8);
        let _ = above;
        for p in 0..3 {
            let s = p.min(1);
            let kept = &mut self.work.kept[p];
            kept.clear();
            for row in &self.planes[p][y >> s..(y + size) >> s] {
                kept.extend_from_slice(&row[x >> s..(x + size) >> s]);
            }
        }
        // from the frame before, or from what is above and left: what differs least
        let inter = if self.key { u32::MAX } else { self.apart(0, x, y, size) };
        let mut best = (u32::MAX, DC_PRED);
        // a still place with a small change needs no look around
        if inter > (size * size) as u32 / 2 {
            let modes: &[u8] = &[DC_PRED, V_PRED, H_PRED, TM_PRED];
            let look = self.look(x, y, size, r > 0, left.is_some());
            for &m in modes {
                let d = look[m as usize].saturating_add(if m == DC_PRED { 0 } else { size as u32 });
                if d < best.0 {
                    best = (d, m);
                }
            }
        }
        let from_before = inter <= best.0;
        let tx = n.trailing_zeros() as usize + 1;
        let mut any = false;
        for p in 0..3 {
            let s = p.min(1);
            let (px, py, ps) = (x >> s, y >> s, size >> s);
            if from_before {
                for (i, row) in self.planes[p][py..py + ps].iter_mut().enumerate() {
                    row[px..px + ps].copy_from_slice(&self.work.kept[p][i * ps..i * ps + ps]);
                }
            } else {
                self.predict(p, px, py, ps, best.1, r > 0, left.is_some());
            }
            let kind = if from_before || p > 0 || tx == 3 { transform::DCT_DCT } else { KIND[best.1 as usize] };
            let eob = self.residual(p, px, py, tx - s, kind, from_before);
            self.work.eob[p] = eob;
            any |= eob > 0;
        }
        Mi { skip: !any, inter: from_before, mode: if from_before { 0 } else { best.1 } }
    }

    /// How far the plane's samples in the square are from the screen's (sum of differences).
    fn apart(&self, p: usize, x: usize, y: usize, n: usize) -> u32 {
        let (unit, off) = if p == 0 { (8, self.c0 * 8) } else { (4, self.c0 * 4) };
        let stride = self.mi_cols * unit;
        let mut sum = 0u32;
        for (i, row) in self.planes[p][y..y + n].iter().enumerate() {
            let at = (y + i) * stride + off + x;
            sum += row[x..x + n].iter().zip(&self.src[p][at..at + n]).map(|(&a, &b)| (a as i32 - b as i32).unsigned_abs()).sum::<u32>();
        }
        sum
    }

    /// How far the screen is from each of the four ways a block is made from what is above and left of it
    /// (`u32::MAX`: not one of them), without making it.
    fn look(&self, x: usize, y: usize, n: usize, have_above: bool, have_left: bool) -> [u32; 10] {
        let stride = self.mi_cols * 8;
        let off = self.c0 * 8;
        let (mut above, mut left) = ([0i32; 32], [0i32; 32]);
        if have_above {
            above.iter_mut().zip(&self.planes[0][y - 1][x..x + n]).for_each(|(a, &v)| *a = v as i32);
        }
        if have_left {
            left.iter_mut().zip(&self.planes[0][y..y + n]).for_each(|(l, row)| *l = row[x - 1] as i32);
        }
        let corner = if have_above && have_left { self.planes[0][y - 1][x - 1] as i32 } else { 0 };
        let (a, l) = (above[..n].iter().sum::<i32>(), left[..n].iter().sum::<i32>());
        let half = n as i32 / 2;
        let dc = match (have_above, have_left) {
            (true, true) => (a + l + n as i32) / (2 * n as i32),
            (true, false) => (a + half) / n as i32,
            (false, true) => (l + half) / n as i32,
            _ => 128,
        };
        let (mut d, mut v, mut h, mut t) = (0i32, 0i32, 0i32, 0i32);
        for (i, &l) in left[..n].iter().enumerate() {
            let at = (y + i) * stride + off + x;
            let k = l - corner;
            for (&s, &a) in self.src[0][at..at + n].iter().zip(&above[..n]) {
                let s = s as i32;
                d += (s - dc).abs();
                v += (s - a).abs();
                h += (s - l).abs();
                t += (s - (a + k).clamp(0, 255)).abs();
            }
        }
        let mut out = [u32::MAX; 10];
        out[DC_PRED as usize] = d as u32;
        if have_above {
            out[V_PRED as usize] = v as u32;
        }
        if have_left {
            out[H_PRED as usize] = h as u32;
        }
        if have_above && have_left {
            out[TM_PRED as usize] = t as u32;
        }
        out
    }

    fn predict(&mut self, p: usize, x: usize, y: usize, n: usize, mode: u8, have_above: bool, have_left: bool) {
        let unit = if p == 0 { 8 } else { 4 };
        let off = self.c0 * unit;
        let e = Edge { x, y, log2: n.trailing_zeros(), have_left, have_above, have_right: false, max_x: self.mi_cols * unit - 1 - off, max_y: self.mi_rows * unit - 1, bit_depth: 8 };
        intra::predict_rows(&mut self.planes[p], &e, mode);
    }

    /// The square's difference from the screen, transformed and rounded into `work.levels[p]`, and added back as
    /// a reader will; where its last coefficient is.
    fn residual(&mut self, p: usize, x: usize, y: usize, tx: usize, kind: u8, inter: bool) -> usize {
        let n = 4usize << tx;
        let (unit, off) = if p == 0 { (8, self.c0 * 8) } else { (4, self.c0 * 4) };
        let stride = self.mi_cols * unit;
        let f = &mut self.work.f;
        let mut differs = false;
        for i in 0..n {
            let at = (y + i) * stride + off + x;
            let row = &self.planes[p][y + i][x..x + n];
            for ((o, &a), &b) in f[i * n..i * n + n].iter_mut().zip(row).zip(&self.src[p][at..at + n]) {
                let d = b as i32 - a as i32;
                differs |= d != 0;
                *o = d as f32;
            }
        }
        if !differs {
            return 0;
        }
        self.t.forward.two(&mut f[..], tx, kind);
        let double = if tx == 3 { 2.0 } else { 1.0 };
        let (dc, ac) = (double / self.dq[0] as f32, double / self.dq[1] as f32);
        // small ones are let go: they cost more than they show
        let round = if inter { 0.30 } else { 0.36 };
        let levels = &mut self.work.levels[p];
        let coef = &mut self.work.coef;
        let most = 1i64 << 15;
        let scan = scan_for(tx, kind).scan;
        let mut eob = 0;
        let mut rows = 0;
        for (i, &pos) in scan.iter().enumerate().take(n * n) {
            let pos = pos as usize;
            let v = f[pos];
            let l = if pos == 0 { (v.abs() * dc + 0.5) as i32 } else { (v.abs() * ac + round) as i32 };
            if l == 0 {
                levels[pos] = 0;
                coef[pos] = 0;
                continue;
            }
            // held inside what 8 bits a sample may have (the reader holds it there too)
            let d = self.dq[(pos > 0) as usize] as i64;
            let s = (tx == 3) as u32;
            let l = (l as i64).min((most - 1) / d).min((1 << 14) + 66);
            let back = (l * d) >> s;
            levels[pos] = if v < 0.0 { -(l as i32) } else { l as i32 };
            coef[pos] = if v < 0.0 { -(back as i32) } else { back as i32 };
            eob = i + 1;
            rows = rows.max(pos / n + 1);
        }
        if eob == 0 {
            return 0;
        }
        if eob == 1 && kind == transform::DCT_DCT {
            // one even step: the inverse's own rounding, twice (11585 is cos 45 degrees in 14 bits)
            let half = |v: i64| (v * 11585 + (1 << 13)) >> 14;
            let shift = (tx as u32 + 4).min(6);
            let v = ((half(half(coef[0] as i64)) + (1 << (shift - 1))) >> shift) as i32;
            for row in self.planes[p][y..y + n].iter_mut() {
                for d in &mut row[x..x + n] {
                    *d = (*d as i32 + v).clamp(0, 255) as u16;
                }
            }
            return eob;
        }
        transform::inverse_2d(&mut coef[..n * n], tx, kind, false, rows);
        for i in 0..n {
            let row = &mut self.planes[p][y + i][x..x + n];
            for (d, &s) in row.iter_mut().zip(&coef[i * n..i * n + n]) {
                *d = (*d as i32).wrapping_add(s).clamp(0, 255) as u16;
            }
        }
        eob
    }

    /// A transform block's coefficients (spec 6.4.24, 9.3).
    fn tokens(&mut self, p: usize, x4: usize, y4: usize, tx: usize, kind: u8, inter: bool) {
        let n4 = 1usize << tx;
        let eob = self.work.eob[p];
        let levels = &self.work.levels[p];
        let cache = &mut self.work.cache;
        let any_above = self.above_nz[p][x4..x4 + n4].iter().any(|&v| v != 0);
        let any_left = (0..n4).any(|i| self.left_nz[p][(y4 + i) & 15] != 0);
        let mut ctx = any_above as usize + any_left as usize;
        let ss = scan_for(tx, kind);
        let pr = &self.t.fc.coef[tx][(p > 0) as usize][inter as usize];
        let most = 16usize << (tx << 1);
        let band = |c: usize| if tx == 0 { BAND_4X4[c] as usize } else { BAND_8X8.get(c).map_or(5, |&b| b as usize) };
        let bc = &mut self.bc;
        let mut after_zero = false;
        for c in 0..eob {
            let pos = ss.scan[c] as usize;
            if c > 0 {
                ctx = (1 + cache[ss.nb[2 * c] as usize] as usize + cache[ss.nb[2 * c + 1] as usize] as usize) >> 1;
            }
            let q = &pr[band(c)][ctx];
            if !after_zero {
                bc.write(true, q[0]);
            }
            let v = levels[pos];
            if v == 0 {
                bc.write(false, q[1]);
                cache[pos] = 0;
                after_zero = true;
                continue;
            }
            after_zero = false;
            bc.write(true, q[1]);
            let m = v.abs();
            let token = match m {
                1 => 1,
                2..=4 => m as usize,
                5..=6 => 5,
                7..=10 => 6,
                11..=18 => 7,
                19..=34 => 8,
                35..=66 => 9,
                _ => 10,
            };
            bc.write(token > 1, q[2]);
            if token > 1 {
                bc.tree(&self.t.token, &self.t.pareto[q[2] as usize], token);
            }
            if token >= 5 {
                let (base, bits) = CATS[token - 5];
                let x = m - base;
                for (i, &b) in bits.iter().enumerate() {
                    bc.write(x >> (bits.len() - 1 - i) & 1 != 0, b);
                }
            }
            bc.write(v < 0, 128);
            cache[pos] = ENERGY[token];
        }
        if eob < most {
            if eob > 0 {
                ctx = (1 + cache[ss.nb[2 * eob] as usize] as usize + cache[ss.nb[2 * eob + 1] as usize] as usize) >> 1;
            }
            bc.write(false, pr[band(eob)][ctx][0]);
        }
    }
}

/// The transform an intra block's luma has by its mode (spec: mode2txfm_map; those written here alone).
const KIND: [u8; 10] = [0, 1, 2, 0, 3, 1, 2, 2, 1, 3];
