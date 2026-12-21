//! Charts round a compass (a client project's request 2, for a helideck's wind screen as the old wind
//! had it):
//! - [`Type::Compass`]: a dial 0-360, north at the top, turning clockwise, a tick every 10 degrees,
//!   N E S W (the program's words: เหนือ ออก ใต้ ตก). One needle for each series, from the last row
//!   (now, the 2-minute mean, the 10-minute mean), each in its colour; a series with no value there
//!   has no needle (never one pointing at 0). The first needle's bearing in three digits (`007°`)
//!   in the middle, the last row's label under it (the program puts the speed there). Bearings in
//!   [`Chart::sectors`] shaded (where no helicopter may land).
//! - [`Type::Windrose`]: each row an observation, its direction then its speed; [`Chart::directions`]
//!   sectors (16 or 36), the sector at north centred on 0 so 359 and 001 fall together; each
//!   stacked by speed ([`Chart::bins`]: 0-5, 5-10, 10-20, above 20), as long as its share of the
//!   time; calm (below [`Chart::calm`]) in the middle, its share written.
//!
//! Both stay round however the chart is sized, and draw the dial with no data at all. The work
//! grows with the rows, once.

use crate::{nice_step, Across, Chart, Down, Look, Rect, Rgba, Surface, Type, DOWN};

/// A bearing (0 north, clockwise) as [`Surface::pie`]'s angle (0 at the right, clockwise).
fn pie_angle(bearing: f32) -> f32 {
    bearing - 90.0
}

/// A point `d` from the middle (`cx`, `cy`) toward `bearing`.
fn toward(cx: f32, cy: f32, bearing: f32, d: f32) -> (f32, f32) {
    let a = pie_angle(bearing).to_radians();
    (cx + a.cos() * d, cy + a.sin() * d)
}

/// What a wind rose counts from its rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rose {
    /// For each sector (from north, clockwise), the observations in each speed band.
    pub counts: Vec<Vec<usize>>,
    /// Below the calm speed (no direction counted).
    pub calm: usize,
    /// Every observation with a direction and (when the table has speeds) a speed.
    pub total: usize,
}

impl Rose {
    /// Sector `i`'s share of the time in band `b` and below, in percent.
    pub fn percent_to(&self, i: usize, b: usize) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        self.counts[i][..=b].iter().sum::<usize>() as f64 * 100.0 / self.total as f64
    }
    /// The calm share in percent.
    pub fn calm_percent(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.calm as f64 * 100.0 / self.total as f64
        }
    }
}

/// Bearings from a line of words: `120-200, 300-330` (a range may cross north: `350-10`).
pub fn parse_sectors(s: &str) -> Vec<(f64, f64)> {
    s.split([',', ';', ' '])
        .filter_map(|part| {
            let (a, b) = part.trim().split_once('-')?;
            let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
            (a.is_finite() && b.is_finite()).then_some((a.rem_euclid(360.0), b.rem_euclid(360.0)))
        })
        .collect()
}

/// The Beaufort scale's edges in knots: calm below 1, then 1-4, 4-7 ... 56-64 and 64 up (the old
/// wind screen's rose bands).
pub const BEAUFORT: [f64; 11] = [4.0, 7.0, 11.0, 17.0, 22.0, 28.0, 34.0, 41.0, 48.0, 56.0, 64.0];

/// Numbers from a line of words, in order, each above the one before: `5, 10, 20`; `beaufort`:
/// [`BEAUFORT`].
pub fn parse_bins(s: &str) -> Vec<f64> {
    if s.trim().eq_ignore_ascii_case("beaufort") {
        return BEAUFORT.to_vec();
    }
    let mut v: Vec<f64> = s.split([',', ';', ' ']).filter_map(|p| p.trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0).collect();
    v.sort_by(f64::total_cmp);
    v.dedup();
    v
}

/// Speed band `b`'s colour among `count`: from cool (slow) to hot (fast), any number of them, so
/// the eye reads the speed from the colour (cyan, green, yellow, orange, red, then darker).
pub fn band_colour(b: usize, count: usize) -> Rgba {
    let t = if count <= 1 { 0.0 } else { b as f32 / (count - 1) as f32 };
    let hue = 195.0 * (1.0 - t);
    let (sat, val) = (0.8, 0.92 - 0.3 * (t - 0.75).max(0.0) / 0.25);
    let c = val * sat;
    let h = hue / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, bl) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        _ => (0.0, x, c),
    };
    let m = val - c;
    let v = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgba::rgb(v(r), v(g), v(bl))
}

