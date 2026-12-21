//! Phai's icons (docs/icons.md, docs/blueprint.md 2.7): a subset of SVG Tiny 1.2 read and checked
//! with the line of every problem ([`read`]), then drawn to pixels ([`draw`]) and written as PNG
//! (by phai-image's `png::encode`). The same file is what a browser shows on the admin pages.

pub mod cursor;
pub mod draw;
pub mod ico;
pub mod path;
pub mod png;
pub mod xml;

pub use xml::Problem;

/// A colour: the text's own (`currentColor`), none, (the mark and logos) a fixed one, or (logos
/// only) a linear gradient, by its place in [`Icon::gradients`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    None,
    Current,
    Rgb(u8, u8, u8),
    Gradient(u16),
}

/// A `<linearGradient>` (logos only): from `from` to `to`, in the shape's bounding box (0 to 1,
/// SVG's `objectBoundingBox`, the default) or in its own units (`userSpaceOnUse`); its stops'
/// offsets (0 to 1, rising) and colours (R G B A, 0 to 1). Beyond the ends the end colours go on
/// (`spreadMethod="pad"`).
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub from: (f64, f64),
    pub to: (f64, f64),
    pub user_space: bool,
    pub stops: Vec<(f64, [f32; 4])>,
}

impl Gradient {
    /// The colour at `t` along the gradient (0 at `from`, 1 at `to`).
    pub fn at(&self, t: f64) -> [f32; 4] {
        let t = t.clamp(0.0, 1.0);
        let Some(first) = self.stops.first() else { return [0.0; 4] };
        if t <= first.0 {
            return first.1;
        }
        for w in self.stops.windows(2) {
            let ((a, ca), (b, cb)) = (w[0], w[1]);
            if t <= b {
                let k = if b > a { ((t - a) / (b - a)) as f32 } else { 1.0 };
                return [0, 1, 2, 3].map(|i| ca[i] + (cb[i] - ca[i]) * k);
            }
        }
        self.stops.last().map(|s| s.1).unwrap_or([0.0; 4])
    }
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
    /// `fill-opacity`, `stroke-opacity` (logos only): the fill's and the stroke's own.
    pub fill_opacity: f64,
    pub stroke_opacity: f64,
    pub transform: Matrix,
    /// (logos only) the blur layer the shape is drawn in: 0 for none, else 1 + its place in
    /// [`Icon::blurs`]. The shapes of one layer are drawn together apart, blurred, then laid over
    /// what is drawn already, as SVG's `filter` on a group does.
    pub layer: u16,
}

impl Default for Style {
    fn default() -> Style {
        Style { fill: Paint::Current, stroke: Paint::None, width: 1.0, cap: Cap::Butt, rule: FillRule::NonZero, opacity: 1.0, fill_opacity: 1.0, stroke_opacity: 1.0, transform: IDENTITY, layer: 0 }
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
    /// The linear gradients the shapes paint with (logos only).
    pub gradients: Vec<Gradient>,
    /// The blurs of the layers (logos only): each a Gaussian's standard deviation in the
    /// viewBox's units (`<filter><feGaussianBlur stdDeviation/></filter>`, through the transform
    /// of the element that names it).
    pub blurs: Vec<f64>,
}

/// What a file may use (docs/icons.md 1 and 4): an icon one colour (`currentColor`), the mark
/// fixed colours too, a program's logo also linear gradients, `defs` and `use`,
/// `fill-opacity`/`stroke-opacity`, and a soft shadow: `filter` naming a `<filter>` of one
/// `<feGaussianBlur>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Icon,
    Mark,
    Logo,
}

/// The attributes a logo may use besides an icon's. `data-keep` draws nothing: it marks a part whose colour
/// means something, kept when a theme draws icons as one colour of lines (phai-surface's `line_svg`).
const LOGO_ATTRS: [&str; 5] = ["fill-opacity", "stroke-opacity", "id", "filter", "data-keep"];

