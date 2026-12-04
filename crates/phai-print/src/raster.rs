//! PWG Raster (PWG 5102.4-2012): the "RaS2" synchronization word (4.2), then each page as a
//! 1796-octet header (4.3, Table 1; integers in network byte order) and its bitmap compressed
//! line by line (4.4): a repetition count, then PackBits-like runs of whole pixels.
//! Phai prints 8-bit sGray (ColorSpace 18): 0 black, 255 white.

/// One page: a gray bitmap, row by row.
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub gray: Vec<u8>,
}

impl Page {
    pub fn white(width: u32, height: u32, dpi: u32) -> Page {
        Page { width, height, dpi, gray: vec![255; (width * height) as usize] }
    }

    pub fn row(&self, y: u32) -> &[u8] {
        &self.gray[(y * self.width) as usize..((y + 1) * self.width) as usize]
    }
}

fn put_u32(h: &mut [u8], at: usize, v: u32) {
    h[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

fn put_str(h: &mut [u8], at: usize, s: &str) {
    let n = s.len().min(63);
    h[at..at + n].copy_from_slice(&s.as_bytes()[..n]);
}

/// The page header of Table 1 for an 8-bit sGray page; `size_name` is a PWG self-describing
/// media name such as "iso_a4_210x297mm".
pub fn header(p: &Page, total_pages: u32, size_name: &str) -> Vec<u8> {
    let mut h = vec![0u8; 1796];
    put_str(&mut h, 0, "PwgRaster"); // PwgRaster
    put_u32(&mut h, 276, p.dpi); // HWResolution x
    put_u32(&mut h, 280, p.dpi); // HWResolution y
    put_u32(&mut h, 340, 1); // NumCopies
    // PageSize in points (1/72 inch)
    put_u32(&mut h, 352, p.width * 72 / p.dpi);
    put_u32(&mut h, 356, p.height * 72 / p.dpi);
    put_u32(&mut h, 372, p.width); // Width
    put_u32(&mut h, 376, p.height); // Height
    put_u32(&mut h, 384, 8); // BitsPerColor
    put_u32(&mut h, 388, 8); // BitsPerPixel
    put_u32(&mut h, 392, p.width); // BytesPerLine
    put_u32(&mut h, 396, 0); // ColorOrder: chunky
    put_u32(&mut h, 400, 18); // ColorSpace: sGray
    put_u32(&mut h, 420, 1); // NumColors
    put_u32(&mut h, 452, total_pages); // TotalPageCount
    put_u32(&mut h, 456, 1); // CrossFeedTransform
    put_u32(&mut h, 460, 1); // FeedTransform
    put_str(&mut h, 1732, size_name); // PageSizeName
    h
}

/// One line's pixels (one octet each here) as PackBits-like runs (4.4): 1-128 repeated pixels
/// as count-1 then the pixel; 2-128 differing ones as 257-count then the pixels.
pub fn pack_line(px: &[u8], bytes_per_pixel: usize, out: &mut Vec<u8>) {
    let n = px.len() / bytes_per_pixel;
    let at = |i: usize| &px[i * bytes_per_pixel..(i + 1) * bytes_per_pixel];
    let mut i = 0;
    while i < n {
        // how many of the same from i
        let mut run = 1;
        while i + run < n && run < 128 && at(i + run) == at(i) {
            run += 1;
        }
        if run > 1 || i + 1 == n {
            out.push((run - 1) as u8);
            out.extend_from_slice(at(i));
            i += run;
            continue;
        }
        // differing pixels until two in a row match (or 128, or the end)
        let mut lit = 1;
        while i + lit < n && lit < 128 && !(i + lit + 1 < n && at(i + lit) == at(i + lit + 1)) {
            lit += 1;
        }
        if lit == 1 {
            out.push(0);
            out.extend_from_slice(at(i));
        } else {
            out.push((257 - lit) as u8);
            for k in 0..lit {
                out.extend_from_slice(at(i + k));
            }
        }
        i += lit;
    }
}

/// The page's bitmap: lines that repeat are sent once with their count (1-256).
pub fn bitmap(p: &Page) -> Vec<u8> {
    let mut out = Vec::new();
    let mut y = 0;
    while y < p.height {
        let mut same = 1;
        while y + same < p.height && same < 256 && p.row(y + same) == p.row(y) {
            same += 1;
        }
        out.push((same - 1) as u8);
        pack_line(p.row(y), 1, &mut out);
        y += same;
    }
    out
}

/// A whole PWG Raster document.
pub fn document(pages: &[Page], size_name: &str) -> Vec<u8> {
    let mut out = b"RaS2".to_vec();
    for p in pages {
        out.extend(header(p, pages.len() as u32, size_name));
        out.extend(bitmap(p));
    }
    out
}

/// Reads back a compressed page bitmap (for the tests: what a printer does).
pub fn unpack(data: &[u8], width: usize, height: usize, bpp: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(width * height * bpp);
    let mut p = 0;
    while out.len() < width * height * bpp {
        let repeat = *data.get(p)? as usize + 1;
        p += 1;
        let mut line = Vec::with_capacity(width * bpp);
        while line.len() < width * bpp {
            let c = *data.get(p)?;
            p += 1;
            if c < 128 {
                let px = data.get(p..p + bpp)?;
                for _ in 0..=c as usize {
                    line.extend_from_slice(px);
                }
                p += bpp;
            } else {
                let n = 257 - c as usize;
                line.extend_from_slice(data.get(p..p + n * bpp)?);
                p += n * bpp;
            }
        }
        line.truncate(width * bpp);
        for _ in 0..repeat {
            out.extend_from_slice(&line);
        }
    }
    out.truncate(width * height * bpp);
    Some(out)
}
