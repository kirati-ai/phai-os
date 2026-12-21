//! Office's chart elements drawn (for Phai Office's เพิ่มองค์ประกอบแผนภูมิ, 2026-12-10): the data table under the
//! plot, error bars, exponential trends and forecasts, labels in their places and with their words, the categories'
//! gridlines between them; and what they bear.

use crate::*;

/// A surface that keeps what is drawn: words with their boxes, lines, thin rectangles.
#[derive(Default)]
struct Paper {
    words: Vec<(String, Rect)>,
    lines: Vec<Vec<(f32, f32)>>,
    rects: Vec<(f32, f32, f32, f32, Rgba)>,
}

impl Surface for Paper {
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        self.rects.push((x, y, w, h, c));
    }
    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, _: f32, c: Rgba, _: bool) {
        self.rects.push((x, y, w, h, c));
    }
    fn line(&mut self, pts: &[(f32, f32)], _: Rgba, _: f32) {
        self.lines.push(pts.to_vec());
    }
    fn area(&mut self, _: &[(f32, f32)], _: f32, _: f32, _: Rgba, _: u8) {}
    fn dot(&mut self, _: f32, _: f32, _: f32, _: Rgba) {}
    fn pie(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: Rgba, _: f32) {}
    fn text(&mut self, s: &str, r: Rect, _: Rgba, _: bool, _: Across, _: Down) {
        self.words.push((s.to_string(), r));
    }
    fn text_width(&mut self, s: &str, _: bool) -> f32 {
        s.chars().count() as f32 * 7.0
    }
    fn text_height(&mut self) -> f32 {
        16.0
    }
}

fn look() -> Look {
    Look::from_theme(Rgba::rgb(255, 255, 255), Rgba::rgb(0, 0, 0), None, None, None, false)
}

/// Office's sample: four categories, three series.
fn sample(kind: &str) -> Chart {
    let mut c = Chart::new();
    c.set("chart_type", kind);
    c.set("zoom", "none");
    c.set("legend", "no");
    c.data = Data {
        headers: ["", "Series 1", "Series 2", "Series 3"].map(String::from).to_vec(),
        labels: ["A", "B", "C", "D"].map(String::from).to_vec(),
        values: vec![vec![4.3, 2.4, 2.0], vec![2.5, 4.4, 2.0], vec![3.5, 1.8, 3.0], vec![4.5, 2.8, 5.2]],
    };
    c
}

fn draw(c: &mut Chart, w: f32, h: f32) -> Paper {
    let mut p = Paper::default();
    c.draw(&mut p, Rect::new(0.0, 0.0, w, h), 1.0, &look(), &|w| w.to_string());
    p
}

/// The data table: the categories once (in its first row, not under the axis too), each series' values and name, its
/// keys only when asked; the plot made room for it.
#[test]
fn the_data_table_stands_under_the_plot() {
    let mut plain = sample("column");
    draw(&mut plain, 600.0, 400.0);
    for keys in [false, true] {
        let mut c = sample("column");
        assert!(c.set("data_table", if keys { "keys" } else { "show" }));
        let p = draw(&mut c, 600.0, 400.0);
        for cat in ["A", "B", "C", "D"] {
            assert_eq!(p.words.iter().filter(|w| w.0 == cat).count(), 1, "{cat}: once, in the table");
        }
        for w in ["4.3", "4.4", "5.2", "Series 1", "Series 3"] {
            assert!(p.words.iter().any(|x| x.0 == w), "{w}");
        }
        assert!(c.plot.bottom < plain.plot.bottom - 40.0, "room for four rows: {} {}", c.plot.bottom, plain.plot.bottom);
        // a series' name stands left of the plot, its values under their columns
        let name = p.words.iter().find(|w| w.0 == "Series 2").unwrap().1;
        assert!(name.right <= c.plot.left + 1.0 && name.top > c.plot.bottom, "{name:?}");
        let keys_drawn = p.rects.iter().filter(|r| (r.2 - 6.0).abs() < 0.01 && (r.3 - 6.0).abs() < 0.01).count();
        assert_eq!(keys_drawn, if keys { 3 } else { 0 });
    }
    // a bar chart's table too, under its values' numbers
    let mut c = sample("bar");
    c.set("data_table", "show");
    let p = draw(&mut c, 600.0, 400.0);
    assert!(p.words.iter().any(|w| w.0 == "Series 2" && w.1.top > c.plot.bottom));
    // none for a pie
    let mut c = sample("pie");
    c.set("data_table", "keys");
    assert!(!draw(&mut c, 400.0, 300.0).words.iter().any(|w| w.0 == "Series 2"));
}

