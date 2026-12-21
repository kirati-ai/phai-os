//! A site in Thai and English from the same `.phs` files (the owner, 2026-12-13: "1 ไฟล์ 1 หน้า",
//! "สลับภาษาทั้งเว็บ"): `<?t "ไทย" | "English" ?>` for a few words, `<?th ?> ... <?en ?> ... <?/lang ?>`
//! for whole parts. Which language a visitor reads:
//!
//! 1. `?lang=en` (or `th`) on any address: that one, and it is remembered (the cookie `phs_lang`,
//!    `__Host-phs_lang` over HTTPS, for a year), so the whole site changes with one click and a
//!    link in English can be sent to someone;
//! 2. else the cookie;
//! 3. else Thai, first for people (CLAUDE.md).
//!
//! The same address serves both: every link of the site works in either language as it is.
//! Anything else in `lang` or the cookie is Thai, never an error.

use crate::request::Request;

/// The languages, the first the one a visitor reads when nothing says otherwise.
pub const LANGS: &[&str] = &["th", "en"];

/// The cookie that remembers the language.
pub const LANG_COOKIE: &str = "phs_lang";

/// A year: how long the choice is remembered.
const KEEP: u64 = 365 * 24 * 3600;

fn known(s: &str) -> Option<&'static str> {
    LANGS.iter().copied().find(|l| *l == s)
}

impl Request {
    /// The language this answer is in: `"th"` or `"en"`.
    pub fn lang(&self) -> &'static str {
        if let Some(l) = self.query("lang").and_then(known) {
            return l;
        }
        let https = crate::secure::is_https(&self.http);
        self.http.cookie(&crate::secure::cookie_name(LANG_COOKIE, https)).as_deref().and_then(known).unwrap_or(LANGS[0])
    }

    /// The words in the language of this answer: `<?t "ไทย" | "English" ?>` is `req.tr("ไทย", "English")`.
    pub fn tr<'a>(&self, th: &'a str, en: &'a str) -> &'a str {
        if self.lang() == "en" {
            en
        } else {
            th
        }
    }

    /// This page in `lang` (`th` or `en`): its path and query, `lang` set to it, for the button
    /// that changes the language (`<a href="<?= req.lang_href("en") ?>">EN</a>`). The path is the
    /// one asked for, encoded again; a language not known gives the page as it is.
    pub fn lang_href(&self, lang: &str) -> String {
        let mut href = String::new();
        for seg in self.path().split('/').filter(|s| !s.is_empty()) {
            href.push('/');
            href.push_str(&enc(seg));
        }
        if href.is_empty() {
            href.push('/');
        }
        let mut q: Vec<String> = self.http.query_pairs().iter().filter(|(n, _)| n != "lang").map(|(n, v)| format!("{}={}", enc(n), enc(v))).collect();
        if let Some(l) = known(lang) {
            q.push(format!("lang={l}"));
        }
        if !q.is_empty() {
            href.push('?');
            href.push_str(&q.join("&"));
        }
        href
    }
}

