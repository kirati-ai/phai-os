//! The Unicode character properties text needs (Unicode 18): Line_Break (UAX #14), Grapheme_Cluster_Break
//! and Indic_Conjunct_Break (UAX #29), East_Asian_Width, the few General_Categories the rules name,
//! Extended_Pictographic, Default_Ignorable_Code_Point, Script (UAX #24), Bidi_Mirroring_Glyph, and
//! for normalization (UAX #15) Canonical_Combining_Class and the canonical decompositions and compositions.
//!
//! The tables (`ucd_tables.rs`) are runs: the code point where a value starts, and the value, found by
//! binary search (log of about 3,600 runs: 12 steps). They were read once out of the character
//! database by `tools/ucd` (its README says how to make them again for a newer Unicode); the data is
//! Unicode's (`ucd-LICENSE.txt`).

#[allow(clippy::all)]
#[rustfmt::skip]
mod tables {
    include!("ucd_tables.rs");
}
use tables::*;

/// The value of the run `c` falls in: `starts` are the runs' first code points, ascending.
#[cfg(test)]
fn find<T: Copy>(starts: &[u32], vals: &[T], c: char) -> T {
    let i = starts.partition_point(|&s| s <= c as u32);
    vals[i.saturating_sub(1)]
}

/// A table as a two-step trie: code points in blocks of 128, each block's values stored once however
/// many blocks share them (most are one value throughout), so a lookup is two reads instead of a
/// search through thousands of runs (~110 ns). Built from the runs on first use, a few milliseconds.
pub(crate) struct Trie<T> {
    blocks: Box<[u16]>,
    data: Box<[T]>,
}

const BLOCK: usize = 128;

impl<T: Copy + Eq + std::hash::Hash + Default> Trie<T> {
    /// Built in well under a millisecond (it is built in every process that shapes, on its first line):
    /// a block one run covers (most of them) is known by one comparison and shares the one block of its
    /// value; the others are filled from their runs and kept once, found again by a quick hash of their
    /// values (no copy made to look one up).
    fn build(starts: &[u32], vals: &[T]) -> Trie<T> {
        let n = 0x110000 / BLOCK;
        let (mut blocks, mut data) = (Vec::with_capacity(n), Vec::<T>::new());
        // the block of one value, for each value met so far (few: a table's values are few)
        let mut whole: Vec<(T, u16)> = Vec::new();
        // the mixed blocks kept, by the hash of their values: where each is in `data`
        let mut seen: std::collections::HashMap<u64, Vec<u16>, std::hash::BuildHasherDefault<Quick>> = Default::default();
        let keep = |data: &mut Vec<T>, block: &[T]| -> u16 {
            data.extend_from_slice(block);
            (data.len() / BLOCK - 1) as u16
        };
        let mut run = 0;
        let mut block = [T::default(); BLOCK];
        for b in 0..n {
            let lo = (b * BLOCK) as u32;
            while run + 1 < starts.len() && starts[run + 1] <= lo {
                run += 1;
            }
            let at = if run + 1 >= starts.len() || starts[run + 1] >= lo + BLOCK as u32 {
                // one run covers the block
                let v = vals.get(run).copied().unwrap_or_default();
                match whole.iter().find(|w| w.0 == v) {
                    Some(w) => w.1,
                    None => {
                        let at = keep(&mut data, &[v; BLOCK]);
                        whole.push((v, at));
                        at
                    }
                }
            } else {
                let mut r = run;
                for (k, v) in block.iter_mut().enumerate() {
                    let c = lo + k as u32;
                    while r + 1 < starts.len() && starts[r + 1] <= c {
                        r += 1;
                    }
                    *v = vals.get(r).copied().unwrap_or_default();
                }
                let mut h = Quick::default();
                std::hash::Hash::hash(&block[..], &mut h);
                let ats = seen.entry(std::hash::Hasher::finish(&h)).or_default();
                match ats.iter().find(|&&at| data[at as usize * BLOCK..][..BLOCK] == block[..]) {
                    Some(&at) => at,
                    None => {
                        let at = keep(&mut data, &block);
                        ats.push(at);
                        at
                    }
                }
            };
            blocks.push(at);
        }
        Trie { blocks: blocks.into(), data: data.into() }
    }

