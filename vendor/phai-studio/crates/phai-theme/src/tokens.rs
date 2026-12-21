//! A theme's foundation (docs/theme-plan.md 1 and 3; the owner, 2026-12-06: "theme มันน่าจะ advance
//! กว่านี้", "ทำต่อเลย เริ่มจากฐาน"): what a sheet leaves to be worked out from what it gives, and the
//! variants table written once for every intent.
//!
//! - **Tokens in layers.** A theme gives `--brand` and the reader works out its scale, `--brand-50`
//!   to `--brand-900` (hue and saturation kept, lightness stepped), and `--accent` from it (a step
//!   lighter on a dark surface). Each intent colour it gives (`--accent`, `--secondary`, `--danger`,
//!   `--success`, `--warning`, `--info`) brings its shades: `-hover`, `-pressed`, `-tint`,
//!   `-tint-pressed` (the colour laid on the surface), `-text` (words in that colour on the
//!   surface), `-glass` and `-glass-edge` (see-through), and `--on-<intent>` (words on it). What the
//!   sheet gives itself is never replaced, so one `--brand` recolours a whole program and a theme
//!   may still set any shade by hand.
//! - **The variants table.** A rule whose selector has the class `.intent`, or whose values speak of
//!   `var(--intent...)`, is written once and stands for every intent: `button.intent` is
//!   `button.primary`, `button.danger`...; `button.outline` (no `.intent`) is the outline in the
//!   accent and, with each intent's class added, `button.outline.danger`... - so
//!   `button.danger.outline.sm` has a look in every theme that gives `button.outline`.

use crate::{parse_color, resolve_vars, standard, Color};
use std::collections::HashMap;

const WHITE: Color = Color::rgb(255, 255, 255);
const BLACK: Color = Color::rgb(0, 0, 0);

/// The brand scale's steps, and how far each moves the brand's lightness toward 97% (more than 0)
/// or toward 10% (less than 0). 500 is the brand itself.
pub const BRAND_STEPS: [(u16, f32); 10] = [(50, 0.92), (100, 0.82), (200, 0.64), (300, 0.44), (400, 0.22), (500, 0.0), (600, -0.18), (700, -0.36), (800, -0.54), (900, -0.70)];

/// A variable as a colour, its `var()`s read.
fn colour(vars: &HashMap<String, String>, name: &str) -> Option<Color> {
    let raw = vars.get(name)?;
    parse_color(&resolve_vars(raw, vars, 0, 0).ok()?)
}

/// As CSS writes it, with its alpha when it has one.
fn css(c: Color) -> String {
    if c.a == 255 {
        c.hex()
    } else {
        format!("{}{:02x}", c.hex(), c.a)
    }
}

/// A step of `c`'s scale: its lightness moved toward 97% (`f` > 0) or 10% (`f` < 0), its hue and
/// saturation kept.
pub fn step(c: Color, f: f32) -> Color {
    let (h, s, l) = to_hsl(c);
    let l = if f >= 0.0 { l + (0.97 - l) * f } else { l + (0.10 - l) * -f };
    let mut out = from_hsl(h, s, l);
    out.a = c.a;
    out
}

