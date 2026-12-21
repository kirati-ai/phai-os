//! A page on its way out: [`Out`] gathers what the page writes and sends it a piece at a time
//! (docs/phs.md 8: a page of 10,000 rows is never held whole), over any [`Wire`]: HTTP today,
//! FastCGI behind nginx.

use std::fmt::{self, Write as _};
use std::io;

use crate::esc::{self, ToJson};

/// How much is gathered before it is sent. A page smaller than this goes out with its length
/// known (`Content-Length`); a larger one in chunks of about this size.
pub const PIECE: usize = 32 * 1024;
const _: () = assert!(PIECE < KEPT_MOST);

/// Where an answer goes: a status and fields first, then the body.
/// The fields an answer may carry onto the wire: a name that is an HTTP token (RFC 9110 5.6.2;
/// no line break or `:` to start a field of its own), never the framing (`Content-Length`,
/// `Transfer-Encoding`, `Connection`), which only the server writes: a page that set one would
/// give a proxy two ways to read where the answer ends (response smuggling). Values lose `\r`,
/// `\n` and NUL.
pub fn clean_fields(fields: &[(String, String)]) -> Vec<(String, String)> {
    let token = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    fields
        .iter()
        .filter(|(n, _)| token(n) && !["content-length", "transfer-encoding", "connection", "status"].contains(&n.to_ascii_lowercase().as_str()))
        .map(|(n, v)| (n.clone(), v.chars().filter(|c| !matches!(c, '\r' | '\n' | '\0')).collect()))
        .collect()
}

pub trait Wire {
    /// Sends the status and fields; `len` is the body's length when it is known before it is sent.
    fn head(&mut self, status: u16, fields: &[(String, String)], len: Option<u64>) -> io::Result<()>;
    fn body(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn end(&mut self) -> io::Result<()>;
    /// Whether the head has gone out (after it, a failure can only cut the answer short).
    fn started(&self) -> bool;
    /// When the request was ready for its page: the signature's time is counted from here
    /// (crate::sign). `None`: from when the page began to be written.
    fn began(&self) -> Option<std::time::Instant> {
        None
    }
    /// Whether the site's pages carry PHS's signature (crate::sign): on unless the site switched it
    /// off (`Cargo.toml` `[package.metadata.phs] signature = false`, [`crate::sign::Seal::on`]).
    fn signs(&self) -> bool {
        true
    }
    /// A whole answer whose body is all here: the head, the body and the end. A wire may send it
    /// in one go (HTTP: one `writev` of the head and the page, no copy, one system call).
    fn whole(&mut self, status: u16, fields: &[(String, String)], body: &[u8]) -> io::Result<()> {
        self.head(status, fields, Some(body.len() as u64))?;
        self.body(body)?;
        self.end()
    }
}

/// `<?= x ?>` in text or an attribute, as a page writes it: `phs_put!(out, x)`. Numbers and
/// strings take a short way ([`Out::value_int`], [`Out::value_str`]); everything else is written by
/// its `Display`, as [`Out::value`] does. The way is chosen when the page is compiled, from the
/// value's type, by which trait's method Rust finds first ([`PutFast`] on `Put`, before
/// [`PutAny`] on `&Put`): nothing is decided while the page runs, and the bytes are the same.
#[macro_export]
#[doc(hidden)]
macro_rules! phs_put {
    ($out:expr, $v:expr) => {{
        #[allow(unused_imports)]
        use $crate::out::{PutAny as _, PutFast as _};
        (&$crate::out::Put(&$v)).put($out)
    }};
}

#[doc(hidden)]
pub struct Put<'a, T: ?Sized>(pub &'a T);

/// `<?= x ?>` at the start of a URL attribute (`href`, `src`...), as a page writes it:
/// `phs_put_url!(out, x)`. A string is looked at as it is ([`Out::url_str`]); everything else is
/// written by its `Display` first, as [`Out::url`] does. Chosen as [`phs_put!`] chooses.
#[macro_export]
#[doc(hidden)]
macro_rules! phs_put_url {
    ($out:expr, $v:expr) => {{
        #[allow(unused_imports)]
        use $crate::out::{PutAny as _, PutFast as _};
        (&$crate::out::Put(&$v)).put_url($out)
    }};
}

