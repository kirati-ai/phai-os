use super::*;
use std::cell::Cell;
use std::collections::HashMap;

/// Counts what is drawn: words (with where), fills, and keeps the words.
#[derive(Default)]
struct Count {
    words: Vec<(String, i32, i32)>,
    fills: usize,
    clips: usize,
}

impl Painter for Count {
    fn fill(&mut self, _: Rect, _: u32) {
        self.fills += 1;
    }
    fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
    fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
    fn text(&mut self, s: &str, size: f32, x: i32, y: i32, _: Rgb, b: bool) -> f32 {
        self.words.push((s.to_string(), x, y));
        self.width(s, size, b)
    }
    fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
        edit::plain_stops(s).len().saturating_sub(1) as f32 * 7.0
    }
    fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
    fn clip(&mut self, _: Option<Rect>) {
        self.clips += 1;
    }
}

/// A sheet where every one of its 1,048,576 x 16,384 cells has words (its name), counting how
/// many it was asked for.
struct Full {
    asked: Cell<usize>,
}

impl Cells for Full {
    fn shown(&self, at: At) -> Option<Shown> {
        self.asked.set(self.asked.get() + 1);
        Some(Shown::text(name(at)))
    }
    fn extent(&self) -> At {
        At::new(ROWS - 1, COLS - 1)
    }
}

/// A few cells by place.
#[derive(Default)]
struct Some_ {
    cells: HashMap<At, Shown>,
}

impl Some_ {
    fn with(list: &[(&str, Shown)]) -> Some_ {
        Some_ { cells: list.iter().map(|(n, s)| (parse_name(n).unwrap(), s.clone())).collect() }
    }
}

impl Cells for Some_ {
    fn shown(&self, at: At) -> Option<Shown> {
        self.cells.get(&at).cloned()
    }
    fn extent(&self) -> At {
        self.cells.keys().fold(At::default(), |e, a| At::new(e.row.max(a.row), e.col.max(a.col)))
    }
}

const R: Rect = Rect { x: 10, y: 100, w: 1000, h: 500 };

#[test]
fn names_of_columns_and_cells_at_the_sheet_s_edges() {
    assert_eq!((col_name(0), col_name(25), col_name(26), col_name(701), col_name(702), col_name(COLS - 1)), ("A".into(), "Z".into(), "AA".into(), "ZZ".into(), "AAA".into(), "XFD".into()));
    assert_eq!(name(At::new(ROWS - 1, COLS - 1)), "XFD1048576");
    assert_eq!(parse_name(" xfd1048576 "), Some(At::new(ROWS - 1, COLS - 1)));
    assert_eq!(parse_name("$B$3"), Some(At::new(2, 1)));
    for bad in ["", "A", "1", "A0", "A01", "XFE1", "A1048577", "ก1", "A1B", "AAAA1", "A-1"] {
        assert_eq!(parse_name(bad), None, "{bad}");
    }
    assert_eq!(parse_range("C5:a1"), Some((At::new(0, 0), At::new(4, 2))));
    assert_eq!(parse_range("B2"), Some((At::new(1, 1), At::new(1, 1))));
    assert_eq!(parse_range("A1:"), None);
    // whole columns and rows, as a name box takes them
    assert_eq!(parse_range("d:$B"), Some((At::new(0, 1), At::new(ROWS - 1, 3))));
    assert_eq!(parse_range("7:3"), Some((At::new(2, 0), At::new(6, COLS - 1))));
    assert_eq!(parse_range("XFE:XFE"), None);
    assert_eq!(parse_range("0:3"), None);
    assert_eq!(parse_range("B:3"), None);
}

/// The whole sheet full: only the cells in view are asked for and drawn, at the top and at the
/// very last row and column; the headings say XFD and 1048576 there and nothing past them.
#[test]
fn a_full_sheet_draws_only_the_cells_in_view() {
    let full = Full { asked: Cell::new(0) };
    let mut g = Grid::default();
    let t = Theme::LIGHT;
    for (top, left) in [(0, 0), (500_000, 8_000), (ROWS - 1, COLS - 1), (ROWS - 3, COLS - 2)] {
        g.top = top;
        g.left = left;
        full.asked.set(0);
        let (cols, rows) = (g.cols_in_view(R), g.rows_in_view(R));
        let seen = cols.len() * rows.len();
        assert!((1..=16 * 25).contains(&seen), "{seen} cells in view");
        assert!(cols.iter().all(|(c, _, _)| *c < COLS) && rows.iter().all(|(r, _, _)| *r < ROWS));
        let mut p = Count::default();
        draw_cells(&mut p, R, &g, &full, &t);
        assert_eq!(full.asked.get(), seen, "asked only for the cells in view");
        assert!(p.words.len() <= seen, "{} words for {seen} cells", p.words.len());
        let mut h = Count::default();
        draw(&mut h, R, &g, &t);
        let heads: Vec<&str> = h.words.iter().map(|w| w.0.as_str()).collect();
        assert_eq!(heads.len(), cols.len() + rows.len(), "one heading a column and a row in view");
        assert!(h.fills < 4 * (cols.len() + rows.len()) + 40, "{} fills", h.fills);
        if top == ROWS - 1 {
            assert_eq!(heads, ["XFD", "1048576"]);
            assert_eq!(p.words[0].0, "XFD1048576");
        }
    }
    // a window of the same size at the start: about 15 columns and 24 rows
    g.top = 0;
    g.left = 0;
    assert_eq!((g.cols_in_view(R).len(), g.rows_in_view(R).len()), (15, 24));
}