fn to_hsl(c: Color) -> (f32, f32, f32) {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    (h, s.min(1.0), l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> Color {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 % 6 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::rgb(to(r), to(g), to(b))
}

/// Fills in what the sheet leaves to be worked out (never what it gives): the brand's scale and the
/// accent from it, each intent's shades. Light or dark is the surface's: on a dark one hover goes
/// lighter, tints are the colour laid on the dark, and the accent is the brand a step lighter.
pub(crate) fn derive(vars: &mut HashMap<String, String>) {
    fn add(vars: &mut HashMap<String, String>, name: String, c: Color) {
        vars.entry(name).or_insert_with(|| css(c));
    }
    let surface = colour(vars, "--surface").unwrap_or(WHITE);
    let dark = surface.luma() < 110;
    if let Some(b) = colour(vars, "--brand") {
        for (n, f) in BRAND_STEPS {
            add(vars, format!("--brand-{n}"), step(b, f));
        }
        add(vars, "--accent".into(), if dark { step(b, 0.22) } else { b });
    }
    for intent in standard::INTENTS {
        let v = standard::intent_var(intent);
        let Some(c) = colour(vars, &format!("--{v}")) else { continue };
        let (hover, pressed) = if dark { (c.mix(WHITE, 0.10), c.mix(BLACK, 0.15)) } else { (c.mix(BLACK, 0.13), c.mix(BLACK, 0.30)) };
        let (tint, tint_pressed) = if dark { (surface.mix(c, 0.15), surface.mix(c, 0.22)) } else { (surface.mix(c, 0.10), surface.mix(c, 0.20)) };
        // words in the colour, on the surface or its tint: deeper on light, lifted on dark
        let mut text = if dark { c.mix(WHITE, 0.45) } else { pressed };
        if standard::contrast(text, surface) < 4.5 {
            text = if dark { c.mix(WHITE, 0.7) } else { c.mix(BLACK, 0.5) };
        }
        let deep = c.mix(BLACK, 0.8);
        let on = if standard::contrast(WHITE, c) >= standard::contrast(deep, c) { WHITE } else { deep };
        let glass = |a: u8| Color { a, ..c };
        add(vars, format!("--{v}-hover"), hover);
        add(vars, format!("--{v}-pressed"), pressed);
        add(vars, format!("--{v}-tint"), tint);
        add(vars, format!("--{v}-tint-pressed"), tint_pressed);
        add(vars, format!("--{v}-text"), text);
        // a fifth of the colour, and three tenths: Phai OS's drop of water (Look 2), its swell
        add(vars, format!("--{v}-glass"), glass(0x33));
        add(vars, format!("--{v}-glass-edge"), glass(0x4d));
        add(vars, format!("--on-{v}"), on);
    }
}

/// Where a selector has the placeholder class `.intent` (not `.intention`), as a byte offset.
fn placeholder(sel: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = sel[from..].find(".intent") {
        let at = from + i;
        let after = sel[at + 7..].chars().next();
        if after.is_none_or(|c| matches!(c, '.' | '#' | ':')) {
            return Some(at);
        }
        from = at + 7;
    }
    None
}

/// One selector for one intent: its `.intent` that intent's class, or the class added (before its
/// states, as a person writes it).
fn for_intent(sel: &str, intent: &str) -> String {
    match placeholder(sel) {
        Some(at) => format!("{}.{intent}{}", &sel[..at], &sel[at + 7..]),
        None => match sel.find(':') {
            Some(at) => format!("{}.{intent}{}", &sel[..at], &sel[at..]),
            None => format!("{sel}.{intent}"),
        },
    }
}

/// A rule's declarations for one intent: `var(--intent)` that intent's colour, `var(--on-intent)`
/// the words on it.
fn body_for(body: &str, var: &str) -> String {
    body.replace("--on-intent", &format!("--on-{var}")).replace("--intent", &format!("--{var}"))
}

/// The rules one block stands for, when it speaks of intents (None when it does not): for its
/// selectors with no `.intent`, the block itself in the accent; then each intent's copy.
pub(crate) fn expand(selectors: &str, body: &str) -> Option<Vec<(String, String)>> {
    let list: Vec<&str> = selectors.split(',').map(str::trim).collect();
    if !body.contains("--intent") && !list.iter().any(|s| placeholder(s).is_some()) {
        return None;
    }
    let mut out = Vec::new();
    let plain: Vec<&str> = list.iter().copied().filter(|s| placeholder(s).is_none()).collect();
    if !plain.is_empty() {
        out.push((plain.join(", "), body_for(body, "accent")));
    }
    for intent in standard::INTENTS {
        let sels: Vec<String> = list.iter().map(|s| for_intent(s, intent)).collect();
        out.push((sels.join(", "), body_for(body, standard::intent_var(intent))));
    }
    Some(out)
}

/// A whole sheet's text with every block that speaks of intents written out, one block for each:
/// for what reads a theme as text, as the web's CSS does. Blocks that nest (`@keyframes`) and
/// at-rules are left as they are; so are comments' insides, which the caller takes out first.
pub fn expand_intents(css: &str) -> String {
    let mut out = String::with_capacity(css.len() * 2);
    let mut rest = css;
    while let Some(open) = rest.find('{') {
        let head = &rest[..open];
        // the block's end: the brace that closes what it opened
        let mut depth = 0;
        let mut close = None;
        for (k, ch) in rest[open..].char_indices() {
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
        let Some(close) = close else { break };
        let body = &rest[open + 1..close];
        // what comes before the selectors (a `}` of an earlier at-rule, spaces) is kept
        let start = head.rfind([';', '}']).map(|i| i + 1).unwrap_or(0);
        let sel = head[start..].trim();
        let blocks = if sel.starts_with('@') || body.contains('{') { None } else { expand(sel, body) };
        match blocks {
            Some(blocks) => {
                out.push_str(&head[..start]);
                for (s, b) in blocks {
                    out.push_str(&format!("\n{s} {{{b}}}"));
                }
            }
            None => out.push_str(&rest[..=close]),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brand_scale_keeps_its_hue_and_steps_its_lightness() {
        let b = Color::rgb(0x12, 0x85, 0x5f);
        assert_eq!(step(b, 0.0), b, "500 is the brand");
        let lights: Vec<u8> = BRAND_STEPS.iter().map(|(_, f)| step(b, *f).luma()).collect();
        assert!(lights.windows(2).all(|w| w[0] > w[1]), "50 lightest, 900 darkest: {lights:?}");
        let (h, _, _) = to_hsl(step(b, 0.64));
        assert!((h - to_hsl(b).0).abs() < 2.0, "the same green");
        for c in [Color::rgb(255, 255, 255), Color::rgb(0, 0, 0), Color::rgb(220, 38, 38), Color::rgb(0x25, 0x63, 0xeb)] {
            assert!((step(c, 0.0).luma() as i32 - c.luma() as i32).abs() <= 1, "{c:?} comes back");
        }
    }

    #[test]
    fn shades_are_worked_out_but_never_over_what_is_given() {
        let mut v: HashMap<String, String> = [("--brand", "#12855f"), ("--surface", "#ffffff"), ("--danger", "#c42b1c"), ("--danger-hover", "#ff0000")].into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        derive(&mut v);
        assert_eq!(v["--accent"], "#12855f", "on a light surface the accent is the brand");
        assert_eq!(v["--brand-500"], "#12855f");
        assert_eq!(v["--accent-tint"], "#e7f3ef", "the old hand-made tint, worked out");
        assert_eq!(v["--accent-tint-pressed"], "#d0e7df");
        assert_eq!(v["--on-accent"], "#ffffff");
        assert_eq!(v["--danger-hover"], "#ff0000", "given, kept");
        assert!(v.contains_key("--danger-glass") && v["--danger-glass"].len() == 9, "see-through: #rrggbbaa");
        assert!(!v.contains_key("--success-tint"), "no --success given, nothing made up");
        // dark: the accent a step lighter, hover lighter, words dark on it
        let mut d: HashMap<String, String> = [("--brand", "#12855f"), ("--surface", "#202020")].into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        derive(&mut d);
        let accent = parse_color(&d["--accent"]).unwrap();
        assert!(accent.luma() > Color::rgb(0x12, 0x85, 0x5f).luma());
        assert!(parse_color(&d["--accent-hover"]).unwrap().luma() > accent.luma());
        assert!(parse_color(&d["--on-accent"]).unwrap().luma() < 60);
        assert!(standard::contrast(parse_color(&d["--accent-text"]).unwrap(), Color::rgb(0x20, 0x20, 0x20)) >= 4.5);
    }

    #[test]
    fn one_rule_stands_for_every_intent() {
        let got = expand("button.intent, button.solid", " background: var(--intent); color: var(--on-intent); ").unwrap();
        assert_eq!(got[0], ("button.solid".into(), " background: var(--accent); color: var(--on-accent); ".into()));
        assert_eq!(got[1].0, "button.primary, button.solid.primary");
        assert_eq!(got[3], ("button.danger, button.solid.danger".into(), " background: var(--danger); color: var(--on-danger); ".into()));
        assert_eq!(got.len(), 1 + standard::INTENTS.len());
        let hover = expand("button.outline:hover", "background: var(--intent-tint);").unwrap();
        assert_eq!(hover[0].0, "button.outline:hover");
        assert_eq!(hover[4], ("button.outline.success:hover".into(), "background: var(--success-tint);".into()));
        assert!(expand("button.intention", "color: red;").is_none() && expand("button", "color: var(--accent);").is_none());
        let text = expand_intents(":root { --a: #fff; }\nbutton.intent { color: var(--on-intent); }\n@keyframes k { from { color: red; } }\nlabel { color: red; }");
        assert!(text.contains("button.warning { color: var(--on-warning); }") && text.contains("@keyframes k { from { color: red; } }") && text.contains(":root { --a: #fff; }") && text.contains("label { color: red; }"), "{text}");
        assert!(!text.contains(".intent"));
    }
}
