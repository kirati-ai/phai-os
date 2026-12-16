//! สำรองข้อมูล: the page is the form backup.phf, designed in Phai Studio, written as plain HTML by
//! phai_surface::html; this file fills it. The form itself is in backup_ui.rs, which Phai Studio
//! writes from backup.phf. Its one button posts the page; phaid makes the backup (the POST is the
//! ask, as before the form). The files are a list turned off: shown, newest first, never chosen.

use crate::backup_ui::FORM;
use crate::{backup_time, size_text, BackupFile};
use phai_surface::{html, List, Row};

/// The page's body: the files there are, with `said` (done, or what went wrong) on top, and a
/// warning when the backups have no recovery key (`recovery` is `Some(false)`).
pub fn body(files: &[BackupFile], said: Option<(bool, &str)>, recovery: Option<bool>) -> String {
    let mut live = FORM.live();
    let rows: Vec<Row> = files
        .iter()
        .map(|f| {
            let when = match backup_time(&f.name) {
                Some((t, false)) => t,
                Some((t, true)) => format!("{t} (ก่อนกู้คืน)"),
                None => f.name.clone(),
            };
            // sealed (docs/backup-format.md 6) or a plain one from before, sealed at the next backup
            let how = if f.name.ends_with(".tar.sealed") { "เข้ารหัส" } else { "ยังไม่เข้ารหัส" };
            Row { id: f.name.clone(), words: when, more: format!("{} · {how}", size_text(f.bytes)), ..Row::default() }
        })
        .collect();
    live.lists.insert("files".into(), List::new(rows));
    live.off.insert("files".into());
    if recovery == Some(false) {
        live.hidden.remove("nokey");
    }
    if let Some((good, words)) = said {
        let id = if good { "done" } else { "said" };
        live.hidden.remove(id);
        live.set_text(id, words);
    }
    html::page_with_icons(&FORM, &live, "/phai/backup", &[], |n| crate::icons::icon(n, 20))
}