#[test]
fn keys_move_choose_and_stop_at_the_sheet_s_edges() {
    let cells = Some_::with(&[("B2", Shown::number("1")), ("B3", Shown::number("2")), ("B4", Shown::number("3")), ("B9", Shown::text("ท้าย")), ("F2", Shown::text("ขวา"))]);
    let mut g = Grid::default();
    let k = |g: &mut Grid, k: GridKey, shift: bool, ctrl: bool| g.key(R, k, shift, ctrl, &cells);
    assert_eq!(k(&mut g, GridKey::Up, false, false), Did::Moved);
    assert_eq!(g.active, At::new(0, 0), "A1 stays at the top");
    k(&mut g, GridKey::Left, false, false);
    assert_eq!(g.active, At::new(0, 0));
    k(&mut g, GridKey::Down, false, false);
    k(&mut g, GridKey::Right, false, false);
    assert_eq!(g.active, At::new(1, 1), "B2");
    // Ctrl+Down: the end of the run, then the next filled, then the sheet's last row
    k(&mut g, GridKey::Down, false, true);
    assert_eq!(name(g.active), "B4");
    k(&mut g, GridKey::Down, false, true);
    assert_eq!(name(g.active), "B9");
    k(&mut g, GridKey::Down, false, true);
    assert_eq!(name(g.active), "B1048576");
    assert!(g.top > ROWS - 40, "scrolled to it");
    k(&mut g, GridKey::Down, false, false);
    assert_eq!(name(g.active), "B1048576", "never past the last row");
    // Ctrl+Up from the bottom: straight to the data, not 1,048,567 looks
    k(&mut g, GridKey::Up, false, true);
    assert_eq!(name(g.active), "B9");
    k(&mut g, GridKey::Home, false, true);
    assert_eq!((g.active, g.top, g.left), (At::new(0, 0), 0, 0));
    k(&mut g, GridKey::End, false, true);
    assert_eq!(name(g.active), "F9", "the data's last row and column");
    k(&mut g, GridKey::Right, false, true);
    assert_eq!(name(g.active), "XFD9");
    k(&mut g, GridKey::Right, false, false);
    assert_eq!(name(g.active), "XFD9", "never past XFD");
    k(&mut g, GridKey::Home, false, false);
    assert_eq!(name(g.active), "A9");
    // Shift: the choice grows from the active cell, which stays
    g.go(R, At::new(1, 1));
    k(&mut g, GridKey::Down, true, false);
    k(&mut g, GridKey::Right, true, false);
    assert_eq!((g.active, g.selection()), (At::new(1, 1), (At::new(1, 1), At::new(2, 2))));
    assert!(g.many() && g.chosen(At::new(2, 2)) && !g.chosen(At::new(3, 2)));
    k(&mut g, GridKey::Down, true, true);
    assert_eq!(g.selection(), (At::new(1, 1), At::new(ROWS - 1, 2)), "Ctrl+Shift+Down from the far corner C3: column C is empty, so to its last row");
    // a plain arrow lets the choice go
    k(&mut g, GridKey::Up, false, false);
    assert!(!g.many());
    // Page Down moves by a page and the view with it; Page Up back
    g.go(R, At::new(0, 0));
    let page = g.page_rows(R);
    k(&mut g, GridKey::PageDown, false, false);
    assert_eq!((g.active.row, g.top), (page, page));
    k(&mut g, GridKey::PageUp, false, false);
    assert_eq!((g.active.row, g.top), (0, 0));
    // Tab right, Enter down (to the column Tab began from), Shift with them back
    k(&mut g, GridKey::Tab, false, false);
    assert_eq!(name(g.active), "B1");
    k(&mut g, GridKey::Enter, false, false);
    assert_eq!(name(g.active), "A2");
    k(&mut g, GridKey::Right, false, false);
    k(&mut g, GridKey::Tab, true, false);
    assert_eq!(name(g.active), "A2");
    k(&mut g, GridKey::Enter, true, false);
    assert_eq!(name(g.active), "A1");
    // Ctrl+A: everything
    k(&mut g, GridKey::All, false, false);
    assert_eq!(g.selection(), (At::new(0, 0), At::new(ROWS - 1, COLS - 1)));
    assert!(g.whole_cols() && g.whole_rows());
    assert_eq!(k(&mut g, GridKey::Delete, false, false), Did::Clear);
}

#[test]
fn typing_in_a_cell_thai_too_enter_keeps_escape_gives_up() {
    let cells = Some_::with(&[("A2", Shown::text("เดิม"))]);
    let mut g = Grid::default();
    let k = |g: &mut Grid, key: GridKey| g.key(R, key, false, false, &cells);
    assert_eq!(k(&mut g, GridKey::Char('ส')), Did::Began);
    for c in "วัสดี".chars() {
        assert_eq!(k(&mut g, GridKey::Char(c)), Did::Typed);
    }
    assert_eq!(g.typing(), Some("สวัสดี"));
    // the caret steps over whole letters: ั stays with ว
    k(&mut g, GridKey::Backspace);
    assert_eq!(g.typing(), Some("สวัสด"));
    let did = k(&mut g, GridKey::Enter);
    assert_eq!(did, Did::Commit { at: At::new(0, 0), text: "สวัสด".into() });
    assert_eq!((g.active, g.editing.is_none()), (At::new(1, 0), true), "Enter: kept and down");
    // F2: what the cell holds, the arrows move in it
    assert_eq!(k(&mut g, GridKey::F2), Did::Began);
    assert_eq!(g.typing(), Some("เดิม"));
    k(&mut g, GridKey::Left);
    k(&mut g, GridKey::Char('ๆ'));
    assert_eq!(g.typing(), Some("เดิๆม"), "inserted before the last letter");
    assert_eq!(g.active, At::new(1, 0), "F2's arrows do not move the cell");
    assert_eq!(k(&mut g, GridKey::Escape), Did::Cancelled);
    assert_eq!((g.typing(), g.active), (None, At::new(1, 0)));
    // typed by a letter: an arrow keeps it and moves
    k(&mut g, GridKey::Char('5'));
    assert_eq!(k(&mut g, GridKey::Right), Did::Commit { at: At::new(1, 0), text: "5".into() });
    assert_eq!(g.active, At::new(1, 1));
    // Backspace on a cell: typing begins with nothing
    assert_eq!(k(&mut g, GridKey::Backspace), Did::Began);
    assert_eq!(g.typing(), Some(""));
    // Tab keeps it and goes right
    assert_eq!(k(&mut g, GridKey::Tab), Did::Commit { at: At::new(1, 1), text: String::new() });
    assert_eq!(g.active, At::new(1, 2));
}

#[test]
fn tab_then_enter_goes_on_from_where_tab_began() {
    let cells = NoCells;
    let mut g = Grid::default();
    let k = |g: &mut Grid, key: GridKey| g.key(R, key, false, false, &cells);
    // B1: typed, Tab, typed, Tab, typed, Enter: B2, as a spreadsheet's data entry
    g.go(R, At::new(0, 1));
    for key in [GridKey::Char('ก'), GridKey::Tab, GridKey::Char('1'), GridKey::Tab, GridKey::Char('2')] {
        k(&mut g, key);
    }
    assert_eq!(g.active, At::new(0, 3));
    assert_eq!(k(&mut g, GridKey::Enter), Did::Commit { at: At::new(0, 3), text: "2".into() });
    assert_eq!(g.active, At::new(1, 1), "back to the column Tab began from");
    // Tab without typing, then Enter: the same
    k(&mut g, GridKey::Tab);
    k(&mut g, GridKey::Tab);
    k(&mut g, GridKey::Enter);
    assert_eq!(g.active, At::new(2, 1));
    // an arrow forgets it: Enter goes straight down
    k(&mut g, GridKey::Tab);
    k(&mut g, GridKey::Right);
    k(&mut g, GridKey::Enter);
    assert_eq!(g.active, At::new(3, 3));
    // and so does a press on a cell
    k(&mut g, GridKey::Tab);
    let c = g.cell_rect(R, At::new(3, 5)).unwrap();
    g.press(R, c.x + 3, c.y + 3, false, &cells);
    g.release();
    k(&mut g, GridKey::Enter);
    assert_eq!(g.active, At::new(4, 5));
}

