//! กำลังอัดจอ (RecordMark): what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in record_mark_ui.rs, which Phai Studio writes from record_mark.phf.
//!
//! The card at the bottom right while the screen is being made into a film (main_record.rs): nothing covers it, and
//! the film itself is without it (crate::record keeps what is under it).

use crate::canvas::Rect;
use crate::record_mark_ui::{RecordMarkEvents, FORM};
use crate::shell;
use phai_surface::{Live, Painter};

#[derive(Default)]
pub struct RecordMark {}

impl RecordMarkEvents for RecordMark {}

/// Where it stands on a screen `w` x `h`.
pub fn area(w: i32, h: i32) -> Rect {
    let (fw, fh) = (FORM.size[0], FORM.size[1]);
    Rect::new((w - fw - 14).max(0), (h - fh - 14).max(0), fw, fh)
}

/// All it touches, its shadow too.
pub fn covers(w: i32, h: i32) -> Rect {
    let (a, out) = (area(w, h), 40);
    Rect::new(a.x - out, a.y - out, a.w + 2 * out, a.h + 2 * out).intersect(&Rect::new(0, 0, w, h))
}

/// 75 seconds are 1:15, and an hour and a little 1:00:05.
pub fn clock(s: u64) -> String {
    if s < 3600 {
        format!("{}:{:02}", s / 60, s % 60)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}

pub fn live(seconds: u64) -> Live {
    let mut live = Live { css: crate::record_mark_ui::sheet(), ..Live::default() };
    let lang = phai_surface::words::language();
    crate::record_mark_ui::set_language(&mut live, &lang);
    live.text.insert("state".into(), if lang == "en" { format!("Recording {}", clock(seconds)) } else { format!("กำลังอัดจอ {}", clock(seconds)) });
    live
}

/// The card drawn on a screen `w` x `h`.
pub fn draw(p: &mut dyn Painter, w: i32, h: i32, seconds: u64) {
    phai_surface::draw(p, &FORM, shell::to_surface(area(w, h)), &live(seconds), None);
}

/// Whether a press at (x, y) is on หยุด (Some(true)), elsewhere on the card (Some(false)), or off it.
pub fn hit(w: i32, h: i32, x: i32, y: i32) -> Option<bool> {
    let r = area(w, h);
    r.contains(x, y).then(|| FORM.hit(shell::to_surface(r), &live(0), x, y).is_some_and(|c| c.id == "stop"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_time_and_its_stop() {
        assert_eq!([clock(0), clock(75), clock(3605)], ["0:00", "1:15", "1:00:05"]);
        let (w, h) = (1366, 768);
        let r = area(w, h);
        assert!(r.right() <= w && r.bottom() <= h);
        assert_eq!(hit(w, h, r.right() - 30, r.y + 20), Some(true));
        assert_eq!(hit(w, h, r.x + 50, r.y + 20), Some(false));
        assert_eq!(hit(w, h, r.x - 5, r.y + 20), None);
    }

    /// Nothing of it is outside what it is said to cover, or the film would keep a stain of it.
    #[test]
    fn it_stays_in_its_place() {
        for scale in [1.0f32, 1.25, 2.0] {
            let (pw, ph) = (1920usize, 1080usize);
            let mut c = crate::canvas::Canvas::scaled(pw, ph, scale);
            let all = c.logical();
            c.clip = all;
            c.px.fill(0x0080_8080);
            let mut look = crate::look_with(scale, Default::default(), Default::default());
            draw(&mut shell::Surface { c: &mut c, look: &mut look }, all.w, all.h, 12);
            let k = c.phys(covers(all.w, all.h));
            let out = (0..pw * ph).filter(|i| c.px[*i] & 0xFF_FFFF != 0x0080_8080 && !k.contains((i % pw) as i32, (i / pw) as i32)).count();
            let inside = c.px.iter().filter(|p| **p & 0xFF_FFFF != 0x0080_8080).count();
            assert!(inside > 5000, "{scale}: not drawn");
            assert_eq!(out, 0, "{scale}: outside its place");
        }
    }
}
