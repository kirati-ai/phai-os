//! A chart's settings, each by its `.phf` name - the same names on every platform, set from the
//! form (`Chart::set`), from code, and in Studio's Properties: the axes ([`Axis`]), each series'
//! own ([`Style`]), lines across ([`Mark`]), and how numbers are written ([`format_number`]).

use crate::{Rgba, Type};

/// How a line is drawn: whole, in dashes, in dots, or not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dash {
    #[default]
    Solid,
    Dash,
    Dot,
    None,
}

impl Dash {
    pub fn from_name(s: &str) -> Dash {
        match s.trim().to_ascii_lowercase().as_str() {
            "dash" | "dashed" => Dash::Dash,
            "dot" | "dotted" => Dash::Dot,
            "none" | "false" | "no" => Dash::None,
            _ => Dash::Solid,
        }
    }

    /// The lengths drawn and left, in design pixels; none for a whole line.
    pub fn pattern(self) -> Option<[f32; 2]> {
        match self {
            Dash::Dash => Some([6.0, 4.0]),
            Dash::Dot => Some([1.5, 3.0]),
            _ => None,
        }
    }
}

/// One of a chart's axes: across (X), up the left (Y) or up the right (Y2).
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Between its numbers; for an axis of times, minutes between its names.
    pub step: Option<f64>,
    /// Small ticks between its numbers.
    pub minor: Option<f64>,
    pub title: String,
    /// How its numbers are written: `0.0`, `#,##0`, `0%`, `฿#,##0`, `0.0 kn`, `HH:mm`.
    pub format: String,
    /// Words in place of numbers: `0=N, 90=E, 180=S, 270=W`.
    pub labels: Vec<(f64, String)>,
    /// The highest at the bottom (a depth).
    pub reversed: bool,
    /// Each step ten times the last.
    pub log: bool,
    pub grid: Dash,
    pub minor_grid: Dash,
    pub visible: bool,
    /// Where the other axis crosses it, a value; none: at its start.
    pub crossing: Option<f64>,
    /// The names along it turned by this many degrees (0, 45, 90).
    pub angle: f32,
    /// An axis of categories whose gridlines stand between them (at each category's edge), its minor ones at their
    /// middles, as Office draws a column, bar or line chart's; else on the categories.
    pub between: bool,
}

impl Axis {
    /// A value axis: lines across at its numbers.
    pub fn values() -> Axis {
        Axis { min: None, max: None, step: None, minor: None, title: String::new(), format: String::new(), labels: vec![], reversed: false, log: false, grid: Dash::Solid, minor_grid: Dash::None, visible: true, crossing: None, angle: 0.0, between: false }
    }

    /// The axis of categories: no lines up the chart unless asked.
    pub fn categories() -> Axis {
        Axis { grid: Dash::None, ..Axis::values() }
    }

    /// One of its settings by its name without the axis' letter (`min`, `title`...); false for
    /// a name it does not have.
    pub fn set(&mut self, name: &str, v: &str) -> bool {
        match name {
            "min" => self.min = number_or_none(v),
            "max" => self.max = number_or_none(v),
            "step" => self.step = number_or_none(v).filter(|s| *s > 0.0),
            "minor_step" => self.minor = number_or_none(v).filter(|s| *s > 0.0),
            "title" => self.title = v.to_string(),
            "format" => self.format = v.trim().to_string(),
            "labels" => self.labels = parse_labels(v),
            "reversed" => self.reversed = yes(v),
            "log" | "logarithmic" => self.log = yes(v),
            "grid" => self.grid = Dash::from_name(v),
            "minor_grid" => self.minor_grid = Dash::from_name(v),
            "visible" => self.visible = v.trim().is_empty() || yes(v),
            "crossing" => self.crossing = number_or_none(v),
            "label_angle" => self.angle = v.trim().parse::<f32>().unwrap_or(0.0).clamp(-90.0, 90.0),
            "between" => self.between = yes(v),
            _ => return false,
        }
        true
    }

