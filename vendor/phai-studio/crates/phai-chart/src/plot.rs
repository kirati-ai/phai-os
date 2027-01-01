//! Charts on axes - columns, bars, lines, areas, candlesticks and scatter - with everything
//! their settings say: the axes (X, Y and Y2 on the right; set ends, steps, formats, words for
//! numbers, reversed, logarithmic, grids), each series' own look (its type among the others,
//! colour, width, dashes, smooth or in steps, marks, fill, values written, a trend), stacking,
//! lines and bands across, the legend (where it stands, values, a click hides a series), and at
//! run time the part zoomed into, the crosshair and the box with the values.

use crate::style::{format_number, Dash, Empty, ErrorBar, Marker, Style, Trend, ValueAt};
use crate::{clock, nice_step, time_marks, tip, Across, Chart, Dock, Down, Look, Rect, Rgba, Stack, Surface, Type, Zoom};

/// A value axis laid on pixels: `a` where its lowest is, `b` its highest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub lo: f64,
    pub hi: f64,
    pub log: bool,
    pub rev: bool,
    pub a: f32,
    pub b: f32,
    /// Grown in this far (1: all there): a value's place drawn this much of the way from `from`'s.
    pub grow: f32,
    pub from: f64,
}

impl Default for Scale {
    fn default() -> Scale {
        Scale { lo: 0.0, hi: 1.0, log: false, rev: false, a: 0.0, b: 1.0, grow: 1.0, from: 0.0 }
    }
}

impl Scale {
    fn t(&self, v: f64) -> f64 {
        let t = if self.log {
            let f = |x: f64| x.max(1e-300).log10();
            (f(v) - f(self.lo)) / (f(self.hi) - f(self.lo))
        } else {
            (v - self.lo) / (self.hi - self.lo)
        };
        if self.rev {
            1.0 - t
        } else {
            t
        }
    }

    /// Where `v` is, kept a little past the ends (a value past a set axis at its edge).
    pub fn px(&self, v: f64) -> f32 {
        let p = self.a + (self.b - self.a) * self.t(v).clamp(-0.02, 1.02) as f32;
        if self.grow < 1.0 {
            let base = self.a + (self.b - self.a) * self.t(self.from).clamp(0.0, 1.0) as f32;
            base + (p - base) * self.grow.max(0.0)
        } else {
            p
        }
    }

    /// The value at pixel `p`.
    pub fn value(&self, p: f32) -> f64 {
        let t = ((p - self.a) / (self.b - self.a)) as f64;
        let t = if self.rev { 1.0 - t } else { t };
        if self.log {
            let (l, h) = (self.lo.max(1e-300).log10(), self.hi.max(1e-300).log10());
            10f64.powf(l + (h - l) * t)
        } else {
            self.lo + (self.hi - self.lo) * t
        }
    }
}

/// An axis' ends, its step and where its numbers and small ticks go.
#[derive(Clone, Debug, Default)]
pub struct Ticks {
    pub lo: f64,
    pub hi: f64,
    /// 0 on a logarithmic axis: each number written for itself.
    pub step: f64,
    pub major: Vec<f64>,
    pub minor: Vec<f64>,
}

impl Ticks {
    /// The step to write `v` with.
    pub fn step_for(&self, v: f64) -> f64 {
        if self.step > 0.0 {
            self.step
        } else {
            (v.abs() / 10.0).max(1e-12)
        }
    }
}

/// An axis' ticks for values from `lo` to `hi`: as its settings say, else round steps about one
/// each `per` of `room` pixels. `wrap`: values that go round (0 to it). `zero`: columns stand on 0.
/// `view`: the part zoomed into, its ends as they are.
#[allow(clippy::too_many_arguments)]
pub fn ticks(ax: &crate::style::Axis, lo: f64, hi: f64, room: f32, per: f32, wrap: Option<f64>, zero: bool, view: Option<(f64, f64)>) -> Ticks {
    let (mut lo, mut hi) = (lo, hi);
    if !lo.is_finite() || !hi.is_finite() {
        (lo, hi) = (0.0, 1.0);
    }
    if let Some(w) = wrap {
        (lo, hi) = (0.0, w);
    }
    if zero && !ax.log {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    let fixed_lo = ax.min;
    let fixed_hi = ax.max.filter(|h| fixed_lo.is_none_or(|l| *h > l));
    lo = fixed_lo.unwrap_or(lo);
    hi = fixed_hi.unwrap_or(hi);
    if let Some(w) = wrap {
        match (fixed_lo, fixed_hi) {
            (Some(l), None) => hi = l + w,
            (None, Some(h)) => lo = h - w,
            _ => {}
        }
    }
    let zoomed = view.filter(|(a, b)| b > a && a.is_finite() && b.is_finite());
    if let Some((a, b)) = zoomed {
        (lo, hi) = (a, b);
    }
    if ax.log {
        let smallest = if lo > 0.0 { lo } else { hi.abs().max(1.0) / 1000.0 };
        lo = smallest;
        hi = hi.max(lo * 10.0);
        let (mut l, mut h) = (lo.log10().floor(), hi.log10().ceil());
        if fixed_lo.is_some() || zoomed.is_some() {
            l = lo.log10();
        }
        if fixed_hi.is_some() || zoomed.is_some() {
            h = hi.log10();
        }
        if h - l < 1e-9 {
            h = l + 1.0;
        }
        let (lo, hi) = (10f64.powf(l), 10f64.powf(h));
        let decades = (h - l).ceil() as i32;
        let mut major = Vec::new();
        for k in (l.floor() as i32)..=(h.ceil() as i32).min(l.floor() as i32 + 300) {
            for m in if decades <= 2 { &[1.0, 2.0, 5.0][..] } else { &[1.0][..] } {
                let v = m * 10f64.powi(k);
                if v >= lo * (1.0 - 1e-9) && v <= hi * (1.0 + 1e-9) {
                    major.push(v);
                }
            }
        }
        return Ticks { lo, hi, step: 0.0, major, minor: vec![] };
    }
    if hi - lo < 1e-12 {
        if fixed_lo.is_some() {
            hi = lo + 1.0;
        } else if fixed_hi.is_some() {
            lo = hi - 1.0;
        } else {
            hi += 1.0;
            lo -= if lo == 0.0 { 0.0 } else { 1.0 };
        }
    }
    let count = (room / per.max(1.0)).clamp(2.0, 10.0) as f64;
    let step = match ax.step.filter(|s| *s > 0.0 && (hi - lo) / s <= 200.0) {
        Some(s) => s,
        None if wrap == Some(360.0) && (hi - lo - 360.0).abs() < 1e-9 => {
            if count >= 8.0 {
                45.0
            } else {
                90.0
            }
        }
        None => nice_step(hi - lo, count.min(6.0)),
    };
    let set = |v: Option<f64>| v.is_some() || wrap.is_some() || zoomed.is_some();
    let lo = if set(fixed_lo) { lo } else { (lo / step).floor() * step };
    let hi = if set(fixed_hi) { hi } else { (hi / step).ceil() * step };
    let first = (lo / step - 1e-9).ceil() * step;
    let major: Vec<f64> = (0..=(((hi - first) / step + 1e-9).floor().max(0.0) as usize).min(200)).map(|i| first + i as f64 * step).collect();
    let minor = match ax.minor.filter(|m| *m > 0.0 && *m < step && (hi - lo) / m <= 1000.0) {
        Some(m) => {
            let first = (lo / m - 1e-9).ceil() * m;
            (0..=((hi - first) / m + 1e-9).floor().max(0.0) as usize).map(|i| first + i as f64 * m).filter(|v| ((v / step).round() * step - v).abs() > m * 1e-6).collect()
        }
        None => vec![],
    };
    Ticks { lo, hi, step, major, minor }
}

/// Where the last drawing put the categories (or a scatter chart's X values): `v0` to `v1` from
/// the plot's start to its end, along X - or down, for bars.
#[derive(Clone, Debug, Default)]
pub struct Along {
    pub v0: f64,
    pub v1: f64,
    /// The whole: what a zoom goes back to.
    pub all: (f64, f64),
    pub a: f32,
    pub b: f32,
    pub across: bool,
    /// A scatter chart: each category's X value.
    pub xs: Option<Vec<f64>>,
}

impl Along {
    pub fn px(&self, v: f64) -> f32 {
        self.a + (self.b - self.a) * ((v - self.v0) / (self.v1 - self.v0)) as f32
    }
    pub fn value(&self, p: f32) -> f64 {
        self.v0 + (self.v1 - self.v0) * ((p - self.a) / (self.b - self.a)) as f64
    }
}

/// Lines with dashes: `pattern` drawn and left along the way, each dash its own line.
pub fn dashed(s: &mut dyn Surface, pts: &[(f32, f32)], c: Rgba, width: f32, pattern: Option<[f32; 2]>, scale: f32) {
    let Some([on, off]) = pattern else {
        s.line(pts, c, width);
        return;
    };
    let (on, off) = ((on * scale).max(1.0), (off * scale).max(1.0));
    let mut piece: Vec<(f32, f32)> = Vec::new();
    let mut left = on;
    let mut drawing = true;
    for w in pts.windows(2) {
        let (mut x, mut y) = w[0];
        let (x1, y1) = w[1];
        let mut len = ((x1 - x).powi(2) + (y1 - y).powi(2)).sqrt();
        if drawing && piece.is_empty() {
            piece.push((x, y));
        }
        // a hundred thousand dashes at most along one line
        let mut guard = 0;
        while len > 1e-3 && guard < 100_000 {
            guard += 1;
            let go = left.min(len);
            let t = go / len;
            x += (x1 - x) * t;
            y += (y1 - y) * t;
            len -= go;
            left -= go;
            if drawing {
                piece.push((x, y));
            }
            if left <= 1e-3 {
                if drawing {
                    s.line(&piece, c, width);
                    piece.clear();
                } else {
                    piece.push((x, y));
                }
                drawing = !drawing;
                left = if drawing { on } else { off };
            }
        }
    }
    if drawing && piece.len() > 1 {
        s.line(&piece, c, width);
    }
}

/// A point's mark: `m` of size `r` (its half width) in `c`.
pub fn mark(s: &mut dyn Surface, x: f32, y: f32, r: f32, m: Marker, c: Rgba) {
    match m {
        Marker::Circle => s.dot(x, y, r, c),
        Marker::Triangle => s.polygon(&[(x, y - r * 1.25), (x + r * 1.15, y + r * 0.8), (x - r * 1.15, y + r * 0.8)], c),
        Marker::Square => s.fill_rect(x - r * 0.85, y - r * 0.85, r * 1.7, r * 1.7, c),
        Marker::TriangleDown => s.polygon(&[(x, y + r * 1.25), (x + r * 1.15, y - r * 0.8), (x - r * 1.15, y - r * 0.8)], c),
        Marker::Diamond => s.polygon(&[(x, y - r * 1.25), (x + r * 1.05, y), (x, y + r * 1.25), (x - r * 1.05, y)], c),
        Marker::Cross => {
            let w = (r * 0.45).max(1.0);
            s.line(&[(x - r, y - r), (x + r, y + r)], c, w);
            s.line(&[(x - r, y + r), (x + r, y - r)], c, w);
        }
        Marker::None => {}
    }
}

/// A smooth curve through `pts` (Catmull-Rom), as short straight pieces.
fn smooth(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len() * 8);
    for i in 0..pts.len() - 1 {
        let p0 = pts[i.saturating_sub(1)];
        let (p1, p2) = (pts[i], pts[i + 1]);
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        for k in 0..8 {
            let t = k as f32 / 8.0;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            let y = f(p0.1, p1.1, p2.1, p3.1);
            // never past its neighbours' heights: a smooth line does not invent a peak
            let (lo, hi) = (p1.1.min(p2.1), p1.1.max(p2.1));
            out.push((f(p0.0, p1.0, p2.0, p3.0), y.clamp(lo, hi)));
        }
    }
    out.push(pts[pts.len() - 1]);
    out
}

