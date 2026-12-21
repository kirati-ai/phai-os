//! A grid of cells to read and change, as WinForms' DataGridView, and a rich text box, as its
//! RichTextBox. The grid is Windows' list view with a box that opens over a cell on a
//! double-click (or F2, or typing); Enter keeps what is typed, Escape leaves the cell as it was.
//! A double-click under the last row adds a row. Its parent hears [`crate::win::VALUE_CHANGED`].
//! Each column has its own properties, as DevExpress's GridColumn ([`Column`]: shown or hidden,
//! aligned, read only, edited as text, a number, a date, a check box or a drop-down, sorted by a
//! click on its heading, sized or not); the grid its own ([`set_allow_add_rows`] and the rest).
//! The rich text box is Windows' own RichEdit (Msftedit.dll).

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::UI::Controls as cc;
use windows::Win32::UI::Input::KeyboardAndMouse as km;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging as wm;

use crate::win;

const EDITOR_ID: i32 = 0x7E01;

pub use crate::gridcol::*;
use crate::gridcol::grouped;

/// A grid's own properties, and what it remembers.
struct Opts {
    cols: Vec<Column>,
    /// Hidden columns' widths, to come back to.
    widths: Vec<i32>,
    add: bool,
    delete: bool,
    edit_on: EditOn,
    enter_next: bool,
    auto_width: bool,
    /// The column the rows are sorted by, and whether up.
    sorted: Option<(usize, bool)>,
    /// The column last clicked: F2 opens it.
    focus_col: usize,
    /// Every other row's background.
    alt: Tc,
    header_back: Tc,
    header_fore: Tc,
    /// The footer under the rows, its totals.
    footer: bool,
    /// What the find box looks for (lower case); empty: nothing.
    find: String,
    find_mode: FindMode,
    /// Ctrl+C copies the headings too.
    copy_headers: bool,
    /// The find box leaves only the rows it finds (else it marks them).
    find_filters: bool,
    /// Rows the find box left out, with their tags: kept, given back when it is emptied, saved
    /// with the rest.
    hidden: Vec<(usize, Vec<String>)>,
    /// The find box: a window beside the grid, over the strip kept above its headings.
    find_box: Option<isize>,
    /// Each filtered column's values that stay (as the cells hold them) - Excel's ticks.
    filters: std::collections::BTreeMap<usize, Vec<String>>,
    /// AllowFilter: a drop-down on each heading opens its filter.
    allow_filter: bool,
    /// HeaderMenu: a right-click on a heading offers sorting, filters and exporting.
    header_menu: bool,
    /// A detail grid's: the column that holds its master row's key, and the key now - only the
    /// rows with it shown.
    master_filter: Option<(usize, String)>,
    /// Its pages, and the bar under it (none: every row shown).
    paging: Paging,
    /// Each column's total as the footer shows it, worked out once after the rows last changed;
    /// `None` until it is again ([`totals`]).
    totals: Option<Vec<String>>,
    /// The last totals worked out, shown while new ones wait for the rows to settle.
    last_totals: Vec<String>,
    /// The groups folded away (their values), and their rows while they are.
    folded_keys: Vec<String>,
    folded: Vec<Row>,
}

/// When the find box shows - DevExpress's find panel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FindMode {
    /// Ctrl+F opens it.
    #[default]
    CtrlF,
    Always,
    Off,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts { cols: vec![], widths: vec![], add: true, delete: true, edit_on: EditOn::DoubleClick, enter_next: false, auto_width: false, sorted: None, focus_col: 0, alt: Tc::default(), header_back: Tc::default(), header_fore: Tc::default(), footer: false, find: String::new(), find_mode: FindMode::CtrlF, copy_headers: true, find_filters: true, hidden: vec![], find_box: None, filters: Default::default(), allow_filter: true, header_menu: true, master_filter: None, paging: Paging::default(), totals: None, last_totals: vec![], folded_keys: vec![], folded: vec![] }
    }
}

static OPTS: std::sync::Mutex<Option<std::collections::HashMap<isize, Opts>>> = std::sync::Mutex::new(None);

fn with_opts<R>(h: HWND, f: impl FnOnce(&mut Opts) -> R) -> R {
    let mut m = OPTS.lock().unwrap_or_else(|e| e.into_inner());
    f(m.get_or_insert_with(Default::default).entry(h.0 as isize).or_default())
}

// ------------------------------------------------------------------ rows

/// A row: its tag (see [`grid_fill`]) and its cells.
type Row = (usize, Vec<String>);

/// The tag of a grouped grid's heading row - a group's name, its rows under it.
const GROUP_ROW: usize = usize::MAX;

/// Each grid's rows as it shows them, kept here, not in the Windows list: the list is virtual
/// (`LVS_OWNERDATA`) and asks for the cells it draws. A hundred thousand rows go in, are sorted
/// or found in a moment - Windows' own list takes seconds to hold them.
static ROWS: std::sync::Mutex<Option<std::collections::HashMap<isize, Vec<Row>>>> = std::sync::Mutex::new(None);

fn with_rows<R>(h: HWND, f: impl FnOnce(&mut Vec<Row>) -> R) -> Option<R> {
    let mut m = ROWS.lock().unwrap_or_else(|e| e.into_inner());
    m.as_mut().and_then(|m| m.get_mut(&(h.0 as isize))).map(f)
}

/// Whether `h` is a grid that keeps its rows here.
fn is_virtual(h: HWND) -> bool {
    ROWS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.contains_key(&(h.0 as isize)))
}

/// Whether row `row` is a group's heading.
fn is_group_row(h: HWND, row: usize) -> bool {
    with_rows(h, |r| r.get(row).is_some_and(|x| x.0 == GROUP_ROW)).unwrap_or(false)
}

/// The list told how many rows there are now, and drawn again.
fn sync_count(h: HWND) {
    let n = with_rows(h, |r| r.len()).unwrap_or(0);
    unsafe {
        wm::SendMessageW(h, 0x102F /* LVM_SETITEMCOUNT */, Some(WPARAM(n)), Some(LPARAM(0x2 /* LVSICF_NOSCROLL */)));
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
    }
}

/// Words at a pointer a message gave: none for a null one or LPSTR_TEXTCALLBACK.
fn words_at(p: windows::core::PWSTR) -> String {
    if p.is_null() || p.0 as isize == -1 {
        return String::new();
    }
    unsafe { p.to_string() }.unwrap_or_default()
}

/// `text` into a buffer a message gave, cut to fit, ended with a nul; how many letters went in.
fn words_into(text: &str, p: windows::core::PWSTR, room: i32) -> usize {
    if p.is_null() || room <= 0 {
        return 0;
    }
    let w: Vec<u16> = text.encode_utf16().take(room as usize - 1).collect();
    unsafe {
        std::ptr::copy_nonoverlapping(w.as_ptr(), p.0, w.len());
        *p.0.add(w.len()) = 0;
    }
    w.len()
}

/// A Windows list's messages for its items, answered from the grid's rows: whoever adds, reads,
/// changes or deletes rows - the grid itself, a program through `ui.grid1`, a test - goes on as
/// with any list. `None`: not one of them, Windows handles it.
fn item_message(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if !matches!(msg, cc::LVM_INSERTITEMW | cc::LVM_SETITEMW | cc::LVM_SETITEMTEXTW | cc::LVM_GETITEMTEXTW | cc::LVM_GETITEMW | cc::LVM_DELETEITEM | cc::LVM_DELETEALLITEMS) || !is_virtual(h) {
        return None;
    }
    match msg {
        cc::LVM_INSERTITEMW => {
            let it = unsafe { &*(l.0 as *const cc::LVITEMW) };
            let text = if it.mask.0 & cc::LVIF_TEXT.0 != 0 { words_at(it.pszText) } else { String::new() };
            let tag = if it.mask.0 & cc::LVIF_PARAM.0 != 0 { it.lParam.0 as usize } else { 0 };
            let at = with_rows(h, |r| {
                let at = (it.iItem.max(0) as usize).min(r.len());
                r.insert(at, (tag, vec![text]));
                at
            })
            .unwrap_or(0);
            sync_count(h);
            Some(LRESULT(at as isize))
        }
        cc::LVM_SETITEMW | cc::LVM_SETITEMTEXTW => {
            let it = unsafe { &*(l.0 as *const cc::LVITEMW) };
            let (row, mask) = if msg == cc::LVM_SETITEMTEXTW { (w.0, cc::LVIF_TEXT.0) } else { (it.iItem.max(0) as usize, it.mask.0) };
            let col = it.iSubItem.max(0) as usize;
            let text = (mask & cc::LVIF_TEXT.0 != 0).then(|| words_at(it.pszText));
            let ok = with_rows(h, |r| {
                let Some(x) = r.get_mut(row) else { return false };
                if let Some(t) = text {
                    if x.1.len() <= col {
                        x.1.resize(col + 1, String::new());
                    }
                    x.1[col] = t;
                }
                if mask & cc::LVIF_PARAM.0 != 0 && col == 0 {
                    x.0 = it.lParam.0 as usize;
                }
                true
            })
            .unwrap_or(false);
            if ok && mask & cc::LVIF_STATE.0 != 0 && msg == cc::LVM_SETITEMW {
                unsafe {
                    DefSubclassProc(h, cc::LVM_SETITEMSTATE, WPARAM(row), l);
                }
            }
            if ok {
                unsafe {
                    wm::SendMessageW(h, cc::LVM_REDRAWITEMS, Some(WPARAM(row)), Some(LPARAM(row as isize)));
                }
            }
            Some(LRESULT(ok as isize))
        }
        cc::LVM_GETITEMTEXTW => {
            let it = unsafe { &mut *(l.0 as *mut cc::LVITEMW) };
            let text = with_rows(h, |r| r.get(w.0).and_then(|x| x.1.get(it.iSubItem.max(0) as usize)).cloned()).flatten().unwrap_or_default();
            Some(LRESULT(words_into(&text, it.pszText, it.cchTextMax) as isize))
        }
        cc::LVM_GETITEMW => {
            let it = unsafe { &mut *(l.0 as *mut cc::LVITEMW) };
            let row = it.iItem.max(0) as usize;
            let Some((tag, text)) = with_rows(h, |r| r.get(row).map(|x| (x.0, x.1.get(it.iSubItem.max(0) as usize).cloned().unwrap_or_default()))).flatten() else {
                return Some(LRESULT(0));
            };
            if it.mask.0 & cc::LVIF_TEXT.0 != 0 {
                words_into(&text, it.pszText, it.cchTextMax);
            }
            if it.mask.0 & cc::LVIF_PARAM.0 != 0 {
                it.lParam = LPARAM(tag as isize);
            }
            if it.mask.0 & cc::LVIF_STATE.0 != 0 {
                it.state = cc::LIST_VIEW_ITEM_STATE_FLAGS(unsafe { DefSubclassProc(h, cc::LVM_GETITEMSTATE, WPARAM(row), LPARAM(it.stateMask.0 as isize)) }.0 as u32);
            }
            if it.mask.0 & cc::LVIF_IMAGE.0 != 0 {
                it.iImage = 0;
            }
            Some(LRESULT(1))
        }
        cc::LVM_DELETEITEM => {
            let gone = with_rows(h, |r| (w.0 < r.len()).then(|| r.remove(w.0)).is_some()).unwrap_or(false);
            if gone {
                // Windows moves the chosen rows below it up one.
                unsafe {
                    DefSubclassProc(h, msg, w, l);
                }
                sync_count(h);
            }
            Some(LRESULT(gone as isize))
        }
        _ => {
            // LVM_DELETEALLITEMS
            with_rows(h, |r| r.clear());
            with_opts(h, |o| o.folded.clear());
            unsafe {
                DefSubclassProc(h, msg, w, l);
            }
            sync_count(h);
            Some(LRESULT(1))
        }
    }
}

/// The grid's parent, asked by the virtual list for the cells it draws (`LVN_GETDISPINFOW`).
unsafe extern "system" fn grid_parent_proc(p: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    const LVN_GETDISPINFOW: u32 = (-177i32) as u32;
    const LVN_ODFINDITEMW: u32 = (-179i32) as u32;
    if msg == wm::WM_NOTIFY && l.0 != 0 {
        let hdr = unsafe { &*(l.0 as *const cc::NMHDR) };
        if (hdr.code == LVN_GETDISPINFOW || hdr.code == LVN_ODFINDITEMW) && is_virtual(hdr.hwndFrom) {
            if hdr.code == LVN_ODFINDITEMW {
                return LRESULT(-1);
            }
            let di = unsafe { &mut *(l.0 as *mut cc::NMLVDISPINFOW) };
            let (row, col) = (di.item.iItem.max(0) as usize, di.item.iSubItem.max(0) as usize);
            if di.item.mask.0 & cc::LVIF_TEXT.0 != 0 {
                let text = with_rows(hdr.hwndFrom, |r| r.get(row).and_then(|x| x.1.get(col)).cloned()).flatten().unwrap_or_default();
                words_into(&text, di.item.pszText, di.item.cchTextMax);
            }
            if di.item.mask.0 & cc::LVIF_IMAGE.0 != 0 {
                di.item.iImage = 0;
            }
            if di.item.mask.0 & cc::LVIF_INDENT.0 != 0 {
                di.item.iIndent = 0;
            }
            return LRESULT(0);
        }
    }
    unsafe { DefSubclassProc(p, msg, w, l) }
}

/// Column `i`'s properties (the defaults when none were given).
pub fn column(h: HWND, i: usize) -> Column {
    with_opts(h, |o| o.cols.get(i).cloned().unwrap_or_default())
}

/// Gives column `i` its properties: shown or hidden, aligned, sorted by now if it says so.
pub fn set_column(h: HWND, i: usize, c: Column) {
    let was = column(h, i);
    with_opts(h, |o| {
        if o.cols.len() <= i {
            o.cols.resize(i + 1, Column::default());
        }
        o.cols[i] = c.clone();
        if o.widths.len() <= i {
            o.widths.resize(i + 1, 0);
        }
        // What it totals, or how it shows it, may have changed.
        o.totals = None;
    });
    unsafe {
        // Alignment: the first column of a Windows list is always at the left.
        let fmt = match c.align {
            Align::Left => cc::LVCFMT_LEFT,
            Align::Right => cc::LVCFMT_RIGHT,
            Align::Center => cc::LVCFMT_CENTER,
        };
        let col = cc::LVCOLUMNW { mask: cc::LVCF_FMT, fmt, ..Default::default() };
        wm::SendMessageW(h, cc::LVM_SETCOLUMNW, Some(WPARAM(i)), Some(LPARAM(&col as *const _ as isize)));
        let width = wm::SendMessageW(h, cc::LVM_GETCOLUMNWIDTH, Some(WPARAM(i)), None).0 as i32;
        if !c.visible && was.visible {
            with_opts(h, |o| o.widths[i] = width);
            wm::SendMessageW(h, cc::LVM_SETCOLUMNWIDTH, Some(WPARAM(i)), Some(LPARAM(0)));
        } else if c.visible && !was.visible {
            let back = with_opts(h, |o| o.widths[i]);
            wm::SendMessageW(h, cc::LVM_SETCOLUMNWIDTH, Some(WPARAM(i)), Some(LPARAM(if back > 0 { back } else { win::px(h, 100) } as isize)));
        }
    }
    if let Some(up) = c.sort {
        sort_by(h, i, up);
    }
    if c.group != was.group {
        regroup(h);
    }
    // A total now under it, or none: the footer's room again.
    if c.summary != was.summary {
        frame_changed(h);
    }
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
    }
}

/// AllowAddRows: a double-click under the last row adds one.
pub fn set_allow_add_rows(h: HWND, on: bool) {
    with_opts(h, |o| o.add = on);
}

/// AllowDeleteRows: Delete takes the chosen row out.
pub fn set_allow_delete_rows(h: HWND, on: bool) {
    with_opts(h, |o| o.delete = on);
}

/// EditorShowMode: what opens a cell's box.
pub fn set_edit_on(h: HWND, on: EditOn) {
    with_opts(h, |o| o.edit_on = on);
}

/// EnterMoveNextColumn: Enter keeps the cell and opens the next one.
pub fn set_enter_moves_next(h: HWND, on: bool) {
    with_opts(h, |o| o.enter_next = on);
}

/// ColumnAutoWidth: the shown columns share the grid's width - no scrolling sideways.
pub fn set_auto_width(h: HWND, on: bool) {
    with_opts(h, |o| o.auto_width = on);
    if on {
        fit_columns(h);
    }
}

/// Whether any column is drawn as check boxes - the list's custom draw asks.
pub fn has_check_columns(h: HWND) -> bool {
    let m = OPTS.lock().unwrap_or_else(|e| e.into_inner());
    m.as_ref().and_then(|m| m.get(&(h.0 as isize))).is_some_and(|o| o.cols.iter().any(|c| c.editor == Editor::Check))
}

fn has_opts(h: HWND) -> bool {
    OPTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.contains_key(&(h.0 as isize)))
}

/// A colour as the form names it - written out, or a theme variable (`var(--grid-alt)`) read
/// from the theme in use each time it is drawn, so it follows light and dark.
#[derive(Clone, Debug, Default)]
struct Tc(String);

impl Tc {
    fn get(&self) -> Option<crate::theme::Color> {
        crate::theme::resolve_color(&self.0)
    }
}

fn color(s: &str) -> Tc {
    Tc(s.trim().to_string())
}

fn redraw(h: HWND) {
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::RedrawWindow(Some(h), None, None, windows::Win32::Graphics::Gdi::RDW_INVALIDATE | windows::Win32::Graphics::Gdi::RDW_FRAME);
    }
}

/// AlternateRowColor: every other row's background (`""`: none).
pub fn set_alternate_row_color(h: HWND, c: &str) {
    with_opts(h, |o| o.alt = color(c));
    redraw(h);
}

/// HeaderBackColor and HeaderForeColor: the headings' colours (`""`: Windows' own).
pub fn set_header_back_color(h: HWND, c: &str) {
    with_opts(h, |o| o.header_back = color(c));
    redraw(header_of(h));
}

pub fn set_header_fore_color(h: HWND, c: &str) {
    with_opts(h, |o| o.header_fore = color(c));
    redraw(header_of(h));
}

/// ShowFooter: a row under the rows with each column's total ([`Column::summary`]).
pub fn set_show_footer(h: HWND, on: bool) {
    with_opts(h, |o| o.footer = on);
    frame_changed(h);
}

/// RowHeight: the rows this tall, in design pixels (0: as the font makes them).
pub fn set_row_height(h: HWND, px: i32) {
    use windows::Win32::UI::Controls as cc;
    unsafe {
        let list = if px > 0 { cc::ImageList_Create(1, win::px(h, px), cc::ILC_COLOR32, 1, 0) } else { cc::HIMAGELIST::default() };
        let old = wm::SendMessageW(h, 0x1003 /* LVM_SETIMAGELIST */, Some(WPARAM(1 /* LVSIL_SMALL */)), Some(LPARAM(list.0 as isize))).0;
        if old != 0 {
            let _ = cc::ImageList_Destroy(Some(cc::HIMAGELIST(old as _)));
        }
    }
}

/// FindPanel: `ctrl_f` (Ctrl+F opens the find box), `always` or `off`.
pub fn set_find_panel(h: HWND, mode: &str) {
    let m = match mode {
        "always" => FindMode::Always,
        "off" => FindMode::Off,
        _ => FindMode::CtrlF,
    };
    with_opts(h, |o| o.find_mode = m);
    if m == FindMode::Always {
        open_find(h, false);
    }
}

/// CopyColumnHeaders: Ctrl+C copies the headings with the rows.
pub fn set_copy_headers(h: HWND, on: bool) {
    with_opts(h, |o| o.copy_headers = on);
}

fn header_of(h: HWND) -> HWND {
    HWND(unsafe { wm::SendMessageW(h, cc::LVM_GETHEADER, None, None).0 } as *mut _)
}

