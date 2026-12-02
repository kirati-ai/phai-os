//! Phai's icons (docs/icons.md, docs/blueprint.md 2.7): a subset of SVG Tiny 1.2 read and checked
//! with the line of every problem ([`read`]), then drawn to pixels ([`draw`]) and written as PNG
//! ([`png`]). The same file is what a browser shows on the admin pages.

pub mod draw;
pub mod path;
pub mod png;
pub mod xml;

pub use xml::Problem;

/// A colour: the text's own (`currentColor`), none, or (the mark only) a fixed one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    None,
    Current,
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    Round,
    Butt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}

/// An affine transform `[a b c d e f]` as SVG writes it: x' = a x + c y + e, y' = b x + d y + f.
pub type Matrix = [f64; 6];

pub const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` then `n` (n applied after m).
pub fn then(m: &Matrix, n: &Matrix) -> Matrix {
    [
        n[0] * m[0] + n[2] * m[1],
        n[1] * m[0] + n[3] * m[1],
        n[0] * m[2] + n[2] * m[3],
        n[1] * m[2] + n[3] * m[3],
        n[0] * m[4] + n[2] * m[5] + n[4],
        n[1] * m[4] + n[3] * m[5] + n[5],
    ]
}

/// What a shape is drawn with, after `g` passed its own down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub fill: Paint,
    pub stroke: Paint,
    pub width: f64,
    pub cap: Cap,
    pub rule: FillRule,
    pub opacity: f64,
    pub transform: Matrix,
}

impl Default for Style {
    fn default() -> Style {
        Style { fill: Paint::Current, stroke: Paint::None, width: 1.0, cap: Cap::Butt, rule: FillRule::NonZero, opacity: 1.0, transform: IDENTITY }
    }
}

/// One shape: its outline as subpaths, and its style.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub subs: Vec<path::Sub>,
    pub style: Style,
}

/// A read icon.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    /// min-x, min-y, width, height
    pub view: [f64; 4],
    pub shapes: Vec<Shape>,
}

/// Whether fixed colours are allowed: only for the mark (docs/icons.md 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Icon,
    Mark,
}

const SHAPES: [&str; 7] = ["path", "rect", "circle", "ellipse", "line", "polyline", "polygon"];
const STYLE_ATTRS: [&str; 8] = ["fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "fill-rule", "opacity", "transform"];

fn geometry_attrs(name: &str) -> &'static [&'static str] {
    match name {
        "path" => &["d"],
        "rect" => &["x", "y", "width", "height", "rx", "ry"],
        "circle" => &["cx", "cy", "r"],
        "ellipse" => &["cx", "cy", "rx", "ry"],
        "line" => &["x1", "y1", "x2", "y2"],
        "polyline" | "polygon" => &["points"],
        _ => &[],
    }
}

fn numbers(s: &str) -> Option<Vec<f64>> {
    s.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite())).collect()
}

fn paint(v: &str, kind: Kind) -> Result<Paint, String> {
    match v.trim() {
        "none" => Ok(Paint::None),
        "currentColor" => Ok(Paint::Current),
        h if kind == Kind::Mark && h.len() == 7 && h.starts_with('#') && h[1..].bytes().all(|b| b.is_ascii_hexdigit()) => {
            let x = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
            Ok(Paint::Rgb(x(1), x(3), x(5)))
        }
        other => Err(format!("the colour {other:?}: an icon uses only currentColor and none")),
    }
}

/// `translate(...)`, `scale(...)`, `rotate(a [cx cy])`, `matrix(...)`, one after another.
fn transform(v: &str) -> Result<Matrix, String> {
    let mut m = IDENTITY;
    let mut rest = v.trim();
    while !rest.is_empty() {
        let open = rest.find('(').ok_or("a transform without '('")?;
        let close = rest.find(')').ok_or("a transform without ')'")?;
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let args = numbers(&rest[open + 1..close]).ok_or("a transform's numbers")?;
        let t: Matrix = match (name, args.as_slice()) {
            ("translate", [x]) => [1.0, 0.0, 0.0, 1.0, *x, 0.0],
            ("translate", [x, y]) => [1.0, 0.0, 0.0, 1.0, *x, *y],
            ("scale", [s]) => [*s, 0.0, 0.0, *s, 0.0, 0.0],
            ("scale", [x, y]) => [*x, 0.0, 0.0, *y, 0.0, 0.0],
            ("rotate", [a]) | ("rotate", [a, _, _]) => {
                let (s, c) = a.to_radians().sin_cos();
                let r = [c, s, -s, c, 0.0, 0.0];
                if let [_, cx, cy] = args.as_slice() {
                    then(&then(&[1.0, 0.0, 0.0, 1.0, -cx, -cy], &r), &[1.0, 0.0, 0.0, 1.0, *cx, *cy])
                } else {
                    r
                }
            }
            ("matrix", [a, b, c, d, e, f]) => [*a, *b, *c, *d, *e, *f],
            _ => return Err(format!("the transform {name:?} with {} numbers is not in the subset", args.len())),
        };
        // the transform list applies right to left: the last one first
        m = then(&t, &m);
        rest = rest[close + 1..].trim();
    }
    Ok(m)
}

/// A shape's outline from its geometry attributes.
fn outline(e: &xml::Element) -> Result<Vec<path::Sub>, String> {
    use path::{Seg, Sub};
    let num = |k: &str| -> Result<f64, String> {
        match e.attr(k) {
            None => Ok(0.0),
            Some(v) => v.trim().parse::<f64>().ok().filter(|x| x.is_finite()).ok_or(format!("{k}={v:?} is not a number")),
        }
    };
    let ellipse = |cx: f64, cy: f64, rx: f64, ry: f64| -> Vec<Sub> {
        if rx <= 0.0 || ry <= 0.0 {
            return vec![];
        }
        let k = 0.552_284_749_830_793_6;
        let segs = vec![
            Seg::Cubic((cx + rx, cy + k * ry), (cx + k * rx, cy + ry), (cx, cy + ry)),
            Seg::Cubic((cx - k * rx, cy + ry), (cx - rx, cy + k * ry), (cx - rx, cy)),
            Seg::Cubic((cx - rx, cy - k * ry), (cx - k * rx, cy - ry), (cx, cy - ry)),
            Seg::Cubic((cx + k * rx, cy - ry), (cx + rx, cy - k * ry), (cx + rx, cy)),
        ];
        vec![Sub { start: (cx + rx, cy), segs, closed: true }]
    };
    Ok(match e.name.as_str() {
        "path" => path::parse(e.attr("d").unwrap_or("")).map_err(|m| format!("d: {m}"))?,
        "circle" => {
            let r = num("r")?;
            ellipse(num("cx")?, num("cy")?, r, r)
        }
        "ellipse" => ellipse(num("cx")?, num("cy")?, num("rx")?, num("ry")?),
        "line" => vec![Sub { start: (num("x1")?, num("y1")?), segs: vec![Seg::Line((num("x2")?, num("y2")?))], closed: false }],
        "polyline" | "polygon" => {
            let v = numbers(e.attr("points").unwrap_or("")).ok_or("points: not numbers")?;
            if v.len() % 2 != 0 || v.len() < 4 {
                return Err("points: an odd count, or fewer than two points".into());
            }
            let pts: Vec<(f64, f64)> = v.chunks(2).map(|c| (c[0], c[1])).collect();
            vec![Sub { start: pts[0], segs: pts[1..].iter().map(|p| Seg::Line(*p)).collect(), closed: e.name == "polygon" }]
        }
        "rect" => {
            let (x, y, w, h) = (num("x")?, num("y")?, num("width")?, num("height")?);
            if w <= 0.0 || h <= 0.0 {
                return Ok(vec![]);
            }
            // SVG's rules: a missing rx or ry takes the other's value, each at most half the side
            let (rx0, ry0) = (e.attr("rx").map(|_| num("rx")).transpose()?, e.attr("ry").map(|_| num("ry")).transpose()?);
            let rx = rx0.or(ry0).unwrap_or(0.0).min(w / 2.0).max(0.0);
            let ry = ry0.or(rx0).unwrap_or(0.0).min(h / 2.0).max(0.0);
            if rx == 0.0 || ry == 0.0 {
                vec![Sub { start: (x, y), segs: vec![Seg::Line((x + w, y)), Seg::Line((x + w, y + h)), Seg::Line((x, y + h))], closed: true }]
            } else {
                let k = 0.552_284_749_830_793_6;
                let (kx, ky) = (k * rx, k * ry);
                let segs = vec![
                    Seg::Line((x + w - rx, y)),
                    Seg::Cubic((x + w - rx + kx, y), (x + w, y + ry - ky), (x + w, y + ry)),
                    Seg::Line((x + w, y + h - ry)),
                    Seg::Cubic((x + w, y + h - ry + ky), (x + w - rx + kx, y + h), (x + w - rx, y + h)),
                    Seg::Line((x + rx, y + h)),
                    Seg::Cubic((x + rx - kx, y + h), (x, y + h - ry + ky), (x, y + h - ry)),
                    Seg::Line((x, y + ry)),
                    Seg::Cubic((x, y + ry - ky), (x + rx - kx, y), (x + rx, y)),
                ];
                vec![Sub { start: (x + rx, y), segs, closed: true }]
            }
        }
        _ => vec![],
    })
}

fn element_style(e: &xml::Element, parent: &Style, kind: Kind, problems: &mut Vec<Problem>) -> Style {
    let mut s = *parent;
    s.opacity = parent.opacity; // group opacity is passed down and multiplied
    for (name, value, line) in &e.attrs {
        let r: Result<(), String> = (|| {
            match name.as_str() {
                "fill" => s.fill = paint(value, kind)?,
                "stroke" => s.stroke = paint(value, kind)?,
                "stroke-width" => s.width = value.trim().parse::<f64>().ok().filter(|w| *w >= 0.0 && w.is_finite()).ok_or(format!("stroke-width={value:?}"))?,
                "stroke-linecap" => {
                    s.cap = match value.trim() {
                        "round" => Cap::Round,
                        "butt" => Cap::Butt,
                        v => return Err(format!("stroke-linecap {v:?}: round or butt")),
                    }
                }
                "stroke-linejoin" => {
                    if value.trim() != "round" {
                        return Err(format!("stroke-linejoin {:?}: icons join round", value.trim()));
                    }
                }
                "fill-rule" => {
                    s.rule = match value.trim() {
                        "nonzero" => FillRule::NonZero,
                        "evenodd" => FillRule::EvenOdd,
                        v => return Err(format!("fill-rule {v:?}")),
                    }
                }
                "opacity" => s.opacity *= value.trim().parse::<f64>().ok().filter(|o| (0.0..=1.0).contains(o)).ok_or(format!("opacity={value:?}"))?,
                "transform" => s.transform = then(&transform(value)?, &parent.transform),
                _ => {}
            }
            Ok(())
        })();
        if let Err(m) = r {
            problems.push(Problem { line: *line, message: m });
        }
    }
    s
}

fn walk(e: &xml::Element, parent: &Style, kind: Kind, shapes: &mut Vec<Shape>, problems: &mut Vec<Problem>) {
    for c in &e.children {
        let is_shape = SHAPES.contains(&c.name.as_str());
        if !is_shape && c.name != "g" {
            problems.push(Problem { line: c.line, message: format!("<{}> is not part of an icon (docs/icons.md 1)", c.name) });
            continue;
        }
        for (a, _, line) in &c.attrs {
            if !STYLE_ATTRS.contains(&a.as_str()) && !geometry_attrs(&c.name).contains(&a.as_str()) {
                problems.push(Problem { line: *line, message: format!("the attribute {a} is not part of an icon") });
            }
        }
        let style = element_style(c, parent, kind, problems);
        if c.name == "g" {
            walk(c, &style, kind, shapes, problems);
        } else {
            if !c.children.is_empty() {
                problems.push(Problem { line: c.line, message: format!("<{}> has elements inside it", c.name) });
            }
            match outline(c) {
                Ok(subs) => shapes.push(Shape { subs, style }),
                Err(m) => problems.push(Problem { line: c.line, message: m }),
            }
        }
    }
}

/// Reads and checks an icon file: the icon, or every problem with its line.
pub fn read(text: &str, kind: Kind) -> Result<Icon, Vec<Problem>> {
    let root = xml::parse(text).map_err(|p| vec![p])?;
    let mut problems = Vec::new();
    if root.name != "svg" {
        return Err(vec![Problem { line: root.line, message: "the root element must be <svg>".into() }]);
    }
    for (a, v, line) in &root.attrs {
        match a.as_str() {
            "xmlns" if v == "http://www.w3.org/2000/svg" => {}
            "viewBox" | "width" | "height" => {}
            _ if STYLE_ATTRS.contains(&a.as_str()) => {}
            _ => problems.push(Problem { line: *line, message: format!("the attribute {a} of <svg> is not part of an icon") }),
        }
    }
    let view = match root.attr("viewBox").and_then(numbers) {
        Some(v) if v.len() == 4 && v[2] > 0.0 && v[3] > 0.0 => [v[0], v[1], v[2], v[3]],
        _ => {
            problems.push(Problem { line: root.line, message: "<svg> needs viewBox=\"0 0 24 24\" (or 16)".into() });
            [0.0, 0.0, 24.0, 24.0]
        }
    };
    let mut shapes = Vec::new();
    let mut base = Style::default();
    // the presentation attributes are allowed on <svg> too, and pass down
    let svg_style = xml::Element { name: "svg".into(), attrs: root.attrs.iter().filter(|(a, _, _)| STYLE_ATTRS.contains(&a.as_str())).cloned().collect(), children: vec![], line: root.line };
    base = element_style(&svg_style, &base, kind, &mut problems);
    walk(&root, &base, kind, &mut shapes, &mut problems);
    if problems.is_empty() {
        Ok(Icon { view, shapes })
    } else {
        problems.sort_by_key(|p| p.line);
        Err(problems)
    }
}

#[cfg(test)]
mod tests;
