//! A grid bound to a table that people may change on the page (the grid's ReadOnly,
//! AllowAddRows and AllowDeleteRows as on Windows): แก้ไข and ลบ on each row, เพิ่มแถว under it, all
//! plain HTML (no script). Deleting asks in the row first. A row is changed or deleted only if it
//! still holds what it held when it was opened (its row version): someone else's change in between
//! is said, never written over.
//!
//! What if: a key or value with commas, quotes, Thai, `%` - each percent-encoded in the button's
//! value and the kept fields; a NULL - kept as NULL, compared with IS NULL; the row gone or changed
//! before the save - said, nothing written; MySQL counts only rows it changed - a save with nothing
//! changed is looked up again, not called someone else's change; a grid hidden, or not editable,
//! or with no keys - a crafted POST changes nothing; the database refuses (a duplicate, a wrong type)
//! - its words shown at the grid, the page kept; Enter in a row being changed saves that row (the
//! page's first button is the row's, hidden), never presses another button of the form.

use std::fmt::Write as _;

use phai_surface::html::escape;

/// What people may do to a grid's rows on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edits {
    /// แก้ไข on each row (the grid is not ReadOnly).
    pub change: bool,
    /// เพิ่มแถว under it (AllowAddRows).
    pub add: bool,
    /// ลบ on each row (AllowDeleteRows).
    pub delete: bool,
}

impl Edits {
    /// Only shown.
    pub const NONE: Edits = Edits { change: false, add: false, delete: false };
    /// Everything (a grid's defaults on Windows).
    pub const ALL: Edits = Edits { change: true, add: true, delete: true };

    pub fn any(&self) -> bool {
        self.change || self.add || self.delete
    }
}

/// A button of a grid's, pressed: `grid:edit:KEY`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    Edit(String),
    Save(String),
    Delete(String),
    DeleteYes(String),
    New,
    Add,
    Cancel,
}

impl Press {
    pub(crate) fn parse(verb: &str, key: Option<&str>) -> Option<Press> {
        Some(match (verb, key) {
            ("edit", Some(k)) => Press::Edit(k.to_string()),
            ("save", Some(k)) => Press::Save(k.to_string()),
            ("delete", Some(k)) => Press::Delete(k.to_string()),
            ("yes", Some(k)) => Press::DeleteYes(k.to_string()),
            ("new", None) => Press::New,
            ("add", None) => Press::Add,
            ("cancel", None) => Press::Cancel,
            _ => return None,
        })
    }
}

/// A grid shown on the page, as its HTML needs it.
pub(crate) struct Shown {
    pub id: String,
    pub headings: Vec<String>,
    /// Which columns are the keys (not changed in a row).
    pub is_key: Vec<bool>,
    /// Each row: its key as the buttons carry it, its values (None: NULL).
    pub rows: Vec<(String, Vec<Option<String>>)>,
    pub edits: Edits,
}

/// `%XX` for every byte but letters, digits and `-._~`.
pub(crate) fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b as char);
        } else {
            let _ = write!(o, "%{b:02X}");
        }
    }
    o
}

/// [`enc`] undone (a broken `%` kept as written).
pub(crate) fn dec(s: &str) -> String {
    phai_surface::html::fields(&format!("x={}", s.replace('+', "%2B"))).pop().map(|(_, v)| v).unwrap_or_default()
}

/// Values written as one field: `=value` each (encoded), `-` for NULL, commas between.
pub(crate) fn pack(values: &[Option<String>]) -> String {
    values.iter().map(|v| v.as_ref().map(|s| format!("={}", enc(s))).unwrap_or_else(|| "-".into())).collect::<Vec<_>>().join(",")
}

/// [`pack`] undone; None when it is not one.
pub(crate) fn unpack(s: &str, n: usize) -> Option<Vec<Option<String>>> {
    let out: Vec<Option<String>> = s
        .split(',')
        .map(|p| match p {
            "-" => Some(None),
            p => p.strip_prefix('=').map(|v| Some(dec(v))),
        })
        .collect::<Option<_>>()?;
    (out.len() == n).then_some(out)
}

