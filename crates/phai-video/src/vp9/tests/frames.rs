//! Whole frames: a tiny VP9 writer here makes a key frame with chosen modes and coefficients and
//! an inter frame with chosen motion vectors, every context worked out by hand from the spec's
//! rules (not taken from the decoder); the decoder must give back exactly the frame this file
//! computes. Then what can go wrong: cut packets, random bytes, a 65536 x 65536 header, missing
//! references, a size change, odd sizes, tiles at their limits, a long stream, lying superframe
//! indexes.

use super::super::decode::pareto_row;
use super::super::probs::{self, FrameContext};
use super::super::*;
use super::enc::{BitWriter, BoolEncoder};
use super::parts::{direct_predict, Rng};

const Q: u32 = 60;

/// The uncompressed header of a key frame, profile 0, 8 bits, no loop filter, one tile column
/// (`tile_cols_log2` more when the width allows), `tile_rows_log2` tile rows.
fn key_header(w: u32, h: u32, tile_cols_log2: u32, tile_rows_log2: u32, compressed_len: usize) -> Vec<u8> {
    let mut b = BitWriter::default();
    b.f(2, 2); // frame marker
    b.f(0, 1); // profile low
    b.f(0, 1); // profile high
    b.f(0, 1); // show_existing_frame
    b.f(0, 1); // frame_type: key
    b.f(1, 1); // show_frame
    b.f(0, 1); // error_resilient_mode
    b.f(0x49, 8);
    b.f(0x83, 8);
    b.f(0x42, 8);
    b.f(2, 3); // color_space BT.709
    b.f(0, 1); // studio range
    b.f(w - 1, 16);
    b.f(h - 1, 16);
    b.f(0, 1); // render size the same
    tail(&mut b, w, tile_cols_log2, tile_rows_log2, compressed_len);
    b.out
}

/// From refresh_frame_context on: the same for both kinds of frame here.
fn tail(b: &mut BitWriter, w: u32, tile_cols_log2: u32, tile_rows_log2: u32, compressed_len: usize) {
    tail_lf(b, w, 0, false, tile_cols_log2, tile_rows_log2, compressed_len);
}

/// The same with the loop filter's level and, when `adapt`, backward adaptation (not frame
/// parallel, the context refreshed).
fn tail_lf(b: &mut BitWriter, w: u32, lf: u32, adapt: bool, tile_cols_log2: u32, tile_rows_log2: u32, compressed_len: usize) {
    b.f(adapt as u32, 1); // refresh_frame_context
    b.f(!adapt as u32, 1); // frame_parallel_decoding_mode
    b.f(0, 2); // frame_context_idx
    b.f(lf, 6); // loop filter level
    b.f(0, 3); // sharpness
    b.f(0, 1); // mode_ref_delta_enabled
    b.f(Q, 8); // base_q_idx
    b.f(0, 1);
    b.f(0, 1);
    b.f(0, 1);
    b.f(0, 1); // segmentation off
    // tile columns: increment bits up to the most the width allows
    let sb_cols = w.div_ceil(64);
    let mut max_log2 = 1;
    while (sb_cols >> max_log2) >= 4 {
        max_log2 += 1;
    }
    let max_log2 = max_log2 - 1;
    let mut min_log2 = 0;
    while (64 << min_log2) < sb_cols {
        min_log2 += 1;
    }
    let mut k = min_log2;
    while k < max_log2 {
        if k < tile_cols_log2 {
            b.f(1, 1);
            k += 1;
        } else {
            b.f(0, 1);
            break;
        }
    }
    match tile_rows_log2 {
        0 => b.f(0, 1),
        1 => {
            b.f(1, 1);
            b.f(0, 1)
        }
        _ => {
            b.f(1, 1);
            b.f(1, 1)
        }
    }
    b.f(compressed_len as u32, 16);
}

/// The uncompressed header of an inter frame predicting from slot 0, its size taken from it.
fn inter_header(w: u32, compressed_len: usize) -> Vec<u8> {
    let mut b = BitWriter::default();
    b.f(2, 2);
    b.f(0, 1);
    b.f(0, 1);
    b.f(0, 1); // show_existing_frame
    b.f(1, 1); // frame_type: inter
    b.f(1, 1); // show_frame
    b.f(0, 1); // error_resilient_mode
    b.f(0, 2); // reset_frame_context
    b.f(0x01, 8); // refresh slot 0
    for _ in 0..3 {
        b.f(0, 3); // ref_frame_idx: slot 0
        b.f(0, 1); // sign bias
    }
    b.f(1, 1); // found_ref: the size of LAST
    b.f(0, 1); // render size the same
    b.f(1, 1); // allow_high_precision_mv
    b.f(0, 1); // not switchable
    b.f(1, 2); // literal 1: EIGHTTAP (regular)
    tail(&mut b, w, 0, 0, compressed_len);
    b.out
}

/// The compressed header with nothing updated: ONLY_4X4, no coefficient updates, and for an
/// inter frame every update flag of the rest left off.
fn compressed_header(inter: bool) -> Vec<u8> {
    compressed_header_tx(inter, false)
}

