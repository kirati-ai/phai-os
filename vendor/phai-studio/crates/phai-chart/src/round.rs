//! A pie or a doughnut of the first series: where it starts and which way it goes round, the
//! hole's size, slices pulled out, small ones gathered as "Others", words on or beside each slice
//! (name, value, percent) and the doughnut's middle - its slices named on the right as before.

use crate::{show_number, Across, Chart, Down, Look, Rect, Surface, Type};

/// What a slice's words say (`PieFormat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PieWords {
    #[default]
    Percent,
    Value,
    Name,
    NamePercent,
    NameValue,
}

impl PieWords {
    pub fn from_name(s: &str) -> PieWords {
        match s.trim().to_ascii_lowercase().as_str() {
            "value" => PieWords::Value,
            "name" => PieWords::Name,
            "name_percent" => PieWords::NamePercent,
            "name_value" => PieWords::NameValue,
            _ => PieWords::Percent,
        }
    }
}

/// Where a slice's words are (`PieLabels`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PieLabels {
    #[default]
    None,
    Inside,
    Outside,
}

impl PieLabels {
    pub fn from_name(s: &str) -> PieLabels {
        match s.trim().to_ascii_lowercase().as_str() {
            "inside" => PieLabels::Inside,
            "outside" => PieLabels::Outside,
            _ => PieLabels::None,
        }
    }
}

