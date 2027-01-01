//! Phai's charts, drawn the same way wherever they show: columns, bars, lines, areas, a pie, a
//! doughnut or candlesticks. Its data is a table: the first row names the columns - what the
//! categories are, then each series - and each row after it is a category and its values
//! (`Month, Sales, Cost` / `Jan, 120, 80`). Candlesticks take `Day, Open, High, Low, Close`.
//!
//! [`Chart::draw`] lays a chart out and draws it on a [`Surface`]: phai-ui's is GDI+ on a window,
//! phai-web's a `<canvas>` - so a chart on a form looks the same on Windows and in a browser.
//! [`Chart::hit`] says what is under the mouse, from where the last drawing put things.

mod dial;
mod legend;
mod more;
pub mod plot;
pub mod round;
mod states;
pub mod style;
pub mod svg;
pub use dial::{parse_bins, parse_sectors, Rose};
pub use round::{PieLabels, PieWords};
pub use style::{format_number, number_or_none, parse_color, parse_marks, parse_palette, yes, Axis, Dash, Empty, ErrorBar, Mark, Marker, Style, Trend, ValueAt, ValueWords};

/// A colour with how opaque it is (255: solid).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
        Rgba { r, g, b, a: 255 }
    }

    /// The same colour, `a` opaque.
    pub const fn alpha(self, a: u8) -> Rgba {
        Rgba { a, ..self }
    }

    /// Part way from `self` to `to`.
    pub fn mix(self, to: Rgba, t: f32) -> Rgba {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8;
        Rgba { r: m(self.r, to.r), g: m(self.g, to.g), b: m(self.b, to.b), a: m(self.a, to.a) }
    }

    /// As CSS writes it: `rgba(18,133,95,1)`.
    pub fn css(self) -> String {
        format!("rgba({},{},{},{:.3})", self.r, self.g, self.b, self.a as f32 / 255.0)
    }
}

/// What the chart draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Type {
    /// Upright bars, each series side by side.
    #[default]
    Column,
    /// Bars lying across.
    Bar,
    Line,
    /// A line with the room under it filled.
    Area,
    /// The first series' values as slices of a circle.
    Pie,
    /// A pie with a hole, its total in the middle.
    Doughnut,
    /// Open, high, low and close for each category - a market's days.
    Candlestick,
    /// A dial 0-360 with a needle for each series, from the last row ([`dial`]).
    Compass,
    /// The time the wind blew from each direction, stacked by speed ([`dial`]).
    Windrose,
    /// A helideck seen from above with its wind sock blowing as the last row says ([`dial`]).
    Windsock,
    /// Points at X (the first column: numbers or times) and Y.
    Scatter,
    /// One value on a dial with coloured bands: the first series' last.
    Gauge,
    /// Each series a shape round the categories.
    Radar,
    /// A table of colours: categories down, series across.
    Heatmap,
    /// What something was over time, as coloured stretches, with a cursor to look back ([`states`]).
    States,
}

impl Type {
    /// By its `.phf` name: `column`, `bar`, `line`, `area`, `pie`, `doughnut`, `candlestick`.
    pub fn from_name(s: &str) -> Type {
        match s.trim().to_ascii_lowercase().as_str() {
            "bar" => Type::Bar,
            "line" => Type::Line,
            "area" => Type::Area,
            "pie" => Type::Pie,
            "doughnut" | "donut" => Type::Doughnut,
            "candlestick" | "candle" | "stock" => Type::Candlestick,
            "compass" | "dial" => Type::Compass,
            "windrose" | "wind_rose" | "rose" => Type::Windrose,
            "windsock" | "wind_sock" | "helideck" => Type::Windsock,
            "scatter" | "xy" | "point" | "bubble" => Type::Scatter,
            "gauge" | "meter" => Type::Gauge,
            "radar" | "spider" => Type::Radar,
            "heatmap" | "heat_map" | "heat" => Type::Heatmap,
            "states" | "timeline" | "state" => Type::States,
            _ => Type::Column,
        }
    }

    /// A pie or a doughnut.
    pub fn round(self) -> bool {
        matches!(self, Type::Pie | Type::Doughnut)
    }
}

/// The chart's table: the columns' names, then a category and its values for each row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    /// What the categories are (`Month`), then each series' name.
    pub headers: Vec<String>,
    pub labels: Vec<String>,
    /// For each category, its value in each series (NaN where a cell is empty or not a number).
    pub values: Vec<Vec<f64>>,
}

impl Data {
    /// From lines of text, a comma (or a tab) between cells, the first line the headings. Numbers
    /// may have thousands commas inside quotes: `"1,200"`.
    pub fn parse(text: &str) -> Data {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        let mut d = Data::default();
        let Some(head) = lines.next() else { return d };
        d.headers = cells(head);
        for l in lines {
            let mut c = cells(l);
            if c.is_empty() {
                continue;
            }
            let label = c.remove(0);
            d.labels.push(label);
            d.values.push(c.iter().map(|v| number(v)).collect());
        }
        d
    }

    /// Rows of cells as the text [`Data::parse`] reads: a cell with a comma in quotes.
    pub fn text_of(rows: &[Vec<String>]) -> String {
        let lines: Vec<String> = rows.iter().map(|r| r.iter().map(|c| if c.contains(',') { format!("\"{c}\"") } else { c.clone() }).collect::<Vec<_>>().join(",")).collect();
        lines.join("\n")
    }

    /// The table's text with its first line (the headings) put as `heads`, each cell quoted when it
    /// has a comma: the headings in the program's language, the values as they were (a client project's
    /// request: a chart's series named in Thai).
    pub fn with_heads(text: &str, heads: &[&str]) -> String {
        let head = heads.iter().map(|c| if c.contains(',') || c.contains('"') { format!("\"{}\"", c.replace('"', "")) } else { c.to_string() }).collect::<Vec<_>>().join(",");
        let mut lines = text.lines().skip_while(|l| l.trim().is_empty());
        let _ = lines.next();
        std::iter::once(head).chain(lines.map(str::to_string)).collect::<Vec<_>>().join("\n")
    }

    /// The series' names: the headings after the first, or "Series 1"... where there are none.
    pub fn series(&self) -> Vec<String> {
        let n = self.values.iter().map(Vec::len).max().unwrap_or(0).max(self.headers.len().saturating_sub(1));
        (0..n).map(|i| self.headers.get(i + 1).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Series {}", i + 1))).collect()
    }

    /// Category `row`'s value in series `series`; NaN where there is none.
    pub fn value(&self, row: usize, series: usize) -> f64 {
        self.values.get(row).and_then(|r| r.get(series)).copied().unwrap_or(f64::NAN)
    }
}

/// A line's cells: split at commas or tabs, outside double quotes, trimmed.
fn cells(line: &str) -> Vec<String> {
    let tab = line.contains('\t');
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => quoted = !quoted,
            '\t' if tab && !quoted => out.push(std::mem::take(&mut cur).trim().to_string()),
            ',' if !tab && !quoted => out.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(ch),
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn number(s: &str) -> f64 {
    s.trim().replace([',', '฿', '$', '%', ' '], "").parse::<f64>().unwrap_or(f64::NAN)
}

/// A round step for an axis of `range` cut in about `parts`: 1, 2, 2.5 or 5 times a power of ten.
pub fn nice_step(range: f64, parts: f64) -> f64 {
    if range.is_nan() || range <= 0.0 || !range.is_finite() {
        return 1.0;
    }
    let raw = range / parts.max(1.0);
    let p = 10f64.powf(raw.log10().floor());
    let f = raw / p;
    let m = if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 2.5 {
        2.5
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    m * p
}

/// A number as an axis or a tip shows it: thousands grouped, the decimals the step needs.
pub fn show_number(v: f64, step: f64) -> String {
    // As many decimals as the step has: 2.5 one, 0.25 two, 250 none.
    let decimals = if step == 0.0 {
        if v.fract().abs() > 1e-9 { 2 } else { 0 }
    } else {
        (0..6)
            .find(|d| {
                let m = step * 10f64.powi(*d as i32);
                (m - m.round()).abs() < 1e-6 * m.abs().max(1.0)
            })
            .unwrap_or(6)
    };
    let s = format!("{:.*}", decimals, v.abs());
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i.to_string(), Some(f.to_string())),
        None => (s.clone(), None),
    };
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out = format!("{out}.{f}");
    }
    if v < 0.0 && out.chars().any(|c| c.is_ascii_digit() && c != '0') {
        out.insert(0, '-');
    }
    out
}

/// The series' colours: the theme's accent first, then colours apart from it and each other.
pub fn palette(accent: Option<Rgba>) -> Vec<Rgba> {
    let first = accent.unwrap_or(Rgba::rgb(0xc2, 0x41, 0x0c));
    let mut out = vec![first];
    // one too like the accent (a blue theme's second blue) left out: two series never look alike
    let near = |c: Rgba| (c.r as i32 - first.r as i32).abs() + (c.g as i32 - first.g as i32).abs() + (c.b as i32 - first.b as i32).abs() < 120;
    for c in [(0x3b, 0x82, 0xf6), (0xf5, 0x9e, 0x0b), (0xef, 0x44, 0x44), (0x8b, 0x5c, 0xf6), (0x06, 0xb6, 0xd4), (0xec, 0x48, 0x99), (0x84, 0xcc, 0x16), (0x64, 0x74, 0x8b), (0x12, 0x85, 0x5f), (0xc2, 0x41, 0x0c)] {
        let c = Rgba::rgb(c.0, c.1, c.2);
        if !near(c) {
            out.push(c);
        }
    }
    out
}

/// A candle that closed higher than it opened.
pub const UP: Rgba = Rgba::rgb(0x16, 0xa3, 0x4a);
/// One that closed lower.
pub const DOWN: Rgba = Rgba::rgb(0xdc, 0x26, 0x26);

/// The colours it is drawn in: what is behind it, the words, quiet words, lines, the series'.
#[derive(Clone, Debug)]
pub struct Look {
    pub back: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub grid: Rgba,
    pub axis: Rgba,
    /// The box with the values under the mouse.
    pub card: Rgba,
    pub palette: Vec<Rgba>,
    /// Room inside its edge, design pixels (`padding`); none (and 0): 12.
    pub pad: Option<f32>,
    /// A line round it this wide, design pixels (`border-width`, in `axis`'s colour), its corners
    /// this round (`border-radius`), what is outside them `outside` (the window it stands on).
    /// A browser draws these itself: there they stay 0.
    pub frame: f32,
    pub radius: f32,
    pub outside: Option<Rgba>,
}

impl Look {
    /// From a theme's colours: its background and words, and (when it has them) its `--muted`,
    /// `--border` and `--accent`; `dark` gives the values' box a lighter card.
    pub fn from_theme(back: Rgba, text: Rgba, muted: Option<Rgba>, border: Option<Rgba>, accent: Option<Rgba>, dark: bool) -> Look {
        let line = border.unwrap_or(text.mix(back, 0.8));
        Look {
            back,
            text,
            muted: muted.unwrap_or(text.mix(back, 0.45)),
            grid: line.mix(back, 0.45),
            axis: line,
            card: if dark { back.mix(Rgba::rgb(255, 255, 255), 0.08) } else { Rgba::rgb(255, 255, 255) },
            palette: palette(accent),
            pad: None,
            frame: 0.0,
            radius: 0.0,
            outside: None,
        }
    }
}

/// A rectangle in the surface's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect { left, top, right, bottom }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Across {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Down {
    Top,
    Middle,
    Bottom,
}