    /// Its number `v` as words: from [`Axis::labels`], or written as [`Axis::format`] says.
    pub fn show(&self, v: f64, step: f64) -> String {
        if let Some((_, w)) = self.labels.iter().find(|(at, _)| (at - v).abs() < step.abs().max(1e-9) * 1e-6) {
            return w.clone();
        }
        if self.format.is_empty() {
            // every number on an axis with the step's decimals: 0.5, 1.0, 1.5
            return crate::show_number(v, step);
        }
        format_number(v, &self.format, step)
    }
}

/// A point's mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Circle,
    Triangle,
    Square,
    TriangleDown,
    Diamond,
    Cross,
    None,
}

impl Marker {
    /// Series `k`'s when none is chosen.
    pub fn nth(k: usize) -> Marker {
        [Marker::Circle, Marker::Triangle, Marker::Square, Marker::TriangleDown, Marker::Diamond][k % 5]
    }

    /// By its name; none for `auto` or empty (the series' own by its place).
    pub fn from_name(s: &str) -> Option<Marker> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "circle" | "dot" => Marker::Circle,
            "triangle" => Marker::Triangle,
            "square" => Marker::Square,
            "triangle_down" => Marker::TriangleDown,
            "diamond" => Marker::Diamond,
            "cross" => Marker::Cross,
            "none" => Marker::None,
            _ => return None,
        })
    }
}

/// What a line does where a value is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Empty {
    /// Straight on to the next value.
    #[default]
    Join,
    /// A gap.
    Gap,
    /// As if it were 0.
    Zero,
}

/// A line drawn through a series to show where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Trend {
    #[default]
    None,
    /// The straight line nearest its points.
    Linear,
    /// Each point the mean of the last n.
    Average(usize),
    /// The curve `a·e^(b·x)` nearest its points above nought (Office's exponential trendline).
    Exp,
}

impl Trend {
    pub fn from_name(s: &str) -> Trend {
        let s = s.trim().to_ascii_lowercase();
        if s == "linear" {
            return Trend::Linear;
        }
        if s == "exp" || s == "exponential" {
            return Trend::Exp;
        }
        if let Some(n) = s.strip_prefix("average").map(str::trim) {
            return Trend::Average(n.parse::<usize>().unwrap_or(5).clamp(2, 1000));
        }
        Trend::None
    }
}

/// A series' error bars (Office's แถบข้อผิดพลาด), both ways from each point with end caps.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum ErrorBar {
    #[default]
    None,
    /// The standard error of its values: `sqrt(sum of y² / (n (n - 1)))`, as Office's equations say.
    StdErr,
    /// This per cent of each value.
    Percent(f64),
    /// This many standard deviations about the series' mean (each bar stands at the mean, as Office's do).
    StdDev(f64),
    /// This amount.
    Fixed(f64),
}

impl ErrorBar {
    /// `stderr`, `percent 5`, `stddev 1`, `fixed 2`; anything else none.
    pub fn from_name(s: &str) -> ErrorBar {
        let s = s.trim().to_ascii_lowercase();
        let (word, rest) = s.split_once(' ').map_or((s.as_str(), ""), |(a, b)| (a, b.trim()));
        let amount = |d: f64| rest.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(d);
        match word {
            "stderr" | "standard_error" => ErrorBar::StdErr,
            "percent" | "percentage" => ErrorBar::Percent(amount(5.0)),
            "stddev" | "standard_deviation" => ErrorBar::StdDev(amount(1.0)),
            "fixed" => ErrorBar::Fixed(amount(1.0)),
            _ => ErrorBar::None,
        }
    }

    /// Each point's bar for `values` (gaps NaN): its middle and half its length; None where it has none. The
    /// series' sums are taken once, so a million points cost their count.
    pub fn spans(self, values: &[f64]) -> Vec<Option<(f64, f64)>> {
        let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
        let m = finite.len() as f64;
        let mean = if m > 0.0 { finite.iter().sum::<f64>() / m } else { 0.0 };
        let se = if m > 1.0 { (finite.iter().map(|v| v * v).sum::<f64>() / (m * (m - 1.0))).sqrt() } else { 0.0 };
        let sd = if m > 1.0 { (finite.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (m - 1.0)).sqrt() } else { 0.0 };
        values
            .iter()
            .map(|v| {
                if !v.is_finite() {
                    return None;
                }
                match self {
                    ErrorBar::None => None,
                    ErrorBar::StdErr => Some((*v, se)),
                    ErrorBar::Percent(p) => Some((*v, v.abs() * p / 100.0)),
                    ErrorBar::StdDev(k) => Some((mean, sd * k)),
                    ErrorBar::Fixed(a) => Some((*v, a)),
                }
            })
            .collect()
    }
}

