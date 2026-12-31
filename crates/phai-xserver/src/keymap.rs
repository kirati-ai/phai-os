//! The keyboard's map, read from the text the desktop gives (the XKB keymap text format, V1, as
//! wl_keyboard.keymap carries it): key names and codes, types, symbols by group and level, which
//! keys are modifiers. What a map says of interpretations is not kept: the desktop itself works out
//! the modifiers.

/// A keymap's text, at most.
const LONGEST: usize = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Type {
    pub name: String,
    pub mods: u8,
    pub levels: u8,
    /// (the modifiers down, the level from 0).
    pub map: Vec<(u8, u8)>,
    pub names: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Key {
    pub name: [u8; 4],
    /// For each group: its type's number, its keysyms by level.
    pub groups: Vec<(u8, Vec<u32>)>,
    pub mods: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub types: Vec<Type>,
    pub keys: Vec<Key>,
    pub groups: Vec<String>,
}

impl Default for Map {
    fn default() -> Map {
        Map { types: required(), keys: vec![Key::default(); 256], groups: vec!["English (US)".into()] }
    }
}

/// The four types every map begins with.
fn required() -> Vec<Type> {
    let t = |name: &str, mods, map: &[(u8, u8)], names: &[&str]| Type { name: name.into(), mods, levels: names.len() as u8, map: map.to_vec(), names: names.iter().map(|n| n.to_string()).collect() };
    vec![
        t("ONE_LEVEL", 0, &[], &["Any"]),
        t("TWO_LEVEL", 1, &[(1, 1)], &["Base", "Shift"]),
        t("ALPHABETIC", 3, &[(1, 1), (2, 1)], &["Base", "Caps"]),
        t("KEYPAD", 0x11, &[(0x10, 1), (1, 1)], &["Base", "Number"]),
    ]
}

#[derive(Debug, PartialEq, Clone)]
enum T {
    Word(String),
    Text(String),
    /// `<AE01>`
    Name(String),
    Sign(char),
}

fn tokens(s: &str) -> Vec<T> {
    let mut v = vec![];
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\0' => break,
            '/' if it.peek() == Some(&'/') => while it.next().is_some_and(|c| c != '\n') {},
            '#' => while it.next().is_some_and(|c| c != '\n') {},
            '"' => v.push(T::Text(it.by_ref().take_while(|c| *c != '"').collect())),
            '<' => v.push(T::Name(it.by_ref().take_while(|c| *c != '>').collect())),
            c if c.is_alphanumeric() || c == '_' => {
                let mut w = c.to_string();
                while let Some(c) = it.next_if(|c| c.is_alphanumeric() || *c == '_') {
                    w.push(c);
                }
                v.push(T::Word(w));
            }
            c if c.is_whitespace() => {}
            c => v.push(T::Sign(c)),
        }
    }
    v
}

fn modifier(w: &str) -> u8 {
    match w.to_ascii_lowercase().as_str() {
        "shift" => 1,
        "lock" => 2,
        "control" => 4,
        "mod1" | "alt" | "meta" => 8,
        "mod2" | "numlock" => 0x10,
        "mod3" => 0x20,
        "mod4" | "super" | "hyper" => 0x40,
        "mod5" | "levelthree" => 0x80,
        _ => 0,
    }
}

