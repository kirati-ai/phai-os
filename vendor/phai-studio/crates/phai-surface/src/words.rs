//! A form's words in other languages: string tables (`.phs`, docs/phaiform.md "ตารางคำ").
//!
//! A form is written in its first language (Thai); each other language is a file beside it,
//! `topbar.en.phs`, a line per word: `key = words`, UTF-8, `#` a note. A key names a control's
//! property (`ok.Text`), a menu's row (`menu.file.new`) or the form's title (`form.Title`). Studio
//! builds the tables into the form's `_ui.rs` (sorted, so a word is found by halving), so a
//! program carries them and reads no file where it runs. A word a table lacks, or leaves empty,
//! is the first language's: never nothing.
//!
//! A program's own words (a message, an error) use [`tr`] with the project's table
//! (`phai-display.en.phs`), set once by [`set_program_words`].
//!
//! ไทย: คำของฟอร์มในภาษาอื่น: ไฟล์ `.phs` ข้างฟอร์ม บรรทัดละ `กุญแจ = คำ`; คำที่ไม่มีใช้ภาษาแรก (ไทย)

use std::cmp::Ordering;

/// A table as built into a program: `(key, words)` sorted by key.
pub type Table = &'static [(&'static str, &'static str)];

/// The longest a line may be, in bytes: a longer one is a mistake (a file that is not a table).
pub const MAX_LINE: usize = 64 * 1024;
/// The most words one table may have: past it the rest are not read (and `check` says so).
pub const MAX_WORDS: usize = 100_000;

/// What reading a table found wrong, by line (from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub what: String,
}

/// A table read from its text: its words sorted by key (the first of a key kept), and what was wrong.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    pub words: Vec<(String, String)>,
    pub problems: Vec<Problem>,
}

impl Parsed {
    /// The words of `key`, if the table has them (empty ones too: `check` counts those).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.words.binary_search_by(|(k, _)| k.as_str().cmp(key)).ok().map(|i| self.words[i].1.as_str())
    }
}

/// Whether `key` may be a key: letters, digits, `_`, `-` and `.`, not starting or ending with a dot.
pub fn is_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 256 && !key.starts_with('.') && !key.ends_with('.') && key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '#'))
}

/// Reads a table: `key = words` a line; `#` at a line's start a note; blank lines skipped. In the
/// words `\n` is a new line, `\t` a tab, `\\` a backslash, `\s` a space kept at either end. A
/// key given twice keeps its first words. A line with no `=`, a bad key, or one too long is
/// skipped and said in `problems`.
pub fn parse(src: &str) -> Parsed {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    // each word with the line it came from
    let mut words: Vec<(String, String, usize)> = Vec::new();
    let mut problems = Vec::new();
    for (i, raw) in src.split('\n').enumerate() {
        let line = i + 1;
        let l = raw.strip_suffix('\r').unwrap_or(raw);
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if l.len() > MAX_LINE {
            problems.push(Problem { line, what: format!("longer than {MAX_LINE} bytes") });
            continue;
        }
        let Some((k, v)) = t.split_once('=') else {
            problems.push(Problem { line, what: "no '=' (key = words)".into() });
            continue;
        };
        let k = k.trim();
        if !is_key(k) {
            problems.push(Problem { line, what: format!("{k:?} is not a key (letters, digits, _ - . #)") });
            continue;
        }
        if words.len() >= MAX_WORDS {
            problems.push(Problem { line, what: format!("more than {MAX_WORDS} words: the rest are not read") });
            break;
        }
        words.push((k.to_string(), unescape(v.trim()), line));
    }
    // sorted by key, the first of a key kept (a stable sort keeps the file's order among equals)
    words.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<(String, String)> = Vec::with_capacity(words.len());
    for (k, w, line) in words {
        if out.last().is_some_and(|(last, _)| *last == k) {
            problems.push(Problem { line, what: format!("{k} is given again: the first is kept") });
            continue;
        }
        out.push((k, w));
    }
    problems.sort_by_key(|p| p.line);
    Parsed { words: out, problems }
}