impl Chart {
    /// The speed bands' upper edges (the last band is above the last edge): 5, 10, 20 unless set.
    pub fn speed_bins(&self) -> Vec<f64> {
        if self.bins.is_empty() {
            vec![5.0, 10.0, 20.0]
        } else {
            self.bins.clone()
        }
    }

    /// Below this speed the wind is calm: 1 unless set (0: never calm).
    pub fn calm_limit(&self) -> f64 {
        self.calm.unwrap_or(1.0).max(0.0)
    }

    /// The wind rose's sectors: 16 unless set, between 4 and 72.
    pub fn sector_count(&self) -> usize {
        if self.directions == 0 {
            16
        } else {
            self.directions.clamp(4, 72)
        }
    }

    /// Each needle: its series and bearing, from the last row; a series with no value has none.
    pub fn needles(&self) -> Vec<(usize, f64)> {
        let Some(last) = self.data.values.len().checked_sub(1) else { return Vec::new() };
        (0..self.data.series().len()).filter_map(|k| Some(self.data.value(last, k)).filter(|v| v.is_finite()).map(|v| (k, v.rem_euclid(360.0)))).collect()
    }

    /// The rows counted for a wind rose: the first series is the direction, the second the speed
    /// (none: every observation in the first band).
    pub fn rose(&self) -> Rose {
        let n = self.sector_count();
        let bins = self.speed_bins();
        let calm = self.calm_limit();
        let has_speed = self.data.series().len() > 1;
        let mut r = Rose { counts: vec![vec![0; bins.len() + 1]; n], calm: 0, total: 0 };
        let width = 360.0 / n as f64;
        for row in 0..self.data.values.len() {
            let dir = self.data.value(row, 0);
            let speed = if has_speed { self.data.value(row, 1) } else { 0.0 };
            if !dir.is_finite() || !speed.is_finite() || speed < 0.0 {
                continue;
            }
            r.total += 1;
            if has_speed && speed < calm {
                r.calm += 1;
                continue;
            }
            // the sector at north is centred on 0: 359 and 1 together
            let i = (((dir.rem_euclid(360.0) + width / 2.0) / width).floor() as usize) % n;
            let b = bins.iter().position(|edge| speed < *edge).unwrap_or(bins.len());
            r.counts[i][b] += 1;
        }
        r
    }

    /// The dial's place under `top` in `r`: its middle and radius, round however `r` is sized.
    fn dial(r: Rect, top: f32, pad: f32, margin: f32) -> (f32, f32, f32) {
        let (w, h) = (r.right - r.left - 2.0 * pad, r.bottom - top - pad);
        let rad = (w.min(h) / 2.0 - margin).max(4.0);
        ((r.left + r.right) / 2.0, top + h / 2.0, rad)
    }

    /// N E S W round the dial at `d` from the middle, in the program's words.
    fn cardinals(s: &mut dyn Surface, cx: f32, cy: f32, d: f32, c: Rgba, words: &dyn Fn(&str) -> String) {
        let th = s.text_height();
        for (b, w) in [(0.0, "N"), (90.0, "E"), (180.0, "S"), (270.0, "W")] {
            let (x, y) = toward(cx, cy, b, d);
            let t = words(w);
            let tw = s.text_width(&t, true) + 4.0;
            s.text(&t, Rect::new(x - tw / 2.0, y - th / 2.0, x + tw / 2.0, y + th / 2.0), c, true, Across::Center, Down::Middle);
        }
    }

