//! phai-theme: Phai's themes written as CSS, read the same way by every Phai form - phai-ui's
//! Windows controls, and phai-surface's forms for Phai OS - so a control's properties and methods
//! are the same everywhere and its look is the project's sheet (the owner, 2026-12-06: "css ต่างกัน
//! แต่ properties และ method ไม่ต่างกัน"). Moved out of phai-ui's `theme` module as it was, which
//! still gives all of it (`phai_ui::theme`). No dependencies, no Windows: it builds for Phai OS.
//!
//! Themes written as CSS: a small, strict part of it, enough to say what every control looks like
//! in every state. The way Qt (QSS) and GTK theme native widgets - the controls stay Win32, the
//! sheet only says their colours, borders and corners.
//!
//! ```css
//! :root { --accent: #12855f; }
//! button { background: #fff; border-color: #d4d4d4; border-radius: 4px; }
//! button:hover { background: #e7f3ef; border-color: var(--accent); }
//! button.primary { background: var(--accent); color: #fff; }
//! #save { font-weight: 600; }
//! ```
//!
//! **Selectors**: a control kind (`button`, `checkbox`, `window`...) or `*`, then any `.class`,
//! one `#id`, and states `:hover :pressed :focus :disabled :selected :checked`; several joined by
//! commas. No descendants, no `>` - a Win32 window is flat, and a rule that depends on where a
//! control sits is a rule nobody can predict. **Values**: `#rgb`, `#rrggbb`, `#rrggbbaa`,
//! `rgb(r, g, b)`, `transparent`, `white`, `black`, numbers with or without `px`/`pt`, and
//! `var(--name)` / `var(--name, fallback)` from `:root`. The later and more specific rule wins,
//! as in a browser. Anything the sheet cannot be read as is an error with its line, never a
//! silently ignored rule: a theme that half-applies looks like a bug in the control.

pub mod backdrop;
pub mod look;
pub mod pack;
pub mod standard;
mod tokens;
pub use backdrop::Grove;
pub use pack::flatten;
pub use tokens::{expand_intents, step, BRAND_STEPS};

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    /// A GDI `COLORREF` (0x00bbggrr).
    pub fn colorref(self) -> u32 {
        self.r as u32 | (self.g as u32) << 8 | (self.b as u32) << 16
    }

    /// Perceived lightness, 0-255: tells a dark theme from a light one.
    pub fn luma(self) -> u8 {
        ((self.r as u32 * 299 + self.g as u32 * 587 + self.b as u32 * 114) / 1000) as u8
    }

    /// As CSS writes it: `#rrggbb`.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn is_dark(self) -> bool {
        self.luma() < 128
    }
}

/// What a control is doing right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub hover: bool,
    pub pressed: bool,
    pub focus: bool,
    pub disabled: bool,
    pub selected: bool,
    pub checked: bool,
}

impl State {
    fn has(&self, s: Pseudo) -> bool {
        match s {
            Pseudo::Hover => self.hover,
            Pseudo::Pressed => self.pressed,
            Pseudo::Focus => self.focus,
            Pseudo::Disabled => self.disabled,
            Pseudo::Selected => self.selected,
            Pseudo::Checked => self.checked,
        }
    }
}

/// How one control looks in one state - what the matching rules add up to. `None` is "the sheet
/// says nothing"; [`Style::or`] fills it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub background: Option<Color>,
    pub color: Option<Color>,
    pub border_color: Option<Color>,
    /// Design pixels at 96 DPI.
    pub border_width: Option<i32>,
    pub border_radius: Option<i32>,
    /// Room inside its edge, design pixels - one for every side (`padding: 16px`; of a longer
    /// `padding`, its first).
    pub padding: Option<i32>,
    pub font_weight: Option<i32>,
    /// Points.
    pub font_size: Option<i32>,
    /// The typeface - `font-family: Consolas` - its first name.
    pub font_family: Option<String>,
    /// The tick of a checkbox, the dot of a radio, a selected tab's line.
    pub accent_color: Option<Color>,
    /// Toolbar glyphs.
    pub icon_color: Option<Color>,
    /// CSS `transition`: colours change over this many milliseconds, along this curve.
    pub transition: Option<(i32, Easing)>,
    /// `background-image: linear-gradient(...)` (or `background:` one): `background` is then its
    /// first colour, for what Windows draws itself.
    pub gradient: Option<Gradient>,
    /// `box-shadow`; `Some(None)` is `box-shadow: none`, over a shadow a rule below gave.
    pub shadow: Option<Option<Shadow>>,
    /// CSS `animation`: the colours moved through a `@keyframes`' (or a built-in one's) frames.
    pub animation: Option<Animation>,
    /// `background-image: grove(...)`: a backdrop drawn by code (a window's), `background` then
    /// its sky's colour for what is drawn before it ([`backdrop`]).
    pub backdrop: Option<Grove>,
    /// `backdrop-filter: blur(12px)`: frosted glass - what is behind the control blurred this many
    /// design pixels, its (see-through) `background` over it. 0: clear.
    pub blur: Option<i32>,
    /// `backdrop-filter`'s `brightness()` and `saturate()` (1 each: as it is): what is behind made
    /// brighter and its colours deeper - with a sheen of `background-image`, mirror glass.
    pub tone: Option<(f32, f32)>,
}

/// CSS's `animation: name 1s ease-in-out infinite alternate`: a `@keyframes` (or `blink`,
/// `pulse`, `fade-in`, built in) run over `ms`, `count` times (`None`: for ever), every other
/// time backwards when `alternate`, after `delay` ms. A Windows control cannot turn or fade, so
/// only colours move - `fade-in` comes out of the window's background.
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub ms: i32,
    pub easing: Easing,
    pub count: Option<u32>,
    pub alternate: bool,
    pub delay: i32,
}

impl Animation {
    /// Read from what follows `animation:`; `None` when it names no animation or no time.
    pub fn parse(text: &str) -> Option<Animation> {
        let mut a = Animation { name: String::new(), ms: -1, easing: Easing::Ease, count: Some(1), alternate: false, delay: 0 };
        let time = |w: &str| w.strip_suffix("ms").and_then(|n| n.parse::<f32>().ok()).or_else(|| w.strip_suffix('s').and_then(|n| n.parse::<f32>().ok()).map(|n| n * 1000.0));
        for w in text.split_whitespace() {
            if let Some(ms) = time(w) {
                if a.ms < 0 {
                    a.ms = ms as i32;
                } else {
                    a.delay = ms as i32;
                }
            } else if let Some(e) = Easing::parse(w) {
                a.easing = e;
            } else if w == "infinite" {
                a.count = None;
            } else if let Ok(n) = w.parse::<u32>() {
                a.count = Some(n.max(1));
            } else if w == "alternate" {
                a.alternate = true;
            } else if matches!(w, "normal" | "forwards" | "backwards" | "both" | "none" | "running") {
            } else if w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && a.name.is_empty() {
                a.name = w.to_string();
            } else {
                return None;
            }
        }
        (!a.name.is_empty() && a.ms > 0).then_some(a)
    }

    /// Where it is `elapsed` ms after it started: how far through the frames (0 to 1, eased), and
    /// whether it is still going.
    pub fn at(&self, elapsed: u128) -> (f32, bool) {
        let elapsed = elapsed as i64 - self.delay as i64;
        if elapsed < 0 {
            return (0.0, true);
        }
        let d = self.ms.max(1) as i64;
        let round = elapsed / d;
        if self.count.is_some_and(|n| round >= n as i64) {
            return (1.0, false);
        }
        let mut p = (elapsed % d) as f32 / d as f32;
        if self.alternate && round % 2 == 1 {
            p = 1.0 - p;
        }
        (self.easing.at(p), true)
    }
}

/// The style part way through `frames` (each at its place, 0 to 1, in order).
pub fn frames_at(frames: &[(f32, Style)], t: f32) -> Style {
    let Some(first) = frames.first() else { return Style::default() };
    if t <= first.0 {
        return first.1.clone();
    }
    for w in frames.windows(2) {
        if t <= w[1].0 {
            let span = (w[1].0 - w[0].0).max(1e-6);
            return w[0].1.mix(&w[1].1, (t - w[0].0) / span);
        }
    }
    frames[frames.len() - 1].1.clone()
}

/// CSS's `linear-gradient(angle, colour [stop%], ...)`: `angle` in degrees as CSS has them - 0 up,
/// 90 right, 180 (the default) down.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub angle: f32,
    pub stops: Vec<(Color, f32)>,
}

impl Gradient {
    /// The colour at `t`, 0 to 1 along it.
    pub fn at(&self, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let s = &self.stops;
        if t <= s[0].1 {
            return s[0].0;
        }
        for w in s.windows(2) {
            if t <= w[1].1 {
                let span = (w[1].1 - w[0].1).max(1e-6);
                return w[0].0.mix(w[1].0, (t - w[0].1) / span);
            }
        }
        s[s.len() - 1].0
    }

    /// Laid over `px` (`w` x `h`, four bytes a pixel; `bgra`: Windows' order) as CSS draws it on a
    /// box that size, each stop's alpha kept: a sheen of see-through white over frosted glass.
    pub fn over(&self, px: &mut [u8], w: usize, h: usize, bgra: bool) {
        if w == 0 || h == 0 || px.len() < w * h * 4 || self.stops.is_empty() {
            return;
        }
        // the line through the box's middle, 0 degrees up, clockwise; its length as CSS has it
        let a = self.angle.to_radians();
        let (dx, dy) = (a.sin(), -a.cos());
        let len = (w as f32 * dx.abs() + h as f32 * dy.abs()).max(1.0);
        let order = if bgra { [2, 1, 0] } else { [0, 1, 2] };
        for y in 0..h {
            for x in 0..w {
                let (px_, py_) = (x as f32 + 0.5 - w as f32 / 2.0, y as f32 + 0.5 - h as f32 / 2.0);
                let c = self.at((px_ * dx + py_ * dy) / len + 0.5);
                let al = c.a as f32 / 255.0;
                if al <= 0.0 {
                    continue;
                }
                let i = (y * w + x) * 4;
                for (k, v) in order.iter().zip([c.r, c.g, c.b]) {
                    px[i + k] = (px[i + k] as f32 * (1.0 - al) + v as f32 * al).round() as u8;
                }
            }
        }
    }

    /// As CSS writes it.
    pub fn css(&self) -> String {
        let stops: Vec<String> = self.stops.iter().map(|(c, p)| format!("{} {}%", color_css(*c), (p * 100.0).round())).collect();
        format!("linear-gradient({}deg, {})", self.angle.round(), stops.join(", "))
    }
}

/// CSS's `box-shadow: x y blur spread colour` - design pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: i32,
    pub y: i32,
    pub blur: i32,
    pub spread: i32,
    pub color: Color,
}

impl Shadow {
    pub fn css(&self) -> String {
        format!("{}px {}px {}px {}px {}", self.x, self.y, self.blur, self.spread, color_css(self.color))
    }
}

/// A colour as CSS writes it: `#rrggbb`, or `rgba(...)` when it shows through.
pub fn color_css(c: Color) -> String {
    if c.a == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    } else {
        format!("rgba({}, {}, {}, {:.2})", c.r, c.g, c.b, c.a as f32 / 255.0)
    }
}

/// How a transition moves from the old colour to the new - CSS's timing functions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Easing {
    #[default]
    Ease,
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl Easing {
    pub fn parse(s: &str) -> Option<Easing> {
        Some(match s {
            "ease" => Easing::Ease,
            "linear" => Easing::Linear,
            "ease-in" => Easing::EaseIn,
            "ease-out" => Easing::EaseOut,
            "ease-in-out" => Easing::EaseInOut,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Easing::Ease => "ease",
            Easing::Linear => "linear",
            Easing::EaseIn => "ease-in",
            Easing::EaseOut => "ease-out",
            Easing::EaseInOut => "ease-in-out",
        }
    }

    /// How far along at time `t` (0 to 1).
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t * t,
            Easing::EaseOut => 1.0 - (1.0 - t).powi(3),
            Easing::EaseInOut | Easing::Ease => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
        }
    }
}

impl Color {
    /// Part way from `self` to `to`.
    pub fn mix(self, to: Color, t: f32) -> Color {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8;
        Color { r: m(self.r, to.r), g: m(self.g, to.g), b: m(self.b, to.b), a: m(self.a, to.a) }
    }
}

impl Style {
    /// The colours part way from `self` to `to`; the rest `to`'s.
    pub fn mix(&self, to: &Style, t: f32) -> Style {
        let c = |a: Option<Color>, b: Option<Color>| match (a, b) {
            (Some(a), Some(b)) => Some(a.mix(b, t)),
            (_, b) => b,
        };
        Style { background: c(self.background, to.background), color: c(self.color, to.color), border_color: c(self.border_color, to.border_color), accent_color: c(self.accent_color, to.accent_color), icon_color: c(self.icon_color, to.icon_color), ..to.clone() }
    }
}

