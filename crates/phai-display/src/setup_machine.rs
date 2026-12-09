//! SetupMachine: the installer's page of this machine. Phai Studio made this file once; it is yours. The form
//! itself is in setup_machine_ui.rs, which Phai Studio writes from setup_machine.phf. What the page shows and
//! where a press lands are setup.rs's, for every page of the installer.

use crate::setup_machine_ui::SetupMachineEvents;

/// The form's events (none: main.rs handles a press by `setup::controls` and the keys itself).
#[derive(Default)]
pub struct SetupMachine {}

impl SetupMachineEvents for SetupMachine {}