    pub(crate) fn draw_compass(&mut self, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look, colour: &dyn Fn(usize) -> Rgba, words: &dyn Fn(&str) -> String) {
        let px = |v: i32| (v as f32 * scale).round();
        let (cx, cy, rad) = Chart::dial(r, top, px(12), px(2));
        self.center = (cx, cy, rad);
        // the face and its rim
        s.dot(cx, cy, rad, lk.axis);
        s.dot(cx, cy, rad - px(2).max(1.0), lk.card);
        // where no helicopter may land
        let shade = rad - px(3);
        for &(a, b) in &self.sectors {
            let sweep = (b - a).rem_euclid(360.0) as f32;
            if sweep > 0.0 {
                s.pie(cx - shade, cy - shade, 2.0 * shade, pie_angle(a as f32), sweep, DOWN.alpha(56), Rgba::default(), 0.0);
            }
        }
        // a tick every 10 degrees, longer every 30
        for k in 0..36 {
            let b = k as f32 * 10.0;
            let inner = if k % 3 == 0 { rad * 0.84 } else { rad * 0.9 };
            s.line(&[toward(cx, cy, b, inner), toward(cx, cy, b, rad * 0.96)], if k % 3 == 0 { lk.text } else { lk.muted }, if k % 9 == 0 { px(2) } else { px(1).max(1.0) });
        }
        Chart::cardinals(s, cx, cy, rad * 0.72, lk.text, words);
        // the needles: the first on top, longest and widest
        let needles = self.needles();
        for &(k, b) in needles.iter().rev() {
            let (len, w) = if k == 0 { (rad * 0.86, 10.0) } else { (rad * 0.74, 7.0) };
            s.pie(cx - len, cy - len, 2.0 * len, pie_angle(b as f32) - w / 2.0, w, colour(k), lk.card, px(1));
        }
        // the middle: the first needle's bearing in three digits, the last row's label under it
        let hub = rad * 0.44;
        s.dot(cx, cy, hub, lk.card);
        let first = needles.iter().find(|(k, _)| *k == 0).map(|(_, b)| *b);
        let digits = first.map(|b| format!("{:03.0}°", b.round().rem_euclid(360.0))).unwrap_or_else(|| "---".into());
        let big = (rad * 0.3).max(px(10));
        let col = if first.is_some() { colour(0) } else { lk.muted };
        s.big_text(&digits, Rect::new(cx - hub, cy - big * 0.75, cx + hub, cy + big * 0.35), col, true, big);
        if let Some(label) = self.data.labels.last().filter(|l| !l.is_empty()) {
            let th = s.text_height();
            s.text(label, Rect::new(cx - hub, cy + big * 0.4, cx + hub, cy + big * 0.4 + th), lk.text, false, Across::Center, Down::Top);
        }
    }

