//! Ogg Vorbis, decoded from its specifications: Ogg pages (RFC 3533, their CRC checked) and the
//! Vorbis I specification (Xiph.Org): the three headers, codebooks (Huffman codewords assigned as
//! section 3.2.1 says, VQ lookups of type 1 and 2), floor 1, residues 0, 1 and 2, channel
//! coupling, the inverse MDCT and the overlapping windows of two sizes. Floor 0 (unused by
//! encoders for twenty years) is not read.

use crate::Error;

/// Bits, least significant first (Vorbis I 2.1).
struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn read(&mut self, n: u32) -> Result<u32, Error> {
        let mut v = 0u32;
        for i in 0..n {
            let byte = *self.b.get(self.pos / 8).ok_or(Error::Short)?;
            v |= (((byte >> (self.pos % 8)) & 1) as u32) << i;
            self.pos += 1;
        }
        Ok(v)
    }
    fn flag(&mut self) -> Result<bool, Error> {
        Ok(self.read(1)? == 1)
    }
}

fn ilog(v: u32) -> u32 {
    32 - v.leading_zeros()
}

/// float32_unpack (9.2.2).
fn float_unpack(x: u32) -> f32 {
    let mantissa = (x & 0x1f_ffff) as f32;
    let exp = ((x & 0x7fe0_0000) >> 21) as i32;
    let m = if x & 0x8000_0000 != 0 { -mantissa } else { mantissa };
    m * 2f32.powi(exp - 788)
}

/// lookup1_values (9.2.3): the largest r with r^dims <= entries.
fn lookup1_values(entries: u32, dims: u32) -> u32 {
    let mut r = (entries as f64).powf(1.0 / dims as f64).floor() as u32;
    while (r + 1).checked_pow(dims).is_some_and(|p| p <= entries) {
        r += 1;
    }
    while r > 0 && r.checked_pow(dims).is_none_or(|p| p > entries) {
        r -= 1;
    }
    r
}

/// A codebook: its Huffman tree and its vectors.
struct Codebook {
    dims: usize,
    /// The tree: each node's children (0, 1); a leaf is `-(entry + 1)`; 0 = empty.
    tree: Vec<[i32; 2]>,
    /// The vectors of each entry, when it has a lookup.
    vectors: Option<Vec<f32>>,
}

impl Codebook {
    /// Assigns each used entry the lowest codeword of its length still free (3.2.1).
    fn build(lengths: &[u8]) -> Result<Vec<[i32; 2]>, Error> {
        let mut tree: Vec<[i32; 2]> = vec![[0, 0]];
        // full[node]: no codeword of any length is left below it
        let mut full: Vec<bool> = vec![false];
        fn place(tree: &mut Vec<[i32; 2]>, full: &mut Vec<bool>, node: usize, depth: u32, len: u32, entry: i32) -> bool {
            if full[node] {
                return false;
            }
            for side in 0..2 {
                let child = tree[node][side];
                if depth + 1 == len {
                    if child == 0 {
                        tree[node][side] = -(entry + 1);
                        full[node] = tree[node][0] != 0 && tree[node][1] != 0 && (tree[node][0] < 0 || full[tree[node][0] as usize]) && (tree[node][1] < 0 || full[tree[node][1] as usize]);
                        return true;
                    }
                    continue;
                }
                if child < 0 {
                    continue;
                }
                let c = if child == 0 {
                    tree.push([0, 0]);
                    full.push(false);
                    let c = tree.len() - 1;
                    tree[node][side] = c as i32;
                    c
                } else {
                    child as usize
                };
                if place(tree, full, c, depth + 1, len, entry) {
                    let (a, b) = (tree[node][0], tree[node][1]);
                    full[node] = a != 0 && b != 0 && (a < 0 || full[a as usize]) && (b < 0 || full[b as usize]);
                    return true;
                }
            }
            false
        }
        let used: Vec<(usize, u8)> = lengths.iter().copied().enumerate().filter(|(_, l)| *l > 0).collect();
        if used.len() == 1 {
            // one entry: its codeword is a single 0 bit... or 1 (either reads it)
            let e = used[0].0 as i32;
            return Ok(vec![[-(e + 1), -(e + 1)]]);
        }
        for (e, l) in used {
            if !place(&mut tree, &mut full, 0, 0, l as u32, e as i32) {
                return Err(Error::Bad("Vorbis: a codebook's lengths overflow its tree"));
            }
        }
        Ok(tree)
    }

    fn decode(&self, r: &mut Bits) -> Result<usize, Error> {
        let mut node = 0usize;
        loop {
            let next = self.tree[node][r.read(1)? as usize];
            if next < 0 {
                return Ok((-next - 1) as usize);
            }
            if next == 0 {
                return Err(Error::Bad("Vorbis: a codeword not in its book"));
            }
            node = next as usize;
        }
    }

    fn vector(&self, r: &mut Bits) -> Result<&[f32], Error> {
        let e = self.decode(r)?;
        let v = self.vectors.as_ref().ok_or(Error::Bad("Vorbis: a book without vectors used for them"))?;
        v.get(e * self.dims..(e + 1) * self.dims).ok_or(Error::Bad("Vorbis: an entry past its book"))
    }
}

