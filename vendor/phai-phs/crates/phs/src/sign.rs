//! PHS's signature: one quiet line at the end of every full HTML page a PHS site serves - "หน้านี้
//! PHS สร้างใน 0.44 มิลลิวินาที · วัดอย่างไร", in English on an English page - with the real time
//! this page took and a link to how it is measured.
//!
//! It is PHS's default, not a licence term: PHS is under GPL-2.0-or-later with the PHS Runtime
//! Exception (LICENSE, LICENSES/PHS-runtime-exception.txt), which adds no such condition. A new
//! site carries it; a site may switch it off in its own settings, the site's `Cargo.toml`:
//!
//! ```toml
//! [package.metadata.phs]
//! signature = false
//! ```
//!
//! phs-compile reads it ([`Seal::on`]); with it off, no page of the site carries the line, and the
//! site runs as any other. With it on (the default), three places put it in:
//! 1. **phs-compile** writes `out.sign()?;` just before the last `</body>` of every page and
//!    layout that is a whole document (`page.rs`, `Node::Sign`), and counts them into the site's
//!    [`Seal`].
//! 2. **At load**, [`crate::run`] refuses a site compiled by a compiler of another scheme
//!    ([`Seal::check`]): its generated code and this runtime would not agree on what they share.
//!    That is a check that the build matches this PHS, not a demand of any licence.
//! 3. **As it serves**, [`crate::Out`] and the server's replies put it in themselves when a whole
//!    document reaches the end without it (generated code edited, a page made in a `.rs`, a page
//!    converted from PHP, PHS's own 404 and 403): before the last `</body>` (else the last
//!    `</html>`) still in hand, else at the end. Switched off, they put in nothing, and
//!    `out.sign()` writes nothing.
//!
//! What it never goes on: anything not `text/html`, a download (`Content-Disposition:
//! attachment`), a compressed body, a redirect, 204, 205, 206, 304, 1xx, the files of `public/`
//! (served as the files they are), and an HTML fragment (htmx, fetch: a body that does not begin as
//! a document and holds no `<html`, `<body` or `</body`). A full page fetched by a script (htmx's
//! hx-boost, a page swapped in whole) keeps it: the body it puts on screen is that page's.
//!
//! How it looks: the site's own font and colours (nothing set but size, place and a little
//! transparency), so it fits a dark theme and a light one. Under a strict Content-Security-Policy
//! (`style-src 'self'`, no inline style) it still works: the look is one small stylesheet PHS
//! serves itself at [`CSS_PATH`], linked beside the line, never a `style` attribute or a script;
//! where even that is refused, `align="center"` and `<small>` still give a small centred line.

use std::time::Duration;

/// Where the link goes: how PHS's time is measured. It opens in a new tab (`target="_blank"`, with
/// `rel="noopener"` so that page cannot reach back into this one) and carries the page's own time and
/// language (`?ms=0.44&lang=th`): the page there says what this page took, beside how it is measured
/// (the owner, 2026-12-18: "คลิกที่ วัดอย่างไร ต้องส่งค่ามาวัด แบบ _blank"). Which site the page was on,
/// the page there reads from the Referer's origin, which PHS's Referrer-Policy gives: no name of a
/// site, a path or a visitor is written into the link.
pub const LINK: &str = "https://phai-phs.monrak.net/speed";

/// The signature's stylesheet, served by every PHS site (server.rs), a year in the cache: the
/// version in its address changes when [`CSS`] does.
pub const CSS_PATH: &str = "/__phs/sign.css";
pub const CSS_HREF: &str = "/__phs/sign.css?v=1";

/// Small, centred, a little faded; the site's font, colours and link colour as they are. No box,
/// no background, never fixed over the page: a theme's `p` margins and colours are taken back to
/// these few, nothing more.
pub const CSS: &str = "/* ภาษาไผ่ · PHS: the signature at the end of every page PHS makes (on by default; a site may switch it off) */\n\
.phs-sign{display:block;position:static;float:none;clear:both;box-sizing:border-box;max-width:none;margin:1.5em auto .75em;padding:0 1em;\
border:0;background:none;box-shadow:none;text-align:center;font-size:.8rem;line-height:1.5;opacity:.65;visibility:visible}\n\
.phs-sign small{font-size:inherit}\n\
.phs-sign b{font-weight:600;font-variant-numeric:tabular-nums}\n";

