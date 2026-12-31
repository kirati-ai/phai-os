//! A decoded frame to screen pixels (ภ2): Y'CbCr (or G'B'R') planes of any depth and chroma
//! subsampling, scaled to any size and written as phai-display's pixel, opaque `0xFFRRGGBB`.
//!
//! - **Planes** (`Planes`) is a view of a decoder's output that every decoder can give (VP9's
//!   `Frame` by `From`; AV1 and H.264 to come): the sizes, the depth (1-16 bits), the
//!   subsampling, the matrix, the range, the transfer, where chroma sits, and three planes with
//!   their strides.
//! - **Matrices** from their specifications: BT.601 (Kr 0.299, Kb 0.114; also SMPTE 170M),
//!   BT.709 (0.2126, 0.0722), BT.2020 non-constant luminance (0.2627, 0.0593; the VP9 spec 7.2.2
//!   says to assume NCL), SMPTE 240M (0.212, 0.087), and G'B'R' (VP9's CS_RGB: the planes are G,
//!   B, R). An unknown matrix is BT.709 for a frame wider than 1279 or taller than 576, else BT.601 ([`hd`]).
//! - **Range**: limited (Y 16-235, C 16-240, times 2^(depth-8), as VP9 7.2.2 and BT.709/2020
//!   say) or full (0 to 2^depth-1, chroma centred on 2^(depth-1); H.273's full-range form).
//! - **Depth to 8 bits**: every depth is carried as a 14-bit fraction of its full scale through
//!   the scaler, the matrix gives the 8-bit value with 4 more bits, and a 4x4 ordered (Bayer)
//!   dither turns those 4 bits into the 8-bit value, so a 10- or 12-bit gradient has no bands
//!   beyond 8 bits' own and the average of a flat area is the exact value. The dither depends
//!   only on the pixel's place on the screen: the same frame gives the same pixels on any number
//!   of threads, and a 10-bit frame of 8-bit values shifted left by 2 gives the same pixels as
//!   the 8-bit frame in limited range.
//! - **HDR** (`Transfer::Pq`, SMPTE ST 2084): the samples are made linear by ST 2084's EOTF
//!   (absolute nits), the brightest of R, G and B is tone mapped by ITU-R BT.2390's EETF (the
//!   hermite knee in the PQ domain) from the film's peak (`peak_nits`, the Matroska mastering
//!   metadata's LuminanceMax; 1000 when not known) to 203 nits, BT.2408's HDR reference white,
//!   which becomes the screen's white; all three channels take the same ratio, so hues are kept.
//!   Then BT.2020's primaries are brought to BT.709's (the 3x3 matrix worked from both sets of
//!   primaries and D65), what falls outside is clipped, and the light is encoded for the screen
//!   by sRGB's curve (IEC 61966-2-1). So an HDR film on an SDR screen is neither washed out (PQ
//!   read as gamma, BT.2020 read as BT.709) nor blown out above 203 nits.
//! - **HLG** (`Transfer::Hlg`, ARIB STD-B67 / BT.2100) is shown as BT.2100 means it for an SDR
//!   screen: the signal as SDR (its backward compatibility), with BT.2020's primaries brought to
//!   BT.709's. BT.2020 SDR films take the same path: sRGB's curve out, the primaries changed, and
//!   sRGB's curve back, so a grey scale is the same as BT.709's.
//! - **Scaling**, separable, in Y'CbCr before the matrix (as players do): bilinear when a plane
//!   shrinks by up to 2 times or grows by any amount; area (box) averaging when it shrinks by
//!   more than 2, so a 4K film's subtitles and fine text do not shimmer at 720p. Chroma is
//!   placed where it was sampled (`Siting`): VP9 says chroma is co-sited with luma (spec 7.2.2,
//!   the note on subsampling: "co-located with luma samples if there is no explicit signaling");
//!   MPEG-2/H.264's default is co-sited across and half way down (`Siting::MPEG2`); Matroska's
//!   ChromaSitingHorz/Vert can say (`Siting::from_matroska`). Edges repeat the last sample.
//! - **Speed**: integer and fixed-point inner loops (weights of 14 bits) on the SDR path, the bilinear blends and the
//!   matrix with AVX2 where the CPU has it (simd.rs, the same pixels); the HDR
//!   path reads three tables (ST 2084 to linear, the tone ratio, sRGB out; built once and kept)
//!   and does a 3x3 in f32. Rows are split into bands over `threads` scoped threads.
//! - Never a panic: planes too short for their sizes and strides give a black picture; an
//!   output buffer too short is drawn as far as whole rows fit; any size from 1x1 up.

use crate::simd::{self, Pixel};
use std::sync::{Arc, Mutex};

/// The weights' scale: 1.0 is 1 << 14.
const ONE: u32 = 1 << 14;
/// The largest 14-bit value carried through the scaler.
const MAX14: u32 = ONE - 1;

/// How Y'CbCr is made from R'G'B' (H.273's MatrixCoefficients, VP9's color_space).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Matrix {
    /// Not said: by the size ([`hd`]).
    #[default]
    Unknown,
    /// BT.601 (and SMPTE 170M, the same numbers).
    Bt601,
    Bt709,
    /// BT.2020 non-constant luminance (also its primaries).
    Bt2020,
    Smpte240,
    /// No matrix: the planes are G', B', R' (VP9's CS_RGB, H.273's 0).
    Rgb,
}

impl Matrix {
    /// From VP9's color_space (spec 7.2.2): 0 unknown, 1 BT.601, 2 BT.709, 3 SMPTE 170M,
    /// 4 SMPTE 240M, 5 BT.2020, 6 reserved, 7 sRGB.
    pub fn from_vp9(color_space: u8) -> Matrix {
        match color_space {
            1 | 3 => Matrix::Bt601,
            2 => Matrix::Bt709,
            4 => Matrix::Smpte240,
            5 => Matrix::Bt2020,
            7 => Matrix::Rgb,
            _ => Matrix::Unknown,
        }
    }

