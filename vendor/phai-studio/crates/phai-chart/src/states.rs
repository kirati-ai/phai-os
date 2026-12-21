//! A states strip (`chart_type = "states"`): what something was over time, as coloured stretches -
//! a helideck FINE, WARNING, DANGER, a machine running or stopped - with a cursor the user moves
//! by clicking or dragging along it, to look back at a moment (HELIX's timeline: helix's session,
//! 2026-12-08; the owner: "ให้มี timeline ด้วยด้านบน จะได้เลื่อนๆ ดูตอนมัน danger").
//!
//! The table: `Time, State` and a row each time the state changes, the last row the time it was
//! last known (so the strip ends there): `x, state`. `x` is seconds (any start); above a day
//! (86,400) it is read as a clock and the time of day is written under the strip (so give local
//! time: seconds since 1970 plus the offset). `state` is a number from 0: its colour is the
//! palette's colour of that number. A stretch runs from its row to the next.
//!
//! What if: rows out of order (each stretch from its row to the next later one; a row earlier
//! than the one before it is skipped); a state that is not a number or below 0 (the stretch is
//! left empty, as no data); thousands of rows (each drawn once, stretches thinner than a pixel
//! merged into the pixel, so the drawing grows with the width, not the rows); one row only (a
//! line at its time); the cursor outside the strip's time (held at its ends); zoomed in
//! (`zoom_to`: the time shown).

use crate::{Across, Chart, Down, Look, Rect, Rgba, Surface};

/// The stretches: (from, to, state) in time order, `to` the next row's time.
pub(crate) fn stretches(c: &Chart) -> Vec<(f64, f64, Option<usize>)> {
    let mut rows: Vec<(f64, f64)> = Vec::new();
    for (i, l) in c.data.labels.iter().enumerate() {
        let Some(x) = time_of(l) else { continue };
        if rows.last().is_some_and(|(p, _)| x < *p) {
            continue;
        }
        rows.push((x, c.data.values.get(i).and_then(|v| v.first()).copied().unwrap_or(f64::NAN)));
    }
    rows.windows(2).map(|w| (w[0].0, w[1].0, state_of(w[0].1))).collect()
}

fn state_of(v: f64) -> Option<usize> {
    (v.is_finite() && v >= 0.0 && v < 1000.0).then_some(v as usize)
}