/// The short way, for the types it knows.
#[doc(hidden)]
pub trait PutFast {
    fn put(&self, out: &mut Out<'_>) -> io::Result<()>;
    fn put_url(&self, out: &mut Out<'_>) -> io::Result<()>;
}

/// Every other value: by `Display`.
#[doc(hidden)]
pub trait PutAny {
    fn put(&self, out: &mut Out<'_>) -> io::Result<()>;
    fn put_url(&self, out: &mut Out<'_>) -> io::Result<()>;
}

impl<T: fmt::Display + ?Sized> PutAny for &Put<'_, T> {
    #[inline]
    fn put(&self, out: &mut Out<'_>) -> io::Result<()> {
        out.value(self.0)
    }
    #[inline]
    fn put_url(&self, out: &mut Out<'_>) -> io::Result<()> {
        out.url(self.0)
    }
}

macro_rules! put_str {
    ($($t:ty)*) => {$(
        impl PutFast for Put<'_, $t> {
            #[inline]
            fn put(&self, out: &mut Out<'_>) -> io::Result<()> {
                out.value_str(self.0)
            }
            #[inline]
            fn put_url(&self, out: &mut Out<'_>) -> io::Result<()> {
                out.url_str(self.0)
            }
        }
    )*};
}
put_str!(str String &str &String &&str);

// baht() and money(): text made on the stack, shown as a str is
impl PutFast for Put<'_, crate::MoneyText> {
    #[inline]
    fn put(&self, out: &mut Out<'_>) -> io::Result<()> {
        // digits, `-`, `,`, `.`, a space and บาท: nothing HTML escapes, copied as they are
        out.value_clean(self.0.as_bytes())
    }
    #[inline]
    fn put_url(&self, out: &mut Out<'_>) -> io::Result<()> {
        out.url_str(self.0.as_str())
    }
}
impl PutFast for Put<'_, &crate::MoneyText> {
    #[inline]
    fn put(&self, out: &mut Out<'_>) -> io::Result<()> {
        Put(*self.0).put(out)
    }
    #[inline]
    fn put_url(&self, out: &mut Out<'_>) -> io::Result<()> {
        Put(*self.0).put_url(out)
    }
}

macro_rules! put_int {
    ($($t:ty)*) => {$(
        impl PutFast for Put<'_, $t> {
            #[inline]
            fn put(&self, out: &mut Out<'_>) -> io::Result<()> {
                #[allow(unused_comparisons)]
                let negative = *self.0 < 0;
                out.value_int(negative, (*self.0 as i128).unsigned_abs())
            }
            #[inline]
            fn put_url(&self, out: &mut Out<'_>) -> io::Result<()> {
                out.url(self.0)
            }
        }
        impl PutFast for Put<'_, &$t> {
            #[inline]
            fn put(&self, out: &mut Out<'_>) -> io::Result<()> {
                Put(*self.0).put(out)
            }
            #[inline]
            fn put_url(&self, out: &mut Out<'_>) -> io::Result<()> {
                Put(*self.0).put_url(out)
            }
        }
    )*};
}
put_int!(i8 i16 i32 i64 isize u8 u16 u32 u64 usize);

// u128 and i128: their own, as `as i128` would wrap the largest u128
impl PutFast for Put<'_, u128> {
    #[inline]
    fn put(&self, out: &mut Out<'_>) -> io::Result<()> {
        out.value_int(false, *self.0)
    }
    #[inline]
    fn put_url(&self, out: &mut Out<'_>) -> io::Result<()> {
        out.url(self.0)
    }
}
impl PutFast for Put<'_, i128> {
    #[inline]
    fn put(&self, out: &mut Out<'_>) -> io::Result<()> {
        out.value_int(*self.0 < 0, self.0.unsigned_abs())
    }
    #[inline]
    fn put_url(&self, out: &mut Out<'_>) -> io::Result<()> {
        out.url(self.0)
    }
}

/// Sent beside `Server-Timing` (W3C Resource Timing, `Timing-Allow-Origin`): PHS's speed page,
/// reached from the signature at the end of every page, may read this site's `Server-Timing` and
/// the round trip's parts when it measures this site from the visitor's machine (the owner,
/// 2026-12-18: "แสดงการคำนวนของ เครื่องนั้นๆ กับเว็บนั้นๆ"). One origin only, never `*`; the time is
/// already in every answer's head for anyone who asks, and that page asks with no cookies.
pub const TIMING_ORIGIN: &str = "https://phai-phs.monrak.net";

/// The `Server-Timing` value of an answer that took `took` (W3C Server Timing): `phs;dur=0.213`,
/// milliseconds with three decimals. Every answer carries it, so a page can show how long it took
/// (the browser gives it to scripts of the same site: `performance.getEntriesByType("navigation")
/// [0].serverTiming`) and anyone can check it in the browser's own tools.
pub fn server_timing(took: std::time::Duration) -> String {
    ServerTiming::new(took).as_str().to_string()
}

/// [`server_timing`] made on the stack (every answer carries one): `phs;dur=0.412`.
#[derive(Clone, Copy)]
pub struct ServerTiming {
    buf: [u8; 48],
    len: usize,
}