#[test]
fn the_pointer_chooses_cells_headings_and_sizes_columns() {
    let cells = NoCells;
    let mut g = Grid::default();
    let c = g.cells_rect(R);
    let b3 = g.cell_rect(R, At::new(2, 1)).unwrap();
    assert_eq!(g.press(R, b3.x + 5, b3.y + 5, false, &cells), Did::Moved);
    assert_eq!(g.active, At::new(2, 1));
    // a drag to D6
    let d6 = g.cell_rect(R, At::new(5, 3)).unwrap();
    assert_eq!(g.drag_to(R, d6.x + 5, d6.y + 5), Did::Moved);
    assert_eq!((g.active, g.selection()), (At::new(2, 1), (At::new(2, 1), At::new(5, 3))));
    // past the bottom edge: the view moves down a row at a time
    g.drag_to(R, d6.x + 5, c.bottom() + 30);
    assert_eq!(g.top, 1);
    assert!(g.release());
    // Shift+press: from the active cell to there
    g.go(R, At::new(0, 0));
    let a1 = g.cell_rect(R, At::new(0, 0)).unwrap();
    g.press(R, a1.x + a1.w * 2 + 5, a1.y + a1.h * 3 + 5, true, &cells);
    assert_eq!(g.selection(), (At::new(0, 0), At::new(3, 2)));
    g.release();
    // a column's heading: the whole column; a row's: the whole row; the corner: all
    g.press(R, a1.x + a1.w + 10, R.y + 5, false, &cells);
    assert_eq!(g.selection(), (At::new(0, 1), At::new(ROWS - 1, 1)));
    assert!(g.whole_cols() && !g.whole_rows());
    g.release();
    g.press(R, R.x + 5, a1.y + a1.h + 5, false, &cells);
    assert_eq!(g.selection(), (At::new(1, 0), At::new(1, COLS - 1)));
    g.release();
    g.press(R, R.x + 2, R.y + 2, false, &cells);
    assert_eq!(g.selection(), (At::new(0, 0), At::new(ROWS - 1, COLS - 1)));
    g.release();
    // a column's right edge dragged: its width; far past the limit: the widest a column may be
    let edge = a1.right() - 1;
    assert_eq!(g.hit(R, edge, R.y + 5), Part::ColEdge(0));
    assert_eq!(cursor(g.hit(R, edge, R.y + 5)), crate::Cursor::ColResize);
    g.press(R, edge, R.y + 5, false, &cells);
    assert_eq!(g.drag_to(R, edge + 36, R.y + 5), Did::Sized);
    assert_eq!(g.width(0), COL_W + 36);
    g.drag_to(R, edge + 1_000_000, R.y + 5);
    assert_eq!(g.width(0), MAX_W);
    g.drag_to(R, edge - 10_000, R.y + 5);
    assert_eq!(g.width(0), 0, "dragged to nothing: hidden");
    g.release();
    assert_eq!(g.cols_in_view(R)[0].0, 1, "a hidden column is passed");
    // a row's edge
    let row_edge = a1.bottom() - 1;
    g.set_width(0, COL_W);
    assert_eq!(g.hit(R, R.x + 5, row_edge), Part::RowEdge(0));
    g.press(R, R.x + 5, row_edge, false, &cells);
    g.drag_to(R, R.x + 5, row_edge + 20);
    g.release();
    assert_eq!(g.height(0), ROW_H + 20);
    // a second press soon after on the same cell types in it with what it holds
    let full = Some_::with(&[("C3", Shown::text("ค่า"))]);
    let c3 = g.cell_rect(R, At::new(2, 2)).unwrap();
    g.press(R, c3.x + 4, c3.y + 4, false, &full);
    g.release();
    assert_eq!(g.press(R, c3.x + 4, c3.y + 4, false, &full), Did::Began);
    assert_eq!(g.typing(), Some("ค่า"));
    // a press on another cell while typing keeps what was typed first
    let d3 = g.cell_rect(R, At::new(2, 3)).unwrap();
    assert_eq!(g.press(R, d3.x + 4, d3.y + 4, false, &full), Did::Commit { at: At::new(2, 2), text: "ค่า".into() });
    assert_eq!(g.active, At::new(2, 3));
}

#[test]
fn wheel_and_bars_scroll_to_the_end_and_no_further() {
    let mut g = Grid { extent: At::new(99_999, 9), ..Grid::default() };
    g.wheel(2);
    assert_eq!(g.top, 6);
    g.wheel(-100);
    assert_eq!(g.top, 0);
    g.wheel(i32::MAX / 4);
    assert_eq!(g.top, ROWS - 1, "the last row at the top at most");
    g.top = 0;
    // the thumb dragged to the track's foot: the data's end in view
    let t = g.vthumb(R);
    let bar = g.vbar(R);
    assert_eq!(g.hit(R, t.x + 2, t.y + 2), Part::VThumb);
    g.press(R, t.x + 2, t.y + 2, false, &NoCells);
    assert_eq!(g.drag_to(R, t.x + 2, t.y + 2 + bar.h), Did::Scrolled);
    g.release();
    assert!(g.top >= 99_999 && g.top < 99_999 + 2 * g.page_rows(R), "{}", g.top);
    // the track below the thumb: a page down
    g.top = 0;
    let t = g.vthumb(R);
    assert_eq!(g.hit(R, t.x + 2, t.bottom() + 5), Part::VTrack(true));
    g.press(R, t.x + 2, t.bottom() + 5, false, &NoCells);
    assert_eq!(g.top, g.page_rows(R));
    // the horizontal bar reaches XFD
    let h = g.hthumb(R);
    g.press(R, h.x + 2, h.y + 2, false, &NoCells);
    g.drag_to(R, h.x + 2 + 100_000, h.y + 2);
    g.release();
    assert!(g.left < COLS);
    // a column wider than the view: it shows from its start, and the next one is reached
    let mut g = Grid::default();
    g.set_width(1, MAX_W);
    g.go(R, At::new(0, 1));
    assert_eq!(g.left, 1);
    assert_eq!(g.cols_in_view(R).len(), 1);
    g.key(R, GridKey::Right, false, false, &NoCells);
    assert_eq!((g.active.col, g.left), (2, 2));
    // many hidden columns: at most SCAN looks, never a hang
    let mut g = Grid::default();
    for c in 0..2000 {
        g.set_width(c, 0);
    }
    assert_eq!(g.cols_in_view(R)[0].0, 2000);
}

#[test]
fn words_run_over_empty_cells_and_numbers_too_wide_show_hashes() {
    let long = "รายงานยอดขายประจำปีของบริษัทไผ่";
    let cells = Some_::with(&[("A1", Shown::text(long)), ("A2", Shown::text(long)), ("C2", Shown::number("7")), ("A3", Shown::number("1234567890123")), ("B4", Shown { text: "กลาง".into(), align: Align::Center, ..Shown::default() })]);
    let g = Grid::default();
    let mut p = Count::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    let words: Vec<&str> = p.words.iter().map(|w| w.0.as_str()).collect();
    assert!(words.contains(&long), "the long words drawn whole (cut only by the clip)");
    assert!(words.iter().any(|w| w.chars().all(|c| c == '#') && !w.is_empty()), "a number too wide: #s: {words:?}");
    assert!(!words.contains(&"1234567890123"));
    assert!(words.contains(&"7") && words.contains(&"กลาง"));
    // the number at the right of its cell, words at the left
    let c2 = g.cell_rect(R, At::new(1, 2)).unwrap();
    let seven = p.words.iter().find(|w| w.0 == "7").unwrap();
    assert!(seven.1 > c2.x + c2.w / 2 && seven.1 < c2.right());
    let a1 = g.cell_rect(R, At::new(0, 0)).unwrap();
    assert_eq!(p.words.iter().find(|w| w.0 == long).unwrap().1, a1.x + 3);
}