/// What a logo's `defs` give: gradients by id (their place in the icon's list) and the elements
/// `use` may draw again, by id.
#[derive(Default)]
struct Defs<'a> {
    gradients: std::collections::HashMap<String, u16>,
    list: Vec<Gradient>,
    elements: std::collections::HashMap<String, &'a xml::Element>,
    /// `<filter>`s by id: their blur (stdDeviation, in the units of the element that names it).
    filters: std::collections::HashMap<String, f64>,
}

/// A `<filter>`: one `<feGaussianBlur stdDeviation="s"/>` (the soft shadow a logo has). Its region
/// (`x`, `y`, `width`, `height`) is taken as wide as the blur reaches: nothing is cut.
fn filter(e: &xml::Element) -> Result<f64, String> {
    for (a, _, _) in &e.attrs {
        if !["id", "x", "y", "width", "height"].contains(&a.as_str()) {
            return Err(format!("the attribute {a} of a filter is not part of a logo"));
        }
    }
    match e.children.as_slice() {
        [b] if b.name == "feGaussianBlur" => {
            for (a, _, _) in &b.attrs {
                if a != "stdDeviation" {
                    return Err(format!("the attribute {a} of feGaussianBlur is not part of a logo"));
                }
            }
            // one number, or two the same (a blur as wide as it is tall)
            let v = b.attr("stdDeviation").unwrap_or("0");
            match numbers(v) {
                Some(n) if (1..=2).contains(&n.len()) && n[0] >= 0.0 && n.iter().all(|x| *x == n[0]) => Ok(n[0]),
                _ => Err(format!("feGaussianBlur stdDeviation={v:?}: one number, 0 or more")),
            }
        }
        _ => Err("a filter of a logo is one feGaussianBlur".into()),
    }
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

/// `#rrggbb` as its three values.
fn hex(h: &str) -> Option<(u8, u8, u8)> {
    if h.len() == 7 && h.starts_with('#') && h[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        let x = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
        Some((x(1), x(3), x(5)))
    } else {
        None
    }
}

fn paint(v: &str, kind: Kind, defs: &Defs) -> Result<Paint, String> {
    match v.trim() {
        "none" => Ok(Paint::None),
        "currentColor" => Ok(Paint::Current),
        h if kind != Kind::Icon && hex(h).is_some() => {
            let (r, g, b) = hex(h).unwrap_or((0, 0, 0));
            Ok(Paint::Rgb(r, g, b))
        }
        u if kind == Kind::Logo && u.starts_with("url(#") && u.ends_with(')') => {
            let id = &u[5..u.len() - 1];
            defs.gradients.get(id).map(|i| Paint::Gradient(*i)).ok_or(format!("no linearGradient with id {id:?}"))
        }
        other => Err(format!("the colour {other:?}: an icon uses only currentColor and none")),
    }
}

/// A number, or a percentage as a fraction (`50%` is 0.5).
fn number_or_percent(v: &str) -> Option<f64> {
    let v = v.trim();
    match v.strip_suffix('%') {
        Some(p) => p.trim().parse::<f64>().ok().map(|p| p / 100.0),
        None => v.parse::<f64>().ok(),
    }
    .filter(|x| x.is_finite())
}

/// A `<linearGradient>` and its `<stop>`s.
fn gradient(e: &xml::Element) -> Result<Gradient, String> {
    let user_space = match e.attr("gradientUnits").map(str::trim) {
        None | Some("objectBoundingBox") => false,
        Some("userSpaceOnUse") => true,
        Some(u) => return Err(format!("gradientUnits {u:?}")),
    };
    let coord = |k: &str, default: f64| -> Result<f64, String> {
        match e.attr(k) {
            None => Ok(default),
            Some(v) => number_or_percent(v).ok_or(format!("{k}={v:?}")),
        }
    };
    let mut stops: Vec<(f64, [f32; 4])> = Vec::new();
    for s in &e.children {
        if s.name != "stop" {
            return Err(format!("<{}> inside a linearGradient", s.name));
        }
        let offset = s.attr("offset").and_then(number_or_percent).unwrap_or(0.0).clamp(0.0, 1.0);
        // offsets never go back (SVG: a smaller one is taken as the one before)
        let offset = stops.last().map_or(offset, |l| offset.max(l.0));
        let (r, g, b) = match s.attr("stop-color") {
            None => (0, 0, 0),
            Some(c) => hex(c.trim()).ok_or(format!("stop-color {c:?}: #rrggbb"))?,
        };
        let a = match s.attr("stop-opacity") {
            None => 1.0,
            Some(o) => o.trim().parse::<f64>().ok().filter(|o| (0.0..=1.0).contains(o)).ok_or(format!("stop-opacity={o:?}"))?,
        };
        stops.push((offset, [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32]));
    }
    Ok(Gradient { from: (coord("x1", 0.0)?, coord("y1", 0.0)?), to: (coord("x2", 1.0)?, coord("y2", 0.0)?), user_space, stops })
}

/// A logo's gradients and the elements `use` may draw, from anywhere in the file.
fn collect_defs<'a>(e: &'a xml::Element, defs: &mut Defs<'a>, problems: &mut Vec<Problem>) {
    for c in &e.children {
        if c.name == "linearGradient" {
            match (c.attr("id"), gradient(c)) {
                (Some(id), Ok(g)) => {
                    defs.gradients.insert(id.to_string(), defs.list.len() as u16);
                    defs.list.push(g);
                }
                (None, _) => problems.push(Problem { line: c.line, message: "a linearGradient without an id".into() }),
                (_, Err(m)) => problems.push(Problem { line: c.line, message: m }),
            }
            continue;
        }
        if c.name == "filter" {
            match (c.attr("id"), filter(c)) {
                (Some(id), Ok(s)) => {
                    defs.filters.insert(id.to_string(), s);
                }
                (None, _) => problems.push(Problem { line: c.line, message: "a filter without an id".into() }),
                (_, Err(m)) => problems.push(Problem { line: c.line, message: m }),
            }
            continue;
        }
        if let Some(id) = c.attr("id") {
            defs.elements.insert(id.to_string(), c);
        }
        collect_defs(c, defs, problems);
    }
}