const NAMED: &[(&str, u32)] = &[
    ("space", 0x20), ("exclam", 0x21), ("quotedbl", 0x22), ("numbersign", 0x23), ("dollar", 0x24), ("percent", 0x25), ("ampersand", 0x26), ("apostrophe", 0x27), ("parenleft", 0x28), ("parenright", 0x29),
    ("asterisk", 0x2a), ("plus", 0x2b), ("comma", 0x2c), ("minus", 0x2d), ("period", 0x2e), ("slash", 0x2f), ("colon", 0x3a), ("semicolon", 0x3b), ("less", 0x3c), ("equal", 0x3d), ("greater", 0x3e),
    ("question", 0x3f), ("at", 0x40), ("bracketleft", 0x5b), ("backslash", 0x5c), ("bracketright", 0x5d), ("asciicircum", 0x5e), ("underscore", 0x5f), ("grave", 0x60), ("braceleft", 0x7b), ("bar", 0x7c),
    ("braceright", 0x7d), ("asciitilde", 0x7e),
    ("BackSpace", 0xff08), ("Tab", 0xff09), ("Return", 0xff0d), ("Pause", 0xff13), ("Scroll_Lock", 0xff14), ("Sys_Req", 0xff15), ("Escape", 0xff1b), ("Home", 0xff50), ("Left", 0xff51), ("Up", 0xff52),
    ("Right", 0xff53), ("Down", 0xff54), ("Prior", 0xff55), ("Page_Up", 0xff55), ("Next", 0xff56), ("Page_Down", 0xff56), ("End", 0xff57), ("Begin", 0xff58), ("Print", 0xff61), ("Insert", 0xff63),
    ("Menu", 0xff67), ("Help", 0xff6a), ("Break", 0xff6b), ("Mode_switch", 0xff7e), ("Num_Lock", 0xff7f), ("KP_Enter", 0xff8d), ("KP_Home", 0xff95), ("KP_Left", 0xff96), ("KP_Up", 0xff97),
    ("KP_Right", 0xff98), ("KP_Down", 0xff99), ("KP_Prior", 0xff9a), ("KP_Next", 0xff9b), ("KP_End", 0xff9c), ("KP_Begin", 0xff9d), ("KP_Insert", 0xff9e), ("KP_Delete", 0xff9f), ("KP_Equal", 0xffbd),
    ("KP_Multiply", 0xffaa), ("KP_Add", 0xffab), ("KP_Separator", 0xffac), ("KP_Subtract", 0xffad), ("KP_Decimal", 0xffae), ("KP_Divide", 0xffaf), ("Shift_L", 0xffe1), ("Shift_R", 0xffe2),
    ("Control_L", 0xffe3), ("Control_R", 0xffe4), ("Caps_Lock", 0xffe5), ("Meta_L", 0xffe7), ("Meta_R", 0xffe8), ("Alt_L", 0xffe9), ("Alt_R", 0xffea), ("Super_L", 0xffeb), ("Super_R", 0xffec),
    ("Delete", 0xffff), ("ISO_Level3_Shift", 0xfe03), ("ISO_Next_Group", 0xfe08), ("ISO_Left_Tab", 0xfe20),
];

/// A keysym by its name; 0 when it is not known.
pub fn keysym(n: &str) -> u32 {
    let mut c = n.chars();
    match (c.next(), c.as_str()) {
        (Some(a), "") if a.is_ascii_graphic() => return a as u32,
        (Some('U'), hex) if hex.len() >= 4 => {
            if let Ok(v) = u32::from_str_radix(hex, 16) {
                return if v < 0x100 { v } else if v <= 0x10_ffff { 0x100_0000 | v } else { 0 };
            }
        }
        (Some('0'), hex) if hex.starts_with('x') => return u32::from_str_radix(&hex[1..], 16).unwrap_or(0),
        (Some('F'), n) => {
            if let Some(n) = n.parse::<u32>().ok().filter(|n| (1..=35).contains(n)) {
                return 0xffbd + n;
            }
        }
        _ => {}
    }
    if let Some(d) = n.strip_prefix("KP_").and_then(|d| d.parse::<u32>().ok()).filter(|d| *d < 10) {
        return 0xffb0 + d;
    }
    NAMED.iter().find(|k| k.0 == n).map_or(0, |k| k.1)
}

fn number(w: &str) -> usize {
    w.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0)
}

/// Statements, each up to its `;`, of a block whose `{` was read; ends after its `}`.
struct Block<'a> {
    t: &'a [T],
}

impl<'a> Block<'a> {
    fn next(&mut self) -> Option<&'a [T]> {
        let mut deep = 0i32;
        for (i, t) in self.t.iter().enumerate() {
            match t {
                T::Sign('{') => deep += 1,
                T::Sign('}') if deep == 0 => {
                    self.t = &self.t[i + 1..];
                    return None;
                }
                T::Sign('}') => deep -= 1,
                T::Sign(';') if deep == 0 => {
                    let s = &self.t[..i];
                    self.t = &self.t[i + 1..];
                    return Some(s);
                }
                _ => {}
            }
        }
        self.t = &[];
        None
    }
}

/// What is inside a statement's first `{`.
fn body(s: &[T]) -> &[T] {
    s.iter().position(|t| *t == T::Sign('{')).map_or(&[], |i| &s[i + 1..])
}

impl Map {
    pub fn parse(text: &str) -> Option<Map> {
        if text.len() > LONGEST {
            return None;
        }
        let t = tokens(text);
        let mut m = Map { groups: vec![], ..Map::default() };
        let mut codes: std::collections::HashMap<&str, u8> = Default::default();
        let mut all = Block { t: body(&t) };
        while let Some(s) = all.next() {
            let Some(T::Word(what)) = s.first() else { continue };
            let mut b = Block { t: body(s) };
            match what.as_str() {
                "xkb_keycodes" => {
                    while let Some(s) = b.next() {
                        if let [T::Name(n), T::Sign('='), T::Word(c)] = s {
                            if let Ok(c) = c.parse::<u8>() {
                                codes.insert(n, c);
                                for (to, from) in m.keys[c as usize].name.iter_mut().zip(n.bytes()) {
                                    *to = from;
                                }
                            }
                        }
                    }
                }
                "xkb_types" => {
                    while let Some(s) = b.next() {
                        if let [T::Word(w), T::Text(n), ..] = s {
                            if w == "type" {
                                m.add_type(n, body(s));
                            }
                        }
                    }
                }
                "xkb_symbols" => {
                    while let Some(s) = b.next() {
                        m.symbols(s, &codes);
                    }
                }
                _ => {}
            }
        }
        m.keys.iter().any(|k| !k.groups.is_empty()).then(|| {
            if m.groups.is_empty() {
                m.groups.push("Group 1".into());
            }
            m
        })
    }