/// Error bars as Office's equations say, and drawn: a bar and its two caps at each point.
#[test]
fn error_bars_are_as_office_counts_them() {
    let v = [1.0, 2.0, 3.0, 4.0, f64::NAN];
    let se = ErrorBar::StdErr.spans(&v);
    assert!((se[0].unwrap().1 - (30.0f64 / 12.0).sqrt()).abs() < 1e-12 && se[4].is_none());
    let sd = ErrorBar::StdDev(1.0).spans(&v);
    assert_eq!(sd[3].unwrap().0, 2.5, "at the mean");
    assert!((sd[0].unwrap().1 - (5.0f64 / 3.0).sqrt()).abs() < 1e-12);
    assert_eq!(ErrorBar::Percent(5.0).spans(&v)[3], Some((4.0, 0.2)));
    assert_eq!(ErrorBar::from_name("percent 10"), ErrorBar::Percent(10.0));
    assert_eq!(ErrorBar::from_name("stddev"), ErrorBar::StdDev(1.0));
    assert_eq!(ErrorBar::from_name("fixed -2"), ErrorBar::Fixed(1.0), "a negative amount: the default");
    assert_eq!(ErrorBar::from_name("?"), ErrorBar::None);
    // one point, none: no deviation, no panic
    assert_eq!(ErrorBar::StdDev(1.0).spans(&[3.0]), vec![Some((3.0, 0.0))]);
    for kind in ["column", "bar", "line"] {
        let mut c = sample(kind);
        let before = draw(&mut c, 600.0, 400.0).lines.len();
        for k in 0..3 {
            c.set_series(k, "error_bars", "stderr");
        }
        let after = draw(&mut c, 600.0, 400.0).lines.len();
        assert_eq!(after - before, 3 * 4 * 3, "{kind}: each of twelve points a bar and two caps");
    }
}

/// Trends: an exponential curve, a forecast two categories past the last (the axis made longer for them), a trend on
/// columns too.
#[test]
fn trends_curve_and_forecast() {
    let mut c = sample("line");
    draw(&mut c, 600.0, 400.0);
    let step = c.xs[1] - c.xs[0];
    c.set_series(0, "trend", "linear");
    c.set_series(0, "trend_forward", "2");
    draw(&mut c, 600.0, 400.0);
    let step2 = c.xs[1] - c.xs[0];
    assert!((step2 * 6.0 - step * 4.0).abs() < 8.0, "six places for four categories and two ahead: {step} {step2}");
    let mut c = sample("column");
    let before = draw(&mut c, 600.0, 400.0).lines.len();
    c.set_series(0, "trend", "exp");
    let after = draw(&mut c, 600.0, 400.0).lines.len();
    assert!(after > before, "a curve over the columns");
    assert_eq!(style::Trend::from_name("Exponential"), style::Trend::Exp);
    // nothing above nought: no curve, no panic
    let mut c = sample("line");
    c.data.values.iter_mut().for_each(|r| r[0] = -1.0);
    c.set_series(0, "trend", "exp");
    draw(&mut c, 600.0, 400.0);
}

/// Labels: in the middle, by the end or by the base of a column; beside a line's point; with the series' and the
/// category's names as Office joins them.
#[test]
fn labels_stand_where_they_are_placed() {
    let at = |place: &str, kind: &str| {
        let mut c = sample(kind);
        c.set_series(2, "show_values", "yes");
        c.set_series(2, "value_position", place);
        let p = draw(&mut c, 600.0, 400.0);
        let r = p.words.iter().find(|w| w.0 == "5.2").map(|w| w.1).unwrap_or_else(|| panic!("{place}"));
        (r, c.plot)
    };
    let (base, plot) = at("inside_base", "column");
    let (end, _) = at("inside_end", "column");
    let (mid, _) = at("center", "column");
    let (out, _) = at("outside_end", "column");
    assert!(base.bottom > end.bottom && base.bottom <= plot.bottom, "{base:?} {end:?}");
    assert!(mid.top < base.top && mid.top > out.top && out.bottom <= end.top + 1.0, "{mid:?} {out:?} {end:?}");
    let (right, _) = at("right", "line");
    let (left, _) = at("left", "line");
    assert!(right.left > left.right);
    let mut c = sample("line");
    c.set_series(0, "show_values", "yes");
    c.set_series(0, "value_words", "series,category,value");
    let p = draw(&mut c, 900.0, 500.0);
    assert!(p.words.iter().any(|w| w.0 == "Series 1, A, 4.3"), "{:?}", p.words.iter().map(|w| &w.0).collect::<Vec<_>>());
    assert_eq!(ValueWords::from_name("category").join("s", "A", "1"), "A");
}

