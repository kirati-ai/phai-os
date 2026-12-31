//! U4: Independent f64 SBC decoder written straight from A2DP v1.3.2 chapter 12 pseudo-code.
//! Shares NO functions, tables, or constants with `phai_a2dp::sbc`.

use phai_a2dp::sbc::{AllocMethod, Blocks, ChannelMode, Config, Decoder, Encoder, SampleRate, Subbands, MAX_FRAME_LEN};

const J_OFF4: [[i32; 4]; 4] = [[-1, 0, 0, 0], [-2, 0, 0, 1], [-2, 0, 0, 1], [-2, 0, 0, 1]];
const J_OFF8: [[i32; 8]; 4] = [
    [-2, 0, 0, 0, 0, 0, 0, 1],
    [-3, 0, 0, 0, 0, 0, 1, 2],
    [-4, 0, 0, 0, 0, 0, 1, 2],
    [-4, 0, 0, 0, 0, 0, 1, 2],
];

const J_P4: [f64; 40] = [
     0.00000000E+00,  5.36548976E-04,  1.49188357E-03,  2.73370904E-03,
     3.83720193E-03,  3.89205149E-03,  1.86581691E-03, -3.06012286E-03,
     1.09137620E-02,  2.04385087E-02,  2.88757392E-02,  3.21939290E-02,
     2.58767811E-02,  6.13245186E-03, -2.88217274E-02, -7.76463494E-02,
     1.35593274E-01,  1.94987841E-01,  2.46636662E-01,  2.81828203E-01,
     2.94315332E-01,  2.81828203E-01,  2.46636662E-01,  1.94987841E-01,
    -1.35593274E-01, -7.76463494E-02, -2.88217274E-02,  6.13245186E-03,
     2.58767811E-02,  3.21939290E-02,  2.88757392E-02,  2.04385087E-02,
    -1.09137620E-02, -3.06012286E-03,  1.86581691E-03,  3.89205149E-03,
     3.83720193E-03,  2.73370904E-03,  1.49188357E-03,  5.36548976E-04,
];

const J_P8: [f64; 80] = [
     0.00000000E+00,  1.56575398E-04,  3.43256425E-04,  5.54620202E-04,
     8.23919506E-04,  1.13992507E-03,  1.47640169E-03,  1.78371725E-03,
     2.01182542E-03,  2.10371989E-03,  1.99454554E-03,  1.61656283E-03,
     9.02154502E-04, -1.78805361E-04, -1.64973098E-03, -3.49717454E-03,
     5.65949473E-03,  8.02941163E-03,  1.04584443E-02,  1.27472335E-02,
     1.46525263E-02,  1.59045603E-02,  1.62208471E-02,  1.53184106E-02,
     1.29371806E-02,  8.85757540E-03,  2.92408442E-03, -4.91578024E-03,
    -1.46404076E-02, -2.61098752E-02, -3.90751381E-02, -5.31873032E-02,
     6.79989431E-02,  8.29847578E-02,  9.75753918E-02,  1.11196689E-01,
     1.23264548E-01,  1.33264415E-01,  1.40753505E-01,  1.45389847E-01,
     1.46955068E-01,  1.45389847E-01,  1.40753505E-01,  1.33264415E-01,
     1.23264548E-01,  1.11196689E-01,  9.75753918E-02,  8.29847578E-02,
    -6.79989431E-02, -5.31873032E-02, -3.90751381E-02, -2.61098752E-02,
    -1.46404076E-02, -4.91578024E-03,  2.92408442E-03,  8.85757540E-03,
     1.29371806E-02,  1.53184106E-02,  1.62208471E-02,  1.59045603E-02,
     1.46525263E-02,  1.27472335E-02,  1.04584443E-02,  8.02941163E-03,
    -5.65949473E-03, -3.49717454E-03, -1.64973098E-03, -1.78805361E-04,
     9.02154502E-04,  1.61656283E-03,  1.99454554E-03,  2.10371989E-03,
     2.01182542E-03,  1.78371725E-03,  1.47640169E-03,  1.13992507E-03,
     8.23919506E-04,  5.54620202E-04,  3.43256425E-04,  1.56575398E-04,
];

fn judge_crc8(frame: &[u8], nch: usize, nsb: usize, joint: bool, join: &[u8], sf: &[[u8; 8]; 2]) -> u8 {
    let mut crc = 0x0Fu8;
    let mut feed = |v: u8, bits: u8| {
        for i in (0..bits).rev() {
            let bit = ((v >> i) ^ (crc >> 7)) & 1;
            crc <<= 1;
            if bit != 0 { crc ^= 0x1D; }
        }
    };
    feed(frame[1], 8);
    feed(frame[2], 8);
    if joint {
        for &j in &join[..nsb - 1] { feed(j, 1); }
        feed(0, 1);
    }
    for ch in 0..nch {
        for sb in 0..nsb { feed(sf[ch][sb], 4); }
    }
    crc
}

