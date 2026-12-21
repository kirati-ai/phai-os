//! Phai's cursors (phai-os's request 8, docs/requests.md of Phai Studio): one SVG a shape, named as
//! CSS's `cursor` keywords are (`default.svg`, `pointer.svg`, `wait.svg`...), in fixed colours as
//! the mark is ([`crate::Kind::Mark`]), with the point that clicks written in a comment:
//! `<!-- ... hotspot X Y -->`, in the file's own units. `wait` and `progress` turn: their moving
//! part is a group `rotate(0 CX CY)` the system turns.

use crate::{read, Icon, Kind, Problem};

/// The point that clicks, from the comment `hotspot X Y` in `text`.
pub fn hotspot(text: &str) -> Option<(f64, f64)> {
    let mut rest = text;
    while let Some(at) = rest.find("<!--") {
        let body = &rest[at + 4..];
        let end = body.find("-->")?;
        let comment = &body[..end];
        if let Some(h) = comment.find("hotspot") {
            let mut nums = comment[h + 7..].split_whitespace().map(|w| w.parse::<f64>());
            if let (Some(Ok(x)), Some(Ok(y))) = (nums.next(), nums.next()) {
                return Some((x, y));
            }
        }
        rest = &body[end + 3..];
    }
    None
}

/// A cursor read and checked: its drawing and the point that clicks.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor {
    pub icon: Icon,
    pub hotspot: (f64, f64),
}

/// Reads a cursor's file: an icon of the mark's kind with a hotspot inside its view box. Every
/// problem by line (the hotspot's at line 1 when it is missing).
pub fn read_cursor(text: &str) -> Result<Cursor, Vec<Problem>> {
    let icon = read(text, Kind::Mark)?;
    let Some((x, y)) = hotspot(text) else {
        return Err(vec![Problem { line: 1, message: "a cursor needs its hotspot in a comment: <!-- hotspot X Y -->".into() }]);
    };
    let [vx, vy, vw, vh] = icon.view;
    if !(vx..=vx + vw).contains(&x) || !(vy..=vy + vh).contains(&y) {
        let line = text.lines().position(|l| l.contains("hotspot")).map_or(1, |i| i + 1);
        return Err(vec![Problem { line, message: format!("the hotspot {x} {y} is outside the view box") }]);
    }
    Ok(Cursor { icon, hotspot: (x, y) })
}

/// The hotspot in pixels of the cursor drawn `px` square.
pub fn hotspot_px(c: &Cursor, px: usize) -> (usize, usize) {
    let [vx, vy, vw, vh] = c.icon.view;
    let s = px as f64 / vw.max(vh);
    let at = |v: f64, o: f64| (((v - o) * s).round().max(0.0) as usize).min(px.saturating_sub(1));
    (at(c.hotspot.0, vx), at(c.hotspot.1, vy))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARROW: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\">\n<!-- Phai's cursor \"default\": the arrow. hotspot 4 2 -->\n<path d=\"M4 2V18.6L8.2 15.1L11 21.3L13.9 20L11.3 14H16.3Z\" fill=\"#F0FFF7\" stroke=\"#041E12\" stroke-width=\"1.2\"/>\n</svg>\n";

    #[test]
    fn a_cursor_has_colours_and_a_hotspot() {
        let c = read_cursor(ARROW).expect("the arrow");
        assert_eq!(c.hotspot, (4.0, 2.0));
        assert_eq!(hotspot_px(&c, 48), (8, 4), "twice as large at 48 px");
        let none = ARROW.replace(" hotspot 4 2", "");
        assert!(read_cursor(&none).unwrap_err()[0].message.contains("hotspot"));
        let out = ARROW.replace("hotspot 4 2", "hotspot 30 2");
        assert_eq!(read_cursor(&out).unwrap_err()[0].line, 2, "the line of the comment");
        assert!(read(ARROW, Kind::Icon).is_err(), "an icon may not have fixed colours; a cursor may");
    }
}
