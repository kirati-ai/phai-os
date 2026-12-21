//! PHP's DOM, as far as a site builds, signs and checks XML with it (e-Tax's XAdES, ETDA's XML):
//! DOMDocument, DOMElement, DOMText, DOMNodeList, DOMXPath. Written from the specifications:
//! XML 1.0 (the reader), Canonical XML 1.0 (`C14N()`, inclusive, without comments), XPath 1.0 for
//! location paths of child steps (`/*/ds:Signature`, `a/b[@Type="x"]`, `//c`, `.`, `..`, `[n]`),
//! and libxml's way of writing (`saveXML`) and of keeping namespace declarations when an element
//! made with createElementNS is appended (php_dom's dom_reconcile_ns), checked against PHP 8.2.
//!
//! The nodes of each document live here, in this request's arena; an object holds its document's
//! number and its node's, and the same node is always the same object. Everything goes when the
//! next request begins. What PHP has and this does not yet: DOMAttr nodes, formatOutput,
//! XPath functions and axes other than child / descendant, DTDs (refused when read).

use std::cell::RefCell;
use std::collections::HashMap;

use super::rt::{self, ClassInfo, Ctx, MethodInfo, R};
use super::{Array, Value, NULL};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(NULL)
}

fn warn(msg: &str) {
    eprintln!("PHP Warning: {msg}");
}

const XMLNS: &str = "http://www.w3.org/2000/xmlns/";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
/// Deepest nesting read, as libxml without XML_PARSE_HUGE.
const MAX_DEPTH: usize = 256;

#[derive(Clone)]
struct Attr {
    prefix: Option<String>,
    local: String,
    ns: Option<String>,
    value: String,
}

#[derive(Clone)]
enum Kind {
    Document,
    Element { prefix: Option<String>, local: String, ns: Option<String>, attrs: Vec<Attr>, nsdefs: Vec<(Option<String>, String)> },
    Text(String),
    CData(String),
    Comment(String),
    Pi(String, String),
}

struct Node {
    kind: Kind,
    parent: Option<usize>,
    children: Vec<usize>,
}

struct Doc {
    nodes: Vec<Node>,
    version: String,
    encoding: String,
    /// The PHP object of each node that has one (the document's at 0).
    objs: HashMap<usize, Value>,
}

thread_local! {
    static DOCS: RefCell<HashMap<i64, Doc>> = RefCell::new(HashMap::new());
    static NEXT: RefCell<i64> = const { RefCell::new(1) };
    /// Each DOMXPath's namespaces, by the object's id.
    static XPATHS: RefCell<HashMap<u64, (i64, Vec<(String, String)>)>> = RefCell::new(HashMap::new());
}

/// A new request: the last one's documents gone.
pub fn reset() {
    let docs = DOCS.with(|d| std::mem::take(&mut *d.borrow_mut()));
    drop(docs);
    XPATHS.with(|x| x.borrow_mut().clear());
}

fn with_doc<T>(id: i64, f: impl FnOnce(&mut Doc) -> T) -> Option<T> {
    DOCS.with(|d| d.borrow_mut().get_mut(&id).map(f))
}

/// The document and node an object stands for.
fn handle(v: &Value) -> Option<(i64, usize)> {
    let Value::Obj(o) = v else { return None };
    let d = o.get("\0doc");
    if d.is_null() {
        return None;
    }
    Some((d.int(), o.get("\0node").int() as usize))
}

fn class_for(kind: &Kind) -> &'static str {
    match kind {
        Kind::Document => "DOMDocument",
        Kind::Element { .. } => "DOMElement",
        Kind::Text(_) => "DOMText",
        Kind::CData(_) => "DOMCdataSection",
        Kind::Comment(_) => "DOMComment",
        Kind::Pi(..) => "DOMProcessingInstruction",
    }
}

/// The node's object, made the first time it is asked for.
fn object(doc: i64, node: usize) -> R {
    if let Some(Some(v)) = with_doc(doc, |d| d.objs.get(&node).cloned()) {
        return Ok(v);
    }
    let Some(class) = with_doc(doc, |d| class_for(&d.nodes[node].kind)) else { return Ok(NULL) };
    let o = rt::new(class, &mut [])?;
    if let Value::Obj(obj) = &o {
        obj.set("\0doc", Value::Int(doc));
        obj.set("\0node", Value::Int(node as i64));
    }
    with_doc(doc, |d| d.objs.insert(node, o.clone()));
    Ok(o)
}

fn new_node(doc: i64, kind: Kind) -> R {
    let Some(n) = with_doc(doc, |d| {
        d.nodes.push(Node { kind, parent: None, children: Vec::new() });
        d.nodes.len() - 1
    }) else {
        return Err(rt::error("Error", "Couldn't fetch DOMDocument"));
    };
    object(doc, n)
}

fn split_qname(q: &str) -> (Option<String>, String) {
    match q.split_once(':') {
        Some((p, l)) if !p.is_empty() && !l.is_empty() => (Some(p.to_string()), l.to_string()),
        _ => (None, q.to_string()),
    }
}

fn valid_name(n: &str) -> bool {
    let mut cs = n.chars();
    matches!(cs.next(), Some(c) if c.is_alphabetic() || c == '_' || c == ':') && cs.all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.') || c as u32 >= 0xB7)
}

// ---- reading and writing the tree -----------------------------------------------------------

/// The namespace a prefix means at node `n` (its own declarations, then its ancestors').
fn lookup(d: &Doc, mut n: Option<usize>, prefix: Option<&str>) -> Option<String> {
    if prefix == Some("xml") {
        return Some(XML_NS.to_string());
    }
    let mut steps = 0;
    while let Some(i) = n {
        if let Kind::Element { nsdefs, .. } = &d.nodes[i].kind {
            if let Some((_, u)) = nsdefs.iter().find(|(p, _)| p.as_deref() == prefix) {
                return (!u.is_empty()).then(|| u.clone());
            }
        }
        n = d.nodes[i].parent;
        steps += 1;
        if steps > 1_000_000 {
            break;
        }
    }
    None
}

/// The declarations in scope at `n`, the nearest winning: prefix => URI.
fn in_scope(d: &Doc, n: usize) -> Vec<(Option<String>, String)> {
    let mut chain = Vec::new();
    let mut at = Some(n);
    while let Some(i) = at {
        chain.push(i);
        at = d.nodes[i].parent;
    }
    let mut out: Vec<(Option<String>, String)> = Vec::new();
    for &i in chain.iter().rev() {
        if let Kind::Element { nsdefs, .. } = &d.nodes[i].kind {
            for (p, u) in nsdefs {
                match out.iter_mut().find(|(q, _)| q == p) {
                    Some(slot) => slot.1 = u.clone(),
                    None => out.push((p.clone(), u.clone())),
                }
            }
        }
    }
    out
}

