//! Office: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in office_ui.rs, which Phai Studio writes from office.phf.

use crate::office_ui::OfficeEvents;
use phai_surface::Control;

#[derive(Default)]
pub struct Office {}

impl OfficeEvents for Office {
    fn save(&mut self, _sender: &Control) {}
}