    /// From H.273's MatrixCoefficients (Matroska's MatrixCoefficients, MP4's colr nclx, AV1's
    /// and H.264's VUI): 0 GBR, 1 BT.709, 5/6 BT.601, 7 SMPTE 240M, 9/10 BT.2020; others unknown.
    pub fn from_h273(code: u64) -> Matrix {
        match code {
            0 => Matrix::Rgb,
            1 => Matrix::Bt709,
            4..=6 => Matrix::Bt601,
            7 => Matrix::Smpte240,
            9 | 10 => Matrix::Bt2020,
            _ => Matrix::Unknown,
        }
    }

    /// (Kr, Kb) of the matrix; `Rgb` and `Unknown` have none.
    fn kr_kb(self) -> (f64, f64) {
        match self {
            Matrix::Bt601 => (0.299, 0.114),
            Matrix::Bt2020 => (0.2627, 0.0593),
            Matrix::Smpte240 => (0.212, 0.087),
            _ => (0.2126, 0.0722),
        }
    }
}

/// How the samples stand for light (H.273's TransferCharacteristics).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Transfer {
    /// BT.709, BT.601, BT.2020's and sRGB's curves: shown as they are.
    #[default]
    Sdr,
    /// SMPTE ST 2084 (HDR10): tone mapped.
    Pq,
    /// ARIB STD-B67 hybrid log-gamma: shown as SDR, as it is made to be.
    Hlg,
}

impl Transfer {
    /// From H.273's TransferCharacteristics: 16 PQ, 18 HLG, everything else SDR.
    pub fn from_h273(code: u64) -> Transfer {
        match code {
            16 => Transfer::Pq,
            18 => Transfer::Hlg,
            _ => Transfer::Sdr,
        }
    }
}

/// Where a subsampled chroma sample sits against luma: on the first luma sample of its pair
/// (co-sited) or half way between the two, across and down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Siting {
    pub half_x: bool,
    pub half_y: bool,
}

impl Siting {
    /// On luma (0, 0): VP9's default (spec 7.2.2), AV1's CSP_COLOCATED, BT.2020's.
    pub const COSITED: Siting = Siting { half_x: false, half_y: false };
    /// Co-sited across, half way down: MPEG-2's and H.264's default for 4:2:0, AV1's CSP_VERTICAL.
    pub const MPEG2: Siting = Siting { half_x: false, half_y: true };
    /// In the middle of its luma samples: JPEG's and MPEG-1's.
    pub const CENTRE: Siting = Siting { half_x: true, half_y: true };

    /// From Matroska's ChromaSitingHorz and ChromaSitingVert (0 unspecified, 1 co-sited (left or
    /// top), 2 half): None when neither says.
    pub fn from_matroska(horz: u64, vert: u64) -> Option<Siting> {
        if horz == 0 && vert == 0 {
            return None;
        }
        Some(Siting { half_x: horz == 2, half_y: vert == 2 })
    }
}

/// A decoded picture as three planes of samples (in the low bits of each `u16`), whatever
/// decoded it.
#[derive(Debug, Clone, Copy)]
pub struct Planes<'a> {
    /// The luma plane's size in samples.
    pub w: usize,
    pub h: usize,
    /// The size it is meant to be shown at (for `fit`); the picture itself is `w` x `h`.
    pub display_w: usize,
    pub display_h: usize,
    /// Bits a sample: 8, 10 or 12 (anything from 1 to 16 is drawn).
    pub depth: u8,
    /// Chroma halved across (4:2:0, 4:2:2) and down (4:2:0, 4:4:0); a halved plane has
    /// (n + 1) / 2 samples.
    pub sub_x: bool,
    pub sub_y: bool,
    pub matrix: Matrix,
    pub full_range: bool,
    pub transfer: Transfer,
    pub siting: Siting,
    /// For PQ: the brightest the film was made for, in nits (0: 1000).
    pub peak_nits: u32,
    /// Y (or G), U (Cb, or B), V (Cr, or R).
    pub y: &'a [u16],
    pub u: &'a [u16],
    pub v: &'a [u16],
    /// Samples from one row to the next: of Y, and of U and V.
    pub y_stride: usize,
    pub c_stride: usize,
}

impl<'a> From<&'a crate::vp9::Frame> for Planes<'a> {
    fn from(f: &'a crate::vp9::Frame) -> Planes<'a> {
        let (cw, _) = f.plane_size(1);
        Planes {
            w: f.width as usize,
            h: f.height as usize,
            display_w: f.display_width as usize,
            display_h: f.display_height as usize,
            depth: f.bit_depth,
            sub_x: f.subsampling_x,
            sub_y: f.subsampling_y,
            matrix: Matrix::from_vp9(f.color_space),
            full_range: f.full_range,
            // VP9 does not carry the transfer; the container does (Matroska's Colour)
            transfer: Transfer::Sdr,
            siting: Siting::COSITED,
            peak_nits: 0,
            y: &f.planes[0],
            u: &f.planes[1],
            v: &f.planes[2],
            y_stride: f.width as usize,
            c_stride: cw,
        }
    }
}