/// Words as they are written in a table (the escapes of [`parse`]).
pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let n = s.chars().count();
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => {}
            ' ' if i == 0 || i + 1 == n => o.push_str("\\s"),
            c => o.push(c),
        }
    }
    o
}

fn unescape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('n') => o.push('\n'),
            Some('t') => o.push('\t'),
            Some('s') => o.push(' '),
            Some('\\') => o.push('\\'),
            Some(other) => {
                o.push('\\');
                o.push(other);
            }
            None => o.push('\\'),
        }
    }
    o
}

/// Whether `code` names a language as a table's file does: two or three small letters, then
/// perhaps `-` and two to four letters or digits (`en`, `lo`, `km`, `my`, `zh-Hant`).
pub fn is_language(code: &str) -> bool {
    let (lang, region) = match code.split_once('-') {
        Some((l, r)) => (l, Some(r)),
        None => (code, None),
    };
    (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase()) && region.is_none_or(|r| (2..=4).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The language of table file `name` for form (or project) `stem`: `en` for `topbar.en.phs`.
pub fn language_of<'a>(name: &'a str, stem: &str) -> Option<&'a str> {
    let lang = name.strip_suffix(".phs")?.strip_prefix(stem)?.strip_prefix('.')?;
    is_language(lang).then_some(lang)
}

/// `key` compared with `a` then `b` written after it, with nothing made.
fn cmp_joined(key: &str, a: &str, b: &str) -> Ordering {
    key.bytes().cmp(a.bytes().chain(b.bytes()))
}

/// The words of `a` + `b` (`"ok"`, `".Text"`) in a built-in table, found by halving; none when
/// the table has none or leaves them empty.
pub fn find2(table: &[(&'static str, &'static str)], a: &str, b: &str) -> Option<&'static str> {
    let i = table.binary_search_by(|(k, _)| cmp_joined(k, a, b)).ok()?;
    Some(table[i].1).filter(|w| !w.is_empty())
}

/// The words of `key` in a built-in table (none: the table has none, or empty ones).
pub fn find(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    find2(table, key, "")
}

