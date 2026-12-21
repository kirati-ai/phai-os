//! The codestream's bits (T.832 5.3: the most significant bit of each byte first) and its
//! variable-length codes (8.7 and 8.8: every table of clause 8, written as the spec gives them).

use crate::Error;

/// Reads bits from a slice; past its end is an [`Error::Short`], never a panic.
pub(super) struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, pos: 0 }
    }

    /// `n` bits (at most 32) as an unsigned number.
    pub fn u(&mut self, n: u32) -> Result<u32, Error> {
        if n == 0 {
            return Ok(0);
        }
        let end = self.pos + n as usize;
        if end > self.data.len() * 8 {
            return Err(Error::Short);
        }
        let v = self.window(self.pos, n);
        self.pos = end;
        Ok(v)
    }

    pub fn bit(&mut self) -> Result<bool, Error> {
        Ok(self.u(1)? == 1)
    }

    /// `n` bits from bit `at`, zeros past the end.
    fn window(&self, at: usize, n: u32) -> u32 {
        let mut v: u64 = 0;
        let first = at / 8;
        for i in 0..5 {
            v = v << 8 | *self.data.get(first + i).unwrap_or(&0) as u64;
        }
        let shift = 40 - (at % 8) as u32 - n;
        ((v >> shift) & ((1u64 << n) - 1)) as u32
    }

    /// The next 8 bits without taking them (zeros past the end).
    fn peek8(&self) -> usize {
        self.window(self.pos, 8) as usize
    }

    fn skip(&mut self, n: u32) -> Result<(), Error> {
        let end = self.pos + n as usize;
        if end > self.data.len() * 8 {
            return Err(Error::Short);
        }
        self.pos = end;
        Ok(())
    }

    pub fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }

    /// The byte the next bit is in (after [`Bits::align`], the next byte).
    pub fn byte(&self) -> usize {
        self.pos / 8
    }

    /// Moves to byte `at` (POS_SEEK).
    pub fn seek(&mut self, at: usize) -> Result<(), Error> {
        if at > self.data.len() {
            return Err(Error::Short);
        }
        self.pos = at * 8;
        Ok(())
    }

    /// One symbol of `code`.
    pub fn vlc(&mut self, code: &Vlc) -> Result<usize, Error> {
        let (value, len) = code.lut[self.peek8()];
        if len == 0 {
            return Err(Error::Bad("JPEG XR: a code that no table has"));
        }
        self.skip(len as u32)?;
        Ok(value as usize)
    }
}

/// A prefix code of at most 8 bits, looked up by the next 8 bits: (value, length), length 0 for
/// bits that begin no code.
pub(super) struct Vlc {
    lut: [(u8, u8); 256],
}

impl Vlc {
    /// `codes[v]` is the code of value `v`, as the spec writes it ("0001").
    pub fn new(codes: &[&str]) -> Vlc {
        let mut lut = [(0u8, 0u8); 256];
        for (v, c) in codes.iter().enumerate() {
            let len = c.len();
            let bits = u32::from_str_radix(c, 2).unwrap_or(0) as usize;
            let first = bits << (8 - len);
            for e in lut.iter_mut().skip(first).take(1 << (8 - len)) {
                *e = (v as u8, len as u8);
            }
        }
        Vlc { lut }
    }
}

/// Every code table of clause 8.
pub(super) struct Tables {
    pub val_dc_yuv: Vlc,
    pub abs_level: [Vlc; 2],
    pub cbplp_444: Vlc,
    pub cbplp_42x: Vlc,
    pub num_cbphp: [Vlc; 2],
    /// NUM_BLKCBPHP for YONLY, YUVK and NCOMPONENT (the same codes as NUM_CBPHP), then the others.
    pub num_blk_mono: [Vlc; 2],
    pub num_blk_yuv: [Vlc; 2],
    /// CHR_CBPHP, VAL_INC and CBPHP_CH_BLK.
    pub chr: Vlc,
    pub num_ch_blk: Vlc,
    pub ref_cbphp1: Vlc,
    pub run_value: [Vlc; 3],
    pub run_index: Vlc,
    pub index_a: [Vlc; 4],
    pub index_b: Vlc,
    pub first_index: [Vlc; 5],
}

