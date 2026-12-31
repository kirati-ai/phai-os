//! Which window is over which: a dialog is always over the window it belongs to, whichever of the two its program showed first or a person
//! brought up (a question behind its program looks like a program that hangs: Debian's Drawing, 2026-12-31).

use std::collections::HashMap;
use std::hash::Hash;

/// The places in `wins`, back to front, each window with the one it belongs to: a window's dialogs come right after it, a program's families
/// stand where the frontmost of each stood, and the family of `up` comes in front of all, `up` over its brothers. What a program says of its
/// windows is not trusted: one that belongs to itself, round about, or to none that is here stands by itself.
pub fn order<K: Copy + Eq + Hash>(wins: &[(K, Option<K>)], up: Option<K>) -> Vec<usize> {
    let at: HashMap<K, usize> = wins.iter().enumerate().map(|(i, w)| (w.0, i)).collect();
    let mut over: Vec<Option<usize>> = wins.iter().map(|w| w.1.and_then(|p| at.get(&p).copied())).collect();
    // each window's root, and circles cut where they close
    let mut root: Vec<Option<usize>> = vec![None; wins.len()];
    let mut seen = vec![usize::MAX; wins.len()];
    for i in 0..wins.len() {
        let (mut way, mut j) = (Vec::new(), i);
        let top = loop {
            if let Some(r) = root[j] {
                break r;
            }
            seen[j] = i;
            way.push(j);
            match over[j] {
                Some(p) if seen[p] != i || root[p].is_some() => j = p,
                _ => {
                    over[j] = None;
                    break j;
                }
            }
        };
        way.into_iter().for_each(|w| root[w] = Some(top));
    }
    // how far in front each stands: `up` and what it belongs to before all others
    let mut front: Vec<usize> = (0..wins.len()).collect();
    let mut j = up.and_then(|u| at.get(&u).copied());
    while let Some(i) = j {
        front[i] = wins.len();
        j = over[i];
    }
    let mut family = front.clone();
    for i in 0..wins.len() {
        if let Some(r) = root[i] {
            family[r] = family[r].max(front[i]);
        }
    }
    let mut under: Vec<Vec<usize>> = vec![Vec::new(); wins.len()];
    let mut roots = Vec::new();
    for (i, o) in over.iter().enumerate() {
        match o {
            Some(p) => under[*p].push(i),
            None => roots.push(i),
        }
    }
    roots.sort_by_key(|&r| std::cmp::Reverse(family[r]));
    // a pile: the last put on is the next taken, so the hindmost goes on last
    let (mut pile, mut out) = (roots, Vec::with_capacity(wins.len()));
    while let Some(i) = pile.pop() {
        out.push(i);
        let mut below = std::mem::take(&mut under[i]);
        below.sort_by_key(|&c| std::cmp::Reverse(front[c]));
        pile.extend(below);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(wins: &[(char, char)], up: char) -> String {
        let w: Vec<_> = wins.iter().map(|&(k, p)| (k, (p != '-').then_some(p))).collect();
        let o = order(&w, (up != '-').then_some(up));
        o.iter().map(|&i| wins[i].0).collect()
    }

    #[test]
    fn a_dialog_is_over_its_window() {
        // the dialog shown before its window, as Drawing's
        assert_eq!(said(&[('d', 'w'), ('w', '-')], '-'), "wd");
        assert_eq!(said(&[('d', 'w'), ('w', '-')], 'w'), "wd");
        // nothing else moves
        assert_eq!(said(&[('a', '-'), ('w', '-'), ('d', 'w'), ('b', '-')], '-'), "awdb");
        // brought up by either, both come; a brother chosen is over the other, and its own dialog over it
        let four = [('w', '-'), ('d', 'w'), ('e', 'w'), ('f', 'd'), ('b', '-')];
        assert_eq!(said(&four, 'w'), "bwdfe");
        assert_eq!(said(&four, 'd'), "bwedf");
        assert_eq!(said(&four, 'f'), "bwedf");
        assert_eq!(said(&four, 'b'), "wdfeb");
        assert_eq!(said(&four, 'x'), "wdfeb");
        assert_eq!(said(&[], 'x'), "");
    }

    #[test]
    fn what_a_program_says_wrong() {
        assert_eq!(said(&[('a', 'a'), ('b', '-')], 'a'), "ba");
        assert_eq!(said(&[('a', 'q'), ('b', '-')], '-'), "ab");
        for up in ['-', 'a', 'b', 'c', 'd'] {
            let mut s: Vec<char> = said(&[('a', 'b'), ('b', 'c'), ('c', 'a'), ('d', 'a')], up).chars().collect();
            s.sort();
            assert_eq!(s, ['a', 'b', 'c', 'd'], "a circle loses none and ends: {up}");
        }
        // a chain of a hundred thousand: no deep calls, no square of the count
        let long: Vec<(u32, Option<u32>)> = (0..100_000u32).rev().map(|i| (i, i.checked_sub(1))).collect();
        let o = order(&long, Some(5));
        assert!(o.iter().enumerate().all(|(i, &w)| long[w].0 == i as u32));
    }
}
