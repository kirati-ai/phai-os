//! Argon2 from RFC 9106 (version 0x13): Argon2d, Argon2i and Argon2id, the memory-hard
//! function LUKS2 keyslots turn a passphrase into a key with (docs/disk-encryption.md, ข1).
//!
//! Lanes run on threads, one each, slice by slice (RFC 9106 3.4: within a slice the lanes are
//! independent). No `unsafe`: while slice `s` is computed, each lane's segment `s` is taken out of
//! the shared memory and handed to its thread as its own; the rest is read by all, and the
//! reference set (3.4.1.1) never names another lane's segment of the same slice.
//!
//! What it must bear: memory comes from a disk's header, which an attacker may have written; the
//! caller says the most it allows ([`Params::check`] against `max_kib`), the memory is asked for
//! with `try_reserve` so a machine without it gets an error, not an abort, and every block is
//! zeroed before it is given back (no passphrase-derived state left in freed memory).

use alloc::{vec, vec::Vec};
use crate::blake2b::{blamka_g, Blake2b};

/// Which of the three (RFC 9106 3.1, the y parameter).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    D = 0,
    I = 1,
    Id = 2,
}

/// The costs and lengths (RFC 9106 3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    pub kind: Kind,
    /// t: passes over the memory.
    pub time: u32,
    /// m: memory in KiB (1 KiB blocks).
    pub memory_kib: u32,
    /// p: lanes (and the threads that may run them).
    pub lanes: u32,
    /// T: the tag's length in bytes.
    pub out_len: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A parameter outside RFC 9106 3.1's ranges, or above the caller's limit.
    Param(&'static str),
    /// The machine could not give the memory asked for.
    Memory(u64),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Param(p) => write!(f, "Argon2: {p}"),
            Error::Memory(kib) => write!(f, "Argon2: cannot get {kib} KiB of memory"),
        }
    }
}

impl core::error::Error for Error {}

impl Params {
    /// RFC 9106 3.1's ranges, and memory no more than `max_kib`.
    pub fn check(&self, max_kib: u32) -> Result<(), Error> {
        if self.time < 1 {
            return Err(Error::Param("time must be at least 1"));
        }
        if !(1..=0xff_ffff).contains(&self.lanes) {
            return Err(Error::Param("lanes must be 1 to 2^24-1"));
        }
        if (self.memory_kib as u64) < 8 * self.lanes as u64 {
            return Err(Error::Param("memory must be at least 8 KiB per lane"));
        }
        if self.memory_kib > max_kib {
            return Err(Error::Param("memory above the allowed limit"));
        }
        if self.out_len < 4 {
            return Err(Error::Param("tag must be at least 4 bytes"));
        }
        Ok(())
    }
}

const BLOCK_WORDS: usize = 128;
type Block = [u64; BLOCK_WORDS];
const SYNC_POINTS: usize = 4;

/// H' (RFC 9106 3.3), the variable-length hash built on BLAKE2b.
pub fn h_prime(out: &mut [u8], parts: &[&[u8]]) {
    let t = out.len() as u32;
    if out.len() <= 64 {
        let mut h = Blake2b::with_params(out.len(), &[]);
        h.update(&t.to_le_bytes());
        for p in parts {
            h.update(p);
        }
        out.copy_from_slice(&h.finish());
        return;
    }
    let r = out.len().div_ceil(32) - 2;
    let mut h = Blake2b::new();
    h.update(&t.to_le_bytes());
    for p in parts {
        h.update(p);
    }
    let mut v = h.finish64();
    out[..32].copy_from_slice(&v[..32]);
    for i in 1..r {
        v = Blake2b::digest(&v);
        out[i * 32..i * 32 + 32].copy_from_slice(&v[..32]);
    }
    let rest = out.len() - 32 * r;
    let mut h = Blake2b::with_params(rest, &[]);
    h.update(&v);
    out[32 * r..].copy_from_slice(&h.finish());
}

