use super::*;

fn icon(body: &str) -> Result<Icon, Vec<Problem>> {
    read(&format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">\n{body}\n</svg>\n"), Kind::Icon)
}

#[test]
fn the_subset_is_read() {
    let i = icon("<g transform=\"translate(1 2)\"><circle cx=\"12\" cy=\"12\" r=\"9\"/></g>\n<rect x=\"3\" y=\"3\" width=\"18\" height=\"18\" rx=\"4\"/><path d=\"M8 12l3 3 5-6\"/><line x1=\"1\" y1=\"1\" x2=\"2\" y2=\"2\"/><polygon points=\"1,1 2,1 2,2\"/>").unwrap();
    assert_eq!(i.view, [0.0, 0.0, 24.0, 24.0]);
    assert_eq!(i.shapes.len(), 5);
    assert_eq!(i.shapes[0].style.transform, [1.0, 0.0, 0.0, 1.0, 1.0, 2.0]);
    assert_eq!((i.shapes[0].style.fill, i.shapes[0].style.stroke, i.shapes[0].style.width), (Paint::None, Paint::Current, 2.0));
    assert_eq!(i.shapes[1].subs[0].segs.len(), 8, "a rounded rect: 4 sides and 4 corners");
}

#[test]
fn everything_else_is_refused_with_its_line() {
    let bad = [
        ("<text x=\"1\"/>", "<text>"),
        ("<path d=\"M0 0\" style=\"fill:red\"/>", "style"),
        ("<path d=\"M0 0\" fill=\"#ff0000\"/>", "currentColor"),
        ("<linearGradient id=\"g\"/>", "<linearGradient>"),
        ("<path d=\"M0 0\" stroke-linejoin=\"miter\"/>", "join round"),
        ("<image href=\"x.png\"/>", "<image>"),
        ("<use href=\"#a\"/>", "<use>"),
        ("<path d=\"M0 0 Q\"/>", "d:"),
        ("<path d=\"M0 0\" transform=\"skewX(10)\"/>", "skewX"),
        ("<circle cx=\"a\" r=\"1\"/>", "cx="),
    ];
    for (body, says) in bad {
        let p = icon(&format!("<g/>\n{body}")).unwrap_err();
        assert_eq!(p[0].line, 3, "{body}");
        assert!(p[0].message.contains(says), "{body}: {}", p[0].message);
    }
    assert!(read("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path d=\"M0 0\" fill=\"#17804a\"/></svg>", Kind::Mark).is_ok(), "the mark may use a fixed colour");
    assert!(read("<svg><path d=\"M0 0\"/></svg>", Kind::Icon).unwrap_err()[0].message.contains("viewBox"));
    assert!(read("<svg viewBox=\"0 0 24 24\" onload=\"x()\"/>", Kind::Icon).is_err());
}

#[test]
fn transforms_compose() {
    let m = transform("translate(10 0) scale(2)").unwrap();
    // scale first, then translate: (1,1) -> (2,2) -> (12,2)
    assert_eq!((m[0] + m[2] + m[4], m[1] + m[3] + m[5]), (12.0, 2.0));
    let r = transform("rotate(90 12 12)").unwrap();
    let p = (r[0] * 12.0 + r[2] * 2.0 + r[4], r[1] * 12.0 + r[3] * 2.0 + r[5]);
    assert!((p.0 - 22.0).abs() < 1e-9 && (p.1 - 12.0).abs() < 1e-9, "{p:?}");
}

#[test]
fn drawing_a_square_and_a_ring() {
    let sq = read("<svg viewBox=\"0 0 4 4\"><rect x=\"1\" y=\"1\" width=\"2\" height=\"2\"/></svg>", Kind::Icon).unwrap();
    let img = draw::draw(&sq, 4, 4, (0, 0, 0));
    let a: Vec<u8> = (0..16).map(|i| img.alpha(i % 4, i / 4)).collect();
    assert_eq!(a, [0, 0, 0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0], "a square on whole pixels covers exactly them");
    let half = read("<svg viewBox=\"0 0 4 4\"><rect x=\"1.5\" y=\"1\" width=\"1\" height=\"2\"/></svg>", Kind::Icon).unwrap();
    let img = draw::draw(&half, 4, 4, (0, 0, 0));
    assert_eq!((img.alpha(1, 1), img.alpha(2, 1)), (128, 128), "half a pixel covered is half alpha");
    // a ring by even-odd: the middle stays empty
    let ring = read("<svg viewBox=\"0 0 10 10\"><path fill-rule=\"evenodd\" d=\"M0 0h10v10H0z M3 3h4v4H3z\"/></svg>", Kind::Icon).unwrap();
    let img = draw::draw(&ring, 10, 10, (0, 0, 0));
    assert_eq!((img.alpha(1, 1), img.alpha(5, 5)), (255, 0));
    // the same with non-zero and both drawn the same way: the middle is filled
    let solid = read("<svg viewBox=\"0 0 10 10\"><path d=\"M0 0h10v10H0z M3 3h4v4H3z\"/></svg>", Kind::Icon).unwrap();
    assert_eq!(draw::draw(&solid, 10, 10, (0, 0, 0)).alpha(5, 5), 255);
}