impl ServerTiming {
    pub fn new(took: std::time::Duration) -> ServerTiming {
        let us = took.as_micros();
        let mut buf = [0u8; 48];
        buf[..8].copy_from_slice(b"phs;dur=");
        // the milliseconds (at most 39 digits: a u128), then a dot and three digits
        let mut digits = [0u8; 40];
        let (mut at, mut ms) = (digits.len(), us / 1000);
        loop {
            at -= 1;
            digits[at] = b'0' + (ms % 10) as u8;
            ms /= 10;
            if ms == 0 {
                break;
            }
        }
        let whole = &digits[at..];
        let mut len = 8 + whole.len();
        buf[8..len].copy_from_slice(whole);
        let frac = (us % 1000) as u16;
        buf[len..len + 4].copy_from_slice(&[b'.', b'0' + (frac / 100) as u8, b'0' + (frac / 10 % 10) as u8, b'0' + (frac % 10) as u8]);
        len += 4;
        ServerTiming { buf, len }
    }

    pub fn as_str(&self) -> &str {
        // only ASCII was written
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("phs")
    }
}

/// HTML that is trusted as it is: from `Html::trusted` in a `.rs` (on purpose, and easy to find),
/// or made by a `.phs` ([`render_html`]). `<?raw ?>` takes only this (docs/phs.md 2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Html(String);