// Table 51, then each table the same way: the codes of values 0, 1, 2...
pub(super) const VAL_DC_YUV: [&str; 8] = ["10", "001", "00001", "0001", "11", "010", "00000", "011"];
pub(super) const ABS_LEVEL: [[&str; 7]; 2] = [["01", "10", "11", "001", "0001", "00000", "00001"], ["1", "01", "001", "0001", "00001", "000000", "000001"]];
pub(super) const CBPLP_444: [&str; 8] = ["0", "100", "1010", "1011", "1100", "1101", "1110", "1111"];
pub(super) const CBPLP_42X: [&str; 4] = ["0", "10", "110", "111"];
pub(super) const NUM_CBPHP: [[&str; 5]; 2] = [["1", "01", "001", "0000", "0001"], ["1", "000", "001", "010", "011"]];
pub(super) const NUM_BLK_YUV: [[&str; 9]; 2] = [
    ["010", "00000", "0010", "00001", "00010", "1", "011", "00011", "0011"],
    ["1", "001", "010", "0001", "000001", "011", "00001", "0000000", "0000001"],
];
pub(super) const CHR: [&str; 3] = ["1", "01", "00"];
pub(super) const NUM_CH_BLK: [&str; 4] = ["1", "01", "000", "001"];
/// REF_CBPHP1 gives 3, 5, 6, 9, 10, 12 (Table 64): its codes in that order.
pub(super) const REF_CBPHP1: [&str; 6] = ["00", "01", "100", "101", "110", "111"];
pub(super) const REF_CBPHP1_VALUE: [u32; 6] = [3, 5, 6, 9, 10, 12];
/// RUN_VALUE for iMaxRun 2, 3 and 4 (Tables 76-78): values from 1.
pub(super) const RUN_VALUE: [&[&str]; 3] = [&["1", "0"], &["1", "01", "00"], &["1", "01", "001", "000"]];
pub(super) const RUN_INDEX: [&str; 5] = ["1", "01", "001", "0000", "0001"];
pub(super) const INDEX_A: [[&str; 6]; 4] = [
    ["1", "00000", "001", "00001", "01", "0001"],
    ["01", "0000", "10", "0001", "11", "001"],
    ["0000", "0001", "01", "10", "11", "001"],
    ["00000", "00001", "01", "1", "0001", "001"],
];
pub(super) const INDEX_B: [&str; 4] = ["0", "110", "10", "111"];
pub(super) const FIRST_INDEX: [[&str; 12]; 5] = [
    ["00001", "000001", "0000000", "0000001", "00100", "010", "00101", "1", "00110", "0001", "00111", "011"],
    ["0010", "00010", "000000", "000001", "0011", "010", "00011", "11", "011", "100", "00001", "101"],
    ["11", "001", "0000000", "0000001", "00001", "010", "0000010", "011", "100", "101", "0000011", "0001"],
    ["001", "11", "0000000", "00001", "00010", "010", "0000001", "011", "00011", "100", "000001", "101"],
    ["010", "1", "0000001", "0001", "0000010", "011", "00000000", "0010", "0000011", "0011", "00000001", "00001"],
];

// The deltaDisc tables (Tables 86-91).
pub(super) const ABS_LEVEL_DELTA: [i32; 7] = [1, 0, -1, -1, -1, -1, -1];
pub(super) const FIRST_INDEX_DELTA: [[i32; 12]; 4] = [
    [1, 1, 1, 1, 1, 0, 0, -1, 2, 1, 0, 0],
    [2, 2, -1, -1, -1, 0, -2, -1, 0, 0, -2, -1],
    [-1, 1, 0, 2, 0, 0, 0, 0, -2, 0, 1, 1],
    [0, 1, 0, 1, -2, 0, -1, -1, -2, -1, -2, -2],
];
pub(super) const INDEX1_DELTA: [[i32; 6]; 3] = [[-1, 1, 1, 1, 0, 1], [-2, 0, 0, 2, 0, 0], [-1, -1, 0, 1, -2, 0]];
pub(super) const NUM_CBPHP_DELTA: [i32; 5] = [0, -1, 0, 1, 1];
pub(super) const NUM_BLK_YUV_DELTA: [i32; 9] = [2, 2, 1, 1, -1, -2, -2, -2, -3];

