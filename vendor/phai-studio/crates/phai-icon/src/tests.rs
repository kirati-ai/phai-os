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
        ("<path d=\"M0 0\" transform=\"skewX(90)\"/>", "skewX"),
        ("<path d=\"M0 0\" transform=\"rotate(1 2)\"/>", "rotate"),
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
    // skewX(45): x moves by y; skewY(45): y moves by x; skewX(-13) leans PHS's letters
    let k = transform("skewX(45)").unwrap();
    assert!(((k[0] * 1.0 + k[2] * 2.0 + k[4]) - 3.0).abs() < 1e-9 && ((k[1] + k[3] * 2.0) - 2.0).abs() < 1e-9, "{k:?}");
    let k = transform("skewY(45)").unwrap();
    assert!(((k[1] * 2.0 + k[3] * 1.0) - 3.0).abs() < 1e-9, "{k:?}");
    let k = transform("skewX(-13)").unwrap();
    assert!((k[2] + 0.2309).abs() < 1e-4, "{k:?}");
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

#[test]
fn a_logo_has_gradients_uses_and_opacities() {
    let logo = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8">
  <defs>
    <linearGradient id="g"><stop offset="0" stop-color="#ff0000"/><stop offset="100%" stop-color="#0000ff"/></linearGradient>
    <linearGradient id="u" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2="8"><stop offset="0" stop-color="#00ff00"/><stop offset="1" stop-color="#00ff00" stop-opacity="0"/></linearGradient>
    <rect id="r" x="0" y="0" width="8" height="2" fill="url(#g)"/>
  </defs>
  <use href="#r"/>
  <use href="#r" y="4" fill-opacity="0.5"/>
  <line x1="1" y1="7" x2="7" y2="7" stroke="url(#u)" stroke-width="1"/>
</svg>"##;
    assert!(read(logo, Kind::Icon).is_err(), "an icon keeps to one colour");
    assert!(read(logo, Kind::Mark).is_err(), "the mark too has no gradients");
    let i = read(logo, Kind::Logo).unwrap();
    assert_eq!((i.shapes.len(), i.gradients.len()), (3, 2), "two uses of one rect, and the line");
    let img = draw::draw(&i, 8, 8, (0, 0, 0));
    let px = |x: usize, y: usize| { let k = (y * 8 + x) * 4; [img.rgba[k], img.rgba[k + 1], img.rgba[k + 2], img.rgba[k + 3]] };
    // red to blue across the rect's own box
    assert!(px(0, 0)[0] > 200 && px(0, 0)[2] < 40, "{:?}", px(0, 0));
    assert!(px(7, 0)[2] > 200 && px(7, 0)[0] < 40, "{:?}", px(7, 0));
    // the second use moved down 4 and half see-through
    assert_eq!(px(3, 2)[3], 0, "between the two");
    assert!((120..=135).contains(&px(3, 4)[3]), "fill-opacity 0.5: {:?}", px(3, 4));
    // a straight line with a gradient in the picture's units is drawn, fading down the picture
    assert!(px(4, 7)[1] > 200 && px(4, 7)[3] > 0 && px(4, 7)[3] < 128, "{:?}", px(4, 7));
}

