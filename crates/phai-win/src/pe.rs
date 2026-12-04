//! What a Windows program says about itself, read from its file: its name, maker and version
//! (the VS_VERSIONINFO resource) and its icon (RT_GROUP_ICON and RT_ICON), from Microsoft's
//! "PE Format" specification (MS-DOS stub's e_lfanew, the COFF file header, the optional header's
//! data directories, section table; "The .rsrc Section": resource directory tables, entries and
//! data entries) and the VERSIONINFO and icon resource formats of the Win32 documentation
//! (VS_VERSIONINFO, StringFileInfo, StringTable, String; GRPICONDIR, GRPICONDIRENTRY). Only what
//! the install window needs: phai-saphan's phai-pe (another repository) loads programs.

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const RT_VERSION: u32 = 16;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The sections (virtual address, size, file offset) and where the resources begin.
struct Image<'a> {
    b: &'a [u8],
    sections: Vec<(u32, u32, u32)>,
    rsrc_rva: u32,
}

impl<'a> Image<'a> {
    fn parse(b: &'a [u8]) -> Option<Image<'a>> {
        if b.get(0..2)? != b"MZ" {
            return None;
        }
        let pe = u32_at(b, 0x3c)? as usize;
        if b.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let coff = pe + 4;
        let nsections = u16_at(b, coff + 2)? as usize;
        let opt_size = u16_at(b, coff + 16)? as usize;
        let opt = coff + 20;
        // PE32 (0x10b) or PE32+ (0x20b): the data directories start at 96 or 112
        let dirs = match u16_at(b, opt)? {
            0x10b => opt + 96,
            0x20b => opt + 112,
            _ => return None,
        };
        // directory 2: the resource table
        let rsrc_rva = u32_at(b, dirs + 2 * 8)?;
        let mut sections = Vec::new();
        let table = opt + opt_size;
        for i in 0..nsections {
            let s = table + i * 40;
            let vsize = u32_at(b, s + 8)?;
            let va = u32_at(b, s + 12)?;
            let raw_size = u32_at(b, s + 16)?;
            let raw = u32_at(b, s + 20)?;
            sections.push((va, vsize.max(raw_size), raw));
        }
        Some(Image { b, sections, rsrc_rva })
    }

    fn offset(&self, rva: u32) -> Option<usize> {
        self.sections.iter().find(|(va, size, _)| rva >= *va && rva < va + size).map(|(va, _, raw)| (rva - va + raw) as usize)
    }

    fn rsrc(&self) -> Option<usize> {
        if self.rsrc_rva == 0 {
            return None;
        }
        self.offset(self.rsrc_rva)
    }

    /// The entries of the resource directory at `dir` (an offset into .rsrc): (id or name
    /// offset, is a subdirectory, offset of what it points to).
    fn entries(&self, dir: usize) -> Vec<(u32, bool, usize)> {
        let base = match self.rsrc() {
            Some(b) => b,
            None => return Vec::new(),
        };
        let at = base + dir;
        let (Some(names), Some(ids)) = (u16_at(self.b, at + 12), u16_at(self.b, at + 14)) else { return Vec::new() };
        let mut out = Vec::new();
        for i in 0..(names as usize + ids as usize).min(4096) {
            let e = at + 16 + i * 8;
            let (Some(id), Some(off)) = (u32_at(self.b, e), u32_at(self.b, e + 4)) else { break };
            out.push((id, off & 0x8000_0000 != 0, (off & 0x7fff_ffff) as usize));
        }
        out
    }

    /// The bytes of a resource: type, then name (by id when given, else the first), then the first
    /// language.
    fn resource(&self, kind: u32, id: Option<u32>) -> Option<&'a [u8]> {
        let base = self.rsrc()?;
        let (_, sub, t) = self.entries(0).into_iter().find(|(i, _, _)| *i == kind)?;
        if !sub {
            return None;
        }
        let (_, sub, n) = self.entries(t).into_iter().find(|(i, _, _)| id.is_none_or(|w| *i == w))?;
        if !sub {
            return None;
        }
        let (_, sub, l) = self.entries(n).into_iter().next()?;
        if sub {
            return None;
        }
        let data_rva = u32_at(self.b, base + l)?;
        let size = u32_at(self.b, base + l + 4)? as usize;
        let at = self.offset(data_rva)?;
        self.b.get(at..at + size)
    }