    pub(crate) fn draw_windrose(&mut self, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look, colour: &dyn Fn(usize) -> Rgba, words: &dyn Fn(&str) -> String) {
        let px = |v: i32| (v as f32 * scale).round();
        let rose = self.rose();
        let bins = self.speed_bins();
        let n = rose.counts.len();
        let th = s.text_height();
        let _ = colour;
        let bands = bins.len() + 1;
        let colour = |b: usize| band_colour(b, bands);
        // the legend: each speed band's colour (from the calm speed up), then the calm share; beside
        // the rose, fastest on top, as the old wind screen had it, when there is room; else a row on top
        let mut top = top;
        let mut dial_r = r;
        if self.legend {
            let show = |v: f64| crate::show_number(v, if v.fract() == 0.0 { 1.0 } else { 0.1 });
            let calm = self.calm_limit();
            let mut names: Vec<(String, Rgba)> = (0..bands)
                .map(|b| {
                    let name = match b {
                        0 if calm > 0.0 && calm < bins[0] => format!("{}–{}", show(calm), show(bins[0])),
                        0 => format!("< {}", show(bins[0])),
                        b if b == bins.len() => format!("> {}", show(bins[b - 1])),
                        b => format!("{}–{}", show(bins[b - 1]), show(bins[b])),
                    };
                    (name, colour(b))
                })
                .collect();
            let calm_words = format!("{}: {:.0}%", words("Calm"), rose.calm_percent());
            let heading = self.data.series().get(1).cloned().unwrap_or_else(|| words("Wind"));
            let sw = px(10);
            let extra = [s.text_width(&calm_words, false), s.text_width(&heading, true)];
            let col_w = names.iter().map(|(n, _)| s.text_width(n, false)).collect::<Vec<_>>().into_iter().chain(extra).fold(0.0f32, f32::max) + sw + px(16);
            let row = th.max(px(16));
            let rows_h = row * (names.len() as f32 + 2.0);
            let (w, h) = (r.right - r.left, r.bottom - top);
            if w - col_w - px(12) >= h.min(w) * 0.75 && rows_h <= h {
                // a column at the right, the rose in what is left
                let x = r.right - px(12) - col_w;
                dial_r = Rect::new(r.left, r.top, x, r.bottom);
                let mut y = top + (h - rows_h) / 2.0;
                s.text(&heading, Rect::new(x, y, r.right - px(4), y + row), lk.text, true, Across::Left, Down::Middle);
                y += row;
                names.reverse();
                for (name, col) in &names {
                    s.dot(x + sw / 2.0, y + row / 2.0, sw / 2.0, *col);
                    s.text(name, Rect::new(x + sw + px(6), y, r.right - px(4), y + row), lk.text, false, Across::Left, Down::Middle);
                    y += row;
                }
                s.text(&calm_words, Rect::new(x, y, r.right - px(4), y + row), lk.text, false, Across::Left, Down::Middle);
            } else {
                names.push((calm_words, lk.muted));
                top = self.legend_row(s, r, top, scale, lk, &names);
            }
        }
        let (cx, cy, rad) = Chart::dial(dial_r, top, px(12), th + px(4));
        self.center = (cx, cy, rad);
        // the rings at round shares of the time, the longest sector inside the outer ring
        let most = (0..n).map(|i| rose.percent_to(i, bins.len())).fold(0.0f64, f64::max);
        let step = nice_step(most.max(1.0), 4.0);
        let outer = ((most / step).ceil() * step).max(step);
        let inner = rad * 0.12;
        let r_of = |pct: f64| inner + (pct / outer) as f32 * (rad - inner);
        s.dot(cx, cy, rad, lk.card);
        let rings = ((outer / step).round() as usize).min(20);
        for k in (1..=rings).rev() {
            let rr = r_of(step * k as f64);
            s.dot(cx, cy, rr, lk.grid);
            s.dot(cx, cy, rr - 1.0, lk.card);
        }
        for k in 0..8 {
            let b = k as f32 * 45.0;
            s.line(&[toward(cx, cy, b, inner), toward(cx, cy, b, rad)], lk.grid, 1.0);
        }
        // each sector's bands, the fastest outside: drawn longest first, each from the middle
        let width = 360.0 / n as f32;
        for i in 0..n {
            let b0 = i as f32 * width;
            for b in (0..=bins.len()).rev() {
                let pct = rose.percent_to(i, b);
                if pct <= 0.0 || rose.counts[i][b] == 0 && b > 0 && rose.percent_to(i, b - 1) == pct {
                    continue;
                }
                let rr = r_of(pct);
                s.pie(cx - rr, cy - rr, 2.0 * rr, pie_angle(b0) - width * 0.45, width * 0.9, colour(b), lk.card, 1.0);
            }
        }
        // calm in the middle
        s.dot(cx, cy, inner, lk.card);
        s.dot(cx, cy, inner, lk.muted.alpha(60));
        // the rings' shares along north-east, and N E S W outside
        for k in 1..=rings {
            let (x, y) = toward(cx, cy, 22.5, r_of(step * k as f64));
            let t = format!("{}%", crate::show_number(step * k as f64, step));
            let tw = s.text_width(&t, false);
            // on a pale chip, so a wedge under it does not hide it
            s.round_rect(x + 1.0, y - th, tw + 6.0, th, px(3), lk.card.alpha(210), false);
            s.text(&t, Rect::new(x + 2.0, y - th, x + 6.0 + tw, y), lk.muted, false, Across::Left, Down::Bottom);
        }
        Chart::cardinals(s, cx, cy, rad + th * 0.5 + px(4), lk.text, words);
        if rose.total == 0 {
            s.text(&words("No data yet"), Rect::new(cx - rad, cy + inner + px(4), cx + rad, cy + inner + px(4) + th), lk.muted, false, Across::Center, Down::Top);
        }
    }