/// The words of `key` in `table` if there is one and it has them, else `first` (the first
/// language's): what a generated form's menus are written with.
pub fn word(table: Option<Table>, key: &str, first: &'static str) -> &'static str {
    table.and_then(|t| find(t, key)).unwrap_or(first)
}

/// A list's rows (a choice's, a list's) in a table: its words under `key`, a row a line, when the table has as many
/// rows as the form; else the form's own (a row added in the form and not translated yet keeps every row Thai,
/// never half of one language and half of the other).
pub fn items(table: Option<Table>, key: &str, first: &[&'static str]) -> Vec<&'static str> {
    match table.and_then(|t| find(t, key)) {
        Some(w) if w.split('\n').count() == first.len() => w.split('\n').collect(),
        _ => first.to_vec(),
    }
}

// ---- the language the program shows ----

use std::sync::RwLock;

static LANGUAGE: RwLock<String> = RwLock::new(String::new());

/// The language the program shows people (`en`; empty: its forms' own, Thai), as the machine's
/// settings say (`language = en` in Phai Desktop's desktop.conf). Each form shown takes it by its
/// generated `set_language(&mut live, &words::language())`.
pub fn set_language(lang: &str) {
    let lang = if is_language(lang) && lang != "th" { lang } else { "" };
    *LANGUAGE.write().unwrap_or_else(|e| e.into_inner()) = lang.to_string();
}

/// The language the program shows ([`set_language`]); empty for the forms' own (Thai).
pub fn language() -> String {
    LANGUAGE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

// ---- the program's own words ----

static PROGRAM: RwLock<Option<Table>> = RwLock::new(None);

/// The tables made from text, each kept for the program's life (built once a text: a program
/// switching language back and forth makes nothing new).
static MADE: RwLock<Vec<(usize, usize, Table)>> = RwLock::new(Vec::new());

/// A table from a table file's text built into the program (`include_str!("../phai-display.en.phs")`),
/// read once for the program's life.
pub fn table_from(src: &'static str) -> Table {
    let id = (src.as_ptr() as usize, src.len());
    if let Some(t) = MADE.read().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, l, _)| (*p, *l) == id).map(|x| x.2) {
        return t;
    }
    let mut made = MADE.write().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = made.iter().find(|(p, l, _)| (*p, *l) == id).map(|x| x.2) {
        return t;
    }
    let words: Vec<(&'static str, &'static str)> = parse(src).words.into_iter().map(|(k, w)| (&*Box::leak(k.into_boxed_str()), &*Box::leak(w.into_boxed_str()))).collect();
    let t: Table = Box::leak(words.into_boxed_slice());
    made.push((id.0, id.1, t));
    t
}

/// The program's own words in the language it shows now: [`tr`] looks in it. None: the first language.
pub fn set_program_words(table: Option<Table>) {
    *PROGRAM.write().unwrap_or_else(|e| e.into_inner()) = table;
}

/// A program's own words (a message, an error) in the language it shows: `key`'s words in the
/// project's table set by [`set_program_words`], else `first` (Thai).
///
/// ไทย: คำของโปรแกรมเอง ในภาษาที่แสดงอยู่ ไม่มีในตาราง: คำไทยที่ให้มา
/// Example: `say(tr("setup.disk", "เลือกดิสก์"))`
pub fn tr(key: &str, first: &'static str) -> &'static str {
    let t = *PROGRAM.read().unwrap_or_else(|e| e.into_inner());
    t.and_then(|t| find(t, key)).unwrap_or(first)
}

// ---- a program's own words by their first language's text (2026-12-15, เอกสารไผ่'s session) ----
//
// A program writes its messages in its code, in Thai, many with values put in (`format!("พบ {n} รายการ")`). Rather
// than a key written at each of hundreds of places, a program's table (`phai-studio --program-words en <crate>`)
// holds each Thai text by a key made from the text itself, `t.<hash>`, and each format string as a pattern,
// `f.<hash>.th` (the Thai, with its holes) and `f.<hash>` (its words, with the same holes). [`say_in`] gives a
// message in the table's language where the program's words leave for the screen.

/// FNV-1a, 64 bits: the same hash wherever a table is written or read.
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The key of a program's words written `first` (`t.` and 16 hex digits).
pub fn text_key(first: &str) -> String {
    format!("t.{:016x}", fnv(first))
}

/// The key of a program's format string `first` (`f.` and 16 hex digits); its Thai under the key and `.th`.
pub fn pattern_key(first: &str) -> String {
    format!("f.{:016x}", fnv(first))
}

/// Whether `s` has a Thai letter (a message that may need words; others are left as they are at once).
pub fn has_thai(s: &str) -> bool {
    s.chars().any(|c| ('\u{0E01}'..='\u{0E5B}').contains(&c))
}

/// A format string read: its words between the holes, and each hole as written (`{n}`, `{}`, `{:.1}`).
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub parts: Vec<String>,
    pub holes: Vec<String>,
    /// Its words in the other language: words and holes, in its own order.
    pub words: Vec<Piece>,
}

/// A piece of a pattern's words: words, or a hole (as written).
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Words(String),
    Hole(String),
}

/// A format string's pieces: words (`{{` and `}}` as one brace) and holes; None when a hole is not closed.
pub fn pieces(s: &str) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    let mut words = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' if it.peek() == Some(&'{') => {
                it.next();
                words.push('{');
            }
            '}' if it.peek() == Some(&'}') => {
                it.next();
                words.push('}');
            }
            '{' => {
                let mut hole = String::from("{");
                loop {
                    let c = it.next()?;
                    hole.push(c);
                    if c == '}' {
                        break;
                    }
                }
                out.push(Piece::Words(std::mem::take(&mut words)));
                out.push(Piece::Hole(hole));
            }
            _ => words.push(c),
        }
    }
    out.push(Piece::Words(words));
    Some(out)
}

