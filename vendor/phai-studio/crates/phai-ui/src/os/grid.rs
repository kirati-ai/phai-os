//! WinForms' DataGridView on Linux: `phai_ui::ctl::Grid`, the same type and methods as on Windows
//! (`crate::grid`), its rows drawn by phai-surface's list in its details view (a header of columns, a
//! click on one sorts by it, their edges dragged to size them, only the rows in view drawn, so a grid of
//! a hundred thousand rows draws as one of ten). The grid's cells are kept here, as the program gave them;
//! what the list shows is each column's value as its format says ([`format_value`]).
//!
//! A cell is changed with a double-click on it (unless the grid or its column is read only): a box over
//! the window with its words, OK keeps what is typed and the grid's own method (`on_change`) runs,
//! Escape leaves it as it was. Another row chosen raises SelectionChanged (`select`).
//!
//! What if: a row with fewer cells than columns shows the rest empty, one with more keeps them (a hidden
//! key); a row asked for that is not there reads as empty and is never made by `set_cell`; a column
//! hidden leaves the list (its cells kept); every column hidden shows the rows' first cells; the find
//! box and the columns' filters set rows aside and give them back in their first order; sorting reads
//! each row's key once (numbers as numbers, words without regard to case); the grid's own pages keep
//! every row and show one page of them, a change on the page kept in every row.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

pub use crate::gridcol::{format_value, rules, truthy, Align, Column, EditOn, Editor, Rule, Summary};
use crate::os::ctl::{Grid, ListView};
use crate::os::form::{ctl_of, fire, with_live};
use crate::os::win::HWND;

/// A grid's own, beside what phai-surface draws (`live.lists[id]`: the rows shown, the one chosen).
#[derive(Default)]
pub(crate) struct State {
    heads: Vec<String>,
    widths: Vec<i32>,
    cols: Vec<Column>,
    /// The rows shown, in order: what the program's row numbers count.
    rows: Vec<Vec<String>>,
    /// Each shown row's first place, from 1 (its tag): the order the find box and the filters give
    /// back; 0 for a row added since (it comes after).
    tags: Vec<usize>,
    /// Rows the find box or a column's filter left out, with their tags.
    out: Vec<(usize, Vec<String>)>,
    /// What the find box looks for (lower case); empty: nothing.
    find: String,
    /// Each filtered column's values that stay.
    filters: BTreeMap<usize, Vec<String>>,
    /// The column the rows are sorted by, and whether up.
    sorted: Option<(usize, bool)>,
    /// Rows a page; 0: every row shown.
    page_size: usize,
    page: usize,
    page_buttons: usize,
    /// The grid's own pages: every row (a row's tag is its place here, from 1).
    all: Vec<Vec<String>>,
    /// The program fills each page (it hears PageChanged): the rows in all, for the pages.
    by_program: bool,
    /// Copied rows leave their headings out ([`set_copy_headers`]); Windows' grids copy them unless told.
    no_copy_headers: bool,
    total: usize,
    /// A detail grid's master: its handle, its column, and this grid's column holding the key.
    master: Option<(u32, usize, usize)>,
    /// A ListView's large pictures' size ([`ListView::set_picture_size`]): its rows shown as pictures with
    /// their words under them (phai-surface's icons view). None: rows under columns.
    pictures: Option<(i32, i32)>,
    /// A ListView's rows' pictures and groups, beside its rows (a row past their end has neither).
    row_pics: Vec<Option<phai_surface::Picture>>,
    row_groups: Vec<Option<usize>>,
    /// A ListView's small icons ([`ListView::set_icons`]; "" where Phai has none like it), and each row's: its place in them.
    icons: Vec<&'static str>,
    row_icons: Vec<Option<usize>>,
    /// A ListView's groups' headings ([`ListView::groups_add`]).
    groups: Vec<String>,
    /// With groups: what the list shows, in order - a program's row, or None for a heading. Without
    /// groups the list shows the rows as they are.
    shown: Vec<Option<usize>>,
}

impl State {
    /// A ListView whose rows the list shows otherwise than one a line: as pictures, or in groups.
    fn arranged(&self) -> bool {
        self.pictures.is_some() || !self.groups.is_empty()
    }
    /// The program's row of the list's row `i` (None: a heading).
    fn row_of(&self, i: usize) -> Option<usize> {
        if self.groups.is_empty() {
            Some(i)
        } else {
            self.shown.get(i).copied().flatten()
        }
    }
    /// The list's row showing the program's row `r` (None: not shown - in no group while there are groups).
    fn shown_of(&self, r: usize) -> Option<usize> {
        if self.groups.is_empty() {
            Some(r)
        } else {
            self.shown.iter().position(|x| *x == Some(r))
        }
    }
    /// The grid pages its own rows.
    fn paged(&self) -> bool {
        self.page_size > 0 && !self.by_program
    }
}

thread_local! {
    static GRIDS: RefCell<HashMap<u32, State>> = RefCell::new(HashMap::new());
}

/// Grid `h`'s window has closed: its rows let go (its handle is another control's next).
pub(crate) fn forget(h: HWND) {
    GRIDS.with(|g| g.borrow_mut().remove(&h.0));
}

fn with<R>(h: HWND, f: impl FnOnce(&mut State) -> R) -> R {
    GRIDS.with(|g| f(g.borrow_mut().entry(h.0).or_default()))
}

fn id_of(h: HWND) -> String {
    ctl_of(h).map(|c| c.1).unwrap_or_default()
}

/// The columns shown, by their place among all of them; none shown: the first, so the rows have words.
fn shown_cols(s: &State) -> Vec<usize> {
    let n = s.heads.len().max(s.cols.len());
    let v: Vec<usize> = (0..n).filter(|c| s.cols.get(*c).is_none_or(|c| c.visible)).collect();
    if v.is_empty() {
        vec![0]
    } else {
        v
    }
}