    fn resource_names(&self, kind: u32) -> Vec<u32> {
        let Some((_, true, t)) = self.entries(0).into_iter().find(|(i, _, _)| *i == kind) else { return Vec::new() };
        self.entries(t).into_iter().map(|(i, _, _)| i).collect()
    }
}

/// What a program's file says about it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    pub product: Option<String>,
    pub description: Option<String>,
    pub company: Option<String>,
    pub version: Option<String>,
    /// The largest icon: PNG bytes as the file holds them, or None.
    pub icon_png: Option<Vec<u8>>,
    /// Or the largest icon as a bitmap: width, height, RGBA.
    pub icon_rgba: Option<(usize, usize, Vec<u8>)>,
    pub is_64: bool,
}

impl Info {
    /// The name a person sees: the product's, else the description's.
    pub fn name(&self) -> Option<&str> {
        self.product.as_deref().filter(|s| !s.trim().is_empty()).or(self.description.as_deref()).filter(|s| !s.trim().is_empty())
    }
}

pub fn read(b: &[u8]) -> Option<Info> {
    let img = Image::parse(b)?;
    let pe = u32_at(b, 0x3c)? as usize;
    let mut info = Info { is_64: u16_at(b, pe + 24) == Some(0x20b), ..Info::default() };
    if let Some(v) = img.resource(RT_VERSION, None) {
        let strings = version_strings(v);
        let get = |k: &str| strings.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).filter(|s| !s.is_empty());
        info.product = get("ProductName");
        info.description = get("FileDescription");
        info.company = get("CompanyName");
        info.version = get("ProductVersion").or_else(|| get("FileVersion"));
    }
    // the largest icon of the first icon group
    let groups = img.resource_names(RT_GROUP_ICON);
    if let Some(g) = groups.first().and_then(|id| img.resource(RT_GROUP_ICON, Some(*id))) {
        let count = u16_at(g, 4).unwrap_or(0) as usize;
        let best = (0..count)
            .filter_map(|i| {
                let e = 6 + i * 14;
                let w = *g.get(e)? as u32;
                let bits = u16_at(g, e + 6)? as u32;
                let id = u16_at(g, e + 12)? as u32;
                Some(((if w == 0 { 256 } else { w }), bits, id))
            })
            .max_by_key(|(w, bits, _)| (*w, *bits));
        if let Some((_, _, id)) = best {
            if let Some(data) = img.resource(RT_ICON, Some(id)) {
                if data.starts_with(b"\x89PNG\r\n\x1a\n") {
                    info.icon_png = Some(data.to_vec());
                } else {
                    info.icon_rgba = dib_to_rgba(data);
                }
            }
        }
    }
    Some(info)
}

/// The (key, value) strings of a VS_VERSIONINFO: each block is wLength, wValueLength, wType,
/// a UTF-16 key ended by 0, padding to 4 bytes, the value, padding, then child blocks.
pub fn version_strings(v: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    walk(v, 0, v.len(), 0, &mut out);
    out
}

fn utf16_z(b: &[u8], at: usize, end: usize) -> (String, usize) {
    let mut units = Vec::new();
    let mut p = at;
    while p + 1 < end {
        let u = u16::from_le_bytes([b[p], b[p + 1]]);
        p += 2;
        if u == 0 {
            break;
        }
        units.push(u);
    }
    (String::from_utf16_lossy(&units), p)
}

fn align4(x: usize) -> usize {
    (x + 3) & !3
}