impl Planes<'_> {
    /// What the container says of the colour (Matroska's Colour; VP9's own stream does not
    /// carry the transfer or the siting): the transfer (PQ, HLG), the film's brightest, the
    /// siting, and the matrix and range where the file says them. `display`: the shape to show
    /// the picture in (non-square pixels).
    pub fn with_colour(mut self, c: &crate::demux::Colour, display: Option<(u32, u32)>) -> Self {
        if let Some(t) = c.transfer {
            self.transfer = Transfer::from_h273(t);
        }
        if let Some(m) = c.matrix.map(Matrix::from_h273).filter(|m| *m != Matrix::Unknown) {
            self.matrix = m;
        }
        if let Some(r) = c.range {
            self.full_range = r == 2;
        }
        if let Some(s) = c.siting.and_then(|(h, v)| Siting::from_matroska(h, v)) {
            self.siting = s;
        }
        // the mastering display's brightest, else the film's brightest pixel
        let nits = c.max_nits.map(|n| n.round() as u32).or(c.max_cll.map(|n| n.min(10_000) as u32)).unwrap_or(0);
        self.peak_nits = nits.min(10_000);
        if let Some((w, h)) = display {
            // the same picture, shown in another shape: as wide as the shape says for its height
            self.display_w = ((self.display_h as u64 * w as u64) / h.max(1) as u64).clamp(1, 1 << 16) as usize;
        }
        self
    }

    /// The size of the U and V planes.
    pub fn chroma_size(&self) -> (usize, usize) {
        (if self.sub_x { self.w.div_ceil(2) } else { self.w }, if self.sub_y { self.h.div_ceil(2) } else { self.h })
    }

    /// Whether the sizes, depth and strides fit the planes given.
    pub fn is_valid(&self) -> bool {
        fn fits(len: usize, w: usize, h: usize, stride: usize) -> bool {
            stride >= w && (h - 1).checked_mul(stride).and_then(|n| n.checked_add(w)).is_some_and(|n| n <= len)
        }
        let (cw, ch) = self.chroma_size();
        self.w > 0
            && self.h > 0
            && (1..=16).contains(&self.depth)
            && fits(self.y.len(), self.w, self.h, self.y_stride)
            && fits(self.u.len(), cw, ch, self.c_stride)
            && fits(self.v.len(), cw, ch, self.c_stride)
    }

    /// The matrix used: an unknown one by the size ([`hd`]).
    pub fn matrix_used(&self) -> Matrix {
        match self.matrix {
            Matrix::Unknown if hd(self.w, self.h) => Matrix::Bt709,
            Matrix::Unknown => Matrix::Bt601,
            m => m,
        }
    }
}

/// Whether a film that does not say its matrix is BT.709: larger than television was before HD (720 x 576). By the width too: a film
/// cut to its wide shape (1280 x 536) is as HD as one of 1280 x 720.
pub fn hd(w: usize, h: usize) -> bool {
    w >= 1280 || h > 576
}

impl Planes<'_> {
    /// Whether the screen's own circuits can show it as NV12: 8 bits, 4:2:0, the narrow range, no HDR, whole pairs, and of the matrix
    /// its size says ([`hd`]), for a buffer cannot say another.
    pub fn is_plain(&self) -> bool {
        let of_its_size = self.matrix_used() == if hd(self.w, self.h) { Matrix::Bt709 } else { Matrix::Bt601 };
        let whole = self.w >= 16 && self.h >= 16 && self.w.is_multiple_of(2) && self.h.is_multiple_of(2);
        self.is_valid() && self.depth == 8 && self.sub_x && self.sub_y && !self.full_range && self.transfer == Transfer::Sdr && whole && of_its_size
    }

    /// As NV12, `w` bytes a row, the colours straight after the brightness; [`Planes::is_plain`] is asked first. `out` too short: false.
    pub fn nv12(&self, out: &mut [u8]) -> bool {
        let n = self.w * self.h;
        if !self.is_plain() || out.len() < n + n / 2 {
            return false;
        }
        let (light, colours) = out.split_at_mut(n);
        for (o, r) in light.chunks_exact_mut(self.w).zip(self.y.chunks(self.y_stride)) {
            for (d, s) in o.iter_mut().zip(r) {
                *d = *s as u8;
            }
        }
        for ((o, u), v) in colours.chunks_exact_mut(self.w).take(self.h / 2).zip(self.u.chunks(self.c_stride)).zip(self.v.chunks(self.c_stride)) {
            for ((d, u), v) in o.as_chunks_mut::<2>().0.iter_mut().zip(u).zip(v) {
                *d = [*u as u8, *v as u8];
            }
        }
        true
    }
}

/// An NV12 picture ([`Planes::nv12`]'s) drawn by the processor, as [`draw`] does. False: not as many bytes as its size says.
pub fn draw_nv12(bytes: &[u8], size: (usize, usize), out: &mut [u32], out_w: usize, out_h: usize, threads: usize) -> bool {
    with_nv12(bytes, size, |src| draw(src, out, out_w, out_h, out_w, threads))
}

/// The same as the bytes R, G, B, A ([`draw_rgba`]).
pub fn draw_nv12_rgba(bytes: &[u8], size: (usize, usize), out: &mut [u8], out_w: usize, out_h: usize, threads: usize) -> bool {
    with_nv12(bytes, size, |src| draw_rgba(src, out, out_w, out_h, out_w, threads))
}

fn with_nv12(bytes: &[u8], (w, h): (usize, usize), then: impl FnOnce(&Planes)) -> bool {
    let n = w * h;
    if n == 0 || !w.is_multiple_of(2) || !h.is_multiple_of(2) || bytes.len() < n + n / 2 {
        return false;
    }
    let y: Vec<u16> = bytes[..n].iter().map(|b| u16::from(*b)).collect();
    let (u, v): (Vec<u16>, Vec<u16>) = bytes[n..n + n / 2].as_chunks::<2>().0.iter().map(|c| (u16::from(c[0]), u16::from(c[1]))).unzip();
    let src = Planes {
        w,
        h,
        display_w: w,
        display_h: h,
        depth: 8,
        sub_x: true,
        sub_y: true,
        matrix: Matrix::Unknown,
        full_range: false,
        transfer: Transfer::Sdr,
        siting: Siting::default(),
        peak_nits: 0,
        y: &y,
        u: &u,
        v: &v,
        y_stride: w,
        c_stride: w / 2,
    };
    then(&src);
    true
}