fn text_of(d: &Doc, n: usize) -> String {
    let mut s = String::new();
    let mut stack = vec![n];
    while let Some(i) = stack.pop() {
        match &d.nodes[i].kind {
            Kind::Text(t) | Kind::CData(t) => s.push_str(t),
            Kind::Element { .. } | Kind::Document => stack.extend(d.nodes[i].children.iter().rev()),
            _ => {}
        }
    }
    s
}

fn is_ancestor(d: &Doc, a: usize, mut n: Option<usize>) -> bool {
    while let Some(i) = n {
        if i == a {
            return true;
        }
        n = d.nodes[i].parent;
    }
    false
}

fn detach(d: &mut Doc, n: usize) {
    if let Some(p) = d.nodes[n].parent.take() {
        d.nodes[p].children.retain(|&c| c != n);
    }
}

/// `$parent->appendChild($child)` (or insertBefore when `before` is given).
fn insert(parent: &Value, child: &Value, before: Option<&Value>) -> R {
    let (Some((pd, p)), Some((cd, c))) = (handle(parent), handle(child)) else {
        return Err(rt::error("TypeError", "DOMNode::appendChild(): Argument #1 ($node) must be of type DOMNode"));
    };
    if pd != cd {
        return Err(rt::error("DOMException", "Wrong Document Error"));
    }
    let before = before.and_then(handle).map(|(_, b)| b);
    let r = with_doc(pd, |d| {
        if is_ancestor(d, c, Some(p)) || matches!(d.nodes[c].kind, Kind::Document) || !matches!(d.nodes[p].kind, Kind::Element { .. } | Kind::Document) {
            return Err("Hierarchy Request Error");
        }
        if matches!(d.nodes[p].kind, Kind::Document) && matches!(d.nodes[c].kind, Kind::Element { .. }) && d.nodes[p].children.iter().any(|&k| matches!(d.nodes[k].kind, Kind::Element { .. }) && k != c) {
            return Err("Hierarchy Request Error");
        }
        detach(d, c);
        let at = before.and_then(|b| d.nodes[p].children.iter().position(|&k| k == b)).unwrap_or(d.nodes[p].children.len());
        d.nodes[p].children.insert(at, c);
        d.nodes[c].parent = Some(p);
        // dom_reconcile_ns: a declaration the new parent's scope already makes, by the same
        // prefix, goes (only the appended element's own)
        let dropped: Vec<usize> = match &d.nodes[c].kind {
            Kind::Element { nsdefs, .. } => nsdefs
                .iter()
                .enumerate()
                .filter(|(_, (pre, uri))| pre.is_some() && in_scope(d, p).iter().any(|(q, u)| u == uri && q == pre))
                .map(|(i, _)| i)
                .collect(),
            _ => Vec::new(),
        };
        if let Kind::Element { nsdefs, .. } = &mut d.nodes[c].kind {
            for i in dropped.into_iter().rev() {
                nsdefs.remove(i);
            }
        }
        Ok(())
    });
    match r {
        Some(Ok(())) => Ok(child.clone()),
        Some(Err(e)) => Err(rt::error("DOMException", e)),
        None => Ok(Value::Bool(false)),
    }
}

// ---- writing: saveXML and C14N ------------------------------------------------------------

fn esc_text(s: &str, c14n: bool, ascii: bool, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str(if c14n { "&#xD;" } else { "&#13;" }),
            c if ascii && !c.is_ascii() => out.push_str(&format!("&#x{:X};", c as u32)),
            c => out.push(c),
        }
    }
}

fn esc_attr(s: &str, c14n: bool, ascii: bool, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' if !c14n => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str(if c14n { "&#xA;" } else { "&#10;" }),
            '\r' => out.push_str(if c14n { "&#xD;" } else { "&#13;" }),
            '\t' => out.push_str(if c14n { "&#x9;" } else { "&#9;" }),
            c if ascii && !c.is_ascii() => out.push_str(&format!("&#x{:X};", c as u32)),
            c => out.push(c),
        }
    }
}

fn qname(prefix: &Option<String>, local: &str) -> String {
    match prefix {
        Some(p) => format!("{p}:{local}"),
        None => local.to_string(),
    }
}

/// libxml's writing of a node and what is under it (no line breaks or indent added).
fn write_node(d: &Doc, n: usize, out: &mut String) {
    let ascii = d.encoding.is_empty();
    // (node, closing?)
    let mut stack = vec![(n, false)];
    while let Some((i, closing)) = stack.pop() {
        match &d.nodes[i].kind {
            Kind::Element { prefix, local, attrs, nsdefs, .. } => {
                let q = qname(prefix, local);
                if closing {
                    out.push_str(&format!("</{q}>"));
                    continue;
                }
                out.push('<');
                out.push_str(&q);
                for (p, u) in nsdefs {
                    out.push_str(&match p {
                        Some(p) => format!(" xmlns:{p}=\""),
                        None => " xmlns=\"".to_string(),
                    });
                    esc_attr(u, false, ascii, out);
                    out.push('"');
                }
                for a in attrs {
                    out.push(' ');
                    out.push_str(&qname(&a.prefix, &a.local));
                    out.push_str("=\"");
                    esc_attr(&a.value, false, ascii, out);
                    out.push('"');
                }
                if d.nodes[i].children.is_empty() {
                    out.push_str("/>");
                } else {
                    out.push('>');
                    stack.push((i, true));
                    stack.extend(d.nodes[i].children.iter().rev().map(|&c| (c, false)));
                }
            }
            Kind::Text(t) => esc_text(t, false, ascii, out),
            Kind::CData(t) => out.push_str(&format!("<![CDATA[{t}]]>")),
            Kind::Comment(t) => out.push_str(&format!("<!--{t}-->")),
            Kind::Pi(t, v) => out.push_str(&if v.is_empty() { format!("<?{t}?>") } else { format!("<?{t} {v}?>") }),
            Kind::Document => {
                for &c in &d.nodes[i].children {
                    write_node(d, c, out);
                    out.push('\n');
                }
            }
        }
    }
}

fn save_xml(d: &Doc, node: Option<usize>) -> String {
    let mut out = String::new();
    match node {
        Some(n) if n != 0 => write_node(d, n, &mut out),
        _ => {
            out.push_str(&format!("<?xml version=\"{}\"", d.version));
            if !d.encoding.is_empty() {
                out.push_str(&format!(" encoding=\"{}\"", d.encoding));
            }
            out.push_str("?>\n");
            write_node(d, 0, &mut out);
        }
    }
    out
}

