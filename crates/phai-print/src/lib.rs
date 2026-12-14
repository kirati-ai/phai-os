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
pub fn send(uri: &str, m: &ipp::Message) -> Result<ipp::Message, String> {
    let (host, path) = split_uri(uri).ok_or("not an ipp:// address")?;
    let r = phai_http::send(&host, "POST", &path, &[("Content-Type", "application/ipp")], &m.to_bytes()).map_err(|e| format!("{e:?}"))?;
    if r.status != 200 {
        return Err(format!("HTTP {}", r.status));
    }
    ipp::Message::parse(&r.body).map_err(|_| "an IPP answer that does not parse".into())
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