/// Where a picture of `src_w` x `src_h` (its display size) goes in a box of `box_w` x `box_h`:
/// as large as fits with its shape kept, centred (bars above and below, or at the sides).
/// A picture smaller than the box is enlarged. Returns (x, y, w, h); w and h are at least 1 when
/// the box is not empty; a source of no size fills the box.
pub fn fit(src_w: usize, src_h: usize, box_w: usize, box_h: usize) -> (usize, usize, usize, usize) {
    if box_w == 0 || box_h == 0 {
        return (0, 0, 0, 0);
    }
    if src_w == 0 || src_h == 0 {
        return (0, 0, box_w, box_h);
    }
    // a shape is kept by its ratio: sides past 2^32 are brought down so the products fit
    let (mut sw, mut sh) = (src_w as u128, src_h as u128);
    while sw > u32::MAX as u128 || sh > u32::MAX as u128 {
        (sw, sh) = ((sw >> 1).max(1), (sh >> 1).max(1));
    }
    let (bw, bh) = (box_w as u128, box_h as u128);
    // the width the box's height gives, rounded; if it is wider than the box, the width rules
    let (w, h) = if sw * bh <= bw * sh {
        (((sw * bh * 2) / sh).div_ceil(2).clamp(1, bw), bh)
    } else {
        (bw, ((sh * bw * 2) / sw).div_ceil(2).clamp(1, bh))
    };
    let (w, h) = (w as usize, h as usize);
    ((box_w - w) / 2, (box_h - h) / 2, w, h)
}

/// Draws `src` scaled to `out_w` x `out_h` into `out` (row `y` at `y * out_stride`), as opaque
/// `0xFFRRGGBB`, on up to `threads` threads. Rows that do not fit in `out` are left out; a
/// `src` whose planes do not fit its sizes is drawn black.
pub fn draw(src: &Planes, out: &mut [u32], out_w: usize, out_h: usize, out_stride: usize, threads: usize) {
    draw_pixels(src, out, out_w, out_h, out_stride, threads);
}

/// The same pixels as [`draw`]'s, as the bytes R, G, B, A (255) one pixel after another: row `y` begins at byte
/// `y * out_stride * 4` (`out_stride` counts pixels, as in `draw`).
pub fn draw_rgba(src: &Planes, out: &mut [u8], out_w: usize, out_h: usize, out_stride: usize, threads: usize) {
    draw_pixels(src, out.as_chunks_mut::<4>().0, out_w, out_h, out_stride, threads);
}

fn draw_pixels<P: Pixel>(src: &Planes, out: &mut [P], out_w: usize, out_h: usize, out_stride: usize, threads: usize) {
    if out_w == 0 || out_h == 0 || out_stride < out_w || out.len() < out_w {
        return;
    }
    let rows = ((out.len() - out_w) / out_stride + 1).min(out_h);
    let out = &mut out[..(rows - 1) * out_stride + out_w];
    if !src.is_valid() {
        for row in out.chunks_mut(out_stride) {
            let n = row.len().min(out_w);
            row[..n].fill(P::rgb(0, 0, 0));
        }
        return;
    }
    let job = Job::new(src, out_w, out_h);
    // a thread is worth starting (some 0.1 ms on a small machine) for about 64 thousand pixels of HDR, or half a
    // million of the rest
    let worth = if job.lin.is_some() { 1 << 16 } else { 1 << 19 };
    let threads = threads.clamp(1, 64).min(rows).min((out_w * rows) / worth + 1);
    if threads <= 1 {
        job.rows(0, rows, out, out_stride);
        return;
    }
    let band = rows.div_ceil(threads);
    // a band whose thread could not be started is drawn here afterwards
    let mut failed = Vec::new();
    std::thread::scope(|s| {
        let mut rest = &mut *out;
        let mut r0 = 0;
        while r0 < rows {
            let r1 = (r0 + band).min(rows);
            let take = if r1 == rows { rest.len() } else { (r1 - r0) * out_stride };
            let (mine, more) = std::mem::take(&mut rest).split_at_mut(take);
            rest = more;
            let job = &job;
            if r1 == rows {
                // the last band on this thread
                job.rows(r0, r1, mine, out_stride);
            } else if std::thread::Builder::new().spawn_scoped(s, move || job.rows(r0, r1, mine, out_stride)).is_err() {
                failed.push((r0, r1));
            }
            r0 = r1;
        }
    });
    for (r0, r1) in failed {
        let end = if r1 == rows { out.len() } else { r1 * out_stride };
        job.rows(r0, r1, &mut out[r0 * out_stride..end], out_stride);
    }
}

/// How one axis of a plane is read for each output place.
enum Axis {
    /// The same size, sample for sample.
    Copy,
    /// Two samples: `i0[o]` and `i1[o]`, the second weighted `w1[o]` of `ONE`.
    /// `pairs`: the same in groups of four outputs, for the vector instructions (across only).
    Linear { i0: Vec<u32>, i1: Vec<u32>, w1: Vec<u16>, pairs: Option<simd::Pairs> },
    /// Many: output `o` takes samples `idx[at[o]..at[o + 1]]` with weights `w` (summing to `ONE`).
    Area { at: Vec<u32>, idx: Vec<u32>, w: Vec<u16> },
}

impl Axis {
    /// The axis of a plane of `n` samples standing for `luma_n` luma samples (halved when
    /// `sub`, its samples half a luma sample on when `half`), drawn to `out_n` places.
    fn new(luma_n: usize, n: usize, out_n: usize, sub: bool, half: bool) -> Axis {
        if !sub && luma_n == out_n {
            return Axis::Copy;
        }
        let f = if sub { 2.0 } else { 1.0 };
        let off = if sub && half { 0.5 } else { 0.0 };
        let scale = luma_n as f64 / out_n as f64;
        let r = scale / f;
        let last = (n - 1) as f64;
        // where output place o falls in the plane's samples
        let at = |o: usize| ((o as f64 + 0.5) * scale - 0.5 - off) / f;
        if r <= 2.0 {
            let (mut i0, mut i1, mut w1) = (Vec::with_capacity(out_n), Vec::with_capacity(out_n), Vec::with_capacity(out_n));
            for o in 0..out_n {
                let p = at(o).clamp(0.0, last);
                let mut i = p.floor() as usize;
                let mut w = ((p - i as f64) * ONE as f64).round() as u32;
                if w >= ONE {
                    i += 1;
                    w = 0;
                }
                let i = i.min(n - 1);
                i0.push(i as u32);
                i1.push((i + 1).min(n - 1) as u32);
                w1.push(w as u16);
            }
            // a row is scaled from its samples and the last one again
            let pairs = simd::Pairs::new(&i0, &w1, n + 1);
            return Axis::Linear { i0, i1, w1, pairs };
        }
        let (mut at_v, mut idx, mut wv) = (Vec::with_capacity(out_n + 1), Vec::new(), Vec::new());
        for o in 0..out_n {
            at_v.push(idx.len() as u32);
            let p = at(o);
            let lo = (p - r / 2.0).max(-0.5);
            let hi = (p + r / 2.0).min(last + 0.5);
            if hi <= lo {
                idx.push(p.round().clamp(0.0, last) as u32);
                wv.push(ONE as u16);
                continue;
            }
            let len = hi - lo;
            let first = (lo + 0.5).floor().max(0.0) as usize;
            let mut before = 0u32;
            let mut k = first;
            while k < n && (k as f64 - 0.5) < hi {
                let end = (k as f64 + 0.5).min(hi);
                // the weights are differences of the rounded running sum: they add up to ONE
                let upto = (((end - lo) / len) * ONE as f64).round().clamp(0.0, ONE as f64) as u32;
                if upto > before {
                    idx.push(k as u32);
                    wv.push((upto - before) as u16);
                    before = upto;
                }
                k += 1;
            }
            if before < ONE {
                // what rounding left (only when hi ran past the last sample's edge)
                match wv.last_mut() {
                    Some(w) if idx.len() > at_v[o] as usize => *w += (ONE - before) as u16,
                    _ => {
                        idx.push(first.min(n - 1) as u32);
                        wv.push((ONE - before) as u16);
                    }
                }
            }
        }
        at_v.push(idx.len() as u32);
        Axis::Area { at: at_v, idx, w: wv }
    }
}

