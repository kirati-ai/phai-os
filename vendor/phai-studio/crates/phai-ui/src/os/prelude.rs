//! The same names as phai-ui's prelude, so a form's code that says `use phai_ui::prelude::*;`
//! builds for Linux as it does for Windows. (Painting and printing come in a later step.)

pub use crate::os::app::{app_folder, clipboard_text, exit_app, now, open_with_windows, set_clipboard_text};
pub use crate::convert::{to_float, to_int, DateTime};
pub use crate::os::events::{ClosingEventArgs, FileDropEventArgs, FileOkEventArgs, ItemEventArgs, KeyEventArgs, KeyPressEventArgs, MouseButton, MouseEventArgs, PointEventArgs};
pub use crate::os::form::{message_box, DialogResult, MessageBoxButtons, MessageBoxIcon};
pub use crate::text::{t, tf};
