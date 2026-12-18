//! Outlines at instances of variable fonts (gvar) against skrifa's (unhinted, font units), kept in
//! tests/var-outlines: VarVert-glyf.ttf's (ours, made by tests/var-vertical/make.py) as text, Cascadia
//! Code's (OFL, on Windows 11; the test passes over it elsewhere) as a hash of each glyph's text.
//! Written by a scratch program with skrifa 0.49 (`DrawSettings::unhinted(Size::unscaled(), ..)`),
//! the glyphs in the same text: `M x y`, `L x y`, `Q a b x y`, `Z`.

use phai_font::{Cmd, Font};
use std::path::Path;

fn text(cmds: &[Cmd]) -> String {
    let n = |v: f32| if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") };
    cmds.iter()
        .map(|c| match *c {
            Cmd::Move(x, y) => format!("M{} {}", n(x), n(y)),
            Cmd::Line(x, y) => format!("L{} {}", n(x), n(y)),
            Cmd::Quad(a, b, x, y) => format!("Q{} {} {} {}", n(a), n(b), n(x), n(y)),
            Cmd::Cubic(a, b, c, d, x, y) => format!("C{} {} {} {} {} {}", n(a), n(b), n(c), n(d), n(x), n(y)),
            Cmd::Close => "Z".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Every glyph of every instance in `reference` against the font's own; the glyphs that differ.
fn compare(font: &Path, reference: &Path, hashed: bool) -> Vec<String> {
    let data = std::fs::read(font).unwrap();
    let mut f = Font::parse(data).unwrap();
    let mut wrong = vec![];
    let mut inst = String::new();
    let mut seen = 0;
    for line in std::fs::read_to_string(reference).unwrap().lines() {
        if let Some(i) = line.strip_prefix("instance ") {
            inst = i.to_string();
            let user: Vec<([u8; 4], f32)> = inst
                .split(',')
                .map(|kv| {
                    let (k, v) = kv.split_once('=').unwrap();
                    let mut t = [b' '; 4];
                    t[..k.len()].copy_from_slice(k.as_bytes());
                    (t, v.parse().unwrap())
                })
                .collect();
            f.set_variations(&user);
            assert!(!f.coords().is_empty() || inst.contains("400"), "{inst}: no instance");
            continue;
        }
        let (g, want) = line.split_once(' ').unwrap();
        let ours = text(&f.outline(g.parse().unwrap()));
        let got = if hashed { format!("{:016x}", fnv(&ours)) } else { ours };
        seen += 1;
        if got != want {
            wrong.push(format!("{inst} glyph {g}: {got} (skrifa {want})"));
        }
    }
    assert!(seen > 0);
    wrong
}

#[test]
fn outlines_at_instances_are_skrifas() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let wrong = compare(&here.join("var-vertical/VarVert-glyf.ttf"), &here.join("var-outlines/varvert-glyf.skrifa.txt"), false);
    assert!(wrong.is_empty(), "{wrong:#?}");
    let cascadia = Path::new("C:/Windows/Fonts/CascadiaCode.ttf");
    if cascadia.exists() {
        let wrong = compare(cascadia, &here.join("var-outlines/cascadia-code.skrifa.txt"), true);
        assert!(wrong.is_empty(), "{} of 5,319 differ: {:#?}", wrong.len(), &wrong[..wrong.len().min(5)]);
    }
}
