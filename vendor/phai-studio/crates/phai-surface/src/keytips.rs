//! KeyTips on a ribbon (Word's): Alt pressed and let go (or F10) shows a letter on each tab; typing
//! it shows that tab with letters on each of its commands; typing one of those does what a click on
//! the command does (its menu opened, a tick turned, a folded group's commands in a menu). A tip may
//! be two letters (`FF`): the first narrows the badges shown, the second chooses. Escape goes back a
//! level (the letters typed, then the tabs, then away); Alt or F10 again, a click, or a key that is
//! not a letter puts them away. Alt with a tab's letter (Alt+H) goes straight to that tab's commands.
//!
//! The letters are the panel's own where it gives them (`[หน้าแรก | ^H]`, `icon bold | ตัวหนา | bold | ^1`,
//! a group's corner arrow on its line: `ฟอนต์ | font_more | ^FN`, a gallery's after its width); every
//! command without one is given one from its id (`paste` → P, or two letters where two ids start
//! alike: `copy`, `cut` → CO, CU), never one that is the start of another's, so a letter typed is never
//! both a tip and the first half of a longer one.
//!
//! The program gives the letter of the key's **place** on the keyboard as the US layout names it
//! (phai-app's `key_place`), so KeyTips work the same with Thai typed: H is the key of ้.

use crate::ribbon::{press_part, shown, Column, Drop, Part, Placed, Press, Pressed, Spec, State};
use crate::{rgba, Painter, Rect, Theme};

/// KeyTips shown: at the tabs (`tab` none) or at the commands of tab `tab`, and the letters typed
/// so far toward a tip of two.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tips {
    pub tab: Option<usize>,
    pub typed: String,
}

/// A key while KeyTips are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipKey {
    /// A letter or digit, by its place on the keyboard (US layout's names).
    Letter(char),
    /// Escape: a level back.
    Back,
    /// Anything else: KeyTips go away and the key does what it does.
    Other,
}

/// Each part's KeyTip on the level shown, in the order of the ribbon: (letters, where, the part).
pub fn tips(spec: &Spec, st: &State, placed: &Placed, folded: &[bool]) -> Vec<(String, Rect, Part)> {
    let Some(level) = &st.tips else { return Vec::new() };
    // (its own letters, the id its letters are made from, where, the part)
    let mut want: Vec<(String, String, Rect, Part)> = Vec::new();
    let place_of = |want_part: &dyn Fn(&Part) -> bool| placed.parts.iter().find(|(_, p)| want_part(p)).map(|(r, _)| *r);
    if level.tab.is_none() {
        for (r, part) in &placed.parts {
            if let Part::Tab(i) = part {
                let t = &spec.tabs[*i];
                want.push((t.tip.clone(), t.name.clone(), *r, part.clone()));
            }
        }
    } else {
        let tab = shown(spec, Some(st));
        let Some(t) = spec.tabs.get(tab) else { return Vec::new() };
        for (gi, g) in t.groups.iter().enumerate() {
            if folded.get(gi).copied().unwrap_or(false) {
                if let Some(r) = place_of(&|p| *p == Part::Folded(gi)) {
                    want.push((String::new(), g.name.clone(), r, Part::Folded(gi)));
                }
                continue;
            }
            for c in &g.columns {
                let items: Vec<&crate::ribbon::Item> = match c {
                    Column::Big(i) => vec![i],
                    Column::Rows(rows) => rows.iter().flatten().collect(),
                    Column::Gallery(gal) => {
                        let found = place_of(&|p| matches!(p, Part::Item { id, arrow: true, .. } if *id == gal.id));
                        if let Some(r) = found {
                            let part = Part::Item { id: gal.id.clone(), arrow: true, drop: Drop::Whole, size: crate::ribbon::Size::Small };
                            want.push((gal.tip.clone(), gal.id.clone(), r, part));
                        }
                        continue;
                    }
                };
                for i in items {
                    // the part a click on its middle does: the whole button (its menu when it is all menu)
                    let whole = i.drop == Drop::Whole;
                    let found = placed.parts.iter().find(|(_, p)| matches!(p, Part::Item { id, arrow, .. } if *id == i.id && *arrow == whole));
                    if let Some((r, part)) = found {
                        want.push((i.tip.clone(), i.id.clone(), *r, part.clone()));
                    }
                }
            }
            if !g.more.is_empty() {
                if let Some(r) = place_of(&|p| matches!(p, Part::More(m) if *m == g.more)) {
                    want.push((g.tip.clone(), g.more.clone(), r, Part::More(g.more.clone())));
                }
            }
        }
    }
    let letters = assign(&want.iter().map(|w| (w.0.clone(), w.1.clone())).collect::<Vec<_>>());
    want.into_iter().zip(letters).map(|((_, _, r, part), k)| (k, r, part)).collect()
}

