//! Thai in a font with no Thai GSUB: the marks and letters drawn as the font's private-use glyphs, as
//! Windows' and Apple's older Thai fonts made them (Microsoft, "Developing OpenType Fonts for Thai Script",
//! the PUA table; Theppitak Karoonboonyanan, "Thai OpenType shaping", the cluster rules). A tone mark over
//! a letter with nothing above it is taken down (SD); over a tall letter (ป ฝ ฟ) it is taken left (SL), or
//! down and left (SDL) with no vowel between; an upper vowel over a tall letter is taken left; a vowel
//! below YO YING or THO THAN takes the letter without its tail (RD); one below ฎ ฏ or another below
//! vowel is taken down. HarfBuzz does the same when the font's GSUB has no `thai` script.
//!
//! The private-use character keeps the place, combining class and kind of the character it stands for
//! (`origin`): normalization and mark handling treat it as that character.

#[derive(Clone, Copy, PartialEq)]
enum Consonant {
    Nc,
    Ac,
    Rc,
    Dc,
    No,
}

fn consonant(c: u32) -> Consonant {
    match c {
        0x0E1B | 0x0E1D | 0x0E1F => Consonant::Ac,
        0x0E0D | 0x0E10 => Consonant::Rc,
        0x0E0E | 0x0E0F => Consonant::Dc,
        0x0E01..=0x0E2E => Consonant::Nc,
        _ => Consonant::No,
    }
}

/// The mark kinds: above vowel, below vowel, tone; None for anything else.
fn mark(c: u32) -> Option<usize> {
    match c {
        0x0E31 | 0x0E34..=0x0E37 | 0x0E47 | 0x0E4D..=0x0E4E => Some(0),
        0x0E38..=0x0E3A => Some(1),
        0x0E48..=0x0E4C => Some(2),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Nop,
    Sd,
    Sl,
    Sdl,
    Rd,
}

/// (Thai, Windows PUA, Apple PUA) for each action.
const SD: [(u16, u16, u16); 8] = [
    (0x0E48, 0xF70A, 0xF88B),
    (0x0E49, 0xF70B, 0xF88E),
    (0x0E4A, 0xF70C, 0xF891),
    (0x0E4B, 0xF70D, 0xF894),
    (0x0E4C, 0xF70E, 0xF897),
    (0x0E38, 0xF718, 0xF89B),
    (0x0E39, 0xF719, 0xF89C),
    (0x0E3A, 0xF71A, 0xF89D),
];
const SDL: [(u16, u16, u16); 5] = [(0x0E48, 0xF705, 0xF88C), (0x0E49, 0xF706, 0xF88F), (0x0E4A, 0xF707, 0xF892), (0x0E4B, 0xF708, 0xF895), (0x0E4C, 0xF709, 0xF898)];
const SL: [(u16, u16, u16); 12] = [
    (0x0E48, 0xF713, 0xF88A),
    (0x0E49, 0xF714, 0xF88D),
    (0x0E4A, 0xF715, 0xF890),
    (0x0E4B, 0xF716, 0xF893),
    (0x0E4C, 0xF717, 0xF896),
    (0x0E31, 0xF710, 0xF884),
    (0x0E34, 0xF701, 0xF885),
    (0x0E35, 0xF702, 0xF886),
    (0x0E36, 0xF703, 0xF887),
    (0x0E37, 0xF704, 0xF888),
    (0x0E47, 0xF712, 0xF889),
    (0x0E4D, 0xF711, 0xF899),
];
const RD: [(u16, u16, u16); 2] = [(0x0E0D, 0xF70F, 0xF89A), (0x0E10, 0xF700, 0xF89E)];

/// The Thai character a private-use one of the tables stands for.
pub(crate) fn origin(c: char) -> Option<char> {
    let c = c as u32;
    if !(0xF700..=0xF89E).contains(&c) {
        return None;
    }
    SD.iter().chain(&SDL).chain(&SL).chain(&RD).find(|m| m.1 as u32 == c || m.2 as u32 == c).and_then(|m| char::from_u32(m.0 as u32))
}

/// The above-marks machine: (action, next state) by state T0..T3 and mark kind.
const ABOVE: [[(Act, u8); 3]; 4] = [
    [(Act::Nop, 3), (Act::Nop, 0), (Act::Sd, 3)],
    [(Act::Sl, 2), (Act::Nop, 1), (Act::Sdl, 2)],
    [(Act::Nop, 3), (Act::Nop, 2), (Act::Sl, 3)],
    [(Act::Nop, 3), (Act::Nop, 3), (Act::Nop, 3)],
];
/// The below-marks machine, states B0 (no descender), B1 (removable), B2 (strict).
const BELOW: [[(Act, u8); 3]; 3] = [[(Act::Nop, 0), (Act::Nop, 2), (Act::Nop, 0)], [(Act::Nop, 1), (Act::Rd, 2), (Act::Nop, 1)], [(Act::Nop, 2), (Act::Sd, 2), (Act::Nop, 2)]];
const ABOVE_START: [u8; 5] = [0, 1, 0, 0, 3];
const BELOW_START: [u8; 5] = [0, 0, 1, 2, 2];

fn pua(font: &crate::Font, c: char, act: Act) -> Option<char> {
    let table: &[(u16, u16, u16)] = match act {
        Act::Nop => return None,
        Act::Sd => &SD,
        Act::Sl => &SL,
        Act::Sdl => &SDL,
        Act::Rd => &RD,
    };
    let m = table.iter().find(|m| m.0 as u32 == c as u32)?;
    [m.1, m.2].into_iter().filter_map(|p| char::from_u32(p as u32)).find(|&p| font.has(p))
}

/// Puts the font's private-use forms in `chars` (in the text's order, before normalization); `mapped`
/// marks the characters changed (their properties are their origin's).
pub(crate) fn pua_shape(font: &crate::Font, chars: &mut [(char, usize)], mapped: &mut Vec<bool>) {
    mapped.clear();
    mapped.resize(chars.len(), false);
    let (mut above, mut below, mut base) = (ABOVE_START[4], BELOW_START[4], 0usize);
    for i in 0..chars.len() {
        let c = chars[i].0 as u32;
        let Some(kind) = mark(c) else {
            let k = consonant(c) as usize;
            (above, below, base) = (ABOVE_START[k], BELOW_START[k], i);
            continue;
        };
        let (a, na) = ABOVE[above as usize][kind];
        let (b, nb) = BELOW[below as usize][kind];
        (above, below) = (na, nb);
        let act = if a != Act::Nop { a } else { b };
        let at = if act == Act::Rd { base } else { i };
        if let Some(p) = pua(font, chars[at].0, act) {
            chars[at].0 = p;
            mapped[at] = true;
        }
    }
}