/// What phs-compile and this runtime agree the signature is. A site compiled by a compiler of
/// another scheme is refused at load ([`Seal::check`]).
pub const SCHEME: u32 = 1;

/// What phs-compile wrote into a site (`SITE.sign` in `src/phs_site.rs`): whether the site's pages
/// carry the signature, how many of its pages are whole documents, and how many of those carry
/// `out.sign()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seal {
    pub scheme: u32,
    pub documents: u32,
    pub signed: u32,
    /// The site's own setting (`Cargo.toml` `[package.metadata.phs] signature`, true unless it
    /// says `false`): whether its pages carry the line.
    pub on: bool,
}

impl Seal {
    /// A site written in code, with no compiled pages (tests, small programs): the runtime signs
    /// every whole page it serves.
    pub const CODE: Seal = Seal { scheme: SCHEME, documents: 0, signed: 0, on: true };

    /// A site written in code that has switched the signature off.
    pub const OFF: Seal = Seal { on: false, ..Seal::CODE };

    /// Whether this site may be served: compiled by a compiler of this scheme, so its generated
    /// code and this runtime agree. A page without the signature is never a reason to refuse a
    /// site: with the signature on, the runtime puts it in itself; with it off, there is none.
    /// The error says why, in Thai and in English.
    pub fn check(&self) -> Result<(), String> {
        if self.scheme != SCHEME {
            return Err(format!(
                "เว็บนี้ถูก build ด้วย PHS ที่ไม่ตรงกับตัวที่รันอยู่ (แบบ {} ไม่ใช่ {SCHEME}): build ใหม่ด้วย phs build\n\
                 this site was built by a PHS that does not match this one (scheme {} is not {SCHEME}): build it again with phs build",
                self.scheme, self.scheme
            ));
        }
        Ok(())
    }
}

/// The language of the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Th,
    En,
}

/// The time as people read it: 0.44, 12.3, 148 (milliseconds).
pub fn ms(took: Duration) -> String {
    let v = took.as_secs_f64() * 1000.0;
    if v < 10.0 {
        format!("{v:.2}")
    } else if v < 100.0 {
        format!("{v:.1}")
    } else {
        format!("{}", v.round() as u64)
    }
}

/// The signature's HTML, its stylesheet's link first: one line.
pub fn html(lang: Lang, took: Duration) -> String {
    let t = ms(took);
    let words = match lang {
        Lang::Th => format!("หน้านี้ PHS สร้างใน <b>{t}</b> มิลลิวินาที · <a href=\"{LINK}?ms={t}&amp;lang=th\" target=\"_blank\" rel=\"noopener\">วัดอย่างไร</a>"),
        Lang::En => format!("This page was made by PHS in <b>{t}</b> ms · <a href=\"{LINK}?ms={t}&amp;lang=en\" target=\"_blank\" rel=\"noopener\">how it is measured</a>"),
    };
    format!("<link rel=\"stylesheet\" href=\"{CSS_HREF}\"><p class=\"phs-sign\" align=\"center\"><small>{words}</small></p>\n")
}

/// The most of a body's start that is read to see whether it is a document, and its language.
const LOOK: usize = 64 * 1024;

fn lower_starts(b: &[u8], with: &[u8]) -> bool {
    b.len() >= with.len() && b[..with.len()].eq_ignore_ascii_case(with)
}

/// Where `word` (lower case ASCII) is first found in `b`, in any case.
fn find_ci(b: &[u8], word: &[u8]) -> Option<usize> {
    if word.is_empty() || b.len() < word.len() {
        return None;
    }
    let first = word[0];
    (0..=b.len() - word.len()).find(|&i| b[i].to_ascii_lowercase() == first && b[i..i + word.len()].eq_ignore_ascii_case(word))
}

/// Where `word` (lower case ASCII) is last found in `b`, in any case.
fn rfind_ci(b: &[u8], word: &[u8]) -> Option<usize> {
    if word.is_empty() || b.len() < word.len() {
        return None;
    }
    (0..=b.len() - word.len()).rev().find(|&i| b[i..i + word.len()].eq_ignore_ascii_case(word))
}

/// `<tag` followed by the end of a tag name (a space, `>` or `/`), anywhere in `b`.
fn has_tag(b: &[u8], tag: &[u8]) -> bool {
    let mut from = 0;
    while let Some(i) = find_ci(&b[from..], tag) {
        let after = from + i + tag.len();
        match b.get(after) {
            Some(c) if c.is_ascii_whitespace() || *c == b'>' || *c == b'/' => return true,
            None => return false,
            _ => from = after,
        }
    }
    false
}