/// `translate(...)`, `scale(...)`, `rotate(a [cx cy])`, `skewX(a)`, `skewY(a)`, `matrix(...)`, one after
/// another, as SVG Tiny 1.2 has them (a logo's leaning letters, as PHS's, are a skewX).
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
            ("skewX", [a]) if a.abs() < 90.0 => [1.0, 0.0, a.to_radians().tan(), 1.0, 0.0, 0.0],
            ("skewY", [a]) if a.abs() < 90.0 => [1.0, a.to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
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

fn element_style(e: &xml::Element, parent: &Style, kind: Kind, defs: &Defs, problems: &mut Vec<Problem>) -> Style {
    let mut s = *parent;
    s.opacity = parent.opacity; // group opacity is passed down and multiplied
    for (name, value, line) in &e.attrs {
        let r: Result<(), String> = (|| {
            match name.as_str() {
                "fill" => s.fill = paint(value, kind, defs)?,
                "stroke" => s.stroke = paint(value, kind, defs)?,
                "fill-opacity" | "stroke-opacity" if kind == Kind::Logo => {
                    let o = value.trim().parse::<f64>().ok().filter(|o| (0.0..=1.0).contains(o)).ok_or(format!("{name}={value:?}"))?;
                    if name == "fill-opacity" {
                        s.fill_opacity = o;
                    } else {
                        s.stroke_opacity = o;
                    }
                }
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

fn walk(e: &xml::Element, parent: &Style, kind: Kind, defs: &Defs, depth: usize, out: &mut Out, problems: &mut Vec<Problem>) {
    for c in &e.children {
        one(c, parent, kind, defs, depth, out, problems);
    }
}

/// What reading gives: the shapes, and the blurs of their layers.
#[derive(Default)]
struct Out {
    shapes: Vec<Shape>,
    blurs: Vec<f64>,
}

/// One element drawn: a shape, a group, or (logos) what a `use` points at.
fn one(c: &xml::Element, parent: &Style, kind: Kind, defs: &Defs, depth: usize, out: &mut Out, problems: &mut Vec<Problem>) {
    let logo = kind == Kind::Logo;
    // a logo's defs are drawn only where a use points at them
    if logo && (c.name == "defs" || c.name == "linearGradient" || c.name == "filter") {
        return;
    }
    let is_shape = SHAPES.contains(&c.name.as_str());
    if !is_shape && c.name != "g" && !(logo && c.name == "use") {
        problems.push(Problem { line: c.line, message: format!("<{}> is not part of an icon (docs/icons.md 1)", c.name) });
        return;
    }
    for (a, _, line) in &c.attrs {
        let use_attr = c.name == "use" && ["href", "xlink:href", "x", "y"].contains(&a.as_str());
        if !STYLE_ATTRS.contains(&a.as_str()) && !geometry_attrs(&c.name).contains(&a.as_str()) && !(logo && (LOGO_ATTRS.contains(&a.as_str()) || use_attr)) {
            problems.push(Problem { line: *line, message: format!("the attribute {a} is not part of an icon") });
        }
    }
    let mut style = element_style(c, parent, kind, defs, problems);
    if let (true, Some(f)) = (logo, c.attr("filter")) {
        let f = f.trim();
        match f.strip_prefix("url(#").and_then(|r| r.strip_suffix(')')).and_then(|id| defs.filters.get(id)) {
            None => return problems.push(Problem { line: c.line, message: format!("filter {f:?}: no filter with that id") }),
            // a blur inside a blur would be blurred once only: refused, so the picture is never other than it says
            Some(_) if parent.layer != 0 => return problems.push(Problem { line: c.line, message: "a filter inside a filter is not part of a logo".into() }),
            Some(s) => {
                let m = style.transform;
                out.blurs.push(s * (m[0] * m[3] - m[1] * m[2]).abs().sqrt());
                style.layer = out.blurs.len() as u16;
            }
        }
    }
    match c.name.as_str() {
        "g" => walk(c, &style, kind, defs, depth, out, problems),
        "use" => {
            // what it points at, drawn again where x and y move it (after its own transform)
            let id = c.attr("href").or(c.attr("xlink:href")).unwrap_or("").trim();
            let Some(target) = id.strip_prefix('#').and_then(|id| defs.elements.get(id)) else {
                return problems.push(Problem { line: c.line, message: format!("use: no element {id:?}") });
            };
            if depth > 8 {
                return problems.push(Problem { line: c.line, message: "use: too deep (a use inside itself?)".into() });
            }
            let at = |k: &str| c.attr(k).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
            style.transform = then(&[1.0, 0.0, 0.0, 1.0, at("x"), at("y")], &style.transform);
            one(target, &style, kind, defs, depth + 1, out, problems);
        }
        _ => {
            if !c.children.is_empty() {
                problems.push(Problem { line: c.line, message: format!("<{}> has elements inside it", c.name) });
            }
            match outline(c) {
                Ok(subs) => out.shapes.push(Shape { subs, style }),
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
    let mut out = Out::default();
    let mut defs = Defs::default();
    if kind == Kind::Logo {
        collect_defs(&root, &mut defs, &mut problems);
    }
    let mut base = Style::default();
    // the presentation attributes are allowed on <svg> too, and pass down
    let svg_style = xml::Element { name: "svg".into(), attrs: root.attrs.iter().filter(|(a, _, _)| STYLE_ATTRS.contains(&a.as_str())).cloned().collect(), children: vec![], line: root.line };
    base = element_style(&svg_style, &base, kind, &defs, &mut problems);
    walk(&root, &base, kind, &defs, 0, &mut out, &mut problems);
    if problems.is_empty() {
        Ok(Icon { view, shapes: out.shapes, gradients: defs.list, blurs: out.blurs })
    } else {
        problems.sort_by_key(|p| p.line);
        Err(problems)
    }
}

#[cfg(test)]
mod tests;
