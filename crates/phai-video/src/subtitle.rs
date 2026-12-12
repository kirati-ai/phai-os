//! Subtitles (ภ2): files beside a film and Matroska's subtitle tracks, read to timed lines of
//! text, Thai first.
//!
//! - **SubRip (.srt)**: `HH:MM:SS,mmm --> HH:MM:SS,mmm` (a dot for the comma, no hours, spaces
//!   anywhere, fewer or more digits after the comma read as a fraction of a second, SubRip's
//!   `X1:... Y2:...` position after the end ignored), numbers optional, cues separated by blank
//!   lines in LF, CRLF or CR (a missing blank line before the next number and timing is found),
//!   `<i> <b> <u> <s> <font ...>` and ASS-style `{\an8}` codes taken out, italic and bold kept
//!   per line.
//! - **WebVTT (.vtt)**: the `WEBVTT` header and its block, NOTE, STYLE and REGION blocks
//!   skipped, cue identifiers and settings ignored, `<v Name>`, `<c.class>`, `<lang>`,
//!   `<ruby>`/`<rt>` and timestamp tags taken out, the five entities and `&nbsp;` read.
//! - **ASS/SSA (.ass, .ssa)**: `[Events]`'s `Format:` line says which columns are Start, End and
//!   Text (Text is the last, and may hold commas); `Dialogue:` lines read, `Comment:` lines
//!   skipped; override blocks `{...}` taken out (`\i1`/`\b1` kept as the line's marks), `\N` and
//!   `\n` start a new line, `\h` is a no-break space, and text drawn in drawing mode (`\p1` on)
//!   is dropped.
//! - **Matroska's subtitle blocks** (`packet_cue`): S_TEXT/UTF8 (and S_TEXT/ASCII), S_TEXT/ASS and
//!   S_TEXT/SSA (`ReadOrder,Layer,Style,Name,MarginL,MarginR,MarginV,Effect,Text`), S_TEXT/WEBVTT;
//!   the times are the block's.
//! - **Encodings** (`decode_text`): UTF-8 with or without its BOM; UTF-16 LE/BE and UTF-32 LE/BE
//!   by their BOMs (UTF-16 also without one, by its zero bytes); bytes that are not UTF-8 are
//!   TIS-620 / Windows-874 when they look Thai (bytes above 0xA0 mostly next to each other, as a
//!   Thai word is: 0xA1-0xFB to U+0E01-U+0E5B, and 874's 0x80-0x9F: the euro, the ellipsis,
//!   quotes, the bullet and dashes), otherwise Windows-1252 (Latin-1 with 1252's quotes and
//!   dashes in 0x80-0x9F).
//! - **Holding them** (`Subtitles`): cues sorted by start; `at(ns)` gives every cue showing then
//!   (overlapping cues all) through a tree of the largest end over the sorted cues, so a lookup
//!   is O(log n + k) however long some cues are. Cues with no end (a Matroska block without a
//!   duration) end at the next cue's start, 5 seconds at most.
//! - **Beside a film** (`find_beside`): `Film.srt`, `Film.th.srt`, `Film.tha.srt`,
//!   `Film.thai.srt`, `Film.en.srt`... (and .ass/.ssa/.vtt, any case), also in a `Subs` or
//!   `Subtitles` folder beside it (and its `Subs/Film/` folder), Thai ones first.
//!
//! Broken input never panics: a timing that cannot be read skips its cue; a cue's text is cut at
//! 4096 characters and 64 lines; control characters are dropped.

use std::path::{Path, PathBuf};

/// The most characters a cue keeps.
pub const MAX_CHARS: usize = 4096;
/// The most lines a cue keeps.
pub const MAX_LINES: usize = 64;
/// How long a cue with no end is shown at most.
pub const OPEN_CUE_NS: u64 = 5_000_000_000;

/// How a line of a cue was marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mark {
    pub italic: bool,
    pub bold: bool,
}

/// One subtitle: shown from `start_ns` until before `end_ns`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cue {
    pub start_ns: u64,
    pub end_ns: u64,
    pub lines: Vec<String>,
    /// One for each line.
    pub marks: Vec<Mark>,
}