#[test]
fn the_form_gives_a_sheet_the_wheel_presses_and_its_drawing() {
    let ctl = |kind, id: &'static str, class: &'static str, bounds| Control { kind, id, text: "", bounds, anchor: crate::LEFT | crate::TOP | crate::RIGHT | crate::BOTTOM, class, image: "", font_size: 0, bold: false, on_click: "" };
    let controls = [ctl(Kind::Edit, "formula", "", [0, 0, 600, 24]), ctl(Kind::Panel, "grid", "sheet", [0, 30, 800, 500])];
    let form = Form { name: "Plong", title: "ปล้องไผ่", size: [800, 530], controls: &controls };
    let area = Rect::new(0, 0, 800, 530);
    let mut live = Live { focus: Some("formula".into()), ..Live::default() };
    let r = form.grid_rect(area, &live, "grid").unwrap();
    let g = Grid::default();
    let b2 = g.cell_rect(r, At::new(1, 1)).unwrap();
    let (c, did) = form.press_grid(area, &mut live, b2.x + 3, b2.y + 3, false, &NoCells).unwrap();
    assert_eq!((c.id, did, live.focus.as_deref()), ("grid", Did::Moved, Some("grid")));
    assert_eq!(live.grids["grid"].active, At::new(1, 1));
    let d4 = g.cell_rect(r, At::new(3, 3)).unwrap();
    assert_eq!(form.drag_grid(area, &mut live, d4.x + 3, d4.y + 3).map(|x| x.1), Some(Did::Moved));
    assert!(form.release_grid(&mut live));
    assert_eq!(form.drag_grid(area, &mut live, 5, 5), None, "nothing held");
    // Tab is the grid's, not the form's
    assert!(!form.tab(&mut live, false));
    assert_eq!(form.grid_key(area, &mut live, "grid", GridKey::Tab, false, false, &NoCells), Did::Moved);
    assert_eq!(live.grids["grid"].active, At::new(1, 2));
    // the wheel over it scrolls it; over the formula bar it does not
    assert!(form.scroll(area, &mut live, 300, 300, 2));
    assert_eq!(live.grids["grid"].top, 6);
    assert!(!form.scroll(area, &mut live, 300, 10, 2));
    // the form draws its headings; the program its cells; the box typed in lies over
    let mut p = Count::default();
    crate::draw(&mut p, &form, area, &live, None);
    assert!(p.words.iter().any(|w| w.0 == "A") && p.words.iter().any(|w| w.0 == "7"), "column A, row 7 (scrolled by 6)");
    for c in "พิมพ์".chars() {
        form.grid_key(area, &mut live, "grid", GridKey::Char(c), false, false, &NoCells);
    }
    assert_eq!(live.grids["grid"].top, 1, "typing brings the active cell (C2) into view");
    let mut p = Count::default();
    crate::draw_over(&mut p, &form, area, &live, None);
    assert!(p.words.iter().any(|w| w.0 == "พิมพ์"));
    let cells = Some_::with(&[("A2", Shown::text("สอง"))]);
    let mut p = Count::default();
    form.draw_grid_cells(&mut p, area, &live, "grid", &cells);
    assert_eq!(p.words.iter().map(|w| w.0.as_str()).collect::<Vec<_>>(), ["สอง"]);
    assert_eq!(form.grid_hit(area, &live, b2.x + 3, b2.y + 3).map(|h| h.1), Some(Part::Cell(At::new(2, 1))));
}

/// Keeps every fill with its colour and every word with its face, size and slant.
#[derive(Default)]
struct Looks {
    fills: Vec<(Rect, u32)>,
    words: Vec<(String, i32, i32, Option<String>, f32, bool)>,
}

impl Painter for Looks {
    fn fill(&mut self, r: Rect, c: u32) {
        self.fills.push((r, c));
    }
    fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
    fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
    fn text(&mut self, s: &str, size: f32, x: i32, y: i32, _: Rgb, b: bool) -> f32 {
        self.words.push((s.to_string(), x, y, None, size, false));
        self.width(s, size, b)
    }
    fn text_styled(&mut self, face: Option<&str>, s: &str, size: f32, x: i32, y: i32, _: Rgb, b: bool, italic: bool) -> f32 {
        self.words.push((s.to_string(), x, y, face.map(str::to_string), size, italic));
        self.width(s, size, b)
    }
    fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
        edit::plain_stops(s).len().saturating_sub(1) as f32 * size * 0.5
    }
    fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
}

#[test]
fn a_cell_s_face_size_slant_lines_and_borders_are_drawn() {
    let red: Rgb = (255, 0, 0);
    let blue: Rgb = (0, 0, 255);
    let a1 = Shown { face: Some("Tahoma".into()), size: Some(20.0), italic: true, underline: true, color: Some(blue), ..Shown::text("ไผ่") };
    let thick = Lines { bottom: Some(Line::new(3, red)), top: Some(Line { double: true, ..Line::new(1, red) }), ..Lines::default() };
    let b3 = Shown { border: thick, strike: true, ..Shown::text("เส้น") };
    let cells = Some_::with(&[("A1", a1), ("B3", b3)]);
    let g = Grid::default();
    let mut p = Looks::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    let w = p.words.iter().find(|w| w.0 == "ไผ่").unwrap();
    assert_eq!((w.3.as_deref(), w.4, w.5), (Some("Tahoma"), 20.0, true), "its face, size and slant");
    // the underline: a line in the words' colour just under them, as wide as they are
    let ink = solid(blue);
    assert!(p.fills.iter().any(|(r, c)| *c == ink && r.y > w.2 && r.y <= w.2 + 4 && r.x == w.1 && r.w == 20), "underline: {:?}", p.fills);
    let s = p.words.iter().find(|w| w.0 == "เส้น").unwrap();
    assert!(p.fills.iter().any(|(r, c)| *c == solid(INK) && r.y < s.2 && r.y > s.2 - 11 && r.x == s.1), "strike through the words");
    // the border: a thick line 3 pixels high at the cell's foot, two thin ones at its top
    let c = g.cell_rect(R, At::new(2, 1)).unwrap();
    let reds: Vec<Rect> = p.fills.iter().filter(|(_, k)| *k == solid(red)).map(|(r, _)| *r).collect();
    assert!(reds.iter().any(|r| r.h == 3 && (r.y..r.y + 3).contains(&(c.bottom() - 1)) && r.w >= c.w), "thick foot: {reds:?}");
    assert_eq!(reds.iter().filter(|r| r.h == 1 && (r.y - (c.y - 1)).abs() <= 1).count(), 2, "double top: two lines");
}

#[test]
fn wrapped_words_stay_in_their_cell_on_more_than_one_line() {
    let long = "รายงานยอดขายประจำปี ของบริษัทไผ่ ทั้งสี่ไตรมาส";
    let tall = Shown { wrap: true, valign: VAlign::Top, ..Shown::text(long) };
    let cells = Some_::with(&[("A1", tall)]);
    let mut g = Grid::default();
    g.set_height(0, 120);
    let mut p = Looks::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    let a1 = g.cell_rect(R, At::new(0, 0)).unwrap();
    assert!(p.words.len() > 1, "broken in lines: {:?}", p.words);
    let mut ys: Vec<i32> = p.words.iter().map(|w| w.2).collect();
    ys.dedup();
    assert_eq!(ys.len(), p.words.len(), "each line lower than the one before");
    for w in &p.words {
        let width = edit::plain_stops(&w.0).len().saturating_sub(1) as i32 * 6;
        assert!(w.1 >= a1.x && w.1 + width <= a1.right(), "{} inside A1", w.0);
        assert!(w.2 > a1.y && w.2 - 14 < a1.bottom(), "{} inside A1 up and down (a last line cut by the clip): {a1:?} {:?}", w.0, p.words);
    }
}