impl Pattern {
    /// A pattern from its Thai and its words; None when the Thai has no hole, three holes side by side, or no Thai
    /// letter between its holes. Two side by side (`{}{words}แล้ว`) are told apart by the first being one of the
    /// table's words ([`Pattern::values_in`]).
    pub fn new(first: &str, words: &str) -> Option<Pattern> {
        let mut parts = vec![String::new()];
        let mut holes = Vec::new();
        for p in pieces(first)? {
            match p {
                Piece::Words(w) => parts.last_mut().unwrap().push_str(&w),
                Piece::Hole(h) => {
                    holes.push(h);
                    parts.push(String::new());
                }
            }
        }
        if holes.is_empty() {
            return None;
        }
        let inner = &parts[1..parts.len() - 1];
        if inner.windows(2).any(|w| w[0].is_empty() && w[1].is_empty()) || !parts.iter().any(|p| has_thai(p)) {
            return None;
        }
        Some(Pattern { parts, holes, words: pieces(words)? })
    }

    /// The values in `s`'s holes, if `s` is this pattern's message (two holes side by side: not told apart).
    pub fn values<'s>(&self, s: &'s str) -> Option<Vec<&'s str>> {
        self.values_in(s, None)
    }

    /// The values in `s`'s holes, two side by side told apart where the first is one of `table`'s words (the
    /// shortest such; none: not this pattern).
    pub fn values_in<'s>(&self, s: &'s str, table: Option<Table>) -> Option<Vec<&'s str>> {
        let first = &self.parts[0];
        let last = self.parts.last().unwrap();
        let body = s.strip_prefix(first.as_str())?;
        let body = body.strip_suffix(last.as_str())?;
        let mut out = Vec::with_capacity(self.holes.len());
        let mut rest = body;
        for part in &self.parts[1..self.parts.len() - 1] {
            if part.is_empty() {
                // two holes side by side: the first ends where a word of the table does
                let t = table?;
                let at = rest.char_indices().skip(1).map(|(i, _)| i).find(|&i| find(t, &text_key(&rest[..i])).is_some())?;
                out.push(&rest[..at]);
                rest = &rest[at..];
                continue;
            }
            let at = rest.find(part.as_str())?;
            out.push(&rest[..at]);
            rest = &rest[at + part.len()..];
        }
        out.push(rest);
        Some(out)
    }

    /// The words with `values` put in their holes: a named hole by its name, the holes with no name in their order.
    pub fn fill(&self, values: &[&str], table: Table) -> String {
        let mut o = String::new();
        let mut unnamed = self.holes.iter().enumerate().filter(|(_, h)| is_unnamed(h)).map(|(i, _)| i);
        for p in &self.words {
            match p {
                Piece::Words(w) => o.push_str(w),
                Piece::Hole(h) => {
                    let i = if is_unnamed(h) { unnamed.next() } else { self.holes.iter().position(|x| x == h) };
                    match i.and_then(|i| values.get(i)) {
                        // a value that is itself one of the program's words (ไม่พบ {what}, what: หัวเรื่อง)
                        Some(v) => o.push_str(find(table, &text_key(v)).filter(|w| !w.is_empty()).unwrap_or(v)),
                        None => o.push_str(h),
                    }
                }
            }
        }
        o
    }

    /// How much of the message is its own words (a longer pattern is the better one).
    fn weight(&self) -> usize {
        self.parts.iter().map(String::len).sum()
    }
}

fn is_unnamed(h: &str) -> bool {
    h == "{}" || h.starts_with("{:")
}

