//! PHP's `preg_*` on Phai's own regular expressions ([`super::re`]), as PHP 8's manual gives
//! them: groups as PHP fills `$matches` (trailing groups that did not match left out, named ones
//! under their name before their number, PREG_OFFSET_CAPTURE, PREG_UNMATCHED_AS_NULL), an empty
//! match followed as PHP follows it (the same place again, not empty, then one character on), and
//! a pattern PHP refuses (or one that runs past the step limit) giving false, or null for the
//! replacing ones, with `preg_last_error()` saying why.
//!
//! Offsets are bytes, as PHP's.

use std::cell::Cell;

use super::re::{self, Caps, Regex};
use super::rt::{self, Throw, R};
use super::{Array, Key, Value, NULL};

pub const PATTERN_ORDER: i64 = 1;
pub const SET_ORDER: i64 = 2;
pub const OFFSET_CAPTURE: i64 = 256;
pub const UNMATCHED_AS_NULL: i64 = 512;
pub const SPLIT_NO_EMPTY: i64 = 1;
pub const SPLIT_DELIM_CAPTURE: i64 = 2;
pub const SPLIT_OFFSET_CAPTURE: i64 = 4;

/// PHP's PREG_*_ERROR numbers.
const NO_ERROR: i64 = 0;
const INTERNAL_ERROR: i64 = 1;
const BACKTRACK_LIMIT_ERROR: i64 = 2;
const BAD_UTF8_ERROR: i64 = 4;

/// `/u` on bytes that are not UTF-8: PHP's error (the call gives false or null), no warning.
fn bad_utf8(rx: &Regex, t: &[u8]) -> bool {
    if rx.utf && std::str::from_utf8(t).is_err() {
        LAST.with(|l| l.set(BAD_UTF8_ERROR));
        return true;
    }
    false
}

thread_local! {
    static LAST: Cell<i64> = const { Cell::new(0) };
}

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

/// What went wrong is kept for preg_last_error(), and PHP's warning goes to the log.
fn failed(what: &str, code: i64) {
    LAST.with(|l| l.set(code));
    eprintln!("PHP Warning: {what}");
}

/// The compiled pattern, or None (PHP's warning: "preg_match(): ...").
fn pattern(fname: &str, p: &Value) -> Option<std::rc::Rc<Result<Regex, re::ReError>>> {
    let r = re::cached(&p.string());
    if let Err(e) = &*r {
        failed(&format!("{fname}(): {}", e.0), INTERNAL_ERROR);
        return None;
    }
    Some(r)
}

fn text(t: &[u8], s: usize, e: usize) -> Value {
    // the bytes as they are (a PDF's, PHP's offsets in bytes): Str when they are UTF-8
    Value::from_bytes(t[s..e].to_vec())
}

/// One match's groups as PHP gives them; `all`: every group (PREG_PATTERN_ORDER needs them
/// lined up), else up to the last that matched.
fn groups(rx: &Regex, t: &[u8], caps: &Caps, flags: i64, all: bool) -> Array {
    let as_null = flags & UNMATCHED_AS_NULL != 0;
    let offsets = flags & OFFSET_CAPTURE != 0;
    let last = if all || as_null { rx.groups.saturating_sub(1) } else { (0..rx.groups).rev().find(|g| caps[g * 2].is_some() && caps[g * 2 + 1].is_some()).unwrap_or(0) };
    let mut out = Array::new();
    for g in 0..=last {
        let v = match (caps[g * 2], caps[g * 2 + 1]) {
            (Some(s), Some(e)) => (text(t, s, e), s as i64),
            _ => (if as_null { NULL } else { Value::from("") }, -1),
        };
        let v = if offsets { Value::from(Array::from_values([v.0, Value::Int(v.1)])) } else { v.0 };
        for (name, n) in &rx.names {
            if *n == g {
                out.set(Key::of_str(name), v.clone());
            }
        }
        out.set(Key::Int(g as i64), v);
    }
    out
}

fn offset_of(len: usize, off: i64) -> usize {
    if off < 0 {
        len.saturating_sub(off.unsigned_abs() as usize)
    } else {
        (off as usize).min(len + 1)
    }
}

