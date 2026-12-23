//! The bamboo grove as one still SVG picture (`/phai/grove.svg`), for a device with no WebGL or
//! no JavaScript: the same scene `glass.js` draws (four depths of culms with soft optical blur in
//! the distance, sharp rim-lit stalks in front, nodes, arching leaves, layered mist, and diagonal
//! sunbeams through emerald dusk), made here once with a fixed seed so every machine serves the
//! same picture.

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
    let mut s = String::with_capacity(32_000);
    s += "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1600 1000\" preserveAspectRatio=\"xMidYMid slice\">\
<defs>\
<linearGradient id=\"sky\" x1=\"0\" y1=\"0\" x2=\".3\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"#072e19\"/>\
<stop offset=\".4\" stop-color=\"#03180c\"/>\
<stop offset=\"1\" stop-color=\"#010804\"/>\
</linearGradient>\
<radialGradient id=\"sun\" cx=\"24%\" cy=\"6%\" r=\"68%\">\
<stop offset=\"0\" stop-color=\"#6affb2\" stop-opacity=\".40\"/>\
<stop offset=\".28\" stop-color=\"#1fb866\" stop-opacity=\".24\"/>\
<stop offset=\".62\" stop-color=\"#094d28\" stop-opacity=\".12\"/>\
<stop offset=\"1\" stop-color=\"#000\" stop-opacity=\"0\"/>\
</radialGradient>\
<radialGradient id=\"sun2\" cx=\"78%\" cy=\"88%\" r=\"56%\">\
<stop offset=\"0\" stop-color=\"#158f4d\" stop-opacity=\".22\"/>\
<stop offset=\"1\" stop-color=\"#000\" stop-opacity=\"0\"/>\
</radialGradient>\
<linearGradient id=\"ray\" x1=\"0\" y1=\"0\" x2=\".45\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"#9effca\" stop-opacity=\".22\"/>\
<stop offset=\".38\" stop-color=\"#3eff99\" stop-opacity=\".10\"/>\
<stop offset=\"1\" stop-color=\"#0a3d20\" stop-opacity=\"0\"/>\
</linearGradient>\
<linearGradient id=\"raySoft\" x1=\"0\" y1=\"0\" x2=\".35\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"#85ffbc\" stop-opacity=\".12\"/>\
<stop offset=\".5\" stop-color=\"#23c76f\" stop-opacity=\".05\"/>\
<stop offset=\"1\" stop-color=\"#08301a\" stop-opacity=\"0\"/>\
</linearGradient>\
<linearGradient id=\"mist0\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"#052915\" stop-opacity=\"0\"/>\
<stop offset=\".55\" stop-color=\"#0a4224\" stop-opacity=\".36\"/>\
<stop offset=\"1\" stop-color=\"#041d0f\" stop-opacity=\".52\"/>\
</linearGradient>\
<linearGradient id=\"mist1\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"#042111\" stop-opacity=\"0\"/>\
<stop offset=\".62\" stop-color=\"#07321b\" stop-opacity=\".32\"/>\
<stop offset=\"1\" stop-color=\"#021209\" stop-opacity=\".55\"/>\
</linearGradient>\
<linearGradient id=\"vig\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"#000\" stop-opacity=\".20\"/>\
<stop offset=\".45\" stop-color=\"#000\" stop-opacity=\".18\"/>\
<stop offset=\"1\" stop-color=\"#000\" stop-opacity=\".62\"/>\
</linearGradient>\
<radialGradient id=\"edge\" cx=\"50%\" cy=\"46%\" r=\"68%\">\
<stop offset=\".38\" stop-color=\"#000\" stop-opacity=\"0\"/>\
<stop offset=\"1\" stop-color=\"#000\" stop-opacity=\".55\"/>\
</radialGradient>\
<linearGradient id=\"c0\" x1=\"0\" x2=\"1\">\
<stop offset=\"0\" stop-color=\"#07361d\" stop-opacity=\"0\"/>\
<stop offset=\".22\" stop-color=\"#0c4f2b\" stop-opacity=\".55\"/>\
<stop offset=\".42\" stop-color=\"#167540\" stop-opacity=\".78\"/>\
<stop offset=\".76\" stop-color=\"#093d20\" stop-opacity=\".58\"/>\
<stop offset=\"1\" stop-color=\"#042112\" stop-opacity=\"0\"/>\
</linearGradient>\
<linearGradient id=\"c1\" x1=\"0\" x2=\"1\">\
<stop offset=\"0\" stop-color=\"#073019\" stop-opacity=\"0\"/>\
<stop offset=\".12\" stop-color=\"#126135\" stop-opacity=\".88\"/>\
<stop offset=\".28\" stop-color=\"#238f52\" stop-opacity=\".96\"/>\
<stop offset=\".58\" stop-color=\"#0f522d\" stop-opacity=\".92\"/>\
<stop offset=\".86\" stop-color=\"#072b17\" stop-opacity=\".82\"/>\
<stop offset=\"1\" stop-color=\"#041a0e\" stop-opacity=\"0\"/>\
</linearGradient>\
<linearGradient id=\"c2\" x1=\"0\" x2=\"1\">\
<stop offset=\"0\" stop-color=\"#062614\"/>\
<stop offset=\".12\" stop-color=\"#248c50\"/>\
<stop offset=\".26\" stop-color=\"#38b56c\"/>\
<stop offset=\".48\" stop-color=\"#156638\"/>\
<stop offset=\".78\" stop-color=\"#083019\"/>\
<stop offset=\".94\" stop-color=\"#0d4a27\"/>\
<stop offset=\"1\" stop-color=\"#04180d\"/>\
</linearGradient>\
<linearGradient id=\"c3\" x1=\"0\" x2=\"1\">\
<stop offset=\"0\" stop-color=\"#041a0d\"/>\
<stop offset=\".09\" stop-color=\"#2a9c5a\"/>\
<stop offset=\".22\" stop-color=\"#46c97d\"/>\
<stop offset=\".42\" stop-color=\"#145c33\"/>\
<stop offset=\".74\" stop-color=\"#062212\"/>\
<stop offset=\".91\" stop-color=\"#0b3d20\"/>\
<stop offset=\"1\" stop-color=\"#031209\"/>\
</linearGradient>\
<linearGradient id=\"lf2\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\".2\">\
<stop offset=\"0\" stop-color=\"#0e592f\"/>\
<stop offset=\".5\" stop-color=\"#1e8c4c\"/>\
<stop offset=\"1\" stop-color=\"#2fc46e\"/>\
</linearGradient>\
<linearGradient id=\"lf3\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\".2\">\
<stop offset=\"0\" stop-color=\"#093d20\"/>\
<stop offset=\".45\" stop-color=\"#16733d\"/>\
<stop offset=\"1\" stop-color=\"#28ad5f\"/>\
</linearGradient>\
</defs>";

    // Sky + canopy sunlight
    s += "<rect width=\"1600\" height=\"1000\" fill=\"url(#sky)\"/>\
<rect width=\"1600\" height=\"1000\" fill=\"url(#sun)\"/>\
<rect width=\"1600\" height=\"1000\" fill=\"url(#sun2)\"/>";

    // Back canopy diagonal sunbeams
    let rays = [
        "120,-40 310,-40 760,1040 420,1040",
        "390,-40 530,-40 1050,1040 790,1040",
        "680,-40 780,-40 1320,1040 1110,1040",
        "-40,-40 80,-40 420,1040 180,1040",
    ];
    for (i, pts) in rays.iter().enumerate() {
        let g = if i % 2 == 0 { "ray" } else { "raySoft" };
        s += &format!("<polygon points=\"{pts}\" fill=\"url(#{g})\"/>");
    }

    // Four depth layers: far soft/misty -> near sharp framing culms
    for depth in 0..4 {
        let d = depth as f64;
        let (spacing, width) = match depth {
            0 => (95.0, 26.0),
            1 => (150.0, 32.0),
            2 => (240.0, 44.0),
            _ => (340.0, 62.0),
        };
        let opacity = match depth {
            0 => 0.42,
            1 => 0.58,
            2 => 0.78,
            _ => 0.90,
        };
        let mut x = -r.next() * spacing * 0.6;
        while x < 1660.0 {
            let skip = match depth {
                0 => 0.14,
                1 => 0.22,
                2 => 0.30,
                _ => 0.18,
            };
            let is_center = x > 430.0 && x < 1170.0;
            // Keep the center slightly calmer in the hero foreground layer so dashboard cards stay crisp.
            if r.next() > skip && !(depth == 3 && is_center && r.next() < 0.72) {
                let w = width * (0.72 + 0.56 * r.next());
                let tilt = (r.next() - 0.5) * (2.6 + d * 0.9);
                let node = 145.0 + d * 36.0 + r.next() * 75.0;
                let offset = r.next() * node;
                let cx = x + w * 0.5;
                s += &format!(
                    "<g opacity=\"{opacity:.2}\" transform=\"rotate({tilt:.2} {cx:.0} 1000)\"><rect x=\"{x:.0}\" y=\"-40\" width=\"{w:.0}\" height=\"1080\" rx=\"{rx:.1}\" fill=\"url(#c{depth})\"/>",
                    rx = if depth < 2 { w * 0.22 } else { 0.0 }
                );
                let mut y = offset;
                while y < 1020.0 {
                    // Nodes: faint on distant blurred stalks, crisp double-ridge rings on foreground stalks
                    if depth >= 1 {
                        let ring_op = if depth == 1 { 0.32 } else { 0.78 };
                        let hi_op = if depth == 1 { 0.18 } else { 0.42 };
                        s += &format!(
                            "<rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"3.5\" rx=\"1\" fill=\"#021007\" opacity=\"{ring_op:.2}\"/>\
<rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"1.8\" rx=\".8\" fill=\"#66f0a0\" opacity=\"{hi_op:.2}\"/>",
                            x - 1.5,
                            y,
                            w + 3.0,
                            x - 0.5,
                            y - 2.2,
                            w + 1.0
                        );
                    }
                    // Branch twigs and arching bamboo leaf clusters on midground & foreground
                    if depth >= 2 && r.next() > (if depth == 2 { 0.48 } else { 0.36 }) {
                        let side = if x < 800.0 {
                            if r.next() > 0.28 { 1.0 } else { -1.0 }
                        } else if r.next() > 0.28 {
                            -1.0
                        } else {
                            1.0
                        };
                        let bx = if side > 0.0 { x + w - 1.0 } else { x + 1.0 };
                        let twig_len = 56.0 + d * 28.0 + r.next() * 34.0;
                        let twig_dy = -18.0 - r.next() * 32.0;
                        let tx = bx + twig_len * side;
                        let ty = y + twig_dy;
                        s += &format!(
                            "<path d=\"M{bx:.0} {y:.0}Q{:.0} {:.0} {tx:.0} {ty:.0}\" fill=\"none\" stroke=\"#0f4d29\" stroke-width=\"{:.1}\" stroke-linecap=\"round\" opacity=\".8\"/>",
                            bx + twig_len * 0.45 * side,
                            y + twig_dy * 0.15,
                            if depth == 3 { 2.2 } else { 1.5 }
                        );
                        let lf = if depth == 3 { "lf3" } else { "lf2" };
                        let leaves = if depth == 3 { 4 } else { 3 };
                        for k in 0..leaves {
                            let len = 68.0 + d * 24.0 + r.next() * 32.0;
                            let thick = len * (0.09 + 0.03 * r.next());
                            let base_a = match k {
                                0 => 18.0,
                                1 => 46.0,
                                2 => 74.0,
                                _ => -8.0,
                            };
                            let a = (base_a + r.next() * 14.0 - 7.0) * side;
                            let lx = bx + twig_len * (0.45 + 0.18 * k as f64).min(1.0) * side;
                            let ly = y + twig_dy * (0.42 + 0.18 * k as f64).min(1.0);
                            s += &format!(
                                "<path d=\"M0 0Q{:.0} {:.0} {:.0} {:.0}Q{:.0} {:.0} 0 0z\" fill=\"url(#{lf})\" opacity=\"{:.2}\" transform=\"translate({lx:.0} {ly:.0}) rotate({a:.0})\"/>",
                                len * 0.42 * side,
                                -thick,
                                len * side,
                                len * 0.12,
                                len * 0.42 * side,
                                thick * 1.15,
                                0.72 + 0.22 * r.next()
                            );
                        }
                    }
                    y += node;
                }
                s += "</g>";
            }
            x += spacing * (0.58 + 0.78 * r.next());
        }

        // Mist & atmospheric haze separating each depth plane
        if depth == 0 {
            s += "<rect width=\"1600\" height=\"1000\" fill=\"url(#mist0)\"/>";
        } else if depth == 1 {
            s += "<rect width=\"1600\" height=\"1000\" fill=\"url(#mist1)\"/>";
            // Mid-depth sunbeam pass over blurred layers
            s += "<polygon points=\"220,-20 380,-20 820,1020 560,1020\" fill=\"url(#raySoft)\"/>";
        } else if depth == 2 {
            s += "<rect y=\"480\" width=\"1600\" height=\"520\" fill=\"url(#mist1)\" opacity=\".65\"/>";
        }
    }

    // Soft glowing sunlit dust/pollen motes drifting through the rays
    for _ in 0..26 {
        let mx = 80.0 + r.next() * 1440.0;
        let my = 60.0 + r.next() * 820.0;
        let mr = 1.2 + r.next() * 3.4;
        let mo = 0.08 + r.next() * 0.22;
        s += &format!("<circle cx=\"{mx:.0}\" cy=\"{my:.0}\" r=\"{mr:.1}\" fill=\"#a8ffd0\" opacity=\"{mo:.2}\"/>");
    }

    // Deep vignette so glass cards and Thai text always read sharply
    s += "<rect width=\"1600\" height=\"1000\" fill=\"url(#vig)\"/>\
<rect width=\"1600\" height=\"1000\" fill=\"url(#edge)\"/></svg>";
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