fn frame_changed(h: HWND) {
    unsafe {
        let _ = wm::SetWindowPos(h, None, 0, 0, 0, 0, wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOZORDER | wm::SWP_NOACTIVATE | wm::SWP_FRAMECHANGED);
    }
}

/// A cell's colours: the grid's, every other row's, the rules' (the row's first, then the
/// cell's own), what the find box found, the chosen row's.
fn cell_colors(h: HWND, row: usize, col: usize, selected: bool) -> (crate::theme::Color, crate::theme::Color) {
    let (mut bg, mut fg) = win::list_colors(h);
    let (alt, cols, find) = with_opts(h, |o| (o.alt.get(), if o.cols.iter().any(|c| !c.rules.is_empty()) { o.cols.clone() } else { Vec::new() }, o.find.clone()));
    if row % 2 == 1 {
        if let Some(a) = alt {
            bg = a;
        }
    }
    let apply = |r: &Rule, bg: &mut crate::theme::Color, fg: &mut crate::theme::Color| {
        if let Some(c) = color(&r.back).get() {
            *bg = c;
        }
        if let Some(c) = color(&r.fore).get() {
            *fg = c;
        }
    };
    for (i, c) in cols.iter().enumerate() {
        let rules: Vec<&Rule> = c.rules.iter().filter(|r| r.row).collect();
        if !rules.is_empty() {
            let v = cell(h, row, i);
            for r in rules.into_iter().filter(|r| r.matches(&v)) {
                apply(r, &mut bg, &mut fg);
            }
        }
    }
    if let Some(c) = cols.get(col) {
        let v = cell(h, row, col);
        for r in c.rules.iter().filter(|r| !r.row && r.matches(&v)) {
            apply(r, &mut bg, &mut fg);
        }
    }
    if !find.is_empty() && cell(h, row, col).to_lowercase().contains(&find) {
        bg = crate::theme::Color::rgb(255, 236, 153);
        fg = crate::theme::Color::rgb(27, 27, 27);
    } else if selected {
        (bg, fg) = win::list_selection_colors(h);
    }
    (bg, fg)
}

/// `NM_CUSTOMDRAW` for a grid with properties of its own: each cell painted here - its colours,
/// its value as its format shows it, a check box. `None` for any other list.
pub fn custom_draw(l: LPARAM) -> Option<LRESULT> {
    use windows::Win32::Graphics::Gdi;
    let cd = unsafe { &mut *(l.0 as *mut cc::NMLVCUSTOMDRAW) };
    let h = cd.nmcd.hdr.hwndFrom;
    if !has_opts(h) {
        return None;
    }
    let stage = cd.nmcd.dwDrawStage.0;
    if stage == cc::CDDS_PREPAINT.0 {
        return Some(LRESULT(cc::CDRF_NOTIFYITEMDRAW as isize));
    }
    if stage == cc::CDDS_ITEMPREPAINT.0 {
        if is_group_row(h, cd.nmcd.dwItemSpec) {
            draw_group_row(h, cd.nmcd.hdc, cd.nmcd.dwItemSpec);
            return Some(LRESULT(cc::CDRF_SKIPDEFAULT as isize));
        }
        return Some(LRESULT(cc::CDRF_NOTIFYSUBITEMDRAW as isize));
    }
    if stage != cc::CDDS_ITEMPREPAINT.0 | cc::CDDS_SUBITEM.0 {
        return Some(LRESULT(cc::CDRF_DODEFAULT as isize));
    }
    let (row, col) = (cd.nmcd.dwItemSpec, cd.iSubItem.max(0) as usize);
    let selected = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMSTATE, Some(WPARAM(row)), Some(LPARAM(cc::LVIS_SELECTED.0 as isize))).0 } as u32 & cc::LVIS_SELECTED.0 != 0;
    let (bg, fg) = cell_colors(h, row, col, selected);
    let dc = cd.nmcd.hdc;
    if draw_check_cell(h, dc, row, col, bg, fg) {
        return Some(LRESULT(cc::CDRF_SKIPDEFAULT as isize));
    }
    let mut r = RECT { top: col as i32, left: 0, ..Default::default() };
    unsafe {
        wm::SendMessageW(h, cc::LVM_GETSUBITEMRECT, Some(WPARAM(row)), Some(LPARAM(&mut r as *mut _ as isize)));
    }
    if col == 0 {
        let w0 = unsafe { wm::SendMessageW(h, cc::LVM_GETCOLUMNWIDTH, Some(WPARAM(0)), None).0 } as i32;
        r.right = r.left + w0;
    }
    if r.right <= r.left {
        return Some(LRESULT(cc::CDRF_SKIPDEFAULT as isize));
    }
    // Inside the grid lines.
    win::fill(dc, &RECT { right: r.right - 1, bottom: r.bottom - 1, ..r }, bg);
    let c = column(h, col);
    let text = format_value(&c.format, &cell(h, row, col));
    let pad = win::px(h, 6);
    let mut tr = RECT { left: r.left + pad, right: r.right - pad, ..r };
    let align = match c.align {
        Align::Left => Gdi::DT_LEFT,
        Align::Center => Gdi::DT_CENTER,
        Align::Right => Gdi::DT_RIGHT,
    };
    unsafe {
        let font = Gdi::HGDIOBJ(wm::SendMessageW(h, wm::WM_GETFONT, None, None).0 as *mut _);
        let old = Gdi::SelectObject(dc, font);
        Gdi::SetBkMode(dc, Gdi::TRANSPARENT);
        Gdi::SetTextColor(dc, windows::Win32::Foundation::COLORREF(fg.colorref()));
        let mut w = win::wide(&text);
        w.pop();
        crate::win::draw_text_w(dc, &mut w, &mut tr, align | Gdi::DT_VCENTER | Gdi::DT_SINGLELINE | Gdi::DT_END_ELLIPSIS | Gdi::DT_NOPREFIX);
        Gdi::SelectObject(dc, old);
    }
    Some(LRESULT(cc::CDRF_SKIPDEFAULT as isize))
}

/// The footer's height: a row when it is shown, else none.
fn footer_height(h: HWND) -> i32 {
    if with_opts(h, |o| o.footer || o.cols.iter().any(|c| c.summary != Summary::None)) { win::px(h, 26) } else { 0 }
}

/// A column's total as its footer says it.
fn summary_text(h: HWND, col: usize, c: &Column) -> String {
    totals(h).get(col).cloned().unwrap_or_else(|| summary_of(h, col, c))
}

/// Every column's total, worked out now when the rows changed since the last time.
fn totals(h: HWND) -> Vec<String> {
    if let Some(t) = with_opts(h, |o| o.totals.clone()) {
        return t;
    }
    let t: Vec<String> = (0..columns(h)).map(|i| summary_of(h, i, &column(h, i))).collect();
    with_opts(h, |o| {
        o.totals = Some(t.clone());
        o.last_totals = t.clone();
    });
    t
}

/// The totals to be worked out again: the rows, or what a column totals, changed.
fn totals_changed(h: HWND) {
    with_opts(h, |o| o.totals = None);
}

/// Totals worked out on the spot up to this many rows; past it, once the rows stop changing
/// (a program adding rows one by one, or a sort, does not add them all up at every step).
const TOTALS_AT_ONCE: usize = 2000;
const TOTALS_TIMER: usize = 0x7E07;

/// The totals the footer shows now: up to date when they are cheap, else the last ones, with
/// new ones on their way.
fn footer_totals(h: HWND) -> Vec<String> {
    if let Some(t) = with_opts(h, |o| o.totals.clone()) {
        return t;
    }
    if row_count(h) <= TOTALS_AT_ONCE {
        return totals(h);
    }
    unsafe {
        let _ = wm::SetTimer(Some(h), TOTALS_TIMER, 50, None);
    }
    with_opts(h, |o| o.last_totals.clone())
}

fn row_count(h: HWND) -> usize {
    unsafe { wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0.max(0) as usize }
}

/// A column's total, its cells read and added up.
fn summary_of(h: HWND, col: usize, c: &Column) -> String {
    if c.summary == Summary::None {
        return String::new();
    }
    let values: Vec<String> = match with_rows(h, |r| r.iter().filter(|x| x.0 != GROUP_ROW).filter_map(|x| x.1.get(col)).filter(|v| !v.trim().is_empty()).cloned().collect::<Vec<String>>()) {
        Some(v) => v,
        None => {
            let mut buf = vec![0u16; 1024];
            (0..row_count(h)).map(|r| cell_into(h, r, col, &mut buf)).filter(|v| !v.trim().is_empty()).collect()
        }
    };
    let nums: Vec<f64> = values.iter().filter_map(|v| v.trim().replace(',', "").parse::<f64>().ok()).collect();
    let show = |n: f64| {
        if !c.format.is_empty() {
            format_value(&c.format, &n.to_string())
        } else if nums.iter().all(|x| x.fract() == 0.0) && n.fract() == 0.0 {
            grouped(n, 0)
        } else {
            grouped(n, 2)
        }
    };
    let (label, value) = match c.summary {
        Summary::None => return String::new(),
        Summary::Count => (crate::text::t("Count"), grouped(values.len() as f64, 0)),
        Summary::Sum => (crate::text::t("Sum"), show(nums.iter().sum())),
        Summary::Average => (crate::text::t("Average"), if nums.is_empty() { String::new() } else { grouped(nums.iter().sum::<f64>() / nums.len() as f64, 2) }),
        Summary::Min => (crate::text::t("Min"), nums.iter().copied().fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.min(x)))).map(show).unwrap_or_default()),
        Summary::Max => (crate::text::t("Max"), nums.iter().copied().fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x)))).map(show).unwrap_or_default()),
    };
    format!("{label} = {value}")
}

/// The footer painted in the edge below the rows: each column's total under it.
fn paint_footer(h: HWND) {
    use windows::Win32::Graphics::Gdi;
    let fh = footer_height(h);
    if fh == 0 {
        return;
    }
    unsafe {
        let mut wr = RECT::default();
        let _ = wm::GetWindowRect(h, &mut wr);
        let mut cr = RECT::default();
        let _ = wm::GetClientRect(h, &mut cr);
        let mut o = [windows::Win32::Foundation::POINT { x: 0, y: 0 }];
        Gdi::MapWindowPoints(Some(h), None, &mut o);
        let (ox, oy) = (o[0].x - wr.left, o[0].y - wr.top);
        let dc = Gdi::GetWindowDC(Some(h));
        let top = oy + cr.bottom;
        let back = with_opts(h, |o| o.header_back.get()).unwrap_or_else(|| default_header_back(h));
        let fore = with_opts(h, |o| o.header_fore.get()).unwrap_or_else(|| win::list_colors(h).1);
        win::fill(dc, &RECT { left: ox, top, right: ox + cr.right, bottom: top + fh }, back);
        win::fill(dc, &RECT { left: ox, top, right: ox + cr.right, bottom: top + 1 }, win::list_border_color(h));
        let font = Gdi::HGDIOBJ(wm::SendMessageW(h, wm::WM_GETFONT, None, None).0 as *mut _);
        let old = Gdi::SelectObject(dc, font);
        Gdi::SetBkMode(dc, Gdi::TRANSPARENT);
        Gdi::SetTextColor(dc, windows::Win32::Foundation::COLORREF(fore.colorref()));
        let header = header_of(h);
        let totals = footer_totals(h);
        let rgn = Gdi::CreateRectRgn(ox, top, ox + cr.right, top + fh);
        let _ = Gdi::SelectClipRgn(dc, Some(rgn));
        for i in 0..columns(h) {
            let c = column(h, i);
            if c.summary == Summary::None || !c.visible {
                continue;
            }
            let mut ir = RECT::default();
            wm::SendMessageW(header, cc::HDM_GETITEMRECT, Some(WPARAM(i)), Some(LPARAM(&mut ir as *mut _ as isize)));
            let mut p = [windows::Win32::Foundation::POINT { x: ir.left, y: 0 }, windows::Win32::Foundation::POINT { x: ir.right, y: 0 }];
            Gdi::MapWindowPoints(Some(header), Some(h), &mut p);
            let pad = win::px(h, 6);
            let mut tr = RECT { left: ox + p[0].x + pad, right: ox + p[1].x - pad, top: top + 1, bottom: top + fh };
            let mut w = win::wide(totals.get(i).map(String::as_str).unwrap_or(""));
            w.pop();
            let align = match c.align {
                Align::Left => Gdi::DT_LEFT,
                Align::Center => Gdi::DT_CENTER,
                Align::Right => Gdi::DT_RIGHT,
            };
            crate::win::draw_text_w(dc, &mut w, &mut tr, align | Gdi::DT_VCENTER | Gdi::DT_SINGLELINE | Gdi::DT_END_ELLIPSIS | Gdi::DT_NOPREFIX);
        }
        let _ = Gdi::SelectClipRgn(dc, None);
        let _ = Gdi::DeleteObject(rgn.into());
        Gdi::SelectObject(dc, old);
        Gdi::ReleaseDC(Some(h), dc);
    }
}

/// A colour a person reads as dark: light text goes on it.
fn is_dark(c: crate::theme::Color) -> bool {
    (c.r as u32 * 299 + c.g as u32 * 587 + c.b as u32 * 114) / 1000 < 128
}

/// The headings' and the totals' background when the grid is given none: Windows' light grey
/// on a light list; on a dark one the list's own colour a little lighter, so they are not a
/// bright band.
fn default_header_back(h: HWND) -> crate::theme::Color {
    let (back, fore) = win::list_colors(h);
    if is_dark(back) {
        back.mix(fore, 0.1)
    } else {
        crate::theme::Color::rgb(243, 243, 243)
    }
}

/// The strip above the headings the find box sits on, in the headings' colour.
fn paint_find_strip(h: HWND) {
    let fs = find_strip(h);
    if fs == 0 {
        return;
    }
    unsafe {
        let mut wr = RECT::default();
        let _ = wm::GetWindowRect(h, &mut wr);
        let mut cr = RECT::default();
        let _ = wm::GetClientRect(h, &mut cr);
        let mut o = [windows::Win32::Foundation::POINT { x: 0, y: 0 }];
        windows::Win32::Graphics::Gdi::MapWindowPoints(Some(h), None, &mut o);
        let (ox, oy) = (o[0].x - wr.left, o[0].y - wr.top);
        let dc = windows::Win32::Graphics::Gdi::GetWindowDC(Some(h));
        let back = with_opts(h, |o| o.header_back.get()).unwrap_or_else(|| default_header_back(h));
        win::fill(dc, &RECT { left: ox, top: oy - fs, right: ox + cr.right, bottom: oy }, back);
        win::fill(dc, &RECT { left: ox, top: oy - 1, right: ox + cr.right, bottom: oy }, win::list_border_color(h));
        windows::Win32::Graphics::Gdi::ReleaseDC(Some(h), dc);
    }
}