fn judge_decode(frame: &[u8]) -> Vec<i16> {
    assert_eq!(frame[0], 0x9C);
    let h1 = frame[1];
    let sr = ((h1 >> 6) & 3) as usize;
    let nblk = [4, 8, 12, 16][((h1 >> 4) & 3) as usize];
    let cm = (h1 >> 2) & 3;
    let nch = if cm == 0 { 1 } else { 2 };
    let joint = cm == 3;
    let snr_mode = ((h1 >> 1) & 1) == 1;
    let nsb = if (h1 & 1) == 0 { 4 } else { 8 };
    let pool = frame[2] as i32;

    let mut pos = 32usize;
    let mut read = |nb: u8| -> u32 {
        let mut x = 0u32;
        for _ in 0..nb {
            x = (x << 1) | ((frame[pos >> 3] >> (7 - (pos & 7))) & 1) as u32;
            pos += 1;
        }
        x
    };
    let mut join = [0u8; 8];
    if joint {
        for sb in 0..(nsb - 1) { join[sb] = read(1) as u8; }
        let _ = read(1);
    }
    let mut sf = [[0u8; 8]; 2];
    for ch in 0..nch {
        for sb in 0..nsb { sf[ch][sb] = read(4) as u8; }
    }
    assert_eq!(judge_crc8(frame, nch, nsb, joint, &join, &sf), frame[3], "CRC mismatch");

    let mut bitneed = [[0i32; 8]; 2];
    for ch in 0..nch {
        for sb in 0..nsb {
            if snr_mode {
                bitneed[ch][sb] = sf[ch][sb] as i32;
            } else if sf[ch][sb] == 0 {
                bitneed[ch][sb] = -5;
            } else {
                let off = if nsb == 4 { J_OFF4[sr][sb] } else { J_OFF8[sr][sb] };
                let l = sf[ch][sb] as i32 - off;
                bitneed[ch][sb] = if l > 0 { l / 2 } else { l };
            }
        }
    }
    let mut bits = [[0u8; 8]; 2];
    let groups = if cm >= 2 { 1 } else { nch };
    let gch = if cm >= 2 { 2 } else { 1 };
    for g in 0..groups {
        let c0 = if cm >= 2 { 0 } else { g };
        let c1 = c0 + gch;
        let mut max_bn = i32::MIN;
        for ch in c0..c1 { for sb in 0..nsb { max_bn = max_bn.max(bitneed[ch][sb]); } }
        let (mut bc, mut sc, mut bs) = (0i32, 0i32, max_bn + 1);
        loop {
            bs -= 1;
            bc += sc;
            sc = 0;
            for ch in c0..c1 {
                for sb in 0..nsb {
                    let bn = bitneed[ch][sb];
                    if bn > bs + 1 && bn < bs + 16 { sc += 1; } else if bn == bs + 1 { sc += 2; }
                }
            }
            if bc + sc >= pool { break; }
        }
        if bc + sc == pool { bc += sc; bs -= 1; }
        for ch in c0..c1 {
            for sb in 0..nsb {
                let bn = bitneed[ch][sb];
                bits[ch][sb] = if bn < bs + 2 { 0 } else { (bn - bs).min(16) as u8 };
            }
        }
        let (mut ch, mut sb) = (c0, 0usize);
        while bc < pool && ch < c1 && sb < nsb {
            if bits[ch][sb] >= 2 && bits[ch][sb] < 16 { bits[ch][sb] += 1; bc += 1; }
            else if bitneed[ch][sb] == bs + 1 && pool > bc + 1 { bits[ch][sb] = 2; bc += 2; }
            // the standard's own words (12.6.3): two channels together go side by side, one alone goes up
            if c1 - c0 == 2 && ch == 0 { ch = 1; } else if c1 - c0 == 2 { ch = 0; sb += 1; } else { sb += 1; }
        }
        let (mut ch, mut sb) = (c0, 0usize);
        while bc < pool && ch < c1 && sb < nsb {
            if bits[ch][sb] < 16 { bits[ch][sb] += 1; bc += 1; }
            // the standard's own words (12.6.3): two channels together go side by side, one alone goes up
            if c1 - c0 == 2 && ch == 0 { ch = 1; } else if c1 - c0 == 2 { ch = 0; sb += 1; } else { sb += 1; }
        }
    }

    let mut sbs = [[[0.0f64; 8]; 16]; 2];
    for blk in 0..nblk {
        for ch in 0..nch {
            for sb in 0..nsb {
                let nb = bits[ch][sb];
                if nb > 0 {
                    let q = read(nb) as f64;
                    let lev = ((1u32 << nb) - 1) as f64;
                    let scf = (1u32 << (sf[ch][sb] as u32 + 1)) as f64;
                    sbs[ch][blk][sb] = scf * ((q * 2.0 + 1.0) / lev - 1.0);
                }
            }
        }
    }
    if joint {
        for sb in 0..(nsb - 1) {
            if join[sb] != 0 {
                for blk in 0..nblk {
                    let m = sbs[0][blk][sb];
                    let s = sbs[1][blk][sb];
                    sbs[0][blk][sb] = m + s;
                    sbs[1][blk][sb] = m - s;
                }
            }
        }
    }
    let pi = core::f64::consts::PI;
    let mut v = [[0.0f64; 160]; 2];
    let mut out = Vec::with_capacity(nblk * nsb * nch);
    for blk in 0..nblk {
        let mut xo = [[0.0f64; 8]; 2];
        for ch in 0..nch {
            let vlen = nsb * 20;
            let shift = nsb * 2;
            for i in (shift..vlen).rev() { v[ch][i] = v[ch][i - shift]; }
            for k in 0..shift {
                let mut a = 0.0;
                for i in 0..nsb {
                    a += ((i as f64 + 0.5) * (k as f64 + nsb as f64 / 2.0) * pi / nsb as f64).cos() * sbs[ch][blk][i];
                }
                v[ch][k] = a;
            }
            let mut u = [0.0f64; 80];
            for i in 0..5 {
                for j in 0..nsb {
                    u[i * 2 * nsb + j] = v[ch][i * 4 * nsb + j];
                    u[i * 2 * nsb + nsb + j] = v[ch][i * 4 * nsb + 3 * nsb + j];
                }
            }
            for j in 0..nsb {
                let mut a = 0.0;
                for i in 0..10 {
                    let c = if nsb == 4 { J_P4[j + 4 * i] } else { J_P8[j + 8 * i] };
                    a += u[j + nsb * i] * (-(nsb as f64) * c);
                }
                xo[ch][j] = a;
            }
        }
        for s in 0..nsb {
            for ch in 0..nch {
                out.push(xo[ch][s].round().clamp(-32768.0, 32767.0) as i16);
            }
        }
    }
    out
}

