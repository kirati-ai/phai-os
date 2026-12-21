//! A grid's columns as a program sets them - their properties (DevExpress's GridColumn), their
//! format rules and how a value is shown - the same on Windows ([`crate::grid`]) and in a form
//! Phai draws itself on Linux (`crate::os::grid`): lifted out of `grid.rs` (2026-12-16) so both
//! take one copy.

/// How a column's cells are edited - DevExpress's ColumnEdit.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Editor {
    #[default]
    Text,
    /// Digits, a sign and a point; anything else is not kept.
    Number,
    /// A calendar that drops down; kept as `2026-11-21`.
    Date,
    /// A tick, drawn in the cell; a click turns it on and off (`1`/`0`, `true`/`false`...).
    Check,
    /// A drop-down of these, typing allowed.
    Combo(Vec<String>),
}

/// Where a column's words sit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// A column's own properties, as DevExpress's GridColumn has them.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    /// Shown; a hidden column keeps its cells (a key the program needs, say).
    pub visible: bool,
    pub align: Align,
    /// Its cells read, not changed.
    pub read_only: bool,
    pub editor: Editor,
    /// A click on its heading sorts the rows by it.
    pub allow_sort: bool,
    /// Its edge can be dragged to size it.
    pub allow_size: bool,
    /// Sorted by it when the grid is filled: up (`Some(true)`) or down.
    pub sort: Option<bool>,
    /// How its values are shown (they are kept as they are): `n2` 1,234.50, `c2` ฿1,234.50,
    /// `p0` 15%, `d` 21/11/2026, `dt` with the time - DevExpress's DisplayFormat.
    pub format: String,
    /// What the footer under it says: a sum, a count...
    pub summary: Summary,
    /// Its cells (or rows) coloured by their values - DevExpress's format rules.
    pub rules: Vec<Rule>,
    /// The rows grouped by its values, a heading over each group (one column groups).
    pub group: bool,
}

/// A footer's total under a column.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Summary {
    #[default]
    None,
    Sum,
    Count,
    Average,
    Min,
    Max,
}

impl Summary {
    pub fn from_word(w: &str) -> Summary {
        match w {
            "sum" => Summary::Sum,
            "count" => Summary::Count,
            "avg" | "average" => Summary::Average,
            "min" => Summary::Min,
            "max" => Summary::Max,
            _ => Summary::None,
        }
    }
}

/// A format rule: cells whose value passes `op value` take these colours - the whole row when
/// `row`. Written as a line: `> 1000 back=#ffe4e4 fore=#b00020 row`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    /// `=`, `!=`, `>`, `>=`, `<`, `<=`, `contains`, `empty`, `notempty`.
    pub op: String,
    pub value: String,
    pub back: String,
    pub fore: String,
    pub row: bool,
}

impl Rule {
    /// A rule from its line; `None` when the line is not one.
    pub fn parse(line: &str) -> Option<Rule> {
        let line = line.trim();
        let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let op = match op {
            "==" => "=",
            "<>" => "!=",
            o => o,
        };
        if !["=", "!=", ">", ">=", "<", "<=", "contains", "empty", "notempty"].contains(&op) {
            return None;
        }
        let mut r = Rule { op: op.to_string(), ..Default::default() };
        let mut rest = rest.trim();
        if !matches!(op, "empty" | "notempty") {
            if let Some(q) = rest.strip_prefix('"') {
                let end = q.find('"')?;
                r.value = q[..end].to_string();
                rest = q[end + 1..].trim();
            } else {
                let (v, more) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                r.value = v.to_string();
                rest = more.trim();
            }
        }
        for word in rest.split_whitespace() {
            match word.split_once('=') {
                Some(("back", c)) => r.back = c.to_string(),
                Some(("fore", c)) => r.fore = c.to_string(),
                None if word == "row" => r.row = true,
                _ => return None,
            }
        }
        Some(r)
    }