/// The headings in the grid's own colours, the sort arrow drawn too. `None`: Windows draws them.
fn header_custom_draw(h: HWND, l: LPARAM) -> Option<LRESULT> {
    use windows::Win32::Graphics::Gdi;
    let (back, fore, sorted, filtered) = with_opts(h, |o| (o.header_back.get(), o.header_fore.get(), o.sorted, o.filters.keys().copied().collect::<Vec<_>>()));
    let cd = unsafe { &mut *(l.0 as *mut cc::NMCUSTOMDRAW) };
    // A filtered column's heading shows the filter's mark.
    let mark = |dc: Gdi::HDC, r: RECT, colour: crate::theme::Color| {
        let size = win::px(h, 12);
        let drop = if filters_allowed(h) { unsafe { wm::GetSystemMetrics(wm::SM_CXVSCROLL) } } else { 0 };
        if let Some(icon) = crate::icon::glyph_icon(0xE71C, size, colour) {
            unsafe {
                let _ = wm::DrawIconEx(dc, r.right - drop - size - win::px(h, 4), r.top + (r.bottom - r.top - size) / 2, icon, size, size, 0, None, wm::DI_NORMAL);
                let _ = wm::DestroyIcon(icon);
            }
        }
    };
    // On a dark list the headings are drawn here: Windows' own stay light.
    if back.is_none() && fore.is_none() && !is_dark(win::list_colors(h).0) {
        if filtered.is_empty() {
            return None;
        }
        // Windows draws them; the mark after.
        if cd.dwDrawStage == cc::CDDS_PREPAINT {
            return Some(LRESULT(cc::CDRF_NOTIFYITEMDRAW as isize));
        }
        if cd.dwDrawStage == cc::CDDS_ITEMPREPAINT {
            return Some(LRESULT(if filtered.contains(&cd.dwItemSpec) { cc::CDRF_NOTIFYPOSTPAINT } else { cc::CDRF_DODEFAULT } as isize));
        }
        if cd.dwDrawStage == cc::CDDS_ITEMPOSTPAINT {
            mark(cd.hdc, cd.rc, crate::theme::Color::rgb(0, 95, 184));
        }
        return Some(LRESULT(cc::CDRF_DODEFAULT as isize));
    }
    let back = back.unwrap_or_else(|| if is_dark(win::list_colors(h).0) { default_header_back(h) } else { win::list_colors(h).0 });
    let fore = fore.unwrap_or_else(|| win::list_colors(h).1);
    if cd.dwDrawStage == cc::CDDS_PREPAINT {
        win::fill(cd.hdc, &cd.rc, back);
        return Some(LRESULT((cc::CDRF_NOTIFYITEMDRAW | cc::CDRF_NOTIFYPOSTPAINT) as isize));
    }
    // Past the last heading Windows draws a raised box of its own: covered in the headings' colour.
    if cd.dwDrawStage == cc::CDDS_POSTPAINT {
        let header = cd.hdr.hwndFrom;
        let n = unsafe { wm::SendMessageW(header, cc::HDM_GETITEMCOUNT, None, None) }.0 as usize;
        let mut right = 0;
        for i in 0..n {
            let mut ir = RECT::default();
            unsafe {
                wm::SendMessageW(header, cc::HDM_GETITEMRECT, Some(WPARAM(i)), Some(LPARAM(&mut ir as *mut _ as isize)));
            }
            right = right.max(ir.right);
        }
        if right < cd.rc.right {
            win::fill(cd.hdc, &RECT { left: right, ..cd.rc }, back);
        }
        return Some(LRESULT(cc::CDRF_DODEFAULT as isize));
    }
    if cd.dwDrawStage != cc::CDDS_ITEMPREPAINT {
        return Some(LRESULT(cc::CDRF_DODEFAULT as isize));
    }
    let i = cd.dwItemSpec;
    let r = cd.rc;
    win::fill(cd.hdc, &r, back);
    // The line between headings.
    win::fill(cd.hdc, &RECT { left: r.right - 1, ..r }, win::list_border_color(h));
    let mut buf = [0u16; 260];
    let mut it = cc::HDITEMW { mask: cc::HDI_TEXT, pszText: windows::core::PWSTR(buf.as_mut_ptr()), cchTextMax: 260, ..Default::default() };
    unsafe {
        wm::SendMessageW(cd.hdr.hwndFrom, cc::HDM_GETITEMW, Some(WPARAM(i)), Some(LPARAM(&mut it as *mut _ as isize)));
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(0);
    let mut text: Vec<u16> = buf[..n].to_vec();
    let pad = win::px(h, 6);
    let arrow = win::px(h, 12);
    let drop = if filters_allowed(h) { unsafe { wm::GetSystemMetrics(wm::SM_CXVSCROLL) } } else { 0 };
    let marked = filtered.contains(&i);
    let mut tr = RECT { left: r.left + pad, right: r.right - pad - drop - if sorted.is_some_and(|(c, _)| c == i) { arrow } else { 0 } - if marked { arrow + pad } else { 0 }, ..r };
    let align = match column(h, i).align {
        Align::Left => Gdi::DT_LEFT,
        Align::Center => Gdi::DT_CENTER,
        Align::Right => Gdi::DT_RIGHT,
    };
    unsafe {
        Gdi::SetBkMode(cd.hdc, Gdi::TRANSPARENT);
        Gdi::SetTextColor(cd.hdc, windows::Win32::Foundation::COLORREF(fore.colorref()));
        crate::win::draw_text_w(cd.hdc, &mut text, &mut tr, align | Gdi::DT_VCENTER | Gdi::DT_SINGLELINE | Gdi::DT_END_ELLIPSIS | Gdi::DT_NOPREFIX);
    }
    if let Some((c, up)) = sorted.filter(|(c, _)| *c == i) {
        let _ = c;
        let size = win::px(h, 10);
        if let Some(icon) = crate::icon::glyph_icon(if up { 0xE70E } else { 0xE70D }, size, fore) {
            unsafe {
                let _ = wm::DrawIconEx(cd.hdc, r.right - pad - drop - size, r.top + (r.bottom - r.top - size) / 2, icon, size, size, 0, None, wm::DI_NORMAL);
                let _ = wm::DestroyIcon(icon);
            }
        }
    }
    if marked {
        let left = if sorted.is_some_and(|(c, _)| c == i) { arrow + pad } else { 0 };
        mark(cd.hdc, RECT { right: r.right - left, ..r }, fore);
    }
    // The filter's drop-down, Windows' own being skipped with the rest.
    if drop > 0 {
        let size = win::px(h, 8);
        if let Some(icon) = crate::icon::glyph_icon(0xE70D, size, fore) {
            unsafe {
                let _ = wm::DrawIconEx(cd.hdc, r.right - drop + (drop - size) / 2, r.top + (r.bottom - r.top - size) / 2, icon, size, size, 0, None, wm::DI_NORMAL);
                let _ = wm::DestroyIcon(icon);
            }
        }
    }
    Some(LRESULT(cc::CDRF_SKIPDEFAULT as isize))
}

const FIND_ID: i32 = 0x7E02;

fn find_box(h: HWND) -> Option<HWND> {
    with_opts(h, |o| o.find_box).map(|e| HWND(e as *mut _)).filter(|e| unsafe { wm::IsWindow(Some(*e)) }.as_bool())
}

/// The strip above the headings the find box sits on: its height, none when it is closed.
fn find_strip(h: HWND) -> i32 {
    if find_box(h).is_some() { win::px(h, 34) } else { 0 }
}

/// The find box, as DevExpress's find panel: in a strip above the headings, what is typed found
/// in the cells - the other rows set aside (or the cells marked) - Enter goes to the next row
/// that has it, Escape closes it.
fn open_find(h: HWND, focus: bool) {
    if with_opts(h, |o| o.find_mode) == FindMode::Off {
        return;
    }
    let e = match find_box(h) {
        Some(e) => e,
        None => {
            let Ok(parent) = (unsafe { wm::GetParent(h) }) else { return };
            let font = windows::Win32::Graphics::Gdi::HFONT(unsafe { wm::SendMessageW(h, wm::WM_GETFONT, None, None).0 } as *mut _);
            let e = win::edit(parent, "", FIND_ID, font, false);
            let cue = win::wide(crate::text::t("Find..."));
            unsafe {
                wm::SendMessageW(e, 0x1501 /* EM_SETCUEBANNER */, Some(WPARAM(1)), Some(LPARAM(cue.as_ptr() as isize)));
                let _ = SetWindowSubclass(e, Some(find_proc), 9, h.0 as usize);
            }
            with_opts(h, |o| o.find_box = Some(e.0 as isize));
            frame_changed(h);
            e
        }
    };
    place_find(h);
    if focus {
        unsafe {
            let _ = km::SetFocus(Some(e));
            wm::SendMessageW(e, 0x00B1, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }
}

fn place_find(h: HWND) {
    place_find_as(h, None)
}

/// Whether the grid is shown: as `shown` says (WM_SHOWWINDOW), else its style.
fn grid_shown(h: HWND, shown: Option<bool>) -> bool {
    shown.unwrap_or_else(|| unsafe { wm::GetWindowLongW(h, wm::GWL_STYLE) } as u32 & wm::WS_VISIBLE.0 != 0)
}

fn place_find_as(h: HWND, shown: Option<bool>) {
    let Some(e) = find_box(h) else { return };
    unsafe {
        let Ok(parent) = wm::GetParent(h) else { return };
        let mut wr = RECT::default();
        let _ = wm::GetWindowRect(h, &mut wr);
        let mut cr = RECT::default();
        let _ = wm::GetClientRect(h, &mut cr);
        let mut o = [windows::Win32::Foundation::POINT { x: 0, y: 0 }];
        windows::Win32::Graphics::Gdi::MapWindowPoints(Some(h), None, &mut o);
        // The strip's top: just above the client area (under the border).
        let mut at = [windows::Win32::Foundation::POINT { x: o[0].x, y: o[0].y - find_strip(h) }];
        windows::Win32::Graphics::Gdi::MapWindowPoints(None, Some(parent), &mut at);
        let pad = win::px(h, 5);
        let w = win::px(h, 320).min(cr.right - pad * 2).max(win::px(h, 60));
        win::move_to(e, at[0].x + pad, at[0].y + pad, w, find_strip(h) - pad * 2);
        // Its own style: the window it is in may not be shown yet.
        let visible = grid_shown(h, shown);
        let _ = wm::SetWindowPos(e, Some(wm::HWND_TOP), 0, 0, 0, 0, wm::SWP_NOMOVE | wm::SWP_NOSIZE | if visible { wm::SWP_SHOWWINDOW } else { wm::SWP_HIDEWINDOW });
    }
}

fn close_find(h: HWND) {
    if with_opts(h, |o| o.find_mode) == FindMode::Always {
        if let Some(e) = find_box(h) {
            win::set_text(e, "");
        }
    } else if let Some(e) = find_box(h) {
        with_opts(h, |o| o.find_box = None);
        unsafe {
            let _ = wm::DestroyWindow(e);
        }
        frame_changed(h);
    }
    with_opts(h, |o| o.find.clear());
    apply_filter(h);
    unsafe {
        let _ = km::SetFocus(Some(h));
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
    }
}

/// The next row from `from` (round to the top) with a cell that has what is looked for: chosen.
fn find_next(h: HWND, from: usize) {
    let find = with_opts(h, |o| o.find.clone());
    if find.is_empty() {
        return;
    }
    let rows = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0 } as usize;
    let n = columns(h);
    for k in 0..rows {
        let r = (from + k) % rows.max(1);
        if (0..n).any(|c| column(h, c).visible && cell(h, r, c).to_lowercase().contains(&find)) {
            win::list_select(h, r);
            return;
        }
    }
}

unsafe extern "system" fn find_proc(e: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, grid: usize) -> LRESULT {
    let g = HWND(grid as *mut _);
    match msg {
        wm::WM_GETDLGCODE => LRESULT(4),
        wm::WM_KEYDOWN if w.0 == 0x0D => {
            find_next(g, chosen_row(g).map(|r| r + 1).unwrap_or(0));
            LRESULT(0)
        }
        wm::WM_KEYDOWN if w.0 == 0x1B => {
            close_find(g);
            LRESULT(0)
        }
        wm::WM_CHAR if w.0 == 0x0D || w.0 == 0x1B => LRESULT(0),
        // What is typed, cut, pasted or taken out: the grid looks again once the box has it.
        wm::WM_CHAR | wm::WM_PASTE | wm::WM_CUT | wm::WM_CLEAR | wm::WM_KEYDOWN | wm::WM_SETTEXT => {
            let r = unsafe { DefSubclassProc(e, msg, w, l) };
            unsafe {
                let _ = wm::PostMessageW(Some(g), wm::WM_APP + 0x7F, WPARAM(0), LPARAM(0));
            }
            r
        }
        _ => unsafe { DefSubclassProc(e, msg, w, l) },
    }
}

/// Words put on the clipboard for the program (`app::set_clipboard_text`): owned by one of its
/// windows - the active one, else a small hidden one made for the moment, as Windows wants an
/// owner for what is put there.
pub(crate) fn put_on_clipboard(text: &str) {
    unsafe {
        let active = windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow();
        if !active.is_invalid() {
            set_clipboard(active, text);
            return;
        }
        let class = windows::core::w!("STATIC");
        if let Ok(h) = wm::CreateWindowExW(Default::default(), class, windows::core::PCWSTR::null(), Default::default(), 0, 0, 0, 0, Some(wm::HWND_MESSAGE), None, None, None) {
            set_clipboard(h, text);
            let _ = wm::DestroyWindow(h);
        }
    }
}

/// The clipboard's words, for the program (`app::clipboard_text`).
pub(crate) fn clipboard_words() -> Option<String> {
    get_clipboard(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() })
}

fn set_clipboard(h: HWND, text: &str) {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let w: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(Some(h)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2) {
            let p = GlobalLock(mem) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                let _ = GlobalUnlock(mem);
                let _ = SetClipboardData(13 /* CF_UNICODETEXT */, Some(windows::Win32::Foundation::HANDLE(mem.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

fn get_clipboard(h: HWND) -> Option<String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    unsafe {
        OpenClipboard(Some(h)).ok()?;
        let out = (|| {
            let data = GetClipboardData(13).ok()?;
            let mem = HGLOBAL(data.0);
            let p = GlobalLock(mem) as *const u16;
            if p.is_null() {
                return None;
            }
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            let _ = GlobalUnlock(mem);
            Some(s)
        })();
        let _ = CloseClipboard();
        out
    }
}

/// The chosen rows as tab-separated lines (the shown columns; the headings first when it says),
/// as a spreadsheet takes them.
pub fn copy_rows(h: HWND) -> String {
    let n = columns(h);
    let shown: Vec<usize> = (0..n).filter(|c| column(h, *c).visible).collect();
    let mut lines = Vec::new();
    if with_opts(h, |o| o.copy_headers) {
        let header = header_of(h);
        let heads: Vec<String> = shown
            .iter()
            .map(|i| {
                let mut buf = [0u16; 260];
                let mut it = cc::HDITEMW { mask: cc::HDI_TEXT, pszText: windows::core::PWSTR(buf.as_mut_ptr()), cchTextMax: 260, ..Default::default() };
                unsafe {
                    wm::SendMessageW(header, cc::HDM_GETITEMW, Some(WPARAM(*i)), Some(LPARAM(&mut it as *mut _ as isize)));
                }
                String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
            })
            .collect();
        lines.push(heads.join("\t"));
    }
    let mut r = -1isize;
    loop {
        r = unsafe { wm::SendMessageW(h, cc::LVM_GETNEXTITEM, Some(WPARAM(r as usize)), Some(LPARAM(2))).0 };
        if r < 0 {
            break;
        }
        if is_group_row(h, r as usize) {
            continue;
        }
        lines.push(shown.iter().map(|c| cell(h, r as usize, *c).replace(['\t', '\n', '\r'], " ")).collect::<Vec<_>>().join("\t"));
    }
    lines.join("\r\n")
}

/// Tab-separated lines pasted from the chosen row down: into the shown columns that may be
/// changed, rows added past the end when rows may be added. A line of the headings is passed by.
pub fn paste_rows(h: HWND, text: &str) {
    let n = columns(h);
    let shown: Vec<usize> = (0..n).filter(|c| column(h, *c).visible).collect();
    let start = chosen_row(h).unwrap_or(0);
    let mut row = start;
    let mut changed = false;
    let heads = copy_headers_line(h, &shown);
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if line.trim_end() == heads {
            continue;
        }
        let rows = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0 } as usize;
        if row >= rows {
            if !with_opts(h, |o| o.add) {
                break;
            }
            let blank: Vec<&str> = vec![""; n.max(1)];
            grid_add(h, &blank);
        }
        for (k, v) in line.split('\t').enumerate() {
            let Some(&c) = shown.get(k) else { break };
            let col = column(h, c);
            if !col.read_only {
                set_cell(h, row, c, v.trim_end_matches('\r'));
                changed = true;
            }
        }
        row += 1;
    }
    if changed {
        tell_changed(h);
    }
}

fn copy_headers_line(h: HWND, shown: &[usize]) -> String {
    let header = header_of(h);
    shown
        .iter()
        .map(|i| {
            let mut buf = [0u16; 260];
            let mut it = cc::HDITEMW { mask: cc::HDI_TEXT, pszText: windows::core::PWSTR(buf.as_mut_ptr()), cchTextMax: 260, ..Default::default() };
            unsafe {
                wm::SendMessageW(header, cc::HDM_GETITEMW, Some(WPARAM(*i)), Some(LPARAM(&mut it as *mut _ as isize)));
            }
            String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
        })
        .collect::<Vec<_>>()
        .join("\t")
}

pub use crate::gridcol::truthy;

/// The other answer, in the same way of writing it.
fn toggled(s: &str) -> String {
    let t = s.trim();
    let pairs = [("1", "0"), ("true", "false"), ("yes", "no"), ("y", "n"), ("t", "f"), ("on", "off"), ("✓", "")];
    for (yes, no) in pairs {
        let same_case = |w: &str| if t.chars().next().is_some_and(char::is_uppercase) { if t.len() > 1 && t.chars().nth(1).is_some_and(char::is_uppercase) { w.to_uppercase() } else { let mut c = w.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() } } else { w.to_string() };
        if t.eq_ignore_ascii_case(yes) {
            return same_case(no);
        }
        if !no.is_empty() && t.eq_ignore_ascii_case(no) {
            return same_case(yes);
        }
    }
    if t.is_empty() { "1".into() } else { "0".into() }
}

/// A check-box cell drawn by the list's custom draw: its background and a tick box in the middle.
/// False for any other cell.
pub fn draw_check_cell(h: HWND, dc: windows::Win32::Graphics::Gdi::HDC, row: usize, col: usize, bg: crate::theme::Color, fg: crate::theme::Color) -> bool {
    if column(h, col).editor != Editor::Check {
        return false;
    }
    let mut r = RECT { top: col as i32, left: 0 /* LVIR_BOUNDS */, ..Default::default() };
    unsafe {
        wm::SendMessageW(h, cc::LVM_GETSUBITEMRECT, Some(WPARAM(row)), Some(LPARAM(&mut r as *mut _ as isize)));
    }
    if col == 0 {
        let w0 = unsafe { wm::SendMessageW(h, cc::LVM_GETCOLUMNWIDTH, Some(WPARAM(0)), None).0 } as i32;
        r.right = r.left + w0;
    }
    // Inside the grid lines.
    let inner = RECT { right: r.right - 1, bottom: r.bottom - 1, ..r };
    win::fill(dc, &inner, bg);
    let size = win::px(h, 16).min(r.bottom - r.top);
    let glyph = if truthy(&cell(h, row, col)) { 0xE73A /* CheckboxComposite */ } else { 0xE739 /* Checkbox */ };
    if let Some(i) = crate::icon::glyph_icon(glyph, size, fg) {
        let x = r.left + ((r.right - r.left) - size) / 2;
        let y = r.top + ((r.bottom - r.top) - size) / 2;
        unsafe {
            let _ = wm::DrawIconEx(dc, x, y, i, size, size, 0, None, wm::DI_NORMAL);
            let _ = wm::DestroyIcon(i);
        }
    }
    true
}

/// The rows sorted by column `col`, up or down - numbers as numbers, words without regard to
/// case - each row keeping its tag; the heading shows the arrow.
pub fn sort_by(h: HWND, col: usize, up: bool) {
    close_editor(h, true);
    if with_opts(h, |o| o.paging.size > 0 && !o.paging.by_program) {
        // Every page sorted together, the page shown again.
        sync_page(h);
        let mut all = with_opts(h, |o| std::mem::take(&mut o.paging.all));
        sort_rows(&mut all, col, up);
        with_opts(h, |o| o.paging.all = all);
        show_page(h);
    } else {
        let mut rows = take_shown(h);
        sort_rows(&mut rows, col, up);
        unsafe {
            wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(0)), None);
        }
        grid_clear(h);
        put_rows(h, rows);
        unsafe {
            wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(0)), None);
        }
        if grouped_view(h) {
            regroup(h);
        }
        unsafe {
            wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(1)), None);
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
        }
    }
    with_opts(h, |o| o.sorted = Some((col, up)));
    // The arrow on the heading sorted by; none on the others.
    unsafe {
        let header = HWND(wm::SendMessageW(h, cc::LVM_GETHEADER, None, None).0 as *mut _);
        for i in 0..columns(h) {
            let mut it = cc::HDITEMW { mask: cc::HDI_FORMAT, ..Default::default() };
            wm::SendMessageW(header, cc::HDM_GETITEMW, Some(WPARAM(i)), Some(LPARAM(&mut it as *mut _ as isize)));
            let mut fmt = it.fmt.0 & !(cc::HDF_SORTUP.0 | cc::HDF_SORTDOWN.0);
            if i == col {
                fmt |= if up { cc::HDF_SORTUP.0 } else { cc::HDF_SORTDOWN.0 };
            }
            it.fmt = cc::HEADER_CONTROL_FORMAT_FLAGS(fmt);
            wm::SendMessageW(header, cc::HDM_SETITEMW, Some(WPARAM(i)), Some(LPARAM(&it as *const _ as isize)));
        }
    }
}

/// The shown columns made to share the grid's width, each keeping its share.
fn fit_columns(h: HWND) {
    let mut cr = RECT::default();
    unsafe {
        let _ = wm::GetClientRect(h, &mut cr);
    }
    let n = columns(h);
    let widths: Vec<i32> = (0..n).map(|i| unsafe { wm::SendMessageW(h, cc::LVM_GETCOLUMNWIDTH, Some(WPARAM(i)), None).0 as i32 }).collect();
    let total: i32 = widths.iter().sum();
    if total <= 0 || cr.right <= 0 || (total - cr.right).abs() <= 1 {
        return;
    }
    let mut used = 0;
    let last = (0..n).rev().find(|i| widths[*i] > 0);
    for (i, w) in widths.iter().enumerate() {
        if *w == 0 {
            continue;
        }
        let nw = if Some(i) == last { cr.right - used } else { (*w as i64 * cr.right as i64 / total as i64) as i32 };
        used += nw;
        unsafe {
            wm::SendMessageW(h, cc::LVM_SETCOLUMNWIDTH, Some(WPARAM(i)), Some(LPARAM(nw.max(1) as isize)));
        }
    }
}

/// The first column after `from` (or `from` itself when `this`) whose cells a box edits.
fn editable_from(h: HWND, from: usize, this: bool) -> Option<usize> {
    let n = columns(h);
    let start = if this { from } else { from + 1 };
    (start..n).find(|i| {
        let c = column(h, *i);
        c.visible && !c.read_only && c.editor != Editor::Check
    })
}

fn tell_changed(h: HWND) {
    unsafe {
        let id = wm::GetDlgCtrlID(h) as usize;
        if let Ok(p) = wm::GetParent(h) {
            wm::SendMessageW(p, wm::WM_COMMAND, Some(WPARAM(((win::VALUE_CHANGED as usize) << 16) | (id & 0xFFFF))), Some(LPARAM(h.0 as isize)));
        }
    }
}

/// A grid with these columns (heading, width in design pixels); no rows yet.
pub fn grid(parent: HWND, id: i32, f: windows::Win32::Graphics::Gdi::HFONT, columns: &[(&str, i32)]) -> HWND {
    // Virtual: its rows are kept here ([`ROWS`]), the list asks its parent for what it draws.
    let h = win::list_styled(parent, id, f, columns, 0x1000 /* LVS_OWNERDATA */);
    ROWS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(h.0 as isize, Vec::new());
    unsafe {
        let _ = SetWindowSubclass(parent, Some(grid_parent_proc), 0x7E0D, 0);
    }
    // A single border, as a DataGridView has.
    win::list_framed(h);
    const LVS_EX_GRIDLINES: isize = 0x1;
    const LVS_EX_FULLROWSELECT: isize = 0x20;
    const LVS_EX_DOUBLEBUFFER: isize = 0x10000;
    unsafe {
        wm::SendMessageW(h, cc::LVM_SETEXTENDEDLISTVIEWSTYLE, Some(WPARAM(0)), Some(LPARAM(LVS_EX_GRIDLINES | LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER)));
        let _ = SetWindowSubclass(h, Some(grid_proc), 7, 0);
    }
    filter_buttons(h);
    h
}