/// The same, with ALLOW_32X32 when `big` (then one "no update" bit for each of the four sizes).
fn compressed_header_tx(inter: bool, big: bool) -> Vec<u8> {
    let mut e = BoolEncoder::new();
    if big {
        e.literal(3, 2); // ALLOW_32X32
        e.literal(0, 1); // not TX_MODE_SELECT
        for _ in 0..4 {
            e.literal(0, 1);
        }
    } else {
        e.literal(0, 2); // tx_mode ONLY_4X4
        e.literal(0, 1); // no coefficient update for 4x4
    }
    let mut flags = 3; // skip
    if inter {
        flags += 21 + 4 + 10 + 36 + 48; // inter_mode, is_inter, single_ref, y_mode, partition
        flags += 3 + 2 * (1 + 10 + 1 + 10) + 2 * (2 * 3 + 3) + 2 * 2; // mv probs, hp included
    }
    for _ in 0..flags {
        e.put(false, 252);
    }
    e.finish()
}

fn packet(header: Vec<u8>, compressed: Vec<u8>, tiles: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out = header;
    out.extend_from_slice(&compressed);
    let n = tiles.len();
    for (i, t) in tiles.into_iter().enumerate() {
        if i + 1 < n {
            out.extend_from_slice(&(t.len() as u32).to_be_bytes());
        }
        out.extend_from_slice(&t);
    }
    out
}

/// The key frame: 16 x 8, two 8x8 blocks. A is DC_PRED with 4x4 transforms, its first 4x4 holding
/// DC = 2 and coefficient 1 (the first column of the first row) = -1; B is H_PRED and skipped.
fn key_frame() -> Vec<u8> {
    let fc = FrameContext::default();
    let mut e = BoolEncoder::new();
    // 64x64 and 32x32: split without a read (no rows or columns past their middle);
    // 16x16 at (0,0): has columns only, so one bit at probs[1], context 4 (16x16, nothing around)
    e.put(true, probs::KF_PARTITION[4][1]);
    // 8x8 at (0,0): context 0, NONE
    e.tree(&probs::PARTITION_TREE, &probs::KF_PARTITION[0], 0);
    // block A: skip (context 0) no, DC_PRED (above and left both DC for none), uv DC
    e.put(false, fc.skip[0]);
    e.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[0][0], intra::DC_PRED as usize);
    e.tree(&probs::INTRA_MODE_TREE, &probs::KF_UV_MODE[0], intra::DC_PRED as usize);
    // its tokens: luma 4x4 number 0, context 0
    let p = &fc.coef[0][0][0];
    let c0 = p[0][0];
    e.put(true, c0[0]); // more
    e.put(true, c0[1]); // not zero
    e.put(true, c0[2]); // not one
    e.tree(&probs::TOKEN_TREE_HIGH, &pareto_row(c0[2]), 2); // TWO
    e.put(false, 128); // +
    // c = 1 is position 4: its neighbours are position 0 twice (energy of TWO = 2): (1+2+2)>>1 = 2, band 1
    let c1 = p[1][2];
    e.put(true, c1[0]); // more
    e.put(false, c1[1]); // ZERO
    // c = 2 is position 1: neighbours position 0 twice again: context 2, band 1; no end check
    e.put(true, c1[1]);
    e.put(false, c1[2]); // ONE
    e.put(true, 128); // -
    // c = 3 is position 5: neighbours 1 (ONE: 1) and 4 (ZERO): (1+1+0)>>1 = 1, band 2: the end
    e.put(false, p[2][1][0]);
    // 4x4 number 1: left has coefficients, above none: context 1; number 2 the same; number 3 none
    e.put(false, p[0][1][0]);
    e.put(false, p[0][1][0]);
    e.put(false, p[0][0][0]);
    // chroma: nothing around: context 0
    e.put(false, fc.coef[0][1][0][0][0][0]);
    e.put(false, fc.coef[0][1][0][0][0][0]);
    // 8x8 at (0,1): above none, left an 8x8 (its left context 0b1110, bit 0 clear): context 0
    e.tree(&probs::PARTITION_TREE, &probs::KF_PARTITION[0], 0);
    // block B: skip (left not skipped: context 0) yes, H_PRED (above none: DC; left DC), uv DC
    e.put(true, fc.skip[0]);
    e.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[0][0], intra::H_PRED as usize);
    e.tree(&probs::INTRA_MODE_TREE, &probs::KF_UV_MODE[intra::H_PRED as usize], intra::DC_PRED as usize);
    let tile = e.finish();
    let comp = compressed_header(false);
    packet(key_header(16, 8, 0, 0, comp.len()), comp, vec![tile])
}

/// The motion vectors of the inter frame (in 1/8 samples): C reads it as NEWMV, D takes it as
/// NEARESTMV from C.
const MV: (i32, i32) = (3, -10);