impl Tables {
    pub fn get() -> &'static Tables {
        static T: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
        T.get_or_init(|| Tables {
            val_dc_yuv: Vlc::new(&VAL_DC_YUV),
            abs_level: ABS_LEVEL.map(|c| Vlc::new(&c)),
            cbplp_444: Vlc::new(&CBPLP_444),
            cbplp_42x: Vlc::new(&CBPLP_42X),
            num_cbphp: NUM_CBPHP.map(|c| Vlc::new(&c)),
            num_blk_mono: NUM_CBPHP.map(|c| Vlc::new(&c)),
            num_blk_yuv: NUM_BLK_YUV.map(|c| Vlc::new(&c)),
            chr: Vlc::new(&CHR),
            num_ch_blk: Vlc::new(&NUM_CH_BLK),
            ref_cbphp1: Vlc::new(&REF_CBPHP1),
            run_value: RUN_VALUE.map(Vlc::new),
            run_index: Vlc::new(&RUN_INDEX),
            index_a: INDEX_A.map(|c| Vlc::new(&c)),
            index_b: Vlc::new(&INDEX_B),
            first_index: FIRST_INDEX.map(|c| Vlc::new(&c)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each table is a whole prefix code: no code begins another, and together they fill the
    /// space (Kraft's sum is 1), so pdftotext's scrambled columns were put back right.
    #[test]
    fn every_code_table_is_a_whole_prefix_code() {
        let mut all: Vec<(&str, Vec<&str>)> = vec![("VAL_DC_YUV", VAL_DC_YUV.to_vec()), ("CBPLP_444", CBPLP_444.to_vec()), ("CBPLP_42X", CBPLP_42X.to_vec())];
        all.push(("CHR", CHR.to_vec()));
        all.push(("NUM_CH_BLK", NUM_CH_BLK.to_vec()));
        all.push(("REF_CBPHP1", REF_CBPHP1.to_vec()));
        all.push(("RUN_INDEX", RUN_INDEX.to_vec()));
        all.push(("INDEX_B", INDEX_B.to_vec()));
        for t in ABS_LEVEL.iter() {
            all.push(("ABS_LEVEL", t.to_vec()));
        }
        for t in NUM_CBPHP.iter() {
            all.push(("NUM_CBPHP", t.to_vec()));
        }
        for t in NUM_BLK_YUV.iter() {
            all.push(("NUM_BLK", t.to_vec()));
        }
        for t in RUN_VALUE.iter() {
            all.push(("RUN_VALUE", t.to_vec()));
        }
        for t in INDEX_A.iter() {
            all.push(("INDEX_A", t.to_vec()));
        }
        for t in FIRST_INDEX.iter() {
            all.push(("FIRST_INDEX", t.to_vec()));
        }
        for (name, codes) in all {
            let kraft: f64 = codes.iter().map(|c| 0.5f64.powi(c.len() as i32)).sum();
            assert_eq!(kraft, 1.0, "{name} {codes:?}");
            for (i, a) in codes.iter().enumerate() {
                for (j, b) in codes.iter().enumerate() {
                    assert!(i == j || !b.starts_with(a), "{name}: {a} begins {b}");
                }
            }
        }
    }

    #[test]
    fn bits_come_most_significant_first_and_end_cleanly() {
        let data = [0b1011_0011, 0xFF];
        let mut b = Bits::new(&data);
        assert_eq!(b.u(3).unwrap(), 0b101);
        assert_eq!(b.u(9).unwrap(), 0b1_0011_1111);
        assert_eq!(b.u(4).unwrap(), 0xF);
        assert_eq!(b.u(1), Err(Error::Short));
        let mut b = Bits::new(&[0b0001_0000]);
        assert_eq!(b.vlc(&Vlc::new(&RUN_INDEX)).unwrap(), 4);
    }
}
