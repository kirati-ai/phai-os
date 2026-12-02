//! XML 1.0 (W3C, fifth edition) as Phai reads it: elements, attributes in either quote, text,
//! comments, CDATA sections, processing instructions and a DOCTYPE skipped, the five named
//! entities and character references. No namespaces processing, no DTD. Every element keeps its
//! line, so a problem is reported where it is. Used by `phai-wayland`'s code generator to read the
//! protocol files (wayland.xml, xdg-shell.xml).

#![forbid(unsafe_code)]

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    /// The element's own text (not its children's), joined, as written.
    pub text: String,
    pub line: usize,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// The child elements called `name`.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    pub fn first(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }
}

/// A problem and its line (from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

struct R<'a> {
    s: &'a str,
    at: usize,
    line: usize,
}

fn bad(line: usize, m: impl Into<String>) -> Problem {
    Problem { line, message: m.into() }
}

fn unescape(s: &str, line: usize) -> Result<String, Problem> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        let end = rest[i..].find(';').ok_or_else(|| bad(line, "an '&' with no ';'"))? + i;
        let e = &rest[i + 1..end];
        let c = match e {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32).ok_or_else(|| bad(line, format!("&{e};")))?,
            _ if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32).ok_or_else(|| bad(line, format!("&{e};")))?,
            _ => return Err(bad(line, format!("the entity &{e}; is not one of XML's five"))),
        };
        out.push(c);
        rest = &rest[end + 1..];
    }
    out += rest;
    Ok(out)
}

impl<'a> R<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.at..]
    }

    fn advance(&mut self, n: usize) {
        self.line += self.s[self.at..self.at + n].matches('\n').count();
        self.at += n;
    }

    /// Skips past `end`, which must come.
    fn skip_past(&mut self, end: &str, what: &str) -> Result<&'a str, Problem> {
        let line = self.line;
        let i = self.rest().find(end).ok_or_else(|| bad(line, format!("{what} never ends")))?;
        let inner = &self.rest()[..i];
        self.advance(i + end.len());
        Ok(inner)
    }

    fn space(&mut self) {
        let n = self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\r', '\n']).len();
        self.advance(n);
    }

    fn name(&mut self) -> Result<String, Problem> {
        let n = self.rest().find(|c: char| !(c.is_alphanumeric() || "_-.:".contains(c))).unwrap_or(self.rest().len());
        if n == 0 {
            return Err(bad(self.line, "a name was expected"));
        }
        let s = self.rest()[..n].to_string();
        self.advance(n);
        Ok(s)
    }

    /// Comments, processing instructions and a DOCTYPE between things.
    fn misc(&mut self) -> Result<bool, Problem> {
        if self.rest().starts_with("<!--") {
            self.advance(4);
            self.skip_past("-->", "a comment")?;
            Ok(true)
        } else if self.rest().starts_with("<?") {
            self.skip_past("?>", "a processing instruction")?;
            Ok(true)
        } else if self.rest().starts_with("<!DOCTYPE") {
            self.skip_past(">", "the DOCTYPE")?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn element(&mut self, depth: usize) -> Result<Element, Problem> {
        if depth > 256 {
            return Err(bad(self.line, "elements nested too deep"));
        }
        let line = self.line;
        self.advance(1); // '<'
        let mut e = Element { name: self.name()?, line, ..Element::default() };
        loop {
            self.space();
            if self.rest().starts_with("/>") {
                self.advance(2);
                return Ok(e);
            }
            if self.rest().starts_with('>') {
                self.advance(1);
                break;
            }
            let aline = self.line;
            let n = self.name()?;
            self.space();
            if !self.rest().starts_with('=') {
                return Err(bad(aline, format!("'=' after {n}")));
            }
            self.advance(1);
            self.space();
            let q = self.rest().chars().next().filter(|c| *c == '"' || *c == '\'').ok_or_else(|| bad(aline, "a value in quotes"))?;
            self.advance(1);
            let v = self.skip_past(&q.to_string(), "an attribute value")?;
            if e.attrs.iter().any(|(a, _)| *a == n) {
                return Err(bad(aline, format!("{n} given twice")));
            }
            e.attrs.push((n, unescape(v, aline)?));
        }
        loop {
            if self.rest().is_empty() {
                return Err(bad(line, format!("<{}> is never closed", e.name)));
            }
            if self.rest().starts_with("</") {
                self.advance(2);
                let end = self.name()?;
                self.space();
                if end != e.name || !self.rest().starts_with('>') {
                    return Err(bad(self.line, format!("</{}> was expected", e.name)));
                }
                self.advance(1);
                return Ok(e);
            }
            if self.rest().starts_with("<![CDATA[") {
                self.advance(9);
                let t = self.skip_past("]]>", "a CDATA section")?;
                e.text += t;
            } else if self.misc()? {
            } else if self.rest().starts_with('<') {
                let c = self.element(depth + 1)?;
                e.children.push(c);
            } else {
                let n = self.rest().find('<').unwrap_or(self.rest().len());
                let tline = self.line;
                let t = &self.rest()[..n];
                e.text += &unescape(t, tline)?;
                self.advance(n);
            }
        }
    }
}

/// Reads a document: its root element.
pub fn parse(text: &str) -> Result<Element, Problem> {
    let mut r = R { s: text.strip_prefix('\u{feff}').unwrap_or(text), at: 0, line: 1 };
    loop {
        r.space();
        if !r.misc()? {
            break;
        }
    }
    if !r.rest().starts_with('<') {
        return Err(bad(r.line, "no root element"));
    }
    let root = r.element(0)?;
    loop {
        r.space();
        if !r.misc()? {
            break;
        }
    }
    if !r.rest().is_empty() {
        return Err(bad(r.line, "more after the root element"));
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document() {
        let d = parse("<?xml version=\"1.0\"?>\n<!-- c -->\n<p name='x &amp; y'>\n  <a>one &lt;two&gt;</a><b/><![CDATA[<raw>]]>\n</p>\n").unwrap();
        assert_eq!((d.name.as_str(), d.attr("name"), d.line), ("p", Some("x & y"), 3));
        assert_eq!(d.first("a").unwrap().text, "one <two>");
        assert_eq!(d.all("b").count(), 1);
        assert!(d.text.contains("<raw>"));
    }

    #[test]
    fn problems_say_where() {
        assert_eq!(parse("<a>\n<b>\n</a>").unwrap_err().line, 3);
        assert!(parse("<a x='1' x='2'/>").is_err());
        assert!(parse("<a>&nbsp;</a>").is_err());
        assert!(parse("<a/><b/>").is_err());
        assert_eq!(parse("<a>&#x0E44;&#3612;</a>").unwrap().text, "ไผ");
    }

    /// The real protocol files read whole: their interfaces counted by hand from the files.
    #[test]
    fn the_wayland_protocol_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/protocol");
        for (f, interfaces) in [("wayland.xml", 23), ("xdg-shell.xml", 5)] {
            let p = parse(&std::fs::read_to_string(dir.join(f)).unwrap()).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert_eq!(p.name, "protocol");
            assert_eq!(p.all("interface").count(), interfaces, "{f}");
        }
    }
}
