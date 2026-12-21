//! PHS's signature (crates/phs/src/sign.rs) on a site run for real: on by default, on every whole
//! page, once, with its real time, in the page's language; never on JSON, files, redirects, HEAD,
//! 304, downloads or fragments. A site that switched it off (`[package.metadata.phs] signature =
//! false`) runs with none on any page; only a site compiled by a PHS of another scheme is refused.

use phs::sign::Seal;
use phs::{Answer, Config, Reply, Request, Result, Route, Seg, Site};

static ROUTES: &[Route] = &[
    Route { segs: &[], file: "pages/index.phs", open: false },
    Route { segs: &[Seg::Lit("en")], file: "pages/en.phs", open: false },
    Route { segs: &[Seg::Lit("frag")], file: "pages/frag.phs", open: false },
    Route { segs: &[Seg::Lit("json")], file: "pages/json.rs", open: false },
    Route { segs: &[Seg::Lit("go")], file: "pages/go.rs", open: false },
    Route { segs: &[Seg::Lit("csp")], file: "pages/csp.phs", open: false },
    Route { segs: &[Seg::Lit("code")], file: "pages/code.rs", open: false },
    Route { segs: &[Seg::Lit("big")], file: "pages/big.phs", open: false },
    Route { segs: &[Seg::Lit("hx")], file: "pages/hx.phs", open: false },
    Route { segs: &[Seg::Lit("two")], file: "pages/two.phs", open: false },
    Route { segs: &[Seg::Lit("download")], file: "pages/download.rs", open: false },
    Route { segs: &[Seg::Lit("slow")], file: "pages/slow.phs", open: false },
];

/// A page as phs-compile writes one: the signature just before `</body>`.
fn compiled(out: &mut phs::Out<'_>, lang: &str, body: &str) -> std::io::Result<()> {
    out.text(&format!("<!doctype html>\n<html lang=\"{lang}\">\n<head><title>t</title></head>\n<body>\n{body}\n"))?;
    out.sign()?;
    out.text("</body>\n</html>\n")
}

fn call(i: usize, req: &mut Request, _db: &(), ans: &mut Answer) -> Result<()> {
    match i {
        0 => ans.page(200, |out| compiled(out, "th", "<h1>ร้านไผ่</h1>")),
        // a page whose generated code lost its out.sign(): the runtime signs it
        1 => ans.page(200, |out| out.text("<!DOCTYPE html><html lang=\"en\"><body><h1>Shop</h1></body></html>")),
        2 => ans.page(200, |out| out.text("<li>one</li><li>two</li>")),
        3 => ans.reply(Reply::json(&vec![1, 2, 3])),
        4 => ans.reply(Reply::redirect("/")),
        5 => {
            req.set_header("Content-Security-Policy", "default-src 'none'; style-src 'self'; img-src 'self'");
            ans.page(200, |out| compiled(out, "th", "<p>strict</p>"))
        }
        6 => ans.reply(Reply::html("<!doctype html><html lang=en><body><p>made in code</p></body></html>")),
        7 => ans.page(200, |out| {
            out.text("<!doctype html><html lang=\"th\"><body><table>\n")?;
            for n in 0..400_000u32 {
                out.text("<tr><td>")?;
                out.value(&n)?;
                out.text("</td><td>แถวของตาราง</td></tr>\n")?;
            }
            out.text("</table>\n")?;
            out.sign()?;
            out.text("</body></html>\n")
        }),
        8 => {
            // htmx asks for a part of the page: the part alone, no signature; else the whole page
            if req.header("hx-request").is_some() {
                ans.page(200, |out| out.text("<tr><td>new row</td></tr>"))
            } else {
                ans.page(200, |out| compiled(out, "th", "<table></table>"))
            }
        }
        9 => ans.page(200, |out| out.text("<html><body><p>a</p></body><p>b</p></body></html>")),
        10 => ans.reply(Reply::html("<!doctype html><html><body>saved</body></html>").with("Content-Disposition", "attachment; filename=\"page.html\"")),
        11 => {
            std::thread::sleep(std::time::Duration::from_millis(30));
            ans.page(200, |out| compiled(out, "en", "<p>slow</p>"))
        }
        _ => Err(phs::not_found()),
    }
}

fn root() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("phs-sign-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("public")).unwrap();
    std::fs::write(dir.join("public/static.html"), "<!doctype html><html><body><p>a file as it is</p></body></html>").unwrap();
    dir
}

fn start() -> (phs::Server, String) {
    start_with(Seal::CODE)
}

fn start_with(seal: Seal) -> (phs::Server, String) {
    let site = Site { name: "sign", routes: ROUTES, call, open_db: || Ok(()), sign: seal };
    let cfg = Config { listen: "127.0.0.1:0".into(), root: root(), ..Config::default() };
    let s = phs::serve(site, cfg).unwrap();
    let addr = s.addr.to_string();
    (s, addr)
}

fn text(r: &phai_http::Response) -> String {
    String::from_utf8(r.body.clone()).unwrap()
}

fn signs(body: &str) -> usize {
    body.matches("class=\"phs-sign\"").count()
}

