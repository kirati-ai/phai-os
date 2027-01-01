//! What Phai DB Studio's windows needed on Linux (2026-12-17), each as the program's code calls it: the
//! text box's choice and paste, the number box, ticks of a checked list, a ListView, a web page control with
//! no engine, a window's title and answer, a menu item's words, a grid's copy and its rows' tags, work from
//! another thread, a colour.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::os::ctl::{CheckedListBox, Grid, ListView, NumericUpDown, PictureBox, TextBox, WebBrowser};
use crate::os::form::{self, Place};
use crate::os::win::HWND;

fn place() -> Place {
    Place { x: 0, y: 0, w: 200, h: 120, anchor: "", dock: "none", within: (400, 300), phone: "read" }
}

fn window() -> (HWND, HWND) {
    form::window("Test", "ทดสอบ", (400, 300), true)
}

#[test]
fn a_text_box_chooses_and_pastes_by_utf16_places() {
    let (_, area) = window();
    let b = TextBox(form::control(area, "textarea", "sql", "", "", place()));
    b.set_text("SELECT ไทย 😀 FROM t");
    // "SELECT " is 7, ไทย 3, a space, the face 2 UTF-16 places
    b.select(7, 3);
    assert_eq!(b.selected_text(), "ไทย");
    assert_eq!((b.selection_start(), b.selection_length()), (7, 3));
    b.paste_text("x");
    assert_eq!(b.text(), "SELECT x 😀 FROM t");
    assert_eq!((b.selection_start(), b.selection_length()), (8, 0), "the caret after what was put in");
    // a place inside the face's two halves, or past the end: never inside a letter
    b.select(10, 1);
    assert!(b.selected_text() == "😀" || b.selected_text().is_empty(), "{}", b.selected_text());
    b.select(999, 5);
    assert_eq!((b.selected_text().as_str(), b.selection_start()), ("", b.text().encode_utf16().count()));
    // nothing chosen: put in at the caret
    b.select(0, 0);
    b.paste_text("-- ");
    assert!(b.text().starts_with("-- SELECT x"));
}

#[test]
fn a_number_box_keeps_within_its_range() {
    let (_, area) = window();
    let n = NumericUpDown(form::control(area, "number", "port", "", "3306", place()));
    form::set_range(n.hwnd(), 1, 65535);
    assert_eq!(n.value(), 3306);
    n.set_value(70000);
    assert_eq!((n.value(), n.text().as_str()), (65535, "65535"));
    n.down_button();
    assert_eq!(n.value(), 65534);
    n.set_text("abc");
    assert_eq!(n.value(), 1, "words that are no number: its least");
}

#[test]
fn a_checked_list_keeps_its_ticks() {
    let (_, area) = window();
    let c = CheckedListBox(form::control(area, "checkedlist", "rights", "", "", place()));
    form::set_items(c.hwnd(), &["SELECT", "INSERT", "UPDATE"]);
    c.set_checked(2, true);
    c.set_checked(0, true);
    c.set_checked(9, true);
    assert_eq!(c.checked_indices(), [0, 2], "a line not there is never ticked");
    c.set_checked(0, false);
    assert!(!c.checked(0) && c.checked(2));
}

#[test]
fn a_list_view_is_a_grid_that_cannot_be_changed() {
    let (_, area) = window();
    let v = ListView(form::control(area, "list", "slots", "", "", place()));
    form::set_columns(v.hwnd(), &[("Name", 120), ("Kind", 80)]);
    assert_eq!(v.items_add(&["owner", "password"]), 0);
    assert_eq!(v.items_add(&["recovery key", "key"]), 1);
    assert_eq!((v.items_count(), v.cell(1, 0).as_str()), (2, "recovery key"));
    assert_eq!(v.selected_index(), None);
    v.select(1);
    assert_eq!(v.selected_index(), Some(1));
    assert!(!crate::os::grid::editable(v.hwnd(), 0));
    assert!(crate::os::grid::cell_editor(v.hwnd(), 0, 0).is_none(), "a ListView's cell opens no box");
    v.items_clear();
    assert_eq!(v.items_count(), 0);
}

/// A list's small icons (a file manager's), a row's kept with it when another goes; a column to the right; a text
/// box's letters as dots and back.
/// A button or a list never loses its picture on Linux: Studio's toolbar showed words, and its Toolbox no picture (2027-01-01).
#[test]
fn every_glyph_has_an_icon() {
    let there = phai_surface::ribbon::icon_names();
    let none: Vec<_> = crate::glyph::NAMES.iter().filter(|(_, g)| !crate::os::menu::icon_of(*g).is_some_and(|i| there.contains(&i))).map(|(n, _)| *n).collect();
    assert!(none.is_empty(), "{none:?}");
}

/// A tree's nodes show the same colour icons as a list's rows, a leaf too (Studio's Explorer had none beside its files).
#[test]
fn a_tree_s_icons_are_a_list_s() {
    let (_, area) = window();
    let t = crate::os::ctl::TreeView(form::control(area, "tree", "files", "", "", place()));
    t.set_icons("FOLDER #d9a400, DATABASE, NOT_A_GLYPH");
    let top = t.nodes_add_with_icon("src", 0);
    t.nodes_add_under_with_icon(top, "a.db", 1);
    t.nodes_add_under_with_icon(top, "odd", 2);
    t.expand(top);
    let mut os = crate::os::Os::new();
    use crate::drawn::Program;
    os.tick();
    let rows: Vec<_> = os.live().lists["files"].rows.iter().map(|r| (r.icon.clone(), r.colour)).collect();
    assert_eq!(rows, [("file-open".to_string(), true), ("database".to_string(), true), (String::new(), false)]);
}

#[test]
fn a_list_view_s_icons_and_a_password_set_while_it_runs() {
    let (_, area) = window();
    let v = ListView(form::control(area, "list", "files", "", "", place()));
    form::set_columns(v.hwnd(), &[("Name", 120), ("Size", 80)]);
    crate::os::props::icons(v.hwnd(), "FOLDER #d9a400, DOCUMENT, NOT_A_GLYPH");
    crate::os::props::column_align(v.hwnd(), "right, right");
    for (i, (name, icon)) in [("src", 0), ("a.txt", 1), ("odd", 2), ("past", 9)].into_iter().enumerate() {
        assert_eq!(v.items_add_with_icon(&[name, "1 KB"], icon), i);
    }
    assert_eq!(v.items_add(&["plain", ""]), 4);
    let shown = || form::with_live(|l| l.lists.get("files").map(|x| (x.columns.iter().map(|c| c.right).collect::<Vec<_>>(), x.rows.iter().map(|r| (r.icon.clone(), r.colour)).collect::<Vec<_>>())).unwrap());
    let icon = |n: &str| (n.to_string(), !n.is_empty());
    assert_eq!(shown(), (vec![false, true], vec![icon("file-open"), icon("document"), icon(""), icon(""), icon("")]), "the first column stays left");
    for n in ["file-open", "document"] {
        assert!(phai_surface::ribbon::icon_names().contains(&n), "{n}");
    }
    v.items_remove_at(0);
    assert_eq!(shown().1[0], icon("document"));
    v.items_clear();
    v.items_add(&["new", ""]);
    assert_eq!(shown().1, [icon("")], "a cleared row's icon does not come back");
    v.set_item_icon(7, 0);

    let t = TextBox(form::control(area, "edit", "secret", "wide", "", place()));
    let class = || form::with_ctl(t.hwnd(), |c| c.class.clone()).unwrap();
    t.set_password(true);
    t.set_password(true);
    assert_eq!(class(), "wide password");
    t.set_password(false);
    assert_eq!(class(), "wide");
}

