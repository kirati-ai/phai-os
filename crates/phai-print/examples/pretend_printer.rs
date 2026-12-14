//! A pretend IPP Everywhere printer, to try Phai's print server without paper:
//! `cargo run -p phai-print --example pretend_printer -- 0.0.0.0:8631 [--slow MS] [--busy N]`.
//! It answers Get-Printer-Attributes (PWG Raster and PDF), takes Print-Job reading its document a
//! piece at a time (counted and summed by CRC-32, never kept), says each job is completed, and prints
//! one line per job: its number, name, sender, bytes, CRC. `--slow MS` waits MS after each 64 KiB (a
//! slow printer, so a job can be cut off in the middle); `--busy N` answers the first N jobs busy.

use phai_print::ipp::{self, status, Attr, HeadLimits, Message};
use std::io::{BufReader, Read};
use std::net::TcpListener;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let at = a.first().cloned().unwrap_or_else(|| "127.0.0.1:8631".into());
    let opt = |n: &str| a.iter().position(|x| x == n).and_then(|i| a.get(i + 1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let (slow, mut busy) = (opt("--slow"), opt("--busy"));
    let l = TcpListener::bind(&at).expect("bind");
    println!("pretend printer on {at}");
    let mut next = 100;
    for c in l.incoming().flatten() {
        let mut w = c.try_clone().unwrap();
        let mut r = BufReader::new(c);
        let Ok(Some(head)) = phai_http::read_request_head(&mut r, &phai_http::Limits::default()) else { continue };
        let mut body: Box<dyn Read> = match phai_http::request_framing(&head) {
            Ok(phai_http::Framing::Length(n)) => Box::new((&mut r).take(n)),
            Ok(phai_http::Framing::Chunked) => Box::new(phai_http::Chunked::new(&mut r)),
            _ => continue,
        };
        let Ok(m) = Message::read_head(&mut body, HeadLimits::default()) else { continue };
        let mut res = Message::response(&m, status::OK, "");
        match m.code {
            ipp::GET_PRINTER_ATTRIBUTES => res.groups.push((
                ipp::PRINTER,
                vec![
                    Attr::new(ipp::TEXT, "printer-make-and-model", b"Pretend Laser 1000"),
                    Attr::int_value(ipp::ENUM, "printer-state", 3),
                    Attr::set(ipp::KEYWORD, "printer-state-reasons", &["none"]),
                    Attr::set(ipp::MIME, "document-format-supported", &["image/pwg-raster", "application/pdf"]),
                    Attr::set(ipp::KEYWORD, "media-supported", &["iso_a4_210x297mm"]),
                ],
            )),
            ipp::PRINT_JOB if busy > 0 => {
                busy -= 1;
                res.code = status::BUSY;
                println!("busy: told the sender to come back");
            }
            ipp::PRINT_JOB => {
                let (mut n, mut crc, mut buf) = (0u64, phai_gzip::Crc32::new(), vec![0u8; 64 * 1024]);
                loop {
                    let k = match body.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(k) => k,
                    };
                    crc.update(&buf[..k]);
                    n += k as u64;
                    if slow > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(slow));
                    }
                }
                let t = |x: &str| m.attr(x).map(|a| a.text().join(",")).unwrap_or_default();
                println!("job {next}: {:?} from {:?}, {n} bytes, crc32 {:08x}, copies {:?}", t("job-name"), t("requesting-user-name"), crc.value(), m.attr("copies").and_then(|a| a.int()));
                res.groups.push((ipp::JOB, vec![Attr::int_value(ipp::INTEGER, "job-id", next), Attr::int_value(ipp::ENUM, "job-state", 5)]));
                next += 1;
            }
            ipp::GET_JOB_ATTRIBUTES => res.groups.push((ipp::JOB, vec![Attr::int_value(ipp::ENUM, "job-state", 9)])),
            _ => res.code = status::OPERATION_NOT_SUPPORTED,
        }
        let _ = phai_http::Response::new(200).with("Content-Type", "application/ipp").body(res.to_bytes()).write_to(&mut w, 0, false);
    }
}