impl Style {
    pub fn background_or(&self, c: Color) -> Color {
        self.background.unwrap_or(c)
    }
    pub fn color_or(&self, c: Color) -> Color {
        self.color.unwrap_or(c)
    }
    pub fn border_or(&self, c: Color) -> Color {
        self.border_color.unwrap_or(c)
    }
    pub fn accent_or(&self, c: Color) -> Color {
        self.accent_color.unwrap_or(c)
    }

    /// This style with what `top` says laid over it - a control's own properties over the theme.
    pub fn under(mut self, top: &Style) -> Style {
        macro_rules! over {
            ($($f:ident),*) => { $( if top.$f.is_some() { self.$f = top.$f.clone(); } )* };
        }
        // A colour of its own over a gradient below: the colour, as CSS's `background` shorthand.
        if top.background.is_some() && top.gradient.is_none() && top.backdrop.is_none() {
            self.gradient = None;
            self.backdrop = None;
        }
        // one picture: a gradient over a grove, or a grove over a gradient
        if top.gradient.is_some() {
            self.backdrop = None;
        }
        if top.backdrop.is_some() {
            self.gradient = None;
        }
        over!(background, color, border_color, border_width, border_radius, padding, font_weight, font_size, font_family, accent_color, icon_color, transition, gradient, shadow, animation, backdrop, blur, tone);
        self
    }

    pub fn is_empty(&self) -> bool {
        *self == Style::default()
    }
}

/// One control's own declarations - `background: #12855f; color: white` - as a style, checked as
/// a sheet's are; the theme's `var(--name)` may be used.
/// A colour as a form may name it: written out (`#fbeeee`, `rgb(...)`, a CSS name) or a theme
/// variable, `var(--grid-alt)` or `var(--grid-alt, #fdf6f6)`, read from the theme in use now - so
/// it follows a switch from light to dark. `None` for empty words or what is not a colour.
pub fn resolve_color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix("var(").and_then(|r| r.strip_suffix(')')) {
        let (name, fallback) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        return current().var_color(name).or_else(|| fallback.and_then(parse_color));
    }
    if s.is_empty() {
        None
    } else {
        parse_color(s)
    }
}

/// Whether `s` names a theme variable as a colour: `var(--name)`, maybe with a fallback.
pub fn is_var_color(s: &str) -> bool {
    let s = s.trim();
    s.starts_with("var(--") && s.ends_with(')')
}