fn walk(b: &[u8], at: usize, end: usize, depth: u32, out: &mut Vec<(String, String)>) {
    let mut p = at;
    while p + 6 <= end && depth < 8 {
        let Some(len) = u16_at(b, p).map(|l| l as usize) else { return };
        if len < 6 || p + len > end {
            return;
        }
        let vlen = u16_at(b, p + 2).unwrap_or(0) as usize;
        let text = u16_at(b, p + 4).unwrap_or(0) == 1;
        let block_end = p + len;
        let (key, after_key) = utf16_z(b, p + 6, block_end);
        let value_at = align4(after_key);
        if depth >= 2 && text && vlen > 0 {
            // a String: wValueLength counts UTF-16 units
            let (val, _) = utf16_z(b, value_at, (value_at + vlen * 2).min(block_end));
            out.push((key, val));
        } else {
            let vbytes = if text { vlen * 2 } else { vlen };
            let children = align4(value_at + vbytes);
            // VS_VERSION_INFO, StringFileInfo and each StringTable hold blocks; VarFileInfo only
            // translations, not text
            if key != "VarFileInfo" {
                walk(b, children, block_end, depth + 1, out);
            }
        }
        p = align4(block_end);
    }
}

/// An icon kept as a device-independent bitmap (BITMAPINFOHEADER, the height counting the AND
/// mask's rows too): 32-bit BGRA, or 24-, 8-, 4- or 1-bit with the mask for transparency.
pub fn dib_to_rgba(d: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let hdr = u32_at(d, 0)? as usize;
    let w = u32_at(d, 4)? as i32;
    let h2 = u32_at(d, 8)? as i32;
    let bits = u16_at(d, 14)? as usize;
    if w <= 0 || h2 <= 0 || w > 1024 || hdr < 40 {
        return None;
    }
    let (w, h) = (w as usize, (h2 / 2) as usize);
    let colors = match bits {
        1 | 4 | 8 => {
            let n = u32_at(d, 32).map(|c| c as usize).filter(|c| *c > 0).unwrap_or(1 << bits);
            n.min(256)
        }
        _ => 0,
    };
    let palette = hdr;
    let pixels = palette + colors * 4;
    let stride = (w * bits).div_ceil(32) * 4;
    let mask = pixels + stride * h;
    let mask_stride = w.div_ceil(32) * 4;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let row = pixels + (h - 1 - y) * stride; // bottom-up
        for x in 0..w {
            let (r, g, bl, a) = match bits {
                32 => {
                    let p = row + x * 4;
                    (*d.get(p + 2)?, *d.get(p + 1)?, *d.get(p)?, *d.get(p + 3)?)
                }
                24 => {
                    let p = row + x * 3;
                    (*d.get(p + 2)?, *d.get(p + 1)?, *d.get(p)?, 255)
                }
                1 | 4 | 8 => {
                    let bit = x * bits;
                    let byte = *d.get(row + bit / 8)?;
                    let idx = ((byte >> (8 - bits - bit % 8)) & ((1 << bits) - 1) as u8) as usize;
                    let c = palette + idx * 4;
                    (*d.get(c + 2)?, *d.get(c + 1)?, *d.get(c)?, 255)
                }
                _ => return None,
            };
            let mut a = a;
            if bits != 32 {
                let mrow = mask + (h - 1 - y) * mask_stride;
                let m = (*d.get(mrow + x / 8).unwrap_or(&0) >> (7 - x % 8)) & 1;
                if m == 1 {
                    a = 0;
                }
            }
            let o = (y * w + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[r, g, bl, a]);
        }
    }
    // a 32-bit icon whose alpha is all zero means "no alpha": opaque
    if bits == 32 && rgba.chunks(4).all(|p| p[3] == 0) {
        for p in rgba.chunks_mut(4) {
            p[3] = 255;
        }
    }
    Some((w, h, rgba))
}
