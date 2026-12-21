//! A form for Phai OS as a plain HTML page (phai-os's request 4, 2026-12-02): the same `.phf` and
//! the same [`Live`] a screen draws, answered by a server (phaid's admin pages) to any browser -
//! an old phone's too: no JavaScript, no pictures it must load, nothing but HTML 4 forms and a
//! few HTML5 input types that fall back to a text box. The program draws nothing itself: Studio's
//! form says what is there, [`page`] writes it, [`post`] reads back what was typed and which button
//! was pressed, and the program calls the same method as a click on the screen (`on_click`).
//!
//! What if: a control is hidden ([`Live::hidden`], `visible = false`) - it is not on the page and
//! a POST that names it changes nothing (a crafted request cannot press a hidden or turned-off
//! button, nor tick a box it cannot see); words with `<`, `&`, quotes, Thai - escaped, whole; a
//! POST with a field twice, a broken `%`, no `=`, a body of megabytes - the first field counts,
//! the rest is read as written and nothing grows with it beyond the body itself; a control kind
//! with no plain HTML (a dock, a chart, a ribbon) - left out, and [`left_out`] says which, so a
//! test can see the form is whole; right-to-left words - the page says `dir="auto"` on each.

use crate::{Control, Form, Kind, Live};

/// Each control on the page, in the order a person reads the form: top to bottom, then left to
/// right on one row (rows within half a line of each other are one row).
fn reading_order<'a>(form: &'a Form<'a>, live: &Live) -> Vec<&'a Control<'a>> {
    let mut shown: Vec<&Control> = form.controls.iter().filter(|c| !live.hidden.contains(c.id) && has_html(c)).collect();
    shown.sort_by_key(|c| (c.bounds[1] / 12, c.bounds[0]));
    shown
}

/// Whether control `c` has a plain HTML form (a dock, a ribbon, a chart, the program's own
/// drawing on a panel have none).
fn has_html(c: &Control) -> bool {
    match c.kind {
        Kind::Label | Kind::Button | Kind::Edit | Kind::Text | Kind::Check | Kind::Combo | Kind::List | Kind::Slider | Kind::Progress | Kind::Picture | Kind::Chart => true,
        Kind::Panel => c.is("line"),
        _ => false,
    }
}

/// The controls of `form` that the page leaves out (no plain HTML for them), for a check.
pub fn left_out<'a>(form: &'a Form<'a>) -> Vec<&'a str> {
    form.controls.iter().filter(|c| !has_html(c)).map(|c| c.id).collect()
}

/// Words made safe in HTML text and in a quoted attribute.
pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// The words control `c` shows now: the program's, else the form's.
fn words<'a>(c: &'a Control, live: &'a Live) -> &'a str {
    live.text.get(c.id).map(String::as_str).unwrap_or(c.text)
}

/// The HTML classes of `c`: `phai-<kind>` and its own (a theme's CSS styles both).
fn classes(c: &Control) -> String {
    let kind = match c.kind {
        Kind::Label => "label",
        Kind::Button => "button",
        Kind::Edit => "edit",
        Kind::Text => "text",
        Kind::Check => "check",
        Kind::Combo => "combo",
        Kind::List => "list",
        Kind::Slider => "slider",
        Kind::Progress => "progress",
        Kind::Picture => "picture",
        Kind::Chart => "chart",
        _ => "panel",
    };
    let own: Vec<&str> = c.class.split_whitespace().filter(|k| !k.starts_with("cursor-") && *k != "start-hidden").collect();
    if own.is_empty() {
        format!("phai-{kind}")
    } else {
        format!("phai-{kind} {}", own.join(" "))
    }
}

/// What a phone's keyboard is told of a text box, by its standard classes (phai-theme's `edit`
/// classes): `numeric` the digits' keyboard (with `one-time-code`, a sign-in's code of a few digits
/// that the phone may offer from its messages or its passwords), `username` a sign-in name (the browser may fill it),
/// `latin` a name in a-z typed as it is (no capital first letter, no spelling marks), a `password`
/// the one of this sign-in, or with `new-password` a new one (the browser may offer one).
fn typing_hints(c: &Control) -> &'static str {
    if c.is("password") {
        return if c.is("new-password") { " autocomplete=\"new-password\"" } else { " autocomplete=\"current-password\"" };
    }
    if c.is("numeric") && c.is("one-time-code") {
        " inputmode=\"numeric\" pattern=\"[0-9]*\" autocomplete=\"one-time-code\""
    } else if c.is("numeric") {
        " inputmode=\"numeric\" pattern=\"[0-9]*\" autocomplete=\"off\""
    } else if c.is("username") {
        " autocomplete=\"username\" autocapitalize=\"none\" spellcheck=\"false\""
    } else if c.is("latin") {
        " autocapitalize=\"none\" spellcheck=\"false\""
    } else {
        ""
    }
}