/// The milliseconds the line says.
fn said_ms(body: &str) -> f64 {
    let at = body.find("class=\"phs-sign\"").unwrap();
    let b = &body[at..];
    let from = b.find("<b>").unwrap() + 3;
    let to = b.find("</b>").unwrap();
    b[from..to].parse().unwrap()
}

#[test]
fn every_whole_page_is_signed_once_in_its_language() {
    let (s, a) = start();
    let r = phai_http::get(&a, "/").unwrap();
    let body = text(&r);
    assert_eq!(signs(&body), 1, "{body}");
    assert!(body.contains("<h1>ร้านไผ่</h1>\n<link rel=\"stylesheet\" href=\"/__phs/sign.css?v=1\"><p class=\"phs-sign\" align=\"center\"><small>หน้านี้ PHS สร้างใน <b>"), "{body}");
    assert!(body.contains("</b> มิลลิวินาที · <a href=\"https://phai-phs.monrak.net/speed?ms=") && body.contains("&amp;lang=th\" target=\"_blank\" rel=\"noopener\">วัดอย่างไร</a></small></p>\n</body>\n</html>\n"), "{body}");
    // the length is the page's with the line in it
    assert_eq!(r.header("content-length").and_then(|v| v.parse::<usize>().ok()), Some(r.body.len()));
    // no version, nothing else of PHS told
    assert!(!body.contains(env!("CARGO_PKG_VERSION")));

    let body = text(&phai_http::get(&a, "/en").unwrap());
    assert_eq!(signs(&body), 1, "{body}");
    assert!(body.contains("<h1>Shop</h1><link") && body.contains("This page was made by PHS in <b>") && body.contains("</b> ms · <a href=\"https://phai-phs.monrak.net/speed?ms=") && body.contains("&amp;lang=en\" target=\"_blank\" rel=\"noopener\">how it is measured</a></small></p>\n</body></html>"), "{body}");

    // a whole page made in code, and phs's own 404
    let body = text(&phai_http::get(&a, "/code").unwrap());
    assert_eq!(signs(&body), 1, "{body}");
    assert!(body.contains("<p>made in code</p><link") && body.contains("made by PHS"), "{body}");
    let r = phai_http::get(&a, "/no/such/page").unwrap();
    assert_eq!((r.status, signs(&text(&r))), (404, 1), "{}", text(&r));
    assert!(text(&r).contains("<p>Not found.</p><link") && text(&r).contains("หน้านี้ PHS"));

    // several </body>: before the last
    let body = text(&phai_http::get(&a, "/two").unwrap());
    assert!(body.contains("<p>b</p><link") && signs(&body) == 1, "{body}");
    s.stop();
}

#[test]
fn the_time_is_the_page_s_own() {
    let (s, a) = start();
    // a page that takes 30 ms says at least 30 ms, and not much more than it took to come back
    let t = std::time::Instant::now();
    let r = phai_http::get(&a, "/slow").unwrap();
    let whole = t.elapsed().as_secs_f64() * 1000.0;
    let said = said_ms(&text(&r));
    assert!(said >= 30.0 && said <= whole, "said {said} ms, the answer took {whole} ms");
    // and what Server-Timing says is no less (counted a little later, as the head goes out)
    let fast = said_ms(&text(&phai_http::get(&a, "/").unwrap()));
    assert!(fast < 30.0, "{fast}");
    s.stop();
}

#[test]
fn nothing_but_whole_pages_take_it() {
    let (s, a) = start();
    assert_eq!(text(&phai_http::get(&a, "/frag").unwrap()), "<li>one</li><li>two</li>");
    assert_eq!(text(&phai_http::get(&a, "/json").unwrap()), "[1,2,3]");
    let r = phai_http::get(&a, "/go").unwrap();
    assert_eq!((r.status, r.body.len()), (303, 0));
    let r = phai_http::get(&a, "/download").unwrap();
    assert_eq!(text(&r), "<!doctype html><html><body>saved</body></html>");
    // a file of public/ is sent as the file it is, and asked again it is 304 with no body
    let r = phai_http::get(&a, "/static.html").unwrap();
    assert_eq!(text(&r), "<!doctype html><html><body><p>a file as it is</p></body></html>");
    let tag = r.header("etag").unwrap().to_string();
    let r = phai_http::send(&a, "GET", "/static.html", &[("If-None-Match", &tag)], &[]).unwrap();
    assert_eq!((r.status, r.body.len()), (304, 0));
    // HEAD: the head alone
    let r = phai_http::send(&a, "HEAD", "/", &[], &[]).unwrap();
    assert_eq!((r.status, r.body.len()), (200, 0));
    // htmx's part of a page: none; the whole page it came from (hx-boost swaps in a whole page): one
    let r = phai_http::send(&a, "GET", "/hx", &[("HX-Request", "true")], &[]).unwrap();
    assert_eq!(text(&r), "<tr><td>new row</td></tr>");
    let r = phai_http::send(&a, "GET", "/hx", &[("HX-Request", "true"), ("HX-Boosted", "true"), ("Sec-Fetch-Dest", "empty")], &[]);
    assert_eq!(signs(&text(&r.unwrap())), 0, "a boosted request to a part answers the part");
    assert_eq!(signs(&text(&phai_http::get(&a, "/hx").unwrap())), 1);
    s.stop();
}