fn read_codebook(r: &mut Bits) -> Result<Codebook, Error> {
    if r.read(24)? != 0x564342 {
        return Err(Error::Bad("Vorbis: codebook sync"));
    }
    let dims = r.read(16)? as usize;
    let entries = r.read(24)?;
    let mut lengths = vec![0u8; entries as usize];
    if !r.flag()? {
        let sparse = r.flag()?;
        for l in lengths.iter_mut() {
            if !sparse || r.flag()? {
                *l = r.read(5)? as u8 + 1;
            }
        }
    } else {
        let mut cur = 0u32;
        let mut len = r.read(5)? + 1;
        while cur < entries {
            let n = r.read(ilog(entries - cur))?;
            for l in lengths.iter_mut().skip(cur as usize).take(n as usize) {
                *l = len as u8;
            }
            cur += n;
            len += 1;
            if len > 32 && cur < entries {
                return Err(Error::Bad("Vorbis: codeword lengths"));
            }
        }
    }
    let lookup = r.read(4)?;
    let vectors = match lookup {
        0 => None,
        1 | 2 => {
            let min = float_unpack(r.read(32)?);
            let delta = float_unpack(r.read(32)?);
            let bits = r.read(4)? + 1;
            let seq = r.flag()?;
            let count = if lookup == 1 { lookup1_values(entries, dims as u32) } else { entries * dims as u32 };
            let mult: Vec<u32> = (0..count).map(|_| r.read(bits)).collect::<Result<_, _>>()?;
            let mut v = vec![0f32; entries as usize * dims];
            for e in 0..entries as usize {
                let mut last = 0f32;
                let mut div = 1usize;
                for d in 0..dims {
                    let off = if lookup == 1 { (e / div) % count.max(1) as usize } else { e * dims + d };
                    let val = mult[off] as f32 * delta + min + last;
                    v[e * dims + d] = val;
                    if seq {
                        last = val;
                    }
                    div *= count.max(1) as usize;
                }
            }
            Some(v)
        }
        _ => return Err(Error::Bad("Vorbis: lookup type")),
    };
    Ok(Codebook { dims, tree: Codebook::build(&lengths)?, vectors })
}

struct Floor1 {
    partition_class: Vec<usize>,
    class_dims: Vec<usize>,
    class_sub: Vec<u32>,
    class_master: Vec<usize>,
    sub_books: Vec<Vec<i32>>,
    multiplier: u32,
    x: Vec<u32>,
}

struct Residue {
    kind: u32,
    begin: usize,
    end: usize,
    part_size: usize,
    classifications: usize,
    classbook: usize,
    books: Vec<[i32; 8]>,
}

struct Mapping {
    coupling: Vec<(usize, usize)>,
    mux: Vec<usize>,
    submaps: Vec<(usize, usize)>,
}

struct Setup {
    books: Vec<Codebook>,
    floors: Vec<Floor1>,
    residues: Vec<Residue>,
    mappings: Vec<Mapping>,
    modes: Vec<(bool, usize)>,
}

