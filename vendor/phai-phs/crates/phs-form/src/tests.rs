use super::*;

fn c(kind: Kind, id: &'static str, text: &'static str, class: &'static str, y: i32, on_click: &'static str) -> Control<'static> {
    Control { kind, id, text, bounds: [10, y, 200, 30], anchor: 0, class, image: "", font_size: 0, bold: false, on_click }
}

fn form() -> &'static Form<'static> {
    static CONTROLS: std::sync::OnceLock<Vec<Control<'static>>> = std::sync::OnceLock::new();
    static FORM: std::sync::OnceLock<Form<'static>> = std::sync::OnceLock::new();
    FORM.get_or_init(|| {
        let controls = CONTROLS.get_or_init(|| {
            vec![
                c(Kind::Label, "said", "", "", 0, ""),
                c(Kind::Edit, "name", "ชื่อ", "", 40, ""),
                c(Kind::Edit, "pin", "", "password", 80, ""),
                c(Kind::Check, "vip", "ลูกค้าประจำ", "", 120, ""),
                c(Kind::Combo, "kind", "ปลีก\nส่ง", "", 160, ""),
                c(Kind::Button, "save", "บันทึก", "primary", 200, "save_click"),
                c(Kind::Button, "secret", "ลับ", "", 240, "secret_click"),
                c(Kind::List, "grid", "", "", 280, ""),
            ]
        });
        Form { name: "Customer", title: "ลูกค้า", size: [400, 400], controls }
    })
}

fn post_req(target: &str, body: &str) -> Request {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let http = phai_http::Request {
        method: "POST".into(),
        target: target.into(),
        path: path.into(),
        query: query.into(),
        minor: 1,
        headers: vec![("host".into(), "localhost".into()), ("content-type".into(), "application/x-www-form-urlencoded".into())],
        body: body.as_bytes().to_vec(),
    };
    Request::new(http, path.to_string(), false)
}

#[derive(Default)]
struct Me {
    loads: usize,
    clicks: Vec<String>,
}

fn load(me: &mut Me, ui: &mut Ui) -> Result<()> {
    me.loads += 1;
    ui.show("secret", false);
    ui.table("grid", vec!["รหัส".into(), "ชื่อ".into()], vec![vec!["1".into(), "<ไผ่>".into()]]);
    Ok(())
}

/// The page on GET: the form as plain HTML, the token, the action keeping the query, the table.
#[test]
fn a_form_is_a_page() {
    let req = Request::get("/customer?id=5");
    let mut me = Me::default();
    let html = show(&req, form(), &mut me, load).unwrap();
    let h = html.as_str();
    assert!(h.contains("action=\"/customer?id=5&amp;form\""), "{h}");
    assert!(h.contains(&format!("name=\"_csrf\" value=\"{}\"", req.csrf())));
    assert!(h.contains("name=\"_press\" value=\""), "a press to send once: {h}");
    assert!(h.contains("<table id=\"grid\"") && h.contains("&lt;ไผ่&gt;") && h.contains("<th scope=\"col\" dir=\"auto\">รหัส</th>"), "{h}");
    assert!(!h.contains("secret"), "hidden by load: not on the page");
    assert!(h.contains("value=\"save\""));
    assert_eq!(me.loads, 1);
    let thai = Request::get("/%E0%B8%A5%E0%B8%B9%E0%B8%81%E0%B8%84%E0%B9%89%E0%B8%B2");
    assert_eq!(action(&thai), "/%E0%B8%A5%E0%B8%B9%E0%B8%81%E0%B8%84%E0%B9%89%E0%B8%B2?form", "Thai in the address encoded");
    assert_eq!(here(&Request::get("/x?a=1&form&b=%26")), "/x?a=1&b=%26", "the action left out, the rest whole");
}

