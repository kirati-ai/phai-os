//! A site as a web app (PWA): an icon on the phone's or computer's home screen that opens the site
//! in its own window (the owner, 2026-12-14, of Phai ERP on phs: "บันทึกเป็น icon แบบ pwa ได้ไหม",
//! "เป็นเว็บ app"). `phs web-app DIR` writes the files into the site's `public/`; while
//! `public/manifest.webmanifest` is there, phs puts its link and the worker's start into every page
//! it answers (`inject`), a page written by hand, a `.phs` page or one converted from PHP alike.
//!
//! What it may meet, and what it does:
//! - pages with people's data (a ledger, a list of customers) are never kept on the device: pages
//!   come from the server every time; when the network is gone, a page that says so. Only the
//!   site's own style, script, font and picture files are kept, at most `KEEP` of them (a new
//!   version of a file with `?v=` is a new entry: the oldest go).
//! - `/api/` and anything not GET, or from another site, pass by untouched.
//! - a page that links a manifest already, a page without `</head>`, one the site compressed
//!   itself (`Content-Encoding`), or not 200: unchanged.
//! - a site under a path (`/erp/` behind nginx): not yet; the files are at the site's root.

/// The most files the worker keeps.
pub const KEEP: usize = 300;

/// Where the files go, under the site's folder.
pub const MANIFEST: &str = "public/manifest.webmanifest";

/// What `phs web-app` writes: (path under the site's folder, text). `icon` is a picture in
/// `public/` (`img/logo.svg`); without one phs draws a bamboo mark with the name's first letter.
pub fn files(name: &str, short: &str, color: &str, icon: Option<&str>) -> Vec<(String, String)> {
    let short = if short.trim().is_empty() { name.chars().take(12).collect::<String>() } else { short.trim().to_string() };
    let color = if is_colour(color) { color.to_string() } else { "#12855f".to_string() };
    let mut out = Vec::new();
    let icon = match icon.map(|i| i.trim().trim_start_matches('/')).filter(|i| !i.is_empty()) {
        Some(i) => i.to_string(),
        None => {
            out.push(("public/phs-icon.svg".to_string(), mark(&short, &color)));
            "phs-icon.svg".to_string()
        }
    };
    let kind = match icon.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("jpg" | "jpeg") => "image/jpeg",
        _ => "image/svg+xml",
    };
    let sizes = if kind == "image/svg+xml" { "any" } else { "512x512" };
    out.push((
        MANIFEST.to_string(),
        format!(
            "{{\n  \"name\": {},\n  \"short_name\": {},\n  \"start_url\": \"/\",\n  \"scope\": \"/\",\n  \"display\": \"standalone\",\n  \"background_color\": \"#ffffff\",\n  \"theme_color\": {},\n  \"icons\": [\n    {{ \"src\": {}, \"sizes\": \"{sizes}\", \"type\": \"{kind}\", \"purpose\": \"any\" }}\n  ]\n}}\n",
            json(name),
            json(&short),
            json(&color),
            json(&format!("/{icon}"))
        ),
    ));
    out.push(("public/phs-sw.js".to_string(), worker()));
    out.push(("public/phs-app.js".to_string(), START.to_string()));
    out
}

/// Whether the site is a web app: its manifest is there.
pub fn on(root: &std::path::Path) -> bool {
    root.join(MANIFEST).is_file()
}

/// What goes before `</head>`.
pub const TAGS: &str = "<link rel=\"manifest\" href=\"/manifest.webmanifest\"><script src=\"/phs-app.js\" defer></script>";

/// The manifest's link and the worker's start put into a page, before its `</head>`; a page that
/// links a manifest already, or has no `</head>`, is left as it is. False when unchanged.
pub fn inject(page: &mut Vec<u8>) -> bool {
    let Some(at) = find_ci(page, b"</head") else { return false };
    let head = &page[..at];
    if find_ci(head, b"rel=\"manifest\"").is_some() || find_ci(head, b"rel='manifest'").is_some() || find_ci(head, b"rel=manifest").is_some() {
        return false;
    }
    page.splice(at..at, TAGS.bytes());
    true
}

fn find_ci(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle))
}

/// Starts the worker; a browser without workers, or a page not on HTTPS (nor localhost), goes on
/// as a web site.
const START: &str = "// phs web-app: starts the site's worker (phs-sw.js)\nif (\"serviceWorker\" in navigator) {\n  addEventListener(\"load\", () => navigator.serviceWorker.register(\"/phs-sw.js\", { scope: \"/\" }).catch(() => {}));\n}\n";