/// The grid's cells, row by row.
pub fn grid_rows(h: impl Into<HWND>) -> Vec<Vec<String>> {
    let h: HWND = h.into();
    if is_virtual(h) {
        let n = columns(h);
        return with_rows(h, |r| r.iter().filter(|x| x.0 != GROUP_ROW).map(|x| (0..n).map(|c| x.1.get(c).cloned().unwrap_or_default()).collect()).collect()).unwrap_or_default();
    }
    unsafe {
        let rows = wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0 as usize;
        let header = wm::SendMessageW(h, cc::LVM_GETHEADER, None, None).0;
        let cols = wm::SendMessageW(HWND(header as *mut _), cc::HDM_GETITEMCOUNT, None, None).0.max(0) as usize;
        let mut buf = vec![0u16; 1024];
        (0..rows).map(|r| (0..cols).map(|c| cell_into(h, r, c, &mut buf)).collect()).collect()
    }
}

/// Adds a row at the end (into its group, when the rows are grouped).
pub fn grid_add(h: impl Into<HWND>, cells: &[&str]) {
    let h: HWND = h.into();
    // Grouped: it stays at the end while it is filled in, and joins its group at the next sort.
    win::list_add(h, cells);
}

/// Empties the grid.
pub fn grid_clear(h: impl Into<HWND>) {
    let h: HWND = h.into();
    with_opts(h, |o| o.folded.clear());
    unsafe {
        wm::SendMessageW(h, cc::LVM_DELETEALLITEMS, None, None);
    }
}

/// Every row gone - those the find box set aside too.
pub fn grid_clear_all(h: impl Into<HWND>) {
    let h: HWND = h.into();
    with_opts(h, |o| {
        o.hidden.clear();
        o.paging.all.clear();
        o.paging.shown = 0;
        o.paging.page = 0;
    });
    grid_clear(h);
    update_bar(h);
}

/// `rows` added at the end with their tags, the list not drawn till the last: room made for
/// them all first, each row's first cell and tag in one message.
fn put_rows(h: HWND, rows: Vec<Row>) {
    let mut rows = Some(rows);
    if with_rows(h, |r| r.extend(rows.take().unwrap_or_default())).is_some() {
        totals_changed(h);
        sync_count(h);
        return;
    }
    let rows = rows.unwrap_or_default();
    let start = row_count(h);
    let mut text: Vec<u16> = Vec::with_capacity(256);
    unsafe {
        wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(0)), None);
        wm::SendMessageW(h, 0x102F /* LVM_SETITEMCOUNT */, Some(WPARAM(start + rows.len())), Some(LPARAM(0x2 /* LVSICF_NOSCROLL */)));
        for (k, (t, cells)) in rows.iter().enumerate() {
            let row = (start + k) as i32;
            if cells.is_empty() {
                let item = cc::LVITEMW { mask: cc::LVIF_PARAM, iItem: row, lParam: LPARAM(*t as isize), ..Default::default() };
                wm::SendMessageW(h, cc::LVM_INSERTITEMW, None, Some(LPARAM(&item as *const _ as isize)));
            }
            for (i, c) in cells.iter().enumerate() {
                text.clear();
                text.extend(c.encode_utf16());
                text.push(0);
                let item = if i == 0 {
                    cc::LVITEMW { mask: cc::LVIF_TEXT | cc::LVIF_PARAM, iItem: row, pszText: windows::core::PWSTR(text.as_mut_ptr()), lParam: LPARAM(*t as isize), ..Default::default() }
                } else {
                    cc::LVITEMW { mask: cc::LVIF_TEXT, iItem: row, iSubItem: i as i32, pszText: windows::core::PWSTR(text.as_mut_ptr()), ..Default::default() }
                };
                wm::SendMessageW(h, if i == 0 { cc::LVM_INSERTITEMW } else { cc::LVM_SETITEMW }, None, Some(LPARAM(&item as *const _ as isize)));
            }
        }
        wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(1)), None);
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
    }
}

/// A row's tag: a number the grid keeps with the row, whatever moves around it (rows taken out
/// above it, or added). A new row's is 0.
fn tag(h: HWND, row: usize) -> usize {
    if let Some(t) = with_rows(h, |r| r.get(row).map(|x| x.0)) {
        return t.unwrap_or(0);
    }
    let mut item = cc::LVITEMW { mask: cc::LVIF_PARAM, iItem: row as i32, ..Default::default() };
    unsafe {
        wm::SendMessageW(h, cc::LVM_GETITEMW, None, Some(LPARAM(&mut item as *mut _ as isize)));
    }
    item.lParam.0.max(0) as usize
}

fn set_tag(h: HWND, row: usize, value: usize) {
    let item = cc::LVITEMW { mask: cc::LVIF_PARAM, iItem: row as i32, lParam: LPARAM(value as isize), ..Default::default() };
    unsafe {
        wm::SendMessageW(h, cc::LVM_SETITEMW, None, Some(LPARAM(&item as *const _ as isize)));
    }
}

/// The grid emptied and filled with `rows` as a table gave them: each row tagged with its place
/// (1, 2, ...), so that after the person changes, adds and deletes rows, [`grid_tagged_rows`] still
/// says which row each one was - what a data binding needs to save.
pub fn grid_fill(h: impl Into<HWND>, rows: &[Vec<String>]) {
    let h: HWND = h.into();
    if with_opts(h, |o| o.paging.size > 0 && !o.paging.by_program) {
        let mut all: Vec<(usize, Vec<String>)> = rows.iter().cloned().enumerate().map(|(i, r)| (i + 1, r)).collect();
        if let Some((col, up)) = with_opts(h, |o| o.sorted) {
            sort_rows(&mut all, col, up);
        }
        with_opts(h, |o| {
            o.paging.all = all;
            o.paging.page = 0;
            o.paging.shown = 0;
        });
        show_page(h);
        filter_buttons(h);
        return;
    }
    grid_clear(h);
    with_opts(h, |o| o.hidden.clear());
    let mut tagged: Vec<(usize, Vec<String>)> = rows.iter().cloned().enumerate().map(|(i, r)| (i + 1, r)).collect();
    // Sorted as it was before the rows go in, not taken out and put in again after.
    if let Some((col, up)) = with_opts(h, |o| o.sorted) {
        sort_rows(&mut tagged, col, up);
    }
    put_rows(h, tagged);
    // Found as it was, grouped.
    apply_filter(h);
    regroup(h);
    filter_buttons(h);
    follow_master(h);
    update_bar(h);
}

/// The find box's filter again: rows without what it looks for set aside, those set aside that
/// have it (or all, when it is empty) back - in their first order, then sorted as the grid is.
fn apply_filter(h: HWND) {
    let (find, filters, mut columns_kept, master) = with_opts(h, |o| (o.find.clone(), o.find_filters, o.filters.clone(), o.master_filter.clone()));
    let find = if filters { find } else { String::new() };
    let hidden = with_opts(h, |o| std::mem::take(&mut o.hidden));
    if find.is_empty() && hidden.is_empty() && columns_kept.is_empty() && master.is_none() {
        return;
    }
    // A detail grid: its master row's rows, as a filter of their own over the person's.
    if let Some((c, key)) = master {
        let kept = columns_kept.entry(c).or_insert_with(|| vec![key.clone()]);
        kept.retain(|v| *v == key);
        if kept.is_empty() {
            kept.push("\u{0}none".into());
        }
    }
    close_editor(h, true);
    let mut all = take_shown(h);
    all.extend(hidden);
    // Their first order: by tag, the new ones (tag 0) after, as they were.
    let mut keyed: Vec<(usize, usize, (usize, Vec<String>))> = all.into_iter().enumerate().map(|(i, r)| (if r.0 == 0 { usize::MAX } else { r.0 }, i, r)).collect();
    keyed.sort_by_key(|(t, i, _)| (*t, *i));
    let n = columns(h);
    let shown_cols: Vec<usize> = (0..n).filter(|c| column(h, *c).visible).collect();
    let found = |r: &Vec<String>| find.is_empty() || shown_cols.iter().any(|c| r.get(*c).is_some_and(|v| v.to_lowercase().contains(&find)));
    let has = |r: &Vec<String>| found(r) && passes(&columns_kept, r);
    let (keep, out): (Vec<_>, Vec<_>) = keyed.into_iter().map(|(_, _, r)| r).partition(|(_, r)| has(r));
    unsafe {
        wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(0)), None);
    }
    grid_clear(h);
    put_rows(h, keep);
    with_opts(h, |o| o.hidden = out);
    if let Some((col, up)) = with_opts(h, |o| o.sorted) {
        sort_by(h, col, up);
    }
    regroup(h);
    redraw(h);
}

/// Whether a row's values pass every column's filter.
pub fn passes(filters: &std::collections::BTreeMap<usize, Vec<String>>, row: &[String]) -> bool {
    filters.iter().all(|(c, keep)| keep.iter().any(|k| k == row.get(*c).map(String::as_str).unwrap_or("")))
}

/// A column's filter: only the rows whose value in column `col` is one of `keep` are shown, the
/// others set aside as the find box's are (saved with the rest); `None` shows them all again -
/// Excel's ticks on a heading, DevExpress's column filter.
pub fn set_column_filter(h: HWND, col: usize, keep: Option<Vec<String>>) {
    with_opts(h, |o| match keep {
        Some(k) => {
            o.filters.insert(col, k);
        }
        None => {
            o.filters.remove(&col);
        }
    });
    apply_filter(h);
    redraw(header_of(h));
    redraw(h);
}

/// Column `col`'s filter: the values it keeps, `None` when it keeps all.
pub fn column_filter(h: HWND, col: usize) -> Option<Vec<String>> {
    with_opts(h, |o| o.filters.get(&col).cloned())
}

/// Every column's filter taken off.
pub fn clear_filters(h: HWND) {
    with_opts(h, |o| o.filters.clear());
    apply_filter(h);
    redraw(header_of(h));
    redraw(h);
}

/// AllowFilter: a drop-down on each heading opens the column's filter (on at first).
pub fn set_allow_filter(h: HWND, on: bool) {
    with_opts(h, |o| o.allow_filter = on);
    if !on {
        clear_filters(h);
    }
    filter_buttons(h);
}

/// AllowFilter, without making the grid one with properties of its own.
fn filters_allowed(h: HWND) -> bool {
    let m = OPTS.lock().unwrap_or_else(|e| e.into_inner());
    m.as_ref().and_then(|m| m.get(&(h.0 as isize))).is_none_or(|o| o.allow_filter)
}

/// The headings' drop-downs: on each shown column's while filters are allowed.
fn filter_buttons(h: HWND) {
    const HDF_SPLITBUTTON: i32 = 0x0100_0000;
    let on = filters_allowed(h);
    let header = header_of(h);
    for i in 0..columns(h) {
        let want = on && column(h, i).visible;
        let mut it = cc::HDITEMW { mask: cc::HDI_FORMAT, ..Default::default() };
        unsafe {
            wm::SendMessageW(header, cc::HDM_GETITEMW, Some(WPARAM(i)), Some(LPARAM(&mut it as *mut _ as isize)));
        }
        let fmt = if want { it.fmt.0 | HDF_SPLITBUTTON } else { it.fmt.0 & !HDF_SPLITBUTTON };
        if fmt != it.fmt.0 {
            it.fmt = cc::HEADER_CONTROL_FORMAT_FLAGS(fmt);
            unsafe {
                wm::SendMessageW(header, cc::HDM_SETITEMW, Some(WPARAM(i)), Some(LPARAM(&it as *const _ as isize)));
            }
        }
    }
}

/// The filter box of column `col`, opened from its heading's drop-down.
fn open_filter(h: HWND, col: usize) {
    close_editor(h, true);
    let header = header_of(h);
    let mut r = RECT::default();
    unsafe {
        wm::SendMessageW(header, 0x1219 /* HDM_GETITEMDROPDOWNRECT */, Some(WPARAM(col)), Some(LPARAM(&mut r as *mut _ as isize)));
        let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
        windows::Win32::Graphics::Gdi::MapWindowPoints(Some(header), None, &mut pts);
        r = RECT { left: pts[0].x, top: pts[0].y, right: pts[1].x, bottom: pts[1].y };
    }
    // The values of the rows the other columns' filters leave, as Excel offers them.
    let others: std::collections::BTreeMap<usize, Vec<String>> = with_opts(h, |o| o.filters.iter().filter(|(c, _)| **c != col).map(|(c, v)| (*c, v.clone())).collect());
    let rows = grid_tagged_rows(h);
    let values = crate::gridfilter::distinct(rows.iter().filter(|(_, r)| passes(&others, r)).map(|(_, r)| r.get(col).cloned().unwrap_or_default()));
    let format = column(h, col).format;
    let shown: Vec<(String, String)> = values.into_iter().map(|v| {
        let s = if v.trim().is_empty() { crate::text::t("(empty)").to_string() } else { format_value(&format, &v) };
        (v, s)
    }).collect();
    let chosen = column_filter(h, col);
    match crate::gridfilter::ask(h, r, shown, chosen.as_deref()) {
        Some(crate::gridfilter::Choice::Filter(keep)) => set_column_filter(h, col, keep),
        Some(crate::gridfilter::Choice::Sort(up)) => sort_by(h, col, up),
        None => {}
    }
}

/// A detail grid, its master, the master's key column, its own, and the key it shows now.
type Detail = (isize, isize, usize, usize, String);

/// Every detail grid and its master.
static DETAILS: std::sync::Mutex<Vec<Detail>> = std::sync::Mutex::new(Vec::new());

/// Master-detail, as DevExpress's and WinForms' BindingSource have it: `detail` shows only the
/// rows whose column `detail_col` holds the value of column `master_col` in `master`'s chosen row
/// (none when no row is chosen), following it as another row is chosen; a row added to `detail`
/// takes that value. The other rows are set aside, never lost - a bound detail's Save writes them
/// all.
pub fn set_master(detail: HWND, master: HWND, master_col: usize, detail_col: usize) {
    {
        let mut d = DETAILS.lock().unwrap_or_else(|e| e.into_inner());
        d.retain(|x| x.0 != detail.0 as isize);
        d.push((detail.0 as isize, master.0 as isize, master_col, detail_col, "\u{0}unset".into()));
    }
    follow_master(master);
}

/// The detail grids of `master` shown again for its chosen row, when it is another than before.
pub fn follow_master(master: HWND) {
    let mine: Vec<(isize, usize, usize, String)> = DETAILS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|x| x.1 == master.0 as isize).map(|x| (x.0, x.2, x.3, x.4.clone())).collect();
    if mine.is_empty() {
        return;
    }
    let row = chosen_row(master);
    for (detail, mc, dc, was) in mine {
        let key = row.map(|r| cell(master, r, mc)).unwrap_or_else(|| "\u{0}none".into());
        if key == was {
            continue;
        }
        for x in DETAILS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().filter(|x| x.0 == detail && x.1 == master.0 as isize) {
            x.4 = key.clone();
        }
        let d = HWND(detail as *mut _);
        if !unsafe { wm::IsWindow(Some(d)) }.as_bool() {
            continue;
        }
        with_opts(d, |o| o.master_filter = Some((dc, key)));
        apply_filter(d);
        // A detail's own details follow it too.
        follow_master(d);
    }
}

/// A detail grid's master key, for a row added to it.
fn master_key(h: HWND) -> Option<(usize, String)> {
    with_opts(h, |o| o.master_filter.clone()).filter(|(_, k)| !k.starts_with('\u{0}'))
}

/// HeaderMenu: a right-click on a heading offers sorting, filters, grouping and exporting.
pub fn set_header_menu(h: HWND, on: bool) {
    with_opts(h, |o| o.header_menu = on);
}

/// The menu of a right-click on a heading - DevExpress's column header menu: sort by the column,
/// its filter, every filter off, group by it, the rows to Excel, to a PDF, or previewed.
fn heading_menu(h: HWND, header: HWND) {
    const SORT_UP: u32 = 1;
    const SORT_DOWN: u32 = 2;
    const FILTER: u32 = 3;
    const CLEAR: u32 = 4;
    const CLEAR_ALL: u32 = 5;
    const GROUP: u32 = 6;
    const XLSX: u32 = 7;
    const PDF: u32 = 8;
    const PREVIEW: u32 = 9;
    const CSV: u32 = 10;
    let mut pt = POINT::default();
    unsafe {
        let _ = wm::GetCursorPos(&mut pt);
        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(header, &mut pt);
    }
    let mut hit = cc::HDHITTESTINFO { pt, ..Default::default() };
    let col = unsafe { wm::SendMessageW(header, cc::HDM_HITTEST, None, Some(LPARAM(&mut hit as *mut _ as isize))).0 };
    let col = (col >= 0).then_some(col as usize).filter(|c| column(h, *c).visible);
    let t = crate::text::t;
    let mut items: Vec<(u32, &str)> = Vec::new();
    if let Some(c) = col {
        let cl = column(h, c);
        if cl.allow_sort {
            items.extend([(SORT_UP, t("Sort A to Z")), (SORT_DOWN, t("Sort Z to A")), (0, "")]);
        }
        if filters_allowed(h) {
            items.push((FILTER, t("Filter...")));
            if column_filter(h, c).is_some() {
                items.push((CLEAR, t("Clear filter")));
            }
        }
        items.push((GROUP, if cl.group { t("Ungroup") } else { t("Group by this column") }));
    }
    if with_opts(h, |o| !o.filters.is_empty()) {
        items.push((CLEAR_ALL, t("Clear all filters")));
    }
    if !items.is_empty() {
        items.push((0, ""));
    }
    items.extend([(XLSX, t("Export to Excel...")), (PDF, t("Export to PDF...")), (CSV, t("Export to CSV...")), (PREVIEW, t("Print preview..."))]);
    let chosen = win::popup(h, &items);
    let title = {
        let root = unsafe { wm::GetAncestor(h, wm::GA_ROOT) };
        let t = win::text_of(root);
        if t.is_empty() { "Report".to_string() } else { t }
    };
    let save = |filter: &str, ext: &str| crate::components::file_dialog(h, true, "", filter, "", ext, &title, false).into_iter().next();
    match (chosen, col) {
        (SORT_UP, Some(c)) => sort_by(h, c, true),
        (SORT_DOWN, Some(c)) => sort_by(h, c, false),
        (FILTER, Some(c)) => open_filter(h, c),
        (CLEAR, Some(c)) => set_column_filter(h, c, None),
        (CLEAR_ALL, _) => clear_filters(h),
        (GROUP, Some(c)) => {
            let n = columns(h);
            let on = !column(h, c).group;
            for i in 0..n {
                let mut k = column(h, i);
                let want = on && i == c;
                if k.group != want {
                    k.group = want;
                    set_column(h, i, k);
                }
            }
        }
        (XLSX, _) => {
            if let Some(p) = save(t("Excel workbook|*.xlsx"), "xlsx") {
                if let Err(e) = export_xlsx(h, &p) {
                    win::message(Some(h), &e.to_string(), &title, wm::MB_ICONWARNING);
                }
            }
        }
        (CSV, _) => {
            if let Some(p) = save(t("CSV file|*.csv"), "csv") {
                if let Err(e) = export_csv(h, &p) {
                    win::message(Some(h), &e.to_string(), &title, wm::MB_ICONWARNING);
                }
            }
        }
        (PDF, _) => {
            if let Some(p) = save(t("PDF document|*.pdf"), "pdf") {
                export_pdf(h, &p, &title);
            }
        }
        (PREVIEW, _) => print_preview(h, &title),
        _ => {}
    }
}