#[test]
fn a_logo_refuses_what_it_cannot_draw() {
    let p = read(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><use href="#nothing"/><rect width="1" height="1" fill="url(#none)"/></svg>"##, Kind::Logo).unwrap_err();
    assert!(p.iter().any(|p| p.message.contains("use: no element")), "{p:?}");
    assert!(p.iter().any(|p| p.message.contains("no linearGradient")), "{p:?}");
}

#[test]
fn a_logo_blurs_a_soft_shadow() {
    // a dark square blurred under a sharp one, as a logo's soft shadow is drawn
    let logo = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <defs><filter id="soft" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="3"/></filter></defs>
  <g filter="url(#soft)"><rect x="16" y="16" width="32" height="32" fill="#000000"/><rect x="16" y="16" width="32" height="32" fill="#000000"/></g>
  <rect x="40" y="0" width="8" height="8" fill="#ff0000" filter="url(#soft)" transform="scale(1)"/>
</svg>"##;
    let i = read(logo, Kind::Logo).unwrap();
    assert_eq!(i.blurs, vec![3.0, 3.0], "one blur a filter named");
    assert_eq!(i.shapes.iter().map(|s| s.style.layer).collect::<Vec<_>>(), vec![1, 1, 2]);
    let img = draw::draw(&i, 64, 64, (0, 0, 0));
    let a = |x: usize, y: usize| img.alpha(x, y);
    // the middle stays solid, the edge is half, and the blur reaches past it, fading
    assert!(a(32, 32) > 250, "middle {}", a(32, 32));
    assert!((100..=160).contains(&a(16, 32)), "edge {}", a(16, 32));
    assert!(a(12, 32) > 10 && a(12, 32) < a(16, 32), "past the edge {}", a(12, 32));
    assert_eq!(a(2, 32), 0, "far away");
    // the two squares of one layer are blurred together: their overlap is no darker than one (each
    // blurred apart and laid over the other, the edge would be 1 - (1 - 1/2)^2 = 3/4, about 191)
    assert!(a(16, 32) < 170, "two squares blurred apart at the edge {}", a(16, 32));
    // scaled up, the blur scales with the picture: twice the size, the fade twice as wide
    let big = draw::draw(&i, 128, 128, (0, 0, 0));
    assert!((100..=160).contains(&big.alpha(32, 64)), "edge at 2x {}", big.alpha(32, 64));
    assert!(big.alpha(24, 64) > 10, "past the edge at 2x {}", big.alpha(24, 64));
    // what a logo cannot be: a filter of something else, one not there, a blur in a blur
    let bad = |body: &str| read(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8">{body}</svg>"#), Kind::Logo).unwrap_err();
    assert!(bad(r##"<filter id="f"><feOffset dx="1"/></filter><rect width="1" height="1" fill="#000000" filter="url(#f)"/>"##).iter().any(|p| p.message.contains("one feGaussianBlur")));
    assert!(bad(r##"<rect width="1" height="1" fill="#000000" filter="url(#nothing)"/>"##).iter().any(|p| p.message.contains("no filter")));
    assert!(bad(r##"<filter id="f"><feGaussianBlur stdDeviation="1"/></filter><g filter="url(#f)"><rect width="1" height="1" fill="#000000" filter="url(#f)"/></g>"##).iter().any(|p| p.message.contains("inside a filter")));
    assert!(read(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><defs><filter id="f"><feGaussianBlur stdDeviation="1"/></filter></defs><rect width="1" height="1" filter="url(#f)"/></svg>"##, Kind::Icon).is_err(), "an icon has no blur");

}

/// The coverage counted at the spans' ends is the coverage walked pixel by pixel: shapes wide
/// and thin, edges on whole pixels and between them, crossing, outside the window on every
/// side, a hole by each rule, a window not at 0,0.
#[test]
fn coverage_counted_is_coverage_walked() {
    use crate::draw::{cover, fill_at_by_pixel};
    use crate::FillRule;
    let wave: Vec<(f64, f64)> = (0..=120).map(|i| (3.0 + i as f64 * 2.17, 60.0 + 40.0 * (i as f64 / 7.0).sin())).chain([(263.4, 150.0), (3.0, 150.0)]).collect();
    let shapes: Vec<Vec<Vec<(f64, f64)>>> = vec![
        vec![wave],
        vec![vec![(10.0, 10.0), (200.0, 10.0), (200.0, 100.0), (10.0, 100.0)]],
        vec![vec![(10.3, 10.7), (200.6, 12.2), (180.1, 99.9), (12.25, 101.5)]],
        vec![vec![(-50.0, -20.0), (400.0, 30.0), (120.0, 300.0)]],
        vec![vec![(5.0, 5.0), (150.0, 140.0), (150.0, 5.0), (5.0, 140.0)]],
        vec![vec![(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)], vec![(30.5, 30.5), (30.5, 70.5), (70.5, 70.5), (70.5, 30.5)]],
        vec![vec![(40.2, 40.2), (40.8, 40.2), (40.8, 90.0), (40.2, 90.0)], vec![(60.0, 3.1), (61.4, 3.1), (61.4, 3.9)]],
    ];
    for (n, polys) in shapes.iter().enumerate() {
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            for (x, y, w, h) in [(0, 0, 270usize, 160usize), (7, 3, 90, 64), (-20, -10, 300, 200)] {
                let fast = cover(polys, rule, x, y, w, h);
                let mut slow = vec![0f32; w * h];
                fill_at_by_pixel(polys, rule, (x as f64, y as f64), w, h, &mut slow);
                let worst = fast.iter().zip(&slow).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
                assert!(worst < 1e-4, "shape {n} {rule:?} at {x},{y}: {worst}");
            }
        }
    }
}
