//! Snap's target: where a window dragged to an edge of the screen will go. Phai Studio made this file once; it is yours. The form
//! itself is in snap_target_ui.rs, which Phai Studio writes from snap_target.phf.

use crate::canvas::Rect;
use crate::shell::{self, Zone};
use phai_surface::Live;

/// Where the target of zone `z` lies on a `w` x `h` screen: the zone, 6 pixels in from each side.
pub fn target_area(w: i32, h: i32, z: Zone) -> Rect {
    target_in(shell::zone_outer(w, h, z))
}

/// The same for a zone whose whole place, title bar included, is `o`.
pub fn target_in(o: Rect) -> Rect {
    Rect::new(o.x + 6, o.y + 6, (o.w - 12).max(0), (o.h - 12).max(0))
}

/// The target's state: its look from desktop.css.
pub fn target_live() -> Live {
    let mut live = Live::default();
    live.css = crate::snap_target_ui::sheet();
    live
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The target 6 pixels inside its zone, in desktop.css's look.
    #[test]
    fn the_target_comes_out_of_its_form() {
        assert!(target_live().css.is_some());
        let o = shell::zone_outer(1280, 800, (0, 0, 6, 12));
        assert_eq!(target_area(1280, 800, (0, 0, 6, 12)), Rect::new(o.x + 6, o.y + 6, o.w - 12, o.h - 12));
    }
}
