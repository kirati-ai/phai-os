//! SetupDisk: the installer's page of the disk. Phai Studio made this file once; it is yours. The form
//! itself is in setup_disk_ui.rs, which Phai Studio writes from setup_disk.phf. What the page shows and
//! where a press lands are setup.rs's, for every page of the installer.

use crate::setup_disk_ui::SetupDiskEvents;

/// The form's events (none: main.rs handles a press by `setup::controls` and the keys itself).
#[derive(Default)]
pub struct SetupDisk {}

impl SetupDiskEvents for SetupDisk {}