/// What a chart is drawn on. Shapes are smooth (anti-aliased); words are one line, cut with an
/// ellipsis when they do not fit their rectangle.
pub trait Surface {
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba);
    /// A rectangle with its corners rounded by `r` - only the top ones when `top_only`.
    #[allow(clippy::too_many_arguments)]
    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba, top_only: bool);
    /// A line through `pts`, `width` wide, its joins round.
    fn line(&mut self, pts: &[(f32, f32)], c: Rgba, width: f32);
    /// The room between `pts` and the line across at `base` filled: `c` at the top of the chart
    /// (`top`), fading to `c` `faint` opaque at the base.
    fn area(&mut self, pts: &[(f32, f32)], base: f32, top: f32, c: Rgba, faint: u8);
    /// A filled circle.
    fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgba);
    /// A slice of the circle in square `x, y, d, d`: from `start` degrees (0 at the right, going
    /// round the way a clock does) for `sweep`; its edge `edge_w` wide in `edge`.
    #[allow(clippy::too_many_arguments)]
    fn pie(&mut self, x: f32, y: f32, d: f32, start: f32, sweep: f32, c: Rgba, edge: Rgba, edge_w: f32);
    /// Words in `r` - bold or not - placed as `across` and `down` say.
    fn text(&mut self, s: &str, r: Rect, c: Rgba, bold: bool, across: Across, down: Down);
    fn text_width(&mut self, s: &str, bold: bool) -> f32;
    /// A line of words' height.
    fn text_height(&mut self) -> f32;
    /// A shape closed by `pts`, filled. A surface without it draws its outline.
    fn polygon(&mut self, pts: &[(f32, f32)], c: Rgba) {
        if pts.len() > 1 {
            let mut v = pts.to_vec();
            v.push(pts[0]);
            self.line(&v, c, 1.0);
        }
    }
    /// Words turned by `degrees` (-90: up the left) about `x, y` - for 90 and -90 centred on it
    /// (an axis' title), for others ending there (names along an axis). A surface that cannot
    /// turn words writes them level.
    fn text_turned(&mut self, s: &str, x: f32, y: f32, degrees: f32, c: Rgba, bold: bool) {
        let w = self.text_width(s, bold);
        let h = self.text_height();
        if degrees.abs() > 89.0 {
            self.text(s, Rect::new(x, y - w / 2.0, x + w + 2.0, y + w / 2.0), c, bold, Across::Left, Down::Middle);
        } else {
            self.text(s, Rect::new(x - w - 2.0, y, x, y + h), c, bold, Across::Right, Down::Top);
        }
    }
    /// What is drawn from now on kept inside `r`; `None`: everywhere again. A surface without
    /// it draws everywhere.
    fn clip(&mut self, r: Option<Rect>) {
        let _ = r;
    }
    /// Words `size` pixels high in the middle of `r` (a dial's bearing in big digits). A surface
    /// with one size of words writes them as [`Surface::text`] does.
    fn big_text(&mut self, s: &str, r: Rect, c: Rgba, bold: bool, size: f32) {
        let _ = size;
        self.text(s, r, c, bold, Across::Center, Down::Middle);
    }
}

/// Where a chart's legend is (`LegendDocking`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dock {
    #[default]
    Top,
    Right,
    Bottom,
}

impl Dock {
    /// By its `.phf` name: `top`, `right`, `bottom` (anything else: top).
    pub fn from_name(s: &str) -> Dock {
        match s.trim().to_ascii_lowercase().as_str() {
            "right" => Dock::Right,
            "bottom" => Dock::Bottom,
            _ => Dock::Top,
        }
    }
}

/// The time of day a category's name says, in seconds: `11:05`, `11:05:30`, or a date then the
/// time (`2026-12-06 11:05`); none when it is not a time.
pub fn clock(label: &str) -> Option<f64> {
    let t = label.trim().rsplit([' ', 'T']).next()?;
    let mut parts = t.split(':');
    let h: f64 = parts.next()?.trim().parse().ok()?;
    let m: f64 = parts.next()?.trim().parse().ok()?;
    let s: f64 = match parts.next() {
        Some(p) => p.trim().parse().ok()?,
        None => 0.0,
    };
    let ok = parts.next().is_none() && (0.0..48.0).contains(&h) && (0.0..60.0).contains(&m) && (0.0..61.0).contains(&s);
    ok.then_some(h * 3600.0 + m * 60.0 + s)
}

/// Where along a time axis its names go: for categories whose names are times (each a moment
/// later than the one before, a new day where the clock goes back), the round times - every 1, 5,
/// 15 minutes, an hour... as `room` pixels allow names `name_w` wide (`00:00`), or `secs_w` wide
/// when the marks are under a minute apart and their names say seconds too (`00:00:00`) - as
/// (where between categories, from 0 for the first, and the name); none when the names are not times.
/// `least`: the shortest step between marks, in seconds - 60 for whole minutes only (`x_format =
/// "HH:mm"`: no seconds under the axis; the owner, 2026-12-08: "วินาทีไม่แสดง"); then a span under a
/// minute is named by its minute at the start.
pub fn time_marks(labels: &[String], room: f32, name_w: f32, secs_w: f32, least: f64) -> Option<Vec<(f32, String)>> {
    if labels.len() < 2 {
        return None;
    }
    let mut times = Vec::with_capacity(labels.len());
    let mut day = 0.0;
    for l in labels {
        let mut t = clock(l)? + day;
        if let Some(&prev) = times.last() {
            if t < prev - 1.0 {
                day += 86_400.0;
                t += 86_400.0;
            }
        }
        times.push(t);
    }
    let span = times[times.len() - 1] - times[0];
    if span <= 0.0 {
        return None;
    }
    const STEPS: [f64; 17] = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0, 7200.0, 10_800.0, 21_600.0, 43_200.0];
    // (yadana-ems' session: a minute of readings once a second named every 5 s with `name_w` of
    // `00:00` drew `13:58:10` over `13:58:15`)
    let fits = |iv: f64| (span / iv + 1.0) as f32 * if iv < 60.0 { secs_w.max(name_w) } else { name_w } <= room.max(1.0);
    let iv = STEPS.iter().copied().filter(|iv| *iv >= least).find(|iv| fits(*iv)).unwrap_or(86_400.0);
    let show = |b: f64| {
        let d = b.rem_euclid(86_400.0).round() as u64;
        if iv < 60.0 {
            format!("{:02}:{:02}:{:02}", d / 3600, d / 60 % 60, d % 60)
        } else {
            format!("{:02}:{:02}", d / 3600, d / 60 % 60)
        }
    };
    let mut out = Vec::new();
    if times[0].rem_euclid(iv) < 1e-6 {
        out.push((0.0, show(times[0])));
    }
    for i in 1..times.len() {
        let (a, b) = (times[i - 1], times[i]);
        let mut mark = (a / iv).floor() * iv + iv;
        // every round time in the gap (a long gap may hold several), each where it falls
        while mark <= b + 1e-6 {
            let f = if b > a { ((mark - a) / (b - a)) as f32 } else { 1.0 };
            out.push((i as f32 - 1.0 + f, show(mark)));
            mark += iv;
        }
    }
    if out.is_empty() && least >= 60.0 {
        out.push((0.0, show((times[0] / 60.0).floor() * 60.0)));
    }
    Some(out)
}

/// How columns, bars and areas stand: side by side, one on another, or as shares of 100%.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Stack {
    #[default]
    None,
    Stacked,
    Percent,
}

/// What dragging and the mouse wheel zoom into at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Zoom {
    None,
    /// Along the categories (time).
    #[default]
    X,
    Y,
    XY,
}

/// A drag at run time: choosing a part to zoom into, or moving the part shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub start: (f32, f32),
    pub now: (f32, f32),
    pub pan: bool,
    view0: (f64, f64),
}

/// A chart: what it shows and how, and where its last drawing put things (for the mouse).
#[derive(Clone, Debug)]
pub struct Chart {
    pub kind: Type,
    pub title: String,
    pub subtitle: String,
    pub title_align: Across,
    pub data: Data,
    pub legend: bool,
    /// Where the legend is: over the chart, beside it on the right or under it.
    pub legend_at: Dock,
    pub legend_title: String,
    /// Each series' last value after its name.
    pub legend_values: bool,
    /// The legend's names at the start, the middle or the end of their side.
    pub legend_align: Across,
    /// The legend's names in this many columns of one width; 0: each as wide as it is.
    pub legend_columns: usize,
    /// How the values in the box under the mouse are written (`0.0 kn`); empty: each series' own.
    pub tooltip_format: String,
    /// A scatter chart drawn as bubbles: each series' next column its bubbles' sizes.
    pub bubble: bool,
    /// How far it has grown in, 0 to 1 (1: all there): its program moves it while the chart's
    /// `transition` runs, after its data is replaced.
    pub grow: f32,
    /// How many categories [`Chart::add_point`] keeps; 0 all.
    pub max_points: usize,
    /// The category (or slice) under the mouse, shown with its values.
    pub hot: Option<usize>,
    /// A compass's shaded bearings, (from, to) clockwise: where no helicopter may land.
    pub sectors: Vec<(f64, f64)>,
    /// A wind rose's speed bands' upper edges; none: 5, 10, 20.
    pub bins: Vec<f64>,
    /// A wind rose's calm speed (below it, calm); none: 1.
    pub calm: Option<f64>,
    /// A wind rose's sectors; 0: 16.
    pub directions: usize,
    /// How a helideck's H is turned, degrees clockwise (the platform's heading).
    pub heading: f64,
    /// Its colours in place of the theme's (`Palette`).
    pub palette: Option<Vec<Rgba>>,
    /// The drawing's own background (`PlotBackColor`).
    pub plot_back: Option<Rgba>,
    /// The words while there is no data; empty: "No data yet".
    pub empty_text: String,
    /// Each point of a line or an area marked, each series its own shape.
    pub markers: bool,
    /// Values that go round, as directions do (360): a line crossing north leaves at one edge and
    /// comes back at the other, not a spike across the chart; its axis 0 to this unless set.
    pub wrap: Option<f64>,
    /// The axes: across, up the left, up the right.
    pub x: Axis,
    pub y: Axis,
    pub y2: Axis,
    /// Each series' own settings, by place.
    pub styles: Vec<Style>,
    pub stacked: Stack,
    /// How much of its room a group of columns fills, 0.05 to 1.
    pub bar_width: f32,
    /// Columns' corners in design pixels; none: rounded a little.
    pub bar_corner: Option<f32>,
    /// Where a pie starts, degrees from the top.
    pub pie_start: f32,
    pub clockwise: bool,
    /// A doughnut's hole, a share of its width.
    pub hole: f32,
    pub pie_labels: PieLabels,
    pub pie_words: PieWords,
    /// The data table under the plot (Office's ตารางข้อมูล): Some(with each series' key), None: none.
    pub table: Option<bool>,
    /// Slices pulled out, by name.
    pub explode: Vec<String>,
    /// Slices smaller than this percent gathered as "Others".
    pub others_below: Option<f64>,
    /// A doughnut's middle in place of "Total".
    pub center_text: String,
    pub up: Rgba,
    pub down: Rgba,
    /// Candles that rose drawn hollow.
    pub hollow: bool,
    /// A fifth column as bars along the bottom.
    pub volume: bool,
    /// Lines and bands across (`ReferenceLines`).
    pub marks: Vec<Mark>,
    pub zoom: Zoom,
    pub crosshair: bool,
    /// Design pixels it grows down by while the mouse is over it, above what is under it - a
    /// thin strip opened up to be read and dragged (`hover_grow`; 0: it stays as it is).
    pub hover_grow: f32,
    /// Its own menu on a right click: copy, save as PNG, SVG or CSV, print, the whole.
    pub menu: bool,
    /// The part zoomed into, along the categories (their places from 0) or a scatter chart's X.
    pub view: Option<(f64, f64)>,
    /// The values zoomed into.
    pub yview: Option<(f64, f64)>,
    /// Series hidden by a click on their names in the legend.
    pub off: Vec<bool>,
    /// The mouse over it, and what it is dragging.
    pub pointer: Option<(f32, f32)>,
    pub drag: Option<Drag>,
    // where the last drawing put things
    pub(crate) xs: Vec<f32>,
    pub(crate) plot: Rect,
    pub(crate) slices: Vec<(f32, f32)>,
    pub(crate) slice_of: Vec<Option<usize>>,
    pub(crate) center: (f32, f32, f32),
    pub(crate) legend_hits: Vec<(Rect, usize)>,
    pub(crate) along: Option<plot::Along>,
    pub(crate) yscale: Option<plot::Scale>,
    pub(crate) y2scale: Option<plot::Scale>,
    /// Each mark drawn - a column's box, a point - with its series and category, for a click.
    pub(crate) spots: Vec<(Rect, usize, usize)>,
    /// A pixel's design size the last drawing had (1 at 96 DPI).
    pub(crate) scale: f32,
    /// Where a button went down, and the zoom then: a click, or a zoom changed by the time it is let go.
    pressed_at: Option<(f32, f32)>,
    zoom_then: (Option<(f64, f64)>, Option<(f64, f64)>),
    /// What the user did, for the program's events: read with [`Chart::take_happened`].
    happened: Vec<Happened>,
    /// A states strip's cursor: the time looked at (`None`: none shown), moved by a click or a drag.
    pub cursor: Option<f64>,
    /// The cursor being dragged along a states strip.
    scrubbing: bool,
}