/// The inter frame: 16 x 8, both blocks skipped inter blocks from LAST.
fn inter_frame() -> Vec<u8> {
    let fc = FrameContext::default();
    let mut e = BoolEncoder::new();
    e.put(true, fc.partition[4][1]);
    e.tree(&probs::PARTITION_TREE, &fc.partition[0], 0);
    // block C: skip (context 0), inter (context 0: nothing around), LAST (single_ref_p1, context 2
    // with nothing around), NEWMV (context 2: no neighbour gives a counter, BOTH_PREDICTED_MV)
    e.put(true, fc.skip[0]);
    e.put(true, fc.is_inter[0]);
    e.put(false, fc.single_ref[2][0]);
    e.tree(&probs::INTER_MODE_TREE, &fc.inter_mode[2], 3);
    // the vector against a best of zero (high precision allowed and used): both components
    e.tree(&probs::MV_JOINT_TREE, &fc.mv_joint, 3);
    for (i, v) in [MV.0, MV.1].into_iter().enumerate() {
        let m = v.unsigned_abs() as usize - 1; // class 0: d, fr, hp
        e.put(v < 0, fc.mv_sign[i]);
        e.tree(&probs::MV_CLASS_TREE, &fc.mv_class[i], 0);
        let d = m >> 3;
        e.put(d == 1, fc.mv_class0_bit[i]);
        e.tree(&probs::MV_FR_TREE, &fc.mv_class0_fr[i][d], (m >> 1) & 3);
        e.put(m & 1 == 1, fc.mv_class0_hp[i]);
    }
    // 8x8 at (0,1): context 0
    e.tree(&probs::PARTITION_TREE, &fc.partition[0], 0);
    // block D: skip (left skipped: context 1), inter (left inter: 2 * 0 = 0), LAST (left a single
    // LAST: context 4), NEARESTMV (left NEWMV: counter 1, NEW_PLUS_NON_INTRA = 3)
    e.put(true, fc.skip[1]);
    e.put(true, fc.is_inter[0]);
    e.put(false, fc.single_ref[4][0]);
    e.tree(&probs::INTER_MODE_TREE, &fc.inter_mode[3], 0);
    let tile = e.finish();
    let comp = compressed_header(true);
    packet(inter_header(16, comp.len()), comp, vec![tile])
}

/// The key frame as the spec builds it, computed here: [Y 16x8, U 8x4, V 8x4].
fn key_expected() -> [Vec<u16>; 3] {
    let mut y = vec![0u16; 16 * 8];
    // A's first 4x4: 128 and the residual of DC 2 * dc_q and position 1 = -ac_q
    let mut coef = vec![0i32; 16];
    coef[0] = 2 * quant::dc_q(8, Q as i32, 0);
    coef[1] = -quant::ac_q(8, Q as i32, 0);
    transform::inverse_2d(&mut coef, 0, transform::DCT_DCT, false, 4);
    for r in 0..4 {
        for c in 0..4 {
            y[r * 16 + c] = (128 + coef[r * 4 + c]).clamp(0, 255) as u16;
        }
    }
    // the second 4x4: DC from the left column only
    let v1 = ((0..4).map(|r| y[r * 16 + 3] as u32).sum::<u32>() + 2) >> 2;
    // the third: DC from the row above only
    let v2 = ((0..4).map(|c| y[3 * 16 + c] as u32).sum::<u32>() + 2) >> 2;
    // the fourth: both, the second's last row and the third's last column
    let v3 = (4 * v1 + 4 * v2 + 4) >> 3;
    for r in 0..4 {
        for c in 4..8 {
            y[r * 16 + c] = v1 as u16;
            y[(r + 4) * 16 + c - 4] = v2 as u16;
            y[(r + 4) * 16 + c] = v3 as u16;
        }
    }
    // B: each row its left neighbour's last sample
    for r in 0..8 {
        for c in 8..16 {
            y[r * 16 + c] = y[r * 16 + 7];
        }
    }
    [y, vec![128; 32], vec![128; 32]]
}

fn inter_expected(key: &[Vec<u16>; 3]) -> [Vec<u16>; 3] {
    let mut out = [vec![0u16; 128], vec![0u16; 32], vec![0u16; 32]];
    for pl in 0..3 {
        let (w, h) = if pl == 0 { (16usize, 8usize) } else { (8, 4) };
        let r = inter::RefPlane { data: &key[pl], stride: w, width: w, height: h };
        let bs = if pl == 0 { 8 } else { 4 };
        // luma moves by the vector in 1/16 samples (twice the 1/8), 4:2:0 chroma by the vector itself
        let (dy, dx) = if pl == 0 { (MV.0 * 2, MV.1 * 2) } else { (MV.0, MV.1) };
        for blk in 0..2 {
            let x0 = blk * bs;
            let p = inter::Pos { x: (x0 as i64) * 16 + dx as i64, y: dy as i64, step_x: 16, step_y: 16 };
            let pred = direct_predict(&r, bs, bs, p, 0, 8);
            for yy in 0..bs {
                for xx in 0..bs {
                    out[pl][yy * w + x0 + xx] = pred[yy * bs + xx];
                }
            }
        }
    }
    out
}

fn planes(f: &Frame) -> [Vec<u16>; 3] {
    f.planes.each_ref().map(|p| p.to_vec())
}