/// What a body begins with, past a BOM, spaces, `<?xml ?>` and comments.
fn start(b: &[u8]) -> &[u8] {
    let mut b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    loop {
        let skip = b.iter().take_while(|c| c.is_ascii_whitespace()).count();
        b = &b[skip..];
        if b.starts_with(b"<!--") {
            match find_ci(&b[4..], b"-->") {
                Some(i) => b = &b[4 + i + 3..],
                None => return &[],
            }
        } else if b.starts_with(b"<?xml") {
            match find_ci(b, b"?>") {
                Some(i) => b = &b[i + 2..],
                None => return &[],
            }
        } else {
            return b;
        }
    }
}

/// Whether the first part of a body (up to 64 KiB of it is read) is a whole HTML document: it
/// begins with `<!doctype html`, `<html`, `<head` or `<body`, or holds `<html`, `<body` or
/// `</body` (a page that wrote something before its doctype). A fragment holds none of them.
pub fn is_document(b: &[u8]) -> bool {
    let b = &b[..b.len().min(LOOK)];
    let s = start(b);
    lower_starts(s, b"<!doctype html")
        || [&b"<html"[..], b"<head", b"<body"].iter().any(|t| lower_starts(s, t) && s.get(t.len()).is_none_or(|c| c.is_ascii_whitespace() || *c == b'>' || *c == b'/'))
        || has_tag(b, b"<html")
        || has_tag(b, b"<body")
        || find_ci(b, b"</body").is_some()
}