/// What an axis is made from: `Axis::new`'s arguments, and whether the CPU's vector instructions are used.
type AxisKey = (usize, usize, usize, bool, bool, bool);

/// The axes of the last pictures, kept: a film's pictures all have the same.
fn axis(luma_n: usize, n: usize, out_n: usize, sub: bool, half: bool) -> Arc<Axis> {
    static CACHE: Mutex<Vec<(AxisKey, Arc<Axis>)>> = Mutex::new(Vec::new());
    let key = (luma_n, n, out_n, sub, half, simd::cpu().avx2);
    let find = |c: &[(AxisKey, Arc<Axis>)]| c.iter().find(|(k, _)| *k == key).map(|(_, a)| a.clone());
    if let Some(a) = find(&CACHE.lock().unwrap_or_else(|p| p.into_inner())) {
        return a;
    }
    let a = Arc::new(Axis::new(luma_n, n, out_n, sub, half));
    let mut c = CACHE.lock().unwrap_or_else(|p| p.into_inner());
    // two pictures' axes (a film and its small one, or a window as it is resized); the oldest goes
    if c.len() >= 8 {
        c.remove(0);
    }
    c.push((key, a.clone()));
    a
}

/// One plane's way from its samples to the output's: its samples and both axes.
struct Plane<'a> {
    data: &'a [u16],
    stride: usize,
    w: usize,
    x: Arc<Axis>,
    y: Arc<Axis>,
    /// Grown down: its rows are scaled across first, each once, and the output's rows blended
    /// from two of them (fewer rows to scale across than output rows).
    across_first: bool,
}

/// A thread's rows in the making for one plane.
struct Work {
    acc: Vec<u32>,
    /// One row of the plane as 14-bit values, and its last sample again (so a pair at the edge
    /// reads in bounds).
    mid: Vec<u16>,
    /// Across-first: two of the plane's rows scaled across, and which rows they are.
    rows: [(usize, Vec<u16>); 2],
}

/// The largest code of the HDR path: 12 bits (PQ's own mastering depth, without bands; 4096
/// entries a table keep the three tables in 40 KB, near the processor).
const LIN_MAX: usize = 4095;

/// The tables of the HDR / wide-gamut path, kept between frames.
struct Lin {
    /// 12-bit code to linear light (for PQ, nits; else 0-1).
    eotf: Vec<f32>,
    /// For PQ: the tone ratio by the largest code (with 1/203 in it).
    ratio: Option<Vec<f32>>,
    /// The primaries' change (BT.2020 to BT.709), if any.
    gamut: Option<[[f32; 3]; 3]>,
    /// The square root of linear 0-1 in 4096 steps (fine in the dark, where the eye is) to the
    /// 8-bit value with 4 more bits (sRGB's curve).
    oetf: Vec<u16>,
}

type LinKey = (Transfer, bool, u32);

fn lin_tables(key: LinKey) -> Arc<Lin> {
    static CACHE: Mutex<Vec<(LinKey, Arc<Lin>)>> = Mutex::new(Vec::new());
    let mut cache = match CACHE.lock() {
        Ok(c) => c,
        Err(p) => p.into_inner(),
    };
    if let Some((_, l)) = cache.iter().find(|(k, _)| *k == key) {
        return l.clone();
    }
    let l = Arc::new(Lin::new(key));
    // a few kinds at most; the oldest goes
    if cache.len() >= 4 {
        cache.remove(0);
    }
    cache.push((key, l.clone()));
    l
}

// SMPTE ST 2084's constants
const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;
/// BT.2408's HDR reference white, shown as the screen's white.
const SDR_WHITE_NITS: f64 = 203.0;

/// ST 2084's EOTF: a code 0-1 to nits.
fn pq_to_nits(e: f64) -> f64 {
    let ep = e.clamp(0.0, 1.0).powf(1.0 / PQ_M2);
    10000.0 * ((ep - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * ep)).powf(1.0 / PQ_M1)
}