/// `preg_match($pattern, $subject, &$matches = null, $flags = 0, $offset = 0)`.
pub fn preg_match(a: &mut [Value]) -> R {
    LAST.with(|l| l.set(NO_ERROR));
    let Some(rx) = pattern("preg_match", &arg(a, 0)) else { return Ok(Value::Bool(false)) };
    let Ok(rx) = &*rx else { return Ok(Value::Bool(false)) };
    let subject = arg(a, 1).bytes().into_owned();
    let t: &[u8] = &subject;
    if bad_utf8(rx, t) {
        return Ok(Value::Bool(false));
    }
    let flags = arg(a, 3).int();
    let from = offset_of(t.len(), arg(a, 4).int());
    if from > t.len() {
        if let Some(m) = a.get_mut(2) {
            *m = Value::from(Array::new());
        }
        return Ok(Value::Bool(false));
    }
    match rx.find_at(t, from, false, None) {
        Ok(Some(caps)) => {
            if let Some(m) = a.get_mut(2) {
                *m = Value::from(groups(rx, t, &caps, flags, false));
            }
            Ok(Value::Int(1))
        }
        Ok(None) => {
            if let Some(m) = a.get_mut(2) {
                *m = Value::from(Array::new());
            }
            Ok(Value::Int(0))
        }
        Err(re::TooLong) => {
            failed("preg_match(): Backtrack limit exhausted", BACKTRACK_LIMIT_ERROR);
            if let Some(m) = a.get_mut(2) {
                *m = Value::from(Array::new());
            }
            Ok(Value::Bool(false))
        }
    }
}

/// Every match from `from`, as PHP walks them.
fn all_matches(rx: &Regex, t: &[u8], from: usize, limit: Option<usize>) -> Result<Vec<Caps>, re::TooLong> {
    let mut out = Vec::new();
    let mut at = from;
    let mut not_empty = None;
    while at <= t.len() && limit.is_none_or(|l| out.len() < l) {
        let Some(caps) = rx.find_at(t, at, false, not_empty)? else { break };
        let (s, e) = (caps[0].unwrap_or(at), caps[1].unwrap_or(at));
        not_empty = (s == e).then_some(e);
        at = e;
        out.push(caps);
    }
    Ok(out)
}

/// `preg_match_all($pattern, $subject, &$matches = null, $flags = PREG_PATTERN_ORDER, $offset = 0)`.
pub fn preg_match_all(a: &mut [Value]) -> R {
    LAST.with(|l| l.set(NO_ERROR));
    let Some(rx) = pattern("preg_match_all", &arg(a, 0)) else { return Ok(Value::Bool(false)) };
    let Ok(rx) = &*rx else { return Ok(Value::Bool(false)) };
    let subject = arg(a, 1).bytes().into_owned();
    let t: &[u8] = &subject;
    if bad_utf8(rx, t) {
        return Ok(Value::Bool(false));
    }
    let flags = arg(a, 3).int();
    let from = offset_of(t.len(), arg(a, 4).int());
    let found = match all_matches(rx, t, from, None) {
        Ok(f) => f,
        Err(re::TooLong) => {
            failed("preg_match_all(): Backtrack limit exhausted", BACKTRACK_LIMIT_ERROR);
            if let Some(m) = a.get_mut(2) {
                *m = Value::from(Array::new());
            }
            return Ok(Value::Bool(false));
        }
    };
    if let Some(m) = a.get_mut(2) {
        let out = if flags & SET_ORDER != 0 {
            Array::from_values(found.iter().map(|c| Value::from(groups(rx, t, c, flags, false))))
        } else {
            // PREG_PATTERN_ORDER: for each group, its text in every match
            let per: Vec<Array> = found.iter().map(|c| groups(rx, t, c, flags, true)).collect();
            let mut out = Array::new();
            let mut keys: Vec<Key> = Vec::new();
            for g in 0..rx.groups {
                for (name, n) in &rx.names {
                    if *n == g {
                        keys.push(Key::of_str(name));
                    }
                }
                keys.push(Key::Int(g as i64));
            }
            for k in keys {
                out.set(k.clone(), Value::from(Array::from_values(per.iter().map(|m| m.get(&k).cloned().unwrap_or_default()))));
            }
            out
        };
        *m = Value::from(out);
    }
    Ok(Value::Int(found.len() as i64))
}