#[test]
fn a_key_frame_with_chosen_modes_and_coefficients_comes_back_exactly() {
    let mut d = Decoder::new();
    let out = d.decode(&key_frame()).expect("the key frame");
    assert_eq!(out.len(), 1);
    let f = &out[0];
    assert_eq!((f.width, f.height, f.bit_depth, f.subsampling_x, f.subsampling_y), (16, 8, 8, true, true));
    assert_eq!(planes(f), key_expected());
    // and the residual really did something: the first 4x4 is not flat
    let y = &f.planes[0];
    assert_ne!(y[0], y[3]);
}

#[test]
fn an_inter_frame_with_chosen_motion_vectors_comes_back_exactly() {
    let mut d = Decoder::new();
    let key = d.decode(&key_frame()).unwrap();
    assert_eq!(planes(&key[0]), key_expected());
    let out = d.decode(&inter_frame()).expect("the inter frame");
    assert_eq!(out.len(), 1);
    let want = inter_expected(&key_expected());
    assert_eq!(planes(&out[0]), want);
    // the vector moved the picture: it is not the key frame again
    assert_ne!(want[0], key_expected()[0]);
}

#[test]
fn the_inter_frame_alone_waits_for_a_key_frame() {
    let mut d = Decoder::new();
    assert!(d.decode(&inter_frame()).is_err(), "no reference yet");
    assert!(d.decode(&inter_frame()).is_err(), "still none");
    assert_eq!(d.decode(&key_frame()).unwrap().len(), 1);
    assert_eq!(d.decode(&inter_frame()).unwrap().len(), 1);
}

#[test]
fn every_cut_of_the_packets_is_survived() {
    let key = key_frame();
    let inter = inter_frame();
    for n in 0..key.len() {
        let mut d = Decoder::new();
        let _ = d.decode(&key[..n]);
        // after a broken key frame, the whole one still decodes
        assert_eq!(d.decode(&key).unwrap().len(), 1, "after the key frame cut at {n}");
    }
    for n in 0..inter.len() {
        let mut d = Decoder::new();
        d.decode(&key).unwrap();
        let _ = d.decode(&inter[..n]);
        // a broken inter frame: the next key frame brings it back
        let _ = d.decode(&inter);
        assert_eq!(d.decode(&key).unwrap().len(), 1, "after the inter frame cut at {n}");
        assert_eq!(d.decode(&inter).unwrap().len(), 1);
    }
}

#[test]
fn random_bytes_and_changed_bytes_never_panic() {
    let mut rng = Rng(0xfeed_beef);
    let key = key_frame();
    let inter = inter_frame();
    let mut d = Decoder::new();
    for i in 0..3000 {
        let pkt: Vec<u8> = match i % 3 {
            0 => (0..rng.below(600)).map(|_| rng.next() as u8).collect(),
            1 => {
                let mut p = key.clone();
                for _ in 0..1 + rng.below(4) {
                    let at = rng.below(p.len() as u64) as usize;
                    p[at] ^= 1 << rng.below(8);
                }
                p
            }
            _ => {
                let mut p = inter.clone();
                let at = rng.below(p.len() as u64) as usize;
                p[at] = rng.next() as u8;
                p
            }
        };
        if let Ok(frames) = d.decode(&pkt) {
            for f in frames {
                for k in 0..3 {
                    let (w, h) = f.plane_size(k);
                    assert_eq!(f.planes[k].len(), w * h);
                }
            }
        }
    }
    // and it still decodes a good stream afterwards
    assert_eq!(d.decode(&key).unwrap().len(), 1);
    assert_eq!(d.decode(&inter).unwrap().len(), 1);
}

#[test]
fn a_65536_square_header_is_refused_before_anything_is_allocated() {
    let comp = compressed_header(false);
    let pkt = packet(key_header(65536, 65536, 0, 0, comp.len()), comp, vec![BoolEncoder::new().finish()]);
    let t = std::time::Instant::now();
    let mut d = Decoder::new();
    assert!(d.decode(&pkt).is_err());
    assert!(t.elapsed().as_millis() < 500, "took {:?}", t.elapsed());
    // the largest area is 36 million samples, however it is shaped
    for (w, h) in [(16384, 4096), (65536, 1024), (1024, 65536)] {
        let comp = compressed_header(false);
        let pkt = packet(key_header(w, h, 0, 0, comp.len()), comp, vec![BoolEncoder::new().finish()]);
        let t = std::time::Instant::now();
        assert!(d.decode(&pkt).is_err(), "{w}x{h}");
        assert!(t.elapsed().as_millis() < 500, "{w}x{h} took {:?}", t.elapsed());
    }
}