/// The rows grouped by the grouping column's values - Windows' list groups, a heading
/// "Status: Paid (3)" over each, folded with a click - or not grouped when no column groups.
pub fn regroup(h: HWND) {
    let n = columns(h);
    let g = (0..n).find(|c| column(h, *c).group);
    let had = with_rows(h, |r| r.iter().any(|x| x.0 == GROUP_ROW)).unwrap_or(false) || with_opts(h, |o| !o.folded.is_empty());
    if g.is_none() && !had {
        return;
    }
    // The rows as they are (the folded ones back), the headings taken out.
    let mut rows = take_shown(h);
    let Some(g) = g else {
        with_rows(h, |r| *r = rows);
        sync_count(h);
        return;
    };
    // Each group's rows together, in their order, the groups by name.
    // (Values that differ only in capitals kept apart, each its own group, as before.)
    rows.sort_by_cached_key(|(_, r)| r.get(g).map(|v| (v.to_lowercase(), v.clone())).unwrap_or_default());
    // The column's heading, for the groups' headings.
    let caption = {
        let mut buf = [0u16; 260];
        let mut it = cc::HDITEMW { mask: cc::HDI_TEXT, pszText: windows::core::PWSTR(buf.as_mut_ptr()), cchTextMax: 260, ..Default::default() };
        unsafe {
            wm::SendMessageW(header_of(h), cc::HDM_GETITEMW, Some(WPARAM(g)), Some(LPARAM(&mut it as *mut _ as isize)));
        }
        String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
    };
    let format = column(h, g).format;
    let folded_keys = with_opts(h, |o| o.folded_keys.clone());
    let mut out: Vec<Row> = Vec::with_capacity(rows.len() + 16);
    let mut folded: Vec<Row> = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let v = rows[i].1.get(g).cloned().unwrap_or_default();
        let end = (i..rows.len()).find(|j| rows[*j].1.get(g).map(String::as_str).unwrap_or("") != v).unwrap_or(rows.len());
        let shown = if v.trim().is_empty() { crate::text::t("(empty)").to_string() } else { format_value(&format, &v) };
        // The heading: its words, and the group's value (what folds it).
        out.push((GROUP_ROW, vec![format!("{caption}: {shown} ({})", end - i), v.clone()]));
        if folded_keys.contains(&v) {
            folded.extend(rows[i..end].iter().cloned());
        } else {
            out.extend(rows[i..end].iter().cloned());
        }
        i = end;
    }
    with_rows(h, |r| *r = out);
    with_opts(h, |o| o.folded = folded);
    sync_count(h);
}

/// The group whose heading is row `row` folded away, or opened again; the heading stays chosen.
fn toggle_group(h: HWND, row: usize) {
    let key = cell(h, row, 1);
    with_opts(h, |o| match o.folded_keys.iter().position(|k| *k == key) {
        Some(i) => {
            o.folded_keys.remove(i);
        }
        None => o.folded_keys.push(key.clone()),
    });
    regroup(h);
    if let Some(at) = with_rows(h, |r| r.iter().position(|x| x.0 == GROUP_ROW && x.1.get(1) == Some(&key))).flatten() {
        win::list_select(h, at);
    }
}

/// A group's heading across the whole row: an arrow (down when open), its words, a line under.
fn draw_group_row(h: HWND, dc: windows::Win32::Graphics::Gdi::HDC, row: usize) {
    use windows::Win32::Graphics::Gdi;
    let mut r = RECT { left: 0 /* LVIR_BOUNDS */, ..Default::default() };
    let mut client = RECT::default();
    unsafe {
        wm::SendMessageW(h, cc::LVM_GETITEMRECT, Some(WPARAM(row)), Some(LPARAM(&mut r as *mut _ as isize)));
        let _ = wm::GetClientRect(h, &mut client);
    }
    r.left = client.left;
    r.right = client.right;
    let selected = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMSTATE, Some(WPARAM(row)), Some(LPARAM(cc::LVIS_SELECTED.0 as isize))).0 } as u32 & cc::LVIS_SELECTED.0 != 0;
    let (back, fore) = if selected { win::list_selection_colors(h) } else { (default_header_back(h), win::list_colors(h).1) };
    win::fill(dc, &r, back);
    win::fill(dc, &RECT { top: r.bottom - 1, ..r }, win::list_border_color(h));
    let key = cell(h, row, 1);
    let open = !with_opts(h, |o| o.folded_keys.contains(&key));
    let pad = win::px(h, 6);
    let size = win::px(h, 10);
    if let Some(icon) = crate::icon::glyph_icon(if open { 0xE70D } else { 0xE76C }, size, fore) {
        unsafe {
            let _ = wm::DrawIconEx(dc, r.left + pad, r.top + (r.bottom - r.top - size) / 2, icon, size, size, 0, None, wm::DI_NORMAL);
            let _ = wm::DestroyIcon(icon);
        }
    }
    let mut tr = RECT { left: r.left + pad * 2 + size, right: r.right - pad, ..r };
    unsafe {
        let font = Gdi::HGDIOBJ(wm::SendMessageW(h, wm::WM_GETFONT, None, None).0 as *mut _);
        let old = Gdi::SelectObject(dc, font);
        Gdi::SetBkMode(dc, Gdi::TRANSPARENT);
        Gdi::SetTextColor(dc, windows::Win32::Foundation::COLORREF(fore.colorref()));
        let mut w = win::wide(&cell(h, row, 0));
        w.pop();
        crate::win::draw_text_w(dc, &mut w, &mut tr, Gdi::DT_LEFT | Gdi::DT_VCENTER | Gdi::DT_SINGLELINE | Gdi::DT_END_ELLIPSIS | Gdi::DT_NOPREFIX);
        Gdi::SelectObject(dc, old);
    }
}

/// Whether a column groups the rows.
fn grouped_view(h: HWND) -> bool {
    with_opts(h, |o| o.cols.iter().any(|c| c.group))
}

/// FindFilter: the find box leaves only the rows it finds (else it only marks them).
pub fn set_find_filters(h: HWND, on: bool) {
    with_opts(h, |o| o.find_filters = on);
    apply_filter(h);
}

/// The shown rows and columns written to a CSV file (UTF-8, as Excel reads Thai), the headings
/// first, values as they are shown.
pub fn export_csv(h: HWND, path: &std::path::Path) -> std::io::Result<()> {
    let n = columns(h);
    let shown: Vec<usize> = (0..n).filter(|c| column(h, *c).visible).collect();
    let quote = |s: &str| if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
    let mut out = String::from("\u{feff}");
    out += &copy_headers_line(h, &shown).split('\t').map(quote).collect::<Vec<_>>().join(",");
    out += "\r\n";
    let rows = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0 } as usize;
    for r in 0..rows {
        out += &shown.iter().map(|c| quote(&format_value(&column(h, *c).format, &cell(h, r, *c)))).collect::<Vec<_>>().join(",");
        out += "\r\n";
    }
    std::fs::write(path, out)
}

/// The shown columns, their headings and their widths in design pixels.
fn shown_columns(h: HWND) -> (Vec<usize>, Vec<String>, Vec<i32>) {
    let n = columns(h);
    let shown: Vec<usize> = (0..n).filter(|c| column(h, *c).visible).collect();
    let heads: Vec<String> = copy_headers_line(h, &shown).split('\t').map(String::from).collect();
    let scale = win::px(h, 100).max(1);
    let widths = shown.iter().map(|c| unsafe { wm::SendMessageW(h, cc::LVM_GETCOLUMNWIDTH, Some(WPARAM(*c)), None).0 as i32 } * 100 / scale).collect();
    (shown, heads, widths)
}

/// The rows shown and their totals written to an Excel workbook (.xlsx): numbers and dates kept
/// as Excel's, with the columns' formats, the headings bold and frozen with a filter on them -
/// DevExpress's ExportToXlsx.
pub fn export_xlsx(h: HWND, path: &std::path::Path) -> std::io::Result<()> {
    use crate::xlsx::{cell_of, Cell, Sheet};
    let (shown, headings, widths) = shown_columns(h);
    let cols: Vec<Column> = shown.iter().map(|c| column(h, *c)).collect();
    let rows = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0 } as usize;
    let data: Vec<Vec<Cell>> = (0..rows).map(|r| shown.iter().zip(&cols).map(|(c, col)| cell_of(&col.format, &cell(h, r, *c))).collect()).collect();
    let totals = cols.iter().any(|c| c.summary != Summary::None).then(|| {
        shown
            .iter()
            .zip(&cols)
            .map(|(c, col)| match summary_text(h, *c, col).split_once(" = ") {
                Some((_, v)) => match (col.summary, cell_of(&col.format, v)) {
                    (_, Cell::Text(_) | Cell::Empty) => Cell::Text(v.to_string()),
                    (Summary::Count, Cell::Number(x, _)) => Cell::Number(x, "#,##0".into()),
                    (_, n) => n,
                },
                None => Cell::Empty,
            })
            .collect()
    });
    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let sheet = Sheet { name, headings, widths: widths.iter().map(|w| (*w as f64 / 7.0).clamp(4.0, 80.0)).collect(), rows: data, totals };
    crate::xlsx::write(path, &sheet)
}

/// The rows shown printed into a PDF at `path` - the title at the top, the headings on every
/// page, the totals at the end, the page's number at its foot - through Windows' own
/// "Microsoft Print to PDF": how many pages (0 when it could not).
pub fn export_pdf(h: HWND, path: &std::path::Path, title: &str) -> usize {
    let (report, data) = grid_report(h, title);
    let pdf = crate::print::printers().into_iter().find(|p| p.contains("PDF")).unwrap_or_else(|| "Microsoft Print to PDF".into());
    report.document(h, data).print_to_file(&pdf, path)
}

/// The grid's rows as they would print, in a preview window - DevExpress's ShowPrintPreview.
pub fn print_preview(h: HWND, title: &str) {
    let (report, data) = grid_report(h, title);
    report.preview(h, data);
}

/// The grid as a report: its shown columns across the page, as wide as the grid has them (the
/// page turned when they are wide), its rows' values as the grid shows them.
pub fn grid_report(h: HWND, title: &str) -> (crate::report::Report, crate::report::Data) {
    let (shown, headings, widths) = shown_columns(h);
    let cols: Vec<Column> = shown.iter().map(|c| column(h, *c)).collect();
    let totals: Vec<String> = shown.iter().zip(&cols).map(|(i, c)| summary_text(h, *i, c)).collect();
    let rows = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0 } as usize;
    let values: Vec<Vec<String>> = (0..rows).map(|r| shown.iter().zip(&cols).map(|(c, col)| format_value(&col.format, &cell(h, r, *c))).collect()).collect();
    report_of(title, &headings, &widths, &cols, &totals, values)
}

/// A report of a table: `headings` across the page as wide as `widths` share it, `values` row by
/// row, `totals` (a column's, or empty) at the end.
pub fn report_of(title: &str, headings: &[String], widths: &[i32], cols: &[Column], totals: &[String], values: Vec<Vec<String>>) -> (crate::report::Report, crate::report::Data) {
    use crate::print::Align as PAlign;
    use crate::report::{Band, BandKind, Data, Item, ItemKind, Report};
    let total_px: i32 = widths.iter().sum::<i32>().max(1);
    // A portrait page is 8.5 inches; wide tables turn it.
    let landscape = total_px > 760;
    let page = if landscape { 1100 } else { 850 } - 100;
    let mut x = 0;
    let at: Vec<(i32, i32)> = widths
        .iter()
        .map(|w| {
            let wd = w * page / total_px;
            let r = (x, wd);
            x += wd;
            r
        })
        .collect();
    let align = |i: usize| match cols.get(i).map(|c| c.align).unwrap_or_default() {
        Align::Left => PAlign::Left,
        Align::Center => PAlign::Center,
        Align::Right => PAlign::Right,
    };
    let names: Vec<String> = (0..headings.len()).map(|i| format!("c{i}")).collect();
    let mut head: Vec<Item> = at.iter().zip(headings).enumerate().map(|(i, (p, t))| Item { kind: ItemKind::Label, text: t.clone(), bounds: [p.0 + 3, 3, p.1 - 6, 20], align: align(i), ..Default::default() }).collect();
    head.push(Item { kind: ItemKind::Line, bounds: [0, 24, page, 0], ..Default::default() });
    let mut bands = vec![
        Band { kind: BandKind::ReportHeader, height: 45, items: vec![Item { kind: ItemKind::Label, text: title.to_string(), bounds: [0, 0, page, 35], ..Default::default() }], ..Default::default() },
        Band { kind: BandKind::PageHeader, height: 25, items: head, ..Default::default() },
        Band {
            kind: BandKind::Detail,
            height: 20,
            items: at.iter().zip(&names).enumerate().map(|(i, (p, n))| Item { kind: ItemKind::Field, field: n.clone(), bounds: [p.0 + 3, 2, p.1 - 6, 17], align: align(i), ..Default::default() }).collect(),
            ..Default::default()
        },
        Band {
            kind: BandKind::PageFooter,
            height: 25,
            items: vec![Item { kind: ItemKind::Label, text: crate::text::t("Page {page} of {pages}").to_string(), bounds: [0, 5, page, 18], align: PAlign::Right, ..Default::default() }],
            ..Default::default()
        },
    ];
    if totals.iter().any(|t| !t.is_empty()) {
        let mut items: Vec<Item> = at.iter().zip(totals).enumerate().filter(|(_, (_, t))| !t.is_empty()).map(|(i, (p, t))| Item { kind: ItemKind::Label, text: t.clone(), bounds: [p.0 + 3, 6, p.1 - 6, 18], align: align(i), bold: Some(true), ..Default::default() }).collect();
        items.push(Item { kind: ItemKind::Line, bounds: [0, 2, page, 0], ..Default::default() });
        bands.push(Band { kind: BandKind::ReportFooter, height: 28, items, ..Default::default() });
    }
    (Report { title: title.to_string(), landscape, bands, ..Default::default() }, Data::new(names, values))
}

/// The rows chosen, by place.
pub fn selected_rows(h: HWND) -> Vec<usize> {
    let mut out = Vec::new();
    let mut r = -1isize;
    loop {
        r = unsafe { wm::SendMessageW(h, cc::LVM_GETNEXTITEM, Some(WPARAM(r as usize)), Some(LPARAM(2))).0 };
        if r < 0 {
            break;
        }
        if !is_group_row(h, r as usize) {
            out.push(r as usize);
        }
    }
    out
}

/// Looks for `text` as the find box does (an empty one shows every row again).
pub fn find(h: HWND, text: &str) {
    with_opts(h, |o| o.find = text.trim().to_lowercase());
    apply_filter(h);
    find_next(h, 0);
    redraw(h);
}

/// The grid's rows with their tags: the place each had when [`grid_fill`] put it there, 0 for a row
/// added since.
/// Rows the find box left out count too: they are the grid's, only not shown.
pub fn grid_tagged_rows(h: impl Into<HWND>) -> Vec<(usize, Vec<String>)> {
    let h: HWND = h.into();
    // The grid's own pages: every page's rows.
    if with_opts(h, |o| o.paging.size > 0 && !o.paging.by_program) {
        sync_page(h);
        return with_opts(h, |o| o.paging.all.clone());
    }
    let mut rows = shown_tagged_rows(h);
    rows.extend(with_opts(h, |o| o.hidden.clone()));
    rows
}

/// The rows shown, with their tags.
fn shown_tagged_rows(h: HWND) -> Vec<(usize, Vec<String>)> {
    if is_virtual(h) {
        let n = columns(h);
        let mut rows: Vec<Row> = with_rows(h, |r| r.iter().filter(|x| x.0 != GROUP_ROW).map(|x| (x.0, (0..n).map(|c| x.1.get(c).cloned().unwrap_or_default()).collect())).collect()).unwrap_or_default();
        rows.extend(with_opts(h, |o| o.folded.clone()));
        return rows;
    }
    grid_rows(h).into_iter().enumerate().map(|(i, r)| (tag(h, i), r)).collect()
}

/// The rows shown (the folded ones too, never the headings) taken out of the grid to be put
/// back changed - sorted, found, grouped: moved, not copied. Any other grid: read, then emptied.
fn take_shown(h: HWND) -> Vec<Row> {
    if !is_virtual(h) {
        let rows = shown_tagged_rows(h);
        grid_clear(h);
        return rows;
    }
    let mut rows: Vec<Row> = with_rows(h, std::mem::take).unwrap_or_default();
    rows.retain(|x| x.0 != GROUP_ROW);
    rows.extend(with_opts(h, |o| std::mem::take(&mut o.folded)));
    rows
}

/// New columns and no rows - a query's result has its own - every column's settings, the
/// sorting, the filters and what the find box set aside back to none.
pub fn set_columns(h: impl Into<HWND>, columns: &[(&str, i32)]) {
    let h: HWND = h.into();
    with_opts(h, |o| {
        o.cols.clear();
        o.widths.clear();
        o.sorted = None;
        o.filters.clear();
        o.hidden.clear();
        o.focus_col = 0;
        o.master_filter = None;
        o.totals = None;
        o.last_totals.clear();
        o.folded.clear();
        o.folded_keys.clear();
    });
    win::list_columns(h, columns);
    frame_changed(h);
}

/// Rows `a` and `b` change places: their cells, and the tags that say which row each was.
pub fn swap_rows(h: impl Into<HWND>, a: usize, b: usize) {
    let h: HWND = h.into();
    let n = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0 } as usize;
    if a == b || a >= n || b >= n {
        return;
    }
    for c in 0..columns(h) {
        let (x, y) = (cell(h, a, c), cell(h, b, c));
        set_cell(h, a, c, &y);
        set_cell(h, b, c, &x);
    }
    let (ta, tb) = (tag(h, a), tag(h, b));
    set_tag(h, a, tb);
    set_tag(h, b, ta);
}

/// One cell's text.
pub fn cell(h: impl Into<HWND>, row: usize, col: usize) -> String {
    let mut buf = vec![0u16; 1024];
    cell_into(h.into(), row, col, &mut buf)
}

/// One cell's text, read through `buf` (1024 long) - many cells read without a buffer each.
fn cell_into(h: HWND, row: usize, col: usize, buf: &mut [u16]) -> String {
    if let Some(v) = with_rows(h, |r| r.get(row).map(|x| x.1.get(col).cloned().unwrap_or_default())) {
        return v.unwrap_or_default();
    }
    let mut item = cc::LVITEMW { iSubItem: col as i32, pszText: windows::core::PWSTR(buf.as_mut_ptr()), cchTextMax: 1024, ..Default::default() };
    let n = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMTEXTW, Some(WPARAM(row)), Some(LPARAM(&mut item as *mut _ as isize))).0 } as usize;
    String::from_utf16_lossy(&buf[..n.min(1024)])
}

/// Sets one cell's text.
pub fn set_cell(h: impl Into<HWND>, row: usize, col: usize, text: &str) {
    let h: HWND = h.into();
    let mut t = win::wide(text);
    let item = cc::LVITEMW { iSubItem: col as i32, pszText: windows::core::PWSTR(t.as_mut_ptr()), ..Default::default() };
    unsafe {
        wm::SendMessageW(h, cc::LVM_SETITEMTEXTW, Some(WPARAM(row)), Some(LPARAM(&item as *const _ as isize)));
    }
}

fn columns(h: HWND) -> usize {
    unsafe {
        let header = wm::SendMessageW(h, cc::LVM_GETHEADER, None, None).0;
        wm::SendMessageW(HWND(header as *mut _), cc::HDM_GETITEMCOUNT, None, None).0.max(0) as usize
    }
}

/// The cell under a point in the grid, if there is one.
fn hit(h: HWND, x: i32, y: i32) -> Option<(usize, usize)> {
    let mut info = cc::LVHITTESTINFO { pt: POINT { x, y }, ..Default::default() };
    let row = unsafe { wm::SendMessageW(h, cc::LVM_SUBITEMHITTEST, None, Some(LPARAM(&mut info as *mut _ as isize))).0 };
    (row >= 0 && info.iItem >= 0).then_some((info.iItem as usize, info.iSubItem.max(0) as usize))
}