/// A replacement's `$1`, `\1`, `${1}` filled in, as PHP's `preg_do_repl` reads it: a `\` or `$`
/// right after a `\` written as text is that character alone (`\$1` is `$1`, `\\` is `\`).
fn fill(rep: &str, t: &[u8], caps: &Caps, out: &mut Vec<u8>) {
    let r = rep.as_bytes();
    let mut i = 0;
    // the last byte written as text was a backslash
    let mut after_backslash = false;
    while i < r.len() {
        let c = r[i];
        if c == b'$' || c == b'\\' {
            if after_backslash {
                if let Some(last) = out.last_mut() {
                    *last = c;
                }
                after_backslash = false;
                i += 1;
                continue;
            }
            if i + 1 < r.len() {
                let mut j = i + 1;
                let braced = c == b'$' && r[j] == b'{';
                if braced {
                    j += 1;
                }
                let st = j;
                while j < r.len() && j - st < 2 && r[j].is_ascii_digit() {
                    j += 1;
                }
                if j > st && (!braced || r.get(j) == Some(&b'}')) {
                    let g: usize = std::str::from_utf8(&r[st..j]).ok().and_then(|x| x.parse().ok()).unwrap_or(0);
                    if let (Some(Some(s)), Some(Some(e))) = (caps.get(g * 2), caps.get(g * 2 + 1)) {
                        out.extend_from_slice(&t[*s..*e]);
                    }
                    i = if braced { j + 1 } else { j };
                    continue;
                }
            }
        }
        out.push(c);
        after_backslash = c == b'\\';
        i += 1;
    }
}

/// What a match is replaced with: written onto the end of the text so far.
type With<'a> = dyn FnMut(&[u8], &Caps, &mut Vec<u8>) -> Result<(), Throw> + 'a;
/// One subject's answer: its new text and how many were replaced, or `None` when the pattern ran too long.
type Each<'a> = dyn FnMut(&[u8]) -> Result<Option<(Vec<u8>, usize)>, Throw> + 'a;

/// One subject with one pattern: the text with its matches replaced (by `with`), and how many.
fn replace_one(rx: &Regex, subject: &[u8], limit: Option<usize>, with: &mut With) -> Result<Result<(Vec<u8>, usize), re::TooLong>, Throw> {
    let t = subject;
    if bad_utf8(rx, t) {
        return Ok(Err(re::TooLong));
    }
    let found = match all_matches(rx, t, 0, limit) {
        Ok(f) => f,
        Err(e) => return Ok(Err(e)),
    };
    if found.is_empty() {
        return Ok(Ok((subject.to_vec(), 0)));
    }
    let mut out = Vec::with_capacity(t.len());
    let mut last = 0;
    for caps in &found {
        let (s, e) = (caps[0].unwrap_or(0), caps[1].unwrap_or(0));
        out.extend_from_slice(&t[last..s]);
        with(t, caps, &mut out)?;
        last = e;
    }
    out.extend_from_slice(&t[last..]);
    Ok(Ok((out, found.len())))
}

fn limit_of(v: &Value) -> Option<usize> {
    if v.is_null() {
        return None;
    }
    let n = v.int();
    (n >= 0).then_some(n as usize)
}

/// Each subject (one, or an array's: keys kept) through `each`.
fn over_subjects(subject: &Value, each: &mut Each) -> Result<(Value, usize), Throw> {
    let mut total = 0;
    match subject {
        Value::Array(items) => {
            let mut out = Array::new();
            for (k, v) in items.iter() {
                if let Some((s, n)) = each(&v.bytes())? {
                    total += n;
                    out.set(k.clone(), Value::from_bytes(s));
                }
            }
            Ok((Value::from(out), total))
        }
        other => match each(&other.bytes())? {
            Some((s, n)) => Ok((Value::from_bytes(s), n)),
            None => Ok((NULL, 0)),
        },
    }
}

