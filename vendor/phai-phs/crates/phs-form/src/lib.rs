//! เว็บฟอร์มไผ่: a form Phai Studio designs (`.phf` with `platform = "phs"`) as a page of a site of
//! ภาษาไผ่ (Studio's docs/phs_blueprint.md พ3). Studio writes `x_ui.rs` from the form (the form as a
//! `phai_surface::Form`, its events, the page's `load` and `post_form`) and `x.phs` (the page:
//! `<?raw form ?>` in the site's layout); the program writes what the buttons do in `x.rs`, with
//! the same names and properties as a form on Windows or Phai OS.
//!
//! How a page goes (as WebForms did, without its weight):
//! - GET: the form as designed, the program's `load` fills it (lists, tables from the database),
//!   then what the visitor typed before is put back over it; written as a plain HTML form
//!   (`phai_surface::html`, made for Phai Server's admin pages: no script, any browser).
//! - A button: the form posts to `?form` with phs's CSRF token; the page is made again as on GET,
//!   what was typed is read into it, the button's method runs (only a button shown and usable can
//!   be pressed), and the form as it is then (words typed, words the method set, what it hid or
//!   turned off) is kept in the visitor's session for one showing, and the browser is sent back
//!   to the page (303): refreshing it never posts twice, and Back works.
//! - A table bound in the form (a grid's `bind`): read from the site's database a page at a time
//!   (`PER_PAGE` rows), with ‹ ก่อนหน้า and ถัดไป › under it; its rows changed, added and deleted
//!   on the page as the grid allows (ReadOnly, AllowAddRows, AllowDeleteRows: [`Ui::allow`]), each
//!   change only on the row as it was when it was opened (`grid.rs`).
//! - One press, one result: each page shown carries a press (`_press`) the visitor's session
//!   takes once; the same page sent again (a double click, Back and send) only shows the page.
//!
//! What if: a password is never kept nor written back; the state kept is at most `MAX_STATE`
//! bytes (more typed than that: the long words are not kept, the rest is); a crafted POST cannot
//! press a hidden or turned-off button (phai_surface::html::post), nor turn a table's page past
//! its last or before its first; fields kept on the page (`Ui::keep`) are at most `MAX_KEPT`, each
//! name short; no cookies (so no session): the page still works, it only forgets what was typed;
//! a page with a query (`/edit?id=5`) posts back to it and comes back to it, the query whole;
//! Thai in the address is percent-encoded in the Location header.
//!
//! What `load` and the methods read of the request: [`Ui::header`] and [`Ui::query`], copied from
//! it when the page is made (at most [`MAX_HEADERS`] fields, a name up to 64 bytes and a value up
//! to [`MAX_HEADER`] bytes; a longer one is not copied, so it reads as missing, never cut short;
//! `Cookie` never: the session is phs's). They are never kept in the state between a button and its
//! page, nor written into it: each request reads its own (a proxy's `Phai-Session` on every one).
//!
//! Charts and ToolTips ([`Ui::set_chart`], [`Ui::set_tooltip`]): those `load` sets are set again on
//! every request; those a button's method sets come back with its page after the 303: a ToolTip in
//! the state kept in the session, the charts in this process's memory under a random name the
//! state holds, taken once by the page ([`CARRY_CELLS`] cells in all, the oldest let go first,
//! [`CARRY_FOR`] at most; the server started again, they are gone and the page shows what `load`
//! draws).

#![forbid(unsafe_code)]

use std::borrow::Borrow;
use std::fmt::Write as _;

pub use phai_surface::chart::phai_chart::Chart;
pub use phai_surface::{Control, Form, Kind, Live};
use phs::{Html, Reply, Request, Result};

mod grid;
pub use grid::Edits;

/// Rows of a bound table on one page.
pub const PER_PAGE: usize = 20;
/// The most the state kept between a button and its page may hold.
pub const MAX_STATE: usize = 256 * 1024;
/// The most fields a page keeps for itself ([`Ui::keep`]).
pub const MAX_KEPT: usize = 64;
/// The most presses a visitor may have open at once (pages shown and not yet pressed, in tabs).
pub const PRESSES: usize = 16;
/// The session's key for the presses open.
const PRESSES_KEY: &str = "phs-form:presses";
/// The action a form posts to: `post_form` in its `_ui.rs`.
pub const ACTION: &str = "form";
/// The most header fields (and, apart, query fields) a page's [`Ui`] copies from its request.
pub const MAX_HEADERS: usize = 100;
/// The longest header value copied ([`Ui::header`]); a longer one is not copied at all.
pub const MAX_HEADER: usize = 8 * 1024;
/// The most chart cells (labels and values) kept in memory for pages after their button.
pub const CARRY_CELLS: usize = 2_000_000;
/// How long charts wait for their page after the button.
pub const CARRY_FOR: std::time::Duration = std::time::Duration::from_secs(600);
/// The most ToolTip words kept for a page after its button, each.
const MAX_TIP: usize = 1024;

/// A bound table's page and how many pages it has.
struct Pager {
    id: String,
    page: usize,
    pages: usize,
}

/// The form of one request: what the page shows, and what the program's methods read and set.
pub struct Ui {
    form: &'static Form<'static>,
    /// The form as it is now (phai_surface's state of every control).
    pub live: Live,
    kept: Vec<(String, String)>,
    go: Option<String>,
    back: bool,
    pagers: Vec<Pager>,
    /// What each grid allows ([`Ui::allow`]).
    edits: Vec<(String, Edits)>,
    /// A grid's button pressed: its id and what it asks, done by its `bind_table`.
    press: Option<(String, grid::Press)>,
    /// The words typed in a grid's row (`id.v0`, `id.n1`...).
    typed: Vec<(String, String)>,
    /// The grids shown with their buttons.
    shown: Vec<grid::Shown>,
    /// The request's header fields `load` may read (never kept, never written: [`Ui::header`]).
    headers: Vec<(String, String)>,
    /// The request's query ([`Ui::query`]).
    queries: Vec<(String, String)>,
}