impl Cue {
    /// The lines as one text, a newline between them.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

// ---------------------------------------------------------------- encodings

/// A subtitle file's bytes as text, whatever it was written in (see the module's notes).
pub fn decode_text(bytes: &[u8]) -> String {
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => return String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, 0, 0, rest @ ..] => return utf32(rest, u32::from_le_bytes),
        [0, 0, 0xFE, 0xFF, rest @ ..] => return utf32(rest, u32::from_be_bytes),
        [0xFF, 0xFE, rest @ ..] => return utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => return utf16(rest, u16::from_be_bytes),
        _ => {}
    }
    // UTF-16 without a BOM: in the first 256 bytes, nine in ten of every other byte zero and
    // none of the others (Latin and Thai text; a CJK file without a BOM is not found so)
    let head = &bytes[..bytes.len().min(256) & !1];
    if head.len() >= 8 {
        let zeros = |odd: usize| head.iter().skip(odd).step_by(2).filter(|&&b| b == 0).count();
        let half = head.len() / 2;
        if zeros(1) * 10 >= half * 9 && zeros(0) == 0 {
            return utf16(bytes, u16::from_le_bytes);
        }
        if zeros(0) * 10 >= half * 9 && zeros(1) == 0 {
            return utf16(bytes, u16::from_be_bytes);
        }
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_owned();
    }
    if looks_thai(bytes) {
        bytes.iter().map(|&b| windows_874(b)).collect()
    } else {
        bytes.iter().map(|&b| windows_1252(b)).collect()
    }
}

