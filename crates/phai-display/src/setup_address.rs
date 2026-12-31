//! SetupAddress: a server's installer's page of its address. Phai Studio made this file once; it is yours. The form
//! itself is in setup_address_ui.rs, which Phai Studio writes from setup_address.phf. What the page shows and
//! where a press lands are setup.rs's, for every page of the installer.

use crate::setup_address_ui::SetupAddressEvents;

/// The form's events (none: main.rs handles a press by `setup::controls` and the keys itself).
#[derive(Default)]
pub struct SetupAddress {}

impl SetupAddressEvents for SetupAddress {}