/// Form `form` as it is now in `live`: one `<form method="post" action="{action}">` holding each
/// control shown, in reading order. The program puts it in its page (its header, its CSS).
/// `fields` are hidden fields the program adds (a CSRF token, a step's name).
pub fn page(form: &Form, live: &Live, action: &str, fields: &[(&str, &str)]) -> String {
    page_with_icons(form, live, action, fields, |_| String::new())
}

/// [`page`] with a button's icon (`image` in the form) before its words, as `icon(name)` writes it:
/// the program's own (phaid's inline SVG), so the page loads nothing more. Its HTML is the
/// program's and is put in as it is.
pub fn page_with_icons(form: &Form, live: &Live, action: &str, fields: &[(&str, &str)], icon: impl Fn(&str) -> String) -> String {
    let mut o = format!("<form method=\"post\" action=\"{}\" class=\"phai-form\" accept-charset=\"utf-8\">\n", escape(action));
    for (name, value) in fields {
        o.push_str(&format!("<input type=\"hidden\" name=\"{}\" value=\"{}\">\n", escape(name), escape(value)));
    }
    for c in reading_order(form, live) {
        let (id, class, w) = (escape(c.id), classes(c), escape(words(c, live)));
        let off = if live.off.contains(c.id) { " disabled" } else { "" };
        // its ToolTip: the browser's own, on the control (a button's, an edit's)
        let tip = live.tooltips.get(c.id).map(|t| format!(" title=\"{}\"", escape(t))).unwrap_or_default();
        let off = format!("{off}{tip}");
        match c.kind {
            Kind::Label => {
                // a label's icon before its words, as a button's (a message's warning, a heading's picture)
                let pic = if c.image.is_empty() { String::new() } else { icon(c.image) };
                let tag = if c.is("heading") {
                    "h1"
                } else if c.is("section") {
                    "h2"
                } else {
                    "p"
                };
                o.push_str(&format!("<{tag} id=\"{id}\" class=\"{class}\" dir=\"auto\">{pic}{}</{tag}>\n", w.replace('\n', "<br>")));
            }
            Kind::Button => {
                let pic = if c.image.is_empty() { String::new() } else { icon(c.image) };
                o.push_str(&format!("<button type=\"submit\" name=\"button\" value=\"{id}\" id=\"{id}\" class=\"{class}\"{off}>{pic}{w}</button>\n"));
            }
            Kind::Edit => {
                let typed = escape(live.edits.get(c.id).map(|e| e.text.as_str()).unwrap_or(""));
                let kind = if c.is("password") { "password" } else { "text" };
                let typed = if c.is("password") { String::new() } else { typed };
                let hints = typing_hints(c);
                o.push_str(&format!("<label class=\"{class}\" dir=\"auto\"><input type=\"{kind}\" name=\"{id}\" id=\"{id}\" value=\"{typed}\" placeholder=\"{w}\"{hints}{off} dir=\"auto\"></label>\n"));
            }
            Kind::Text => {
                let typed = escape(live.edits.get(c.id).map(|e| e.text.as_str()).unwrap_or(""));
                o.push_str(&format!("<textarea name=\"{id}\" id=\"{id}\" class=\"{class}\" placeholder=\"{w}\"{off} dir=\"auto\">{typed}</textarea>\n"));
            }
            Kind::Check => {
                let on = if live.checked.contains(c.id) { " checked" } else { "" };
                o.push_str(&format!("<label class=\"{class}\" dir=\"auto\"><input type=\"checkbox\" name=\"{id}\" id=\"{id}\" value=\"on\"{on}{off}> {w}</label>\n"));
            }
            Kind::Combo => {
                let combo = live.combos.get(c.id);
                let items: Vec<&str> = match combo {
                    Some(k) if !k.items.is_empty() => k.items.iter().map(String::as_str).collect(),
                    _ => c.text.lines().map(str::trim).filter(|l| !l.is_empty()).collect(),
                };
                let chosen = combo.and_then(|k| k.chosen);
                o.push_str(&format!("<select name=\"{id}\" id=\"{id}\" class=\"{class}\"{off}>\n"));
                for (i, it) in items.iter().enumerate() {
                    let sel = if chosen == Some(i) { " selected" } else { "" };
                    o.push_str(&format!("<option value=\"{i}\"{sel}>{}</option>\n", escape(it)));
                }
                o.push_str("</select>\n");
            }
            Kind::List => {
                let list = live.lists.get(c.id);
                let rows = list.map(|l| l.rows.as_slice()).unwrap_or(&[]);
                let columns = list.map(|l| l.columns.as_slice()).unwrap_or(&[]);
                if rows.is_empty() && live.off.contains(c.id) && !columns.is_empty() {
                    // a table with no rows yet: its head, and one row saying so (the list's words, else a dash)
                    o.push_str(&format!("<table id=\"{id}\" class=\"{class} empty\">\n<tr>"));
                    for col in columns {
                        o.push_str(&format!("<th scope=\"col\" dir=\"auto\">{}</th>", escape(&col.words)));
                    }
                    let said = if w.is_empty() { "—".to_string() } else { w.clone() };
                    o.push_str(&format!("</tr>\n<tr><td colspan=\"{}\" dir=\"auto\">{said}</td></tr>\n</table>\n", columns.len()));
                    continue;
                }
                if rows.is_empty() {
                    o.push_str(&format!("<p id=\"{id}\" class=\"{class} empty\" dir=\"auto\">{w}</p>\n"));
                    continue;
                }
                let chosen = list.and_then(|l| l.chosen);
                // a row's icon (Phai's, by name) before its words, as the screen draws it
                let pic = |r: &crate::list::Row| if r.icon.is_empty() { String::new() } else { icon(&r.icon) };
                let more = |r: &crate::list::Row| if r.more.is_empty() { String::new() } else { format!("<br><small>{}</small>", escape(&r.more)) };
                if live.off.contains(c.id) && rows.iter().any(|r| !r.cells.is_empty()) {
                    // shown, not chosen, with cells: a table, the row's words its heading and each
                    // cell a column (a machine's facts, a list of licences); the columns' words its head
                    o.push_str(&format!("<table id=\"{id}\" class=\"{class}\">\n"));
                    if !columns.is_empty() {
                        o.push_str("<tr>");
                        for col in columns {
                            o.push_str(&format!("<th scope=\"col\" dir=\"auto\">{}</th>", escape(&col.words)));
                        }
                        o.push_str("</tr>\n");
                    }
                    for r in rows {
                        o.push_str(&format!("<tr><th scope=\"row\" dir=\"auto\">{}{}{}</th>", pic(r), escape(&r.words), more(r)));
                        for cell in &r.cells {
                            o.push_str(&format!("<td dir=\"auto\">{}</td>", escape(cell)));
                        }
                        o.push_str("</tr>\n");
                    }
                    o.push_str("</table>\n");
                    continue;
                }
                o.push_str(&format!("<ul id=\"{id}\" class=\"{class}\">\n"));
                if live.off.contains(c.id) {
                    // a list turned off is shown, not chosen: its rows without a choice to make
                    for r in rows {
                        o.push_str(&format!("<li dir=\"auto\">{}{}{}</li>\n", pic(r), escape(&r.words), more(r)));
                    }
                    o.push_str("</ul>\n");
                    continue;
                }
                for (i, r) in rows.iter().enumerate() {
                    let mark = if chosen == Some(i) { " checked" } else { "" };
                    o.push_str(&format!("<li dir=\"auto\"><label><input type=\"radio\" name=\"{id}\" value=\"{}\"{mark}{off}> {}{}{}</label></li>\n", escape(&r.id), pic(r), escape(&r.words), more(r)));
                }
                o.push_str("</ul>\n");
            }
            Kind::Slider => {
                let v = (live.value.get(c.id).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 100.0).round() as i32;
                o.push_str(&format!("<label class=\"{class}\" dir=\"auto\">{w} <input type=\"range\" name=\"{id}\" id=\"{id}\" min=\"0\" max=\"100\" value=\"{v}\"{off}></label>\n"));
            }
            Kind::Progress => {
                let v = (live.value.get(c.id).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 100.0).round() as i32;
                o.push_str(&format!("<p id=\"{id}\" class=\"{class}\" dir=\"auto\">{w} <progress max=\"100\" value=\"{v}\">{v}%</progress></p>\n"));
            }
            Kind::Picture => {
                // the program's picture by its address (`live.text`: a QR the server makes), its
                // size the form's, its words (the form's text) for who cannot see it; with no
                // address, Phai's icon named by `image`; with neither, nothing
                let [_, _, w, h] = c.bounds;
                match live.text.get(c.id).filter(|a| !a.is_empty()) {
                    Some(src) => o.push_str(&format!("<img id=\"{id}\" class=\"{class}\" src=\"{}\" alt=\"{}\" width=\"{w}\" height=\"{h}\">\n", escape(src), escape(c.text))),
                    None if !c.image.is_empty() => o.push_str(&format!("<span id=\"{id}\" class=\"{class}\" role=\"img\" aria-label=\"{}\">{}</span>\n", escape(c.text), icon(c.image))),
                    None => {}
                }
            }
            Kind::Chart => o.push_str(&chart_svg(c, live, &id, &class, &w)),
            _ => o.push_str(&format!("<hr id=\"{id}\" class=\"{class}\">\n")),
        }
    }
    o.push_str("</form>\n");
    o
}