fn utf16(b: &[u8], f: fn([u8; 2]) -> u16) -> String {
    char::decode_utf16(b.as_chunks::<2>().0.iter().map(|&c| f(c))).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

fn utf32(b: &[u8], f: fn([u8; 4]) -> u32) -> String {
    b.as_chunks::<4>().0.iter().map(|&c| char::from_u32(f(c)).unwrap_or('\u{FFFD}')).collect()
}

/// Thai in TIS-620 is runs of bytes above 0xA0 (a Thai word has no spaces or ASCII in it);
/// Latin-1's accented letters stand alone between ASCII ones.
fn looks_thai(b: &[u8]) -> bool {
    let high = |x: u8| (0xA1..=0xFB).contains(&x);
    let n = b.iter().filter(|&&x| high(x)).count();
    let pairs = b.windows(2).filter(|w| high(w[0]) && high(w[1])).count();
    n > 0 && pairs * 2 >= n
}

/// Windows-874 (TIS-620 with Windows' 0x80-0x9F and 0xA0).
fn windows_874(b: u8) -> char {
    match b {
        0..=0x7F => b as char,
        0x80 => '\u{20AC}',
        0x85 => '\u{2026}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0xA0 => '\u{A0}',
        0xA1..=0xDA | 0xDF..=0xFB => char::from_u32(0x0E00 + (b as u32 - 0xA0)).unwrap_or('\u{FFFD}'),
        _ => '\u{FFFD}',
    }
}

/// Windows-1252: Latin-1 with quotes, dashes and the like in 0x80-0x9F.
fn windows_1252(b: u8) -> char {
    const C1: [u16; 32] = [
        0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0xFFFD, 0x017D, 0xFFFD, 0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122,
        0x0161, 0x203A, 0x0153, 0xFFFD, 0x017E, 0x0178,
    ];
    match b {
        0x80..=0x9F => char::from_u32(C1[b as usize - 0x80] as u32).unwrap_or('\u{FFFD}'),
        _ => b as char,
    }
}

// ---------------------------------------------------------------- times

/// `[H:]MM:SS[,.]fff` (hours of any length; the fraction of any length) to nanoseconds.
pub fn parse_time(s: &str) -> Option<u64> {
    let s = s.trim();
    let (whole, frac) = match s.rfind([',', '.']) {
        Some(i) => (&s[..i], &s[i + 1..]),
        None => (s, ""),
    };
    let parts: Vec<&str> = whole.split(':').map(str::trim).collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let num = |p: &str| -> Option<u64> {
        if p.is_empty() || p.len() > 12 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    let mut secs = 0u64;
    for p in &parts {
        secs = secs.checked_mul(60)?.checked_add(num(p)?)?;
    }
    let frac = frac.trim();
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut ns = 0u64;
    let mut scale = 100_000_000u64;
    for b in frac.bytes().take(9) {
        ns += (b - b'0') as u64 * scale;
        scale /= 10;
    }
    secs.checked_mul(1_000_000_000)?.checked_add(ns)
}

/// A SubRip or WebVTT timing line: (start, end).
fn timing(line: &str) -> Option<(u64, u64)> {
    let (a, b) = line.split_once("-->")?;
    let a = parse_time(a)?;
    let b = parse_time(b.split_whitespace().next()?)?;
    Some((a, b))
}

// ---------------------------------------------------------------- text of a cue

/// Builds a cue's lines with their marks, within the caps.
#[derive(Default)]
struct Lines {
    lines: Vec<String>,
    marks: Vec<Mark>,
    cur: String,
    mark: Mark,
    /// The marks now.
    now: Mark,
    chars: usize,
    full: bool,
}

impl Lines {
    fn push(&mut self, c: char) {
        if self.full || (c.is_control() && c != '\t') {
            return;
        }
        if self.chars >= MAX_CHARS {
            self.full = true;
            return;
        }
        if self.cur.is_empty() {
            self.mark = self.now;
        }
        self.cur.push(if c == '\t' { ' ' } else { c });
        self.chars += 1;
    }
    fn newline(&mut self) {
        if self.full {
            return;
        }
        if self.lines.len() + 1 >= MAX_LINES {
            self.full = true;
            return;
        }
        let line = std::mem::take(&mut self.cur);
        self.lines.push(line.trim_end().to_owned());
        self.marks.push(if line.is_empty() { self.now } else { self.mark });
    }
    /// The lines, without empty ones at either end; None if nothing is left.
    fn finish(mut self) -> Option<(Vec<String>, Vec<Mark>)> {
        let line = std::mem::take(&mut self.cur);
        self.lines.push(line.trim_end().to_owned());
        self.marks.push(if line.is_empty() { self.now } else { self.mark });
        let first = self.lines.iter().position(|l| !l.trim().is_empty())?;
        let last = self.lines.iter().rposition(|l| !l.trim().is_empty())?;
        let lines = self.lines.drain(first..=last).collect();
        let marks = self.marks.drain(first..=last).collect();
        Some((lines, marks))
    }
}

/// Where `close` is within the first `limit` bytes of `s` (a tag or block longer than that is
/// text): so a line of a million `<` is read once, not a million times.
fn find_near(s: &str, close: u8, limit: usize) -> Option<usize> {
    s.as_bytes().iter().take(limit).position(|&b| b == close)
}

/// HTML-like tags SubRip and WebVTT use; anything else in `<...>` is text.
fn known_tag(name: &str) -> bool {
    let n = name.trim_start_matches('/');
    let n = n.split(['.', ' ', '\t']).next().unwrap_or("").to_ascii_lowercase();
    !name.contains('<')
        && (matches!(n.as_str(), "i" | "b" | "u" | "s" | "font" | "c" | "v" | "lang" | "ruby" | "rt" | "span" | "em" | "strong")
            // WebVTT's timestamp tags, <00:00:05.500>
            || (n.contains(':') && n.bytes().all(|b| b.is_ascii_digit() || b == b':' || b == b'.')))
}

/// SubRip's or WebVTT's text lines to a cue's lines.
fn markup_lines<'a>(text: impl IntoIterator<Item = &'a str>, entities: bool) -> Option<(Vec<String>, Vec<Mark>)> {
    let mut out = Lines::default();
    for (i, line) in text.into_iter().enumerate() {
        if i > 0 {
            out.newline();
        }
        let mut rest = line;
        while let Some(c) = rest.chars().next() {
            if out.full {
                break;
            }
            if c == '<' {
                if let Some(end) = find_near(rest, b'>', 512) {
                    let tag = &rest[1..end];
                    if known_tag(tag) {
                        let closing = tag.starts_with('/');
                        let name = tag.trim_start_matches('/').split([' ', '.', '\t']).next().unwrap_or("").to_ascii_lowercase();
                        match name.as_str() {
                            "i" | "em" => out.now.italic = !closing,
                            "b" | "strong" => out.now.bold = !closing,
                            _ => {}
                        }
                        rest = &rest[end + 1..];
                        continue;
                    }
                }
            } else if c == '{' && rest.starts_with("{\\") {
                if let Some(end) = find_near(rest, b'}', 8192) {
                    override_block(&rest[1..end], &mut out.now, &mut 0);
                    rest = &rest[end + 1..];
                    continue;
                }
            } else if c == '&' && entities {
                if let Some((ch, len)) = entity(rest) {
                    out.push(ch);
                    rest = &rest[len..];
                    continue;
                }
            }
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out.finish()
}

fn entity(s: &str) -> Option<(char, usize)> {
    for (name, c) in [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"'), ("&apos;", '\''), ("&nbsp;", '\u{A0}'), ("&lrm;", '\u{200E}'), ("&rlm;", '\u{200F}')] {
        if s.starts_with(name) {
            return Some((c, name.len()));
        }
    }
    let rest = s.strip_prefix("&#")?;
    let end = find_near(rest, b';', 10)?;
    let num = &rest[..end];
    let v = if let Some(h) = num.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok()? } else { num.parse().ok()? };
    Some((char::from_u32(v)?, end + 3))
}

/// The codes of an ASS override block (without its braces): italic, bold, and drawing mode.
fn override_block(block: &str, mark: &mut Mark, drawing: &mut u32) {
    for code in block.split('\\').map(str::trim) {
        let num = |p: &str| code.strip_prefix(p).and_then(|v| v.trim().parse::<u32>().ok());
        if let Some(v) = num("i") {
            mark.italic = v != 0;
        } else if let Some(v) = num("b") {
            // \b1, \b0, or a weight: bold from 700... and 1
            mark.bold = v == 1 || v >= 600;
        } else if let Some(v) = num("p") {
            *drawing = v;
        }
    }
}

/// ASS dialogue text to a cue's lines.
fn ass_lines(text: &str) -> Option<(Vec<String>, Vec<Mark>)> {
    let mut out = Lines::default();
    let mut drawing = 0u32;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if out.full {
            break;
        }
        match c {
            '{' => {
                if let Some(end) = find_near(rest, b'}', 8192) {
                    override_block(&rest[1..end], &mut out.now, &mut drawing);
                    rest = &rest[end + 1..];
                    continue;
                }
                // an unclosed brace is text
            }
            '\\' => match rest.as_bytes().get(1) {
                Some(b'N') | Some(b'n') => {
                    if drawing == 0 {
                        out.newline();
                    }
                    rest = &rest[2..];
                    continue;
                }
                Some(b'h') => {
                    if drawing == 0 {
                        out.push('\u{A0}');
                    }
                    rest = &rest[2..];
                    continue;
                }
                _ => {}
            },
            _ => {}
        }
        if drawing == 0 {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out.finish()
}

// ---------------------------------------------------------------- files

/// What kind of subtitle file some text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    SubRip,
    WebVtt,
    Ass,
}

/// Which kind of file `text` is, by what it says.
pub fn detect(text: &str) -> Format {
    let head = text.trim_start_matches(['\u{FEFF}', ' ', '\t', '\r', '\n']);
    if head.starts_with("WEBVTT") {
        return Format::WebVtt;
    }
    for line in text.lines().take(4000) {
        let l = line.trim().to_ascii_lowercase();
        if l == "[script info]" || l == "[events]" || l.starts_with("dialogue:") || l.starts_with("[v4") {
            return Format::Ass;
        }
        if timing(&l).is_some() {
            return Format::SubRip;
        }
    }
    Format::SubRip
}

/// A subtitle file (SubRip, WebVTT or ASS/SSA, any encoding read here) to its cues, sorted by
/// start (cues starting together keep the file's order).
pub fn parse_file(bytes: &[u8]) -> Vec<Cue> {
    parse_text(&decode_text(bytes))
}

/// Subtitle text to its cues, sorted by start.
pub fn parse_text(text: &str) -> Vec<Cue> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let text: std::borrow::Cow<str> = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n").into() } else { text.into() };
    let mut cues = match detect(&text) {
        Format::SubRip => parse_srt(&text, false),
        Format::WebVtt => parse_srt(&text, true),
        Format::Ass => parse_ass(&text),
    };
    cues.sort_by_key(|c| c.start_ns);
    cues
}

/// SubRip and WebVTT, line by line: a timing line starts a cue, its text runs to a blank line
/// (or to the next timing line, when the blank line is missing).
fn parse_srt(text: &str, vtt: bool) -> Vec<Cue> {
    let lines: Vec<&str> = text.split('\n').collect();
    let blank = |i: usize| lines[i].trim().is_empty();
    let mut cues = Vec::new();
    let mut i = 0;
    if vtt {
        // the header block
        while i < lines.len() && !blank(i) {
            i += 1;
        }
    }
    while i < lines.len() {
        let l = lines[i].trim();
        if l.is_empty() {
            i += 1;
            continue;
        }
        let word = l.split_whitespace().next().unwrap_or("");
        if vtt && matches!(word, "NOTE" | "STYLE" | "REGION") && !l.contains("-->") {
            while i < lines.len() && !blank(i) {
                i += 1;
            }
            continue;
        }
        let Some((start, end)) = timing(l) else {
            // a cue number, a WebVTT cue identifier, or something broken
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < lines.len() && !blank(j) && timing(lines[j]).is_none() {
            j += 1;
        }
        let mut text = &lines[i + 1..j];
        // no blank line before the next cue: its number came in with this text
        if j < lines.len() && !blank(j) {
            if let Some((last, before)) = text.split_last() {
                if !last.trim().is_empty() && last.trim().bytes().all(|b| b.is_ascii_digit()) {
                    text = before;
                }
            }
        }
        if end > start {
            if let Some((lines, marks)) = markup_lines(text.iter().copied(), vtt) {
                cues.push(Cue { start_ns: start, end_ns: end, lines, marks });
            }
        }
        i = j;
    }
    cues
}

/// ASS and SSA: the `[Events]` section's `Format:` and `Dialogue:` lines.
fn parse_ass(text: &str) -> Vec<Cue> {
    // SSA's and ASS's default order, if no Format line comes first
    let mut format: Vec<String> = ["layer", "start", "end", "style", "name", "marginl", "marginr", "marginv", "effect", "text"].map(String::from).to_vec();
    let mut in_events = true;
    let mut cues = Vec::new();
    for line in text.split('\n') {
        let l = line.trim_start();
        if l.starts_with('[') {
            in_events = l.trim_end().eq_ignore_ascii_case("[events]");
            continue;
        }
        if !in_events {
            continue;
        }
        let Some((key, value)) = l.split_once(':') else { continue };
        let key = key.trim().to_ascii_lowercase();
        if key == "format" {
            let f: Vec<String> = value.split(',').map(|s| s.trim().to_ascii_lowercase()).collect();
            if f.iter().any(|s| s == "text") && f.iter().any(|s| s == "start") && f.iter().any(|s| s == "end") {
                format = f;
            }
            continue;
        }
        if key != "dialogue" {
            // Comment:, Picture:, Sound:, Movie:, Command: are not shown
            continue;
        }
        let fields: Vec<&str> = value.splitn(format.len(), ',').collect();
        let col = |name: &str| format.iter().position(|f| f == name).and_then(|i| fields.get(i).copied());
        let (Some(s), Some(e), Some(t)) = (col("start"), col("end"), col("text")) else { continue };
        // the text is the last column and keeps its commas
        let (Some(start), Some(end)) = (parse_time(s), parse_time(e)) else { continue };
        if end <= start {
            continue;
        }
        if let Some((lines, marks)) = ass_lines(t) {
            cues.push(Cue { start_ns: start, end_ns: end, lines, marks });
        }
    }
    cues
}

/// One block of a Matroska subtitle track (`codec` its CodecID) to a cue at the block's time.
/// A block with no duration gives `end_ns == start_ns`; `Subtitles` ends it at the next cue.
pub fn packet_cue(codec: &str, data: &[u8], pts_ns: u64, duration_ns: u64) -> Option<Cue> {
    let text = String::from_utf8_lossy(data);
    let text = text.trim_end_matches('\0');
    let split = |t: &str| -> Vec<String> { t.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(String::from).collect() };
    let (lines, marks) = match codec {
        "S_TEXT/UTF8" | "S_TEXT/ASCII" => {
            let l = split(text);
            markup_lines(l.iter().map(String::as_str), false)?
        }
        "S_TEXT/WEBVTT" => {
            let l = split(text);
            markup_lines(l.iter().map(String::as_str), true)?
        }
        // ReadOrder, Layer (SSA: Marked), Style, Name, MarginL, MarginR, MarginV, Effect, Text
        "S_TEXT/ASS" | "S_TEXT/SSA" => ass_lines(text.splitn(9, ',').nth(8)?)?,
        _ => return None,
    };
    Some(Cue { start_ns: pts_ns, end_ns: pts_ns.saturating_add(duration_ns), lines, marks })
}

// ---------------------------------------------------------------- holding them

/// A film's subtitles, ready to be asked what shows when.
#[derive(Debug, Clone, Default)]
pub struct Subtitles {
    /// Sorted by start (cues starting together in the order they came).
    cues: Vec<Cue>,
    /// Whether each cue came with no end (its end is then the next cue's start, 5 s at most).
    open: Vec<bool>,
    /// A segment tree over `cues` of the largest end: leaf i at `size + i` is `cues[i].end_ns`.
    tree: Vec<u64>,
    size: usize,
}

impl Subtitles {
    /// Holds `cues` (in any order); a cue with no end (end <= start) ends at the next cue's
    /// start, `OPEN_CUE_NS` at most.
    pub fn new(cues: Vec<Cue>) -> Subtitles {
        let mut pairs: Vec<(bool, Cue)> = cues.into_iter().map(|c| (c.end_ns <= c.start_ns, c)).collect();
        pairs.sort_by_key(|(_, c)| c.start_ns);
        let (open, cues) = pairs.into_iter().unzip();
        let mut s = Subtitles { cues, open, tree: Vec::new(), size: 0 };
        s.rebuild();
        s
    }

    /// A subtitle file's bytes.
    pub fn from_file(bytes: &[u8]) -> Subtitles {
        Subtitles::new(parse_file(bytes))
    }

    /// Every cue, sorted by start.
    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }

    pub fn len(&self) -> usize {
        self.cues.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cues.is_empty()
    }

    /// Ends the open cues and builds the tree again: O(n log n).
    fn rebuild(&mut self) {
        for i in 0..self.cues.len() {
            if self.open[i] {
                let s = self.cues[i].start_ns;
                let next = self.cues.partition_point(|c| c.start_ns <= s);
                let next = self.cues.get(next).map_or(u64::MAX, |c| c.start_ns);
                self.cues[i].end_ns = next.min(s.saturating_add(OPEN_CUE_NS));
            }
        }
        self.size = self.cues.len().next_power_of_two();
        self.tree = vec![0; 2 * self.size];
        for (i, c) in self.cues.iter().enumerate() {
            self.tree[self.size + i] = c.end_ns;
        }
        for i in (1..self.size).rev() {
            self.tree[i] = self.tree[2 * i].max(self.tree[2 * i + 1]);
        }
    }

    /// Sets cue `i`'s end in the tree: O(log n).
    fn set_end(&mut self, i: usize, end: u64) {
        self.cues[i].end_ns = end;
        let mut k = self.size + i;
        self.tree[k] = end;
        while k > 1 {
            k /= 2;
            self.tree[k] = self.tree[2 * k].max(self.tree[2 * k + 1]);
        }
    }

    /// Adds a cue, as a Matroska track's blocks come while the film plays. A cue the same as one
    /// held (a block read again after seeking back) is not added twice. In order of start (as
    /// blocks come) it is O(log n), amortized; a cue earlier than the last one costs O(n log n).
    pub fn push(&mut self, mut cue: Cue) {
        let lo = self.cues.partition_point(|c| c.start_ns < cue.start_ns);
        let hi = self.cues.partition_point(|c| c.start_ns <= cue.start_ns);
        let open = cue.end_ns <= cue.start_ns;
        if (lo..hi).any(|i| self.cues[i].lines == cue.lines && (self.cues[i].end_ns == cue.end_ns || (open && self.open[i]))) {
            return;
        }
        if hi < self.cues.len() {
            self.cues.insert(hi, cue);
            self.open.insert(hi, open);
            return self.rebuild();
        }
        // in order: the open cues of the last start end at this one
        if lo == hi {
            for i in (0..lo).rev() {
                if self.cues[i].start_ns != self.cues[lo - 1].start_ns {
                    break;
                }
                if self.open[i] {
                    let end = cue.start_ns.min(self.cues[i].start_ns.saturating_add(OPEN_CUE_NS));
                    self.set_end(i, end);
                }
            }
        }
        if open {
            cue.end_ns = cue.start_ns.saturating_add(OPEN_CUE_NS);
        }
        let end = cue.end_ns;
        self.cues.push(cue);
        self.open.push(open);
        let i = self.cues.len() - 1;
        if i >= self.size {
            self.rebuild();
        } else {
            self.set_end(i, end);
        }
    }

    /// The cues showing at `ns` (start <= ns < end), in order of start: O(log n + k log n).
    pub fn at(&self, ns: u64) -> Vec<&Cue> {
        let mut out = Vec::new();
        // cues starting at or before ns are 0..n
        let n = self.cues.partition_point(|c| c.start_ns <= ns);
        if n > 0 {
            self.collect(1, 0, self.size, n, ns, &mut out);
        }
        out
    }

    /// Visits the subtrees of node `node` (over cues lo..hi) within 0..n that end after `ns`.
    fn collect<'a>(&'a self, node: usize, lo: usize, hi: usize, n: usize, ns: u64, out: &mut Vec<&'a Cue>) {
        if lo >= n || self.tree[node] <= ns {
            return;
        }
        if hi - lo == 1 {
            out.push(&self.cues[lo]);
            return;
        }
        let mid = (lo + hi) / 2;
        self.collect(2 * node, lo, mid, n, ns, out);
        self.collect(2 * node + 1, mid, hi, n, ns, out);
    }

    /// The first time after `ns` that what shows changes (a cue starts or ends), if any.
    pub fn next_change(&self, ns: u64) -> Option<u64> {
        let n = self.cues.partition_point(|c| c.start_ns <= ns);
        let next_start = self.cues.get(n).map(|c| c.start_ns);
        let next_end = self.at(ns).iter().map(|c| c.end_ns).min();
        match (next_start, next_end) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}

// ---------------------------------------------------------------- files beside a film

const EXTS: [&str; 4] = ["srt", "ass", "ssa", "vtt"];

/// The language a subtitle file's name says, from the words between the film's name and the
/// extension (`Film.th.srt`, `Film.Thai.srt`, `2_Thai.srt`): "th", "en", or None.
pub fn language_of(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    let words = lower.split(|c: char| !c.is_alphanumeric());
    let mut found = None;
    for w in words {
        match w {
            "th" | "tha" | "thai" | "ไทย" | "thaisub" => return Some("th"),
            "en" | "eng" | "english" => found = Some("en"),
            _ => {}
        }
    }
    found
}

/// Subtitle files for the film at `video`: beside it with the same name (`Film.srt`,
/// `Film.th.srt`, `Film.Thai.ass`...; any case), in a `Subs`, `Sub` or `Subtitles` folder beside
/// it (by the same name, or every subtitle in `Subs/Film/`). Thai ones first, then those that say
/// no language, then English, then the rest; SubRip before ASS, SSA and WebVTT; then by name.
pub fn find_beside(video: &Path) -> Vec<PathBuf> {
    let Some(stem) = video.file_stem().map(|s| s.to_string_lossy().to_lowercase()) else { return Vec::new() };
    let dir = match video.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut found: Vec<(u8, usize, String, PathBuf)> = Vec::new();
    let look = |dir: &Path, any: bool, found: &mut Vec<(u8, usize, String, PathBuf)>| {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten().take(100_000) {
            let name = e.file_name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            let Some((base, ext)) = lower.rsplit_once('.') else { continue };
            let Some(ext_rank) = EXTS.iter().position(|x| *x == ext) else { continue };
            // the words between the film's name and the extension
            // after a dot anything (Film.th, Film.forced); after a space, _ or - only a language,
            // so "Film 2.srt" is not taken for "Film.mkv"
            let tag = if base == stem {
                Some("")
            } else {
                base.strip_prefix(stem.as_str()).and_then(|t| t.strip_prefix('.').or_else(|| t.strip_prefix(['_', '-', ' ']).filter(|t| language_of(t).is_some())))
            };
            let tag = match (tag, any) {
                (Some(t), _) => t.to_owned(),
                (None, true) => base.to_owned(),
                (None, false) => continue,
            };
            if !e.file_type().map(|t| t.is_file() || t.is_symlink()).unwrap_or(false) {
                continue;
            }
            let rank = match language_of(&tag) {
                Some("th") => 0,
                _ if tag.is_empty() => 1,
                Some("en") => 2,
                _ => 3,
            };
            found.push((rank, ext_rank, lower, e.path()));
        }
    };
    look(&dir, false, &mut found);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten().take(100_000) {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if matches!(name.as_str(), "subs" | "sub" | "subtitles") && e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let sub = e.path();
                look(&sub, false, &mut found);
                // Subs/Film/ holds only this film's subtitles, under any names
                if let Ok(inner) = std::fs::read_dir(&sub) {
                    for f in inner.flatten() {
                        if f.file_name().to_string_lossy().to_lowercase() == stem && f.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                            look(&f.path(), true, &mut found);
                        }
                    }
                }
            }
        }
    }
    found.sort();
    found.dedup_by(|a, b| a.3 == b.3);
    found.into_iter().map(|f| f.3).collect()
}

#[cfg(test)]
mod tests;
