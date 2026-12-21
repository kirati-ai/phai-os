//! PHP's mbstring regular expressions (`mb_ereg` and the rest, PHP manual "Multibyte String
//! Functions"), on phs's own engine (re.rs, as preg uses). mbstring's library speaks Ruby's
//! syntax; what a web page writes in it (classes, groups, `(?<name>)`, `\d \w \s`, `{n,m}`,
//! lookaround) means the same in the PCRE syntax re.rs reads, so the pattern is passed through.
//! Where the two differ, the pattern means PCRE's: Ruby's `\h` (a hex digit) and `\H`, its
//! `(?m)` (the dot takes a newline) and `\A \z \Z` around lines. The text is UTF-8 (phs's only
//! multibyte text); `mb_regex_encoding` takes UTF-8 and says false to any other.
//!
//! Options as mbstring's: the default "pr" (`.` takes a newline; `^ $` the ends of the text), `i`
//! case, `x` spaces and comments, `m` the dot takes a newline, `s` and `p` the ends, `l n` taken
//! and not needed.

use std::cell::RefCell;

use super::preg::{self, OFFSET_CAPTURE, UNMATCHED_AS_NULL};
use super::rt::{self, R};
use super::{Array, Key, Value};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

fn given(a: &[Value], i: usize) -> bool {
    a.get(i).is_some_and(|v| !v.is_null())
}

thread_local! {
    /// The options a call without its own takes (`mb_regex_set_options`).
    static OPTIONS: RefCell<String> = RefCell::new("pr".to_string());
    /// `mb_ereg_search_init`'s text, pattern and where the next search starts.
    static SEARCH: RefCell<Search> = RefCell::new(Search::default());
}

#[derive(Default)]
struct Search {
    text: Option<Value>,
    pattern: Option<String>,
    options: Option<String>,
    pos: usize,
    regs: Option<Value>,
}

/// A new request: the last one's search and options are gone.
pub fn reset() {
    OPTIONS.with(|o| *o.borrow_mut() = "pr".to_string());
    SEARCH.with(|s| *s.borrow_mut() = Search::default());
}

/// mbstring's pattern and options as the PCRE pattern preg reads. `\x01` delimits it: a page's
/// pattern never holds that byte, and if it does, re.rs says the pattern is wrong (never a
/// different match).
fn pcre(pattern: &str, options: Option<&str>, case: bool) -> String {
    let own = options.map(str::to_string).unwrap_or_else(|| OPTIONS.with(|o| o.borrow().clone()));
    let mut flags = String::from("su");
    if case || own.contains('i') {
        flags.push('i');
    }
    if own.contains('x') {
        flags.push('x');
    }
    format!("\x01{pattern}\x01{flags}")
}

fn empty(f: &str) -> rt::Throw {
    rt::error("ValueError", &format!("{f}(): Argument #1 ($pattern) must not be empty"))
}

/// One match from `from` with each group's [text, offset] (null when it took no part), or None.
fn find(_f: &str, rx: &str, text: &Value, from: usize) -> Result<Option<Array>, rt::Throw> {
    let mut args = vec![Value::from(rx), text.clone(), Value::default(), Value::Int(OFFSET_CAPTURE | UNMATCHED_AS_NULL), Value::Int(from as i64)];
    let n = preg::preg_match(&mut args)?;
    if n.int() != 1 {
        return Ok(None);
    }
    Ok(args[2].as_array().cloned())
}

/// The groups as mbstring gives them: each its text, false where it took no part; names too.
fn regs_of(groups: &Array) -> Value {
    let mut out = Array::new();
    for (k, v) in groups.iter() {
        let t = v.as_array().and_then(|p| p.get(&Key::Int(0)).cloned()).unwrap_or_default();
        out.set(k.clone(), if t.is_null() { Value::Bool(false) } else { t });
    }
    Value::from(out)
}

fn start_end(groups: &Array) -> (usize, usize) {
    let whole = groups.get(&Key::Int(0)).and_then(Value::as_array).cloned().unwrap_or_default();
    let s = whole.get(&Key::Int(1)).map(Value::int).unwrap_or(0).max(0) as usize;
    let len = whole.get(&Key::Int(0)).map(|t| t.bytes().len()).unwrap_or(0);
    (s, s + len)
}

