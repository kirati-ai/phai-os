//! Grapheme clusters: what a person reads as one letter (UAX #29, Unicode 18, extended grapheme clusters,
//! rules GB3-GB999). A caret stops only between them, Delete and a selection take whole ones, and
//! `line-break: anywhere` breaks between them. A Thai letter keeps its vowels and tone marks (ที่ is one);
//! SARA AM is a spacing mark, so น้ำ is one too.
//!
//! One pass with three small states (Indic conjuncts, emoji joined by ZWJ, flag pairs): linear in the text.

use crate::ucd::{self, gcb::*};

/// Byte offsets of every boundary, from 0 to the text's length (both included; `[0]` for empty text).
pub fn boundaries(text: &str) -> Vec<usize> {
    let mut out = vec![0];
    let mut prev: Option<(char, u8)> = None;
    // GB9c (Unicode 18): 2 after a linker and any extends or linkers after it, else 0
    let mut incb = 0u8;
    // GB11: 0 nothing, 1 ExtPict Extend*, 2 ExtPict Extend* ZWJ
    let mut emoji = 0u8;
    let mut ri = 0usize;
    for (i, c) in text.char_indices() {
        let b = ucd::grapheme_break(c);
        if let Some((pc, a)) = prev {
            let join = joins(pc, a, c, b, incb, emoji, ri);
            if !join {
                out.push(i);
            }
        }
        // the states after c
        let cb = ucd::conjunct_break(c);
        incb = match (cb, incb) {
            (3, _) => 2,
            (2, 2) => 2,
            _ => 0,
        };
        emoji = if ucd::extended_pictographic(c) {
            1
        } else if b == EX && emoji == 1 {
            1
        } else if b == ZWJ && emoji == 1 {
            2
        } else {
            0
        };
        ri = if b == RI { ri + 1 } else { 0 };
        prev = Some((c, b));
    }
    if !text.is_empty() {
        out.push(text.len());
    }
    out
}

fn control(b: u8) -> bool {
    matches!(b, CN | CR | LF)
}

#[allow(clippy::too_many_arguments)]
fn joins(_pc: char, a: u8, c: char, b: u8, incb: u8, emoji: u8, ri: usize) -> bool {
    if a == CR && b == LF {
        return true; // GB3
    }
    if control(a) || control(b) {
        return false; // GB4, GB5
    }
    if (a == L && matches!(b, L | V | LV | LVT)) || (matches!(a, LV | V) && matches!(b, V | T)) || (matches!(a, LVT | T) && b == T) {
        return true; // GB6-GB8
    }
    if matches!(b, EX | ZWJ | SM) || a == PP {
        return true; // GB9, GB9a, GB9b
    }
    if incb == 2 && ucd::conjunct_break(c) == 1 {
        return true; // GB9c: Linker [Extend Linker]* × Consonant
    }
    if emoji == 2 && a == ZWJ && ucd::extended_pictographic(c) {
        return true; // GB11
    }
    if a == RI && b == RI && ri % 2 == 1 {
        return true; // GB12, GB13
    }
    false
}

/// The boundary at or before `at` (a byte offset; one inside a letter moves back to its start).
pub fn floor(text: &str, at: usize) -> usize {
    let b = boundaries(text);
    let i = b.partition_point(|&x| x <= at);
    b[i.saturating_sub(1)]
}
