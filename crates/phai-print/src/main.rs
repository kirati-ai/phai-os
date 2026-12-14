//! `phai-print`: printing without CUPS.
//!
//!   phai-print find                 the IPP printers on the LAN (DNS-SD _ipp._tcp)
//!   phai-print info URI             what a printer says about itself (Get-Printer-Attributes)
//!   phai-print test URI [--dpi N]   print the Thai test page (PWG Raster, A4)
//!   phai-print page FILE [--dpi N]  write the Thai test page: FILE.pwg and FILE.png to look at
//!   phai-print send URI FILE [--format MIME] [--name NAME]   print a file, streamed (not held in memory)
//!   phai-print serve [CONFIG]       the office's print server (/etc/phai/print-server.conf)
//!
//! `info`, `test` and `send` take `ipps://` addresses too, and `--user NAME` for a printer that asks
//! for a sign-in (the office's print server with `allow`, พม3); the password comes from
//! PHAI_PRINT_PASSWORD, or is asked for on the terminal. It is sent by ipps:// only.
//! `--admin` (root, on Phai Server): to this machine's own print server as its administrator, by
//! the token in /var/spool/phai-print/admin-token (งานพิมพ์ไผ่'s window prints its test page so).

use phai_print::ipp::{self, Attr, Message};
use std::process::ExitCode;
use std::sync::OnceLock;

/// The administrator's token (--admin), read from the spool.
static ADMIN: OnceLock<Option<String>> = OnceLock::new();

fn ask(uri: &str, m: &Message) -> Result<Message, String> {
    match ADMIN.get().and_then(|t| t.as_deref()) {
        Some(t) => phai_print::send_admin(uri, m, t),
        None => phai_print::send_as(uri, m, sign()),
    }
}

/// The person to sign in as (--user), with the password, asked for once.
static SIGN: OnceLock<Option<(String, String)>> = OnceLock::new();

fn sign() -> Option<(&'static str, &'static str)> {
    SIGN.get().and_then(|s| s.as_ref()).map(|(u, p)| (u.as_str(), p.as_str()))
}

fn password_for(user: &str) -> String {
    if let Ok(p) = std::env::var("PHAI_PRINT_PASSWORD") {
        return p;
    }
    eprint!("password for {user}: ");
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    line.trim_end_matches(['\r', '\n']).to_string()
}