/// Canonical XML 1.0 (inclusive, comments left out) of a node and what is under it: the
/// namespaces in scope rendered where they first appear (all of them on the first element), the
/// namespace declarations sorted by prefix, the attributes by namespace URI then local name.
fn c14n(d: &Doc, n: usize) -> String {
    let mut out = String::new();
    // (node, closing?, the declarations rendered above it)
    let mut stack: Vec<(usize, bool, Vec<(Option<String>, String)>)> = vec![(n, false, Vec::new())];
    while let Some((i, closing, above)) = stack.pop() {
        match &d.nodes[i].kind {
            Kind::Element { prefix, local, attrs, .. } => {
                let q = qname(prefix, local);
                if closing {
                    out.push_str(&format!("</{q}>"));
                    continue;
                }
                let scope = in_scope(d, i);
                let mut decl: Vec<&(Option<String>, String)> = scope
                    .iter()
                    .filter(|(p, u)| {
                        let had = above.iter().find(|(q, _)| q == p).map(|(_, v)| v.as_str());
                        match p {
                            // xmlns="" only where a default was rendered above
                            None if u.is_empty() => had.is_some_and(|v| !v.is_empty()),
                            _ => had != Some(u.as_str()),
                        }
                    })
                    .collect();
                decl.sort_by(|a, b| a.0.as_deref().unwrap_or("").cmp(b.0.as_deref().unwrap_or("")));
                out.push('<');
                out.push_str(&q);
                for (p, u) in &decl {
                    out.push_str(&match p {
                        Some(p) => format!(" xmlns:{p}=\""),
                        None => " xmlns=\"".to_string(),
                    });
                    esc_attr(u, true, false, &mut out);
                    out.push('"');
                }
                let mut sorted: Vec<&Attr> = attrs.iter().collect();
                sorted.sort_by(|a, b| (a.ns.as_deref().unwrap_or(""), a.local.as_str()).cmp(&(b.ns.as_deref().unwrap_or(""), b.local.as_str())));
                for a in sorted {
                    out.push(' ');
                    out.push_str(&qname(&a.prefix, &a.local));
                    out.push_str("=\"");
                    esc_attr(&a.value, true, false, &mut out);
                    out.push('"');
                }
                out.push('>');
                let mut now = above.clone();
                for (p, u) in scope {
                    match now.iter_mut().find(|(q, _)| *q == p) {
                        Some(slot) => slot.1 = u,
                        None => now.push((p, u)),
                    }
                }
                stack.push((i, true, Vec::new()));
                for &c in d.nodes[i].children.iter().rev() {
                    stack.push((c, false, now.clone()));
                }
            }
            Kind::Text(t) | Kind::CData(t) => esc_text(t, true, false, &mut out),
            Kind::Pi(t, v) => out.push_str(&if v.is_empty() { format!("<?{t}?>") } else { format!("<?{t} {v}?>") }),
            Kind::Comment(_) => {}
            Kind::Document => {
                // the root element, with the PIs around it on lines of their own (C14N 2.1)
                let kids: Vec<usize> = d.nodes[i].children.iter().copied().filter(|&c| !matches!(d.nodes[c].kind, Kind::Comment(_))).collect();
                let root = kids.iter().position(|&c| matches!(d.nodes[c].kind, Kind::Element { .. }));
                for (k, &c) in kids.iter().enumerate() {
                    if root.is_some_and(|r| k > r) {
                        out.push('\n');
                    }
                    out.push_str(&c14n(d, c));
                    if root.is_some_and(|r| k < r) {
                        out.push('\n');
                    }
                }
            }
        }
    }
    out
}

// ---- reading: loadXML ------------------------------------------------------------------------

struct Reader<'a> {
    s: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.at..]
    }
    fn eat(&mut self, t: &str) -> bool {
        if self.rest().starts_with(t) {
            self.at += t.len();
            true
        } else {
            false
        }
    }
    fn space(&mut self) {
        let n = self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\n', '\r']).len();
        self.at += n;
    }
    fn until(&mut self, t: &str) -> Option<&'a str> {
        let i = self.rest().find(t)?;
        let v = &self.rest()[..i];
        self.at += i + t.len();
        Some(v)
    }
    fn name(&mut self) -> Option<&'a str> {
        let r = self.rest();
        let n = r.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/' | '?' | '"' | '\'' | '<')).unwrap_or(r.len());
        let v = &r[..n];
        (n > 0 && valid_name(v)).then(|| {
            self.at += n;
            v
        })
    }
}

