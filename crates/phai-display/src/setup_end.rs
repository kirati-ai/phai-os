//! SetupEnd: the installer's page of the end. Phai Studio made this file once; it is yours. The form
//! itself is in setup_end_ui.rs, which Phai Studio writes from setup_end.phf. What the page shows and
//! where a press lands are setup.rs's, for every page of the installer.

use crate::setup_end_ui::SetupEndEvents;

/// The form's events (none: main.rs handles a press by `setup::controls` and the keys itself).
#[derive(Default)]
pub struct SetupEnd {}

impl SetupEndEvents for SetupEnd {}