/// ST 2084's inverse EOTF: nits to a code 0-1.
fn nits_to_pq(l: f64) -> f64 {
    let y = (l / 10000.0).clamp(0.0, 1.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

/// BT.2390's EETF (its section 5.4, black level 0): a PQ code of a picture made up to
/// `src_peak` nits to one up to `dst_peak`, untouched below the knee.
fn eetf(e: f64, src_peak: f64, dst_peak: f64) -> f64 {
    let (sp, dp) = (nits_to_pq(src_peak), nits_to_pq(dst_peak));
    if sp <= dp {
        return e.min(dp);
    }
    let e1 = (e / sp).clamp(0.0, 1.0);
    let max_lum = dp / sp;
    let ks = (1.5 * max_lum - 0.5).max(0.0);
    let e2 = if e1 < ks {
        e1
    } else {
        let t = (e1 - ks) / (1.0 - ks);
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * ks + (t3 - 2.0 * t2 + t) * (1.0 - ks) + (-2.0 * t3 + 3.0 * t2) * max_lum
    };
    e2 * sp
}

/// sRGB's decoding curve (IEC 61966-2-1).
fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB's encoding curve.
fn linear_to_srgb(l: f64) -> f64 {
    if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

type M3 = [[f64; 3]; 3];

fn mul3(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// The inverse by cofactors: with the indices taken cyclically, the cofactor of (j, i) needs
/// no sign.
fn inv3(m: &M3) -> M3 {
    let d = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            let (j1, j2, i1, i2) = ((j + 1) % 3, (j + 2) % 3, (i + 1) % 3, (i + 2) % 3);
            (m[j1][i1] * m[j2][i2] - m[j1][i2] * m[j2][i1]) / d
        })
    })
}

/// Linear RGB to CIE XYZ for primaries (x, y) of R, G, B and the white D65 (SMPTE RP 177).
fn rgb_to_xyz(p: [(f64, f64); 3]) -> M3 {
    let (wx, wy) = (0.3127, 0.3290);
    let col = |(x, y): (f64, f64)| [x / y, 1.0, (1.0 - x - y) / y];
    let (r, g, b) = (col(p[0]), col(p[1]), col(p[2]));
    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let w = [wx / wy, 1.0, (1.0 - wx - wy) / wy];
    let mi = inv3(&m);
    let s: [f64; 3] = std::array::from_fn(|i| (0..3).map(|k| mi[i][k] * w[k]).sum());
    m.map(|row| std::array::from_fn(|j| row[j] * s[j]))
}

/// BT.2020's linear RGB to BT.709's.
fn bt2020_to_bt709() -> M3 {
    let p709 = rgb_to_xyz([(0.640, 0.330), (0.300, 0.600), (0.150, 0.060)]);
    let p2020 = rgb_to_xyz([(0.708, 0.292), (0.170, 0.797), (0.131, 0.046)]);
    mul3(&inv3(&p709), &p2020)
}

impl Lin {
    fn new((transfer, wide, peak): LinKey) -> Lin {
        let code = |i: usize| i as f64 / LIN_MAX as f64;
        let pq = transfer == Transfer::Pq;
        let eotf = (0..=LIN_MAX).map(|i| if pq { pq_to_nits(code(i)) } else { srgb_to_linear(code(i)) } as f32).collect();
        let ratio = pq.then(|| {
            let peak = if peak == 0 { 1000.0 } else { (peak as f64).clamp(SDR_WHITE_NITS, 10000.0) };
            (0..=LIN_MAX)
                .map(|i| {
                    let l = pq_to_nits(code(i));
                    let t = pq_to_nits(eetf(code(i), peak, SDR_WHITE_NITS));
                    (if l > 1e-9 { t / l } else { 1.0 } / SDR_WHITE_NITS) as f32
                })
                .collect()
        });
        let gamut = wide.then(|| {
            let m = bt2020_to_bt709();
            m.map(|r| r.map(|v| v as f32))
        });
        let oetf = (0..=LIN_MAX).map(|i| (linear_to_srgb(code(i) * code(i)) * 255.0 * 16.0).round() as u16).collect();
        Lin { eotf, ratio, gamut, oetf }
    }
}

/// Everything needed to draw rows: the planes, their axes and the colour conversion.
struct Job<'a> {
    planes: [Plane<'a>; 3],
    depth: u32,
    /// Fixed-point matrix from the three planes' 14-bit values: (m · v + c) >> 14 gives the 8-bit
    /// value times 16 (SDR) or the 12-bit code (linear path).
    m: [[i32; 3]; 3],
    c: [i32; 3],
    lin: Option<Arc<Lin>>,
    out_w: usize,
}