fn col(s: &State, c: usize) -> Column {
    s.cols.get(c).cloned().unwrap_or_default()
}

/// Row `r` as the list shows it: the first shown column its words, the others its cells.
fn list_row(s: &State, shown: &[usize], i: usize, r: &[String]) -> phai_surface::Row {
    let value = |c: usize| format_value(&col(s, c).format, r.get(c).map(String::as_str).unwrap_or(""));
    let mut row = phai_surface::Row::new(i.to_string(), value(shown[0]));
    row.cells = shown[1..].iter().map(|c| value(*c)).collect();
    if let Some(icon) = s.row_icons.get(i).copied().flatten().and_then(|at| s.icons.get(at)).filter(|n| !n.is_empty()) {
        row = row.colour_icon(*icon);
    }
    row
}

/// What the list shows made again from the grid's own: its columns, its rows, the sort's arrow; the
/// rows chosen kept where they still are.
fn show(h: HWND) {
    let id = id_of(h);
    let (columns, rows, sort) = with(h, |s| {
        let shown = shown_cols(s);
        let columns: Vec<phai_surface::Column> = shown
            .iter()
            .map(|c| {
                let mut k = phai_surface::Column::new(s.heads.get(*c).cloned().unwrap_or_default(), s.widths.get(*c).copied().unwrap_or(100));
                k.right = col(s, *c).align == Align::Right;
                k
            })
            .collect();
        let mut rows: Vec<phai_surface::Row> = s.rows.iter().enumerate().map(|(i, r)| list_row(s, &shown, i, r)).collect();
        if s.arranged() {
            rows = arrange(s, rows);
        }
        let sort = s.sorted.and_then(|(c, up)| shown.iter().position(|x| *x == c).map(|k| (k, !up)));
        (columns, rows, sort)
    });
    let pictures = with(h, |s| s.pictures);
    with_live(|l| {
        let list = l.lists.entry(id).or_default();
        list.view = match pictures {
            Some((w, _)) => phai_surface::View::Icons(w),
            None => phai_surface::View::Details,
        };
        list.picture_h = pictures.map_or(0, |p| p.1);
        // the widths dragged by the person stay while the columns are the same
        if list.columns.len() != columns.len() || list.columns.iter().zip(&columns).any(|(a, b)| a.words != b.words) {
            list.columns = columns;
        } else {
            for (a, b) in list.columns.iter_mut().zip(columns) {
                a.right = b.right;
            }
        }
        let n = rows.len();
        list.rows = rows;
        list.sort = sort;
        list.chosen = list.chosen.filter(|i| *i < n);
        list.marked.retain(|i| *i < n);
        list.anchor = list.anchor.filter(|i| *i < n);
        list.top = list.top.min(n.saturating_sub(1));
    });
}

/// A ListView's rows as its list shows them: each with its picture; with groups, each group's heading and
/// then its rows, the groups in their order (an empty group not shown, nor a row in none), what is shown
/// kept in `s.shown`. One pass over the rows.
fn arrange(s: &mut State, rows: Vec<phai_surface::Row>) -> Vec<phai_surface::Row> {
    let mut rows: Vec<Option<phai_surface::Row>> = rows
        .into_iter()
        .enumerate()
        .map(|(i, mut r)| {
            r.picture = s.row_pics.get(i).cloned().flatten();
            Some(r)
        })
        .collect();
    s.shown.clear();
    if s.groups.is_empty() {
        return rows.into_iter().flatten().collect();
    }
    let mut by_group: Vec<Vec<usize>> = vec![Vec::new(); s.groups.len()];
    for i in 0..rows.len() {
        if let Some(g) = s.row_groups.get(i).copied().flatten().filter(|g| *g < by_group.len()) {
            by_group[g].push(i);
        }
    }
    let mut out = Vec::with_capacity(rows.len() + s.groups.len());
    for (g, members) in by_group.iter().enumerate() {
        if members.is_empty() {
            continue;
        }
        out.push(phai_surface::Row::heading(s.groups[g].clone()));
        s.shown.push(None);
        for &i in members {
            if let Some(r) = rows[i].take() {
                out.push(r);
                s.shown.push(Some(i));
            }
        }
    }
    out
}

/// Row `i` of the list made again from the grid's (one cell changed: nothing else is).
fn show_row(h: HWND, i: usize) {
    let id = id_of(h);
    // a ListView in groups: its rows are not where the grid's are
    if with(h, |s| !s.groups.is_empty()) {
        show(h);
        return;
    }
    let Some(row) = with(h, |s| {
        s.rows.get(i).map(|r| {
            let mut row = list_row(s, &shown_cols(s), i, r);
            row.picture = s.row_pics.get(i).cloned().flatten();
            row
        })
    }) else {
        return;
    };
    with_live(|l| {
        if let Some(slot) = l.lists.get_mut(&id).and_then(|list| list.rows.get_mut(i)) {
            *slot = row;
        }
    });
}

/// Whether the rows copied ([`Grid::copy_rows`], Ctrl+C) begin with the headings, as Windows' `set_copy_headers`.
pub fn set_copy_headers(h: impl Into<HWND>, on: bool) {
    with(h.into(), |s| s.no_copy_headers = !on);
}

