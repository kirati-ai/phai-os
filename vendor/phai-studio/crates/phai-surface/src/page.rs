//! A program's own HTML pages (a browser's new tab, its settings, a crash page...), as files of the
//! project that Studio opens and edits, filled by the program with its data (the owner, 2026-12-08:
//! "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด": the program gives the data, it never writes the page's
//! markup, places, sizes or colours). First asked by phai-browser's session (2026-12-10), whose pages
//! were HTML and CSS written in its Rust.
//!
//! A page file is plain HTML with three marks, nothing else of its own:
//! - `{name}`: the value `name`, as text (escaped: `<`, `&`, quotes) or as [`Html`] this module made;
//!   a name is a letter or `_` then letters, digits or `_`, so CSS (`a{color:red}`) and scripts
//!   (`if (a) { b(); }`) are left as they are. A name with no value is left as written.
//! - `<template data-each="rows">...</template>`: the part between, once for each [`Values`] of the
//!   list `rows`, each seeing its own values first and then the page's; nothing when the list is empty.
//! - `<template data-if="name">...</template>`: the part between when `name` is set and not empty
//!   or "0", and `<template data-unless="name">` when it is not.
//!
//! Templates nest; a comment (`<!-- -->`) is left exactly as written, templates named in it too. What-ifs: a value holding `{other}` or `<template` is text, never read again; a
//! template never closed is left as written (and [`problems`] says so); the work is one pass over
//! the page for each level of nesting, never growing as the square of the rows.

use std::collections::BTreeMap;

/// Markup that is safe to put in a page as it is: made by [`fill`], escaped by [`Html::text`], or
/// a file of the project the program trusts as it trusts its own page files ([`Html::trusted`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Html(String);

impl Html {
    /// Words as markup: escaped.
    pub fn text(s: &str) -> Html {
        Html(escape(s))
    }
    /// A file of the project (an icon's SVG, a stylesheet), put in as it is.
    pub fn trusted(s: impl Into<String>) -> Html {
        Html(s.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn into_string(self) -> String {
        self.0
    }
}

/// One value of a page.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    Html(Html),
    List(Vec<Values>),
}

/// The values a page (or one row of it) is filled with, by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Values(BTreeMap<String, Value>);

impl Values {
    pub fn new() -> Values {
        Values::default()
    }
    /// Words, escaped when put in.
    pub fn text(mut self, name: &str, s: impl Into<String>) -> Values {
        self.0.insert(name.into(), Value::Text(s.into()));
        self
    }
    /// Markup, as it is.
    pub fn html(mut self, name: &str, h: Html) -> Values {
        self.0.insert(name.into(), Value::Html(h));
        self
    }
    /// Rows, for `<template data-each="name">`.
    pub fn list(mut self, name: &str, rows: Vec<Values>) -> Values {
        self.0.insert(name.into(), Value::List(rows));
        self
    }
    /// `name` set to "1" when `on` (for `data-if`), left out when not.
    pub fn flag(self, name: &str, on: bool) -> Values {
        if on {
            self.text(name, "1")
        } else {
            self
        }
    }
    /// Text values set one by one, as `text`.
    pub fn set(&mut self, name: &str, s: impl Into<String>) {
        self.0.insert(name.into(), Value::Text(s.into()));
    }
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }
}

/// Text made safe for HTML, in an element or in a quoted attribute.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The page `template` filled with `values`.
pub fn fill(template: &str, values: &Values) -> Html {
    Html(fill_in(template, &[values]))
}

const OPEN: &str = "<template data-";

/// Fills with a stack of values, the innermost last.
fn fill_in(t: &str, scope: &[&Values]) -> String {
    let mut out = String::with_capacity(t.len() + t.len() / 4);
    let mut rest = t;
    while let Some(at) = rest.find(OPEN) {
        // a comment before it is left exactly as written, and a template named in it is not one
        if let Some(c) = rest[..at].find("<!--") {
            out.push_str(&names(&rest[..c], scope));
            let end = rest[c..].find("-->").map(|e| c + e + 3).unwrap_or(rest.len());
            out.push_str(&rest[c..end]);
            rest = &rest[end..];
            continue;
        }
        out.push_str(&names(&rest[..at], scope));
        let from = &rest[at..];
        match template_at(from) {
            Some((kind, name, body, len)) => {
                let found = scope.iter().rev().find_map(|v| v.get(name));
                match kind {
                    "each" => {
                        if let Some(Value::List(rows)) = found {
                            for row in rows {
                                let mut s: Vec<&Values> = scope.to_vec();
                                s.push(row);
                                out.push_str(&fill_in(body, &s));
                            }
                        }
                    }
                    "if" | "unless" => {
                        let on = match found {
                            Some(Value::Text(s)) => !s.is_empty() && s != "0",
                            Some(Value::Html(h)) => !h.0.is_empty(),
                            Some(Value::List(l)) => !l.is_empty(),
                            None => false,
                        };
                        if on == (kind == "if") {
                            out.push_str(&fill_in(body, scope));
                        }
                    }
                    _ => out.push_str(&from[..len]),
                }
                rest = &from[len..];
            }
            None => {
                // not one of ours, or never closed: left as written, read on past its start
                out.push_str(&names(OPEN, scope));
                rest = &from[OPEN.len()..];
            }
        }
    }
    out.push_str(&names(rest, scope));
    out
}