/// A key frame of every block skipped and DC (so every sample 128), any size, `tile_cols_log2`
/// tile columns and `tile_rows_log2` tile rows: each 64x64 is one 64x32 block (HORZ, the lower half
/// outside when the frame is 8 high) or split down to 8x8 NONE blocks when it is small.
fn flat_key_frame(w: u32, h: u32, tile_cols_log2: u32, tile_rows_log2: u32) -> Vec<u8> {
    assert!(h <= 8, "one row of 8x8 blocks");
    let fc = FrameContext::default();
    let mi_cols = w.div_ceil(8) as usize;
    let sb_cols = mi_cols.div_ceil(8);
    let tc = 1usize << tile_cols_log2;
    let tr = 1usize << tile_rows_log2;
    let mut tiles = Vec::new();
    for row in 0..tr {
        // one row of superblocks: only the last tile row holds it ((1 * i) >> log2 = 0 for the rest)
        let has_row = row == tr - 1;
        for col in 0..tc {
            let mut e = BoolEncoder::new();
            if has_row {
                let s0 = (col * sb_cols) >> tile_cols_log2;
                let s1 = ((col + 1) * sb_cols) >> tile_cols_log2;
                for s in s0..s1 {
                    let c = s * 8;
                    if c + 4 < mi_cols {
                        // 64x64 with columns past its middle but no rows: one bit; left context set
                        // by the 64x32 before it in the tile (0b1000, bit 3), above clear
                        let ctx = 12 + if s > s0 { 2 } else { 0 };
                        e.put(false, probs::KF_PARTITION[ctx][1]); // HORZ
                        e.put(true, fc.skip[(s > s0) as usize]); // left skipped after the first
                        e.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[0][0], 0);
                        e.tree(&probs::INTRA_MODE_TREE, &probs::KF_UV_MODE[0], 0);
                    } else {
                        // one 8x8 column: every split above it is made without a read
                        assert_eq!(mi_cols, 1, "narrow frames are one block wide here");
                        e.tree(&probs::PARTITION_TREE, &probs::KF_PARTITION[0], 0);
                        e.put(true, fc.skip[0]);
                        e.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[0][0], 0);
                        e.tree(&probs::INTRA_MODE_TREE, &probs::KF_UV_MODE[0], 0);
                    }
                }
            }
            tiles.push(e.finish());
        }
    }
    let comp = compressed_header(false);
    packet(key_header(w, h, tile_cols_log2, tile_rows_log2, comp.len()), comp, tiles)
}

fn all_128(f: &Frame) -> bool {
    f.planes.iter().all(|p| p.iter().all(|&v| v == 128))
}

#[test]
fn odd_sizes_decode_to_their_own_size() {
    for (w, h) in [(1u32, 1u32), (7, 3), (8, 8), (5, 8)] {
        let mut d = Decoder::new();
        let out = d.decode(&flat_key_frame(w, h, 0, 0)).unwrap_or_else(|e| panic!("{w}x{h}: {e}"));
        let f = &out[0];
        assert_eq!((f.width, f.height), (w, h));
        assert_eq!(f.plane_size(1), (w.div_ceil(2) as usize, h.div_ceil(2) as usize));
        assert!(all_128(f), "{w}x{h}");
    }
}

#[test]
fn tiles_at_their_limits() {
    // 4096 wide: 64 superblocks, at most 16 tile columns (each 4 superblocks wide) and 4 tile
    // rows, three of them empty here (one row of superblocks)
    for (cols, rows) in [(0u32, 0u32), (4, 0), (4, 2), (2, 1)] {
        let mut d = Decoder::new();
        let out = d.decode(&flat_key_frame(4096, 8, cols, rows)).unwrap_or_else(|e| panic!("{cols} {rows}: {e}"));
        assert_eq!((out[0].width, out[0].height), (4096, 8));
        assert!(all_128(&out[0]), "tile columns 2^{cols}, rows 2^{rows}");
    }
    // a tile size field that points past the packet is an error
    let mut pkt = flat_key_frame(4096, 8, 4, 0);
    let mut d = Decoder::new();
    let at = pkt.len() - 1;
    pkt.truncate(at - 40);
    assert!(d.decode(&pkt).is_err());
}

#[test]
fn a_size_change_mid_stream() {
    let mut d = Decoder::new();
    assert_eq!(d.decode(&key_frame()).unwrap()[0].width, 16);
    assert_eq!(d.decode(&inter_frame()).unwrap()[0].width, 16);
    let out = d.decode(&flat_key_frame(7, 3, 0, 0)).unwrap();
    assert_eq!((out[0].width, out[0].height), (7, 3));
    // the inter frame takes its size from slot 0, which is now 7x3: it decodes at that size or
    // is refused, but never panics
    if let Ok(f) = d.decode(&inter_frame()) {
        assert_eq!((f[0].width, f[0].height), (7, 3));
    }
    let out = d.decode(&key_frame()).unwrap();
    assert_eq!((out[0].width, out[0].height), (16, 8));
}

#[test]
fn a_long_stream_keeps_its_memory() {
    // a 10-hour stream is the same frames over and over: what the decoder holds must stop growing
    // after the first ones (30 000 packets here, about 17 minutes at 30 a second). The inter frame
    // follows a key frame each time (after another inter frame its NEWMV would add to the vector
    // taken from the frame before, growing each time); every third packet shows slot 0 again
    // (show_existing_frame: marker, profile 0, the flag, slot 0).
    let key = key_frame();
    let inter = inter_frame();
    let again = [0x88u8];
    let mut d = Decoder::new();
    d.decode(&key).unwrap();
    d.decode(&inter).unwrap();
    let held = d.footprint();
    for i in 0..30_000 {
        let pkt: &[u8] = match i % 3 {
            0 => &key,
            1 => &inter,
            _ => &again,
        };
        assert_eq!(d.decode(pkt).unwrap().len(), 1, "packet {i}");
        if i % 1000 == 999 {
            assert!(d.footprint() <= held, "frame {i}: {} > {held}", d.footprint());
        }
    }
}