/// Character and entity references replaced (XML 1.0 4.1, 4.6); None for one that is not.
fn unescape(s: &str) -> Option<String> {
    if !s.contains('&') {
        return Some(s.to_string());
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let end = after.find(';')?;
        let r = &after[..end];
        let c = match r {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ if r.starts_with("#x") => char::from_u32(u32::from_str_radix(&r[2..], 16).ok()?)?,
            _ if r.starts_with('#') => char::from_u32(r[1..].parse().ok()?)?,
            _ => return None,
        };
        out.push(c);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// An XML document read into a new arena: None with the reason when it is not well-formed.
fn parse(src: &str) -> Result<Doc, String> {
    let norm;
    let s = if src.contains('\r') {
        norm = src.replace("\r\n", "\n").replace('\r', "\n");
        norm.as_str()
    } else {
        src
    };
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let mut d = Doc { nodes: vec![Node { kind: Kind::Document, parent: None, children: Vec::new() }], version: "1.0".into(), encoding: String::new(), objs: HashMap::new() };
    let mut r = Reader { s, at: 0 };
    if r.eat("<?xml") {
        let decl = r.until("?>").ok_or("XML declaration not finished")?;
        let attr = |k: &str| -> Option<String> {
            let i = decl.find(k)?;
            let v = decl[i + k.len()..].trim_start().strip_prefix('=')?.trim_start();
            let q = v.chars().next()?;
            let v = &v[1..];
            Some(v[..v.find(q)?].to_string())
        };
        d.version = attr("version").unwrap_or_else(|| "1.0".into());
        d.encoding = attr("encoding").unwrap_or_default();
    }
    let mut cur = 0usize;
    let mut depth = 0usize;
    let mut seen_root = false;
    let add = |d: &mut Doc, parent: usize, kind: Kind| -> usize {
        d.nodes.push(Node { kind, parent: Some(parent), children: Vec::new() });
        let i = d.nodes.len() - 1;
        d.nodes[parent].children.push(i);
        i
    };
    while r.at < s.len() {
        if r.eat("<!--") {
            let t = r.until("-->").ok_or("Comment not terminated")?;
            add(&mut d, cur, Kind::Comment(t.to_string()));
        } else if r.eat("<![CDATA[") {
            if cur == 0 {
                return Err("CDATA outside the root element".into());
            }
            let t = r.until("]]>").ok_or("CData section not finished")?;
            add(&mut d, cur, Kind::CData(t.to_string()));
        } else if r.rest().starts_with("<!DOCTYPE") {
            return Err("phs does not read DTDs".into());
        } else if r.eat("<?") {
            let body = r.until("?>").ok_or("PI not finished")?;
            let (t, v) = body.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim_start())).unwrap_or((body, ""));
            add(&mut d, cur, Kind::Pi(t.to_string(), v.to_string()));
        } else if r.eat("</") {
            let n = r.name().ok_or("bad end tag")?;
            r.space();
            if !r.eat(">") {
                return Err("bad end tag".into());
            }
            let Kind::Element { prefix, local, .. } = &d.nodes[cur].kind else { return Err("end tag without start".into()) };
            if qname(prefix, local) != n {
                return Err(format!("Opening and ending tag mismatch: {} and {n}", qname(prefix, local)));
            }
            cur = d.nodes[cur].parent.unwrap_or(0);
            depth -= 1;
        } else if r.eat("<") {
            if cur == 0 && seen_root {
                return Err("Extra content at the end of the document".into());
            }
            let n = r.name().ok_or("StartTag: invalid element name")?;
            let mut attrs: Vec<(String, String)> = Vec::new();
            let empty;
            loop {
                let before = r.at;
                r.space();
                if r.eat("/>") {
                    empty = true;
                    break;
                }
                if r.eat(">") {
                    empty = false;
                    break;
                }
                if r.at == before {
                    return Err("attributes construct error".into());
                }
                let k = r.name().ok_or("attributes construct error")?;
                r.space();
                if !r.eat("=") {
                    return Err("AttValue: = expected".into());
                }
                r.space();
                let q = if r.eat("\"") { "\"" } else if r.eat("'") { "'" } else { return Err("AttValue: \" or ' expected".into()) };
                let v = r.until(q).ok_or("AttValue: ' expected")?;
                if v.contains('<') {
                    return Err("Unescaped '<' not allowed in attributes values".into());
                }
                let v = unescape(&v.replace(['\n', '\t'], " ")).ok_or("EntityRef: expecting ';'")?;
                if attrs.iter().any(|(a, _)| a == k) {
                    return Err(format!("Attribute {k} redefined"));
                }
                attrs.push((k.to_string(), v));
            }
            let (prefix, local) = split_qname(n);
            let nsdefs: Vec<(Option<String>, String)> = attrs
                .iter()
                .filter_map(|(k, v)| if k == "xmlns" { Some((None, v.clone())) } else { k.strip_prefix("xmlns:").map(|p| (Some(p.to_string()), v.clone())) })
                .collect();
            let i = add(&mut d, cur, Kind::Element { prefix: prefix.clone(), local, ns: None, attrs: Vec::new(), nsdefs });
            let ns = lookup(&d, Some(i), prefix.as_deref());
            if prefix.is_some() && ns.is_none() {
                return Err(format!("Namespace prefix {} on {n} is not defined", prefix.unwrap_or_default()));
            }
            let mut list = Vec::new();
            for (k, v) in attrs {
                if k == "xmlns" || k.starts_with("xmlns:") {
                    continue;
                }
                let (p, l) = split_qname(&k);
                let ans = match &p {
                    Some(p) => Some(lookup(&d, Some(i), Some(p)).ok_or(format!("Namespace prefix {p} for {l} on {n} is not defined"))?),
                    None => None,
                };
                list.push(Attr { prefix: p, local: l, ns: ans, value: v });
            }
            if let Kind::Element { ns: slot, attrs, .. } = &mut d.nodes[i].kind {
                *slot = ns;
                *attrs = list;
            }
            if cur == 0 {
                seen_root = true;
            }
            if !empty {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(format!("Excessive depth in document: {MAX_DEPTH} use XML_PARSE_HUGE option"));
                }
                cur = i;
            }
        } else {
            let end = r.rest().find('<').unwrap_or(r.rest().len());
            let raw = &r.rest()[..end];
            r.at += end;
            if cur == 0 {
                if !raw.trim().is_empty() {
                    return Err(if seen_root { "Extra content at the end of the document" } else { "Start tag expected, '<' not found" }.into());
                }
                continue;
            }
            let t = unescape(raw).ok_or("EntityRef: expecting ';'")?;
            // one text node for text that runs on (an entity does not split it)
            match d.nodes[cur].children.last().copied() {
                Some(last) if matches!(d.nodes[last].kind, Kind::Text(_)) => {
                    if let Kind::Text(prev) = &mut d.nodes[last].kind {
                        prev.push_str(&t);
                    }
                }
                _ => {
                    add(&mut d, cur, Kind::Text(t));
                }
            }
        }
    }
    if cur != 0 {
        return Err("Premature end of data".into());
    }
    if !seen_root {
        return Err("Start tag expected, '<' not found".into());
    }
    Ok(d)
}

// ---- XPath (location paths of child steps) ---------------------------------------------------

enum Test {
    Any,
    Name(Option<String>, String),
    Text,
    Node,
}

enum Pred {
    Attr(Option<String>, String, Option<String>),
    Pos(usize),
}

struct Step {
    descend: bool,
    axis: u8, // b'c' child, b's' self, b'p' parent
    test: Test,
    preds: Vec<Pred>,
}