/// The box over a cell - the column's kind of box - made, filled with the cell, all chosen. A
/// check box's cell is turned instead; a read-only column's opens nothing.
fn open_editor(h: HWND, row: usize, col: usize) {
    close_editor(h, true);
    if is_group_row(h, row) {
        return;
    }
    let c = column(h, col);
    if !c.visible || c.read_only {
        return;
    }
    if c.editor == Editor::Check {
        let now = cell(h, row, col);
        set_cell(h, row, col, &toggled(&now));
        tell_changed(h);
        return;
    }
    let mut r = RECT { top: col as i32, left: 0 /* LVIR_BOUNDS */, ..Default::default() };
    unsafe {
        wm::SendMessageW(h, cc::LVM_GETSUBITEMRECT, Some(WPARAM(row)), Some(LPARAM(&mut r as *mut _ as isize)));
    }
    if col == 0 {
        // The first column's rectangle is the whole row: as wide as its column only.
        let w0 = unsafe { wm::SendMessageW(h, cc::LVM_GETCOLUMNWIDTH, Some(WPARAM(0)), None).0 } as i32;
        r.right = r.left + w0;
    }
    let font = windows::Win32::Graphics::Gdi::HFONT(unsafe { wm::SendMessageW(h, wm::WM_GETFONT, None, None).0 } as *mut _);
    let now = cell(h, row, col);
    let e = match &c.editor {
        Editor::Combo(items) => {
            let refs: Vec<&str> = items.iter().map(String::as_str).collect();
            let e = win::combo_with(h, EDITOR_ID, font, &refs, true);
            win::move_to(e, r.left, r.top, r.right - r.left, win::px(h, 240));
            win::set_text(e, &now);
            e
        }
        Editor::Date => {
            let e = win::date(h, EDITOR_ID, font);
            win::move_to(e, r.left, r.top, r.right - r.left, r.bottom - r.top);
            let mut p = now.trim().split(['-', '/']).map(|x| x.parse::<i32>().unwrap_or(0));
            if let (Some(y), Some(m), Some(d)) = (p.next(), p.next(), p.next()) {
                if y > 1600 && (1..=12).contains(&m) && (1..=31).contains(&d) {
                    win::set_date(e, y, m, d);
                }
            }
            e
        }
        _ => {
            let e = win::edit(h, &now, EDITOR_ID, font, false);
            win::move_to(e, r.left, r.top, r.right - r.left, r.bottom - r.top);
            e
        }
    };
    unsafe {
        wm::SetPropW(e, w!("PhaiGridCell"), Some(windows::Win32::Foundation::HANDLE(((row << 16) | col) as *mut _))).ok();
        wm::SendMessageW(e, 0x00B1 /* EM_SETSEL */, Some(WPARAM(0)), Some(LPARAM(-1)));
        let _ = SetWindowSubclass(e, Some(editor_proc), 8, h.0 as usize);
        // A drop-down's typing box is a child of its own: it hears the keys.
        if let Ok(inner) = wm::GetWindow(e, wm::GW_CHILD) {
            let _ = SetWindowSubclass(inner, Some(editor_proc), 8, h.0 as usize);
        }
        let _ = wm::SetWindowPos(e, Some(wm::HWND_TOP), 0, 0, 0, 0, wm::SWP_NOMOVE | wm::SWP_NOSIZE);
        let _ = km::SetFocus(Some(e));
    }
}

fn editor_of(h: HWND) -> Option<HWND> {
    unsafe { wm::GetDlgItem(Some(h), EDITOR_ID) }.ok().filter(|e| !e.is_invalid())
}

/// The box closed - its words kept in the cell when `keep` - and the parent told of a change.
fn close_editor(h: HWND, keep: bool) {
    let Some(e) = editor_of(h) else { return };
    let at = unsafe { wm::GetPropW(e, w!("PhaiGridCell")) }.0 as usize;
    let (row, col) = (at >> 16, at & 0xFFFF);
    let c = column(h, col);
    let text = match c.editor {
        Editor::Date => {
            let (y, m, d) = win::date_value(e);
            format!("{y:04}-{m:02}-{d:02}")
        }
        _ => win::text_of(e),
    };
    // A number column keeps numbers only (or nothing).
    let keep = keep && (c.editor != Editor::Number || text.trim().is_empty() || text.trim().replace(',', "").parse::<f64>().is_ok());
    unsafe {
        let _ = wm::RemovePropW(e, w!("PhaiGridCell"));
        let _ = wm::DestroyWindow(e);
    }
    if keep && text != cell(h, row, col) {
        set_cell(h, row, col, &text);
        if c.group {
            regroup(h);
        }
        tell_changed(h);
    }
    unsafe {
        let _ = km::SetFocus(Some(h));
    }
}

fn chosen_row(h: HWND) -> Option<usize> {
    let i = unsafe { wm::SendMessageW(h, cc::LVM_GETNEXTITEM, Some(WPARAM(usize::MAX)), Some(LPARAM(2))).0 };
    (i >= 0).then_some(i as usize)
}

static READ_ONLY: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

/// A grid whose cells are read, not changed: no editor opens, no row is added or taken out.
pub fn set_read_only(h: HWND, on: bool) {
    let mut v = READ_ONLY.lock().unwrap_or_else(|e| e.into_inner());
    v.retain(|x| *x != h.0 as isize);
    if on {
        v.push(h.0 as isize);
    }
}

fn is_read_only(h: HWND) -> bool {
    READ_ONLY.lock().unwrap_or_else(|e| e.into_inner()).contains(&(h.0 as isize))
}

unsafe extern "system" fn grid_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM, a: usize, b: usize) -> LRESULT {
    // Rows or cells that change: the totals are worked out again (the tag and group of a row
    // are not its words).
    let words = match msg {
        cc::LVM_INSERTITEMW | cc::LVM_DELETEITEM | cc::LVM_DELETEALLITEMS | cc::LVM_SETITEMTEXTW => true,
        cc::LVM_SETITEMW => l.0 != 0 && unsafe { (*(l.0 as *const cc::LVITEMW)).mask.0 & cc::LVIF_TEXT.0 != 0 },
        _ => false,
    };
    if words {
        totals_changed(h);
    }
    if let Some(r) = item_message(h, msg, w, l) {
        return r;
    }
    if msg == wm::WM_TIMER && w.0 == TOTALS_TIMER {
        unsafe {
            let _ = wm::KillTimer(Some(h), TOTALS_TIMER);
        }
        totals(h);
        paint_footer(h);
        return LRESULT(0);
    }
    let r = unsafe { grid_proc_inner(h, msg, w, l, a, b) };
    // What may choose another row: a master's details follow.
    if matches!(msg, wm::WM_LBUTTONDOWN | wm::WM_LBUTTONUP | wm::WM_KEYDOWN | wm::WM_KEYUP | wm::WM_RBUTTONDOWN) || msg == cc::LVM_SETITEMSTATE || msg == cc::LVM_DELETEITEM || msg == cc::LVM_DELETEALLITEMS {
        follow_master(h);
    }
    if msg == wm::WM_NCDESTROY {
        DETAILS.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| x.0 != h.0 as isize && x.1 != h.0 as isize);
    }
    r
}

unsafe fn grid_proc_inner(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if is_read_only(h) && (msg == wm::WM_LBUTTONDBLCLK || (msg == wm::WM_KEYDOWN && (w.0 == 0x71 || w.0 == 0x2E))) {
        // Read only: a double-click, F2 or Delete do what a list's would.
        return unsafe { DefSubclassProc(h, msg, w, l) };
    }
    // The heading: a click sorts, a column that may not be sized keeps its width.
    if msg == wm::WM_NOTIFY {
        let hdr = unsafe { &*(l.0 as *const cc::NMHDR) };
        let header = unsafe { wm::SendMessageW(h, cc::LVM_GETHEADER, None, None).0 };
        if hdr.hwndFrom.0 as isize == header {
            let nm = unsafe { &*(l.0 as *const cc::NMHEADERW) };
            let i = nm.iItem.max(0) as usize;
            if hdr.code == cc::NM_CUSTOMDRAW {
                if let Some(r) = header_custom_draw(h, l) {
                    return r;
                }
            }
            if hdr.code == cc::NM_RCLICK && with_opts(h, |o| o.header_menu) {
                heading_menu(h, hdr.hwndFrom);
                return LRESULT(1);
            }
            match hdr.code as i32 {
                -321 /* HDN_ITEMCHANGEDW */ | -301 /* HDN_ITEMCHANGEDA */ => {
                    let r = unsafe { DefSubclassProc(h, msg, w, l) };
                    redraw(h);
                    place_find(h);
                    return r;
                }
                -318 /* HDN_DROPDOWN */ => {
                    if filters_allowed(h) && column(h, i).visible {
                        open_filter(h, i);
                    }
                    return LRESULT(0);
                }
                -322 /* HDN_ITEMCLICKW */ => {
                    if column(h, i).allow_sort && column(h, i).visible {
                        let up = with_opts(h, |o| o.sorted).is_none_or(|(c, up)| c != i || !up);
                        sort_by(h, i, up);
                    }
                }
                -326 /* HDN_BEGINTRACKW */ | -306 /* HDN_BEGINTRACKA */ => {
                    let c = column(h, i);
                    if !c.allow_size || !c.visible || with_opts(h, |o| o.auto_width) {
                        return LRESULT(1);
                    }
                }
                -325 /* HDN_DIVIDERDBLCLICKW */ => {
                    let c = column(h, i);
                    if !c.allow_size || !c.visible {
                        return LRESULT(0);
                    }
                }
                _ => {}
            }
        }
        return unsafe { DefSubclassProc(h, msg, w, l) };
    }
    match msg {
        m if m == wm::WM_APP + 0x7F => {
            let text = find_box(h).map(win::text_of).unwrap_or_default().trim().to_lowercase();
            if text != with_opts(h, |o| o.find.clone()) {
                with_opts(h, |o| o.find = text);
                apply_filter(h);
                find_next(h, 0);
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
                }
            }
            LRESULT(0)
        }
        // The find box and the paging bar follow the grid: moved, sized, shown or hidden with it.
        // WM_SHOWWINDOW says which itself: with the form's drawing off (a tab's page changed)
        // Windows sends it before the grid's WS_VISIBLE changes, and nothing after.
        wm::WM_WINDOWPOSCHANGED | wm::WM_SHOWWINDOW => {
            let r = unsafe { DefSubclassProc(h, msg, w, l) };
            let shown = (msg == wm::WM_SHOWWINDOW && l.0 == 0).then_some(w.0 != 0);
            place_find_as(h, shown);
            place_bar_as(h, shown);
            r
        }
        wm::WM_KEYDOWN if unsafe { km::GetKeyState(0x11) } < 0 && matches!(w.0, 0x46 | 0x43 | 0x56 | 0x41) => {
            match w.0 {
                0x46 /* Ctrl+F */ => open_find(h, true),
                0x43 /* Ctrl+C */ => {
                    let text = copy_rows(h);
                    set_clipboard(h, &text);
                }
                0x56 /* Ctrl+V */ => {
                    if !is_read_only(h) {
                        if let Some(text) = get_clipboard(h) {
                            paste_rows(h, &text);
                        }
                    }
                }
                _ /* Ctrl+A */ => {
                    let it = cc::LVITEMW { stateMask: cc::LVIS_SELECTED, state: cc::LVIS_SELECTED, ..Default::default() };
                    unsafe {
                        wm::SendMessageW(h, cc::LVM_SETITEMSTATE, Some(WPARAM(usize::MAX)), Some(LPARAM(&it as *const _ as isize)));
                    }
                }
            }
            LRESULT(0)
        }
        wm::WM_NCCALCSIZE if w.0 != 0 => {
            let r = unsafe { DefSubclassProc(h, msg, w, l) };
            let fh = footer_height(h);
            let p = unsafe { &mut *(l.0 as *mut wm::NCCALCSIZE_PARAMS) };
            if fh > 0 {
                p.rgrc[0].bottom -= fh;
            }
            p.rgrc[0].top += find_strip(h);
            p.rgrc[0].bottom -= pager_strip(h);
            r
        }
        wm::WM_NCPAINT | wm::WM_PAINT => {
            let r = unsafe { DefSubclassProc(h, msg, w, l) };
            paint_footer(h);
            paint_find_strip(h);
            r
        }
        wm::WM_LBUTTONDOWN if hit(h, win::point_of(l).0, win::point_of(l).1).is_some_and(|(row, _)| is_group_row(h, row)) => {
            // A group's heading: folded, or opened.
            let (x, y) = win::point_of(l);
            if let Some((row, _)) = hit(h, x, y) {
                close_editor(h, true);
                let _ = unsafe { km::SetFocus(Some(h)) };
                toggle_group(h, row);
            }
            LRESULT(0)
        }
        wm::WM_KEYDOWN if matches!(w.0, 0x0D | 0x20 | 0x25 | 0x27) && chosen_row(h).is_some_and(|r| is_group_row(h, r)) => {
            // Enter or Space turns a heading; Left folds it, Right opens it.
            let row = chosen_row(h).unwrap_or(0);
            let open = !with_opts(h, |o| o.folded_keys.contains(&cell(h, row, 1)));
            if matches!(w.0, 0x0D | 0x20) || (w.0 == 0x25 && open) || (w.0 == 0x27 && !open) {
                toggle_group(h, row);
            }
            LRESULT(0)
        }
        wm::WM_LBUTTONDOWN => {
            let r = unsafe { DefSubclassProc(h, msg, w, l) };
            let (x, y) = win::point_of(l);
            if let Some((row, col)) = hit(h, x, y) {
                with_opts(h, |o| o.focus_col = col);
                let c = column(h, col);
                // A check box turns at a click; Click opens any other cell's box.
                if c.editor == Editor::Check || with_opts(h, |o| o.edit_on) == EditOn::Click {
                    open_editor(h, row, col);
                }
            }
            r
        }
        wm::WM_LBUTTONDBLCLK => {
            let (x, y) = win::point_of(l);
            match hit(h, x, y) {
                Some((row, _)) if is_group_row(h, row) => toggle_group(h, row),
                Some((row, col)) => {
                    if column(h, col).editor != Editor::Check && with_opts(h, |o| o.edit_on) == EditOn::DoubleClick {
                        open_editor(h, row, col);
                    }
                }
                None if with_opts(h, |o| o.add) => {
                    // Under the last row: a new one, its first cell open.
                    let blank: Vec<&str> = vec![""; columns(h).max(1)];
                    grid_add(h, &blank);
                    let last = unsafe { wm::SendMessageW(h, cc::LVM_GETITEMCOUNT, None, None).0 } as usize - 1;
                    if let Some((c, key)) = master_key(h) {
                        set_cell(h, last, c, &key);
                    }
                    win::list_select(h, last);
                    if let Some(c) = editable_from(h, 0, true) {
                        open_editor(h, last, c);
                    }
                    tell_changed(h);
                }
                None => {}
            }
            LRESULT(0)
        }
        wm::WM_KEYDOWN if w.0 == 0x71 /* F2 */ => {
            if let Some(r) = chosen_row(h) {
                let at = with_opts(h, |o| o.focus_col);
                if let Some(c) = editable_from(h, at, true).or_else(|| editable_from(h, 0, true)) {
                    open_editor(h, r, c);
                }
            }
            LRESULT(0)
        }
        wm::WM_KEYDOWN if w.0 == 0x2E /* Delete: the chosen row goes */ => {
            if !with_opts(h, |o| o.delete) {
                return unsafe { DefSubclassProc(h, msg, w, l) };
            }
            if let Some(r) = chosen_row(h).filter(|r| !is_group_row(h, *r)) {
                unsafe {
                    wm::SendMessageW(h, cc::LVM_DELETEITEM, Some(WPARAM(r)), None);
                }
                tell_changed(h);
            }
            LRESULT(0)
        }
        wm::WM_SIZE => {
            let r = unsafe { DefSubclassProc(h, msg, w, l) };
            if with_opts(h, |o| o.auto_width) {
                fit_columns(h);
            }
            place_find(h);
            place_bar(h);
            r
        }
        wm::WM_NCDESTROY => {
            if let Some(e) = find_box(h) {
                unsafe {
                    let _ = wm::DestroyWindow(e);
                }
            }
            if let Some(b) = bar(h) {
                unsafe {
                    let _ = wm::DestroyWindow(b);
                }
            }
            OPTS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|m| m.remove(&(h.0 as isize)));
            ROWS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|m| m.remove(&(h.0 as isize)));
            unsafe { DefSubclassProc(h, msg, w, l) }
        }
        m if m == wm::WM_APP + 0x7E => {
            grid_idle(h);
            LRESULT(0)
        }
        wm::WM_VSCROLL | wm::WM_HSCROLL | wm::WM_MOUSEWHEEL | wm::WM_MOUSEHWHEEL => {
            close_editor(h, true);
            let r = unsafe { DefSubclassProc(h, msg, w, l) };
            // The footer's totals follow their columns sideways.
            if msg != wm::WM_VSCROLL {
                redraw(h);
            }
            r
        }
        _ => unsafe { DefSubclassProc(h, msg, w, l) },
    }
}

unsafe extern "system" fn editor_proc(e: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, grid: usize) -> LRESULT {
    let g = HWND(grid as *mut _);
    match msg {
        wm::WM_GETDLGCODE => LRESULT(4 /* DLGC_WANTALLKEYS */),
        wm::WM_KEYDOWN if w.0 == 0x0D => {
            // EnterMoveNextColumn: the next cell's box, the next row's first at the end.
            let at = editor_of(g).map(|e| unsafe { wm::GetPropW(e, w!("PhaiGridCell")) }.0 as usize);
            close_editor(g, true);
            if let (Some(at), true) = (at, with_opts(g, |o| o.enter_next)) {
                let (row, col) = (at >> 16, at & 0xFFFF);
                let rows = unsafe { wm::SendMessageW(g, cc::LVM_GETITEMCOUNT, None, None).0 } as usize;
                match editable_from(g, col, false) {
                    Some(c) => open_editor(g, row, c),
                    None if row + 1 < rows => {
                        win::list_select(g, row + 1);
                        if let Some(c) = editable_from(g, 0, true) {
                            open_editor(g, row + 1, c);
                        }
                    }
                    None => {}
                }
            }
            LRESULT(0)
        }
        wm::WM_KEYDOWN if w.0 == 0x1B => {
            close_editor(g, false);
            LRESULT(0)
        }
        wm::WM_CHAR if w.0 == 0x0D || w.0 == 0x1B => LRESULT(0),
        wm::WM_KILLFOCUS => {
            let r = unsafe { DefSubclassProc(e, msg, w, l) };
            // Closed after this message is done with: never while Windows still uses the box.
            unsafe {
                let _ = wm::PostMessageW(Some(g), wm::WM_APP + 0x7E, WPARAM(0), LPARAM(0));
            }
            r
        }
        _ => unsafe { DefSubclassProc(e, msg, w, l) },
    }
}

/// Called by the grid's subclass on WM_APP + 0x7E: a box that lost the focus closes, kept.
pub fn grid_idle(h: HWND) {
    if let Some(e) = editor_of(h) {
        let focus = unsafe { km::GetFocus() };
        // Still in the box - or in a drop-down's typing box, or its calendar.
        if focus != e && !unsafe { wm::IsChild(e, focus) }.as_bool() {
            close_editor(h, true);
        }
    }
}