/// A row's time: a number of seconds, or `hh:mm[:ss]`.
pub(crate) fn time_of(l: &str) -> Option<f64> {
    let l = l.trim();
    if let Ok(v) = l.parse::<f64>() {
        return v.is_finite().then_some(v);
    }
    let p: Vec<f64> = l.split(':').map(|x| x.parse::<f64>()).collect::<Result<_, _>>().ok()?;
    match p[..] {
        [h, m] => Some(h * 3600.0 + m * 60.0),
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

/// The time shown: the zoom's, or from the first row to the last.
pub(crate) fn span(c: &Chart) -> Option<(f64, f64)> {
    if let Some((a, b)) = c.view.filter(|(a, b)| b > a) {
        return Some((a, b));
    }
    whole(c)
}

/// The time of the whole table, from the first row to the last (one row: a minute round it).
pub(crate) fn whole(c: &Chart) -> Option<(f64, f64)> {
    let xs: Vec<f64> = c.data.labels.iter().filter_map(|l| time_of(l)).collect();
    let (lo, hi) = (xs.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    if !lo.is_finite() {
        return None;
    }
    Some(if hi > lo { (lo, hi) } else { (lo - 30.0, lo + 30.0) })
}

/// The time under `x` on the strip as the last drawing placed it, held at its ends.
pub(crate) fn time_at(c: &Chart, x: f32) -> Option<f64> {
    let (a, b) = span(c)?;
    let p = c.plot;
    if p.right <= p.left {
        return None;
    }
    let f = ((x - p.left) as f64 / (p.right - p.left) as f64).clamp(0.0, 1.0);
    Some(a + (b - a) * f)
}

/// The stretch (its row) at time `t`.
pub(crate) fn stretch_at(c: &Chart, t: f64) -> Option<usize> {
    let st = stretches(c);
    st.iter().position(|(a, b, _)| t >= *a && t < *b).or_else(|| (!st.is_empty() && t >= st[st.len() - 1].1).then(|| st.len() - 1))
}

pub(crate) fn clock(t: f64, with_seconds: bool) -> String {
    let d = t.rem_euclid(86_400.0) as u64;
    if with_seconds {
        format!("{:02}:{:02}:{:02}", d / 3600, d / 60 % 60, d % 60)
    } else {
        format!("{:02}:{:02}", d / 3600, d / 60 % 60)
    }
}

pub(crate) fn draw(c: &mut Chart, s: &mut dyn Surface, r: Rect, top: f32, scale: f32, lk: &Look) {
    let px = |v: f32| v * scale;
    // a strip is often short (a row across the top of a window): with no title its margins are
    // small, so 44 pixels give a bar of about 20 with its times under it
    let pad = px(10.0);
    let top = if c.title.is_empty() && c.subtitle.is_empty() { r.top + px(7.0) } else { top };
    let label_h = s.text_height() + px(2.0);
    let plot = Rect::new(r.left + pad, top, r.right - pad, (r.bottom - px(3.0) - label_h).max(top + px(6.0)));
    c.plot = plot;
    let Some((a, b)) = span(c) else {
        s.text(&c.empty_text, Rect::new(r.left, top, r.right, r.bottom), lk.muted, false, Across::Center, Down::Middle);
        return;
    };
    let w = plot.right - plot.left;
    let at = |t: f64| plot.left + ((t - a) / (b - a)).clamp(0.0, 1.0) as f32 * w;
    // the empty strip first (no data: the strip's own colour, never a state's)
    s.round_rect(plot.left, plot.top, w, plot.bottom - plot.top, px(4.0), lk.grid, false);
    // stretches, merged by the pixel: one rectangle per run of a colour, however many rows
    let mut run: Option<(f32, f32, Rgba)> = None;
    let colour = |k: usize| lk.palette[k % lk.palette.len().max(1)];
    for (from, to, st) in stretches(c) {
        if to <= a || from >= b {
            continue;
        }
        let (x0, x1) = (at(from), at(to));
        let Some(k) = st.filter(|_| !lk.palette.is_empty()) else {
            if let Some((p0, p1, col)) = run.take() {
                s.fill_rect(p0, plot.top, (p1 - p0).max(1.0), plot.bottom - plot.top, col);
            }
            continue;
        };
        let col = colour(k);
        match &mut run {
            Some((_, p1, rc)) if *rc == col && x0 <= *p1 + 0.5 => *p1 = x1,
            _ => {
                if let Some((p0, p1, rc)) = run.take() {
                    s.fill_rect(p0, plot.top, (p1 - p0).max(1.0), plot.bottom - plot.top, rc);
                }
                run = Some((x0, x1, col));
            }
        }
    }
    if let Some((p0, p1, col)) = run {
        s.fill_rect(p0, plot.top, (p1 - p0).max(1.0), plot.bottom - plot.top, col);
    }
    // times under it: a clock at round times, hours and minutes only (seconds crowd a strip and
    // say nothing at this size - the owner, 2026-12-08: "ชม นาที วินาทีไม่เอา"), as many as fit
    // with room between; plain seconds from the start when the times are not a clock
    let is_clock = a >= 86_400.0;
    let lw = s.text_width(if is_clock { "00:00" } else { "0000" }, false) + px(24.0);
    let fit = (w / lw).floor().max(1.0) as f64;
    const STEPS: [f64; 16] = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0, 7200.0, 21600.0, 43200.0];
    let least = if is_clock { 60.0 } else { 1.0 };
    let step = STEPS.iter().copied().filter(|&st| st >= least).find(|&st| (b - a) / st <= fit).unwrap_or(86_400.0);
    let text_at = |t: f64| if is_clock { clock(t, false) } else { format!("{:.0}", t - a) };
    let label = |s: &mut dyn Surface, t: f64| {
        let x = at(t);
        // a mark near an end is put inside the strip, not cut by the edge
        let (l, rr, across) = if x - lw / 2.0 < plot.left {
            (plot.left, plot.left + lw, Across::Left)
        } else if x + lw / 2.0 > plot.right {
            (plot.right - lw, plot.right, Across::Right)
        } else {
            (x - lw / 2.0, x + lw / 2.0, Across::Center)
        };
        s.text(&text_at(t), Rect::new(l, plot.bottom + px(2.0), rr, plot.bottom + label_h), lk.muted, false, across, Down::Top);
    };
    let start = if is_clock { (a / step).ceil() * step } else { a };
    let mut drawn = 0;
    let mut t = start;
    while t <= b + 1e-6 && drawn < 64 {
        label(s, t);
        drawn += 1;
        t += step;
    }
    if drawn == 0 {
        // shorter than a minute: when it starts
        label(s, a);
    }
    // the cursor: a line through the strip and a knob above and below, with its time
    if let Some(t) = c.cursor {
        let x = at(t.clamp(a, b));
        s.fill_rect(x - px(1.0), plot.top - px(3.0), px(2.0), plot.bottom - plot.top + px(6.0), lk.text);
        s.dot(x, plot.top - px(3.0), px(4.0), lk.text);
        s.dot(x, plot.bottom + px(3.0), px(4.0), lk.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Data, Type};

    fn chart(text: &str) -> Chart {
        let mut c = Chart::new();
        c.kind = Type::States;
        c.data = Data::parse(text);
        c
    }

    #[test]
    fn stretches_from_rows() {
        let c = chart("Time, State\n100, 1\n160, 2\n200, 3\n230, 3\n");
        assert_eq!(stretches(&c), vec![(100.0, 160.0, Some(1)), (160.0, 200.0, Some(2)), (200.0, 230.0, Some(3))]);
        assert_eq!(span(&c), Some((100.0, 230.0)));
        // out of order: skipped; not a number: an empty stretch; times as clocks
        let c = chart("Time, State\n100, 1\n90, 2\n160, x\n200, 0\n");
        assert_eq!(stretches(&c), vec![(100.0, 160.0, Some(1)), (160.0, 200.0, None)]);
        let c = chart("Time, State\n17:40, 1\n17:41:30, 2\n");
        assert_eq!(stretches(&c), vec![(63600.0, 63690.0, Some(1))]);
        // one row: a minute round it, no stretch
        assert_eq!(span(&chart("Time, State\n100, 1\n")), Some((70.0, 130.0)));
        assert!(stretches(&chart("Time, State\n")).is_empty());
    }

    #[test]
    fn the_time_under_the_mouse_and_its_stretch() {
        let mut c = chart("Time, State\n100, 1\n160, 2\n200, 3\n");
        c.plot = Rect::new(0.0, 0.0, 100.0, 10.0);
        assert_eq!(time_at(&c, 50.0), Some(150.0));
        assert_eq!(time_at(&c, -20.0), Some(100.0)); // held at the ends
        assert_eq!(time_at(&c, 500.0), Some(200.0));
        assert_eq!(stretch_at(&c, 150.0), Some(0));
        assert_eq!(stretch_at(&c, 170.0), Some(1));
        assert_eq!(stretch_at(&c, 200.0), Some(1));
        c.view = Some((150.0, 170.0));
        assert_eq!(time_at(&c, 50.0), Some(160.0));
    }

    #[test]
    fn a_click_and_a_drag_move_the_cursor_and_tell_the_program() {
        let mut c = chart("Time, State\n100, 1\n160, 2\n200, 3\n");
        c.plot = Rect::new(0.0, 0.0, 100.0, 10.0);
        c.press(25.0, 5.0, false);
        assert_eq!(c.cursor, Some(125.0));
        c.hover(80.0, 5.0);
        assert_eq!(c.cursor, Some(180.0));
        c.release(80.0, 5.0);
        let told = c.take_happened();
        assert!(told.len() >= 2 && told.iter().all(|h| matches!(h, crate::Happened::PointClicked { series: 0, .. })), "{told:?}");
        assert_eq!(told.last(), Some(&crate::Happened::PointClicked { series: 0, index: 1 }));
        // after the button is up, moving the mouse does not move it
        c.hover(10.0, 5.0);
        assert_eq!(c.cursor, Some(180.0));
    }

    #[test]
    fn zoomed_in_time_by_the_program_and_the_wheel() {
        let mut c = chart("Time, State
0, 1
3600, 2
7200, 1
");
        c.zoom = crate::Zoom::X;
        c.plot = Rect::new(0.0, 0.0, 100.0, 10.0);
        // the program's zoom is in the table's times, not the places of its rows
        c.zoom_to(3600.0, 7200.0);
        assert_eq!(span(&c), Some((3600.0, 7200.0)));
        assert_eq!(time_at(&c, 50.0), Some(5400.0));
        // the wheel round the mouse: the time under it stays where it is
        c.reset_zoom();
        assert!(c.wheel(25.0, 5.0, 1.0));
        let (a, b) = span(&c).unwrap();
        assert!((b - a - 7200.0 * 0.8).abs() < 1e-6 && (time_at(&c, 25.0).unwrap() - 1800.0).abs() < 1e-6, "{a} {b}");
        // out to the whole and no further; never narrower than 10 s
        assert!(c.wheel(25.0, 5.0, -10.0));
        assert!(!c.zoomed());
        assert!(c.wheel(25.0, 5.0, 100.0));
        let (a, b) = span(&c).unwrap();
        assert!((b - a - 10.0).abs() < 1e-6);
        // no zoom asked for in the form: the wheel is left to the window
        let mut c = chart("Time, State
0, 1
3600, 2
");
        c.plot = Rect::new(0.0, 0.0, 100.0, 10.0);
        c.zoom = crate::Zoom::None;
        assert!(!c.wheel(25.0, 5.0, 1.0));
    }

    #[test]
    fn thousands_of_rows_draw_by_the_pixel() {
        struct Count(usize);
        impl Surface for Count {
            fn fill_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: Rgba) {
                self.0 += 1;
            }
            fn round_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: bool) {}
            fn line(&mut self, _: &[(f32, f32)], _: Rgba, _: f32) {}
            fn area(&mut self, _: &[(f32, f32)], _: f32, _: f32, _: Rgba, _: u8) {}
            fn dot(&mut self, _: f32, _: f32, _: f32, _: Rgba) {}
            fn pie(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: Rgba, _: f32) {}
            fn text(&mut self, _: &str, _: Rect, _: Rgba, _: bool, _: Across, _: Down) {}
            fn text_width(&mut self, s: &str, _: bool) -> f32 {
                s.len() as f32 * 7.0
            }
            fn text_height(&mut self) -> f32 {
                14.0
            }
        }
        // 86,400 rows (a day, one a second), every one the same state: one rectangle
        let mut text = String::from("Time, State\n");
        for i in 0..86_400 {
            text.push_str(&format!("{i}, 1\n"));
        }
        let mut c = chart(&text);
        let lk = Look::from_theme(Rgba::rgb(0, 0, 0), Rgba::rgb(255, 255, 255), None, None, None, true);
        let mut s = Count(0);
        draw(&mut c, &mut s, Rect::new(0.0, 0.0, 600.0, 60.0), 0.0, 1.0, &lk);
        assert_eq!(s.0, 1);
    }

    /// The times under the strip: hours and minutes at round times, never seconds, never more
    /// than fit with room between, inside the strip at its ends.
    #[test]
    fn the_times_are_hours_and_minutes_and_do_not_crowd() {
        struct Texts(Vec<(String, f32, f32)>);
        impl Surface for Texts {
            fn fill_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: Rgba) {}
            fn round_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: bool) {}
            fn line(&mut self, _: &[(f32, f32)], _: Rgba, _: f32) {}
            fn area(&mut self, _: &[(f32, f32)], _: f32, _: f32, _: Rgba, _: u8) {}
            fn dot(&mut self, _: f32, _: f32, _: f32, _: Rgba) {}
            fn pie(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: Rgba, _: f32) {}
            fn text(&mut self, t: &str, r: Rect, _: Rgba, _: bool, _: Across, _: Down) {
                self.0.push((t.to_string(), r.left, r.right));
            }
            fn text_width(&mut self, s: &str, _: bool) -> f32 {
                s.len() as f32 * 7.0
            }
            fn text_height(&mut self) -> f32 {
                14.0
            }
        }
        let lk = Look::from_theme(Rgba::rgb(0, 0, 0), Rgba::rgb(255, 255, 255), None, None, None, true);
        let day = 1_800_000_000.0 - 1_800_000_000.0f64.rem_euclid(86_400.0) + 18.0 * 3600.0; // 18:00 of a day
        for (span, width) in [(240.0, 520.0), (36_000.0, 520.0), (86_400.0, 1200.0), (30.0, 520.0), (240.0, 120.0)] {
            let mut c = chart(&format!("Time, State
{}, 0
{}, 1
", day + 14.0 * 60.0 + 7.0, day + 14.0 * 60.0 + 7.0 + span));
            let mut s = Texts(vec![]);
            draw(&mut c, &mut s, Rect::new(0.0, 0.0, width, 44.0), 0.0, 1.0, &lk);
            assert!(!s.0.is_empty(), "{span} {width}");
            for (t, l, r) in &s.0 {
                assert!(t.len() == 5 && t.as_bytes()[2] == b':', "hh:mm only: {t}");
                assert!(*l >= c.plot.left - 0.01 && *r <= c.plot.right + 0.01, "inside: {t} {l} {r}");
            }
            for w in s.0.windows(2) {
                assert!(w[1].1 >= w[0].2 - 0.01, "no overlap: {:?}", s.0);
            }
        }
    }
}