fn parse_path(e: &str) -> Option<(bool, Vec<Step>)> {
    let e = e.trim();
    let absolute = e.starts_with('/');
    let mut steps = Vec::new();
    let mut rest = e;
    let mut descend = false;
    if let Some(r) = rest.strip_prefix("//") {
        descend = true;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('/') {
        rest = r;
    }
    while !rest.is_empty() {
        // a step ends at a '/' outside brackets and quotes
        let mut depth = 0;
        let mut quote = None;
        let mut end = rest.len();
        for (i, c) in rest.char_indices() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '[') => depth += 1,
                (None, ']') => depth -= 1,
                (None, '/') if depth == 0 => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        let step = &rest[..end];
        let (head, mut preds_src) = match step.find('[') {
            Some(i) => (&step[..i], &step[i..]),
            None => (step, ""),
        };
        let head = head.trim();
        let (axis, test) = match head {
            "." => (b's', Test::Node),
            ".." => (b'p', Test::Node),
            "*" => (b'c', Test::Any),
            "text()" => (b'c', Test::Text),
            "node()" => (b'c', Test::Node),
            h => {
                let h = h.strip_prefix("child::").unwrap_or(h);
                if !valid_name(h) {
                    return None;
                }
                let (p, l) = split_qname(h);
                (b'c', Test::Name(p, l))
            }
        };
        let mut preds = Vec::new();
        while let Some(r) = preds_src.strip_prefix('[') {
            let close = r.find(']')?;
            let p = r[..close].trim();
            preds_src = &r[close + 1..];
            if let Ok(n) = p.parse::<usize>() {
                preds.push(Pred::Pos(n));
            } else if let Some(a) = p.strip_prefix('@') {
                match a.split_once('=') {
                    Some((name, v)) => {
                        let v = v.trim();
                        let q = v.chars().next()?;
                        if !(q == '"' || q == '\'') || !v.ends_with(q) || v.len() < 2 {
                            return None;
                        }
                        let (pp, l) = split_qname(name.trim());
                        preds.push(Pred::Attr(pp, l, Some(v[1..v.len() - 1].to_string())));
                    }
                    None => {
                        let (pp, l) = split_qname(a.trim());
                        preds.push(Pred::Attr(pp, l, None));
                    }
                }
            } else {
                return None;
            }
        }
        if !preds_src.trim().is_empty() {
            return None;
        }
        steps.push(Step { descend, axis, test, preds });
        descend = false;
        rest = &rest[end..];
        if let Some(r) = rest.strip_prefix("//") {
            descend = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix('/') {
            rest = r;
            if rest.is_empty() {
                return None;
            }
        }
    }
    Some((absolute, steps))
}

fn query(d: &Doc, ns: &[(String, String)], expr: &str, ctx: usize) -> Option<Vec<usize>> {
    let (absolute, steps) = parse_path(expr)?;
    let resolve = |p: &Option<String>| -> Option<Option<String>> {
        match p {
            None => Some(None),
            Some(p) => ns.iter().find(|(q, _)| q == p).map(|(_, u)| Some(u.clone())),
        }
    };
    let mut set = vec![if absolute { 0 } else { ctx }];
    for st in &steps {
        let mut next: Vec<usize> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for &n in &set {
            let pool: Vec<usize> = match st.axis {
                b's' => vec![n],
                b'p' => d.nodes[n].parent.into_iter().collect(),
                _ if st.descend => {
                    let mut all = Vec::new();
                    let mut stack: Vec<usize> = d.nodes[n].children.iter().rev().copied().collect();
                    while let Some(i) = stack.pop() {
                        all.push(i);
                        stack.extend(d.nodes[i].children.iter().rev());
                    }
                    all
                }
                _ => d.nodes[n].children.clone(),
            };
            let mut hits: Vec<usize> = Vec::new();
            for i in pool {
                let ok = match (&st.test, &d.nodes[i].kind) {
                    (Test::Node, _) => true,
                    (Test::Text, Kind::Text(_) | Kind::CData(_)) => true,
                    (Test::Any, Kind::Element { .. }) => true,
                    (Test::Name(p, l), Kind::Element { local, ns: ens, .. }) => local == l && resolve(p)? == *ens,
                    _ => false,
                };
                if !ok {
                    continue;
                }
                let mut keep = true;
                for pr in &st.preds {
                    if let Pred::Attr(p, l, want) = pr {
                        let Kind::Element { attrs, .. } = &d.nodes[i].kind else {
                            keep = false;
                            break;
                        };
                        let pns = resolve(p)?;
                        let got = attrs.iter().find(|a| &a.local == l && a.ns == pns).map(|a| a.value.as_str());
                        keep &= match want {
                            Some(w) => got == Some(w.as_str()),
                            None => got.is_some(),
                        };
                    }
                }
                if keep {
                    hits.push(i);
                }
            }
            for pr in &st.preds {
                if let Pred::Pos(k) = pr {
                    hits = hits.get(k.wrapping_sub(1)).copied().into_iter().collect();
                }
            }
            for h in hits {
                if seen.insert(h) {
                    next.push(h);
                }
            }
        }
        set = next;
    }
    Some(set)
}

// ---- the classes -----------------------------------------------------------------------------

fn this(ctx: &Ctx) -> Result<(i64, usize), rt::Throw> {
    handle(&ctx.this).ok_or_else(|| rt::error("Error", "Couldn't fetch the DOM object"))
}

fn doc_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let id = NEXT.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        *n
    });
    let version = if a.is_empty() { "1.0".to_string() } else { arg(a, 0).string() };
    let encoding = arg(a, 1).string();
    let d = Doc { nodes: vec![Node { kind: Kind::Document, parent: None, children: Vec::new() }], version, encoding, objs: HashMap::from([(0, ctx.this.clone())]) };
    DOCS.with(|m| m.borrow_mut().insert(id, d));
    if let Value::Obj(o) = &ctx.this {
        o.set("\0doc", Value::Int(id));
        o.set("\0node", Value::Int(0));
    }
    Ok(NULL)
}

fn element_from(doc: i64, ns: Option<String>, q: &str, value: Option<String>, method: &str) -> R {
    if !valid_name(q) {
        return Err(rt::error("DOMException", "Invalid Character Error"));
    }
    // createElement keeps `ram:ID` whole, a name with no namespace (libxml's xmlNewDocNode);
    // only createElementNS reads a prefix and wants its namespace
    let (prefix, local) = if method == "createElement" { (None, q.to_string()) } else { split_qname(q) };
    if prefix.is_some() && ns.is_none() {
        return Err(rt::error("DOMException", "Namespace Error"));
    }
    let nsdefs = match &ns {
        Some(u) if prefix.as_deref() != Some("xml") => vec![(prefix.clone(), u.clone())],
        _ => Vec::new(),
    };
    let el = new_node(doc, Kind::Element { prefix, local, ns, attrs: Vec::new(), nsdefs })?;
    if let Some(v) = value.filter(|v| !v.is_empty()) {
        // the value is read as XML text: its entities replaced, a stray '&' refused (as libxml)
        match unescape(&v) {
            Some(t) => {
                let t = new_node(doc, Kind::Text(t))?;
                insert(&el, &t, None)?;
            }
            None => warn(&format!("DOMDocument::{method}(): unterminated entity reference")),
        }
    }
    Ok(el)
}

fn create_element(ctx: &Ctx, a: &mut [Value]) -> R {
    let (doc, _) = this(ctx)?;
    element_from(doc, None, &arg(a, 0).string(), (a.len() > 1).then(|| arg(a, 1).string()), "createElement")
}

fn create_element_ns(ctx: &Ctx, a: &mut [Value]) -> R {
    let (doc, _) = this(ctx)?;
    let ns = Some(arg(a, 0)).filter(|v| !v.is_null() && !v.string().is_empty()).map(|v| v.string());
    element_from(doc, ns, &arg(a, 1).string(), (a.len() > 2).then(|| arg(a, 2).string()), "createElementNS")
}

fn create_text(ctx: &Ctx, a: &mut [Value]) -> R {
    let (doc, _) = this(ctx)?;
    new_node(doc, Kind::Text(arg(a, 0).string()))
}

fn create_comment(ctx: &Ctx, a: &mut [Value]) -> R {
    let (doc, _) = this(ctx)?;
    new_node(doc, Kind::Comment(arg(a, 0).string()))
}

fn create_cdata(ctx: &Ctx, a: &mut [Value]) -> R {
    let (doc, _) = this(ctx)?;
    new_node(doc, Kind::CData(arg(a, 0).string()))
}

fn append_child(ctx: &Ctx, a: &mut [Value]) -> R {
    insert(&ctx.this, &arg(a, 0), None)
}

fn insert_before(ctx: &Ctx, a: &mut [Value]) -> R {
    let b = arg(a, 1);
    insert(&ctx.this, &arg(a, 0), (!b.is_null()).then_some(&b))
}

fn remove_child(ctx: &Ctx, a: &mut [Value]) -> R {
    let (d, p) = this(ctx)?;
    let child = arg(a, 0);
    let Some((cd, c)) = handle(&child) else { return Err(rt::error("TypeError", "DOMNode::removeChild(): Argument #1 ($child) must be of type DOMNode")) };
    let ok = cd == d && with_doc(d, |doc| doc.nodes[c].parent == Some(p) && { detach(doc, c); true }).unwrap_or(false);
    if !ok {
        return Err(rt::error("DOMException", "Not Found Error"));
    }
    Ok(child)
}