#[test]
fn strokes_cover_their_width() {
    // a 2-unit line along y = 5 from x = 2 to 8, butt ends: rows 4 and 5, columns 2..8
    let l = read("<svg viewBox=\"0 0 10 10\"><line x1=\"2\" y1=\"5\" x2=\"8\" y2=\"5\" stroke=\"currentColor\" stroke-width=\"2\"/></svg>", Kind::Icon).unwrap();
    let img = draw::draw(&l, 10, 10, (0, 0, 0));
    assert_eq!((img.alpha(2, 4), img.alpha(7, 5), img.alpha(1, 5), img.alpha(8, 5), img.alpha(5, 3)), (255, 255, 0, 0, 0));
    // round ends reach one radius further
    let r = read("<svg viewBox=\"0 0 10 10\"><line x1=\"2\" y1=\"5\" x2=\"8\" y2=\"5\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\"/></svg>", Kind::Icon).unwrap();
    let img = draw::draw(&r, 10, 10, (0, 0, 0));
    assert!(img.alpha(1, 4) > 100 && img.alpha(8, 5) > 100);
    // a circle: pi r^2 within 1%
    let c = read("<svg viewBox=\"0 0 100 100\"><circle cx=\"50\" cy=\"50\" r=\"40\"/></svg>", Kind::Icon).unwrap();
    let img = draw::draw(&c, 100, 100, (0, 0, 0));
    let sum: f64 = (0..100 * 100).map(|i| img.alpha(i % 100, i / 100) as f64 / 255.0).sum();
    assert!((sum / (std::f64::consts::PI * 1600.0) - 1.0).abs() < 0.01, "{sum}");
}

/// The files in the repository: every icon passes, has a 16 px file and a Thai name.
#[test]
fn every_file_in_assets() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let names = std::fs::read_to_string(root.join("icons/names.txt")).unwrap();
    let names: Vec<(&str, &str)> = names.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(|l| l.split_once('=').map(|(a, b)| (a.trim(), b.trim())).unwrap()).collect();
    assert!(names.len() >= 27, "the Server round of docs/icons.md 3");
    for (name, thai) in &names {
        assert!(thai.chars().any(|c| ('\u{0e00}'..='\u{0e7f}').contains(&c)), "{name} has a Thai name");
        for (file, view) in [(format!("icons/{name}.svg"), 24.0), (format!("icons/16/{name}.svg"), 16.0)] {
            let text = std::fs::read_to_string(root.join(&file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            match read(&text, Kind::Icon) {
                Ok(i) => assert_eq!(i.view, [0.0, 0.0, view, view], "{file}"),
                Err(p) => panic!("{file}: {}", p.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; ")),
            }
        }
    }
    for f in std::fs::read_dir(root.join("icons")).unwrap().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if let Some(stem) = n.strip_suffix(".svg") {
            assert!(names.iter().any(|(m, _)| *m == stem), "{n} has a name in names.txt");
        }
    }
    for f in ["web", "mail", "window", "settings", "install", "files", "photos", "media", "calc", "text", "office", "terminal"] {
        let text = std::fs::read_to_string(root.join("apps").join(format!("{f}.svg"))).unwrap();
        read(&text, Kind::Mark).unwrap_or_else(|p| panic!("apps/{f}.svg: {p:?}"));
    }
    for f in ["bamboo.svg", "bamboo-16.svg", "favicon.svg"] {
        let text = std::fs::read_to_string(root.join("mark").join(f)).unwrap();
        read(&text, Kind::Mark).unwrap_or_else(|p| panic!("mark/{f}: {p:?}"));
    }
}