/// A forecast's places past the last category, as Office draws them: their gridlines between them (seven for four
/// and two ahead) and empty columns of the data table under them (seven edges); no names there; on bars too; a
/// forecast of a thousand places stays within the axis.
#[test]
fn a_forecast_s_places_get_gridlines_and_table_columns() {
    let vertical = |p: &Paper, plot: Rect| p.rects.iter().filter(|r| r.2 == 1.0 && (r.3 - (plot.bottom - plot.top)).abs() < 1.0).count();
    let mut c = sample("column");
    c.set("x_grid", "solid");
    c.set("x_between", "yes");
    c.set_series(0, "trend", "linear");
    c.set_series(0, "trend_forward", "2");
    let p = draw(&mut c, 600.0, 400.0);
    assert_eq!(vertical(&p, c.plot), 7, "four categories and two ahead: seven lines between");
    // the last line at the plot's right edge, under the forecast's end
    let right = p.rects.iter().filter(|r| r.2 == 1.0 && (r.3 - (c.plot.bottom - c.plot.top)).abs() < 1.0).map(|r| r.0).fold(f32::MIN, f32::max);
    assert!((right - c.plot.right).abs() <= 2.0, "{right} {:?}", c.plot);
    // the table: an edge for each of the six places and one more, from the plot's left to its right
    c.set("x_grid", "none");
    c.set("data_table", "show");
    let p = draw(&mut c, 600.0, 400.0);
    let table_top = c.plot.bottom;
    let edges: Vec<f32> = p.rects.iter().filter(|r| r.2 == 1.0 && r.1 >= table_top - 1.0 && r.3 > 20.0).map(|r| r.0).collect();
    assert!(edges.len() >= 7, "{edges:?}");
    let widest = edges.iter().copied().fold(f32::MIN, f32::max);
    assert!((widest - c.plot.right).abs() <= 2.0, "the table under the forecast too: {widest} {:?}", c.plot);
    for cat in ["A", "B", "C", "D"] {
        assert_eq!(p.words.iter().filter(|w| w.0 == cat).count(), 1, "{cat}");
    }
    // bars (their categories down, the table's columns shared across)
    let mut b = sample("bar");
    b.set("data_table", "show");
    b.set_series(0, "trend", "linear");
    b.set_series(0, "trend_forward", "2");
    draw(&mut b, 600.0, 400.0);
    // what if: a thousand places ahead (the most), a table and gridlines: drawn in time, within the plot
    c.set("x_grid", "solid");
    c.set_series(0, "trend_forward", "5000");
    let t = std::time::Instant::now();
    let p = draw(&mut c, 600.0, 400.0);
    assert!(t.elapsed().as_secs_f32() < 5.0);
    assert!(p.rects.iter().filter(|r| r.2 == 1.0).all(|r| r.0 <= c.plot.right + 2.0), "nothing past the plot");
    assert!(vertical(&p, c.plot) <= 400, "thinned: {}", vertical(&p, c.plot));
}

/// The categories' gridlines between them (five for four), their minor ones at their middles.
#[test]
fn category_gridlines_stand_between() {
    let mut c = sample("column");
    let vertical = |p: &Paper, plot: Rect| p.rects.iter().filter(|r| r.2 == 1.0 && (r.3 - (plot.bottom - plot.top)).abs() < 1.0).count();
    let p = draw(&mut c, 600.0, 400.0);
    assert_eq!(vertical(&p, c.plot), 0);
    c.set("x_grid", "solid");
    c.set("x_between", "yes");
    let p = draw(&mut c, 600.0, 400.0);
    assert_eq!(vertical(&p, c.plot), 5);
    c.set("x_minor_grid", "solid");
    let p = draw(&mut c, 600.0, 400.0);
    assert_eq!(vertical(&p, c.plot), 9);
}

/// What if: ten thousand categories with a table, error bars, trends and labels: drawn in time, the table's words
/// only where they fit (none), the gridlines thinned.
#[test]
fn what_if_thousands_of_points_carry_every_element() {
    let mut c = sample("column");
    c.data.labels = (0..10_000).map(|i| format!("ข้อ {i}")).collect();
    c.data.values = (0..10_000).map(|i| vec![i as f64 % 7.0, 1.0, 2.0]).collect();
    c.set("data_table", "keys");
    c.set("x_grid", "solid");
    c.set("x_between", "yes");
    for k in 0..3 {
        c.set_series(k, "error_bars", "stddev 2");
        c.set_series(k, "trend", "exp");
        c.set_series(k, "trend_forward", "3");
        c.set_series(k, "show_values", "yes");
        c.set_series(k, "value_position", "center");
    }
    let t = std::time::Instant::now();
    let p = draw(&mut c, 800.0, 500.0);
    assert!(t.elapsed().as_secs_f32() < 5.0, "{:?}", t.elapsed());
    assert!(p.words.len() < 200, "{} words", p.words.len());
    assert!(p.rects.len() < 200_000);
}