/// Draws `c` as a pie or a doughnut in `r` below `top`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(c: &mut Chart, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look, words: &dyn Fn(&str) -> String) {
    let px = |v: i32| (v as f32 * scale).round();
    let pad = px(12);
    let n = c.data.labels.len();
    let colour = |i: usize| lk.palette[i % lk.palette.len()];
    // the slices: each category's first value; small ones gathered as one
    let mut slices: Vec<(String, f64, usize, Option<usize>)> = (0..n).map(|i| {
        let v = c.data.value(i, 0);
        (c.data.labels[i].clone(), if v.is_finite() { v.max(0.0) } else { 0.0 }, i, Some(i))
    }).collect();
    let total: f64 = slices.iter().map(|x| x.1).sum();
    if let Some(below) = c.others_below.filter(|b| *b > 0.0 && total > 0.0) {
        let (small, big): (Vec<_>, Vec<_>) = slices.into_iter().partition(|x| x.1 / total * 100.0 < below);
        slices = big;
        if small.len() > 1 {
            slices.push((words("Others"), small.iter().map(|x| x.1).sum(), n, None));
        } else {
            slices.extend(small);
        }
    }
    let shown_words = |label: &str, v: f64| {
        let pct = if total > 0.0 { v / total * 100.0 } else { 0.0 };
        match c.pie_words {
            PieWords::Percent => format!("{pct:.0}%"),
            // a value with its own decimals (8.2, not 8; 9, not 9.0)
            PieWords::Value => crate::format_number(v, "", 1.0),
            PieWords::Name => label.to_string(),
            PieWords::NamePercent => format!("{label} {pct:.0}%"),
            PieWords::NameValue => format!("{label} {}", crate::format_number(v, "", 1.0)),
        }
    };
    let legend_w = if c.legend { (slices.iter().map(|x| s.text_width(&x.0, false)).fold(0.0f32, f32::max) + px(90)).min((r.right - r.left) / 2.0).floor() } else { 0.0 };
    let avail_w = r.right - r.left - 2.0 * pad - legend_w;
    let avail_h = r.bottom - top - pad;
    // words beside the slices need room round the circle
    let outside = c.pie_labels == crate::round::PieLabels::Outside;
    // beside it: as much room each side as the widest words and their line, a line's height above and below
    // (each word's own side only, as far out as its slice's middle reaches: words above and below need little)
    let d = if outside {
        let mut most = (avail_h / 2.0 - px(24)).min(avail_w.min(avail_h) * 0.4);
        let mut at = -90.0 + c.pie_start;
        for (label, v, _, _) in &slices {
            let sweep = if total > 0.0 { (*v / total * 360.0) as f32 } else { 0.0 };
            let mid = (if c.clockwise { at + sweep / 2.0 } else { at - sweep / 2.0 }).to_radians();
            at = if c.clockwise { at + sweep } else { at - sweep };
            let across = mid.cos().abs();
            if sweep >= 1.0 && across > 0.05 {
                let tw = s.text_width(&shown_words(label, *v), false);
                most = most.min((avail_w / 2.0 - px(18) - tw) / across - px(14));
            }
        }
        // never smaller than a third of the room: words that cannot fit are kept inside the chart
        (most * 2.0).max(avail_w.min(avail_h) * 0.34)
    } else {
        avail_w.min(avail_h)
    }
    .max(px(20));
    let cx = r.left + pad + avail_w / 2.0;
    let cy = top + avail_h / 2.0;
    c.center = (cx, cy, d / 2.0);
    c.slices.clear();
    c.slice_of.clear();
    let mut at = -90.0 + c.pie_start;
    let edge = if slices.len() > 1 { px(2) } else { 0.0 };
    // while it grows in, the slices turn out from the start together
    let grow = c.grow.clamp(0.0, 1.0);
    for (label, v, ci, orig) in &slices {
        let sweep = if total > 0.0 { (*v / total * 360.0) as f32 * grow } else { 0.0 };
        let start = if c.clockwise { at } else { at - sweep };
        c.slices.push((start, sweep));
        c.slice_of.push(*orig);
        if sweep > 0.0 {
            let pulled = c.explode.iter().any(|e| e.trim() == label.trim());
            let grow = if orig.is_some() && c.hot == *orig { px(5) } else { 0.0 } + if pulled { px(10) } else { 0.0 };
            let mid = (start + sweep / 2.0).to_radians();
            let (dx, dy) = (mid.cos() * grow, mid.sin() * grow);
            let col = if orig.is_none() { lk.muted } else { colour(*ci) };
            s.pie(cx - d / 2.0 + dx, cy - d / 2.0 + dy, d, start, sweep, col, lk.back, edge);
        }
        at = if c.clockwise { at + sweep } else { at - sweep };
    }
    let hole = if c.kind == Type::Doughnut { c.hole.clamp(0.0, 0.95) } else { 0.0 };
    if hole > 0.0 {
        s.dot(cx, cy, d * hole / 2.0, lk.back);
    }
    // the words on or beside each slice
    // beside the slices: where each one's words stand, each side's pushed apart so none sits on another
    let mut beside: Vec<(bool, f32, f32, String, f32)> = Vec::new(); // right side, mid angle, its row, words, width
    if c.pie_labels != PieLabels::None {
        for (k, (label, v, _, _)) in slices.iter().enumerate() {
            let (start, sweep) = c.slices[k];
            if sweep < 1.0 {
                continue;
            }
            let mid = (start + sweep / 2.0).to_radians();
            let w = shown_words(label, *v);
            let tw = s.text_width(&w, false);
            if c.pie_labels == PieLabels::Inside {
                if sweep < 14.0 {
                    continue;
                }
                let rr = d / 2.0 * if hole > 0.0 { (1.0 + hole) / 2.0 } else { 0.62 };
                let (x, y) = (cx + mid.cos() * rr, cy + mid.sin() * rr);
                s.text(&w, Rect::new(x - tw / 2.0 - 2.0, y - px(9), x + tw / 2.0 + 2.0, y + px(9)), lk.back, true, Across::Center, Down::Middle);
            } else {
                beside.push((mid.cos() >= 0.0, mid, cy + mid.sin() * (d / 2.0 + px(14)), w, tw));
            }
        }
    }
    let row = px(18);
    for side in [false, true] {
        let mut these: Vec<usize> = (0..beside.len()).filter(|&i| beside[i].0 == side).collect();
        these.sort_by(|a, b| beside[*a].2.total_cmp(&beside[*b].2));
        // down from the top, each at least a row under the one before; then up from the bottom
        let (lo, hi) = (top + row / 2.0, r.bottom - pad - row / 2.0);
        let mut last = f32::MIN;
        for &i in &these {
            beside[i].2 = beside[i].2.max(last + row).max(lo);
            last = beside[i].2;
        }
        let mut next = f32::MAX;
        for &i in these.iter().rev() {
            beside[i].2 = beside[i].2.min(next - row).min(hi);
            next = beside[i].2;
        }
    }
    for (right, mid, y1, w, tw) in &beside {
        let (r0, r1) = (d / 2.0 + px(2), d / 2.0 + px(14));
        let (x0, y0) = (cx + mid.cos() * r0, cy + mid.sin() * r0);
        let x1 = cx + mid.cos() * r1;
        let x2 = if *right { x1.max(cx + px(8)) + px(8) } else { x1.min(cx - px(8)) - px(8) };
        s.line(&[(x0, y0), (x1, *y1), (x2, *y1)], lk.muted, 1.0);
        // kept inside the chart, the line under the words if it must
        let rect = if *right {
            let l = (x2 + px(3)).min(r.right - pad - tw - 2.0);
            Rect::new(l, y1 - px(9), l + tw + 2.0, y1 + px(9))
        } else {
            let rt = (x2 - px(3)).max(r.left + pad + tw + 2.0);
            Rect::new(rt - tw - 2.0, y1 - px(9), rt, y1 + px(9))
        };
        s.text(w, rect, lk.text, false, if *right { Across::Left } else { Across::Right }, Down::Middle);
    }
    if hole > 0.0 {
        let hot = c.hot.and_then(|h| slices.iter().find(|x| x.3 == Some(h)));
        let t = |v: f32| v.trunc();
        let half = d * hole / 2.0 * 0.95;
        // its own words in place of the total, one line in the middle
        if hot.is_none() && !c.center_text.is_empty() {
            s.text(&c.center_text, Rect::new(t(cx - half), t(cy - px(13)), t(cx + half), t(cy + px(13))), lk.text, true, Across::Center, Down::Middle);
        } else {
            let (heading, value) = match hot {
                Some(x) => (x.0.clone(), show_number(x.1, 1.0)),
                None => (words("Total"), show_number(total, 1.0)),
            };
            s.text(&heading, Rect::new(t(cx - half), t(cy - px(22)), t(cx + half), t(cy)), lk.muted, false, Across::Center, Down::Bottom);
            s.text(&value, Rect::new(t(cx - half), t(cy), t(cx + half), t(cy + px(26))), lk.text, true, Across::Center, Down::Top);
        }
    }
    if c.legend {
        let x = r.right - pad - legend_w + px(10);
        let m = slices.len();
        let row_h = px(22).min(((r.bottom - pad - top) / m.max(1) as f32).floor()).max(s.text_height());
        let y0 = (cy - row_h * m as f32 / 2.0).floor().max(top);
        for (k, (label, v, ci, orig)) in slices.iter().enumerate() {
            let y = y0 + row_h * k as f32;
            if y + row_h > r.bottom - pad {
                break;
            }
            s.round_rect(x, (y + row_h / 2.0).floor() - px(5), px(10), px(10), px(3), if orig.is_none() { lk.muted } else { colour(*ci) }, false);
            let pct = if total > 0.0 { v / total * 100.0 } else { 0.0 };
            let nr = Rect::new(x + px(16), y, r.right - pad, y + row_h);
            s.text(label, nr, lk.text, orig.is_some() && c.hot == *orig, Across::Left, Down::Middle);
            s.text(&format!("{pct:.0}%"), nr, lk.muted, false, Across::Right, Down::Middle);
        }
    }
}

/// The slice (its category) at a point, as the last drawing put them.
pub(crate) fn hit(c: &Chart, x: f32, y: f32) -> Option<usize> {
    let (cx, cy, rad) = c.center;
    let (dx, dy) = (x - cx, y - cy);
    let dist = (dx * dx + dy * dy).sqrt();
    let hole = if c.kind == Type::Doughnut { c.hole } else { 0.0 };
    if dist > rad || dist < rad * hole {
        return None;
    }
    let a = dy.atan2(dx).to_degrees();
    let k = c.slices.iter().position(|(s, w)| (a - s).rem_euclid(360.0) < *w)?;
    c.slice_of.get(k).copied().flatten()
}