/// The permutation P on 16 words (RFC 9106 3.6): BLAKE2b's round with BlaMka's G.
#[inline(always)]
fn permute(v: &mut [u64; 16]) {
    blamka_g(v, 0, 4, 8, 12);
    blamka_g(v, 1, 5, 9, 13);
    blamka_g(v, 2, 6, 10, 14);
    blamka_g(v, 3, 7, 11, 15);
    blamka_g(v, 0, 5, 10, 15);
    blamka_g(v, 1, 6, 11, 12);
    blamka_g(v, 2, 7, 8, 13);
    blamka_g(v, 3, 4, 9, 14);
}

/// The compression G(X, Y) (RFC 9106 3.5) into `out`; with `xor` the result is XORed into what
/// `out` holds (version 0x13's later passes).
fn compress(x: &Block, y: &Block, out: &mut Block, xor: bool) {
    let mut r = [0u64; BLOCK_WORDS];
    for i in 0..BLOCK_WORDS {
        r[i] = x[i] ^ y[i];
    }
    let mut q = r;
    // rows: eight 128-byte rows of 16 words
    for row in 0..8 {
        let mut v: [u64; 16] = q[16 * row..16 * row + 16].try_into().unwrap();
        permute(&mut v);
        q[16 * row..16 * row + 16].copy_from_slice(&v);
    }
    // columns: word pairs 2i, 2i+1 of each row
    for col in 0..8 {
        let mut v = [0u64; 16];
        for k in 0..8 {
            v[2 * k] = q[2 * col + 16 * k];
            v[2 * k + 1] = q[2 * col + 16 * k + 1];
        }
        permute(&mut v);
        for k in 0..8 {
            q[2 * col + 16 * k] = v[2 * k];
            q[2 * col + 16 * k + 1] = v[2 * k + 1];
        }
    }
    if xor {
        for i in 0..BLOCK_WORDS {
            out[i] ^= q[i] ^ r[i];
        }
    } else {
        for i in 0..BLOCK_WORDS {
            out[i] = q[i] ^ r[i];
        }
    }
}

fn block_from_bytes(b: &[u8]) -> Block {
    let mut out = [0u64; BLOCK_WORDS];
    for (i, c) in b.chunks_exact(8).enumerate() {
        out[i] = u64::from_le_bytes(c.try_into().unwrap());
    }
    out
}

/// The shape of the memory: lanes of `lane_len` blocks, each of four segments.
#[derive(Clone, Copy)]
struct Shape {
    lanes: usize,
    lane_len: usize,
    seg_len: usize,
    blocks: usize,
    passes: u32,
    kind: Kind,
}

/// Where a reference lands in its lane (RFC 9106 3.4.1.1/3.4.1.2 and the reference set 3.4.2).
fn ref_index(shape: &Shape, pass: u32, slice: usize, index: usize, j1: u32, same_lane: bool) -> usize {
    let seg = shape.seg_len;
    let area = if pass == 0 {
        if slice == 0 {
            index - 1
        } else if same_lane {
            slice * seg + index - 1
        } else {
            slice * seg - usize::from(index == 0)
        }
    } else if same_lane {
        shape.lane_len - seg + index - 1
    } else {
        shape.lane_len - seg - usize::from(index == 0)
    };
    let x = (j1 as u64 * j1 as u64) >> 32;
    let y = (area as u64 * x) >> 32;
    let rel = area - 1 - y as usize;
    let start = if pass == 0 || slice == SYNC_POINTS - 1 { 0 } else { (slice + 1) * seg };
    (start + rel) % shape.lane_len
}

