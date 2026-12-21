//! Three more of the Chart's types: a gauge (one value on a dial with coloured bands), a radar
//! (each series a shape round the categories) and a heat map (a table of colours).

use crate::plot::ticks;
use crate::style::format_number;
use crate::{Across, Chart, Dock, Down, Look, Rect, Rgba, Surface};

/// The last value of the first series on a dial from the Y axis' lowest to its highest; the
/// lines and bands across (`ReferenceLines`, `20-30 amber`) its coloured bands.
pub(crate) fn gauge(c: &mut Chart, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look) {
    let px = |v: f32| (v * scale).round();
    let pad = px(12.0);
    let n = c.data.labels.len();
    let value = (0..n).rev().map(|i| c.data.value(i, 0)).find(|v| v.is_finite());
    let most = c.marks.iter().filter(|m| !m.along_x).map(|m| m.to.unwrap_or(m.from)).fold(value.unwrap_or(0.0), f64::max);
    let t = ticks(&c.y, 0.0, most.max(1e-9), px(160.0), px(40.0), None, true, None);
    let (lo, hi) = (t.lo, t.hi);
    // while it grows in, the needle rises from the lowest and its number counts up
    let value = value.map(|v| lo + (v - lo) * c.grow.clamp(0.0, 1.0) as f64);
    let w = r.right - r.left - 2.0 * pad;
    let h = r.bottom - top - pad;
    // a 240-degree arc: its circle as wide as there is room for, its foot cut off below
    let d = w.min(h * 1.25).max(px(40.0));
    let (cx, cy) = (r.left + pad + w / 2.0, top + d / 2.0 + px(4.0));
    c.center = (cx, cy, d / 2.0);
    let (start, sweep) = (150.0f32, 240.0f32);
    let angle = |v: f64| start + sweep * (((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32);
    let (x0, y0) = (cx - d / 2.0, cy - d / 2.0);
    s.pie(x0, y0, d, start, sweep, lk.grid, lk.back, 0.0);
    for m in c.marks.iter().filter(|m| !m.along_x && m.to.is_some()) {
        let (a, b) = (angle(m.from), angle(m.to.unwrap_or(m.from)));
        s.pie(x0, y0, d, a, b - a, m.color, lk.back, 0.0);
    }
    let accent = lk.palette[0];
    if let Some(v) = value {
        // the value as a thinner ring inside the bands
        let inner = d * 0.86;
        s.pie(cx - inner / 2.0, cy - inner / 2.0, inner, start, angle(v) - start, accent, lk.back, 0.0);
    }
    s.dot(cx, cy, d * 0.72 / 2.0, lk.back);
    // its numbers inside the ring
    for v in &t.major {
        let a = angle(*v).to_radians();
        let w = c.y.show(*v, t.step_for(*v));
        let tw = s.text_width(&w, false);
        // inside the ring by its own size, so long numbers (40.0 kn) stay off the ring
        let rr = d * 0.72 / 2.0 - px(6.0) - (tw / 2.0 * a.cos().abs() + px(9.0) * a.sin().abs());
        let (x, y) = (cx + a.cos() * rr, cy + a.sin() * rr);
        s.text(&w, Rect::new(x - tw / 2.0 - 2.0, y - px(9.0), x + tw / 2.0 + 2.0, y + px(9.0)), lk.muted, false, Across::Center, Down::Middle);
    }
    if let Some(v) = value {
        let a = angle(v).to_radians();
        let len = d / 2.0 * 0.92;
        s.line(&[(cx, cy), (cx + a.cos() * len, cy + a.sin() * len)], lk.text, px(3.0).max(2.0));
        s.dot(cx, cy, px(6.0), lk.text);
        let big = format_number(v, &c.y.format, t.step_for(v) / 10.0);
        // between the lowest and highest numbers, not over them
        s.big_text(&big, Rect::new(cx - d * 0.2, cy + d * 0.1, cx + d * 0.2, cy + d * 0.1 + d * 0.14), lk.text, true, (d * 0.1).max(px(14.0)));
    }
    let name = c.data.series().first().cloned().unwrap_or_default();
    let below = cy + d * 0.1 + d * 0.14 + px(2.0);
    s.text(&name, Rect::new(cx - d / 2.0, below, cx + d / 2.0, below + px(20.0)), lk.muted, false, Across::Center, Down::Top);
}

/// Each series a shape round the categories (spokes), out from the middle as far as its value.
pub(crate) fn radar(c: &mut Chart, s: &mut dyn Surface, mut r: Rect, mut top: f32, scale: f32, lk: &Look) {
    let px = |v: f32| (v * scale).round();
    let pad = px(12.0);
    let n = c.data.labels.len();
    let names = c.data.series();
    let colour = |c: &Chart, k: usize| c.styles.get(k).and_then(|st| st.color).unwrap_or(lk.palette[k % lk.palette.len()]);
    if c.legend && names.len() > 1 {
        let entries: Vec<(String, Rgba)> = names.iter().enumerate().map(|(k, nm)| {
            let own = c.styles.get(k).map(|st| st.legend_text.clone()).filter(|t| !t.is_empty());
            (own.unwrap_or_else(|| nm.clone()), colour(c, k))
        }).collect();
        legend(c, s, &mut r, &mut top, scale, lk, &entries);
    }
    if n < 3 {
        return;
    }
    let most = (0..n).flat_map(|i| (0..names.len()).map(move |k| (i, k))).map(|(i, k)| c.data.value(i, k)).filter(|v| v.is_finite()).fold(0.0, f64::max);
    let label_w = c.data.labels.iter().map(|l| s.text_width(l, false)).fold(0.0f32, f32::max).min((r.right - r.left) / 4.0);
    let avail = (r.right - r.left - 2.0 * pad - 2.0 * label_w).min(r.bottom - top - pad - px(40.0)).max(px(40.0));
    let rad = avail / 2.0;
    let (cx, cy) = ((r.left + r.right) / 2.0, top + (r.bottom - top - pad) / 2.0);
    c.center = (cx, cy, rad);
    let t = ticks(&c.y, 0.0, most.max(1e-9), rad, px(30.0), None, true, None);
    let at = |i: usize, f: f32| {
        let a = (-90.0 + 360.0 * i as f32 / n as f32).to_radians();
        (cx + a.cos() * rad * f, cy + a.sin() * rad * f)
    };
    let frac = |v: f64| (((v - t.lo) / (t.hi - t.lo)).clamp(0.0, 1.0)) as f32;
    let grow = c.grow.clamp(0.0, 1.0);
    for v in &t.major {
        let f = frac(*v);
        let mut ring: Vec<(f32, f32)> = (0..n).map(|i| at(i, f)).collect();
        ring.push(ring[0]);
        s.line(&ring, lk.grid, 1.0);
        let (x, y) = at(0, f);
        s.text(&c.y.show(*v, t.step_for(*v)), Rect::new(x + px(4.0), y - px(9.0), x + px(60.0), y + px(9.0)), lk.muted, false, Across::Left, Down::Middle);
    }
    for i in 0..n {
        let (x, y) = at(i, 1.0);
        s.line(&[(cx, cy), (x, y)], lk.grid, 1.0);
        let (lx, ly) = at(i, 1.0 + px(14.0) / rad);
        let rect = if lx < cx - 1.0 { Rect::new(lx - label_w, ly - px(9.0), lx, ly + px(9.0)) } else if lx > cx + 1.0 { Rect::new(lx, ly - px(9.0), lx + label_w, ly + px(9.0)) } else { Rect::new(lx - label_w, ly - px(9.0), lx + label_w, ly + px(9.0)) };
        let across = if lx < cx - 1.0 { Across::Right } else if lx > cx + 1.0 { Across::Left } else { Across::Center };
        s.text(&c.data.labels[i], rect, if c.hot == Some(i) { lk.text } else { lk.muted }, c.hot == Some(i), across, Down::Middle);
    }
    for k in 0..names.len() {
        if c.styles.get(k).is_some_and(|st| st.hidden) || c.off.get(k).copied().unwrap_or(false) {
            continue;
        }
        let col = colour(c, k);
        let pts: Vec<(f32, f32)> = (0..n).map(|i| {
            let v = c.data.value(i, k);
            at(i, if v.is_finite() { frac(v) * grow } else { 0.0 })
        }).collect();
        s.polygon(&pts, col.alpha(50));
        let mut ring = pts.clone();
        ring.push(pts[0]);
        s.line(&ring, col, px(2.0).max(1.5));
        for (i, p) in pts.iter().enumerate() {
            s.dot(p.0, p.1, px(3.0), col);
            c.spots.push((Rect::new(p.0, p.1, p.0, p.1), k, i));
        }
    }
}

/// Colour marks and names where the legend stands (above, below or at the right), a click on
/// one hiding its series as on the other charts; `r` and `top` give up the room it takes.
fn legend(c: &mut Chart, s: &mut dyn Surface, r: &mut Rect, top: &mut f32, scale: f32, lk: &Look, entries: &[(String, Rgba)]) {
    let px = |v: f32| (v * scale).round();
    let pad = px(12.0);
    let sw = px(10.0);
    let shown = |k: usize| !c.off.get(k).copied().unwrap_or(false);
    let widths: Vec<f32> = entries.iter().map(|(n, _)| sw + px(6.0) + s.text_width(n, false)).collect();
    let area = Rect::new(r.left + pad, *top, r.right - pad, r.bottom - pad);
    let laid = crate::legend::lay(&widths, area, c.legend_at, c.legend_align, c.legend_columns, scale);
    let mut hits = Vec::new();
    for (k, ((name, col), p)) in entries.iter().zip(laid.places).enumerate() {
        let Some(p) = p else { continue };
        let faded = |x: Rgba| if shown(k) { x } else { x.alpha(70) };
        s.round_rect(p.left, p.top + px(4.0), sw, sw, px(3.0), faded(*col), false);
        s.text(name, Rect::new(p.left + sw + px(6.0), p.top, p.right + 2.0, p.bottom), faded(lk.muted), false, Across::Left, Down::Middle);
        hits.push((p, k));
    }
    match c.legend_at {
        Dock::Top => *top += laid.room,
        Dock::Bottom => r.bottom -= laid.room,
        Dock::Right => r.right = area.right - laid.room,
    }
    c.legend_hits = hits;
}

/// A table of colours: the categories down, the series across, each cell as strong as its value.
pub(crate) fn heatmap(c: &mut Chart, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look) {
    let px = |v: f32| (v * scale).round();
    let pad = px(12.0);
    let n = c.data.labels.len();
    let names = c.data.series();
    let m = names.len();
    if n == 0 || m == 0 {
        return;
    }
    let (lo, hi) = (0..n).flat_map(|i| (0..m).map(move |k| (i, k))).map(|(i, k)| c.data.value(i, k)).filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
    let (lo, hi) = (c.y.min.unwrap_or(lo), c.y.max.unwrap_or(hi));
    let names_w = c.data.labels.iter().map(|l| s.text_width(l, false)).fold(0.0f32, f32::max).min((r.right - r.left) / 3.0) + px(10.0);
    let plot = Rect::new(r.left + pad + names_w, top + px(22.0), r.right - pad, r.bottom - pad);
    if plot.right - plot.left < px(10.0) || plot.bottom - plot.top < px(10.0) {
        return;
    }
    c.plot = plot;
    let (cw, ch) = ((plot.right - plot.left) / m as f32, (plot.bottom - plot.top) / n as f32);
    let (from, to): (Rgba, Rgba) = match &c.palette {
        Some(p) if p.len() >= 2 => (p[0], p[p.len() - 1]),
        _ => (lk.back.mix(lk.palette[0], 0.06), lk.palette[0]),
    };
    for (k, name) in names.iter().enumerate() {
        let x = plot.left + cw * k as f32;
        s.text(name, Rect::new(x, top, x + cw, top + px(20.0)), lk.muted, false, Across::Center, Down::Middle);
    }
    let every = ((s.text_height() / ch).ceil() as usize).max(1);
    for i in 0..n {
        let y = plot.top + ch * i as f32;
        if i % every == 0 {
            s.text(&c.data.labels[i], Rect::new(r.left + pad, y, plot.left - px(8.0), y + ch), if c.hot == Some(i) { lk.text } else { lk.muted }, false, Across::Right, Down::Middle);
        }
        for k in 0..m {
            let v = c.data.value(i, k);
            let x = plot.left + cw * k as f32;
            if !v.is_finite() {
                continue;
            }
            let f = if hi > lo { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32 } else { 1.0 };
            let col = from.mix(to, f);
            s.fill_rect(x + 1.0, y + 1.0, (cw - 2.0).max(1.0), (ch - 2.0).max(1.0), col);
            let w = format_number(v, &c.y.format, if hi > lo { (hi - lo) / 10.0 } else { 1.0 });
            if ch >= s.text_height() && s.text_width(&w, false) + px(4.0) <= cw {
                let ink = if f > 0.55 { lk.back } else { lk.text };
                s.text(&w, Rect::new(x, y, x + cw, y + ch), ink, false, Across::Center, Down::Middle);
            }
        }
    }
    if let Some(h) = c.hot.filter(|h| *h < n) {
        let y = plot.top + ch * h as f32;
        for (a, b) in [((plot.left, y), (plot.right, y)), ((plot.left, y + ch), (plot.right, y + ch))] {
            s.line(&[a, b], lk.text, 1.5);
        }
    }
}
