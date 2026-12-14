//! `phai-print`: printing without CUPS.
//!
//!   phai-print find                 the IPP printers on the LAN (DNS-SD _ipp._tcp)
//!   phai-print info URI             what a printer says about itself (Get-Printer-Attributes)
//!   phai-print test URI [--dpi N]   print the Thai test page (PWG Raster, A4)
//!   phai-print page FILE [--dpi N]  write the Thai test page: FILE.pwg and FILE.png to look at
//!   phai-print serve [CONFIG]       the office's print server (/etc/phai/print-server.conf)

use phai_print::ipp::{self, Attr, Message};
use std::process::ExitCode;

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
    let r = match (a.first().map(String::as_str), a.get(1)) {
        (Some("find"), _) => find(),
        (Some("info"), Some(uri)) => info(uri),
        (Some("test"), Some(uri)) => test(uri, dpi),
        (Some("page"), Some(file)) => page(file, dpi),
        (Some("serve"), conf) => serve(conf.map_or(phai_print::server::CONFIG, String::as_str)),
        _ => {
            eprintln!("usage: phai-print find | info URI | test URI [--dpi N] | page FILE [--dpi N] | serve [CONFIG]");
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
    m.op(Attr::new(ipp::NAME, "requesting-user-name", b"phai"));
    let r = phai_print::send(uri, &m)?;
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
    m.op(Attr::new(ipp::NAME, "requesting-user-name", b"phai"))
        .op(Attr::new(ipp::NAME, "job-name", "หน้าทดสอบของไผ่".as_bytes()))
        .op(Attr::new(ipp::MIME, "document-format", b"image/pwg-raster"));
    m.data = phai_print::raster::document(&[p], "iso_a4_210x297mm");
    let r = phai_print::send(uri, &m)?;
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