/// Where a series' values are written by its marks (Office's ป้ายชื่อข้อมูล positions).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ValueAt {
    /// Where the chart puts them: over a column, beside a bar, inside a stacked piece, over a line's point.
    #[default]
    Auto,
    Center,
    InsideEnd,
    InsideBase,
    OutsideEnd,
    Left,
    Right,
    Above,
    Below,
}

impl ValueAt {
    pub fn from_name(s: &str) -> ValueAt {
        match s.trim().to_ascii_lowercase().as_str() {
            "center" | "centre" | "middle" => ValueAt::Center,
            "inside_end" => ValueAt::InsideEnd,
            "inside_base" => ValueAt::InsideBase,
            "outside_end" => ValueAt::OutsideEnd,
            "left" => ValueAt::Left,
            "right" => ValueAt::Right,
            "above" | "top" => ValueAt::Above,
            "below" | "bottom" => ValueAt::Below,
            _ => ValueAt::Auto,
        }
    }
}

/// What a series' values say (`value_words`: `series,category,value`, in Office's order and with its `, `).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ValueWords {
    pub series: bool,
    pub category: bool,
    /// The value itself left out (a label of names only).
    pub no_value: bool,
}

impl ValueWords {
    pub fn from_name(s: &str) -> ValueWords {
        let parts: Vec<String> = s.split([',', ' ', '+']).map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return ValueWords::default();
        }
        let has = |w: &str| parts.iter().any(|p| p == w);
        ValueWords { series: has("series"), category: has("category"), no_value: !has("value") }
    }

    /// The words written: the series' name, the category's, the value, joined as Office joins them.
    pub fn join(self, series: &str, category: &str, value: &str) -> String {
        let mut out: Vec<&str> = Vec::new();
        if self.series {
            out.push(series);
        }
        if self.category {
            out.push(category);
        }
        if !self.no_value {
            out.push(value);
        }
        out.join(", ")
    }
}

/// One series' own settings; what it does not set is the chart's.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Style {
    /// Drawn as this, not the chart's ChartType: columns with a line over them.
    pub kind: Option<Type>,
    pub color: Option<Rgba>,
    /// Its line's width in design pixels.
    pub width: Option<f32>,
    pub dash: Dash,
    pub smooth: bool,
    /// A line that goes in steps (a machine's state).
    pub step: bool,
    pub marker: Option<Marker>,
    pub marker_size: Option<f32>,
    /// The room under its line filled.
    pub fill: Option<bool>,
    /// How solid its fill (and columns) are, 0 to 100.
    pub opacity: Option<u8>,
    /// On the right-hand axis (Y2).
    pub y2: bool,
    /// Its values written by its points.
    pub values: bool,
    pub value_format: String,
    /// Taken out of the drawing (its name stays in the legend, faded).
    pub hidden: bool,
    /// Its name in the legend in place of its heading.
    pub legend_text: String,
    pub empty: Empty,
    pub trend: Trend,
    /// Its trend carried on this many categories (or X units) past its last point (a forecast).
    pub trend_forward: f64,
    pub errors: ErrorBar,
    /// Where its values are written.
    pub value_at: ValueAt,
    /// What its values say besides (or in place of) the value.
    pub value_words: ValueWords,
}