impl Ui {
    /// The form as designed.
    pub fn new(form: &'static Form<'static>) -> Ui {
        Ui { form, live: form.live(), kept: Vec::new(), go: None, back: false, pagers: Vec::new(), edits: Vec::new(), press: None, typed: Vec::new(), shown: Vec::new(), headers: Vec::new(), queries: Vec::new() }
    }

    /// The form as designed, for request `req`: what `load` may read of it copied in.
    pub fn for_request(form: &'static Form<'static>, req: &Request) -> Ui {
        let mut ui = Ui::new(form);
        ui.headers = req
            .headers()
            .iter()
            .filter(|(n, v)| !n.eq_ignore_ascii_case("cookie") && !n.is_empty() && n.len() <= 64 && v.len() <= MAX_HEADER)
            .take(MAX_HEADERS)
            .map(|(n, v)| (n.to_ascii_lowercase(), v.clone()))
            .collect();
        ui.queries = req.queries().iter().filter(|(n, v)| !(n == ACTION && v.is_empty()) && n.len() <= 64 && v.len() <= MAX_HEADER).take(MAX_HEADERS).cloned().collect();
        ui
    }

    /// A header field of the request (`ui.header("Phai-Session")`), the name in any case; the first
    /// when sent twice. None: not sent, `Cookie`, or past the limits ([`MAX_HEADER`]).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// A value of the request's query (`/edit?id=5`: `ui.query("id")`), decoded; the first when
    /// sent twice.
    pub fn query(&self, name: &str) -> Option<&str> {
        self.queries.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Shows `chart` in chart control `id` (a picture in the page itself), in place of what it
    /// showed.
    pub fn set_chart(&mut self, id: &str, chart: Chart) {
        self.live.charts.insert(id.to_string(), chart);
    }

    /// Chart control `id`'s chart, to change a part of it.
    pub fn chart_mut(&mut self, id: &str) -> Option<&mut Chart> {
        self.live.charts.get_mut(id)
    }

    /// Control `id`'s ToolTip (its `title` on the page): words it need not say itself; empty words
    /// take it away.
    pub fn set_tooltip(&mut self, id: &str, words: impl Into<String>) {
        self.live.set_tooltip(id, words);
    }

    pub fn tooltip(&self, id: &str) -> Option<&str> {
        self.live.tooltips.get(id).map(String::as_str)
    }

    /// The form's design.
    pub fn form(&self) -> &'static Form<'static> {
        self.form
    }

    fn control(&self, id: &str) -> Option<&'static Control<'static>> {
        self.form.controls.iter().find(|c| c.id == id)
    }

    /// Whether the page is shown again after a button (`IsPostBack`): the words the visitor typed
    /// are put back over what `load` sets.
    pub fn is_post_back(&self) -> bool {
        self.back
    }

    /// The words of control `id`: what is typed in a text box, else what the program set, else the
    /// form's own.
    pub fn text(&self, id: &str) -> String {
        if let Some(e) = self.live.edits.get(id) {
            return e.text.clone();
        }
        match self.control(id) {
            Some(c) if matches!(c.kind, Kind::Edit | Kind::Text) => String::new(),
            Some(c) => self.live.text.get(id).cloned().unwrap_or_else(|| c.text.to_string()),
            None => self.live.text.get(id).cloned().unwrap_or_default(),
        }
    }

    /// Sets the words of control `id` (a text box's typed words, a label's, a button's).
    pub fn set_text(&mut self, id: &str, words: impl Into<String>) {
        let words = words.into();
        match self.control(id).map(|c| c.kind) {
            Some(Kind::Edit | Kind::Text) => {
                self.live.edits.insert(id.to_string(), phai_surface::edit::Edit::new(words));
            }
            _ => {
                self.live.text.insert(id.to_string(), words);
            }
        }
    }

    pub fn checked(&self, id: &str) -> bool {
        self.live.checked.contains(id)
    }

    pub fn set_checked(&mut self, id: &str, on: bool) {
        if on {
            self.live.checked.insert(id.to_string());
        } else {
            self.live.checked.remove(id);
        }
    }

    /// Shows or hides control `id` (Visible): hidden, it is not on the page and cannot be pressed.
    pub fn show(&mut self, id: &str, shown: bool) {
        if shown {
            self.live.hidden.remove(id);
        } else {
            self.live.hidden.insert(id.to_string());
        }
    }

    pub fn visible(&self, id: &str) -> bool {
        !self.live.hidden.contains(id)
    }

    /// Turns control `id` on or off (Enabled).
    pub fn enable(&mut self, id: &str, on: bool) {
        if on {
            self.live.off.remove(id);
        } else {
            self.live.off.insert(id.to_string());
        }
    }

    pub fn enabled(&self, id: &str) -> bool {
        !self.live.off.contains(id)
    }

    /// A choice box's items.
    pub fn set_items(&mut self, id: &str, items: Vec<String>) {
        self.live.set_items(id, items);
    }

    /// The item chosen in a choice box, or the row chosen in a list.
    pub fn chosen(&self, id: &str) -> Option<usize> {
        match self.live.lists.get(id) {
            Some(l) => l.chosen,
            None => self.live.chosen_index(id),
        }
    }

    /// The words of the item chosen in a choice box (its items, else the form's).
    pub fn chosen_text(&self, id: &str) -> Option<String> {
        let i = self.chosen(id)?;
        if let Some(l) = self.live.lists.get(id) {
            return l.rows.get(i).map(|r| r.words.clone());
        }
        match self.live.combos.get(id).filter(|k| !k.items.is_empty()) {
            Some(k) => k.items.get(i).cloned(),
            None => self.control(id).and_then(|c| c.text.lines().map(str::trim).filter(|l| !l.is_empty()).nth(i)).map(String::from),
        }
    }

    pub fn choose(&mut self, id: &str, i: Option<usize>) {
        match self.live.lists.get_mut(id) {
            Some(l) => l.chosen = i.filter(|i| *i < l.rows.len()),
            None => {
                // a choice box with only the form's items: they are its items now (as a POST reads it)
                if self.live.combos.get(id).is_none_or(|k| k.items.is_empty()) {
                    if let Some(c) = self.control(id).filter(|c| c.kind == Kind::Combo) {
                        self.live.set_items(id, c.text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect());
                    }
                }
                self.live.choose(id, i)
            }
        }
    }

    /// A slider's or a progress bar's value, 0 to 1.
    pub fn value(&self, id: &str) -> f32 {
        self.live.value.get(id).copied().unwrap_or(0.0)
    }

    pub fn set_value(&mut self, id: &str, v: f32) {
        if v.is_finite() {
            self.live.value.insert(id.to_string(), v.clamp(0.0, 1.0));
        }
    }

    /// Keeps a value on the page for the next button (a hidden field; the visitor can see and
    /// change it: never a secret nor a right, which are the session's). Names are at most 64
    /// characters, at most [`MAX_KEPT`] of them.
    pub fn keep(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        if name.is_empty() || name.len() > 64 {
            return;
        }
        let full = self.kept.len() >= MAX_KEPT;
        match self.kept.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = value,
            None if !full => self.kept.push((name.to_string(), value)),
            None => {}
        }
    }