fn has_child_nodes(ctx: &Ctx, _: &mut [Value]) -> R {
    let (d, n) = this(ctx)?;
    Ok(Value::Bool(with_doc(d, |doc| !doc.nodes[n].children.is_empty()).unwrap_or(false)))
}

fn save_xml_m(ctx: &Ctx, a: &mut [Value]) -> R {
    let (d, _) = this(ctx)?;
    let node = match arg(a, 0) {
        Value::Null => None,
        v => match handle(&v) {
            Some((nd, n)) if nd == d => Some(n),
            _ => return Err(rt::error("DOMException", "Wrong Document Error")),
        },
    };
    Ok(with_doc(d, |doc| Value::from(save_xml(doc, node))).unwrap_or(Value::Bool(false)))
}

fn load_xml(ctx: &Ctx, a: &mut [Value]) -> R {
    let (d, _) = this(ctx)?;
    let src = arg(a, 0).bytes().into_owned();
    if src.is_empty() {
        return Err(rt::error("ValueError", "DOMDocument::loadXML(): Argument #1 ($source) must not be empty"));
    }
    let parsed = match String::from_utf8(src) {
        Ok(s) => parse(&s),
        Err(_) => Err("Input is not proper UTF-8".to_string()),
    };
    match parsed {
        Ok(mut new) => {
            // the old nodes' objects stand for nothing now; this object keeps standing for the document
            new.objs.insert(0, ctx.this.clone());
            DOCS.with(|m| m.borrow_mut().insert(d, new));
            Ok(Value::Bool(true))
        }
        Err(e) => {
            warn(&format!("DOMDocument::loadXML(): {e} in Entity"));
            Ok(Value::Bool(false))
        }
    }
}

fn c14n_m(ctx: &Ctx, a: &mut [Value]) -> R {
    if arg(a, 0).truthy() || arg(a, 1).truthy() {
        return Err(rt::error("Error", "phs: C14N() exclusive or with comments is not written yet"));
    }
    let (d, n) = this(ctx)?;
    Ok(with_doc(d, |doc| Value::from(c14n(doc, n))).unwrap_or(Value::Bool(false)))
}

fn set_attr(ctx: &Ctx, ns: Option<String>, q: &str, v: String) -> R {
    let (d, n) = this(ctx)?;
    if !valid_name(q) {
        return Err(rt::error("DOMException", "Invalid Character Error"));
    }
    let (prefix, local) = split_qname(q);
    with_doc(d, |doc| {
        let Kind::Element { attrs, nsdefs, .. } = &mut doc.nodes[n].kind else { return };
        if ns.as_deref() == Some(XMLNS) || (ns.is_none() && (q == "xmlns" || prefix.as_deref() == Some("xmlns"))) {
            let p = if q == "xmlns" { None } else { Some(local.clone()) };
            match nsdefs.iter_mut().find(|(x, _)| *x == p) {
                Some(slot) => slot.1 = v,
                None => nsdefs.push((p, v)),
            }
            return;
        }
        match attrs.iter_mut().find(|a| a.local == local && a.ns == ns) {
            Some(a) => a.value = v,
            None => attrs.push(Attr { prefix: if ns.is_some() { prefix } else { None }, local: if ns.is_some() { local } else { q.to_string() }, ns, value: v }),
        }
    });
    Ok(Value::Bool(true))
}

fn set_attribute(ctx: &Ctx, a: &mut [Value]) -> R {
    set_attr(ctx, None, &arg(a, 0).string(), arg(a, 1).string())
}

fn set_attribute_ns(ctx: &Ctx, a: &mut [Value]) -> R {
    let ns = Some(arg(a, 0)).filter(|v| !v.is_null() && !v.string().is_empty()).map(|v| v.string());
    set_attr(ctx, ns, &arg(a, 1).string(), arg(a, 2).string())
}

fn find_attr(ctx: &Ctx, name: &str) -> Result<Option<String>, rt::Throw> {
    let (d, n) = this(ctx)?;
    Ok(with_doc(d, |doc| match &doc.nodes[n].kind {
        Kind::Element { attrs, .. } => attrs.iter().find(|a| qname(&a.prefix, &a.local) == name).map(|a| a.value.clone()),
        _ => None,
    })
    .flatten())
}

fn get_attribute(ctx: &Ctx, a: &mut [Value]) -> R {
    Ok(Value::from(find_attr(ctx, &arg(a, 0).string())?.unwrap_or_default()))
}

fn has_attribute(ctx: &Ctx, a: &mut [Value]) -> R {
    Ok(Value::Bool(find_attr(ctx, &arg(a, 0).string())?.is_some()))
}

fn remove_attribute(ctx: &Ctx, a: &mut [Value]) -> R {
    let (d, n) = this(ctx)?;
    let name = arg(a, 0).string();
    Ok(Value::Bool(
        with_doc(d, |doc| match &mut doc.nodes[n].kind {
            Kind::Element { attrs, .. } => {
                let before = attrs.len();
                attrs.retain(|x| qname(&x.prefix, &x.local) != name);
                attrs.len() != before
            }
            _ => false,
        })
        .unwrap_or(false),
    ))
}

fn node_list(doc: i64, nodes: Vec<usize>) -> R {
    let mut items = Vec::with_capacity(nodes.len());
    for n in nodes {
        items.push(object(doc, n)?);
    }
    let o = rt::new("DOMNodeList", &mut [])?;
    if let Value::Obj(obj) = &o {
        obj.set("\0list", Value::from(Array::from_values(items)));
    }
    Ok(o)
}

fn by_tag(ctx: &Ctx, a: &mut [Value]) -> R {
    let (d, n) = this(ctx)?;
    let name = arg(a, 0).string();
    let hits = with_doc(d, |doc| {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = doc.nodes[n].children.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            if let Kind::Element { prefix, local, .. } = &doc.nodes[i].kind {
                if name == "*" || qname(prefix, local) == name {
                    out.push(i);
                }
            }
            stack.extend(doc.nodes[i].children.iter().rev());
        }
        out
    })
    .unwrap_or_default();
    node_list(d, hits)
}

fn list_item(ctx: &Ctx, a: &mut [Value]) -> R {
    let Value::Obj(o) = &ctx.this else { return Ok(NULL) };
    let i = arg(a, 0).int();
    if i < 0 {
        return Ok(NULL);
    }
    Ok(match o.get("\0list") {
        Value::Array(l) => l.get(&super::Key::from(i)).cloned().unwrap_or(NULL),
        _ => NULL,
    })
}

fn list_count(ctx: &Ctx, _: &mut [Value]) -> R {
    let Value::Obj(o) = &ctx.this else { return Ok(Value::Int(0)) };
    Ok(Value::Int(match o.get("\0list") {
        Value::Array(l) => l.len() as i64,
        _ => 0,
    }))
}

