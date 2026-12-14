//! `phai-print`: printing without CUPS (docs/blueprint.md 2.8, ร8).
//!
//! - [`ipp`]: IPP messages (RFC 8010) and the operations Phai uses (RFC 8011):
//!   Get-Printer-Attributes, Validate-Job, Print-Job.
//! - [`raster`]: PWG Raster (PWG 5102.4), the format every IPP Everywhere printer takes.
//! - [`test_page`]: a Thai test page, drawn with phai-font (Thai shaped right, or not at all).
//! - Printers are found on the LAN by DNS-SD (`_ipp._tcp`, RFC 6763) through phai-discover.
//! - [`server`] and [`spool`]: the office's print server (blueprint 10.2, พม1): IPP's receiving side,
//!   jobs kept on the disk and passed on to the real printers.

pub mod ipp;
pub mod printers;
pub mod raster;
pub mod access;
pub mod server;
pub mod spool;

use raster::Page;

/// A printer's address taken apart: host:port for HTTP, and the resource path.
pub fn split_uri(uri: &str) -> Option<(String, String)> {
    let rest = uri.strip_prefix("ipp://").or_else(|| uri.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/ipp/print".into()));
    // a zone in a URI is written %25 (RFC 6874 2); phai-http takes it as a plain %
    let host = host.replace("%25", "%");
    let host = if host.contains(':') && !host.starts_with('[') || host.contains("]:") { host } else { format!("{host}:631") };
    Some((host, path))
}

/// The address of a printer found by DNS-SD: `host` is its IPv4 address, its IPv6 address (with
/// `%ZONE` when link-local) or its name; `port` from its SRV record (631 left out); the resource path
/// from its TXT `rp` (PWG 5100.14 / Bonjour Printing: `rp=ipp/print`), `/ipp/print` when it gives none.
pub fn uri_for(host: &str, port: u16, txt: &[String]) -> String {
    let host = if host.contains(':') { format!("[{}]", host.replacen('%', "%25", 1)) } else { host.to_string() };
    let port = if port == 631 || port == 0 { String::new() } else { format!(":{port}") };
    let rp = txt.iter().find_map(|t| t.strip_prefix("rp=")).map(|r| r.trim_start_matches('/')).filter(|r| !r.is_empty() && !r.contains(['?', '#', ' '])).unwrap_or("ipp/print");
    format!("ipp://{host}{port}/{rp}")
}

/// An IPP request sent over HTTP (RFC 8010 4: POST, Content-Type application/ipp), its answer.
/// `ipps://` too (RFC 7472), with no sign-in.
pub fn send(uri: &str, m: &ipp::Message) -> Result<ipp::Message, String> {
    send_as(uri, m, None)
}

/// [`send`] as the person `sign` (name, password) when the printer asks for a sign-in (พม3).
pub fn send_as(uri: &str, m: &ipp::Message, sign: Option<(&str, &str)>) -> Result<ipp::Message, String> {
    let b = m.to_bytes();
    let r = post(uri, sign, &b, &mut std::io::empty(), b.len() as u64, std::time::Duration::from_secs(60))?;
    ipp::Message::parse(&r.body).map_err(|_| "an IPP answer that does not parse".into())
}

/// [`send`] to this machine's own print server as its administrator (the token in its spool's
/// `admin-token`, [`server::Config::admin_token`]): only to `ipp://` on 127.0.0.1, ::1 or localhost.
pub fn send_admin(uri: &str, m: &ipp::Message, token: &str) -> Result<ipp::Message, String> {
    let (host, path) = split_uri(uri).ok_or("not an ipp:// address")?;
    let h = host.rsplit_once(':').map_or(host.as_str(), |(h, _)| h);
    if !matches!(h, "127.0.0.1" | "[::1]" | "localhost") {
        return Err("the administrator's token goes to this machine's own print server only".into());
    }
    let r = phai_http::send(&host, "POST", &path, &[("Content-Type", "application/ipp"), ("Authorization", &format!("Bearer {}", token.trim()))], &m.to_bytes()).map_err(|e| format!("{e:?}"))?;
    if r.status != 200 {
        return Err(format!("HTTP {}", r.status));
    }
    ipp::Message::parse(&r.body).map_err(|_| "an IPP answer that does not parse".into())
}

/// A printer's address taken apart as [`split_uri`] does, `ipps://` too: (host:port, path, TLS).
pub fn split_any(uri: &str) -> Option<(String, String, bool)> {
    match uri.strip_prefix("ipps://") {
        Some(rest) => split_uri(&format!("ipp://{rest}")).map(|(h, p)| (h, p, true)),
        None => split_uri(uri).map(|(h, p)| (h, p, false)),
    }
}

/// A refusal made plain (บร4): the office's printer ended the connection over this machine's
/// certificate (TLS alerts 44 and 45 of RFC 8446 6.2).
fn refused(e: String) -> String {
    if e.contains("Alert(2, 44)") || e.contains("TLS alert 44 ") {
        format!("ipps: the office revoked this machine's certificate (it left the office or was removed); join the office again ({e})")
    } else if e.contains("Alert(2, 45)") || e.contains("TLS alert 45 ") {
        format!("ipps: this machine's certificate from the office is out of date; phaid takes a new one daily ({e})")
    } else {
        e
    }
}

/// The authorities an `ipps://` printer's certificate is checked against: the system's, and the
/// office's own (`/etc/phai/tls/ca.der`, on Phai Server and on the machines that joined its office).
fn roots() -> Vec<phai_tls::cert::Cert> {
    // the system's, this machine's authority and, on a Desktop that joined, the office's (บร3)
    phai_tls::cert::office_roots()
}

/// One IPP request to `uri`: `head` (the message without its document) then `len - head.len()`
/// bytes of `rest`, streamed. A password is sent by `ipps://` only, checked against [`roots`];
/// HTTP's refusals are said in words (401: sign in, 403: not allowed, 426: ipps only).
pub fn post(uri: &str, sign: Option<(&str, &str)>, head: &[u8], rest: &mut dyn std::io::Read, len: u64, wait: std::time::Duration) -> Result<phai_http::Response, String> {
    use std::io::{BufReader, Read, Write};
    let (host, path, tls) = split_any(uri).ok_or("not an ipp:// or ipps:// address")?;
    let r = if !tls {
        if sign.is_some() {
            return Err("a password is sent to an ipps:// address only".into());
        }
        phai_http::send_from(&host, &path, &[("Content-Type", "application/ipp")], head, rest, len, wait).map_err(|e| format!("{e:?}"))?
    } else {
        use std::net::ToSocketAddrs;
        let addrs: Vec<_> = host.to_socket_addrs().map_err(|e| format!("{host}: {e}"))?.collect();
        let c = addrs.iter().find_map(|a| std::net::TcpStream::connect_timeout(a, std::time::Duration::from_secs(10)).ok()).ok_or(format!("{host}: no answer"))?;
        c.set_read_timeout(Some(wait)).map_err(|e| e.to_string())?;
        c.set_write_timeout(Some(wait)).map_err(|e| e.to_string())?;
        // the name the certificate is checked against: the host without its port and brackets
        let name = host.rsplit_once(':').map_or(host.as_str(), |(h, _)| h).trim_start_matches('[').trim_end_matches(']');
        let name = name.split('%').next().unwrap_or(name);
        // บร4: the machine's certificate shown when the office's printer asks (a Desktop that joined)
        let t = match phai_tls::cert::machine_identity() {
            Some(id) => phai_tls::Tls::connect_as(c, name, phai_tls::Verify::Roots(roots()), &[], &id),
            None => phai_tls::Tls::connect(c, name, phai_tls::Verify::Roots(roots())),
        };
        let mut t = t.map_err(|e| format!("ipps: {e:?} (is the office's authority trusted here? {} or, on a Desktop, {} from joining the office)", phai_tls::cert::OWN_CA, phai_tls::cert::OFFICE_CA))?;
        let mut h = format!("POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/ipp\r\nContent-Length: {len}\r\nConnection: close\r\n");
        if let Some((u, p)) = sign {
            h += &format!("Authorization: Basic {}\r\n", base64(format!("{u}:{p}").as_bytes()));
        }
        h += "\r\n";
        t.write_all(h.as_bytes()).and_then(|_| t.write_all(head)).map_err(|e| e.to_string())?;
        let more = len.saturating_sub(head.len() as u64);
        let n = std::io::copy(&mut rest.take(more), &mut t).map_err(|e| e.to_string())?;
        if n != more {
            return Err(format!("the document ended after {n} of {more} bytes"));
        }
        t.flush().map_err(|e| e.to_string())?;
        phai_http::read_response(&mut BufReader::new(t), false).map_err(|e| refused(format!("{e:?}")))?
    };
    match r.status {
        200 => Ok(r),
        401 => Err(if sign.is_some() { "the name or the password is wrong (HTTP 401)" } else { "this printer asks for a sign-in: --user NAME (HTTP 401)" }.into()),
        403 => Err("signed in, but not allowed to print here (HTTP 403)".into()),
        426 => Err("this printer takes ipps:// only (HTTP 426)".into()),
        s => Err(format!("HTTP {s}")),
    }
}

/// RFC 4648 4's base64, for Basic's name and password.
fn base64(b: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// A4 at `dpi` with the Thai test page drawn on it.
pub fn test_page(dpi: u32, printer: &str, fonts: &[&phai_font::Font]) -> Page {
    test_page_on(dpi, printer, fonts, (2100, 2970))
}

/// The Thai test page on a paper of `size` tenths of a millimetre (the printer's chosen paper:
/// a page of another size may wait for paper that is not in it).
pub fn test_page_on(dpi: u32, printer: &str, fonts: &[&phai_font::Font], size: (u32, u32)) -> Page {
    let w = size.0.clamp(500, 5000) * dpi / 254;
    let h = size.1.clamp(500, 5000) * dpi / 254;
    let mut p = Page::white(w, h, dpi);
    let mut cache = phai_font::shape::Cache::default();
    let px = |pt: f32| pt * dpi as f32 / 72.0;
    let margin = (dpi as f32 * 0.8) as i32;
    let lines: [(&str, f32); 8] = [
        ("หน้าทดสอบของไผ่", 28.0),
        ("Phai test page", 14.0),
        ("พิมพ์จากระบบปฏิบัติการไผ่ ด้วย IPP (RFC 8010/8011) และ PWG Raster", 12.0),
        ("ภาษาไทย: สระบน สระล่าง วรรณยุกต์ซ้อน ปู่ ปี่ ผู้ ฟ้ำ น้ำ กำ ก่ำ ญู ฐู ฎุ", 14.0),
        ("เป็นมนุษย์สุดประเสริฐเลิศคุณค่า กว่าบรรดาฝูงสัตว์เดรัจฉาน", 14.0),
        ("ตัวเลขไทย ๐๑๒๓๔๕๖๗๘๙ และ 0123456789", 14.0),
        ("", 10.0),
        ("", 10.0),
    ];
    let mut y = margin + px(28.0) as i32;
    let mut put = |x: i32, y: i32, cov: u8| {
        if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
            let i = (y as u32 * w + x as u32) as usize;
            p.gray[i] = p.gray[i].min(255 - cov);
        }
    };
    for (text, pt) in lines.iter().filter(|(t, _)| !t.is_empty()) {
        phai_font::shape::draw(fonts, &mut cache, text, px(*pt), margin, y, &mut put);
        y += (px(*pt) * 1.9) as i32;
    }
    let info = format!("เครื่องพิมพ์: {printer}    ความละเอียด {dpi} dpi");
    phai_font::shape::draw(fonts, &mut cache, &info, px(11.0), margin, y, &mut put);
    // a grey ramp and a frame: the printer's gray and its edges
    let ramp_top = y as u32 + px(20.0) as u32;
    for x in 0..(w - 2 * margin as u32) {
        let v = (x * 255 / (w - 2 * margin as u32)) as u8;
        for yy in ramp_top..ramp_top + px(30.0) as u32 {
            p.gray[(yy * w + margin as u32 + x) as usize] = v;
        }
    }
    let m = margin as u32 / 2;
    for x in m..w - m {
        for t in 0..3 {
            p.gray[((m + t) * w + x) as usize] = 0;
            p.gray[((h - m - t - 1) * w + x) as usize] = 0;
        }
    }
    for yy in m..h - m {
        for t in 0..3 {
            p.gray[(yy * w + m + t) as usize] = 0;
            p.gray[(yy * w + w - m - t - 1) as usize] = 0;
        }
    }
    p
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_server;