impl<'a> Job<'a> {
    fn new(src: &Planes<'a>, out_w: usize, out_h: usize) -> Job<'a> {
        let matrix = src.matrix_used();
        let (cw, ch) = src.chroma_size();
        let lx = axis(src.w, src.w, out_w, false, false);
        let ly = axis(src.h, src.h, out_h, false, false);
        let (cx, cy) = if src.sub_x || src.sub_y {
            (
                if src.sub_x { axis(src.w, cw, out_w, true, src.siting.half_x) } else { lx.clone() },
                if src.sub_y { axis(src.h, ch, out_h, true, src.siting.half_y) } else { ly.clone() },
            )
        } else {
            (lx.clone(), ly.clone())
        };
        let wide = matrix == Matrix::Bt2020;
        let linear = src.transfer == Transfer::Pq || wide;
        let lin = linear.then(|| lin_tables((src.transfer, wide, if src.transfer == Transfer::Pq { src.peak_nits } else { 0 })));
        let (m, c) = coefficients(matrix, src.full_range, src.depth as u32, if linear { LIN_MAX as f64 } else { 255.0 * 16.0 });
        let grown = |axis: &Axis, n: usize| matches!(axis, Axis::Linear { .. }) && n < out_h;
        let (lf, cf) = (grown(&ly, src.h), grown(&cy, ch));
        Job {
            planes: [
                Plane { data: src.y, stride: src.y_stride, w: src.w, x: lx, y: ly, across_first: lf },
                Plane { data: src.u, stride: src.c_stride, w: cw, x: cx.clone(), y: cy.clone(), across_first: cf },
                Plane { data: src.v, stride: src.c_stride, w: cw, x: cx, y: cy, across_first: cf },
            ],
            depth: src.depth as u32,
            m,
            c,
            lin,
            out_w,
        }
    }

    /// Output rows `r0..r1` into `out` (row r0 first).
    fn rows<P: Pixel>(&self, r0: usize, r1: usize, out: &mut [P], stride: usize) {
        let ow = self.out_w;
        let mut work = self.planes.each_ref().map(|p| Work {
            acc: vec![0; if p.across_first { 0 } else { p.w }],
            mid: vec![0; p.w + 1],
            rows: [(usize::MAX, vec![0; if p.across_first { ow } else { 0 }]), (usize::MAX, vec![0; if p.across_first { ow } else { 0 }])],
        });
        let mut res = [vec![0u16; ow], vec![0u16; ow], vec![0u16; ow]];
        for oy in r0..r1 {
            for ((p, r), wk) in self.planes.iter().zip(res.iter_mut()).zip(work.iter_mut()) {
                self.plane_row(p, oy, wk, r);
            }
            let start = (oy - r0) * stride;
            let row = &mut out[start..start + ow];
            match &self.lin {
                None => self.combine(oy, &res, row),
                Some(l) => self.combine_linear(l, oy, &res, row),
            }
        }
    }

    /// Output row `oy` of a plane, as 14-bit values at the output's width.
    fn plane_row(&self, p: &Plane, oy: usize, wk: &mut Work, res: &mut [u16]) {
        let (Axis::Linear { i0, i1, w1, .. }, true) = (&*p.y, p.across_first) else {
            vertical(p, oy, self.depth, &mut wk.acc, &mut wk.mid);
            return horizontal(&p.x, &wk.mid, res);
        };
        let (a, b, w) = (i0[oy] as usize, i1[oy] as usize, w1[oy] as u32);
        let sa = self.across(p, a, usize::MAX, wk);
        if w == 0 {
            return res.copy_from_slice(&wk.rows[sa].1);
        }
        let sb = self.across(p, b, a, wk);
        let (ra, rb) = (&wk.rows[sa].1, &wk.rows[sb].1);
        simd::blend_rows(res, ra, rb, w, 14);
    }

    /// Makes sure plane row `r` is among the two rows scaled across (keeping row `keep`);
    /// returns its slot.
    fn across(&self, p: &Plane, r: usize, keep: usize, wk: &mut Work) -> usize {
        if let Some(s) = wk.rows.iter().position(|(i, _)| *i == r) {
            return s;
        }
        let s = if wk.rows[0].0 == keep { 1 } else { 0 };
        let w = p.w;
        one_row(&p.data[r * p.stride..r * p.stride + w], self.depth, &mut wk.mid[..w]);
        wk.mid[w] = wk.mid[w - 1];
        horizontal(&p.x, &wk.mid, &mut wk.rows[s].1);
        wk.rows[s].0 = r;
        s
    }

    fn combine<P: Pixel>(&self, oy: usize, [ys, us, vs]: &[Vec<u16>; 3], row: &mut [P]) {
        let m = &self.m;
        let n = row.len();
        let (ys, us, vs) = (&ys[..n], &us[..n], &vs[..n]);
        // the dither of each of four columns folded into the constants: (v + c + d << 14) >> 18
        let d = BAYER[oy & 3];
        let cd: [[i32; 3]; 4] = std::array::from_fn(|j| self.c.map(|c| c + (d[j] << 14)));
        let px = |y: u16, u: u16, v: u16, c: &[i32; 3]| -> P {
            let (y, u, v) = (y as i32, u as i32, v as i32);
            let ch = |k: usize| ((m[k][0] * y + m[k][1] * u + m[k][2] * v + c[k]) >> 18).clamp(0, 255) as u32;
            P::rgb(ch(0), ch(1), ch(2))
        };
        let done = simd::matrix_row(row, [ys, us, vs], m, &cd);
        for (((o, y), u), v) in row[done..].as_chunks_mut::<4>().0.iter_mut().zip(ys[done..].as_chunks::<4>().0).zip(us[done..].as_chunks::<4>().0).zip(vs[done..].as_chunks::<4>().0) {
            for j in 0..4 {
                o[j] = px(y[j], u[j], v[j], &cd[j]);
            }
        }
        for x in n / 4 * 4..n {
            row[x] = px(ys[x], us[x], vs[x], &cd[x & 3]);
        }
    }

    fn combine_linear<P: Pixel>(&self, l: &Lin, oy: usize, res: &[Vec<u16>; 3], row: &mut [P]) {
        match (l.ratio.is_some(), l.gamut.is_some()) {
            (true, true) => self.linear_row::<true, true, P>(l, oy, res, row),
            (true, false) => self.linear_row::<true, false, P>(l, oy, res, row),
            (false, true) => self.linear_row::<false, true, P>(l, oy, res, row),
            (false, false) => self.linear_row::<false, false, P>(l, oy, res, row),
        }
    }

    /// The HDR / wide-gamut path for one row: 14-bit codes, linear light (tone mapped when
    /// TONE), BT.709's primaries (when GAMUT), sRGB's curve, the dither.
    fn linear_row<const TONE: bool, const GAMUT: bool, P: Pixel>(&self, l: &Lin, oy: usize, [ys, us, vs]: &[Vec<u16>; 3], row: &mut [P]) {
        let d = BAYER[oy & 3];
        let (m, c) = (&self.m, &self.c);
        let eotf = &l.eotf[..=LIN_MAX];
        let oetf = &l.oetf[..=LIN_MAX];
        let ratio: &[f32] = l.ratio.as_deref().unwrap_or(&[]);
        let gm = l.gamut.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        for (x, (((o, &y), &u), &v)) in row.iter_mut().zip(ys).zip(us).zip(vs).enumerate() {
            let (y, u, v) = (y as i32, u as i32, v as i32);
            let code = |k: usize| ((m[k][0] * y + m[k][1] * u + m[k][2] * v + c[k]) >> 14).clamp(0, LIN_MAX as i32) as usize;
            let (ir, ig, ib) = (code(0), code(1), code(2));
            let (mut r, mut g, mut b) = (eotf[ir], eotf[ig], eotf[ib]);
            if TONE {
                let k = ratio[ir.max(ig).max(ib)];
                (r, g, b) = (r * k, g * k, b * k);
            }
            if GAMUT {
                (r, g, b) = (gm[0][0] * r + gm[0][1] * g + gm[0][2] * b, gm[1][0] * r + gm[1][1] * g + gm[1][2] * b, gm[2][0] * r + gm[2][1] * g + gm[2][2] * b);
            }
            let dd = d[x & 3];
            // in 0..=4095 for anything (a NaN gives 0)
            let ch = |v: f32| ((oetf[(v.clamp(0.0, 1.0).sqrt() * LIN_MAX as f32 + 0.5) as usize & LIN_MAX] as i32 + dd) >> 4).min(255) as u32;
            *o = P::rgb(ch(r), ch(g), ch(b));
        }
    }
}

/// The 4x4 ordered dither (Bayer), in sixteenths of an 8-bit step.
const BAYER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// The fixed-point matrix from 14-bit plane values to `scale` times R, G, B (0-1), times 2^14,
/// with the range's offsets and a half for rounding in the constant.
fn coefficients(matrix: Matrix, full: bool, depth: u32, scale: f64) -> ([[i32; 3]; 3], [i32; 3]) {
    let one = ONE as f64;
    let n = (1u64 << depth) as f64;
    let q = (1u64 << depth.saturating_sub(8)) as f64;
    // a 14-bit value v stands for the sample v * 2^depth / 2^14
    let sample = n / one;
    // (gain, offset) from a 14-bit value to Y (0-1) and to C (-0.5-0.5)
    let (ya, yb, ca, cb) = if full {
        let top = (n - 1.0).max(1.0);
        (sample / top, 0.0, sample / top, -(n / 2.0).floor() / top)
    } else {
        (sample / (219.0 * q), -16.0 / 219.0, sample / (224.0 * q), -128.0 / 224.0)
    };
    // rows R, G, B; columns the planes Y, U, V
    let (a, off): (M3, [f64; 3]) = if matrix == Matrix::Rgb {
        // planes G, B, R
        ([[0.0, 0.0, ya], [ya, 0.0, 0.0], [0.0, ya, 0.0]], [yb; 3])
    } else {
        let (kr, kb) = matrix.kr_kb();
        let kg = 1.0 - kr - kb;
        let rv = 2.0 * (1.0 - kr);
        let bu = 2.0 * (1.0 - kb);
        let gu = -bu * kb / kg;
        let gv = -rv * kr / kg;
        let m = [[ya, 0.0, rv * ca], [ya, gu * ca, gv * ca], [ya, bu * ca, 0.0]];
        let off = [yb + rv * cb, yb + (gu + gv) * cb, yb + bu * cb];
        (m, off)
    };
    let k = scale * one;
    let m = a.map(|r| r.map(|v| (v * k).round() as i32));
    let c = off.map(|v| (v * k + one / 2.0).round() as i32);
    (m, c)
}

/// The plane's row for output row `oy`, its samples as 14-bit values, into `mid` (its last
/// sample twice).
fn vertical(p: &Plane, oy: usize, depth: u32, acc: &mut [u32], mid: &mut [u16]) {
    let n = p.w;
    vertical_row(p, oy, depth, acc, &mut mid[..n]);
    mid[n] = mid[n - 1];
}

fn vertical_row(p: &Plane, oy: usize, depth: u32, acc: &mut [u32], mid: &mut [u16]) {
    let row = |r: usize| &p.data[r * p.stride..r * p.stride + p.w];
    let rnd = 1u32 << (depth - 1);
    match &*p.y {
        Axis::Copy => one_row(row(oy), depth, mid),
        Axis::Linear { i0, i1, w1, .. } => {
            let w = w1[oy] as u32;
            if w == 0 {
                one_row(row(i0[oy] as usize), depth, mid);
            } else if depth <= 14 {
                simd::blend_rows(mid, row(i0[oy] as usize), row(i1[oy] as usize), w, depth);
            } else {
                let w0 = ONE - w;
                for ((m, &a), &b) in mid.iter_mut().zip(row(i0[oy] as usize)).zip(row(i1[oy] as usize)) {
                    *m = ((w0 * a as u32 + w * b as u32 + rnd) >> depth).min(MAX14) as u16;
                }
            }
        }
        Axis::Area { at, idx, w } => {
            let (s, e) = (at[oy] as usize, at[oy + 1] as usize);
            if e - s == 1 {
                return one_row(row(idx[s] as usize), depth, mid);
            }
            acc.fill(0);
            for t in s..e {
                let wt = w[t] as u32;
                for (a, &v) in acc.iter_mut().zip(row(idx[t] as usize)) {
                    *a += wt * v as u32;
                }
            }
            for (m, &a) in mid.iter_mut().zip(acc.iter()) {
                *m = ((a + rnd) >> depth).min(MAX14) as u16;
            }
        }
    }
}

fn one_row(src: &[u16], depth: u32, mid: &mut [u16]) {
    for (m, &v) in mid.iter_mut().zip(src) {
        *m = (((v as u32) << 14) >> depth).min(MAX14) as u16;
    }
}

/// A row of 14-bit values (its last one twice) to the output's width.
fn horizontal(axis: &Axis, mid: &[u16], out: &mut [u16]) {
    match axis {
        Axis::Copy => out.copy_from_slice(&mid[..out.len()]),
        Axis::Linear { i0, w1, pairs, .. } => {
            let done = pairs.as_ref().map_or(0, |p| p.scale(mid, out));
            // the second sample is always the next one: at the edge its weight is 0 and the
            // next is the last sample again
            for ((o, &a), &w) in out.iter_mut().zip(i0).zip(w1).skip(done) {
                let a = a as usize;
                let pair = &mid[a..a + 2];
                let w = w as u32;
                *o = (((ONE - w) * pair[0] as u32 + w * pair[1] as u32 + ONE / 2) >> 14) as u16;
            }
        }
        Axis::Area { at, idx, w } => {
            for (x, o) in out.iter_mut().enumerate() {
                let (s, e) = (at[x] as usize, at[x + 1] as usize);
                let mut sum = ONE / 2;
                for t in s..e {
                    sum += w[t] as u32 * mid[idx[t] as usize] as u32;
                }
                *o = (sum >> 14) as u16;
            }
        }
    }
}

#[cfg(test)]
mod tests;