impl Style {
    /// One of its settings by its `.phf` name; false for a name it does not have.
    pub fn set(&mut self, name: &str, v: &str) -> bool {
        match name {
            "type" | "chart_type" => self.kind = (!v.trim().is_empty() && v.trim() != "auto").then(|| Type::from_name(v)),
            "color" => self.color = parse_color(v),
            "width" | "line_width" => self.width = number_or_none(v).map(|w| w.clamp(0.0, 20.0) as f32),
            "dash" | "line_style" => self.dash = Dash::from_name(v),
            "smooth" => self.smooth = yes(v),
            "step" => self.step = yes(v),
            "marker" => self.marker = Marker::from_name(v),
            "marker_size" => self.marker_size = number_or_none(v).map(|w| w.clamp(0.0, 30.0) as f32),
            "fill" => self.fill = (!v.trim().is_empty()).then(|| yes(v)),
            "opacity" => self.opacity = number_or_none(v).map(|o| o.clamp(0.0, 100.0) as u8),
            "axis" => self.y2 = v.trim().eq_ignore_ascii_case("y2"),
            "show_values" => self.values = yes(v),
            "value_format" => self.value_format = v.trim().to_string(),
            "visible" => self.hidden = !(v.trim().is_empty() || yes(v)),
            "legend_text" => self.legend_text = v.to_string(),
            "empty" => {
                self.empty = match v.trim().to_ascii_lowercase().as_str() {
                    "gap" => Empty::Gap,
                    "zero" => Empty::Zero,
                    _ => Empty::Join,
                }
            }
            "trend" => self.trend = Trend::from_name(v),
            "trend_forward" => self.trend_forward = number_or_none(v).map_or(0.0, |f| f.clamp(0.0, 1000.0)),
            "error_bars" => self.errors = ErrorBar::from_name(v),
            "value_position" => self.value_at = ValueAt::from_name(v),
            "value_words" => self.value_words = ValueWords::from_name(v),
            _ => return false,
        }
        true
    }
}

/// The names a series' settings have, for Studio's editor and the tests: name, what it takes.
pub const STYLE_NAMES: &[(&str, &str)] = &[
    ("type", "auto|column|line|area|bar"),
    ("color", "color"),
    ("width", "number"),
    ("dash", "solid|dash|dot|none"),
    ("smooth", "bool"),
    ("step", "bool"),
    ("marker", "auto|none|circle|triangle|square|triangle_down|diamond|cross"),
    ("marker_size", "number"),
    ("fill", "|true|false"),
    ("opacity", "number"),
    ("axis", "y|y2"),
    ("show_values", "bool"),
    ("value_format", "text"),
    ("visible", "bool"),
    ("legend_text", "text"),
    ("empty", "join|gap|zero"),
    ("trend", "none|linear|exp|average 5"),
    ("trend_forward", "number"),
    ("error_bars", "none|stderr|percent 5|stddev 1|fixed 1"),
    ("value_position", "auto|center|inside_end|inside_base|outside_end|left|right|above|below"),
    ("value_words", "text"),
];

/// A line or a band across the chart at set values: a limit, a range thought normal.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Across the values (Y) or the categories (X: names, or numbers on a scatter chart).
    pub along_x: bool,
    /// On the right-hand axis.
    pub y2: bool,
    pub from: f64,
    /// A band to here; none: a line at `from`.
    pub to: Option<f64>,
    /// For X: the categories' names the band runs between.
    pub names: Option<(String, String)>,
    pub color: Rgba,
    pub text: String,
}