/// A rich text box: Windows' RichEdit, its words `text`, many lines, scrolled as they grow.
pub fn richtext(parent: HWND, id: i32, f: windows::Win32::Graphics::Gdi::HFONT, text: &str) -> HWND {
    unsafe {
        let _ = LoadLibraryW(w!("Msftedit.dll"));
    }
    const ES_MULTILINE: u32 = 0x0004;
    const ES_AUTOVSCROLL: u32 = 0x0040;
    const ES_WANTRETURN: u32 = 0x1000;
    let style = wm::WINDOW_STYLE(ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) | wm::WS_CHILD | wm::WS_VISIBLE | wm::WS_TABSTOP | wm::WS_VSCROLL | wm::WS_BORDER;
    let t = win::wide(text);
    let h = unsafe { wm::CreateWindowExW(Default::default(), w!("RICHEDIT50W"), PCWSTR(t.as_ptr()), style, 0, 0, 10, 10, Some(parent), Some(wm::HMENU(id as isize as *mut _)), Some(win::instance()), None).unwrap_or_default() };
    unsafe {
        wm::SendMessageW(h, wm::WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        // EN_CHANGE to the parent, as an edit box sends it.
        const EM_SETEVENTMASK: u32 = 0x0445;
        const ENM_CHANGE: isize = 0x0001;
        wm::SendMessageW(h, EM_SETEVENTMASK, Some(WPARAM(0)), Some(LPARAM(ENM_CHANGE)));
        // The theme's window colour behind the words.
        const EM_SETBKGNDCOLOR: u32 = 0x0443;
        wm::SendMessageW(h, EM_SETBKGNDCOLOR, Some(WPARAM(0)), Some(LPARAM(win::window_background_for(h).colorref() as isize)));
    }
    win::register_kind(h, win::Kind::Edit);
    h
}


/// Rows sorted by column `col` as a person reads them: numbers as numbers, words without case.
fn sort_rows(rows: &mut Vec<(usize, Vec<String>)>, col: usize, up: bool) {
    // Each row's key worked out once - a number when it reads as one, its words in lower case -
    // not at every comparison.
    type Keyed = (Option<f64>, String, Row);
    let mut keyed: Vec<Keyed> = std::mem::take(rows)
        .into_iter()
        .map(|r| {
            let v = r.1.get(col).map(String::as_str).unwrap_or("");
            (v.trim().replace(',', "").parse::<f64>().ok(), v.to_lowercase(), r)
        })
        .collect();
    keyed.sort_by(|(xa, la, _), (xb, lb, _)| {
        let o = match (xa, xb) {
            (Some(x), Some(y)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
            _ => la.cmp(lb),
        };
        if up { o } else { o.reverse() }
    });
    *rows = keyed.into_iter().map(|(_, _, r)| r).collect();
}

// ------------------------------------------------------------------ paging

/// A grid's pages - DevExpress's and phpMyAdmin's paging: a bar under the rows (first, previous,
/// "rows a-b of n, page p of q", next, last, rows a page). Two ways:
/// - the grid's own: [`grid_fill`] keeps every row and shows a page of them; edits, new rows and
///   deleted rows on a page are kept when another is shown; sorting sorts them all (the find box
///   and the column filters look at the page shown);
/// - the program's (`page_changed` heard, [`set_paged_by_program`]): the grid only keeps the
///   bar; a page chosen raises PAGE_CHANGED, the program fills that page and says how many rows
///   there are in all ([`set_total`]) - a table too big to read whole.
#[derive(Default)]
struct Paging {
    /// Rows a page; 0: no paging.
    size: usize,
    page: usize,
    /// The grid's own: every row, with its tag; the page shown stands for `all[page * size..][..shown]`.
    all: Vec<(usize, Vec<String>)>,
    shown: usize,
    by_program: bool,
    /// The program's: the rows in all.
    total: usize,
    bar: Option<isize>,
    /// Page number buttons on the bar (1 ... 4 5 [6] 7 8 ... 40); `None`: [`PAGE_BUTTONS`].
    buttons: Option<usize>,
}

pub use crate::paging::{page_slots, PAGE_BUTTONS, PAGE_SIZES};

/// The first page number button's id on the bar; the rest follow it.
pub const BAR_PAGES: i32 = 100;

/// Page number buttons on the paging bar: `n` of them (0: only the arrows) - PageButtons.
pub fn set_page_buttons(h: impl Into<HWND>, n: usize) {
    let h: HWND = h.into();
    with_opts(h, |o| o.paging.buttons = Some(n));
    if let Some(b) = bar(h) {
        make_page_buttons(h, b);
        update_bar(h);
    }
}

pub fn page_buttons(h: impl Into<HWND>) -> usize {
    with_opts(h.into(), |o| o.paging.buttons.unwrap_or(PAGE_BUTTONS))
}

/// The bar's page number buttons made anew, as many as the grid says.
fn make_page_buttons(h: HWND, b: HWND) {
    let mut id = BAR_PAGES;
    while let Ok(c) = unsafe { wm::GetDlgItem(Some(b), id) } {
        unsafe {
            let _ = wm::DestroyWindow(c);
        }
        id += 1;
    }
    let font = windows::Win32::Graphics::Gdi::HFONT(unsafe { wm::SendMessageW(h, wm::WM_GETFONT, None, None).0 } as *mut _);
    for k in 0..page_buttons(h) {
        let c = win::button(b, "", BAR_PAGES + k as i32, font, false);
        win::set_css(c, "pager-page", "");
    }
}

/// The paging bar's controls, by their ids in it ([`paging_bar`]): a test drives them.
pub const BAR_FIRST: i32 = 1;
pub const BAR_PREV: i32 = 2;
pub const BAR_NEXT: i32 = 3;
pub const BAR_LAST: i32 = 4;
pub const BAR_SIZE: i32 = 5;
pub const BAR_INFO: i32 = 6;
pub const BAR_SIZE_LABEL: i32 = 7;

/// The paging bar under the grid, when it pages.
pub fn paging_bar(h: impl Into<HWND>) -> Option<HWND> {
    bar(h.into())
}

fn bar(h: HWND) -> Option<HWND> {
    with_opts(h, |o| o.paging.bar).map(|b| HWND(b as *mut _)).filter(|b| unsafe { wm::IsWindow(Some(*b)) }.as_bool())
}

/// The strip under the rows the bar sits on: its height, none without paging.
fn pager_strip(h: HWND) -> i32 {
    if bar(h).is_some() { win::px(h, 36) } else { 0 }
}

/// Paging on (`size` rows a page) or off (0).
pub fn set_page_size(h: impl Into<HWND>, size: usize) {
    let h: HWND = h.into();
    if with_opts(h, |o| o.paging.size == size) {
        return;
    }
    let own = !with_opts(h, |o| o.paging.by_program);
    if own {
        sync_page(h);
    }
    let first = with_opts(h, |o| o.paging.page * o.paging.size.max(1));
    if size == 0 {
        // Every row back in the grid.
        let all = with_opts(h, |o| {
            o.paging.size = 0;
            o.paging.page = 0;
            o.paging.shown = 0;
            std::mem::take(&mut o.paging.all)
        });
        if let Some(b) = bar(h) {
            with_opts(h, |o| o.paging.bar = None);
            unsafe {
                let _ = wm::DestroyWindow(b);
            }
            frame_changed(h);
        }
        if own && !all.is_empty() {
            show_rows(h, &all);
        }
        return;
    }
    with_opts(h, |o| {
        o.paging.size = size;
        o.paging.page = first / size;
    });
    if bar(h).is_none() {
        make_bar(h);
    }
    let combo = bar(h).and_then(|b| unsafe { wm::GetDlgItem(Some(b), BAR_SIZE) }.ok());
    if let Some(c) = combo {
        let at = PAGE_SIZES.iter().position(|s| *s == size);
        let at = match at {
            Some(i) => i,
            None => {
                let w = win::wide(&size.to_string());
                unsafe { wm::SendMessageW(c, 0x0143 /* CB_ADDSTRING */, None, Some(LPARAM(w.as_ptr() as isize))).0 as usize }
            }
        };
        unsafe {
            wm::SendMessageW(c, 0x014E /* CB_SETCURSEL */, Some(WPARAM(at)), None);
        }
    }
    if own {
        if with_opts(h, |o| o.paging.all.is_empty()) {
            // The rows the grid has now become its pages.
            let rows = grid_tagged_rows(h);
            with_opts(h, |o| {
                o.paging.all = rows;
                o.paging.shown = 0;
                o.hidden.clear();
            });
        }
        let last = page_count(h).saturating_sub(1);
        with_opts(h, |o| o.paging.page = o.paging.page.min(last));
        show_page(h);
    } else {
        update_bar(h);
        crate::events::fire(h, crate::events::PAGE_CHANGED);
    }
}

pub fn page_size(h: impl Into<HWND>) -> usize {
    with_opts(h.into(), |o| o.paging.size)
}

/// The page shown, from 0.
pub fn page(h: impl Into<HWND>) -> usize {
    with_opts(h.into(), |o| o.paging.page)
}

/// The rows in all: the program's [`set_total`], or the grid's own.
pub fn total_rows(h: impl Into<HWND>) -> usize {
    let h: HWND = h.into();
    if with_opts(h, |o| o.paging.by_program) {
        return with_opts(h, |o| o.paging.total);
    }
    let page_now = grid_rows(h).len() + with_opts(h, |o| o.hidden.len());
    if with_opts(h, |o| o.paging.size) == 0 {
        page_now
    } else {
        with_opts(h, |o| o.paging.all.len() - o.paging.shown + page_now)
    }
}

/// How many pages: at least one.
pub fn page_count(h: impl Into<HWND>) -> usize {
    let h: HWND = h.into();
    let size = with_opts(h, |o| o.paging.size).max(1);
    total_rows(h).div_ceil(size).max(1)
}

/// The program's paging: the grid keeps no rows but the page it is given, and raises
/// PAGE_CHANGED when another is chosen.
pub fn set_paged_by_program(h: impl Into<HWND>, on: bool) {
    let h: HWND = h.into();
    with_opts(h, |o| {
        o.paging.by_program = on;
        o.paging.all.clear();
        o.paging.shown = 0;
    });
}

/// The program's paging: the rows in all, for the bar.
pub fn set_total(h: impl Into<HWND>, total: usize) {
    let h: HWND = h.into();
    with_opts(h, |o| o.paging.total = total);
    update_bar(h);
}

/// Page `p` (from 0) shown: the grid's own, or the program asked for it.
pub fn set_page(h: impl Into<HWND>, p: usize) {
    let h: HWND = h.into();
    if with_opts(h, |o| o.paging.size) == 0 {
        return;
    }
    close_editor(h, true);
    let p = p.min(page_count(h).saturating_sub(1));
    if with_opts(h, |o| o.paging.by_program) {
        with_opts(h, |o| o.paging.page = p);
        update_bar(h);
        crate::events::fire(h, crate::events::PAGE_CHANGED);
    } else {
        sync_page(h);
        with_opts(h, |o| o.paging.page = p);
        show_page(h);
    }
}

/// The program's paging: page `p` made the page shown without asking for it - the program moves
/// there itself (a new table, a row added at the end) and fills it.
pub fn move_to_page(h: impl Into<HWND>, p: usize) {
    let h: HWND = h.into();
    with_opts(h, |o| o.paging.page = p);
    let last = page_count(h).saturating_sub(1);
    with_opts(h, |o| o.paging.page = o.paging.page.min(last));
    update_bar(h);
}

/// Every row, on every page (the grid's own paging), or the grid's rows.
pub fn grid_all_rows(h: impl Into<HWND>) -> Vec<Vec<String>> {
    grid_tagged_rows(h).into_iter().map(|(_, r)| r).collect()
}

/// The page shown put back among the rest: what was changed, added or deleted on it kept.
fn sync_page(h: HWND) {
    if with_opts(h, |o| o.paging.size == 0 || o.paging.by_program) {
        return;
    }
    let mut rows = shown_tagged_rows(h);
    rows.extend(with_opts(h, |o| o.hidden.clone()));
    with_opts(h, |o| {
        let p = &mut o.paging;
        let start = (p.page * p.size).min(p.all.len());
        let end = (start + p.shown).min(p.all.len());
        p.shown = rows.len();
        p.all.splice(start..end, rows);
    });
}

/// The grid's own page `page` shown from `all`.
fn show_page(h: HWND) {
    let rows = with_opts(h, |o| {
        let p = &mut o.paging;
        let start = (p.page * p.size).min(p.all.len());
        let end = (start + p.size).min(p.all.len());
        p.shown = end - start;
        p.all[start..end].to_vec()
    });
    show_rows(h, &rows);
    update_bar(h);
}

/// The grid emptied and given `rows` with their tags: found, grouped as it was.
fn show_rows(h: HWND, rows: &[(usize, Vec<String>)]) {
    unsafe {
        wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(0)), None);
    }
    grid_clear(h);
    with_opts(h, |o| o.hidden.clear());
    put_rows(h, rows.to_vec());
    unsafe {
        wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(0)), None);
    }
    apply_filter(h);
    regroup(h);
    unsafe {
        wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(1)), None);
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
    }
}

/// The bar's words and buttons as the page now stands.
fn update_bar(h: HWND) {
    let Some(b) = bar(h) else { return };
    let (size, page, by_program) = with_opts(h, |o| (o.paging.size.max(1), o.paging.page, o.paging.by_program));
    let on_page = if by_program { grid_rows(h).len() } else { with_opts(h, |o| o.paging.shown) };
    let total = total_rows(h);
    let pages = page_count(h);
    let from = if on_page == 0 { 0 } else { page * size + 1 };
    let to = page * size + on_page;
    let n = page_buttons(h);
    // With page numbers shown, the words need not say the page.
    let words = if n > 0 { crate::text::tf("Rows {0}-{1} of {2}", &[&from, &to, &total]) } else { crate::text::tf("Rows {0}-{1} of {2} \u{00B7} page {3} of {4}", &[&from, &to, &total, &(page + 1), &pages]) };
    let item = |id: i32| unsafe { wm::GetDlgItem(Some(b), id) }.ok();
    let slots = page_slots(page, pages, n);
    for k in 0..n {
        let Some(c) = item(BAR_PAGES + k as i32) else { continue };
        match slots.get(k) {
            Some(Some(p)) => {
                win::set_text(c, &(p + 1).to_string());
                win::set_css(c, if *p == page { "pager-current" } else { "pager-page" }, "");
                win::enable(c, *p != page);
                unsafe {
                    let _ = wm::ShowWindow(c, wm::SW_SHOWNA);
                }
            }
            Some(None) => {
                win::set_text(c, "\u{2026}");
                win::set_css(c, "pager-gap", "");
                win::enable(c, false);
                unsafe {
                    let _ = wm::ShowWindow(c, wm::SW_SHOWNA);
                }
            }
            None => unsafe {
                let _ = wm::ShowWindow(c, wm::SW_HIDE);
            },
        }
    }
    if let Some(l) = item(BAR_INFO) {
        win::set_text(l, &words);
    }
    let (first, last) = (page == 0, page + 1 >= pages);
    for (id, on) in [(BAR_FIRST, !first), (BAR_PREV, !first), (BAR_NEXT, !last), (BAR_LAST, !last)] {
        if let Some(c) = item(id) {
            win::enable(c, on);
        }
    }
    layout_bar(b);
}

/// The bar's controls laid out: the arrows and the page numbers from the left, the rows a page
/// at the right, the words between them - the words, then "Rows per page", left out when there
/// is no room for them.
fn layout_bar(b: HWND) {
    let mut r = RECT::default();
    unsafe {
        let _ = wm::GetClientRect(b, &mut r);
    }
    let (width, height) = (r.right, r.bottom);
    let px = |v: i32| win::px(b, v);
    let item = |id: i32| unsafe { wm::GetDlgItem(Some(b), id) }.ok();
    let visible = |c: HWND| unsafe { wm::GetWindowLongW(c, wm::GWL_STYLE) } as u32 & wm::WS_VISIBLE.0 != 0;
    let top = (height - px(25)) / 2;
    // Room at both ends, not up against the grid's edges.
    let side = px(8);
    let mut x = side;
    let mut place = |c: HWND, w: i32| {
        win::move_to(c, x, top, w, px(25));
        x += w + px(4);
    };
    for id in [BAR_FIRST, BAR_PREV] {
        if let Some(c) = item(id) {
            place(c, px(34));
        }
    }
    let mut k = BAR_PAGES;
    while let Some(c) = item(k) {
        if visible(c) {
            let digits = win::text_of(c).chars().count() as i32;
            place(c, px(34).max(px(16) + digits * px(8)));
        }
        k += 1;
    }
    for id in [BAR_NEXT, BAR_LAST] {
        if let Some(c) = item(id) {
            place(c, px(34));
        }
    }
    let combo_x = width - side - px(72);
    if let Some(c) = item(BAR_SIZE) {
        win::move_to(c, combo_x, top, px(72), px(200));
    }
    // The room between: the words first (how many rows), then "Rows per page" if it fits too.
    let label_w = px(120);
    let left = x + px(6);
    let room = combo_x - px(8) - left;
    let info_w = item(BAR_INFO).map(|c| text_width(c, &win::text_of(c)) + px(8)).unwrap_or(0);
    let show_info = room >= px(90);
    let show_label = room >= info_w + px(6) + label_w;
    if let Some(c) = item(BAR_SIZE_LABEL) {
        win::move_to(c, combo_x - px(6) - label_w, top + px(4), label_w, px(20));
        unsafe {
            let _ = wm::ShowWindow(c, if show_label { wm::SW_SHOWNA } else { wm::SW_HIDE });
        }
    }
    if let Some(c) = item(BAR_INFO) {
        let w = if show_label { room - px(6) - label_w } else { room };
        win::move_to(c, left, top + px(4), w.max(0), px(20));
        unsafe {
            let _ = wm::ShowWindow(c, if show_info { wm::SW_SHOWNA } else { wm::SW_HIDE });
        }
    }
}

/// How wide `text` is in control `c`'s font, pixels.
fn text_width(c: HWND, text: &str) -> i32 {
    use windows::Win32::Graphics::Gdi;
    unsafe {
        let dc = Gdi::GetDC(Some(c));
        let font = Gdi::HFONT(wm::SendMessageW(c, wm::WM_GETFONT, None, None).0 as *mut _);
        let old = Gdi::SelectObject(dc, font.into());
        let w = win::wide(text);
        let mut size = windows::Win32::Foundation::SIZE::default();
        let _ = Gdi::GetTextExtentPoint32W(dc, &w[..w.len().saturating_sub(1)], &mut size);
        Gdi::SelectObject(dc, old);
        Gdi::ReleaseDC(Some(c), dc);
        size.cx
    }
}

/// The bar: a panel beside the grid (in its parent), over the strip kept under the rows.
fn make_bar(h: HWND) {
    let Ok(parent) = (unsafe { wm::GetParent(h) }) else { return };
    let font = windows::Win32::Graphics::Gdi::HFONT(unsafe { wm::SendMessageW(h, wm::WM_GETFONT, None, None).0 } as *mut _);
    let b = win::panel(parent, 0x7E03, false);
    for (id, text) in [(BAR_FIRST, "\u{00AB}"), (BAR_PREV, "\u{2039}"), (BAR_NEXT, "\u{203A}"), (BAR_LAST, "\u{00BB}")] {
        let c = win::button(b, text, id, font, false);
        win::set_css(c, "pager", "");
    }
    win::label(b, "", BAR_INFO, font);
    let l = win::label(b, crate::text::t("Rows per page"), BAR_SIZE_LABEL, font);
    win::set_css(l, "muted", "");
    let sizes: Vec<String> = PAGE_SIZES.iter().map(|s| s.to_string()).collect();
    let sizes: Vec<&str> = sizes.iter().map(String::as_str).collect();
    win::combo(b, BAR_SIZE, font, &sizes);
    make_page_buttons(h, b);
    unsafe {
        let _ = SetWindowSubclass(b, Some(bar_proc), 0x7E03, h.0 as usize);
    }
    with_opts(h, |o| o.paging.bar = Some(b.0 as isize));
    frame_changed(h);
    place_bar(h);
}

/// The bar over the strip under the rows (and the footer), shown when the grid is.
fn place_bar(h: HWND) {
    place_bar_as(h, None)
}

