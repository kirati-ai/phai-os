//! Speed and ratio of phai-gzip: `cargo run --release --offline -p phai-gzip --example bench [MB]`.
//! Data: spreadsheet-like XML (sheetData rows) and random-ish bytes (an LCG's high bits).
use std::time::Instant;

fn xml(mb: usize) -> Vec<u8> {
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>");
    let mut x: u64 = 7;
    let mut r = 1;
    while s.len() < mb << 20 {
        s.push_str(&format!("<row r=\"{r}\" spans=\"1:10\">"));
        for c in 0..10 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let col = (b'A' + c as u8) as char;
            match c % 3 {
                0 => s.push_str(&format!("<c r=\"{col}{r}\" s=\"1\"><v>{}</v></c>", (x >> 40) % 100000)),
                1 => s.push_str(&format!("<c r=\"{col}{r}\" t=\"s\"><v>{}</v></c>", (x >> 40) % 500)),
                _ => s.push_str(&format!("<c r=\"{col}{r}\" s=\"2\"><v>{}.{:02}</v></c>", (x >> 44) % 9999, (x >> 20) % 100)),
            }
        }
        s.push_str("</row>");
        r += 1;
    }
    s.push_str("</sheetData></worksheet>");
    s.into_bytes()
}

fn random(mb: usize) -> Vec<u8> {
    let mut x: u64 = 1;
    (0..mb << 20)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 56) as u8
        })
        .collect()
}

/// The fastest of `n` runs (the machine is shared, one run can be slowed by others): seconds and the result.
fn best<T>(n: usize, mut f: impl FnMut() -> T) -> (f64, T) {
    let mut out = None;
    let mut best = f64::MAX;
    for _ in 0..n {
        let t = Instant::now();
        let r = f();
        best = best.min(t.elapsed().as_secs_f64());
        out = Some(r);
    }
    (best, out.unwrap())
}

fn main() {
    let mb: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(40);
    for (name, data) in [("xml", xml(mb)), ("random", random(mb))] {
        let m = data.len() as f64 / 1e6;
        let (td, z) = best(5, || phai_gzip::deflate(&data));
        println!("{name}: deflate {:.1} MB/s, {} -> {} bytes, ratio {:.3}", m / td, data.len(), z.len(), z.len() as f64 / data.len() as f64);
        let (t, (back, _)) = best(3, || phai_gzip::inflate(&z, usize::MAX).unwrap());
        println!("{name}: inflate {:.1} MB/s", m / t);
        assert!(back == data);
        extra(name, &data, &z);
    }
}

fn extra(name: &str, data: &[u8], z: &[u8]) {
    use std::io::Read;
    let m = data.len() as f64 / 1e6;
    let (t, n) = best(3, || {
        let mut r = phai_gzip::InflateReader::new(z);
        let mut buf = vec![0u8; 1 << 16];
        let mut n = 0usize;
        loop {
            let k = r.read(&mut buf).unwrap();
            if k == 0 {
                break;
            }
            n += k;
        }
        n
    });
    assert_eq!(n, data.len());
    println!("{name}: InflateReader {:.1} MB/s (64 KiB reads, 192 KiB of memory)", m / t);
    for level in 1..=9 {
        let (t, z) = best(if level < 7 { 3 } else { 1 }, || phai_gzip::deflate_level(data, level));
        println!("{name}: level {level}: {:.1} MB/s, ratio {:.3}", m / t, z.len() as f64 / data.len() as f64);
    }
    let (t, c) = best(1, || phai_gzip::crc32(data));
    println!("{name}: crc32 {:.0} MB/s ({c:08x})", m / t);
}
