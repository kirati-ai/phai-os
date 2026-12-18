//! TrueType hinting: the font's own instructions run on its glyphs at a size (Apple's TrueType Reference
//! Manual, chapters 2 and 6, and Microsoft's OpenType "TrueType instruction set"), in the way the text of
//! today's screens has it: ClearType's backward compatibility ("Backward compatibility of TrueType
//! instructions with Microsoft ClearType"), where a glyph's points move only up and down, never across,
//! and stop moving once both directions have been interpolated (IUP). That is what FreeType's v40
//! interpreter does for light hinting (what Servo asks on Linux) and what DirectWrite's natural modes do.
//!
//! The arithmetic is 26.6 pixels and 2.14 vectors, rounded as the platform's (half away from zero in
//! products, the projections' and moves' own roundings), so a glyph's points land where FreeType's do.
//!
//! Everything a font says is distrusted: stack, storage, CVT, functions, twilight points and call depth
//! have limits (maxp's, never past fixed caps), every program has a budget of instructions (a loop that
//! never ends is stopped), a point, contour or CVT entry past its table is a no-op, and a program that
//! fails leaves the points where it got them (the glyph is still drawn).

use crate::{u16be, Cmd, Font, GlyphShape};

/// 1 in 2.14.
const ONE14: i32 = 0x4000;
/// Calls nested at most.
const MAX_CALLS: usize = 64;
/// Instructions one program may run (a loop that never ends is stopped there).
const BUDGET: u64 = 2_000_000;
/// Stack, storage, CVT, functions and twilight points at most, whatever maxp says.
const MAX_STACK: usize = 8192;
const MAX_STORAGE: usize = 65536;
const MAX_FUNCS: usize = 65536;
const MAX_TWILIGHT: usize = 65536;

/// `a * b / c` by magnitudes, rounded (0 for a zero divisor).
fn mul_div(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return 0;
    }
    let neg = (a < 0) ^ (b < 0) ^ (c < 0);
    let (a, b, c) = (a.unsigned_abs() as u128, b.unsigned_abs() as u128, c.unsigned_abs() as u128);
    let r = ((a * b + c / 2) / c).min(i64::MAX as u128) as i64;
    if neg { -r } else { r }
}

/// `a * b / c` by magnitudes, cut toward zero (0 for a zero divisor).
fn mul_div_down(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return 0;
    }
    let neg = (a < 0) ^ (b < 0) ^ (c < 0);
    let (a, b, c) = (a.unsigned_abs() as u128, b.unsigned_abs() as u128, c.unsigned_abs() as u128);
    let r = (a * b / c).min(i64::MAX as u128) as i64;
    if neg { -r } else { r }
}

/// `a * b` in 16.16, rounded.
fn mul_fix(a: i64, b: i64) -> i64 {
    let ab = a.wrapping_mul(b);
    (ab + 0x8000 - (ab < 0) as i64) >> 16
}

/// `a * b` with `b` in 2.14, rounded.
fn mul14(a: i32, b: i32) -> i32 {
    let ab = a as i64 * b as i64;
    ((ab + 0x2000 - (ab < 0) as i64) >> 14) as i32
}

/// The dot product of (ax, ay) and the 2.14 vector (bx, by), rounded.
fn dot14(ax: i32, ay: i32, bx: i32, by: i32) -> i32 {
    let t = ax as i64 * bx as i64 + ay as i64 * by as i64;
    ((t + 0x2000 - (t < 0) as i64) >> 14) as i32
}

/// (x, y) made a 2.14 unit vector; (0, 0) stays. In whole numbers, so every platform's projections agree
/// to the bit: the vector is shifted until its rough length (the longer side plus half the shorter, never
/// short of the true length) lies between 2/3 and 4/3 of 2^16, then a factor 1 + b/2^16 is grown from
/// 2 - that length until the vector times it reaches 2^16 long (its squared length past 2^32), and the
/// result, 16.16 of a unit, is cut to 2.14 toward zero.
fn normalize(x: i32, y: i32) -> (i32, i32) {
    let (sx, sy) = (if x < 0 { -1i64 } else { 1 }, if y < 0 { -1i64 } else { 1 });
    let (mut ax, mut ay) = ((x as i64).abs(), (y as i64).abs());
    if ax == 0 || ay == 0 {
        // along an axis: exactly a unit (or nothing)
        return ((if ax > 0 { sx * 0x4000 } else { 0 }) as i32, (if ay > 0 { sy * 0x4000 } else { 0 }) as i32);
    }
    let rough = |ax: i64, ay: i64| if ax > ay { ax + (ay >> 1) } else { ay + (ax >> 1) };
    let mut len = rough(ax, ay);
    let lz = (len as u32).leading_zeros();
    let shift = lz as i32 - 15 - (len as u64 >= (0xAAAA_AAAAu64 >> lz)) as i32;
    if shift > 0 {
        ax <<= shift;
        ay <<= shift;
        len = rough(ax, ay);
    } else {
        ax >>= -shift;
        ay >>= -shift;
        len >>= -shift;
    }
    let mut b = 0x10000 - len;
    let (mut u, mut v);
    loop {
        u = ax + ((ax * b) >> 16);
        v = ay + ((ay * b) >> 16);
        // how far the squared length is short of 2^32, scaled down; positive grows the factor
        let short = (1i64 << 32) - (u * u + v * v);
        let mut z = short / 0x200;
        z = z * ((0x10000 + b) >> 8) / 0x10000;
        b += z;
        if z <= 0 {
            break;
        }
    }
    ((u * sx / 4) as i32, (v * sy / 4) as i32)
}

/// How distances are rounded (`RTG`, `RTHG`, `RTDG`, `RDTG`, `RUTG`, `ROFF`, `SROUND`, `S45ROUND`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Round {
    Grid,
    HalfGrid,
    DoubleGrid,
    DownToGrid,
    UpToGrid,
    Off,
    Super { period: i32, phase: i32, threshold: i32 },
    Super45 { period: i32, phase: i32, threshold: i32 },
}

