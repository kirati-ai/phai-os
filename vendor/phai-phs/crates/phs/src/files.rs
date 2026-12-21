//! Files of `public/`, sent as they are (docs/phs.md 1), never outside it (8).

use std::path::{Path, PathBuf};

/// The media type for a file's name (the common ones of a web site; others are bytes).
pub fn content_type(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "pdf" => "application/pdf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// A file's validator for `ETag`: its length and its time to the nanosecond, so a file changed
/// and put back within the same second is still a new one. Not a hash: reading every file to send
/// a 304 would cost what the 304 saves.
pub fn etag(m: &std::fs::Metadata) -> String {
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    format!("\"{:x}-{:x}\"", m.len(), t)
}

/// Whether an `If-None-Match` names `tag` (a list, `W/` weak ones, or `*`; RFC 9110 13.1.2: a
/// GET compares weakly).
pub fn none_match(header: &str, tag: &str) -> bool {
    header.split(',').map(str::trim).any(|t| t == "*" || t.strip_prefix("W/").unwrap_or(t) == tag)
}

/// How long a browser keeps a file of `public/` without asking: a year, never asked again, when
/// its address carries `?v=` (the site changes `v` with each version: `/site.css?v=<?= BUILD.id ?>`);
/// otherwise it asks each time, and an unchanged file costs a 304 with no body.
pub fn cache_control(query: &str) -> &'static str {
    if query.split('&').any(|kv| kv.split_once('=').is_some_and(|(k, v)| k == "v" && !v.is_empty())) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

/// The file of `public/` a decoded path names, opened, if there is one and it may be sent, with
/// its path (for its type). Refused: a part beginning with `.` (`.env`, `.git`), one Windows reads
/// otherwise (`a:b` streams, `con`, a trailing dot or space), and anything outside `public/`.
///
/// What is sent is the very file opened here: nothing is checked first and opened again later,
/// so a link or a folder put in its place in between leads nowhere (blueprint 6.1, p1). On Linux
/// it is opened with openat2 beneath `public/` (phai-beneath): the kernel refuses `..` and every
/// link on the way and at the end, at the moment of the open. Elsewhere its real place is checked
/// and the handle then checked again against it.
pub fn public_file(public: &Path, path: &str) -> Option<(std::fs::File, PathBuf)> {
    let mut rel = PathBuf::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        if !part_ok(part) {
            return None;
        }
        rel.push(part);
    }
    if rel.as_os_str().is_empty() {
        return None;
    }
    let f = open_beneath(public, &rel)?;
    f.metadata().ok()?.is_file().then(|| (f, public.join(rel)))
}

/// Whether files under `public/` can be served here: on Linux they are opened only with
/// openat2(RESOLVE_BENEATH) (Linux 5.6 and later), never a weaker way; where it is missing (an
/// older kernel, a container's seccomp) every file would be 404 without a word (Fable's review
/// F-10). `Err(why)` then, for the server to say at its start.
pub fn can_serve(root: &Path) -> std::result::Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if !root.join("public").is_dir() {
            return Ok(());
        }
        if let Err(e) = phai_beneath::open(root, Path::new("public"), phai_beneath::How { dir: true, ..phai_beneath::How::READ }) {
            if e.raw_os_error() == Some(38) || e.raw_os_error() == Some(1) {
                return Err(format!(
                    "openat2 ใช้ไม่ได้ ({e}): ไฟล์ใน public/ จะส่งไม่ได้เลย ต้องใช้ Linux 5.6 ขึ้นไป และ seccomp ของ container ต้องยอม openat2 / openat2 is missing ({e}): no file in public/ could be served; Linux 5.6 or later is needed, and a container's seccomp must allow openat2"
                ));
            }
        }
    }
    let _ = root;
    Ok(())
}

#[cfg(target_os = "linux")]
fn open_beneath(public: &Path, rel: &Path) -> Option<std::fs::File> {
    phai_beneath::open(public, rel, phai_beneath::How::READ).ok()
}

