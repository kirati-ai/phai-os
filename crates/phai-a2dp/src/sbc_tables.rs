//! SBC tables from A2DP v1.3.2 (2019-01-21), Section 12.8.
//!
//! Read directly from `specs/a2dp-1.3.2.txt` and `sbc-tables.md`.
//! - Table 12.21: `LOUDNESS_OFFSET_4`
//! - Table 12.22: `LOUDNESS_OFFSET_8`
//! - Table 12.23: `PROTO_4_40` (4 subbands, 40 taps)
//! - Table 12.24: `PROTO_8_80` (8 subbands, 80 taps)
//! - Section 12.6.1.1: CRC-8 polynomial `0x1D`, initial value `0x0F`
//! - Section 12.5.1: syncword `0x9C`
//!
//! Synthesis window is `D[i] = -M * C[i]` (Figure 12.3).

/// Table 12.21: Loudness offset table for 4 subbands `[sampling_freq_index][subband]`.
/// Columns: 16000, 32000, 44100, 48000 Hz.
pub const LOUDNESS_OFFSET_4: [[i8; 4]; 4] = [
    [-1, 0, 0, 0], // 16 kHz
    [-2, 0, 0, 1], // 32 kHz
    [-2, 0, 0, 1], // 44.1 kHz
    [-2, 0, 0, 1], // 48 kHz
];

/// Table 12.22: Loudness offset table for 8 subbands `[sampling_freq_index][subband]`.
/// Columns: 16000, 32000, 44100, 48000 Hz.
pub const LOUDNESS_OFFSET_8: [[i8; 8]; 4] = [
    [-2, 0, 0, 0, 0, 0, 0, 1], // 16 kHz
    [-3, 0, 0, 0, 0, 0, 1, 2], // 32 kHz
    [-4, 0, 0, 0, 0, 0, 1, 2], // 44.1 kHz
    [-4, 0, 0, 0, 0, 0, 1, 2], // 48 kHz
];

/// Section 12.6.1.1: CRC-8 polynomial `x^8 + x^4 + x^3 + x^2 + 1` and initial value `0x0F`.
pub const CRC8_POLY: u8 = 0x1D;
pub const CRC8_INIT: u8 = 0x0F;

/// Section 12.5.1: SBC frame syncword.
pub const SBC_SYNCWORD: u8 = 0x9C;

/// Table 12.23: `Proto_4_40` (4 subbands, 40 taps), read row-wise from A2DP v1.3.2 Section 12.8.
/// Anti-symmetry: for `1..=39`, `C[i] == C[40 - i]` with sign flipped on odd 8-sample blocks
/// (note `specs/a2dp-1.3.2.txt` and `sbc-tables.md` exact values).
pub const PROTO_4_40: [f32; 40] = [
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

/// Table 12.24: `Proto_8_80` (8 subbands, 80 taps), read row-wise from A2DP v1.3.2 Section 12.8.
pub const PROTO_8_80: [f32; 80] = [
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

/// Analysis/synthesis tables for 4 subbands (A2DP v1.3.2 Figures 12.3 & 12.5).
pub struct FilterTables4 {
    pub proto: [f32; 40],
    pub syn_win: [f32; 40], // D[i] = -4.0 * C[i]
    pub cos_ana: [[f32; 8]; 4],
    pub cos_syn: [[f32; 4]; 8],
}

/// Analysis/synthesis tables for 8 subbands (A2DP v1.3.2 Figures 12.3 & 12.5).
pub struct FilterTables8 {
    pub proto: [f32; 80],
    pub syn_win: [f32; 80], // D[i] = -8.0 * C[i]
    pub cos_ana: [[f32; 16]; 8],
    pub cos_syn: [[f32; 8]; 16],
}

impl FilterTables4 {
    pub fn new() -> Self {
        let pi = core::f64::consts::PI;
        let mut syn_win = [0.0f32; 40];
        for i in 0..40 {
            syn_win[i] = -4.0 * PROTO_4_40[i];
        }
        // Figure 12.5: M[i][k] = cos[(i + 0.5) * (k - 2) * pi / 4]
        let mut cos_ana = [[0.0f32; 8]; 4];
        for (i, row) in cos_ana.iter_mut().enumerate() {
            for (k, cell) in row.iter_mut().enumerate() {
                *cell = ((i as f64 + 0.5) * (k as f64 - 2.0) * pi / 4.0).cos() as f32;
            }
        }
        // Figure 12.3: N[k][i] = cos[(i + 0.5) * (k + 2) * pi / 4]
        let mut cos_syn = [[0.0f32; 4]; 8];
        for (k, row) in cos_syn.iter_mut().enumerate() {
            for (i, cell) in row.iter_mut().enumerate() {
                *cell = ((i as f64 + 0.5) * (k as f64 + 2.0) * pi / 4.0).cos() as f32;
            }
        }
        Self {
            proto: PROTO_4_40,
            syn_win,
            cos_ana,
            cos_syn,
        }
    }
}

impl FilterTables8 {
    pub fn new() -> Self {
        let pi = core::f64::consts::PI;
        let mut syn_win = [0.0f32; 80];
        for i in 0..80 {
            syn_win[i] = -8.0 * PROTO_8_80[i];
        }
        // Figure 12.5: M[i][k] = cos[(i + 0.5) * (k - 4) * pi / 8]
        let mut cos_ana = [[0.0f32; 16]; 8];
        for (i, row) in cos_ana.iter_mut().enumerate() {
            for (k, cell) in row.iter_mut().enumerate() {
                *cell = ((i as f64 + 0.5) * (k as f64 - 4.0) * pi / 8.0).cos() as f32;
            }
        }
        // Figure 12.3: N[k][i] = cos[(i + 0.5) * (k + 4) * pi / 8]
        let mut cos_syn = [[0.0f32; 8]; 16];
        for (k, row) in cos_syn.iter_mut().enumerate() {
            for (i, cell) in row.iter_mut().enumerate() {
                *cell = ((i as f64 + 0.5) * (k as f64 + 4.0) * pi / 8.0).cos() as f32;
            }
        }
        Self {
            proto: PROTO_8_80,
            syn_win,
            cos_ana,
            cos_syn,
        }
    }
}
