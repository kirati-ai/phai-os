//! Phai's cursors (assets/cursors/, 34 drawings in phai-icon's SVG subset with fixed colours): the
//! shapes of Wayland's cursor-shape protocol (wp_cursor_shape_device_v1, the same names as CSS's
//! `cursor`), each with its hotspot written in the file's comment ("hotspot X Y", in its 24 units).
//! Drawn once at the size asked for; `wait` and `progress` also in 12 turned frames (the owner,
//! 2026-12-05: "ทำชุด cursor ของไผ่เลย ให้ครบ").

/// Every cursor's name and file.
pub const FILES: [(&str, &str); 34] = [
    ("alias", include_str!("../../../assets/cursors/alias.svg")),
    ("all-scroll", include_str!("../../../assets/cursors/all-scroll.svg")),
    ("cell", include_str!("../../../assets/cursors/cell.svg")),
    ("col-resize", include_str!("../../../assets/cursors/col-resize.svg")),
    ("context-menu", include_str!("../../../assets/cursors/context-menu.svg")),
    ("copy", include_str!("../../../assets/cursors/copy.svg")),
    ("crosshair", include_str!("../../../assets/cursors/crosshair.svg")),
    ("default", include_str!("../../../assets/cursors/default.svg")),
    ("e-resize", include_str!("../../../assets/cursors/e-resize.svg")),
    ("ew-resize", include_str!("../../../assets/cursors/ew-resize.svg")),
    ("grab", include_str!("../../../assets/cursors/grab.svg")),
    ("grabbing", include_str!("../../../assets/cursors/grabbing.svg")),
    ("help", include_str!("../../../assets/cursors/help.svg")),
    ("move", include_str!("../../../assets/cursors/move.svg")),
    ("n-resize", include_str!("../../../assets/cursors/n-resize.svg")),
    ("ne-resize", include_str!("../../../assets/cursors/ne-resize.svg")),
    ("nesw-resize", include_str!("../../../assets/cursors/nesw-resize.svg")),
    ("no-drop", include_str!("../../../assets/cursors/no-drop.svg")),
    ("not-allowed", include_str!("../../../assets/cursors/not-allowed.svg")),
    ("ns-resize", include_str!("../../../assets/cursors/ns-resize.svg")),
    ("nw-resize", include_str!("../../../assets/cursors/nw-resize.svg")),
    ("nwse-resize", include_str!("../../../assets/cursors/nwse-resize.svg")),
    ("pointer", include_str!("../../../assets/cursors/pointer.svg")),
    ("progress", include_str!("../../../assets/cursors/progress.svg")),
    ("row-resize", include_str!("../../../assets/cursors/row-resize.svg")),
    ("s-resize", include_str!("../../../assets/cursors/s-resize.svg")),
    ("se-resize", include_str!("../../../assets/cursors/se-resize.svg")),
    ("sw-resize", include_str!("../../../assets/cursors/sw-resize.svg")),
    ("text", include_str!("../../../assets/cursors/text.svg")),
    ("vertical-text", include_str!("../../../assets/cursors/vertical-text.svg")),
    ("w-resize", include_str!("../../../assets/cursors/w-resize.svg")),
    ("wait", include_str!("../../../assets/cursors/wait.svg")),
    ("zoom-in", include_str!("../../../assets/cursors/zoom-in.svg")),
    ("zoom-out", include_str!("../../../assets/cursors/zoom-out.svg")),
];

/// The frames of a turning cursor (wait, progress) in one turn.
pub const FRAMES: usize = 12;

/// One cursor drawn: its pixels (premultiplied ARGB), size and hotspot in pixels.
#[derive(Clone)]
pub struct Cursor {
    pub px: Vec<u32>,
    pub w: usize,
    pub h: usize,
    pub hot: (i32, i32),
}

/// The hotspot from a file's comment ("hotspot X Y"), in its 24 units.
pub fn hotspot(svg: &str) -> Option<(f32, f32)> {
    let rest = &svg[svg.find("hotspot ")? + 8..];
    let mut n = rest.split(|c: char| c.is_whitespace() || c == '-').filter(|s| !s.is_empty());
    Some((n.next()?.parse().ok()?, n.next()?.parse().ok()?))
}

/// `name` drawn at `px` (24 units to `px` pixels), turned by `angle` degrees where the file turns
/// a part (its `rotate(0 ...)`), or None if there is no such cursor or it does not read.
pub fn draw(name: &str, px: usize, angle: f32) -> Option<Cursor> {
    let svg = FILES.iter().find(|(n, _)| *n == name)?.1;
    let (hx, hy) = hotspot(svg)?;
    let text = if angle != 0.0 { svg.replacen("rotate(0 ", &format!("rotate({angle} "), 1) } else { svg.to_string() };
    let icon = phai_icon::read(&text, phai_icon::Kind::Mark).ok()?;
    let img = phai_icon::draw::draw(&icon, px, px, (255, 255, 255));
    let k = px as f32 / 24.0;
    let pm = img
        .rgba
        .chunks_exact(4)
        .map(|p| {
            let a = p[3] as u32;
            let m = |c: u8| (c as u32 * a + 127) / 255;
            a << 24 | m(p[0]) << 16 | m(p[1]) << 8 | m(p[2])
        })
        .collect();
    Some(Cursor { px: pm, w: img.width, h: img.height, hot: ((hx * k).round() as i32, (hy * k).round() as i32) })
}

/// Whether `name` turns (has frames).
pub fn turns(name: &str) -> bool {
    name == "wait" || name == "progress"
}

/// Every cursor at `px`: the still ones once, the turning ones in FRAMES frames, by name.
pub fn all(px: usize) -> Vec<(&'static str, Vec<Cursor>)> {
    FILES
        .iter()
        .filter_map(|(n, _)| {
            let frames = if turns(n) { (0..FRAMES).map(|f| draw(n, px, f as f32 * 360.0 / FRAMES as f32)).collect::<Option<Vec<_>>>()? } else { vec![draw(n, px, 0.0)?] };
            Some((*n, frames))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All 34 read in phai-icon's subset, each with its hotspot inside it, and the turning ones turn.
    #[test]
    fn the_whole_set_reads() {
        for (n, svg) in FILES {
            assert!(phai_icon::read(svg, phai_icon::Kind::Mark).is_ok(), "{n}: {:?}", phai_icon::read(svg, phai_icon::Kind::Mark).err());
            let (x, y) = hotspot(svg).unwrap_or_else(|| panic!("{n}: no hotspot"));
            assert!((0.0..=24.0).contains(&x) && (0.0..=24.0).contains(&y), "{n}");
            let c = draw(n, 24, 0.0).unwrap();
            assert_eq!((c.w, c.h), (24, 24));
            assert!(c.px.iter().filter(|p| **p >> 24 > 0).count() > 20, "{n} draws something");
        }
        let a = draw("wait", 24, 0.0).unwrap();
        let b = draw("wait", 24, 90.0).unwrap();
        assert_ne!(a.px, b.px, "the ring turns");
        assert_eq!(draw("default", 48, 0.0).unwrap().hot, (8, 4), "the arrow's tip, scaled");
        assert_eq!(all(24).len(), 34);
        assert!(draw("nothing", 24, 0.0).is_none());
    }
}