/// Letters for each of `wanted` (its own letters, the id to make them from when it has none): its own
/// kept; the rest one letter where no other starts with it, else two, so no tip is the start of
/// another. Linear in the count (a few hundred at most on a tab).
pub fn assign(wanted: &[(String, String)]) -> Vec<String> {
    use std::collections::{HashMap, HashSet};
    let own: HashSet<String> = wanted.iter().map(|w| w.0.clone()).filter(|t| !t.is_empty()).collect();
    // the first letters an own tip has: no tip of one letter may be one of them
    let own_first: HashSet<char> = own.iter().filter_map(|t| t.chars().next()).collect();
    let letters_of = |id: &str| -> Vec<char> {
        let mut v: Vec<char> = id.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
        // then every letter and digit, so a Thai name or a short id still gets one
        v.extend('A'..='Z');
        v.extend('1'..='9');
        v
    };
    // each one's first letter: the first of its id that is not an own tip of one letter
    let firsts: Vec<Option<char>> = wanted.iter().map(|(t, id)| if t.is_empty() { letters_of(id).into_iter().find(|c| !own.contains(&c.to_string())) } else { None }).collect();
    let mut count: HashMap<char, usize> = HashMap::new();
    for c in firsts.iter().flatten() {
        *count.entry(*c).or_default() += 1;
    }
    // the letters that are a tip alone: no pair may start with one
    let singles: HashSet<char> = firsts.iter().flatten().copied().filter(|c| count[c] == 1 && !own_first.contains(c)).collect();
    let mut used: HashSet<String> = own.clone();
    let mut out = Vec::with_capacity(wanted.len());
    for ((t, id), first) in wanted.iter().zip(&firsts) {
        if !t.is_empty() {
            out.push(t.clone());
            continue;
        }
        let Some(f) = *first else {
            out.push(String::new());
            continue;
        };
        if singles.contains(&f) {
            out.push(f.to_string());
            continue;
        }
        // two letters: its first and the next of its id (then any); when those are all taken, another
        // first that is no tip alone
        let mut firsts2 = vec![f];
        firsts2.extend(('A'..='Z').chain('1'..='9').filter(|c| *c != f && !singles.contains(c) && !own.contains(&c.to_string())));
        let pair = firsts2.into_iter().find_map(|f2| {
            let seconds = letters_of(id);
            let skip = usize::from(f2 == f);
            seconds.into_iter().skip(skip).map(|c| format!("{f2}{c}")).find(|p| !used.contains(p) && !own.iter().any(|o| o.starts_with(p.as_str())))
        });
        match pair {
            Some(p) => {
                used.insert(p.clone());
                out.push(p);
            }
            None => out.push(String::new()),
        }
    }
    out
}