/// Lines and bands as words, `;` between them: `30 red No flying`, `20-30 #fde68a Watch`,
/// `y2 50 blue`, `x 11:00-12:00 #e5e7eb Meeting`. The colour may be left out (red for a line,
/// amber for a band), and so may the words.
pub fn parse_marks(s: &str) -> Vec<Mark> {
    let mut out = Vec::new();
    for part in s.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let mut words: Vec<&str> = part.split_whitespace().collect();
        let (mut along_x, mut y2) = (false, false);
        match words.first().map(|w| w.to_ascii_lowercase()) {
            Some(w) if w == "x" => {
                along_x = true;
                words.remove(0);
            }
            Some(w) if w == "y2" => {
                y2 = true;
                words.remove(0);
            }
            Some(w) if w == "y" => {
                words.remove(0);
            }
            _ => {}
        }
        let Some(at) = words.first().copied() else { continue };
        words.remove(0);
        // `20-30`; a minus in front is a number's own (-5-5 is -5 to 5)
        let split = at.char_indices().skip(1).find(|(_, c)| *c == '-').map(|(i, _)| i);
        let (a, b) = match split {
            Some(i) => (&at[..i], Some(&at[i + 1..])),
            None => (at, None),
        };
        let mut color = None;
        if let Some(c) = words.first().and_then(|w| parse_color(w)) {
            color = Some(c);
            words.remove(0);
        }
        let text = words.join(" ");
        let num = |t: &str| t.trim().parse::<f64>().ok().filter(|v| v.is_finite()).or_else(|| crate::clock(t));
        match (num(a), b.map(num)) {
            (Some(from), None) => out.push(Mark { along_x, y2, from, to: None, names: None, color: color.unwrap_or(Rgba::rgb(0xdc, 0x26, 0x26)), text }),
            (Some(from), Some(Some(to))) => out.push(Mark { along_x, y2, from: from.min(to), to: Some(from.max(to)), names: None, color: color.unwrap_or(Rgba::rgb(0xf5, 0x9e, 0x0b)), text }),
            // names of categories (X only): `x Jan-Mar`
            _ if along_x => {
                let (x, y) = (a.to_string(), b.unwrap_or(a).to_string());
                out.push(Mark { along_x, y2, from: f64::NAN, to: b.map(|_| f64::NAN), names: Some((x, y)), color: color.unwrap_or(Rgba::rgb(0xf5, 0x9e, 0x0b)), text });
            }
            _ => {}
        }
    }
    out
}

/// `0=N, 90=E` as pairs.
fn parse_labels(s: &str) -> Vec<(f64, String)> {
    s.split(',')
        .filter_map(|p| {
            let (a, b) = p.split_once('=')?;
            Some((a.trim().parse::<f64>().ok()?, b.trim().to_string()))
        })
        .collect()
}

/// True for `true`, `yes`, `1`, `on`.
pub fn yes(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "yes" | "1" | "on")
}

/// A number from words, or none for empty or not a number.
pub fn number_or_none(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A colour as CSS writes it: `#12855f`, `#1f8`, `#12855f80`, `rgb(18,133,95)`, `rgba(...)` or a
/// name (`red`, `green`, `blue`...); none for anything else.
pub fn parse_color(s: &str) -> Option<Rgba> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let v = |i: usize, n: usize| u8::from_str_radix(hex.get(i..i + n)?, 16).ok().map(|x| if n == 1 { x * 17 } else { x });
        return match hex.len() {
            3 => Some(Rgba::rgb(v(0, 1)?, v(1, 1)?, v(2, 1)?)),
            6 => Some(Rgba::rgb(v(0, 2)?, v(2, 2)?, v(4, 2)?)),
            8 => Some(Rgba::rgb(v(0, 2)?, v(2, 2)?, v(4, 2)?).alpha(v(6, 2)?)),
            _ => None,
        };
    }
    let lower = s.to_ascii_lowercase();
    if let Some(inner) = lower.strip_prefix("rgba(").or_else(|| lower.strip_prefix("rgb(")).and_then(|r| r.strip_suffix(')')) {
        let p: Vec<f32> = inner.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect();
        if p.len() < 3 {
            return None;
        }
        let a = p.get(3).map_or(255, |a| if *a <= 1.0 { (a * 255.0).round() as u8 } else { *a as u8 });
        return Some(Rgba::rgb(p[0] as u8, p[1] as u8, p[2] as u8).alpha(a));
    }
    let (r, g, b) = match lower.as_str() {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (0xdc, 0x26, 0x26),
        "green" => (0x16, 0xa3, 0x4a),
        "blue" => (0x25, 0x63, 0xeb),
        "orange" => (0xf9, 0x73, 0x16),
        "yellow" => (0xea, 0xb3, 0x08),
        "amber" => (0xf5, 0x9e, 0x0b),
        "purple" => (0x93, 0x33, 0xea),
        "pink" => (0xdb, 0x27, 0x77),
        "teal" => (0x0d, 0x94, 0x88),
        "cyan" => (0x06, 0xb6, 0xd4),
        "gray" | "grey" => (0x6b, 0x72, 0x80),
        "emerald" => (0x12, 0x85, 0x5f),
        _ => return None,
    };
    Some(Rgba::rgb(r, g, b))
}

