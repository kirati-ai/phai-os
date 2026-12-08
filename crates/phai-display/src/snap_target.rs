//! SnapTarget: where a window dragged to an edge will go. Phai Studio made this file once; it is yours.
//! The form itself is in snap_target_ui.rs, which Phai Studio writes from snap_target.phf; where it
//! lies and its state are in snap.rs (`target_area`, `target_live`), beside Snap's menu.

use crate::snap_target_ui::SnapTargetEvents;

/// The form's events (none: it only shows where the window will go).
#[derive(Default)]
pub struct SnapTarget {}

impl SnapTargetEvents for SnapTarget {}