/// The page's language from its `<html lang="...">` (up to 64 KiB of the body's start is read):
/// Thai when it says `th` or says nothing (Thai first, as PHS's sites are: lang.rs), English for
/// any other language.
pub fn lang_of(b: &[u8]) -> Lang {
    let b = &b[..b.len().min(LOOK)];
    let mut from = 0;
    let tag = loop {
        let Some(i) = find_ci(&b[from..], b"<html") else { return Lang::Th };
        let at = from + i + 5;
        match b.get(at) {
            Some(c) if c.is_ascii_whitespace() || *c == b'>' || *c == b'/' => {
                let end = b[at..].iter().position(|c| *c == b'>').map_or(b.len(), |e| at + e);
                break &b[at..end];
            }
            None => return Lang::Th,
            _ => from = at,
        }
    };
    // the attribute `lang` (not `xml:lang`, not `data-lang`): a space before it
    let mut from = 0;
    while let Some(i) = find_ci(&tag[from..], b"lang") {
        let at = from + i;
        from = at + 4;
        if at > 0 && !tag[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = &tag[at + 4..];
        let skip = rest.iter().take_while(|c| c.is_ascii_whitespace()).count();
        let Some(rest) = rest[skip..].strip_prefix(b"=") else { continue };
        let skip = rest.iter().take_while(|c| c.is_ascii_whitespace()).count();
        let rest = &rest[skip..];
        let value: &[u8] = match rest.first() {
            Some(q @ (b'"' | b'\'')) => {
                let v = &rest[1..];
                &v[..v.iter().position(|c| c == q).unwrap_or(v.len())]
            }
            _ => &rest[..rest.iter().position(|c| c.is_ascii_whitespace() || *c == b'>').unwrap_or(rest.len())],
        };
        let value = start(value);
        return if value.is_empty() || lower_starts(value, b"th") && value.get(2).is_none_or(|c| *c == b'-' || *c == b'_') { Lang::Th } else { Lang::En };
    }
    Lang::Th
}

/// Puts `line` in `body`: just before its last `</body`; with none, before its last `</html`;
/// else at its end.
pub fn insert(body: &mut Vec<u8>, line: &[u8]) {
    match rfind_ci(body, b"</body").or_else(|| rfind_ci(body, b"</html")) {
        Some(i) => {
            body.splice(i..i, line.iter().copied());
        }
        None => body.extend_from_slice(line),
    }
}

/// Whether an answer with these fields and this status may carry the signature at all: HTML,
/// not a download, not compressed, a status that has a page (not 1xx, 204, 205, 206, 3xx).
pub fn answer_takes_it(status: u16, fields: &[(String, String)]) -> bool {
    let field = |name: &str| fields.iter().rev().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
    if (100..200).contains(&status) || matches!(status, 204 | 205 | 206) || (300..400).contains(&status) {
        return false;
    }
    if !field("content-type").is_some_and(|v| v.trim_start().to_ascii_lowercase().starts_with("text/html")) {
        return false;
    }
    if field("content-encoding").is_some_and(|v| !v.trim().eq_ignore_ascii_case("identity")) {
        return false;
    }
    !field("content-disposition").is_some_and(|v| v.trim_start().to_ascii_lowercase().starts_with("attachment"))
}

/// A whole body in memory (a [`crate::Reply`]): signed when the site has the signature on, the
/// body is a document and the answer takes it.
pub fn into_body(on: bool, status: u16, fields: &[(String, String)], body: &mut Vec<u8>, took: Duration) {
    if on && answer_takes_it(status, fields) && is_document(body) {
        let line = html(lang_of(body), took);
        insert(body, line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html_fields() -> Vec<(String, String)> {
        vec![("Content-Type".into(), "text/html; charset=utf-8".into())]
    }

    #[test]
    fn the_time_as_people_read_it() {
        assert_eq!(ms(Duration::from_micros(440)), "0.44");
        assert_eq!(ms(Duration::from_micros(9_994)), "9.99");
        assert_eq!(ms(Duration::from_micros(12_340)), "12.3");
        assert_eq!(ms(Duration::from_micros(148_400)), "148");
        assert_eq!(ms(Duration::ZERO), "0.00");
    }

    #[test]
    fn the_line_in_thai_and_english() {
        let th = html(Lang::Th, Duration::from_micros(440));
        assert_eq!(th, "<link rel=\"stylesheet\" href=\"/__phs/sign.css?v=1\"><p class=\"phs-sign\" align=\"center\"><small>หน้านี้ PHS สร้างใน <b>0.44</b> มิลลิวินาที · <a href=\"https://phai-phs.monrak.net/speed?ms=0.44&amp;lang=th\" target=\"_blank\" rel=\"noopener\">วัดอย่างไร</a></small></p>\n");
        let en = html(Lang::En, Duration::from_micros(1_250));
        assert!(en.contains("This page was made by PHS in <b>1.25</b> ms · <a href=\"https://phai-phs.monrak.net/speed?ms=1.25&amp;lang=en\" target=\"_blank\" rel=\"noopener\">how it is measured</a>"), "{en}");
        // one line, no inline style or script: it lives under style-src 'self'
        for l in [&th, &en] {
            assert_eq!(l.matches('\n').count(), 1);
            assert!(!l.contains("style=") && !l.contains("<script") && !l.contains("<style"));
            assert!(!l.contains(env!("CARGO_PKG_VERSION")), "no version is told");
        }
    }

    #[test]
    fn documents_and_fragments() {
        for d in ["<!DOCTYPE html><title>a</title>", "\u{feff}  <!-- x --> <!doctype HTML>", "<html lang=th>", "<HTML>", "<head><title>x</title>", "<body>", "<?xml version=\"1.0\"?>\n<html>", "<div>before</div><!doctype html><html><body>x</body></html>", "<p>x</p></BODY>"] {
            assert!(is_document(d.as_bytes()), "{d}");
        }
        for f in ["", "<div class=card>x</div>", "<tr><td>1</td></tr>", "hello", "<p>&lt;html&gt; in text</p>", "<htmlx>", "<bodyguard>", "{\"html\":\"<b>\"}", "<!-- never ends"] {
            assert!(!is_document(f.as_bytes()), "{f}");
        }
    }

    #[test]
    fn the_language_of_the_page() {
        assert_eq!(lang_of(b"<!doctype html><html lang=\"en\">"), Lang::En);
        assert_eq!(lang_of(b"<html LANG='en-GB' class=x>"), Lang::En);
        assert_eq!(lang_of(b"<html lang=ja>"), Lang::En);
        assert_eq!(lang_of(b"<html lang=\"th\">"), Lang::Th);
        assert_eq!(lang_of(b"<html lang=\"th-TH\">"), Lang::Th);
        assert_eq!(lang_of(b"<html lang=\"thx\">"), Lang::En);
        assert_eq!(lang_of(b"<html>"), Lang::Th);
        assert_eq!(lang_of(b"<html data-lang=\"en\" xml:lang=\"en\">"), Lang::Th);
        assert_eq!(lang_of(b"<html data-lang=\"en\" lang=\"en\">"), Lang::En);
        assert_eq!(lang_of(b"<htmlx lang=en><html lang=en>"), Lang::En);
        assert_eq!(lang_of(b"<p>no html tag</p>"), Lang::Th);
        assert_eq!(lang_of(b"<html lang=\"\">"), Lang::Th);
    }

    #[test]
    fn before_the_last_body_end_or_at_the_end() {
        let mut b = b"<html><body>a</body>b</BODY ></html>".to_vec();
        insert(&mut b, b"[S]");
        assert_eq!(b, b"<html><body>a</body>b[S]</BODY ></html>");
        let mut b = b"<!doctype html><p>no end".to_vec();
        insert(&mut b, b"[S]");
        assert_eq!(b, b"<!doctype html><p>no end[S]");
        let mut b = b"<!doctype html><p>no body end</p></HTML>\n".to_vec();
        insert(&mut b, b"[S]");
        assert_eq!(b, b"<!doctype html><p>no body end</p>[S]</HTML>\n");
    }

    #[test]
    fn which_answers_take_it() {
        let f = html_fields();
        assert!(answer_takes_it(200, &f) && answer_takes_it(404, &f) && answer_takes_it(500, &f) && answer_takes_it(422, &f));
        for s in [101, 204, 205, 206, 301, 302, 303, 304, 307, 308] {
            assert!(!answer_takes_it(s, &f), "{s}");
        }
        let with = |n: &str, v: &str| {
            let mut f = html_fields();
            f.push((n.into(), v.into()));
            f
        };
        assert!(!answer_takes_it(200, &with("Content-Disposition", "attachment; filename=a.html")));
        assert!(answer_takes_it(200, &with("Content-Disposition", "inline")));
        assert!(!answer_takes_it(200, &with("Content-Encoding", "gzip")));
        assert!(!answer_takes_it(200, &[("Content-Type".into(), "application/json".into())]));
        assert!(!answer_takes_it(200, &[]));
        // the last Content-Type said is the one sent
        assert!(!answer_takes_it(200, &with("content-type", "text/plain")));
    }

    #[test]
    fn a_whole_body() {
        let mut b = b"<!doctype html><html lang=en><body><h1>x</h1></body></html>".to_vec();
        into_body(true, 200, &html_fields(), &mut b, Duration::from_micros(300));
        let s = String::from_utf8(b).unwrap();
        assert!(s.contains("<h1>x</h1><link rel=\"stylesheet\"") && s.ends_with("</small></p>\n</body></html>"), "{s}");
        assert!(s.contains("made by PHS in <b>0.30</b> ms"));
        let mut frag = b"<div>x</div>".to_vec();
        into_body(true, 200, &html_fields(), &mut frag, Duration::ZERO);
        assert_eq!(frag, b"<div>x</div>");
        // a site that switched it off: the page goes as it was written
        let page = b"<!doctype html><html lang=en><body><h1>x</h1></body></html>".to_vec();
        let mut off = page.clone();
        into_body(false, 200, &html_fields(), &mut off, Duration::from_micros(300));
        assert_eq!(off, page);
    }

    #[test]
    fn the_seal() {
        assert!(Seal::CODE.check().is_ok() && Seal::CODE.on);
        assert!(Seal::OFF.check().is_ok() && !Seal::OFF.on);
        assert!(Seal { scheme: SCHEME, documents: 3, signed: 3, on: true }.check().is_ok());
        // pages without it are no reason to refuse: on, the runtime signs them; off, there is none
        assert!(Seal { scheme: SCHEME, documents: 3, signed: 2, on: true }.check().is_ok());
        assert!(Seal { scheme: SCHEME, documents: 3, signed: 0, on: false }.check().is_ok());
        let e = Seal { scheme: 0, documents: 0, signed: 0, on: true }.check().unwrap_err();
        assert!(e.contains("scheme 0") && !e.to_lowercase().contains("licen") && !e.contains("ใบอนุญาต"), "{e}");
    }

    #[test]
    fn a_huge_body_is_looked_at_in_bounds() {
        // 8 MB of rows: what is read to decide is the first 64 KiB, the place found from the end
        let mut b = b"<!doctype html><html lang=en><body>".to_vec();
        b.extend(std::iter::repeat_n(b"<tr><td>row</td></tr>".iter().copied(), 400_000).flatten());
        b.extend_from_slice(b"</body></html>");
        let t = std::time::Instant::now();
        into_body(true, 200, &html_fields(), &mut b, Duration::ZERO);
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        assert!(String::from_utf8_lossy(&b[b.len() - 400..]).contains("phs-sign"));
    }
}