#[test]
fn judge_matches_all_256_combos_within_1() {
    let rates = [SampleRate::Hz16000, SampleRate::Hz32000, SampleRate::Hz44100, SampleRate::Hz48000];
    let modes = [ChannelMode::Mono, ChannelMode::DualChannel, ChannelMode::Stereo, ChannelMode::JointStereo];
    let blocks_list = [Blocks::B4, Blocks::B8, Blocks::B12, Blocks::B16];
    let sbs = [Subbands::S4, Subbands::S8];
    let allocs = [AllocMethod::Loudness, AllocMethod::Snr];
    let mut buf = [0u8; MAX_FRAME_LEN];
    let mut checked = 0usize;
    let mut max_diff = 0i32;

    for &sr in &rates {
        for &m in &modes {
            for &bl in &blocks_list {
                for &sb in &sbs {
                    for &al in &allocs {
                        let base = Config { sample_rate: sr, channel_mode: m, blocks: bl, subbands: sb, alloc_method: al, bitpool: 2 };
                        let bp_max = base.max_bitpool();
                        for bp in [2u8, bp_max / 2, bp_max] {
                            let cfg = Config { bitpool: bp.max(2), ..base };
                            let mut enc = Encoder::new(cfg).unwrap();
                            let mut dec = Decoder::new();
                            let n = cfg.pcm_len();
                            let pcm: Vec<i16> = (0..n).map(|i| ((i as f64 * 0.2).sin() * 12000.0) as i16).collect();
                            let bytes = enc.encode_into(&pcm, &mut buf).unwrap();
                            let mut got = Vec::new();
                            let _ = dec.decode_frame(&buf[..bytes], &mut got).unwrap();
                            let ref_pcm = judge_decode(&buf[..bytes]);
                            assert_eq!(got.len(), ref_pcm.len());
                            for (&a, &b) in got.iter().zip(ref_pcm.iter()) {
                                let d = (a as i32 - b as i32).abs();
                                max_diff = max_diff.max(d);
                                assert!(d <= 1, "mismatch {d} > 1 for {cfg:?}");
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    println!("U4 JUDGE PASS: {checked} frames (all 256 combos x 3 bitpools), max_diff={max_diff}");
}