/// What the user did to a chart, for its program: its events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happened {
    /// A point, column or slice clicked: its series and its category, from 0.
    PointClicked { series: usize, index: usize },
    /// Zoomed in, moved along or shown all again by the mouse or the keys.
    ZoomChanged,
    /// A series hidden or shown by a click on its name in the legend.
    SeriesToggled(usize),
}

impl Default for Chart {
    fn default() -> Chart {
        Chart {
            kind: Type::Column,
            title: String::new(),
            subtitle: String::new(),
            title_align: Across::Left,
            data: Data::default(),
            legend: true,
            legend_at: Dock::Top,
            legend_title: String::new(),
            legend_values: false,
            legend_align: Across::Left,
            legend_columns: 0,
            tooltip_format: String::new(),
            bubble: false,
            grow: 1.0,
            max_points: 0,
            hot: None,
            sectors: vec![],
            bins: vec![],
            calm: None,
            directions: 0,
            heading: 0.0,
            palette: None,
            plot_back: None,
            empty_text: String::new(),
            markers: false,
            wrap: None,
            x: Axis::categories(),
            y: Axis::values(),
            y2: Axis::values(),
            styles: vec![],
            stacked: Stack::None,
            bar_width: 0.72,
            bar_corner: None,
            pie_start: 0.0,
            clockwise: true,
            hole: 0.58,
            pie_labels: PieLabels::None,
            pie_words: PieWords::Percent,
            table: None,
            explode: vec![],
            others_below: None,
            center_text: String::new(),
            up: UP,
            down: DOWN,
            hollow: false,
            volume: false,
            marks: vec![],
            zoom: Zoom::X,
            crosshair: false,
            hover_grow: 0.0,
            menu: true,
            view: None,
            yview: None,
            off: vec![],
            pointer: None,
            drag: None,
            xs: vec![],
            plot: Rect::default(),
            slices: vec![],
            slice_of: vec![],
            center: (0.0, 0.0, 0.0),
            legend_hits: vec![],
            along: None,
            yscale: None,
            y2scale: None,
            spots: vec![],
            scale: 1.0,
            pressed_at: None,
            zoom_then: (None, None),
            happened: vec![],
            cursor: None,
            scrubbing: false,
        }
    }
}

/// Every setting [`Chart::set`] knows, by its `.phf` name (besides each axis' own: `x_`, `y_` and
/// `y2_` before one of [`AXIS_NAMES`]).
pub const NAMES: &[&str] = &[
    "chart_type", "text", "subtitle", "title_align", "legend", "legend_docking", "legend_title", "legend_values", "legend_align",
    "legend_columns", "tooltip_format", "max_points",
    "sectors", "speed_bins", "calm", "heading", "directions", "palette", "plot_back_color", "empty_text", "markers", "wrap",
    "stacked", "bar_width", "bar_corner", "pie_start", "pie_clockwise", "hole_size", "pie_labels", "pie_format", "explode",
    "others_below", "center_text", "up_color", "down_color", "hollow", "volume", "reference_lines", "zoom", "crosshair",
    "chart_menu", "hover_grow", "data_table",
];

/// The names each axis takes after its letter (`x_title`, `y_min`, `y2_format`...).
pub const AXIS_NAMES: &[&str] = &["min", "max", "step", "minor_step", "title", "format", "labels", "reversed", "log", "grid", "minor_grid", "visible", "crossing", "label_angle", "between"];

impl Chart {
    /// An empty chart of columns with its legend.
    pub fn new() -> Chart {
        Chart::default()
    }

    /// One setting by its `.phf` name and its value as words, as the form, code and Studio's
    /// Properties give it - the same names everywhere. False for a name it does not know.
    pub fn set(&mut self, name: &str, v: &str) -> bool {
        let num = number_or_none;
        match name {
            "chart_type" => {
                self.kind = Type::from_name(v);
                self.bubble = v.trim().eq_ignore_ascii_case("bubble");
                self.hot = None;
                self.view = None;
                self.yview = None;
            }
            "text" | "title" => self.title = v.to_string(),
            "subtitle" => self.subtitle = v.to_string(),
            "title_align" => {
                self.title_align = match v.trim().to_ascii_lowercase().as_str() {
                    "center" => Across::Center,
                    "right" => Across::Right,
                    _ => Across::Left,
                }
            }
            "legend" => self.legend = v.trim().is_empty() || yes(v),
            "legend_docking" => self.legend_at = Dock::from_name(v),
            "legend_title" => self.legend_title = v.to_string(),
            "legend_values" => self.legend_values = yes(v),
            "legend_align" => {
                self.legend_align = match v.trim().to_ascii_lowercase().as_str() {
                    "center" | "middle" => Across::Center,
                    "end" | "right" | "bottom" => Across::Right,
                    _ => Across::Left,
                }
            }
            "legend_columns" => self.legend_columns = v.trim().parse::<usize>().unwrap_or(0).min(12),
            "tooltip_format" => self.tooltip_format = v.trim().to_string(),
            "max_points" => self.max_points = v.trim().parse::<usize>().unwrap_or(0),
            "sectors" => self.sectors = parse_sectors(v),
            "speed_bins" => self.bins = parse_bins(v),
            "calm" => self.calm = num(v),
            "heading" => self.heading = num(v).unwrap_or(0.0),
            "directions" => self.directions = v.trim().parse::<usize>().unwrap_or(0),
            "palette" => self.palette = parse_palette(v),
            "plot_back_color" => self.plot_back = parse_color(v),
            "empty_text" => self.empty_text = v.to_string(),
            "markers" => self.markers = yes(v),
            "wrap" => self.wrap = num(v).filter(|w| *w > 0.0),
            // the names before the axes had letters (2026-12-06): the values' axis
            "value_min" => self.y.min = num(v),
            "value_max" => self.y.max = num(v),
            "value_step" => self.y.step = num(v).filter(|s| *s > 0.0),
            "stacked" => {
                self.stacked = match v.trim().to_ascii_lowercase().as_str() {
                    "stacked" | "true" | "yes" => Stack::Stacked,
                    "percent" | "stacked100" | "100" => Stack::Percent,
                    _ => Stack::None,
                }
            }
            "bar_width" => self.bar_width = num(v).map_or(0.72, |w| (w as f32 / if w > 1.0 { 100.0 } else { 1.0 }).clamp(0.05, 1.0)),
            "bar_corner" => self.bar_corner = num(v).map(|c| c.clamp(0.0, 50.0) as f32),
            "pie_start" => self.pie_start = num(v).unwrap_or(0.0) as f32,
            "pie_clockwise" => self.clockwise = v.trim().is_empty() || yes(v),
            "hole_size" => self.hole = num(v).map_or(0.58, |h| (h as f32 / if h > 1.0 { 100.0 } else { 1.0 }).clamp(0.0, 0.95)),
            "pie_labels" => self.pie_labels = PieLabels::from_name(v),
            "pie_format" => self.pie_words = PieWords::from_name(v),
            "data_table" => {
                self.table = match v.trim().to_ascii_lowercase().as_str() {
                    "show" | "yes" | "true" => Some(false),
                    "keys" => Some(true),
                    _ => None,
                }
            }
            "explode" => self.explode = v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
            "others_below" => self.others_below = num(v.trim().trim_end_matches('%')).filter(|p| *p > 0.0),
            "center_text" => self.center_text = v.to_string(),
            "up_color" => self.up = parse_color(v).unwrap_or(UP),
            "down_color" => self.down = parse_color(v).unwrap_or(DOWN),
            "hollow" => self.hollow = yes(v),
            "volume" => self.volume = yes(v),
            "reference_lines" => self.marks = parse_marks(v),
            "zoom" => {
                self.zoom = match v.trim().to_ascii_lowercase().as_str() {
                    "none" | "false" | "no" => Zoom::None,
                    "y" => Zoom::Y,
                    "xy" | "both" => Zoom::XY,
                    _ => Zoom::X,
                };
                if self.zoom == Zoom::None {
                    self.view = None;
                    self.yview = None;
                }
            }
            "crosshair" => self.crosshair = yes(v),
            "hover_grow" => self.hover_grow = num(v).map_or(0.0, |g| (g as f32).clamp(0.0, 400.0)),
            "chart_menu" => self.menu = v.trim().is_empty() || yes(v),
            _ => {
                let axis = if let Some(rest) = name.strip_prefix("y2_") {
                    Some((&mut self.y2, rest))
                } else if let Some(rest) = name.strip_prefix("y_") {
                    Some((&mut self.y, rest))
                } else {
                    name.strip_prefix("x_").map(|rest| (&mut self.x, rest))
                };
                return match axis {
                    Some((a, rest)) => a.set(rest, v),
                    None => false,
                };
            }
        }
        true
    }

    /// Series `k`'s own setting by its name (`color`, `marker`, `axis`...; [`style::STYLE_NAMES`]).
    pub fn set_series(&mut self, k: usize, name: &str, v: &str) -> bool {
        if k > 1000 {
            return false;
        }
        if self.styles.len() <= k {
            self.styles.resize(k + 1, Style::default());
        }
        self.styles[k].set(name, v)
    }

    /// One more category at the end with its values, the first dropped past `max_points`. A part
    /// zoomed into stays on the same points as the oldest go - or, when it showed the newest,
    /// goes on showing the newest.
    pub fn add_point(&mut self, label: &str, values: &[f64]) {
        let before = self.data.labels.len();
        let follow = self.view.is_some_and(|(_, b)| b >= before as f64 - 1.0);
        self.data.labels.push(label.to_string());
        self.data.values.push(values.to_vec());
        let mut over = 0;
        if self.max_points > 0 {
            over = self.data.labels.len().saturating_sub(self.max_points);
            self.data.labels.drain(..over);
            self.data.values.drain(..over);
        }
        if self.kind != Type::Scatter {
            if let Some((a, b)) = self.view {
                let shift = if follow { 1.0 - over as f64 } else { -(over as f64) };
                let (a, b) = (a + shift, b + shift);
                self.view = (b > -0.5 && a < self.data.labels.len() as f64 - 0.5).then_some((a, b));
            }
        }
    }

    /// Every category taken out; the headings stay.
    pub fn clear(&mut self) {
        self.data.labels.clear();
        self.data.values.clear();
        self.hot = None;
        self.view = None;
        self.yview = None;
    }

    /// The table as CSV text (Export > CSV): its headings, then each category and its values.
    pub fn csv(&self) -> String {
        let cell = |c: &str| if c.contains([',', '"', '\n']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.to_string() };
        let mut out = String::new();
        let heads: Vec<String> = if self.data.headers.is_empty() { std::iter::once(String::new()).chain(self.data.series()).collect() } else { self.data.headers.clone() };
        out.push_str(&heads.iter().map(|h| cell(h)).collect::<Vec<_>>().join(","));
        out.push('\n');
        for (i, l) in self.data.labels.iter().enumerate() {
            let mut row = vec![cell(l)];
            row.extend(self.data.values[i].iter().map(|v| if v.is_finite() { format!("{v}") } else { String::new() }));
            out.push_str(&row.join(","));
            out.push('\n');
        }
        out
    }

    /// Whether this chart has axes (and so zooms, pans and shows a crosshair).
    pub fn on_axes(&self) -> bool {
        matches!(self.kind, Type::Column | Type::Bar | Type::Line | Type::Area | Type::Candlestick | Type::Scatter)
    }

