//! Dialogs a program's code waits on, as `crate::dialogs` on Windows: those a program calls on Linux.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::os::win::HWND;

/// Runs `work` while the program waits, as Windows' `wait_for` (which shows `text` with a Cancel button
/// meanwhile). `work` is handed the flag Cancel sets. Here the program's code runs on its own thread and the
/// window goes on drawing, so `work` runs here, to the end; Cancel is not offered yet, so the answer is always
/// `Some`. A panic in `work` is the program's, as on Windows' worker thread it would end it too.
pub fn wait_for<T: Send + 'static>(_owner: Option<HWND>, _title: &str, _text: &str, work: impl FnOnce(Arc<AtomicBool>) -> T + Send + 'static) -> Option<T> {
    Some(work(Arc::new(AtomicBool::new(false))))
}