/// A superframe: the frames, then the index (marker, sizes in `mag` bytes, marker).
fn superframe(frames: &[&[u8]], mag: usize) -> Vec<u8> {
    let marker = 0xc0 | (((mag - 1) as u8) << 3) | (frames.len() - 1) as u8;
    let mut out = Vec::new();
    for f in frames {
        out.extend_from_slice(f);
    }
    out.push(marker);
    for f in frames {
        for b in 0..mag {
            out.push((f.len() >> (8 * b)) as u8);
        }
    }
    out.push(marker);
    out
}

#[test]
fn superframes_and_lying_indexes() {
    let key = key_frame();
    let inter = inter_frame();
    // a true one: two frames shown, in order
    for mag in 1..=4 {
        if key.len() >= 1 << (8 * mag.min(3)) && mag == 1 {
            continue;
        }
        let sf = superframe(&[&key, &inter], mag.max(2));
        let mut d = Decoder::new();
        assert_eq!(d.decode(&sf).unwrap().len(), 2, "mag {mag}");
    }
    // sizes larger than the data, a zero size, the end marker not matching, a cut index
    let good = superframe(&[&key, &inter], 2);
    let mut lies: Vec<Vec<u8>> = Vec::new();
    let mut p = good.clone();
    let n = p.len();
    p[n - 5] = 0xff; // first size's low byte
    p[n - 4] = 0xff;
    lies.push(p);
    let mut p = good.clone();
    p[n - 3] = 0; // second size zero
    p[n - 2] = 0;
    lies.push(p);
    let mut p = good.clone();
    p[n - 6] ^= 1; // the first marker no longer matches the last
    lies.push(p);
    lies.push(good[..n - 1].to_vec());
    lies.push(vec![0xc1]);
    lies.push(vec![0xc1, 0xc1]);
    lies.push(vec![0xc9, 0, 0, 0, 0, 0xc9]);
    for (i, l) in lies.iter().enumerate() {
        let mut d = Decoder::new();
        let _ = d.decode(l);
        assert_eq!(d.decode(&key).unwrap().len(), 1, "after lie {i}");
    }
}


/// A 1920x1080 key frame of 64x64 blocks (every one NONE, skipped, DC; 32x32 transforms), then
/// an inter frame whose 64x64 blocks all move by MV (the first by NEWMV, the rest NEARESTMV from
/// their neighbours): the prediction of a whole frame at sub-sample positions.
fn big_frames() -> (Vec<u8>, Vec<u8>) {
    let (w, h) = (1920u32, 1080u32);
    let sb_cols = 30usize;
    let sb_rows = 17usize;
    let fc = FrameContext::default();
    // key frame
    let mut e = BoolEncoder::new();
    for r in 0..sb_rows {
        for c in 0..sb_cols {
            // a 64x64 with rows and columns past its middle (the last row: 128 + 4 < 135): the
            // tree at context 12 (64x64; NONE leaves 0 above and left)
            e.tree(&probs::PARTITION_TREE, &probs::KF_PARTITION[12], 0);
            e.put(true, fc.skip[(r > 0) as usize + (c > 0) as usize]);
            e.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[0][0], 0);
            e.tree(&probs::INTRA_MODE_TREE, &probs::KF_UV_MODE[0], 0);
        }
    }
    let tile = e.finish();
    let comp = compressed_header_tx(false, true);
    let key = packet(key_header(w, h, 0, 0, comp.len()), comp, vec![tile]);
    // inter frame
    let mut e = BoolEncoder::new();
    for r in 0..sb_rows {
        for c in 0..sb_cols {
            e.tree(&probs::PARTITION_TREE, &fc.partition[12], 0);
            e.put(true, fc.skip[(r > 0) as usize + (c > 0) as usize]);
            e.put(true, fc.is_inter[0]);
            e.put(false, fc.single_ref[if r == 0 && c == 0 { 2 } else { 4 }][0]);
            if r == 0 && c == 0 {
                e.tree(&probs::INTER_MODE_TREE, &fc.inter_mode[2], 3);
                e.tree(&probs::MV_JOINT_TREE, &fc.mv_joint, 3);
                for (i, v) in [MV.0, MV.1].into_iter().enumerate() {
                    let m = v.unsigned_abs() as usize - 1;
                    e.put(v < 0, fc.mv_sign[i]);
                    e.tree(&probs::MV_CLASS_TREE, &fc.mv_class[i], 0);
                    let d = m >> 3;
                    e.put(d == 1, fc.mv_class0_bit[i]);
                    e.tree(&probs::MV_FR_TREE, &fc.mv_class0_fr[i][d], (m >> 1) & 3);
                    e.put(m & 1 == 1, fc.mv_class0_hp[i]);
                }
            } else {
                // the counter of the first two neighbours (above at col + 3, left at row + 3): NEWMV
                // counts 1, NEARESTMV 0; 1 gives NEW_PLUS_NON_INTRA (3), 0 BOTH_PREDICTED_MV (2)
                let new_next = (r == 0 && c == 1) || (r == 1 && c == 0);
                e.tree(&probs::INTER_MODE_TREE, &fc.inter_mode[if new_next { 3 } else { 2 }], 0);
            }
        }
    }
    let tile = e.finish();
    let comp = compressed_header_tx(true, false);
    let mut b = BitWriter::default();
    b.f(2, 2);
    b.f(0, 1);
    b.f(0, 1);
    b.f(0, 1);
    b.f(1, 1);
    b.f(1, 1);
    b.f(0, 1);
    b.f(0, 2);
    b.f(0x01, 8);
    for _ in 0..3 {
        b.f(0, 3);
        b.f(0, 1);
    }
    b.f(1, 1);
    b.f(0, 1);
    b.f(1, 1);
    b.f(0, 1);
    b.f(1, 2);
    tail(&mut b, w, 0, 0, comp.len());
    let inter = packet(b.out, comp, vec![tile]);
    (key, inter)
}