pub fn declarations_style(decls: &str) -> Result<Style, ThemeError> {
    if decls.trim().is_empty() {
        return Ok(Style::default());
    }
    let vars = current().vars.clone();
    let mut css = String::from(":root {");
    for (k, v) in &vars {
        css.push_str(&format!(" {k}: {v};"));
    }
    css.push_str(&format!(" }}\nown {{ {decls} }}"));
    let t = Theme::parse(&css).map_err(|e| ThemeError { line: 0, message: e.message })?;
    Ok(t.style(&Query::kind("own")))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pseudo {
    Hover,
    Pressed,
    Focus,
    Disabled,
    Selected,
    Checked,
}

#[derive(Clone, Debug, PartialEq)]
struct Selector {
    kind: Option<String>,
    classes: Vec<String>,
    id: Option<String>,
    states: Vec<Pseudo>,
}

impl Selector {
    /// (ids, classes and states, kinds) - compared as a tuple, as CSS does.
    fn specificity(&self) -> (u8, u8, u8) {
        (self.id.is_some() as u8, (self.classes.len() + self.states.len()) as u8, self.kind.is_some() as u8)
    }

    fn matches(&self, q: &Query) -> bool {
        self.kind.as_deref().is_none_or(|k| k == q.kind)
            && self.classes.iter().all(|c| q.classes.contains(&c.as_str()))
            && self.id.as_deref().is_none_or(|id| Some(id) == q.id)
            && self.states.iter().all(|s| q.state.has(*s))
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Color(Color),
    Number(i32),
    Transition(i32, Easing),
    Gradient(Gradient),
    Grove(Grove),
    Shadow(Option<Shadow>),
    Animation(Option<Animation>),
    Text(String),
    /// `background-image: none`: no gradient and no backdrop over what a rule above gave
    /// (a primary button's gradient off when it is disabled).
    NoImage,
}

#[derive(Clone, Debug)]
struct Rule {
    selectors: Vec<Selector>,
    decls: Vec<(Prop, Value)>,
    order: usize,
    /// The file it is in (empty: the sheet itself), and each declaration's line.
    source: String,
    lines: Vec<usize>,
}

impl Selector {
    /// As CSS writes it: `button.primary:hover`.
    pub fn text(&self) -> String {
        let mut s = self.kind.clone().unwrap_or_default();
        if let Some(id) = &self.id {
            s.push_str(&format!("#{id}"));
        }
        for c in &self.classes {
            s.push_str(&format!(".{c}"));
        }
        for p in &self.states {
            s.push_str(match p {
                Pseudo::Hover => ":hover",
                Pseudo::Pressed => ":pressed",
                Pseudo::Focus => ":focus",
                Pseudo::Disabled => ":disabled",
                Pseudo::Selected => ":selected",
                Pseudo::Checked => ":checked",
            });
        }
        if s.is_empty() {
            "*".into()
        } else {
            s
        }
    }
}

/// Where one property's value comes from: the rule that won, as CSS writes its selector, its
/// file (empty: the theme itself) and its line.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub property: &'static str,
    pub selector: String,
    pub source: String,
    pub line: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prop {
    Background,
    Color,
    BorderColor,
    BorderWidth,
    BorderRadius,
    FontWeight,
    FontSize,
    FontFamily,
    AccentColor,
    IconColor,
    Transition,
    BackgroundImage,
    BoxShadow,
    Animation,
    Padding,
    BackdropFilter,
}

/// Every property a sheet may set, in the order a theme editor lists them: what this reader takes,
/// no more and no less (a property the reader learns is here, or the test fails; the Theme Editor
/// shows each).
pub const PROPERTIES: &[&str] = &["background", "background-image", "box-shadow", "color", "border-color", "border-width", "border-radius", "font-weight", "font-size", "font-family", "accent-color", "icon-color", "transition", "animation", "padding", "backdrop-filter"];

impl Prop {
    /// Every property, each once (its place in [`PROPERTIES`]): a property added to the reader has
    /// a place here or this does not build.
    #[allow(dead_code)]
    fn place(self) -> usize {
        match self {
            Prop::Background => 0,
            Prop::BackgroundImage => 1,
            Prop::BoxShadow => 2,
            Prop::Color => 3,
            Prop::BorderColor => 4,
            Prop::BorderWidth => 5,
            Prop::BorderRadius => 6,
            Prop::FontWeight => 7,
            Prop::FontSize => 8,
            Prop::FontFamily => 9,
            Prop::AccentColor => 10,
            Prop::IconColor => 11,
            Prop::Transition => 12,
            Prop::Animation => 13,
            Prop::Padding => 14,
            Prop::BackdropFilter => 15,
        }
    }

    fn parse(name: &str) -> Option<Prop> {
        Some(match name {
            "background" | "background-color" => Prop::Background,
            "color" => Prop::Color,
            "border-color" => Prop::BorderColor,
            "border-width" => Prop::BorderWidth,
            "border-radius" => Prop::BorderRadius,
            "font-weight" => Prop::FontWeight,
            "font-size" => Prop::FontSize,
            "font-family" => Prop::FontFamily,
            "accent-color" => Prop::AccentColor,
            "icon-color" => Prop::IconColor,
            "transition" => Prop::Transition,
            "background-image" => Prop::BackgroundImage,
            "box-shadow" => Prop::BoxShadow,
            "animation" => Prop::Animation,
            "padding" => Prop::Padding,
            "backdrop-filter" => Prop::BackdropFilter,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Prop::Background => "background",
            Prop::Color => "color",
            Prop::BorderColor => "border-color",
            Prop::BorderWidth => "border-width",
            Prop::BorderRadius => "border-radius",
            Prop::FontWeight => "font-weight",
            Prop::FontSize => "font-size",
            Prop::FontFamily => "font-family",
            Prop::AccentColor => "accent-color",
            Prop::IconColor => "icon-color",
            Prop::Transition => "transition",
            Prop::BackgroundImage => "background-image",
            Prop::BoxShadow => "box-shadow",
            Prop::Animation => "animation",
            Prop::Padding => "padding",
            Prop::BackdropFilter => "backdrop-filter",
        }
    }

    fn is_color(self) -> bool {
        matches!(self, Prop::Background | Prop::Color | Prop::BorderColor | Prop::AccentColor | Prop::IconColor)
    }
}

/// Which control is asking: its kind, its classes, its id and what it is doing.
#[derive(Clone, Copy, Debug)]
pub struct Query<'a> {
    pub kind: &'a str,
    pub classes: &'a [&'a str],
    pub id: Option<&'a str>,
    pub state: State,
}

impl<'a> Query<'a> {
    pub fn kind(kind: &'a str) -> Query<'a> {
        Query { kind, classes: &[], id: None, state: State::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ThemeError {}

/// A `@keyframes` frame: its place (0 to 1) and what it says.
type Frame = (f32, Vec<(Prop, Value)>);

#[derive(Clone, Debug)]
pub struct Theme {
    rules: Vec<Rule>,
    /// Every variable of the mode in use: what the sheet gave, its mode's over it, what was worked
    /// out from them (the brand's scale, the intents' shades).
    vars: HashMap<String, String>,
    /// `@keyframes name { from { } 50% { } to { } }`: each frame's place (0 to 1) and declarations.
    keyframes: HashMap<String, Vec<Frame>>,
    /// What `:root` gave, and each mode's own (`:root.dark { }`), as written: a mode is chosen by
    /// reading the rules again with its variables ([`Theme::in_mode`]).
    given: HashMap<String, String>,
    modes: BTreeMap<String, HashMap<String, String>>,
    raw: Arc<(Vec<RawRule>, Vec<RawFrames>)>,
    mode: Option<String>,
    /// Its mode chosen by a person ([`Theme::choose_mode`]): kept whatever the computer asks.
    chosen: bool,
    /// The system's variables over the sheet's own and its mode's (a person's look on Phai OS,
    /// [`look`]): [`Theme::with_system`].
    system: Arc<Vec<(String, String)>>,
    /// This sheet read again with the system's variables of a generation ([`Theme::following`]).
    followed: Arc<std::sync::Mutex<Option<(u64, Arc<Theme>)>>>,
}

impl Theme {
    /// Where this sheet steps outside the standard ([`standard`]): a kind, a class or a variable no
    /// theme on the standard has; a background its words have no colour for, or one they are hard to
    /// read on (the opaque ones; see-through ones depend on what is under them). Each with its line.
    pub fn check(&self) -> Vec<standard::Warning> {
        use standard::{Concern, Warning};
        let mut out: Vec<Warning> = Vec::new();
        let mut vars: Vec<&String> = self.vars.keys().chain(self.modes.values().flat_map(|m| m.keys())).filter(|v| *v != "color-scheme" && !standard::is_standard_variable(v)).collect();
        vars.sort();
        vars.dedup();
        out.extend(vars.into_iter().map(|v| Warning { line: 0, concern: Concern::Variable(v.clone()) }));
        out.extend(self.modes.keys().filter(|m| !standard::MODES.contains(&m.as_str())).map(|m| Warning { line: 0, concern: Concern::Mode(m.clone()) }));
        out.extend(self.check_rules());
        // each mode's words on its backgrounds, named with the mode
        for m in self.modes.keys() {
            for w in self.in_mode(m).check_rules() {
                if let Concern::LowContrast(sel, k) = w.concern {
                    out.push(Warning { line: w.line, concern: Concern::LowContrast(format!("{sel} ({m})"), k) });
                }
            }
        }
        out
    }

    /// The cells of the variants table this theme gives buttons no look for: `button.glass`,
    /// `button.danger`... (none for a theme that imports a standard one).
    pub fn gaps(&self) -> Vec<String> {
        let has = |class: &str| self.rules.iter().any(|r| r.selectors.iter().any(|s| matches!(s.kind.as_deref(), None | Some("button")) && s.classes.iter().any(|c| c == class)));
        standard::INTENTS.iter().chain(standard::LOOKS).chain(standard::SIZES).filter(|c| !has(c)).map(|c| format!("button.{c}")).collect()
    }

    /// Whether the theme follows the computer's mode: its `:root` says `color-scheme: light dark`
    /// (two modes or more: `light contrast`, `light dark contrast`). A theme that does not stays in
    /// one mode whatever the computer is set to, as a program written for it was drawn.
    pub fn follows_computer(&self) -> bool {
        self.scheme_modes().len() > 1
    }

    /// The one mode the theme is always in when its `:root` names only that one - `color-scheme:
    /// dark` (or `only dark`), as CSS means it: a pack's dark mode, every time. None: its `:root`.
    pub fn fixed_mode(&self) -> Option<&str> {
        match self.scheme_modes().as_slice() {
            [m] if *m != "light" && self.modes.contains_key(*m) => Some(*m),
            _ => None,
        }
    }

    /// The modes `color-scheme` names (`light`, `dark`, `contrast`), in its order.
    fn scheme_modes(&self) -> Vec<&str> {
        self.given.get("color-scheme").map(|v| v.split_whitespace().filter(|w| matches!(*w, "light" | "dark" | "contrast")).collect()).unwrap_or_default()
    }

    /// The theme as the computer asks for it now ([`set_computer_mode`]): in its mode when it
    /// follows and holds that mode (high contrast without a contrast mode: its dark one), else its
    /// own `:root`.
    pub fn for_computer(&self) -> Theme {
        if !self.follows_computer() || self.chosen {
            return self.clone();
        }
        let want = computer_mode();
        let m = match want.as_deref() {
            Some(m) if self.modes.contains_key(m) => m,
            Some("contrast") if self.modes.contains_key("dark") => "dark",
            _ => "",
        };
        self.in_mode(m)
    }

    /// For a web page: each mode the computer may ask for, as the browser asks it
    /// (`@media (prefers-color-scheme: dark)`, `(prefers-contrast: more)`), every variable that mode
    /// changes. Empty for a theme that does not follow the computer.
    pub fn computer_css(&self) -> String {
        let base = self.in_mode("");
        let mut out = String::new();
        // one mode always (`color-scheme: dark`): the page's :root is that mode's
        if let Some(m) = self.fixed_mode() {
            let t = self.in_mode(m);
            let mut names: Vec<&String> = t.vars.keys().filter(|k| base.vars.get(*k) != t.vars.get(*k)).collect();
            names.sort();
            let body: String = names.iter().map(|k| format!(" {k}: {};", t.vars[*k])).collect();
            return format!(":root {{{body} }}\n");
        }
        if !self.follows_computer() {
            return String::new();
        }
        for (m, media) in [("dark", "(prefers-color-scheme: dark)"), ("contrast", "(prefers-contrast: more)")] {
            if !self.modes.contains_key(m) {
                continue;
            }
            let t = self.in_mode(m);
            let mut names: Vec<&String> = t.vars.keys().filter(|k| base.vars.get(*k) != t.vars.get(*k)).collect();
            names.sort();
            let body: String = names.iter().map(|k| format!(" {k}: {};", t.vars[*k])).collect();
            out += &format!("@media {media} {{ :root {{{body} }} }}\n");
        }
        out
    }

    /// The theme in the mode a person chose (a program's Options, the Theme Editor's Mode): kept
    /// when the computer changes its own. None: its own `:root`, following the computer again
    /// when it says so.
    pub fn choose_mode(&self, mode: Option<&str>) -> Theme {
        let mut t = self.in_mode(mode.unwrap_or(""));
        t.chosen = mode.is_some();
        if !t.chosen {
            return t.for_computer();
        }
        t
    }

    /// The modes this theme holds (`:root.dark { }`...), by name.
    pub fn modes(&self) -> Vec<&str> {
        self.modes.keys().map(String::as_str).collect()
    }

    /// The mode in use, None for the sheet's own `:root`.
    pub fn mode(&self) -> Option<&str> {
        self.mode.as_deref()
    }

    /// The theme in one of its modes: its rules read again with that mode's variables over its own
    /// (a mode it does not hold is its own `:root`). Every mode was read when the sheet was, so this
    /// does not fail.
    pub fn in_mode(&self, mode: &str) -> Theme {
        let mode = self.modes.contains_key(mode).then(|| mode.to_string());
        if mode == self.mode {
            return self.clone();
        }
        Theme::build(self.given.clone(), self.modes.clone(), self.raw.clone(), mode, self.system.clone()).unwrap_or_else(|_| self.clone())
    }

    /// The sheet read again with the system's variables over its own (a person's look on Phai OS:
    /// `--accent`, `--glass`, `--window`... of [`look::Look::vars`]), its mode kept; the variables
    /// of an earlier call are let go, not added to. Values the system's variables cannot be read in
    /// leave the sheet as it was.
    pub fn with_system(&self, vars: &[(String, String)]) -> Theme {
        let system: Arc<Vec<(String, String)>> = Arc::new(vars.to_vec());
        Theme::build(self.given.clone(), self.modes.clone(), self.raw.clone(), self.mode.clone(), system).map(|t| Theme { chosen: self.chosen, ..t }).unwrap_or_else(|_| self.clone())
    }

    /// [`Theme::with_system`] kept with the sheet for `generation` (the system's look changes it):
    /// read again only when the generation is new, so asking at every drawing costs a lock.
    pub fn following(&self, generation: u64, vars: &[(String, String)]) -> Arc<Theme> {
        let mut f = self.followed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((g, t)) = f.as_ref() {
            if *g == generation {
                return t.clone();
            }
        }
        let t = Arc::new(self.with_system(vars));
        *f = Some((generation, t.clone()));
        t
    }

    /// The system's variables it was read with ([`Theme::with_system`]).
    pub fn system(&self) -> &[(String, String)] {
        &self.system
    }

    /// The variables the reader worked out, as CSS a browser reads: `:root { }`, then each mode's
    /// `:root.dark { }` - for what turns a theme into a web page's sheet, since a browser does not
    /// work them out.
    pub fn worked_out_css(&self) -> String {
        let write = |t: &Theme, sel: &str, given: &dyn Fn(&str) -> bool| {
            let mut names: Vec<&String> = t.vars.keys().filter(|k| !given(k)).collect();
            names.sort();
            let body: String = names.iter().map(|k| format!(" {k}: {};", t.vars[*k])).collect();
            format!("{sel} {{{body} }}\n")
        };
        let base = self.in_mode("");
        let mut out = write(&base, ":root", &|k| base.given.contains_key(k));
        for m in self.modes.keys() {
            let t = self.in_mode(m);
            out += &write(&t, &format!(":root.{m}"), &|k| t.given.contains_key(k) || t.modes[m].contains_key(k));
        }
        out
    }

    /// The rules' own concerns: kinds, classes, words on backgrounds.
    fn check_rules(&self) -> Vec<standard::Warning> {
        use standard::{Concern, Warning};
        let mut out: Vec<Warning> = Vec::new();
        for r in &self.rules {
            let line = r.lines.first().copied().unwrap_or(0);
            for sel in &r.selectors {
                let text = sel.text();
                if let Some(k) = sel.kind.as_deref().filter(|k| !standard::KINDS.contains(k)) {
                    out.push(Warning { line, concern: Concern::Kind(k.to_string()) });
                }
                for c in sel.classes.iter().filter(|c| !standard::is_standard_class(sel.kind.as_deref(), c)) {
                    out.push(Warning { line, concern: Concern::Class(text.clone(), c.clone()) });
                }
                // a background given here: are its words given a colour, and can they be read?
                if !r.decls.iter().any(|(p, _)| matches!(p, Prop::Background)) {
                    continue;
                }
                let classes: Vec<&str> = sel.classes.iter().map(String::as_str).collect();
                let mut state = State::default();
                for p in &sel.states {
                    match p {
                        Pseudo::Hover => state.hover = true,
                        Pseudo::Pressed => state.pressed = true,
                        Pseudo::Focus => state.focus = true,
                        Pseudo::Disabled => state.disabled = true,
                        Pseudo::Selected => state.selected = true,
                        Pseudo::Checked => state.checked = true,
                    }
                }
                let q = Query { kind: sel.kind.as_deref().unwrap_or("*"), classes: &classes, id: sel.id.as_deref(), state };
                let st = self.sheet_style(&q);
                let Some(bg) = st.background.filter(|b| b.a == 255) else { continue };
                // what shows no words of its own needs no colour for them (a check box's background is
                // its little box, its words beside it); what cannot be used is meant to be faint
                if matches!(sel.kind.as_deref(), Some("progress" | "slider" | "picture" | "panel" | "checkbox" | "radio" | "canvas")) && sel.classes.iter().all(|c| c != "menubar") {
                    continue;
                }
                if state.disabled {
                    continue;
                }
                match st.color {
                    None => out.push(Warning { line, concern: Concern::NoWords(text.clone()) }),
                    Some(fg) => {
                        let k = standard::contrast(bg, fg);
                        if k < 3.0 {
                            out.push(Warning { line, concern: Concern::LowContrast(text.clone(), (k * 10.0).round() / 10.0) });
                        }
                    }
                }
            }
        }
        out
    }
}

/// Phai's standard theme: light, with its dark and high-contrast modes in the same file.
pub const LIGHT_CSS: &str = include_str!("../themes/light.css");

/// Phai OS's own look: what a form for Phai OS looks like when its project's sheet says nothing
/// else (`phai:os`; phai-surface lays a project's sheet over it). Only what Phai OS draws its own
/// way - glass buttons, its colours - so a theme for every platform imports it over the standard
/// (the gallery's Phai Glass).
pub const PHAI_OS_CSS: &str = include_str!("../themes/phai-os.css");

/// A built-in sheet by the name an `@import` gives it: `phai:light`; `phai:dark` - the same file
/// with its dark mode as its own `:root` (written after the light one, so it wins); `phai:os`;
/// or a pack of the gallery, `phai:ocean` ([`pack::gallery`]).
pub fn builtin(name: &str) -> Option<String> {
    match name {
        "phai:light" => Some(LIGHT_CSS.to_string()),
        "phai:dark" => Some(LIGHT_CSS.replacen("\n:root.dark {", "\n:root {", 1)),
        "phai:os" => Some(PHAI_OS_CSS.to_string()),
        _ => pack::builtin_css(name.strip_prefix("phai:")?).map(str::to_string),
    }
}

impl Theme {
    pub fn light() -> Theme {
        Theme::parse(LIGHT_CSS).expect("the built-in light theme reads")
    }

    pub fn dark() -> Theme {
        Theme::light().in_mode("dark")
    }

    /// Reads a sheet. Every rule, every value and every `var()` is checked here, so a theme that
    /// loads is a theme that applies. `@import "phai:light";` and `"phai:dark"` bring in a
    /// built-in theme to change only part of; a file path needs [`load`].
    pub fn parse(css: &str) -> Result<Theme, ThemeError> {
        Theme::parse_with(css, &|name| Err(format!("{name:?}: only Phai's own sheets (phai:light, phai:dark, the gallery's phai:ocean...) can be imported here")))
    }

    /// As [`Theme::parse`], with `files` reading any `@import` that is not built in.
    pub fn parse_with(css: &str, files: &dyn Fn(&str) -> Result<String, String>) -> Result<Theme, ThemeError> {
        let mut vars = HashMap::new();
        let mut modes = BTreeMap::new();
        let mut raw = Vec::new();
        let mut raw_frames = Vec::new();
        collect(css, "", files, 0, &mut vars, &mut modes, &mut raw, &mut raw_frames)?;
        let raw = Arc::new((raw, raw_frames));
        // every mode read now, so choosing one later cannot fail
        for m in modes.keys() {
            Theme::build(vars.clone(), modes.clone(), raw.clone(), Some(m.clone()), Arc::default()).map_err(|e| ThemeError { line: e.line, message: format!("in :root.{m}: {}", e.message) })?;
        }
        let t = Theme::build(vars, modes, raw, None, Arc::default())?;
        // `color-scheme: dark` alone: always in that mode
        Ok(match t.fixed_mode().map(str::to_string) {
            Some(m) => t.in_mode(&m),
            None => t,
        })
    }

    /// The rules and frames read with the variables of `mode` (None: `:root`'s own).
    fn build(given: HashMap<String, String>, modes: BTreeMap<String, HashMap<String, String>>, raw: Arc<(Vec<RawRule>, Vec<RawFrames>)>, mode: Option<String>, system: Arc<Vec<(String, String)>>) -> Result<Theme, ThemeError> {
        let mut vars = given.clone();
        if let Some(over) = mode.as_ref().and_then(|m| modes.get(m)) {
            vars.extend(over.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        vars.extend(system.iter().map(|(k, v)| (k.clone(), v.clone())));
        tokens::derive(&mut vars);
        // Every value is read now, with every sheet's variables: a `--accent` set after an
        // `@import` recolours what the imported sheet said, as in a browser.
        let mut rules = Vec::new();
        for (selectors, decls, source) in raw.0.iter() {
            let (selectors, source) = (selectors.clone(), source.clone());
            let mut out = Vec::new();
            let mut lines = Vec::new();
            for (name, value, line) in decls.iter().cloned() {
                lines.push(line);
                let err = |message: String| ThemeError { line, message: if source.is_empty() { message } else { format!("{source}: {message}") } };
                let mut prop = Prop::parse(&name).ok_or_else(|| err(format!("unknown property {name}")))?;
                if prop == Prop::Background && (value.trim_start().starts_with("linear-gradient(") || value.trim_start().starts_with("grove(")) {
                    prop = Prop::BackgroundImage;
                }
                let text = resolve_vars(&value, &vars, line, 0).map_err(|e| err(e.message))?;
                let value = parse_value(prop, &text).ok_or_else(|| err(format!("{name}: cannot read {text:?}")))?;
                out.push((prop, value));
            }
            let order = rules.len();
            rules.push(Rule { selectors, decls: out, order, source, lines });
        }
        let mut keyframes = HashMap::new();
        for (name, frames, source) in raw.1.iter() {
            let mut out: Vec<Frame> = Vec::new();
            for (at, decls) in frames {
                let mut d = Vec::new();
                for (pname, value, line) in decls.iter().cloned() {
                    let err = |message: String| ThemeError { line, message: if source.is_empty() { message } else { format!("{source}: {message}") } };
                    let prop = Prop::parse(&pname).filter(|p| p.is_color() || *p == Prop::BorderWidth).ok_or_else(|| err(format!("@keyframes {name}: {pname} cannot move - colours and border-width can")))?;
                    let text = resolve_vars(&value, &vars, line, 0).map_err(|e| err(e.message))?;
                    d.push((prop, parse_value(prop, &text).ok_or_else(|| err(format!("{pname}: cannot read {text:?}")))?));
                }
                for a in at {
                    out.push((*a, d.clone()));
                }
            }
            out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            keyframes.insert(name.clone(), out);
        }
        Ok(Theme { rules, vars, keyframes, given, modes, raw, mode, chosen: false, system, followed: Arc::default() })
    }

    /// A `:root` variable's value, its own `var()`s read - what the theme says `--accent` is.
    pub fn var(&self, name: &str) -> Option<String> {
        let raw = self.vars.get(name)?;
        resolve_vars(raw, &self.vars, 0, 0).ok()
    }

    /// A `:root` variable as a colour - for drawing that is not one control's, like a rule line.
    pub fn var_color(&self, name: &str) -> Option<Color> {
        let raw = self.vars.get(name)?;
        parse_color(&resolve_vars(raw, &self.vars, 0, 0).ok()?)
    }

    /// What the sheet says about this control in this state - the program's own window colours
    /// ([`set_window_colors`]) over the sheet's for the window itself.
    pub fn style(&self, q: &Query) -> Style {
        let s = self.sheet_style(q);
        if q.kind == "window" {
            if let Some(over) = WINDOW_OVER.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
                return s.under(over);
            }
        }
        s
    }

    /// Where each property this control has in this state comes from - for the designer's Style
    /// tab, as a browser's inspector shows it.
    pub fn explain(&self, q: &Query) -> Vec<Origin> {
        // (specificity, order, rule, the selector of it that matched)
        type Hit<'r> = ((u8, u8, u8), usize, &'r Rule, &'r Selector);
        let mut hits: Vec<Hit> = Vec::new();
        for r in &self.rules {
            if let Some(sel) = r.selectors.iter().filter(|s| s.matches(q)).max_by_key(|s| s.specificity()) {
                hits.push((sel.specificity(), r.order, r, sel));
            }
        }
        hits.sort_by_key(|(spec, order, _, _)| (*spec, *order));
        let mut out: Vec<Origin> = Vec::new();
        for (_, _, r, sel) in hits {
            for (k, (p, _)) in r.decls.iter().enumerate() {
                let o = Origin { property: p.name(), selector: sel.text(), source: r.source.clone(), line: r.lines.get(k).copied().unwrap_or(0) };
                match out.iter_mut().find(|x| x.property == o.property) {
                    Some(x) => *x = o,
                    None => out.push(o),
                }
            }
        }
        out
    }

    fn sheet_style(&self, q: &Query) -> Style {
        let mut hits: Vec<((u8, u8, u8), usize, &Rule)> = Vec::new();
        for r in &self.rules {
            if let Some(spec) = r.selectors.iter().filter(|s| s.matches(q)).map(|s| s.specificity()).max() {
                hits.push((spec, r.order, r));
            }
        }
        hits.sort_by_key(|(spec, order, _)| (*spec, *order));
        let mut s = Style::default();
        for (_, _, r) in hits {
            for (p, v) in &r.decls {
                apply(&mut s, *p, v);
            }
        }
        s
    }

    /// The frames of animation `name` for a control that looks as `base` does: the sheet's
    /// `@keyframes`, else a built-in one - `blink` (the words fade into the background and back),
    /// `pulse` (the background toward the accent and back), `fade-in` (out of the window's
    /// background). A frame says only what moves; the rest is `base`'s.
    pub fn frames(&self, name: &str, base: &Style) -> Option<Vec<(f32, Style)>> {
        if let Some(k) = self.keyframes.get(name) {
            let mut out: Vec<(f32, Style)> = k
                .iter()
                .map(|(at, decls)| {
                    let mut s = base.clone();
                    for (p, v) in decls {
                        apply(&mut s, *p, v);
                    }
                    (*at, s)
                })
                .collect();
            if out.first().is_none_or(|f| f.0 > 0.0) {
                out.insert(0, (0.0, base.clone()));
            }
            if out.last().is_none_or(|f| f.0 < 1.0) {
                out.push((1.0, base.clone()));
            }
            return Some(out);
        }
        let window = self.style(&Query::kind("window")).background.unwrap_or(Color::rgb(255, 255, 255));
        let accent = self.var_color("--accent").unwrap_or(Color::rgb(0, 95, 184));
        let bg = base.background.unwrap_or(window);
        match name {
            "blink" => {
                let mut off = base.clone();
                off.color = Some(base.color.unwrap_or(Color::rgb(0, 0, 0)).mix(bg, 0.85));
                off.icon_color = base.icon_color.map(|c| c.mix(bg, 0.85));
                Some(vec![(0.0, base.clone()), (0.5, off), (1.0, base.clone())])
            }
            "pulse" => {
                let mut on = base.clone();
                on.background = Some(bg.mix(accent, 0.35));
                on.border_color = Some(base.border_color.unwrap_or(accent).mix(accent, 0.8));
                Some(vec![(0.0, base.clone()), (0.5, on), (1.0, base.clone())])
            }
            "fade-in" | "fadein" | "fade_in" => {
                let mut from = base.clone();
                for c in [&mut from.background, &mut from.color, &mut from.border_color, &mut from.accent_color, &mut from.icon_color] {
                    if c.is_some() {
                        *c = Some(window);
                    }
                }
                Some(vec![(0.0, from), (1.0, base.clone())])
            }
            _ => None,
        }
    }

    /// The window background, which decides light or dark for everything Windows draws itself.
    pub fn is_dark(&self) -> bool {
        self.style(&Query::kind("window")).background.is_some_and(|c| c.is_dark())
    }
}

/// `backdrop-filter`'s functions: `blur(12px) brightness(1.2) saturate(1.4)` - the blur in pixels
/// (0 when not given), the brightness and saturation when either is (1 the other). None: a function
/// Phai does not draw, or a number out of bounds.
fn backdrop_filter(t: &str) -> Option<(i32, Option<(f32, f32)>)> {
    let (mut blur, mut bright, mut sat) = (0, None, None);
    let mut rest = t.trim();
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = rest.find(')')?;
        let (name, arg) = (rest[..open].trim(), rest[open + 1..close].trim());
        let num = |s: &str| -> Option<f32> {
            match s.strip_suffix('%') {
                Some(p) => p.trim().parse::<f32>().ok().map(|v| v / 100.0),
                None => s.parse::<f32>().ok(),
            }
        };
        match name {
            "blur" => blur = arg.strip_suffix("px").unwrap_or(arg).trim().parse::<i32>().ok().filter(|n| (0..=64).contains(n))?,
            "brightness" => bright = Some(num(arg).filter(|v| (0.0..=3.0).contains(v))?),
            "saturate" => sat = Some(num(arg).filter(|v| (0.0..=4.0).contains(v))?),
            _ => return None,
        }
        rest = rest[close + 1..].trim();
    }
    let tone = (bright.is_some() || sat.is_some()).then(|| (bright.unwrap_or(1.0), sat.unwrap_or(1.0)));
    Some((blur, tone))
}

/// `backdrop-filter`'s brightness `b` and saturation `s` over pixels (four bytes each, any order:
/// the grey they turn about is their own mean of red, green, blue weighted as the eye sees them).
pub fn tone(px: &mut [u8], (b, s): (f32, f32), bgra: bool) {
    let (r, g, bl) = if bgra { (2, 1, 0) } else { (0, 1, 2) };
    for q in px.chunks_exact_mut(4) {
        let (vr, vg, vb) = (q[r] as f32 * b, q[g] as f32 * b, q[bl] as f32 * b);
        let l = 0.2126 * vr + 0.7152 * vg + 0.0722 * vb;
        q[r] = (l + (vr - l) * s).round().clamp(0.0, 255.0) as u8;
        q[g] = (l + (vg - l) * s).round().clamp(0.0, 255.0) as u8;
        q[bl] = (l + (vb - l) * s).round().clamp(0.0, 255.0) as u8;
    }
}

/// What one declaration does to a style.
fn apply(s: &mut Style, p: Prop, v: &Value) {
    match (p, v) {
        (Prop::Background, Value::Color(c)) => {
            s.background = Some(*c);
            s.gradient = None;
            s.backdrop = None;
        }
        (Prop::BackgroundImage, Value::Gradient(g)) => {
            s.background = Some(g.stops[0].0);
            s.gradient = Some(g.clone());
            s.backdrop = None;
        }
        (Prop::BackgroundImage, Value::NoImage) => {
            s.gradient = None;
            s.backdrop = None;
        }
        (Prop::BackgroundImage, Value::Grove(g)) => {
            s.background = Some(g.base());
            s.gradient = None;
            s.backdrop = Some(*g);
        }
        (Prop::BoxShadow, Value::Shadow(sh)) => s.shadow = Some(*sh),
        (Prop::Color, Value::Color(c)) => s.color = Some(*c),
        (Prop::BorderColor, Value::Color(c)) => s.border_color = Some(*c),
        (Prop::AccentColor, Value::Color(c)) => s.accent_color = Some(*c),
        (Prop::IconColor, Value::Color(c)) => s.icon_color = Some(*c),
        (Prop::BorderWidth, Value::Number(n)) => s.border_width = Some(*n),
        (Prop::BorderRadius, Value::Number(n)) => s.border_radius = Some(*n),
        (Prop::Padding, Value::Number(n)) => s.padding = Some(*n),
        (Prop::BackdropFilter, Value::Number(n)) => {
            s.blur = Some(*n);
            s.tone = None;
        }
        (Prop::BackdropFilter, Value::Text(t)) => {
            // blur(N) brightness(B) saturate(S), any of them, in any order (as CSS)
            let (b, tone) = backdrop_filter(t).unwrap_or((0, None));
            s.blur = Some(b);
            s.tone = tone;
        }
        (Prop::FontWeight, Value::Number(n)) => s.font_weight = Some(*n),
        (Prop::FontSize, Value::Number(n)) => s.font_size = Some(*n),
        (Prop::FontFamily, Value::Text(f)) => s.font_family = Some(f.clone()),
        (Prop::Transition, Value::Transition(ms, e)) => s.transition = Some((*ms, *e)),
        (Prop::Animation, Value::Animation(a)) => s.animation = a.clone(),
        _ => {}
    }
}

type RawRule = (Vec<Selector>, Vec<(String, String, usize)>, String);

/// A `@keyframes`' name, its frames (each frame's places and declarations) and its file.
type RawFrames = (String, Vec<(Vec<f32>, Vec<(String, String, usize)>)>, String);

/// One sheet's imports, variables and rules, in order, values still unread.
#[allow(clippy::too_many_arguments)]
fn collect(css: &str, source: &str, files: &dyn Fn(&str) -> Result<String, String>, depth: usize, vars: &mut HashMap<String, String>, modes: &mut BTreeMap<String, HashMap<String, String>>, raw: &mut Vec<RawRule>, frames: &mut Vec<RawFrames>) -> Result<(), ThemeError> {
    let named = |e: ThemeError| if source.is_empty() { e } else { ThemeError { line: e.line, message: format!("{source}: {}", e.message) } };
    if depth > 8 {
        return Err(ThemeError { line: 0, message: "@import goes too deep - sheets that import each other?".into() });
    }
    let mut css = strip_comments(css).map_err(named)?;
    // `@import "name";` first; each becomes spaces so line numbers stay true.
    while let Some(i) = css.find("@import") {
        let line = line_at(&css, i);
        let end = css[i..].find(';').map(|e| i + e).ok_or_else(|| named(ThemeError { line, message: "@import without ;".into() }))?;
        let what = pack::import_name(source, css[i + 7..end].trim().trim_matches(|c| c == '"' || c == '\''));
        let text = match builtin(&what) {
            Some(text) => text,
            None => files(&what).map_err(|m| named(ThemeError { line, message: m }))?,
        };
        collect(&text, &what, files, depth + 1, vars, modes, raw, frames)?;
        let blank: String = css[i..=end].chars().map(|c| if c == '\n' { '\n' } else { ' ' }).collect();
        css.replace_range(i..=end, &blank);
    }
    // `@keyframes name { from { ... } 50% { ... } to { ... } }`: taken out, each a blank of the
    // same lines, before the rules are read.
    while let Some(i) = css.find("@keyframes") {
        let line = line_at(&css, i);
        let open = css[i..].find('{').map(|o| i + o).ok_or_else(|| named(ThemeError { line, message: "@keyframes without {".into() }))?;
        let name = css[i + 10..open].trim().to_string();
        if name.is_empty() {
            return Err(named(ThemeError { line, message: "@keyframes needs a name".into() }));
        }
        // Its closing brace: the one that ends what it opened.
        let mut depth = 0;
        let mut close = None;
        for (k, ch) in css[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close.ok_or_else(|| named(ThemeError { line, message: format!("@keyframes {name}: a {{ that is never closed") }))?;
        let inner = &css[open + 1..close];
        let base = line_at(&css, open) - 1;
        let mut list = Vec::new();
        for b in split_blocks(inner).map_err(|e| named(ThemeError { line: e.line + base, message: e.message }))? {
            let mut at = Vec::new();
            for sel in b.selectors.split(',') {
                let sel = sel.trim();
                let place = match sel {
                    "from" => Some(0.0),
                    "to" => Some(1.0),
                    p => p.strip_suffix('%').and_then(|n| n.trim().parse::<f32>().ok()).filter(|n| (0.0..=100.0).contains(n)).map(|n| n / 100.0),
                };
                at.push(place.ok_or_else(|| named(ThemeError { line: b.line + base, message: format!("@keyframes {name}: {sel:?} - from, to or a percentage") }))?);
            }
            let decls = declarations(&b.body, b.body_line + base).map_err(named)?;
            list.push((at, decls));
        }
        frames.retain(|f| f.0 != name);
        frames.push((name, list, source.to_string()));
        let blank: String = css[i..=close].chars().map(|c| if c == '\n' { '\n' } else { ' ' }).collect();
        css.replace_range(i..=close, &blank);
    }
    let blocks = split_blocks(&css).map_err(named)?;
    // `:root { }` the sheet's variables, `:root.dark { }` a mode's (the same file, another set)
    let root_of = |sel: &str| -> Option<Option<String>> {
        let sel = sel.trim();
        if sel == ":root" {
            return Some(None);
        }
        sel.strip_prefix(":root.").map(|m| Some(m.to_string()))
    };
    for b in &blocks {
        let Some(mode) = root_of(&b.selectors) else { continue };
        if let Some(m) = mode.as_deref().filter(|m| !is_ident(m)) {
            return Err(named(ThemeError { line: b.line, message: format!(":root.{m}: a mode is one name, as :root.dark") }));
        }
        for (name, value, line) in declarations(&b.body, b.body_line).map_err(named)? {
            // `color-scheme: light dark` - the theme follows the computer's mode (CSS's own word)
            let scheme = name == "color-scheme" && mode.is_none();
            if !name.starts_with("--") && !scheme {
                return Err(named(ThemeError { line, message: format!("only --variables and color-scheme belong in :root, not {name}") }));
            }
            match &mode {
                None => vars.insert(name, value),
                Some(m) => modes.entry(m.clone()).or_default().insert(name, value),
            };
        }
    }
    for b in &blocks {
        if root_of(&b.selectors).is_some() {
            continue;
        }
        // a rule for `.intent` (or of `var(--intent)`) stands for one rule per intent
        let blocks = tokens::expand(&b.selectors, &b.body).unwrap_or_else(|| vec![(b.selectors.clone(), b.body.clone())]);
        for (sels, body) in blocks {
            let selectors = sels.split(',').map(|s| parse_selector(s.trim(), b.line)).collect::<Result<Vec<_>, _>>().map_err(named)?;
            raw.push((selectors, declarations(&body, b.body_line).map_err(named)?, source.to_string()));
        }
    }
    Ok(())
}

// --- the theme in use ---------------------------------------------------------------------------

static CURRENT: RwLock<Option<Arc<Theme>>> = RwLock::new(None);
static WINDOW_OVER: RwLock<Option<Style>> = RwLock::new(None);
static STATE_RULES: RwLock<Option<Arc<Theme>>> = RwLock::new(None);
static STATE_RULES_CSS: RwLock<String> = RwLock::new(String::new());

/// The state rules as last given to [`set_state_rules`], as CSS.
pub fn state_rules_css() -> String {
    STATE_RULES_CSS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The controls' own looks in their states - `#ok:hover { background: #e0f2fe }` - which the
/// designer's Style tab writes and the generated code gives here; over the theme and the
/// controls' own. The theme's `var()`s may be used. An error names the line.
pub fn set_state_rules(css: &str) -> Result<(), ThemeError> {
    if css.trim().is_empty() {
        *STATE_RULES.write().unwrap_or_else(|e| e.into_inner()) = None;
        STATE_RULES_CSS.write().unwrap_or_else(|e| e.into_inner()).clear();
        return Ok(());
    }
    let vars = current().vars.clone();
    let mut sheet = String::from(":root {");
    for (k, v) in &vars {
        sheet.push_str(&format!(" {k}: {v};"));
    }
    sheet.push_str(" }\n");
    sheet.push_str(css);
    let t = Theme::parse(&sheet).map_err(|e| ThemeError { line: e.line.saturating_sub(1), message: e.message })?;
    *STATE_RULES.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(t));
    *STATE_RULES_CSS.write().unwrap_or_else(|e| e.into_inner()) = css.to_string();
    Ok(())
}

/// What the controls' state rules say about this control in this state.
pub fn state_rules_style(q: &Query) -> Style {
    STATE_RULES.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|t| t.sheet_style(q)).unwrap_or_default()
}

/// Where the controls' state rules give this control its values.
pub fn state_rules_explain(q: &Query) -> Vec<Origin> {
    STATE_RULES.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|t| t.explain(q)).unwrap_or_default()
}

/// The program's window background and words over every theme it loads - a form's BackColor and
/// ForeColor, as CSS `window { background; color }`. Words that are not a colour are left out.
pub fn set_window_colors(background: Option<&str>, color: Option<&str>) {
    let s = Style { background: background.and_then(parse_color), color: color.and_then(parse_color), ..Default::default() };
    *WINDOW_OVER.write().unwrap_or_else(|e| e.into_inner()) = (!s.is_empty()).then_some(s);
}

/// The theme every control draws with; the built-in light one until [`set`] is called.
pub fn current() -> Arc<Theme> {
    if let Some(t) = CURRENT.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return t.clone();
    }
    let t = Arc::new(Theme::light());
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(t.clone());
    t
}

/// Switches every window's theme. Open windows repaint with it after phai-ui's `win::retheme`.
/// A theme that follows the computer is put in the computer's mode ([`Theme::for_computer`]).
pub fn set(theme: Theme) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(theme.for_computer()));
}

/// The mode the computer asks for (`dark`, `contrast`; None: light), as the platform said it last
/// ([`set_computer_mode`]: phai-ui from Windows' settings, Phai OS from its own).
static COMPUTER: RwLock<Option<String>> = RwLock::new(None);

/// The mode the computer asks for now.
pub fn computer_mode() -> Option<String> {
    COMPUTER.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The computer's mode changed (or is said for the first time): every theme in use that follows
/// it is put in it. True when it changed - then the windows repaint (phai-ui's `win::retheme_all`).
pub fn set_computer_mode(mode: Option<&str>) -> bool {
    {
        let mut c = COMPUTER.write().unwrap_or_else(|e| e.into_inner());
        if c.as_deref() == mode {
            return false;
        }
        *c = mode.map(str::to_string);
    }
    let mut cur = CURRENT.write().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = cur.as_ref().filter(|t| t.follows_computer()) {
        *cur = Some(Arc::new(t.for_computer()));
    }
    drop(cur);
    if let Some(m) = WINDOW_THEMES.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        for t in m.values_mut().filter(|t| t.follows_computer()) {
            *t = Arc::new(t.for_computer());
        }
    }
    true
}

/// Windows with a theme of their own, by handle: a window and everything in it draw with it
/// instead of [`current`] (Phai Studio: the form being designed in the project's theme, Studio's
/// own windows round it in Studio's). See `win::theme_of`.
static WINDOW_THEMES: RwLock<Option<HashMap<isize, Arc<Theme>>>> = RwLock::new(None);

/// Gives window `h` (and what is in it) a theme of its own; `None` takes it back to [`current`].
/// Repaint it after with `win::retheme`.
pub fn set_for_window(h: isize, theme: Option<Theme>) {
    let mut m = WINDOW_THEMES.write().unwrap_or_else(|e| e.into_inner());
    let m = m.get_or_insert_with(HashMap::new);
    match theme {
        Some(t) => {
            m.insert(h, Arc::new(t.for_computer()));
        }
        None => {
            m.remove(&h);
        }
    }
}

/// Window `h`'s own theme, when it was given one ([`set_for_window`]).
pub fn window_theme(h: isize) -> Option<Arc<Theme>> {
    WINDOW_THEMES.read().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&h).cloned()
}

