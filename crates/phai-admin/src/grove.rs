//! The bamboo grove as one still SVG picture (`/phai/grove.svg`), for a device with no WebGL or
//! no JavaScript: the same scene `glass.js` draws (four depths of culms with nodes and leaves in
//! emerald light), made here once with a fixed seed, so every machine serves the same picture.

/// A small fixed pseudo-random sequence (a linear congruential generator).
struct Seq(u64);

impl Seq {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The picture, 1600 x 1000 units, drawn to cover the screen.
pub fn svg() -> String {
    let mut r = Seq(0x5048_4149);
    let mut s = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1600 1000\" preserveAspectRatio=\"xMidYMid slice\">\
<defs><radialGradient id=\"sky\" cx=\"50%\" cy=\"0%\" r=\"90%\"><stop offset=\"0\" stop-color=\"#0b5a2e\"/><stop offset=\".55\" stop-color=\"#03200f\"/><stop offset=\"1\" stop-color=\"#000\"/></radialGradient>",
    );
    // one round-shading gradient per depth: dark edges, a lit left side
    let shades = [("#06301a", "#0d4a27"), ("#0a3f22", "#16673a"), ("#0d4f2a", "#1f8a4c"), ("#10612f", "#2aa85c")];
    for (i, (dark, light)) in shades.iter().enumerate() {
        s += &format!("<linearGradient id=\"c{i}\" x1=\"0\" x2=\"1\"><stop offset=\"0\" stop-color=\"{dark}\"/><stop offset=\".3\" stop-color=\"{light}\"/><stop offset=\"1\" stop-color=\"{dark}\"/></linearGradient>");
    }
    s += "</defs><rect width=\"1600\" height=\"1000\" fill=\"url(#sky)\"/>";
    for depth in 0..4 {
        let d = depth as f64;
        let (spacing, width) = (150.0 + d * 90.0, 18.0 + d * 16.0);
        let opacity = 0.45 + d * 0.18;
        let mut x = -r.next() * spacing;
        while x < 1650.0 {
            let w = width * (0.7 + 0.6 * r.next());
            if r.next() > 0.2 {
                let node = 150.0 + d * 40.0 + r.next() * 80.0;
                let offset = r.next() * node;
                s += &format!("<g opacity=\"{opacity:.2}\"><rect x=\"{x:.0}\" y=\"-10\" width=\"{w:.0}\" height=\"1020\" fill=\"url(#c{depth})\"/>");
                let mut y = offset;
                while y < 1000.0 {
                    s += &format!("<rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"3\" fill=\"#021208\"/><rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"1.5\" fill=\"#3fd47e\" opacity=\".35\"/>", x - 1.0, y, w + 2.0, x, y - 2.0, w);
                    // leaves from some nodes of the nearer depths
                    if depth > 0 && r.next() > 0.55 {
                        let len = 70.0 + d * 35.0;
                        let side = if r.next() > 0.5 { 1.0 } else { -1.0 };
                        let bx = if side > 0.0 { x + w } else { x };
                        for k in 0..3 {
                            let a = (25.0 + 22.0 * k as f64 + r.next() * 10.0) * side;
                            s += &format!(
                                "<path d=\"M0 0Q{:.0} {:.0} {:.0} 0Q{:.0} {:.0} 0 0z\" fill=\"#1c7a43\" transform=\"translate({bx:.0} {y:.0}) rotate({a:.0})\"/>",
                                len * 0.45 * side,
                                -len * 0.12,
                                len * side,
                                len * 0.45 * side,
                                len * 0.12
                            );
                        }
                    }
                    y += node;
                }
                s += "</g>";
            }
            x += spacing * (0.6 + 0.8 * r.next());
        }
        // fog between the depths
        if depth < 3 {
            s += "<rect width=\"1600\" height=\"1000\" fill=\"#021a0c\" opacity=\".35\"/>";
        }
    }
    s += "<rect width=\"1600\" height=\"1000\" fill=\"#000\" opacity=\".38\"/></svg>";
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_same_picture_every_time() {
        let a = super::svg();
        assert_eq!(a, super::svg());
        assert!(a.starts_with("<svg") && a.ends_with("</svg>") && a.contains("rotate("));
        assert!(a.len() < 120_000, "{} bytes", a.len());
    }
}