    /// The category, or the slice, at a point - as the last drawing put them.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let n = self.data.labels.len();
        match self.kind {
            Type::Pie | Type::Doughnut => return round::hit(self, x, y),
            Type::Radar => {
                let (cx, cy, rad) = self.center;
                if n < 3 || ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() > rad * 1.15 {
                    return None;
                }
                let a = ((y - cy).atan2(x - cx).to_degrees() + 90.0).rem_euclid(360.0);
                return Some(((a / (360.0 / n as f32)).round() as usize) % n);
            }
            Type::Heatmap => {
                let p = self.plot;
                if n == 0 || x < p.left || x > p.right || y < p.top || y >= p.bottom {
                    return None;
                }
                return Some((((y - p.top) / (p.bottom - p.top) * n as f32) as usize).min(n - 1));
            }
            Type::Gauge | Type::Compass | Type::Windrose | Type::Windsock => return None,
            Type::States => return self.in_plot(x, y).then(|| states::time_at(self, x).and_then(|t| states::stretch_at(self, t))).flatten(),
            _ => {}
        }
        if self.xs.is_empty() {
            return None;
        }
        let p = self.plot;
        if x < p.left || x > p.right || y < p.top || y > p.bottom {
            return None;
        }
        let across = self.kind == Type::Bar;
        let along = if across { y } else { x };
        let (lo, hi) = if across { (p.top, p.bottom) } else { (p.left, p.right) };
        self.xs.iter().enumerate().filter(|(_, v)| **v >= lo - 1.0 && **v <= hi + 1.0).min_by(|a, b| (a.1 - along).abs().total_cmp(&(b.1 - along).abs())).map(|(i, _)| i)
    }

    /// Where the last drawing put its plot: inside the axes.
    pub fn plot_rect(&self) -> Rect {
        self.plot
    }

    /// Where the last drawing put each mark - a column's box, a point - with its series and category.
    pub fn spots(&self) -> &[(Rect, usize, usize)] {
        &self.spots
    }

    /// Where the last drawing put each series' name in the legend.
    pub fn legend_places(&self) -> &[(Rect, usize)] {
        &self.legend_hits
    }

    /// The point under `x, y`: its series and its category (both from 0) - the column or slice
    /// it is on, or the mark nearest it a few pixels round; a heat map's cell.
    pub fn point_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        match self.kind {
            Type::Pie | Type::Doughnut => return round::hit(self, x, y).map(|i| (0, i)),
            Type::Heatmap => {
                let i = self.hit(x, y)?;
                let (p, ns) = (self.plot, self.data.series().len());
                return (ns > 0).then(|| ((((x - p.left) / (p.right - p.left) * ns as f32) as usize).min(ns - 1), i));
            }
            Type::Gauge | Type::Compass | Type::Windrose | Type::Windsock => return None,
            Type::States => return self.hit(x, y).map(|i| (0, i)),
            _ => {}
        }
        let reach = 10.0 * self.scale;
        let far = |r: &Rect| {
            let dx = (r.left - x).max(x - r.right).max(0.0);
            let dy = (r.top - y).max(y - r.bottom).max(0.0);
            dx * dx + dy * dy
        };
        self.spots.iter().map(|(r, k, i)| (far(r), *k, *i)).filter(|(d, _, _)| *d <= reach * reach).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, k, i)| (k, i))
    }

    fn in_plot(&self, x: f32, y: f32) -> bool {
        let p = self.plot;
        x >= p.left && x <= p.right && y >= p.top && y <= p.bottom
    }

    /// The mouse moved to `x, y`: what is under it, a drag going on. True when it must be drawn again.
    pub fn hover(&mut self, x: f32, y: f32) -> bool {
        let before = (self.hot, self.pointer);
        self.pointer = Some((x, y));
        if self.scrubbing {
            self.scrub(x);
            return true;
        }
        if let Some(mut d) = self.drag {
            d.now = (x, y);
            self.drag = Some(d);
            if d.pan {
                if let Some(a) = &self.along {
                    let (p0, p1) = if a.across { (d.start.1, y) } else { (d.start.0, x) };
                    let dv = a.value(p1) - a.value(p0);
                    let (v0, v1) = d.view0;
                    let span = v1 - v0;
                    let (lo, hi) = a.all;
                    let start = (v0 - dv).clamp(lo, (hi - span).max(lo));
                    self.view = Some((start, start + span));
                }
            }
            return true;
        }
        self.hot = self.hit(x, y);
        self.hot != before.0 || (self.crosshair && self.pointer != before.1)
    }

    /// The mouse left it.
    pub fn leave(&mut self) -> bool {
        self.pointer = None;
        if self.drag.is_some() {
            return false;
        }
        self.hot.take().is_some() || self.crosshair
    }

    /// A button pressed at `x, y` (`pan`: the middle button, or with Ctrl): a name in the legend
    /// hides or shows its series; on the drawing, a drag starts. True when it must be drawn again.
    pub fn press(&mut self, x: f32, y: f32, pan: bool) -> bool {
        self.pressed_at = Some((x, y));
        self.zoom_then = (self.view, self.yview);
        let before = self.off.clone();
        let again = self.press_in(x, y, pan);
        if let Some(k) = (0..self.off.len()).find(|k| self.off[*k] != before.get(*k).copied().unwrap_or(false)) {
            self.pressed_at = None;
            self.tell(Happened::SeriesToggled(k));
        }
        again
    }

    /// Whether a states strip's cursor is being dragged (the window keeps the mouse till it is let go).
    pub fn scrubbing(&self) -> bool {
        self.scrubbing
    }

    /// The drag of the cursor ends where it is (the mouse taken away by another window).
    pub fn stop_scrubbing(&mut self) -> bool {
        std::mem::take(&mut self.scrubbing)
    }

    /// A states strip's cursor moved to `x` by the user: the program hears of it as a point
    /// clicked (its stretch) and reads the time from [`Chart::cursor`].
    fn scrub(&mut self, x: f32) {
        let Some(t) = states::time_at(self, x) else { return };
        if self.cursor == Some(t) {
            return;
        }
        self.cursor = Some(t);
        if let Some(i) = states::stretch_at(self, t) {
            self.tell(Happened::PointClicked { series: 0, index: i });
        }
    }

    fn press_in(&mut self, x: f32, y: f32, pan: bool) -> bool {
        if self.kind == Type::States {
            // the whole strip and the times under it take the cursor, not only the coloured part
            let p = self.plot;
            if x >= p.left - 6.0 && x <= p.right + 6.0 && y >= p.top - 8.0 && y <= p.bottom + 24.0 * self.scale {
                self.pressed_at = None;
                self.scrubbing = true;
                self.scrub(x);
                return true;
            }
            return false;
        }
        if let Some(&(_, k)) = self.legend_hits.iter().find(|(r, _)| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
            if self.off.len() <= k {
                self.off.resize(k + 1, false);
            }
            self.off[k] = !self.off[k];
            return true;
        }
        if self.zoom == Zoom::None || !self.on_axes() || !self.in_plot(x, y) {
            return false;
        }
        // the view itself when zoomed: a zoom not drawn yet (fingers, a wheel turned fast) is where a pan starts
        let view0 = self.view.or_else(|| self.along.as_ref().map(|a| (a.v0, a.v1))).unwrap_or((0.0, 1.0));
        let pan = pan && self.view.is_some();
        self.drag = Some(Drag { start: (x, y), now: (x, y), pan, view0 });
        pan
    }

    /// The button let go: a part chosen is zoomed into. True when it must be drawn again.
    pub fn release(&mut self, x: f32, y: f32) -> bool {
        if std::mem::take(&mut self.scrubbing) {
            self.scrub(x);
            self.pressed_at = None;
            return true;
        }
        let again = self.release_in(x, y);
        if (self.view, self.yview) != self.zoom_then {
            self.zoom_then = (self.view, self.yview);
            self.tell(Happened::ZoomChanged);
        } else if let Some((x0, y0)) = self.pressed_at {
            // a click: let go where it went down
            if (x - x0).hypot(y - y0) < 4.0 * self.scale {
                if let Some((series, index)) = self.point_at(x, y) {
                    self.tell(Happened::PointClicked { series, index });
                }
            }
        }
        self.pressed_at = None;
        again
    }

    /// The whole shown again by the user (a double-click, Esc, the menu's Show all): true when
    /// something was zoomed into, and ZoomChanged is told.
    pub fn reset_by_user(&mut self) -> bool {
        let was = self.zoomed();
        self.reset_zoom();
        if was {
            self.tell(Happened::ZoomChanged);
        }
        was
    }

    /// What the user did since this was last asked, oldest first, for the program's events.
    pub fn take_happened(&mut self) -> Vec<Happened> {
        std::mem::take(&mut self.happened)
    }

    fn tell(&mut self, h: Happened) {
        // a program that never asks keeps only the latest few
        if self.happened.len() >= 64 {
            self.happened.remove(0);
        }
        self.happened.push(h);
    }

    fn release_in(&mut self, x: f32, y: f32) -> bool {
        let Some(d) = self.drag.take() else { return false };
        if d.pan {
            return true;
        }
        let (Some(a), Some(ys)) = (self.along.clone(), self.yscale) else { return true };
        let across = a.across;
        let (dx, dy) = ((x - d.start.0).abs(), (y - d.start.1).abs());
        let cat = matches!(self.zoom, Zoom::X | Zoom::XY);
        let val = matches!(self.zoom, Zoom::Y | Zoom::XY);
        let (cat_d, val_d) = if across { (dy, dx) } else { (dx, dy) };
        if cat && cat_d >= 5.0 {
            let (p0, p1) = if across { (d.start.1, y) } else { (d.start.0, x) };
            let (v0, v1) = (a.value(p0), a.value(p1));
            let (v0, v1) = (v0.min(v1), v0.max(v1));
            // at least one category (or a little of a scatter chart's span)
            let least = if a.xs.is_some() { (a.all.1 - a.all.0) * 1e-6 } else { 1.0 };
            if v1 - v0 >= least {
                self.view = Some((v0.max(a.all.0), v1.min(a.all.1)));
            }
        }
        if val && val_d >= 5.0 {
            let (p0, p1) = if across { (d.start.0, x) } else { (d.start.1, y) };
            let (v0, v1) = (ys.value(p0), ys.value(p1));
            if (v1 - v0).abs() > 1e-12 {
                self.yview = Some((v0.min(v1), v0.max(v1)));
            }
        }
        true
    }

    /// The mouse wheel at `x, y`: `steps` up (in) or down (out). True when it must be drawn again.
    pub fn wheel(&mut self, x: f32, y: f32, steps: f32) -> bool {
        let before = (self.view, self.yview);
        let again = self.wheel_in(x, y, steps);
        if (self.view, self.yview) != before {
            self.tell(Happened::ZoomChanged);
        }
        again
    }

    fn wheel_in(&mut self, x: f32, y: f32, steps: f32) -> bool {
        if self.kind == Type::States {
            return self.wheel_states(x, y, steps);
        }
        if self.zoom == Zoom::None || !self.on_axes() || !self.in_plot(x, y) || steps == 0.0 {
            return false;
        }
        let Some(a) = self.along.clone() else { return false };
        let f = 0.8f64.powf(steps as f64);
        if matches!(self.zoom, Zoom::X | Zoom::XY) {
            // the part shown now: turns of the wheel before the next drawing add up
            let (v0, v1) = self.view.unwrap_or(a.all);
            // where the mouse is as a share of the drawing's width, then on the part shown now
            let share = if a.v1 > a.v0 { ((a.value(if a.across { y } else { x }) - a.v0) / (a.v1 - a.v0)).clamp(0.0, 1.0) } else { 0.5 };
            let at = v0 + share * (v1 - v0);
            let (lo, hi) = a.all;
            let least = if a.xs.is_some() { (hi - lo) * 1e-6 } else { 2.0 };
            let span = ((v1 - v0) * f).clamp(least.min(hi - lo), hi - lo);
            let t = if v1 > v0 { (at - v0) / (v1 - v0) } else { 0.5 };
            let start = (at - span * t).clamp(lo, hi - span);
            self.view = if span >= hi - lo - 1e-9 { None } else { Some((start, start + span)) };
        }
        if matches!(self.zoom, Zoom::Y | Zoom::XY) {
            if let Some(ys) = self.yscale {
                let at = ys.value(if a.across { x } else { y });
                let (v0, v1) = self.yview.unwrap_or((ys.lo, ys.hi));
                let (n0, n1) = (at - (at - v0) * f, at + (v1 - at) * f);
                self.yview = Some((n0, n1));
            }
        }
        true
    }

    /// A states strip zoomed in time round the mouse, within the table's time; at least 10 s shown.
    fn wheel_states(&mut self, x: f32, y: f32, steps: f32) -> bool {
        let p = self.plot;
        if self.zoom == Zoom::None || steps == 0.0 || x < p.left || x > p.right || y < p.top - 8.0 || y > p.bottom + 24.0 * self.scale {
            return false;
        }
        let (Some((v0, v1)), Some((lo, hi)), Some(at)) = (states::span(self), states::whole(self), states::time_at(self, x)) else { return false };
        if hi <= lo || v1 <= v0 {
            return false;
        }
        let span = ((v1 - v0) * 0.8f64.powf(steps as f64)).clamp(10.0f64.min(hi - lo), hi - lo);
        let start = (at - span * (at - v0) / (v1 - v0)).clamp(lo, hi - span);
        self.view = if span >= hi - lo - 1e-9 { None } else { Some((start, start + span)) };
        true
    }

    /// Whether a part is zoomed into.
    pub fn zoomed(&self) -> bool {
        self.view.is_some() || self.yview.is_some()
    }

    /// The whole shown again.
    pub fn reset_zoom(&mut self) {
        self.view = None;
        self.yview = None;
        self.drag = None;
    }

    /// Zoomed into categories `from` to `to` (their places from 0; a scatter chart's X values).
    pub fn zoom_to(&mut self, from: f64, to: f64) {
        if from.is_finite() && to.is_finite() && to > from {
            // a scatter's X values and a states strip's times are values, not places of categories
            self.view = Some(if matches!(self.kind, Type::Scatter | Type::States) { (from, to) } else { (from - 0.5, to + 0.5) });
        }
    }

    /// The chart drawn in `r` of `s`: `scale` the pixels a design pixel is (1 at 96 DPI), `words`
    /// the program's words for "No data yet", "Up", "Down", "Total", "Open"...
    pub fn draw(&mut self, s: &mut dyn Surface, r: Rect, scale: f32, lk: &Look, words: &dyn Fn(&str) -> String) {
        let px = |v: i32| (v as f32 * scale).round();
        let own;
        let lk = match &self.palette {
            Some(p) if !p.is_empty() => {
                own = Look { palette: p.clone(), ..lk.clone() };
                &own
            }
            _ => lk,
        };
        // its frame: what is outside its round corners, its own background, a line round it
        let (frame, radius) = ((lk.frame * scale).round(), (lk.radius * scale).round());
        if radius > 0.0 {
            s.fill_rect(r.left, r.top, r.right - r.left, r.bottom - r.top, lk.outside.unwrap_or(lk.back));
        }
        if frame > 0.0 {
            s.round_rect(r.left, r.top, r.right - r.left, r.bottom - r.top, radius, lk.axis, false);
            s.round_rect(r.left + frame, r.top + frame, r.right - r.left - 2.0 * frame, r.bottom - r.top - 2.0 * frame, (radius - frame).max(0.0), lk.back, false);
        } else if radius > 0.0 {
            s.round_rect(r.left, r.top, r.right - r.left, r.bottom - r.top, radius, lk.back, false);
        } else {
            s.fill_rect(r.left, r.top, r.right - r.left, r.bottom - r.top, lk.back);
        }
        // its padding in place of the 12 pixels every part keeps from the edge (and the frame's width)
        let inset = lk.pad.map_or(0.0, |p| (p * scale).round() - px(12)) + frame;
        let r = Rect::new(r.left + inset, r.top + inset, r.right - inset, r.bottom - inset);
        if r.right - r.left < px(24) || r.bottom - r.top < px(24) {
            // too small inside its padding: nothing drawn, nothing to click
            self.xs.clear();
            self.spots.clear();
            self.legend_hits.clear();
            return;
        }
        let pad = px(12);
        let mut top = r.top + pad;
        if !self.title.is_empty() {
            s.text(&self.title, Rect::new(r.left + pad, top, r.right - pad, top + px(24)), lk.text, true, self.title_align, Down::Middle);
            top += px(28);
        }
        if !self.subtitle.is_empty() {
            s.text(&self.subtitle, Rect::new(r.left + pad, top - px(6), r.right - pad, top + px(14)), lk.muted, false, self.title_align, Down::Middle);
            top += px(18);
        }
        let series = self.data.series();
        let n = self.data.labels.len();
        self.xs.clear();
        self.slices.clear();
        self.legend_hits.clear();
        self.spots.clear();
        self.scale = scale;
        match self.kind {
            Type::Windsock => return self.draw_windsock(s, r, top, scale, lk, words),
            Type::States => return states::draw(self, s, r, top, scale, lk),
            Type::Windrose => return self.draw_windrose(s, r, top, scale, lk, &|i| lk.palette[i % lk.palette.len()], words),
            Type::Compass => {
                let pal = lk.palette.clone();
                let colour = move |i: usize| pal[i % pal.len()];
                if self.legend && series.len() > 1 {
                    let names: Vec<(String, Rgba)> = series.iter().enumerate().map(|(i, s)| (s.clone(), colour(i))).collect();
                    top = self.legend_row(s, r, top, scale, lk, &names);
                }
                return self.draw_compass(s, r, top, scale, lk, &colour, words);
            }
            _ => {}
        }
        if n == 0 || series.is_empty() {
            let w = if self.empty_text.is_empty() { words("No data yet") } else { self.empty_text.clone() };
            s.text(&w, Rect::new(r.left, top, r.right, r.bottom), lk.muted, false, Across::Center, Down::Middle);
            return;
        }
        match self.kind {
            Type::Pie | Type::Doughnut => round::draw(self, s, r, top, scale, lk, words),
            Type::Gauge => more::gauge(self, s, r, top, scale, lk),
            Type::Radar => more::radar(self, s, r, top, scale, lk),
            Type::Heatmap => more::heatmap(self, s, r, top, scale, lk),
            _ => plot::draw(self, s, r, top, scale, lk, words),
        }
        // the box with the values for a radar's or a heat map's category under the mouse
        if matches!(self.kind, Type::Radar | Type::Heatmap) {
            if let Some(k) = self.hot.filter(|k| *k < n) {
                let rows: Vec<(String, String, Rgba)> = series.iter().enumerate().map(|(i, name)| (name.clone(), style::format_number(self.data.value(k, i), if self.tooltip_format.is_empty() { &self.y.format } else { &self.tooltip_format }, 0.01), lk.palette[i % lk.palette.len()])).collect();
                let at = self.pointer.map_or((r.left + r.right) / 2.0, |p| p.0);
                let heading = self.data.labels[k].clone();
                tip(s, r, scale, lk, at, Rect::new(r.left, top, r.right, r.bottom), &heading, &rows);
            }
        }
    }

    /// The chart as an SVG picture `w` by `h`; `measure` gives words' widths as the platform's
    /// fonts have them, `line_h` a line's height, `font` the CSS font family.
    #[allow(clippy::too_many_arguments)]
    pub fn svg(&mut self, w: f32, h: f32, scale: f32, lk: &Look, words: &dyn Fn(&str) -> String, line_h: f32, font: &str, measure: impl FnMut(&str, bool) -> f32) -> String {
        let (hot, pointer, drag) = (self.hot.take(), self.pointer.take(), self.drag.take());
        let mut svg = svg::Svg::new(w, h, line_h, font, measure);
        self.draw(&mut svg, Rect::new(0.0, 0.0, w, h), scale, lk, words);
        (self.hot, self.pointer, self.drag) = (hot, pointer, drag);
        svg.finish()
    }
}