/// Whether any window has a theme of its own (when none has, a look-up is [`current`] at once).
pub fn has_window_themes() -> bool {
    WINDOW_THEMES.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| !m.is_empty())
}

static PROGRAM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The program's own choice of theme (a person's Options: light, dark, their colours): set, and
/// kept - a window opened later does not put its form's sheet back ([`set_from_form`]). Open
/// windows repaint with it after phai-ui's `win::retheme` (or `win::retheme_all`).
pub fn set_program(theme: Theme) {
    PROGRAM.store(true, std::sync::atomic::Ordering::SeqCst);
    set(theme);
}

/// A form's sheet, as a window is made: set unless the program chose its own ([`set_program`]).
pub fn set_from_form(theme: Theme) {
    if !PROGRAM.load(std::sync::atomic::Ordering::SeqCst) {
        set(theme);
    }
}

/// Reads a theme from a `.css` file. An error names the file and the line.
/// `@import "other.css";` inside it is read beside it.
pub fn load(path: &std::path::Path) -> Result<Theme, ThemeError> {
    let css = std::fs::read_to_string(path).map_err(|e| ThemeError { line: 0, message: format!("{}: {e}", path.display()) })?;
    let dir = path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let files = move |name: &str| std::fs::read_to_string(dir.join(name)).map_err(|e| format!("@import {name:?}: {e}"));
    Theme::parse_with(&css, &files).map_err(|e| ThemeError { line: e.line, message: format!("{}: {}", path.display(), e.message) })
}