#[test]
fn a_whole_1080p_frame_moves_by_its_vector() {
    let (key, inter) = big_frames();
    let mut d = Decoder::new();
    let k = d.decode(&key).expect("1080p key frame");
    assert_eq!((k[0].width, k[0].height), (1920, 1080));
    assert!(all_128(&k[0]));
    let f = d.decode(&inter).expect("1080p inter frame");
    // a flat picture moved is the same flat picture
    assert!(all_128(&f[0]));
}

/// The speed: `cargo test --release -p phai-video -- --ignored vp9_speed --nocapture`.
#[test]
#[ignore]
fn vp9_speed_at_1080p() {
    let (key, inter) = big_frames();
    let mut d = Decoder::new();
    let n = 60;
    let (mut tk, mut ti) = (0f64, 0f64);
    for _ in 0..n {
        let t = std::time::Instant::now();
        d.decode(&key).unwrap();
        tk += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        d.decode(&inter).unwrap();
        ti += t.elapsed().as_secs_f64();
    }
    eprintln!("1080p: key frames {:.2} ms each, inter frames {:.2} ms each ({:.0} a second)", tk * 1000.0 / n as f64, ti * 1000.0 / n as f64, n as f64 / ti);
}


// ---- tile columns on threads ----

/// A key frame and inter frames whose tiles are random bits (every mode, size, vector and
/// coefficient the bits happen to say), `cols_log2` tile columns and `rows_log2` tile rows in
/// every frame, the loop filter at `lf`, the counts adapted after each frame.
fn random_tiled_stream(seed: u64, w: u32, h: u32, lf: u32, cols_log2: u32, rows_log2: u32, inters: usize) -> Vec<Vec<u8>> {
    let mut rng = Rng(seed);
    let mut tiles = |n: usize| -> Vec<Vec<u8>> {
        (0..n)
            .map(|_| {
                let mut t: Vec<u8> = (0..60_000).map(|_| rng.next() as u8).collect();
                t[0] &= 0x7f; // the bool decoder's marker bit
                t
            })
            .collect()
    };
    let n = 1usize << (cols_log2 + rows_log2);
    let mut out = Vec::new();
    let comp = compressed_header_tx(false, true);
    let mut b = BitWriter::default();
    b.f(2, 2);
    b.f(0, 1);
    b.f(0, 1);
    b.f(0, 1); // show_existing_frame
    b.f(0, 1); // key
    b.f(1, 1); // shown
    b.f(0, 1); // error_resilient_mode
    b.f(0x49, 8);
    b.f(0x83, 8);
    b.f(0x42, 8);
    b.f(2, 3);
    b.f(0, 1);
    b.f(w - 1, 16);
    b.f(h - 1, 16);
    b.f(0, 1);
    tail_lf(&mut b, w, lf, true, cols_log2, rows_log2, comp.len());
    out.push(packet(b.out, comp, tiles(n)));
    for _ in 0..inters {
        let comp = compressed_header_tx(true, false);
        let mut b = BitWriter::default();
        b.f(2, 2);
        b.f(0, 1);
        b.f(0, 1);
        b.f(0, 1);
        b.f(1, 1); // inter
        b.f(1, 1);
        b.f(0, 1);
        b.f(0, 2); // reset_frame_context
        b.f(0x01, 8); // refresh slot 0
        for _ in 0..3 {
            b.f(0, 3);
            b.f(0, 1);
        }
        b.f(1, 1); // found_ref
        b.f(0, 1);
        b.f(1, 1); // allow_high_precision_mv
        b.f(1, 1); // switchable filters
        tail_lf(&mut b, w, lf, true, cols_log2, rows_log2, comp.len());
        out.push(packet(b.out, comp, tiles(n)));
    }
    out
}