#[cfg(not(target_os = "linux"))]
fn open_beneath(public: &Path, rel: &Path) -> Option<std::fs::File> {
    let full = public.join(rel);
    let real = full.canonicalize().ok()?;
    if !real.starts_with(public.canonicalize().ok()?) {
        return None;
    }
    let f = std::fs::File::open(&real).ok()?;
    // the one opened is the one checked: same size and time as the place checked
    let (a, b) = (f.metadata().ok()?, std::fs::metadata(&real).ok()?);
    (a.len() == b.len() && a.modified().ok() == b.modified().ok()).then_some(f)
}

fn part_ok(part: &str) -> bool {
    if part.starts_with('.') || part.ends_with(['.', ' ']) || part.contains([':', '*', '?', '"', '<', '>', '|']) {
        return false;
    }
    // Windows: a short name (`ENV~1` is `.env`) goes around the rule for names with a dot first
    // (Fable's review F-20); a name with `~` and a digit is refused everywhere, so a site behaves
    // the same on Windows and Linux
    if part.as_bytes().windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit()) {
        return false;
    }
    // devices, with or without an extension: CON, PRN, AUX, NUL, COM0-9, LPT0-9 (and ¹²³), CONIN$, CONOUT$
    let stem = part.split('.').next().unwrap_or("").trim_end().to_lowercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    !(matches!(stem.as_str(), "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") || numbered("com") || numbered("lpt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etags_and_how_long_kept() {
        assert!(none_match("\"a\"", "\"a\"") && none_match("W/\"b\" , \"a\"", "\"a\"") && none_match("*", "\"a\"") && none_match("W/\"a\"", "\"a\""));
        assert!(!none_match("\"b\"", "\"a\"") && !none_match("", "\"a\"") && !none_match("a", "\"a\""));
        assert_eq!(cache_control("v=1a2b"), "public, max-age=31536000, immutable");
        assert_eq!(cache_control("lang=en&v=3"), "public, max-age=31536000, immutable");
        for q in ["", "v=", "vv=1", "x=v=1", "lang=en"] {
            assert_eq!(cache_control(q), "no-cache", "{q}");
        }
    }

    #[test]
    fn only_inside_public() {
        let dir = std::env::temp_dir().join(format!("phs-files-{}", std::process::id()));
        let public = dir.join("public");
        std::fs::create_dir_all(public.join("css")).unwrap();
        std::fs::write(public.join("css/site.css"), "p{}").unwrap();
        std::fs::write(public.join("ไผ่.txt"), "x").unwrap();
        std::fs::write(public.join(".env"), "SECRET").unwrap();
        std::fs::write(dir.join("secret.txt"), "no").unwrap();
        assert!(public_file(&public, "/css/site.css").is_some());
        assert!(public_file(&public, "/ไผ่.txt").is_some());
        // Fable's review F-20: short names, every COM and LPT, CONIN$
        for bad in ["/.env", "/css", "/", "/nope.css", "/css/site.css.", "/con.txt", "/site.css:stream", "/css/site.css ", "/ENV~1", "/CSS~1/site.css", "/com5.txt", "/LPT9", "/com0", "/conin$", "/aux .txt"] {
            assert!(public_file(&public, bad).is_none(), "{bad}");
        }
        assert_eq!(content_type(Path::new("a/B.CSS")), "text/css; charset=utf-8");
        // what comes back is the file itself, opened
        let (mut f, p) = public_file(&public, "/css/site.css").unwrap();
        let mut got = String::new();
        std::io::Read::read_to_string(&mut f, &mut got).unwrap();
        assert_eq!((got.as_str(), p.ends_with("site.css")), ("p{}", true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A link in public/ that leads out is never followed; on Linux no link is followed at all.
    #[cfg(unix)]
    #[test]
    fn links_lead_nowhere() {
        let dir = std::env::temp_dir().join(format!("phs-links-{}", std::process::id()));
        let public = dir.join("public");
        std::fs::create_dir_all(public.join("in")).unwrap();
        std::fs::write(dir.join("secret.txt"), "no").unwrap();
        std::fs::write(public.join("in/ok.txt"), "ok").unwrap();
        std::os::unix::fs::symlink(dir.join("secret.txt"), public.join("out.txt")).unwrap();
        std::os::unix::fs::symlink(&dir, public.join("up")).unwrap();
        assert!(public_file(&public, "/out.txt").is_none());
        assert!(public_file(&public, "/up/secret.txt").is_none());
        assert!(public_file(&public, "/in/ok.txt").is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