    fn unkeep(&mut self, name: &str) {
        self.kept.retain(|(n, _)| n != name);
    }

    /// What people may do to grid `id`'s rows on the page (the grid's ReadOnly, AllowAddRows and
    /// AllowDeleteRows, which Studio writes before `load`; `load` may allow less, for a visitor not
    /// signed in). A grid bound with keys only; never more than this, whatever is posted.
    pub fn allow(&mut self, id: &str, edits: Edits) {
        self.edits.retain(|(n, _)| n != id);
        self.edits.push((id.to_string(), edits));
    }

    /// What grid `id` allows: nothing unless [`Ui::allow`] said.
    pub fn allowed(&self, id: &str) -> Edits {
        self.edits.iter().find(|(n, _)| n == id).map(|(_, e)| *e).unwrap_or(Edits::NONE)
    }

    /// A value kept on the page by [`Ui::keep`], as it came back.
    pub fn kept(&self, name: &str) -> Option<&str> {
        self.kept.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// After the button, the browser goes to `to` (a path of this site) instead of the page again.
    pub fn go(&mut self, to: &str) {
        self.go = Some(to.to_string());
    }

    /// A table: its columns' words and its rows (the first cell the row's heading), shown as an
    /// HTML table.
    pub fn table(&mut self, id: &str, columns: Vec<String>, rows: Vec<Vec<String>>) {
        let rows = rows
            .into_iter()
            .enumerate()
            .map(|(i, mut cells)| {
                let words = if cells.is_empty() { String::new() } else { cells.remove(0) };
                let mut r = phai_surface::list::Row::new(i.to_string(), words);
                r.cells = cells;
                r
            })
            .collect();
        let mut list = phai_surface::list::List::new(rows);
        list.columns = columns.into_iter().map(|w| phai_surface::list::Column::new(w, 0)).collect();
        self.live.lists.insert(id.to_string(), list);
        // a table is shown, not chosen in (phai_surface::html: a list turned off with cells)
        self.live.off.insert(id.to_string());
    }

    /// The words over table `id`'s columns (the grid's headings as designed), in place of what
    /// filled it; fewer words than columns leave the rest as they were.
    pub fn set_headings(&mut self, id: &str, words: &[&str]) {
        if let Some(l) = self.live.lists.get_mut(id) {
            for (c, w) in l.columns.iter_mut().zip(words) {
                c.words = w.to_string();
            }
        }
    }

    /// Table `id` bound to `table` in the site's database: `columns` of it, a page at a time
    /// ([`PER_PAGE`] rows, or `per_page`), in the order of `keys` (else the first column), the page
    /// kept on the page itself.
    pub fn bind_table(&mut self, id: &str, db: &impl Borrow<phs_db::Db>, table: &str, columns: &[&str], keys: &[&str], per_page: usize) -> Result<()> {
        let db: &phs_db::Db = db.borrow();
        if columns.is_empty() {
            return Ok(());
        }
        let per_page = per_page.clamp(1, 1000);
        let q = |name: &str| quote(db.kind(), name);
        let from = q(table);
        let total = db.value::<i64>(&format!("SELECT COUNT(*) FROM {from}"), &[])?.unwrap_or(0).max(0) as usize;
        let pages = total.div_ceil(per_page).max(1);
        let page = self.kept(&page_field(id)).and_then(|p| p.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, pages);
        self.keep(&page_field(id), page.to_string());
        // the grid's rows changed on the page: only with keys, only as allowed, only shown
        let edits = if keys.is_empty() || !self.visible(id) { Edits::NONE } else { self.allowed(id) };
        if edits.any() {
            self.grid_press(id, db, table, columns, keys, edits)?;
        }
        // the page again, the row added or deleted counted
        let total = if edits.any() { db.value::<i64>(&format!("SELECT COUNT(*) FROM {from}"), &[])?.unwrap_or(0).max(0) as usize } else { total };
        let pages = total.div_ceil(per_page).max(1);
        let page = page.min(pages);
        self.keep(&page_field(id), page.to_string());
        // the columns shown, then the keys not among them
        let mut wanted: Vec<&str> = columns.to_vec();
        wanted.extend(keys.iter().filter(|k| !columns.contains(k)));
        let cols: Vec<String> = wanted.iter().map(|c| q(c)).collect();
        let order: Vec<String> = if keys.is_empty() { vec![cols[0].clone()] } else { keys.iter().map(|k| q(k)).collect() };
        let skip = (page - 1) * per_page;
        let sql = page_sql(db.kind(), &cols.join(", "), &from, &order.join(", "), per_page, skip);
        let got = db.rows(&sql, &[])?;
        let rows = got.iter().map(|r| (0..columns.len()).map(|i| r.text(i).unwrap_or("").to_string()).collect()).collect();
        self.table(id, columns.iter().map(|c| c.to_string()).collect(), rows);
        self.shown.retain(|g| g.id != id);
        if edits.any() {
            let key_at: Vec<usize> = keys.iter().map(|k| wanted.iter().position(|w| w == k).unwrap_or(0)).collect();
            let rows = got
                .iter()
                .map(|r| {
                    let key: Vec<Option<String>> = key_at.iter().map(|i| r.text(*i).map(String::from)).collect();
                    (grid::pack(&key), (0..columns.len()).map(|i| r.text(i).map(String::from)).collect())
                })
                .collect();
            let is_key = columns.iter().map(|c| keys.contains(c)).collect();
            self.shown.push(grid::Shown { id: id.to_string(), headings: Vec::new(), is_key, rows, edits });
        }
        self.pagers.retain(|p| p.id != id);
        self.pagers.push(Pager { id: id.to_string(), page, pages });
        Ok(())
    }

    /// A grid's button, done: a row opened to change, saved, asked to delete, deleted, a new row
    /// opened or added; what happened said above the grid, kept for the page after the button.
    fn grid_press(&mut self, id: &str, db: &phs_db::Db, table: &str, columns: &[&str], keys: &[&str], edits: Edits) -> Result<()> {
        let f = |w: &str| format!("{id}.{w}");
        let Some(press) = self.press.as_ref().filter(|(g, _)| g == id).map(|(_, p)| p.clone()) else { return Ok(()) };
        self.press = None;
        // the row as it was when opened: read before what the last press kept is cleared
        let was_kept = self.kept_was(id, columns.len());
        for w in ["said", "bad", "editing", "deleting", "was", "adding"] {
            self.unkeep(&f(w));
        }
        let q = |name: &str| quote(db.kind(), name);
        let n = columns.len();
        // the row with this key as it is now, its columns' text
        let row_now = |key: &[Option<String>]| -> Result<Option<Vec<Option<String>>>> {
            let cols: Vec<String> = columns.iter().map(|c| q(c)).collect();
            let (cond, params) = matches(db.kind(), keys, key);
            let p: Vec<&dyn phs_db::Param> = params.iter().map(|v| v as &dyn phs_db::Param).collect();
            let r = db.rows(&format!("SELECT {} FROM {} WHERE {cond}", cols.join(", "), q(table)), &p)?;
            Ok(r.first().map(|r| (0..n).map(|i| r.text(i).map(String::from)).collect()))
        };
        let key_of = |k: &str| grid::unpack(k, keys.len());
        let say = |ui: &mut Ui, words: &str, bad: bool| {
            ui.keep(&f("said"), words.to_string());
            if bad {
                ui.keep(&f("bad"), "1".to_string());
            }
        };
        // the database's refusal (a duplicate, a wrong type): said, the page kept
        let refused = |e: phs::Error| format!("บันทึกไม่ได้: {e}");
        match press {
            grid::Press::Cancel => {}
            grid::Press::Edit(k) | grid::Press::Delete(k) if key_of(&k).is_none() => say(self, "ไม่พบแถวนี้", true),
            grid::Press::Edit(k) if edits.change => match row_now(&key_of(&k).unwrap_or_default())? {
                Some(was) => {
                    self.keep(&f("editing"), k);
                    self.keep(&f("was"), grid::pack(&was));
                }
                None => say(self, "แถวนี้ถูกลบไปแล้ว", true),
            },
            grid::Press::Delete(k) if edits.delete => match row_now(&key_of(&k).unwrap_or_default())? {
                Some(was) => {
                    self.keep(&f("deleting"), k);
                    self.keep(&f("was"), grid::pack(&was));
                }
                None => say(self, "แถวนี้ถูกลบไปแล้ว", true),
            },
            grid::Press::Save(k) if edits.change => {
                let (Some(key), Some(was)) = (key_of(&k), was_kept.clone()) else {
                    say(self, "ไม่พบแถวนี้", true);
                    return Ok(());
                };
                // what was typed: each column not a key; a box left empty over NULL stays NULL
                let new: Vec<Option<String>> = (0..n)
                    .map(|i| {
                        if keys.contains(&columns[i]) {
                            return was[i].clone();
                        }
                        let t = self.typed.iter().find(|(nm, _)| *nm == format!("{id}.v{i}")).map(|(_, v)| v.clone());
                        match t {
                            Some(t) if t.is_empty() && was[i].is_none() => None,
                            Some(t) => Some(t),
                            None => was[i].clone(),
                        }
                    })
                    .collect();
                let set: Vec<usize> = (0..n).filter(|i| !keys.contains(&columns[*i])).collect();
                if set.is_empty() || new == was {
                    say(self, "ไม่มีอะไรเปลี่ยน", false);
                    return Ok(());
                }
                let sets: Vec<String> = set.iter().map(|i| format!("{} = ?", q(columns[*i]))).collect();
                let (kc, kp) = matches(db.kind(), keys, &key);
                let (vc, vp) = matches(db.kind(), &set.iter().map(|i| columns[*i]).collect::<Vec<_>>(), &set.iter().map(|i| was[*i].clone()).collect::<Vec<_>>());
                let mut params: Vec<Option<String>> = set.iter().map(|i| new[*i].clone()).collect();
                params.extend(kp.iter().cloned());
                let by_key = params.clone();
                params.extend(vp);
                let p: Vec<&dyn phs_db::Param> = params.iter().map(|v| v as &dyn phs_db::Param).collect();
                let sql = format!("UPDATE {} SET {} WHERE {kc}", q(table), sets.join(", "));
                let done = match db.execute(&format!("{sql} AND {vc}"), &p) {
                    Ok(n) => n,
                    Err(e) => {
                        let e = refused(e);
                        self.keep(&f("editing"), k);
                        self.keep(&f("was"), grid::pack(&was));
                        say(self, &e, true);
                        return Ok(());
                    }
                };
                if done == 0 {
                    // not found as it was: gone, changed by someone, or the same written another way
                    match row_now(&key)? {
                        None => say(self, "แถวนี้ถูกลบไปแล้ว ไม่ได้บันทึก", true),
                        Some(now) if now == new => {}
                        Some(now) if now == was => {
                            let p: Vec<&dyn phs_db::Param> = by_key.iter().map(|v| v as &dyn phs_db::Param).collect();
                            if let Err(e) = db.execute(&sql, &p) {
                                say(self, &refused(e), true);
                                return Ok(());
                            }
                        }
                        Some(now) => {
                            self.keep(&f("editing"), k);
                            self.keep(&f("was"), grid::pack(&now));
                            say(self, "มีคนแก้แถวนี้ก่อน ดูค่าใหม่แล้วแก้อีกครั้ง", true);
                            return Ok(());
                        }
                    }
                }
                if !self.kept(&f("said")).is_some() {
                    say(self, "บันทึกแล้ว", false);
                }
            }
            grid::Press::DeleteYes(k) if edits.delete => {
                let (Some(key), Some(was)) = (key_of(&k), was_kept.clone()) else {
                    say(self, "ไม่พบแถวนี้", true);
                    return Ok(());
                };
                let (kc, kp) = matches(db.kind(), keys, &key);
                let (vc, vp) = matches(db.kind(), columns, &was);
                let sql = format!("DELETE FROM {} WHERE {kc}", q(table));
                let mut params = kp.clone();
                params.extend(vp);
                let p: Vec<&dyn phs_db::Param> = params.iter().map(|v| v as &dyn phs_db::Param).collect();
                let done = match db.execute(&format!("{sql} AND {vc}"), &p) {
                    Ok(n) => n,
                    Err(e) => {
                        say(self, &refused(e), true);
                        return Ok(());
                    }
                };
                if done == 0 {
                    match row_now(&key)? {
                        None => say(self, "แถวนี้ถูกลบไปแล้ว", false),
                        Some(now) if now == was => {
                            let p: Vec<&dyn phs_db::Param> = kp.iter().map(|v| v as &dyn phs_db::Param).collect();
                            if let Err(e) = db.execute(&sql, &p) {
                                say(self, &refused(e), true);
                                return Ok(());
                            }
                            say(self, "ลบแล้ว", false);
                        }
                        Some(_) => say(self, "มีคนแก้แถวนี้ก่อน ไม่ได้ลบ", true),
                    }
                } else {
                    say(self, "ลบแล้ว", false);
                }
            }
            grid::Press::New if edits.add => self.keep(&f("adding"), "1".to_string()),
            grid::Press::Add if edits.add => {
                // the boxes typed in; one left empty is left to the database (its key, its default)
                let typed: Vec<(usize, String)> = (0..n).filter_map(|i| self.typed.iter().find(|(nm, _)| *nm == format!("{id}.n{i}")).map(|(_, v)| (i, v.clone()))).filter(|(_, v)| !v.is_empty()).collect();
                if typed.is_empty() {
                    self.keep(&f("adding"), "1".to_string());
                    say(self, "พิมพ์อย่างน้อยหนึ่งช่อง", true);
                    return Ok(());
                }
                let cols: Vec<String> = typed.iter().map(|(i, _)| q(columns[*i])).collect();
                let marks = vec!["?"; typed.len()].join(", ");
                let p: Vec<&dyn phs_db::Param> = typed.iter().map(|(_, v)| v as &dyn phs_db::Param).collect();
                match db.execute(&format!("INSERT INTO {} ({}) VALUES ({marks})", q(table), cols.join(", ")), &p) {
                    Ok(_) => say(self, "เพิ่มแล้ว", false),
                    Err(e) => {
                        self.keep(&f("adding"), "1".to_string());
                        say(self, &refused(e), true);
                    }
                }
            }
            // a button the grid does not allow (a crafted POST): nothing
            _ => {}
        }
        Ok(())
    }

    /// The row's values as they were when it was opened, kept on the page.
    fn kept_was(&self, id: &str, n: usize) -> Option<Vec<Option<String>>> {
        grid::unpack(self.kept(&format!("{id}.was"))?, n)
    }

    /// The page's form as HTML: its controls, phs's CSRF token, the fields kept, each bound table's
    /// pages under it.
    pub fn html(&self, req: &Request) -> Html {
        self.html_with(req, None)
    }

    /// [`Ui::html`] with the press it may be sent with once (`_press`).
    fn html_with(&self, req: &Request, press: Option<&str>) -> Html {
        let token = req.csrf();
        let kept: Vec<(String, &str)> = self.kept.iter().map(|(n, v)| (format!("k:{n}"), v.as_str())).collect();
        let mut fields: Vec<(&str, &str)> = vec![("_csrf", token.as_str())];
        if let Some(p) = press {
            fields.push(("_press", p));
        }
        fields.extend(kept.iter().map(|(n, v)| (n.as_str(), *v)));
        let mut page = phai_surface::html::page(self.form, &self.live, &action(req), &fields);
        // a grid people change: its own table, with the row's buttons
        for g in &self.shown {
            let start = format!("<table id=\"{}\"", phai_surface::html::escape(&g.id));
            let Some(s) = page.find(&start) else { continue };
            let Some(e) = page[s..].find("</table>\n").map(|e| s + e + "</table>\n".len()) else { continue };
            let k = |w: &str| self.kept(&format!("{}.{w}", g.id));
            let mut shown = grid::Shown { id: g.id.clone(), headings: Vec::new(), is_key: g.is_key.clone(), rows: g.rows.clone(), edits: g.edits };
            shown.headings = self.live.lists.get(&g.id).map(|l| l.columns.iter().map(|c| c.words.clone()).collect()).unwrap_or_default();
            let said = k("said").map(|w| (w, k("bad").is_some()));
            let editing = k("editing").filter(|_| g.edits.change);
            let adding = k("adding").is_some() && g.edits.add;
            page.replace_range(s..e, &grid::table(&shown, editing, k("deleting"), adding, said));
            // Enter in the row being typed in saves it, not another button of the form
            let enter = match (editing, adding) {
                (Some(key), _) => Some(format!("save:{key}")),
                (None, true) => Some("add".to_string()),
                _ => None,
            };
            if let Some(v) = enter {
                if let Some(at) = page.find("<input type=\"hidden\"") {
                    page.insert_str(at, &grid::default_button(&g.id, &v));
                }
            }
        }
        for p in &self.pagers {
            let start = format!("<table id=\"{}\"", phai_surface::html::escape(&p.id));
            if let Some(at) = page.find(&start).and_then(|s| page[s..].find("</table>\n").map(|e| s + e + "</table>\n".len())) {
                page.insert_str(at, &pager(p));
            }
        }
        Html::trusted(page)
    }
}

/// The name of the field that keeps table `id`'s page.
fn page_field(id: &str) -> String {
    format!("{id}.page")
}

/// The ‹ ก่อนหน้า, page, ถัดไป › row under a table.
fn pager(p: &Pager) -> String {
    let id = phai_surface::html::escape(&p.id);
    let off = |yes: bool| if yes { " disabled" } else { "" };
    format!(
        "<nav class=\"phai-pager\" aria-label=\"หน้าของตาราง\"><button type=\"submit\" name=\"button\" value=\"{id}:prev\" class=\"phai-button flat\"{}>‹ ก่อนหน้า</button> <span>หน้า {} จาก {}</span> <button type=\"submit\" name=\"button\" value=\"{id}:next\" class=\"phai-button flat\"{}>ถัดไป ›</button></nav>\n",
        off(p.page <= 1),
        p.page,
        p.pages,
        off(p.page >= p.pages)
    )
}

/// A table's or column's name quoted as the database takes it (a quote in it doubled).
fn quote(kind: &str, name: &str) -> String {
    match kind {
        "MySQL" | "MariaDB" => format!("`{}`", name.replace('`', "``")),
        "SQL Server" => format!("[{}]", name.replace(']', "]]")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// `a = ? AND b IS NULL...` for columns `names` holding `values`, and the values for its `?`.
fn matches(kind: &str, names: &[&str], values: &[Option<String>]) -> (String, Vec<Option<String>>) {
    let mut cond = Vec::new();
    let mut params = Vec::new();
    for (n, v) in names.iter().zip(values) {
        match v {
            Some(v) => {
                cond.push(format!("{} = ?", quote(kind, n)));
                params.push(Some(v.clone()));
            }
            None => cond.push(format!("{} IS NULL", quote(kind, n))),
        }
    }
    if cond.is_empty() {
        cond.push("1 = 0".to_string());
    }
    (cond.join(" AND "), params)
}

/// One page of rows, as each database says it.
fn page_sql(kind: &str, cols: &str, from: &str, order: &str, n: usize, skip: usize) -> String {
    match kind {
        "SQL Server" | "Firebird" => format!("SELECT {cols} FROM {from} ORDER BY {order} OFFSET {skip} ROWS FETCH NEXT {n} ROWS ONLY"),
        _ => format!("SELECT {cols} FROM {from} ORDER BY {order} LIMIT {n} OFFSET {skip}"),
    }
}

/// `%XX` for every byte but `A-Z a-z 0-9 - . _ ~` and those in `keep`.
fn encode(s: &str, keep: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || keep.as_bytes().contains(&b) {
            o.push(b as char);
        } else {
            let _ = write!(o, "%{b:02X}");
        }
    }
    o
}

/// The page's own address with its query, without the form's action: `/edit?id=5`.
fn here(req: &Request) -> String {
    let q: Vec<String> = req.queries().iter().filter(|(n, v)| !(n == ACTION && v.is_empty())).map(|(n, v)| if v.is_empty() { encode(n, "") } else { format!("{}={}", encode(n, ""), encode(v, "")) }).collect();
    let path = encode(req.path(), "/");
    if q.is_empty() {
        path
    } else {
        format!("{path}?{}", q.join("&"))
    }
}

/// Where the form posts: the page itself with `form` added to its query.
fn action(req: &Request) -> String {
    let h = here(req);
    if h.contains('?') {
        format!("{h}&{ACTION}")
    } else {
        format!("{h}?{ACTION}")
    }
}

/// The session's key for form `name`'s state between a button and its page.
fn state_key(form: &Form) -> String {
    format!("phs-form:{}", form.name)
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

fn unesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('t') => o.push('\t'),
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some(other) => o.push(other),
            None => {}
        }
    }
    o
}

/// What a button leaves for its page: every control's state the visitor or the method changed,
/// one a line (`tag \t id \t value`), passwords never.
fn save(ui: &Ui) -> String {
    let mut lines: Vec<(char, String, String)> = Vec::new();
    for c in ui.form.controls {
        match c.kind {
            Kind::Edit | Kind::Text if !c.class.split_whitespace().any(|w| w == "password") => {
                if let Some(e) = ui.live.edits.get(c.id) {
                    lines.push(('e', c.id.into(), e.text.clone()));
                }
            }
            Kind::Check => lines.push(('c', c.id.into(), if ui.checked(c.id) { "1" } else { "0" }.into())),
            Kind::Combo => {
                if let Some(i) = ui.live.chosen_index(c.id) {
                    lines.push(('o', c.id.into(), i.to_string()));
                }
            }
            Kind::List => {
                if let Some(r) = ui.live.lists.get(c.id).and_then(|l| l.chosen.and_then(|i| l.rows.get(i))) {
                    lines.push(('l', c.id.into(), r.id.clone()));
                }
            }
            Kind::Slider | Kind::Progress => {
                if let Some(v) = ui.live.value.get(c.id) {
                    lines.push(('v', c.id.into(), v.to_string()));
                }
            }
            _ => {}
        }
    }
    let mut texts: Vec<_> = ui.live.text.iter().collect();
    texts.sort();
    lines.extend(texts.into_iter().map(|(k, v)| ('t', k.clone(), v.clone())));
    let mut hidden: Vec<_> = ui.live.hidden.iter().cloned().collect();
    hidden.sort();
    lines.extend(hidden.into_iter().map(|h| ('h', h, String::new())));
    let mut off: Vec<_> = ui.live.off.iter().cloned().collect();
    off.sort();
    lines.extend(off.into_iter().map(|h| ('f', h, String::new())));
    lines.extend(ui.kept.iter().map(|(n, v)| ('k', n.clone(), v.clone())));
    let mut tips: Vec<_> = ui.live.tooltips.iter().filter(|(_, v)| v.len() <= MAX_TIP).collect();
    tips.sort();
    lines.extend(tips.into_iter().map(|(k, v)| ('p', k.clone(), v.clone())));
    if let Some(name) = carry::put(&ui.live.charts) {
        lines.push(('g', name, String::new()));
    }
    let write = |lines: &[(char, String, String)]| {
        let mut o = String::from("phs-form 1\n");
        for (t, id, v) in lines {
            let _ = writeln!(o, "{t}\t{}\t{}", esc(id), esc(v));
        }
        o
    };
    let mut out = write(&lines);
    if out.len() > MAX_STATE {
        // too much typed: the longest words are not kept, the rest is
        lines.retain(|(t, _, v)| !(matches!(t, 'e' | 't' | 'k') && v.len() > 1024));
        out = write(&lines);
        if out.len() > MAX_STATE {
            return String::new();
        }
    }
    out
}

/// The state a button left, read back: the fields kept now (before `load`, which reads a table's
/// page from them), the rest to lay over the form after `load`.
struct Saved(Vec<(char, String, String)>);

fn read_saved(s: &str) -> Option<Saved> {
    let mut lines = s.lines();
    if lines.next()? != "phs-form 1" {
        return None;
    }
    let mut out = Vec::new();
    for l in lines {
        let mut p = l.splitn(3, '\t');
        let (Some(t), Some(id), Some(v)) = (p.next(), p.next(), p.next()) else { continue };
        let Some(t) = t.chars().next() else { continue };
        out.push((t, unesc(id), unesc(v)));
    }
    Some(Saved(out))
}

impl Saved {
    fn kept_into(&self, ui: &mut Ui) {
        for (_, n, v) in self.0.iter().filter(|(t, _, _)| *t == 'k') {
            ui.keep(n, v.clone());
        }
    }