    fn add_type(&mut self, name: &str, b: &[T]) {
        let mut t = Type { name: name.into(), levels: 1, ..Default::default() };
        let mods = |v: &[T]| v.iter().fold(0u8, |a, t| if let T::Word(w) = t { a | modifier(w) } else { a });
        let mut b = Block { t: b };
        while let Some(s) = b.next() {
            let Some(eq) = s.iter().position(|t| *t == T::Sign('=')) else { continue };
            let (left, right) = (&s[..eq], &s[eq + 1..]);
            let Some(T::Word(w)) = left.first() else { continue };
            match (w.as_str(), right.first()) {
                ("modifiers", _) => t.mods = mods(right),
                ("map", Some(T::Word(l))) => {
                    let l = number(l).clamp(1, 8) as u8;
                    t.levels = t.levels.max(l);
                    t.map.push((mods(&left[1..]), l - 1));
                }
                ("level_name", Some(T::Text(n))) => {
                    let l = left.iter().find_map(|t| if let T::Word(w) = t { Some(number(w)).filter(|n| *n > 0) } else { None }).unwrap_or(1).min(8);
                    t.levels = t.levels.max(l as u8);
                    t.names.resize(t.names.len().max(l), String::new());
                    t.names[l - 1] = n.clone();
                }
                _ => {}
            }
        }
        t.map.retain(|e| e.1 > 0);
        t.names.resize(t.levels as usize, String::new());
        match self.types.iter().position(|o| o.name == name) {
            // the four every program counts on keep their number of levels
            Some(i) if self.types[i].levels == t.levels => self.types[i] = t,
            None if self.types.len() < 255 => self.types.push(t),
            _ => {}
        }
    }

    fn symbols(&mut self, s: &[T], codes: &std::collections::HashMap<&str, u8>) {
        match s {
            [T::Word(w), T::Sign('['), T::Word(g), T::Sign(']'), T::Sign('='), T::Text(n)] if w == "name" => {
                let g = number(g).clamp(1, 4);
                self.groups.resize(self.groups.len().max(g), String::new());
                self.groups[g - 1] = n.clone();
            }
            [T::Word(w), T::Word(m), ..] if w == "modifier_map" => {
                for t in body(s) {
                    if let T::Name(n) = t {
                        if let Some(c) = codes.get(n.as_str()) {
                            self.keys[*c as usize].mods |= modifier(m);
                        }
                    }
                }
            }
            [T::Word(w), T::Name(n), ..] if w == "key" => {
                let Some(c) = codes.get(n.as_str()) else { return };
                self.key(*c, body(s));
            }
            _ => {}
        }
    }

    fn key(&mut self, code: u8, b: &[T]) {
        let mut syms: Vec<Vec<u32>> = vec![];
        let mut types: Vec<(usize, String)> = vec![];
        let mut i = 0;
        // the name before a value, and the group it speaks of (0: none said)
        let (mut what, mut group) = (String::new(), 0);
        while i < b.len() {
            match &b[i] {
                T::Word(w) => {
                    (what, group) = (w.clone(), 0);
                    if let [T::Sign('['), T::Word(g), T::Sign(']'), ..] = &b[i + 1..] {
                        group = number(g).clamp(1, 4);
                        i += 3;
                    }
                }
                T::Text(t) if what == "type" => types.push((group, t.clone())),
                T::Sign('[') => {
                    let mut v = vec![];
                    i += 1;
                    while i < b.len() && b[i] != T::Sign(']') {
                        if let T::Word(w) = &b[i] {
                            v.push(keysym(w));
                        }
                        i += 1;
                    }
                    if what.is_empty() || what == "symbols" {
                        let g = if group == 0 { syms.len() } else { group - 1 };
                        if g < 4 {
                            syms.resize(syms.len().max(g + 1), vec![]);
                            v.truncate(8);
                            syms[g] = v;
                        }
                        what.clear();
                        group = 0;
                    }
                }
                T::Sign('}') => break,
                _ => {}
            }
            i += 1;
        }
        let groups = syms.into_iter().enumerate().map(|(g, mut v)| {
            let said = types.iter().rev().find(|t| t.0 == g + 1).or(types.iter().rev().find(|t| t.0 == 0));
            let t = said.and_then(|t| self.types.iter().position(|k| k.name == t.1)).unwrap_or(match v[..] {
                [] | [_] => 0,
                [a, _] if char::from_u32(a).is_some_and(|c| c.is_ascii_alphabetic()) => 2,
                [_, b] if (0xffaa..=0xffb9).contains(&b) => 3,
                _ => 1,
            });
            v.resize(self.types[t].levels as usize, 0);
            (t as u8, v)
        });
        let groups = groups.collect();
        self.keys[code as usize].groups = groups;
    }