#[test]
fn a_merged_range_is_drawn_once_chosen_whole_and_passed_over() {
    let cells = Some_::with(&[("B2", Shown { align: Align::Center, ..Shown::text("รวม") }), ("C2", Shown::text("ซ่อน")), ("F2", Shown::text("ขวา"))]);
    let mut g = Grid::default();
    g.merges.push((At::new(1, 1), At::new(2, 3)));
    let mut p = Looks::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    let words: Vec<&str> = p.words.iter().map(|w| w.0.as_str()).collect();
    assert_eq!(words.iter().filter(|w| **w == "รวม").count(), 1);
    assert!(!words.contains(&"ซ่อน"), "a cell under a merge is not drawn");
    let m = merge_rect(R, &g, At::new(1, 1), At::new(2, 3)).unwrap();
    assert_eq!((m.w, m.h), (g.col_w * 3, g.row_h * 2));
    let w = p.words.iter().find(|w| w.0 == "รวม").unwrap();
    assert!((w.1 + 11 - (m.x + m.w / 2)).abs() <= 2, "centred across the range");
    // a press, a move or a choice into it takes all of it
    g.go(R, At::new(2, 2));
    assert_eq!(g.active, At::new(1, 1), "C3 is B2's");
    assert_eq!(g.selection(), (At::new(1, 1), At::new(2, 3)));
    g.go(R, At::new(1, 0));
    g.key(R, GridKey::Right, false, false, &cells);
    assert_eq!((g.active, g.selection()), (At::new(1, 1), (At::new(1, 1), At::new(2, 3))));
    g.key(R, GridKey::Right, false, false, &cells);
    assert_eq!(name(g.active), "E2", "Right steps out past D2");
    g.go(R, At::new(1, 1));
    g.key(R, GridKey::Down, false, false, &cells);
    assert_eq!(name(g.active), "B4", "Down steps out past row 3");
    // choosing A1:B2 grows to hold the merge
    g.choose(R, At::new(0, 0), At::new(1, 1));
    assert_eq!(g.selection(), (At::new(0, 0), At::new(2, 3)));
    // the box drawn over it is the range's
    assert_eq!(g.area_rect(R, At::new(2, 3)), Some(m));
    // its edges take the borders of the cells along them: B2's top, D2's right, B3's bottom
    let red: Rgb = (200, 0, 0);
    let side = |l: Lines| Shown { border: l, ..Shown::default() };
    let line = Some(Line::new(2, red));
    let cells = Some_::with(&[
        ("B2", Shown { border: Lines { top: line, ..Lines::default() }, ..Shown::text("รวม") }),
        ("D2", side(Lines { right: line, ..Lines::default() })),
        ("B3", side(Lines { bottom: line, ..Lines::default() })),
    ]);
    let mut p = Looks::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    let reds: Vec<Rect> = p.fills.iter().filter(|(_, c)| *c == solid(red)).map(|(r, _)| *r).collect();
    assert_eq!(reds.len(), 3, "{reds:?}");
    assert!(reds.iter().any(|r| r.w == 2 && (r.x - (m.right() - 1)).abs() <= 1 && r.h >= m.h), "right edge: {reds:?}");
    assert!(reds.iter().any(|r| r.h == 2 && (r.y - (m.bottom() - 1)).abs() <= 1 && r.w >= m.w), "bottom edge: {reds:?}");
}

#[test]
fn frozen_rows_and_columns_stay_in_view_as_the_rest_scrolls() {
    let mut g = Grid::default();
    g.freeze(2, 1);
    g.wheel(40);
    let rows = g.rows_in_view(R);
    let cols = g.cols_in_view(R);
    assert_eq!(rows.iter().take(3).map(|r| r.0).collect::<Vec<_>>()[..2], [0, 1], "rows 1 and 2 first");
    assert!(rows[2].0 >= 2 && g.top >= 2, "then the rest from where it scrolled");
    assert_eq!(rows[1].1 + rows[1].2, rows[2].1, "no gap at the freeze");
    assert_eq!(cols[0].0, 0);
    g.left = 50;
    let cols = g.cols_in_view(R);
    assert_eq!((cols[0].0, cols[1].0), (0, 50));
    // going to a frozen cell does not scroll; going back up stops at the freeze
    let (top, left) = (g.top, g.left);
    g.go(R, At::new(0, 0));
    assert_eq!((g.top, g.left), (top, left));
    g.wheel(-1000);
    assert_eq!(g.top, 2, "never scrolled into the frozen rows");
    g.freeze(0, 0);
    g.wheel(-1000);
    assert_eq!((g.frozen, g.top), (At::default(), 0));
    // a freeze far down the sheet is kept within it
    g.freeze(u32::MAX, u32::MAX);
    assert!(g.frozen.row < g.rows && g.frozen.col < g.cols);
}

#[test]
fn a_merge_over_the_whole_view_asks_for_one_cell_and_many_merges_stay_quick() {
    let cells = Full { asked: Cell::new(0) };
    let mut g = Grid::default();
    g.merges.push((At::new(0, 0), At::new(ROWS - 1, COLS - 1)));
    let mut p = Count::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    assert_eq!(cells.asked.get(), 3, "the range's first cell (and its top right and bottom left ones, for the borders along them)");
    assert_eq!(p.words.iter().filter(|w| w.0 == "A1").count(), 1);
    // ten thousand merges of two cells each down column A: a frame and a move stay quick
    g.merges = (0..10_000).map(|i| (At::new(i * 2, 0), At::new(i * 2 + 1, 0))).collect();
    g.top = 9_000;
    let t = std::time::Instant::now();
    let mut p = Count::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    g.go(R, At::new(9_001, 0));
    g.key(R, GridKey::Down, false, false, &cells);
    assert_eq!(g.active, At::new(9_002, 0));
    assert!(t.elapsed().as_millis() < 500, "{:?}", t.elapsed());
}

#[test]
fn filter_buttons_sit_in_the_header_row_and_a_press_names_the_column() {
    let mut g = Grid { filter: Some(Filter { row: 1, first: 0, last: 3, end: 50, ..Filter::default() }), ..Grid::default() };
    // a button in B2, at the cell's right; a press there gives the column and where it is
    let b2 = g.cell_rect(R, At::new(1, 1)).unwrap();
    let b = g.filter_button(R, 1).unwrap();
    assert!(b.right() <= b2.right() && b.x > b2.x + b2.w / 2 && b.bottom() <= b2.bottom());
    assert_eq!(g.hit(R, b.x + 2, b.y + 2), Part::Filter(At::new(1, 1)));
    assert_eq!(g.press(R, b.x + 2, b.y + 2, false, &NoCells), Did::FilterButton { row: 1, col: 1, at: b });
    assert_eq!(g.active, At::new(0, 0), "a button press chooses nothing");
    // the cell's left part is the cell; E2 (past the last column) and B3 have no button
    assert_eq!(g.hit(R, b2.x + 3, b2.y + 3), Part::Cell(At::new(1, 1)));
    assert_eq!(g.filter_button(R, 4), None);
    let b3 = g.cell_rect(R, At::new(2, 1)).unwrap();
    assert_eq!(g.hit(R, b.x + 2, b3.y + b.y - b2.y + 2), Part::Cell(At::new(2, 1)));
    // drawn only in view: a filter over every column draws the few in view
    g.filter = Some(Filter { row: 1, first: 0, last: COLS - 1, end: ROWS - 1, on: [2u32].into_iter().collect(), sorted: Some((1, true)) });
    let mut p = Count::default();
    draw_over(&mut p, R, &g, true, 0.0, &Theme::LIGHT);
    assert!(p.fills < 2000, "{} fills", p.fills);
    // filtered rows' numbers are blue; the header row scrolled away: no buttons, no hit
    g.top = 10;
    assert_eq!(g.filter_button(R, 1), None);
}