/// One lane's segment of one slice, computed by its thread. `mem[lane][slice]` holds every
/// segment except the column now being made (those are empty); `own` is this lane's.
fn fill_segment(shape: &Shape, mem: &[Vec<Vec<Block>>], own: &mut [Block], pass: u32, lane: usize, slice: usize) {
    let seg = shape.seg_len;
    let independent = shape.kind == Kind::I || (shape.kind == Kind::Id && pass == 0 && slice < SYNC_POINTS / 2);
    let zero = [0u64; BLOCK_WORDS];
    let mut input = [0u64; BLOCK_WORDS];
    let mut addresses = [0u64; BLOCK_WORDS];
    let next_addresses = |input: &mut Block, addresses: &mut Block| {
        input[6] += 1;
        let mut tmp = [0u64; BLOCK_WORDS];
        compress(&zero, input, &mut tmp, false);
        compress(&zero, &tmp, addresses, false);
    };
    if independent {
        input[0] = pass as u64;
        input[1] = lane as u64;
        input[2] = slice as u64;
        input[3] = shape.blocks as u64;
        input[4] = shape.passes as u64;
        input[5] = shape.kind as u64;
    }
    let mut start = 0;
    if pass == 0 && slice == 0 {
        start = 2;
        if independent {
            next_addresses(&mut input, &mut addresses);
        }
    }
    // a block of this lane by its index in the lane
    let read = |own: &[Block], l: usize, idx: usize| -> Block {
        if l == lane && idx / seg == slice {
            own[idx % seg]
        } else {
            mem[l][idx / seg][idx % seg]
        }
    };
    for i in start..seg {
        let cur = slice * seg + i;
        let prev = if cur == 0 { shape.lane_len - 1 } else { cur - 1 };
        let prev_block = read(own, lane, prev);
        let rand = if independent {
            if i % BLOCK_WORDS == 0 {
                next_addresses(&mut input, &mut addresses);
            }
            addresses[i % BLOCK_WORDS]
        } else {
            prev_block[0]
        };
        let ref_lane = if pass == 0 && slice == 0 { lane } else { ((rand >> 32) % shape.lanes as u64) as usize };
        let ri = ref_index(shape, pass, slice, i, rand as u32, ref_lane == lane);
        let ref_block = read(own, ref_lane, ri);
        compress(&prev_block, &ref_block, &mut own[i], pass > 0);
    }
}