/// `preg_replace($pattern, $replacement, $subject, $limit = -1, &$count = null)`.
pub fn preg_replace(a: &mut [Value]) -> R {
    LAST.with(|l| l.set(NO_ERROR));
    let pats: Vec<Value> = match arg(a, 0) {
        Value::Array(p) => p.values().cloned().collect(),
        p => vec![p],
    };
    let reps: Vec<Option<String>> = match arg(a, 1) {
        Value::Array(r) => {
            let r: Vec<String> = r.values().map(Value::string).collect();
            (0..pats.len()).map(|i| Some(r.get(i).cloned().unwrap_or_default())).collect()
        }
        r => vec![Some(r.string()); pats.len()],
    };
    let limit = limit_of(&arg(a, 3));
    let mut compiled = Vec::new();
    for p in &pats {
        match pattern("preg_replace", p) {
            Some(r) => compiled.push(r),
            None => {
                if let Some(c) = a.get_mut(4) {
                    *c = Value::Int(0);
                }
                return Ok(NULL);
            }
        }
    }
    let (out, n) = over_subjects(&arg(a, 2), &mut |s| {
        let mut cur = s.to_vec();
        let mut total = 0;
        for (rx, rep) in compiled.iter().zip(&reps) {
            let Ok(rx) = &**rx else { return Ok(None) };
            let rep = rep.clone().unwrap_or_default();
            match replace_one(rx, &cur, limit, &mut |t, caps, out| {
                fill(&rep, t, caps, out);
                Ok(())
            })? {
                Ok((s, n)) => {
                    cur = s;
                    total += n;
                }
                Err(re::TooLong) => {
                    // bad UTF-8 under /u (bad_utf8 said so): null, no warning
                    if LAST.with(|l| l.get()) == BAD_UTF8_ERROR {
                        return Ok(None);
                    }
                    failed("preg_replace(): Backtrack limit exhausted", BACKTRACK_LIMIT_ERROR);
                    return Ok(None);
                }
            }
        }
        Ok(Some((cur, total)))
    })?;
    if let Some(c) = a.get_mut(4) {
        *c = Value::Int(n as i64);
    }
    Ok(out)
}

/// `preg_replace_callback($pattern, $callback, $subject, $limit = -1, &$count = null, $flags = 0)`:
/// the callback's exception goes on up.
pub fn preg_replace_callback(a: &mut [Value]) -> R {
    LAST.with(|l| l.set(NO_ERROR));
    let pats: Vec<Value> = match arg(a, 0) {
        Value::Array(p) => p.values().cloned().collect(),
        p => vec![p],
    };
    let cb = arg(a, 1);
    let limit = limit_of(&arg(a, 3));
    let flags = arg(a, 5).int();
    let mut compiled = Vec::new();
    for p in &pats {
        match pattern("preg_replace_callback", p) {
            Some(r) => compiled.push(r),
            None => {
                if let Some(c) = a.get_mut(4) {
                    *c = Value::Int(0);
                }
                return Ok(NULL);
            }
        }
    }
    let (out, n) = over_subjects(&arg(a, 2), &mut |s| {
        let mut cur = s.to_vec();
        let mut total = 0;
        for rx in &compiled {
            let Ok(rx) = &**rx else { return Ok(None) };
            match replace_one(rx, &cur, limit, &mut |t, caps, out| {
                let m = Value::from(groups(rx, t, caps, flags, false));
                let r = rt::invoke(&cb, &mut [m])?;
                out.extend_from_slice(&r.bytes());
                Ok(())
            })? {
                Ok((s, n)) => {
                    cur = s;
                    total += n;
                }
                Err(re::TooLong) => {
                    // bad UTF-8 under /u (bad_utf8 said so): null, no warning
                    if LAST.with(|l| l.get()) == BAD_UTF8_ERROR {
                        return Ok(None);
                    }
                    failed("preg_replace_callback(): Backtrack limit exhausted", BACKTRACK_LIMIT_ERROR);
                    return Ok(None);
                }
            }
        }
        Ok(Some((cur, total)))
    })?;
    if let Some(c) = a.get_mut(4) {
        *c = Value::Int(n as i64);
    }
    Ok(out)
}