fn ereg(f: &str, a: &mut [Value], case: bool) -> R {
    let p = arg(a, 0).string();
    if p.is_empty() {
        return Err(empty(f));
    }
    let found = find(f, &pcre(&p, None, case), &arg(a, 1), 0)?;
    if let Some(m) = a.get_mut(2) {
        *m = match &found {
            Some(g) => regs_of(g),
            None => Value::from(Array::new()),
        };
    }
    Ok(Value::Bool(found.is_some()))
}

/// `mb_ereg($pattern, $string, &$matches = null)`: true when it matches.
pub fn mb_ereg(a: &mut [Value]) -> R {
    ereg("mb_ereg", a, false)
}

/// `mb_eregi($pattern, $string, &$matches = null)`: as mb_ereg, case not counted.
pub fn mb_eregi(a: &mut [Value]) -> R {
    ereg("mb_eregi", a, true)
}

/// The replacement as preg reads it: mbstring's `\0`..`\9` and `\k<name>` stay; a `$` is a `$`.
fn replacement(r: &str) -> String {
    let mut out = String::with_capacity(r.len());
    for c in r.chars() {
        if c == '$' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn ereg_replace(f: &str, a: &[Value], case: bool) -> R {
    let p = arg(a, 0).string();
    if p.is_empty() {
        return Err(empty(f));
    }
    let opts = given(a, 3).then(|| arg(a, 3).string());
    let mut args = vec![Value::from(pcre(&p, opts.as_deref(), case)), Value::from(replacement(&arg(a, 1).string())), arg(a, 2)];
    let out = preg::preg_replace(&mut args)?;
    Ok(if out.is_null() { Value::Bool(false) } else { out })
}

/// `mb_ereg_replace($pattern, $replacement, $string, $options = null)`.
pub fn mb_ereg_replace(a: &[Value]) -> R {
    ereg_replace("mb_ereg_replace", a, false)
}

/// `mb_eregi_replace($pattern, $replacement, $string, $options = null)`.
pub fn mb_eregi_replace(a: &[Value]) -> R {
    ereg_replace("mb_eregi_replace", a, true)
}

/// `mb_split($pattern, $string, $limit = -1)`.
pub fn mb_split(a: &[Value]) -> R {
    let limit = if given(a, 2) { arg(a, 2).int() } else { -1 };
    let mut args = vec![Value::from(pcre(&arg(a, 0).string(), None, false)), arg(a, 1), Value::Int(if limit == 0 { -1 } else { limit })];
    preg::preg_split(&mut args)
}

/// `mb_ereg_match($pattern, $string, $options = null)`: whether the text's start matches.
pub fn mb_ereg_match(a: &[Value]) -> R {
    let opts = given(a, 2).then(|| arg(a, 2).string());
    let rx = pcre(&format!("(?:{})", arg(a, 0).string()), opts.as_deref(), false) + "A";
    Ok(Value::Bool(find("mb_ereg_match", &rx, &arg(a, 1), 0)?.is_some()))
}

/// `mb_regex_encoding($encoding = null)`: "UTF-8", or whether the one given is taken.
pub fn mb_regex_encoding(a: &[Value]) -> Value {
    if !given(a, 0) {
        return Value::from("UTF-8");
    }
    let e = arg(a, 0).string().to_ascii_uppercase().replace('_', "-");
    Value::Bool(matches!(e.as_str(), "UTF-8" | "UTF8"))
}

/// `mb_regex_set_options($options = null)`: the options before (now as given).
pub fn mb_regex_set_options(a: &[Value]) -> Value {
    let old = OPTIONS.with(|o| o.borrow().clone());
    if given(a, 0) {
        OPTIONS.with(|o| *o.borrow_mut() = arg(a, 0).string());
    }
    Value::from(old)
}

// ---- mb_ereg_search: one text, searched match after match ----------------------------------

/// `mb_ereg_search_init($string, $pattern = null, $options = null)`.
pub fn mb_ereg_search_init(a: &[Value]) -> R {
    if given(a, 1) && arg(a, 1).string().is_empty() {
        return Err(rt::error("ValueError", "mb_ereg_search_init(): Argument #2 ($pattern) must not be empty"));
    }
    SEARCH.with(|s| {
        *s.borrow_mut() = Search {
            text: Some(Value::from_bytes(arg(a, 0).bytes().into_owned())),
            pattern: given(a, 1).then(|| arg(a, 1).string()),
            options: given(a, 2).then(|| arg(a, 2).string()),
            pos: 0,
            regs: None,
        }
    });
    Ok(Value::Bool(true))
}

enum Want {
    Found,
    Pos,
    Regs,
}

fn search(f: &str, a: &[Value], want: Want) -> R {
    let (text, pattern, options, pos) = SEARCH.with(|s| {
        let mut s = s.borrow_mut();
        if given(a, 0) {
            s.pattern = Some(arg(a, 0).string());
        }
        if given(a, 1) {
            s.options = Some(arg(a, 1).string());
        }
        (s.text.clone(), s.pattern.clone(), s.options.clone(), s.pos)
    });
    let Some(text) = text else {
        return Err(rt::error("Error", &format!("{f}(): No string given")));
    };
    let Some(pattern) = pattern.filter(|p| !p.is_empty()) else {
        return Err(rt::error("Error", &format!("{f}(): No pattern was provided")));
    };
    let len = text.bytes().len();
    if pos > len {
        SEARCH.with(|s| s.borrow_mut().regs = None);
        return Ok(Value::Bool(false));
    }
    let Some(groups) = find(f, &pcre(&pattern, options.as_deref(), false), &text, pos)? else {
        SEARCH.with(|s| {
            let mut s = s.borrow_mut();
            s.regs = None;
            s.pos = len + 1;
        });
        return Ok(Value::Bool(false));
    };
    let (start, end) = start_end(&groups);
    // an empty match moves on by one character, so the next search never stands still
    let next = if end > start {
        end
    } else {
        let b = text.bytes();
        let step = b.get(end).map_or(1, |c| match c {
            0xF0..=0xFF => 4,
            0xE0..=0xEF => 3,
            0xC0..=0xDF => 2,
            _ => 1,
        });
        end + step
    };
    let regs = regs_of(&groups);
    SEARCH.with(|s| {
        let mut s = s.borrow_mut();
        s.pos = next;
        s.regs = Some(regs.clone());
    });
    Ok(match want {
        Want::Found => Value::Bool(true),
        Want::Pos => Value::from(Array::from_values([Value::Int(start as i64), Value::Int((end - start) as i64)])),
        Want::Regs => regs,
    })
}

/// `mb_ereg_search($pattern = null, $options = null)`: whether the next match is there.
pub fn mb_ereg_search(a: &[Value]) -> R {
    search("mb_ereg_search", a, Want::Found)
}

/// `mb_ereg_search_pos($pattern = null, $options = null)`: [where, how long], or false.
pub fn mb_ereg_search_pos(a: &[Value]) -> R {
    search("mb_ereg_search_pos", a, Want::Pos)
}

/// `mb_ereg_search_regs($pattern = null, $options = null)`: the next match's groups, or false.
pub fn mb_ereg_search_regs(a: &[Value]) -> R {
    search("mb_ereg_search_regs", a, Want::Regs)
}

/// `mb_ereg_search_getregs()`: the last match's groups, or false.
pub fn mb_ereg_search_getregs(_: &[Value]) -> Value {
    SEARCH.with(|s| s.borrow().regs.clone()).unwrap_or(Value::Bool(false))
}

/// `mb_ereg_search_getpos()`: where the next search starts.
pub fn mb_ereg_search_getpos(_: &[Value]) -> Value {
    Value::Int(SEARCH.with(|s| s.borrow().pos) as i64)
}

/// `mb_ereg_search_setpos($offset)`: true, or a ValueError past the text (from the end when below 0).
pub fn mb_ereg_search_setpos(a: &[Value]) -> R {
    let len = SEARCH.with(|s| s.borrow().text.as_ref().map(|t| t.bytes().len()).unwrap_or(0)) as i64;
    let mut at = arg(a, 0).int();
    if at < 0 {
        at += len;
    }
    if at < 0 || at > len {
        return Err(rt::error("ValueError", "mb_ereg_search_setpos(): Argument #1 ($offset) is out of range"));
    }
    SEARCH.with(|s| s.borrow_mut().pos = at as usize);
    Ok(Value::Bool(true))
}