    /// Its line again.
    pub fn text(&self) -> String {
        let mut s = self.op.clone();
        if !matches!(self.op.as_str(), "empty" | "notempty") {
            s += &if self.value.contains(char::is_whitespace) || self.value.is_empty() { format!(" \"{}\"", self.value) } else { format!(" {}", self.value) };
        }
        if !self.back.is_empty() {
            s += &format!(" back={}", self.back);
        }
        if !self.fore.is_empty() {
            s += &format!(" fore={}", self.fore);
        }
        if self.row {
            s += " row";
        }
        s
    }

    /// Whether a cell's words pass it: numbers compared as numbers, words without regard to case.
    pub fn matches(&self, cell: &str) -> bool {
        let (a, b) = (cell.trim(), self.value.trim());
        let num = |s: &str| s.replace(',', "").parse::<f64>().ok();
        let ord = match (num(a), num(b)) {
            (Some(x), Some(y)) => x.partial_cmp(&y),
            _ => Some(a.to_lowercase().cmp(&b.to_lowercase())),
        };
        use std::cmp::Ordering::*;
        match self.op.as_str() {
            "=" => ord == Some(Equal),
            "!=" => ord != Some(Equal),
            ">" => ord == Some(Greater),
            ">=" => matches!(ord, Some(Greater | Equal)),
            "<" => ord == Some(Less),
            "<=" => matches!(ord, Some(Less | Equal)),
            "contains" => a.to_lowercase().contains(&b.to_lowercase()),
            "empty" => a.is_empty(),
            "notempty" => !a.is_empty(),
            _ => false,
        }
    }
}

/// Rules from their lines, those that are rules.
pub fn rules(lines: &[&str]) -> Vec<Rule> {
    lines.iter().filter_map(|l| Rule::parse(l)).collect()
}

/// A number with commas between thousands and `decimals` places: 1,234.50.
pub(crate) fn grouped(n: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, n.abs());
    let (int, frac) = s.split_once('.').map(|(i, f)| (i.to_string(), Some(f.to_string()))).unwrap_or((s.clone(), None));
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
    if n < 0.0 && out.chars().any(|c| c.is_ascii_digit() && c != '0') {
        out.insert(0, '-');
    }
    out
}

/// A value as `format` shows it (see [`Column::format`]); as it is when it does not fit.
pub fn format_value(format: &str, value: &str) -> String {
    let f = format.trim();
    if f.is_empty() || value.trim().is_empty() {
        return value.to_string();
    }
    let num = value.trim().replace(',', "").parse::<f64>();
    let places = |s: &str| s.parse::<usize>().unwrap_or(0).min(6);
    match (f.chars().next(), num) {
        (Some('n'), Ok(n)) => grouped(n, places(&f[1..])),
        (Some('c'), Ok(n)) => format!("฿{}", grouped(n, places(&f[1..]))),
        (Some('p'), Ok(n)) => format!("{}%", grouped(n * 100.0, places(&f[1..]))),
        _ if f == "d" || f == "dt" => {
            // 2026-11-21 (and a time after it): 21/11/2026.
            let v = value.trim();
            let (date, time) = v.split_once([' ', 'T']).unwrap_or((v, ""));
            let p: Vec<&str> = date.split('-').collect();
            if p.len() == 3 && p[0].len() == 4 {
                let t = if f == "dt" && time.len() >= 5 { format!(" {}", &time[..5]) } else { String::new() };
                format!("{}/{}/{}{t}", p[2], p[1], p[0])
            } else {
                value.to_string()
            }
        }
        _ => value.to_string(),
    }
}

impl Default for Column {
    fn default() -> Column {
        Column { visible: true, align: Align::Left, read_only: false, editor: Editor::Text, allow_sort: true, allow_size: true, sort: None, format: String::new(), summary: Summary::None, rules: vec![], group: false }
    }
}

impl Column {
    pub fn new() -> Column {
        Column::default()
    }
}

/// When a cell's box opens - DevExpress's EditorShowMode.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum EditOn {
    #[default]
    DoubleClick,
    Click,
    /// F2 (or Enter on a row) only.
    F2,
}

/// Whether a cell's words say yes: `1`, `true`, `yes`, `y`, `on`, `✓` (a check column's tick). Lifted from
/// grid.rs (2026-12-17) so a grid on Linux reads its ticks the same way.
pub fn truthy(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "1" | "true" | "yes" | "y" | "t" | "on" | "✓")
}