/// A ListView of pictures in groups (Studio's New Project), as on Windows: the rows keep their numbers
/// (a heading is never one), a row goes in the group added last, a picture from bytes is drawn in an
/// icons view as tall as the size given.
#[test]
fn a_list_view_of_pictures_in_groups() {
    let (_, area) = window();
    let v = ListView(form::control(area, "list", "templates", "", "", Place { w: 480, h: 400, ..place() }));
    form::set_columns(v.hwnd(), &[("Name", 200)]);
    v.set_picture_size(200, 124);
    let png = phai_image::png::encode(&phai_image::Image { width: 1000, height: 620, rgba: vec![90; 1000 * 620 * 4] });
    assert_eq!(v.groups_add("Basic"), 0);
    assert_eq!(v.items_add_with_picture(&["Windows program"], &png), 0);
    assert_eq!(v.groups_add("General"), 1);
    assert_eq!(v.items_add_with_picture(&["MDI"], &png), 1);
    assert_eq!(v.items_add_with_picture(&["Dialog"], b"not a picture"), 2);
    assert_eq!(v.items_add(&["Tray"]), 3);
    assert_eq!((v.items_count(), v.groups_count()), (4, 2), "the headings are not rows");
    let shown = || form::with_live(|l| l.lists.get("templates").map(|x| (x.view, x.picture_h, x.rows.iter().map(|r| (r.words.clone(), r.heading, r.picture.as_ref().map(|p| (p.w, p.h)))).collect::<Vec<_>>())).unwrap());
    let (view, ph, rows) = shown();
    assert_eq!((view, ph), (phai_surface::View::Icons(200), 124));
    assert_eq!(rows.iter().map(|r| (r.0.as_str(), r.1)).collect::<Vec<_>>(), [("Basic", true), ("Windows program", false), ("General", true), ("MDI", false), ("Dialog", false), ("Tray", false)]);
    assert_eq!(rows[1].2, Some((400, 248)), "made at most twice the size, its shape kept");
    assert_eq!(rows[4].2, None, "what is no picture shows none");
    // chosen by the program's numbers on both sides of the headings
    v.select(2);
    assert_eq!(v.selected_index(), Some(2));
    assert_eq!(form::with_live(|l| l.lists.get("templates").and_then(|x| x.chosen)), Some(4), "the list's own row, past two headings");
    v.select(0);
    assert_eq!(v.selected_index(), Some(0));
    // moved into another group: the list made again in the groups' order
    v.set_item_group(3, 0);
    let (_, _, rows) = shown();
    assert_eq!(rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Basic", "Windows program", "Tray", "General", "MDI", "Dialog"]);
    v.select(3);
    assert_eq!((v.selected_index(), v.cell(3, 0).as_str()), (Some(3), "Tray"));
    v.items_remove_at(0);
    let (_, _, rows) = shown();
    assert_eq!(rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Basic", "Tray", "General", "MDI", "Dialog"]);
    v.items_clear();
    assert_eq!((v.items_count(), v.groups_count()), (0, 2), "the groups stay, as WinForms' Items.Clear");
    v.groups_clear();
    assert_eq!(v.items_add(&["one"]), 0);
    assert_eq!(shown().2.len(), 1, "no groups: no headings");
}

#[test]
fn a_web_page_says_it_cannot_be_shown() {
    let (_, area) = window();
    let p = WebBrowser(form::control(area, "browser", "page", "", "", place()));
    assert!(p.text().contains("Linux"), "{}", p.text());
    p.navigate("file:///lessons/index.html");
    assert_eq!(p.url(), "file:///lessons/index.html");
    assert!(!p.ready() && p.message().is_empty());
}

#[test]
fn a_window_s_title_and_answer() {
    let (win, _) = window();
    assert_eq!(form::title(win), "ทดสอบ");
    form::set_title(win, "สตูดิโอฐานข้อมูลไผ่ · Phai DB Studio 1.1");
    assert_eq!(form::title(win), "สตูดิโอฐานข้อมูลไผ่ · Phai DB Studio 1.1");
    form::close_with(win, form::DialogResult::Ok);
    assert_eq!(form::take_result(win), form::DialogResult::Ok);
    assert_eq!(form::take_result(win), form::DialogResult::Cancel, "taken once; closed otherwise is Cancel");
    // work handed to a window that has closed is refused
    assert!(!crate::os::invoke::Invoker::new(win).post(Box::new(|_, _| {})));
}

#[test]
fn a_menu_item_s_words_change() {
    let (win, _) = window();
    let items = vec![crate::os::menu::Item { id: "select_rows", label: "Select Top 1000 Rows", ..Default::default() }];
    crate::os::menu::menu_bar(win, vec![crate::os::menu::Menu { label: "Table", items }], |_| {});
    for n in [200, 500, 200, 500] {
        crate::os::menu::set_item_text(win, "select_rows", &format!("Select Top {n} Rows"));
    }
    let bar = crate::os::menu::bar(win).expect("a bar");
    assert_eq!(bar[0].2[0].words, "Select Top 500 Rows");
}

#[test]
fn a_grid_copies_with_or_without_headings_and_tags_its_rows() {
    let (_, area) = window();
    let g = Grid(form::control(area, "grid", "fields", "", "", place()));
    form::set_columns(g.hwnd(), &[("Name", 100), ("Type", 80)]);
    g.fill(&[vec!["id".into(), "INTEGER".into()], vec!["name".into(), "TEXT".into()]]);
    g.rows_add(&["note", "TEXT"]);
    g.rows_swap(0, 1);
    let tags: Vec<usize> = crate::os::grid::grid_tagged_rows(g.hwnd()).into_iter().map(|(t, _)| t).collect();
    assert_eq!(tags, [2, 1, 0], "each row's first place wherever it moved, 0 for one added since");
    g.select_row(0);
    assert!(g.copy_rows().starts_with("Name\tType"));
    crate::os::props::copy_headers(g.hwnd(), false);
    assert_eq!(g.copy_rows(), "name\tTEXT");
    assert!(crate::os::grid::truthy("✓") && !crate::os::grid::truthy("0"));
}

#[test]
fn work_from_another_thread_runs_on_the_program_s_at_the_next_tick() {
    struct Program {
        got: Vec<usize>,
    }
    let (win, _) = window();
    let program = std::rc::Rc::new(std::cell::RefCell::new(Program { got: Vec::new() }));
    let busy = std::rc::Rc::new(std::cell::Cell::new(false));
    {
        let (program, busy) = (program.clone(), busy.clone());
        crate::os::invoke::serve(win, move |work| {
            if busy.get() {
                return Some(work);
            }
            work(&mut *program.borrow_mut(), &());
            None
        });
    }
    let inv = crate::os::invoke::Invoker::new(win);
    let ran = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..4)
        .map(|t| {
            let ran = ran.clone();
            std::thread::spawn(move || {
                for i in 0..100 {
                    let ran = ran.clone();
                    assert!(inv.post(Box::new(move |p, _| {
                        if let Some(p) = p.downcast_mut::<Program>() {
                            p.got.push(t * 1000 + i);
                        }
                        ran.fetch_add(1, Ordering::SeqCst);
                    })));
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(ran.load(Ordering::SeqCst), 0, "nothing runs on the threads that posted it");
    // while one of the program's methods has it, the work waits
    busy.set(true);
    assert!(!crate::os::invoke::run_waiting());
    busy.set(false);
    // 400 posted: 256 a tick, the rest at the next
    assert!(crate::os::invoke::run_waiting());
    assert_eq!(ran.load(Ordering::SeqCst), crate::os::invoke::MOST_A_TICK);
    assert!(crate::os::invoke::run_waiting());
    assert_eq!(ran.load(Ordering::SeqCst), 400);
    // each thread's work in the order it was posted
    let got = program.borrow().got.clone();
    assert_eq!(got.len(), 400);
    for t in 0..4 {
        let mine: Vec<usize> = got.iter().copied().filter(|x| x / 1000 == t).collect();
        assert_eq!(mine, (0..100).map(|i| t * 1000 + i).collect::<Vec<_>>());
    }
    // `send` on the program's own thread runs at once (it would wait on itself)
    let before = ran.load(Ordering::SeqCst);
    let r = ran.clone();
    inv.send(Box::new(move |_, _| {
        r.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(ran.load(Ordering::SeqCst), before + 1);
    // an Invoker made inside handed work (a build started from a menu, its end handed back later) is the window's
    let again: Arc<std::sync::Mutex<Option<crate::os::invoke::Invoker>>> = Arc::default();
    let a = again.clone();
    assert!(inv.post(Box::new(move |_, _| {
        *a.lock().unwrap() = Some(crate::os::invoke::Invoker::new(win));
    })));
    assert!(crate::os::invoke::run_waiting());
    let inner = again.lock().unwrap().take().expect("made in the work");
    assert_eq!(inner, inv, "the same window's, not a dead one");
    let r = ran.clone();
    assert!(inner.post(Box::new(move |_, _| {
        r.fetch_add(1, Ordering::SeqCst);
    })));
    assert!(crate::os::invoke::run_waiting());
    assert_eq!(ran.load(Ordering::SeqCst), before + 2);
    crate::os::invoke::gone(win);
    assert!(!inv.post(Box::new(|_, _| {})), "a window gone takes no more");
}

/// A toolbar's words beside its icons (files on another computer: a pencil and a bin say less than เปลี่ยนชื่อ and
/// ลบ): given in order, a separator skipped, fewer than its buttons or none of them harmless.
#[test]
fn a_toolbar_s_words_stand_beside_its_icons() {
    use crate::os::menu::{is_worded, toolbar, toolbar_words, tool_rows, Place, Tool};
    let (win, area) = window();
    let tool = |id, glyph| Tool { id, label: "As designed", glyph, toggle: false };
    let bar = toolbar(win, area, vec![tool("rename", crate::glyph::RENAME), tool("", 0), tool("delete", crate::glyph::DELETE), tool("last", 0)], 34, |_| {});
    assert!(!is_worded(win), "icons alone until asked");
    toolbar_words(bar, &["เปลี่ยนชื่อ", "ลบ"]);
    assert!(is_worded(win));
    let labels: Vec<&str> = tool_rows(win).iter().flatten().filter_map(|p| if let Place::Tool(t) = p { Some(t.label) } else { None }).collect();
    assert_eq!(labels, ["เปลี่ยนชื่อ", "ลบ", "As designed"]);
    toolbar_words(win, &[]);
    toolbar_words(area, &["no toolbar there"]);
    assert_eq!(crate::os::menu::icon_of(crate::glyph::DELETE), Some("trash"), "a bin, not a comment taken away");
}

#[test]
fn a_toolbar_hidden_hides_its_buttons_not_the_window() {
    let (win, area) = window();
    let tools = vec![crate::os::menu::Tool { id: "refresh", label: "Refresh", glyph: 0, toggle: false }];
    let bar = crate::os::menu::toolbar(win, area, tools, 34, |_| {});
    assert_ne!(bar, win, "the toolbar's own handle");
    let id = format!("{}refresh", crate::os::menu::TOOL);
    let states = || {
        let mut live = form::with_live(|l| l.clone());
        crate::os::menu::tool_states(win, &mut live);
        live
    };
    assert!(!states().hidden.contains(&id));
    crate::os::win::show(bar, false);
    let live = states();
    assert!(live.hidden.contains(&id), "its buttons hidden");
    assert!(!form::with_ctl(win, |c| c.code_hidden).unwrap_or(false), "the window stays");
    crate::os::win::show(bar, true);
    assert!(!states().hidden.contains(&id), "shown again");
}

#[test]
fn a_split_under_the_toolbar_takes_its_panes_controls_with_it() {
    use crate::drawn::Program;
    let (win, area) = window();
    let p = |x, y, w, h, dock| Place { x, y, w, h, anchor: "", dock, within: (400, 300), phone: "read" };
    let split = form::control(area, "split", "panes", "", "", p(0, 0, 400, 274, "fill"));
    let head = form::control(area, "label", "head", "", "Explorer", p(10, 7, 100, 20, "none"));
    let right = form::control(area, "label", "right", "", "Details", p(210, 7, 100, 20, "none"));
    form::set_split(split, true, 200, &["head"], &["right"]);
    let _ = (head, right);
    form::control(area, "statusbar", "status", "", "Ready", p(0, 0, 0, 26, "bottom"));
    crate::os::menu::toolbar(win, area, vec![crate::os::menu::Tool { id: "refresh", label: "Refresh", glyph: 0, toggle: false }], 34, |_| {});
    let mut os = crate::os::Os::new();
    os.tick();
    let form = *os.form();
    let r = |id: &str| form.get(id).unwrap().bounds;
    assert_eq!(r("panes")[1], 34, "the split under the toolbar");
    assert_eq!(r("panes")[3], 300 - 34 - 26, "and over the status bar");
    assert_eq!((r("head")[0], r("head")[1]), (10, 41), "its first pane's words went down with it");
    assert_eq!((r("right")[0], r("right")[1]), (210, 41), "and its second's");
}

/// A split made shorter by docking (two toolbar rows over it, a status bar under it): the controls in its panes
/// anchored to its bottom grow shorter with it, those anchored to its bottom alone move up, and a split in a pane
/// takes its own panes' controls the same way - each moved once.
#[test]
fn a_split_made_shorter_by_docking_shortens_its_panes_controls() {
    use crate::drawn::Program;
    let (win, area) = window();
    let p = |x, y, w, h, anchor, dock| Place { x, y, w, h, anchor, dock, within: (400, 300), phone: "read" };
    // designed under one row of tools: y 34, 240 tall, its bottom at the status bar (274)
    let outer = form::control(area, "split", "outer", "", "", p(0, 34, 400, 240, "all", "fill"));
    form::control(area, "list", "tools", "", "", p(4, 38, 192, 232, "all", "none"));
    let inner = form::control(area, "split", "inner", "", "", p(200, 34, 200, 240, "all", "none"));
    form::control(area, "label", "top_words", "", "Top", p(204, 38, 100, 20, "left top", "none"));
    form::control(area, "button", "ok", "", "OK", p(300, 244, 96, 26, "right bottom", "none"));
    form::control(area, "list", "files", "", "", p(204, 60, 192, 100, "all", "none"));
    form::set_split(outer, true, 196, &["tools"], &["inner", "top_words", "ok", "files"]);
    form::set_split(inner, false, 120, &["top_words", "files"], &["ok"]);
    form::control(area, "statusbar", "status", "", "Ready", p(0, 0, 0, 26, "", "bottom"));
    let tool = |id| crate::os::menu::Tool { id, label: id, glyph: 0, toggle: false };
    crate::os::menu::toolbar(win, area, vec![tool("|a"), tool("x"), tool("|b"), tool("y")], 34, |_| {});
    crate::os::menu::set_band_on_own_row(win, "b", true);
    let mut os = crate::os::Os::new();
    os.tick();
    let form = *os.form();
    let r = |id: &str| form.get(id).unwrap().bounds;
    assert_eq!((r("outer")[1], r("outer")[3]), (68, 300 - 68 - 26), "under two rows of tools, over the status bar");
    assert_eq!((r("tools")[1], r("tools")[3]), (72, 232 - 34), "anchored all: down and shorter");
    assert_eq!((r("inner")[1], r("inner")[3]), (68, 240 - 34));
    assert_eq!((r("top_words")[1], r("top_words")[3]), (72, 20), "anchored top: down only");
    assert_eq!(r("files")[1], 94, "in the inner split's first pane, moved once");
    assert_eq!(r("ok")[1] + r("ok")[3], 300 - 26 - 4, "anchored bottom: still 4 over the status bar");
}

/// FixedPanel = panel2: a pane of messages under the work keeps its height in a window made shorter or taller
/// (Studio's Output on a small screen was left a few pixels, its buttons' words over their edges).
#[test]
fn a_split_s_second_pane_kept_as_the_window_is_sized() {
    use crate::drawn::Program;
    use phai_surface::Rect;
    let (_win, area) = window();
    let p = |x, y, w, h, anchor, dock| Place { x, y, w, h, anchor, dock, within: (400, 300), phone: "read" };
    let split = form::control(area, "split", "panes", "", "", p(0, 0, 400, 300, "", "fill"));
    form::control(area, "list", "work", "", "", p(0, 0, 400, 196, "all", "none"));
    let go = form::control(area, "button", "go", "", "Go", p(4, 204, 80, 24, "left top", "none"));
    form::set_split(split, false, 196, &["work"], &["go"]);
    crate::os::props::fixed_panel(split, "panel2");
    let mut os = crate::os::Os::new();
    os.tick();
    let f = *os.form();
    let i = |id: &str| f.controls.iter().position(|c| c.id == id).unwrap();
    for h in [300, 200, 900] {
        let r = f.layout_live(Rect::new(0, 0, 400, h), os.live());
        assert_eq!((r[i("work")].h, r[i("go")].y, r[i("go")].h), (h - 104, h - 96, 24), "in a window {h} tall");
    }
    // the bar dragged 20 up: the second pane keeps its new size from then on
    crate::drawn::drag(&mut os, (200, 198), (200, 178), 2, false);
    let r = f.layout_live(Rect::new(0, 0, 400, 200), os.live());
    assert_eq!(r[i("work")].h, 200 - 124);
    let _ = go;
}

/// Cards chosen by a click (Studio's Add Connection): a panel and a label the program hears a Click of are
/// clicked as buttons (a label it does not hear stays words, and a click on it is the card's under it), and the
/// card chosen takes other classes while shown (`set_class`), read back by `class()`, its look the theme's.
#[test]
fn a_card_takes_a_click_and_another_class() {
    use crate::drawn::Program;
    use crate::os::ctl::{Label, Panel};
    let (_win, area) = window();
    let p = |x, y, w, h| Place { x, y, w, h, anchor: "", dock: "none", within: (400, 300), phone: "read" };
    let card = Panel(form::control(area, "panel", "card", "card", "", p(10, 10, 180, 70)));
    let words = Label(form::control(area, "label", "words", "", "MySQL", p(20, 20, 120, 22)));
    let badge = Label(form::control(area, "label", "badge", "", "My", p(150, 20, 30, 22)));
    let clicks = std::rc::Rc::new(std::cell::Cell::new(0));
    for h in [card.hwnd(), badge.hwnd()] {
        let c = clicks.clone();
        // the card chosen: its look the theme's for `card primary`
        form::on(h, "click", move || {
            c.set(c.get() + 1);
            card.set_class("card  primary");
        });
    }
    // what the program's code reads back
    assert_eq!(card.class(), "card");
    card.set_class("card  primary");
    assert_eq!(card.class(), "card primary");
    assert_eq!(words.class(), "", "the others as they were");
    card.set_class("card");
    assert_eq!(card.class(), "card");
    // the window shown: what is clicked, and drawn
    let mut os = crate::os::Os::new();
    os.tick();
    let form = *os.form();
    let on_click = |id: &str| form.get(id).unwrap().on_click;
    assert_eq!((on_click("card"), on_click("badge"), on_click("words")), ("click", "click", ""));
    let area_r = phai_surface::Rect::new(0, 0, 400, 300);
    let live = os.live().clone();
    assert_eq!(form.hit(area_r, &live, 30, 30).map(|c| c.id), Some("card"), "words with no Click: the card's");
    assert_eq!(form.hit(area_r, &live, 160, 30).map(|c| c.id), Some("badge"));
    assert_eq!(os.live().classed(*form.get("card").unwrap()).class, "card");
    os.clicked(form.get("card").unwrap());
    os.clicked(form.get("badge").unwrap());
    assert_eq!(clicks.get(), 2);
    assert_eq!(os.live().classed(*form.get("card").unwrap()).class, "card primary", "what is drawn");
}

/// A label's own look (Add Connection's badges): the form's BackColor and ForeColor (`set_own_style`) and the
/// program's (`set_back_color`) are the window's sheet as `#id { ... }`, made once when the window takes what it
/// shows; its words centred (TextAlign) stay so when the program gives it another class.
#[test]
fn a_label_s_own_colours_and_place() {
    use crate::drawn::Program;
    use crate::os::ctl::Label;
    let (_win, area) = window();
    let p = |x| Place { x, y: 10, w: 40, h: 26, anchor: "", dock: "none", within: (400, 300), phone: "read" };
    let badge = Label(form::control(area, "label", "badge", "", "My", p(10)));
    let _ = crate::os::win::set_own_style(badge.hwnd(), "background: #00758f; color: #ffffff; font-weight: bold");
    crate::os::props::text_align(badge.hwnd(), "center");
    let other = Label(form::control(area, "label", "other", "", "Pg", p(60)));
    other.set_back_color("#336791");
    other.set_back_color("#112233");
    other.set_fore_color("#ffffff");
    // words that would end the rule are not taken
    let bad = Label(form::control(area, "label", "bad", "", "x", p(110)));
    let _ = crate::os::win::set_own_style(bad.hwnd(), "color: red } window { background: red");
    let mut os = crate::os::Os::new();
    os.tick();
    let form = *os.form();
    let style = |os: &crate::os::Os, id: &str| phai_surface::sheet::style(os.live().css.as_deref(), "label", form.get(id).unwrap(), phai_surface::sheet::State::default());
    let hex = |c: Option<phai_surface::sheet::Color>| c.map(|c| (c.r, c.g, c.b));
    assert_eq!((hex(style(&os, "badge").background), hex(style(&os, "badge").color)), (Some((0, 0x75, 0x8f)), Some((255, 255, 255))));
    assert_eq!(hex(style(&os, "other").background), Some((0x11, 0x22, 0x33)), "the colour set last, once");
    assert_eq!(hex(style(&os, "bad").background), None);
    assert!(phai_surface::window_background(os.live()).is_none(), "nothing for the window from a control's words");
    assert!(form.get("badge").unwrap().is("center"), "{}", form.get("badge").unwrap().class);
    os.as_program(|| badge.set_class("chosen"));
    assert_eq!(os.as_program(|| badge.class()), "chosen", "what the program gave, read back");
    let drawn = os.live().classed(*form.get("badge").unwrap());
    assert!(drawn.is("chosen") && drawn.is("center") && drawn.is("wrap"), "drawn with its kind's and its place's: {}", drawn.class);
    os.as_program(|| crate::os::form::set_colors(other.hwnd(), Some("#445566"), Some("no colour")));
    assert_eq!((hex(style(&os, "other").background), hex(style(&os, "other").color)), (Some((0x44, 0x55, 0x66)), None), "set_colors: a word that is no colour is left out");
    os.as_program(|| other.set_fore_color("#ffffff"));
    os.as_program(|| other.set_back_color(""));
    assert_eq!(hex(style(&os, "other").background), None, "BackColor taken off: the theme's");
    assert_eq!(hex(style(&os, "other").color), Some((255, 255, 255)), "its ForeColor kept");
}

/// Cards chosen by the keyboard (Add Connection's kinds of database), as on Windows: Tab reaches a card (a panel
/// the program hears a Click of), Right and Left choose the card beside it (clicked, the keyboard with it; past
/// the last the first), Space clicks the one with the keyboard; a hidden card is passed over; and the card with
/// the keyboard is marked.
#[test]
fn a_button_s_glyph_is_studio_s_icon_of_that_meaning() {
    use crate::drawn::Program;
    use crate::os::ctl::Button;
    let (_win, area) = window();
    let p = |y| Place { x: 10, y, w: 150, h: 26, anchor: "", dock: "none", within: (400, 300), phone: "read" };
    let add = Button(form::control(area, "button", "add", "", "Add", p(10)));
    let down = Button(form::control(area, "button", "down", "", "Move Down", p(40)));
    let none = Button(form::control(area, "button", "none", "", "No such", p(70)));
    let _plain = Button(form::control(area, "button", "plain", "", "OK", p(100)));
    crate::os::props::glyph(add.hwnd(), "NEW");
    crate::os::props::glyph(down.hwnd(), "DOWN");
    crate::os::props::glyph(none.hwnd(), "NOT_A_GLYPH");
    let mut os = crate::os::Os::new();
    os.tick();
    let form = *os.form();
    let b = |id: &str| *form.get(id).unwrap();
    assert_eq!((b("add").image, b("down").image), ("file-new", "move-down"));
    assert!(b("add").is("colour") && b("down").is("colour"), "Studio's colour icons, as the toolbar's: {}", b("add").class);
    assert!(phai_surface::ribbon::has_icon(b("add").image) && phai_surface::ribbon::has_icon(b("down").image));
    assert_eq!((b("none").image, b("plain").image), ("", ""), "no glyph of that name, or none: its words alone");
    assert!(!b("plain").is("colour"));
    // its words still there beside the icon
    assert_eq!(b("down").text, "Move Down");
}

#[test]
fn cards_are_chosen_by_the_keyboard() {
    use crate::drawn::{Key, Program};
    use crate::os::ctl::Panel;
    let (_win, area) = window();
    let p = |x| Place { x, y: 10, w: 90, h: 60, anchor: "", dock: "none", within: (400, 300), phone: "read" };
    let clicked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    // made in another order than they are read: the second made is the last on the row
    let cards: Vec<Panel> = [("a", 10), ("c", 210), ("b", 110), ("d", 300)].iter().map(|&(id, x)| Panel(form::control(area, "panel", id, "card", "", p(x)))).collect();
    for c in &cards {
        let k = clicked.clone();
        let id = form::ctl_of(c.hwnd()).unwrap().1;
        form::on(c.hwnd(), "click", move || k.borrow_mut().push(id.clone()));
    }
    cards[3].set_visible(false);
    let mut os = crate::os::Os::new();
    os.tick();
    crate::drawn::key(&mut os, Key::Tab, None);
    assert_eq!(os.live().focus.as_deref(), Some("a"));
    for k in [Key::Right, Key::Right, Key::Right, Key::Left, Key::Char(' ')] {
        crate::drawn::key(&mut os, k, None);
    }
    assert_eq!(*clicked.borrow(), ["b", "c", "a", "c", "c"], "right, right, round to the first, left round to the last, Space");
    assert_eq!(os.live().focus.as_deref(), Some("c"), "the keyboard with the card chosen");
    // its mark: drawn where the card with the keyboard is, not on the others
    let with = crate::drawn::picture_scaled(&mut os, None);
    os.live_mut().focus = None;
    let without = crate::drawn::picture_scaled(&mut os, None);
    let xs: Vec<usize> = with.px.iter().zip(&without.px).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i % with.w).collect();
    let (lo, hi) = (xs.iter().min().copied().unwrap_or(0), xs.iter().max().copied().unwrap_or(0));
    assert!(!xs.is_empty() && hi - lo < 100 && lo >= 200, "the mark on c alone (x {lo} to {hi} of {})", with.w);
}

/// A text box's KeyDown, as on Windows (Studio's Search: Up and Down in its box move the choice in the list under
/// it): the program hears each key with Windows' code for it, before the box; a key it keeps (`set_handled`) never
/// reaches the box, one it lets go is typed; a box with no KeyDown types as before; Tab still moves on.
#[test]
fn a_text_box_hears_its_keys_first() {
    use crate::drawn::{Key, Program};
    let (_win, area) = window();
    let query = TextBox(form::control(area, "edit", "query", "", "", place()));
    let plain = TextBox(form::control(area, "edit", "plain", "", "", Place { y: 60, ..place() }));
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let h = heard.clone();
    form::on_key(query.hwnd(), "keydown", move |e| {
        h.borrow_mut().push((e.key, e.ctrl, e.shift));
        if matches!(e.key, 0x26 | 0x28) {
            e.set_handled();
        }
    });
    // only KeyDown is heard on Linux yet: a KeyUp asked for is not wired, and nothing breaks
    form::on_key(query.hwnd(), "keyup", |_| panic!("no KeyUp on Linux yet"));
    let mut os = crate::os::Os::new();
    os.tick();
    os.live_mut().focus = Some("query".into());
    for k in [Key::Char('a'), Key::Up, Key::Down, Key::Char('B'), Key::Ctrl('c', false), Key::F(5)] {
        crate::drawn::key(&mut os, k, None);
    }
    assert_eq!(*heard.borrow(), [(0x41, false, false), (0x26, false, false), (0x28, false, false), (0x42, false, true), (0x43, true, false), (0x74, false, false)]);
    assert_eq!(os.as_program(|| query.text()), "aB", "the letters typed; the arrows kept from the box");
    os.live_mut().focus = Some("plain".into());
    crate::drawn::key(&mut os, Key::Char('x'), None);
    assert_eq!(os.as_program(|| plain.text()), "x");
    assert_eq!(heard.borrow().len(), 6, "another box's keys are its own");
    os.live_mut().focus = Some("query".into());
    crate::drawn::key(&mut os, Key::Tab, None);
    assert_eq!(os.live().focus.as_deref(), Some("plain"), "Tab moves on before a KeyDown hears it");
}

/// A log's text area (Studio's Output): words added at the end cost what they are (100,000 lines a line at a time
/// in well under a second), the caret after them; WordWrap off leaves its lines unwrapped; double-clicked, its
/// DoubleClick is heard and the caret says which line.
#[test]
fn a_log_appends_quickly_and_hears_a_double_click() {
    use crate::drawn::Program;
    let (_win, area) = window();
    let log = TextBox(form::control(area, "textarea", "log", "", "", place()));
    crate::os::props::word_wrap(log.hwnd(), false);
    log.set_read_only(true);
    let started = std::time::Instant::now();
    for k in 0..100_000 {
        log.append_text(&format!("line {k}\n"));
    }
    assert!(started.elapsed().as_secs_f64() < 3.0, "{:?}", started.elapsed());
    assert_eq!(log.text().lines().count(), 100_000);
    assert_eq!(log.selection_start(), log.text().encode_utf16().count(), "the caret after what was added");
    assert!(form::with_live(|l| l.edits["log"].nowrap), "WordWrap off");
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let o = opened.clone();
    form::on(log.hwnd(), "dblclick", move || o.borrow_mut().push(log.selection_start()));
    let mut os = crate::os::Os::new();
    os.tick();
    os.as_program(|| log.select(3, 0));
    os.open_text("log");
    assert_eq!(*opened.borrow(), [3], "its DoubleClick, the caret where it was");
}

/// A log whose lines do not wrap (Output) with a line wider than it: a sideways bar under its lines, the wheel
/// sideways moving the view along them (the caret staying), lines added by the program giving the view back to
/// the caret; a log whose lines all fit has no bar.
#[test]
fn a_log_wider_than_its_box_scrolls_sideways() {
    use crate::drawn::Program;
    let (_win, area) = form::window("Output", "Output", (600, 200), true);
    let log = TextBox(form::control(area, "textarea", "log", "", "", Place { x: 0, y: 0, w: 600, h: 200, anchor: "left top right bottom", ..place() }));
    crate::os::props::word_wrap(log.hwnd(), false);
    log.set_read_only(true);
    log.append_text("short\n");
    let mut os = crate::os::Os::new();
    os.tick();
    let short = crate::drawn::picture_scaled(&mut os, None);
    let long = format!("error[E0308]: {} the end\n", "mismatched types ".repeat(20));
    os.as_program(|| {
        log.append_text(&long);
        log.select(0, 0);
    });
    os.tick();
    let start = crate::drawn::picture_scaled(&mut os, None);
    // the bar: drawn in the box's last rows (under its lines), not where the short log has none
    let rows: Vec<usize> = start.px.iter().zip(&short.px).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i / start.w).collect();
    let (h, s) = (start.h, crate::drawn::scale());
    assert!(rows.iter().any(|y| *y as f32 > (200.0 - 12.0) * s && *y < h), "a bar under the lines: rows {:?}..{:?}", rows.first(), rows.last());
    // the wheel sideways over it: the view along the line, the caret where it was
    assert!(crate::drawn::wheel(&mut os, phai_surface::Rect::new(0, 0, 600, 200), 300, 100, 400.0, 0.0, false));
    assert!(os.live().edits["log"].left.is_some_and(|x| x > 0), "{:?}", os.live().edits["log"].left);
    assert_eq!(os.as_program(|| log.selection_start()), 0, "the caret stayed");
    let along = crate::drawn::picture_scaled(&mut os, None);
    assert_ne!(along.px, start.px, "drawn from further along the line");
    if let Ok(dir) = std::env::var("PHAI_TEST_SHOTS") {
        let _ = crate::drawn::save_png(&along, &std::path::Path::new(&dir).join("log-sideways.png"));
    }
    // back past the start: no further than it
    crate::drawn::wheel(&mut os, phai_surface::Rect::new(0, 0, 600, 200), 300, 100, -100_000.0, 0.0, false);
    assert_eq!(os.live().edits["log"].left, Some(0));
    // two clicks on the bar right of its thumb (by its last rows): the view a box's width along each, the caret
    // staying, and not the box's DoubleClick
    let opened = std::rc::Rc::new(std::cell::Cell::new(0));
    let o = opened.clone();
    form::on(log.hwnd(), "dblclick", move || o.set(o.get() + 1));
    let bar_y = (0..200).rev().find(|y| (0..600).any(|x| start.px[((*y as f32 * s) as usize) * start.w + (x as f32 * s) as usize] != short.px[((*y as f32 * s) as usize) * start.w + (x as f32 * s) as usize])).expect("the bar's row");
    crate::drawn::click(&mut os, 560, bar_y);
    let once = os.live().edits["log"].left.expect("moved by the bar");
    crate::drawn::click(&mut os, 560, bar_y);
    let twice = os.live().edits["log"].left.expect("moved by the bar");
    assert!(once > 300 && twice > once, "{once} then {twice}");
    assert_eq!((opened.get(), os.as_program(|| log.selection_start())), (0, 0), "no DoubleClick, the caret where it was");
    crate::drawn::wheel(&mut os, phai_surface::Rect::new(0, 0, 600, 200), 300, 100, -100_000.0, 0.0, false);
    // a line added by the program: the view follows the caret again
    crate::drawn::wheel(&mut os, phai_surface::Rect::new(0, 0, 600, 200), 300, 100, 400.0, 0.0, false);
    os.as_program(|| log.append_text("next\n"));
    assert_eq!(os.live().edits["log"].left, None);
}

/// A message shown from a text box's DoubleClick (Output's "This line names no file") where the program cannot
/// wait (a picture): the window keeps its words, and the message is over it.
#[test]
fn a_message_from_a_double_click_keeps_the_words() {
    use crate::drawn::Program;
    let (_win, area) = form::window("Output", "Output", (800, 300), true);
    let log = TextBox(form::control(area, "textarea", "log", "", "", Place { x: 0, y: 28, w: 800, h: 272, anchor: "left top right bottom", ..place() }));
    crate::os::props::word_wrap(log.hwnd(), false);
    log.set_read_only(true);
    log.append_text("error: no file here\nline 2\n");
    form::on(log.hwnd(), "dblclick", move || {
        crate::os::form::message_box(HWND(0), "This line names no file", "Output", crate::os::form::MessageBoxButtons::Ok, crate::os::form::MessageBoxIcon::Information);
    });
    let mut os = crate::os::Os::new();
    os.tick();
    os.open_text("log");
    os.tick();
    assert_eq!(os.as_program(|| log.text()), "error: no file here\nline 2\n");
    assert!(os.as_program(|| form::with_live(|l| l.dialog.as_ref().map(|d| d.message.clone()))).as_deref() == Some("This line names no file"));
    // the same from a timer's tick, words added there first (Output's lines come in on its timer)
    os.as_program(|| form::with_live(|l| l.dialog = None));
    let once = std::rc::Rc::new(std::cell::Cell::new(false));
    let _t = form::timer(10, true, move || {
        if !once.replace(true) {
            log.append_text("line 3\n");
            log.select(0, 0);
            crate::os::form::message_box(HWND(0), "From a tick", "Output", crate::os::form::MessageBoxButtons::Ok, crate::os::form::MessageBoxIcon::Information);
        }
    });
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(15));
        os.tick();
    }
    assert_eq!(os.as_program(|| log.text()), "error: no file here\nline 2\nline 3\n");
    assert!(os.as_program(|| form::with_live(|l| l.dialog.as_ref().map(|d| d.message.clone()))).as_deref() == Some("From a tick"));
}

/// A ListView's row double-clicked (New Project's template): its DoubleClick (`dblclick`) is heard, as on
/// Windows; a group's heading double-clicked opens nothing.
#[test]
fn a_list_row_double_clicked_is_heard() {
    use crate::drawn::Program;
    let (_win, area) = window();
    let v = ListView(form::control(area, "list", "templates", "", "", Place { w: 400, h: 300, ..place() }));
    form::set_columns(v.hwnd(), &[("Name", 200)]);
    v.groups_add("Basic");
    v.items_add(&["Windows program"]);
    v.items_add(&["Dialog"]);
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let o = opened.clone();
    form::on(v.hwnd(), "dblclick", move || o.borrow_mut().push(v.selected_index()));
    let mut os = crate::os::Os::new();
    os.tick();
    // the list's own rows: the heading, then the two
    os.as_program(|| v.select(1));
    os.open_row("templates", 2);
    os.open_row("templates", 0);
    assert_eq!(*opened.borrow(), [Some(1)], "the row chosen opened once, the heading not");
}

/// Two windows of one program: each its own controls and what it shows, the same ids kept apart; a closed
/// window's slots are the next window's, and nothing of it is left.
#[test]
fn two_windows_with_the_same_ids_are_kept_apart() {
    use crate::os::ctl::Label;
    let (main, area) = window();
    let name = TextBox(form::control(area, "edit", "name", "", "", place()));
    let note = Label(form::control(area, "label", "note", "", "หน้าต่างหลัก", place()));
    let (dlg, d_area) = form::window("Dialog", "เพิ่มการเชื่อมต่อ", (300, 200), false);
    let d_name = TextBox(form::control(d_area, "edit", "name", "", "", place()));
    let d_note = Label(form::control(d_area, "label", "note", "", "หน้าต่างที่สอง", place()));
    name.set_text("phai.phdb");
    d_name.set_text("db.example.com");
    assert_eq!((name.text().as_str(), d_name.text().as_str()), ("phai.phdb", "db.example.com"));
    assert_eq!((note.text().as_str(), d_note.text().as_str()), ("หน้าต่างหลัก", "หน้าต่างที่สอง"));
    d_name.set_enabled(false);
    assert!(name.enabled() && !d_name.enabled(), "one window's state is not the other's");
    // a control looked up by its id in the window whose event runs
    form::set_at(main.0);
    assert_eq!(crate::os::host::serve(main.0, crate::os::host::Ev::Tick).quit, false);
    assert_eq!(form::window_of(name.hwnd()), main.0);
    assert_eq!(form::window_of(d_name.hwnd()), dlg.0);
    // each window's own picture of itself
    let mut os = crate::os::Os::new();
    assert_eq!(crate::drawn::Program::form(&os).name, "Test");
    assert_eq!(crate::drawn::Program::live(&os).text.get("note").map(String::as_str), Some("หน้าต่างหลัก"));
    // the dialog closed: its slots are the next window's, the main window's untouched
    let slots = crate::os::form::WORLD.with(|w| w.borrow().ctls.len());
    form::close_with(dlg, form::DialogResult::Ok);
    form::forget_window(dlg.0);
    assert_eq!(form::take_result(dlg), form::DialogResult::Ok, "its answer kept until taken");
    for _ in 0..50 {
        let (again, a) = form::window("Dialog", "เพิ่มการเชื่อมต่อ", (300, 200), false);
        let t = TextBox(form::control(a, "edit", "name", "", "", place()));
        form::control(a, "label", "note", "", "", place());
        t.set_text("x");
        assert_eq!(form::take_result(again), form::DialogResult::Cancel, "nothing of the window that had the slot");
        form::forget_window(again.0);
    }
    assert_eq!(crate::os::form::WORLD.with(|w| w.borrow().ctls.len()), slots, "fifty dialogs opened and closed take no more slots");
    assert_eq!(os.as_program(|| name.text()), "phai.phdb", "the main window's untouched");
    assert!(crate::os::form::WORLD.with(|w| w.borrow().lives.len()) <= 1, "what the closed windows showed let go");
}

/// What a test's dialog does: its OK button answers Ok, Cancel answers Cancel; its method writes on its owner.
fn a_dialog(status: crate::os::ctl::Label) -> (HWND, TextBox) {
    let (dlg, area) = form::window("Ask", "ถาม", (300, 160), false);
    let p = |x| Place { x, y: 100, w: 80, h: 30, anchor: "", dock: "none", within: (300, 160), phone: "read" };
    let words = TextBox(form::control(area, "edit", "words", "", "", place()));
    let ok = form::control(area, "button", "ok", "", "OK", p(100));
    let cancel = form::control(area, "button", "cancel", "", "Cancel", p(200));
    form::set_dialog_result(ok, form::DialogResult::Ok);
    form::set_dialog_result(cancel, form::DialogResult::Cancel);
    form::set_default_buttons(dlg, Some(ok), Some(cancel));
    // its OK's method: the owner's status changed from the dialog's method (the owner lends what it shows)
    form::on(ok, "click", move || status.set_text(&format!("พิมพ์ {}", words.text())));
    (dlg, words)
}

/// A dialog over the main window (`show_dialog`), each on a thread of its own: the main window takes no clicks
/// while it is open, the program's code waits for its answer, Enter and Escape are its OK and Cancel.
#[test]
fn a_dialog_answers_and_its_owner_waits() {
    use crate::drawn::{Key, Program};
    use crate::os::ctl::Label;
    let (main, area) = window();
    let status = Label(form::control(area, "label", "status", "", "", place()));
    let p = Place { x: 0, y: 150, w: 100, h: 30, anchor: "", dock: "none", within: (400, 300), phone: "read" };
    let ask = form::control(area, "button", "ask", "", "ถาม", p);
    form::on(ask, "click", move || {
        let (dlg, _) = a_dialog(status);
        let r = form::show_dialog(main, dlg);
        let was = status.text();
        status.set_text(&format!("{was} / {r:?}"));
    });
    let times = Arc::new(AtomicUsize::new(0));
    let others = move |os: &mut crate::os::Os| {
        assert_eq!((os.form().name, os.form().title), ("Ask", "ถาม"));
        assert!(os.live().edits["words"].text.is_empty(), "a new dialog each time");
        if times.fetch_add(1, Ordering::SeqCst) == 0 {
            // words typed, then Enter: its AcceptButton
            os.live_mut().edits.get_mut("words").expect("its box").text = "สวัสดี".into();
            os.typed("words");
            os.key(Key::Enter);
        } else {
            os.key(Key::Escape);
        }
        assert!(os.closing(), "its answer closes it");
    };
    let ended = crate::os::run_with_windows(
        move |os| {
            let wait = |os: &mut crate::os::Os| {
                let t = std::time::Instant::now();
                while os.waiting() {
                    assert!(t.elapsed().as_secs() < 5, "the dialog's answer came");
                    os.tick();
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            };
            let c = *os.form().get("ask").unwrap();
            os.clicked(&c);
            assert!(os.waiting() && os.inert(), "the main window waits under its dialog, taking no clicks");
            os.clicked(&c);
            wait(os);
            assert_eq!(os.live().text["status"], "พิมพ์ สวัสดี / Ok", "OK's method wrote on its owner, then the answer");
            // again: Escape is Cancel
            os.clicked(&c);
            wait(os);
            assert!(os.live().text["status"].ends_with("/ Cancel"), "{}", os.live().text["status"]);
            assert!(!os.inert());
            "closed"
        },
        others,
    );
    assert_eq!(ended, "closed");
    // both dialogs let go: only the main window's slots in use
    let used = crate::os::form::WORLD.with(|w| w.borrow().ctls.iter().filter(|c| !c.kind.is_empty()).count());
    assert_eq!(used, 4, "the main window, its inside, its label and its button");
}

/// A window beside the main one (`show`): the program's code goes on at once, both take clicks, and a method of
/// one changes the other's controls.
#[test]
fn a_second_window_beside_the_main_one() {
    use crate::drawn::Program;
    use crate::os::ctl::Label;
    let (main, area) = window();
    let status = Label(form::control(area, "label", "status", "", "", place()));
    let p = Place { x: 0, y: 150, w: 100, h: 30, anchor: "", dock: "none", within: (400, 300), phone: "read" };
    let open = form::control(area, "button", "open", "", "เปิด", p);
    form::on(open, "click", move || {
        let (w, a) = form::window("Beside", "ข้าง", (200, 100), false);
        let hello = form::control(a, "button", "status", "", "ทักทาย", p);
        // the same id as the main window's label: its own
        form::on(hello, "click", move || {
            status.set_text("ทักจากหน้าต่างข้าง");
            form::close(w);
        });
        form::show(main, w, Box::new(()));
        status.set_text("เปิดแล้ว");
    });
    let ended = crate::os::run_with_windows(
        move |os| {
            let c = *os.form().get("open").unwrap();
            os.clicked(&c);
            assert!(!os.waiting(), "show does not wait");
            assert_eq!(os.live().text["status"], "เปิดแล้ว");
            let t = std::time::Instant::now();
            while os.live().text["status"] != "ทักจากหน้าต่างข้าง" {
                assert!(t.elapsed().as_secs() < 5, "the other window's click came");
                os.tick();
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            "closed"
        },
        |os: &mut crate::os::Os| {
            assert_eq!(os.form().name, "Beside");
            assert_eq!(os.live().text["status"], "ทักทาย", "its own control of the same id");
            let c = *os.form().get("status").unwrap();
            os.clicked(&c);
            assert!(os.closing());
        },
    );
    assert_eq!(ended, "closed");
}

/// A program that ends with its last window (`shutdown_on_last_window`): its first window opens another and
/// closes, and the other goes on, its clicks still the program's, until it closes itself.
#[test]
fn a_program_that_goes_on_until_its_last_window() {
    use crate::drawn::Program;
    use crate::os::ctl::Label;
    let (main, area) = window();
    let p = Place { x: 0, y: 50, w: 100, h: 30, anchor: "", dock: "none", within: (400, 300), phone: "read" };
    let open = form::control(area, "button", "open", "", "เปิด", p);
    form::on(open, "click", move || {
        let (w, a) = form::window("Session", "ต่ออยู่", (200, 100), false);
        let told = Label(form::control(a, "label", "told", "", "", place()));
        let b = form::control(a, "button", "b", "", "กด", p);
        form::on(b, "click", move || if told.text().is_empty() { told.set_text("ยังอยู่") } else { form::close(w) });
        form::show(HWND(0), w, Box::new(()));
        form::close(main);
    });
    crate::os::app::shutdown_on_last_window(true);
    static WENT_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    crate::os::run_with_windows(
        |os| {
            let c = *os.form().get("open").unwrap();
            os.clicked(&c);
            assert!(os.closing(), "the first window closes");
        },
        |os: &mut crate::os::Os| {
            // long enough for the first window to have gone
            for _ in 0..50 {
                os.tick();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(!os.closing(), "the other window is not closed with it");
            let c = *os.form().get("b").unwrap();
            os.clicked(&c);
            assert_eq!(os.live().text["told"], "ยังอยู่", "its program still answers");
            os.clicked(&c);
            assert!(os.closing());
            WENT_ON.store(true, std::sync::atomic::Ordering::SeqCst);
        },
    );
    crate::os::app::shutdown_on_last_window(false);
    assert!(WENT_ON.load(std::sync::atomic::Ordering::SeqCst), "the program waited for its last window");
}

/// A tab control with TabStrip off (an Options window's pages, chosen in a tree): its tabs are not drawn, its
/// pages are, the program choosing which.
#[test]
fn a_tab_control_without_its_strip_shows_its_pages() {
    use crate::drawn::Program;
    let (_, area) = window();
    let tabs = form::control(area, "tabs", "page_tabs", "", "", place());
    form::set_tabs(tabs, area, &["General", "Fonts"]);
    crate::os::props::tab_strip(tabs, false);
    let a = form::control(area, "label", "a", "", "หน้าแรก", place());
    form::set_page(a, "page_tabs", 0);
    let b = form::control(area, "label", "b", "", "หน้าสอง", place());
    form::set_page(b, "page_tabs", 1);
    crate::os::ctl::TabControl(tabs).select_tab(1);
    let os = crate::os::Os::new();
    assert!(os.form().get("page_tabs").is_none(), "no strip drawn");
    assert!(os.form().get("a").is_some() && os.live().hidden.contains("a") && !os.live().hidden.contains("b"), "the page chosen shown");
}

#[test]
fn a_picture_from_memory_or_a_file_and_none_from_what_is_no_picture() {
    let (_, area) = window();
    let p = PictureBox(form::control(area, "picture", "logo", "", "", place()));
    // a 2 x 1 picture, written by phai-image as any PNG
    let png = phai_image::png::encode(&phai_image::Image { width: 2, height: 1, rgba: vec![255, 0, 0, 255, 0, 0, 255, 128] });
    p.set_image(&png);
    let size = || form::with_live(|l| l.images.get("logo").map(|i| (i.w, i.h)));
    assert_eq!(size(), Some((2, 1)));
    p.set_image(b"not a picture");
    assert_eq!(size(), None, "what is no picture takes the old one off");
    let file = std::env::temp_dir().join(format!("phai-ui-picture-{}.png", std::process::id()));
    std::fs::write(&file, &png).unwrap();
    p.load(&file.to_string_lossy());
    assert_eq!(size(), Some((2, 1)));
    p.load(&file.with_extension("gone").to_string_lossy());
    assert_eq!(size(), None, "a file not there shows none");
    let _ = std::fs::remove_file(&file);
}

/// A picture's wait (`PHAI_PICTURE_WAIT`, Studio's Output on Alpine-Phai): its timers tick as often as the program's
/// time says, however slowly the machine runs them - here a tick that takes 150 ms of the machine's at the start
/// (as one sleep of a busy VM did). A 50 ms timer in 100 ms: twice; what it did (lines in the box, a message) is
/// drawn. Before, the wait was the machine's: it ended before the timer had ticked, and the picture showed an
/// empty box and no message.
#[test]
fn a_picture_s_wait_ticks_its_timers_however_slow_the_machine() {
    use crate::drawn::Program;
    let (win, area) = form::window("Output", "Output", (800, 300), true);
    let log = TextBox(form::control(area, "textarea", "text", "readonly", "", Place { x: 0, y: 28, w: 800, h: 272, anchor: "all", ..place() }));
    crate::os::props::word_wrap(log.hwnd(), false);
    log.set_read_only(true);
    let slow = std::rc::Rc::new(std::cell::Cell::new(false));
    let _stall = form::timer(1, true, move || {
        if !slow.replace(true) {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    });
    let ticks = std::rc::Rc::new(std::cell::Cell::new(0));
    let n = ticks.clone();
    let _flush = form::timer(50, true, move || {
        n.set(n.get() + 1);
        if n.get() == 1 {
            log.append_text("error: no file here\nline 2\n");
            log.select(0, 0);
            log.scroll_to_caret();
            form::message_box(win, "This line names no file", "Output", form::MessageBoxButtons::Ok, form::MessageBoxIcon::Information);
        }
    });
    let mut os = crate::os::Os::new();
    os.tick();
    // the clock the program's timers went by is wound back after: they go by the machine's again
    crate::os::host::picture_wait(&mut os, 100);
    assert_eq!(ticks.get(), 2, "a 50 ms timer in 100 ms of the program's time");
    assert_eq!(os.as_program(|| log.text()), "error: no file here\nline 2\n");
    assert_eq!(os.live().dialog.as_ref().map(|d| d.message.as_str()), Some("This line names no file"));
    let held = crate::os::form::now();
    std::thread::sleep(std::time::Duration::from_millis(2));
    assert!(crate::os::form::now() > held, "the machine's clock again");
    // drawn: the message over the window, and the box's words
    let both = crate::drawn::picture_scaled(&mut os, None);
    let dialog = os.live_mut().dialog.take();
    let words = crate::drawn::picture_scaled(&mut os, None);
    if let Some(e) = os.live_mut().edits.get_mut("text") {
        e.text.clear();
        e.caret = 0;
    }
    let none = crate::drawn::picture_scaled(&mut os, None);
    let differ = |a: &phai_display::canvas::Canvas, b: &phai_display::canvas::Canvas| a.px.iter().zip(&b.px).filter(|(x, y)| x != y).count();
    assert!(dialog.is_some() && differ(&both, &words) > 1000, "the message drawn ({} pixels)", differ(&both, &words));
    assert!(differ(&words, &none) > 100, "the box's words drawn ({} pixels)", differ(&words, &none));
}

/// A form held in a panel of another window ([`form::window_in`], what a user control's `create_in` does on
/// Linux): its controls and the window's are kept apart though their ids are the same, are laid out in the panel
/// and resized with it, hear their own events (a click, a timer, a message box over the window), are hidden with
/// the panel and with no room; closed, nothing of it is left, and made again takes no more; a form held in a
/// panel of a held form (nested twice) follows that panel; one put in after the window is shown is drawn.
#[test]
fn a_form_held_in_another_s_panel() {
    use crate::drawn::Program;
    use crate::os::ctl::{Button, Panel};
    let (win, area) = form::window("Main", "Main", (400, 300), true);
    let at = |x, y, w, h, anchor| Place { x, y, w, h, anchor, dock: "none", within: (400, 300), phone: "read" };
    let outer_text = TextBox(form::control(area, "textarea", "text", "", "", at(0, 0, 400, 100, "left top right")));
    let pane = Panel(form::control(area, "panel", "pane", "", "", at(0, 100, 400, 200, "all")));
    let outer_clicks = std::rc::Rc::new(std::cell::Cell::new(0));
    let outer_go = Button(form::control(area, "button", "go", "", "Go", at(300, 0, 80, 24, "")));
    let c = outer_clicks.clone();
    form::on(outer_go.hwnd(), "click", move || c.set(c.get() + 1));
    // the held form, designed 200 x 100: the same ids as the window's
    let held = |parent: HWND| {
        form::set_next_parent(parent);
        let (me, inside) = form::window("Output", "Output", (200, 100), false);
        let hp = |x, y, w, h, anchor| Place { x, y, w, h, anchor, dock: "none", within: (200, 100), phone: "read" };
        let text = TextBox(form::control(inside, "textarea", "text", "", "", hp(0, 20, 200, 80, "all")));
        let go = Button(form::control(inside, "button", "go", "", "Go", hp(150, 0, 50, 20, "top right")));
        let clicks = std::rc::Rc::new(std::cell::Cell::new(0));
        let c = clicks.clone();
        form::on(go.hwnd(), "click", move || c.set(c.get() + 1));
        let ticks = std::rc::Rc::new(std::cell::Cell::new(0));
        let t = ticks.clone();
        let _timer = form::timer(10, true, move || {
            t.set(t.get() + 1);
            if t.get() == 1 {
                text.append_text("from its timer\n");
            }
        });
        form::keep_in(me, Box::new(()));
        (me, text, go, clicks, ticks)
    };
    let (inner, inner_text, _inner_go, inner_clicks, ticks) = held(pane.hwnd());
    outer_text.set_text("the window's");
    inner_text.set_text("the held form's");
    assert_eq!((outer_text.text().as_str(), inner_text.text().as_str()), ("the window's", "the held form's"), "the same id, two controls");
    let mut os = crate::os::Os::new();
    os.tick();
    let ids: Vec<&str> = os.form().controls.iter().map(|c| c.id).collect();
    assert!(ids.contains(&"text") && ids.contains(&"pane/text") && ids.contains(&"pane/go"), "{ids:?}");
    // laid out in the panel, grown with it from the size it was designed at, and with the window
    let rects = |os: &crate::os::Os, w: i32, h: i32| {
        let r = os.form().layout_live(phai_surface::Rect::new(0, 0, w, h), os.live());
        let of = |id: &str| r[os.form().controls.iter().position(|c| c.id == id).unwrap()];
        (of("pane"), of("pane/text"), of("pane/go"))
    };
    let (p, t, g) = rects(&os, 400, 300);
    assert_eq!((p, t, g), (phai_surface::Rect::new(0, 100, 400, 200), phai_surface::Rect::new(0, 120, 400, 180), phai_surface::Rect::new(350, 100, 50, 20)));
    let (p, t, g) = rects(&os, 600, 500);
    assert_eq!((p.h, t, g.x), (400, phai_surface::Rect::new(0, 120, 600, 380), 550), "resized with the panel");
    // its own events: a click on its Go is its, not the window's; its timer ticks in the window
    os.clicked(os.form().get("pane/go").unwrap());
    assert_eq!((inner_clicks.get(), outer_clicks.get()), (1, 0));
    os.clicked(os.form().get("go").unwrap());
    assert_eq!((inner_clicks.get(), outer_clicks.get()), (1, 1));
    std::thread::sleep(std::time::Duration::from_millis(15));
    os.tick();
    assert!(ticks.get() >= 1);
    assert_eq!(os.live().edits["pane/text"].text, "the held form'sfrom its timer\n");
    assert_eq!(os.live().edits["text"].text, "the window's");
    // a message box from its code: over the window
    os.as_program(|| crate::os::form::message_box(inner, "From the held form", "Output", form::MessageBoxButtons::Ok, form::MessageBoxIcon::Information));
    assert_eq!(os.live().dialog.as_ref().map(|d| d.message.as_str()), Some("From the held form"));
    os.live_mut().dialog = None;
    // drawn inside the panel: a picture with its words differs from one without, only inside the panel
    let with = crate::drawn::picture_scaled(&mut os, None);
    let words = os.live().edits["pane/text"].text.clone();
    os.live_mut().edits.get_mut("pane/text").unwrap().text.clear();
    let without = crate::drawn::picture_scaled(&mut os, None);
    os.live_mut().edits.get_mut("pane/text").unwrap().text = words;
    // `PHAI_TEST_SHOTS=folder`: the picture kept there, to look at (on Windows and on Linux)
    if let Ok(dir) = std::env::var("PHAI_TEST_SHOTS") {
        let _ = crate::drawn::save_png(&with, &std::path::Path::new(&dir).join("held-form-in-panel.png"));
    }
    let ys: Vec<usize> = with.px.iter().zip(&without.px).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i / with.w).collect();
    assert!(!ys.is_empty() && ys.iter().all(|y| *y >= 100), "its words drawn in the panel (rows {:?})", ys.first());
    // hidden with the panel, with no room, and hidden itself; shown again
    os.as_program(|| pane.set_visible(false));
    assert!(os.live().out_of_sight().contains("pane/text"));
    os.as_program(|| pane.set_visible(true));
    os.as_program(|| Panel(inner).set_visible(false));
    assert!(os.live().out_of_sight().contains("pane/go"), "the held form hidden");
    os.as_program(|| Panel(inner).set_visible(true));
    assert!(os.live().out_of_sight().is_empty());
    let (p, t, _) = rects(&os, 400, 100);
    assert_eq!((p.h, t.w, t.h), (0, 0, 0), "a panel with no room: nothing of it");
    // nested twice: a form held in a panel of the held form, its ids under both names
    let deep_panel = os.as_program(|| {
        form::set_next_parent(pane.hwnd());
        let (_, ins) = form::window("Holder", "Holder", (200, 100), false);
        let p2 = form::control(ins, "panel", "box", "", "", Place { x: 0, y: 50, w: 200, h: 50, anchor: "left right bottom", dock: "none", within: (200, 100), phone: "read" });
        form::set_next_parent(p2);
        let (deep, ins2) = form::window("Deep", "Deep", (100, 50), false);
        let t3 = TextBox(form::control(ins2, "textarea", "text", "", "", Place { x: 0, y: 0, w: 100, h: 50, anchor: "all", dock: "none", within: (100, 50), phone: "read" }));
        t3.set_text("deep");
        (deep, t3)
    });
    // put in after the window was shown: its form made again after the program's method
    os.tick();
    let ids: Vec<&str> = os.form().controls.iter().map(|c| c.id).collect();
    assert!(ids.contains(&"pane#2/box/text"), "{ids:?}");
    let r = os.form().layout_live(phai_surface::Rect::new(0, 0, 400, 300), os.live());
    let of = |id: &str| r[os.form().controls.iter().position(|c| c.id == id).unwrap()];
    assert_eq!(of("pane#2/box"), phai_surface::Rect::new(0, 250, 400, 50), "the inner panel at the held form's bottom, as wide as the window");
    assert_eq!(of("pane#2/box/text"), of("pane#2/box"), "the deepest fills it");
    assert_eq!(os.as_program(|| deep_panel.1.text()), "deep");
    // closed: nothing of it left (controls, what they show, timers), the window goes on; made again: no more
    let (slots, timers) = WORLD_COUNTS();
    os.as_program(|| form::close(inner));
    os.tick();
    assert!(!os.closing(), "the window stays");
    assert!(!os.form().controls.iter().any(|c| c.id.starts_with("pane/")), "its controls gone from the form");
    assert!(!os.live().edits.contains_key("pane/text"), "what it showed let go");
    assert!(form::ctl_of(inner_text.hwnd()).is_none_or(|c| c.1 != "pane/text"));
    let (again, again_text, _, _, _) = os.as_program(|| held(pane.hwnd()));
    os.tick();
    assert_eq!(os.as_program(|| again_text.text()), "", "made again: as new");
    assert!(os.form().get("pane/text").is_some());
    let (slots2, timers2) = WORLD_COUNTS();
    assert!(slots2 <= slots && timers2 <= timers, "slots {slots} -> {slots2}, timers {timers} -> {timers2}");
    let _ = (again, win);
}

/// Forms held in the panels of a tab control's pages (Studio's bottom panel: Error List, Output, Find Results):
/// only the page shown has its held form seen, whichever page is chosen, before or after the forms are put in.
#[test]
fn forms_held_in_the_pages_of_tabs() {
    use crate::drawn::Program;
    use crate::os::ctl::{Panel, TabControl};
    let (_win, area) = form::window("Main", "Main", (400, 300), true);
    let at = |x, y, w, h| Place { x, y, w, h, anchor: "all", dock: "none", within: (400, 300), phone: "read" };
    let tabs = TabControl(form::control(area, "tabs", "tabs", "", "", at(0, 0, 400, 26)));
    form::set_tabs(tabs.hwnd(), area, &["Errors", "Output", "Found"]);
    let panes: Vec<Panel> = ["a", "b", "c"].iter().enumerate().map(|(i, id)| {
        let p = Panel(form::control(area, "panel", id, "", "", at(0, 26, 400, 274)));
        form::set_page(p.hwnd(), "tabs", i);
        p
    }).collect();
    let held = |parent: HWND| {
        form::set_next_parent(parent);
        let (me, inside) = form::window("Held", "Held", (200, 100), false);
        TextBox(form::control(inside, "textarea", "text", "", "", Place { x: 0, y: 0, w: 200, h: 100, anchor: "all", dock: "none", within: (200, 100), phone: "read" }));
        form::keep_in(me, Box::new(()));
    };
    held(panes[0].hwnd());
    let mut os = crate::os::Os::new();
    os.tick();
    let seen = |os: &crate::os::Os| -> Vec<String> {
        let gone = os.live().out_of_sight();
        ["a/text", "b/text", "c/text"].iter().filter(|id| os.form().get(id).is_some() && !gone.contains(*id) && !os.live().hidden.contains(**id)).map(|s| s.to_string()).collect()
    };
    os.as_program(|| {
        held(panes[1].hwnd());
        held(panes[2].hwnd());
        tabs.select_tab(1);
    });
    os.tick();
    assert_eq!(seen(&os), ["b/text"]);
    for k in [0, 2, 1, 0] {
        os.as_program(|| tabs.select_tab(k));
        os.tick();
        assert_eq!(seen(&os), [["a/text", "b/text", "c/text"][k]], "page {k}");
    }
}

/// How many control slots and timers this thread's world holds.
#[allow(non_snake_case)]
fn WORLD_COUNTS() -> (usize, usize) {
    crate::os::form::WORLD.with(|w| (w.borrow().ctls.len(), w.borrow().timers.len()))
}

/// A panel the program draws itself (a remote desktop's screen) over the window's whole width: its Paint is run when
/// it is shown, when its size changes and when asked, once however often; what it drew is on the window.
#[test]
fn a_panel_is_drawn_by_its_program() {
    use crate::drawn::Program;
    use crate::os::ctl::Panel;
    let (_, area) = window();
    let at = Place { x: 10, y: 20, w: 380, h: 270, anchor: "all", dock: "none", within: (400, 300), phone: "read" };
    let p = Panel(form::control(area, "panel", "screen", "", "", at));
    let count = Arc::new(AtomicUsize::new(0));
    let sizes = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (n, s) = (count.clone(), sizes.clone());
    crate::os::paint::on_paint(p.hwnd(), move |e| {
        n.fetch_add(1, Ordering::Relaxed);
        s.lock().unwrap().push((e.width, e.height));
        e.clear("#102030");
        // two pixels wide: red, then green (blue, green, red, as a screen's capture)
        e.draw_pixels(&[0, 0, 255, 0, 0, 255, 0, 0], (2, 1), (100, 100, 2, 1));
        e.fill_rect(-50, 200, 5000, 5000, "#ffffff");
        assert!(e.text_size("Connecting").0 > 20);
    });
    assert_eq!(p.client_size(), (380, 270), "as designed, before it is shown");
    let mut os = crate::os::Os::new();
    os.tick();
    os.tick();
    assert_eq!(count.load(Ordering::Relaxed), 1, "once, when it is shown");
    let c = crate::drawn::picture_scaled(&mut os, None);
    let px = |x: usize, y: usize| c.px[y * c.w + x] & 0xff_ffff;
    assert_eq!(px(50, 60), 0x10_20_30);
    assert_eq!((px(110, 120), px(111, 120), px(112, 120)), (0xff_00_00, 0x00_ff_00, 0x10_20_30));
    assert_eq!(px(300, 250), 0xff_ff_ff);
    assert_ne!(px(5, 250), 0xff_ff_ff, "nothing outside the panel");
    assert_ne!(px(300, 295), 0xff_ff_ff);
    // asked a thousand times: once
    os.as_program(|| (0..1000).for_each(|_| p.invalidate()));
    os.tick();
    assert_eq!(count.load(Ordering::Relaxed), 2);
    // hidden: when it is seen again
    os.as_program(|| {
        p.hide();
        p.invalidate();
    });
    os.tick();
    assert_eq!(count.load(Ordering::Relaxed), 2);
    os.as_program(|| p.show());
    os.tick();
    assert_eq!(count.load(Ordering::Relaxed), 3);
    // the window larger: its size is the panel's as it is laid out, and it is drawn for it
    let mut look = crate::drawn::new_look();
    crate::drawn::render_at(&mut phai_display::canvas::Canvas::new(500, 400), &mut look, &mut os, None, 1.0);
    os.tick();
    assert_eq!(sizes.lock().unwrap().last(), Some(&(480, 370)));
    assert_eq!(os.as_program(|| p.client_size()), (480, 370));
}

/// The mouse on a panel: where from its corner, what a held button does outside it, a double click, the wheel; the
/// controls over it and the disabled panel hear their own or nothing.
#[test]
fn a_panel_hears_the_mouse() {
    use crate::drawn::{press, wheel_with, Pointer, Program};
    use crate::os::ctl::{Button, Panel};
    use crate::os::events::MouseButton;
    let (_, area) = window();
    let at = |x, y, w, h| Place { x, y, w, h, ..place() };
    let p = Panel(form::control(area, "panel", "screen", "", "", at(10, 20, 200, 100)));
    let b = Button(form::control(area, "button", "over", "", "OK", at(50, 50, 60, 24)));
    let log = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    for event in ["mousedown", "mouseup", "mousemove"] {
        let l = log.clone();
        form::on_mouse(p.hwnd(), event, move |e| l.lock().unwrap().push(format!("{event} {},{} {:?}", e.x, e.y, e.button)));
    }
    let l = log.clone();
    form::on_wheel(p.hwnd(), move |e| l.lock().unwrap().push(format!("wheel {}", e.delta)));
    for event in ["click", "dblclick", "mouseenter", "mouseleave"] {
        let l = log.clone();
        form::on(p.hwnd(), event, move || l.lock().unwrap().push(event.into()));
    }
    let mut os = crate::os::Os::new();
    os.tick();
    let said = || std::mem::take(&mut *log.lock().unwrap());
    let inside = phai_surface::Rect::new(0, 0, 400, 300);
    let (left, right) = (phai_input::BTN_LEFT as u32, phai_input::BTN_RIGHT as u32);
    let go = |os: &mut crate::os::Os, x: i32, y: i32, button: u32, down: bool| crate::drawn::measure(&mut |s| { press(os, s, inside, x, y, button, down); });
    os.pointer(Pointer::Move(15, 22));
    assert_eq!(said(), ["mouseenter", "mousemove 5,2 None"]);
    go(&mut os, 15, 22, left, true);
    // outside, the button held: still its own
    os.pointer(Pointer::Move(390, 290));
    go(&mut os, 390, 290, left, false);
    assert_eq!(said(), ["mousedown 5,2 Left", "mousemove 380,270 Left", "mouseup 380,270 Left"], "let go outside: no click");
    os.pointer(Pointer::Move(391, 290));
    assert_eq!(said(), ["mouseleave"]);
    for down in [true, false, true, false] {
        go(&mut os, 20, 30, left, down);
    }
    assert_eq!(said(), ["mousedown 10,10 Left", "click", "mouseup 10,10 Left", "mousedown 10,10 Left", "dblclick", "click", "mouseup 10,10 Left"]);
    go(&mut os, 20, 30, right, true);
    go(&mut os, 20, 30, right, false);
    assert_eq!(said(), ["mousedown 10,10 Right", "mouseup 10,10 Right"]);
    crate::drawn::measure(&mut |s| { wheel_with(&mut os, s, inside, 20, 30, 0.0, 48.0, false); });
    crate::drawn::measure(&mut |s| { wheel_with(&mut os, s, inside, 20, 30, 0.0, -96.0, false); });
    assert_eq!(said(), ["wheel -120", "wheel 240"], "down is less than 0, as on Windows");
    // the button over it is clicked, not the panel
    go(&mut os, 60, 60, left, true);
    go(&mut os, 60, 60, left, false);
    assert!(said().is_empty());
    // a menu opens while a button is held: told it was let go, once
    go(&mut os, 20, 30, left, true);
    os.live_mut().menu = Some(phai_surface::Menu::default());
    os.tick();
    os.tick();
    assert_eq!(said(), ["mousedown 10,10 Left", "mouseup 10,10 Left"]);
    os.live_mut().menu = None;
    os.as_program(|| p.set_enabled(false));
    go(&mut os, 20, 30, left, true);
    go(&mut os, 20, 30, left, false);
    assert!(said().is_empty(), "off: nothing");
    assert_eq!(crate::os::input::button_of(0x112), MouseButton::Middle);
    let _ = b;
}

/// The form's keys before its controls' (KeyPreview): what each key is, the letter in the language typed, what is
/// kept, what stays held when the keyboard goes elsewhere; without KeyPreview, only while no control has it.
#[test]
fn a_form_hears_the_keys_first() {
    use crate::drawn::{Program, RawKey};
    let (win, area) = window();
    let b = TextBox(form::control(area, "edit", "name", "", "", place()));
    let log = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    for event in ["keydown", "keyup"] {
        let l = log.clone();
        form::on_key(win, event, move |e| {
            l.lock().unwrap().push(format!("{event} {:02X}{}{}{}", e.key, if e.ctrl { " ctrl" } else { "" }, if e.shift { " shift" } else { "" }, if e.alt { " alt" } else { "" }));
            // the arrows are its own
            if e.key == 0x25 {
                e.set_handled();
            }
        });
    }
    let l = log.clone();
    form::on_key_press(win, move |e| {
        l.lock().unwrap().push(format!("press {}", e.ch));
        if e.ch == 'ฟ' {
            e.set_handled();
        }
    });
    let mut os = crate::os::Os::new();
    let said = || std::mem::take(&mut *log.lock().unwrap());
    let key = |code: u16, down: bool| RawKey { code, down, repeat: false, shift: false, ctrl: false, alt: false, group: 0 };
    // no control has the keyboard: heard
    assert!(!os.raw_key(key(30, true)), "not kept: the window's own after it");
    os.raw_key(key(30, false));
    assert_eq!(said(), ["keydown 41", "press a", "keyup 41"]);
    // a text box has it and the form does not preview: not heard
    os.as_program(|| b.focus());
    os.raw_key(key(30, true));
    os.raw_key(key(30, false));
    assert!(said().is_empty());
    os.as_program(|| form::set_key_preview(win, true));
    os.as_program(|| form::on_key_press(area, |_| {}));
    os.tick();
    // in Thai: the same key, its own letter, kept from the text box
    assert!(os.raw_key(RawKey { group: 1, ..key(30, true) }));
    assert!(os.raw_key(key(105, true)), "an arrow, kept");
    // Ctrl+C: no letter
    os.raw_key(key(29, true));
    os.raw_key(RawKey { ctrl: true, ..key(46, true) });
    assert_eq!(said(), ["keydown 41", "press ฟ", "keydown 25", "keydown 11 ctrl", "keydown 43 ctrl"]);
    // a key held says itself again
    os.raw_key(RawKey { ctrl: true, repeat: true, ..key(46, true) });
    assert_eq!(said(), ["keydown 43 ctrl"]);
    // to another window with them held: each let go, once
    assert!(os.keys_let_go());
    assert_eq!(said(), ["keyup 41", "keyup 25", "keyup 11", "keyup 43"]);
    os.raw_key(key(29, false));
    os.raw_key(key(999, true));
    assert!(said().is_empty(), "what it was not told went down is not let go");
}

/// Full screen asked for and given back; the clipboard's words from the desktop and to it; FormClosed once, its
/// controls still to be read.
#[test]
fn full_screen_the_clipboard_and_closed() {
    use crate::drawn::{Order, Program};
    use crate::os::ctl::Button;
    let (win, area) = window();
    let b = TextBox(form::control(area, "edit", "name", "", "", place()));
    let full = Button(form::control(area, "button", "full", "", "", place()));
    let paste = Button(form::control(area, "button", "paste", "", "", place()));
    form::on(full.hwnd(), "click", move || form::set_full_screen(win, !form::is_full_screen(win)));
    form::on(paste.hwnd(), "click", move || {
        b.set_text(&crate::os::app::clipboard_text());
        crate::os::app::set_clipboard_text("ไปที่เดสก์ท็อป");
        assert_eq!(crate::os::app::clipboard_text(), "ไปที่เดสก์ท็อป", "its own at once");
    });
    let last = Arc::new(std::sync::Mutex::new(Vec::new()));
    let l = last.clone();
    form::on_closed(win, move || l.lock().unwrap().push(b.text()));
    crate::os::run_with_windows(
        move |os| {
            let (full, paste) = (*os.form().get("full").unwrap(), *os.form().get("paste").unwrap());
            for _ in 0..2 {
                os.clicked(&full);
                assert_eq!(os.order(), Some(Order::Fullscreen));
                assert_eq!(os.order(), None, "asked once");
            }
            os.clipboard(Arc::new(|| Some("จากโปรแกรมอื่น".into())));
            os.clicked(&paste);
            assert_eq!(os.live().edits["name"].text, "จากโปรแกรมอื่น");
            assert_eq!(os.clipboard_out().as_deref(), Some("ไปที่เดสก์ท็อป"));
            assert_eq!(os.clipboard_out(), None);
            Program::closing(os);
        },
        |_| {},
    );
    assert_eq!(*last.lock().unwrap(), ["จากโปรแกรมอื่น"]);
}

/// A combo typed in whose list is empty (the first ID ever typed in Phai Desk): a click on its box gives it the
/// keyboard and no empty list over what is under it; what is typed is its words, and a method reads them.
#[test]
fn an_editable_combo_with_nothing_to_choose_is_typed_in() {
    use crate::drawn::{form_key, measure, press, Key, Program};
    use crate::os::ctl::ComboBox;
    let (_win, area) = window();
    let combo = ComboBox(form::control(area, "combo", "who", "", "", Place { x: 10, y: 10, w: 200, h: 24, anchor: "", dock: "none", within: (400, 300), phone: "read" }));
    crate::os::props::editable(combo.hwnd(), true);
    form::set_items(combo.hwnd(), &[]);
    let mut os = crate::os::Os::new();
    os.tick();
    let at = phai_surface::Rect::new(0, 0, 400, 300);
    for down in [true, false] {
        measure(&mut |s| {
            press(&mut os, s, at, 60, 22, phai_input::BTN_LEFT as u32, down);
        });
    }
    assert_eq!(os.live().focus.as_deref(), Some("who"), "the keyboard is its");
    assert!(!os.live().combos["who"].open, "no list of nothing");
    for c in "12".chars() {
        measure(&mut |s| {
            assert!(form_key(&mut os, s, at, Key::Char(c), None), "{c}");
        });
    }
    assert_eq!(os.as_program(|| combo.text()), "12");
    // and they are drawn, though there is nothing to choose
    let typed = crate::drawn::picture_scaled(&mut os, None);
    let words = os.live_mut().combos.get_mut("who").unwrap().words.take();
    let empty = crate::drawn::picture_scaled(&mut os, None);
    os.live_mut().combos.get_mut("who").unwrap().words = words;
    assert!(typed.px.iter().zip(&empty.px).filter(|(a, b)| a != b).count() > 20, "the words typed are seen");
    os.as_program(|| combo.items_add("987 654 321"));
    assert_eq!(os.as_program(|| combo.text()), "12", "a line added leaves what is typed");
    // with something to choose: its arrow opens the list, its words do not, and typing goes on while it is open
    for (x, open) in [(60, false), (200, true)] {
        measure(&mut |s| {
            press(&mut os, s, at, x, 22, phai_input::BTN_LEFT as u32, true);
            press(&mut os, s, at, x, 22, phai_input::BTN_LEFT as u32, false);
        });
        assert_eq!(os.live().combos["who"].open, open, "at {x}");
    }
    measure(&mut |s| {
        assert!(form_key(&mut os, s, at, Key::Char('3'), None));
    });
    assert_eq!(os.as_program(|| combo.text()), "123");
}

/// A dialog opened has the keyboard in its first box, its words chosen (Phai Desk's Rename: typed over at once); one
/// whose code gave the keyboard to another keeps it there.
#[test]
fn a_dialog_opens_with_the_keyboard_in_its_first_box() {
    use crate::drawn::{Key, Program};
    use crate::os::ctl::Control;
    let (_, area) = window();
    let a = TextBox(form::control(area, "edit", "answer", "", "", place()));
    let b = TextBox(form::control(area, "edit", "other", "", "", Place { y: 60, ..place() }));
    a.set_text("เก่า.txt");
    let mut os = crate::os::Os::new();
    os.first_focus();
    assert_eq!(os.live().focus.as_deref(), Some("answer"));
    for c in ['n', 'w'] {
        crate::drawn::key(&mut os, Key::Char(c), None);
    }
    assert_eq!(os.as_program(|| a.text()), "nw", "typed over the words chosen");
    os.as_program(|| Control::focus(b));
    os.first_focus();
    assert_eq!(os.live().focus.as_deref(), Some("other"), "its code's choice stays");
}

/// A window with a timer comes back often, and is drawn only for what changed: a progress bar that flows, or a box
/// open over it, keeps it drawn (Studio, left alone on the Server, was drawn at every step, 2027-01-01).
#[test]
fn a_timer_alone_does_not_keep_the_window_drawn() {
    use crate::drawn::Program;
    let (win, area) = window();
    let _t = form::timer(60_000, true, || {});
    let mut os = crate::os::Os::new();
    os.tick();
    assert!(os.busy() && !os.moving());
    assert!(!os.tick(), "no timer due: nothing to draw");
    drop(os);
    let bar = form::control(area, "progress", "bar", "", "", place());
    let mut os = crate::os::Os::new();
    os.tick();
    assert!(os.moving(), "it flows");
    os.as_program(|| crate::os::ctl::ProgressBar(bar).set_visible(false));
    assert!(!os.moving(), "hidden, it does not");
    let _ = win;
}