/// A button: typed words read, the method called once, back to the page (303) with its query;
/// a hidden button cannot be pressed; `go` sends elsewhere.
#[test]
fn a_button_posts_back() {
    let mut me = Me::default();
    let req = post_req("/customer?id=5&form", "_csrf=x&name=%E0%B9%84%E0%B8%9C%E0%B9%88&vip=on&kind=1&button=save");
    let mut seen = String::new();
    let r = post(&req, form(), &mut me, load, |me, ui, c| {
        me.clicks.push(c.on_click.to_string());
        seen = format!("{}|{}|{}", ui.text("name"), ui.checked("vip"), ui.chosen_text("kind").unwrap_or_default());
        ui.set_text("said", "บันทึกแล้ว");
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, "ไผ่|true|ส่ง");
    assert_eq!(me.clicks, ["save_click"]);
    assert_eq!(r.status, 303);
    assert!(r.fields.iter().any(|(k, v)| k == "Location" && v == "/customer?id=5"), "{:?}", r.fields);
    let mut me = Me::default();
    post(&post_req("/customer?form", "button=secret"), form(), &mut me, load, |me, _, c| {
        me.clicks.push(c.id.into());
        Ok(())
    })
    .unwrap();
    assert!(me.clicks.is_empty(), "hidden: cannot be pressed");
    let r = post(&post_req("/customer?form", "button=save"), form(), &mut Me::default(), load, |_, ui, _| {
        ui.go("/รายการ");
        Ok(())
    })
    .unwrap();
    assert!(r.fields.iter().any(|(k, v)| k == "Location" && v == "/%E0%B8%A3%E0%B8%B2%E0%B8%A2%E0%B8%81%E0%B8%B2%E0%B8%A3"), "{:?}", r.fields);
    let e = post(&post_req("/customer?form", "button=save"), form(), &mut Me::default(), load, |_, _, _| Err("ผิด".into()));
    assert!(e.is_err(), "the method's error comes back");
}

/// What a button leaves for its page, read back: typed words, ticks (off too), the choice, words
/// the method set, what it hid; a password never; Thai, tabs and new lines whole.
#[test]
fn the_state_between_a_button_and_its_page() {
    let mut ui = Ui::new(form());
    load(&mut Me::default(), &mut ui).unwrap();
    ui.set_text("name", "ไผ่\tบ้าน\nสวน \\ ท่า");
    ui.set_text("pin", "1234");
    ui.set_checked("vip", false);
    ui.choose("kind", Some(1));
    ui.set_text("said", "บันทึกแล้ว");
    ui.show("save", false);
    ui.keep("grid.page", "3");
    let s = save(&ui);
    assert!(!s.contains("1234"), "a password is never kept");
    let saved = read_saved(&s).unwrap();
    let mut back = Ui::new(form());
    saved.kept_into(&mut back);
    assert_eq!(back.kept("grid.page"), Some("3"));
    load(&mut Me::default(), &mut back).unwrap();
    back.set_checked("vip", true);
    saved.over(&mut back);
    assert_eq!(back.text("name"), "ไผ่\tบ้าน\nสวน \\ ท่า");
    assert_eq!(back.text("pin"), "");
    assert!(!back.checked("vip"), "unticked stays unticked");
    assert_eq!(back.chosen("kind"), Some(1));
    assert_eq!(back.text("said"), "บันทึกแล้ว");
    assert!(!back.visible("save") && !back.visible("secret"));
    assert!(!back.enabled("grid"), "a table stays shown, not chosen in");
    assert!(read_saved("something else").is_none() && read_saved("").is_none());
    // too much typed: the long words are left, the rest kept
    let mut big = Ui::new(form());
    big.set_text("name", "ก".repeat(MAX_STATE));
    big.set_text("said", "เหลือ");
    let s = save(&big);
    assert!(s.len() < 4096 && s.contains("เหลือ"), "{}", s.len());
}

/// A table bound to the site's database, a page at a time; ‹ ก่อนหน้า and ถัดไป › under it, never
/// past either end; names quoted.
#[test]
fn a_table_bound_a_page_at_a_time() {
    let dir = std::env::temp_dir().join(format!("phs-form-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = phs_db::open_at(&format!("phai-sql:{}", dir.join("t.phdb").display())).unwrap();
    db.execute("CREATE TABLE \"ลูกค้า\" (id INTEGER PRIMARY KEY, name TEXT)", &[]).unwrap();
    db.transaction(|| {
        for i in 1..=45 {
            db.execute("INSERT INTO \"ลูกค้า\" VALUES (?, ?)", &[&i, &format!("คน {i}")])?;
        }
        Ok(())
    })
    .unwrap();
    let bind = |me: &mut Me, ui: &mut Ui| -> Result<()> {
        me.loads += 1;
        ui.bind_table("grid", &db, "ลูกค้า", &["id", "name"], &["id"], PER_PAGE)
    };
    let req = Request::get("/c");
    let h = show(&req, form(), &mut Me::default(), bind).unwrap();
    let h = h.as_str();
    assert!(h.contains("คน 1<") && h.contains("คน 20<") && !h.contains("คน 21<"), "{h}");
    assert!(h.contains("หน้า 1 จาก 3") && h.contains("value=\"grid:prev\" class=\"phai-button flat\" disabled"), "{h}");
    assert!(h.contains("name=\"k:grid.page\" value=\"1\""));
    let at = h.find("</table>").unwrap();
    assert!(h[at..].starts_with("</table>\n<nav class=\"phai-pager\""), "the pages right under the table");
    // ถัดไป: page 2; past the end: the last page
    let mut ui = Ui::new(form());
    ui.keep("grid.page", "2");
    bind(&mut Me::default(), &mut ui).unwrap();
    assert_eq!(ui.live.lists["grid"].rows[0].words, "21");
    ui.set_headings("grid", &["รหัส"]);
    let cols: Vec<&str> = ui.live.lists["grid"].columns.iter().map(|c| c.words.as_str()).collect();
    assert_eq!(cols, ["รหัส", "name"]);
    let r = post(&post_req("/c?form", "k:grid.page=2&button=grid:next"), form(), &mut Me::default(), bind, |_, _, _| Ok(())).unwrap();
    assert_eq!(r.status, 303);
    let mut ui = Ui::new(form());
    ui.keep("grid.page", "99");
    bind(&mut Me::default(), &mut ui).unwrap();
    assert_eq!((ui.kept("grid.page"), ui.live.lists["grid"].rows.len()), (Some("3"), 5));
    ui.keep("grid.page", "-1");
    bind(&mut Me::default(), &mut ui).unwrap();
    assert_eq!(ui.kept("grid.page"), Some("1"));
    assert_eq!(quote("MySQL", "a`b"), "`a``b`");
    assert_eq!(quote("SQL Server", "a]b"), "[a]]b]");
    assert_eq!(quote("PostgreSQL", "a\"b"), "\"a\"\"b\"");
    assert!(page_sql("SQL Server", "a", "[t]", "a", 20, 40).ends_with("OFFSET 40 ROWS FETCH NEXT 20 ROWS ONLY"));
    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}

/// Fields kept on the page: at most MAX_KEPT, names short.
#[test]
fn kept_fields_bounded() {
    let mut ui = Ui::new(form());
    for i in 0..1000 {
        ui.keep(&format!("f{i}"), "x");
    }
    ui.keep(&"n".repeat(65), "x");
    ui.keep("", "x");
    assert_eq!(ui.kept.len(), MAX_KEPT);
    ui.keep("f0", "y");
    assert_eq!(ui.kept("f0"), Some("y"));
}

/// A grid's rows changed on the page: opened, saved only as it was, someone else's change said,
/// deleted after asking, added; nothing a grid does not allow, whatever is posted.
#[test]
fn a_bound_grid_s_rows_changed() {
    let dir = std::env::temp_dir().join(format!("phs-form-edit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = phs_db::open_at(&format!("phai-sql:{}", dir.join("t.phdb").display())).unwrap();
    db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, note TEXT)", &[]).unwrap();
    db.execute("INSERT INTO t VALUES (1, 'ไผ่, \"ทอง\" 100%', NULL), (2, 'สอง', 'x')", &[]).unwrap();
    // one press of the page: what the grid allows, the press, the boxes typed
    let press = |edits: Edits, kept: &[(&str, &str)], p: &str, typed: &[(&str, &str)]| -> Ui {
        let mut ui = Ui::new(form());
        ui.allow("grid", edits);
        for (n, v) in kept {
            ui.keep(n, v.to_string());
        }
        let (verb, key) = match p.split_once(':') {
            Some((v, k)) => (v, Some(k)),
            None => (p, None),
        };
        ui.press = grid::Press::parse(verb, key).map(|p| ("grid".to_string(), p));
        ui.typed = typed.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
        ui.bind_table("grid", &db, "t", &["id", "name", "note"], &["id"], PER_PAGE).unwrap();
        ui
    };
    let name = |id: i64| db.value::<String>("SELECT name FROM t WHERE id = ?", &[&id]).unwrap();
    let key1 = grid::pack(&[Some("1".into())]);
    // the page: each row's buttons, its key packed
    let ui = press(Edits::ALL, &[], "", &[]);
    let h = ui.html(&Request::get("/c"));
    assert!(h.as_str().contains(&format!("value=\"grid:edit:{key1}\"")) && h.as_str().contains("value=\"grid:new\""), "{}", h.as_str());
    // แก้ไข: the row opened, as it is now
    let ui = press(Edits::ALL, &[], &format!("edit:{key1}"), &[]);
    let was = ui.kept("grid.was").unwrap().to_string();
    assert_eq!(ui.kept("grid.editing"), Some(key1.as_str()));
    let h = ui.html(&Request::get("/c"));
    assert!(h.as_str().contains("name=\"grid.v1\" value=\"ไผ่, &quot;ทอง&quot; 100%\""), "{}", h.as_str());
    assert!(h.as_str().contains("class=\"phai-default\""), "Enter saves the row");
    // someone else changes it before the save: said, nothing written over, the new values opened
    db.execute("UPDATE t SET name = 'คนอื่น' WHERE id = 1", &[]).unwrap();
    let kept = [("grid.editing", key1.as_str()), ("grid.was", was.as_str())];
    let ui = press(Edits::ALL, &kept, &format!("save:{key1}"), &[("grid.v1", "ของฉัน"), ("grid.v2", "")]);
    assert_eq!(name(1).as_deref(), Some("คนอื่น"));
    assert_eq!(ui.kept("grid.bad"), Some("1"));
    assert!(ui.kept("grid.said").unwrap().contains("มีคนแก้แถวนี้ก่อน"), "{:?}", ui.kept("grid.said"));
    // saved on the row as it is now; the empty box over NULL stays NULL
    let was = ui.kept("grid.was").unwrap().to_string();
    let kept = [("grid.editing", key1.as_str()), ("grid.was", was.as_str())];
    let ui = press(Edits::ALL, &kept, &format!("save:{key1}"), &[("grid.v1", "ของฉัน"), ("grid.v2", "")]);
    assert_eq!((name(1).as_deref(), ui.kept("grid.said"), ui.kept("grid.editing")), (Some("ของฉัน"), Some("บันทึกแล้ว"), None));
    assert_eq!(db.value::<i64>("SELECT COUNT(*) FROM t WHERE id = 1 AND note IS NULL", &[]).unwrap(), Some(1));
    // the same save again (the old page sent twice): the row is not as it was, nothing written
    let ui = press(Edits::ALL, &kept, &format!("save:{key1}"), &[("grid.v1", "อีกที")]);
    assert_eq!(name(1).as_deref(), Some("ของฉัน"));
    assert_eq!(ui.kept("grid.bad"), Some("1"));
    // ลบ: asked first, then deleted
    let key2 = grid::pack(&[Some("2".into())]);
    let ui = press(Edits::ALL, &[], &format!("delete:{key2}"), &[]);
    assert_eq!(db.value::<i64>("SELECT COUNT(*) FROM t", &[]).unwrap(), Some(2), "not yet");
    assert!(ui.html(&Request::get("/c")).as_str().contains(&format!("value=\"grid:yes:{key2}\"")));
    let was = ui.kept("grid.was").unwrap().to_string();
    let ui = press(Edits::ALL, &[("grid.deleting", key2.as_str()), ("grid.was", was.as_str())], &format!("yes:{key2}"), &[]);
    assert_eq!((db.value::<i64>("SELECT COUNT(*) FROM t", &[]).unwrap(), ui.kept("grid.said")), (Some(1), Some("ลบแล้ว")));
    // เพิ่มแถว: the boxes, then the row; the key left to the database
    let ui = press(Edits::ALL, &[], "new", &[]);
    assert!(ui.html(&Request::get("/c")).as_str().contains("name=\"grid.n1\""));
    let ui = press(Edits::ALL, &[("grid.adding", "1")], "add", &[("grid.n1", "ใหม่"), ("grid.n0", "")]);
    assert_eq!((ui.kept("grid.said"), db.value::<i64>("SELECT COUNT(*) FROM t WHERE name = 'ใหม่'", &[]).unwrap()), (Some("เพิ่มแล้ว"), Some(1)));
    let ui = press(Edits::ALL, &[("grid.adding", "1")], "add", &[]);
    assert_eq!(ui.kept("grid.bad"), Some("1"), "nothing typed: said, the boxes kept");
    // the database refuses (the same key twice): its words said, the boxes kept
    let ui = press(Edits::ALL, &[], "add", &[("grid.n0", "1"), ("grid.n1", "ซ้ำ")]);
    assert!(ui.kept("grid.said").unwrap().starts_with("บันทึกไม่ได้"), "{:?}", ui.kept("grid.said"));
    assert_eq!(ui.kept("grid.adding"), Some("1"));
    // what a grid does not allow, or a crafted key: nothing
    let ui = press(Edits::NONE, &[], &format!("delete:{key1}"), &[]);
    assert!(ui.kept("grid.deleting").is_none() && !ui.html(&Request::get("/c")).as_str().contains("grid:edit"));
    let shown_only = Edits { change: true, add: false, delete: false };
    let ui = press(shown_only, &[("grid.deleting", key1.as_str()), ("grid.was", "=1,=ของฉัน,-")], &format!("yes:{key1}"), &[]);
    assert_eq!(name(1).as_deref(), Some("ของฉัน"), "no ลบ allowed");
    assert!(!ui.html(&Request::get("/c")).as_str().contains("grid:delete"));
    let ui = press(Edits::ALL, &[], "edit:not packed", &[]);
    assert_eq!(ui.kept("grid.said"), Some("ไม่พบแถวนี้"));
    let ui = press(Edits::ALL, &[], "edit:=999", &[]);
    assert_eq!(ui.kept("grid.said"), Some("แถวนี้ถูกลบไปแล้ว"));
    // no keys: only shown
    let mut ui = Ui::new(form());
    ui.allow("grid", Edits::ALL);
    ui.bind_table("grid", &db, "t", &["id", "name"], &[], PER_PAGE).unwrap();
    assert!(!ui.html(&Request::get("/c")).as_str().contains("grid:edit"));
    // a page button is not a grid's (grid:new does not turn the page)
    assert!(grid::Press::parse("prev", None).is_none());
    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}

/// A dashboard's form: a chart, a button with a ToolTip, a label.
fn dash() -> &'static Form<'static> {
    static CONTROLS: std::sync::OnceLock<Vec<Control<'static>>> = std::sync::OnceLock::new();
    static FORM: std::sync::OnceLock<Form<'static>> = std::sync::OnceLock::new();
    FORM.get_or_init(|| {
        let controls = CONTROLS.get_or_init(|| {
            vec![
                c(Kind::Label, "who", "", "", 0, ""),
                c(Kind::Chart, "cpu", "หน่วยประมวลผล", "", 40, ""),
                c(Kind::Chart, "mem", "หน่วยความจำ", "", 80, ""),
                c(Kind::Button, "restart", "เริ่มใหม่", "", 120, "restart_click"),
            ]
        });
        Form { name: "Dash", title: "แดชบอร์ด", size: [400, 400], controls }
    })
}

fn chart(series: &str, n: usize) -> Chart {
    let mut ch = Chart::new();
    ch.data.headers = vec!["นาที".into(), series.into()];
    for i in 0..n {
        ch.data.labels.push(i.to_string());
        ch.data.values.push(vec![(i % 7) as f64]);
    }
    ch
}

/// A request as phaid sends it: its own headers, and the session's cookie when there is one.
fn dash_req(method: &str, target: &str, cookie: Option<&str>, body: &str, store: &std::sync::Arc<phs::secure::Sessions>) -> Request {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = vec![("host".to_string(), "localhost".to_string()), ("phai-session".to_string(), "0123456789abcdef0123456789abcdef".to_string())];
    if let Some(c) = cookie {
        headers.push(("cookie".into(), c.into()));
    }
    if method == "POST" {
        headers.push(("content-type".into(), "application/x-www-form-urlencoded".into()));
    }
    let http = phai_http::Request { method: method.into(), target: target.into(), path: path.into(), query: query.into(), minor: 1, headers, body: body.as_bytes().to_vec() };
    Request::new(http, path.to_string(), false).with_sessions(store.clone())
}

/// The session's cookie a request set, as the browser sends it back (`name=value`).
fn cookie_of(req: &Request) -> Option<String> {
    req.fields_set().iter().filter(|(n, _)| n == "Set-Cookie").map(|(_, v)| v.split(';').next().unwrap_or("").to_string()).find(|c| !c.starts_with(phs::secure::CSRF_COOKIE) && !c.contains("csrf"))
}

/// `load` reads the request's headers and query; they are copied with limits, Cookie never, and
/// never kept in the state nor written into the page.
#[test]
fn load_reads_the_request() {
    let store = std::sync::Arc::new(phs::secure::Sessions::new(std::time::Duration::from_secs(60), 10));
    let req = dash_req("GET", "/phai/dash?range=1h&form", Some("phs_session=zz"), "", &store);
    let mut seen = Vec::new();
    let html = show(&req, dash(), &mut seen, |seen, ui| {
        seen.push(ui.header("Phai-Session").map(String::from));
        seen.push(ui.header("PHAI-SESSION").map(String::from));
        seen.push(ui.header("cookie").map(String::from));
        seen.push(ui.header("x-none").map(String::from));
        seen.push(ui.query("range").map(String::from));
        seen.push(ui.query("form").map(String::from));
        Ok(())
    })
    .unwrap();
    let token = Some("0123456789abcdef0123456789abcdef".to_string());
    assert_eq!(seen, [token.clone(), token, None, None, Some("1h".into()), None]);
    assert!(!html.as_str().contains("0123456789abcdef0123456789abcdef"), "never written into the page");
    // limits: a value too long is not copied (missing, never cut short); at most MAX_HEADERS fields
    let mut http = phai_http::Request { method: "GET".into(), target: "/".into(), path: "/".into(), query: "".into(), minor: 1, headers: Vec::new(), body: Vec::new() };
    http.headers.push(("x-long".into(), "a".repeat(MAX_HEADER + 1)));
    http.headers.push(("x-edge".into(), "b".repeat(MAX_HEADER)));
    http.headers.push((format!("x-{}", "n".repeat(70)), "c".into()));
    for i in 0..1000 {
        http.headers.push((format!("x-{i}"), i.to_string()));
    }
    let ui = Ui::for_request(dash(), &Request::new(http, "/".into(), false));
    assert_eq!(ui.header("x-long"), None);
    assert_eq!(ui.header("x-edge").map(str::len), Some(MAX_HEADER));
    assert_eq!(ui.headers.len(), MAX_HEADERS);
    assert_eq!(ui.header("x-0"), Some("0"));
    assert_eq!(ui.header("x-999"), None, "past the limit");
    // a button's method reads them too, and none of them is kept in the state between
    let mut ui = Ui::for_request(dash(), &req);
    ui.set_text("who", "ผู้ดูแล");
    let s = save(&ui);
    assert!(!s.contains("0123456789abcdef") && !s.contains("1h"), "{s}");
    assert!(Ui::new(dash()).header("phai-session").is_none(), "a Ui made by hand reads nothing");
}

/// set_chart and set_tooltip: on the page (an SVG, a title), and still there after a button and
/// its 303, whether `load` set them (set again) or the button's method did (kept for its page).
#[test]
fn charts_and_tooltips_survive_the_button() {
    let store = std::sync::Arc::new(phs::secure::Sessions::new(std::time::Duration::from_secs(60), 10));
    let load = |_: &mut (), ui: &mut Ui| -> Result<()> {
        // as the dashboard does: the data asked for with the visitor's token, each request
        assert!(ui.header("phai-session").is_some());
        ui.set_chart("cpu", chart("<cpu>", 60));
        ui.set_tooltip("restart", "เริ่ม \"เครื่อง\" ใหม่ <ทันที>");
        Ok(())
    };
    // GET: both on the page
    let first = dash_req("GET", "/phai/dash", None, "", &store);
    let h = show(&first, dash(), &mut (), load).unwrap();
    let h = h.as_str().to_string();
    assert!(h.contains("<svg id=\"cpu\""), "{h}");
    assert!(h.contains("title=\"เริ่ม &quot;เครื่อง&quot; ใหม่ &lt;ทันที&gt;\""), "{h}");
    assert!(!h.contains("<svg id=\"mem\""), "no chart given: its words");
    assert_eq!(Ui::new(dash()).tooltip("restart"), None);
    let cookie = cookie_of(&first).expect("a session started");
    let press = h.split("name=\"_press\" value=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    // the button: its method draws the second chart, changes one ToolTip
    let post_r = dash_req("POST", "/phai/dash?form", Some(&cookie), &format!("_press={press}&button=restart"), &store);
    let mut clicked = 0;
    let r = post(&post_r, dash(), &mut (), load, |_, ui, c| {
        clicked += 1;
        assert_eq!(c.id, "restart");
        assert_eq!(ui.header("Phai-Session"), Some("0123456789abcdef0123456789abcdef"), "the method reads it too");
        ui.set_chart("mem", chart("ใช้ไป", 30));
        ui.chart_mut("cpu").unwrap().title = "ซีพียูหลังกด".into();
        ui.set_tooltip("restart", "สั่งแล้ว");
        ui.set_text("who", "สั่งเริ่มใหม่แล้ว");
        Ok(())
    })
    .unwrap();
    assert_eq!((clicked, r.status), (1, 303));
    // the page after the 303: load's and the method's both there, the method's over load's
    let again = dash_req("GET", "/phai/dash", Some(&cookie), "", &store);
    let mut seen_back = false;
    let h = show(&again, dash(), &mut (), |me, ui| {
        seen_back = ui.is_post_back();
        load(me, ui)
    })
    .unwrap();
    let h = h.as_str();
    assert!(seen_back);
    assert!(h.contains("<svg id=\"cpu\"") && h.contains("<svg id=\"mem\""), "{h}");
    assert!(h.contains("ซีพียูหลังกด"), "the method's change to load's chart kept: {h}");
    assert!(h.contains("title=\"สั่งแล้ว\"") && !h.contains("ทันที"), "the method's ToolTip: {h}");
    assert!(h.contains("สั่งเริ่มใหม่แล้ว"));
    // shown once: the next GET is load's alone
    let third = dash_req("GET", "/phai/dash", Some(&cookie), "", &store);
    let h = show(&third, dash(), &mut (), load).unwrap();
    assert!(h.as_str().contains("<svg id=\"cpu\"") && !h.as_str().contains("<svg id=\"mem\"") && h.as_str().contains("ทันที"));
    // a ToolTip taken away by the method stays away; one too long is not kept
    let mut ui = Ui::new(dash());
    ui.set_tooltip("restart", "x");
    ui.set_tooltip("restart", "");
    ui.set_tooltip("who", "ก".repeat(2000));
    let saved = read_saved(&save(&ui)).unwrap();
    let mut back = Ui::new(dash());
    back.set_tooltip("restart", "จาก load");
    saved.over(&mut back);
    assert_eq!((back.tooltip("restart"), back.tooltip("who")), (None, None));
}

/// Charts kept for their page are bounded: each set taken once, the oldest let go past
/// CARRY_CELLS, one too large never kept, a name not known gives nothing.
#[test]
fn charts_kept_for_the_page_are_bounded() {
    // a store of its own (the process's is the other tests' too), its budget as the process's
    let store = carry::Carry::new(CARRY_CELLS);
    let mut one = std::collections::HashMap::new();
    one.insert("cpu".to_string(), chart("a", 100));
    let name = store.put(&one).unwrap();
    assert_eq!(store.take(&name).len(), 1);
    assert!(store.take(&name).is_empty(), "taken once");
    assert!(store.take("not a name").is_empty());
    assert!(store.put(&std::collections::HashMap::new()).is_none(), "nothing to keep");
    let mut huge = std::collections::HashMap::new();
    huge.insert("cpu".to_string(), chart("a", CARRY_CELLS));
    assert!(store.put(&huge).is_none(), "too large: load draws it");
    // many presses whose pages never came: held stays within the budget
    let mut big = std::collections::HashMap::new();
    big.insert("cpu".to_string(), chart("a", CARRY_CELLS / 5));
    let first = store.put(&big).unwrap();
    for _ in 0..12 {
        store.put(&big).unwrap();
        assert!(store.held() <= CARRY_CELLS);
    }
    assert!(store.take(&first).is_empty(), "the oldest let go");
}