fn xpath_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let Some((d, _)) = handle(&arg(a, 0)) else { return Err(rt::error("TypeError", "DOMXPath::__construct(): Argument #1 ($document) must be of type DOMDocument")) };
    if let Value::Obj(o) = &ctx.this {
        o.set("document", arg(a, 0));
        XPATHS.with(|x| x.borrow_mut().insert(o.id, (d, Vec::new())));
    }
    Ok(NULL)
}

fn register_ns(ctx: &Ctx, a: &mut [Value]) -> R {
    let Value::Obj(o) = &ctx.this else { return Ok(Value::Bool(false)) };
    let (p, u) = (arg(a, 0).string(), arg(a, 1).string());
    Ok(Value::Bool(
        XPATHS
            .with(|x| {
                x.borrow_mut().get_mut(&o.id).map(|(_, list)| {
                    list.retain(|(q, _)| *q != p);
                    list.push((p, u));
                })
            })
            .is_some(),
    ))
}

fn xpath_query(ctx: &Ctx, a: &mut [Value]) -> R {
    let Value::Obj(o) = &ctx.this else { return Ok(Value::Bool(false)) };
    let Some((d, ns)) = XPATHS.with(|x| x.borrow().get(&o.id).cloned()) else { return Ok(Value::Bool(false)) };
    let expr = arg(a, 0).string();
    let at = match handle(&arg(a, 1)) {
        Some((cd, n)) if cd == d => n,
        Some(_) => return Ok(Value::Bool(false)),
        None => with_doc(d, |doc| doc.nodes[0].children.iter().copied().find(|&c| matches!(doc.nodes[c].kind, Kind::Element { .. }))).flatten().unwrap_or(0),
    };
    match with_doc(d, |doc| query(doc, &ns, &expr, at)).flatten() {
        Some(hits) => node_list(d, hits),
        None => {
            warn(&format!("DOMXPath::query(): Invalid expression (phs reads paths of child steps): {expr}"));
            Ok(Value::Bool(false))
        }
    }
}

/// A DOM object's live property (`textContent`, `parentNode`, ...): None for one it has not, which
/// is then read as a plain property.
pub fn get(o: &rt::Obj, name: &str) -> Option<Value> {
    if o.class.name == "DOMNodeList" {
        return (name == "length").then(|| Value::Int(match o.get("\0list") {
            Value::Array(l) => l.len() as i64,
            _ => 0,
        }));
    }
    let d = o.get("\0doc");
    if d.is_null() {
        return None;
    }
    let (d, n) = (d.int(), o.get("\0node").int() as usize);
    let obj = |i: Option<usize>| -> Value { i.and_then(|i| object(d, i).ok()).unwrap_or(NULL) };
    let r: Option<Option<Value>> = with_doc(d, |doc| {
        let node = doc.nodes.get(n)?;
        let sibling = |step: isize| -> Option<usize> {
            let p = node.parent?;
            let kids = &doc.nodes[p].children;
            let i = kids.iter().position(|&k| k == n)? as isize + step;
            (i >= 0).then(|| kids.get(i as usize).copied()).flatten()
        };
        Some(match name {
            "textContent" => match &node.kind {
                Kind::Document => NULL,
                Kind::Comment(t) | Kind::Text(t) | Kind::CData(t) => Value::from(t.clone()),
                Kind::Pi(_, v) => Value::from(v.clone()),
                _ => Value::from(text_of(doc, n)),
            },
            "nodeValue" => match &node.kind {
                Kind::Document => NULL,
                Kind::Comment(t) | Kind::Text(t) | Kind::CData(t) => Value::from(t.clone()),
                Kind::Pi(_, v) => Value::from(v.clone()),
                _ => Value::from(text_of(doc, n)),
            },
            "nodeName" | "tagName" => Value::from(match &node.kind {
                Kind::Element { prefix, local, .. } => qname(prefix, local),
                Kind::Document => "#document".into(),
                Kind::Text(_) => "#text".into(),
                Kind::CData(_) => "#cdata-section".into(),
                Kind::Comment(_) => "#comment".into(),
                Kind::Pi(t, _) => t.clone(),
            }),
            "localName" => match &node.kind {
                Kind::Element { local, .. } => Value::from(local.clone()),
                _ => NULL,
            },
            "prefix" => Value::from(match &node.kind {
                Kind::Element { prefix, .. } => prefix.clone().unwrap_or_default(),
                _ => String::new(),
            }),
            "namespaceURI" => match &node.kind {
                Kind::Element { ns: Some(u), .. } => Value::from(u.clone()),
                _ => NULL,
            },
            "nodeType" => Value::Int(match &node.kind {
                Kind::Element { .. } => 1,
                Kind::Text(_) => 3,
                Kind::CData(_) => 4,
                Kind::Pi(..) => 7,
                Kind::Comment(_) => 8,
                Kind::Document => 9,
            }),
            "documentElement" if n == 0 => return Some(Some(Value::Int(node.children.iter().copied().find(|&c| matches!(doc.nodes[c].kind, Kind::Element { .. })).map(|c| c as i64).unwrap_or(-1)))),
            "parentNode" => return Some(Some(Value::Int(node.parent.map(|p| p as i64).unwrap_or(-1)))),
            "firstChild" => return Some(Some(Value::Int(node.children.first().map(|&c| c as i64).unwrap_or(-1)))),
            "lastChild" => return Some(Some(Value::Int(node.children.last().map(|&c| c as i64).unwrap_or(-1)))),
            "nextSibling" => return Some(Some(Value::Int(sibling(1).map(|c| c as i64).unwrap_or(-1)))),
            "previousSibling" => return Some(Some(Value::Int(sibling(-1).map(|c| c as i64).unwrap_or(-1)))),
            "ownerDocument" if n != 0 => return Some(Some(Value::Int(0))),
            "childNodes" => return Some(Some(Value::from(Array::from_values(node.children.iter().map(|&c| Value::Int(c as i64)))))),
            "encoding" | "xmlEncoding" if n == 0 => Value::from(doc.encoding.clone()),
            "version" | "xmlVersion" if n == 0 => Value::from(doc.version.clone()),
            _ => return None,
        })
        .map(Some)
    })
    .flatten();
    // node numbers turned into objects outside the arena's borrow
    match (name, r) {
        (_, None) => None,
        ("childNodes", Some(Some(Value::Array(l)))) => {
            let list: Vec<usize> = l.values().map(|v| v.int() as usize).collect();
            node_list(d, list).ok()
        }
        ("documentElement" | "parentNode" | "firstChild" | "lastChild" | "nextSibling" | "previousSibling" | "ownerDocument", Some(Some(Value::Int(i)))) => Some(obj((i >= 0).then_some(i as usize))),
        (_, Some(v)) => v,
    }
}