#[test]
fn tables_have_their_own_filter_rows_and_a_press_names_the_row() {
    // the sheet's filter on row 2 and two tables' header rows (row 5, columns B:C; row 9, D:E)
    let mut g = Grid { filter: Some(Filter { row: 1, first: 0, last: 1, end: 3, ..Filter::default() }), ..Grid::default() };
    g.filters = vec![Filter { row: 4, first: 1, last: 2, end: 7, ..Filter::default() }, Filter { row: 8, first: 3, last: 4, end: 12, on: [4u32].into_iter().collect(), ..Filter::default() }];
    for (row, col) in [(1, 0), (4, 2), (8, 3)] {
        let b = g.filter_button_at(R, At::new(row, col)).unwrap();
        assert_eq!(g.hit(R, b.x + 2, b.y + 2), Part::Filter(At::new(row, col)));
        assert_eq!(g.press(R, b.x + 2, b.y + 2, false, &NoCells), Did::FilterButton { row, col, at: b });
    }
    // no button outside a header row or its columns
    assert_eq!(g.filter_button_at(R, At::new(4, 3)), None);
    assert_eq!(g.filter_button_at(R, At::new(5, 1)), None);
    assert_eq!(g.filter_of(At::new(8, 4)).map(|f| f.end), Some(12));
    // a thousand tables: only the rows in view draw buttons
    g.filters = (0..1000u32).map(|k| Filter { row: k * 30, first: 0, last: 5, end: k * 30 + 20, ..Filter::default() }).collect();
    let mut p = Count::default();
    draw_over(&mut p, R, &g, true, 0.0, &Theme::LIGHT);
    assert!(p.fills < 2000, "{} fills", p.fills);
}

#[test]
fn copied_cells_are_framed_by_marching_dashes_cut_to_the_view() {
    let mut g = Grid { copied: Some((At::new(1, 1), At::new(3, 2))), ..Grid::default() };
    let mut a = Count::default();
    draw_over(&mut a, R, &g, true, 0.0, &Theme::LIGHT);
    let mut none = Count::default();
    g.copied = None;
    draw_over(&mut none, R, &g, true, 0.0, &Theme::LIGHT);
    assert!(a.fills > none.fills + 8, "the frame is drawn: {} against {}", a.fills, none.fills);
    // a whole column copied: the frame is the view's height, not a million rows' dashes
    g.copied = Some((At::new(0, 1), At::new(ROWS - 1, 1)));
    let mut whole = Count::default();
    draw_over(&mut whole, R, &g, true, 0.7, &Theme::LIGHT);
    assert!(whole.fills < none.fills + 600, "{} fills", whole.fills);
}

#[test]
fn the_fill_handle_drags_a_fill_down_across_or_back_to_clear() {
    // the cases of where the fill reaches
    let (a, b) = (At::new(1, 1), At::new(2, 2));
    assert_eq!(fill_target(a, b, At::new(9, 3)), (a, At::new(9, 2)), "down (further down than right)");
    assert_eq!(fill_target(a, b, At::new(3, 8)), (a, At::new(2, 8)), "right");
    assert_eq!(fill_target(a, b, At::new(0, 1)), (At::new(0, 1), b), "up");
    assert_eq!(fill_target(a, b, At::new(2, 0)), (At::new(1, 0), b), "left");
    assert_eq!(fill_target(a, b, At::new(1, 2)), (a, At::new(1, 2)), "back inside: the last row to clear");
    assert_eq!(fill_target(a, b, b), (a, b));
    // the handle at the corner of B2:C3, pressed and dragged to C7, let go
    let mut g = Grid::default();
    g.choose(R, a, b);
    let h = g.fill_handle(R).unwrap();
    assert_eq!(g.hit(R, h.x + 3, h.y + 3), Part::Fill);
    assert_eq!(cursor(Part::Fill), crate::Cursor::Crosshair);
    g.press(R, h.x + 3, h.y + 3, false, &NoCells);
    let c7 = g.cell_rect(R, At::new(6, 2)).unwrap();
    assert_eq!(g.drag_to(R, c7.x + 3, c7.y + 3), Did::Moved);
    assert_eq!(g.fill, Some((a, At::new(6, 2))));
    let mut p = Count::default();
    draw_over(&mut p, R, &g, true, 0.0, &Theme::LIGHT);
    assert!(g.release());
    assert_eq!(g.take_fill(), Some(((a, b), (a, At::new(6, 2)))));
    assert_eq!(g.take_fill(), None, "taken once");
    assert_eq!(g.selection(), (a, b), "the program chooses what it filled");
    // a press and let go on the handle without moving: nothing to fill
    g.press(R, h.x + 3, h.y + 3, false, &NoCells);
    g.release();
    assert_eq!(g.take_fill(), None);
    // dragged past the bottom: the view moves on, never past the sheet
    g.go(R, At::new(ROWS - 2, 0));
    let h = g.fill_handle(R).unwrap();
    g.press(R, h.x + 3, h.y + 3, false, &NoCells);
    let c = g.cells_rect(R);
    for _ in 0..5 {
        g.drag_to(R, h.x, c.bottom() + 40);
    }
    g.release();
    assert_eq!(g.take_fill(), Some(((At::new(ROWS - 2, 0), At::new(ROWS - 2, 0)), (At::new(ROWS - 2, 0), At::new(ROWS - 1, 0)))));
    // typing: no handle
    g.begin("x", true);
    assert_ne!(g.hit(R, h.x + 3, h.y + 3), Part::Fill);
}

#[test]
fn zoom_draws_sizes_and_words_bigger_and_keeps_the_program_s_sizes() {
    let mut g = Grid::default();
    g.set_width(1, 100);
    g.set_height(2, 0);
    let (w0, cols0) = (g.width(1), g.cols_in_view(R).len());
    assert!(g.set_zoom(R, 200));
    assert_eq!((g.width(0), g.width(1), g.own_width(1), g.height(0), g.height(2)), (128, 200, 100, 40, 0), "hidden stays hidden");
    assert!(g.cols_in_view(R).len() < cols0);
    assert_eq!(g.span_px(0, 3, false), 128 + 200 + 128);
    assert_eq!(g.span_px(0, 1_000_000, true), (1_000_000 - 1) * 40, "a million rows summed, not walked");
    // words twice the size
    let cells = Some_::with(&[("A1", Shown::text("ไผ่"))]);
    let mut p = Sizes::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    assert_eq!(p.sizes, vec![cell_size() * 2.0]);
    // a column's edge dragged at 200 %: the width kept is at 100 %
    let a1 = g.cell_rect(R, At::new(0, 0)).unwrap();
    g.press(R, a1.right() - 1, R.y + 5, false, &NoCells);
    g.drag_to(R, a1.right() - 1 + 40, R.y + 5);
    g.release();
    assert_eq!(g.own_width(0), 64 + 20);
    // the limits, Ctrl+wheel, the active cell kept in view
    g.go(R, At::new(500, 30));
    assert!(!g.set_zoom(R, 200));
    assert!(g.zoom_by(R, -100));
    assert_eq!(g.zoom, ZOOM_MAX);
    assert!(g.zoom_by(R, 100));
    assert_eq!(g.zoom, ZOOM_MIN);
    assert!(g.cell_rect(R, At::new(500, 30)).is_some());
    g.set_zoom(R, 100);
    assert_eq!(g.width(1), w0);
}