/// The box with the values under the mouse, beside the line at `x`, kept inside the chart.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tip(s: &mut dyn Surface, all: Rect, scale: f32, lk: &Look, x: f32, plot: Rect, heading: &str, rows: &[(String, String, Rgba)]) {
    let px = |v: i32| (v as f32 * scale).round();
    let line_h = px(20);
    let names_w = rows.iter().map(|(n, _, _)| s.text_width(n, false)).fold(0.0f32, f32::max);
    let values_w = rows.iter().map(|(_, v, _)| s.text_width(v, true)).fold(0.0f32, f32::max);
    let w = (px(10) + px(14) + names_w + px(16) + values_w + px(10)).max(s.text_width(heading, true) + px(20));
    let ht = px(8) + line_h * (rows.len() as f32 + 1.0) + px(6);
    let mut left = x + px(12);
    if left + w > plot.right {
        left = x - px(12) - w;
    }
    let left = left.max(plot.left);
    // Inside the chart: from the top of the drawing, moved up when it would run off the bottom.
    let top = (plot.top + px(4)).min(all.bottom - ht - px(2)).max(all.top + px(2));
    s.round_rect(left + 1.0, top + 2.0, w, ht, px(6), Rgba::rgb(0, 0, 0).alpha(28), false);
    s.round_rect(left, top, w, ht, px(6), lk.axis, false);
    s.round_rect(left + 1.0, top + 1.0, w - 2.0, ht - 2.0, px(6) - 1.0, lk.card, false);
    s.text(heading, Rect::new(left + px(10), top + px(5), left + w - px(8), top + px(5) + line_h), lk.text, true, Across::Left, Down::Middle);
    for (i, (name, value, col)) in rows.iter().enumerate() {
        let y = top + px(5) + line_h * (i as f32 + 1.0);
        s.dot(left + px(14), y + (line_h / 2.0).floor(), px(4), *col);
        let nr = Rect::new(left + px(24), y, left + w - px(10), y + line_h);
        s.text(name, nr, lk.muted, false, Across::Left, Down::Middle);
        s.text(value, nr, lk.text, true, Across::Right, Down::Middle);
    }
}

