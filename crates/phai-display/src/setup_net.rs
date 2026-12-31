//! SetupNet: the installer's page of the network. Phai Studio made this file once; it is yours. The form
//! itself is in setup_net_ui.rs, which Phai Studio writes from setup_net.phf. What the page shows and
//! where a press lands are setup.rs's, for every page of the installer.

use crate::setup_net_ui::SetupNetEvents;

/// The form's events (none: main.rs handles a press by `setup::controls` and the keys itself).
#[derive(Default)]
pub struct SetupNet {}

impl SetupNetEvents for SetupNet {}
