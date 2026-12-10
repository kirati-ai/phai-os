//! phai-app moved into Phai Studio's phai-ui as `phai_ui::drawn` (2026-12-10, phai-studio/docs/phai-ui-merge.md).
//! Everything is passed on from there for one release, so a program that names `phai_app::` builds unchanged;
//! switch it to `phai_ui::drawn::`. New events: rows in phai-studio/docs/events.md, code in phai-ui.

pub use phai_ui::drawn::*;