fn read_setup(p: &[u8], channels: usize) -> Result<Setup, Error> {
    let mut r = Bits { b: p, pos: 7 * 8 };
    let n = r.read(8)? + 1;
    let books: Vec<Codebook> = (0..n).map(|_| read_codebook(&mut r)).collect::<Result<_, _>>()?;
    for _ in 0..r.read(6)? + 1 {
        if r.read(16)? != 0 {
            return Err(Error::Bad("Vorbis: time domain transform"));
        }
    }
    let mut floors = Vec::new();
    for _ in 0..r.read(6)? + 1 {
        if r.read(16)? != 1 {
            return Err(Error::Bad("Vorbis: floor 0 is not read here"));
        }
        let parts = r.read(5)? as usize;
        let partition_class: Vec<usize> = (0..parts).map(|_| r.read(4).map(|v| v as usize)).collect::<Result<_, _>>()?;
        let classes = partition_class.iter().max().map(|m| m + 1).unwrap_or(0);
        let (mut class_dims, mut class_sub, mut class_master, mut sub_books) = (vec![], vec![], vec![], vec![]);
        for _ in 0..classes {
            class_dims.push(r.read(3)? as usize + 1);
            let sub = r.read(2)?;
            class_sub.push(sub);
            class_master.push(if sub > 0 { r.read(8)? as usize } else { 0 });
            sub_books.push((0..1 << sub).map(|_| r.read(8).map(|v| v as i32 - 1)).collect::<Result<_, _>>()?);
        }
        let multiplier = r.read(2)? + 1;
        let range_bits = r.read(4)?;
        let mut x = vec![0, 1 << range_bits];
        for &c in &partition_class {
            for _ in 0..class_dims[c] {
                x.push(r.read(range_bits)?);
            }
        }
        floors.push(Floor1 { partition_class, class_dims, class_sub, class_master, sub_books, multiplier, x });
    }
    let mut residues = Vec::new();
    for _ in 0..r.read(6)? + 1 {
        let kind = r.read(16)?;
        if kind > 2 {
            return Err(Error::Bad("Vorbis: residue type"));
        }
        let begin = r.read(24)? as usize;
        let end = r.read(24)? as usize;
        let part_size = r.read(24)? as usize + 1;
        let classifications = r.read(6)? as usize + 1;
        let classbook = r.read(8)? as usize;
        let mut cascade = Vec::new();
        for _ in 0..classifications {
            let low = r.read(3)?;
            let high = if r.flag()? { r.read(5)? } else { 0 };
            cascade.push(high << 3 | low);
        }
        let mut books = Vec::new();
        for c in cascade {
            let mut b = [-1i32; 8];
            for (j, slot) in b.iter_mut().enumerate() {
                if c >> j & 1 == 1 {
                    *slot = r.read(8)? as i32;
                }
            }
            books.push(b);
        }
        residues.push(Residue { kind, begin, end, part_size, classifications, classbook, books });
    }
    let mut mappings = Vec::new();
    for _ in 0..r.read(6)? + 1 {
        if r.read(16)? != 0 {
            return Err(Error::Bad("Vorbis: mapping type"));
        }
        let submaps = if r.flag()? { r.read(4)? as usize + 1 } else { 1 };
        let mut coupling = Vec::new();
        if r.flag()? {
            let bits = ilog(channels as u32 - 1);
            for _ in 0..r.read(8)? + 1 {
                coupling.push((r.read(bits)? as usize, r.read(bits)? as usize));
            }
        }
        if r.read(2)? != 0 {
            return Err(Error::Bad("Vorbis: mapping reserved bits"));
        }
        let mux = if submaps > 1 { (0..channels).map(|_| r.read(4).map(|v| v as usize)).collect::<Result<_, _>>()? } else { vec![0; channels] };
        let mut subs = Vec::new();
        for _ in 0..submaps {
            r.read(8)?;
            subs.push((r.read(8)? as usize, r.read(8)? as usize));
        }
        mappings.push(Mapping { coupling, mux, submaps: subs });
    }
    let mut modes = Vec::new();
    for _ in 0..r.read(6)? + 1 {
        let block = r.flag()?;
        r.read(16)?;
        r.read(16)?;
        modes.push((block, r.read(8)? as usize));
    }
    Ok(Setup { books, floors, residues, mappings, modes })
}

/// The CRC of an Ogg page (RFC 3533 6): polynomial 0x04c11db7, its own CRC field taken as zero.
pub(crate) fn page_crc(page: &[u8]) -> u32 {
    let mut c = 0u32;
    for (i, &x) in page.iter().enumerate() {
        let x = if (22..26).contains(&i) { 0 } else { x };
        c ^= (x as u32) << 24;
        for _ in 0..8 {
            c = if c & 0x8000_0000 != 0 { c << 1 ^ 0x04c1_1db7 } else { c << 1 };
        }
    }
    c
}

/// An Ogg page at byte `at` (RFC 3533 6), its CRC checked: (its flags, its granule position, its
/// segment table, where its body begins, where it ends).
pub(crate) struct Page<'a> {
    pub flags: u8,
    pub granule: u64,
    pub table: &'a [u8],
    pub body: usize,
    pub end: usize,
}

pub(crate) fn page(b: &[u8], at: usize) -> Result<Page<'_>, Error> {
    if b.get(at..at + 4) != Some(b"OggS") {
        return Err(Error::Bad("Ogg: page sync"));
    }
    let segs = *b.get(at + 26).ok_or(Error::Short)? as usize;
    let table = b.get(at + 27..at + 27 + segs).ok_or(Error::Short)?;
    let size: usize = table.iter().map(|x| *x as usize).sum();
    let end = at + 27 + segs + size;
    let whole = b.get(at..end).ok_or(Error::Short)?;
    if page_crc(whole) != u32::from_le_bytes([whole[22], whole[23], whole[24], whole[25]]) {
        return Err(Error::Bad("Ogg: a page's CRC does not match"));
    }
    let granule = u64::from_le_bytes(whole[6..14].try_into().unwrap_or([0; 8]));
    Ok(Page { flags: whole[5], granule, table, body: at + 27 + segs, end })
}

/// The first good page at or after byte `from`: its place.
pub(crate) fn page_from(b: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while at + 27 <= b.len() {
        let next = b[at..].windows(4).position(|w| w == b"OggS")? + at;
        if page(b, next).is_ok() {
            return Some(next);
        }
        at = next + 1;
    }
    None
}

/// The granule position of the last good page that has one (A.2: the stream's length in samples).
pub(crate) fn last_granule(b: &[u8]) -> u64 {
    let mut end = b.len();
    // pages are at most 65 307 bytes: look back a window at a time
    while end > 0 {
        let from = end.saturating_sub(70_000);
        let mut at = from;
        let mut best = None;
        while let Some(p) = page_from(&b[..end.min(b.len())], at) {
            if let Ok(pg) = page(b, p) {
                if pg.granule != u64::MAX {
                    best = Some(pg.granule);
                }
                at = pg.end;
            } else {
                at = p + 1;
            }
        }
        if let Some(g) = best {
            return g;
        }
        end = from;
    }
    0
}