/// `<template data-KIND="NAME">BODY</template>` at the start of `s`: its kind, name, body and whole length.
fn template_at(s: &str) -> Option<(&str, &str, &str, usize)> {
    let after = &s[OPEN.len()..];
    let eq = after.find("=\"")?;
    let kind = &after[..eq];
    if !kind.chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    let name_start = OPEN.len() + eq + 2;
    let name_end = name_start + s[name_start..].find('"')?;
    let name = &s[name_start..name_end];
    let head_end = name_end + s[name_end..].find('>')? + 1;
    // the matching close: templates inside counted
    let mut depth = 1;
    let mut i = head_end;
    loop {
        let next_open = s[i..].find("<template").map(|p| p + i);
        let next_close = s[i..].find("</template>").map(|p| p + i)?;
        // a comment inside: passed over whole, whatever it names
        if let Some(c) = s[i..].find("<!--").map(|p| p + i).filter(|c| *c < next_close && next_open.is_none_or(|o| *c < o)) {
            i = c + s[c..].find("-->")? + 3;
            continue;
        }
        match next_open {
            Some(o) if o < next_close => {
                depth += 1;
                i = o + "<template".len();
            }
            _ => {
                depth -= 1;
                if depth == 0 {
                    return Some((kind, name, &s[head_end..next_close], next_close + "</template>".len()));
                }
                i = next_close + "</template>".len();
            }
        }
    }
}

/// `{name}` in plain text put in from the values; anything else as written.
fn names(t: &str, scope: &[&Values]) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let from = &rest[at + 1..];
        let len = from.char_indices().take_while(|(i, c)| c.is_ascii_alphabetic() || *c == '_' || (*i > 0 && c.is_ascii_digit())).map(|(i, c)| i + c.len_utf8()).last().unwrap_or(0);
        let value = (len > 0 && from[len..].starts_with('}')).then(|| scope.iter().rev().find_map(|v| v.get(&from[..len]))).flatten();
        match value {
            Some(Value::Text(s)) => {
                out.push_str(&escape(s));
                rest = &from[len + 1..];
            }
            Some(Value::Html(h)) => {
                out.push_str(&h.0);
                rest = &from[len + 1..];
            }
            _ => {
                out.push('{');
                rest = from;
            }
        }
    }
    out.push_str(rest);
    out
}

/// What is wrong in a page file: a template never closed, or of a kind this module does not know.
/// For a project's test, so a page edited in Studio is checked before it ships.
pub fn problems(template: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut i = 0;
    while let Some(p) = template[i..].find(OPEN) {
        let at = i + p;
        if let Some(c) = template[i..at].find("<!--").map(|c| i + c) {
            i = template[c..].find("-->").map(|e| c + e + 3).unwrap_or(template.len());
            continue;
        }
        match template_at(&template[at..]) {
            Some((kind, name, _, _)) if !matches!(kind, "each" | "if" | "unless") => v.push(format!("template data-{kind}=\"{name}\": not each, if or unless")),
            Some(_) => {}
            None => v.push(format!("a template at byte {at} not closed")),
        }
        i = at + OPEN.len();
    }
    v
}