/// Argon2's tag (RFC 9106 3.2) of `password` with `salt`, the optional `secret` (K) and
/// associated data (X), costs and length from `params`, memory at most `max_kib`.
pub fn hash(params: &Params, password: &[u8], salt: &[u8], secret: &[u8], ad: &[u8], max_kib: u32) -> Result<Vec<u8>, Error> {
    params.check(max_kib)?;
    let p = params.lanes as usize;
    // m' = 4p * floor(m / 4p)
    let blocks = 4 * p * (params.memory_kib as usize / (4 * p));
    let lane_len = blocks / p;
    let shape = Shape { lanes: p, lane_len, seg_len: lane_len / SYNC_POINTS, blocks, passes: params.time, kind: params.kind };

    let mut h0 = Blake2b::new();
    for v in [params.lanes, params.out_len, params.memory_kib, params.time, 0x13, params.kind as u32] {
        h0.update(&v.to_le_bytes());
    }
    for part in [password, salt, secret, ad] {
        h0.update(&(part.len() as u32).to_le_bytes());
        h0.update(part);
    }
    let h0 = h0.finish64();

    // the memory: mem[lane][slice] = its segment's blocks
    let mut mem: Vec<Vec<Vec<Block>>> = Vec::new();
    mem.try_reserve_exact(p).map_err(|_| Error::Memory(params.memory_kib as u64))?;
    for _ in 0..p {
        let mut lane = Vec::with_capacity(SYNC_POINTS);
        for _ in 0..SYNC_POINTS {
            let mut s: Vec<Block> = Vec::new();
            s.try_reserve_exact(shape.seg_len).map_err(|_| Error::Memory(params.memory_kib as u64))?;
            s.resize(shape.seg_len, [0u64; BLOCK_WORDS]);
            lane.push(s);
        }
        mem.push(lane);
    }
    let mut bytes = [0u8; 1024];
    for (l, lane) in mem.iter_mut().enumerate() {
        for j in 0..2u32 {
            h_prime(&mut bytes, &[&h0, &j.to_le_bytes(), &(l as u32).to_le_bytes()]);
            lane[0][j as usize] = block_from_bytes(&bytes);
        }
    }
    bytes.fill(0);

    for pass in 0..params.time {
        for slice in 0..SYNC_POINTS {
            let mut column: Vec<Vec<Block>> = mem.iter_mut().map(|lane| core::mem::take(&mut lane[slice])).collect();
            if p == 1 {
                fill_segment(&shape, &mem, &mut column[0], pass, 0, slice);
            } else {
                #[cfg(any(feature = "std", test))]
                {
                    let shared = &mem;
                    std::thread::scope(|sc| {
                        for (l, own) in column.iter_mut().enumerate() {
                            let shape = &shape;
                            sc.spawn(move || fill_segment(shape, shared, own, pass, l, slice));
                        }
                    });
                }
                #[cfg(not(any(feature = "std", test)))]
                for (l, own) in column.iter_mut().enumerate() {
                    fill_segment(&shape, &mem, own, pass, l, slice);
                }
            }
            for (lane, seg) in mem.iter_mut().zip(column) {
                lane[slice] = seg;
            }
        }
    }

    // C = XOR of every lane's last block; the tag is H'^T(C)
    let mut c = [0u64; BLOCK_WORDS];
    for lane in &mem {
        let last = &lane[SYNC_POINTS - 1][shape.seg_len - 1];
        for i in 0..BLOCK_WORDS {
            c[i] ^= last[i];
        }
    }
    for lane in mem.iter_mut() {
        for seg in lane.iter_mut() {
            for b in seg.iter_mut() {
                *b = [0u64; BLOCK_WORDS];
            }
        }
    }
    let mut cb = [0u8; 1024];
    for (i, w) in c.iter().enumerate() {
        cb[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
    }
    let mut out = vec![0u8; params.out_len as usize];
    h_prime(&mut out, &[&cb]);
    cb.fill(0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn rfc(kind: Kind) -> String {
        let params = Params { kind, time: 3, memory_kib: 32, lanes: 4, out_len: 32 };
        hex(&hash(&params, &[1; 32], &[2; 16], &[3; 8], &[4; 12], 1 << 20).unwrap())
    }

    /// RFC 9106 section 5: the test vectors of the three kinds.
    #[test]
    fn rfc9106_vectors() {
        assert_eq!(rfc(Kind::D), "512b391b6f1162975371d30919734294f868e3be3984f3c1a13a4db9fabe4acb");
        assert_eq!(rfc(Kind::I), "c814d9d1dc7f37aa13f0d77f2494bda1c8de6b016dd388d29952a4c4672b6ce8");
        assert_eq!(rfc(Kind::Id), "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659");
    }

    /// One lane takes no thread and gives the same tags as OpenSSL 3.5's ARGON2ID kdf (a
    /// reference program): `openssl kdf -keylen 64 -kdfopt pass:phai -kdfopt salt:saltsalt
    /// -kdfopt iter:2 -kdfopt memcost:64 -kdfopt lanes:1 ARGON2ID`.
    #[test]
    fn one_lane_and_long_tag_against_openssl() {
        let params = Params { kind: Kind::Id, time: 2, memory_kib: 64, lanes: 1, out_len: 64 };
        let got = hex(&hash(&params, b"phai", b"saltsalt", &[], &[], 1 << 20).unwrap());
        assert_eq!(got, OPENSSL_ONE_LANE);
    }

    const OPENSSL_ONE_LANE: &str = "aa52ea25fd24fe9a63cef8797001965023a515c1aaebc3bbcc25bdaa24c7d800\
                                    0217652ec0996ffa18c1e7ccad16de2b6f2a42ca0fc538779e5e6c0c38e96763";

    #[test]
    fn limits() {
        let mut p = Params { kind: Kind::Id, time: 1, memory_kib: 8, lanes: 1, out_len: 32 };
        assert!(hash(&p, b"x", b"saltsalt", &[], &[], 1 << 20).is_ok());
        p.memory_kib = 7;
        assert_eq!(hash(&p, b"x", b"saltsalt", &[], &[], 1 << 20), Err(Error::Param("memory must be at least 8 KiB per lane")));
        p.memory_kib = 2048;
        assert_eq!(hash(&p, b"x", b"saltsalt", &[], &[], 1024), Err(Error::Param("memory above the allowed limit")));
        p.memory_kib = 64;
        p.time = 0;
        assert!(hash(&p, b"x", b"saltsalt", &[], &[], 1 << 20).is_err());
        p.time = 1;
        p.lanes = 0;
        assert!(hash(&p, b"x", b"saltsalt", &[], &[], 1 << 20).is_err());
        p.lanes = 1;
        p.out_len = 3;
        assert!(hash(&p, b"x", b"saltsalt", &[], &[], 1 << 20).is_err());
    }
}
