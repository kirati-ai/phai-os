//! SIMD written by hand: the one module of phai-video where `unsafe` is allowed (the owner,
//! 2026-12-12; docs/blueprint.md 2.8 rule 6).
//!
//! Why: the decoders' inner loops (interpolation, loop filters, CDEF, transforms) run several times
//! faster with the CPU's vector instructions written out, and the compiler does not find them on its
//! own (a whole build for AVX2 was measured no faster). Rust lets a `#[target_feature]` function use
//! those instructions safely, but calling it from ordinary code is `unsafe`, even for SSE2, which every
//! 64-bit x86 CPU has. So the rule here, for every function this module offers:
//!
//! 1. The decoders call only the safe function of this module (`simd::xxx(...)`), never an
//!    instruction or a `#[target_feature]` function themselves.
//! 2. That safe function asks [`cpu`] which instructions are there, then calls the fastest version
//!    the CPU has, in an `unsafe` block whose only reason is that check (one line saying so); the
//!    plain Rust version is always there for every other CPU (and for ARM).
//! 3. A `#[target_feature]` function does no indexing that could leave its slices: it reads and writes
//!    through `chunks_exact`, or checks the lengths first and panics before any instruction runs.
//! 4. Each function has a test that its every version gives the same bytes as the plain one, on
//!    random input and at the edges (lengths 0, 1, odd, one under and over a vector), so a CPU that
//!    takes another path cannot give another picture.
//! 5. The conformance vectors (AV1 242/242, H.264 188 of 190) stay exact with the SIMD in.

#![allow(unsafe_code)]

use std::sync::OnceLock;

/// What the CPU this runs on can do, asked once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cpu {
    /// SSE2: every x86-64 CPU (2003 on); false only off x86-64.
    pub sse2: bool,
    /// SSSE3 (pshufb, pmaddubsw, pabsw): Intel 2006 on, AMD 2011 on.
    pub ssse3: bool,
    /// SSE4.1 (pminsw/pmaxsd, pmulld, blends): Intel 2008 on, AMD 2011 on.
    pub sse41: bool,
    /// AVX2 (256-bit integers): Intel 2013 on, AMD 2015 on.
    pub avx2: bool,
}

/// The CPU's instructions; `PHAI_SIMD=plain` (or `sse2`, `ssse3`, `sse41`) holds them back to that
/// level, to compare the versions on one machine.
// used by the first kernel the decoders take (AV1 and H.264 agents, after frame threading)
#[allow(dead_code)]
pub(crate) fn cpu() -> Cpu {
    static CPU: OnceLock<Cpu> = OnceLock::new();
    *CPU.get_or_init(|| limit(detect(), std::env::var("PHAI_SIMD").ok().as_deref()))
}

#[cfg(target_arch = "x86_64")]
fn detect() -> Cpu {
    Cpu {
        sse2: true,
        ssse3: std::arch::is_x86_feature_detected!("ssse3"),
        sse41: std::arch::is_x86_feature_detected!("sse4.1"),
        avx2: std::arch::is_x86_feature_detected!("avx2"),
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn detect() -> Cpu {
    Cpu::default()
}

/// The CPU held back to `level`; an unknown word holds nothing back.
fn limit(c: Cpu, level: Option<&str>) -> Cpu {
    match level {
        Some("plain") => Cpu::default(),
        Some("sse2") => Cpu { ssse3: false, sse41: false, avx2: false, ..c },
        Some("ssse3") => Cpu { sse41: false, avx2: false, ..c },
        Some("sse41") => Cpu { avx2: false, ..c },
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_hold_back_and_never_add() {
        let all = Cpu { sse2: true, ssse3: true, sse41: true, avx2: true };
        assert_eq!(limit(all, Some("plain")), Cpu::default());
        assert_eq!(limit(all, Some("sse2")), Cpu { sse2: true, ..Cpu::default() });
        assert_eq!(limit(all, Some("sse41")), Cpu { avx2: false, ..all });
        assert_eq!(limit(all, None), all);
        assert_eq!(limit(all, Some("avx512")), all);
        // a CPU without a level is never given it
        let old = Cpu { sse2: true, ..Cpu::default() };
        assert_eq!(limit(old, Some("sse41")), old);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn x86_64_always_has_sse2() {
        assert!(detect().sse2);
    }
}