    /// A helideck seen from above, as the old wind screen's "wind sock (instant)": a green octagon
    /// with a grey rim, a yellow ring, the H turned by [`Chart::heading`], and the wind sock on its
    /// mast in the middle, striped orange and white, blowing away from where the wind comes from
    /// (the last row's first series); longer the stronger the wind (its second series, full at 10
    /// knots), 0.6 of its length in calm air. No direction: no sock.
    pub(crate) fn draw_windsock(&mut self, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look, words: &dyn Fn(&str) -> String) {
        let px = |v: i32| (v as f32 * scale).round();
        let _ = words;
        let (cx, cy, rad) = Chart::dial(r, top, px(12), px(2));
        self.center = (cx, cy, rad);
        let octagon = |d: f32| -> Vec<(f32, f32)> { (0..8).map(|k| toward(cx, cy, 22.5 + k as f32 * 45.0, d)).collect() };
        s.polygon(&octagon(rad), Rgba::rgb(0x8a, 0x8f, 0x8c));
        s.polygon(&octagon(rad * 0.9), Rgba::rgb(0x0b, 0x7a, 0x3b));
        // the touchdown ring and the H, turned as the platform heads
        s.dot(cx, cy, rad * 0.5, Rgba::rgb(0xf2, 0xe6, 0x1f));
        s.dot(cx, cy, rad * 0.4, Rgba::rgb(0x0b, 0x7a, 0x3b));
        let turn = self.heading as f32;
        let at = |x: f32, y: f32| {
            // (x across, y down) in the H's own frame, turned by `turn` round the middle
            let a = turn.to_radians();
            (cx + x * a.cos() - y * a.sin(), cy + x * a.sin() + y * a.cos())
        };
        let (hw, hh, bar) = (rad * 0.2, rad * 0.27, rad * 0.075);
        let white = Rgba::rgb(255, 255, 255);
        for (x0, y0, x1, y1) in [(-hw, -hh, -hw + bar, hh), (hw - bar, -hh, hw, hh), (-hw, -bar / 2.0, hw, bar / 2.0)] {
            s.polygon(&[at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)], white);
        }
        // the sock: from the mast, downwind
        let Some(last) = self.data.values.len().checked_sub(1) else { return };
        let dir = self.data.value(last, 0);
        if !dir.is_finite() {
            return;
        }
        let speed = self.data.value(last, 1);
        let k = if speed.is_finite() { (speed / 10.0).clamp(0.6, 1.0) as f32 } else { 1.0 };
        let to = dir.rem_euclid(360.0) as f32 + 180.0;
        let len = rad * 0.62 * k;
        let (w0, w1) = (rad * 0.13, rad * 0.07);
        let side = |b: f32, d: f32, w: f32| {
            let (x, y) = toward(cx, cy, b, d);
            let a = pie_angle(b + 90.0).to_radians();
            ((x + a.cos() * w / 2.0, y + a.sin() * w / 2.0), (x - a.cos() * w / 2.0, y - a.sin() * w / 2.0))
        };
        let parts = 5;
        for p in 0..parts {
            let (t0, t1) = (p as f32 / parts as f32, (p + 1) as f32 / parts as f32);
            let (a0, b0) = side(to, len * t0, w0 + (w1 - w0) * t0);
            let (a1, b1) = side(to, len * t1, w0 + (w1 - w0) * t1);
            let c = if p % 2 == 0 { Rgba::rgb(0xf2, 0x6b, 0x1d) } else { Rgba::rgb(0xff, 0xf4, 0xe8) };
            s.polygon(&[a0, a1, b1, b0], c);
        }
        // its ring on the mast
        let (m0, m1) = side(to, 0.0, w0);
        s.line(&[m0, m1], lk.text, px(2));
        s.dot(cx, cy, px(3), lk.text);
    }

    /// A row of colour marks and names across the top; gives the top under it.
    pub(crate) fn legend_row(&self, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look, names: &[(String, Rgba)]) -> f32 {
        let px = |v: i32| (v as f32 * scale).round();
        let pad = px(12);
        let mut x = r.left + pad;
        let sw = px(10);
        for (name, col) in names {
            let w = s.text_width(name, false);
            if x + sw + px(6) + w > r.right - pad {
                break;
            }
            let cy = top + px(9);
            s.round_rect(x, cy - (sw / 2.0).floor(), sw, sw, px(3), *col, false);
            s.text(name, Rect::new(x + sw + px(6), top, x + sw + px(6) + w + 2.0, top + px(18)), lk.muted, false, Across::Left, Down::Middle);
            x += sw + px(6) + w + px(18);
        }
        top + px(26)
    }

    /// Whether this chart is drawn round a compass.
    pub fn dial_kind(&self) -> bool {
        matches!(self.kind, Type::Compass | Type::Windrose | Type::Windsock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Data;

    #[test]
    fn a_rose_counts_by_sector_speed_and_calm() {
        let mut c = Chart::new();
        c.kind = Type::Windrose;
        // 359 and 001 in the north sector; 0.5 knots calm; a missing speed skipped
        c.data = Data::parse("Time, Dir, Speed\na, 359, 3\nb, 1, 7\nc, 90, 25\nd, 45, 0.5\ne, 180, \nf, 191, 12");
        let r = c.rose();
        assert_eq!((r.total, r.calm, r.counts.len()), (5, 1, 16));
        assert_eq!(r.counts[0], [1, 1, 0, 0], "north: one below 5, one 5-10");
        assert_eq!(r.counts[4], [0, 0, 0, 1], "east: above 20");
        assert_eq!(r.counts[8], [0, 0, 1, 0], "191 is in the south sector (168.75-191.25)");
        assert_eq!(r.calm_percent(), 20.0);
        assert_eq!(r.percent_to(0, 3), 40.0);
        // 36 sectors, bands of the program's own, calm off
        c.directions = 36;
        c.bins = parse_bins("10; 30 , 20");
        assert_eq!(c.bins, [10.0, 20.0, 30.0]);
        c.calm = Some(0.0);
        let r = c.rose();
        assert_eq!((r.total, r.calm, r.counts.len(), r.counts[0].len()), (5, 0, 36, 4));
        assert_eq!(r.counts[0], [2, 0, 0, 0]);
        assert_eq!(r.counts[9], [0, 0, 1, 0], "90 at 25: the third band");
    }

    #[test]
    fn needles_come_from_the_last_row_and_none_points_at_zero_for_nothing() {
        let mut c = Chart::new();
        c.kind = Type::Compass;
        c.data = Data::parse("Speed, Now, 2-min, 10-min\n5.3 kn, 7, 368, ");
        assert_eq!(c.needles(), [(0, 7.0), (1, 8.0)]);
        assert_eq!(parse_sectors("120-200, 350-10, x-3, 5"), [(120.0, 200.0), (350.0, 10.0)]);
    }

    /// A surface that keeps what was drawn: pies' angles, words, big words.
    #[derive(Default)]
    struct Keep {
        pies: Vec<(f32, f32, f32, f32, Rgba)>,
        words: Vec<String>,
        big: Vec<(String, f32)>,
        dots: Vec<(f32, f32, f32)>,
    }

    impl Surface for Keep {
        fn fill_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: Rgba) {}
        fn round_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: bool) {}
        fn line(&mut self, _: &[(f32, f32)], _: Rgba, _: f32) {}
        fn area(&mut self, _: &[(f32, f32)], _: f32, _: f32, _: Rgba, _: u8) {}
        fn dot(&mut self, x: f32, y: f32, r: f32, _: Rgba) {
            self.dots.push((x, y, r));
        }
        fn pie(&mut self, x: f32, _: f32, d: f32, start: f32, sweep: f32, c: Rgba, _: Rgba, _: f32) {
            self.pies.push((x, d, start, sweep, c));
        }
        fn text(&mut self, s: &str, _: Rect, _: Rgba, _: bool, _: Across, _: Down) {
            self.words.push(s.to_string());
        }
        fn big_text(&mut self, s: &str, _: Rect, _: Rgba, _: bool, size: f32) {
            self.big.push((s.to_string(), size));
        }
        fn text_width(&mut self, s: &str, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn text_height(&mut self) -> f32 {
            16.0
        }
    }

    fn look() -> Look {
        Look::from_theme(Rgba::rgb(255, 255, 255), Rgba::rgb(27, 27, 27), None, None, None, false)
    }

    fn thai(w: &str) -> String {
        match w {
            "N" => "เหนือ",
            "E" => "ออก",
            "S" => "ใต้",
            "W" => "ตก",
            "Calm" => "ลมสงบ",
            w => w,
        }
        .into()
    }

    #[test]
    fn a_compass_draws_its_needles_digits_and_no_fly_sector() {
        let mut c = Chart::new();
        c.kind = Type::Compass;
        c.sectors = vec![(120.0, 200.0)];
        c.data = Data::parse("Speed, Now, 2-min\n5.31 kn, 7, 9");
        let mut s = Keep::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 400.0, 300.0), 1.0, &look(), &thai);
        // the sector from 120 (pie angle 30) for 80 degrees
        assert!(s.pies.iter().any(|p| p.2 == 30.0 && p.3 == 80.0), "{:?}", s.pies);
        // the first needle at 7 degrees (pie -83), 10 wide, drawn last (on top)
        let last = s.pies.last().unwrap();
        assert_eq!((last.2, last.3), (7.0 - 90.0 - 5.0, 10.0));
        assert_eq!(s.big[0].0, "007°");
        for w in ["เหนือ", "ออก", "ใต้", "ตก", "5.31 kn"] {
            assert!(s.words.iter().any(|x| x == w), "{w}: {:?}", s.words);
        }
        // round however it is sized: the face's radius from the shorter side
        let (_, _, rad) = c.center;
        // the legend of its two needles takes 26 at the top
        assert_eq!(rad, (300.0 - 24.0 - 26.0) / 2.0 - 2.0);
        let mut s = Keep::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 200.0, 600.0), 1.0, &look(), &thai);
        assert_eq!(c.center.2, (200.0 - 24.0) / 2.0 - 2.0);
        // nothing yet: the dial, no needle, three dashes
        let mut e = Chart::new();
        e.kind = Type::Compass;
        e.data = Data::parse("Speed, Now");
        let mut s = Keep::default();
        e.draw(&mut s, Rect::new(0.0, 0.0, 300.0, 300.0), 1.0, &look(), &thai);
        assert!(s.pies.is_empty() && s.big[0].0 == "---" && !s.words.contains(&"No data yet".to_string()));
        // tiny and huge places do not panic
        for (w, h) in [(0.0, 0.0), (3.0, 500.0), (5000.0, 4000.0)] {
            c.draw(&mut Keep::default(), Rect::new(0.0, 0.0, w, h), 2.0, &look(), &thai);
        }
    }

    #[test]
    fn a_windrose_stacks_its_bands_with_calm_in_the_middle() {
        let mut c = Chart::new();
        c.kind = Type::Windrose;
        c.data = Data::parse("Time, Dir, Speed\na, 0, 3\nb, 0, 7\nc, 90, 25\nd, 45, 0.5");
        let mut s = Keep::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 500.0, 400.0), 1.0, &look(), &thai);
        // north: band 2 (5-10) drawn first and longer, then band 1 over it; east: the last band alone
        let north: Vec<_> = s.pies.iter().filter(|p| p.2 == -90.0 - 22.5 * 0.45 * 1.0 && (p.3 - 22.5 * 0.9).abs() < 1e-3).collect();
        assert_eq!(north.len(), 2, "{:?}", s.pies);
        assert!(north[0].1 > north[1].1, "the faster band outside");
        // beside the rose as the old wind screen: the speed's name, the fastest band first, calm last
        let at = |w: &str| s.words.iter().position(|x| x == w).unwrap_or_else(|| panic!("{w}: {:?}", s.words));
        assert!(at("Speed") < at("> 20") && at("> 20") < at("10–20") && at("5–10") < at("1–5") && at("1–5") < at("ลมสงบ: 25%"));
        assert!(c.center.0 < 250.0, "the rose moved left of the legend: {:?}", c.center);
        // narrow: the legend is a row on top instead
        let mut s = Keep::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 300.0, 400.0), 1.0, &look(), &thai);
        assert_eq!(c.center.0, 150.0);
        // no data: the rings and a word, no wedges
        let mut e = Chart::new();
        e.kind = Type::Windrose;
        let mut s = Keep::default();
        e.draw(&mut s, Rect::new(0.0, 0.0, 300.0, 300.0), 1.0, &look(), &thai);
        assert!(s.pies.is_empty() && s.words.contains(&"No data yet".to_string()));
    }

    /// The old wind screen's rose: Beaufort's bands in knots, calm below 1, twelve colours from cool to hot.
    #[test]
    fn beaufort_bands_and_their_colours() {
        let mut c = Chart::new();
        c.kind = Type::Windrose;
        c.bins = parse_bins(" Beaufort ");
        assert_eq!(c.bins.len(), 11);
        c.data = Data::parse("Time, Dir, Speed (kn)\na, 10, 0.5\nb, 10, 2\nc, 10, 65\nd, 10, 30");
        let r = c.rose();
        assert_eq!((r.calm, r.counts[0][0], r.counts[0][11], r.counts[0][6]), (1, 1, 1, 1), "10 degrees is in the north sector");
        let mut s = Keep::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 700.0, 400.0), 1.0, &look(), &thai);
        for w in ["Speed (kn)", "> 64", "56–64", "1–4", "ลมสงบ: 25%"] {
            assert!(s.words.iter().any(|x| x == w), "{w}: {:?}", s.words);
        }
        let all: Vec<Rgba> = (0..12).map(|b| band_colour(b, 12)).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| b != a), "colour {i} twice");
        }
        assert!(all[0].b > all[0].r && all[11].r > all[11].b, "cool to hot: {:?} {:?}", all[0], all[11]);
        assert_eq!(band_colour(0, 1), band_colour(0, 1));
    }

    /// The wind sock blows away from the wind, limp in calm air, gone with no direction; the deck
    /// is drawn always.
    #[test]
    fn a_wind_sock_blows_downwind() {
        #[derive(Default)]
        struct Shapes(Vec<Vec<(f32, f32)>>);
        impl Surface for Shapes {
            fn fill_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: Rgba) {}
            fn round_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: bool) {}
            fn line(&mut self, _: &[(f32, f32)], _: Rgba, _: f32) {}
            fn area(&mut self, _: &[(f32, f32)], _: f32, _: f32, _: Rgba, _: u8) {}
            fn dot(&mut self, _: f32, _: f32, _: f32, _: Rgba) {}
            fn pie(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: Rgba, _: f32) {}
            fn polygon(&mut self, pts: &[(f32, f32)], _: Rgba) {
                self.0.push(pts.to_vec());
            }
            fn text(&mut self, _: &str, _: Rect, _: Rgba, _: bool, _: Across, _: Down) {}
            fn text_width(&mut self, _: &str, _: bool) -> f32 {
                10.0
            }
            fn text_height(&mut self) -> f32 {
                16.0
            }
        }
        let tip = |dir: &str| {
            let mut c = Chart::new();
            c.kind = Type::from_name("windsock");
            c.data = Data::parse(&format!("Time, Dir, Speed\n10:00, {dir}"));
            let mut s = Shapes::default();
            c.draw(&mut s, Rect::new(0.0, 0.0, 400.0, 400.0), 1.0, &look(), &|w: &str| w.to_string());
            let (cx, cy, _) = c.center;
            // the deck: two octagons and the H's three bars; then the sock's five stripes
            assert!(s.0.len() == 5 || s.0.len() == 10, "{}", s.0.len());
            s.0.get(9).map(|last| {
                let (x, y) = ((last[1].0 + last[2].0) / 2.0, (last[1].1 + last[2].1) / 2.0);
                (x - cx, y - cy)
            })
        };
        // from the north: the sock points south (down); from the east: west (left)
        let (dx, dy) = tip("0, 20").unwrap();
        assert!(dy > 100.0 && dx.abs() < 1.0, "{dx} {dy}");
        let (dx, dy) = tip("90, 20").unwrap();
        assert!(dx < -100.0 && dy.abs() < 1.0, "{dx} {dy}");
        // calm: 0.6 as long
        let (_, calm) = tip("0, 0").unwrap();
        assert!((calm / 0.6 - tip("0, 20").unwrap().1).abs() < 2.0, "{calm}");
        // no direction: the deck alone
        assert_eq!(tip(", 5"), None);
        // the H turns with the heading
        let mut c = Chart::new();
        c.kind = Type::Windsock;
        c.heading = 90.0;
        let mut s = Shapes::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 400.0, 400.0), 1.0, &look(), &|w: &str| w.to_string());
        let bar = &s.0[2];
        let (w, h) = ((bar[1].0 - bar[0].0).abs() + (bar[2].0 - bar[1].0).abs(), (bar[1].1 - bar[0].1).abs() + (bar[2].1 - bar[1].1).abs());
        assert!(w > h, "a leg of the H lies across when turned 90: {w} {h}");
    }

    #[test]
    fn a_day_of_seconds_is_counted_quickly() {
        let mut c = Chart::new();
        c.kind = Type::Windrose;
        let mut text = String::from("Time, Dir, Speed\n");
        for i in 0..86_400 {
            text.push_str(&format!("{i}, {}, {}\n", (i * 7) % 360, (i % 30) as f64 * 0.9));
        }
        c.data = Data::parse(&text);
        let t = std::time::Instant::now();
        let r = c.rose();
        c.draw(&mut Keep::default(), Rect::new(0.0, 0.0, 600.0, 600.0), 1.0, &look(), &thai);
        assert_eq!(r.total, 86_400);
        assert!(t.elapsed().as_millis() < 2000, "{:?}", t.elapsed());
    }
}