/// `preg_split($pattern, $subject, $limit = -1, $flags = 0)`.
pub fn preg_split(a: &mut [Value]) -> R {
    LAST.with(|l| l.set(NO_ERROR));
    let Some(rx) = pattern("preg_split", &arg(a, 0)) else { return Ok(Value::Bool(false)) };
    let Ok(rx) = &*rx else { return Ok(Value::Bool(false)) };
    let subject = arg(a, 1).bytes().into_owned();
    let t: &[u8] = &subject;
    if bad_utf8(rx, t) {
        return Ok(Value::Bool(false));
    }
    let lim = arg(a, 2);
    let mut limit: i64 = if lim.is_null() || lim.int() == 0 { -1 } else { lim.int() };
    let flags = arg(a, 3).int();
    let no_empty = flags & SPLIT_NO_EMPTY != 0;
    let delim = flags & SPLIT_DELIM_CAPTURE != 0;
    let offsets = flags & SPLIT_OFFSET_CAPTURE != 0;
    let piece = |s: usize, e: usize| -> Value {
        if offsets {
            Value::from(Array::from_values([text(t, s, e), Value::Int(s as i64)]))
        } else {
            text(t, s, e)
        }
    };
    let mut out = Array::new();
    let mut last = 0usize;
    let mut at = 0usize;
    let mut not_empty = None;
    while limit == -1 || limit > 1 {
        let found = match rx.find_at(t, at, false, not_empty) {
            Ok(f) => f,
            Err(re::TooLong) => {
                failed("preg_split(): Backtrack limit exhausted", BACKTRACK_LIMIT_ERROR);
                return Ok(Value::Bool(false));
            }
        };
        let Some(caps) = found else { break };
        let (s, e) = (caps[0].unwrap_or(at), caps[1].unwrap_or(at));
        if !no_empty || s != last {
            out.push(piece(last, s));
            if limit != -1 {
                limit -= 1;
            }
        }
        if delim {
            let top = (1..rx.groups).rev().find(|g| caps[g * 2].is_some()).unwrap_or(0);
            for g in 1..=top {
                if let (Some(gs), Some(ge)) = (caps[g * 2], caps[g * 2 + 1]) {
                    if !no_empty || ge > gs {
                        out.push(piece(gs, ge));
                    }
                } else if !no_empty {
                    out.push(piece(0, 0));
                }
            }
        }
        last = e;
        at = e;
        not_empty = (s == e).then_some(e);
        if at > t.len() || (s == e && e == t.len()) {
            break;
        }
    }
    if !no_empty || last < t.len() {
        out.push(piece(last, t.len()));
    }
    Ok(Value::from(out))
}

/// `preg_quote($str, $delimiter = null)`.
pub fn preg_quote(a: &mut [Value]) -> R {
    let s = arg(a, 0).string();
    let d = arg(a, 1);
    let d: Option<char> = if d.is_null() { None } else { d.string().chars().next() };
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '.' | '\\' | '+' | '*' | '?' | '[' | '^' | ']' | '$' | '(' | ')' | '{' | '}' | '=' | '!' | '<' | '>' | '|' | ':' | '-' | '#' => {
                out.push('\\');
                out.push(c);
            }
            '\0' => out.push_str("\\000"),
            c if Some(c) == d => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    Ok(Value::from(out))
}

/// `preg_grep($pattern, $array, $flags = 0)`: the items that match (PREG_GREP_INVERT 1: that
/// do not), keys kept.
pub fn preg_grep(a: &mut [Value]) -> R {
    let Some(rx) = pattern("preg_grep", &arg(a, 0)) else { return Ok(Value::Bool(false)) };
    let Ok(rx) = &*rx else { return Ok(Value::Bool(false)) };
    let invert = arg(a, 2).int() & 1 != 0;
    let mut out = Array::new();
    if let Value::Array(items) = arg(a, 1) {
        for (k, v) in items.iter() {
            let s = v.string();
            match rx.find_at(s.as_bytes(), 0, false, None) {
                Ok(m) if m.is_some() != invert => out.set(k.clone(), v.clone()),
                Ok(_) => {}
                Err(re::TooLong) => {
                    failed("preg_grep(): Backtrack limit exhausted", BACKTRACK_LIMIT_ERROR);
                    return Ok(Value::Bool(false));
                }
            }
        }
    }
    Ok(Value::from(out))
}

/// `preg_last_error()`.
pub fn preg_last_error(_: &mut [Value]) -> R {
    Ok(Value::Int(LAST.with(|l| l.get())))
}

/// `preg_last_error_msg()`.
pub fn preg_last_error_msg(_: &mut [Value]) -> R {
    Ok(Value::from(match LAST.with(|l| l.get()) {
        0 => "No error",
        1 => "Internal error",
        2 => "Backtrack limit exhausted",
        _ => "Unknown error",
    }))
}