fn round(r: Round, d: i32) -> i32 {
    let d = d as i64;
    let v = match r {
        Round::Off => d,
        Round::Grid => {
            if d >= 0 { ((d + 32) & !63).max(0) } else { (-((-d + 32) & !63)).min(0) }
        }
        Round::HalfGrid => {
            if d >= 0 { (d & !63) + 32 } else { -(((-d) & !63) + 32) }
        }
        Round::DoubleGrid => {
            if d >= 0 { ((d + 16) & !31).max(0) } else { (-((-d + 16) & !31)).min(0) }
        }
        Round::DownToGrid => {
            if d >= 0 { d & !63 } else { -((-d) & !63) }
        }
        Round::UpToGrid => {
            if d >= 0 { (d + 63) & !63 } else { -((-d + 63) & !63) }
        }
        Round::Super { period, phase, threshold } => {
            let (p, ph, t) = (period as i64, phase as i64, threshold as i64);
            if p <= 0 {
                return d as i32;
            }
            if d >= 0 {
                let v = ((d - ph + t) & -p) + ph;
                if v < 0 { ph } else { v }
            } else {
                let v = -((t - ph - d) & -p) - ph;
                if v > 0 { -ph } else { v }
            }
        }
        Round::Super45 { period, phase, threshold } => {
            let (p, ph, t) = (period as i64, phase as i64, threshold as i64);
            if p <= 0 {
                return d as i32;
            }
            if d >= 0 {
                let v = (d - ph + t).div_euclid(p) * p + ph;
                if v < 0 { ph } else { v }
            } else {
                let v = -((t - ph - d).div_euclid(p) * p) - ph;
                if v > 0 { -ph } else { v }
            }
        }
    };
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// SROUND's and S45ROUND's state from its selector byte, `grid` 1 (64) or √2/2 (45).
fn super_round(sel: i32, grid: i32, diag: bool) -> Round {
    let period = match sel & 0xC0 {
        0x00 => grid / 2,
        0x80 => grid * 2,
        _ => grid,
    };
    let phase = match sel & 0x30 {
        0x00 => 0,
        0x10 => period / 4,
        0x20 => period / 2,
        _ => period * 3 / 4,
    };
    let threshold = if sel & 0x0F == 0 { period - 1 } else { ((sel & 0x0F) - 4) * period / 8 };
    if diag { Round::Super45 { period, phase, threshold } } else { Round::Super { period, phase, threshold } }
}

/// The graphics state.
#[derive(Clone, Copy, Debug)]
struct Gs {
    pv: (i32, i32),
    fv: (i32, i32),
    dv: (i32, i32),
    rp: [usize; 3],
    zp: [usize; 3],
    round: Round,
    loop_: i32,
    min_dist: i32,
    cvt_cutin: i32,
    sw_cutin: i32,
    sw_value: i32,
    delta_base: i32,
    delta_shift: i32,
    auto_flip: bool,
    instruct_control: i32,
}

impl Default for Gs {
    fn default() -> Gs {
        Gs {
            pv: (ONE14, 0),
            fv: (ONE14, 0),
            dv: (ONE14, 0),
            rp: [0; 3],
            zp: [1; 3],
            round: Round::Grid,
            loop_: 1,
            min_dist: 64,
            cvt_cutin: 68,
            sw_cutin: 0,
            sw_value: 0,
            delta_base: 9,
            delta_shift: 3,
            auto_flip: true,
            instruct_control: 0,
        }
    }
}

/// Touched in x, touched in y, on the curve.
const TOUCH_X: u8 = 1;
const TOUCH_Y: u8 = 2;
const ON: u8 = 4;

/// A zone: the twilight zone (0) or the glyph's points (1).
#[derive(Clone, Default, Debug)]
struct Zone {
    /// Original positions in font units (the glyph zone of a simple glyph; scaled positions elsewhere).
    orus: Vec<(i32, i32)>,
    /// Original positions, 26.6.
    org: Vec<(i32, i32)>,
    /// Current positions, 26.6.
    cur: Vec<(i32, i32)>,
    flags: Vec<u8>,
    /// Each contour's last point.
    ends: Vec<usize>,
    /// The glyph's phantom points as its metrics take them: hinted when points may move across,
    /// else as scaled (the glyph zone only).
    phantom: [(i32, i32); 4],
}

impl Zone {
    fn sized(n: usize) -> Zone {
        Zone { orus: vec![(0, 0); n], org: vec![(0, 0); n], cur: vec![(0, 0); n], flags: vec![0; n], ends: vec![], phantom: [(0, 0); 4] }
    }
    fn len(&self) -> usize {
        self.cur.len()
    }
}

/// A function or instruction definition: in which program (0 fpgm, 1 prep, 2 the glyph's) and where.
#[derive(Clone, Copy, Debug)]
struct Def {
    prog: u8,
    start: usize,
    end: usize,
}

/// Why a program stopped early.
#[derive(Debug)]
struct Stop;

type R<T> = Result<T, Stop>;

/// A font's hinting at one size: its functions (fpgm), its CVT and storage as `prep` left them and the
/// graphics state glyphs start from. Made once a size; each glyph then runs on a copy.
pub struct Hinter {
    /// The font it was made for (`Font::id`: an instance of a variable font is another).
    font_id: u64,
    /// What `gasp` asks at this size.
    gasp: Option<u16>,
    /// Pixels an em, whole (MPPEM).
    ppem: i32,
    /// The size hinted for, 26.6.
    size26: i32,
    /// Font units to 26.6, in 16.16.
    scale: i32,
    /// The size in 26.6 (MPS).
    point_size: i32,
    cvt: Vec<i32>,
    storage: Vec<i32>,
    funcs: Vec<Option<Def>>,
    idefs: Vec<(u8, Def)>,
    gs: Gs,
    twilight: Zone,
    max_stack: usize,
    /// Set when a glyph's program ran out of instructions: the font's other glyphs at this size are
    /// drawn unhinted, so a font that loops for ever costs one glyph's budget, not one per glyph.
    stalled: std::sync::atomic::AtomicBool,
    /// False when the font has no instructions, its programs failed, or `prep` turned hinting off.
    on: bool,
    backward: bool,
}

/// One run of a program: what it changes.
struct Exec<'a> {
    h: &'a Hinter,
    font: &'a Font,
    progs: [&'a [u8]; 3],
    stack: Vec<i32>,
    gs: Gs,
    zones: [Zone; 2],
    cvt: Vec<i32>,
    storage: Vec<i32>,
    funcs: Vec<Option<Def>>,
    idefs: Vec<(u8, Def)>,
    /// The program that started the run (0 fpgm, 1 prep, 2 a glyph).
    range: u8,
    composite: bool,
    backward: bool,
    iup_x: bool,
    iup_y: bool,
    /// Font units to 26.6 for the glyph zone's `orus` (1.0 for a composite's, whose `orus` are pixels).
    scale: i32,
    budget: u64,
}

impl Hinter {
    /// `font` hinted at `size` pixels an em: its `fpgm` and `prep` run. A font with no instructions,
    /// or whose programs fail, gives a hinter that leaves glyphs as their outlines (scaled).
    pub fn new(font: &Font, size: f32) -> Hinter {
        let upem = font.units_per_em.max(16) as i64;
        let size26 = if size.is_finite() { (size as f64 * 64.0).clamp(64.0, 65535.0 * 64.0) as i64 } else { 64 };
        let head_flags = font.table(b"head").map_or(0, |h| u16be(h, 16));
        // a font whose instructions want whole pixels an em (head flags bit 3) is scaled at the whole size
        let size26 = if head_flags & 8 != 0 { (size26 + 32) & !63 } else { size26 };
        let scale = mul_div(size26, 0x10000, upem);
        let ppem = ((mul_fix(scale, upem) + 32) >> 6).max(1);
        let scale = scale as i32;
        let maxp = font.table(b"maxp").unwrap_or(&[]);
        let m = |o: usize| if maxp.len() >= o + 2 { u16be(maxp, o) as usize } else { 0 };
        let twilight = Zone::sized(m(16).min(MAX_TWILIGHT));
        let cvt_units: Vec<i32> = font.table(b"cvt ").map_or(vec![], |c| c.chunks_exact(2).map(|b| i16::from_be_bytes([b[0], b[1]]) as i32).collect());
        let cvt = crate::gvar::cvt_deltas(font, &cvt_units).into_iter().map(|v| mul_fix(v as i64, (scale >> 6) as i64) as i32).collect();
        let gasp = font.table(b"gasp").and_then(|t| {
            let n = u16be(t, 2) as usize;
            (0..n).take_while(|i| t.len() >= 8 + i * 4).map(|i| (u16be(t, 4 + i * 4), u16be(t, 6 + i * 4))).find(|&(max, _)| ppem <= max as i64).map(|(_, b)| b)
        });
        let mut h = Hinter {
            font_id: font.id,
            gasp,
            ppem: ppem as i32,
            size26: size26 as i32,
            scale,
            point_size: (ppem * 64) as i32,
            cvt,
            storage: vec![0; m(18).min(MAX_STORAGE)],
            funcs: vec![None; m(20).min(MAX_FUNCS)],
            idefs: vec![],
            gs: Gs::default(),
            twilight,
            max_stack: (m(24) + 32).min(MAX_STACK),
            stalled: std::sync::atomic::AtomicBool::new(false),
            on: font.table(b"glyf").is_some() && (font.table(b"fpgm").is_some() || font.table(b"prep").is_some()),
            backward: true,
        };
        if !h.on {
            return h;
        }
        // fpgm, then prep with the CVT scaled, each from the default state
        for range in [0u8, 1] {
            let prog = if range == 0 { font.table(b"fpgm") } else { font.table(b"prep") }.unwrap_or(&[]);
            let mut e = Exec::new(&h, font, range, prog, Zone::default(), false);
            e.zones[0] = h.twilight.clone();
            let ok = e.run(range, 0, prog.len()).is_ok();
            let (funcs, idefs, cvt, storage, gs, tw) = (e.funcs, e.idefs, e.cvt, e.storage, e.gs, std::mem::take(&mut e.zones[0]));
            h.funcs = funcs;
            h.idefs = idefs;
            if range == 1 {
                h.cvt = cvt;
                h.storage = storage;
                h.twilight = tw;
                // prep may not change these for the glyphs (the platform's rule)
                h.gs = Gs { pv: (ONE14, 0), fv: (ONE14, 0), dv: (ONE14, 0), round: Round::Grid, zp: [1; 3], rp: [0; 3], loop_: 1, ..gs };
            } else {
                h.storage = storage;
            }
            if !ok {
                h.on = false;
                return h;
            }
        }
        if h.gs.instruct_control & 1 != 0 {
            h.on = false;
        }
        h.backward = h.gs.instruct_control & 4 == 0;
        if h.gs.instruct_control & 2 != 0 {
            let ic = h.gs.instruct_control;
            h.gs = Gs { instruct_control: ic, ..Gs::default() };
        }
        h
    }

    /// Whether glyphs are hinted (the font has instructions that ran).
    pub fn is_hinting(&self) -> bool {
        self.on
    }

    /// Pixels an em the font's instructions see (MPPEM).
    pub fn ppem(&self) -> i32 {
        self.ppem
    }

    /// The size the outlines are hinted for, pixels an em (the size asked, or the whole size for a
    /// font that wants whole pixels an em).
    pub fn size(&self) -> f32 {
        self.size26 as f32 / 64.0
    }

    /// What the font's `gasp` table asks at this size (OpenType "gasp": bit 0 grid-fit, 1 grey, 2
    /// ClearType grid-fit, 3 ClearType symmetric smoothing); None without a `gasp` table or past its
    /// last range. A caller that honours it (as DirectWrite) draws unhinted where bits 0 and 2 are clear.
    pub fn gasp(&self) -> Option<u16> {
        self.gasp
    }

    /// Glyph `g` of `font` hinted, in pixels (y up, the pen at 0). `font` is the one the hinter was
    /// made for (the same `Font`, at the same instance); another gives its outline scaled, unhinted.
    pub fn outline(&self, font: &Font, g: u16) -> Vec<Cmd> {
        let mut out = Vec::new();
        if font.id != self.font_id {
            let k = self.size() / font.units_per_em.max(1) as f32;
            return font.outline(g).into_iter().map(|c| match c {
                Cmd::Move(x, y) => Cmd::Move(x * k, y * k),
                Cmd::Line(x, y) => Cmd::Line(x * k, y * k),
                Cmd::Quad(a, b, x, y) => Cmd::Quad(a * k, b * k, x * k, y * k),
                Cmd::Close => Cmd::Close,
            }).collect();
        }
        let z = self.load(font, g, 0);
        let n = z.cur.len().saturating_sub(4);
        // the origin is the left phantom point (as hinted)
        let left = z.phantom[0].0;
        let mut start = 0;
        for &e in &z.ends {
            if e < start || e >= n {
                break;
            }
            let pts: Vec<(f32, f32, bool)> = (start..=e).map(|i| (z.cur[i].0.wrapping_sub(left) as f32 / 64.0, z.cur[i].1 as f32 / 64.0, z.flags[i] & ON != 0)).collect();
            crate::contour(&pts, &mut out);
            start = e + 1;
        }
        out
    }

    /// Glyph `g` loaded at this size: its points in 26.6 (the four phantom points last), hinted.
    fn load(&self, font: &Font, g: u16, depth: u32) -> Zone {
        let scale = self.scale as i64;
        let s = |v: i32| mul_fix(v as i64, scale) as i32;
        match font.glyph_shape(g) {
            GlyphShape::Empty => {
                let mut z = Zone::sized(4);
                z.cur = vec![(0, 0); 4];
                z
            }
            GlyphShape::Simple(sg) => {
                let mut z = Zone::default();
                z.orus = sg.pts.iter().copied().chain(sg.phantom).collect();
                z.cur = match &sg.fine {
                    // at a variable font's instance: the points with their deltas to 1/64 of a unit,
                    // scaled and rounded to 1/64 of a pixel; the phantom points with whole-unit deltas
                    // when HVAR gives the advances (as the platform's rasterizers)
                    Some(fine) => {
                        let hvar = font.table(b"HVAR").is_some();
                        let n = fine.len().saturating_sub(4);
                        let f = |v: i32| ((mul_fix(v as i64, scale) + 32) >> 6) as i32;
                        fine.iter().enumerate().map(|(i, &(x, y))| if hvar && i >= n { (f(z.orus[i].0 << 6), f(z.orus[i].1 << 6)) } else { (f(x), f(y)) }).collect()
                    }
                    None => z.orus.iter().map(|&(x, y)| (s(x), s(y))).collect(),
                };
                z.org = z.cur.clone();
                z.flags = sg.on.iter().map(|&o| if o { ON } else { 0 }).chain([0; 4]).collect();
                z.ends = sg.ends;
                let n = z.cur.len().saturating_sub(4);
                z.phantom.copy_from_slice(&z.cur[n..]);
                if self.on && !sg.ins.is_empty() {
                    self.hint(font, &mut z, sg.ins, false, self.scale);
                }
                z
            }
            GlyphShape::Composite(c) => {
                let mut z = Zone::default();
                let mut my_metrics = None;
                for p in &c.parts {
                    if depth >= 8 {
                        break;
                    }
                    let mut child = self.load(font, p.glyph, depth + 1);
                    let n = child.cur.len().saturating_sub(4);
                    if p.flags & 0x200 != 0 {
                        // USE_MY_METRICS: the part's advance and origin are the glyph's
                        my_metrics = Some(child.phantom);
                    }
                    child.cur.truncate(n);
                    child.flags.truncate(n);
                    if p.matrix != [65536, 0, 0, 65536] {
                        let m = p.matrix.map(|v| v as i64);
                        for q in child.cur.iter_mut() {
                            let (x, y) = (q.0 as i64, q.1 as i64);
                            *q = ((mul_fix(x, m[0]) + mul_fix(y, m[2])) as i32, (mul_fix(x, m[1]) + mul_fix(y, m[3])) as i32);
                        }
                    }
                    let base = z.cur.len();
                    let (dx, dy) = if p.flags & 2 != 0 {
                        let (x, mut y) = (s(p.args.0), s(p.args.1));
                        if p.flags & 4 != 0 && self.on {
                            // ROUND_XY_TO_GRID (only when the font's instructions run: a size whose prep
                            // turns hinting off is drawn as its outline): only up and down; across, smooth text places parts finer
                            // than a pixel
                            y = (y + 32) & !63;
                        }
                        (x, y)
                    } else {
                        // the parent's point less the component's
                        let (k, l) = (p.args.0 as usize, p.args.1 as usize);
                        match (z.cur.get(k), child.cur.get(l)) {
                            (Some(a), Some(b)) => (a.0 - b.0, a.1 - b.1),
                            _ => (0, 0),
                        }
                    };
                    for q in child.cur.iter_mut() {
                        *q = (q.0.wrapping_add(dx), q.1.wrapping_add(dy));
                    }
                    z.cur.extend(child.cur);
                    z.flags.extend(child.flags);
                    z.ends.extend(child.ends.iter().map(|e| e + base));
                }
                z.phantom = my_metrics.unwrap_or(c.phantom.map(|(x, y)| (s(x), s(y))));
                z.cur.extend(z.phantom);
                z.flags.extend([0; 4]);
                z.flags.iter_mut().for_each(|f| *f &= ON);
                z.org = z.cur.clone();
                z.orus = z.cur.clone();
                if self.on && !c.ins.is_empty() {
                    self.hint(font, &mut z, c.ins, true, 0x10000);
                }
                z
            }
        }
    }

    /// Runs a glyph's instructions on its zone.
    fn hint(&self, font: &Font, z: &mut Zone, ins: &[u8], composite: bool, scale: i32) {
        let n = z.cur.len();
        if n < 4 || self.stalled.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        // the phantom points to whole pixels
        for c in &mut z.cur[n - 4..] {
            *c = ((c.0 + 32) & !63, (c.1 + 32) & !63);
        }
        let mut e = Exec::new(self, font, 2, ins, std::mem::take(z), composite);
        e.scale = scale;
        let _ = e.run(2, 0, ins.len());
        if e.budget == 0 {
            self.stalled.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let backward = e.backward;
        *z = std::mem::take(&mut e.zones[1]);
        if !backward {
            // where points move across, the hinted phantom points are the metrics
            z.phantom.copy_from_slice(&z.cur[n - 4..]);
        }
    }
}

impl<'a> Exec<'a> {
    fn new(h: &'a Hinter, font: &'a Font, range: u8, prog: &'a [u8], glyph: Zone, composite: bool) -> Exec<'a> {
        let fpgm = font.table(b"fpgm").unwrap_or(&[]);
        let prep = font.table(b"prep").unwrap_or(&[]);
        let progs = [fpgm, prep, if range == 2 { prog } else { &[] }];
        Exec {
            h,
            font,
            progs,
            stack: Vec::with_capacity(h.max_stack.min(1024)),
            gs: if range == 2 { h.gs } else { Gs::default() },
            zones: [h.twilight.clone(), glyph],
            cvt: h.cvt.clone(),
            storage: h.storage.clone(),
            funcs: if range == 2 { vec![] } else { h.funcs.clone() },
            idefs: if range == 2 { vec![] } else { h.idefs.clone() },
            range,
            composite,
            backward: if range == 2 { h.backward } else { true },
            iup_x: false,
            iup_y: false,
            scale: h.scale,
            budget: BUDGET,
        }
    }

    fn func(&self, n: i32) -> Option<Def> {
        let funcs = if self.range == 2 { &self.h.funcs } else { &self.funcs };
        funcs.get(usize::try_from(n).ok()?).copied().flatten()
    }

    fn idef(&self, op: u8) -> Option<Def> {
        let idefs = if self.range == 2 { &self.h.idefs } else { &self.idefs };
        idefs.iter().rev().find(|d| d.0 == op).map(|d| d.1)
    }

    fn pop(&mut self) -> R<i32> {
        self.stack.pop().ok_or(Stop)
    }

    fn push(&mut self, v: i32) -> R<()> {
        if self.stack.len() >= self.h.max_stack {
            return Err(Stop);
        }
        self.stack.push(v);
        Ok(())
    }

    fn zone(&self, i: usize) -> &Zone {
        &self.zones[self.gs.zp[i].min(1)]
    }

    fn project(&self, a: (i32, i32), b: (i32, i32)) -> i32 {
        dot14(a.0.wrapping_sub(b.0), a.1.wrapping_sub(b.1), self.gs.pv.0, self.gs.pv.1)
    }

    fn dual(&self, a: (i32, i32), b: (i32, i32)) -> i32 {
        dot14(a.0.wrapping_sub(b.0), a.1.wrapping_sub(b.1), self.gs.dv.0, self.gs.dv.1)
    }

    /// The freedom vector's share of the projection, 2.14 (a share under 1/16 taken as 1).
    fn f_dot_p(&self) -> i32 {
        let (fv, pv) = (self.gs.fv, self.gs.pv);
        let d = if fv == (ONE14, 0) {
            pv.0
        } else if fv == (0, ONE14) {
            pv.1
        } else {
            ((pv.0 as i64 * fv.0 as i64 + pv.1 as i64 * fv.1 as i64) >> 14) as i32
        };
        if d.abs() < 0x400 { ONE14 } else { d }
    }

    /// Point `p` of zone `zi` moved `d` along the freedom vector (as measured on the projection
    /// vector), touched; across never while backward compatible, up and down not after both IUPs.
    fn move_point(&mut self, zi: usize, p: usize, d: i32) {
        let (fv, fdp) = (self.gs.fv, self.f_dot_p());
        let frozen = self.backward && self.iup_x && self.iup_y;
        let backward = self.backward;
        let z = &mut self.zones[zi];
        if p >= z.len() {
            return;
        }
        // a slanted freedom vector measured across (a horizontal projection) moves the point even while
        // backward compatible, as the platform's rasterizers do (fonts such as Comic Sans count on it)
        let slanted_across = fv.0 != 0 && fv.1 != 0 && self.gs.pv.1 == 0;
        if fv.0 != 0 {
            if !backward || slanted_across {
                z.cur[p].0 = z.cur[p].0.wrapping_add(mul_div(d as i64, fv.0 as i64, fdp as i64) as i32);
            }
            z.flags[p] |= TOUCH_X;
        }
        if fv.1 != 0 {
            if !frozen || slanted_across {
                z.cur[p].1 = z.cur[p].1.wrapping_add(mul_div(d as i64, fv.1 as i64, fdp as i64) as i32);
            }
            z.flags[p] |= TOUCH_Y;
        }
    }

    /// The original position moved `d` along the freedom vector (twilight points set up by MSIRP).
    fn move_orig(&mut self, zi: usize, p: usize, d: i32) {
        let (fv, fdp) = (self.gs.fv, self.f_dot_p());
        let z = &mut self.zones[zi];
        if p >= z.len() {
            return;
        }
        if fv.0 != 0 {
            z.org[p].0 = z.org[p].0.wrapping_add(mul_div(d as i64, fv.0 as i64, fdp as i64) as i32);
        }
        if fv.1 != 0 {
            z.org[p].1 = z.org[p].1.wrapping_add(mul_div(d as i64, fv.1 as i64, fdp as i64) as i32);
        }
    }

    /// A point of zone 2 moved by (dx, dy) along the freedom vector's axes (SHP, SHC, SHZ, SHPIX).
    fn move_zp2(&mut self, p: usize, dx: i32, dy: i32, touch: bool) {
        let fv = self.gs.fv;
        let frozen = self.backward && self.iup_x && self.iup_y;
        let backward = self.backward;
        let zi = self.gs.zp[2].min(1);
        let z = &mut self.zones[zi];
        if p >= z.len() {
            return;
        }
        if fv.0 != 0 {
            if !backward {
                z.cur[p].0 = z.cur[p].0.wrapping_add(dx);
            }
            if touch {
                z.flags[p] |= TOUCH_X;
            }
        }
        if fv.1 != 0 {
            if !frozen {
                z.cur[p].1 = z.cur[p].1.wrapping_add(dy);
            }
            if touch {
                z.flags[p] |= TOUCH_Y;
            }
        }
    }

    /// The original distance between two points along the dual projection: in font units scaled for
    /// the glyph's own points, from the original positions when a twilight point takes part.
    fn orig_dist(&self, za: usize, a: usize, zb: usize, b: usize, twilight: bool) -> i32 {
        let unscaled = self.orig_units(za, a, zb, b, twilight);
        if twilight { unscaled } else { mul_fix(unscaled as i64, self.scale as i64) as i32 }
    }

    /// The same distance, in font units for the glyph's own points (IP keeps the ratio there).
    fn orig_units(&self, za: usize, a: usize, zb: usize, b: usize, twilight: bool) -> i32 {
        let (za, zb) = (&self.zones[za], &self.zones[zb]);
        if twilight { self.dual(za.org[a], zb.org[b]) } else { self.dual(za.orus[a], zb.orus[b]) }
    }

    fn set_vector_from_line(&mut self, which: u8, perp: bool) -> R<()> {
        // p2 popped first (top), then p1; the vector runs from zp2[p2] to zp1[p1]
        let p2 = self.pop()? as usize;
        let p1 = self.pop()? as usize;
        let (z1, z2) = (self.gs.zp[1].min(1), self.gs.zp[2].min(1));
        let line = |e: &Exec, org: bool| -> (i32, i32) {
            let (a, b) = (&e.zones[z1], &e.zones[z2]);
            match (if org { a.org.get(p1) } else { a.cur.get(p1) }, if org { b.org.get(p2) } else { b.cur.get(p2) }) {
                (Some(&a), Some(&b)) => (a.0.wrapping_sub(b.0), a.1.wrapping_sub(b.1)),
                _ => (0, 0),
            }
        };
        let make = |(x, y): (i32, i32)| -> (i32, i32) {
            let (x, y, perp) = if x == 0 && y == 0 { (ONE14, 0, false) } else { (x, y, perp) };
            let (x, y) = if perp { (-y, x) } else { (x, y) };
            normalize(x, y)
        };
        match which {
            0 => {
                self.gs.pv = make(line(self, false));
                self.gs.dv = self.gs.pv;
            }
            1 => self.gs.fv = make(line(self, false)),
            _ => {
                self.gs.dv = make(line(self, true));
                self.gs.pv = make(line(self, false));
            }
        }
        Ok(())
    }

    /// The displacement of the reference point (rp2 in zp1, or rp1 in zp0) as moved along the freedom
    /// vector, and the reference: SHP, SHC, SHZ.
    fn displacement(&self, op: u8) -> Option<(i32, i32, usize, usize)> {
        let (zi, p) = if op & 1 != 0 { (self.gs.zp[0].min(1), self.gs.rp[1]) } else { (self.gs.zp[1].min(1), self.gs.rp[2]) };
        let z = &self.zones[zi];
        if p >= z.len() {
            return None;
        }
        let d = self.project(z.cur[p], z.org[p]);
        let fdp = self.f_dot_p() as i64;
        Some((mul_div(d as i64, self.gs.fv.0 as i64, fdp) as i32, mul_div(d as i64, self.gs.fv.1 as i64, fdp) as i32, zi, p))
    }

    fn iup(&mut self, x: bool) {
        if self.backward {
            if self.iup_x && self.iup_y {
                return;
            }
            if x { self.iup_x = true } else { self.iup_y = true }
        }
        let mask = if x { TOUCH_X } else { TOUCH_Y };
        let z = &mut self.zones[1];
        let n = z.len();
        let get = |v: (i32, i32)| if x { v.0 } else { v.1 };
        let mut point = 0;
        for c in 0..z.ends.len() {
            let end = z.ends[c].min(n.saturating_sub(1));
            let first = point;
            while point <= end && z.flags[point] & mask == 0 {
                point += 1;
            }
            if point <= end {
                let first_touched = point;
                let mut cur_touched = point;
                point += 1;
                while point <= end {
                    if z.flags[point] & mask != 0 {
                        interpolate(z, x, cur_touched + 1, point - 1, cur_touched, point);
                        cur_touched = point;
                    }
                    point += 1;
                }
                if cur_touched == first_touched {
                    let d = get(z.cur[cur_touched]) - get(z.org[cur_touched]);
                    if d != 0 {
                        for i in first..=end {
                            if i != cur_touched {
                                if x { z.cur[i].0 += d } else { z.cur[i].1 += d }
                            }
                        }
                    }
                } else {
                    interpolate(z, x, cur_touched + 1, end, cur_touched, first_touched);
                    if first_touched > 0 {
                        interpolate(z, x, first, first_touched - 1, cur_touched, first_touched);
                    }
                }
            }
            point = end + 1;
        }

        fn interpolate(z: &mut Zone, x: bool, p1: usize, p2: usize, r1: usize, r2: usize) {
            let n = z.len();
            if p1 > p2 || r1 >= n || r2 >= n || p2 >= n {
                return;
            }
            let get = |v: (i32, i32)| if x { v.0 } else { v.1 };
            let (mut r1, mut r2) = (r1, r2);
            if get(z.orus[r1]) > get(z.orus[r2]) {
                std::mem::swap(&mut r1, &mut r2);
            }
            let (orus1, orus2) = (get(z.orus[r1]), get(z.orus[r2]));
            let (org1, org2) = (get(z.org[r1]), get(z.org[r2]));
            let (cur1, cur2) = (get(z.cur[r1]), get(z.cur[r2]));
            let (d1, d2) = (cur1 - org1, cur2 - org2);
            let scale = if cur1 == cur2 || orus1 == orus2 { None } else { Some(mul_div(cur2 as i64 - cur1 as i64, 0x10000, orus2 as i64 - orus1 as i64)) };
            for i in p1..=p2 {
                let o = get(z.org[i]);
                let v = if o <= org1 {
                    o + d1
                } else if o >= org2 {
                    o + d2
                } else {
                    match scale {
                        None => cur1,
                        Some(s) => cur1.wrapping_add(mul_fix(get(z.orus[i]) as i64 - orus1 as i64, s) as i32),
                    }
                };
                if x { z.cur[i].0 = v } else { z.cur[i].1 = v }
            }
        }
    }

    /// The length of the instruction at `pc` (its pushed data with it).
    fn len_at(prog: &[u8], pc: usize) -> usize {
        let op = prog[pc];
        match op {
            0x40 => 2 + *prog.get(pc + 1).unwrap_or(&0) as usize,
            0x41 => 2 + 2 * *prog.get(pc + 1).unwrap_or(&0) as usize,
            0xB0..=0xB7 => 1 + (op - 0xB0 + 1) as usize,
            0xB8..=0xBF => 1 + 2 * (op - 0xB8 + 1) as usize,
            _ => 1,
        }
    }

    /// Where the IF at `pc` goes when false: after its ELSE, or at its EIF; `else_too` false skips only
    /// to the EIF (an ELSE reached while running).
    fn skip_if(prog: &[u8], mut pc: usize, end: usize, else_too: bool) -> R<usize> {
        let mut depth = 1;
        pc += Self::len_at(prog, pc);
        while pc < end {
            match prog[pc] {
                0x58 => depth += 1,
                0x1B if depth == 1 && else_too => return Ok(pc + 1),
                0x59 => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(pc + 1);
                    }
                }
                _ => {}
            }
            pc += Self::len_at(prog, pc);
        }
        Err(Stop)
    }

    /// Runs program `prog` from `start` to `end`, with its calls.
    fn run(&mut self, prog: u8, start: usize, end: usize) -> R<()> {
        // the call stack: (program, where to go back, its end, the function, times left)
        let mut calls: Vec<(u8, usize, usize, Def, i32)> = vec![];
        let (mut p, mut pc, mut end) = (prog, start, end);
        loop {
            let code = self.progs[p as usize];
            if pc >= end.min(code.len()) {
                if let Some(&(rp, rpc, rend, def, left)) = calls.last() {
                    // a function ran off its end without ENDF: as ENDF
                    let _ = (rp, rpc, rend, def, left);
                    return Err(Stop);
                }
                return Ok(());
            }
            if self.budget == 0 {
                return Err(Stop);
            }
            self.budget -= 1;
            let op = code[pc];
            let len = Self::len_at(code, pc);
            if pc + len > code.len() {
                return Err(Stop);
            }
            let mut next = pc + len;
            match op {
                // ENDF: back to the caller, or the function once more (LOOPCALL)
                0x2D => {
                    let Some(top) = calls.last_mut() else { return Err(Stop) };
                    top.4 -= 1;
                    if top.4 > 0 {
                        next = top.3.start;
                    } else {
                        let (rp, rpc, rend, _, _) = calls.pop().unwrap();
                        p = rp;
                        end = rend;
                        pc = rpc;
                        continue;
                    }
                }
                // CALL, LOOPCALL
                0x2B | 0x2A => {
                    let f = self.pop()?;
                    let count = if op == 0x2A { self.pop()? } else { 1 };
                    let Some(def) = self.func(f) else { return Err(Stop) };
                    if count > 0 {
                        if calls.len() >= MAX_CALLS {
                            return Err(Stop);
                        }
                        calls.push((p, next, end, def, count));
                        p = def.prog;
                        pc = def.start;
                        end = def.end;
                        continue;
                    }
                }
                // FDEF, IDEF: the body kept, skipped now
                0x2C | 0x89 => {
                    if self.range == 2 {
                        return Err(Stop);
                    }
                    let n = self.pop()?;
                    let mut q = next;
                    let body = q;
                    loop {
                        if q >= code.len().min(end) {
                            return Err(Stop);
                        }
                        match code[q] {
                            0x2D => break,
                            0x2C | 0x89 => return Err(Stop),
                            _ => q += Self::len_at(code, q),
                        }
                    }
                    let def = Def { prog: p, start: body, end: q + 1 };
                    if op == 0x2C {
                        let Ok(i) = usize::try_from(n) else { return Err(Stop) };
                        if i >= MAX_FUNCS {
                            return Err(Stop);
                        }
                        if i >= self.funcs.len() {
                            self.funcs.resize(i + 1, None);
                        }
                        self.funcs[i] = Some(def);
                    } else {
                        if self.idefs.len() >= 256 {
                            return Err(Stop);
                        }
                        self.idefs.push((n as u8, def));
                    }
                    next = q + 1;
                }
                // IF
                0x58 => {
                    if self.pop()? == 0 {
                        next = Self::skip_if(code, pc, end.min(code.len()), true)?;
                    }
                }
                // ELSE (reached by running the true part): to its EIF
                0x1B => next = Self::skip_if(code, pc, end.min(code.len()), false)?,
                0x59 => {}
                // JMPR, JROT, JROF
                0x1C | 0x78 | 0x79 => {
                    let jump = if op == 0x1C {
                        true
                    } else {
                        let c = self.pop()?;
                        (c != 0) == (op == 0x78)
                    };
                    let off = self.pop()?;
                    if jump {
                        if off == 0 {
                            return Err(Stop);
                        }
                        let to = pc as i64 + off as i64;
                        if to < 0 || to as usize > end.min(code.len()) {
                            return Err(Stop);
                        }
                        next = to as usize;
                    }
                }
                _ => {
                    if let Some(def) = self.op(op, code, pc)? {
                        if calls.len() >= MAX_CALLS {
                            return Err(Stop);
                        }
                        calls.push((p, next, end, def, 1));
                        p = def.prog;
                        pc = def.start;
                        end = def.end;
                        continue;
                    }
                }
            }
            pc = next;
        }
    }

    /// One instruction (all but those that change where the program goes); an instruction defined by
    /// IDEF gives its definition to call.
    fn op(&mut self, op: u8, code: &[u8], pc: usize) -> R<Option<Def>> {
        match op {
            // SVTCA, SPVTCA, SFVTCA
            0x00..=0x05 => {
                let v = if op & 1 != 0 { (ONE14, 0) } else { (0, ONE14) };
                match op >> 1 {
                    0 => {
                        self.gs.pv = v;
                        self.gs.fv = v;
                        self.gs.dv = v;
                    }
                    1 => {
                        self.gs.pv = v;
                        self.gs.dv = v;
                    }
                    _ => self.gs.fv = v,
                }
            }
            0x06 | 0x07 => self.set_vector_from_line(0, op & 1 != 0)?,
            0x08 | 0x09 => self.set_vector_from_line(1, op & 1 != 0)?,
            0x86 | 0x87 => self.set_vector_from_line(2, op & 1 != 0)?,
            // SPVFS, SFVFS
            0x0A | 0x0B => {
                let y = self.pop()? as i16 as i32;
                let x = self.pop()? as i16 as i32;
                let v = normalize(x, y);
                let v = if v == (0, 0) { if op == 0x0A { self.gs.pv } else { self.gs.fv } } else { v };
                if op == 0x0A {
                    self.gs.pv = v;
                    self.gs.dv = v;
                } else {
                    self.gs.fv = v;
                }
            }
            // GPV, GFV
            0x0C | 0x0D => {
                let v = if op == 0x0C { self.gs.pv } else { self.gs.fv };
                self.push(v.0)?;
                self.push(v.1)?;
            }
            0x0E => self.gs.fv = self.gs.pv,
            // ISECT
            0x0F => {
                let b1 = self.pop()? as usize;
                let b0 = self.pop()? as usize;
                let a1 = self.pop()? as usize;
                let a0 = self.pop()? as usize;
                let p = self.pop()? as usize;
                let (z0, z1) = (self.zone(0), self.zone(1));
                if b0.max(b1) >= z0.len() || a0.max(a1) >= z1.len() || p >= self.zone(2).len() {
                    return Ok(None);
                }
                let (pa0, pa1, pb0, pb1) = (z1.cur[a0], z1.cur[a1], z0.cur[b0], z0.cur[b1]);
                let (dbx, dby) = (pb1.0 as i64 - pb0.0 as i64, pb1.1 as i64 - pb0.1 as i64);
                let (dax, day) = (pa1.0 as i64 - pa0.0 as i64, pa1.1 as i64 - pa0.1 as i64);
                let (dx, dy) = (pb0.0 as i64 - pa0.0 as i64, pb0.1 as i64 - pa0.1 as i64);
                let disc = mul_div(dax, -dby, 64) + mul_div(day, dbx, 64);
                let dotp = mul_div(dax, dbx, 64) + mul_div(day, dby, 64);
                let at = if 19 * disc.abs() > dotp.abs() {
                    let v = mul_div(dx, -dby, 64) + mul_div(dy, dbx, 64);
                    (pa0.0.wrapping_add(mul_div(v, dax, disc) as i32), pa0.1.wrapping_add(mul_div(v, day, disc) as i32))
                } else {
                    // nearly parallel: the middle of the four points
                    (((pa0.0 as i64 + pa1.0 as i64 + pb0.0 as i64 + pb1.0 as i64) / 4) as i32, ((pa0.1 as i64 + pa1.1 as i64 + pb0.1 as i64 + pb1.1 as i64) / 4) as i32)
                };
                let zi = self.gs.zp[2].min(1);
                self.zones[zi].cur[p] = at;
                self.zones[zi].flags[p] |= TOUCH_X | TOUCH_Y;
            }
            // SRP0-2
            0x10..=0x12 => {
                let v = self.pop()?;
                self.gs.rp[(op - 0x10) as usize] = v.max(0) as usize;
            }
            // SZP0-2, SZPS
            0x13..=0x16 => {
                let v = self.pop()?;
                if !(0..=1).contains(&v) {
                    return Err(Stop);
                }
                if op == 0x16 {
                    self.gs.zp = [v as usize; 3];
                } else {
                    self.gs.zp[(op - 0x13) as usize] = v as usize;
                }
            }
            // SLOOP
            0x17 => {
                let v = self.pop()?;
                if v < 0 {
                    return Err(Stop);
                }
                self.gs.loop_ = v.min(0xFFFF);
            }
            0x18 => self.gs.round = Round::Grid,
            0x19 => self.gs.round = Round::HalfGrid,
            0x3D => self.gs.round = Round::DoubleGrid,
            0x7D => self.gs.round = Round::DownToGrid,
            0x7C => self.gs.round = Round::UpToGrid,
            0x7A => self.gs.round = Round::Off,
            0x76 => {
                let s = self.pop()?;
                self.gs.round = super_round(s, 64, false);
            }
            0x77 => {
                let s = self.pop()?;
                // √2/2 of a pixel: 0x2D41 in 2.14, to 26.6
                self.gs.round = super_round(s, 0x2D41 >> 8, true);
            }
            0x1A => self.gs.min_dist = self.pop()?,
            0x1D => self.gs.cvt_cutin = self.pop()?,
            0x1E => self.gs.sw_cutin = self.pop()?,
            0x1F => {
                let v = self.pop()?;
                self.gs.sw_value = mul_fix(v as i64, self.h.scale as i64) as i32;
            }
            // DUP, POP, CLEAR, SWAP, DEPTH, CINDEX, MINDEX, ROLL
            0x20 => {
                let v = *self.stack.last().ok_or(Stop)?;
                self.push(v)?;
            }
            0x21 => {
                self.pop()?;
            }
            0x22 => self.stack.clear(),
            0x23 => {
                let n = self.stack.len();
                if n < 2 {
                    return Err(Stop);
                }
                self.stack.swap(n - 1, n - 2);
            }
            0x24 => {
                let n = self.stack.len() as i32;
                self.push(n)?;
            }
            0x25 | 0x26 => {
                let k = self.pop()?;
                let n = self.stack.len();
                if k <= 0 || k as usize > n {
                    return Err(Stop);
                }
                let i = n - k as usize;
                if op == 0x25 {
                    let v = self.stack[i];
                    self.push(v)?;
                } else {
                    let v = self.stack.remove(i);
                    self.stack.push(v);
                }
            }
            0x8A => {
                let n = self.stack.len();
                if n < 3 {
                    return Err(Stop);
                }
                let a = self.stack.remove(n - 3);
                self.stack.push(a);
            }
            // ALIGNPTS
            0x27 => {
                let p2 = self.pop()? as usize;
                let p1 = self.pop()? as usize;
                let (z0, z1) = (self.gs.zp[0].min(1), self.gs.zp[1].min(1));
                if p1 >= self.zones[z1].len() || p2 >= self.zones[z0].len() {
                    return Ok(None);
                }
                let d = self.project(self.zones[z0].cur[p2], self.zones[z1].cur[p1]) / 2;
                self.move_point(z1, p1, d);
                self.move_point(z0, p2, -d);
            }
            // UTP
            0x29 => {
                let p = self.pop()? as usize;
                let zi = self.gs.zp[0].min(1);
                if p < self.zones[zi].len() {
                    let mut mask = 0;
                    if self.gs.fv.0 != 0 {
                        mask |= TOUCH_X;
                    }
                    if self.gs.fv.1 != 0 {
                        mask |= TOUCH_Y;
                    }
                    self.zones[zi].flags[p] &= !mask;
                }
            }
            // MDAP
            0x2E | 0x2F => {
                let p = self.pop()? as usize;
                let zi = self.gs.zp[0].min(1);
                if p >= self.zones[zi].len() {
                    return Ok(None);
                }
                let d = if op & 1 != 0 {
                    let c = self.project(self.zones[zi].cur[p], (0, 0));
                    round(self.gs.round, c).wrapping_sub(c)
                } else {
                    0
                };
                self.move_point(zi, p, d);
                self.gs.rp[0] = p;
                self.gs.rp[1] = p;
            }
            // IUP
            0x30 | 0x31 => {
                if self.zones[1].ends.is_empty() {
                    return Ok(None);
                }
                self.iup(op & 1 != 0);
            }
            // SHP
            0x32 | 0x33 => {
                let Some((dx, dy, _, _)) = self.displacement(op) else {
                    self.pop_loop()?;
                    return Ok(None);
                };
                for _ in 0..self.gs.loop_.max(1) {
                    let p = self.pop()? as usize;
                    self.move_zp2(p, dx, dy, true);
                }
                self.gs.loop_ = 1;
            }
            // SHC
            0x34 | 0x35 => {
                let c = self.pop()?;
                let Some((dx, dy, zr, rp)) = self.displacement(op) else { return Ok(None) };
                let zi = self.gs.zp[2].min(1);
                let ends = &self.zones[zi].ends;
                let Ok(c) = usize::try_from(c) else { return Ok(None) };
                if c >= ends.len() {
                    return Ok(None);
                }
                let first = if c == 0 { 0 } else { ends[c - 1] + 1 };
                let last = ends[c];
                for i in first..=last {
                    if zr != zi || rp != i {
                        self.move_zp2(i, dx, dy, true);
                    }
                }
            }
            // SHZ
            0x36 | 0x37 => {
                let z = self.pop()?;
                if !(0..=1).contains(&z) {
                    return Err(Stop);
                }
                let Some((dx, dy, zr, rp)) = self.displacement(op) else { return Ok(None) };
                let zi = self.gs.zp[2].min(1);
                // the twilight zone's points, the glyph's contours' (not the phantom points); not touched
                let limit = if zi == 0 { self.zones[0].len() } else { self.zones[1].ends.last().map_or(0, |e| e + 1) };
                for i in 0..limit {
                    if zr != zi || rp != i {
                        self.move_zp2(i, dx, dy, false);
                    }
                }
            }
            // SHPIX
            0x38 => {
                let d = self.pop()?;
                let (dx, dy) = (mul14(d, self.gs.fv.0), mul14(d, self.gs.fv.1));
                let twilight = self.gs.zp == [0, 0, 0];
                for _ in 0..self.gs.loop_.max(1) {
                    let p = self.pop()? as usize;
                    let zi = self.gs.zp[2].min(1);
                    if p >= self.zones[zi].len() {
                        continue;
                    }
                    if self.backward {
                        // up and down only where the point already moved up and down (or a composite's),
                        // before both IUPs; twilight points freely
                        let touched_y = self.zones[zi].flags[p] & TOUCH_Y != 0;
                        if twilight || (!(self.iup_x && self.iup_y) && ((self.composite && self.gs.fv.1 != 0) || touched_y)) {
                            self.move_zp2(p, 0, dy, true);
                        }
                    } else {
                        self.move_zp2(p, dx, dy, true);
                    }
                }
                self.gs.loop_ = 1;
            }
            // IP
            0x39 => {
                let twilight = self.gs.zp[0] == 0 || self.gs.zp[1] == 0 || self.gs.zp[2] == 0;
                let (z0, z1, z2) = (self.gs.zp[0].min(1), self.gs.zp[1].min(1), self.gs.zp[2].min(1));
                let (rp1, rp2) = (self.gs.rp[1], self.gs.rp[2]);
                let ok = rp1 < self.zones[z0].len() && rp2 < self.zones[z1].len();
                let (old_range, cur_range) = if ok {
                    (self.orig_units(z1, rp2, z0, rp1, twilight), self.project(self.zones[z1].cur[rp2], self.zones[z0].cur[rp1]))
                } else {
                    (0, 0)
                };
                for _ in 0..self.gs.loop_.max(1) {
                    let p = self.pop()? as usize;
                    if !ok || p >= self.zones[z2].len() {
                        continue;
                    }
                    let org = self.orig_units(z2, p, z0, rp1, twilight);
                    let cur = self.project(self.zones[z2].cur[p], self.zones[z0].cur[rp1]);
                    let new = if org == 0 {
                        0
                    } else if old_range != 0 {
                        mul_div(org as i64, cur_range as i64, old_range as i64) as i32
                    } else {
                        org
                    };
                    self.move_point(z2, p, new.wrapping_sub(cur));
                }
                self.gs.loop_ = 1;
            }
            // MSIRP
            0x3A | 0x3B => {
                let d = self.pop()?;
                let p = self.pop()? as usize;
                let (z0, z1) = (self.gs.zp[0].min(1), self.gs.zp[1].min(1));
                let rp0 = self.gs.rp[0];
                if p >= self.zones[z1].len() || rp0 >= self.zones[z0].len() {
                    return Ok(None);
                }
                if self.gs.zp[1] == 0 {
                    self.zones[z1].org[p] = self.zones[z0].org[rp0];
                    self.move_orig(z1, p, d);
                    self.zones[z1].cur[p] = self.zones[z1].org[p];
                }
                let cur = self.project(self.zones[z1].cur[p], self.zones[z0].cur[rp0]);
                self.move_point(z1, p, d.wrapping_sub(cur));
                self.gs.rp[1] = rp0;
                self.gs.rp[2] = p;
                if op & 1 != 0 {
                    self.gs.rp[0] = p;
                }
            }
            // ALIGNRP
            0x3C => {
                let (z0, z1) = (self.gs.zp[0].min(1), self.gs.zp[1].min(1));
                let rp0 = self.gs.rp[0];
                for _ in 0..self.gs.loop_.max(1) {
                    let p = self.pop()? as usize;
                    if p >= self.zones[z1].len() || rp0 >= self.zones[z0].len() {
                        continue;
                    }
                    let d = self.project(self.zones[z1].cur[p], self.zones[z0].cur[rp0]);
                    self.move_point(z1, p, d.wrapping_neg());
                }
                self.gs.loop_ = 1;
            }
            // MIAP
            0x3E | 0x3F => {
                let n = self.pop()?;
                let p = self.pop()? as usize;
                let zi = self.gs.zp[0].min(1);
                if p >= self.zones[zi].len() {
                    return Ok(None);
                }
                let mut d = usize::try_from(n).ok().and_then(|n| self.cvt.get(n)).copied().unwrap_or(0);
                if self.gs.zp[0] == 0 {
                    let o = (mul14(d, self.gs.fv.0), mul14(d, self.gs.fv.1));
                    self.zones[0].org[p] = o;
                    self.zones[0].cur[p] = o;
                }
                let org = self.project(self.zones[zi].cur[p], (0, 0));
                if op & 1 != 0 {
                    if (d as i64 - org as i64).abs() > self.gs.cvt_cutin as i64 {
                        d = org;
                    }
                    d = round(self.gs.round, d);
                }
                self.move_point(zi, p, d.wrapping_sub(org));
                self.gs.rp[0] = p;
                self.gs.rp[1] = p;
            }
            // NPUSHB, NPUSHW, PUSHB, PUSHW
            0x40 | 0x41 | 0xB0..=0xBF => {
                let (n, words, at) = match op {
                    0x40 => (code[pc + 1] as usize, false, pc + 2),
                    0x41 => (code[pc + 1] as usize, true, pc + 2),
                    0xB0..=0xB7 => ((op - 0xB0 + 1) as usize, false, pc + 1),
                    _ => ((op - 0xB8 + 1) as usize, true, pc + 1),
                };
                for i in 0..n {
                    let v = if words { i16::from_be_bytes([code[at + 2 * i], code[at + 2 * i + 1]]) as i32 } else { code[at + i] as i32 };
                    self.push(v)?;
                }
            }
            // WS, RS
            0x42 => {
                let v = self.pop()?;
                let i = self.pop()?;
                if let Some(s) = usize::try_from(i).ok().and_then(|i| self.storage.get_mut(i)) {
                    *s = v;
                }
            }
            0x43 => {
                let i = self.pop()?;
                let v = usize::try_from(i).ok().and_then(|i| self.storage.get(i)).copied().unwrap_or(0);
                self.push(v)?;
            }
            // WCVTP, WCVTF, RCVT
            0x44 | 0x70 => {
                let v = self.pop()?;
                let i = self.pop()?;
                let v = if op == 0x70 { mul_fix(v as i64, self.h.scale as i64) as i32 } else { v };
                if let Some(c) = usize::try_from(i).ok().and_then(|i| self.cvt.get_mut(i)) {
                    *c = v;
                }
            }
            0x45 => {
                let i = self.pop()?;
                let v = usize::try_from(i).ok().and_then(|i| self.cvt.get(i)).copied().unwrap_or(0);
                self.push(v)?;
            }
            // GC
            0x46 | 0x47 => {
                let p = self.pop()? as usize;
                let z = self.zone(2);
                let v = if p >= z.len() {
                    0
                } else if op == 0x46 {
                    self.project(z.cur[p], (0, 0))
                } else {
                    self.dual(z.org[p], (0, 0))
                };
                self.push(v)?;
            }
            // SCFS
            0x48 => {
                let v = self.pop()?;
                let p = self.pop()? as usize;
                let zi = self.gs.zp[2].min(1);
                if p >= self.zones[zi].len() {
                    return Ok(None);
                }
                let k = self.project(self.zones[zi].cur[p], (0, 0));
                self.move_point(zi, p, v.wrapping_sub(k));
                if self.gs.zp[2] == 0 {
                    self.zones[0].org[p] = self.zones[0].cur[p];
                }
            }
            // MD
            0x49 | 0x4A => {
                let k = self.pop()? as usize;
                let l = self.pop()? as usize;
                let (z0, z1) = (self.gs.zp[0].min(1), self.gs.zp[1].min(1));
                let d = if l >= self.zones[z0].len() || k >= self.zones[z1].len() {
                    0
                } else if op == 0x49 {
                    self.project(self.zones[z0].cur[l], self.zones[z1].cur[k])
                } else {
                    let twilight = self.gs.zp[0] == 0 || self.gs.zp[1] == 0;
                    self.orig_dist(z0, l, z1, k, twilight)
                };
                self.push(d)?;
            }
            0x4B => {
                let v = self.h.ppem;
                self.push(v)?;
            }
            0x4C => {
                let v = self.h.point_size;
                self.push(v)?;
            }
            0x4D => self.gs.auto_flip = true,
            0x4E => self.gs.auto_flip = false,
            // DEBUG, SANGW, AA, SCANCTRL, SCANTYPE: their argument dropped
            0x4F | 0x7E | 0x7F | 0x85 | 0x8D => {
                self.pop()?;
            }
            // comparisons and logic
            0x50..=0x55 | 0x5A | 0x5B => {
                let b = self.pop()?;
                let a = self.pop()?;
                let v = match op {
                    0x50 => a < b,
                    0x51 => a <= b,
                    0x52 => a > b,
                    0x53 => a >= b,
                    0x54 => a == b,
                    0x55 => a != b,
                    0x5A => a != 0 && b != 0,
                    _ => a != 0 || b != 0,
                };
                self.push(v as i32)?;
            }
            0x56 | 0x57 => {
                let v = round(self.gs.round, self.pop()?) & 127;
                self.push(if op == 0x56 { v == 64 } else { v == 0 } as i32)?;
            }
            0x5C => {
                let v = self.pop()?;
                self.push((v == 0) as i32)?;
            }
            // DELTAP1-3
            0x5D | 0x71 | 0x72 => {
                let n = self.pop()?;
                let add = match op {
                    0x5D => 0,
                    0x71 => 16,
                    _ => 32,
                };
                let zi = self.gs.zp[0].min(1);
                for _ in 0..n.max(0) {
                    let p = self.pop()? as usize;
                    let arg = self.pop()?;
                    if p >= self.zones[zi].len() {
                        continue;
                    }
                    let c = ((arg & 0xF0) >> 4) + add + self.gs.delta_base;
                    if c != self.h.ppem {
                        continue;
                    }
                    let mut b = (arg & 0xF) - 8;
                    if b >= 0 {
                        b += 1;
                    }
                    let b = b * (1 << (6 - self.gs.delta_shift.clamp(0, 6)));
                    if self.backward {
                        let touched_y = self.zones[zi].flags[p] & TOUCH_Y != 0;
                        if !(self.iup_x && self.iup_y) && ((self.composite && self.gs.fv.1 != 0) || touched_y) {
                            self.move_point(zi, p, b);
                        }
                    } else {
                        self.move_point(zi, p, b);
                    }
                }
            }
            0x5E => self.gs.delta_base = self.pop()?,
            0x5F => {
                let v = self.pop()?;
                if !(0..=6).contains(&v) {
                    return Err(Stop);
                }
                self.gs.delta_shift = v;
            }
            // arithmetic
            0x60..=0x63 | 0x8B | 0x8C => {
                let b = self.pop()?;
                let a = self.pop()?;
                let v = match op {
                    0x60 => a.wrapping_add(b),
                    0x61 => a.wrapping_sub(b),
                    0x62 => {
                        if b == 0 {
                            return Err(Stop);
                        }
                        mul_div_down(a as i64, 64, b as i64) as i32
                    }
                    0x63 => mul_div(a as i64, b as i64, 64) as i32,
                    0x8B => a.max(b),
                    _ => a.min(b),
                };
                self.push(v)?;
            }
            0x64 => {
                let v = self.pop()?;
                self.push(v.wrapping_abs())?;
            }
            0x65 => {
                let v = self.pop()?;
                self.push(v.wrapping_neg())?;
            }
            0x66 => {
                let v = self.pop()?;
                self.push(v & !63)?;
            }
            0x67 => {
                let v = self.pop()?;
                self.push(v.wrapping_add(63) & !63)?;
            }
            0x68..=0x6B => {
                let v = self.pop()?;
                self.push(round(self.gs.round, v))?;
            }
            0x6C..=0x6F => {}
            // DELTAC1-3
            0x73..=0x75 => {
                let n = self.pop()?;
                let add = (op - 0x73) as i32 * 16;
                for _ in 0..n.max(0) {
                    let i = self.pop()?;
                    let arg = self.pop()?;
                    let Some(_) = usize::try_from(i).ok().filter(|&i| i < self.cvt.len()) else { continue };
                    let c = ((arg & 0xF0) >> 4) + add + self.gs.delta_base;
                    if c != self.h.ppem {
                        continue;
                    }
                    let mut b = (arg & 0xF) - 8;
                    if b >= 0 {
                        b += 1;
                    }
                    let b = b * (1 << (6 - self.gs.delta_shift.clamp(0, 6)));
                    self.cvt[i as usize] = self.cvt[i as usize].wrapping_add(b);
                }
            }
            // FLIPPT, FLIPRGON, FLIPRGOFF
            0x80 => {
                let frozen = self.backward && self.iup_x && self.iup_y;
                let zi = self.gs.zp[0].min(1);
                for _ in 0..self.gs.loop_.max(1) {
                    let p = self.pop()? as usize;
                    if !frozen && p < self.zones[zi].len() {
                        self.zones[zi].flags[p] ^= ON;
                    }
                }
                self.gs.loop_ = 1;
            }
            0x81 | 0x82 => {
                let hi = self.pop()? as usize;
                let lo = self.pop()? as usize;
                let frozen = self.backward && self.iup_x && self.iup_y;
                let zi = self.gs.zp[0].min(1);
                if frozen || lo > hi || hi >= self.zones[zi].len() {
                    return Ok(None);
                }
                for f in &mut self.zones[zi].flags[lo..=hi] {
                    if op == 0x81 { *f |= ON } else { *f &= !ON }
                }
            }
            // GETINFO: version 40, greyscale ClearType with subpixel positions and symmetric smoothing
            0x88 => {
                let s = self.pop()?;
                let mut k = 0;
                if s & 1 != 0 {
                    k |= 40;
                }
                if s & 8 != 0 && self.font.table(b"fvar").is_some() {
                    k |= 1 << 10;
                }
                if s & 64 != 0 {
                    k |= 1 << 13;
                }
                if s & 1024 != 0 {
                    k |= 1 << 17;
                }
                if s & 2048 != 0 {
                    k |= 1 << 18;
                }
                if s & 4096 != 0 {
                    k |= 1 << 19;
                }
                self.push(k)?;
            }
            // INSTCTRL
            0x8E => {
                let sel = self.pop()?;
                let v = self.pop()?;
                if !(1..=3).contains(&sel) {
                    return Ok(None);
                }
                let bit = 1 << (sel - 1);
                if self.range == 2 && sel != 3 {
                    return Ok(None);
                }
                self.gs.instruct_control = (self.gs.instruct_control & !bit) | if v != 0 { bit } else { 0 };
                if sel == 3 {
                    self.backward = v == 0;
                }
            }
            // GETVARIATION
            0x91 => {
                let fvar = self.font.table(b"fvar").ok_or(Stop)?;
                let axes = u16be(fvar, 8) as usize;
                for i in 0..axes {
                    let v = self.font.coords.get(i).copied().unwrap_or(0) as i32;
                    self.push(v)?;
                }
            }
            0x92 => self.push(17)?,
            // MDRP
            0xC0..=0xDF => {
                let p = self.pop()? as usize;
                let (z0, z1) = (self.gs.zp[0].min(1), self.gs.zp[1].min(1));
                let rp0 = self.gs.rp[0];
                if p >= self.zones[z1].len() || rp0 >= self.zones[z0].len() {
                    // the reference points move on all the same
                    self.gs.rp[1] = rp0;
                    self.gs.rp[2] = p;
                    if op & 16 != 0 {
                        self.gs.rp[0] = p;
                    }
                    return Ok(None);
                }
                let twilight = self.gs.zp[0] == 0 || self.gs.zp[1] == 0;
                let mut org = self.orig_dist(z1, p, z0, rp0, twilight);
                if (org as i64 - self.gs.sw_value as i64).abs() < self.gs.sw_cutin as i64 {
                    org = if org >= 0 { self.gs.sw_value } else { -self.gs.sw_value };
                }
                let mut d = if op & 4 != 0 { round(self.gs.round, org) } else { org };
                if op & 8 != 0 {
                    let m = self.gs.min_dist;
                    if org >= 0 {
                        d = d.max(m);
                    } else {
                        d = d.min(m.wrapping_neg());
                    }
                }
                let cur = self.project(self.zones[z1].cur[p], self.zones[z0].cur[rp0]);
                self.move_point(z1, p, d.wrapping_sub(cur));
                self.gs.rp[1] = rp0;
                self.gs.rp[2] = p;
                if op & 16 != 0 {
                    self.gs.rp[0] = p;
                }
            }
            // MIRP
            0xE0..=0xFF => {
                let n = self.pop()?;
                let p = self.pop()? as usize;
                let (z0, z1) = (self.gs.zp[0].min(1), self.gs.zp[1].min(1));
                let rp0 = self.gs.rp[0];
                // CVT -1 reads 0
                let cvt = if n == -1 { Some(0) } else { usize::try_from(n).ok().and_then(|n| self.cvt.get(n)).copied() };
                let (Some(mut cvt), true) = (cvt, p < self.zones[z1].len() && rp0 < self.zones[z0].len()) else {
                    // the reference points move on all the same
                    self.gs.rp[1] = rp0;
                    if op & 16 != 0 {
                        self.gs.rp[0] = p;
                    }
                    self.gs.rp[2] = p;
                    return Ok(None);
                };
                if (cvt as i64 - self.gs.sw_value as i64).abs() < self.gs.sw_cutin as i64 {
                    cvt = if cvt >= 0 { self.gs.sw_value } else { -self.gs.sw_value };
                }
                if self.gs.zp[1] == 0 {
                    let o = self.zones[z0].org[rp0];
                    let at = (o.0.wrapping_add(mul14(cvt, self.gs.fv.0)), o.1.wrapping_add(mul14(cvt, self.gs.fv.1)));
                    self.zones[0].org[p] = at;
                    self.zones[0].cur[p] = at;
                }
                let org = self.dual(self.zones[z1].org[p], self.zones[z0].org[rp0]);
                let cur = self.project(self.zones[z1].cur[p], self.zones[z0].cur[rp0]);
                if self.gs.auto_flip && (org ^ cvt) < 0 {
                    cvt = cvt.wrapping_neg();
                }
                let mut d = if op & 4 != 0 {
                    if self.gs.zp[0] == self.gs.zp[1] && (cvt as i64 - org as i64).abs() > self.gs.cvt_cutin as i64 {
                        cvt = org;
                    }
                    round(self.gs.round, cvt)
                } else {
                    cvt
                };
                if op & 8 != 0 {
                    let m = self.gs.min_dist;
                    if org >= 0 {
                        d = d.max(m);
                    } else {
                        d = d.min(m.wrapping_neg());
                    }
                }
                self.move_point(z1, p, d.wrapping_sub(cur));
                self.gs.rp[1] = rp0;
                if op & 16 != 0 {
                    self.gs.rp[0] = p;
                }
                self.gs.rp[2] = p;
            }
            _ => {
                // an instruction the font defined (IDEF), else not one
                return match self.idef(op) {
                    Some(d) => Ok(Some(d)),
                    None => Err(Stop),
                };
            }
        }
        Ok(None)
    }

    /// The points of a looping instruction popped, for one that cannot act.
    fn pop_loop(&mut self) -> R<()> {
        for _ in 0..self.gs.loop_.max(1) {
            self.pop()?;
        }
        self.gs.loop_ = 1;
        Ok(())
    }
}

/// Glyph `g` hinted at `size` pixels an em (a hinter made for it; to draw many glyphs at one size,
/// keep a [`Hinter`]).
pub fn hinted_outline(font: &Font, g: u16, size: f32) -> Vec<Cmd> {
    Hinter::new(font, size).outline(font, g)
}