#[cfg(test)]
mod tests_office;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_read_from_lines() {
        let d = Data::parse("Month, Sales, Cost\nJan, 120, 80\nFeb, \"1,200\", x\n\nMar, 90");
        assert_eq!(d.headers, ["Month", "Sales", "Cost"]);
        assert_eq!(d.labels, ["Jan", "Feb", "Mar"]);
        assert_eq!(d.values[1][0], 1200.0);
        assert!(d.values[1][1].is_nan(), "a cell that is not a number is a gap");
        assert_eq!(d.series(), ["Sales", "Cost"]);
        let t = Data::parse("วัน\tเปิด\tสูง\tต่ำ\tปิด\nจ.\t10\t12\t9\t11");
        assert_eq!(t.values[0], [10.0, 12.0, 9.0, 11.0]);
        let rows = vec![vec!["Month".to_string(), "Sales".into()], vec!["Jan".into(), "1,200".into()]];
        assert_eq!(Data::parse(&Data::text_of(&rows)).values[0][0], 1200.0);
    }

    #[test]
    fn axis_steps_are_round() {
        assert_eq!(nice_step(100.0, 5.0), 20.0);
        assert_eq!(nice_step(1200.0, 5.0), 250.0);
        assert_eq!(nice_step(7.0, 5.0), 2.0);
        assert_eq!(nice_step(0.9, 5.0), 0.2);
        assert_eq!(show_number(12500.0, 2500.0), "12,500");
        assert_eq!(show_number(0.4, 0.2), "0.4");
        assert_eq!(show_number(-1500.0, 500.0), "-1,500");
        assert_eq!(show_number(102.5, 2.5), "102.5");
        assert_eq!(show_number(0.25, 0.25), "0.25");
    }

    #[test]
    fn types_by_name() {
        assert_eq!(Type::from_name("Line"), Type::Line);
        assert_eq!(Type::from_name("donut"), Type::Doughnut);
        assert_eq!(Type::from_name("nonsense"), Type::Column);
    }

    #[test]
    fn points_past_the_most_drop_the_oldest() {
        let mut c = Chart::new();
        c.max_points = 2;
        for (i, l) in ["a", "b", "c"].iter().enumerate() {
            c.add_point(l, &[i as f64]);
        }
        assert_eq!(c.data.labels, ["b", "c"]);
        assert_eq!(c.data.values, [[1.0], [2.0]]);
    }

    /// A surface that only counts and measures: the layout and the mouse checked without a window.
    #[derive(Default)]
    struct Count {
        rects: usize,
        words: Vec<String>,
        places: Vec<Rect>,
        pies: usize,
    }

    impl Surface for Count {
        fn fill_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: Rgba) {
            self.rects += 1;
        }
        fn round_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: bool) {
            self.rects += 1;
        }
        fn line(&mut self, _: &[(f32, f32)], _: Rgba, _: f32) {}
        fn area(&mut self, _: &[(f32, f32)], _: f32, _: f32, _: Rgba, _: u8) {}
        fn dot(&mut self, _: f32, _: f32, _: f32, _: Rgba) {}
        fn pie(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: Rgba, _: f32) {
            self.pies += 1;
        }
        fn text(&mut self, s: &str, r: Rect, _: Rgba, _: bool, _: Across, _: Down) {
            self.words.push(s.to_string());
            self.places.push(r);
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

    #[test]
    fn columns_are_laid_out_and_found_under_the_mouse() {
        let mut c = Chart::new();
        c.title = "Sales".into();
        c.data = Data::parse("Month, Sales, Cost\nJan, 120, 80\nFeb, 150, 95\nMar, 135, 90");
        let mut s = Count::default();
        let all = Rect::new(0.0, 0.0, 400.0, 300.0);
        c.draw(&mut s, all, 1.0, &look(), &|w| w.to_string());
        assert!(s.words.contains(&"Sales".to_string()) && s.words.contains(&"Feb".to_string()) && s.words.contains(&"Cost".to_string()), "{:?}", s.words);
        // Six columns, a legend's two marks, the background and the lines across.
        assert!(s.rects > 6 + 2 + 1, "{}", s.rects);
        let mid = c.xs[1];
        assert_eq!(c.hit(mid, 200.0), Some(1));
        assert_eq!(c.hit(mid, 1.0), None, "above the plot");
        // The values there show in a box.
        c.hot = Some(1);
        let mut s = Count::default();
        c.draw(&mut s, all, 1.0, &look(), &|w| w.to_string());
        assert!(s.words.contains(&"150".to_string()) && s.words.contains(&"95".to_string()), "{:?}", s.words);
    }

    #[test]
    fn a_doughnut_has_its_total_and_slices() {
        let mut c = Chart::new();
        c.kind = Type::Doughnut;
        c.data = Data::parse("Fruit, Kg\nMango, 30\nDurian, 10");
        let mut s = Count::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 400.0, 300.0), 1.0, &look(), &|w| if w == "Total" { "รวม".into() } else { w.into() });
        assert_eq!(s.pies, 2);
        assert!(s.words.contains(&"รวม".to_string()) && s.words.contains(&"40".to_string()) && s.words.contains(&"75%".to_string()), "{:?}", s.words);
        let (cx, cy, rad) = c.center;
        // Mango starts at the top and goes round to the right: three quarters of the circle.
        assert_eq!(c.hit(cx + rad * 0.8, cy), Some(0));
        assert_eq!(c.hit(cx, cy), None, "the hole");
    }

    /// Values written on columns, bars and slices (phai-office's data labels): each one where it has room, none where
    /// it would run into a neighbour's (a thousand thin columns or bars show none, never a smudge); a slice's value
    /// with its own decimals.
    #[test]
    fn values_on_marks_never_run_into_each_other() {
        let words = |kind: &str, stacked: &str, rows: usize, w: f32, h: f32| {
            let mut c = Chart::new();
            c.set("chart_type", kind);
            c.set("stacked", stacked);
            let mut text = String::from("Name, A, B, C");
            for i in 0..rows {
                text.push_str(&format!("\nr{i}, 4.3, 2.5, 3.5"));
            }
            c.data = Data::parse(&text);
            for k in 0..3 {
                c.set_series(k, "show_values", "true");
            }
            let mut s = Count::default();
            c.draw(&mut s, Rect::new(0.0, 0.0, w, h), 1.0, &look(), &|w| w.to_string());
            s.words.iter().filter(|w| ["4.3", "2.5", "3.5"].contains(&w.as_str())).count()
        };
        for kind in ["column", "bar"] {
            for stacked in ["none", "stacked"] {
                assert_eq!(words(kind, stacked, 4, 800.0, 600.0), 12, "{kind} {stacked}: every value where there is room");
                // Word's own size for a chart (6 by 3.5 inches): bars closer than a line's height still show theirs
                assert_eq!(words(kind, stacked, 4, 576.0, 336.0), 12, "{kind} {stacked}: at Word's size");
                assert_eq!(words(kind, stacked, 1000, 800.0, 600.0), 0, "{kind} {stacked}: a thousand thin marks, none");
            }
        }
        let mut c = Chart::new();
        c.set("chart_type", "pie");
        c.set("pie_labels", "inside");
        c.set("pie_format", "value");
        c.data = Data::parse("Q, Sales\n1st, 8.2\n2nd, 3.2\n3rd, 1.4\n4th, 1");
        let mut s = Count::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 400.0, 300.0), 1.0, &look(), &|w| w.to_string());
        assert!(s.words.contains(&"8.2".to_string()) && s.words.contains(&"3.2".to_string()), "{:?}", s.words);
        assert!(!s.words.contains(&"8".to_string()) && !s.words.contains(&"1.0".to_string()), "{:?}", s.words);
    }

    #[test]
    fn nothing_to_show_says_so() {
        let mut c = Chart::new();
        let mut s = Count::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 200.0, 100.0), 1.0, &look(), &|w| w.to_string());
        assert_eq!(s.words, ["No data yet"]);
    }

    /// A surface that keeps the lines, the marks and the words drawn.
    #[derive(Default)]
    struct Pen {
        clipped: Option<Rect>,
        clips: Vec<Rect>,
        lines: Vec<Vec<(f32, f32)>>,
        polygons: usize,
        words: Vec<String>,
    }

    impl Surface for Pen {
        fn fill_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: Rgba) {}
        fn round_rect(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: bool) {}
        fn line(&mut self, pts: &[(f32, f32)], _: Rgba, _: f32) {
            // what a clip keeps: the points inside it (the test's own simple cut)
            match self.clipped {
                Some(r) => self.lines.push(pts.iter().copied().filter(|p| p.1 >= r.top - 1.0 && p.1 <= r.bottom + 1.0).collect()),
                None => self.lines.push(pts.to_vec()),
            }
        }
        fn clip(&mut self, r: Option<Rect>) {
            self.clipped = r;
            self.clips.extend(r);
        }
        fn area(&mut self, _: &[(f32, f32)], _: f32, _: f32, _: Rgba, _: u8) {}
        fn dot(&mut self, _: f32, _: f32, _: f32, _: Rgba) {}
        fn pie(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: Rgba, _: Rgba, _: f32) {}
        fn polygon(&mut self, _: &[(f32, f32)], _: Rgba) {
            self.polygons += 1;
        }
        fn text(&mut self, s: &str, _: Rect, _: Rgba, _: bool, _: Across, _: Down) {
            self.words.push(s.to_string());
        }
        fn text_width(&mut self, s: &str, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn text_height(&mut self) -> f32 {
            16.0
        }
    }

    fn drawn(c: &mut Chart) -> Pen {
        let mut s = Pen::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 600.0, 300.0), 1.0, &look(), &|w| w.to_string());
        s
    }

    #[test]
    fn times_are_read_from_names() {
        assert_eq!(clock("11:05"), Some(11.0 * 3600.0 + 300.0));
        assert_eq!(clock("2026-12-06 11:05:30"), Some(11.0 * 3600.0 + 330.0));
        assert_eq!(clock("2026-12-06T00:00"), Some(0.0));
        for not in ["Jan", "11", "25:99", "11:05:30:1", "", "Time"] {
            assert_eq!(clock(not), None, "{not}");
        }
    }

    #[test]
    fn a_time_axis_is_named_at_round_times() {
        // two hours a minute apart, 11:01 to 13:00, on 1,700 pixels: every 5 minutes
        let labels: Vec<String> = (0..120).map(|i| format!("{:02}:{:02}", (661 + i) / 60, (661 + i) % 60)).collect();
        let marks = time_marks(&labels, 1700.0, 50.0, 80.0, 0.0).unwrap();
        assert_eq!(marks.first(), Some(&(4.0, "11:05".to_string())));
        assert_eq!(marks.last(), Some(&(119.0, "13:00".to_string())));
        assert_eq!(marks.len(), 24);
        // less room: every 15 minutes
        let marks = time_marks(&labels, 500.0, 50.0, 80.0, 0.0).unwrap();
        assert!(marks.iter().all(|(_, n)| n.ends_with(":00") || n.ends_with(":15") || n.ends_with(":30") || n.ends_with(":45")), "{marks:?}");
        // past midnight the clock goes on
        let night: Vec<String> = ["23:58", "23:59", "00:00", "00:01"].iter().map(|s| s.to_string()).collect();
        assert!(time_marks(&night, 300.0, 50.0, 80.0, 0.0).unwrap().contains(&(2.0, "00:00".to_string())));
        // a reading every 7 seconds: the mark where 11:00:10 falls between them
        let secs: Vec<String> = ["11:00:07", "11:00:14"].iter().map(|s| s.to_string()).collect();
        let m = time_marks(&secs, 110.0, 60.0, 60.0, 0.0).unwrap();
        assert_eq!(m.len(), 1);
        assert!((m[0].0 - 3.0 / 7.0).abs() < 1e-4 && m[0].1 == "11:00:10", "{m:?}");
        // names that are not times: none
        assert!(time_marks(&["Jan".into(), "Feb".into()], 500.0, 50.0, 80.0, 0.0).is_none());
        // a hundred thousand points: still quick, and no more marks than there is room for
        let many: Vec<String> = (0..100_000).map(|i| format!("{:02}:{:02}:{:02}", i / 3600 % 24, i / 60 % 60, i % 60)).collect();
        assert!(time_marks(&many, 1000.0, 50.0, 80.0, 0.0).unwrap().len() <= 21);
    }

    /// Marks under a minute apart say seconds, so they need the room of `00:00:00`: 80 seconds of
    /// readings once a second on 600 pixels never put more names than 600 / 80 fit (yadana-ems).
    #[test]
    fn names_with_seconds_get_the_room_of_seconds() {
        let labels: Vec<String> = (0..80).map(|i| format!("13:{:02}:{:02}", 57 + (50 + i) / 60, (50 + i) % 60)).collect();
        let marks = time_marks(&labels, 600.0, 50.0, 80.0, 0.0).unwrap();
        assert!(marks.len() as f32 * 80.0 <= 600.0, "{marks:?}");
        assert!(marks.iter().all(|(_, n)| n.len() == 8), "{marks:?}");
        // the gaps between them are as wide as a name, everywhere
        let at: Vec<f32> = marks.iter().map(|m| m.0 / 79.0 * 600.0).collect();
        assert!(at.windows(2).all(|w| w[1] - w[0] >= 80.0 - 1e-3), "{at:?}");
        // a minute apart or more: the narrower names, more of them may fit
        let hours: Vec<String> = (0..120).map(|i| format!("{:02}:{:02}", 11 + i / 60, i % 60)).collect();
        assert!(time_marks(&hours, 600.0, 50.0, 80.0, 0.0).unwrap().iter().all(|(_, n)| n.len() == 5));
        // `x_format = "HH:mm"`: whole minutes only, never seconds, even with room for them
        let secs: Vec<String> = (0..150).map(|i| format!("18:{:02}:{:02}", 51 + (55 + i) / 60, (55 + i) % 60)).collect();
        let m = time_marks(&secs, 2000.0, 50.0, 80.0, 60.0).unwrap();
        assert_eq!(m.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), vec!["18:52", "18:53", "18:54"]);
        // under a minute, no minute crossed: its minute at the start
        let m = time_marks(&secs[10..40].to_vec(), 600.0, 50.0, 80.0, 60.0).unwrap();
        assert_eq!(m, vec![(0.0, "18:52".to_string())]);
    }

    #[test]
    fn a_direction_going_round_north_is_no_spike() {
        let mut c = Chart::new();
        c.kind = Type::Line;
        c.wrap = Some(360.0);
        c.data = Data::parse("Time, Wind\n11:00, 340\n11:01, 350\n11:02, 10\n11:03, 20");
        let s = drawn(&mut c);
        // two pieces: up to the top edge at 360, on again from the bottom at 0
        assert_eq!(s.lines.len(), 2, "{:?}", s.lines);
        let (a, b) = (&s.lines[0], &s.lines[1]);
        assert_eq!(a.last().unwrap().1, c.plot.top);
        assert_eq!(b[0].1, c.plot.bottom);
        // where it crosses: halfway between 350 and 10, both pieces at the same place across
        assert!((a.last().unwrap().0 - b[0].0).abs() < 1e-3);
        assert!(s.words.contains(&"90".into()) && s.words.contains(&"270".into()), "a compass' quarters: {:?}", s.words);
        // north in the middle (-180 to 180): one piece, and the numbers go round
        c.y.min = Some(-180.0);
        let s = drawn(&mut c);
        assert_eq!(s.lines.len(), 1);
        assert!(s.words.contains(&"270".into()) && !s.words.iter().any(|w| w.starts_with('-')), "{:?}", s.words);
        // a value past the round (370, -20) is put inside it
        c.data = Data::parse("Time, Wind\n11:00, 370\n11:01, -20");
        let s = drawn(&mut c);
        let ys: Vec<f32> = s.lines[0].iter().map(|p| p.1).collect();
        assert!(ys.iter().all(|y| *y > c.plot.top && *y < c.plot.bottom), "{ys:?}");
    }

    #[test]
    fn an_axis_set_on_the_form_stays() {
        let mut c = Chart::new();
        c.kind = Type::Line;
        c.legend = false;
        (c.y.min, c.y.max, c.y.step) = (Some(0.0), Some(20.0), Some(5.0));
        c.data = Data::parse("Time, Speed\n11:00, 3\n11:01, 7\n11:02, 30");
        let s = drawn(&mut c);
        for n in ["0", "5", "10", "15", "20"] {
            assert!(s.words.contains(&n.to_string()), "{n}: {:?}", s.words);
        }
        assert!(!s.words.contains(&"30".to_string()));
        // 30, past the top, is drawn at its edge, not off the chart
        assert!(s.lines[0].iter().all(|p| p.1 >= c.plot.top - 0.03 * (c.plot.bottom - c.plot.top)));
        // a step too small for the axis is not taken: no thousands of lines
        c.y.step = Some(0.0001);
        let s = drawn(&mut c);
        assert!(s.words.len() < 40, "{}", s.words.len());
    }

    #[test]
    fn the_legend_can_stand_on_the_right_with_each_series_mark() {
        let mut c = Chart::new();
        c.kind = Type::Line;
        c.markers = true;
        c.legend_at = Dock::Right;
        c.data = Data::parse("Time, Wind 1, Wind 2\n11:00, 3, 4\n11:01, 5, 6\n11:02, 4, 5");
        let s = drawn(&mut c);
        assert!(s.words.contains(&"Wind 1".into()) && s.words.contains(&"Wind 2".into()));
        // the drawing leaves the legend its room on the right
        assert!(c.plot.right < 600.0 - 12.0 - 6.0 * 7.0, "{}", c.plot.right);
        // the second series' triangles: three points and its mark in the legend
        assert!(s.polygons >= 4, "{}", s.polygons);
        // under it: the drawing ends higher
        let right_bottom = c.plot.bottom;
        c.legend_at = Dock::Bottom;
        let _ = drawn(&mut c);
        assert!(c.plot.bottom < right_bottom && c.plot.right > 560.0);
        assert_eq!(Dock::from_name("Right"), Dock::Right);
        assert_eq!(Dock::from_name(""), Dock::Top);
    }

    #[test]
    fn no_two_series_look_alike_beside_a_blue_theme() {
        let blue = Rgba::rgb(0x25, 0x63, 0xeb);
        let p = palette(Some(blue));
        let far = |a: Rgba, b: Rgba| (a.r as i32 - b.r as i32).abs() + (a.g as i32 - b.g as i32).abs() + (a.b as i32 - b.b as i32).abs();
        assert!(far(p[0], p[1]) >= 120, "{:?}", &p[..2]);
        assert!(p.len() >= 8);
        // the default (rust orange): its own orange and the red like it left out, nine still
        assert_eq!(palette(None)[1], Rgba::rgb(0x3b, 0x82, 0xf6));
        assert_eq!(palette(None).len(), 9);
    }

    fn line_of(n: usize) -> Chart {
        let mut c = Chart::new();
        c.kind = Type::Line;
        let mut t = String::from("Time, Speed, Gust\n");
        for i in 0..n {
            t.push_str(&format!("{:02}:{:02}, {}, {}\n", i / 60 % 24, i % 60, (i % 17) as f64, (i % 23) as f64 + 2.0));
        }
        c.data = Data::parse(&t);
        c
    }

    #[test]
    fn dragging_zooms_in_the_wheel_moves_and_a_reset_shows_all() {
        let mut c = line_of(100);
        let _ = drawn(&mut c);
        let p = c.plot;
        let (y, w) = ((p.top + p.bottom) / 2.0, p.right - p.left);
        // a drag across a quarter of the drawing
        assert!(!c.press(p.left + w * 0.25, y, false));
        assert!(c.drag.is_some());
        assert!(c.hover(p.left + w * 0.5, y), "the chosen part is drawn while dragging");
        assert!(c.release(p.left + w * 0.5, y));
        let (a, b) = c.view.expect("zoomed");
        assert!(a > 20.0 && b < 55.0 && b - a > 15.0, "{a} {b}");
        assert!(c.zoomed());
        let s = drawn(&mut c);
        let longest = s.lines.iter().map(|l| l.len()).max().unwrap();
        assert!(longest > 10 && longest < 40, "only the part chosen is drawn: {longest}");
        // a click (no drag) does not zoom
        let before = c.view;
        c.press(p.left + 10.0, y, false);
        c.release(p.left + 11.0, y);
        assert_eq!(c.view, before);
        // panning with the middle button moves it, keeping its width
        let _ = drawn(&mut c);
        let p = c.plot;
        assert!(c.press(p.left + 200.0, y, true));
        c.hover(p.left + 100.0, y);
        c.release(p.left + 100.0, y);
        let (a2, b2) = c.view.unwrap();
        assert!(a2 > a && ((b2 - a2) - (b - a)).abs() < 1e-9, "{a2} {b2}");
        // the wheel out goes back to all of it, never past it
        for _ in 0..20 {
            c.wheel(p.left + 50.0, y, -1.0);
        }
        assert_eq!(c.view, None);
        // the wheel in zooms about the mouse
        c.wheel(p.left + 1.0, y, 3.0);
        let (a3, b3) = c.view.unwrap();
        assert!(a3 < 5.0 && b3 < 60.0, "{a3} {b3}");
        c.reset_zoom();
        assert!(!c.zoomed());
        // none: no zooming
        c.set("zoom", "none");
        assert!(!c.press(p.left + 10.0, y, false) && c.drag.is_none());
        assert!(!c.wheel(p.left + 10.0, y, 1.0));
    }

    /// A part shown in a longer line is cut at the drawing's edges on both sides, its base line's own ends; the whole
    /// has a little room for a marker on the edge.
    #[test]
    fn a_part_shown_is_cut_at_the_edges() {
        let mut c = line_of(62);
        c.view = Some((1.25, 60.25));
        let s = drawn(&mut c);
        let p = c.plot;
        let cut = *s.clips.last().expect("the data's clip");
        assert_eq!((cut.left, cut.right), (p.left, p.right));
        c.view = None;
        let s = drawn(&mut c);
        let p = c.plot;
        let all = *s.clips.last().unwrap();
        assert!(all.left < p.left && all.right > p.right);
    }

    #[test]
    fn zooming_up_and_down_takes_the_values_axis() {
        let mut c = line_of(50);
        c.legend = false;
        c.set("zoom", "y");
        let _ = drawn(&mut c);
        let p = c.plot;
        c.press(p.left + 50.0, p.top + 10.0, false);
        c.release(p.left + 52.0, (p.top + p.bottom) / 2.0);
        let (lo, hi) = c.yview.expect("values zoomed");
        assert!(lo > 0.0 && hi > lo, "{lo} {hi}");
        assert_eq!(c.view, None, "the categories stay");
        let s = drawn(&mut c);
        // the lines are drawn inside the drawing's clip
        let out: Vec<_> = s.lines.iter().filter(|l| l.iter().any(|q| q.1 < c.plot.top - 8.0 || q.1 > c.plot.bottom + 8.0)).collect();
        assert!(out.is_empty(), "{:?} {out:?}", c.plot);
    }

    #[test]
    fn new_points_while_zoomed_keep_the_newest_in_view() {
        let mut c = line_of(30);
        c.max_points = 30;
        c.zoom_to(20.0, 29.0);
        c.add_point("99:99", &[1.0, 2.0]);
        let (a, b) = c.view.unwrap();
        assert_eq!((a, b), (19.5, 29.5), "still the newest ten");
        c.zoom_to(0.0, 5.0);
        c.add_point("99:98", &[1.0, 2.0]);
        assert_eq!(c.view.unwrap(), (-1.5, 4.5), "the same points as the oldest go");
    }

    #[test]
    fn a_name_in_the_legend_hides_its_series() {
        let mut c = line_of(10);
        let s = drawn(&mut c);
        let lines_before = s.lines.len();
        assert_eq!(c.legend_hits.len(), 2);
        let (r, k) = c.legend_hits[1];
        assert!(c.press((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0, false));
        assert_eq!(c.off.get(k), Some(&true));
        let s = drawn(&mut c);
        assert!(s.lines.len() < lines_before, "{} {}", s.lines.len(), lines_before);
        assert!(s.words.contains(&"Gust".to_string()), "its name stays, faded, to click again");
        let (r, _) = c.legend_hits[1];
        c.press(r.left + 1.0, r.top + 1.0, false);
        assert_eq!(c.off.get(1), Some(&false));
    }

    #[test]
    fn every_name_is_known_and_the_old_ones_still_work() {
        let mut c = Chart::new();
        for n in NAMES {
            assert!(c.set(n, ""), "{n}");
        }
        for a in ["x", "y", "y2"] {
            for n in AXIS_NAMES {
                assert!(c.set(&format!("{a}_{n}"), ""), "{a}_{n}");
            }
        }
        for (n, _) in style::STYLE_NAMES {
            assert!(c.set_series(2, n, ""), "{n}");
        }
        assert!(!c.set("nonsense", "1") && !c.set("y_nonsense", "1"));
        assert!(c.set("value_min", "-180") && c.set("value_step", "45"));
        assert_eq!((c.y.min, c.y.step), (Some(-180.0), Some(45.0)));
        c.set("y_title", "Knots");
        c.set("chart_type", "scatter");
        assert_eq!((c.y.title.as_str(), c.kind), ("Knots", Type::Scatter));
        c.set("hole_size", "40");
        assert!((c.hole - 0.4).abs() < 1e-6);
        c.set("bar_width", "0.5");
        assert!((c.bar_width - 0.5).abs() < 1e-6);
    }

    #[test]
    fn stacked_columns_and_shares_of_a_hundred() {
        let mut c = Chart::new();
        c.data = Data::parse("Month, A, B\nJan, 30, 70\nFeb, 10, 30");
        c.set("stacked", "stacked");
        let s = drawn(&mut c);
        assert!(s.words.contains(&"100".to_string()), "the axis reaches the total: {:?}", s.words);
        c.set("stacked", "percent");
        let s = drawn(&mut c);
        assert!(s.words.iter().any(|w| w == "100%"), "{:?}", s.words);
        c.set("chart_type", "area");
        let s = drawn(&mut c);
        assert!(s.polygons >= 2, "stacked areas are filled between: {}", s.polygons);
    }

    #[test]
    fn a_series_on_the_right_axis_has_its_own_numbers() {
        let mut c = Chart::new();
        c.kind = Type::Line;
        c.legend = false;
        c.data = Data::parse("Time, Speed, Pressure\n11:00, 3, 1012\n11:01, 7, 1013\n11:02, 5, 1011");
        c.set_series(1, "axis", "y2");
        c.set("y2_title", "hPa");
        let s = drawn(&mut c);
        assert!(s.words.contains(&"hPa".to_string()), "{:?}", s.words);
        let speed_top = s.lines[0].iter().map(|p| p.1).fold(f32::MAX, f32::min);
        let pressure_top = s.lines[1].iter().map(|p| p.1).fold(f32::MAX, f32::min);
        // each fills its own height: 1013 is not far above 7
        assert!((speed_top - pressure_top).abs() < (c.plot.bottom - c.plot.top) / 2.0, "{speed_top} {pressure_top}");
        assert!(c.y2scale.is_some());
    }

    #[test]
    fn lines_across_and_bands_are_drawn_with_their_words() {
        let mut c = line_of(20);
        c.set("reference_lines", "12 red Too fast; 4-8 #fde68a Calm");
        let s = drawn(&mut c);
        assert!(s.words.contains(&"Too fast".to_string()) && s.words.contains(&"Calm".to_string()), "{:?}", s.words);
    }

    #[test]
    fn a_gauge_a_radar_and_a_heat_map_are_drawn() {
        let mut c = Chart::new();
        c.data = Data::parse("Skill, Ann, Bo\nThai, 8, 5\nMaths, 6, 9\nArt, 9, 4\nSport, 5, 7");
        c.set("chart_type", "gauge");
        c.set("reference_lines", "0-6 #22c55e; 6-8 #f59e0b; 8-10 #ef4444");
        let s = drawn(&mut c);
        assert!(s.words.contains(&"Ann".to_string()), "{:?}", s.words);
        assert_eq!(c.hit(300.0, 150.0), None);
        c.set("chart_type", "radar");
        let s = drawn(&mut c);
        assert!(s.words.contains(&"Maths".to_string()) && s.polygons >= 2, "{:?}", s.words);
        let (cx, cy, rad) = c.center;
        // straight up is the first spoke; to the right the second
        assert_eq!(c.hit(cx, cy - rad * 0.9), Some(0));
        assert_eq!(c.hit(cx + rad * 0.9, cy), Some(1));
        c.set("chart_type", "heatmap");
        let s = drawn(&mut c);
        assert!(s.words.contains(&"9".to_string()) && s.words.contains(&"Bo".to_string()), "{:?}", s.words);
        let p = c.plot;
        assert_eq!(c.hit(p.left + 2.0, p.bottom - 2.0), Some(3));
    }

    #[test]
    fn pie_slices_can_be_named_pulled_out_and_gathered() {
        let mut c = Chart::new();
        c.set("chart_type", "pie");
        c.data = Data::parse("Fruit, Kg\nMango, 60\nDurian, 30\nLime, 6\nFig, 4");
        c.set("pie_labels", "outside");
        c.set("pie_format", "name_percent");
        c.set("others_below", "8%");
        c.set("explode", "Durian");
        let mut s = Count::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 500.0, 300.0), 1.0, &look(), &|w| w.to_string());
        assert_eq!(s.pies, 3, "Lime and Fig gathered as one");
        assert!(s.words.iter().any(|w| w.starts_with("Mango") && w.contains("60%")), "{:?}", s.words);
        assert!(s.words.iter().any(|w| w.starts_with("Others")), "{:?}", s.words);
    }

    #[test]
    fn words_beside_a_pie_stay_inside_and_apart() {
        // many thin slices one after another: their words would sit on each other where they are
        let mut c = Chart::new();
        c.set("chart_type", "doughnut");
        let rows: String = (0..14).map(|i| format!("
A long fruit name {i}, {}", if i == 0 { 300 } else { 4 + i % 3 })).collect();
        c.data = Data::parse(&format!("Fruit, Kg{rows}"));
        c.set("pie_labels", "outside");
        c.set("pie_format", "name_percent");
        c.set("legend", "false");
        c.set("center_text", "1,073 kg");
        let (w, h) = (360.0, 300.0);
        let mut s = Count::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, w, h), 1.0, &look(), &|w| w.to_string());
        let beside: Vec<Rect> = s.words.iter().zip(&s.places).filter(|(t, _)| t.starts_with("A long")).map(|(_, r)| *r).collect();
        assert_eq!(beside.len(), 14);
        for r in &beside {
            assert!(r.left >= 0.0 && r.right <= w && r.top >= 0.0 && r.bottom <= h, "inside the chart: {r:?}");
        }
        for (i, a) in beside.iter().enumerate() {
            for b in &beside[i + 1..] {
                let across = a.left < b.right && b.left < a.right;
                let down = a.top + 1.0 < b.bottom && b.top + 1.0 < a.bottom;
                assert!(!(across && down), "apart: {a:?} {b:?}");
            }
        }
        // its own words in the hole, in place of the total
        assert!(s.words.iter().any(|w| w == "1,073 kg"));
        assert!(!s.words.iter().any(|w| w == "Total"), "{:?}", s.words);
    }

    #[test]
    fn a_radars_legend_hides_a_series() {
        let mut c = Chart::new();
        c.set("chart_type", "radar");
        c.set("legend_docking", "bottom");
        c.data = Data::parse("Point, A, B
Battery, 8, 6
Camera, 7, 9
Screen, 8, 8");
        let mut s = Count::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 400.0, 300.0), 1.0, &look(), &|w| w.to_string());
        assert_eq!(c.legend_hits.len(), 2, "{:?}", s.words);
        let (r, k) = c.legend_hits[1];
        assert!(r.top > 250.0, "at the bottom: {r:?}");
        assert!(c.press((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0, false));
        assert_eq!(c.off.get(k), Some(&true));
    }

    #[test]
    fn a_click_a_zoom_and_a_legend_name_are_told_to_the_program() {
        let mut c = Chart::new();
        c.data = Data::parse("Month, Sales, Cost
Jan, 120, 80
Feb, 150, 95
Mar, 135, 90");
        drawn(&mut c);
        // a click on February's Cost column, the second of its pair
        let (r, k, i) = *c.spots.iter().find(|(_, k, i)| (*k, *i) == (1, 1)).expect("its column drawn");
        let (x, y) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        c.press(x, y, false);
        c.release(x + 1.0, y);
        assert_eq!(c.take_happened(), [Happened::PointClicked { series: k, index: i }]);
        assert!(c.take_happened().is_empty(), "told once");
        // a click on nothing tells nothing
        c.press(c.plot.left + 1.0, c.plot.top + 1.0, false);
        c.release(c.plot.left + 1.0, c.plot.top + 1.0);
        assert!(c.take_happened().is_empty());
        // dragged across: zoomed, not clicked
        let p = c.plot;
        c.press(p.left + 5.0, y, false);
        c.hover(p.left + (p.right - p.left) * 0.6, y);
        c.release(p.left + (p.right - p.left) * 0.6, y);
        assert_eq!(c.take_happened(), [Happened::ZoomChanged]);
        assert!(c.reset_by_user());
        assert!(!c.reset_by_user(), "nothing zoomed: nothing told");
        assert_eq!(c.take_happened(), [Happened::ZoomChanged]);
        drawn(&mut c);
        c.wheel((p.left + p.right) / 2.0, y, 1.0);
        assert_eq!(c.take_happened(), [Happened::ZoomChanged]);
        // a name in the legend
        c.reset_zoom();
        drawn(&mut c);
        let (r, k) = c.legend_hits[1];
        c.press(r.left + 2.0, (r.top + r.bottom) / 2.0, false);
        c.release(r.left + 2.0, (r.top + r.bottom) / 2.0);
        assert_eq!(c.take_happened(), [Happened::SeriesToggled(k)]);
        // a line's point: the nearest within a few pixels
        let mut l = line_of(10);
        drawn(&mut l);
        let (r, k, i) = l.spots[l.spots.len() - 3];
        l.press(r.left + 3.0, r.top - 3.0, false);
        l.release(r.left + 3.0, r.top - 3.0);
        assert_eq!(l.take_happened(), [Happened::PointClicked { series: k, index: i }]);
        // a program that never asks keeps only the latest
        for _ in 0..200 {
            l.press(r.left, r.top, false);
            l.release(r.left, r.top);
        }
        assert_eq!(l.take_happened().len(), 64);
    }

    #[test]
    fn bubbles_take_their_size_from_the_next_column() {
        let mut c = Chart::new();
        c.set("chart_type", "bubble");
        c.data = Data::parse("Height, Weight, Age
150, 42, 9
160, 52, 36
170, 63, 4");
        let mut s = Count::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 500.0, 300.0), 1.0, &look(), &|w| w.to_string());
        assert_eq!(c.kind, Type::Scatter);
        // each bubble's box, as wide as the square root of its size says
        let boxes: Vec<(f32, usize)> = c.spots.iter().filter(|(r, _, _)| r.right > r.left).map(|(r, _, i)| (r.right - r.left, *i)).collect();
        assert_eq!(boxes.len(), 3);
        let w = |i: usize| boxes.iter().find(|b| b.1 == i).unwrap().0;
        assert!((w(1) / w(0) - 2.0).abs() < 0.1, "36 is twice 9 across: {} {}", w(1), w(0));
        // the axes keep room at their ends: the first and last bubbles are whole inside the plot
        for (r, _, i) in &c.spots {
            assert!(r.left >= c.plot.left - 1.0 && r.right <= c.plot.right + 1.0 && r.top >= c.plot.top - 1.0 && r.bottom <= c.plot.bottom + 1.0, "bubble {i} {r:?} outside {:?}", c.plot);
        }
        assert!(c.legend_hits.is_empty(), "one series: no legend, Age is no series");
        // the size in the box under the mouse, and TooltipFormat on the value
        c.set("tooltip_format", "0.0 kg");
        c.hot = Some(1);
        let mut s = Count::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 500.0, 300.0), 1.0, &look(), &|w| w.to_string());
        assert!(s.words.iter().any(|w| w == "52.0 kg") && s.words.iter().any(|w| w == "36"), "{:?}", s.words);
    }

    #[test]
    fn padding_and_a_frame_keep_it_inside_and_growing_leaves_the_axes_still() {
        let mut c = line_of(10);
        c.set("legend", "false");
        drawn(&mut c);
        let (plain, ys) = (c.plot, c.yscale.unwrap());
        let mut lk = look();
        lk.pad = Some(30.0);
        lk.frame = 2.0;
        lk.radius = 8.0;
        let mut s = Pen::default();
        c.draw(&mut s, Rect::new(0.0, 0.0, 600.0, 300.0), 1.0, &lk, &|w| w.to_string());
        assert!(c.plot.left >= plain.left + 18.0 && c.plot.top >= plain.top + 18.0, "{:?} {:?}", c.plot, plain);
        // grown half way: the same axis, the line nearer its foot
        let full = drawn(&mut c);
        let top_full = full.lines.iter().flatten().map(|p| p.1).fold(f32::MAX, f32::min);
        c.grow = 0.5;
        let half = drawn(&mut c);
        assert_eq!((c.yscale.unwrap().lo, c.yscale.unwrap().hi), (ys.lo, ys.hi), "the axis does not move");
        let top_half = half.lines.iter().flatten().map(|p| p.1).fold(f32::MAX, f32::min);
        assert!(top_half > top_full + 20.0, "{top_half} {top_full}");
        // a legend's names in two columns at the middle
        let mut c = Chart::new();
        c.data = Data::parse("M, Alpha, Beta, Gamma, Delta
Jan, 1, 2, 3, 4");
        c.set("legend_columns", "2");
        c.set("legend_align", "center");
        drawn(&mut c);
        let h = &c.legend_hits;
        assert_eq!(h.len(), 4);
        assert_eq!(h[0].0.left, h[2].0.left);
        assert!(h[0].0.left > 100.0, "in the middle: {:?}", h[0].0);
    }

    #[test]
    fn a_hundred_thousand_points_are_thinned_to_the_pixels() {
        let mut c = line_of(100_000);
        let s = drawn(&mut c);
        let most = s.lines.iter().map(|l| l.len()).max().unwrap();
        assert!(most <= 4 * 600, "no more than a few points per pixel column: {most}");
        // the highest and lowest are kept
        let first = s.lines.iter().max_by_key(|l| l.len()).unwrap();
        let ys: Vec<f32> = first.iter().map(|p| p.1).collect();
        let (lo, hi) = ys.iter().fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(*y), b.max(*y)));
        assert!(hi - lo > (c.plot.bottom - c.plot.top) * 0.5);
    }

    #[test]
    fn the_picture_as_svg_and_the_table_as_csv() {
        let mut c = line_of(5);
        c.title = "Wind & <sea>".into();
        c.hot = Some(2);
        let svg = c.svg(400.0, 200.0, 1.0, &look(), &|w| w.to_string(), 16.0, "Segoe UI", |s, _| s.chars().count() as f32 * 7.0);
        assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"));
        assert!(svg.contains("Wind &amp; &lt;sea&gt;") && svg.contains("<polyline"));
        assert_eq!(c.hot, Some(2), "what was under the mouse is back");
        assert_eq!(svg.matches("<g ").count(), svg.matches("</g>").count());
        let csv = c.csv();
        assert!(csv.starts_with("Time,Speed,Gust\n00:00,0,2\n"), "{csv}");
        let back = Data::parse(&csv);
        assert_eq!(back.values, c.data.values);
        let mut q = Chart::new();
        q.data = Data::parse("Name, Value\n\"Lee, Ann\", 5");
        assert!(q.csv().contains("\"Lee, Ann\",5"), "{}", q.csv());
    }

    #[test]
    fn a_scatter_chart_puts_points_at_their_x() {
        let mut c = Chart::new();
        c.set("chart_type", "scatter");
        c.data = Data::parse("Speed, Wave\n2, 0.5\n10, 1.5\n4, 0.8");
        let s = drawn(&mut c);
        assert!(s.words.contains(&"10".to_string()), "{:?}", s.words);
        // 10 is at the right, 2 at the left, whatever their order
        assert!(c.xs[1] > c.xs[2] && c.xs[2] > c.xs[0], "{:?}", c.xs);
    }
}