    fn over(&self, ui: &mut Ui) {
        // what the button left hidden, turned off and its ToolTips are the page's now, whole
        ui.live.hidden.clear();
        ui.live.off.clear();
        ui.live.tooltips.clear();
        for (t, id, v) in &self.0 {
            let known = ui.control(id).is_some();
            match t {
                'e' if known => ui.set_text(id, v.clone()),
                'c' if known => ui.set_checked(id, v == "1"),
                'o' if known => ui.choose(id, v.parse().ok()),
                'l' if known => {
                    if let Some(l) = ui.live.lists.get_mut(id) {
                        l.chosen = l.rows.iter().position(|r| r.id == *v);
                    }
                }
                'v' if known => ui.set_value(id, v.parse().unwrap_or(0.0)),
                't' => {
                    ui.live.text.insert(id.clone(), v.clone());
                }
                'h' => {
                    ui.live.hidden.insert(id.clone());
                }
                'f' => {
                    ui.live.off.insert(id.clone());
                }
                'p' => ui.live.set_tooltip(id, v.clone()),
                'g' => {
                    for (c, chart) in carry::take(id) {
                        ui.live.charts.insert(c, chart);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The page on GET: the form, `load` (the program's), then what a button left for it.
pub fn show<S>(req: &Request, form: &'static Form<'static>, me: &mut S, load: impl FnOnce(&mut S, &mut Ui) -> Result<()>) -> Result<Html> {
    let mut ui = Ui::for_request(form, req);
    let key = state_key(form);
    let saved = req.session(&key).and_then(|s| read_saved(&s));
    if saved.is_some() {
        req.remove_session(&key);
        ui.back = true;
    }
    if let Some(s) = &saved {
        s.kept_into(&mut ui);
    }
    load(me, &mut ui)?;
    if let Some(s) = &saved {
        s.over(&mut ui);
    }
    let press = new_press(req);
    Ok(ui.html_with(req, Some(&press)))
}

/// A press the page may be sent with once: kept among the visitor's open ones (the newest
/// [`PRESSES`]; an older page's is forgotten, and its button only shows the page again).
fn new_press(req: &Request) -> String {
    let press = phs::secure::token()[..24].to_string();
    let mut open: Vec<String> = req.session(PRESSES_KEY).map(|s| s.split(' ').filter(|t| !t.is_empty()).map(String::from).collect()).unwrap_or_default();
    open.push(press.clone());
    let from = open.len().saturating_sub(PRESSES);
    req.set_session(PRESSES_KEY, open[from..].join(" "));
    press
}

/// Whether this press may run the button: one of the visitor's open presses, taken now so a second
/// send of the same page (a double click, Back and again, a resent POST) does nothing. A visitor
/// with no presses kept (no session: cookies off) is let through, as phs's CSRF check already was.
fn take_press(req: &Request, press: Option<&str>) -> bool {
    let Some(kept) = req.session(PRESSES_KEY) else { return true };
    let mut open: Vec<&str> = kept.split(' ').filter(|t| !t.is_empty()).collect();
    match press.and_then(|p| open.iter().position(|t| *t == p)) {
        Some(i) => {
            open.remove(i);
            req.set_session(PRESSES_KEY, open.join(" "));
            true
        }
        None => false,
    }
}

/// A button pressed (POST to `?form`): the form made again, what was typed read into it, the
/// button's method (`click`), then back to the page (303), its state kept for it.
pub fn post<S>(
    req: &Request,
    form: &'static Form<'static>,
    me: &mut S,
    load: impl FnOnce(&mut S, &mut Ui) -> Result<()>,
    click: impl FnOnce(&mut S, &mut Ui, &'static Control<'static>) -> Result<()>,
) -> Result<Reply> {
    let mut ui = Ui::for_request(form, req);
    ui.back = true;
    let body = String::from_utf8_lossy(req.body()).into_owned();
    let fields = phai_surface::html::fields(&body);
    // pressed already (twice in a row, or an old page): the page as it is now, nothing done again
    let press = fields.iter().find(|(n, _)| n == "_press").map(|(_, v)| v.as_str());
    if !take_press(req, press) {
        return Ok(Reply::redirect(&here(req)));
    }
    for (n, v) in &fields {
        if let Some(name) = n.strip_prefix("k:") {
            ui.keep(name, v.clone());
        }
    }
    // a table's page turned: before load, which reads it
    let pressed = fields.iter().find(|(n, _)| n == "button").map(|(_, v)| v.as_str()).unwrap_or("");
    if let Some((id, way)) = pressed.rsplit_once(':').filter(|(_, w)| matches!(*w, "prev" | "next")) {
        if form.controls.iter().any(|c| c.id == id) {
            let page = ui.kept(&page_field(id)).and_then(|p| p.parse::<usize>().ok()).unwrap_or(1).max(1);
            let page = if way == "next" { page.saturating_add(1) } else { page.saturating_sub(1).max(1) };
            // past the last page: bind_table brings it back to the last
            ui.keep(&page_field(id), page.to_string());
        }
    }
    // a grid's button: done by the grid's bind_table, in load
    if let Some((id, rest)) = pressed.split_once(':') {
        if form.controls.iter().any(|c| c.id == id && c.kind == Kind::List) {
            let (verb, key) = match rest.split_once(':') {
                Some((v, k)) => (v, Some(k)),
                None => (rest, None),
            };
            if let Some(p) = grid::Press::parse(verb, key) {
                ui.press = Some((id.to_string(), p));
                let typed = format!("{id}.");
                ui.typed = fields.iter().filter(|(n, _)| n.strip_prefix(&typed).is_some_and(|r| r.starts_with(['v', 'n']))).take(256).cloned().collect();
            }
        }
    }
    load(me, &mut ui)?;
    if let Some(c) = phai_surface::html::post(form, &mut ui.live, &body) {
        click(me, &mut ui, c)?;
    }
    if let Some(to) = ui.go.take() {
        return Ok(Reply::redirect(&encode(&to, "/?=&#%+:,;@!$'()*")));
    }
    let state = save(&ui);
    if !state.is_empty() {
        req.set_session(&state_key(form), state);
    }
    Ok(Reply::redirect(&here(req)))
}

/// Charts a button's method left for its page, in this process's memory: too large and too rich for
/// the session (a chart is its data and dozens of settings), and the page after the 303 is made by
/// this process. Each set is taken once, by a random name only the visitor's session holds.
mod carry {
    use super::{Chart, CARRY_CELLS, CARRY_FOR};
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;
    use std::time::Instant;

    struct Left {
        name: String,
        at: Instant,
        cells: usize,
        charts: Vec<(String, Chart)>,
    }

    /// Sets of charts waiting for their pages, within `budget` cells.
    pub struct Carry {
        left: Mutex<VecDeque<Left>>,
        budget: usize,
    }

    /// This process's: every page's.
    static ALL: Carry = Carry::new(CARRY_CELLS);

    fn cells(c: &Chart) -> usize {
        c.data.labels.len() + c.data.headers.len() + c.data.values.iter().map(Vec::len).sum::<usize>()
    }

    /// Keeps `charts` for the page; its name, or None with none to keep or too large to.
    pub fn put(charts: &HashMap<String, Chart>) -> Option<String> {
        ALL.put(charts)
    }

    /// The charts kept under `name`, taken: none when gone (too old, let go, the server started again).
    pub fn take(name: &str) -> Vec<(String, Chart)> {
        ALL.take(name)
    }

    impl Carry {
        pub const fn new(budget: usize) -> Carry {
            Carry { left: Mutex::new(VecDeque::new()), budget }
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Left>> {
            let mut left = self.left.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            left.retain(|l| now.duration_since(l.at) < CARRY_FOR);
            left
        }

        pub fn put(&self, charts: &HashMap<String, Chart>) -> Option<String> {
            if charts.is_empty() {
                return None;
            }
            let n: usize = charts.values().map(|c| cells(c) + 1).sum();
            if n > self.budget {
                return None;
            }
            let name = phs::secure::token()[..32].to_string();
            let charts = charts.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let mut left = self.lock();
            let mut held: usize = left.iter().map(|l| l.cells).sum();
            while held + n > self.budget {
                match left.pop_front() {
                    Some(l) => held -= l.cells,
                    None => break,
                }
            }
            left.push_back(Left { name: name.clone(), at: Instant::now(), cells: n, charts });
            Some(name)
        }

        pub fn take(&self, name: &str) -> Vec<(String, Chart)> {
            let mut left = self.lock();
            match left.iter().position(|l| l.name == name) {
                Some(i) => left.remove(i).map(|l| l.charts).unwrap_or_default(),
                None => Vec::new(),
            }
        }

        #[cfg(test)]
        pub fn held(&self) -> usize {
            self.lock().iter().map(|l| l.cells).sum()
        }
    }
}

#[cfg(test)]
mod tests;
