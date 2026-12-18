//! Shapes each line of a words file with phai-font and prints what HarfRust's reference tool prints
//! (one line per word: `word \t gid:cluster:xadv:yadv:xoff:yoff ...`, font units), so the two can be
//! compared line by line; or times the shaping.
//!
//! `cargo run --example shape-words -- FONT WORDS [ltr|rtl|ttb] [index]`
//! - `PHAI_FEATURES="liga=0,-kern,dlig"`: features asked (HarfBuzz's syntax: `tag`, `-tag`, `tag=N`);
//! - `PHAI_LANGUAGE="lo"`: the run's language, BCP 47 as a page gives it (Servo's `lang`);
//! - `PHAI_VARIATIONS="wght=700"`: a variable font's instance;
//! - `PHAI_BENCH=N`: shape every word N times and print the time a word to stderr, nothing else
//!   (built with `--release` to be measured).
//! Each word's script is its own (as Servo's runs), or none for common characters only. A word the
//! shaper would hand to another (`can_shape_with` says no) is marked `\t[no]` after its glyphs.

use phai_font::shaper::{shape_into, can_shape_with, language_tag, script_of, shape, Direction, ShapeOptions};
use phai_font::Font;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("shape-words FONT WORDS [ltr|rtl|ttb] [index]");
        std::process::exit(2);
    }
    let index: u32 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut font = Font::parse_index(std::fs::read(&a[1]).expect("font"), index).expect("a font");
    let vars: Vec<([u8; 4], f32)> = std::env::var("PHAI_VARIATIONS")
        .unwrap_or_default()
        .split(',')
        .filter(|v| !v.is_empty())
        .map(|v| {
            let (t, x) = v.split_once('=').expect("tag=value");
            (tag(t), x.parse().expect("a number"))
        })
        .collect();
    font.set_variations(&vars);
    let words = std::fs::read_to_string(&a[2]).expect("words");
    let direction = match a.get(3).map(|s| s.as_str()) {
        Some("rtl") => Direction::RightToLeft,
        Some("ttb") => Direction::TopToBottom,
        _ => Direction::LeftToRight,
    };
    let features: Vec<([u8; 4], u32)> = std::env::var("PHAI_FEATURES")
        .unwrap_or_default()
        .split(',')
        .filter(|f| !f.is_empty())
        .map(|f| match f.strip_prefix('-') {
            Some(t) => (tag(t), 0),
            None => match f.split_once('=') {
                Some((t, v)) => (tag(t), v.parse().expect("a number")),
                None => (tag(f.trim_start_matches('+')), 1),
            },
        })
        .collect();
    let language = std::env::var("PHAI_LANGUAGE").ok().and_then(|l| language_tag(&l));
    let list: Vec<&str> = words.lines().map(|l| l.trim_end_matches('\r')).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let options = |w: &str| ShapeOptions {
        direction,
        script: Some(script_of(w)).filter(|s| !matches!(s, b"Zyyy" | b"Zinh" | b"Zzzz")),
        language,
        features: &features,
    };
    if let Some(n) = std::env::var("PHAI_BENCH").ok().and_then(|v| v.parse::<usize>().ok()) {
        let opts: Vec<ShapeOptions> = list.iter().map(|w| options(w)).collect();
        // the fastest pass over the list: what other programs on the machine take is left out
        let mut best = f64::MAX;
        let mut out = Vec::new();
        for _ in 0..n {
            let t = std::time::Instant::now();
            for (w, o) in list.iter().zip(&opts) {
                // as Servo shapes run after run: one output vector, reused
                shape_into(&font, w, o, &mut out);
                std::hint::black_box(&out);
            }
            best = best.min(t.elapsed().as_secs_f64());
        }
        eprintln!("phai-font: {:.0} ns per word ({} words, fastest of {n} passes)", best * 1e9 / list.len().max(1) as f64, list.len());
        return;
    }
    for w in list {
        let o = options(w);
        let glyphs: Vec<String> = shape(&font, w, &o)
            .iter()
            .map(|g| format!("{}:{}:{}:{}:{}:{}", g.id, g.cluster, g.x_advance, g.y_advance, g.x_offset, g.y_offset))
            .collect();
        let no = if can_shape_with(&font, &o) { "" } else { "\t[no]" };
        println!("{w}\t{}{no}", glyphs.join(" "));
    }
}

fn tag(t: &str) -> [u8; 4] {
    let mut b = *b"    ";
    for (i, c) in t.bytes().take(4).enumerate() {
        b[i] = c;
    }
    b
}