/// floor1_inverse_dB_table (10.1): 256 steps from 1.0649863e-07 to 1.0, each the same ratio.
fn db(i: usize) -> f32 {
    (1.0649863e-07f64 * (1.0 / 1.0649863e-07f64).powf(i as f64 / 255.0)) as f32
}

fn render_line(x0: i32, y0: i32, x1: i32, y1: i32, v: &mut [f32]) {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx <= 0 {
        return;
    }
    let base = dy / adx;
    let ady = dy.abs() - base.abs() * adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    let (mut x, mut y, mut err) = (x0, y0, 0);
    if let Some(s) = v.get_mut(x as usize) {
        *s *= db(y.clamp(0, 255) as usize);
    }
    while x + 1 < x1 {
        x += 1;
        err += ady;
        if err >= adx {
            err -= adx;
            y += sy;
        } else {
            y += base;
        }
        if let Some(s) = v.get_mut(x as usize) {
            *s *= db(y.clamp(0, 255) as usize);
        }
    }
}

/// Decoded Ogg Vorbis: interleaved samples between -1 and 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Vorbis {
    pub rate: u32,
    pub channels: u32,
    pub samples: Vec<f32>,
}

pub fn is_ogg_vorbis(b: &[u8]) -> bool {
    b.starts_with(b"OggS") && b.windows(7).take(64).any(|w| w == b"\x01vorbis")
}

/// An Ogg Vorbis stream read a packet at a time (for a player that must not hold a whole song
/// decoded): the bytes are the caller's, given to each call, so the reader keeps only where it is
/// and the window before.
pub struct Reader {
    pub rate: u32,
    pub channels: u32,
    /// Samples a channel in the whole stream (the last page's granule position); 0: not known.
    pub total: u64,
    /// The comment header's bytes (its "\x03vorbis" first): the tags (5).
    pub comments: Vec<u8>,
    setup: Setup,
    bs: [usize; 2],
    mode_bits: u32,
    /// The next page to read, the packets of pages read but not decoded, a packet begun on a page
    /// before, and where the audio's pages begin.
    at: usize,
    pending: std::collections::VecDeque<Vec<u8>>,
    cur: Vec<u8>,
    audio_at: usize,
    /// Packets to step over before the audio (the three headers at the start).
    headers_left: usize,
    /// A page's first packet that began on a page not read (after a seek) is not whole: dropped.
    drop_continued: bool,
    prev: Option<(usize, Vec<Vec<f32>>)>,
    /// Samples a channel given out so far: where the next block starts.
    pub position: u64,
    /// After a seek, the first block's place is known only once its packet is read.
    placed_at: Option<u64>,
}

impl Reader {
    /// The three headers read (4.2): the identification's rate and channels, the comments kept,
    /// the setup's codebooks, floors, residues, mappings and modes.
    pub fn open(b: &[u8]) -> Result<Reader, Error> {
        let mut at = 0;
        let mut heads: Vec<Vec<u8>> = Vec::new();
        let mut cur = Vec::new();
        let mut pending = std::collections::VecDeque::new();
        while heads.len() < 3 {
            let p = page(b, at)?;
            let mut q = p.body;
            for &s in p.table {
                cur.extend_from_slice(&b[q..q + s as usize]);
                q += s as usize;
                if s < 255 {
                    let whole = std::mem::take(&mut cur);
                    if heads.len() < 3 {
                        heads.push(whole);
                    } else {
                        pending.push_back(whole);
                    }
                }
            }
            at = p.end;
        }
        let id = &heads[0];
        if id.len() < 30 || &id[..7] != b"\x01vorbis" {
            return Err(Error::Bad("not Vorbis"));
        }
        let channels = id[11] as usize;
        let rate = u32::from_le_bytes([id[12], id[13], id[14], id[15]]);
        let bs = [1usize << (id[28] & 15), 1usize << (id[28] >> 4)];
        if channels == 0 || bs[0] < 64 || bs[1] < bs[0] || bs[1] > 8192 {
            return Err(Error::Bad("Vorbis: identification header"));
        }
        let setup = read_setup(&heads[2], channels)?;
        if setup.modes.is_empty() {
            return Err(Error::Bad("Vorbis: no modes"));
        }
        let mode_bits = ilog(setup.modes.len() as u32 - 1);
        Ok(Reader {
            rate,
            channels: channels as u32,
            total: last_granule(b),
            comments: heads[1].clone(),
            setup,
            bs,
            mode_bits,
            at,
            pending,
            cur,
            audio_at: at,
            headers_left: 0,
            drop_continued: false,
            prev: None,
            position: 0,
            placed_at: None,
        })
    }