/// A chart as a picture in the page itself (inline SVG: nothing more to load, no script), the form's
/// size, in the colours the screen draws it with ([`crate::look::theme`] of [`Live::theme`], the
/// sheet's `accent-color`); its words (the form's text) for who cannot see it. No chart given yet:
/// the words alone, as the screen shows them. Words' widths are reckoned (no fonts here): a letter
/// 0.56 of the size, Thai's marks above and below none.
fn chart_svg(c: &Control, live: &Live, id: &str, class: &str, w: &str) -> String {
    use crate::chart::phai_chart::{Look, Rgba};
    let Some(ch) = live.charts.get(c.id) else {
        return format!("<p id=\"{id}\" class=\"{class}\" dir=\"auto\">{w}</p>\n");
    };
    let size = if c.font_size > 0 { c.font_size as f32 * 4.0 / 3.0 } else { 12.0 };
    let t = crate::look::theme(live.theme);
    let st = crate::themed(live, c, false).1;
    let col = |k: (u8, u8, u8)| Rgba::rgb(k.0, k.1, k.2);
    let accent = st.accent_color.map(|a| Rgba::rgb(a.r, a.g, a.b)).unwrap_or(col(t.accent));
    let mut look = Look::from_theme(col(t.window).alpha(0), col(t.text), Some(col(t.dim)), Some(col(t.rim).alpha(70)), Some(accent), true);
    look.pad = Some(0.0);
    let [_, _, cw, chh] = c.bounds;
    let measure = |s: &str, bold: bool| {
        let n = s.chars().filter(|ch| !matches!(*ch as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)).count() as f32;
        n * size * if bold { 0.6 } else { 0.56 }
    };
    let svg = ch.clone().svg(cw.max(1) as f32, chh.max(1) as f32, 1.0, &look, &|s| s.to_string(), size * 1.4, "inherit", measure);
    // in a page beside other charts, its clip paths' ids (c1, c2...) named for it, so two never clash
    let svg = svg.replace("<clipPath id=\"c", &format!("<clipPath id=\"{id}-c")).replace("url(#c", &format!("url(#{id}-c"));
    // the picture's own <svg> given an id, a class and its words for a screen reader
    let svg = svg.replacen("<svg", &format!("<svg id=\"{id}\" class=\"{class}\" role=\"img\" aria-label=\"{w}\""), 1);
    format!("{svg}\n")
}