/// A DOM object's live property written: true when it was one (`textContent`, `nodeValue`).
pub fn set(o: &rt::Obj, name: &str, v: &Value) -> bool {
    if !matches!(name, "textContent" | "nodeValue") {
        return false;
    }
    let d = o.get("\0doc");
    if d.is_null() {
        return false;
    }
    let (d, n) = (d.int(), o.get("\0node").int() as usize);
    let text = v.string();
    let made = with_doc(d, |doc| match &mut doc.nodes[n].kind {
        Kind::Text(t) | Kind::CData(t) | Kind::Comment(t) => {
            *t = text.clone();
            false
        }
        Kind::Element { .. } => {
            for c in std::mem::take(&mut doc.nodes[n].children) {
                doc.nodes[c].parent = None;
            }
            if !text.is_empty() {
                doc.nodes.push(Node { kind: Kind::Text(text.clone()), parent: Some(n), children: Vec::new() });
                let i = doc.nodes.len() - 1;
                doc.nodes[n].children.push(i);
            }
            true
        }
        _ => false,
    });
    made.is_some()
}

macro_rules! m {
    ($lower:literal, $name:literal, $code:expr) => {
        MethodInfo { lower: $lower, name: $name, code: $code, flags: 0, by_ref: &[], params: &[], attrs: &[] }
    };
}

const NODE_METHODS: &[MethodInfo] = &[
    m!("appendchild", "appendChild", append_child),
    m!("insertbefore", "insertBefore", insert_before),
    m!("removechild", "removeChild", remove_child),
    m!("haschildnodes", "hasChildNodes", has_child_nodes),
    m!("c14n", "C14N", c14n_m),
];

const DOC_METHODS: &[MethodInfo] = &[
    m!("__construct", "__construct", doc_construct),
    m!("createelement", "createElement", create_element),
    m!("createelementns", "createElementNS", create_element_ns),
    m!("createtextnode", "createTextNode", create_text),
    m!("createcomment", "createComment", create_comment),
    m!("createcdatasection", "createCDATASection", create_cdata),
    m!("savexml", "saveXML", save_xml_m),
    m!("loadxml", "loadXML", load_xml),
    m!("getelementsbytagname", "getElementsByTagName", by_tag),
];

const ELEMENT_METHODS: &[MethodInfo] = &[
    m!("setattribute", "setAttribute", set_attribute),
    m!("setattributens", "setAttributeNS", set_attribute_ns),
    m!("getattribute", "getAttribute", get_attribute),
    m!("hasattribute", "hasAttribute", has_attribute),
    m!("removeattribute", "removeAttribute", remove_attribute),
    m!("getelementsbytagname", "getElementsByTagName", by_tag),
];

const LIST_METHODS: &[MethodInfo] = &[m!("item", "item", list_item), m!("count", "count", list_count)];

const XPATH_METHODS: &[MethodInfo] = &[m!("__construct", "__construct", xpath_construct), m!("registernamespace", "registerNamespace", register_ns), m!("query", "query", xpath_query), m!("evaluate", "evaluate", xpath_query)];

fn no_consts(_: &str) -> Option<R> {
    None
}

const fn class(name: &'static str, parent: Option<&'static str>, methods: &'static [MethodInfo]) -> ClassInfo {
    ClassInfo { name, parent, interfaces: &[], interface: false, methods, consts: no_consts, props: |_| Ok(Value::Null), statics: |_| None, attrs: &[], hidden: &[] }
}

pub static CLASSES: &[ClassInfo] = &[
    class("DOMNode", None, NODE_METHODS),
    class("DOMDocument", Some("DOMNode"), DOC_METHODS),
    class("DOMElement", Some("DOMNode"), ELEMENT_METHODS),
    class("DOMCharacterData", Some("DOMNode"), &[]),
    class("DOMText", Some("DOMCharacterData"), &[]),
    class("DOMCdataSection", Some("DOMText"), &[]),
    class("DOMComment", Some("DOMCharacterData"), &[]),
    class("DOMProcessingInstruction", Some("DOMNode"), &[]),
    class("DOMNodeList", None, LIST_METHODS),
    class("DOMXPath", None, XPATH_METHODS),
    class("DOMException", Some("Exception"), &[]),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// What PHP 8.2 gives for a document read in: C14N, saveXML (no encoding: past ASCII as
    /// references), the text; what is not XML is refused; a nesting past 256 is refused.
    #[test]
    fn reads_and_writes_as_libxml() {
        let d = parse("<?xml version=\"1.0\"?>\r\n<!-- c --><r xmlns=\"urn:d\" z=\"2\" b:y=\"3\" xmlns:b=\"urn:b\" a=\"l1\nl2\">t&amp;&#x0E44;<![CDATA[<raw>]]><e/><?pi x?></r>").unwrap();
        assert_eq!(c14n(&d, 0), "<r xmlns=\"urn:d\" xmlns:b=\"urn:b\" a=\"l1 l2\" z=\"2\" b:y=\"3\">t&amp;ไ&lt;raw&gt;<e></e><?pi x?></r>");
        assert_eq!(save_xml(&d, None), "<?xml version=\"1.0\"?>\n<!-- c -->\n<r xmlns=\"urn:d\" xmlns:b=\"urn:b\" z=\"2\" b:y=\"3\" a=\"l1 l2\">t&amp;&#xE44;<![CDATA[<raw>]]><e/><?pi x?></r>\n");
        assert_eq!(text_of(&d, 0), "t&ไ<raw>");
        for bad in ["<a x=\"1\"><b>", "not xml", "<a></b>", "<a/><b/>", "<p:a/>", "<a x='1' x='2'/>", "<a>&nope;</a>", "<!DOCTYPE a><a/>"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let deep = format!("{}{}", "<a>".repeat(300), "</a>".repeat(300));
        assert!(parse(&deep).is_err());
        let ok = format!("{}{}", "<a>".repeat(200), "</a>".repeat(200));
        assert!(parse(&ok).is_ok());
    }

    #[test]
    fn paths() {
        let d = parse("<r xmlns:ds=\"urn:ds\"><ds:S Id=\"1\"><ds:I><ds:R URI=\"\" T=\"x\"><ds:V>a</ds:V></ds:R><ds:R T=\"p\"><ds:V>b</ds:V></ds:R></ds:I></ds:S></r>").unwrap();
        let ns = vec![("ds".to_string(), "urn:ds".to_string())];
        let s = query(&d, &ns, "/*/ds:S", 0).unwrap();
        assert_eq!(s.len(), 1);
        let v = |p: &str| query(&d, &ns, p, s[0]).unwrap().iter().map(|&i| text_of(&d, i)).collect::<Vec<_>>().join(",");
        assert_eq!(v("ds:I/ds:R[@T=\"p\"]/ds:V"), "b");
        assert_eq!(v("ds:I/ds:R[@URI=\"\"]/ds:V"), "a");
        assert_eq!(v("ds:I/ds:R/ds:V"), "a,b");
        assert_eq!(v("ds:I/ds:R[2]/ds:V"), "b");
        assert_eq!(v("//ds:V"), "a,b");
        assert_eq!(v("ds:Nope"), "");
        assert_eq!(query(&d, &[], "ds:I", s[0]), None, "a prefix not registered");
        assert!(parse_path("a[").is_none() && parse_path("a/").is_none() && parse_path("count(a)").is_none());
    }
}