    /// A reader of packets given one by one (Matroska's A_VORBIS, whose CodecPrivate holds the
    /// three headers): the identification, comment and setup headers (4.2).
    pub fn from_headers(id: &[u8], comment: &[u8], setup: &[u8]) -> Result<Reader, Error> {
        if id.len() < 30 || &id[..7] != b"\x01vorbis" {
            return Err(Error::Bad("not Vorbis"));
        }
        let channels = id[11] as usize;
        let rate = u32::from_le_bytes([id[12], id[13], id[14], id[15]]);
        let bs = [1usize << (id[28] & 15), 1usize << (id[28] >> 4)];
        if channels == 0 || bs[0] < 64 || bs[1] < bs[0] || bs[1] > 8192 {
            return Err(Error::Bad("Vorbis: identification header"));
        }
        let setup = read_setup(setup, channels)?;
        if setup.modes.is_empty() {
            return Err(Error::Bad("Vorbis: no modes"));
        }
        let mode_bits = ilog(setup.modes.len() as u32 - 1);
        Ok(Reader {
            rate,
            channels: channels as u32,
            total: 0,
            comments: comment.to_vec(),
            setup,
            bs,
            mode_bits,
            at: 0,
            pending: Default::default(),
            cur: Vec::new(),
            audio_at: 0,
            headers_left: 0,
            drop_continued: false,
            prev: None,
            position: 0,
            placed_at: None,
        })
    }

    /// One audio packet decoded (channels interleaved): the first after [`Reader::forget`] gives
    /// nothing (its window has no half before it, 4.3.8), a damaged one nothing.
    pub fn decode_packet(&mut self, p: &[u8]) -> Vec<f32> {
        self.packet(p).unwrap_or_default()
    }

    /// The overlap with the packet before thrown away (a jump to another time).
    pub fn forget(&mut self) {
        self.prev = None;
    }

    /// The next block of samples, channels interleaved, or None at the end. A damaged page is an
    /// error; the next call goes on from the page after it.
    pub fn next(&mut self, b: &[u8]) -> Option<Result<Vec<f32>, Error>> {
        loop {
            if let Some(p) = self.pending.pop_front() {
                if self.headers_left > 0 {
                    self.headers_left -= 1;
                    continue;
                }
                let Some(mut out) = self.packet(&p) else { continue };
                if let Some(at) = self.placed_at.take() {
                    self.position = at;
                }
                let ch = self.channels as u64;
                if self.total > 0 && self.position + out.len() as u64 / ch > self.total {
                    out.truncate((self.total.saturating_sub(self.position) * ch) as usize);
                }
                self.position += out.len() as u64 / ch;
                if out.is_empty() {
                    continue;
                }
                return Some(Ok(out));
            }
            match self.read_page(b) {
                None => return None,
                Some(Err(e)) => return Some(Err(e)),
                Some(Ok(())) => {}
            }
        }
    }

    /// The next page's packets put with those waiting: None at the end, an error for a damaged
    /// page (what was begun on it is lost; the next good page is read next).
    fn read_page(&mut self, b: &[u8]) -> Option<Result<(), Error>> {
        if self.at + 27 > b.len() {
            return None;
        }
        let pg = match page(b, self.at) {
            Ok(p) => p,
            Err(e) => {
                self.cur.clear();
                self.drop_continued = true;
                self.at = page_from(b, self.at + 1).unwrap_or(b.len());
                return Some(Err(e));
            }
        };
        let mut q = pg.body;
        let mut first = true;
        let continued = pg.flags & 1 == 1;
        for &s in pg.table {
            self.cur.extend_from_slice(&b[q..q + s as usize]);
            q += s as usize;
            if s < 255 {
                let whole = std::mem::take(&mut self.cur);
                if !(first && continued && self.drop_continued) {
                    self.pending.push_back(whole);
                }
                first = false;
            }
        }
        if !continued || !first {
            self.drop_continued = false;
        }
        self.at = pg.end;
        Some(Ok(()))
    }

    /// Moves to the page whose audio holds sample `sample` (per channel), found by halving; the
    /// window before is read again, so the samples that follow are the ones a reading from the
    /// start gives. Where the next block starts (within a short window of `sample`).
    pub fn seek(&mut self, b: &[u8], sample: u64) -> u64 {
        self.pending.clear();
        self.cur.clear();
        self.prev = None;
        self.placed_at = None;
        // the last page that ends at or before it: its granule is where the audio after it starts
        let (mut lo, mut hi) = (self.audio_at, b.len());
        let mut best: Option<(usize, u64)> = None;
        for _ in 0..48 {
            if lo >= hi {
                break;
            }
            let mid = lo + (hi - lo) / 2;
            let Some(p) = page_from(b, mid).filter(|p| *p < hi) else {
                hi = mid;
                continue;
            };
            let Ok(pg) = page(b, p) else { break };
            if pg.granule != u64::MAX && pg.granule <= sample {
                best = Some((pg.end, pg.granule));
                lo = pg.end;
            } else {
                hi = mid;
            }
        }
        match best {
            Some((after, granule)) if granule > 0 => {
                self.at = after;
                self.drop_continued = true;
                self.position = granule;
                self.placed_at = Some(granule);
                // the first whole packet read now, to prime the window and know where it ends
                while self.prev.is_none() {
                    if let Some(p) = self.pending.pop_front() {
                        let _ = self.packet(&p);
                    } else if self.read_page(b).is_none() {
                        break;
                    }
                }
                self.placed_at.unwrap_or(granule)
            }
            _ => {
                // before the first audio page's end: from the start of the audio
                self.at = self.audio_at;
                self.drop_continued = false;
                self.position = 0;
                0
            }
        }
    }