/// `application/x-www-form-urlencoded`'s `name=value&...`, each decoded (`+` a space, `%XX` a
/// byte; a broken `%` kept as written), words as UTF-8 (a broken byte a replacement mark).
pub fn fields(body: &str) -> Vec<(String, String)> {
    fn decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'+' => out.push(b' '),
                b'%' if i + 2 < b.len() => {
                    let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                    match hex {
                        Some(v) => {
                            out.push(v);
                            i += 2;
                        }
                        None => out.push(b'%'),
                    }
                }
                c => out.push(c),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    body.split('&').filter(|p| !p.is_empty()).map(|p| match p.split_once('=') {
        Some((n, v)) => (decode(n), decode(v)),
        None => (decode(p), String::new()),
    }).collect()
}

/// A POST of [`page`] read back into `live`: what was typed in each text box shown, each tick box
/// shown ticked or not, each choice and list row, each slider; the button pressed, when it is shown
/// and usable, is returned for the program to call its method (`on_click`), as a click on the
/// screen would. Controls hidden or turned off are left as they were.
pub fn post<'a>(form: &'a Form<'a>, live: &mut Live, body: &str) -> Option<&'a Control<'a>> {
    let got = fields(body);
    let first = |name: &str| got.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
    let usable = |c: &Control, live: &Live| !live.hidden.contains(c.id) && !live.off.contains(c.id) && has_html(c);
    for c in form.controls {
        if !usable(c, live) {
            continue;
        }
        match c.kind {
            Kind::Edit | Kind::Text => {
                if let Some(v) = first(c.id) {
                    // a one-line box keeps one line, as typing in it does
                    let v = if c.kind == Kind::Edit { v.replace(['\r', '\n'], " ") } else { v.replace("\r\n", "\n") };
                    live.edits.insert(c.id.to_string(), crate::edit::Edit::new(v));
                }
            }
            Kind::Check => {
                if first(c.id).is_some() {
                    live.checked.insert(c.id.to_string());
                } else {
                    live.checked.remove(c.id);
                }
            }
            Kind::Combo => {
                if let Some(i) = first(c.id).and_then(|v| v.parse::<usize>().ok()) {
                    let items: Vec<String> = c.text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
                    let k = live.combos.entry(c.id.to_string()).or_default();
                    if k.items.is_empty() {
                        k.items = items;
                    }
                    if i < k.items.len() {
                        k.chosen = Some(i);
                    }
                }
            }
            Kind::List => {
                if let (Some(v), Some(l)) = (first(c.id), live.lists.get_mut(c.id)) {
                    if let Some(i) = l.rows.iter().position(|r| r.id == v) {
                        l.chosen = Some(i);
                    }
                }
            }
            Kind::Slider => {
                if let Some(v) = first(c.id).and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()) {
                    live.value.insert(c.id.to_string(), (v / 100.0).clamp(0.0, 1.0));
                }
            }
            _ => {}
        }
    }
    let pressed = first("button")?;
    form.controls.iter().find(|c| c.kind == Kind::Button && c.id == pressed && usable(c, live))
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: fn(&'static str, &'static str, &'static str, [i32; 4]) -> Control<'static> = |id, text, class, bounds| Control { kind: Kind::Button, id, text, bounds, anchor: 0, class, image: "", font_size: 0, bold: false, on_click: id };

    fn form() -> Form<'static> {
        static CONTROLS: std::sync::OnceLock<Vec<Control<'static>>> = std::sync::OnceLock::new();
        let controls = CONTROLS.get_or_init(|| {
            let c = |kind, id, text, class, bounds| Control { kind, id, text, bounds, anchor: 0, class, image: "", font_size: 0, bold: false, on_click: "" };
            vec![
                c(Kind::Label, "title", "เปิดปิดเครื่อง <ไผ่>", "heading", [16, 10, 300, 30]),
                B("shutdown", "ปิดเครื่อง", "danger", [140, 60, 100, 36]),
                B("restart", "เริ่มเครื่องใหม่", "primary cursor-pointer", [16, 62, 110, 36]),
                c(Kind::Edit, "name", "ชื่อเครื่อง", "", [16, 110, 200, 30]),
                c(Kind::Edit, "pin", "PIN", "password", [16, 150, 200, 30]),
                c(Kind::Check, "wake", "เปิดเองตอนเช้า", "switch", [16, 190, 200, 30]),
                c(Kind::Combo, "when", "ทันที\nอีก 5 นาที\nตอนเที่ยงคืน", "", [16, 230, 200, 30]),
                c(Kind::Slider, "volume", "เสียง", "", [16, 270, 200, 30]),
                B("sure", "ปิดเลย", "danger start-hidden", [16, 310, 100, 36]),
                c(Kind::Panel, "dock", "", "dock", [0, 400, 300, 60]),
                c(Kind::Chart, "load", "", "", [0, 470, 300, 100]),
            ]
        });
        Form { name: "Power", title: "เปิดปิดเครื่อง", size: [320, 600], controls }
    }

    /// The page reads as the form does, hidden left out, words escaped, Thai whole, a password
    /// never written back, the program's hidden fields in.
    #[test]
    fn a_form_is_a_plain_page() {
        let f = form();
        let mut live = f.live();
        live.edits.insert("name".into(), crate::edit::Edit::new("ไผ่-01 \"office\""));
        live.edits.insert("pin".into(), crate::edit::Edit::new("123456"));
        live.checked.insert("wake".into());
        live.set_items("when", vec!["ทันที".into(), "อีก 5 นาที".into(), "ตอนเที่ยงคืน".into()]);
        live.choose("when", Some(1));
        live.value.insert("volume".into(), 0.3);
        live.off.insert("shutdown".into());
        let html = page(&f, &live, "/phai/power", &[("csrf", "a\"b")]);
        assert!(html.starts_with("<form method=\"post\" action=\"/phai/power\""), "{html}");
        assert!(html.contains("<input type=\"hidden\" name=\"csrf\" value=\"a&quot;b\">"));
        assert!(html.contains("<h1 id=\"title\" class=\"phai-label heading\" dir=\"auto\">เปิดปิดเครื่อง &lt;ไผ่&gt;</h1>"), "{html}");
        let (restart, shutdown) = (html.find("value=\"restart\"").unwrap(), html.find("value=\"shutdown\"").unwrap());
        assert!(restart < shutdown, "one row, left to right");
        assert!(html.contains("class=\"phai-button primary\""), "cursor- is the screen's, not the page's");
        assert!(html.contains("value=\"shutdown\" id=\"shutdown\" class=\"phai-button danger\" disabled>"), "{html}");
        assert!(html.contains("value=\"ไผ่-01 &quot;office&quot;\""));
        assert!(html.contains("type=\"password\" name=\"pin\" id=\"pin\" value=\"\""), "a password is not written into the page");
        assert!(html.contains("name=\"wake\" id=\"wake\" value=\"on\" checked>"));
        assert!(html.contains("<option value=\"1\" selected>อีก 5 นาที</option>"));
        assert!(html.contains("type=\"range\" name=\"volume\" id=\"volume\" min=\"0\" max=\"100\" value=\"30\""));
        assert!(!html.contains("sure"), "hidden: not on the page");
        assert!(!html.contains("<script"), "no JavaScript");
        assert_eq!(left_out(&f), ["dock"], "a chart has a picture of its own now");
        assert!(html.contains("<p id=\"load\" class=\"phai-chart\""), "no chart given: its words: {html}");
        static WITH_ICON: [Control; 1] = [Control { kind: Kind::Button, id: "go", text: "ไป", bounds: [0, 0, 80, 30], anchor: 0, class: "", image: "power", font_size: 0, bold: false, on_click: "go" }];
        let iconed = Form { name: "I", title: "", size: [100, 40], controls: &WITH_ICON };
        assert!(page_with_icons(&iconed, &Live::default(), "/", &[], |n| format!("<svg data-i=\"{n}\"></svg>")).contains("class=\"phai-button\"><svg data-i=\"power\"></svg>ไป</button>"));
    }

    /// A chart is written into the page as a picture of its own (inline SVG, no script, nothing to
    /// load), the form's size, named for a screen reader; words that would break out are escaped.
    /// A ToolTip set by the program is the control's `title`, escaped; taken away with empty words.
    #[test]
    fn a_tooltip_is_the_title() {
        let f = form();
        let mut live = f.live();
        live.set_tooltip("restart", "เริ่มใหม่ \"ทันที\" <ไผ่>");
        live.set_tooltip("name", "ชื่อที่คนอื่นเห็น");
        let html = page(&f, &live, "/x", &[]);
        assert!(html.contains("id=\"restart\" class=\"phai-button primary\" title=\"เริ่มใหม่ &quot;ทันที&quot; &lt;ไผ่&gt;\">"), "{html}");
        assert!(html.contains("id=\"name\" value=\"\" placeholder=\"ชื่อเครื่อง\" title=\"ชื่อที่คนอื่นเห็น\""), "{html}");
        assert_eq!(html.matches("title=").count(), 2, "only where set");
        live.set_tooltip("restart", "");
        assert_eq!(page(&f, &live, "/x", &[]).matches("title=").count(), 1);
    }

    #[test]
    fn a_chart_is_a_picture_in_the_page() {
        use crate::chart::phai_chart::{Chart, Type};
        static C: [Control; 1] = [Control { kind: Kind::Chart, id: "cpu", text: "หน่วยประมวลผล \"1 ชม.\"", bounds: [0, 0, 240, 80], anchor: 0, class: "spark", image: "", font_size: 0, bold: false, on_click: "" }];
        let f = Form { name: "D", title: "", size: [240, 80], controls: &C };
        let mut live = Live::default();
        let mut ch = Chart::new();
        ch.kind = Type::Area;
        ch.legend = false;
        ch.data.headers = vec!["นาที".into(), "<cpu>".into()];
        for i in 0..60 {
            ch.data.labels.push(i.to_string());
            ch.data.values.push(vec![(i % 7) as f64]);
        }
        live.charts.insert("cpu".into(), ch);
        let html = page(&f, &live, "/", &[]);
        let at = html.find("<svg id=\"cpu\" class=\"phai-chart spark\" role=\"img\" aria-label=\"หน่วยประมวลผล &quot;1 ชม.&quot;\"").unwrap_or_else(|| panic!("{html}"));
        assert!(html[at..].contains("</svg>") && html.contains("<polygon"), "its shapes: {html}");
        // two charts on one page: their clip paths never share an id
        assert!(!html.contains("id=\"c1\"") && !html.contains("url(#c1)"), "{html}");
        assert!(!html.contains("<cpu>") && !html.contains("<script"), "escaped, no script");
    }

    /// A POST read back: typed words, ticks (one not sent is off), the choice, the slider, the
    /// button pressed; a hidden or turned-off button cannot be pressed by a crafted request.
    #[test]
    fn what_the_admin_pages_need() {
        static C: [Control; 7] = [
            Control { kind: Kind::Label, id: "said", text: "ผิด", bounds: [0, 0, 300, 20], anchor: 0, class: "danger", image: "warning", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Label, id: "part", text: "คน", bounds: [0, 30, 300, 20], anchor: 0, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Edit, id: "pin", text: "", bounds: [0, 60, 300, 20], anchor: 0, class: "numeric", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Edit, id: "login", text: "", bounds: [0, 90, 300, 20], anchor: 0, class: "username", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Edit, id: "pw", text: "", bounds: [0, 120, 300, 20], anchor: 0, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::List, id: "files", text: "", bounds: [0, 150, 300, 80], anchor: 0, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Edit, id: "code", text: "", bounds: [0, 240, 300, 20], anchor: 0, class: "numeric one-time-code", image: "", font_size: 0, bold: false, on_click: "" },
        ];
        let form = Form { name: "F", title: "t", size: [300, 240], controls: &C };
        let mut live = Live::default();
        live.lists.insert("files".into(), crate::List::new(vec![crate::Row { id: "a".into(), words: "วันนี้".into(), more: "2 MB".into(), ..Default::default() }]));
        live.off.insert("files".into());
        let h = page_with_icons(&form, &live, "/", &[], |n| format!("<i>{n}</i>"));
        assert!(h.contains("<p id=\"said\" class=\"phai-label danger\" dir=\"auto\"><i>warning</i>ผิด</p>"), "{h}");
        assert!(h.contains("<h2 id=\"part\""));
        assert!(h.contains("name=\"pin\" id=\"pin\" value=\"\" placeholder=\"\" inputmode=\"numeric\" pattern=\"[0-9]*\" autocomplete=\"off\""), "{h}");
        assert!(h.contains("name=\"code\" id=\"code\" value=\"\" placeholder=\"\" inputmode=\"numeric\" pattern=\"[0-9]*\" autocomplete=\"one-time-code\""), "a sign-in's code: {h}");
        assert!(h.contains("autocomplete=\"username\" autocapitalize=\"none\""));
        assert!(h.contains("type=\"password\" name=\"pw\" id=\"pw\" value=\"\" placeholder=\"\" autocomplete=\"new-password\""));
        assert!(h.contains("<li dir=\"auto\">วันนี้<br><small>2 MB</small></li>") && !h.contains("type=\"radio\""), "an off list is only shown: {h}");
        // and nothing of it can be chosen by a POST
        assert!(post(&form, &mut live, "files=a").is_none());
        assert_eq!(live.lists["files"].chosen, None);
    }

    /// The status page of Phai Server: a machine's facts as a table with icons, a QR by its
    /// address, an icon picture; every word escaped, the address too.
    #[test]
    fn a_table_of_facts_and_pictures() {
        static C: [Control; 3] = [
            Control { kind: Kind::List, id: "facts", text: "", bounds: [0, 0, 300, 200], anchor: 0, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Picture, id: "qr", text: "QR ของหน้านี้", bounds: [0, 210, 160, 160], anchor: 0, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Picture, id: "mark", text: "ไผ่", bounds: [0, 380, 32, 32], anchor: 0, class: "", image: "bamboo", font_size: 0, bold: false, on_click: "" },
        ];
        let form = Form { name: "F", title: "t", size: [300, 420], controls: &C };
        let mut live = Live::default();
        let row = |w: &str, i: &str, v: &str| crate::Row { id: w.into(), words: w.into(), icon: i.into(), cells: vec![v.into()], ..Default::default() };
        live.lists.insert("facts".into(), crate::List::new(vec![row("ชื่อเครื่อง", "office", "<ไผ่>"), row("เปิดมาแล้ว", "clock", "2 นาที")]));
        live.off.insert("facts".into());
        live.text.insert("qr".into(), "/phai/qr.svg?a=1&b=\"".into());
        let h = page_with_icons(&form, &live, "/", &[], |n| format!("<i>{n}</i>"));
        assert!(h.contains("<table id=\"facts\" class=\"phai-list\">"), "{h}");
        assert!(h.contains("<tr><th scope=\"row\" dir=\"auto\"><i>office</i>ชื่อเครื่อง</th><td dir=\"auto\">&lt;ไผ่&gt;</td></tr>"), "{h}");
        assert!(!h.contains("scope=\"col\""), "no columns given: no head row");
        assert!(h.contains("<img id=\"qr\" class=\"phai-picture\" src=\"/phai/qr.svg?a=1&amp;b=&quot;\" alt=\"QR ของหน้านี้\" width=\"160\" height=\"160\">"), "{h}");
        assert!(h.contains("<span id=\"mark\" class=\"phai-picture\" role=\"img\" aria-label=\"ไผ่\"><i>bamboo</i></span>"), "{h}");
        // with the columns' words a head row; a list with no cells stays a list; no address and no icon: nothing
        live.lists.get_mut("facts").unwrap().columns = vec![crate::list::Column { words: "อะไร".into(), ..Default::default() }, crate::list::Column { words: "ค่า".into(), ..Default::default() }];
        live.text.remove("qr");
        let h = page_with_icons(&form, &live, "/", &[], |n| format!("<i>{n}</i>"));
        assert!(h.contains("<tr><th scope=\"col\" dir=\"auto\">อะไร</th><th scope=\"col\" dir=\"auto\">ค่า</th></tr>") && !h.contains("id=\"qr\""), "{h}");
        // no rows yet: the head, and a row saying so
        live.lists.get_mut("facts").unwrap().rows.clear();
        let h = page_with_icons(&form, &live, "/", &[], |n| format!("<i>{n}</i>"));
        assert!(h.contains("<table id=\"facts\" class=\"phai-list empty\">\n<tr><th scope=\"col\" dir=\"auto\">อะไร</th><th scope=\"col\" dir=\"auto\">ค่า</th></tr>\n<tr><td colspan=\"2\" dir=\"auto\">—</td></tr>\n</table>"), "{h}");
        live.lists.insert("facts".into(), crate::List::new(vec![crate::Row { id: "a".into(), words: "ก".into(), icon: "ok".into(), ..Default::default() }]));
        let h = page_with_icons(&form, &live, "/", &[], |n| format!("<i>{n}</i>"));
        assert!(h.contains("<ul id=\"facts\"") && h.contains("<li dir=\"auto\"><i>ok</i>ก</li>"), "{h}");
    }

    #[test]
    fn a_post_comes_back_as_the_screen_s_click() {
        let f = form();
        let mut live = f.live();
        live.checked.insert("wake".into());
        let pressed = post(&f, &mut live, "csrf=x&name=%E0%B9%84%E0%B8%9C%E0%B9%88+02&pin=99%0A&when=2&volume=75&button=restart");
        assert_eq!(pressed.map(|c| c.id), Some("restart"));
        assert_eq!(live.edits["name"].text, "ไผ่ 02");
        assert_eq!(live.edits["pin"].text, "99 ", "one line stays one line");
        assert!(!live.checked.contains("wake"), "a tick box not sent is off");
        assert_eq!(live.chosen_index("when"), Some(2));
        assert_eq!(live.value["volume"], 0.75);
        assert!(post(&f, &mut live, "button=sure").is_none(), "hidden: cannot be pressed");
        live.off.insert("restart".into());
        assert!(post(&f, &mut live, "button=restart").is_none(), "turned off: cannot be pressed");
        live.hidden.remove("sure");
        assert_eq!(post(&f, &mut live, "button=sure").map(|c| c.id), Some("sure"));
        assert!(post(&f, &mut live, "button=nothing").is_none());
        assert!(post(&f, &mut live, "button=dock").is_none(), "only a button is pressed");
        // odd input: no '=', a broken %, a field twice (the first counts), a choice past the end
        post(&f, &mut live, "name=a%ZZ%&name=second&when=99&volume=NaN&&=x&loose");
        assert_eq!(live.edits["name"].text, "a%ZZ%");
        assert_eq!(live.chosen_index("when"), Some(2), "past the end: kept");
        assert_eq!(live.value["volume"], 0.75, "not a number: kept");
        assert_eq!(fields("a=1&b&=c"), [("a".into(), "1".into()), ("b".into(), String::new()), (String::new(), "c".into())]);
    }

    /// The page written and read back many times stays as it was: nothing grows request to request.
    #[test]
    fn a_page_posted_back_is_the_same_page() {
        let f = form();
        let mut live = f.live();
        live.edits.insert("name".into(), crate::edit::Edit::new("ก & ข"));
        let first = page(&f, &live, "/", &[]);
        for _ in 0..50 {
            post(&f, &mut live, "name=%E0%B8%81+%26+%E0%B8%82&when=0&volume=0");
        }
        live.combos.get_mut("when").unwrap().chosen = None;
        live.value.remove("volume");
        assert_eq!(page(&f, &live, "/", &[]), first);
        let _ = B;
    }
}
