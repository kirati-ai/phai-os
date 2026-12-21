//! The site's themes, written from Phai Studio's phai-theme: Phai OS's twelve looks (look::PRESETS, six colour
//! families, each dark and light) and the colours of the theme pack each wears. Run by tools/themes.sh; writes
//! public/themes.css (one `:root[data-look="ID"]` block a theme, in the names v2.css speaks) and public/themes.js
//! (the list the theme picker shows). Nothing here is a colour of its own: each comes from a pack or is mixed from
//! one. It stops (exit 1) when a pair of colours the page puts words on would read below 4.5:1.

use phai_theme::look::{self, FAMILY_NAMES, PRESETS};
use phai_theme::standard::contrast;
use phai_theme::{pack, Color};

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn trip(c: Color) -> String {
    format!("{} {} {}", c.r, c.g, c.b)
}

fn js(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

const WHITE: Color = Color::rgb(255, 255, 255);
const BLACK: Color = Color::rgb(0, 0, 0);

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (css_out, js_out) = match (a.get(1), a.get(2)) {
        (Some(c), Some(j)) => (c.clone(), j.clone()),
        _ => {
            eprintln!("usage: themes OUT.css OUT.js");
            std::process::exit(2);
        }
    };
    let mut css = String::from("/* Phai OS's twelve themes, written by tools/themes.sh from Phai Studio's phai-theme (look::PRESETS and the\n   theme packs they wear): do not edit by hand; change the pack in Studio and run the script again. */\n");
    let mut bad = Vec::new();
    for p in PRESETS.iter() {
        let mode = if p.light { "light" } else { "dark" };
        let t = pack::find(p.pack).unwrap_or_else(|| panic!("{}: no pack {}", p.id, p.pack)).theme().unwrap_or_else(|e| panic!("{}: {e:?}", p.pack)).in_mode(mode);
        let v = |n: &str| t.var_color(n).map(|c| Color { a: 255, ..c }).unwrap_or_else(|| panic!("{} {n}", p.id));
        // the family's dark theme, for the deep colours a light page keeps in its bar and its dark frames
        let dark = look::variant(p.family, false);
        let dt = pack::find(dark.pack).unwrap().theme().unwrap().in_mode("dark");
        let dv = |n: &str| dt.var_color(n).map(|c| Color { a: 255, ..c }).unwrap();
        // the deep accent (white words on it: buttons) is the family's light one; the bright one reads on dark
        let deep_accent = look::variant(p.family, true).accent;
        let (green, hi, link) = if p.light { (deep_accent, v("--accent"), v("--accent-text")) } else { (deep_accent, v("--accent-text"), v("--accent-text")) };
        let (white, light, field, ink, gray) = if p.light { (v("--surface"), v("--canvas"), v("--raised"), v("--text"), v("--muted")) } else { (v("--canvas"), v("--surface"), v("--raised"), v("--text"), v("--muted")) };
        let gray_dark = if p.light { gray } else { gray.mix(ink, 0.3) };
        let dark2 = if p.light { light } else { v("--bar") };
        let canvas = dv("--canvas");
        let deep = canvas.mix(BLACK, 0.45);
        let deep_rgb = canvas.mix(BLACK, 0.6);
        let veil = canvas.mix(dark.accent, 0.25);
        let grad = if p.light { format!("{}, {} 50%, {}", hex(green), hex(green.mix(WHITE, 0.15)), hex(green.mix(BLACK, 0.2))) } else { format!("{}, {} 45%, {}", hex(hi.mix(WHITE, 0.45)), hex(hi), hex(hi.mix(WHITE, 0.75))) };
        let dot = if p.light { format!("radial-gradient(circle at 35% 30%, #fff, {} 50%, {})", hex(green.mix(WHITE, 0.8)), hex(green)) } else { format!("radial-gradient(circle at 35% 30%, {}, {} 55%, {})", hex(hi.mix(WHITE, 0.5)), hex(green), hex(deep)) };
        let welcome = if p.light { light.mix(green, 0.06) } else { deep };
        // the grove and the screens turned to the theme's hue, as phai-display's Tint turns it (CSS's hue-rotate is
        // the same turn about the grey axis); the bamboo's own green is 150
        let turn = (p.hue - 150.0).round();
        let filter = match (turn == 0.0, p.sat < 1.0) {
            (true, false) => "none".to_string(),
            (true, true) => format!("saturate({})", p.sat),
            (false, false) => format!("hue-rotate({turn}deg)"),
            (false, true) => format!("hue-rotate({turn}deg) saturate({})", p.sat),
        };
        css += &format!(
            ":root[data-look=\"{id}\"] {{\n    --green: {g}; --green-hi: {h}; --link: {l}; --hi-rgb: {hr}; --acc-rgb: {ar};\n    --white: {w}; --light: {li}; --dark2: {d2}; --field: {f}; --ink: {i}; --gray: {gr}; --gray-dark: {gd}; --welcome: {we};\n    --deep: {dp}; --deep-rgb: {dr}; --veil-rgb: {vr}; --grad: {grad};\n    --dot: {dot};\n    --shot: {filter}; --grove-turn: {filter}; color-scheme: {mode};\n}}\n",
            id = p.id,
            g = hex(green),
            h = hex(hi),
            l = hex(link),
            hr = trip(hi),
            ar = trip(green),
            w = hex(white),
            li = hex(light),
            d2 = hex(dark2),
            f = hex(field),
            i = hex(ink),
            gr = hex(gray),
            gd = hex(gray_dark),
            we = hex(welcome),
            dp = hex(deep),
            dr = trip(deep_rgb),
            vr = trip(veil),
        );
        // the picker's little grove for this theme
        css += &format!(".looks [data-look=\"{}\"] {{ --dot: {dot}; }}\n", p.id);
        // words the page puts on its grounds
        for (what, fg, bg, least) in [("words on the page", ink, white, 4.5), ("words on a chapter", ink, light, 4.5), ("quiet words on the page", gray, white, 4.5), ("quiet words on a chapter", gray, light, 4.5), ("links on the page", link, white, 4.5), ("links on a chapter", link, light, 4.5), ("a button's white words", WHITE, green, 4.5), ("the bright accent on a dark chapter", hi, dark2, 3.0), ("quiet words on a dark chapter", gray_dark, dark2, 4.5)] {
            let c = contrast(fg, bg);
            if c < least {
                bad.push(format!("{}: {what}: {} on {} is {c:.2}:1 (at least {least})", p.id, hex(fg), hex(bg)));
            }
        }
    }
    let mut j = String::from("// Phai OS's twelve themes, written by tools/themes.sh from Phai Studio's phai-theme: do not edit by hand.\nwindow.PHAI_THEMES = {\n  themes: [\n");
    for p in PRESETS.iter() {
        j += &format!("    {{ id: \"{}\", family: \"{}\", light: {}, th: \"{}\", en: \"{}\" }},\n", p.id, p.family, p.light, js(p.th), js(p.en));
    }
    j += "  ],\n  families: [\n";
    for (id, th, en) in FAMILY_NAMES {
        j += &format!("    {{ id: \"{id}\", th: \"{}\", en: \"{}\" }},\n", js(th), js(en));
    }
    // the hours Auto is light, as Phai OS's
    j += &format!("  ],\n  day: [{}, {}]\n}};\n", look::DAY.0, look::DAY.1);
    if !bad.is_empty() {
        for b in &bad {
            eprintln!("{b}");
        }
        std::process::exit(1);
    }
    std::fs::write(&css_out, css).expect("themes.css written");
    std::fs::write(&js_out, j).expect("themes.js written");
    println!("{} themes: {css_out}, {js_out}", PRESETS.len());
}