/// A key while KeyTips are shown: `None` when they are not, or when the key put them away and is not
/// theirs; else what to do, as a click would say (only drawn again: [`Press::Shown`]).
pub fn key(spec: &Spec, st: &mut State, placed: &Placed, folded: &[bool], k: TipKey) -> Option<Pressed> {
    let level = st.tips.clone()?;
    match k {
        TipKey::Other => {
            st.tips = None;
            None
        }
        TipKey::Back => {
            st.tips = if !level.typed.is_empty() {
                Some(Tips { typed: String::new(), ..level })
            } else if level.tab.is_some() {
                Some(Tips::default())
            } else {
                None
            };
            Some((Press::Shown, None))
        }
        TipKey::Letter(c) => {
            let list = tips(spec, st, placed, folded);
            let mut typed = level.typed.clone();
            typed.push(c.to_ascii_uppercase());
            let chosen = list.iter().find(|(k, _, _)| *k == typed).cloned();
            if let Some((_, r, part)) = chosen {
                if let Part::Tab(i) = part {
                    let t = &spec.tabs[i];
                    if !t.menu.is_empty() {
                        st.tips = None;
                        return Some((Press::Menu(t.menu.clone(), r), None));
                    }
                    st.tab = Some(i);
                    st.tips = Some(Tips { tab: Some(i), typed: String::new() });
                    return Some((Press::Shown, None));
                }
                st.tips = None;
                return press_part(spec, st, r, part).or(Some((Press::Shown, None)));
            }
            // the start of a tip of two: the badges narrow to those; a letter of none: nothing (as Word)
            if list.iter().any(|(k, _, _)| k.starts_with(&typed)) {
                st.tips = Some(Tips { typed, ..level });
            }
            Some((Press::Shown, None))
        }
    }
}

/// Draws the badges of the level shown over the ribbon: those that begin with the letters typed.
pub fn draw(p: &mut dyn Painter, spec: &Spec, st: &State, placed: &Placed, folded: &[bool], _t: &Theme) {
    let Some(level) = &st.tips else { return };
    let size = crate::desktop::text(11.0);
    for (k, r, part) in tips(spec, st, placed, folded) {
        if k.is_empty() || !k.starts_with(&level.typed) {
            continue;
        }
        let off = matches!(&part, Part::Item { id, .. } if st.off.contains(id));
        let w = p.width(&k, size, true).ceil() as i32 + 8;
        let h = (size * 1.45).round() as i32;
        let (x, y) = match &part {
            // under the tab's words, over its lower edge
            Part::Tab(_) => (r.x + (r.w - w) / 2, r.bottom() - h / 2),
            // a big button's: at the middle of its foot
            Part::Item { size: crate::ribbon::Size::Big, .. } | Part::Folded(_) => (r.x + (r.w - w) / 2, r.bottom() - h + 2),
            // a small one's: over its icon, a little low
            _ => (r.x + 2, r.y + r.h / 2 - 2),
        };
        let b = Rect::new(x, y, w, h);
        p.round(b, 3.0, &mut |_, _, d| if d > -1.1 { rgba(70, 70, 70, 235) } else { rgba(246, 246, 246, 245) });
        let ink = if off { (150, 150, 150) } else { (24, 24, 24) };
        p.text(&k, size, x + 4, y + h / 2 + (size * 0.36).round() as i32, ink, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_given_once_and_none_is_the_start_of_another() {
        let w = |own: &str, id: &str| (own.to_string(), id.to_string());
        let got = assign(&[w("", "paste"), w("", "cut"), w("", "copy"), w("1", "bold"), w("", "italic"), w("FF", "font_name"), w("", "format_painter"), w("", "zoom")]);
        assert_eq!(got[0], "P");
        assert_eq!(got[3], "1", "its own kept");
        assert_eq!(got[5], "FF");
        assert_eq!(got[4], "I");
        assert_eq!(got[7], "Z");
        // cut and copy start alike: two letters each; format_painter may not be F (FF starts with it)
        assert_eq!(got[1].len(), 2);
        assert_eq!(got[2].len(), 2);
        assert_ne!(got[1], got[2]);
        assert!(got[6].starts_with('F') && got[6].len() == 2 && got[6] != "FF", "{got:?}");
        // none is the start of another
        for (i, a) in got.iter().enumerate() {
            for (j, b) in got.iter().enumerate() {
                if i != j {
                    assert!(!b.starts_with(a.as_str()), "{a} starts {b}: {got:?}");
                }
            }
        }
        // Thai names and many alike: still one each, none empty, none twice
        let many: Vec<(String, String)> = (0..120).map(|i| (String::new(), format!("คำสั่ง{i}"))).collect();
        let got = assign(&many);
        let set: std::collections::HashSet<&String> = got.iter().collect();
        assert_eq!(set.len(), 120, "{got:?}");
        assert!(got.iter().all(|k| !k.is_empty()));
    }
}