/// Reads a sheet's words as [`load`] reads its file: an `@import` of a file found in `dir`.
pub fn parse_in(css: &str, dir: &std::path::Path) -> Result<Theme, ThemeError> {
    let dir = dir.to_path_buf();
    let files = move |name: &str| std::fs::read_to_string(dir.join(name)).map_err(|e| format!("@import {name:?}: {e}"));
    Theme::parse_with(css, &files)
}

/// The standard sheet to start a theme from: every control, every state, every property, said
/// what each is for. It is the light theme itself, so the two can never drift apart. Phai Studio
/// copies it into a project as `theme.css`.
pub const STANDARD_CSS: &str = LIGHT_CSS;

/// `current().style(...)` for a control with no classes or id.
pub fn style(kind: &str, state: State) -> Style {
    current().style(&Query { kind, classes: &[], id: None, state })
}

// --- reading ----------------------------------------------------------------------------------

fn line_at(s: &str, byte: usize) -> usize {
    s[..byte.min(s.len())].matches('\n').count() + 1
}

/// Comments become spaces, newlines kept, so every line number still points at the source.
fn strip_comments(css: &str) -> Result<String, ThemeError> {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(end) = after.find("*/") else {
            return Err(ThemeError { line: line_at(css, css.len() - rest.len() + i), message: "a comment that never ends".into() });
        };
        for c in after[..end].chars().chain("    ".chars()) {
            out.push(if c == '\n' { '\n' } else { ' ' });
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

struct Block {
    selectors: String,
    body: String,
    line: usize,
    body_line: usize,
}

fn split_blocks(css: &str) -> Result<Vec<Block>, ThemeError> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < css.len() {
        let rest = &css[pos..];
        let Some(open) = rest.find('{') else {
            if !rest.trim().is_empty() {
                let skip = rest.len() - rest.trim_start().len();
                return Err(ThemeError { line: line_at(css, pos + skip), message: format!("{:?} has no {{ ... }}", rest.trim()) });
            }
            break;
        };
        let Some(close) = rest[open..].find('}') else {
            return Err(ThemeError { line: line_at(css, pos + open), message: "a { that is never closed".into() });
        };
        let close = open + close;
        let selectors = &rest[..open];
        if selectors.contains('}') {
            return Err(ThemeError { line: line_at(css, pos), message: "a } with no {".into() });
        }
        let body = &rest[open + 1..close];
        if body.contains('{') {
            return Err(ThemeError { line: line_at(css, pos + open), message: "rules do not nest here".into() });
        }
        let skip = selectors.len() - selectors.trim_start().len();
        if selectors.trim().is_empty() {
            return Err(ThemeError { line: line_at(css, pos + open), message: "a block with no selector".into() });
        }
        out.push(Block { selectors: selectors.to_string(), body: body.to_string(), line: line_at(css, pos + skip), body_line: line_at(css, pos + open) });
        pos += close + 1;
    }
    Ok(out)
}

/// `name: value;` pairs with the line each is on.
fn declarations(body: &str, first_line: usize) -> Result<Vec<(String, String, usize)>, ThemeError> {
    let mut out = Vec::new();
    let mut offset = 0;
    for part in body.split(';') {
        let line = first_line + body[..offset].matches('\n').count() + part[..part.len() - part.trim_start().len()].matches('\n').count();
        offset += part.len() + 1;
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let Some((name, value)) = p.split_once(':') else {
            return Err(ThemeError { line, message: format!("{p:?} is not name: value") });
        };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim().to_string());
        if name.is_empty() || value.is_empty() {
            return Err(ThemeError { line, message: format!("{p:?} is not name: value") });
        }
        out.push((name, value, line));
    }
    Ok(out)
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn parse_selector(s: &str, line: usize) -> Result<Selector, ThemeError> {
    let bad = |why: &str| ThemeError { line, message: format!("selector {s:?}: {why}") };
    if s.is_empty() {
        return Err(bad("empty"));
    }
    if s.contains(char::is_whitespace) || s.contains('>') || s.contains('+') || s.contains('~') {
        return Err(bad("one control only - no descendants or combinators"));
    }
    let mut sel = Selector { kind: None, classes: vec![], id: None, states: vec![] };
    // Split before every . # : keeping the mark.
    let mut parts: Vec<&str> = Vec::new();
    let mut start = 0;
    for (i, c) in s.char_indices() {
        if i > 0 && matches!(c, '.' | '#' | ':') {
            parts.push(&s[start..i]);
            start = i;
        }
    }
    parts.push(&s[start..]);
    for (i, p) in parts.iter().enumerate() {
        if let Some(c) = p.strip_prefix('.') {
            if !is_ident(c) {
                return Err(bad("a class is letters, digits, - and _"));
            }
            sel.classes.push(c.to_string());
        } else if let Some(id) = p.strip_prefix('#') {
            if !is_ident(id) || sel.id.is_some() {
                return Err(bad("one #id of letters, digits, - and _"));
            }
            sel.id = Some(id.to_string());
        } else if let Some(st) = p.strip_prefix(':') {
            sel.states.push(match st {
                "hover" => Pseudo::Hover,
                "pressed" | "active" => Pseudo::Pressed,
                "focus" => Pseudo::Focus,
                "disabled" => Pseudo::Disabled,
                "selected" => Pseudo::Selected,
                "checked" => Pseudo::Checked,
                _ => return Err(bad("states are :hover :pressed :focus :disabled :selected :checked")),
            });
        } else if i == 0 {
            if *p != "*" {
                if !is_ident(p) {
                    return Err(bad("a control kind is letters, digits, - and _"));
                }
                sel.kind = Some(p.to_ascii_lowercase());
            }
        } else {
            return Err(bad("cannot read it"));
        }
    }
    Ok(sel)
}

fn resolve_vars(raw: &str, vars: &HashMap<String, String>, line: usize, depth: usize) -> Result<String, ThemeError> {
    if depth > 8 {
        return Err(ThemeError { line, message: "variables that refer to each other in a circle".into() });
    }
    let Some(i) = raw.find("var(") else { return Ok(raw.to_string()) };
    let after = &raw[i + 4..];
    let Some(end) = after.find(')') else {
        return Err(ThemeError { line, message: format!("{raw:?}: var( is never closed") });
    };
    let inner = &after[..end];
    let (name, fallback) = match inner.split_once(',') {
        Some((n, f)) => (n.trim(), Some(f.trim())),
        None => (inner.trim(), None),
    };
    let value = match (vars.get(name), fallback) {
        (Some(v), _) => resolve_vars(v, vars, line, depth + 1)?,
        (None, Some(f)) => f.to_string(),
        (None, None) => return Err(ThemeError { line, message: format!("{name} is not set in :root") }),
    };
    let joined = format!("{}{}{}", &raw[..i], value, &after[end + 1..]);
    resolve_vars(&joined, vars, line, depth + 1)
}

/// `text` cut at `sep` outside brackets: the parts of `rgb(1, 2, 3), red`.
fn split_top(text: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out.into_iter().map(str::trim).filter(|s| !s.is_empty()).collect()
}

/// `linear-gradient(to bottom, #fff, #ddd 80%)`.
pub fn parse_gradient(t: &str) -> Option<Gradient> {
    let inner = t.trim().strip_prefix("linear-gradient(")?.strip_suffix(')')?;
    let parts = split_top(inner, ',');
    let mut angle = 180.0;
    let mut first = 0;
    if let Some(p) = parts.first() {
        if let Some(dir) = p.strip_prefix("to ") {
            let mut words: Vec<&str> = dir.split_whitespace().collect();
            words.sort();
            angle = match words.as_slice() {
                ["top"] => 0.0,
                ["right"] => 90.0,
                ["bottom"] => 180.0,
                ["left"] => 270.0,
                ["right", "top"] => 45.0,
                ["bottom", "right"] => 135.0,
                ["bottom", "left"] => 225.0,
                ["left", "top"] => 315.0,
                _ => return None,
            };
            first = 1;
        } else if let Some(d) = p.strip_suffix("deg") {
            angle = d.trim().parse().ok()?;
            first = 1;
        }
    }
    let mut stops: Vec<(Color, Option<f32>)> = Vec::new();
    for p in &parts[first..] {
        let words = split_top(p, ' ');
        let (col, at) = match words.last().and_then(|w| w.strip_suffix('%')).and_then(|n| n.parse::<f32>().ok()) {
            Some(pct) if words.len() > 1 => (words[..words.len() - 1].join(" "), Some(pct / 100.0)),
            _ => (p.to_string(), None),
        };
        stops.push((parse_color(&col)?, at));
    }
    if stops.len() < 2 {
        return None;
    }
    let n = stops.len();
    let stops = stops.into_iter().enumerate().map(|(i, (c, at))| (c, at.unwrap_or(i as f32 / (n - 1) as f32))).collect();
    Some(Gradient { angle, stops })
}

/// `0 2px 6px rgba(0, 0, 0, 0.25)`, `none`.
pub fn parse_shadow(t: &str) -> Option<Option<Shadow>> {
    let t = t.trim();
    if t == "none" {
        return Some(None);
    }
    let mut nums = Vec::new();
    let mut color = None;
    for w in split_top(t, ' ') {
        match w.strip_suffix("px").unwrap_or(w).parse::<i32>() {
            Ok(n) if color.is_none() || nums.len() < 4 => nums.push(n),
            _ => color = Some(parse_color(w)?),
        }
    }
    if !(2..=4).contains(&nums.len()) {
        return None;
    }
    Some(Some(Shadow { x: nums[0], y: nums[1], blur: nums.get(2).copied().unwrap_or(0).max(0), spread: nums.get(3).copied().unwrap_or(0), color: color.unwrap_or(Color { r: 0, g: 0, b: 0, a: 90 }) }))
}

fn parse_value(prop: Prop, text: &str) -> Option<Value> {
    let t = text.trim();
    if prop == Prop::BackgroundImage {
        return if t == "none" {
            Some(Value::NoImage)
        } else if t.starts_with("grove(") {
            Grove::parse(t).map(Value::Grove)
        } else {
            parse_gradient(t).map(Value::Gradient)
        };
    }
    if prop == Prop::BoxShadow {
        return parse_shadow(t).map(Value::Shadow);
    }
    if prop == Prop::Animation {
        return if t == "none" { Some(Value::Animation(None)) } else { Animation::parse(t).map(|a| Value::Animation(Some(a))) };
    }
    if prop == Prop::FontFamily {
        // The first of the list, its quotes off: `"Cascadia Mono", Consolas` - Cascadia Mono.
        let first = t.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'').trim();
        return (!first.is_empty() && first.len() < 32).then(|| Value::Text(first.to_string()));
    }
    if prop == Prop::Transition {
        // `150ms`, `0.2s ease-out`, `background 200ms linear` - every colour, whatever is named.
        let mut ms = None;
        let mut easing = Easing::Ease;
        for w in t.split_whitespace() {
            if let Some(n) = w.strip_suffix("ms").and_then(|n| n.parse::<f32>().ok()) {
                ms = Some(n as i32);
            } else if let Some(n) = w.strip_suffix('s').and_then(|n| n.parse::<f32>().ok()) {
                ms = Some((n * 1000.0) as i32);
            } else if let Some(e) = Easing::parse(w) {
                easing = e;
            }
        }
        return ms.filter(|m| *m >= 0).map(|m| Value::Transition(m, easing));
    }
    if prop.is_color() {
        return parse_color(t).map(Value::Color);
    }
    // `padding: 8px 12px`: one room for every side, its first
    let t = if prop == Prop::Padding { t.split_whitespace().next().unwrap_or("") } else { t };
    // `backdrop-filter: blur(12px)` - frosted glass: what is behind it, blurred this much (`none`: 0);
    // with brightness() and saturate(), mirror glass
    if prop == Prop::BackdropFilter {
        if t == "none" {
            return Some(Value::Number(0));
        }
        let (b, tone) = backdrop_filter(t)?;
        return Some(if tone.is_none() { Value::Number(b) } else { Value::Text(t.to_string()) });
    }
    if prop == Prop::FontWeight {
        match t {
            "normal" => return Some(Value::Number(400)),
            "bold" => return Some(Value::Number(700)),
            _ => {}
        }
    }
    let n = t.strip_suffix("px").or_else(|| t.strip_suffix("pt")).unwrap_or(t).trim();
    n.parse::<i32>().ok().filter(|n| *n >= 0).map(Value::Number)
}