/// Percent-encoded but for what a path or query keeps as it is.
fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `?lang=` that says a language other than the cookie's: remembered for the next pages. Called
/// by the server before the page; a page that never asks for the language still keeps the choice.
pub(crate) fn remember(req: &Request) {
    let Some(l) = req.query("lang").and_then(known) else { return };
    let https = crate::secure::is_https(&req.http);
    let name = crate::secure::cookie_name(LANG_COOKIE, https);
    if req.http.cookie(&name).as_deref() == Some(l) {
        return;
    }
    let mut set = req.set.borrow_mut();
    set.retain(|(n, v)| !(n == "Set-Cookie" && v.starts_with(&format!("{name}="))));
    set.push(("Set-Cookie".to_string(), crate::secure::cookie(&name, l, https, Some(KEEP))));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(target: &str, cookie: Option<&str>, https: bool) -> Request {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let mut headers = vec![("host".to_string(), "x".to_string())];
        if let Some(c) = cookie {
            headers.push(("cookie".into(), c.into()));
        }
        if https {
            headers.push(("x-forwarded-proto".into(), "https".into()));
        }
        let http = phai_http::Request { method: "GET".into(), target: target.into(), path: path.into(), query: query.into(), minor: 1, headers, body: Vec::new() };
        let decoded = String::from_utf8(phai_http::url::percent_decode(path.as_bytes())).unwrap();
        Request::new(http, decoded, false)
    }

    fn lang_cookies(r: &Request) -> Vec<String> {
        r.set.borrow().iter().filter(|(n, v)| n == "Set-Cookie" && v.contains("phs_lang=")).map(|(_, v)| v.clone()).collect()
    }

    #[test]
    fn the_language_from_the_address_then_the_cookie_then_thai() {
        assert_eq!(get("/", None, false).lang(), "th");
        assert_eq!(get("/?lang=en", None, false).lang(), "en");
        assert_eq!(get("/", Some("phs_lang=en"), false).lang(), "en");
        // the address wins over the cookie: the button works for someone who chose before
        assert_eq!(get("/?lang=th", Some("phs_lang=en"), false).lang(), "th");
        // anything else is Thai, never an error
        for odd in ["/?lang=fr", "/?lang=", "/?lang=EN", "/?lang=en%00"] {
            assert_eq!(get(odd, None, false).lang(), "th", "{odd}");
        }
        assert_eq!(get("/", Some("phs_lang=<script>"), false).lang(), "th");
        // over HTTPS the cookie is __Host-: a plain one is not read there
        assert_eq!(get("/", Some("__Host-phs_lang=en"), true).lang(), "en");
        assert_eq!(get("/", Some("phs_lang=en"), true).lang(), "th");
        let r = get("/", Some("phs_lang=en"), false);
        assert_eq!((r.tr("ไทย", "English"), get("/", None, false).tr("ไทย", "English")), ("English", "ไทย"));
    }

    #[test]
    fn the_choice_is_remembered_once() {
        let r = get("/manual?lang=en", None, false);
        remember(&r);
        remember(&r);
        let c = lang_cookies(&r);
        assert_eq!(c.len(), 1, "{c:?}");
        assert!(c[0].starts_with("phs_lang=en;") && c[0].contains("Max-Age=31536000") && !c[0].contains("Secure"), "{c:?}");
        let r = get("/?lang=en", None, true);
        remember(&r);
        assert!(lang_cookies(&r)[0].starts_with("__Host-phs_lang=en;") && lang_cookies(&r)[0].contains("Secure"));
        // already so, or nothing asked: no cookie
        for r in [get("/?lang=en", Some("phs_lang=en"), false), get("/", None, false), get("/?lang=fr", None, false)] {
            remember(&r);
            assert!(lang_cookies(&r).is_empty());
        }
    }

    #[test]
    fn the_same_page_in_the_other_language() {
        assert_eq!(get("/", None, false).lang_href("en"), "/?lang=en");
        assert_eq!(get("/manual/install?lang=en", None, false).lang_href("th"), "/manual/install?lang=th");
        // other query values kept, encoded again; the path's Thai encoded
        let r = get("/%E0%B8%A3%E0%B9%89%E0%B8%B2%E0%B8%99?q=%E0%B9%84%E0%B8%9C%E0%B9%88&lang=th&x=a%20b", None, false);
        assert_eq!(r.lang_href("en"), "/%E0%B8%A3%E0%B9%89%E0%B8%B2%E0%B8%99?q=%E0%B9%84%E0%B8%9C%E0%B9%88&x=a%20b&lang=en");
        // what could leave the site or break the attribute never comes out as it is
        let r = get("/a%22b?x=%22%3E%3Cscript%3E", None, false);
        let h = r.lang_href("en");
        assert!(h.starts_with('/') && !h.starts_with("//") && !h.contains(['"', '<', '>', ' ']), "{h}");
        assert_eq!(get("/a", None, false).lang_href("fr"), "/a");
    }
}