    /// One audio packet (4.3): None when it gives no samples (the first, or one to step over).
    fn packet(&mut self, p: &[u8]) -> Option<Vec<f32>> {
        let channels = self.channels as usize;
        let mut out: Vec<f32> = Vec::new();
        let mut r = Bits { b: p, pos: 0 };
        let Ok(kind) = r.read(1) else { return None };
        if kind != 0 {
            return None;
        }
        let Ok(mode) = r.read(self.mode_bits) else { return None };
        let Some(&(long, mapping)) = self.setup.modes.get(mode as usize) else { return None };
        let n = self.bs[long as usize];
        let (prev_long, next_long) = if long { (r.flag().unwrap_or(false), r.flag().unwrap_or(false)) } else { (false, false) };
        let Some(map) = self.setup.mappings.get(mapping) else { return None };
        let half = n / 2;
        // floors (4.3.2)
        let mut floor_y: Vec<Option<Vec<i32>>> = vec![None; channels];
        let mut bad = false;
        for (ch, fy) in floor_y.iter_mut().enumerate() {
            let Some(&(fl, _)) = map.submaps.get(map.mux[ch]) else { bad = true; break };
            let Some(f) = self.setup.floors.get(fl) else { bad = true; break };
            match decode_floor(&mut r, f, &self.setup.books) {
                Ok(y) => *fy = y,
                Err(_) => {
                    bad = true;
                    break;
                }
            }
        }
        if bad {
            return None;
        }
        // channels with no floor have nothing; a coupled pair is decoded if either has one
        let mut no_residue: Vec<bool> = floor_y.iter().map(|f| f.is_none()).collect();
        for &(m, a) in &map.coupling {
            if !no_residue[m] || !no_residue[a] {
                no_residue[m] = false;
                no_residue[a] = false;
            }
        }
        let mut spectra = vec![vec![0f32; half]; channels];
        for (si, &(_, res)) in map.submaps.iter().enumerate() {
            let chs: Vec<usize> = (0..channels).filter(|c| map.mux[*c] == si).collect();
            let Some(rs) = self.setup.residues.get(res) else { continue };
            let dnd: Vec<bool> = chs.iter().map(|c| no_residue[*c]).collect();
            let mut vecs: Vec<Vec<f32>> = chs.iter().map(|_| vec![0f32; half]).collect();
            if decode_residue(&mut r, rs, &self.setup.books, &mut vecs, &dnd, half).is_err() {
                // a packet cut short: what was read stands (the specification's rule, 4.3.2)
            }
            for (k, c) in chs.iter().enumerate() {
                spectra[*c] = std::mem::take(&mut vecs[k]);
            }
        }
        // inverse coupling, last step first (4.3.5)
        for &(m, a) in map.coupling.iter().rev() {
            for i in 0..half {
                let (mv, av) = (spectra[m][i], spectra[a][i]);
                let (nm, na) = if mv > 0.0 {
                    if av > 0.0 { (mv, mv - av) } else { (mv + av, mv) }
                } else if av > 0.0 {
                    (mv, mv + av)
                } else {
                    (mv - av, mv)
                };
                spectra[m][i] = nm;
                spectra[a][i] = na;
            }
        }
        // the floor curve times the residue (4.3.6)
        for ch in 0..channels {
            match &floor_y[ch] {
                Some(y) => {
                    let Some(&(fl, _)) = map.submaps.get(map.mux[ch]) else { continue };
                    floor_curve(&self.setup.floors[fl], y, &mut spectra[ch]);
                }
                None => spectra[ch].iter_mut().for_each(|s| *s = 0.0),
            }
        }
        // the inverse MDCT and the window (4.3.7-4.3.8)
        let win = window(n, self.bs[0], long, prev_long, next_long);
        let blocks: Vec<Vec<f32>> = spectra.iter().map(|s| imdct(s).into_iter().zip(&win).map(|(a, w)| a * w).collect()).collect();
        if let Some((pn, pv)) = &self.prev {
            // from the previous window's centre to this one's
            let len = pn / 4 + n / 4;
            let start_cur = (*pn / 4) as isize - (n / 4) as isize;
            for j in 0..len {
                for ch in 0..channels {
                    let mut v = pv[ch].get(pn / 2 + j).copied().unwrap_or(0.0);
                    let ci = j as isize - start_cur;
                    if ci >= 0 {
                        v += blocks[ch].get(ci as usize).copied().unwrap_or(0.0);
                    }
                    out.push(v);
                }
            }
        }
        self.prev = Some((n, blocks));
        // after a seek, the first packet only primes the window: the block it would end is placed
        // from its size and the one before it (a long block says it; a short one, taken as short)
        if let Some(at) = self.placed_at.as_mut() {
            if out.is_empty() {
                let before = if long && prev_long { self.bs[1] } else { self.bs[0] };
                *at += (before / 4 + n / 4) as u64;
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }
}

/// Decodes an Ogg Vorbis file.
pub fn decode(b: &[u8]) -> Result<Vorbis, Error> {
    let mut r = Reader::open(b)?;
    let mut samples = Vec::new();
    while let Some(block) = r.next(b) {
        samples.extend_from_slice(&block?);
    }
    Ok(Vorbis { rate: r.rate, channels: r.channels, samples })
}

fn decode_floor(r: &mut Bits, f: &Floor1, books: &[Codebook]) -> Result<Option<Vec<i32>>, Error> {
    if !r.flag()? {
        return Ok(None);
    }
    let range = [256u32, 128, 86, 64][f.multiplier as usize - 1];
    let bits = ilog(range - 1);
    let mut y = vec![r.read(bits)? as i32, r.read(bits)? as i32];
    for &class in &f.partition_class {
        let cdim = f.class_dims[class];
        let cbits = f.class_sub[class];
        let csub = (1u32 << cbits) - 1;
        let mut cval = if cbits > 0 { books.get(f.class_master[class]).ok_or(Error::Bad("Vorbis: floor book"))?.decode(r)? as u32 } else { 0 };
        for _ in 0..cdim {
            let book = f.sub_books[class][(cval & csub) as usize];
            cval >>= cbits;
            y.push(if book >= 0 { books.get(book as usize).ok_or(Error::Bad("Vorbis: floor book"))?.decode(r)? as i32 } else { 0 });
        }
    }
    Ok(Some(y))
}

fn floor_curve(f: &Floor1, y: &[i32], v: &mut [f32]) {
    let range = [256i32, 128, 86, 64][f.multiplier as usize - 1];
    let x: Vec<i32> = f.x.iter().map(|v| *v as i32).collect();
    let n = x.len().min(y.len());
    let mut fy = vec![0i32; n];
    let mut step2 = vec![false; n];
    fy[0] = y[0];
    fy[1] = y[1];
    step2[0] = true;
    step2[1] = true;
    for i in 2..n {
        // the neighbours already placed: nearest lower and higher x before i
        let low = (0..i).filter(|&j| x[j] < x[i]).max_by_key(|&j| x[j]).unwrap_or(0);
        let high = (0..i).filter(|&j| x[j] > x[i]).min_by_key(|&j| x[j]).unwrap_or(1);
        let predicted = render_point(x[low], fy[low], x[high], fy[high], x[i]);
        let val = y[i];
        let highroom = range - predicted;
        let lowroom = predicted;
        let room = if highroom < lowroom { highroom * 2 } else { lowroom * 2 };
        if val != 0 {
            step2[low] = true;
            step2[high] = true;
            step2[i] = true;
            fy[i] = if val >= room {
                if highroom > lowroom { val - lowroom + predicted } else { predicted - val + highroom - 1 }
            } else if val % 2 == 1 {
                predicted - (val + 1) / 2
            } else {
                predicted + val / 2
            };
        } else {
            fy[i] = predicted;
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| x[i]);
    let m = f.multiplier as i32;
    let (mut lx, mut ly) = (0, fy[order[0]] * m);
    let mut hx = 0;
    let mut hy = ly;
    for &i in order.iter().skip(1) {
        if step2[i] {
            hy = fy[i] * m;
            hx = x[i];
            render_line(lx, ly, hx, hy, v);
            lx = hx;
            ly = hy;
        }
    }
    if (hx as usize) < v.len() {
        render_line(hx, hy, v.len() as i32, hy, v);
    }
}

fn render_point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let adx = (x1 - x0).max(1);
    let err = dy.abs() * (x - x0);
    let off = err / adx;
    if dy < 0 { y0 - off } else { y0 + off }
}

fn decode_residue(r: &mut Bits, rs: &Residue, books: &[Codebook], vecs: &mut [Vec<f32>], dnd: &[bool], half: usize) -> Result<(), Error> {
    if rs.kind == 2 {
        // the channels interleaved into one vector, decoded as type 1 (8.6.3)
        if dnd.iter().all(|d| *d) {
            return Ok(());
        }
        let ch = vecs.len();
        let mut one = vec![vec![0f32; half * ch]];
        let res = residue_01(r, rs, books, &mut one, &[false], 1, half * ch);
        for (i, v) in one[0].iter().enumerate() {
            vecs[i % ch][i / ch] = *v;
        }
        return res;
    }
    residue_01(r, rs, books, vecs, dnd, rs.kind, half)
}

#[allow(clippy::too_many_arguments)]
fn residue_01(r: &mut Bits, rs: &Residue, books: &[Codebook], vecs: &mut [Vec<f32>], dnd: &[bool], kind: u32, size: usize) -> Result<(), Error> {
    let begin = rs.begin.min(size);
    let end = rs.end.min(size);
    let to_read = end.saturating_sub(begin);
    let parts = to_read / rs.part_size;
    let classbook = books.get(rs.classbook).ok_or(Error::Bad("Vorbis: residue class book"))?;
    let per = classbook.dims.max(1);
    let mut classes = vec![vec![0usize; parts + per]; vecs.len()];
    for pass in 0..8 {
        let mut pc = 0;
        while pc < parts {
            if pass == 0 {
                for (ch, cls) in classes.iter_mut().enumerate() {
                    if dnd[ch] {
                        continue;
                    }
                    let mut temp = classbook.decode(r)?;
                    for i in (0..per).rev() {
                        cls[pc + i] = temp % rs.classifications;
                        temp /= rs.classifications;
                    }
                }
            }
            for _ in 0..per {
                if pc >= parts {
                    break;
                }
                for ch in 0..vecs.len() {
                    if dnd[ch] {
                        continue;
                    }
                    let book = rs.books.get(classes[ch][pc]).map(|b| b[pass]).unwrap_or(-1);
                    if book < 0 {
                        continue;
                    }
                    let cb = books.get(book as usize).ok_or(Error::Bad("Vorbis: residue book"))?;
                    let off = begin + pc * rs.part_size;
                    let v = &mut vecs[ch];
                    if kind == 0 {
                        let step = rs.part_size / cb.dims.max(1);
                        for j in 0..step {
                            let e = cb.vector(r)?;
                            for (k, x) in e.iter().enumerate() {
                                if let Some(s) = v.get_mut(off + j + k * step) {
                                    *s += x;
                                }
                            }
                        }
                    } else {
                        let mut i = 0;
                        while i < rs.part_size {
                            let e = cb.vector(r)?;
                            for x in e {
                                if let Some(s) = v.get_mut(off + i) {
                                    *s += x;
                                }
                                i += 1;
                            }
                        }
                    }
                }
                pc += 1;
            }
        }
    }
    Ok(())
}

/// The Vorbis window of a block of `n` (4.3.1): its slopes shaped for its neighbours' sizes.
fn window(n: usize, short: usize, long: bool, prev_long: bool, next_long: bool) -> Vec<f32> {
    let (ls, le) = if long && !prev_long { (n / 4 - short / 4, n / 4 + short / 4) } else { (0, n / 2) };
    let (rs, re) = if long && !next_long { (n * 3 / 4 - short / 4, n * 3 / 4 + short / 4) } else { (n / 2, n) };
    let slope = |i: usize, s: usize, len: usize| {
        let x = ((i - s) as f64 + 0.5) / len as f64 * std::f64::consts::FRAC_PI_2;
        (std::f64::consts::FRAC_PI_2 * x.sin().powi(2)).sin() as f32
    };
    (0..n)
        .map(|i| {
            if i < ls {
                0.0
            } else if i < le {
                slope(i, ls, le - ls)
            } else if i < rs {
                1.0
            } else if i < re {
                slope(re - 1 - i + rs, rs, re - rs)
            } else {
                0.0
            }
        })
        .collect()
}

/// The inverse MDCT (4.3.7): `x` of n/2 coefficients to n samples, through a DCT-IV of n/2
/// (an FFT of n/8 complex points) unfolded into the n samples.
fn imdct(x: &[f32]) -> Vec<f32> {
    let m = x.len();
    let u = dct4(x);
    let n = 2 * m;
    let mut y = vec![0f32; n];
    for (i, v) in y.iter_mut().enumerate() {
        *v = if i < m / 2 {
            u[i + m / 2]
        } else if i < 3 * m / 2 {
            -u[3 * m / 2 - 1 - i]
        } else {
            -u[i - 3 * m / 2]
        };
    }
    y
}

/// The DCT-IV of `x` (length m, a power of two, at least 4): u[j] = sum x[k] cos(pi/m (j+1/2)(k+1/2)),
/// by an FFT of m/2 complex points.
fn dct4(x: &[f32]) -> Vec<f32> {
    let m = x.len();
    let h = m / 2;
    let pi = std::f64::consts::PI;
    // fold into m/2 complex values, turned by the pre-twiddle
    let mut re = vec![0f64; h];
    let mut im = vec![0f64; h];
    for k in 0..h {
        let (a, b) = (x[2 * k] as f64, x[m - 1 - 2 * k] as f64);
        let t = -pi * (4 * k + 1) as f64 / (4 * m) as f64;
        let (c, s) = (t.cos(), t.sin());
        re[k] = a * c - b * s;
        im[k] = a * s + b * c;
    }
    fft(&mut re, &mut im);
    let mut u = vec![0f32; m];
    for k in 0..h {
        let t = -pi * k as f64 / m as f64;
        let (c, s) = (t.cos(), t.sin());
        let (r, i) = (re[k] * c - im[k] * s, re[k] * s + im[k] * c);
        u[2 * k] = r as f32;
        u[m - 1 - 2 * k] = -i as f32;
    }
    u
}

/// An in-place radix-2 FFT (forward, e^-i).
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (c, s) = ((ang * k as f64).cos(), (ang * k as f64).sin());
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    /// The fast inverse MDCT equals the specification's sum.
    #[test]
    fn the_fast_imdct_is_the_sum() {
        for half in [32usize, 128, 1024] {
            let x: Vec<f32> = (0..half).map(|k| ((k * 37 % 101) as f32 - 50.0) / 13.0).collect();
            let n = half * 2;
            let fast = super::imdct(&x);
            let w = std::f64::consts::PI / n as f64 * 2.0;
            for (i, f) in fast.iter().enumerate() {
                let a = i as f64 + 0.5 + n as f64 / 4.0;
                let s: f64 = x.iter().enumerate().map(|(k, v)| *v as f64 * (w * a * (k as f64 + 0.5)).cos()).sum();
                assert!((s as f32 - f).abs() < 1e-3 * (1.0 + s.abs() as f32), "n {n}, i {i}: {s} vs {f}");
            }
        }
    }
}