fn place_bar_as(h: HWND, shown: Option<bool>) {
    let Some(b) = bar(h) else { return };
    unsafe {
        let Ok(parent) = wm::GetParent(h) else { return };
        let mut cr = RECT::default();
        let _ = wm::GetClientRect(h, &mut cr);
        // Windows puts the horizontal scroll bar right under the rows; the strip is under it.
        let mut at = [POINT { x: 0, y: cr.bottom }];
        windows::Win32::Graphics::Gdi::MapWindowPoints(Some(h), None, &mut at);
        let mut sbi = wm::SCROLLBARINFO { cbSize: std::mem::size_of::<wm::SCROLLBARINFO>() as u32, ..Default::default() };
        let style = wm::GetWindowLongW(h, wm::GWL_STYLE) as u32;
        if style & wm::WS_HSCROLL.0 != 0 && wm::GetScrollBarInfo(h, wm::OBJID_HSCROLL, &mut sbi).is_ok() && sbi.rgstate[0] & 0x8000 /* STATE_SYSTEM_INVISIBLE */ == 0 {
            at[0].y = at[0].y.max(sbi.rcScrollBar.bottom);
        }
        at[0].y += footer_height(h);
        windows::Win32::Graphics::Gdi::MapWindowPoints(None, Some(parent), &mut at);
        let visible = grid_shown(h, shown);
        let _ = wm::SetWindowPos(b, Some(wm::HWND_TOP), at[0].x, at[0].y, cr.right, pager_strip(h), wm::SWP_NOACTIVATE | if visible { wm::SWP_SHOWWINDOW } else { wm::SWP_HIDEWINDOW });
    }
}

/// The bar's own: its buttons drawn as the theme says, laid out, and what they do.
unsafe extern "system" fn bar_proc(b: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, grid: usize) -> LRESULT {
    let h = HWND(grid as *mut _);
    match msg {
        wm::WM_DRAWITEM if win::draw_item(l) => return LRESULT(1),
        wm::WM_CTLCOLORSTATIC | wm::WM_CTLCOLOREDIT | wm::WM_CTLCOLORLISTBOX | wm::WM_CTLCOLORBTN => {
            if let Some(r) = win::ctl_color(msg, w, l) {
                return r;
            }
        }
        wm::WM_SIZE => layout_bar(b),
        wm::WM_COMMAND => {
            let (id, code) = (win::loword(w.0) as i32, win::hiword(w.0));
            let (page, pages) = (page(h), page_count(h));
            match id {
                BAR_FIRST => set_page(h, 0),
                BAR_PREV => set_page(h, page.saturating_sub(1)),
                BAR_NEXT => set_page(h, page + 1),
                BAR_LAST => set_page(h, pages.saturating_sub(1)),
                k if k >= BAR_PAGES => {
                    if let Some(Some(p)) = page_slots(page, pages, page_buttons(h)).get((k - BAR_PAGES) as usize) {
                        set_page(h, *p);
                    }
                }
                BAR_SIZE if code == 1 /* CBN_SELCHANGE */ => {
                    if let Ok(c) = unsafe { wm::GetDlgItem(Some(b), BAR_SIZE) } {
                        let at = win::combo_selected(c);
                        let mut buf = [0u16; 16];
                        let n = unsafe { wm::SendMessageW(c, 0x0148 /* CB_GETLBTEXT */, Some(WPARAM(at.max(0) as usize)), Some(LPARAM(buf.as_mut_ptr() as isize))).0 }.max(0) as usize;
                        if let Ok(size) = String::from_utf16_lossy(&buf[..n.min(16)]).parse::<usize>() {
                            set_page_size(h, size);
                        }
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(b, msg, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paging_host(name: &str) -> (HWND, HWND) {
        win::init();
        extern "system" fn host_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            win::def(h, msg, w, l)
        }
        let class = win::register(name, Some(host_proc), None);
        let host = unsafe { wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_OVERLAPPEDWINDOW, 0, 0, 500, 400, None, None, Some(win::instance()), None).unwrap_or_default() };
        let font = win::font(host, 0, false);
        let g = grid(host, 5, font, &[("Name", 120), ("Qty", 80)]);
        win::move_to(g, 0, 0, 480, 300);
        (host, g)
    }

    fn bar_text(g: HWND) -> String {
        bar(g).and_then(|b| unsafe { wm::GetDlgItem(Some(b), BAR_INFO) }.ok()).map(win::text_of).unwrap_or_default()
    }

    fn bar_enabled(g: HWND, id: i32) -> bool {
        bar(g).and_then(|b| unsafe { wm::GetDlgItem(Some(b), id) }.ok()).is_some_and(|c| unsafe { km::IsWindowEnabled(c) }.as_bool())
    }

    /// The grid's own paging: every row kept, a page shown; the bar's words and buttons; an edit
    /// and a new row on a page kept; sorting sorts every page; the rows a page changed; off again,
    /// every row back.
    #[test]
    fn the_grids_own_pages() {
        let (host, g) = paging_host("PhaiGridPagingHost");
        set_page_size(g, 2);
        let rows: Vec<Vec<String>> = (1..=5).map(|i| vec![format!("r{i}"), (10 - i).to_string()]).collect();
        grid_fill(g, &rows);
        assert_eq!(grid_rows(g), rows[..2].to_vec(), "the first page");
        assert_eq!((page_count(g), total_rows(g)), (3, 5));
        assert_eq!(bar_text(g), "Rows 1-2 of 5");
        assert!(!bar_enabled(g, BAR_PREV) && !bar_enabled(g, BAR_FIRST) && bar_enabled(g, BAR_NEXT));
        set_page(g, 1);
        assert_eq!(grid_rows(g), rows[2..4].to_vec());
        set_cell(g, 0, 0, "changed");
        grid_add(g, &["new", "0"]);
        set_page(g, 2);
        assert_eq!(bar_text(g), "Rows 5-6 of 6", "the new row counted");
        assert!(!bar_enabled(g, BAR_NEXT) && !bar_enabled(g, BAR_LAST));
        let all = grid_all_rows(g);
        assert_eq!(all.len(), 6);
        assert_eq!(all[2][0], "changed", "the edit on page 2 kept");
        assert_eq!(all[4][0], "new", "the new row kept where it was added");
        // Sorted by Qty, every page together.
        sort_by(g, 1, true);
        assert_eq!(page(g), 2, "the page stays");
        set_page(g, 0);
        assert_eq!(grid_rows(g).iter().map(|r| r[1].clone()).collect::<Vec<_>>(), ["0", "5"], "the smallest of all on the first page");
        set_page_size(g, 4);
        assert_eq!(grid_rows(g).len(), 4);
        assert_eq!(page_count(g), 2);
        set_page_size(g, 0);
        assert!(bar(g).is_none(), "the bar gone");
        assert_eq!(grid_rows(g).len(), 6, "every row shown again");
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    /// The paging bar lies under a horizontal scroll bar, inside the grid's rectangle.
    #[test]
    fn the_paging_bar_is_under_the_scroll_bar() {
        let (host, g) = paging_host("PhaiGridDebugHost");
        unsafe { let _ = wm::ShowWindow(host, wm::SW_SHOWNOACTIVATE); let _ = wm::ShowWindow(g, wm::SW_SHOWNOACTIVATE); }
        set_columns(g, &[("a", 200), ("b", 200), ("c", 200), ("d", 200)]);
        let rows: Vec<Vec<String>> = (1..=40).map(|i| vec![i.to_string(); 4]).collect();
        set_page_size(g, 25);
        grid_fill(g, &rows);
        let style = unsafe { wm::GetWindowLongW(g, wm::GWL_STYLE) } as u32;
        let mut wr = RECT::default(); let mut cr = RECT::default(); let mut br = RECT::default();
        unsafe { let _ = wm::GetWindowRect(g, &mut wr); let _ = wm::GetClientRect(g, &mut cr); let _ = wm::GetWindowRect(bar(g).unwrap(), &mut br); }
        let mut sbi = wm::SCROLLBARINFO { cbSize: std::mem::size_of::<wm::SCROLLBARINFO>() as u32, ..Default::default() };
        unsafe { let _ = wm::GetScrollBarInfo(g, wm::OBJID_HSCROLL, &mut sbi); }
        let _ = (wr, cr);
        assert!(style & wm::WS_HSCROLL.0 != 0, "the columns are wider than the grid");
        assert!(br.top >= sbi.rcScrollBar.bottom, "the bar under the scroll bar, not over it: bar {:?}, scroll bar {:?}", (br.top, br.bottom), (sbi.rcScrollBar.top, sbi.rcScrollBar.bottom));
        assert!(br.bottom <= wr.bottom, "the bar inside the grid's own rectangle");
        unsafe { let _ = wm::DestroyWindow(host); }
    }

    /// A tab's page changed hides and shows the grid with the form's drawing off: Windows then
    /// sends WM_SHOWWINDOW before WS_VISIBLE changes (and no WM_WINDOWPOSCHANGED). The bar goes
    /// with the grid all the same - once it stayed hidden on its way back, its picture still on
    /// the screen, and the page numbers could not be clicked.
    #[test]
    fn the_paging_bar_follows_the_grid_when_a_tab_changes() {
        let (host, g) = paging_host("PhaiGridTabHost");
        unsafe {
            let _ = wm::ShowWindow(host, wm::SW_SHOWNOACTIVATE);
            let _ = wm::ShowWindow(g, wm::SW_SHOWNOACTIVATE);
        }
        set_page_size(g, 5);
        let rows: Vec<Vec<String>> = (1..=40).map(|i| vec![i.to_string(), i.to_string()]).collect();
        grid_fill(g, &rows);
        let shown = |c: HWND| unsafe { wm::GetWindowLongW(c, wm::GWL_STYLE) } as u32 & wm::WS_VISIBLE.0 != 0;
        let b = bar(g).unwrap();
        assert!(shown(b));
        win::without_flicker(host, || win::show(g, false));
        assert!(!shown(g) && !shown(b), "another page: the bar hidden with the grid");
        win::without_flicker(host, || win::show(g, true));
        assert!(shown(g) && shown(b), "back: the bar shown with the grid");
        // And what is under a page number is the button, not the grid.
        let two = unsafe { wm::GetDlgItem(Some(b), BAR_PAGES + 1) }.unwrap();
        let mut r = RECT::default();
        unsafe {
            let _ = wm::GetWindowRect(two, &mut r);
        }
        let mut at = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(host, &mut at);
        }
        let mut hit = unsafe { wm::ChildWindowFromPointEx(host, at, wm::CWP_SKIPINVISIBLE) };
        if hit == b {
            let mut inner = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(b, &mut inner);
                hit = wm::ChildWindowFromPointEx(b, inner, wm::CWP_SKIPINVISIBLE);
            }
        }
        assert_eq!(hit, two, "page 2's button is what a click there reaches");
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    /// The bar's page number buttons: their numbers, the page shown not clickable, a click going
    /// to its page; PageButtons 0 leaves only the arrows (and says the page in words).
    #[test]
    fn page_number_buttons() {
        let (host, g) = paging_host("PhaiGridPageButtonsHost");
        set_page_size(g, 1);
        let rows: Vec<Vec<String>> = (1..=40).map(|i| vec![i.to_string(), i.to_string()]).collect();
        grid_fill(g, &rows);
        let b = bar(g).unwrap();
        let numbers = || (0..PAGE_BUTTONS as i32).filter_map(|k| unsafe { wm::GetDlgItem(Some(b), BAR_PAGES + k) }.ok()).filter(|c| unsafe { wm::GetWindowLongW(*c, wm::GWL_STYLE) } as u32 & wm::WS_VISIBLE.0 != 0).map(win::text_of).collect::<Vec<_>>().join(" ");
        assert_eq!(numbers(), "1 2 3 4 5 \u{2026} 40");
        assert!(!bar_enabled(g, BAR_PAGES), "the page shown");
        assert!(bar_enabled(g, BAR_PAGES + 6), "the last page's button");
        unsafe {
            wm::SendMessageW(b, wm::WM_COMMAND, Some(WPARAM((BAR_PAGES + 6) as usize)), None);
        }
        assert_eq!(page(g), 39);
        assert_eq!(numbers(), "1 \u{2026} 36 37 38 39 40");
        assert_eq!(grid_rows(g)[0][0], "40");
        set_page_buttons(g, 0);
        assert_eq!(numbers(), "");
        assert_eq!(bar_text(g), "Rows 40-40 of 40 \u{00B7} page 40 of 40");
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    /// The program's paging: the grid shows the page it is given, the bar the total it is told.
    #[test]
    fn the_programs_pages() {
        let (host, g) = paging_host("PhaiGridProgramPagingHost");
        set_paged_by_program(g, true);
        set_page_size(g, 25);
        let page_rows: Vec<Vec<String>> = (1..=25).map(|i| vec![format!("r{i}"), i.to_string()]).collect();
        grid_fill(g, &page_rows);
        set_total(g, 60);
        assert_eq!(bar_text(g), "Rows 1-25 of 60");
        set_page(g, 2);
        assert_eq!(page(g), 2, "the page asked for");
        grid_fill(g, &page_rows[..10]);
        assert_eq!(bar_text(g), "Rows 51-60 of 60");
        assert_eq!(grid_all_rows(g).len(), 10, "the program's: only the page it gave");
        set_page(g, 9);
        assert_eq!(page(g), 2, "no page past the last");
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    /// The find box sets rows aside, never loses them: a binding's save still sees every row
    /// with its tag, and an empty find gives them back in their first order. Grouping keeps
    /// every row's cells where they were.
    #[test]
    fn finding_sets_rows_aside_and_gives_them_back() {
        win::init();
        extern "system" fn host_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            win::def(h, msg, w, l)
        }
        let class = win::register("PhaiGridFindHost", Some(host_proc), None);
        let host = unsafe { wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, None, None, Some(win::instance()), None).unwrap_or_default() };
        let font = win::font(host, 0, false);
        let g = grid(host, 5, font, &[("Name", 120), ("Status", 80)]);
        let rows: Vec<Vec<String>> = [["Somchai", "Open"], ["Malee", "Paid"], ["Anan", "Paid"]].iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
        grid_fill(g, &rows);
        find(g, "PAID");
        assert_eq!(grid_rows(g).len(), 2, "only the rows found are shown");
        let mut all = grid_tagged_rows(g);
        all.sort();
        assert_eq!(all.iter().map(|(t, _)| *t).collect::<Vec<_>>(), vec![1, 2, 3], "every row is still the grid's");
        find(g, "");
        assert_eq!(grid_rows(g), rows, "all back, in their first order");
        set_column(g, 1, Column { group: true, ..Column::new() });
        assert_eq!(grid_rows(g), rows, "grouping moves no cell");
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    /// A grid keeps its rows itself (a virtual list): rows go in and come out as with any list;
    /// grouped, each group has a heading row, which folds its rows away and back, and is never
    /// one of the rows a program reads, totals or saves.
    #[test]
    fn rows_kept_by_the_grid_and_its_groups() {
        let (host, g) = paging_host("PhaiGridVirtualHost");
        let rows: Vec<Vec<String>> = [["Somchai", "3"], ["Malee", "5"], ["Anan", "3"], ["Dao", "7"]].iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
        grid_fill(g, &rows);
        assert_eq!(grid_rows(g), rows);
        // As any list: what Windows' messages say.
        assert_eq!(win::list_text(g, 1, 0), "Malee");
        set_cell(g, 1, 1, "6");
        assert_eq!(cell(g, 1, 1), "6");
        win::list_add(g, &["Ploy", "1"]);
        assert_eq!(unsafe { wm::SendMessageW(g, cc::LVM_GETITEMCOUNT, None, None).0 }, 5);
        assert_eq!(tag(g, 4), 0, "a new row's tag");
        unsafe {
            wm::SendMessageW(g, cc::LVM_DELETEITEM, Some(WPARAM(4)), None);
        }
        assert_eq!(grid_rows(g).len(), 4);
        set_column(g, 1, Column { summary: Summary::Sum, ..Column::new() });
        assert_eq!(summary_text(g, 1, &column(g, 1)), format!("{} = 19", crate::text::t("Sum")));
        // Grouped by Qty: three headings, the rows under them.
        set_column(g, 1, Column { group: true, summary: Summary::Sum, ..Column::new() });
        let count = unsafe { wm::SendMessageW(g, cc::LVM_GETITEMCOUNT, None, None).0 } as usize;
        assert_eq!(count, 4 + 3);
        assert!(is_group_row(g, 0) && cell(g, 0, 0).ends_with("3 (2)"), "{}", cell(g, 0, 0));
        assert_eq!(grid_rows(g).len(), 4, "headings are not rows");
        assert_eq!(summary_text(g, 1, &column(g, 1)), format!("{} = 19", crate::text::t("Sum")));
        // The first group folded: its heading stays, its rows are kept.
        toggle_group(g, 0);
        assert_eq!(unsafe { wm::SendMessageW(g, cc::LVM_GETITEMCOUNT, None, None).0 } as usize, 2 + 3);
        let mut tags: Vec<usize> = grid_tagged_rows(g).iter().map(|(t, _)| *t).collect();
        tags.sort();
        assert_eq!(tags, vec![1, 2, 3, 4], "folded rows are still the grid's");
        // Sorting keeps the groups, sorting inside them.
        sort_by(g, 0, true);
        assert!(is_group_row(g, 0));
        toggle_group(g, 0);
        assert_eq!(cell(g, 1, 0), "Anan");
        assert_eq!(cell(g, 2, 0), "Somchai");
        // Not grouped any more: no headings.
        set_column(g, 1, Column::new());
        assert_eq!(unsafe { wm::SendMessageW(g, cc::LVM_GETITEMCOUNT, None, None).0 } as usize, 4);
        assert!(!(0..4).any(|r| is_group_row(g, r)));
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    /// Values shown as their column's format says, kept as they are underneath; what does not
    /// fit a format shown as it is.
    #[test]
    fn display_formats() {
        assert_eq!(format_value("n2", "1234.5"), "1,234.50");
        assert_eq!(format_value("n0", "-1234567"), "-1,234,567");
        assert_eq!(format_value("c2", "99"), "฿99.00");
        assert_eq!(format_value("p0", "0.15"), "15%");
        assert_eq!(format_value("d", "2026-11-21"), "21/11/2026");
        assert_eq!(format_value("dt", "2026-11-21 08:30:00"), "21/11/2026 08:30");
        assert_eq!(format_value("n2", "abc"), "abc");
        assert_eq!(format_value("", "x"), "x");
    }

    /// A rule's line read and written back; numbers compared as numbers.
    #[test]
    fn format_rules() {
        let r = Rule::parse("> 1000 back=#ffe4e4 fore=red row").unwrap();
        assert_eq!((r.op.as_str(), r.value.as_str(), r.back.as_str(), r.fore.as_str(), r.row), (">", "1000", "#ffe4e4", "red", true));
        assert_eq!(Rule::parse(&r.text()), Some(r.clone()));
        assert!(r.matches("1,500") && !r.matches("999") && !r.matches("200"));
        let c = Rule::parse("contains \"ส่งแล้ว\" fore=green").unwrap();
        assert!(c.matches("ส่งแล้ววันนี้") && !c.matches("รอส่ง"));
        assert!(Rule::parse("empty back=#eee").unwrap().matches("  "));
        assert!(Rule::parse("between 1 2").is_none() && Rule::parse("> 1 colour=red").is_none());
        assert_eq!(rules(&["= 1 back=#eee", "nonsense"]).len(), 1);
    }

    #[test]
    fn a_double_click_under_the_rows_adds_one_and_enter_keeps_what_is_typed() {
        win::init();
        extern "system" fn host_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            win::def(h, msg, w, l)
        }
        let class = win::register("PhaiGridTestHost", Some(host_proc), None);
        let host = unsafe { wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, None, None, Some(win::instance()), None).unwrap_or_default() };
        let font = win::font(host, 0, false);
        let g = grid(host, 5, font, &[("Name", 120), ("Age", 60)]);
        win::move_to(g, 0, 0, 380, 260);
        grid_add(g, &["Somchai", "40"]);
        unsafe {
            // Far below the one row: a new row, its first cell open for typing.
            wm::SendMessageW(g, wm::WM_LBUTTONDBLCLK, Some(WPARAM(0)), Some(LPARAM((200 << 16) | 20)));
        }
        let e = editor_of(g).expect("a box over the new cell");
        win::set_text(e, "Malee");
        unsafe {
            wm::SendMessageW(e, wm::WM_KEYDOWN, Some(WPARAM(0x0D)), Some(LPARAM(0)));
        }
        assert!(editor_of(g).is_none(), "Enter closes the box");
        assert_eq!(grid_rows(g), vec![vec!["Somchai".to_string(), "40".into()], vec!["Malee".into(), String::new()]]);
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }
}
