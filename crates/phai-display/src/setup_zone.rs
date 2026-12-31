//! SetupZone: the installer's page of the time zones. Phai Studio made this file once; it is yours. The form
//! itself is in setup_zone_ui.rs, which Phai Studio writes from setup_zone.phf. What the page shows and
//! where a press lands are setup.rs's, for every page of the installer.

use crate::setup_zone_ui::SetupZoneEvents;

/// The form's events (none: main.rs handles a press by `setup::controls` and the keys itself).
#[derive(Default)]
pub struct SetupZone {}

impl SetupZoneEvents for SetupZone {}