    fn get(&self, c: char) -> T {
        let c = c as usize;
        self.data[self.blocks[c / BLOCK] as usize * BLOCK + c % BLOCK]
    }
}

/// A quick hash for the trie's blocks (FxHash's step: a multiply and a rotate a word); the blocks are
/// the tables' own, never anyone's input, so nothing can be made to collide on purpose.
#[derive(Default)]
struct Quick(u64);

impl std::hash::Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_le_bytes(c.try_into().unwrap()));
        }
        for &b in chunks.remainder() {
            self.add(b as u64);
        }
    }
    fn write_u8(&mut self, v: u8) {
        self.add(v as u64);
    }
    fn write_u16(&mut self, v: u16) {
        self.add(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

impl Quick {
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// `find`, through `trie` (built on first use): the same answer for every code point.
fn find_ix<T: Copy + Eq + std::hash::Hash + Default>(trie: &std::sync::OnceLock<Trie<T>>, starts: &[u32], vals: &[T], c: char) -> T {
    trie.get_or_init(|| Trie::build(starts, vals)).get(c)
}

/// `find_ix` with an index of its own for each table.
macro_rules! find {
    ($t:ty; $starts:expr, $vals:expr, $c:expr) => {{
        static IX: std::sync::OnceLock<Trie<$t>> = std::sync::OnceLock::new();
        find_ix(&IX, &$starts, &$vals, $c)
    }};
}

/// Line_Break classes (UAX #14 table 1), in the tables' order.
pub mod lb {
    pub const XX: u8 = 0;
    pub const AI: u8 = 1;
    pub const AK: u8 = 2;
    pub const AL: u8 = 3;
    pub const AP: u8 = 4;
    pub const AS: u8 = 5;
    pub const B2: u8 = 6;
    pub const BA: u8 = 7;
    pub const BB: u8 = 8;
    pub const BK: u8 = 9;
    pub const CB: u8 = 10;
    pub const CJ: u8 = 11;
    pub const CL: u8 = 12;
    pub const CM: u8 = 13;
    pub const CP: u8 = 14;
    pub const CR: u8 = 15;
    pub const EB: u8 = 16;
    pub const EM: u8 = 17;
    pub const EX: u8 = 18;
    pub const GL: u8 = 19;
    pub const H2: u8 = 20;
    pub const H3: u8 = 21;
    pub const HH: u8 = 22;
    pub const HL: u8 = 23;
    pub const HY: u8 = 24;
    pub const ID: u8 = 25;
    pub const IN: u8 = 26;
    pub const IS: u8 = 27;
    pub const JL: u8 = 28;
    pub const JT: u8 = 29;
    pub const JV: u8 = 30;
    pub const LF: u8 = 31;
    pub const NL: u8 = 32;
    pub const NS: u8 = 33;
    pub const NU: u8 = 34;
    pub const OP: u8 = 35;
    pub const PO: u8 = 36;
    pub const PR: u8 = 37;
    pub const QU: u8 = 38;
    pub const RI: u8 = 39;
    pub const SA: u8 = 40;
    pub const SG: u8 = 41;
    pub const SP: u8 = 42;
    pub const SY: u8 = 43;
    pub const VF: u8 = 44;
    pub const VI: u8 = 45;
    pub const WJ: u8 = 46;
    pub const ZW: u8 = 47;
    pub const ZWJ: u8 = 48;
}

/// Grapheme_Cluster_Break values (UAX #29 table 2), in the tables' order.
pub mod gcb {
    pub const XX: u8 = 0;
    pub const CN: u8 = 1;
    pub const CR: u8 = 2;
    pub const EX: u8 = 3;
    pub const L: u8 = 4;
    pub const LF: u8 = 5;
    pub const LV: u8 = 6;
    pub const LVT: u8 = 7;
    pub const PP: u8 = 8;
    pub const RI: u8 = 9;
    pub const SM: u8 = 10;
    pub const T: u8 = 11;
    pub const V: u8 = 12;
    pub const ZWJ: u8 = 13;
}

/// The character's Line_Break class as written in the database (XX for unassigned).
pub fn line_break(c: char) -> u8 {
    find!(u8; LB_START, LB_VAL, c)
}

pub fn grapheme_break(c: char) -> u8 {
    find!(u8; GCB_START, GCB_VAL, c)
}

/// A character's Indic shaping category and position (`indic::cat`, `indic::pos`): X and END for one
/// the Indic shaper does not know.
pub fn indic(c: char) -> (u8, u8) {
    let v = find!(u16; crate::indic_table::INDIC_START, crate::indic_table::INDIC_VAL, c);
    ((v >> 8) as u8, v as u8)
}

/// A character's category for the Universal Shaping Engine (`use_shaper::cat`): O for one it does not know.
pub fn use_category(c: char) -> u8 {
    find!(u8; crate::use_table::USE_START, crate::use_table::USE_VAL, c)
}

fn flags(c: char) -> u16 {
    find!(u16; FLAGS_START, FLAGS_VAL, c)
}

/// East_Asian_Width F, W or H.
pub fn east_asian_wide(c: char) -> bool {
    flags(c) & 1 != 0
}
/// General_Category Pi (an opening quotation mark).
pub fn initial_punctuation(c: char) -> bool {
    flags(c) & 2 != 0
}
/// General_Category Pf (a closing quotation mark).
pub fn final_punctuation(c: char) -> bool {
    flags(c) & 4 != 0
}
/// General_Category Cn (not assigned).
pub fn unassigned(c: char) -> bool {
    flags(c) & 8 != 0
}
pub fn extended_pictographic(c: char) -> bool {
    flags(c) & 16 != 0
}
/// Indic_Conjunct_Break: 1 Consonant, 2 Extend, 3 Linker, 0 None.
pub fn conjunct_break(c: char) -> u8 {
    match flags(c) & (32 | 64 | 128) {
        32 => 1,
        64 => 2,
        128 => 3,
        _ => 0,
    }
}
/// Default_Ignorable_Code_Point: drawn as nothing when a font has no glyph for it (ZWJ, ZWNJ, soft
/// hyphen, variation selectors...).
pub fn default_ignorable(c: char) -> bool {
    flags(c) & 256 != 0
}
/// The kinds of space a font without a glyph for one draws with its space glyph (HarfBuzz's
/// `space_t`): EM..EM_16 a fraction of the em (1/1 .. 1/16), EM_4_18 four eighteenths.
pub mod space_kind {
    pub const EM: u8 = 1;
    pub const EM_2: u8 = 2;
    pub const EM_3: u8 = 3;
    pub const EM_4: u8 = 4;
    pub const EM_5: u8 = 5;
    pub const EM_6: u8 = 6;
    pub const EM_16: u8 = 16;
    pub const EM_4_18: u8 = 17;
    pub const SPACE: u8 = 18;
    pub const FIGURE: u8 = 19;
    pub const PUNCTUATION: u8 = 20;
    pub const NARROW: u8 = 21;
}

/// Which kind of space (`space_kind`) a space separator is, as HarfBuzz reads Unicode's names for
/// them; 0 for the rest (OGHAM SPACE MARK, which has ink, and what is not a space).
pub fn space_fallback(c: char) -> u8 {
    use space_kind::*;
    match c as u32 {
        0x0020 | 0x00A0 => SPACE,
        0x2000 | 0x2002 => EM_2,
        0x2001 | 0x2003 | 0x3000 => EM,
        0x2004 => EM_3,
        0x2005 => EM_4,
        0x2006 => EM_6,
        0x2007 => FIGURE,
        0x2008 => PUNCTUATION,
        0x2009 => EM_5,
        0x200A => EM_16,
        0x202F => NARROW,
        0x205F => EM_4_18,
        _ => 0,
    }
}

/// The invisible characters a shaper hides, HarfBuzz's choice from Default_Ignorable_Code_Point: the
/// Hangul fillers (U+115F, U+1160, U+3164, U+FFA0) are drawn (old Hangul shows them), and so are the
/// shorthand format controls; noncharacters and unassigned ignorables of planes 0 and 14 hidden.
pub fn shaping_ignorable(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x034F | 0x061C | 0x17B4..=0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x202A..=0x202E
        | 0x2060..=0x206F | 0xFE00..=0xFE0F | 0xFEFF | 0xFFF0..=0xFFF8 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF)
}
/// General_Category Mn or Me: a mark with no width of its own.
pub fn nonspacing_mark(c: char) -> bool {
    flags(c) & 512 != 0
}
/// General_Category Mn alone: what HarfBuzz takes for a mark when a font has no glyph classes.
pub fn mn(c: char) -> bool {
    flags(c) & 8192 != 0
}
/// General_Category Mn, Me or Mc: any combining mark.
pub fn mark(c: char) -> bool {
    flags(c) & (512 | 1024) != 0
}
/// What a shaper asks of every character, from one reading of its flags: (`mark`, `mn`,
/// `letter_mark_or_format`).
pub fn mark_mn_letter(c: char) -> (bool, bool, bool) {
    let f = flags(c);
    (f & (512 | 1024) != 0, f & 8192 != 0, f & 4096 != 0)
}

/// General_Category Zs: a space.
pub fn space_separator(c: char) -> bool {
    flags(c) & 2048 != 0
}

/// A letter, a mark, or a format, unassigned, private-use or surrogate code point (General_Category
/// Cf..Mn in HarfBuzz's order): a left matra after one is not at a word's start.
pub fn letter_mark_or_format(c: char) -> bool {
    flags(c) & 4096 != 0
}

/// The character's Script, as its ISO 15924 code (`Thai`, `Latn`, `Zyyy` common, `Zinh` inherited, `Zzzz` unknown).
pub fn script(c: char) -> [u8; 4] {
    *SCRIPT_NAMES[find!(u8; SCRIPT_START, SCRIPT_VAL, c) as usize]
}

/// The character a right-to-left run draws in this one's place (Bidi_Mirroring_Glyph: `(` for `)`).
pub fn mirror(c: char) -> Option<char> {
    let i = MIRROR.binary_search_by_key(&(c as u32), |m| m.0).ok()?;
    char::from_u32(MIRROR[i].1)
}

/// Canonical_Combining_Class: 0 a starter, else the order marks sort into (220 below, 230 above...).
pub fn combining_class(c: char) -> u8 {
    find!(u8; CCC_START, CCC_VAL, c)
}

const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = 588;
const S_COUNT: u32 = 11172;

/// One step of a character's canonical decomposition (UAX #15; Hangul syllables by Unicode 3.12's
/// arithmetic): the one or two characters it is made of, or None.
pub fn decompose(c: char) -> Option<(char, Option<char>)> {
    let s = (c as u32).wrapping_sub(S_BASE);
    if s < S_COUNT {
        let t = s % T_COUNT;
        return if t == 0 {
            Some((char::from_u32(L_BASE + s / N_COUNT)?, char::from_u32(V_BASE + (s % N_COUNT) / T_COUNT)))
        } else {
            Some((char::from_u32(S_BASE + s - t)?, char::from_u32(T_BASE + t)))
        };
    }
    // most characters have no decomposition: a trie says so before the search
    static HAS: std::sync::OnceLock<Trie<u8>> = std::sync::OnceLock::new();
    if HAS.get_or_init(|| marked(DECOMPOSE.iter().map(|d| d.0))).get(c) == 0 {
        return None;
    }
    let i = DECOMPOSE.binary_search_by_key(&(c as u32), |d| d.0).ok()?;
    let (_, a, b) = DECOMPOSE[i];
    Some((char::from_u32(a)?, if b == 0 { None } else { char::from_u32(b) }))
}

/// The character `a` and `b` compose into (canonical composition, its exclusions left out), or None.
pub fn compose(a: char, b: char) -> Option<char> {
    let (ua, ub) = (a as u32, b as u32);
    if (L_BASE..L_BASE + 19).contains(&ua) && (V_BASE..V_BASE + 21).contains(&ub) {
        return char::from_u32(S_BASE + ((ua - L_BASE) * 21 + (ub - V_BASE)) * T_COUNT);
    }
    let s = ua.wrapping_sub(S_BASE);
    if s < S_COUNT && s % T_COUNT == 0 && (T_BASE + 1..T_BASE + T_COUNT).contains(&ub) {
        return char::from_u32(ua + (ub - T_BASE));
    }
    // most characters are never the second of a pair: a trie says so before the search
    static SECOND: std::sync::OnceLock<Trie<u8>> = std::sync::OnceLock::new();
    if SECOND.get_or_init(|| marked(COMPOSE.iter().map(|c| c.1))).get(b) == 0 {
        return None;
    }
    let i = COMPOSE.binary_search_by_key(&(ua, ub), |c| (c.0, c.1)).ok()?;
    char::from_u32(COMPOSE[i].2)
}

/// A trie that gives 1 for the code points listed and 0 for every other.
fn marked(points: impl Iterator<Item = u32>) -> Trie<u8> {
    let mut points: Vec<u32> = points.collect();
    points.sort_unstable();
    points.dedup();
    let (mut starts, mut vals) = (vec![0u32], vec![0u8]);
    for p in points {
        // a run of 1 from p, then 0 again after it (runs next to each other joined)
        if starts.last() == Some(&p) {
            *vals.last_mut().unwrap() = 1;
        } else {
            starts.push(p);
            vals.push(1);
        }
        starts.push(p + 1);
        vals.push(0);
    }
    Trie::build(&starts, &vals)
}

/// Joining_Type (Unicode 9.2, ArabicShaping.txt): how a letter of a joining script joins its neighbours.
pub mod jt {
    /// Non_Joining.
    pub const U: u8 = 0;
    /// Transparent: marks, skipped over when joining.
    pub const T: u8 = 1;
    /// Join_Causing (ZWJ, TATWEEL's kin).
    pub const C: u8 = 2;
    /// Dual_Joining.
    pub const D: u8 = 3;
    /// Left_Joining: joins the letter after it only.
    pub const L: u8 = 4;
    /// Right_Joining: joins the letter before it only.
    pub const R: u8 = 5;
}

pub fn joining_type(c: char) -> u8 {
    find!(u8; JT_START, JT_VAL, c)
}

/// Joining_Group as Syriac's final forms need it: 1 ALAPH, 2 DALATH RISH, 0 any other.
pub fn joining_group(c: char) -> u8 {
    find!(u8; JG_START, JG_VAL, c)
}

/// Indic_Syllabic_Category (IndicSyllabicCategory.txt), by its long name: `Consonant`, `Virama`,
/// `Vowel_Dependent`, `Nukta`, `Other`...
pub fn indic_category(c: char) -> &'static str {
    INSC_NAMES[find!(u8; INSC_START, INSC_VAL, c) as usize]
}

/// The OpenType script tag for an ISO 15924 code (OpenType's script tag registry): most are the code in
/// lower case; a few differ. `DFLT` for common, inherited and unknown.
pub fn opentype_script(iso: [u8; 4]) -> [u8; 4] {
    match &iso {
        b"Zyyy" | b"Zinh" | b"Zzzz" => *b"DFLT",
        b"Hira" | b"Kana" | b"Hrkt" => *b"kana",
        b"Laoo" => *b"lao ",
        b"Yiii" => *b"yi  ",
        b"Nkoo" => *b"nko ",
        b"Vaii" => *b"vai ",
        b"Hani" => *b"hani",
        _ => iso.map(|b| b.to_ascii_lowercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `mark_mn_letter` answers as the three questions it stands for, for every code point.
    #[test]
    fn mark_mn_letter_answers_as_its_three() {
        for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
            assert_eq!(mark_mn_letter(c), (mark(c), mn(c), letter_mark_or_format(c)), "{c:?}");
        }
    }

    /// The quick checks before the searches change no answer: every code point's decomposition, and
    /// composition with every character that is ever a pair's second, as the plain searches give them.
    #[test]
    fn decompose_and_compose_answer_as_the_searches() {
        for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
            let plain = DECOMPOSE.binary_search_by_key(&(c as u32), |d| d.0).ok().map(|i| DECOMPOSE[i]);
            if !(0xAC00..0xAC00 + 11172).contains(&(c as u32)) {
                assert_eq!(decompose(c), plain.and_then(|(_, a, b)| Some((char::from_u32(a)?, if b == 0 { None } else { char::from_u32(b) }))), "{c:?}");
            }
        }
        for &(a, b, k) in COMPOSE.iter() {
            assert_eq!(compose(char::from_u32(a).unwrap(), char::from_u32(b).unwrap()), char::from_u32(k));
        }
        // a pair's second with a first it does not go with, and a character that is never a second
        assert_eq!(compose('a', '\u{0E48}'), None);
        assert_eq!(compose('e', '\u{0301}'), Some('é'));
    }

    /// The block index gives every code point the same value as searching all the runs, for every table.
    #[test]
    fn the_block_index_answers_as_the_full_search() {
        for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
            assert_eq!(find!(u8; LB_START, LB_VAL, c), find(&LB_START, &LB_VAL, c), "{c:?}");
            assert_eq!(find!(u8; GCB_START, GCB_VAL, c), find(&GCB_START, &GCB_VAL, c), "{c:?}");
            assert_eq!(find!(u16; crate::indic_table::INDIC_START, crate::indic_table::INDIC_VAL, c), find(&crate::indic_table::INDIC_START, &crate::indic_table::INDIC_VAL, c), "{c:?}");
            assert_eq!(find!(u8; crate::use_table::USE_START, crate::use_table::USE_VAL, c), find(&crate::use_table::USE_START, &crate::use_table::USE_VAL, c), "{c:?}");
            assert_eq!(find!(u16; FLAGS_START, FLAGS_VAL, c), find(&FLAGS_START, &FLAGS_VAL, c), "{c:?}");
            assert_eq!(find!(u8; SCRIPT_START, SCRIPT_VAL, c), find(&SCRIPT_START, &SCRIPT_VAL, c), "{c:?}");
            assert_eq!(find!(u8; CCC_START, CCC_VAL, c), find(&CCC_START, &CCC_VAL, c), "{c:?}");
            assert_eq!(find!(u8; JT_START, JT_VAL, c), find(&JT_START, &JT_VAL, c), "{c:?}");
            assert_eq!(find!(u8; JG_START, JG_VAL, c), find(&JG_START, &JG_VAL, c), "{c:?}");
            assert_eq!(find!(u8; INSC_START, INSC_VAL, c), find(&INSC_START, &INSC_VAL, c), "{c:?}");
        }
    }

    /// Built from runs that start inside a block, at a block's edge, next to each other with the same
    /// value, a first run after 0, one run alone, and the last run reaching the end: every code point
    /// as the search gives it; blocks of one value shared, mixed blocks kept once.
    #[test]
    fn a_trie_from_odd_runs_answers_as_the_search() {
        let tables: [(&[u32], &[u16]); 5] = [
            (&[0, 5, 128, 256, 300, 301, 0x10FF80, 0x10FFFF], &[1, 2, 3, 3, 4, 3, 5, 6]),
            (&[0], &[7]),
            (&[10, 20], &[1, 2]),
            (&[0, 128 * 3 + 1, 128 * 5 + 1, 128 * 7 + 1], &[0, 9, 0, 9]),
            (&[0, 64, 128, 192, 256, 320], &[1, 2, 1, 2, 1, 2]),
        ];
        for (starts, vals) in tables {
            let t = Trie::build(starts, vals);
            for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
                assert_eq!(t.get(c), find(starts, vals, c), "{c:?} in {starts:?}");
            }
            assert!(t.data.len() <= 4 * BLOCK, "{} values kept for {starts:?}", t.data.len());
        }
    }

    /// Every table's trie is built quickly (once a process, on its first line): all ten together in
    /// a debug build, the slowest, well within a second (before: about 140 ms in a release build).
    #[test]
    fn the_tries_are_built_quickly() {
        let t = std::time::Instant::now();
        let mut kept = 0;
        for (starts, vals) in [(&LB_START[..], &LB_VAL[..]), (&GCB_START, &GCB_VAL), (&SCRIPT_START, &SCRIPT_VAL), (&CCC_START, &CCC_VAL), (&JT_START, &JT_VAL), (&JG_START, &JG_VAL), (&INSC_START, &INSC_VAL)] {
            kept += Trie::build(starts, vals).data.len();
        }
        kept += Trie::build(&FLAGS_START, &FLAGS_VAL).data.len();
        let took = t.elapsed();
        assert!(took < std::time::Duration::from_millis(900), "{took:?}");
        assert!(kept < 400_000, "{kept}");
    }

    #[test]
    fn properties_of_known_characters() {
        assert_eq!(line_break('a'), lb::AL);
        assert_eq!(line_break(' '), lb::SP);
        assert_eq!(line_break('ก'), lb::SA);
        assert_eq!(line_break('\u{0E48}'), lb::SA, "Thai tone marks are SA, not CM");
        assert_eq!(line_break('('), lb::OP);
        assert_eq!(line_break('中'), lb::ID);
        assert_eq!(line_break('\u{10FFFF}'), lb::XX);
        assert_eq!(grapheme_break('\u{0E31}'), gcb::EX);
        assert_eq!(grapheme_break('\u{0E33}'), gcb::SM, "SARA AM is a spacing mark");
        assert_eq!(grapheme_break('\u{AC00}'), gcb::LV);
        assert!(east_asian_wide('中') && !east_asian_wide('a'));
        assert!(initial_punctuation('“') && final_punctuation('”'));
        assert!(extended_pictographic('😀'));
        assert!(default_ignorable('\u{200D}') && default_ignorable('\u{00AD}'));
        assert!(nonspacing_mark('\u{0E48}') && !nonspacing_mark('ก'));
        assert_eq!(&script('ก'), b"Thai");
        assert_eq!(&script('1'), b"Zyyy");
        assert_eq!(mirror('('), Some(')'));
        assert_eq!(mirror('a'), None);
        assert_eq!(&opentype_script(*b"Thai"), b"thai");
        assert_eq!(conjunct_break('\u{094D}'), 3, "DEVANAGARI SIGN VIRAMA links");
        assert_eq!(combining_class('\u{0301}'), 230);
        assert_eq!(combining_class('\u{0E38}'), 103);
        assert_eq!(combining_class('\u{0E48}'), 107);
        assert_eq!(decompose('é'), Some(('e', Some('\u{0301}'))));
        assert_eq!(decompose('ế'), Some(('ê', Some('\u{0301}'))));
        assert_eq!(decompose('\u{212B}'), Some(('Å', None)), "ANGSTROM SIGN is a singleton");
        assert_eq!(decompose('\u{0E33}'), None, "SARA AM decomposes only by compatibility");
        assert_eq!(decompose('각'), Some(('가', Some('\u{11A8}'))));
        assert_eq!(compose('e', '\u{0301}'), Some('é'));
        assert_eq!(compose('가', '\u{11A8}'), Some('각'));
        assert_eq!(compose('\u{1100}', '\u{1161}'), Some('가'));
        assert_eq!(compose('A', '\u{030A}'), Some('Å'), "not the excluded ANGSTROM SIGN");
        assert_eq!(joining_type('\u{0628}'), jt::D, "BEH");
        assert_eq!(joining_type('\u{0627}'), jt::R, "ALEF");
        assert_eq!(joining_type('\u{064E}'), jt::T, "FATHA");
        assert_eq!(joining_type('\u{200D}'), jt::C, "ZWJ");
        assert_eq!(joining_type('a'), jt::U);
        assert_eq!(joining_group('\u{0710}'), 1, "SYRIAC ALAPH");
        assert_eq!(indic_category('\u{0915}'), "Consonant");
        assert_eq!(indic_category('\u{094D}'), "Virama");
        assert_eq!(indic_category('\u{093F}'), "Vowel_Dependent");
        assert_eq!(indic_category('a'), "Other");
    }

    #[test]
    fn tables_are_sorted_and_cover_everything() {
        for s in [&LB_START[..], &GCB_START[..], &FLAGS_START[..], &SCRIPT_START[..], &CCC_START[..], &JT_START[..], &JG_START[..], &INSC_START[..]] {
            assert_eq!(s[0], 0);
            assert!(s.windows(2).all(|w| w[0] < w[1]));
        }
        assert!(MIRROR.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(DECOMPOSE.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(COMPOSE.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1)));
    }
}
