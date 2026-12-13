//! สำรองข้อมูล: the page is the form backup.phf, designed in Phai Studio, written as plain HTML by
//! phai_surface::html; this file fills it. The form itself is in backup_ui.rs, which Phai Studio
//! writes from backup.phf. Its one button posts the page; phaid makes the backup (the POST is the
//! ask, as before the form). The files are a list turned off: shown, newest first, never chosen.

use crate::backup_ui::FORM;
use crate::{backup_time, size_text, BackupFile};
use phai_surface::{html, List, Row};

/// The page's body: the files there are, with `said` (done, or what went wrong) on top.
pub fn body(files: &[BackupFile], said: Option<(bool, &str)>) -> String {
    let mut live = FORM.live();
    let rows: Vec<Row> = files
        .iter()
        .map(|f| {
            let when = match backup_time(&f.name) {
                Some((t, false)) => t,
                Some((t, true)) => format!("{t} (ก่อนกู้คืน)"),
                None => f.name.clone(),
            };
            Row { id: f.name.clone(), words: when, more: size_text(f.bytes), ..Row::default() }
        })
        .collect();
    live.lists.insert("files".into(), List::new(rows));
    live.off.insert("files".into());
    if let Some((good, words)) = said {
        let id = if good { "done" } else { "said" };
        live.hidden.remove(id);
        live.set_text(id, words);
    }
    html::page_with_icons(&FORM, &live, "/phai/backup", &[], |n| crate::icons::icon(n, 20))
}