/// The grid's rows with their tags: each row's first place, from 1, as the program gave them ([`Grid`]'s
/// fill), 0 for a row added since - as Windows' `grid_tagged_rows`. Rows the find box or a filter set aside
/// count too (they are the grid's, only not shown); the grid's own pages: every page's rows.
pub fn grid_tagged_rows(h: impl Into<HWND>) -> Vec<(usize, Vec<String>)> {
    with(h.into(), |s| {
        if s.paged() {
            return s.all.iter().cloned().enumerate().map(|(i, r)| (i + 1, r)).collect();
        }
        let mut rows: Vec<(usize, Vec<String>)> = s.rows.iter().enumerate().map(|(i, r)| (s.tags.get(i).copied().unwrap_or(0), r.clone())).collect();
        rows.extend(s.out.iter().cloned());
        rows
    })
}

/// A grid made by the form: its list in the details view.
pub(crate) fn made(h: HWND) {
    with(h, |s| s.page_buttons = crate::paging::PAGE_BUTTONS);
    show(h);
}

/// New columns - a heading and a width each - and no rows: a query's result has its own. As on Windows,
/// the sort, the filters and the master are forgotten.
pub fn set_columns(h: impl Into<HWND>, columns: &[(&str, i32)]) {
    let h: HWND = h.into();
    with(h, |s| {
        s.heads = columns.iter().map(|(w, _)| w.to_string()).collect();
        s.widths = columns.iter().map(|(_, n)| *n).collect();
        s.cols.clear();
        s.rows.clear();
        s.row_pics.clear();
        s.row_groups.clear();
        s.row_icons.clear();
        s.tags.clear();
        s.out.clear();
        s.all.clear();
        s.sorted = None;
        s.filters.clear();
        s.find.clear();
        s.master = None;
        s.page = 0;
    });
    let id = id_of(h);
    with_live(|l| {
        if let Some(list) = l.lists.get_mut(&id) {
            list.columns.clear();
            list.chosen = None;
            list.marked.clear();
            list.top = 0;
        }
    });
    show(h);
}

