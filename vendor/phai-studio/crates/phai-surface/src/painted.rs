//! A panel or a picture the program draws itself (WinForms' Paint), as it was last drawn: kept in
//! [`crate::Live::painted`] and drawn where its control is, so the controls over it stay over it. What is
//! drawn is only ever what was kept, so the window may be drawn again as often as it likes without the
//! program's code running (phai-ui `os::paint` makes them).

use std::sync::Arc;

use crate::{Painter, Rect};

/// Something drawn by its program in the control's place.
pub trait Paints: Send + Sync {
    /// Draws it in `r` (the control's place, the form's units): the same each time it is asked.
    fn draw(&self, p: &mut dyn Painter, r: Rect);
}

/// [`Paints`], shared by every copy of `Live` (it is cloned each frame).
#[derive(Clone)]
pub struct Painted(pub Arc<dyn Paints>);

impl Painted {
    pub fn new(p: impl Paints + 'static) -> Painted {
        Painted(Arc::new(p))
    }
}

impl std::fmt::Debug for Painted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Painted")
    }
}