impl Html {
    pub fn trusted(html: impl Into<String>) -> Html {
        Html(html.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Html {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What `<?raw ?>` takes: `Html`, or a reference to it.
pub trait IsHtml {
    fn html(&self) -> &str;
}
impl IsHtml for Html {
    fn html(&self) -> &str {
        &self.0
    }
}
impl<T: IsHtml + ?Sized> IsHtml for &T {
    fn html(&self) -> &str {
        (**self).html()
    }
}

#[cold]
pub(crate) fn past_budget() -> io::Error {
    io::Error::new(io::ErrorKind::OutOfMemory, "the page passed its memory budget (--max-memory)")
}

/// What a page writes into.
/// The most an `Out` without a wire keeps.
const KEPT_MOST: usize = 64 << 20;

pub struct Out<'a> {
    buf: Vec<u8>,
    wire: Option<&'a mut dyn Wire>,
    status: u16,
    fields: Vec<(String, String)>,
    dev: bool,
    scratch: String,
    /// The last [`Out::form_action`] led away from the site: the CSRF field after it is left out.
    form_action_external: bool,
    /// PHS's signature (crate::sign): when the time is counted from, whether this answer takes
    /// it (the site has it on, HTML, a status with a page), whether it is in, and what the page's start said
    /// (a whole document? its language), read once from the first piece.
    began: std::time::Instant,
    takes_sign: bool,
    signed: bool,
    looked: Option<(bool, crate::sign::Lang)>,
}

impl<'a> Out<'a> {
    pub fn new(wire: &'a mut dyn Wire, status: u16, fields: Vec<(String, String)>, dev: bool) -> Out<'a> {
        let began = wire.began().unwrap_or_else(std::time::Instant::now);
        let takes_sign = wire.signs() && crate::sign::answer_takes_it(status, &fields);
        Out { buf: Vec::with_capacity(PIECE), wire: Some(wire), status, fields, dev, scratch: String::new(), form_action_external: false, began, takes_sign, signed: false, looked: None }
    }

    /// An `Out` that keeps everything, for tests and [`render_html`]: a part made into `Html` is
    /// never signed (the page it goes into is).
    pub fn memory() -> Out<'static> {
        Out {
            buf: Vec::new(),
            wire: None,
            status: 200,
            fields: Vec::new(),
            dev: false,
            scratch: String::new(),
            form_action_external: false,
            began: std::time::Instant::now(),
            takes_sign: false,
            signed: false,
            looked: None,
        }
    }

    /// What the page's start says, read once, before its first piece goes out.
    fn look(&mut self) -> (bool, crate::sign::Lang) {
        *self.looked.get_or_insert_with(|| (crate::sign::is_document(&self.buf), crate::sign::lang_of(&self.buf)))
    }

    /// PHS's signature (crate::sign), on by default: phs-compile writes `out.sign()?;` before the
    /// last `</body>` of every whole page. Written once; nothing in a part made into `Html`, nor in
    /// an answer that is not HTML, nor on a site that switched it off. A page that never calls it gets it at its end all the same
    /// ([`Out::finish`]).
    pub fn sign(&mut self) -> io::Result<()> {
        if self.wire.is_none() || self.signed || !self.takes_sign {
            return self.check();
        }
        let (_, lang) = self.look();
        let line = crate::sign::html(lang, self.began.elapsed());
        self.buf.extend_from_slice(line.as_bytes());
        self.signed = true;
        self.check()
    }

    pub fn is_dev(&self) -> bool {
        self.dev
    }

    /// What was written, when there is no wire.
    pub fn into_string(self) -> String {
        String::from_utf8(self.buf).unwrap_or_default()
    }

    /// Text of the page itself, as written in the `.phs`. Inlined: the text's length is then known
    /// where the page calls it, and a short one is copied by a few moves, not a call to `memcpy`
    /// (musl's starts slowly on small copies: 10 % of a page of 100 rows, perf 2026-12-13).
    #[inline]
    pub fn text(&mut self, s: &str) -> io::Result<()> {
        self.buf.extend_from_slice(s.as_bytes());
        self.check()
    }

    /// `<?= ?>` of a string in text or a quoted attribute: escaped straight, no formatting.
    #[inline]
    pub fn value_str(&mut self, s: &str) -> io::Result<()> {
        esc::text_into(s, &mut self.buf);
        self.check()
    }

    /// Bytes known to need no escaping (a [`crate::MoneyText`]'s), copied as they are.
    #[inline]
    pub(crate) fn value_clean(&mut self, b: &[u8]) -> io::Result<()> {
        debug_assert!(b.iter().all(|c| !b"&<>\"'\0".contains(c)));
        self.buf.extend_from_slice(b);
        self.check()
    }

    /// `<?= ?>` of a whole number: its digits, written as they are (a digit and `-` never need
    /// escaping), no formatting.
    #[inline]
    pub fn value_int(&mut self, negative: bool, n: u128) -> io::Result<()> {
        let mut digits = [0u8; 40];
        let mut at = digits.len();
        let mut n = n;
        // u64 division is one instruction, u128 a call: most numbers fit
        if let Ok(mut m) = u64::try_from(n) {
            loop {
                at -= 1;
                digits[at] = b'0' + (m % 10) as u8;
                m /= 10;
                if m == 0 {
                    break;
                }
            }
        } else {
            loop {
                at -= 1;
                digits[at] = b'0' + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
        }
        if negative {
            at -= 1;
            digits[at] = b'-';
        }
        self.buf.extend_from_slice(&digits[at..]);
        self.check()
    }

    /// `<?= ?>` in text or in a quoted attribute.
    pub fn value(&mut self, v: &(impl fmt::Display + ?Sized)) -> io::Result<()> {
        let _ = write!(esc::Text(&mut self.buf), "{v}");
        self.check()
    }

    /// `<?= ?>` at the start of a URL attribute: `javascript:` and friends become `#`.
    pub fn url(&mut self, v: &(impl fmt::Display + ?Sized)) -> io::Result<()> {
        self.scratch.clear();
        let _ = write!(self.scratch, "{v}");
        if esc::url_allowed(&self.scratch) {
            let s = std::mem::take(&mut self.scratch);
            let _ = esc::Text(&mut self.buf).write_str(&s);
            self.scratch = s;
        } else {
            self.buf.push(b'#');
        }
        self.check()
    }

    /// [`Out::url`] of a string: looked at where it is, not copied first.
    pub fn url_str(&mut self, v: &str) -> io::Result<()> {
        if esc::url_allowed(v) {
            esc::text_into(v, &mut self.buf);
        } else {
            self.buf.push(b'#');
        }
        self.check()
    }

    /// `<?= ?>` that is the whole start of a post form's `action`: as [`Out::url`], and remembered
    /// for [`Out::csrf_for_action`], so a form sent to another site never carries this visitor's
    /// token there (the audit of 2026-12-12, v3 HIGH-02). Only this sets it: a link elsewhere
    /// before the form changes nothing.
    pub fn form_action(&mut self, v: &(impl fmt::Display + ?Sized)) -> io::Result<()> {
        self.scratch.clear();
        let _ = write!(self.scratch, "{v}");
        // gathered, never overwritten: an action built of two leading values, the first leading
        // elsewhere, still sends the form elsewhere (Fable's review F-08); only the form's field clears it
        self.form_action_external |= esc::url_allowed(&self.scratch) && esc::url_goes_elsewhere(&self.scratch);
        self.url(v)
    }

    /// The CSRF field of a post form whose `action` was [`Out::form_action`]: left out when that
    /// led away from the site. Read once: the next form starts clean.
    pub fn csrf_for_action(&mut self, req: &crate::Request) -> io::Result<()> {
        if std::mem::take(&mut self.form_action_external) {
            return self.check();
        }
        self.text(&req.csrf_field())
    }

    /// `<?= ?>` at the start of `formaction` (`<button formaction="...">`): only a place on this
    /// site; one elsewhere becomes `#`, since the button would send its form, CSRF field and all,
    /// there (the audit of 2026-12-12, v3 HIGH-02).
    pub fn local_url(&mut self, v: &(impl fmt::Display + ?Sized)) -> io::Result<()> {
        self.scratch.clear();
        let _ = write!(self.scratch, "{v}");
        if esc::url_goes_elsewhere(&self.scratch) {
            self.buf.push(b'#');
            return self.check();
        }
        self.url(v)
    }

    /// `<?= ?>` inside a URL attribute after its start (`href="/search?q=<?= q ?>"`): one part of
    /// the address, percent-encoded (`esc::url_part`), so a value never adds parameters.
    pub fn url_part(&mut self, v: &(impl fmt::Display + ?Sized)) -> io::Result<()> {
        self.scratch.clear();
        let _ = write!(self.scratch, "{v}");
        esc::url_part(&self.scratch, &mut self.buf);
        self.check()
    }

    /// `<?= ?>` inside `<script>`: JSON.
    pub fn script(&mut self, v: &(impl ToJson + ?Sized)) -> io::Result<()> {
        self.scratch.clear();
        v.to_json(&mut self.scratch);
        self.buf.extend_from_slice(self.scratch.as_bytes());
        self.check()
    }

    /// `<?raw ?>`.
    pub fn raw(&mut self, v: &(impl IsHtml + ?Sized)) -> io::Result<()> {
        self.buf.extend_from_slice(v.html().as_bytes());
        self.check()
    }

    /// `<?debug ?>`: the value's `Debug` form, only when run with `phs dev`.
    pub fn debug(&mut self, v: &(impl fmt::Debug + ?Sized)) -> io::Result<()> {
        if self.dev {
            let s = format!("{v:?}");
            let _ = esc::Text(&mut self.buf).write_str(&s);
        }
        self.check()
    }

    /// Sends what has gathered once it is a piece's worth. Kept in memory (a part made into
    /// `Html`), at most 64 MiB: a page that writes without end is stopped, not the machine (p5).
    /// Every write is also the page's safe point for its memory budget (`--max-memory`): a page
    /// past it is stopped here with an error, which it returns as any other (500).
    #[inline]
    fn check(&mut self) -> io::Result<()> {
        if phai_alloc::over() {
            return Err(past_budget());
        }
        // PIECE is far below KEPT_MOST: under it there is nothing to do
        if self.buf.len() < PIECE {
            return Ok(());
        }
        self.check_full()
    }

    #[cold]
    fn check_full(&mut self) -> io::Result<()> {
        if self.wire.is_none() && self.buf.len() > KEPT_MOST {
            self.buf = Vec::new();
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, "a part wrote over 64 MiB"));
        }
        if self.buf.len() >= PIECE {
            if self.wire.is_some() && self.looked.is_none() {
                self.look();
            }
            if let Some(w) = self.wire.as_deref_mut() {
                if !w.started() {
                    w.head(self.status, &self.fields, None)?;
                }
                w.body(&self.buf)?;
                self.buf.clear();
            }
        }
        Ok(())
    }

    /// The page is done: the rest goes out, with its length if all of it is still here.
    pub fn finish(mut self) -> io::Result<()> {
        // a whole page that did not sign itself (its generated code changed, a page made in a
        // .rs) is signed here: before its last `</body>` if that is still here, else at its end.
        // A site that switched the signature off has none (`takes_sign` is false: Wire::signs)
        if self.wire.is_some() && !self.signed && self.takes_sign {
            let (doc, lang) = self.look();
            if doc || crate::sign::is_document(&self.buf) {
                let line = crate::sign::html(lang, self.began.elapsed());
                crate::sign::insert(&mut self.buf, line.as_bytes());
                self.signed = true;
            }
        }
        if self.dev {
            self.buf.extend_from_slice(b"<script src=\"/__phs/dev.js\"></script>\n");
        }
        let Some(w) = self.wire.take() else { return Ok(()) };
        if !w.started() {
            return w.whole(self.status, &self.fields, &self.buf);
        }
        w.body(&self.buf)?;
        w.end()
    }
}

/// A part or page made into `Html`, for `<?raw ?>` elsewhere.
pub fn render_html(f: impl FnOnce(&mut Out<'static>) -> io::Result<()>) -> io::Result<Html> {
    let mut out = Out::memory();
    f(&mut out)?;
    Ok(Html(out.into_string()))
}

/// A wire that keeps what it is sent, for tests.
#[derive(Debug, Default)]
pub struct MemoryWire {
    pub status: u16,
    pub fields: Vec<(String, String)>,
    pub len: Option<u64>,
    pub body: Vec<u8>,
    /// How many times `body` was called with bytes.
    pub pieces: usize,
    pub ended: bool,
    started: bool,
}

impl Wire for MemoryWire {
    fn head(&mut self, status: u16, fields: &[(String, String)], len: Option<u64>) -> io::Result<()> {
        self.status = status;
        self.fields = fields.to_vec();
        self.len = len;
        self.started = true;
        Ok(())
    }
    fn body(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !bytes.is_empty() {
            self.pieces += 1;
        }
        self.body.extend_from_slice(bytes);
        Ok(())
    }
    fn end(&mut self) -> io::Result<()> {
        self.ended = true;
        Ok(())
    }
    fn started(&self) -> bool {
        self.started
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_that_never_ends_is_stopped() {
        let mut o = Out::memory();
        let line = "x".repeat(1 << 20);
        let mut written = 0;
        while o.text(&line).is_ok() {
            written += 1;
            assert!(written < 200, "never stopped");
        }
        assert!(written <= 65, "{written} MiB kept");
    }

    #[test]
    fn only_clean_fields_reach_the_wire() {
        let f = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        let got = clean_fields(&f(&[
            ("X-Ok", "a\r\nSet-Cookie: x=1"),
            ("Bad\r\nSet-Cookie", "x"),
            ("Bad: name", "x"),
            ("Content-Length", "0"),
            ("transfer-encoding", "chunked"),
            ("Connection", "keep-alive"),
            ("", "x"),
            ("ชื่อ", "x"),
        ]));
        assert_eq!(got, f(&[("X-Ok", "aSet-Cookie: x=1")]));
    }

    #[test]
    fn small_pages_have_a_length_large_ones_go_in_pieces() {
        let mut w = MemoryWire::default();
        let mut out = Out::new(&mut w, 200, vec![], false);
        out.text("<p>").unwrap();
        out.value("ไผ่ <b>").unwrap();
        out.finish().unwrap();
        assert_eq!(w.len, Some(w.body.len() as u64));
        assert_eq!(String::from_utf8(w.body.clone()).unwrap(), "<p>ไผ่ &lt;b&gt;");

        let mut w = MemoryWire::default();
        let mut out = Out::new(&mut w, 200, vec![], false);
        for i in 0..10_000 {
            out.text("<tr><td>").unwrap();
            out.value(&i).unwrap();
            out.text("</td></tr>\n").unwrap();
        }
        out.finish().unwrap();
        assert_eq!(w.len, None);
        assert!(w.pieces > 5, "{}", w.pieces); // about 230 KB in pieces of PIECE (32 KB)
        assert!(w.ended);
        assert!(String::from_utf8(w.body).unwrap().ends_with("<tr><td>9999</td></tr>\n"));
    }

    /// `phs_put!` writes the very bytes `value` writes, whatever the type: the short ways for
    /// numbers and strings, `Display` for the rest (an `Html` is escaped too: only `<?raw ?>`
    /// keeps it as it is).
    #[test]
    fn the_short_way_writes_the_same() {
        struct Mine;
        impl fmt::Display for Mine {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("<mine & 'yours'>")
            }
        }
        fn both(f: impl Fn(&mut Out<'static>) -> io::Result<()>, g: impl Fn(&mut Out<'static>) -> io::Result<()>) {
            let (mut a, mut b) = (Out::memory(), Out::memory());
            f(&mut a).unwrap();
            g(&mut b).unwrap();
            let (a, b) = (a.into_string(), b.into_string());
            assert_eq!(a, b);
        }
        macro_rules! same {
            ($($v:expr),*) => {$(
                both(|o| crate::phs_put!(o, ($v)), |o| o.value(&($v)));
            )*};
        }
        same!(0i8, i8::MIN, i8::MAX, u8::MAX, i16::MIN, u16::MAX, i32::MIN, -1i32, u32::MAX, i64::MIN, i64::MAX, u64::MAX);
        same!(isize::MIN, usize::MAX, i128::MIN, i128::MAX, u128::MAX, 0u128, -7i128);
        same!(5, -5, 1_000_000);
        let (n, r) = (42i64, &-42i64);
        same!(n, r, &n, *r);
        let s = String::from("ไผ่ <b> & \"x\" 'y'\0");
        let st: &str = &s;
        same!(s, st, &s, &st, "<i>", "");
        same!(1.5f64, -0.0f32, f64::NAN, 'c', '<', true, Mine, Html::trusted("<b>raw</b>"));
        same!(format_args!("{}<{}", 1, 2), std::path::Path::new("a<b").display());
        // baht() and money(): stack text, the same bytes as their Display
        same!(crate::baht(1234.5), crate::money(-0.5), &crate::baht(0));
        assert_eq!({ let mut o = Out::memory(); crate::phs_put!(&mut o, (crate::baht(1234.5))).unwrap(); o.into_string() }, "1,234.50 บาท");
        // the start of a URL: the same bytes as Out::url, refused schemes included
        macro_rules! same_url {
            ($($v:expr),*) => {$(
                both(|o| crate::phs_put_url!(o, ($v)), |o| o.url(&($v)));
            )*};
        }
        for u in ["/products/7?a=1&b=<2>", "javascript:alert(1)", " JaVaScRiPt:x", "java\tscript:x", "vbscript:x", "data:text/html,x", "https://ไผ่.th/a b", "", "#top", "mailto:a@b"] {
            let owned = u.to_string();
            same_url!(u, &u, owned, &owned);
        }
        same_url!(7, -7i64, u128::MAX, 1.5f64, Mine, crate::money(3));
    }

    #[test]
    fn how_long_an_answer_took() {
        use std::time::Duration;
        assert_eq!(server_timing(Duration::ZERO), "phs;dur=0.000");
        assert_eq!(server_timing(Duration::from_micros(213)), "phs;dur=0.213");
        assert_eq!(server_timing(Duration::from_micros(12_005)), "phs;dur=12.005");
        assert_eq!(server_timing(Duration::from_nanos(999)), "phs;dur=0.000");
        assert_eq!(server_timing(Duration::from_secs(90)), "phs;dur=90000.000");
    }

    #[test]
    fn a_form_sent_elsewhere_carries_no_token() {
        // the audit of 2026-12-12 (v3 HIGH-02): `<form method="post" action="<?= a ?>">` sent the
        // visitor's CSRF token to wherever `a` led; `<button formaction="<?= b ?>">` the same
        let req = crate::Request::get("/");
        let field = |out: Out<'_>| out.into_string().contains("name=\"_csrf\"");
        for here in ["/cart?buy", "?buy", "cart", "", "javascript:alert(1)"] {
            let mut out = Out::memory();
            out.form_action(here).unwrap();
            out.csrf_for_action(&req).unwrap();
            assert!(field(out), "{here} is this site");
        }
        for away in ["https://pay.example/x", "//evil.example", "/\\evil.example", "\\\\evil", " \t//evil", "HTTP://x", "mailto:a@b"] {
            let mut out = Out::memory();
            out.form_action(away).unwrap();
            out.csrf_for_action(&req).unwrap();
            assert!(!field(out), "{away:?} took the token away");
        }
        // only the form's own action counts: a link elsewhere before it, a form after it
        let mut out = Out::memory();
        out.url("https://elsewhere.example").unwrap();
        out.form_action("/here").unwrap();
        out.csrf_for_action(&req).unwrap();
        out.form_action("https://elsewhere.example").unwrap();
        out.csrf_for_action(&req).unwrap();
        out.csrf_for_action(&req).unwrap();
        assert_eq!(out.into_string().matches("name=\"_csrf\"").count(), 2);
        // what the compiler writes now: a get form's action is a plain URL (out.url), only a post
        // form's is remembered, and its field reads it. Get then post (whose action value sat in
        // an `if` that did not run), and post then get: each post form keeps its own token.
        let mut out = Out::memory();
        out.url("https://search.example/").unwrap(); // <form action="<?= away ?>"> (get)
        out.csrf_for_action(&req).unwrap(); // <form method=post action="<?phs if x { ?><?= a ?><?phs } ?>/x">
        out.form_action("/mine").unwrap(); // <form method=post action="<?= a ?>">
        out.csrf_for_action(&req).unwrap();
        out.url("https://search.example/").unwrap(); // a get form after
        out.csrf_for_action(&req).unwrap(); // and a post form again, its action value not run
        assert_eq!(out.into_string().matches("name=\"_csrf\"").count(), 3);
        // Fable's review F-08: `action="<?phs if c { ?><?= base ?><?phs } ?><?= path ?>"`, base
        // elsewhere and path on this site: the second value must not clear what the first said
        let mut out = Out::memory();
        out.form_action("https://pay.example").unwrap();
        out.form_action("/x").unwrap();
        out.csrf_for_action(&req).unwrap();
        assert!(!field(out), "the token went to pay.example");
        let mut out = Out::memory();
        for v in ["https://evil.example/x", "//evil", "/\\evil", "/ok?a=1&b=2", "javascript:x"] {
            out.local_url(v).unwrap();
            out.text("|").unwrap();
        }
        assert_eq!(out.into_string(), "#|#|#|/ok?a=1&amp;b=2|#|");
    }

    #[test]
    fn urls_and_scripts() {
        let mut out = Out::memory();
        out.url("javascript:alert(1)").unwrap();
        out.text("|").unwrap();
        out.url("/p?a=1&b=\"x\"").unwrap();
        out.text("|").unwrap();
        out.script("</script>").unwrap();
        out.text("|").unwrap();
        out.raw(&Html::trusted("<b>ok</b>")).unwrap();
        out.debug(&1).unwrap();
        assert_eq!(out.into_string(), "#|/p?a=1&amp;b=&quot;x&quot;|\"\\u003c\\u002fscript\\u003e\"|<b>ok</b>");
    }

    #[test]
    fn dev_pages_reload_themselves() {
        let mut w = MemoryWire::default();
        let mut out = Out::new(&mut w, 200, vec![], true);
        out.debug(&Some(1)).unwrap();
        out.finish().unwrap();
        let body = String::from_utf8(w.body).unwrap();
        assert!(body.starts_with("Some(1)") && body.contains("/__phs/dev.js"));
    }

    fn html() -> Vec<(String, String)> {
        vec![("Content-Type".to_string(), "text/html; charset=utf-8".to_string())]
    }

    fn signs(body: &str) -> usize {
        body.matches("class=\"phs-sign\"").count()
    }

    #[test]
    fn a_compiled_page_signs_before_its_body_ends() {
        let mut w = MemoryWire::default();
        let mut out = Out::new(&mut w, 200, html(), false);
        out.text("<!doctype html><html lang=\"th\"><body><p>ไผ่</p>").unwrap();
        out.sign().unwrap();
        out.sign().unwrap();
        out.text("</body></html>\n").unwrap();
        out.finish().unwrap();
        let body = String::from_utf8(w.body).unwrap();
        assert_eq!(signs(&body), 1, "{body}");
        assert!(body.contains("<p>ไผ่</p><link rel=\"stylesheet\" href=\"/__phs/sign.css?v=1\"><p class=\"phs-sign\" align=\"center\"><small>หน้านี้ PHS สร้างใน <b>"), "{body}");
        assert!(body.ends_with("</a></small></p>\n</body></html>\n"), "{body}");
        assert_eq!(w.len, Some(body.len() as u64));
    }

    #[test]
    fn a_page_that_never_signs_is_signed_at_its_end() {
        // generated code edited, or a page made in a .rs: PHS signs it all the same
        let mut w = MemoryWire::default();
        let mut out = Out::new(&mut w, 200, html(), false);
        out.text("<!DOCTYPE html><html lang=en><body><p>a</p></body><p>b</p></BODY></html>").unwrap();
        out.finish().unwrap();
        let body = String::from_utf8(w.body).unwrap();
        assert_eq!(signs(&body), 1, "{body}");
        assert!(body.contains("<p>b</p><link") && body.ends_with("</small></p>\n</BODY></html>") && body.contains("made by PHS in"), "{body}");
        // no </body> at all: at the end
        let mut w = MemoryWire::default();
        let mut out = Out::new(&mut w, 404, html(), false);
        out.text("<!doctype html><title>x</title><p>gone").unwrap();
        out.finish().unwrap();
        let body = String::from_utf8(w.body).unwrap();
        assert!(body.ends_with("</small></p>\n") && signs(&body) == 1, "{body}");
    }

    #[test]
    fn fragments_and_other_answers_are_left_alone() {
        let page = |status: u16, fields: Vec<(String, String)>, text: &str, sign: bool| {
            let mut w = MemoryWire::default();
            let mut out = Out::new(&mut w, status, fields, false);
            out.text(text).unwrap();
            if sign {
                out.sign().unwrap();
            }
            out.finish().unwrap();
            String::from_utf8(w.body).unwrap()
        };
        // an htmx or fetch fragment
        assert_eq!(page(200, html(), "<tr><td>1</td></tr>", false), "<tr><td>1</td></tr>");
        // not HTML, or no page to show: even a sign() asked for writes nothing
        let xml = vec![("Content-Type".to_string(), "application/xml".to_string())];
        assert_eq!(page(200, xml, "<html><body></body></html>", true), "<html><body></body></html>");
        for status in [204, 304, 302] {
            assert_eq!(signs(&page(status, html(), "<html><body></body></html>", true)), 0, "{status}");
        }
        let mut download = html();
        download.push(("Content-Disposition".into(), "attachment; filename=\"page.html\"".into()));
        assert_eq!(signs(&page(200, download, "<html><body></body></html>", true)), 0);
        // a part made into Html is never signed (the page it goes into is)
        let part = render_html(|o| {
            o.text("<html><body>x</body></html>")?;
            o.sign()
        })
        .unwrap();
        assert_eq!(part.as_str(), "<html><body>x</body></html>");
    }

    /// A wire that keeps only the last bytes it was sent, as a connection forgets what it sent.
    #[derive(Default)]
    struct Tail {
        tail: Vec<u8>,
        sent: usize,
        started: bool,
        head_len: Option<u64>,
    }
    impl Wire for Tail {
        fn head(&mut self, _: u16, _: &[(String, String)], len: Option<u64>) -> io::Result<()> {
            self.started = true;
            self.head_len = len;
            Ok(())
        }
        fn body(&mut self, b: &[u8]) -> io::Result<()> {
            self.sent += b.len();
            self.tail.extend_from_slice(b);
            let cut = self.tail.len().saturating_sub(4096);
            self.tail.drain(..cut);
            Ok(())
        }
        fn end(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn started(&self) -> bool {
            self.started
        }
    }

    #[test]
    fn a_huge_page_is_sent_as_it_is_made_and_signed_at_its_end() {
        // 20 MB of rows: the page goes out a piece at a time, what is kept never grows, the
        // language is read from the first piece, the signature comes last
        for compiled in [true, false] {
            let mut w = Tail::default();
            let mut out = Out::new(&mut w, 200, html(), false);
            out.text("<!doctype html><html lang=\"en\"><body><table>").unwrap();
            let row = "<tr><td>แถว</td><td>row</td></tr>\n";
            let mut most = 0;
            for _ in 0..(20 << 20) / row.len() {
                out.text(row).unwrap();
                most = most.max(out.buf.capacity());
            }
            out.text("</table>").unwrap();
            if compiled {
                out.sign().unwrap();
            }
            out.text("</body></html>").unwrap();
            out.finish().unwrap();
            assert!(most <= 2 * PIECE, "kept {most} bytes");
            assert!(w.sent > 20 << 20 && w.head_len.is_none());
            let tail = String::from_utf8_lossy(&w.tail);
            assert_eq!(signs(&tail), 1, "{tail}");
            assert!(tail.contains("</table><link") && tail.contains("This page was made by PHS in") && tail.ends_with("</small></p>\n</body></html>"), "{tail}");
        }
    }
}