/// Rows sorted by column `col`, up or down: each row's key read once.
fn sort_rows<T>(rows: &mut Vec<T>, cells: impl Fn(&T) -> &[String], col: usize, up: bool) {
    type Keyed<T> = (Option<f64>, String, T);
    let mut keyed: Vec<Keyed<T>> = std::mem::take(rows)
        .into_iter()
        .map(|r| {
            let v = cells(&r).get(col).map(String::as_str).unwrap_or("").to_string();
            (v.trim().replace(',', "").parse::<f64>().ok(), v.to_lowercase(), r)
        })
        .collect();
    keyed.sort_by(|(xa, la, _), (xb, lb, _)| {
        let o = match (xa, xb) {
            (Some(x), Some(y)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
            _ => la.cmp(lb),
        };
        if up {
            o
        } else {
            o.reverse()
        }
    });
    *rows = keyed.into_iter().map(|(_, _, r)| r).collect();
}

/// The key of a detail grid's master row: (this grid's column, the value), or None when it has no master.
/// A master with no row chosen: a value no row has.
fn master_key(h: HWND) -> Option<(usize, String)> {
    let (m, mc, dc) = with(h, |s| s.master)?;
    let m = HWND(m);
    let key = Grid(m).selected_row().map(|r| Grid(m).cell(r, mc)).unwrap_or_else(|| "\u{0}none".into());
    Some((dc, key))
}

/// The rows set aside again by the find box, the columns' filters and the master: every row taken back in
/// its first order (the page shown, when the grid pages itself), those that pass shown, sorted as they were.
fn refilter(h: HWND) {
    let key = master_key(h);
    with(h, |s| {
        let mut all: Vec<(usize, Vec<String>)> = if s.paged() {
            let from = (s.page * s.page_size).min(s.all.len());
            let to = (from + s.page_size).min(s.all.len());
            s.out.clear();
            (from..to).map(|i| (i + 1, s.all[i].clone())).collect()
        } else {
            let shown = std::mem::take(&mut s.rows);
            let tags = std::mem::take(&mut s.tags);
            let mut v: Vec<(usize, Vec<String>)> = tags.into_iter().zip(shown).collect();
            v.append(&mut s.out);
            // their first order: by tag, those added since (0) after, as they were
            let mut keyed: Vec<(usize, usize, (usize, Vec<String>))> = v.into_iter().enumerate().map(|(i, r)| (if r.0 == 0 { usize::MAX } else { r.0 }, i, r)).collect();
            keyed.sort_by_key(|(t, i, _)| (*t, *i));
            keyed.into_iter().map(|(_, _, r)| r).collect()
        };
        let shown = shown_cols(s);
        let find = s.find.clone();
        let found = |r: &[String]| find.is_empty() || shown.iter().any(|c| r.get(*c).is_some_and(|v| v.to_lowercase().contains(&find)));
        let filters = &s.filters;
        let passes = |r: &[String]| filters.iter().all(|(c, keep)| keep.iter().any(|k| k == r.get(*c).map(String::as_str).unwrap_or("")));
        let mastered = |r: &[String]| key.as_ref().is_none_or(|(c, k)| r.get(*c).map(String::as_str).unwrap_or("") == k);
        let (keep, out): (Vec<_>, Vec<_>) = std::mem::take(&mut all).into_iter().partition(|(_, r)| found(r) && passes(r) && mastered(r));
        let mut keep = keep;
        if let Some((c, up)) = s.sorted {
            sort_rows(&mut keep, |r| &r.1, c, up);
        }
        s.tags = keep.iter().map(|r| r.0).collect();
        s.rows = keep.into_iter().map(|r| r.1).collect();
        if !s.paged() {
            s.out = out;
        }
    });
    show(h);
}

/// The detail grids of master `h` follow its row chosen.
pub(crate) fn follow_master(h: HWND) {
    let details: Vec<u32> = GRIDS.with(|g| g.borrow().iter().filter(|(_, s)| s.master.is_some_and(|m| m.0 == h.0)).map(|(d, _)| *d).collect());
    for d in details {
        refilter(HWND(d));
    }
}

/// Whether cell (`row`, `col`) may be changed by the person: the grid and its column not read only.
pub(crate) fn editable(h: HWND, col: usize) -> bool {
    // a ListView's rows are never typed into
    !ctl_of(h).is_some_and(|c| c.0 == "list") && !Grid(h).read_only() && !with(h, |s| s.cols.get(col).is_some_and(|c| c.read_only || c.editor == Editor::Check))
}

/// How column `i` (from 0) of grid `h` shows and takes its cells - what the form says of it.
pub fn set_column(h: impl Into<HWND>, i: usize, c: Column) {
    Grid(h.into()).set_column(i, c)
}

/// Each column's side, in order (`left, right, center`); the first stays left, as Windows keeps it.
pub(crate) fn column_align(h: HWND, aligns: &str) {
    let g = Grid(h);
    for (i, a) in aligns.split(',').map(str::trim).enumerate().skip(1) {
        let align = match a {
            "right" => Align::Right,
            "center" | "centre" => Align::Center,
            _ => Align::Left,
        };
        g.set_column(i, Column { align, ..g.column(i) });
    }
}

/// The column (among all) of column `k` of those shown.
pub(crate) fn shown_column(h: HWND, k: usize) -> Option<usize> {
    with(h, |s| shown_cols(s).get(k).copied())
}

/// A heading clicked (its place among those shown): sorted by it, up first, down when clicked again - as
/// Windows' grid; a column that does not sort: nothing. True when it sorted.
pub(crate) fn heading_clicked(h: HWND, k: usize) -> bool {
    let Some((c, up)) = with(h, |s| {
        let c = *shown_cols(s).get(k)?;
        if !col(s, c).allow_sort {
            return None;
        }
        Some((c, s.sorted != Some((c, true))))
    }) else {
        return false;
    };
    Grid(h).sort_by(c, up);
    true
}

/// The dialog's button that keeps a cell's new words: it says which grid, row and column.
pub(crate) const CELL: &str = "__cell";

/// The box a cell's words are changed in (over the window): its OK button names the grid, the row and
/// the column ([`cell_answer`]); None when the cell may not be changed.
pub(crate) fn cell_editor(h: HWND, row: usize, k: usize) -> Option<phai_surface::Dialog> {
    let c = shown_column(h, k)?;
    if !editable(h, c) || row >= Grid(h).rows_count() {
        return None;
    }
    let mut line = phai_surface::Edit::new(&Grid(h).cell(row, c));
    line.anchor = Some(0);
    line.caret = line.text.len();
    let title = with(h, |s| s.heads.get(c).cloned().unwrap_or_default());
    Some(phai_surface::Dialog {
        title,
        input: Some(line),
        buttons: vec![("cancel".into(), crate::text::t("Cancel").to_string()), (format!("{CELL}\u{1f}{}\u{1f}{row}\u{1f}{c}", h.0), crate::text::t("OK").to_string())],
        cancel: Some(0),
        ..Default::default()
    })
}

/// A cell editor's OK: (grid, row, column), when `button` is one.
pub(crate) fn cell_answer(button: &str) -> Option<(HWND, usize, usize)> {
    let mut p = button.strip_prefix(CELL)?.strip_prefix('\u{1f}')?.split('\u{1f}');
    let h = p.next()?.parse().ok()?;
    let row = p.next()?.parse().ok()?;
    let col = p.next()?.parse().ok()?;
    Some((HWND(h), row, col))
}

/// A cell changed by the person: kept, and the grid's method (`on_change`) runs.
pub(crate) fn cell_edited(h: HWND, row: usize, col: usize, words: &str) {
    if row < Grid(h).rows_count() && Grid(h).cell(row, col) != words {
        Grid(h).set_cell(row, col, words);
        fire(h, "input");
    }
}

/// The page shown made again from every row (the grid's own pages).
fn show_page(h: HWND) {
    with(h, |s| {
        if s.paged() {
            s.page = s.page.min(s.all.len().saturating_sub(1) / s.page_size.max(1));
        }
    });
    refilter(h);
}

impl Grid {
    /// Every row's cells - the page shown, when the grid pages ([`Grid::all_rows`] for every page).
    pub fn rows(self) -> Vec<Vec<String>> {
        with(self.0, |s| s.rows.clone())
    }
    /// Adds a row at the bottom, a cell for each column.
    /// ไทย: เพิ่มแถวท้ายตาราง ใส่ข้อความทีละคอลัมน์
    pub fn rows_add(self, cells: &[&str]) {
        let cells: Vec<String> = cells.iter().map(|s| s.to_string()).collect();
        let paged = with(self.0, |s| {
            if s.paged() {
                s.all.push(cells.clone());
                true
            } else {
                s.rows.push(cells);
                s.tags.push(0);
                false
            }
        });
        if paged {
            show_page(self.0);
            return;
        }
        // one more row of the list; nothing else made again
        let id = id_of(self.0);
        let Some(row) = with(self.0, |s| s.rows.last().map(|r| list_row(s, &shown_cols(s), s.rows.len() - 1, r))) else { return };
        with_live(|l| l.lists.entry(id).or_default().rows.push(row));
    }
    /// Takes out every row.
    /// ไทย: ลบทุกแถว
    pub fn rows_clear(self) {
        with(self.0, |s| {
            s.rows.clear();
            s.tags.clear();
            s.out.clear();
            s.all.clear();
            s.page = 0;
        });
        show(self.0);
    }
    pub fn rows_count(self) -> usize {
        with(self.0, |s| s.rows.len())
    }
    /// Every row at once, in place of those it had.
    pub fn fill(self, rows: &[Vec<String>]) {
        with(self.0, |s| {
            s.out.clear();
            if s.paged() {
                s.all = rows.to_vec();
                s.rows.clear();
                s.tags.clear();
                s.page = 0;
            } else {
                s.rows = rows.to_vec();
                s.tags = (1..=rows.len()).collect();
                s.all.clear();
            }
        });
        let sorted = with(self.0, |s| s.sorted.is_some() || !s.find.is_empty() || !s.filters.is_empty() || s.master.is_some() || s.paged());
        if sorted {
            refilter(self.0);
        } else {
            show(self.0);
        }
    }
    /// The words in row `row`, column `col` (both from 0); empty when there is no such cell.
    pub fn cell(self, row: usize, col: usize) -> String {
        with(self.0, |s| s.rows.get(row).and_then(|r| r.get(col)).cloned().unwrap_or_default())
    }
    /// Changes the words in row `row`, column `col` (both from 0); a row that is not there: nothing.
    /// ไทย: เปลี่ยนข้อความในแถว row คอลัมน์ col (นับจาก 0 ทั้งคู่)
    pub fn set_cell(self, row: usize, col: usize, text: &str) {
        let done = with(self.0, |s| {
            let Some(r) = s.rows.get_mut(row) else { return false };
            if r.len() <= col {
                r.resize(col + 1, String::new());
            }
            r[col] = text.to_string();
            // the grid's own pages: kept in every row too
            let tag = s.tags.get(row).copied().unwrap_or(0);
            if s.paged() && tag > 0 {
                if let Some(a) = s.all.get_mut(tag - 1) {
                    if a.len() <= col {
                        a.resize(col + 1, String::new());
                    }
                    a[col] = text.to_string();
                }
            }
            true
        });
        if done {
            show_row(self.0, row);
        }
    }
    /// The place of the chosen row - `None` when none is chosen.
    pub fn selected_row(self) -> Option<usize> {
        let id = id_of(self.0);
        let at = with_live(|l| l.lists.get(&id).and_then(|x| x.selected().first().copied()))?;
        with(self.0, |s| s.row_of(at))
    }
    /// No row chosen.
    pub fn clear_selection(self) {
        let id = id_of(self.0);
        with_live(|l| {
            if let Some(x) = l.lists.get_mut(&id) {
                x.chosen = None;
                x.marked.clear();
            }
        });
    }
    /// New columns - a heading and a width each - and no rows.
    pub fn set_columns(self, columns: &[(&str, i32)]) {
        set_columns(self.0, columns)
    }
    /// Takes out row `at` (as shown, from 0).
    pub fn rows_remove_at(self, at: usize) {
        let paged = with(self.0, |s| {
            if at >= s.rows.len() {
                return None;
            }
            let tag = s.tags.remove(at);
            s.rows.remove(at);
            if s.paged() && tag > 0 && tag <= s.all.len() {
                s.all.remove(tag - 1);
                return Some(true);
            }
            Some(false)
        });
        match paged {
            Some(true) => show_page(self.0),
            Some(false) => {
                show(self.0);
            }
            None => {}
        }
    }
    /// Rows `a` and `b` change places, cells and all - Move up, Move down.
    pub fn rows_swap(self, a: usize, b: usize) {
        let ok = with(self.0, |s| {
            if a == b || a >= s.rows.len() || b >= s.rows.len() {
                return false;
            }
            s.rows.swap(a, b);
            s.tags.swap(a, b);
            true
        });
        if ok {
            show_row(self.0, a);
            show_row(self.0, b);
        }
    }
    /// Chooses row `at` alone, scrolled into sight; SelectionChanged as on Windows.
    pub fn select_row(self, at: usize) {
        let id = id_of(self.0);
        // the list's row showing it (a ListView in groups: not the same); none shown: nothing
        let Some(at) = with(self.0, |s| s.shown_of(at)) else { return };
        let place = crate::os::form::with_ctl(self.0, |c| phai_surface::Rect::new(0, 0, c.place.w, c.place.h)).unwrap_or(phai_surface::Rect::new(0, 0, 1, 1));
        let fit = ((place.h - phai_surface::list::HEAD_H) / phai_surface::list::DETAIL_H).max(1) as usize;
        let changed = with_live(|l| {
            let Some(x) = l.lists.get_mut(&id).filter(|x| at < x.rows.len()) else { return false };
            let was = x.selected();
            x.marked.clear();
            x.chosen = Some(at);
            x.anchor = Some(at);
            if x.view == phai_surface::View::Details {
                x.keep_in_view(fit);
            } else {
                phai_surface::list::keep_chosen_in_view(place, x);
            }
            was != [at]
        });
        if changed {
            follow_master(self.0);
            fire(self.0, "select");
        }
    }
    /// `true`: its cells can be read, not changed (the form's ReadOnly too).
    pub fn set_read_only(self, on: bool) {
        crate::os::form::with_ctl(self.0, |c| c.read_only = on);
    }
    pub fn read_only(self) -> bool {
        crate::os::form::with_ctl(self.0, |c| c.read_only).unwrap_or(false)
    }
    /// The rows chosen, by place.
    pub fn selected_rows(self) -> Vec<usize> {
        let id = id_of(self.0);
        let at = with_live(|l| l.lists.get(&id).map(|x| x.selected()).unwrap_or_default());
        with(self.0, |s| at.into_iter().filter_map(|i| s.row_of(i)).collect())
    }
    /// The rows sorted by a column, up or down - as a click on its heading. When the grid pages itself,
    /// every page together.
    pub fn sort_by(self, col: usize, up: bool) {
        with(self.0, |s| {
            s.sorted = Some((col, up));
            if s.paged() {
                sort_rows(&mut s.all, |r| r, col, up);
            }
        });
        refilter(self.0);
    }
    /// A column's properties.
    pub fn column(self, col: usize) -> Column {
        with(self.0, |s| self::col(s, col))
    }
    /// How column `col` (from 0) shows and takes its cells: shown or hidden, its alignment, its format,
    /// read only, sorted.
    pub fn set_column(self, col: usize, c: Column) {
        let sort = c.sort;
        with(self.0, |s| {
            if s.cols.len() <= col {
                s.cols.resize(col + 1, Column::default());
            }
            s.cols[col] = c;
        });
        match sort {
            Some(up) => self.sort_by(col, up),
            None => show(self.0),
        }
    }
    /// Looks for words as the find box does: only the rows with them shown; empty shows every row again.
    pub fn find(self, text: &str) {
        with(self.0, |s| s.find = text.trim().to_lowercase());
        refilter(self.0);
    }
    /// Only the rows whose value in column `col` is one of `keep`; `None` shows them all again.
    pub fn set_column_filter(self, col: usize, keep: Option<&[&str]>) {
        with(self.0, |s| match keep {
            Some(k) => {
                s.filters.insert(col, k.iter().map(|s| s.to_string()).collect());
            }
            None => {
                s.filters.remove(&col);
            }
        });
        refilter(self.0);
    }
    /// The values column `col`'s filter keeps; `None` when it has none.
    pub fn column_filter(self, col: usize) -> Option<Vec<String>> {
        with(self.0, |s| s.filters.get(&col).cloned())
    }
    /// Every column's filter taken off.
    pub fn clear_filters(self) {
        with(self.0, |s| s.filters.clear());
        refilter(self.0);
    }
    /// Master-detail: this grid shows only the rows whose column `detail_col` holds `master`'s chosen
    /// row's value in `master_col`, following it.
    pub fn set_master(self, master: Grid, master_col: usize, detail_col: usize) {
        with(self.0, |s| s.master = Some((master.0 .0, master_col, detail_col)));
        refilter(self.0);
    }
    /// The chosen rows as tab-separated lines, the headings first (as Ctrl+C copies them).
    pub fn copy_rows(self) -> String {
        let chosen = self.selected_rows();
        with(self.0, |s| {
            let shown = shown_cols(s);
            let mut lines = Vec::new();
            if !s.no_copy_headers {
                lines.push(shown.iter().map(|c| s.heads.get(*c).cloned().unwrap_or_default()).collect::<Vec<_>>().join("\t"));
            }
            for r in chosen.iter().filter_map(|r| s.rows.get(*r)) {
                lines.push(shown.iter().map(|c| r.get(*c).map(String::as_str).unwrap_or("").replace(['\t', '\n', '\r'], " ")).collect::<Vec<_>>().join("\t"));
            }
            lines.join("\r\n")
        })
    }
    /// The rows shown written to a CSV file Excel opens, Thai and all.
    pub fn export_csv(self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let text = with(self.0, |s| {
            let shown = shown_cols(s);
            let quote = |v: &str| if v.contains([',', '"', '\n', '\r']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() };
            let mut out = String::from("\u{feff}");
            out += &shown.iter().map(|c| quote(s.heads.get(*c).map(String::as_str).unwrap_or(""))).collect::<Vec<_>>().join(",");
            out += "\r\n";
            for r in &s.rows {
                out += &shown.iter().map(|c| quote(&format_value(&col(s, *c).format, r.get(*c).map(String::as_str).unwrap_or("")))).collect::<Vec<_>>().join(",");
                out += "\r\n";
            }
            out
        });
        std::fs::write(path, text)
    }
    /// The rows shown written to an Excel workbook (.xlsx), numbers and dates as Excel's.
    pub fn export_xlsx(self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        use crate::xlsx::{cell_of, Sheet};
        let path = path.as_ref();
        let sheet = with(self.0, |s| {
            let shown = shown_cols(s);
            let cols: Vec<Column> = shown.iter().map(|c| col(s, *c)).collect();
            let rows = s.rows.iter().map(|r| shown.iter().zip(&cols).map(|(c, k)| cell_of(&k.format, r.get(*c).map(String::as_str).unwrap_or(""))).collect()).collect();
            let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            Sheet {
                name,
                headings: shown.iter().map(|c| s.heads.get(*c).cloned().unwrap_or_default()).collect(),
                widths: shown.iter().map(|c| (s.widths.get(*c).copied().unwrap_or(100) as f64 / 7.0).clamp(4.0, 80.0)).collect(),
                rows,
                totals: None,
            }
        });
        crate::xlsx::write(path, &sheet)
    }
    /// The rows shown printed to a PDF: how many pages. Printing comes to Linux with phai-ui's reports
    /// (a later step): 0, nothing written.
    pub fn export_pdf(self, _path: impl AsRef<std::path::Path>, _title: &str) -> usize {
        0
    }
    /// The rows shown as they would print, in a preview window (a later step on Linux: nothing yet).
    pub fn print_preview(self, _title: &str) {}
    /// Paging: `size` rows a page; 0, every row - PageSize.
    pub fn set_page_size(self, size: usize) {
        let rows = with(self.0, |s| {
            let was = s.paged();
            s.page_size = size;
            match (was, s.paged()) {
                // the rows it had become its pages
                (false, true) => {
                    let mut v: Vec<(usize, Vec<String>)> = s.tags.drain(..).zip(s.rows.drain(..)).collect();
                    v.append(&mut s.out);
                    v.sort_by_key(|r| if r.0 == 0 { usize::MAX } else { r.0 });
                    s.all = v.into_iter().map(|r| r.1).collect();
                    s.page = 0;
                    None
                }
                (true, false) => Some(std::mem::take(&mut s.all)),
                _ => None,
            }
        });
        match rows {
            Some(all) => self.fill(&all),
            None => show_page(self.0),
        }
    }
    pub fn page_size(self) -> usize {
        with(self.0, |s| s.page_size)
    }
    /// The page shown, from 0.
    pub fn page(self) -> usize {
        with(self.0, |s| s.page)
    }
    /// Page `p` shown; when the program fills the pages, asked for (PageChanged: it fills it).
    pub fn set_page(self, p: usize) {
        let ask = with(self.0, |s| {
            let p = p.min(page_count(s).saturating_sub(1));
            let changed = p != s.page;
            s.page = p;
            changed && s.by_program
        });
        if ask {
            fire(self.0, "page");
        } else {
            show_page(self.0);
        }
    }
    /// When the program fills the pages: page `p` made the one shown, without PageChanged.
    pub fn move_to_page(self, p: usize) {
        with(self.0, |s| s.page = p);
    }
    /// Page number buttons on the paging bar - PageButtons (7 unless set; 0, only the arrows).
    pub fn set_page_buttons(self, n: usize) {
        with(self.0, |s| s.page_buttons = n)
    }
    pub fn page_count(self) -> usize {
        with(self.0, |s| page_count(s))
    }
    /// When the program fills the pages (it hears PageChanged): the rows in all.
    pub fn set_total(self, total: usize) {
        with(self.0, |s| {
            s.by_program = true;
            s.total = total;
        })
    }
    pub fn total_rows(self) -> usize {
        with(self.0, |s| if s.by_program { s.total } else if s.paged() { s.all.len() } else { s.rows.len() + s.out.len() })
    }
    /// The program fills the pages itself (hearing PageChanged turns it on).
    pub fn set_paged_by_program(self, on: bool) {
        with(self.0, |s| s.by_program = on)
    }
    /// Every row, on every page (those the find box set aside too).
    pub fn all_rows(self) -> Vec<Vec<String>> {
        with(self.0, |s| {
            if s.paged() {
                s.all.clone()
            } else {
                let mut v: Vec<(usize, Vec<String>)> = s.tags.iter().copied().zip(s.rows.iter().cloned()).collect();
                v.extend(s.out.iter().cloned());
                v.sort_by_key(|r| if r.0 == 0 { usize::MAX } else { r.0 });
                v.into_iter().map(|r| r.1).collect()
            }
        })
    }
}

fn page_count(s: &State) -> usize {
    let n = if s.by_program { s.total } else if s.paged() { s.all.len() } else { return 1 };
    n.div_ceil(s.page_size.max(1)).max(1)
}

/// The picture in `bytes` for a ListView's row, at most twice `size` (enough for 200 %), its shape kept;
/// None when it is not a picture phai-image reads (or one larger than 16384 pixels a side, as on Windows).
fn picture_of(bytes: &[u8], size: (i32, i32)) -> Option<phai_surface::Picture> {
    const MOST_SIDE: usize = 16384;
    let limits = phai_image::Limits { pixels: MOST_SIDE * MOST_SIDE, ..Default::default() };
    let img = phai_image::decode_with(bytes, &limits).ok().filter(|i| i.width > 0 && i.height > 0 && i.width <= MOST_SIDE && i.height <= MOST_SIDE)?;
    let img = match phai_image::info(bytes).orientation {
        1 => img,
        o => phai_image::oriented(&img, o),
    };
    let (mw, mh) = ((size.0.max(1) * 2) as usize, (size.1.max(1) * 2) as usize);
    let img = if img.width > mw || img.height > mh {
        let k = (mw as f64 / img.width as f64).min(mh as f64 / img.height as f64);
        phai_image::resize(&img, ((img.width as f64 * k).round() as usize).max(1), ((img.height as f64 * k).round() as usize).max(1))
    } else {
        img
    };
    Some(phai_surface::Picture::new(img.width, img.height, img.rgba))
}

/// A ListView is a grid that cannot be changed: its rows, columns and choice are the grid's.
impl ListView {
    fn grid(self) -> Grid {
        Grid(self.0)
    }
    /// A row at the end, its cells left to right: its place. With groups, it goes in the group added last.
    pub fn items_add(self, cells: &[&str]) -> usize {
        self.add(cells, None)
    }
    /// A row at the end showing the picture in `bytes` (any kind phai-image reads; not a picture: none), as
    /// on Windows: its place.
    pub fn items_add_with_picture(self, cells: &[&str], bytes: &[u8]) -> usize {
        let size = with(self.0, |s| s.pictures).unwrap_or((96, 96));
        self.add(cells, picture_of(bytes, size))
    }
    /// Its rows' small pictures, as the `icons` property writes them (`FOLDER #d9a400, DOCUMENT`): here Phai's
    /// own icon of that meaning, in its own colours ([`crate::os::menu::icon_of`]).
    pub fn set_icons(self, icons: &str) {
        let names = icons.split(',').map(|i| i.split_whitespace().next().and_then(crate::glyph::by_name).and_then(crate::os::menu::icon_of).unwrap_or("")).collect();
        with(self.0, |s| s.icons = names);
        show(self.0);
    }
    /// Adds a row showing picture `icon` of its `icons` (ImageIndex), as on Windows: its place.
    pub fn items_add_with_icon(self, cells: &[&str], icon: usize) -> usize {
        let at = self.items_add(cells);
        self.set_item_icon(at, icon);
        at
    }
    /// The picture row `at` shows: a place in the list's `icons` (a place past them: none).
    pub fn set_item_icon(self, at: usize, icon: usize) {
        let there = with(self.0, |s| {
            if at < s.rows.len() {
                if s.row_icons.len() <= at {
                    s.row_icons.resize(at + 1, None);
                }
                s.row_icons[at] = Some(icon);
            }
            at < s.rows.len()
        });
        if there {
            show_row(self.0, at);
        }
    }
    /// Its rows shown as pictures `w` x `h` with their words under them, read across (phai-surface's icons
    /// view), as Windows' LargeIcon view: call it before the rows are added.
    pub fn set_picture_size(self, w: i32, h: i32) {
        with(self.0, |s| s.pictures = Some((w.clamp(8, 1024), h.clamp(8, 1024))));
        show(self.0);
    }
    /// A group with its heading, at the end: its number, from 0. The rows added after it go in it; a row in
    /// none (added before the first) is not shown while the list has groups, as on Windows.
    pub fn groups_add(self, heading: &str) -> usize {
        with(self.0, |s| {
            s.groups.push(heading.to_string());
            s.groups.len() - 1
        })
    }
    pub fn groups_count(self) -> usize {
        with(self.0, |s| s.groups.len())
    }
    /// Row `at` moved into group `group`.
    pub fn set_item_group(self, at: usize, group: usize) {
        let ok = with(self.0, |s| {
            if group >= s.groups.len() || at >= s.rows.len() {
                return false;
            }
            if s.row_groups.len() < s.rows.len() {
                s.row_groups.resize(s.rows.len(), None);
            }
            s.row_groups[at] = Some(group);
            true
        });
        if ok {
            show(self.0);
        }
    }
    /// Every group taken off: the rows shown as a list without groups.
    pub fn groups_clear(self) {
        with(self.0, |s| {
            s.groups.clear();
            s.shown.clear();
        });
        show(self.0);
    }
    /// A row added with its picture: the list's row is added at its end when it goes there (no groups,
    /// or in the last group: as a list is filled), else the list is made again.
    fn add(self, cells: &[&str], picture: Option<phai_surface::Picture>) -> usize {
        if !with(self.0, |s| s.arranged()) && picture.is_none() {
            self.grid().rows_add(cells);
            return self.grid().rows_count().saturating_sub(1);
        }
        let id = id_of(self.0);
        let (at, row, heading) = with(self.0, |s| {
            s.rows.push(cells.iter().map(|c| c.to_string()).collect());
            s.tags.push(0);
            let at = s.rows.len() - 1;
            s.row_pics.resize(at, None);
            s.row_pics.push(picture);
            s.row_groups.resize(at, None);
            let group = s.groups.len().checked_sub(1);
            s.row_groups.push(group);
            let mut row = list_row(s, &shown_cols(s), at, &s.rows[at]);
            row.picture = s.row_pics[at].clone();
            let Some(g) = group else { return (at, Some(row), None) };
            // the last group's: at the list's end, under its heading when it is the group's first
            let first = s.shown.last().copied().flatten().and_then(|r| s.row_groups.get(r).copied().flatten()) != Some(g);
            let heading = first.then(|| s.groups[g].clone());
            if first {
                s.shown.push(None);
            }
            s.shown.push(Some(at));
            (at, Some(row), heading)
        });
        with_live(|l| {
            let list = l.lists.entry(id).or_default();
            if let Some(h) = heading {
                list.rows.push(phai_surface::Row::heading(h));
            }
            list.rows.extend(row);
        });
        at
    }
    pub fn items_remove_at(self, at: usize) {
        with(self.0, |s| {
            if at < s.row_pics.len() {
                s.row_pics.remove(at);
            }
            if at < s.row_groups.len() {
                s.row_groups.remove(at);
            }
            if at < s.row_icons.len() {
                s.row_icons.remove(at);
            }
        });
        self.grid().rows_remove_at(at)
    }
    pub fn items_clear(self) {
        with(self.0, |s| {
            s.row_pics.clear();
            s.row_groups.clear();
            s.row_icons.clear();
            s.shown.clear();
        });
        self.grid().rows_clear()
    }
    pub fn items_count(self) -> usize {
        self.grid().rows_count()
    }
    pub fn cell(self, row: usize, col: usize) -> String {
        self.grid().cell(row, col)
    }
    pub fn set_cell(self, row: usize, col: usize, text: &str) {
        self.grid().set_cell(row, col, text)
    }
    pub fn selected_index(self) -> Option<usize> {
        self.grid().selected_row()
    }
    pub fn selected_indices(self) -> Vec<usize> {
        self.grid().selected_rows()
    }
    pub fn select(self, at: usize) {
        self.grid().select_row(at)
    }
    /// Scrolls so row `at` can be seen: the list keeps its chosen row in view as it is drawn.
    pub fn ensure_visible(self, _at: usize) {}
    pub fn begin_update(self) {}
    pub fn end_update(self) {}
    pub fn rows(self) -> Vec<Vec<String>> {
        self.grid().rows()
    }
    pub fn rows_add(self, cells: &[&str]) {
        self.grid().rows_add(cells)
    }
    pub fn rows_clear(self) {
        self.grid().rows_clear()
    }
    pub fn rows_count(self) -> usize {
        self.grid().rows_count()
    }
    /// Every row at once, in place of those it had: no pictures; with groups, each in the last group.
    pub fn fill(self, rows: &[Vec<String>]) {
        with(self.0, |s| {
            s.row_pics.clear();
            s.row_groups = vec![s.groups.len().checked_sub(1); rows.len()];
            s.row_icons.clear();
        });
        self.grid().fill(rows)
    }
    pub fn set_columns(self, columns: &[(&str, i32)]) {
        self.grid().set_columns(columns)
    }
}

