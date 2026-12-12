//! CAVLC: the residual blocks of 7.3.5.3.2 with the parsing processes of 9.2 (coeff_token,
//! levels, total_zeros and run_before).

use super::bits::{BitReader, Vlc};
use super::tables::{COEFF_TOKEN, RUN_BEFORE, TOTAL_ZEROS_2X2, TOTAL_ZEROS_2X4, TOTAL_ZEROS_4X4};
use super::Error;
use std::sync::OnceLock;

struct Tables {
    /// coeff_token by the column of Table 9-5: 0 <= nC < 2, 2 <= nC < 4, 4 <= nC < 8, 8 <= nC,
    /// nC = -1, nC = -2; the value is TotalCoeff * 4 + TrailingOnes.
    coeff_token: Vec<Vlc>,
    /// total_zeros by tzVlcIndex - 1, for blocks of 16 (Tables 9-7, 9-8), 4 and 8 (9-9).
    tz16: Vec<Vlc>,
    tz4: Vec<Vlc>,
    tz8: Vec<Vlc>,
    /// run_before by Min(zerosLeft, 7) - 1 (Table 9-10).
    run: Vec<Vlc>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let coeff_token = (0..6)
            .map(|col| {
                let codes: Vec<(&str, u16)> = COEFF_TOKEN.iter().filter(|r| !r.2[col].is_empty()).map(|r| (r.2[col], r.1 as u16 * 4 + r.0 as u16)).collect();
                Vlc::new(&codes)
            })
            .collect();
        let list = |t: &[&[&str]]| -> Vec<Vlc> {
            t.iter()
                .map(|codes| {
                    let c: Vec<(&str, u16)> = codes.iter().enumerate().filter(|(_, s)| !s.is_empty()).map(|(i, s)| (*s, i as u16)).collect();
                    Vlc::new(&c)
                })
                .collect()
        };
        Tables { coeff_token, tz16: list(&TOTAL_ZEROS_4X4), tz4: list(&TOTAL_ZEROS_2X2), tz8: list(&TOTAL_ZEROS_2X4), run: list(&RUN_BEFORE) }
    })
}

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// Reads one residual_block_cavlc (7.3.5.3.2) of `max` coefficients whose levels go to
/// coeff[start..=end]; `nc` is nC (9.2.1), -1 and -2 for chroma DC. Returns TotalCoeff.
/// Levels are held within +-2^(8 + bit depth) so that a lying stream cannot overflow what follows.
pub fn residual_block(r: &mut BitReader, nc: i32, start: usize, end: usize, max: usize, coeff: &mut [i32], limit: i32) -> Result<u8, Error> {
    let t = tables();
    let col = match nc {
        -1 => 4,
        -2 => 5,
        0..=1 => 0,
        2..=3 => 1,
        4..=7 => 2,
        _ => 3,
    };
    let tok = t.coeff_token[col].read(r)?;
    let total = (tok >> 2) as usize;
    let t1 = (tok & 3) as usize;
    if total == 0 {
        return Ok(0);
    }
    if total > end + 1 - start || total > max {
        return Err(bad("h264: more coefficients than the block has"));
    }
    let mut level = [0i32; 16];
    let mut suffix_len: u32 = if total > 10 && t1 < 3 { 1 } else { 0 };
    for i in 0..total {
        if i < t1 {
            level[i] = if r.flag() { -1 } else { 1 };
            continue;
        }
        // level_prefix (9.2.2.1)
        let mut prefix = 0u32;
        while !r.flag() {
            prefix += 1;
            if prefix > 32 || r.overrun() {
                return Err(bad("h264: level_prefix too long"));
            }
        }
        let suffix_size = if prefix == 14 && suffix_len == 0 {
            4
        } else if prefix >= 15 {
            prefix - 3
        } else {
            suffix_len
        };
        let suffix = if suffix_size > 0 { r.u(suffix_size) as i64 } else { 0 };
        let mut code: i64 = ((prefix.min(15) as i64) << suffix_len) + suffix;
        if prefix >= 15 && suffix_len == 0 {
            code += 15;
        }
        if prefix >= 16 {
            code += (1i64 << (prefix - 3)) - 4096;
        }
        if i == t1 && t1 < 3 {
            code += 2;
        }
        let v = if code % 2 == 0 { (code + 2) >> 1 } else { (-code - 1) >> 1 };
        let v = v.clamp(-(limit as i64), limit as i64) as i32;
        level[i] = v;
        if suffix_len == 0 {
            suffix_len = 1;
        }
        if v.unsigned_abs() > (3u32 << (suffix_len - 1)) && suffix_len < 6 {
            suffix_len += 1;
        }
    }
    // total_zeros and run_before (9.2.3)
    let mut zeros_left = if total < end + 1 - start {
        let tz = match max {
            4 => &t.tz4,
            8 => &t.tz8,
            _ => &t.tz16,
        };
        let z = tz.get(total - 1).ok_or(bad("h264: total_zeros"))?.read(r)? as usize;
        if z + total > end + 1 - start {
            return Err(bad("h264: total_zeros beyond the block"));
        }
        z
    } else {
        0
    };
    let mut runs = [0usize; 16];
    for run in runs.iter_mut().take(total - 1) {
        if zeros_left > 0 {
            let v = t.run[zeros_left.min(7) - 1].read(r)? as usize;
            if v > zeros_left {
                return Err(bad("h264: run_before beyond the zeros left"));
            }
            *run = v;
            zeros_left -= v;
        }
    }
    runs[total - 1] = zeros_left;
    // 9.2.4: the levels to their positions
    let mut pos = start;
    for i in (0..total).rev() {
        pos += runs[i];
        coeff[pos] = level[i];
        pos += 1;
    }
    Ok(total as u8)
}
