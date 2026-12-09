//! SetupPerson: the installer's page of the person. Phai Studio made this file once; it is yours. The form
//! itself is in setup_person_ui.rs, which Phai Studio writes from setup_person.phf. What the page shows and
//! where a press lands are setup.rs's, for every page of the installer.

use crate::setup_person_ui::SetupPersonEvents;

/// The form's events (none: main.rs handles a press by `setup::controls` and the keys itself).
#[derive(Default)]
pub struct SetupPerson {}

impl SetupPersonEvents for SetupPerson {}