fn worker() -> String {
    format!(
        r#"// phs web-app: the site's worker. Pages come from the server every time (they hold people's
// data and are never kept on the device); the site's own style, script, font and picture files are
// kept, shown at once and fetched again behind. Without the network, a page that says so.
const CACHE = "phs-files";
const KEEP = {KEEP};
const FILES = /\.(css|js|mjs|woff2?|ttf|otf|svg|png|jpe?g|webp|gif|ico)$/i;
const OFFLINE = `<!doctype html><html lang="th"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>ไม่มีอินเทอร์เน็ต</title>
<style>body{{font-family:system-ui,sans-serif;display:grid;place-items:center;min-height:90vh;margin:0;color:#1f2d27;text-align:center}}a{{display:inline-block;margin-top:16px;padding:10px 22px;border-radius:10px;background:#12855f;color:#fff;text-decoration:none}}</style></head>
<body><div><h1>ไม่มีอินเทอร์เน็ต</h1><p>ต่อเน็ตแล้วลองอีกครั้ง<br><small>You are offline. Connect and try again.</small></p><a href="">ลองอีกครั้ง / Retry</a></div></body></html>`;
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => {{
  e.waitUntil(caches.keys().then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k)))).then(() => self.clients.claim()));
}});
async function keep(req, res) {{
  const c = await caches.open(CACHE);
  await c.put(req, res);
  const keys = await c.keys();
  for (const k of keys.slice(0, Math.max(0, keys.length - KEEP))) await c.delete(k);
}}
self.addEventListener("fetch", (e) => {{
  const req = e.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== location.origin || url.pathname.startsWith("/api/")) return;
  if (req.mode === "navigate") {{
    e.respondWith(fetch(req).catch(() => new Response(OFFLINE, {{ headers: {{ "Content-Type": "text/html; charset=utf-8" }} }})));
    return;
  }}
  if (!FILES.test(url.pathname)) return;
  e.respondWith(caches.match(req).then((kept) => {{
    const fresh = fetch(req).then((res) => {{
      if (res.ok && res.type === "basic") keep(req, res.clone()).catch(() => {{}});
      return res;
    }});
    if (kept) {{
      e.waitUntil(fresh.catch(() => {{}}));
      return kept;
    }}
    return fresh;
  }}));
}});
"#
    )
}

/// A bamboo mark with the first letter of the name, for a site without an icon of its own.
fn mark(short: &str, color: &str) -> String {
    let first: String = short.chars().find(|c| !c.is_whitespace()).map(|c| c.to_string()).unwrap_or_else(|| "ไ".into());
    let first = first.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 512 512\"><rect width=\"512\" height=\"512\" rx=\"112\" fill=\"{color}\"/>\
<path d=\"M372 64v384M372 176h-8M372 300h-8\" stroke=\"#ffffff\" stroke-opacity=\".35\" stroke-width=\"28\" stroke-linecap=\"round\"/>\
<text x=\"226\" y=\"330\" font-family=\"system-ui, sans-serif\" font-size=\"240\" font-weight=\"700\" fill=\"#ffffff\" text-anchor=\"middle\">{first}</text></svg>\n"
    )
}

fn is_colour(c: &str) -> bool {
    let h = c.strip_prefix('#').unwrap_or("");
    (h.len() == 3 || h.len() == 6) && h.bytes().all(|b| b.is_ascii_hexdigit())
}

fn json(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gets_the_link_once() {
        let mut p = b"<html><HEAD><title>x</title></Head><body>y</body></html>".to_vec();
        assert!(inject(&mut p));
        let s = String::from_utf8(p.clone()).unwrap();
        assert_eq!(s, format!("<html><HEAD><title>x</title>{TAGS}</Head><body>y</body></html>"));
        assert!(!inject(&mut p), "linked already: unchanged");
        let mut own = b"<head><link rel='manifest' href='/m.json'></head>".to_vec();
        assert!(!inject(&mut own), "the site's own manifest stays");
        let mut none = b"<p>part of a page</p>".to_vec();
        assert!(!inject(&mut none));
        assert_eq!(none, b"<p>part of a page</p>");
        let mut empty = Vec::new();
        assert!(!inject(&mut empty));
    }

    #[test]
    fn the_files_say_the_name_and_icon() {
        let f = files("บัญชีไผ่ · Phai ERP", "บัญชีไผ่", "#12855f", Some("/img/logo.svg"));
        let m = &f.iter().find(|(p, _)| p == MANIFEST).unwrap().1;
        assert!(m.contains("\"name\": \"บัญชีไผ่ · Phai ERP\"") && m.contains("\"src\": \"/img/logo.svg\"") && m.contains("\"sizes\": \"any\""), "{m}");
        assert!(!f.iter().any(|(p, _)| p == "public/phs-icon.svg"));
        let f = files("A \"quoted\" name", "", "red", None);
        let m = &f.iter().find(|(p, _)| p == MANIFEST).unwrap().1;
        assert!(m.contains("\"A \\\"quoted\\\" name\"") && m.contains("#12855f") && m.contains("/phs-icon.svg"), "{m}");
        let icon = &f.iter().find(|(p, _)| p == "public/phs-icon.svg").unwrap().1;
        assert!(icon.contains(">A</text>"));
        let sw = &f.iter().find(|(p, _)| p == "public/phs-sw.js").unwrap().1;
        assert!(sw.contains("req.mode === \"navigate\"") && sw.contains("const KEEP = 300;"));
        // a png says its size
        let f = files("x", "", "#000", Some("icon.png"));
        assert!(f.iter().any(|(p, t)| p == MANIFEST && t.contains("\"512x512\"") && t.contains("image/png")));
    }
}