/// The grid as an HTML table: its rows with their buttons, the row being changed as boxes to type
/// in, the row being deleted asking first, the new row when it is being added; what happened said
/// above it.
pub(crate) fn table(g: &Shown, editing: Option<&str>, deleting: Option<&str>, adding: bool, said: Option<(&str, bool)>) -> String {
    let id = escape(&g.id);
    let mut o = String::new();
    if let Some((words, bad)) = said {
        let class = if bad { "danger" } else { "success" };
        let _ = writeln!(o, "<p class=\"phai-label {class}\" role=\"status\" dir=\"auto\">{}</p>", escape(words));
    }
    let _ = write!(o, "<table id=\"{id}\" class=\"phai-list editable\">\n<tr>");
    for h in &g.headings {
        let _ = write!(o, "<th scope=\"col\" dir=\"auto\">{}</th>", escape(h));
    }
    let doing = g.edits.change || g.edits.delete;
    if doing || adding {
        o.push_str("<th scope=\"col\"><span class=\"phai-hidden\">ทำอะไร</span></th>");
    }
    o.push_str("</tr>\n");
    let button = |value: &str, words: &str, class: &str| format!("<button type=\"submit\" name=\"button\" value=\"{id}:{}\" class=\"phai-button sm {class}\">{words}</button>", escape(value));
    for (key, values) in &g.rows {
        let here = |k: Option<&str>| k == Some(key.as_str());
        if here(editing) && g.edits.change {
            o.push_str("<tr class=\"editing\">");
            for (i, v) in values.iter().enumerate() {
                if g.is_key[i] {
                    let _ = write!(o, "<td dir=\"auto\">{}</td>", escape(v.as_deref().unwrap_or("")));
                } else {
                    let _ = write!(o, "<td><input type=\"text\" name=\"{id}.v{i}\" value=\"{}\" aria-label=\"{}\" dir=\"auto\"></td>", escape(v.as_deref().unwrap_or("")), escape(&g.headings[i]));
                }
            }
            let _ = writeln!(o, "<td class=\"phai-row-do\">{} {}</td></tr>", button(&format!("save:{key}"), "บันทึก", "primary"), button("cancel", "ยกเลิก", "flat"));
            continue;
        }
        o.push_str(if here(deleting) { "<tr class=\"deleting\">" } else { "<tr>" });
        for v in values {
            let _ = write!(o, "<td dir=\"auto\">{}</td>", escape(v.as_deref().unwrap_or("")));
        }
        if here(deleting) && g.edits.delete {
            let _ = write!(o, "<td class=\"phai-row-do\">ลบแถวนี้? {} {}</td>", button(&format!("yes:{key}"), "ลบเลย", "danger"), button("cancel", "ไม่ลบ", "flat"));
        } else if doing {
            o.push_str("<td class=\"phai-row-do\">");
            if g.edits.change {
                o.push_str(&button(&format!("edit:{key}"), "แก้ไข", "flat"));
            }
            if g.edits.delete {
                o.push(' ');
                o.push_str(&button(&format!("delete:{key}"), "ลบ", "flat danger"));
            }
            o.push_str("</td>");
        } else if adding {
            o.push_str("<td></td>");
        }
        o.push_str("</tr>\n");
    }
    if adding && g.edits.add {
        o.push_str("<tr class=\"adding\">");
        for (i, h) in g.headings.iter().enumerate() {
            let _ = write!(o, "<td><input type=\"text\" name=\"{id}.n{i}\" value=\"\" aria-label=\"{}\" placeholder=\"{}\" dir=\"auto\"></td>", escape(h), escape(h));
        }
        let _ = writeln!(o, "<td class=\"phai-row-do\">{} {}</td></tr>", button("add", "เพิ่ม", "primary"), button("cancel", "ยกเลิก", "flat"));
    }
    if g.rows.is_empty() && !adding {
        let n = g.headings.len() + usize::from(doing);
        let _ = writeln!(o, "<tr><td colspan=\"{n}\" class=\"empty\" dir=\"auto\">—</td></tr>");
    }
    o.push_str("</table>\n");
    if g.edits.add && !adding {
        let _ = writeln!(o, "<p class=\"phai-grid-do\">{}</p>", button("new", "เพิ่มแถว", ""));
    }
    o
}

/// The button Enter presses while a row is being changed or added: first in the form, out of
/// sight, so Enter in that row saves it and never presses another button of the form.
pub(crate) fn default_button(id: &str, value: &str) -> String {
    format!("<button type=\"submit\" name=\"button\" value=\"{}:{}\" class=\"phai-default\" tabindex=\"-1\" aria-hidden=\"true\"></button>\n", escape(id), escape(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_packed_and_back() {
        let v = vec![Some("ไผ่, \"บ้าน\" 100%".to_string()), None, Some(String::new()), Some("a+b=c".into())];
        let p = pack(&v);
        assert!(!p.contains(' ') && !p.contains('"'), "{p}");
        assert_eq!(unpack(&p, 4), Some(v));
        assert_eq!(unpack(&p, 3), None, "not as many as the columns");
        assert_eq!(unpack("x,=1", 2), None);
        assert_eq!(dec(&enc("ก,%:")), "ก,%:");
    }

    #[test]
    fn a_grid_as_a_table_of_rows_to_change() {
        let g = Shown {
            id: "g".into(),
            headings: vec!["รหัส".into(), "ชื่อ".into()],
            is_key: vec![true, false],
            rows: vec![("=1".into(), vec![Some("1".into()), Some("<ไผ่>".into())]), ("=2".into(), vec![Some("2".into()), None])],
            edits: Edits::ALL,
        };
        let h = table(&g, None, None, false, None);
        assert!(h.contains("value=\"g:edit:=1\"") && h.contains("value=\"g:delete:=2\"") && h.contains("&lt;ไผ่&gt;"), "{h}");
        assert!(h.contains("value=\"g:new\""), "{h}");
        let h = table(&g, Some("=1"), None, false, Some(("บันทึกแล้ว", false)));
        assert!(h.contains("<td dir=\"auto\">1</td><td><input type=\"text\" name=\"g.v1\" value=\"&lt;ไผ่&gt;\""), "the key stays words, the rest boxes: {h}");
        assert!(h.contains("value=\"g:save:=1\"") && h.contains("<p class=\"phai-label success\" role=\"status\" dir=\"auto\">บันทึกแล้ว</p>"), "{h}");
        let h = table(&g, None, Some("=2"), false, None);
        assert!(h.contains("ลบแถวนี้? ") && h.contains("value=\"g:yes:=2\""), "{h}");
        let h = table(&g, None, None, true, None);
        assert!(h.contains("name=\"g.n0\"") && h.contains("value=\"g:add\"") && !h.contains("g:new"), "{h}");
        let shown = Shown { edits: Edits::NONE, ..g };
        let h = table(&shown, Some("=1"), Some("=1"), false, None);
        assert!(!h.contains("<button") && !h.contains("<input"), "not editable: no buttons, even when asked: {h}");
        assert_eq!(Press::parse("edit", Some("=1")), Some(Press::Edit("=1".into())));
        assert_eq!(Press::parse("edit", None), None);
        assert_eq!(Press::parse("drop", Some("x")), None);
    }
}