/// What a decoder made of packets: for each, its frames' samples or that it was an error.
fn decode_all(d: &mut Decoder, packets: &[Vec<u8>]) -> Vec<Result<Vec<[Vec<u16>; 3]>, ()>> {
    packets.iter().map(|p| d.decode(p).map(|fs| fs.iter().map(planes).collect()).map_err(|_| ())).collect()
}

#[test]
fn tile_columns_on_threads_give_the_same_frames() {
    // odd sizes (a last tile column narrower than the rest, a last superblock row cut short),
    // tile rows (a column's tiles in order down it), the loop filter on frames large enough for
    // its threads (4096 mi and more) and on small ones, 2 to 8 tile columns
    let mut good = 0;
    for (seed, w, h, lf, cols, rows) in [(1u64, 1100u32, 520u32, 20u32, 2u32, 1u32), (2, 1096, 136, 36, 2, 0), (3, 520, 72, 10, 1, 0), (4, 2050, 300, 63, 3, 2), (5, 1024, 600, 0, 2, 1)] {
        let packets = random_tiled_stream(seed, w, h, lf, cols, rows, 3);
        let mut d = Decoder::new();
        d.set_threads(1);
        let want = decode_all(&mut d, &packets);
        good += want.iter().filter(|r| r.is_ok()).count();
        for threads in [2usize, 3, 8, 0] {
            let mut d = Decoder::new();
            d.set_threads(threads);
            let got = decode_all(&mut d, &packets);
            assert!(got == want, "{w}x{h}, 2^{cols} tile columns, 2^{rows} rows, {threads} threads: not the frames one thread made");
        }
    }
    // the random bits decode to frames, not only to errors
    assert!(good >= 8, "only {good} packets decoded");
}

#[test]
fn sixty_four_tile_columns() {
    // 16384 wide: 256 superblocks, 64 tile columns of 4; each thread takes several columns
    for threads in [1usize, 5, 0] {
        let mut d = Decoder::new();
        d.set_threads(threads);
        let out = d.decode(&flat_key_frame(16384, 8, 6, 0)).unwrap_or_else(|e| panic!("{threads} threads: {e}"));
        assert_eq!((out[0].width, out[0].height), (16384, 8));
        assert!(all_128(&out[0]), "{threads} threads");
    }
}

#[test]
fn lying_tile_sizes_on_threads_are_errors() {
    let good = random_tiled_stream(7, 1100, 520, 20, 2, 1, 0).remove(0);
    let comp_end = {
        // where the first tile's size is: after the headers (the uncompressed header's last
        // 16 bits are the compressed header's size)
        let mut d = Decoder::new();
        d.set_threads(4);
        assert!(d.decode(&good).is_ok());
        good.len() - 8 * 60_000 - 7 * 4
    };
    let mut cases: Vec<Vec<u8>> = Vec::new();
    // each size in turn: past the data, zero, cut short
    for k in 0..7 {
        let at = comp_end + k * (60_000 + 4);
        for v in [u32::MAX, 0, 60_000 * 8, 1] {
            let mut p = good.clone();
            p[at..at + 4].copy_from_slice(&v.to_be_bytes());
            cases.push(p);
        }
    }
    cases.push(good[..comp_end + 2].to_vec());
    cases.push(good[..good.len() / 2].to_vec());
    for (i, p) in cases.iter().enumerate() {
        for threads in [1usize, 4] {
            let mut d = Decoder::new();
            d.set_threads(threads);
            let _ = d.decode(p);
            // and the good frame decodes after it
            assert!(d.decode(&good).is_ok(), "case {i}, {threads} threads");
        }
    }
    // a size past the data is refused before any tile is decoded
    let mut p = good.clone();
    p[comp_end..comp_end + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    let mut d = Decoder::new();
    assert_eq!(d.decode(&p), Err(Error::Bad("a tile larger than the frame")));
}

#[test]
fn a_panic_in_a_tile_column_is_an_error_not_a_crash() {
    use std::sync::atomic::Ordering;
    // 1096 wide (137 mi columns, a width no other test uses): the tile column from mi 72 panics
    let packets = random_tiled_stream(2, 1096, 136, 36, 2, 0, 1);
    let mut d = Decoder::new();
    d.set_threads(1);
    let want = decode_all(&mut d, &packets);
    assert!(want[0].is_ok(), "the key frame decodes");
    for threads in [4usize, 2] {
        for col in [0u64, 72, 104] {
            super::super::decode::PANIC_AT.store(137 << 32 | col, Ordering::Relaxed);
            let mut d = Decoder::new();
            d.set_threads(threads);
            let r = d.decode(&packets[0]);
            super::super::decode::PANIC_AT.store(u64::MAX, Ordering::Relaxed);
            assert!(r.is_err(), "{threads} threads, column {col}: {r:?}");
            // the decoder goes on: the same key frame again is the frame one thread made
            let again = d.decode(&packets[0]).map(|fs| fs.iter().map(planes).collect::<Vec<_>>()).map_err(|_| ());
            assert!(again == want[0], "{threads} threads, column {col}");
        }
    }
}