    /// Whether a key held down is pressed again and again: every key but the modifiers.
    pub fn repeats(&self, k: u8) -> bool {
        self.keys[k as usize].mods == 0
    }

    /// Keysyms for one key in the core protocol's table: two levels for each group.
    pub fn core_width(&self) -> usize {
        2 * self.keys.iter().map(|k| k.groups.len()).max().unwrap_or(1).max(1)
    }

    pub fn core_syms(&self, k: u8, per: usize) -> Vec<u32> {
        let k = &self.keys[k as usize];
        (0..per).map(|i| k.groups.get(i / 2).and_then(|g| g.1.get(i % 2)).copied().unwrap_or(0)).collect()
    }

    /// GetModifierMapping: how many keys for each of the eight, and the keys.
    pub fn modifier_keys(&self) -> (u8, Vec<u8>) {
        let of: Vec<Vec<u8>> = (0..8).map(|m| (0..=255u8).filter(|k| self.keys[*k as usize].mods & 1 << m != 0).collect()).collect();
        let per = of.iter().map(|v| v.len()).max().unwrap_or(0).clamp(1, 31);
        let v = of.into_iter().flat_map(|mut v| {
            v.resize(per, 0);
            v
        });
        (per as u8, v.collect())
    }

    /// The keysym a key gives with these modifiers in this group (what programs work out themselves;
    /// for the server's own use and its tests).
    pub fn sym(&self, k: u8, mods: u8, group: u8) -> u32 {
        let k = &self.keys[k as usize];
        let Some((t, syms)) = k.groups.get(group as usize % k.groups.len().max(1)) else { return 0 };
        let t = &self.types[*t as usize];
        let l = t.map.iter().find(|e| e.0 == mods & t.mods).map_or(0, |e| e.1);
        syms.get(l as usize).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktops_own() {
        let m = Map::parse(&phai_input::xkb::keymap(&phai_input::KEDMANEE)).expect("read");
        assert_eq!(m.groups, ["English (US)", "Thai"]);
        // evdev's codes and 8: a is 30, Shift 42, keypad 7 71
        assert_eq!((m.sym(38, 0, 0), m.sym(38, 1, 0), m.sym(38, 2, 0), m.sym(38, 3, 0)), (0x61, 0x41, 0x41, 0x61));
        assert_eq!((m.sym(38, 0, 1), m.sym(38, 1, 1)), (0x100_0e1f, 0x100_0e24));
        assert_eq!((m.sym(79, 0, 0), m.sym(79, 0x10, 1)), (0xff95, 0xffb7));
        assert_eq!((m.keys[50].mods, m.repeats(50), m.repeats(38)), (1, false, true));
        assert_eq!(m.sym(10, 1, 0), '!' as u32);
        let (per, v) = m.modifier_keys();
        assert_eq!((per, &v[..2], v.len()), (2, &[50, 62][..], 16));
        assert_eq!((m.core_width(), m.core_syms(38, 4)), (4, vec![0x61, 0x41, 0x100_0e1f, 0x100_0e24]));
        // every key that types something has a keysym the map's reader knows
        for (i, k) in m.keys.iter().enumerate() {
            assert!(k.groups.iter().all(|g| g.1.iter().all(|s| *s != 0)), "key {i}: {k:?}");
        }
    }

    #[test]
    fn others_ways_to_say_it() {
        let t = "xkb_keymap { xkb_keycodes \"x\" { <AE01> = 10; <LFSH>=50; }; xkb_symbols \"y\" { key <AE01> { [ 1, exclam ] }; key <LFSH> { [ Shift_L ] }; modifier_map Shift { <LFSH> }; }; };";
        let m = Map::parse(t).expect("read");
        assert_eq!((m.sym(10, 0, 0), m.sym(10, 1, 0), m.keys[50].mods), (0x31, 0x21, 1));
        for cut in 0..t.len() {
            let _ = Map::parse(&t[..cut]);
        }
        assert!(Map::parse("").is_none() && Map::parse("xkb_keymap {").is_none());
    }
}