thread_local! {
    /// Each table's patterns, read once (the most-words first).
    static PATTERNS: std::cell::RefCell<Vec<(usize, std::rc::Rc<Vec<Pattern>>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The patterns of `table` (its `f.<hash>.th` and `f.<hash>` pairs), read once.
pub fn patterns(table: Table) -> std::rc::Rc<Vec<Pattern>> {
    let id = table.as_ptr() as usize;
    PATTERNS.with(|m| {
        if let Some(p) = m.borrow().iter().find(|x| x.0 == id) {
            return p.1.clone();
        }
        let mut out: Vec<Pattern> = table
            .iter()
            .filter_map(|(k, th)| {
                let key = k.strip_suffix(".th").filter(|k| k.starts_with("f."))?;
                let words = find(table, key).filter(|w| !w.is_empty())?;
                Pattern::new(th, words)
            })
            .collect();
        out.sort_by_key(|p| std::cmp::Reverse(p.weight()));
        let out = std::rc::Rc::new(out);
        let mut m = m.borrow_mut();
        if m.len() >= 8 {
            m.clear();
        }
        m.push((id, out.clone()));
        out
    })
}

/// A program's message `s` in the language of its table (none: as it is): the words of the whole message, else of
/// the pattern it is (its values put in), else as it is. A message with no Thai is left at once.
pub fn say_in(table: Option<Table>, s: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let Some(t) = table else { return Cow::Borrowed(s) };
    if !has_thai(s) {
        return Cow::Borrowed(s);
    }
    if let Some(w) = find(t, &text_key(s)).filter(|w| !w.is_empty()) {
        return Cow::Borrowed(w);
    }
    for p in patterns(t).iter() {
        if let Some(v) = p.values_in(s, Some(t)) {
            return Cow::Owned(p.fill(&v, t));
        }
    }
    Cow::Borrowed(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_s_words_are_found_by_their_thai_and_its_patterns_take_their_values() {
        // 2026-12-15, เอกสารไผ่'s session: a message in English by its Thai, a pattern with its values in order or by name
        let th = "ไม่พบ {what} ในเอกสาร";
        let (k1, k2, k3) = (text_key("เอกสารใหม่"), pattern_key(th), text_key("หัวเรื่อง"));
        let mut rows: Vec<(String, String)> = vec![
            (k1, "New Document".into()),
            (k3, "Heading".into()),
            (format!("{k2}.th"), th.into()),
            (k2, "{what} not found in the document".into()),
            (format!("{}.th", pattern_key("หน้า {} จาก {}")), "หน้า {} จาก {}".into()),
            (pattern_key("หน้า {} จาก {}"), "Page {} of {}".into()),
            (format!("{}.th", pattern_key("{n} คำ")), "{n} คำ".into()),
            (pattern_key("{n} คำ"), "{n} words".into()),
            (format!("{}.th", pattern_key("{}{words}แล้ว")), "{}{words}แล้ว".into()),
            (pattern_key("{}{words}แล้ว"), "{} {words}: done".into()),
            (text_key("ซ่อน"), "Hidden".into()),
            (format!("{}.th", pattern_key("{}{}")), "{}{}".into()),
            (pattern_key("{}{}"), "x".into()),
        ];
        rows.sort();
        let leaked: Vec<(&'static str, &'static str)> = rows.into_iter().map(|(k, v)| (&*Box::leak(k.into_boxed_str()), &*Box::leak(v.into_boxed_str()))).collect();
        let t: Table = Box::leak(leaked.into_boxed_slice());
        assert_eq!(say_in(Some(t), "เอกสารใหม่"), "New Document");
        assert_eq!(say_in(Some(t), "ไม่พบ คำนี้ ในเอกสาร"), "คำนี้ not found in the document", "a value of the user's: as it is");
        assert_eq!(say_in(Some(t), "ไม่พบ หัวเรื่อง ในเอกสาร"), "Heading not found in the document", "a value that is the program's words: in English");
        assert_eq!(say_in(Some(t), "หน้า 3 จาก 12"), "Page 3 of 12");
        assert_eq!(say_in(Some(t), "1,234 คำ"), "1,234 words");
        assert_eq!(say_in(Some(t), "Page 3 of 12"), "Page 3 of 12", "no Thai: at once");
        assert_eq!(say_in(Some(t), "ซ่อนเส้นตาราง แล้ว"), "Hidden เส้นตาราง : done", "two holes side by side, told apart by the table's word");
        assert_eq!(say_in(Some(t), "ข้อความที่ไม่รู้จัก"), "ข้อความที่ไม่รู้จัก", "not in the table: as it is");
        assert_eq!(say_in(None, "เอกสารใหม่"), "เอกสารใหม่", "no table: Thai");
        assert!(Pattern::new("{}{}", "x").is_none(), "no Thai");
        assert!(Pattern::new("ก{}{}{}ข", "x").is_none(), "three side by side cannot be told apart");
        assert!(Pattern::new("ไม่มีช่อง", "x").is_none());
        assert_eq!(Pattern::new("{{ไม่}} {n}", "{n}").unwrap().parts[0], "{ไม่} ", "braces written twice are one brace");
    }

    #[test]
    fn a_table_is_read() {
        let p = parse("\u{feff}# the top bar in English\r\nok.Text = OK\r\n\nmenu.file.new =  New tab \n bad line\nx y = z\nok.Text = Again\nlong.Text = two\\nlines\\s\nempty.Text =\n");
        assert_eq!(p.get("ok.Text"), Some("OK"), "the first of a key kept");
        assert_eq!(p.get("menu.file.new"), Some("New tab"));
        assert_eq!(p.get("long.Text"), Some("two\nlines "));
        assert_eq!(p.get("empty.Text"), Some(""));
        assert_eq!(p.words.iter().map(|w| w.0.as_str()).collect::<Vec<_>>(), ["empty.Text", "long.Text", "menu.file.new", "ok.Text"], "sorted");
        let lines: Vec<usize> = p.problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, [5, 6, 7], "{:?}", p.problems);
        assert!(p.problems[2].what.contains("given again"));
        assert_eq!(unescape(&escape(" a\\b\nc\t ")), " a\\b\nc\t ");
    }

    #[test]
    fn languages_and_files() {
        for ok in ["en", "lo", "km", "my", "zh-Hant", "pt-BR"] {
            assert!(is_language(ok), "{ok}");
        }
        for bad in ["", "e", "EN", "engl", "en-", "en-x", "en_US", "../x"] {
            assert!(!is_language(bad), "{bad}");
        }
        assert_eq!(language_of("topbar.en.phs", "topbar"), Some("en"));
        assert_eq!(language_of("topbar.phs", "topbar"), None);
        assert_eq!(language_of("topbar2.en.phs", "topbar"), None);
        assert_eq!(language_of("topbar.en.phf", "topbar"), None);
    }

    #[test]
    fn words_are_found_by_halving() {
        static T: [(&str, &str); 4] = [("a.Text", "A"), ("menu.f.new", "New"), ("ok.Text", "OK"), ("skip.Text", "")];
        assert_eq!(find2(&T, "ok", ".Text"), Some("OK"));
        assert_eq!(find2(&T, "o", "k.Text"), Some("OK"), "joined anywhere");
        assert_eq!(find2(&T, "ok", ".Tex"), None);
        assert_eq!(find2(&T, "skip", ".Text"), None, "empty is the first language's");
        assert_eq!(word(Some(&T), "menu.f.new", "ใหม่"), "New");
        assert_eq!(word(None, "menu.f.new", "ใหม่"), "ใหม่");
        assert_eq!(word(Some(&T), "menu.f.open", "เปิด"), "เปิด");
        // thousands of words: each found in a few steps
        let many: Vec<(String, String)> = (0..20_000).map(|i| (format!("c{i:05}.Text"), format!("w{i}"))).collect();
        let t: Vec<(&'static str, &'static str)> = many.into_iter().map(|(k, w)| (&*Box::leak(k.into_boxed_str()), &*Box::leak(w.into_boxed_str()))).collect();
        assert_eq!(find2(&t, "c19999", ".Text"), Some("w19999"));
    }

    #[test]
    fn the_program_s_language() {
        set_language("en");
        assert_eq!(language(), "en");
        for own in ["th", "", "../x", "EN"] {
            set_language(own);
            assert_eq!(language(), "", "{own}: the forms' own words");
        }
    }

    #[test]
    fn a_program_s_own_words() {
        static SRC: &str = "setup.disk = Choose a disk\n";
        let t = table_from(SRC);
        assert!(std::ptr::eq(t, table_from(SRC)), "read once");
        set_program_words(Some(t));
        assert_eq!(tr("setup.disk", "เลือกดิสก์"), "Choose a disk");
        assert_eq!(tr("setup.none", "ไม่มี"), "ไม่มี");
        set_program_words(None);
        assert_eq!(tr("setup.disk", "เลือกดิสก์"), "เลือกดิสก์");
    }
}
