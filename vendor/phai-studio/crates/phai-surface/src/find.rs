//! Finding things by Thai or English words, as a person types them (a program panel's search,
//! phai-os's request 6: "เมนูต้นไผ่ที่ค้นหาภาษาไทยได้"):
//! - tone marks, ็ and ์, spaces and zero-width spaces do not count (`ไผ` finds ไผ่, `เบราวเซอร`
//!   finds เบราว์เซอร์), Thai digits are digits, ํา is ำ, capitals are small;
//! - words typed on the wrong keyboard are found too: `phai` typed with the Thai keyboard on is
//!   `ย้ฟร`, and `wzj` is ไผ่ typed with the English one (the Kedmanee layout, TIS 820-2538);
//! - what starts with the words comes first, then what has a word starting with them, then what
//!   has them anywhere, then what the other keyboard finds; ties keep their order.
//!
//! The work grows with the number of things and the length of their names, never as its square.

/// Each key of the Kedmanee layout whose Thai is a Thai letter, mark or digit: the key's character
/// on an English (US) keyboard, and the Thai it types.
const KEDMANEE: [(char, char); 83] = [
    ('1', 'ๅ'), ('4', 'ภ'), ('5', 'ถ'), ('6', 'ุ'), ('7', 'ึ'), ('8', 'ค'), ('9', 'ต'), ('0', 'จ'), ('-', 'ข'), ('=', 'ช'),
    ('@', '๑'), ('#', '๒'), ('$', '๓'), ('%', '๔'), ('^', 'ู'), ('&', '฿'), ('*', '๕'), ('(', '๖'), (')', '๗'), ('_', '๘'), ('+', '๙'),
    ('q', 'ๆ'), ('w', 'ไ'), ('e', 'ำ'), ('r', 'พ'), ('t', 'ะ'), ('y', 'ั'), ('u', 'ี'), ('i', 'ร'), ('o', 'น'), ('p', 'ย'), ('[', 'บ'), (']', 'ล'), ('\\', 'ฃ'),
    ('Q', '๐'), ('E', 'ฎ'), ('R', 'ฑ'), ('T', 'ธ'), ('Y', 'ํ'), ('U', '๊'), ('I', 'ณ'), ('O', 'ฯ'), ('P', 'ญ'), ('{', 'ฐ'), ('|', 'ฅ'),
    ('a', 'ฟ'), ('s', 'ห'), ('d', 'ก'), ('f', 'ด'), ('g', 'เ'), ('h', '้'), ('j', '่'), ('k', 'า'), ('l', 'ส'), (';', 'ว'), ('\'', 'ง'),
    ('A', 'ฤ'), ('S', 'ฆ'), ('D', 'ฏ'), ('F', 'โ'), ('G', 'ฌ'), ('H', '็'), ('J', '๋'), ('K', 'ษ'), ('L', 'ศ'), (':', 'ซ'),
    ('z', 'ผ'), ('x', 'ป'), ('c', 'แ'), ('v', 'อ'), ('b', 'ิ'), ('n', 'ื'), ('m', 'ท'), (',', 'ม'), ('.', 'ใ'), ('/', 'ฝ'),
    ('C', 'ฉ'), ('V', 'ฮ'), ('B', 'ฺ'), ('N', '์'), ('<', 'ฒ'), ('>', 'ฬ'), ('?', 'ฦ'),
];

/// Words as they are compared: small letters, Thai digits as digits, ํา as ำ, without tone marks,
/// ็, ์, spaces or zero-width spaces.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // ํ (nikhahit) then า is ำ
            '\u{0E4D}' if chars.peek() == Some(&'\u{0E32}') => {
                chars.next();
                out.push('ำ');
            }
            '\u{0E47}'..='\u{0E4C}' => {}
            '\u{200B}'..='\u{200D}' | '\u{FEFF}' => {}
            c if c.is_whitespace() => {}
            '๐'..='๙' => out.push(char::from(b'0' + (c as u32 - '๐' as u32) as u8)),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// What the same keys type on the other keyboard: English keys as the Thai they type, Thai as the
/// English keys that type it (`phai` ⇄ `ย้ฟร`); anything else as it is.
pub fn swap_layout(s: &str) -> String {
    s.chars().map(|c| KEDMANEE.iter().find_map(|&(en, th)| if c == en { Some(th) } else if c == th { Some(en) } else { None }).unwrap_or(c)).collect()
}

/// Words typed to search for, ready to compare with many names.
#[derive(Debug, Clone)]
pub struct Query {
    direct: String,
    swapped: String,
}

impl Query {
    pub fn new(typed: &str) -> Query {
        let direct = fold(typed);
        let swapped = fold(&swap_layout(typed));
        Query { swapped: if swapped == direct { String::new() } else { swapped }, direct }
    }

    /// Nothing to search for (only spaces or marks typed): everything is found.
    pub fn is_empty(&self) -> bool {
        self.direct.is_empty()
    }