/// The `{name}`s a page file asks for, outside and inside its templates, each once, in order.
pub fn wanted(template: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        let from = &rest[at + 1..];
        let len = from.char_indices().take_while(|(i, c)| c.is_ascii_alphabetic() || *c == '_' || (*i > 0 && c.is_ascii_digit())).map(|(i, c)| i + c.len_utf8()).last().unwrap_or(0);
        if len > 0 && from[len..].starts_with('}') && !v.iter().any(|n| n == &from[..len]) {
            v.push(from[..len].to_string());
        }
        rest = from;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_filled_with_words_rows_and_choices() {
        let t = "<style>a{color:red}</style><h1>{title}</h1><template data-each=\"rows\"><a href=\"{url}\">{name} ({title})</a></template><template data-if=\"none\"><p>ว่าง</p></template><template data-unless=\"none\">.</template><script>if (a) { b(); }</script>";
        let v = Values::new().text("title", "ประวัติ <ของฉัน>").list("rows", vec![Values::new().text("url", "https://a.th/?q=\"x\"").text("name", "เอ"), Values::new().text("url", "b").text("name", "บี").text("title", "ของบี")]);
        let h = fill(t, &v).into_string();
        assert_eq!(
            h,
            "<style>a{color:red}</style><h1>ประวัติ &lt;ของฉัน&gt;</h1><a href=\"https://a.th/?q=&quot;x&quot;\">เอ (ประวัติ &lt;ของฉัน&gt;)</a><a href=\"b\">บี (ของบี)</a>.<script>if (a) { b(); }</script>"
        );
        let empty = fill(t, &Values::new().text("title", "t").list("rows", vec![]).flag("none", true)).into_string();
        assert!(empty.contains("<p>ว่าง</p>") && !empty.contains("<a ") && !empty.contains("</template>"));
    }

    #[test]
    fn what_a_value_holds_is_never_read_again() {
        let t = "{a}|{b}";
        let h = fill(t, &Values::new().text("a", "{b}<template data-if=\"x\">").text("b", "B")).into_string();
        assert_eq!(h, "{b}&lt;template data-if=&quot;x&quot;&gt;|B");
        // markup given as Html is put in as it is
        assert_eq!(fill("<i>{x}</i>", &Values::new().html("x", Html::text("<"))).into_string(), "<i>&lt;</i>");
        assert_eq!(fill("{x}", &Values::new().html("x", Html::trusted("<svg/>"))).into_string(), "<svg/>");
    }

    #[test]
    fn templates_nest_and_a_broken_one_is_left_as_written() {
        let t = "<template data-each=\"cards\"><h2>{h}</h2><template data-each=\"rows\">[{n}]</template></template>";
        let v = Values::new().list("cards", vec![Values::new().text("h", "1").list("rows", vec![Values::new().text("n", "a"), Values::new().text("n", "b")]), Values::new().text("h", "2").list("rows", vec![])]);
        assert_eq!(fill(t, &v).into_string(), "<h2>1</h2>[a][b]<h2>2</h2>");
        let broken = "x<template data-each=\"r\">{n}";
        assert_eq!(fill(broken, &Values::new().text("n", "N")).into_string(), "x<template data-each=\"r\">N");
        assert_eq!(problems(broken).len(), 1);
        assert_eq!(problems("<template data-loop=\"r\"></template>").len(), 1);
        assert!(problems(t).is_empty());
        assert_eq!(wanted(t), vec!["h", "n"]);
        // names that are not names: left alone
        assert_eq!(fill("{1x}{a-b}{}{ a}", &Values::new().text("a", "!")).into_string(), "{1x}{a-b}{}{ a}");
    }

    #[test]
    fn a_comment_is_left_as_written() {
        let t = "<!-- rows come in <template data-each> and {name} --><template data-each=\"r\">{n}</template><!-- unclosed {n}";
        assert!(problems(t).is_empty(), "{:?}", problems(t));
        let h = fill(t, &Values::new().list("r", vec![Values::new().text("n", "a")]).text("name", "X")).into_string();
        assert_eq!(h, "<!-- rows come in <template data-each> and {name} -->a<!-- unclosed {n}");
        // inside a template too
        let t = "<template data-each=\"r\"><!-- </template> <template --><i>{n}</i></template>";
        assert_eq!(fill(t, &Values::new().list("r", vec![Values::new().text("n", "a")])).into_string(), "<!-- </template> <template --><i>a</i>");
    }

    #[test]
    fn many_rows_are_filled_in_one_pass() {
        let rows: Vec<Values> = (0..20_000).map(|i| Values::new().text("n", i.to_string())).collect();
        let t = "<template data-each=\"rows\"><li>{n}</li></template>";
        let start = std::time::Instant::now();
        let h = fill(t, &Values::new().list("rows", rows)).into_string();
        assert!(h.ends_with("<li>19999</li>"));
        assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
    }
}
