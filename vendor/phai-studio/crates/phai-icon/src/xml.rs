//! The part of XML 1.0 an icon file uses: an optional `<?xml ...?>` line, comments, elements with
//! attributes in single or double quotes, the five named entities and numeric ones. Text between
//! elements may only be white space; DOCTYPE, CDATA and processing instructions elsewhere are
//! refused. Every element keeps its line, so a problem is reported where it is.

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String, usize)>,
    pub children: Vec<Element>,
    pub line: usize,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _, _)| n == name).map(|(_, v, _)| v.as_str())
    }
}

/// A problem and the line it is on (from 1).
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

struct Reader<'a> {
    s: &'a [u8],
    at: usize,
    line: usize,
}

fn problem(line: usize, message: impl Into<String>) -> Problem {
    Problem { line, message: message.into() }
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b':' || b == b'.' || b >= 0x80
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn starts(&self, p: &str) -> bool {
        self.s[self.at..].starts_with(p.as_bytes())
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.at += 1;
        if b == b'\n' {
            self.line += 1;
        }
        Some(b)
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.bump();
        }
    }

    /// Skips white space and comments; `Err` for text that is not white space.
    fn skip_between(&mut self) -> Result<(), Problem> {
        loop {
            self.skip_space();
            if self.starts("<!--") {
                let line = self.line;
                self.at += 4;
                loop {
                    if self.starts("-->") {
                        self.at += 3;
                        break;
                    }
                    if self.bump().is_none() {
                        return Err(problem(line, "a comment that never ends"));
                    }
                }
            } else if self.peek().is_some_and(|b| b != b'<') {
                return Err(problem(self.line, "text in the file (icons have no text)"));
            } else {
                return Ok(());
            }
        }
    }

    fn name(&mut self) -> Result<String, Problem> {
        let start = self.at;
        while self.peek().is_some_and(is_name_byte) {
            self.bump();
        }
        if start == self.at {
            return Err(problem(self.line, "a name was expected"));
        }
        Ok(String::from_utf8_lossy(&self.s[start..self.at]).into_owned())
    }

    fn value(&mut self) -> Result<String, Problem> {
        let line = self.line;
        let q = match self.bump() {
            Some(q @ (b'"' | b'\'')) => q,
            _ => return Err(problem(line, "an attribute value must be in quotes")),
        };
        let start = self.at;
        loop {
            match self.peek() {
                None => return Err(problem(line, "a value that never ends")),
                Some(b) if b == q => break,
                Some(b'<') => return Err(problem(self.line, "'<' inside a value")),
                Some(_) => {
                    self.bump();
                }
            }
        }
        let raw = String::from_utf8_lossy(&self.s[start..self.at]).into_owned();
        self.bump();
        unescape(&raw).ok_or_else(|| problem(line, "an entity that is not &amp; &lt; &gt; &quot; &apos; or &#n;"))
    }

    fn element(&mut self, depth: usize) -> Result<Element, Problem> {
        if depth > 32 {
            return Err(problem(self.line, "elements nested too deep"));
        }
        let line = self.line;
        if self.bump() != Some(b'<') {
            return Err(problem(line, "'<' was expected"));
        }
        if self.starts("!") || self.starts("?") {
            return Err(problem(line, "DOCTYPE, CDATA and instructions are not part of an icon"));
        }
        let name = self.name()?;
        let mut attrs = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                Some(b'/') => {
                    self.bump();
                    if self.bump() != Some(b'>') {
                        return Err(problem(self.line, "'/>' was expected"));
                    }
                    return Ok(Element { name, attrs, children: vec![], line });
                }
                Some(b'>') => {
                    self.bump();
                    break;
                }
                Some(_) => {
                    let aline = self.line;
                    let n = self.name()?;
                    self.skip_space();
                    if self.bump() != Some(b'=') {
                        return Err(problem(aline, format!("'=' was expected after {n}")));
                    }
                    self.skip_space();
                    let v = self.value()?;
                    if attrs.iter().any(|(a, _, _): &(String, String, usize)| *a == n) {
                        return Err(problem(aline, format!("{n} given twice")));
                    }
                    attrs.push((n, v, aline));
                }
                None => return Err(problem(line, format!("<{name}> never ends"))),
            }
        }
        let mut children = Vec::new();
        loop {
            self.skip_between()?;
            if self.starts("</") {
                self.at += 2;
                let end = self.name()?;
                self.skip_space();
                if end != name || self.bump() != Some(b'>') {
                    return Err(problem(self.line, format!("</{name}> was expected")));
                }
                return Ok(Element { name, attrs, children, line });
            }
            if self.peek().is_none() {
                return Err(problem(line, format!("<{name}> is never closed")));
            }
            children.push(self.element(depth + 1)?);
        }
    }
}

fn unescape(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        let end = rest[i..].find(';')? + i;
        let ent = &rest[i + 1..end];
        let c = match ent {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ if ent.starts_with("#x") => char::from_u32(u32::from_str_radix(&ent[2..], 16).ok()?)?,
            _ if ent.starts_with('#') => char::from_u32(ent[1..].parse().ok()?)?,
            _ => return None,
        };
        out.push(c);
        rest = &rest[end + 1..];
    }
    out += rest;
    Some(out)
}

/// Reads a whole file: its one root element.
pub fn parse(text: &str) -> Result<Element, Problem> {
    let mut r = Reader { s: text.as_bytes(), at: 0, line: 1 };
    if r.starts("\u{feff}") {
        r.at += 3;
    }
    r.skip_space();
    if r.starts("<?xml") {
        let line = r.line;
        loop {
            if r.starts("?>") {
                r.at += 2;
                break;
            }
            if r.bump().is_none() {
                return Err(problem(line, "the <?xml line never ends"));
            }
        }
    }
    r.skip_between()?;
    let root = r.element(0)?;
    r.skip_between()?;
    if r.peek().is_some() {
        return Err(problem(r.line, "more after the root element"));
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_file() {
        let e = parse("<?xml version=\"1.0\"?>\n<!-- c -->\n<svg a='1' b=\"x &amp; &#65;\">\n  <path d=\"M0 0\"/>\n</svg>\n").unwrap();
        assert_eq!((e.name.as_str(), e.line), ("svg", 3));
        assert_eq!(e.attr("b"), Some("x & A"));
        assert_eq!(e.children[0].line, 4);
    }

    #[test]
    fn problems_name_their_line() {
        assert_eq!(parse("<svg>\n<g>\nhello\n</g></svg>").unwrap_err().line, 3);
        assert_eq!(parse("<svg>\n<!DOCTYPE x>\n</svg>").unwrap_err().line, 2);
        assert_eq!(parse("<svg>\n<g a=1/>\n</svg>").unwrap_err().line, 2);
        assert_eq!(parse("<svg><g></svg>").unwrap_err().message, "</g> was expected");
        assert!(parse("<svg a=\"1\" a=\"2\"/>").is_err());
        assert!(parse("<svg b=\"&nbsp;\"/>").is_err());
        assert!(parse("<svg/><svg/>").is_err());
    }
}