    /// How well `words` (a name) match: 0 it starts with them, 1 a word of it does, 2 it has them;
    /// 3 to 5 the same for the other keyboard; None when they are not in it at all.
    pub fn score(&self, words: &str) -> Option<u8> {
        if self.direct.is_empty() {
            return Some(0);
        }
        let name = fold(words);
        let how = |q: &str| -> Option<u8> {
            if q.is_empty() {
                return None;
            }
            if name.starts_with(q) {
                Some(0)
            } else if words.split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.' | '/' | '(' | ')')).any(|w| fold(w).starts_with(q)) {
                Some(1)
            } else if name.contains(q) {
                Some(2)
            } else {
                None
            }
        };
        how(&self.direct).or_else(|| how(&self.swapped).map(|s| s + 3))
    }

    /// The best score among a thing's names (its Thai name, English name, command, other words).
    pub fn best<'w>(&self, names: impl IntoIterator<Item = &'w str>) -> Option<u8> {
        names.into_iter().filter_map(|n| self.score(n)).min()
    }
}

/// Which of `items` (each with its names) the words `typed` find, best first; ties keep their order.
/// Nothing typed: all of them, in order.
pub fn find<'w, I, N>(typed: &str, items: I) -> Vec<usize>
where
    I: IntoIterator<Item = N>,
    N: IntoIterator<Item = &'w str>,
{
    let q = Query::new(typed);
    let mut found: Vec<(u8, usize)> = items.into_iter().enumerate().filter_map(|(i, names)| q.best(names).map(|s| (s, i))).collect();
    found.sort_by_key(|&(s, i)| (s, i));
    found.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPS: [[&str; 2]; 6] = [["ไฟล์", "Files"], ["เบราว์เซอร์", "Web browser"], ["สมุดจด", "Notes"], ["เครื่องคิดเลข", "Calculator"], ["ไผ่ เทอร์มินัล", "Terminal"], ["ตั้งค่า", "Settings"]];

    fn names() -> Vec<[&'static str; 2]> {
        APPS.to_vec()
    }

    #[test]
    fn thai_found_without_its_marks_and_spaces() {
        assert_eq!(fold("ไผ่ เทอร์มินัล"), "ไผเทอรมินัล");
        assert_eq!(fold("ห้อง ๑๒"), "หอง12");
        assert_eq!(fold("น\u{0E4D}\u{0E32}"), "นำ");
        assert_eq!(fold("A\u{200B}B"), "ab");
        assert_eq!(find("ไฟล", names()), [0]);
        assert_eq!(find("เบราวเซอร", names()), [1]);
        assert_eq!(find("คิด", names()), [3]);
        assert_eq!(find("  ", names()), [0, 1, 2, 3, 4, 5], "nothing typed: everything, in order");
        assert!(find("zzz", names()).is_empty());
    }

    #[test]
    fn the_start_comes_first_then_a_word_then_anywhere() {
        // "te": Terminal starts with it; Notes has it inside
        assert_eq!(find("te", names()), [4, 2]);
        // "b": Web browser has a word starting with it; nothing starts with it
        assert_eq!(find("brow", names()), [1]);
        // a Thai word after a space: เทอร์มินัล in ไผ่ เทอร์มินัล
        let q = Query::new("เทอร");
        assert_eq!(q.score("ไผ่ เทอร์มินัล"), Some(1));
        assert_eq!(q.score("เทอร์มินัล"), Some(0));
        assert_eq!(q.score("ระบบเทอร์มินัล"), Some(2));
    }

    #[test]
    fn the_wrong_keyboard_still_finds() {
        assert_eq!(swap_layout("phai"), "ย้ฟร");
        assert_eq!(swap_layout("ย้ฟร"), "phai");
        assert_eq!(swap_layout("ไผ่"), "wzj");
        // ไฟล์ typed with the English keyboard: ไ w, ฟ a, ล ], ์ N
        assert_eq!(find("wa]N", names()), [0]);
        // Notes typed with the Thai keyboard on: N is ์ (Shift), o น, t ะ, e ำ, s ห
        assert_eq!(find(&swap_layout("Notes"), names()), [2]);
        // a direct match comes before one by the other keyboard
        let q = Query::new("a");
        assert!(q.score("Calculator") < q.score("ฟ"));
        // every key maps both ways, once
        for (i, (en, th)) in KEDMANEE.iter().enumerate() {
            assert!(KEDMANEE[i + 1..].iter().all(|(e, t)| e != en && t != th), "{en} {th} twice");
            assert_eq!(swap_layout(&swap_layout(&en.to_string())), en.to_string());
        }
    }

    #[test]
    fn many_things_are_found_quickly() {
        let many: Vec<String> = (0..20_000).map(|i| format!("โปรแกรมที่ {i} Program {i}")).collect();
        let t = std::time::Instant::now();
        let found = find("19999", many.iter().map(|s| [s.as_str()]));
        assert_eq!(found, [19_999]);
        assert!(t.elapsed().as_secs() < 2, "{:?}", t.elapsed());
    }
}