#[test]
fn a_strict_policy_still_shows_it() {
    let (s, a) = start();
    let r = phai_http::get(&a, "/csp").unwrap();
    let csp = r.header("content-security-policy").unwrap().to_string();
    assert!(csp.contains("style-src 'self'") && !csp.contains("unsafe-inline"), "{csp}");
    let body = text(&r);
    assert_eq!(signs(&body), 1);
    // nothing in the line needs more than style-src 'self': no style attribute, no <style>, no script
    let line = &body[body.find("<link rel=\"stylesheet\" href=\"/__phs/sign.css").unwrap()..body.find("</body>").unwrap()];
    assert!(!line.contains("style=") && !line.contains("<style") && !line.contains("<script") && !line.contains("javascript:"), "{line}");
    // its look comes from this site itself, a stylesheet that stays a year in the cache
    let css = phai_http::get(&a, "/__phs/sign.css?v=1").unwrap();
    assert_eq!(css.status, 200);
    assert_eq!(css.header("content-type"), Some("text/css; charset=utf-8"));
    assert!(css.header("cache-control").is_some_and(|c| c.contains("immutable")));
    let rules = text(&css);
    assert!(rules.contains(".phs-sign{") && rules.contains("text-align:center") && rules.contains("opacity:") && rules.contains("font-size:.8rem"));
    // quiet: it never floats over the page, nor sets colours of its own (the site's theme shows)
    assert!(rules.contains("position:static") && !rules.contains("position:fixed") && !rules.contains("color:"), "{rules}");
    assert_eq!(phai_http::send(&a, "HEAD", "/__phs/sign.css", &[], &[]).unwrap().status, 200);
    s.stop();
}

#[test]
fn a_huge_page_is_signed_at_its_end() {
    let (s, a) = start();
    let r = phai_http::get(&a, "/big").unwrap();
    assert_eq!(r.header("transfer-encoding"), Some("chunked"));
    let body = text(&r);
    assert!(body.len() > 15_000_000, "{}", body.len());
    assert_eq!(signs(&body), 1);
    assert!(body.ends_with("</small></p>\n</body></html>\n") && body.contains("<tr><td>399999</td>"), "{}", &body[body.len() - 400..]);
    s.stop();
}

#[test]
fn a_site_that_switched_it_off_runs_without_it() {
    // as phs-compile writes it for `signature = false`: pages counted, none signed, off
    let (s, a) = start_with(Seal { scheme: phs::sign::SCHEME, documents: 12, signed: 0, on: false });
    // compiled pages (their out.sign() writes nothing), a page that never signs, a page made in
    // code, a huge one, a strict policy, phs's own 404: the page as the site wrote it
    for path in ["/", "/en", "/code", "/csp", "/two", "/slow", "/hx", "/no/such/page"] {
        let r = phai_http::get(&a, path).unwrap();
        let body = text(&r);
        assert_eq!(signs(&body), 0, "{path}: {body}");
        assert!(!body.contains("/__phs/sign.css") && !body.contains("PHS สร้างใน") && !body.contains("made by PHS"), "{path}: {body}");
        assert_eq!(r.header("content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(r.body.len()), r.body.len(), "{path}");
    }
    let body = text(&phai_http::get(&a, "/").unwrap());
    assert!(body.contains("<h1>ร้านไผ่</h1>\n</body>\n</html>\n"), "{body}");
    let body = text(&phai_http::get(&a, "/big").unwrap());
    assert!(signs(&body) == 0 && body.ends_with("</table>\n</body></html>\n"), "{}", &body[body.len() - 200..]);
    s.stop();
}

#[test]
fn only_another_scheme_is_refused() {
    let refused = |seal: Seal| {
        let site = Site { name: "seal", routes: ROUTES, call, open_db: || Ok(()), sign: seal };
        match phs::serve(site, Config { listen: "127.0.0.1:0".into(), root: root(), ..Config::default() }) {
            Ok(s) => {
                s.stop();
                None
            }
            Err(e) => Some(e.to_string()),
        }
    };
    let why = refused(Seal { scheme: phs::sign::SCHEME + 1, documents: 5, signed: 5, on: true }).expect("another scheme is refused");
    assert!(why.contains("phs build") && why.contains("ไม่ตรงกับตัวที่รันอยู่"), "{why}");
    assert!(!why.to_lowercase().contains("licen") && !why.contains("ใบอนุญาต"), "not a licence matter: {why}");
    // pages without out.sign() are served: on, the runtime signs them; off, there is none
    assert!(refused(Seal { scheme: phs::sign::SCHEME, documents: 5, signed: 4, on: true }).is_none());
    assert!(refused(Seal { scheme: phs::sign::SCHEME, documents: 5, signed: 0, on: false }).is_none());
    assert!(refused(Seal::OFF).is_none() && refused(Seal::CODE).is_none());
}