#[test]
fn the_form_zooms_a_grid_with_ctrl_and_the_wheel() {
    let ctl = |kind, id: &'static str, class: &'static str, bounds| Control { kind, id, text: "", bounds, anchor: crate::LEFT | crate::TOP | crate::RIGHT | crate::BOTTOM, class, image: "", font_size: 0, bold: false, on_click: "" };
    let controls = [ctl(Kind::Edit, "formula", "", [0, 0, 600, 24]), ctl(Kind::Panel, "grid", "sheet", [0, 30, 800, 500])];
    let form = Form { name: "Plong", title: "ปล้องไผ่", size: [800, 530], controls: &controls };
    let area = Rect::new(0, 0, 800, 530);
    let mut live = Live::default();
    assert!(form.zoom_grid(area, &mut live, 300, 300, -2));
    assert_eq!(live.grids["grid"].zoom, 120);
    assert!(!form.zoom_grid(area, &mut live, 300, 10, -2), "over the formula bar");
}

/// Keeps the sizes words are drawn at.
#[derive(Default)]
struct Sizes {
    sizes: Vec<f32>,
}

impl Painter for Sizes {
    fn fill(&mut self, _: Rect, _: u32) {}
    fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
    fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
    fn text(&mut self, _: &str, size: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
        self.sizes.push(size);
        0.0
    }
    fn width(&mut self, _: &str, _: f32, _: bool) -> f32 {
        7.0
    }
    fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
}

/// Keeps fills, words, and each `round` with how many of its pixels were painted.
#[derive(Default)]
struct Marks {
    fills: Vec<(Rect, u32)>,
    rounds: Vec<(Rect, usize)>,
    words: Vec<(String, i32)>,
}

impl Painter for Marks {
    fn fill(&mut self, r: Rect, c: u32) {
        self.fills.push((r, c));
    }
    fn round(&mut self, r: Rect, _: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
        let mut n = 0;
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                if paint(x, y, -1.0) >> 24 > 0 {
                    n += 1;
                }
            }
        }
        self.rounds.push((r, n));
    }
    fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
    fn text(&mut self, s: &str, size: f32, x: i32, _: i32, _: Rgb, b: bool) -> f32 {
        self.words.push((s.to_string(), x));
        self.width(s, size, b)
    }
    fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
        edit::plain_stops(s).len().saturating_sub(1) as f32 * 7.0
    }
    fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
}

#[test]
fn data_bars_and_icons_are_drawn_in_their_cells_and_the_words_make_room() {
    let green: Rgb = (99, 190, 123);
    let solid_bar = Bar { from: 0.0, to: 0.5, color: green, gradient: false, border: None, axis: None };
    let fading = Bar { from: 0.0, to: 1.0, color: green, gradient: true, border: Some((0, 0, 0)), axis: Some(0.25) };
    let up = Icon { shape: IconShape::Up, color: (0, 176, 80) };
    let cells = Some_::with(&[
        ("A1", Shown { bar: Some(solid_bar), ..Shown::number("50") }),
        ("A2", Shown { bar: Some(fading), ..Shown::number("100") }),
        ("B1", Shown { icon: Some(up), ..Shown::text("ไผ่") }),
        ("C1", Shown { icon: Some(up), ..Shown::number("7") }),
    ]);
    let g = Grid::default();
    let mut p = Marks::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    let a1 = g.cell_rect(R, At::new(0, 0)).unwrap();
    let green_fills: Vec<Rect> = p.fills.iter().filter(|(_, c)| *c == solid(green)).map(|(r, _)| *r).collect();
    // the solid bar: half the cell's inside, from its left
    assert!(green_fills.iter().any(|r| r.x == a1.x + 2 && (r.w - (a1.w - 5) / 2).abs() <= 1 && r.y > a1.y && r.bottom() < a1.bottom()), "{green_fills:?}");
    // the gradient: bands lighter toward the far end, a border, a dashed axis
    let a2 = g.cell_rect(R, At::new(1, 0)).unwrap();
    let bands: Vec<&(Rect, u32)> = p.fills.iter().filter(|(r, _)| r.y == a2.y + 2 && r.w == 4).collect();
    assert!(bands.len() >= 10 && bands.first().unwrap().1 != bands.last().unwrap().1, "{} bands", bands.len());
    assert!(p.fills.iter().any(|(r, c)| *c == solid((0, 0, 0)) && r.h == 1 && r.y == a2.y + 2));
    assert!(p.fills.iter().filter(|(r, c)| *c == solid((40, 40, 40)) && r.w == 1).count() >= 3, "the axis dashed");
    // the icon at B1's left, painted; its words after it; a number keeps its place at the right
    let b1 = g.cell_rect(R, At::new(0, 1)).unwrap();
    let icon = p.rounds.iter().find(|(r, _)| r.x == b1.x + 2).expect("an icon in B1");
    assert!(icon.1 > 40, "{} pixels", icon.1);
    let w = p.words.iter().find(|w| w.0 == "ไผ่").unwrap();
    assert!(w.1 >= b1.x + icon_room(1.0), "words after the icon: {} vs {}", w.1, b1.x);
    let c1 = g.cell_rect(R, At::new(0, 2)).unwrap();
    let n = p.words.iter().find(|w| w.0 == "7").unwrap();
    assert!(n.1 > c1.x + c1.w / 2, "a number stays at the right");
    // zoomed out so far a cell has no room: no icon
    assert!(icon_rect(Rect::new(0, 0, 8, 6), 1.0).is_none());
}

#[test]
fn every_icon_shape_has_its_own_picture() {
    let shapes = [
        IconShape::Up, IconShape::UpRight, IconShape::Right, IconShape::DownRight, IconShape::Down, IconShape::Dot, IconShape::RimDot, IconShape::Triangle,
        IconShape::Diamond, IconShape::Flag, IconShape::Check, IconShape::Exclaim, IconShape::Cross, IconShape::CheckDot, IconShape::ExclaimDot, IconShape::CrossDot,
        IconShape::Star(0), IconShape::Star(1), IconShape::Star(2), IconShape::TriUp, IconShape::Dash, IconShape::TriDown, IconShape::Bars(1), IconShape::Bars(3),
        IconShape::Quarter(0), IconShape::Quarter(2), IconShape::Quarter(4), IconShape::Boxes(1), IconShape::Boxes(3),
    ];
    let red: Rgb = (230, 30, 30);
    let mut seen: Vec<Vec<Option<Rgb>>> = Vec::new();
    for s in shapes {
        let ic = Icon { shape: s, color: red };
        let pic: Vec<Option<Rgb>> = (0..24).flat_map(|j| (0..24).map(move |i| (i, j))).map(|(i, j)| super::marks::shade(&ic, i as f32 / 24.0 - 0.48, j as f32 / 24.0 - 0.48)).collect();
        let n = pic.iter().filter(|c| c.is_some()).count();
        assert!(n > 20, "{s:?}: {n} pixels");
        assert!(!seen.contains(&pic), "{s:?} looks like another");
        seen.push(pic);
    }
}