/// A chart's colours by name - `bright`, `pastel`, `earth`, `gray` - or as a list of colours;
/// none for `theme` or empty: the theme's accent first ([`crate::palette`]).
pub fn parse_palette(s: &str) -> Option<Vec<Rgba>> {
    let hex = |v: &[u32]| v.iter().map(|c| Rgba::rgb((c >> 16) as u8, (c >> 8) as u8, *c as u8)).collect::<Vec<_>>();
    let out = match s.trim().to_ascii_lowercase().as_str() {
        "" | "theme" => return None,
        "bright" => hex(&[0x2563eb, 0xdc2626, 0x16a34a, 0xf59e0b, 0x9333ea, 0x0891b2, 0xdb2777, 0x65a30d]),
        "pastel" => hex(&[0x93c5fd, 0xfca5a5, 0x86efac, 0xfcd34d, 0xc4b5fd, 0x67e8f9, 0xf9a8d4, 0xbef264]),
        "earth" => hex(&[0x92400e, 0x166534, 0xb45309, 0x3f6212, 0x7c2d12, 0x854d0e, 0x365314, 0x57534e]),
        "gray" | "grey" => hex(&[0x111827, 0x4b5563, 0x9ca3af, 0x374151, 0x6b7280, 0xd1d5db]),
        _ => s.split(',').filter_map(parse_color).collect(),
    };
    (!out.is_empty()).then_some(out)
}

