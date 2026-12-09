//! SetupProgress: the installer's page of installing. Phai Studio made this file once; it is yours. The form
//! itself is in setup_progress_ui.rs, which Phai Studio writes from setup_progress.phf. What the page shows and
//! where a press lands are setup.rs's, for every page of the installer.

use crate::setup_progress_ui::SetupProgressEvents;

/// The form's events (none: main.rs handles a press by `setup::controls` and the keys itself).
#[derive(Default)]
pub struct SetupProgress {}

impl SetupProgressEvents for SetupProgress {}