pub fn parse_color(t: &str) -> Option<Color> {
    let t = t.trim().to_ascii_lowercase();
    match t.as_str() {
        "transparent" => return Some(Color::TRANSPARENT),
        "white" => return Some(Color::rgb(255, 255, 255)),
        "black" => return Some(Color::rgb(0, 0, 0)),
        _ => {}
    }
    // CSS's basic colour names.
    let named = match t.as_str() {
        "red" => Some((0xff, 0, 0)),
        "green" => Some((0, 0x80, 0)),
        "blue" => Some((0, 0, 0xff)),
        "yellow" => Some((0xff, 0xff, 0)),
        "orange" => Some((0xff, 0xa5, 0)),
        "purple" => Some((0x80, 0, 0x80)),
        "gray" | "grey" => Some((0x80, 0x80, 0x80)),
        "silver" => Some((0xc0, 0xc0, 0xc0)),
        "navy" => Some((0, 0, 0x80)),
        "teal" => Some((0, 0x80, 0x80)),
        "maroon" => Some((0x80, 0, 0)),
        "olive" => Some((0x80, 0x80, 0)),
        "lime" => Some((0, 0xff, 0)),
        "aqua" | "cyan" => Some((0, 0xff, 0xff)),
        "fuchsia" | "magenta" => Some((0xff, 0, 0xff)),
        "pink" => Some((0xff, 0xc0, 0xcb)),
        "brown" => Some((0xa5, 0x2a, 0x2a)),
        _ => None,
    };
    if let Some((r, g, b)) = named {
        return Some(Color::rgb(r, g, b));
    }
    if let Some(hex) = t.strip_prefix('#') {
        let d = |s: &str| u8::from_str_radix(s, 16).ok();
        return match hex.len() {
            3 => {
                let v: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|n| n as u8 * 17)).collect::<Option<_>>()?;
                Some(Color::rgb(v[0], v[1], v[2]))
            }
            6 => Some(Color::rgb(d(&hex[0..2])?, d(&hex[2..4])?, d(&hex[4..6])?)),
            8 => Some(Color { r: d(&hex[0..2])?, g: d(&hex[2..4])?, b: d(&hex[4..6])?, a: d(&hex[6..8])? }),
            _ => None,
        };
    }
    if let Some(inner) = t.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')).or_else(|| t.strip_prefix("rgba(").and_then(|r| r.strip_suffix(')'))) {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 3 || parts.len() == 4 {
            let v: Vec<u8> = parts[..3].iter().map(|p| p.parse::<u8>().ok()).collect::<Option<_>>()?;
            // The alpha: 0 to 1, or a percentage.
            let a = match parts.get(3) {
                None => 255,
                Some(p) => match p.strip_suffix('%') {
                    Some(pct) => (pct.parse::<f32>().ok()? * 2.55).round().clamp(0.0, 255.0) as u8,
                    None => (p.parse::<f32>().ok()? * 255.0).round().clamp(0.0, 255.0) as u8,
                },
            };
            return Some(Color { r: v[0], g: v[1], b: v[2], a });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q<'a>(kind: &'a str, classes: &'a [&'a str], id: Option<&'a str>, state: State) -> Query<'a> {
        Query { kind, classes, id, state }
    }

    #[test]
    fn colours_read_every_way_the_sheet_may_write_them() {
        assert_eq!(parse_color("#12855f"), Some(Color::rgb(0x12, 0x85, 0x5f)));
        assert_eq!(parse_color("rgba(0, 0, 0, 0.5)"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        let g = parse_gradient("linear-gradient(to bottom, #ffffff, rgb(0, 0, 0) 80%)").unwrap();
        assert_eq!((g.angle, g.stops.len(), g.stops[1].1), (180.0, 2, 0.8));
        assert_eq!(g.at(0.4), Color::rgb(128, 128, 128));
        assert_eq!(parse_gradient("linear-gradient(45deg, red, white, blue)").unwrap().stops[1].1, 0.5);
        assert!(parse_gradient("linear-gradient(to nowhere, red, blue)").is_none());
        let s = parse_shadow("0 2px 6px rgba(0, 0, 0, 0.25)").unwrap().unwrap();
        assert_eq!((s.x, s.y, s.blur, s.spread, s.color.a), (0, 2, 6, 0, 64));
        assert_eq!(parse_shadow("none"), Some(None));
        let t = Theme::parse("button { background: #fff; }\nbutton.glass { background: linear-gradient(#ffffff, #dde3ea); box-shadow: 0 1px 3px rgba(0,0,0,0.3); }").unwrap();
        let q = Query { kind: "button", classes: &["glass"], id: None, state: State::default() };
        let st = t.style(&q);
        assert!(st.gradient.is_some() && st.shadow.flatten().is_some(), "{st:?}");
        assert_eq!(st.background, Some(Color::rgb(255, 255, 255)), "the first colour, for what Windows draws");
        let own = Style { background: Some(Color::rgb(1, 2, 3)), ..Default::default() };
        assert!(st.under(&own).gradient.is_none(), "a colour of its own is plain");
        // `background-image: none` takes a gradient off, as CSS does: a disabled primary button
        let t = Theme::parse("button.primary { background-image: linear-gradient(#179b70, #12855f); }\nbutton.primary:disabled { background-image: none; background: #e3e9e6; }").unwrap();
        let on = t.style(&Query { kind: "button", classes: &["primary"], id: None, state: State::default() });
        let off = t.style(&Query { kind: "button", classes: &["primary"], id: None, state: State { disabled: true, ..State::default() } });
        assert!(on.gradient.is_some() && off.gradient.is_none(), "{on:?} {off:?}");
        assert_eq!(off.background, Some(Color { r: 0xe3, g: 0xe9, b: 0xe6, a: 255 }));
        assert_eq!(parse_color("#fff"), Some(Color::rgb(255, 255, 255)));
        assert_eq!(parse_color("rgb(1, 2, 3)"), Some(Color::rgb(1, 2, 3)));
        assert_eq!(parse_color("#00000080").map(|c| c.a), Some(0x80));
        assert_eq!(parse_color("transparent"), Some(Color::TRANSPARENT));
        assert_eq!(parse_color("#12"), None);
        assert_eq!(parse_color("green"), Some(Color::rgb(0, 0x80, 0)), "CSS's basic names");
        assert_eq!(parse_color("grean"), None, "a typo is an error");
    }

    #[test]
    fn the_more_specific_rule_wins_then_the_later_one() {
        let t = Theme::parse(
            "button { background: #111; color: #222; }
             button:hover { background: #333; }
             button.primary { background: #444; }
             #save { background: #555; }
             button { color: #666; }",
        )
        .unwrap();
        let plain = t.style(&q("button", &[], None, State::default()));
        assert_eq!(plain.background, Some(Color::rgb(0x11, 0x11, 0x11)));
        assert_eq!(plain.color, Some(Color::rgb(0x66, 0x66, 0x66)), "same specificity: the later rule");
        let hover = State { hover: true, ..Default::default() };
        assert_eq!(t.style(&q("button", &[], None, hover)).background, Some(Color::rgb(0x33, 0x33, 0x33)));
        assert_eq!(t.style(&q("button", &["primary"], None, State::default())).background, Some(Color::rgb(0x44, 0x44, 0x44)));
        assert_eq!(t.style(&q("button", &["primary"], Some("save"), hover)).background, Some(Color::rgb(0x55, 0x55, 0x55)), "an id beats classes and states");
        assert_eq!(t.style(&q("checkbox", &[], None, State::default())).background, None, "another kind is untouched");
    }

    #[test]
    fn variables_come_from_root_with_fallbacks_and_may_be_used_before_they_are_set() {
        let t = Theme::parse(
            "button { background: var(--accent); color: var(--missing, #fff); }
             :root { --green: #12855f; --accent: var(--green); }",
        )
        .unwrap();
        let s = t.style(&Query::kind("button"));
        assert_eq!(s.background, Some(Color::rgb(0x12, 0x85, 0x5f)));
        assert_eq!(s.color, Some(Color::rgb(255, 255, 255)));
        assert_eq!(t.var_color("--accent"), Some(Color::rgb(0x12, 0x85, 0x5f)));
    }

    #[test]
    fn comma_selectors_star_and_numbers() {
        let t = Theme::parse("button, checkbox:checked { border-radius: 4px; font-size: 9pt; font-weight: bold } * { border-width: 1 }").unwrap();
        assert_eq!(t.style(&Query::kind("button")).border_radius, Some(4));
        assert_eq!(t.style(&Query::kind("checkbox")).border_radius, None);
        let checked = State { checked: true, ..Default::default() };
        let s = t.style(&q("checkbox", &[], None, checked));
        assert_eq!((s.border_radius, s.font_size, s.font_weight, s.border_width), (Some(4), Some(9), Some(700), Some(1)));
        // a backdrop drawn by code, and frosted glass over it
        let t = Theme::parse("window { background-image: grove(#2563eb, 5, 0.5); }\npanel, group { backdrop-filter: blur(12px); background: rgba(255, 255, 255, 0.08); }\ngroup.clear { backdrop-filter: none; }\nwindow.plain { background: #fff; }").unwrap();
        let w = t.style(&Query::kind("window"));
        assert_eq!(w.backdrop.map(|g| (g.layers, g.speed)), Some((5, 0.5)));
        assert_eq!(w.background, Some(w.backdrop.unwrap().base()), "what is drawn before it");
        assert_eq!(t.style(&Query { classes: &["plain"], ..Query::kind("window") }).backdrop, None, "a colour over it is plain");
        assert_eq!(t.style(&Query::kind("group")).blur, Some(12));
        assert_eq!(t.style(&Query { classes: &["clear"], ..Query::kind("group") }).blur, Some(0));
        assert!(Theme::parse("group { backdrop-filter: sepia(1); }").is_err());
        // mirror glass: brighter, deeper colours behind it, and a sheen
        let m = Theme::parse("panel.mirror { backdrop-filter: blur(3px) brightness(1.3) saturate(140%); background-image: linear-gradient(160deg, rgba(255, 255, 255, 0.35), rgba(255, 255, 255, 0) 45%); }").unwrap();
        let st = m.style(&Query { classes: &["mirror"], ..Query::kind("panel") });
        assert_eq!((st.blur, st.tone), (Some(3), Some((1.3, 1.4))));
        let mut px = vec![100u8, 50, 50, 255];
        tone(&mut px, (1.3, 1.4), false);
        assert!(px[0] > 130 && px[1] < 65, "{px:?}");
        let mut sheen = vec![0u8; 10 * 10 * 4];
        st.gradient.as_ref().unwrap().over(&mut sheen, 10, 10, false);
        assert!(sheen[0] > 60 && sheen[(9 * 10 + 9) * 4] == 0, "bright at the top left, clear at the bottom right: {} {}", sheen[0], sheen[(9 * 10 + 9) * 4]);
        assert!(Theme::parse("window { background: grove(); }").unwrap().style(&Query::kind("window")).backdrop.is_some(), "the shorthand too");
        // padding: one room for every side, of a longer one its first
        let t = Theme::parse("chart { padding: 16px } #wide { padding: 8px 24px }").unwrap();
        assert_eq!(t.style(&Query::kind("chart")).padding, Some(16));
        assert_eq!(t.style(&Query { id: Some("wide"), ..Query::kind("chart") }).padding, Some(8));
    }

    #[test]
    fn a_mistake_is_an_error_on_its_line_never_a_rule_quietly_dropped() {
        let err = |css: &str| Theme::parse(css).unwrap_err();
        assert_eq!(err("button {\n  colour: #fff;\n}").line, 2);
        assert!(err("button {\n  colour: #fff;\n}").message.contains("unknown property"));
        assert_eq!(err("\n\nbutton { color: #ff; }").line, 3);
        assert!(err("button:hovered { color: #fff }").message.contains("states"));
        assert!(err("window button { color: #fff }").message.contains("descendants"));
        assert!(err("button { color: var(--nope) }").message.contains("--nope"));
        assert!(err("button { color: #fff").message.contains("never closed"));
        assert!(err(":root { --a: var(--b); --b: var(--a); } button { color: var(--a) }").message.contains("circle"));
        assert!(err("/* open").message.contains("comment"));
    }

    #[test]
    fn comments_keep_line_numbers() {
        let e = Theme::parse("/* one\n two */\nbutton { bogus: 1 }").unwrap_err();
        assert_eq!(e.line, 3);
    }

    #[test]
    fn the_built_in_themes_read_and_say_light_and_dark() {
        let light = Theme::light();
        let dark = Theme::dark();
        assert!(!light.is_dark());
        assert!(dark.is_dark());
        // Every control the library draws is styled by both, so neither falls back to a guess.
        for kind in ["window", "button", "checkbox", "radio", "edit", "label", "list", "group", "statusbar", "toolbar", "tabs", "combo", "date", "progress", "slider"] {
            for t in [&light, &dark] {
                let s = t.style(&Query::kind(kind));
                assert!(s.background.is_some() || s.color.is_some() || s.border_color.is_some() || s.icon_color.is_some(), "{kind} has no style");
            }
        }
        let primary = light.style(&q("button", &["primary"], None, State::default()));
        assert_eq!(primary.background, Some(Color::rgb(0xc2, 0x41, 0x0c)), "the standard: rust orange");
    }

    #[test]
    fn an_import_brings_a_built_in_theme_and_later_variables_recolour_it() {
        let t = Theme::parse("@import \"phai:light\";\n:root { --accent: #ff0000; }\nbutton { border-radius: 12px; }").unwrap();
        let primary = t.style(&Query { kind: "button", classes: &["primary"], id: None, state: State::default() });
        assert_eq!(primary.background, Some(Color::rgb(255, 0, 0)), "the imported rule takes the new --accent");
        assert_eq!(primary.border_radius, Some(12), "and the sheet's own rule is added");
        assert!(!t.is_dark());
        let e = Theme::parse("@import \"mine.css\";").unwrap_err();
        assert!(e.message.contains("mine.css"), "{e}");
        let e = Theme::parse_with("@import \"a.css\";", &|_| Ok("button {\n  bogus: 1; }".into())).unwrap_err();
        assert!(e.message.starts_with("a.css:") && e.line == 2, "an imported sheet's mistake names it: {e}");
        let e = Theme::parse_with("@import \"a.css\";", &|_| Ok("@import \"a.css\";".into())).unwrap_err();
        assert!(e.message.contains("too deep"), "{e}");
    }

    #[test]
    fn a_controls_own_declarations_lie_over_the_theme() {
        let own = declarations_style("background: #12855f; color: white; border-radius: 6px; font-weight: bold").unwrap();
        assert_eq!(own.background, Some(Color::rgb(0x12, 0x85, 0x5f)));
        assert_eq!(own.font_weight, Some(700));
        let base = Theme::light().style(&Query::kind("button"));
        let s = base.clone().under(&own);
        assert_eq!(s.color, Some(Color::rgb(255, 255, 255)));
        assert_eq!(s.border_color, base.border_color, "what it does not say stays the theme's");
        assert!(declarations_style("background: blurple").is_err());
        assert_eq!(declarations_style("color: var(--accent)").unwrap().color, Some(Color::rgb(0xc2, 0x41, 0x0c)));
        assert_eq!(parse_color("Orange"), Some(Color::rgb(0xff, 0xa5, 0)));
    }

    #[test]
    fn the_standard_sheet_names_every_kind_and_every_property() {
        for word in ["window", "label", "button", "checkbox", "radio", "edit", "combo", "list", "group", "tabs", "toolbar", "statusbar", "date", "progress", "slider", "menubar", "canvas", ":hover", ":pressed", ":focus", ":disabled", ":selected", ":checked", "background", "border-radius", "accent-color", "icon-color", "@import"] {
            assert!(STANDARD_CSS.contains(word), "the standard sheet should say {word}");
        }
        assert!(!Theme::parse(STANDARD_CSS).unwrap().is_dark());
    }

    #[test]
    fn a_typeface_is_the_first_of_font_family() {
        let t = Theme::parse("textarea { font-family: \"Cascadia Mono\", Consolas, monospace; font-size: 10pt } label { font-family: Consolas }").unwrap();
        let s = t.style(&Query::kind("textarea"));
        assert_eq!((s.font_family.as_deref(), s.font_size), (Some("Cascadia Mono"), Some(10)));
        assert_eq!(t.style(&Query::kind("label")).font_family.as_deref(), Some("Consolas"));
        assert_eq!(t.style(&Query::kind("button")).font_family, None);
    }

    #[test]
    fn keyframes_and_animations_move_the_colours() {
        let t = Theme::parse(
            ":root { --hot: #ff0000; }
@keyframes glow {
  from { background: #ffffff; }
  50% { background: var(--hot); border-color: #00ff00; }
}
button.alert { background: #ffffff; animation: glow 1s linear infinite alternate; }",
        )
        .unwrap();
        let q = Query { kind: "button", classes: &["alert"], id: None, state: State::default() };
        let s = t.style(&q);
        let a = s.animation.clone().expect("an animation");
        assert_eq!((a.name.as_str(), a.ms, a.easing, a.count, a.alternate), ("glow", 1000, Easing::Linear, None, true));
        let f = t.frames("glow", &s).expect("its frames");
        assert_eq!(f.len(), 3, "from, 50% and the closing frame as the control is");
        assert_eq!(frames_at(&f, 0.5).background, Some(Color::rgb(255, 0, 0)));
        assert_eq!(frames_at(&f, 0.25).background, Some(Color::rgb(255, 128, 128)));
        // Alternate: the second round goes back.
        assert_eq!(a.at(250).0, 0.25);
        assert_eq!(a.at(1250).0, 0.75);
        assert!(a.at(99_000).1, "infinite runs on");
        let once = Animation::parse("blink 400ms 2 0.1s").unwrap();
        assert_eq!((once.count, once.delay), (Some(2), 100));
        assert_eq!(once.at(50), (0.0, true), "waiting out its delay");
        assert_eq!(once.at(2000), (1.0, false), "done after two rounds");
        assert!(t.frames("blink", &s).is_some() && t.frames("pulse", &s).is_some() && t.frames("fade-in", &s).is_some());
        assert!(t.frames("nothing", &s).is_none());
        assert!(Theme::parse("@keyframes x { 120% { color: red; } }").is_err());
        assert!(Theme::parse("@keyframes x { to { font-weight: 700; } }").is_err(), "only colours move");
        assert!(Theme::parse("button { animation: pulse; }").is_err(), "no time");
    }

    /// The standard: the built-in themes keep to it; a sheet outside it is told where, a background
    /// without its words' colour (sunset's window) and words that cannot be read too.
    #[test]
    fn a_theme_is_checked_against_the_standard() {
        assert_eq!(Theme::light().check(), Vec::new(), "the standard sheet keeps its own standard");
        assert_eq!(Theme::dark().check(), Vec::new());
        let t = Theme::parse(":root { --accent: #12855f; --sparkle: #ff0000; }\nbuton { color: red; }\nbutton.fancy { color: #000; }\nwindow { background: #1c0a02; }\nlabel.heading { background: #ffffff; color: #f4f4f5; }\npanel.card { background: #1e293b; }\nbutton.primary, picture.tile.tile-blue { color: white; }").unwrap();
        use standard::Concern::*;
        let got: Vec<_> = t.check().into_iter().map(|w| (w.line, w.concern)).collect();
        assert_eq!(got, vec![
            (0, Variable("--sparkle".into())),
            (2, Kind("buton".into())),
            (3, Class("button.fancy".into(), "fancy".into())),
            (4, NoWords("window".into())),
            (5, LowContrast("label.heading".into(), 1.1)),
        ], "a card shows no words of its own; tile-blue and primary are standard");
        assert!((standard::contrast(Color::rgb(0, 0, 0), Color::rgb(255, 255, 255)) - 21.0).abs() < 0.01);
        assert!(standard::is_standard_class(Some("checkbox"), "switch") && !standard::is_standard_class(Some("button"), "switch"));
        assert!(standard::is_standard_class(None, "muted") && standard::is_standard_class(Some("button"), "cursor-pointer"));
    }


    /// Every property the reader takes is listed, in its place, and every name listed is read.
    #[test]
    fn every_property_is_listed() {
        for (i, name) in PROPERTIES.iter().enumerate() {
            let p = Prop::parse(name).unwrap_or_else(|| panic!("{name} is not read"));
            assert_eq!((p.place(), p.name()), (i, *name));
        }
    }


    /// One file holds its modes: `:root.dark { }` changes only what it says, chosen by name; the
    /// shades are worked out again for each, and `phai:dark` is the standard file in its dark mode.
    #[test]
    fn a_theme_holds_its_modes_in_one_file() {
        let light = Theme::light();
        assert_eq!(light.modes(), vec!["contrast", "dark"]);
        assert_eq!((light.mode(), light.var("--accent").as_deref()), (None, Some("#c2410c")));
        let dark = light.in_mode("dark");
        assert_eq!(dark.mode(), Some("dark"));
        assert_eq!(dark.var_color("--surface"), Some(Color::rgb(0x20, 0x20, 0x20)));
        assert!(dark.var_color("--accent").unwrap().luma() > light.var_color("--accent").unwrap().luma(), "lifted on the dark");
        assert_eq!(light.in_mode("sepia").mode(), None, "a mode it does not hold is its own :root");
        // the window and a button follow the mode
        let q = Query { kind: "window", classes: &[], id: None, state: State::default() };
        assert_eq!(dark.style(&q).background, Some(Color::rgb(0x20, 0x20, 0x20)));
        assert_eq!(Theme::dark().var("--surface"), dark.var("--surface"));
        let imported = Theme::parse("@import \"phai:dark\";").unwrap();
        assert_eq!(imported.var("--surface").as_deref(), Some("#202020"));
        assert_eq!(imported.var("--accent"), dark.var("--accent"), "phai:dark is the same file in its dark mode");
        // a program's own sheet: one brand colour recolours every mode; its own mode wins
        let mine = Theme::parse("@import \"phai:light\";
:root { --brand: #2563eb; }
:root.dark { --text: #ffffee; }").unwrap();
        let b = Query { kind: "button", classes: &["primary"], id: None, state: State::default() };
        assert_eq!(mine.style(&b).background, Some(Color::rgb(0x25, 0x63, 0xeb)));
        let mine_dark = mine.in_mode("dark");
        assert_eq!(mine_dark.var("--text").as_deref(), Some("#ffffee"));
        assert_eq!(mine_dark.var("--accent").as_deref(), Some(step(Color::rgb(0x25, 0x63, 0xeb), 0.22).hex().as_str()));
        assert_eq!(mine_dark.var("--surface").as_deref(), Some("#202020"));
        // a mode's mistake is found when the sheet is read, not when the mode is chosen
        let e = Theme::parse(":root { --a: #fff; }
:root.dark { --a: var(--nothing); }
label { color: var(--a); }").unwrap_err();
        assert!(e.message.contains(":root.dark"), "{e}");
        assert!(Theme::parse(":root.dark { color: red; }").is_err(), "only --variables in a mode");
        assert!(Theme::parse(":root.dark.big { --a: #fff; }").is_err());
        use standard::Concern;
        let sepia = Theme::parse(":root { --surface: #fff; }
:root.sepia { --surface: #f4ecd8; }").unwrap();
        assert!(sepia.check().iter().any(|w| w.concern == Concern::Mode("sepia".into())));
        // every mode of the standard sheet keeps the standard, words readable
        for m in light.modes() {
            assert_eq!(light.in_mode(m).check(), Vec::new(), "{m}");
        }
    }

    /// The variants table: every intent, look and size has a look for buttons in the standard
    /// sheet, and they join - `button.danger.outline.sm`.
    #[test]
    fn the_variants_table_is_full_and_joins() {
        assert_eq!(Theme::light().gaps(), Vec::<String>::new());
        assert_eq!(Theme::parse("button { color: red; }
button.primary { color: blue; }").unwrap().gaps().len(), standard::INTENTS.len() + standard::LOOKS.len() + standard::SIZES.len() - 1);
        let t = Theme::light();
        let st = |classes: &[&str], state: State| t.style(&Query { kind: "button", classes, id: None, state });
        let red = t.var_color("--danger");
        assert_eq!(st(&["danger"], State::default()).background, red, "an intent alone is solid");
        let outline = st(&["danger", "outline", "sm"], State::default());
        assert_eq!((outline.border_color, outline.background), (red, t.var_color("--raised")));
        assert_eq!(outline.color, t.var_color("--danger-text"));
        assert_eq!(outline.font_size, Some(8));
        assert_eq!(outline.border_radius, Some(3));
        let hover = st(&["outline", "danger"], State { hover: true, ..State::default() });
        assert_eq!(hover.background, t.var_color("--danger-tint"), "the outline's hover, in red");
        assert_eq!(st(&["outline"], State::default()).border_color, t.var_color("--accent"), "a look alone is the accent's");
        let off = st(&["success", "soft"], State { disabled: true, ..State::default() });
        assert_eq!(off.background, t.var_color("--disabled-bg"));
        assert_eq!(st(&["ghost"], State::default()).background, Some(Color::TRANSPARENT));
        assert!(st(&["glass", "info"], State::default()).background.is_some_and(|c| c.a < 255));
        // other kinds take an intent too
        let e = t.style(&Query { kind: "edit", classes: &["danger"], id: None, state: State::default() });
        assert_eq!(e.border_color, red, "a wrong entry's edge");
        // and the web gets the shades a browser cannot work out
        let css = t.worked_out_css();
        assert!(css.starts_with(":root {") && css.contains("--danger-tint:") && css.contains(":root.dark {") && css.contains(":root.contrast {"), "{css}");
        assert!(!css.lines().next().unwrap().contains("--surface:"), "what the sheet gives is not written again");
    }


    /// A theme that says `color-scheme: light dark` follows the computer: dark when it is dark,
    /// back when it is light, high contrast in its contrast mode; one that does not stays as drawn.
    #[test]
    fn a_theme_that_says_so_follows_the_computer() {
        let follows = Theme::parse("@import \"phai:light\";\n:root { color-scheme: light dark; --brand: #2563eb; }").unwrap();
        let stays = Theme::parse("@import \"phai:light\";\n:root { --brand: #2563eb; }").unwrap();
        assert!(follows.follows_computer() && !stays.follows_computer());
        assert!(!Theme::parse(":root { color-scheme: light; }").unwrap().follows_computer());
        // one mode only, as CSS means it: a pack's dark mode always, on Windows and the web
        let dark = Theme::parse("@import \"phai:light\";\n:root { color-scheme: dark; --brand: #2563eb; }").unwrap();
        assert!(!dark.follows_computer());
        assert_eq!(dark.fixed_mode(), Some("dark"));
        assert_eq!(dark.var_color("--surface"), Theme::dark().var_color("--surface"));
        assert_eq!(dark.for_computer().var_color("--surface"), Theme::dark().var_color("--surface"), "the computer's mode does not move it");
        assert!(dark.computer_css().starts_with(":root { ") && dark.computer_css().contains("--surface: #202020;"), "{}", dark.computer_css());
        assert_eq!(Theme::parse(":root { color-scheme: dark; }").unwrap().fixed_mode(), None, "no dark mode to be in");
        assert!(Theme::parse(":root.dark { color-scheme: dark; }").is_err(), "said once, in :root");
        assert_eq!(follows.check(), Vec::new(), "color-scheme is not a variable outside the standard");
        // the computer's mode, as a platform says it (one test, as it is the whole program's)
        let window = 0x5eed_isize;
        set_for_window(window, Some(follows.clone()));
        assert!(set_computer_mode(Some("dark")));
        assert!(!set_computer_mode(Some("dark")), "said again: nothing to do");
        assert_eq!(window_theme(window).unwrap().mode(), Some("dark"));
        assert_eq!(stays.for_computer().mode(), None);
        set_computer_mode(Some("contrast"));
        assert_eq!(window_theme(window).unwrap().mode(), Some("contrast"));
        assert_eq!(window_theme(window).unwrap().var("--surface").as_deref(), Some("#000000"));
        set_computer_mode(None);
        assert_eq!(window_theme(window).unwrap().mode(), None);
        // a person's choice stays whatever the computer says
        set_for_window(window, Some(follows.choose_mode(Some("dark"))));
        set_computer_mode(Some("contrast"));
        assert_eq!(window_theme(window).unwrap().mode(), Some("dark"));
        assert_eq!(follows.choose_mode(None).mode(), Some("contrast"), "chosen back: the computer's again");
        set_computer_mode(None);
        set_for_window(window, None);
        // a web page asks its browser
        let css = follows.computer_css();
        assert!(css.contains("@media (prefers-color-scheme: dark) { :root {") && css.contains("--surface: #202020;") && css.contains("(prefers-contrast: more)"), "{css}");
        assert!(stays.computer_css().is_empty());
    }

}