/// `v` written as `format` says: digits after the point (`0.0`), thousands (`#,##0`), a percent
/// (`0%`, the value times 100), words before and after (`฿#,##0`, `0.0 kn`, `0°`), or a time of day
/// from seconds (`HH:mm`, `HH:mm:ss`). Empty: as [`crate::show_number`] writes it for the step.
pub fn format_number(v: f64, format: &str, step: f64) -> String {
    if !v.is_finite() {
        return "-".into();
    }
    if format.is_empty() {
        // a value as many decimals as it has itself (12.5 on a step of 5; 9 not 9.0), up to 3
        let own = (0..=3).find(|d| {
            let m = v * 10f64.powi(*d);
            (m - m.round()).abs() < 1e-6 * m.abs().max(1.0)
        });
        let step = match own {
            Some(d) => 10f64.powi(-d),
            None if step > 0.0 => step.min(0.01),
            None => step,
        };
        return crate::show_number(v, step);
    }
    if format.contains("HH") || format.contains("mm") {
        let d = v.rem_euclid(86_400.0).round() as u64;
        return format.replace("HH", &format!("{:02}", d / 3600)).replace("mm", &format!("{:02}", d / 60 % 60)).replace("ss", &format!("{:02}", d % 60));
    }
    let start = format.find(['#', '0']);
    let Some(start) = start else { return format!("{}{}", crate::show_number(v, step), format) };
    let end = format[start..].find(|c: char| !matches!(c, '#' | '0' | ',' | '.')).map_or(format.len(), |e| start + e);
    let (before, pattern, after) = (&format[..start], &format[start..end], &format[end..]);
    let v = if after.contains('%') { v * 100.0 } else { v };
    let decimals = pattern.split_once('.').map_or(0, |(_, d)| d.chars().filter(|c| *c == '0' || *c == '#').count());
    // halves away from zero, as people round (1234.5 is 1,235)
    let p = 10f64.powi(decimals.min(15) as i32);
    let mut s = format!("{:.*}", decimals, (v.abs() * p).round() / p);
    // as many digits before the point as the pattern's zeros there (`000°`: 007°)
    let zeros = pattern.split('.').next().unwrap_or("").chars().filter(|c| *c == '0').count();
    let whole_len = s.find('.').unwrap_or(s.len());
    if whole_len < zeros {
        s = "0".repeat(zeros - whole_len) + &s;
    }
    if pattern.contains(',') {
        let (whole, frac) = match s.split_once('.') {
            Some((w, f)) => (w.to_string(), format!(".{f}")),
            None => (s.clone(), String::new()),
        };
        let mut g = String::new();
        for (i, ch) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                g.push(',');
            }
            g.push(ch);
        }
        s = g + &frac;
    }
    let minus = if v < 0.0 && s.chars().any(|c| c.is_ascii_digit() && c != '0') { "-" } else { "" };
    format!("{minus}{before}{s}{after}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_their_format_says() {
        assert_eq!(format_number(1234.5, "#,##0", 1.0), "1,235");
        assert_eq!(format_number(1234.5, "#,##0.00", 1.0), "1,234.50");
        assert_eq!(format_number(0.256, "0%", 1.0), "26%");
        assert_eq!(format_number(0.256, "0.0%", 1.0), "25.6%");
        assert_eq!(format_number(1500.0, "฿#,##0", 1.0), "฿1,500");
        assert_eq!(format_number(-3.25, "0.0 kn", 1.0), "-3.3 kn");
        assert_eq!(format_number(7.0, "000°", 1.0), "007°");
        assert_eq!(format_number(39_900.0, "HH:mm", 1.0), "11:05");
        assert_eq!(format_number(12.5, "", 5.0), "12.5");
        assert_eq!(format_number(f64::NAN, "0", 1.0), "-");
        assert_eq!(format_number(-0.01, "0", 1.0), "0", "no minus on a zero");
    }

    #[test]
    fn lines_and_bands_are_read_from_words() {
        let m = parse_marks("30 red No flying; 20-30 #fde68a Watch; y2 50; x 11:00-12:00 Meeting; -5-5; x Jan-Mar gray");
        assert_eq!(m.len(), 6, "{m:?}");
        assert_eq!((m[0].from, m[0].to, m[0].text.as_str()), (30.0, None, "No flying"));
        assert_eq!((m[1].from, m[1].to, m[1].color), (20.0, Some(30.0), Rgba::rgb(0xfd, 0xe6, 0x8a)));
        assert!(m[2].y2 && m[2].from == 50.0);
        assert!(m[3].along_x && m[3].from == 39_600.0 && m[3].to == Some(43_200.0));
        assert_eq!((m[4].from, m[4].to), (-5.0, Some(5.0)));
        assert_eq!(m[5].names, Some(("Jan".to_string(), "Mar".to_string())));
        assert!(parse_marks("").is_empty() && parse_marks("hello").is_empty());
    }

    #[test]
    fn colours_axes_and_series_by_name() {
        assert_eq!(parse_color("#1f8"), Some(Rgba::rgb(0x11, 0xff, 0x88)));
        assert_eq!(parse_color("rgba(18, 133, 95, 0.5)"), Some(Rgba::rgb(18, 133, 95).alpha(128)));
        assert_eq!(parse_color("Red"), Some(Rgba::rgb(0xdc, 0x26, 0x26)));
        assert_eq!(parse_color("nope"), None);
        assert_eq!(parse_palette("#000, #fff").unwrap().len(), 2);
        assert!(parse_palette("theme").is_none() && parse_palette("pastel").is_some());
        let mut a = Axis::values();
        assert!(a.set("labels", "0=N, 90=E, 180=S, 270=W") && a.set("format", "0°") && !a.set("colour", "x"));
        assert_eq!(a.show(90.0, 90.0), "E");
        assert_eq!(a.show(45.0, 45.0), "45°");
        let mut st = Style::default();
        for (name, _) in STYLE_NAMES {
            assert!(st.set(name, ""), "{name}");
        }
        assert!(st.set("marker", "diamond") && st.set("axis", "Y2") && st.set("trend", "average 3") && st.set("visible", "false"));
        assert_eq!((st.marker, st.y2, st.trend, st.hidden), (Some(Marker::Diamond), true, Trend::Average(3), true));
        assert!(st.set("type", "column") && st.kind == Some(Type::Column));
        assert!(st.set("type", "auto") && st.kind.is_none());
    }
}