/// A line in steps: across, then up or down.
fn steps(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(pts.len() * 2);
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            out.push((p.0, pts[i - 1].1));
        }
        out.push(*p);
    }
    out
}

/// Fewer points where there are many more than pixels: in each pixel's column the first, the
/// lowest, the highest and the last - the line looks the same, drawn in a fraction of the time.
fn thin(pts: Vec<(f32, f32)>, width: f32) -> Vec<(f32, f32)> {
    if (pts.len() as f32) < width * 4.0 {
        return pts;
    }
    let mut out = Vec::with_capacity(width as usize * 4 + 4);
    let mut i = 0;
    while i < pts.len() {
        let col = pts[i].0.floor();
        let mut j = i;
        let (mut lo, mut hi) = (i, i);
        while j < pts.len() && pts[j].0.floor() == col {
            if pts[j].1 < pts[lo].1 {
                lo = j;
            }
            if pts[j].1 > pts[hi].1 {
                hi = j;
            }
            j += 1;
        }
        let mut keep = vec![i, lo, hi, j - 1];
        keep.sort_unstable();
        keep.dedup();
        out.extend(keep.into_iter().map(|k| pts[k]));
        i = j;
    }
    out
}

/// Draws chart `c` on its axes in `r`, below `top`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(c: &mut Chart, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look, words: &dyn Fn(&str) -> String) {
    let px = |v: f32| (v * scale).round();
    let pad = px(12.0);
    let all = r;
    let mut r = r;
    let mut top = top;
    let n = c.data.labels.len();
    let names = c.data.series();
    let ns = names.len();
    let styles: Vec<Style> = (0..ns).map(|k| c.styles.get(k).cloned().unwrap_or_default()).collect();
    if c.off.len() < ns {
        c.off.resize(ns, false);
    }
    // a bubble chart: X, then each series' Y and its size, the size columns no series of their own
    let bubble = c.kind == Type::Scatter && c.bubble;
    let is_size = move |k: usize| bubble && k % 2 == 1;
    let shown: Vec<bool> = (0..ns).map(|k| !styles[k].hidden && !c.off[k] && !is_size(k)).collect();
    let pal = c.palette.clone().unwrap_or_else(|| lk.palette.clone());
    let colour = |k: usize| styles.get(k).and_then(|st| st.color).unwrap_or(pal[k % pal.len().max(1)]);
    let candle = c.kind == Type::Candlestick;
    let across = c.kind == Type::Bar;
    let scatter = c.kind == Type::Scatter;
    let kind_of = |k: usize| -> Type {
        if across {
            return Type::Bar;
        }
        if scatter {
            return Type::Scatter;
        }
        styles[k].kind.filter(|t| matches!(t, Type::Column | Type::Line | Type::Area)).unwrap_or(c.kind)
    };
    let kinds: Vec<Type> = (0..ns).map(kind_of).collect();
    let y_fmt = |k: usize| if styles[k].value_format.is_empty() { if styles[k].y2 { c.y2.format.clone() } else { c.y.format.clone() } } else { styles[k].value_format.clone() };
    let value = |i: usize, k: usize| -> f64 {
        let v = c.data.value(i, k);
        if !v.is_finite() && styles.get(k).is_some_and(|st| st.empty == Empty::Zero) {
            0.0
        } else {
            v
        }
    };

    // --- the legend, where it stands -------------------------------------------------------
    let mut hits: Vec<(Rect, usize)> = Vec::new();
    let real = (0..ns).filter(|k| !is_size(*k)).count();
    if c.legend && (real > 1 || candle || !c.legend_title.is_empty()) {
        let entries: Vec<(String, Rgba, Option<usize>)> = if candle {
            vec![(words("Up"), c.up, None), (words("Down"), c.down, None)]
        } else {
            (0..ns)
                .filter(|k| !is_size(*k))
                .map(|k| {
                    let mut name = if styles[k].legend_text.is_empty() { names[k].clone() } else { styles[k].legend_text.clone() };
                    if c.legend_values {
                        if let Some(v) = (0..n).rev().map(|i| c.data.value(i, k)).find(|v| v.is_finite()) {
                            name = format!("{name}  {}", format_number(v, &y_fmt(k), 0.01));
                        }
                    }
                    (name, colour(k), Some(k))
                })
                .collect()
        };
        let lined = |k: Option<usize>| k.is_some_and(|k| matches!(kinds[k], Type::Line | Type::Scatter) || (kinds[k] == Type::Area && c.markers));
        let sw = |k: Option<usize>| if lined(k) { px(22.0) } else { px(10.0) };
        let swatch = |s: &mut dyn Surface, x: f32, cy: f32, k: Option<usize>, col: Rgba| {
            if let (true, Some(k)) = (lined(k), k) {
                if kinds[k] != Type::Scatter {
                    dashed(s, &[(x, cy), (x + px(22.0), cy)], col, (1.5 * scale).max(1.5), styles[k].dash.pattern(), scale);
                }
                let m = styles[k].marker.unwrap_or(if c.markers || scatter { Marker::nth(k) } else { Marker::None });
                mark(s, x + px(11.0), cy, 2.5 * scale + if scatter { 0.5 * scale } else { 0.0 }, m, col);
            } else {
                s.round_rect(x, cy - px(5.0), px(10.0), px(10.0), px(3.0), col, false);
            }
        };
        let faded = |k: Option<usize>, col: Rgba| if k.is_some_and(|k| !shown[k]) { col.alpha(70) } else { col };
        // the title first, then each name; where each goes, legend::lay
        let titled = !c.legend_title.is_empty();
        let mut widths: Vec<f32> = Vec::new();
        if titled {
            widths.push(s.text_width(&c.legend_title, true) + 2.0);
        }
        for (name, _, k) in &entries {
            widths.push(sw(*k) + px(6.0) + s.text_width(name, false));
        }
        let area = Rect::new(r.left + pad, top, r.right - pad, r.bottom - pad);
        let laid = crate::legend::lay(&widths, area, c.legend_at, c.legend_align, c.legend_columns, scale);
        let mut places = laid.places.into_iter();
        if titled {
            if let Some(Some(p)) = places.next() {
                s.text(&c.legend_title, Rect::new(p.left, p.top, p.right + 2.0, p.bottom), lk.text, true, Across::Left, Down::Middle);
            }
        }
        for ((name, col, k), p) in entries.iter().zip(places) {
            let Some(p) = p else { continue };
            let sww = sw(*k);
            swatch(s, p.left, p.top + px(9.0), *k, faded(*k, *col));
            s.text(name, Rect::new(p.left + sww + px(6.0), p.top, p.right + 2.0, p.bottom), faded(*k, lk.muted), false, Across::Left, Down::Middle);
            if let Some(k) = k {
                hits.push((p, *k));
            }
        }
        match c.legend_at {
            Dock::Top => top += laid.room,
            Dock::Bottom => r.bottom -= laid.room,
            Dock::Right => r.right = area.right - laid.room,
        }
    }
    c.legend_hits = hits;

    // --- along the categories (or X values) --------------------------------------------------
    let xvals: Option<Vec<f64>> = scatter.then(|| c.data.labels.iter().map(|l| l.trim().parse::<f64>().ok().filter(|v| v.is_finite()).or_else(|| clock(l)).unwrap_or(f64::NAN)).collect());
    let x_times = scatter && c.data.labels.iter().all(|l| clock(l).is_some());
    // a trend carried on past the last category (a forecast) takes that many more places along the axis
    let forward = if scatter || candle { 0.0 } else { (0..ns).filter(|k| shown[*k] && styles[*k].trend != Trend::None).map(|k| styles[k].trend_forward).fold(0.0, f64::max).ceil().min(1000.0) };
    let full = match &xvals {
        Some(xs) => {
            let (mut a, mut b) = xs.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
            if !a.is_finite() {
                (a, b) = (0.0, 1.0);
            }
            let a = c.x.min.unwrap_or(a);
            let b = c.x.max.unwrap_or(b);
            if b - a < 1e-12 {
                (a - 1.0, b + 1.0)
            } else {
                // room at each end: a tenth for bubbles, which are wide, so the end ones are whole
                let p = (b - a) * if bubble { 0.1 } else { 0.03 };
                (if c.x.min.is_some() { a } else { a - p }, if c.x.max.is_some() { b } else { b + p })
            }
        }
        None => (-0.5, n as f64 - 0.5 + forward),
    };
    let (v0, v1) = match c.view {
        Some((a, b)) if b > a => (a.max(full.0), b.min(full.1)).max_order(),
        _ => full,
    };
    // the categories seen, one past each end (a line runs on to the edge)
    let (i0, i1) = if scatter { (0, n.saturating_sub(1)) } else { ((v0.floor().max(0.0)) as usize, ((v1.ceil()) as usize).min(n.saturating_sub(1))) };
    // with a forecast, the places past the last category (Office draws their gridlines, ticks and table columns, empty)
    let slots = if scatter { n } else { n + forward as usize };
    let last_slot = if scatter { i1 } else { ((v1.ceil().max(0.0)) as usize).min(slots.saturating_sub(1)) };
    let seen = |i: usize| -> bool {
        match &xvals {
            Some(xs) => xs[i] >= v0 && xs[i] <= v1,
            None => i as f64 >= v0 - 0.5 && i as f64 <= v1 + 0.5,
        }
    };

    // --- stacking -----------------------------------------------------------------------------
    let stackable = |k: usize| c.stacked != Stack::None && matches!(kinds[k], Type::Column | Type::Bar | Type::Area) && shown[k];
    // for each category, each stacked series' base and top (per axis), as percents when asked
    let mut stacks: Vec<Vec<(f64, f64)>> = Vec::new();
    if c.stacked != Stack::None {
        stacks = vec![vec![(f64::NAN, f64::NAN); ns]; n];
        for (i, row) in stacks.iter_mut().enumerate() {
            for y2 in [false, true] {
                let ks: Vec<usize> = (0..ns).filter(|k| stackable(*k) && styles[*k].y2 == y2).collect();
                let total: f64 = ks.iter().map(|k| value(i, *k)).filter(|v| v.is_finite()).map(f64::abs).sum();
                let (mut up, mut down) = (0.0, 0.0);
                for k in ks {
                    let mut v = value(i, k);
                    if !v.is_finite() {
                        continue;
                    }
                    if c.stacked == Stack::Percent {
                        v = if total > 0.0 { v / total * 100.0 } else { 0.0 };
                    }
                    if v >= 0.0 {
                        row[k] = (up, up + v);
                        up += v;
                    } else {
                        row[k] = (down, down + v);
                        down += v;
                    }
                }
            }
        }
    }
    let top_of = |i: usize, k: usize| if stackable(k) && !stacks.is_empty() { stacks[i][k].1 } else { value(i, k) };
    let base_of = |i: usize, k: usize| if stackable(k) && !stacks.is_empty() { stacks[i][k].0 } else { f64::NAN };

    // --- the values' ranges ----------------------------------------------------------------
    let range = |y2: bool| -> (f64, f64, bool) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut any = false;
        let ks: Vec<usize> = if candle { if y2 { vec![] } else { vec![0, 1, 2, 3] } } else { (0..ns).filter(|k| shown[*k] && styles[*k].y2 == y2).collect() };
        for i in i0..=i1.max(i0) {
            if i >= n || !seen(i) {
                continue;
            }
            for &k in &ks {
                any = true;
                for v in [top_of(i, k), base_of(i, k)] {
                    if v.is_finite() {
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                }
            }
        }
        (lo, hi, any)
    };
    let zero = |y2: bool| !candle && (0..ns).any(|k| shown[k] && styles[k].y2 == y2 && matches!(kinds[k], Type::Column | Type::Bar | Type::Area));
    let (mut ylo, mut yhi, _) = range(false);
    if bubble && yhi > ylo {
        // a tenth more above and below: the top and bottom bubbles whole
        let p = (yhi - ylo) * 0.1;
        (ylo, yhi) = (ylo - p, yhi + p);
    }
    let (y2lo, y2hi, has_y2) = range(true);
    let use_y2 = has_y2 && !across;
    let label_h = px(20.0);
    let text_h = s.text_height();
    let room_v = if across { r.right - r.left - 2.0 * pad } else { r.bottom - pad - label_h - top - px(6.0) };
    let per = if across { px(90.0) } else { px(30.0) };
    let wrap = c.wrap.filter(|w| *w > 0.0 && !candle);
    let yview = if matches!(c.zoom, Zoom::Y | Zoom::XY) { c.yview } else { None };
    let yt = ticks(&c.y, ylo, yhi, room_v, per, wrap, zero(false), yview);
    let y2t = ticks(&c.y2, y2lo, y2hi, room_v, per, None, zero(true), None);

    // --- room for the numbers, the titles and the names --------------------------------------
    // shares of a hundred say so, unless the axis has its own format
    let pct = if c.stacked == Stack::Percent && c.y.format.is_empty() && c.y.labels.is_empty() { "%" } else { "" };
    let show_y = |t: f64| c.y.show(wrap.map_or(t, |w| t.rem_euclid(w)), yt.step_for(t)) + pct;
    let show_y2 = |t: f64| c.y2.show(t, y2t.step_for(t));
    let y_w = if c.y.visible { yt.major.iter().map(|t| s.text_width(&show_y(*t), false)).fold(0.0f32, f32::max) } else { 0.0 };
    let y2_w = if use_y2 && c.y2.visible { y2t.major.iter().map(|t| s.text_width(&show_y2(*t), false)).fold(0.0f32, f32::max) } else { 0.0 };
    let y_title_w = if c.y.title.is_empty() { 0.0 } else { text_h + px(6.0) };
    let y2_title_w = if !use_y2 || c.y2.title.is_empty() { 0.0 } else { text_h + px(6.0) };
    let x_title_h = if c.x.title.is_empty() { 0.0 } else { text_h + px(4.0) };
    let angle = c.x.angle.abs();
    let widest_label = if across || angle < 1.0 { 0.0 } else { c.data.labels[i0.min(n.saturating_sub(1))..=i1.min(n.saturating_sub(1))].iter().map(|l| s.text_width(l, false)).fold(0.0f32, f32::max).min((r.bottom - top) / 3.0) };
    // the data table under the plot (Office's ตารางข้อมูล): a row of the categories, a row for each series, its
    // names (with their keys) in a column at the left; it stands in for the categories' names
    let table = c.table.filter(|_| !scatter && !candle && n > 0);
    let table_rows: Vec<usize> = (0..ns).filter(|k| shown[*k]).collect();
    let row_h = text_h + px(6.0);
    let key_w = if table == Some(true) { px(14.0) } else { 0.0 };
    let table_name_w = if table.is_some() { table_rows.iter().map(|k| s.text_width(&names[*k], false)).fold(0.0f32, f32::max).min((r.right - r.left) / 3.0) + key_w + px(10.0) } else { 0.0 };
    let table_h = if table.is_some() { row_h * (table_rows.len() + 1) as f32 } else { 0.0 };
    let names_h = if table.is_some() && !across { table_h + px(4.0) } else if !c.x.visible { px(4.0) } else if angle >= 1.0 { widest_label * angle.to_radians().sin() + text_h * angle.to_radians().cos() + px(8.0) } else { label_h };
    let cat_w = if across { c.data.labels.iter().map(|l| s.text_width(l, false)).fold(0.0f32, f32::max).min((r.right - r.left) / 3.0) + px(10.0) } else { 0.0 };
    let plot = if across {
        Rect::new(r.left + pad + cat_w + y_title_w, top + px(4.0), r.right - pad - px(10.0), r.bottom - pad - px(20.0) - x_title_h - table_h)
    } else {
        Rect::new(r.left + pad + y_title_w + if c.y.visible { y_w + px(8.0) } else { 0.0 }, top + px(6.0), r.right - pad - y2_title_w - if use_y2 && c.y2.visible { y2_w + px(8.0) } else { 0.0 }, r.bottom - pad - names_h - x_title_h)
    };
    // the table's names stand left of the plot, under the values' numbers: the plot starts after them
    let plot = if table.is_some() && !across { Rect::new(plot.left.max(r.left + pad + table_name_w), plot.top, plot.right, plot.bottom) } else { plot };
    if plot.right - plot.left < px(20.0) || plot.bottom - plot.top < px(10.0) {
        return;
    }
    c.plot = plot;
    let ys = if across { Scale { lo: yt.lo, hi: yt.hi, log: c.y.log, rev: c.y.reversed, a: plot.left, b: plot.right, grow: 1.0, from: 0.0 } } else { Scale { lo: yt.lo, hi: yt.hi, log: c.y.log, rev: c.y.reversed, a: plot.bottom, b: plot.top, grow: 1.0, from: 0.0 } };
    let y2s = Scale { lo: y2t.lo, hi: y2t.hi, log: c.y2.log, rev: c.y2.reversed, a: plot.bottom, b: plot.top, grow: 1.0, from: 0.0 };
    // the marks grow in from the line across zero (or the axis' foot) while the chart's transition runs;
    // the axes, their numbers and lines stay where they are
    let grown = |sc: Scale| Scale { grow: c.grow, from: if sc.log { sc.lo } else { c.y.crossing.unwrap_or(0.0).clamp(sc.lo.min(sc.hi), sc.hi.max(sc.lo)) }, ..sc };
    let scale_of = |k: usize| grown(if styles[k].y2 && use_y2 { y2s } else { ys });
    let along = Along { v0, v1, all: full, a: if across { plot.top } else { plot.left }, b: if across { plot.bottom } else { plot.right }, across, xs: xvals.clone() };
    let pos = |i: usize| -> f32 {
        match &along.xs {
            Some(xs) => along.px(xs[i]),
            None => along.px(i as f64),
        }
    };
    let slot = ((along.b - along.a) / (v1 - v0) as f32).abs();
    let xy = |cat: f32, val: f32| if across { (val, cat) } else { (cat, val) };
    c.xs = (0..n).map(|i| pos(i).round()).collect();
    c.yscale = Some(ys);

    // --- behind: the plot's own background, bands, grids --------------------------------------
    if let Some(b) = c.plot_back {
        s.fill_rect(plot.left, plot.top, plot.right - plot.left, plot.bottom - plot.top, b);
    }
    let time_names: Option<Vec<f64>> = (!scatter && c.marks.iter().any(|m| m.along_x && m.names.is_none())).then(|| c.data.labels.iter().map(|l| clock(l).unwrap_or(f64::NAN)).collect());
    // where along the categories a value of time falls (between the two it lies between)
    let at_time = |t: f64| -> Option<f64> {
        let ts = time_names.as_ref()?;
        (1..ts.len()).find(|j| ts[j - 1] <= t && t <= ts[*j]).map(|j| j as f64 - 1.0 + if ts[j] > ts[j - 1] { (t - ts[j - 1]) / (ts[j] - ts[j - 1]) } else { 0.0 })
    };
    let x_of_mark = |v: f64| -> Option<f32> { if scatter { Some(along.px(v)) } else { at_time(v).map(|f| along.px(f)) } };
    s.clip(Some(plot));
    for m in c.marks.iter().filter(|m| m.to.is_some()) {
        if m.along_x {
            let span = match &m.names {
                Some((a, b)) => {
                    let ia = c.data.labels.iter().position(|l| l.trim() == a.trim());
                    let ib = c.data.labels.iter().position(|l| l.trim() == b.trim());
                    ia.zip(ib).map(|(a, b)| (along.px(a.min(b) as f64 - 0.5), along.px(a.max(b) as f64 + 0.5)))
                }
                None => x_of_mark(m.from).zip(m.to.and_then(x_of_mark)),
            };
            if let Some((a, b)) = span {
                let (a, b) = (a.min(b), a.max(b));
                let (x0, y0) = xy(a, plot.top);
                let (w, h) = if across { (plot.right - plot.left, b - a) } else { (b - a, plot.bottom - plot.top) };
                s.fill_rect(if across { plot.left } else { x0 }, if across { a } else { y0 }, w, h, m.color.alpha(m.color.a.min(60)));
                // its words at its top left, in its colour darkened toward the words' colour
                if !m.text.is_empty() {
                    let ink = m.color.alpha(255).mix(lk.text, 0.55);
                    let at = if across { Rect::new(plot.left + px(4.0), a, plot.right, a + px(18.0)) } else { Rect::new(x0 + px(4.0), plot.top + px(2.0), x0 + w.max(px(40.0)), plot.top + px(20.0)) };
                    s.text(&m.text, at, ink, false, Across::Left, Down::Middle);
                }
            }
        } else {
            let sc = if m.y2 && use_y2 { y2s } else { ys };
            let (a, b) = (sc.px(m.from), sc.px(m.to.unwrap_or(m.from)));
            let (a, b) = (a.min(b), a.max(b));
            let ink = m.color.alpha(255).mix(lk.text, 0.55);
            if across {
                s.fill_rect(a, plot.top, b - a, plot.bottom - plot.top, m.color.alpha(m.color.a.min(60)));
                if !m.text.is_empty() {
                    s.text(&m.text, Rect::new(a + px(4.0), plot.top + px(2.0), a + (b - a).max(px(40.0)), plot.top + px(20.0)), ink, false, Across::Left, Down::Middle);
                }
            } else {
                s.fill_rect(plot.left, a, plot.right - plot.left, b - a, m.color.alpha(m.color.a.min(60)));
                if !m.text.is_empty() {
                    s.text(&m.text, Rect::new(plot.left + px(4.0), a, plot.right - px(4.0), a + px(18.0)), ink, false, Across::Left, Down::Middle);
                }
            }
        }
    }
    s.clip(None);
    let grid_line = |s: &mut dyn Surface, p: f32, dash: Dash, c: Rgba, vertical: bool| {
        if dash == Dash::None {
            return;
        }
        let p = p.round();
        if vertical {
            if dash == Dash::Solid {
                s.fill_rect(p, plot.top, 1.0, plot.bottom - plot.top, c);
            } else {
                dashed(s, &[(p + 0.5, plot.top), (p + 0.5, plot.bottom)], c, 1.0, dash.pattern(), scale);
            }
        } else if dash == Dash::Solid {
            s.fill_rect(plot.left, p, plot.right - plot.left, 1.0, c);
        } else {
            dashed(s, &[(plot.left, p + 0.5), (plot.right, p + 0.5)], c, 1.0, dash.pattern(), scale);
        }
    };
    for t in &yt.minor {
        grid_line(s, ys.px(*t), c.y.minor_grid, lk.grid.alpha(lk.grid.a / 2), across);
    }
    let crossing = c.y.crossing.unwrap_or(0.0);
    for t in &yt.major {
        let p = ys.px(*t);
        let base = (t - crossing).abs() < yt.step.max(1e-12) * 1e-9 && !c.y.log;
        grid_line(s, p, if base { Dash::Solid } else { c.y.grid }, if base { lk.axis } else { lk.grid }, across);
        if c.y.visible {
            let w = show_y(*t);
            if across {
                s.text(&w, Rect::new(p - px(40.0), plot.bottom + px(4.0), p + px(40.0), plot.bottom + px(20.0)), lk.muted, false, Across::Center, Down::Top);
            } else {
                s.text(&w, Rect::new(r.left + pad + y_title_w, p - px(9.0), plot.left - px(8.0), p + px(9.0)), lk.muted, false, Across::Right, Down::Middle);
            }
        }
    }
    if use_y2 && c.y2.visible {
        for t in &y2t.major {
            let p = y2s.px(*t);
            s.text(&show_y2(*t), Rect::new(plot.right + px(8.0), p - px(9.0), plot.right + px(8.0) + y2_w + 2.0, p + px(9.0)), lk.muted, false, Across::Left, Down::Middle);
        }
    }
    // the axis' titles: Y turned up the left, Y2 down the right, X under the names
    if !c.y.title.is_empty() {
        if across {
            s.text(&c.y.title, Rect::new(plot.left, plot.bottom + px(20.0), plot.right, plot.bottom + px(20.0) + text_h + px(4.0)), lk.muted, true, Across::Center, Down::Top);
        } else {
            s.text_turned(&c.y.title, r.left + pad, (plot.top + plot.bottom) / 2.0, -90.0, lk.muted, true);
        }
    }
    if !c.y2.title.is_empty() && use_y2 {
        s.text_turned(&c.y2.title, r.right - pad, (plot.top + plot.bottom) / 2.0, 90.0, lk.muted, true);
    }
    if !c.x.title.is_empty() {
        if across {
            s.text_turned(&c.x.title, r.left + pad, (plot.top + plot.bottom) / 2.0, -90.0, lk.muted, true);
        } else {
            s.text(&c.x.title, Rect::new(plot.left, r.bottom - pad - x_title_h, plot.right, r.bottom - pad), lk.muted, true, Across::Center, Down::Bottom);
        }
    }
    if !across {
        let base_y = if c.y.log { plot.bottom } else { ys.px(crossing.clamp(yt.lo.min(yt.hi), yt.hi.max(yt.lo))) };
        s.fill_rect(plot.left, plot.bottom, plot.right - plot.left, 1.0, lk.axis);
        let _ = base_y;
    }

    // --- the categories' gridlines between them (Office's column, bar and line charts), or on them with a table ---
    let own_grid = !scatter && n > 0 && (c.x.between || table.is_some());
    if own_grid {
        let (first, last) = (i0.min(n - 1), last_slot.max(i0.min(n - 1)));
        // thousands of categories: a line every so many, never closer than three pixels
        let every = ((px(3.0) / slot.max(0.01)).ceil() as usize).max(1);
        let half = slot / 2.0;
        let inside = |p: f32| if across { p >= plot.top - 1.0 && p <= plot.bottom + 1.0 } else { p >= plot.left - 1.0 && p <= plot.right + 1.0 };
        for i in (first..=last).step_by(every) {
            let p = pos(i);
            let (major, minor) = if c.x.between { (p - half, p) } else { (p, p + half) };
            if inside(major) {
                grid_line(s, major, c.x.grid, lk.grid, !across);
            }
            if inside(minor) && (c.x.between || i < last) {
                grid_line(s, minor, c.x.minor_grid, lk.grid.alpha(lk.grid.a / 2), !across);
            }
        }
        if c.x.between && inside(pos(last) + half) {
            grid_line(s, pos(last) + half, c.x.grid, lk.grid, !across);
        }
    }

    // --- the names along the categories (or a scatter chart's numbers) ----------------------
    if c.x.visible && table.is_none() {
        let name = |s: &mut dyn Surface, p: f32, w: &str| {
            if across {
                s.text(w, Rect::new(r.left + pad + y_title_w, p - px(10.0), plot.left - px(10.0), p + px(10.0)), lk.muted, false, Across::Right, Down::Middle);
            } else if angle >= 1.0 {
                s.text_turned(w, p, plot.bottom + px(6.0), -angle, lk.muted, false);
            } else {
                let half = (s.text_width(w, false) / 2.0).ceil() + px(4.0);
                s.text(w, Rect::new(p - half, plot.bottom + px(5.0), p + half, plot.bottom + label_h + px(1.0)), lk.muted, false, Across::Center, Down::Top);
            }
        };
        if let Some(xs) = &along.xs {
            let _ = xs;
            // numbers, or times of day, along X at round steps
            let span = v1 - v0;
            let name_w = s.text_width(if x_times { "00:00" } else { "0000.0" }, false) + px(14.0);
            let room = plot.right - plot.left;
            let step = if let Some(st) = c.x.step.filter(|st| *st > 0.0 && span / (st * if x_times { 60.0 } else { 1.0 }) <= 200.0) {
                st * if x_times { 60.0 } else { 1.0 }
            } else if x_times {
                const STEPS: [f64; 16] = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0, 7200.0, 10_800.0, 21_600.0];
                STEPS.iter().copied().find(|iv| (span / iv + 1.0) as f32 * name_w <= room).unwrap_or(43_200.0)
            } else {
                nice_step(span, (room / name_w).clamp(2.0, 10.0) as f64)
            };
            let fmt = if c.x.format.is_empty() && x_times { if step < 60.0 { "HH:mm:ss".to_string() } else { "HH:mm".to_string() } } else { c.x.format.clone() };
            let first = (v0 / step).ceil() * step;
            let mut t = first;
            let mut guard = 0;
            while t <= v1 + 1e-9 && guard < 200 {
                let p = along.px(t).round();
                grid_line(s, p, c.x.grid, lk.grid, true);
                s.fill_rect(p, plot.bottom + 1.0, 1.0, px(4.0), lk.axis);
                let w = if !c.x.labels.is_empty() { c.x.show(t, step) } else if fmt.is_empty() { crate::show_number(t, step) } else { format_number(t, &fmt, step) };
                name(s, p, &w);
                t += step;
                guard += 1;
            }
        } else if n > 0 {
            let first = i0.min(n - 1);
            let last = i1.min(n - 1);
            let visible = &c.data.labels[first..=last];
            let time_w = s.text_width("00:00", false) + px(14.0);
            let secs_w = s.text_width("00:00:00", false) + px(14.0);
            let marks = if across || angle >= 1.0 || c.x.step.is_some() { None } else { time_marks(visible, plot.right - plot.left - slot * ((first as f64 - v0) as f32).max(0.0), time_w, secs_w, if c.x.format.eq_ignore_ascii_case("hh:mm") { 60.0 } else { 0.0 }) };
            if let Some(marks) = marks {
                for (at, w) in marks {
                    let p = along.px(first as f64 + at as f64).round();
                    if p < plot.left - 1.0 || p > plot.right + 1.0 {
                        continue;
                    }
                    if !own_grid {
                        grid_line(s, p, c.x.grid, lk.grid, true);
                    }
                    s.fill_rect(p, plot.bottom + 1.0, 1.0, px(4.0), lk.axis);
                    name(s, p, &w);
                }
            } else {
                let widest = if across { text_h + px(2.0) } else if angle >= 1.0 { text_h + px(4.0) } else { visible.iter().map(|l| s.text_width(l, false)).fold(0.0f32, f32::max) + px(10.0) };
                let every = c.x.step.map(|e| e.round().max(1.0) as usize).unwrap_or(((widest / slot).ceil() as usize).max(1));
                let start = first.div_ceil(every) * every;
                for i in (start..=last).step_by(every) {
                    let p = pos(i).round();
                    if (across && (p < plot.top - 1.0 || p > plot.bottom + 1.0)) || (!across && (p < plot.left - 1.0 || p > plot.right + 1.0)) {
                        continue;
                    }
                    if !own_grid {
                        grid_line(s, p, c.x.grid, lk.grid, !across);
                    }
                    name(s, p, &c.data.labels[i]);
                }
                // a forecast's places: their gridlines, no names
                if !own_grid {
                    for i in (n.max(start)..=last_slot).step_by(every) {
                        let p = pos(i).round();
                        if (across && (p < plot.top - 1.0 || p > plot.bottom + 1.0)) || (!across && (p < plot.left - 1.0 || p > plot.right + 1.0)) {
                            continue;
                        }
                        grid_line(s, p, c.x.grid, lk.grid, !across);
                    }
                }
            }
        }
    }

    // --- the data table ------------------------------------------------------------------------
    if let Some(keys) = table {
        let (x0, top_y) = if across { (r.left + pad, plot.bottom + px(20.0)) } else { (r.left + pad, plot.bottom) };
        let name_r = if across { x0 + table_name_w } else { plot.left };
        // each category's column: under its slot, or (bars, whose categories go down) the width shared; a forecast's
        // places get columns of their own, empty
        let cols = slots.max(n);
        let col_w = if across { (plot.right - name_r) / cols.max(1) as f32 } else { slot };
        let col_mid = |i: usize| if across { name_r + col_w * (i as f32 + 0.5) } else { pos(i) };
        let right = if across { plot.right } else { (pos(cols - 1) + slot / 2.0).min(plot.right) };
        let left_of_cols = if across { name_r } else { (pos(0) - slot / 2.0).max(plot.left) };
        let rows = table_rows.len() + 1;
        // its lines: across each row from the names' column (the corner above the names left open), down each
        // category's edge, its outline
        for j in 0..=rows {
            let y = (top_y + row_h * j as f32).round();
            let from = if j == 0 { left_of_cols } else { x0 };
            s.fill_rect(from, y, right - from, 1.0, lk.grid);
        }
        let bottom = top_y + row_h * rows as f32;
        s.fill_rect(x0.round(), top_y + row_h, 1.0, bottom - top_y - row_h, lk.grid);
        let every = ((px(3.0) / col_w.max(0.01)).ceil() as usize).max(1);
        for i in (0..=cols).step_by(every) {
            let x = (col_mid(i.min(cols - 1)) + if i == cols { col_w / 2.0 } else { -col_w / 2.0 }).round();
            if x >= left_of_cols - 1.0 && x <= right + 1.0 {
                s.fill_rect(x, top_y, 1.0, bottom - top_y, lk.grid);
            }
        }
        // its words: only where a column has room for them, so thousands of categories write none
        let fits = |s: &mut dyn Surface, w: &str| s.text_width(w, false) + px(4.0) <= col_w;
        if col_w >= px(8.0) {
            for i in (0..n).filter(|i| seen(*i)) {
                let mid = col_mid(i);
                let label = &c.data.labels[i];
                if fits(s, label) {
                    s.text(label, Rect::new(mid - col_w / 2.0, top_y, mid + col_w / 2.0, top_y + row_h), lk.muted, false, Across::Center, Down::Middle);
                }
                for (j, &k) in table_rows.iter().enumerate() {
                    let v = c.data.value(i, k);
                    if !v.is_finite() {
                        continue;
                    }
                    let w = format_number(v, &y_fmt(k), yt.step_for(v));
                    if fits(s, &w) {
                        let y = top_y + row_h * (j + 1) as f32;
                        s.text(&w, Rect::new(mid - col_w / 2.0, y, mid + col_w / 2.0, y + row_h), lk.muted, false, Across::Center, Down::Middle);
                    }
                }
            }
        }
        for (j, &k) in table_rows.iter().enumerate() {
            let y = top_y + row_h * (j + 1) as f32;
            if keys {
                s.fill_rect(x0 + px(4.0), y + row_h / 2.0 - px(3.0), px(6.0), px(6.0), colour(k));
            }
            s.text(&names[k], Rect::new(x0 + px(4.0) + key_w, y, name_r - px(2.0), y + row_h), lk.muted, false, Across::Left, Down::Middle);
        }
    }

    // --- the one under the mouse, behind the data --------------------------------------------
    let hot = c.hot.filter(|k| *k < n);
    if let Some(k) = hot {
        let p = pos(k);
        if matches!(c.kind, Type::Column | Type::Candlestick | Type::Bar) {
            let (x, y) = xy(p - slot / 2.0, if across { plot.left } else { plot.top });
            let (w, h) = if across { (plot.right - plot.left, slot) } else { (slot, plot.bottom - plot.top) };
            s.fill_rect(x, y, w, h, lk.text.alpha(14));
        } else if !scatter {
            s.fill_rect(p - 0.5, plot.top, 1.0, plot.bottom - plot.top, lk.muted.alpha(160));
        }
    }

    // room past the edges for a marker or a thick line on them; none on a side where a part shown goes on (zoomed, or
    // flowing by): the line is cut at the edge, not past it
    let (cut0, cut1) = (v0 > full.0, v1 < full.1);
    let room = |cut: bool| if cut { 0.0 } else { px(6.0) };
    s.clip(Some(if across {
        Rect::new(plot.left - px(6.0), plot.top - room(cut0), plot.right + px(6.0), plot.bottom + if cut1 { 0.0 } else { px(1.0) })
    } else {
        Rect::new(plot.left - room(cut0), plot.top - px(6.0), plot.right + room(cut1), plot.bottom + px(1.0))
    }));
    // --- candlesticks ---------------------------------------------------------------------------
    if candle {
        let ys = grown(ys);
        let w = (slot * c.bar_width.min(0.9)).max(1.0);
        // the volume (a fifth column) as faint bars along the bottom fifth
        if c.volume && c.data.headers.len() >= 6 || c.volume && c.data.values.iter().any(|v| v.len() >= 5) {
            let most = (i0..=i1.min(n.saturating_sub(1))).map(|i| c.data.value(i, 4)).filter(|v| v.is_finite()).fold(0.0, f64::max);
            if most > 0.0 {
                let room = (plot.bottom - plot.top) * 0.2;
                for i in i0..=i1.min(n.saturating_sub(1)) {
                    let v = c.data.value(i, 4);
                    if v.is_finite() && v > 0.0 {
                        let h = (v / most) as f32 * room;
                        let up = c.data.value(i, 3) >= c.data.value(i, 0);
                        s.fill_rect(pos(i) - w / 2.0, plot.bottom - h, w, h, if up { c.up } else { c.down }.alpha(70));
                    }
                }
            }
        }
        for i in i0..=i1.min(n.saturating_sub(1)) {
            let (o, hgh, low, cl) = (c.data.value(i, 0), c.data.value(i, 1), c.data.value(i, 2), c.data.value(i, 3));
            if ![o, hgh, low, cl].iter().all(|v| v.is_finite()) {
                continue;
            }
            let col = if cl >= o { c.up } else { c.down };
            let x = pos(i);
            let (a, b) = (ys.px(o.max(cl)), ys.px(o.min(cl)));
            c.spots.push((Rect::new(x - w / 2.0, ys.px(hgh).min(ys.px(low)), x + w / 2.0, ys.px(hgh).max(ys.px(low))), 0, i));
            s.fill_rect(x - 0.6, ys.px(hgh), 1.2f32.max(px(1.0)), (ys.px(low) - ys.px(hgh)).max(1.0), col);
            if c.hollow && cl >= o {
                let t = px(1.0).max(1.0);
                s.fill_rect(x - w / 2.0, a, w, (b - a).max(1.5), lk.back);
                for (x0, y0, ww, hh) in [(x - w / 2.0, a, w, t), (x - w / 2.0, b - t, w, t), (x - w / 2.0, a, t, b - a), (x + w / 2.0 - t, a, t, b - a)] {
                    s.fill_rect(x0, y0, ww, hh.max(1.0), col);
                }
            } else {
                s.round_rect(x - w / 2.0, a, w, (b - a).max(1.5), (w * 0.15).min(px(2.0)), col, false);
            }
        }
    }

    // --- trends and error bars, for any kind of series ---------------------------------------------
    // a series' trend: a straight line (to the edges, or from its first point to so many past its last), an
    // exponential curve through its points above nought, or a moving average
    let trend_of = |k: usize| -> Vec<(f32, f32)> {
        let st = &styles[k];
        let sc = scale_of(k);
        let pts: Vec<(f64, f64)> = (0..n)
            .filter_map(|i| {
                let v = value(i, k);
                let x = along.xs.as_ref().map_or(i as f64, |xs| xs[i]);
                (v.is_finite() && x.is_finite()).then_some((x, v))
            })
            .collect();
        let (xmin, xmax) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let fwd = st.trend_forward;
        let at = |x: f64, y: f64| xy(along.px(x), sc.px(y));
        match st.trend {
            Trend::None => vec![],
            Trend::Linear => {
                let m = pts.len() as f64;
                if m < 2.0 {
                    return vec![];
                }
                let (sx, sy) = pts.iter().fold((0.0, 0.0), |(a, b), p| (a + p.0, b + p.1));
                let (mx, my) = (sx / m, sy / m);
                let (num, den) = pts.iter().fold((0.0, 0.0), |(a, b), p| (a + (p.0 - mx) * (p.1 - my), b + (p.0 - mx).powi(2)));
                let slope = if den > 0.0 { num / den } else { 0.0 };
                let (a, b) = if fwd > 0.0 { (xmin.max(v0), (xmax + fwd).min(v1)) } else { (v0.max(full.0), v1.min(full.1 - forward)) };
                if b <= a {
                    return vec![];
                }
                vec![at(a, my + slope * (a - mx)), at(b, my + slope * (b - mx))]
            }
            Trend::Exp => {
                // ln y = A + B x, by least squares over the points above nought (as Office fits it)
                let logs: Vec<(f64, f64)> = pts.iter().filter(|p| p.1 > 0.0).map(|p| (p.0, p.1.ln())).collect();
                let m = logs.len() as f64;
                if m < 2.0 {
                    return vec![];
                }
                let (sx, sy) = logs.iter().fold((0.0, 0.0), |(a, b), p| (a + p.0, b + p.1));
                let (mx, my) = (sx / m, sy / m);
                let (num, den) = logs.iter().fold((0.0, 0.0), |(a, b), p| (a + (p.0 - mx) * (p.1 - my), b + (p.0 - mx).powi(2)));
                let slope = if den > 0.0 { num / den } else { 0.0 };
                let (a, b) = (xmin.max(v0), (xmax + fwd).min(v1));
                if b <= a {
                    return vec![];
                }
                // a curve of so many pieces whatever the count of points
                (0..=48).map(|j| a + (b - a) * j as f64 / 48.0).map(|x| at(x, (my + slope * (x - mx)).exp())).filter(|p| p.0.is_finite() && p.1.is_finite()).collect()
            }
            Trend::Average(m) => {
                let (lo_i, hi_i) = (i0.saturating_sub(1), (i1 + 1).min(n.saturating_sub(1)));
                let mut out = Vec::new();
                let mut window: std::collections::VecDeque<f64> = std::collections::VecDeque::new();
                let mut sum = 0.0;
                for i in 0..n {
                    let v = value(i, k);
                    if !v.is_finite() {
                        continue;
                    }
                    window.push_back(v);
                    sum += v;
                    if window.len() > m {
                        sum -= window.pop_front().unwrap_or(0.0);
                    }
                    if window.len() == m && i + 1 >= lo_i && i <= hi_i + 1 {
                        out.push(xy(pos(i), sc.px(sum / m as f64)));
                    }
                }
                out
            }
        }
    };
    // each series' error bars: their middle and half length at each point, the series' sums taken once
    let errors: Vec<Vec<Option<(f64, f64)>>> = (0..ns).map(|k| if styles[k].errors == ErrorBar::None || !shown[k] { vec![] } else { styles[k].errors.spans(&(0..n).map(|i| value(i, k)).collect::<Vec<_>>()) }).collect();
    let err_ink = lk.muted;
    // a bar from `a` to `b` along the values at `cat` along the categories, with caps `cap` wide
    let error_bar = |s: &mut dyn Surface, cat: f32, a: f32, b: f32, cap: f32| {
        let w = scale.max(1.0);
        s.line(&[xy(cat, a), xy(cat, b)], err_ink, w);
        for e in [a, b] {
            s.line(&[xy(cat - cap / 2.0, e), xy(cat + cap / 2.0, e)], err_ink, w);
        }
    };
    // a series' value as its words say it: its name, its category's, the value
    let label_words = |k: usize, i: usize, v: &str| styles[k].value_words.join(&names[k], c.data.labels.get(i).map(String::as_str).unwrap_or(""), v);

    // --- columns and bars ---------------------------------------------------------------------
    let cols: Vec<usize> = (0..ns).filter(|k| shown[*k] && matches!(kinds[*k], Type::Column | Type::Bar)).collect();
    if !candle && !cols.is_empty() {
        let group = slot * if n > 60 && c.view.is_none() { c.bar_width.max(0.9) } else { c.bar_width };
        let stacked_cols = c.stacked != Stack::None;
        let s_n = if stacked_cols { 1.0 } else { cols.len() as f32 };
        let gap = if s_n > 1.0 { (group * 0.06).min(px(3.0)) } else { 0.0 };
        let w = ((group - gap * (s_n - 1.0)) / s_n).max(1.0);
        for i in i0..=i1.min(n.saturating_sub(1)) {
            let c0 = pos(i) - group / 2.0;
            for (place, &k) in cols.iter().enumerate() {
                let sc = scale_of(k);
                let v = top_of(i, k);
                if !v.is_finite() {
                    continue;
                }
                let b = base_of(i, k);
                let from = if b.is_finite() { b } else if c.y.log { sc.lo } else { crossing.clamp(sc.lo.min(sc.hi), sc.hi.max(sc.lo)) };
                let (p0, p1) = (sc.px(from), sc.px(v));
                let at = c0 + if stacked_cols { 0.0 } else { place as f32 * (w + gap) };
                let alpha = (if hot.is_some_and(|h| h != i) { 150.0 } else { 255.0 } * styles[k].opacity.map_or(1.0, |o| o as f32 / 100.0)) as u8;
                let col = colour(k).alpha(alpha);
                let corner = c.bar_corner.map(|r| r * scale).unwrap_or((w * 0.22).min(px(5.0)));
                let (lo_p, hi_p) = (p0.min(p1), p0.max(p1));
                let len = (hi_p - lo_p).max(1.0);
                let rising = (v - from) >= 0.0 && !c.y.reversed;
                c.spots.push((if across { Rect::new(lo_p, at, lo_p + len, at + w) } else { Rect::new(at, lo_p, at + w, lo_p + len) }, k, i));
                if across {
                    s.round_rect(lo_p, at, len, (w - 1.0).max(1.0), if stacked_cols { 0.0 } else { corner.min(px(4.0)) }, col, false);
                } else if rising && !stacked_cols {
                    s.round_rect(at, lo_p, w, len, corner, col, true);
                } else {
                    s.fill_rect(at, lo_p, w, len, col);
                }
                // its error bar at its end (a stacked piece's top)
                if let Some(Some((mid, half))) = errors.get(k).and_then(|e| e.get(i)) {
                    let shift = v - value(i, k);
                    let (a, b) = (sc.px(mid + shift - half), sc.px(mid + shift + half));
                    if a.is_finite() && b.is_finite() {
                        error_bar(s, at + w / 2.0, a, b, (w * 0.3).clamp(px(3.0), px(8.0)));
                    }
                }
                if styles[k].values {
                    let shown_v = if c.stacked == Stack::Percent { v - b.max(0.0) } else { c.data.value(i, k) };
                    let words_v = label_words(k, i, &format_number(shown_v, &y_fmt(k), yt.step_for(shown_v)));
                    let tw = s.text_width(&words_v, false);
                    // a figure's own height (a line's has room above and below it): bars side by side may come as close
                    let th = s.text_height() * 0.6;
                    // written only where they do not run into a neighbour's: each bar's words have its own
                    // width and the gap to the next of its group (alone in a group, its whole slot); stacked,
                    // inside their piece. So a thousand thin bars show none rather than a smudge.
                    let room = if stacked_cols || s_n <= 1.0 { slot.max(w) } else { w + gap };
                    let place = match styles[k].value_at {
                        ValueAt::Center | ValueAt::InsideEnd | ValueAt::InsideBase => styles[k].value_at,
                        _ => ValueAt::Auto,
                    };
                    if place != ValueAt::Auto {
                        // inside the bar: at its middle, by its end (the value's end) or by its base
                        let (end, base) = (p1, p0);
                        let fits = if across { tw + px(4.0) <= len && th <= room } else { tw <= room && th + px(2.0) <= len };
                        if fits {
                            let toward = if end < base { 1.0 } else { -1.0 };
                            let near = |e: f32, inward: f32, extent: f32| if inward > 0.0 { (e + px(2.0), e + extent + px(4.0)) } else { (e - extent - px(4.0), e - px(2.0)) };
                            if across {
                                let (x0, x1) = match place {
                                    ValueAt::InsideEnd => near(end, toward, tw),
                                    ValueAt::InsideBase => near(base, -toward, tw),
                                    _ => (lo_p, lo_p + len),
                                };
                                s.text(&words_v, Rect::new(x0, at, x1, at + w), lk.muted, false, Across::Center, Down::Middle);
                            } else {
                                let lh = s.text_height();
                                let (y0, y1) = match place {
                                    ValueAt::InsideEnd => near(end, toward, lh),
                                    ValueAt::InsideBase => near(base, -toward, lh),
                                    _ => (lo_p, lo_p + len),
                                };
                                s.text(&words_v, Rect::new(at - px(8.0), y0, at + w + px(8.0), y1), lk.muted, false, Across::Center, Down::Middle);
                            }
                        }
                    } else if across && stacked_cols {
                        if tw + px(4.0) <= len && th <= room {
                            s.text(&words_v, Rect::new(lo_p, at, lo_p + len, at + w), lk.back, false, Across::Center, Down::Middle);
                        }
                    } else if across {
                        if th <= room {
                            s.text(&words_v, Rect::new(hi_p + px(4.0), at, hi_p + px(6.0) + tw, at + w), lk.muted, false, Across::Left, Down::Middle);
                        }
                    } else if tw <= room && (!stacked_cols || th <= len) {
                        let (y0, y1) = if stacked_cols { (lo_p, hi_p) } else { (lo_p - px(18.0), lo_p) };
                        s.text(&words_v, Rect::new(at - px(8.0), y0, at + w + px(8.0), y1), if stacked_cols { lk.back } else { lk.muted }, false, Across::Center, if stacked_cols { Down::Middle } else { Down::Bottom });
                    }
                }
            }
        }
        // their trends over them
        for &k in &cols {
            let t = trend_of(k);
            if t.len() > 1 {
                dashed(s, &t, colour(k).mix(lk.text, 0.3), (1.5 * scale).max(1.0), Dash::Dash.pattern(), scale);
            }
        }
    }

    // --- lines, areas, scatter points ---------------------------------------------------------
    let close = slot < px(16.0) || scatter;
    for k in (0..ns).filter(|k| shown[*k] && matches!(kinds[*k], Type::Line | Type::Area | Type::Scatter)) {
        let st = &styles[k];
        let sc = scale_of(k);
        let col = colour(k);
        let place = |v: f64| wrap.map_or(v, |w| yt.lo + (v - yt.lo).rem_euclid(w));
        let lo_i = i0.saturating_sub(1);
        let hi_i = (i1 + 1).min(n.saturating_sub(1));
        // the points, in pieces where values are missing (when asked) or a round is crossed
        let mut pieces: Vec<Vec<(f32, f32)>> = vec![Vec::new()];
        let mut points: Vec<(f32, f32, usize)> = Vec::new();
        let mut prev: Option<(f32, f64)> = None;
        let stacked_area = stackable(k) && kinds[k] == Type::Area;
        for i in lo_i..=hi_i {
            if i >= n {
                break;
            }
            let raw = if stacked_area { top_of(i, k) } else { value(i, k) };
            if !raw.is_finite() || (scatter && !along.xs.as_ref().is_some_and(|xs| xs[i].is_finite())) {
                if st.empty == Empty::Gap && pieces.last().is_some_and(|p| !p.is_empty()) {
                    pieces.push(Vec::new());
                    prev = None;
                }
                continue;
            }
            let v = place(raw);
            let x = pos(i);
            let y = sc.px(v);
            if let (Some(w), Some((x0, pv))) = (wrap, prev) {
                if (v - pv).abs() > w / 2.0 {
                    let (out, back, v2) = if v < pv { (yt.lo + w, yt.lo, v + w) } else { (yt.lo, yt.lo + w, v - w) };
                    let xc = x0 + (x - x0) * ((out - pv) / (v2 - pv)) as f32;
                    if let Some(last) = pieces.last_mut() {
                        last.push((xc, sc.px(out)));
                    }
                    pieces.push(vec![(xc, sc.px(back))]);
                }
            }
            if let Some(last) = pieces.last_mut() {
                last.push((x, y));
            }
            points.push((x, y, i));
            c.spots.push((Rect::new(x, y, x, y), k, i));
            prev = Some((x, v));
        }
        let width = st.width.map(|w| w * scale).unwrap_or(if close { scale.max(1.0) } else { (2.0 * scale).round().max(2.0) + 0.5 });
        let fill = st.fill.unwrap_or(kinds[k] == Type::Area);
        let opacity = |a: u8| st.opacity.map_or(a, |o| (o as f32 * 2.55) as u8);
        for piece in pieces.iter().filter(|p| p.len() > 1) {
            let mut line = piece.clone();
            if st.smooth {
                line = smooth(&line);
            } else if st.step {
                line = steps(&line);
            }
            if !st.smooth && !st.step {
                line = thin(line, plot.right - plot.left);
            }
            if fill && !scatter {
                if stacked_area {
                    // down to the series under it
                    let mut poly = line.clone();
                    for i in (lo_i..=hi_i).rev() {
                        let b = base_of(i, k);
                        if b.is_finite() && i < n {
                            poly.push((pos(i), sc.px(b)));
                        }
                    }
                    s.polygon(&poly, col.alpha(opacity(150)));
                } else {
                    let base = if c.y.log { plot.bottom } else { sc.px(crossing.clamp(sc.lo.min(sc.hi), sc.hi.max(sc.lo))) };
                    s.area(&line, base, plot.top, col.alpha(opacity(if ns > 1 { 70 } else { 110 })), 8);
                }
            }
            if !scatter && st.dash != Dash::None {
                dashed(s, &line, col, width, st.dash.pattern(), scale);
            }
        }
        // the marks: its own shape, the chart's (Markers), or small dots where there is room
        let m = st.marker.unwrap_or(if c.markers || scatter { Marker::nth(k) } else if slot >= px(16.0) && !close { Marker::Circle } else { Marker::None });
        if bubble {
            // a bubble's area as its size (the next column) is to the largest
            let most = (0..n).map(|i| c.data.value(i, k + 1)).filter(|v| v.is_finite() && *v > 0.0).fold(0.0, f64::max);
            // the largest no wider than a tenth of the plot (the room the axes keep at their ends)
            let biggest = px(24.0).min((plot.right - plot.left).min(plot.bottom - plot.top) / 10.0).max(px(3.0));
            for &(x, y, i) in &points {
                let z = c.data.value(i, k + 1);
                let rr = if most > 0.0 && z.is_finite() && z > 0.0 { (z / most).sqrt() as f32 * biggest } else { 0.0 }.max(px(3.0));
                s.dot(x, y, rr, col.alpha(if hot == Some(i) { 200 } else { 120 }));
                s.dot(x, y, px(1.5), col);
                c.spots.push((Rect::new(x - rr, y - rr, x + rr, y + rr), k, i));
            }
        } else if m != Marker::None && points.len() <= (plot.right - plot.left) as usize * 2 {
            let size = st.marker_size.map(|z| z * scale / 2.0).unwrap_or(if scatter { 3.5 * scale } else if c.markers { (slot * 0.2).clamp(1.5 * scale, 3.0 * scale).max(1.5) } else { px(3.0) - 0.5 });
            for &(x, y, _) in &points {
                if !close {
                    mark(s, x, y, size + scale, m, lk.back);
                }
                mark(s, x, y, size, m, col);
            }
        }
        if let Some(h) = hot.filter(|_| !scatter) {
            let v = place(if stacked_area { top_of(h, k) } else { value(h, k) });
            if v.is_finite() {
                s.dot(pos(h), sc.px(v), px(6.0), col.alpha(60));
                s.dot(pos(h), sc.px(v), px(4.0), col);
            }
        }
        // its error bars at its points (a stacked area's at its top)
        if let Some(errs) = errors.get(k).filter(|e| !e.is_empty()) {
            let cap = (slot * 0.2).clamp(px(3.0), px(8.0));
            for &(x, _, i) in &points {
                if let Some(Some((mid, half))) = errs.get(i) {
                    let shift = if stacked_area { top_of(i, k) - value(i, k) } else { 0.0 };
                    let (a, b) = (sc.px(place(mid + shift - half)), sc.px(place(mid + shift + half)));
                    if a.is_finite() && b.is_finite() {
                        error_bar(s, x, a, b, cap);
                    }
                }
            }
        }
        // its values written by its points (over them, unless placed), as many as there is room for
        if st.values && !points.is_empty() {
            let sample = label_words(k, points[0].2, &format_number(c.data.value(points[0].2, k), &y_fmt(k), yt.step_for(1.0)));
            let every = ((s.text_width(&sample, false) + px(6.0)) / slot.max(0.1)).ceil().max(1.0) as usize;
            for &(x, y, i) in points.iter().filter(|p| p.2 % every == 0) {
                let w = label_words(k, i, &format_number(c.data.value(i, k), &y_fmt(k), yt.step_for(c.data.value(i, k))));
                let tw = s.text_width(&w, false);
                let (at, across_, down) = match st.value_at {
                    ValueAt::Center => (Rect::new(x - tw / 2.0 - px(4.0), y - px(9.0), x + tw / 2.0 + px(4.0), y + px(9.0)), Across::Center, Down::Middle),
                    ValueAt::Left => (Rect::new(x - tw - px(10.0), y - px(9.0), x - px(5.0), y + px(9.0)), Across::Right, Down::Middle),
                    ValueAt::Right => (Rect::new(x + px(5.0), y - px(9.0), x + tw + px(10.0), y + px(9.0)), Across::Left, Down::Middle),
                    ValueAt::Below => (Rect::new(x - tw / 2.0 - px(30.0), y + px(4.0), x + tw / 2.0 + px(30.0), y + px(20.0)), Across::Center, Down::Top),
                    _ => (Rect::new(x - tw / 2.0 - px(30.0), y - px(20.0), x + tw / 2.0 + px(30.0), y - px(4.0)), Across::Center, Down::Bottom),
                };
                s.text(&w, at, col, false, across_, down);
            }
        }
        // its trend
        let trend: Vec<(f32, f32)> = trend_of(k);
        if trend.len() > 1 {
            dashed(s, &trend, col.mix(lk.text, 0.3), (1.5 * scale).max(1.0), Dash::Dash.pattern(), scale);
        }
    }
    s.clip(None);

    // --- lines across, in front ----------------------------------------------------------------
    for m in c.marks.iter().filter(|m| m.to.is_none()) {
        let p = if m.along_x { if m.names.is_some() { m.names.as_ref().and_then(|(a, _)| c.data.labels.iter().position(|l| l.trim() == a.trim())).map(pos) } else { x_of_mark(m.from) } } else { Some(if m.y2 && use_y2 { y2s.px(m.from) } else { ys.px(m.from) }) };
        let Some(p) = p else { continue };
        let vertical = m.along_x != across;
        if vertical {
            if p < plot.left - 0.5 || p > plot.right + 0.5 {
                continue;
            }
            dashed(s, &[(p, plot.top), (p, plot.bottom)], m.color, (1.5 * scale).max(1.0), Dash::Dash.pattern(), scale);
            if !m.text.is_empty() {
                let tw = s.text_width(&m.text, false);
                s.text(&m.text, Rect::new(p + px(4.0), plot.top, p + px(4.0) + tw + 2.0, plot.top + px(18.0)), m.color, false, Across::Left, Down::Middle);
            }
        } else {
            if p < plot.top - 0.5 || p > plot.bottom + 0.5 {
                continue;
            }
            dashed(s, &[(plot.left, p), (plot.right, p)], m.color, (1.5 * scale).max(1.0), Dash::Dash.pattern(), scale);
            if !m.text.is_empty() {
                s.text(&m.text, Rect::new(plot.left, p - px(18.0), plot.right - px(4.0), p - px(2.0)), m.color, false, Across::Right, Down::Bottom);
            }
        }
    }

    // --- at run time: what is being chosen to zoom into, the crosshair -----------------------
    if let Some(d) = c.drag.filter(|d| !d.pan) {
        let (x0, x1) = (d.start.0.min(d.now.0), d.start.0.max(d.now.0));
        let (y0, y1) = (d.start.1.min(d.now.1), d.start.1.max(d.now.1));
        let by_x = matches!(c.zoom, Zoom::X | Zoom::XY) != across;
        let by_y = matches!(c.zoom, Zoom::Y | Zoom::XY) != across;
        let (x0, x1) = if by_x { (x0.max(plot.left), x1.min(plot.right)) } else { (plot.left, plot.right) };
        let (y0, y1) = if by_y || c.zoom == Zoom::XY { (y0.max(plot.top), y1.min(plot.bottom)) } else { (plot.top, plot.bottom) };
        s.fill_rect(x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0), lk.palette[0].alpha(40));
        for (a, b) in [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))] {
            s.line(&[a, b], lk.palette[0].alpha(160), 1.0);
        }
    }
    if c.crosshair {
        if let Some((mx, my)) = c.pointer.filter(|(x, y)| *x >= plot.left && *x <= plot.right && *y >= plot.top && *y <= plot.bottom) {
            let line_c = lk.text.alpha(110);
            dashed(s, &[(mx, plot.top), (mx, plot.bottom)], line_c, 1.0, Dash::Dash.pattern(), scale);
            dashed(s, &[(plot.left, my), (plot.right, my)], line_c, 1.0, Dash::Dash.pattern(), scale);
            // the value where the pointer is, on the value axis
            let (val_p, cat_p) = if across { (mx, my) } else { (my, mx) };
            let v = ys.value(val_p);
            let w = format_number(v, &c.y.format, yt.step_for(v) / 10.0);
            let tw = s.text_width(&w, false) + px(10.0);
            let tag = |s: &mut dyn Surface, x: f32, y: f32, w: &str, tw: f32| {
                s.round_rect(x, y, tw, px(18.0), px(3.0), lk.text.alpha(200), false);
                s.text(w, Rect::new(x, y, x + tw, y + px(18.0)), lk.back, false, Across::Center, Down::Middle);
            };
            if across {
                tag(s, mx - tw / 2.0, plot.bottom + px(2.0), &w, tw);
            } else {
                tag(s, (plot.left - tw - px(2.0)).max(all.left), my - px(9.0), &w, tw);
            }
            let cat = along.value(cat_p);
            let cw = match &along.xs {
                Some(_) => format_number(cat, if x_times && c.x.format.is_empty() { "HH:mm:ss" } else { &c.x.format }, 0.01),
                None => c.data.labels.get(cat.round().clamp(0.0, n.saturating_sub(1) as f64) as usize).cloned().unwrap_or_default(),
            };
            if !cw.is_empty() {
                let cwid = s.text_width(&cw, false) + px(10.0);
                if across {
                    tag(s, (plot.left - cwid - px(2.0)).max(all.left), my - px(9.0), &cw, cwid);
                } else {
                    tag(s, mx - cwid / 2.0, plot.bottom + px(2.0), &cw, cwid);
                }
            }
        }
    }

    // --- the box with the values under the mouse ---------------------------------------------
    if let Some(k) = hot {
        let rows: Vec<(String, String, Rgba)> = if candle {
            let heads = ["Open", "High", "Low", "Close", "Volume"];
            let col = if c.data.value(k, 3) >= c.data.value(k, 0) { c.up } else { c.down };
            let cols = if c.volume { 5 } else { 4 };
            (0..cols).map(|i| (c.data.headers.get(i + 1).cloned().unwrap_or_else(|| words(heads[i])), format_number(c.data.value(k, i), if c.tooltip_format.is_empty() { &c.y.format } else { &c.tooltip_format }, yt.step_for(1.0).min(1.0) / 10.0), col)).collect()
        } else {
            (0..ns)
                .filter(|j| shown[*j] || (is_size(*j) && shown[*j - 1]))
                .map(|j| {
                    let name = if styles[j].legend_text.is_empty() { names[j].clone() } else { styles[j].legend_text.clone() };
                    let v = c.data.value(k, j);
                    // TooltipFormat over the series' own and the axis'
                    let fmt = if is_size(j) { String::new() } else if !c.tooltip_format.is_empty() { c.tooltip_format.clone() } else { y_fmt(j) };
                    (name, format_number(v, &fmt, yt.step_for(v)), colour(if is_size(j) { j - 1 } else { j }))
                })
                .collect()
        };
        let heading = c.data.labels[k].clone();
        let at = if across { ((plot.left + plot.right) / 2.0).round() } else { pos(k).trunc() };
        tip(s, all, scale, lk, at, plot, &heading, &rows);
    }
    c.along = Some(along);
    c.y2scale = use_y2.then_some(y2s);
}

trait MaxOrder {
    fn max_order(self) -> Self;
}

impl MaxOrder for (f64, f64) {
    /// The two in order, never closer than a hair.
    fn max_order(self) -> (f64, f64) {
        let (a, b) = if self.0 <= self.1 { self } else { (self.1, self.0) };
        if b - a < 1e-9 {
            (a, a + 1e-9)
        } else {
            (a, b)
        }
    }
}