#[test]
fn a_list_s_drop_arrow_sits_beside_its_cell_and_a_press_names_the_cell() {
    let mut g = Grid { list_button: Some(At::new(1, 1)), ..Grid::default() };
    let b2 = g.cell_rect(R, At::new(1, 1)).unwrap();
    let b = g.list_button_rect(R).unwrap();
    assert_eq!((b.x, b.y, b.h), (b2.right(), b2.y, b2.h));
    assert_eq!(g.hit(R, b.x + 2, b.y + 2), Part::List);
    assert_eq!(g.press(R, b.x + 2, b.y + 2, false, &NoCells), Did::ListButton { at: At::new(1, 1), rect: b });
    // typing in the cell hides the arrow; scrolled away, there is none
    g.begin("x", true);
    assert_ne!(g.hit(R, b.x + 2, b.y + 2), Part::List);
    g.cancel();
    g.top = 5;
    assert_eq!(g.list_button_rect(R), None);
    // rings and the message: only those in view are drawn, the message beside its cell
    g.top = 0;
    g.circles = (0..5_000).map(|r| At::new(r, 0)).collect();
    g.tip = Some(Tip { at: At::new(1, 1), title: "จำนวน".into(), text: "ใส่ 1 ถึง 10".into(), ..Tip::default() });
    let mut p = Marks::default();
    draw_over(&mut p, R, &g, true, 0.0, &Theme::LIGHT);
    let rings = p.rounds.iter().filter(|(_, n)| *n > 0).count();
    assert!(rings > 5 && rings < 60, "{rings} rings");
    assert!(p.words.iter().any(|w| w.0 == "จำนวน") && p.words.iter().any(|w| w.0 == "ใส่ 1 ถึง 10"));
    // a list opened under the cell: the message goes to the list's right, never over it
    let c = g.area_rect(R, At::new(1, 1)).unwrap();
    let list = Rect::new(c.x, c.bottom() + 1, 200, 160);
    g.tip.as_mut().unwrap().beside = Some(list);
    let mut q = Marks::default();
    draw_over(&mut q, R, &g, true, 0.0, &Theme::LIGHT);
    let x = q.words.iter().find(|w| w.0 == "จำนวน").unwrap().1;
    assert!(x >= list.right(), "the message at x {x}, the list ends at {}", list.right());
}

#[test]
fn dashed_borders_are_drawn_in_pieces_that_meet_from_cell_to_cell() {
    // a dash of 4 on and 2 off, counted from the sheet's edge: the pieces of two cells side by side
    // are the pieces of one long line
    let one = dash_pieces(0, 30, &[4, 2]);
    assert_eq!(&one[..3], &[(0, 4), (6, 4), (12, 4)]);
    let mut two = dash_pieces(0, 14, &[4, 2]);
    two.extend(dash_pieces(14, 30, &[4, 2]));
    let joined: i32 = two.iter().map(|p| p.1).sum();
    assert_eq!(joined, one.iter().map(|p| p.1).sum::<i32>(), "the same pixels drawn");
    // dash-dot-dot, a start before 0, solid and odd patterns
    assert_eq!(dash_pieces(-3, 3, &[2, 1]), vec![(-3, 2), (0, 2)]);
    assert_eq!(dash_pieces(5, 9, &[]), vec![(5, 4)]);
    assert_eq!(dash_pieces(5, 9, &[0, 3]), vec![(5, 4)], "nothing on: solid, never an endless loop");
    assert!(dash_pieces(9, 5, &[2, 2]).is_empty());
    assert_eq!(dash_pieces(0, 1_000_000, &[1, 1]).len(), 500_000, "a piece per two pixels, no more");
    // drawn: a cell's dashed foot in pieces, none longer than the dash
    let red: Rgb = (255, 0, 0);
    let b2 = Shown { border: Lines { bottom: Some(Line::new(1, red).dashed(&[3, 3])), ..Lines::default() }, ..Shown::text("") };
    let cells = Some_::with(&[("B2", b2)]);
    let g = Grid::default();
    let mut p = Looks::default();
    draw_cells(&mut p, R, &g, &cells, &Theme::LIGHT);
    let reds: Vec<Rect> = p.fills.iter().filter(|(_, k)| *k == solid(red)).map(|(r, _)| *r).collect();
    assert!(reds.len() > 3 && reds.iter().all(|r| r.h == 1 && r.w <= 3), "{reds:?}");
}

#[test]
fn alt_page_keys_go_a_screen_across_and_stop_at_the_edges() {
    let mut g = Grid::default();
    let cells = Some_::with(&[]);
    let n = g.page_cols(R);
    assert!(n > 1);
    g.key(R, GridKey::PageRight, false, false, &cells);
    assert_eq!((g.active.col, g.left), (n, n), "a screen to the right, the view with it");
    g.key(R, GridKey::PageLeft, false, false, &cells);
    assert_eq!((g.active.col, g.left), (0, 0));
    g.key(R, GridKey::PageLeft, false, false, &cells);
    assert_eq!((g.active.col, g.left), (0, 0), "never past the first column");
    for _ in 0..100_000 {
        g.key(R, GridKey::PageRight, false, false, &cells);
        if g.active.col + 1 == g.cols {
            break;
        }
    }
    assert_eq!(g.active.col, g.cols - 1, "the last column at most");
    // typing: the keys do nothing to the words
    g.begin("ไผ่", true);
    assert_eq!(g.key(R, GridKey::PageRight, false, false, &cells), Did::Nothing);
    assert_eq!(g.typing(), Some("ไผ่"));
}

#[test]
fn the_fill_handle_pressed_twice_fills_down_as_far_as_the_column_beside_goes() {
    // A2:A6 has data under B1, which is chosen: down to B6
    let x = || Shown::text("x");
    let mut list: Vec<(String, Shown)> = (1..=6).map(|r| (format!("A{r}"), x())).collect();
    list.push(("B1".into(), Shown::text("1")));
    let of = |l: &[(String, Shown)]| Some_ { cells: l.iter().map(|(n, s)| (parse_name(n).unwrap(), s.clone())).collect() };
    let c = of(&list);
    let g = Grid::default();
    let b1 = At::new(0, 1);
    assert_eq!(g.fill_down_end(b1, b1, &c), Some(5));
    // nothing beside under it: nothing
    assert_eq!(g.fill_down_end(At::new(0, 3), At::new(0, 3), &c), None);
    // the right-hand column when the left has nothing (A1 chosen, B2:B3 beside)
    let right = of(&[("B2".into(), x()), ("B3".into(), x())]);
    assert_eq!(g.fill_down_end(At::new(0, 0), At::new(0, 0), &right), Some(2));
    // stops before what the column filled already has
    list.push(("B4".into(), Shown::text("kept")));
    assert_eq!(g.fill_down_end(b1, b1, &of(&list)), Some(2));
    // pressed twice on the handle: handed over as a drag let go would be
    let mut g = Grid { active: b1, anchor: b1, end: b1, ..Grid::default() };
    let h = g.fill_handle(R).expect("the handle");
    let (px, py) = (h.x + h.w / 2, h.y + h.h / 2);
    g.press(R, px, py, false, &c);
    g.release();
    assert_eq!(g.take_fill(), None, "a press alone fills nothing");
    g.press(R, px, py, false, &c);
    g.release();
    assert_eq!(g.take_fill(), Some(((b1, b1), (b1, At::new(5, 1)))));
}