fn fonts() -> Vec<phai_font::Font> {
    // Carried inside the program, as phai-display carries them: Thai is never left to a file
    // that might be missing (OFL fonts, assets/fonts/README.md).
    [&include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf")[..], &include_bytes!("../../../assets/fonts/IBMPlexSansThai-Latin-Regular.ttf")[..]]
        .iter()
        .filter_map(|b| phai_font::Font::parse(b.to_vec()).ok())
        .collect()
}

/// A gray PNG (RFC 2083 / PNG spec: IHDR, IDAT as zlib (RFC 1950) over phai-gzip's DEFLATE, IEND).
fn png(w: u32, h: u32, gray: &[u8]) -> Vec<u8> {
    let chunk = |out: &mut Vec<u8>, kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&phai_gzip_crc(&c).to_be_bytes());
    };
    let mut raw = Vec::with_capacity((w as usize + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0); // filter: none
        raw.extend_from_slice(&gray[y * w as usize..(y + 1) * w as usize]);
    }
    let mut z = vec![0x78, 0x01];
    z.extend(phai_gzip::deflate(&raw));
    let (mut a, mut b) = (1u32, 0u32);
    for x in &raw {
        a = (a + *x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn phai_gzip_crc(b: &[u8]) -> u32 {
    phai_gzip::crc32(b)
}

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dpi: u32 = a.iter().position(|x| x == "--dpi").and_then(|i| a.get(i + 1)).and_then(|d| d.parse().ok()).unwrap_or(300);
    let user = a.iter().position(|x| x == "--user").and_then(|i| a.get(i + 1)).cloned();
    let _ = SIGN.set(user.map(|u| {
        let p = password_for(&u);
        (u, p)
    }));
    if a.iter().any(|x| x == "--admin") {
        let path = std::path::Path::new("/var/spool/phai-print").join("admin-token");
        match std::fs::read_to_string(&path) {
            Ok(t) => {
                let _ = ADMIN.set(Some(t.trim().to_string()));
            }
            Err(e) => {
                eprintln!("phai-print: {}: {e} (is the print server running, and are you root?)", path.display());
                return ExitCode::FAILURE;
            }
        }
    }
    let r = match (a.first().map(String::as_str), a.get(1)) {
        (Some("find"), _) => find(),
        (Some("info"), Some(uri)) => info(uri),
        (Some("test"), Some(uri)) => test(uri, dpi),
        (Some("page"), Some(file)) => page(file, dpi),
        (Some("send"), Some(uri)) => send_file(uri, a.get(2).map(String::as_str).unwrap_or(""), &a),
        (Some("serve"), conf) => serve(conf.map_or(phai_print::server::CONFIG, String::as_str)),
        _ => {
            eprintln!("usage: phai-print find | info URI | test URI [--dpi N] | page FILE [--dpi N] | send URI FILE [--format MIME] [--name NAME] | serve [CONFIG]   (info, test, send: [--user NAME]; info, test: [--admin])");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-print: {e}");
            ExitCode::FAILURE
        }
    }
}

fn the_page(name: &str, dpi: u32) -> Result<phai_print::raster::Page, String> {
    let f = fonts();
    if f.is_empty() {
        return Err("no Thai font (NotoSansThai) found: Thai is drawn right or not at all".into());
    }
    let refs: Vec<&phai_font::Font> = f.iter().collect();
    Ok(phai_print::test_page(dpi, name, &refs))
}

fn page(file: &str, dpi: u32) -> Result<(), String> {
    let p = the_page("(ไฟล์)", dpi)?;
    let doc = phai_print::raster::document(std::slice::from_ref(&p), "iso_a4_210x297mm");
    std::fs::write(format!("{file}.pwg"), &doc).map_err(|e| e.to_string())?;
    std::fs::write(format!("{file}.png"), png(p.width, p.height, &p.gray)).map_err(|e| e.to_string())?;
    println!("{file}.pwg: {} bytes ({}x{} at {dpi} dpi); {file}.png to look at", doc.len(), p.width, p.height);
    Ok(())
}

fn attributes(uri: &str) -> Result<Message, String> {
    let mut m = Message::request(ipp::GET_PRINTER_ATTRIBUTES, 1, uri);
    m.op(Attr::new(ipp::NAME, "requesting-user-name", sign().map_or("phai", |s| s.0).as_bytes()));
    let r = ask(uri, &m)?;
    if !r.ok() {
        return Err(format!("the printer answered status 0x{:04x}", r.code));
    }
    Ok(r)
}

fn info(uri: &str) -> Result<(), String> {
    let r = attributes(uri)?;
    for n in ["printer-make-and-model", "printer-name", "printer-state", "printer-state-reasons", "document-format-supported", "pwg-raster-document-resolution-supported", "pwg-raster-document-type-supported", "media-default", "sides-supported", "ipp-versions-supported"] {
        if let Some(a) = r.attr(n) {
            let v: Vec<String> = a
                .values
                .iter()
                .map(|(t, b)| match *t {
                    ipp::INTEGER | ipp::ENUM if b.len() == 4 => i32::from_be_bytes(b[..4].try_into().unwrap()).to_string(),
                    ipp::RESOLUTION if b.len() == 9 => format!("{}x{}dpi", u32::from_be_bytes(b[..4].try_into().unwrap()), u32::from_be_bytes(b[4..8].try_into().unwrap())),
                    _ => String::from_utf8_lossy(b).into_owned(),
                })
                .collect();
            println!("{n}: {}", v.join(", "));
        }
    }
    Ok(())
}

fn test(uri: &str, dpi: u32) -> Result<(), String> {
    let info = attributes(uri)?;
    let formats = info.attr("document-format-supported").map(|a| a.text()).unwrap_or_default();
    if !formats.iter().any(|f| f == "image/pwg-raster") {
        return Err(format!("the printer takes no PWG Raster (it takes: {})", formats.join(", ")));
    }
    let name = info.attr("printer-make-and-model").and_then(|a| a.text().into_iter().next()).unwrap_or_else(|| uri.to_string());
    let p = the_page(&name, dpi)?;
    let mut m = Message::request(ipp::PRINT_JOB, 2, uri);
    m.op(Attr::new(ipp::NAME, "requesting-user-name", sign().map_or("phai", |s| s.0).as_bytes()))
        .op(Attr::new(ipp::NAME, "job-name", "หน้าทดสอบของไผ่".as_bytes()))
        .op(Attr::new(ipp::MIME, "document-format", b"image/pwg-raster"));
    m.data = phai_print::raster::document(&[p], "iso_a4_210x297mm");
    let r = ask(uri, &m)?;
    if !r.ok() {
        return Err(format!("the printer refused the job: status 0x{:04x}", r.code));
    }
    let id = r.attr("job-id").and_then(|a| a.int()).unwrap_or(0);
    println!("sent to {name}: job {id}");
    Ok(())
}

#[cfg(unix)]
fn find() -> Result<(), String> {
    let found = phai_print::printers::find(std::time::Duration::from_secs(3)).map_err(|e| e.to_string())?;
    if found.is_empty() {
        println!("no IPP printer answered on this network");
    }
    for p in found {
        println!("{}  {}{}", p.name, p.uri, if p.location.is_empty() { String::new() } else { format!("  ({})", p.location) });
    }
    Ok(())
}

#[cfg(not(unix))]
fn find() -> Result<(), String> {
    Err("finding printers uses mDNS on Linux; `info` and `test` take an address here".into())
}

fn serve(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let conf = phai_print::server::Config::parse(&text).map_err(|e| format!("{path}: {e}"))?;
    println!("phai-print: serving {} printer(s) on {}", conf.queues.len(), conf.listen);
    phai_print::server::run(conf).map_err(|e| e.to_string())
}

fn send_file(uri: &str, file: &str, a: &[String]) -> Result<(), String> {
    let opt = |n: &str| a.iter().position(|x| x == n).and_then(|i| a.get(i + 1)).cloned();
    let format = opt("--format").unwrap_or_else(|| if file.ends_with(".pdf") { "application/pdf".into() } else if file.ends_with(".pwg") { "image/pwg-raster".into() } else { "application/octet-stream".into() });
    let name = opt("--name").unwrap_or_else(|| std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mut f = std::fs::File::open(file).map_err(|e| format!("{file}: {e}"))?;
    let size = f.metadata().map_err(|e| e.to_string())?.len();
    let user = sign().map(|s| s.0.to_string()).or_else(|| std::env::var("USER").ok()).unwrap_or_else(|| "phai".into());
    let mut m = Message::request(ipp::PRINT_JOB, 1, uri);
    m.op(Attr::new(ipp::NAME, "requesting-user-name", user.as_bytes())).op(Attr::new(ipp::NAME, "job-name", name.as_bytes())).op(Attr::new(ipp::MIME, "document-format", format.as_bytes()));
    let head = m.to_bytes();
    let t = std::time::Instant::now();
    let r = phai_print::post(uri, sign(), &head, &mut f, head.len() as u64 + size, std::time::Duration::from_secs(120))?;
    let r = ipp::Message::parse(&r.body).map_err(|_| "an IPP answer that does not parse")?;
    if !r.ok() {
        let why = r.attr("status-message").map(|a| a.text().join(" ")).unwrap_or_default();
        return Err(format!("refused: status 0x{:04x} {why}", r.code));
    }
    println!("sent {name} ({size} bytes, {format}) in {:.1} s: job {}", t.elapsed().as_secs_f32(), r.attr("job-id").and_then(|a| a.int()).unwrap_or(0));
    Ok(())
}
