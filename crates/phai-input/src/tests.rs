use crate::*;

/// X keysym names of the Thai block, U+0E01 onwards (xkeyboard-config names Thai keys by these;
/// the order is Unicode's): an independent way to read the reference layouts.
const THAI_NAMES: [&str; 90] = [
    "kokai", "khokhai", "khokhuat", "khokhwai", "khokhon", "khorakhang", "ngongu", "chochan", "choching", "chochang", "soso", "chochoe", "yoying", "dochada", "topatak", "thothan", "thonangmontho", "thophuthao", "nonen", "dodek",
    "totao", "thothung", "thothahan", "thothong", "nonu", "bobaimai", "popla", "phophung", "fofa", "phophan", "fofan", "phosamphao", "moma", "yoyak", "rorua", "ru", "loling", "lu", "wowaen", "sosala", "sorusi", "sosua", "hohip",
    "lochula", "oang", "honokhuk", "paiyannoi", "saraa", "maihanakat", "saraaa", "saraam", "sarai", "saraii", "saraue", "sarauee", "sarau", "sarauu", "phinthu", "", "", "", "", "baht", "sarae", "saraae", "sarao",
    "saraaimaimuan", "saraaimaimalai", "lakkhangyao", "maiyamok", "maitaikhu", "maiek", "maitho", "maitri", "maichattawa", "thanthakhat", "nikhahit", "", "", "leksun", "leknung", "leksong", "leksam", "leksi", "lekha", "lekhok", "lekchet", "lekpaet", "lekkao", "",
];

fn keysym(name: &str) -> char {
    if let Some(t) = name.strip_prefix("Thai_") {
        let i = THAI_NAMES.iter().position(|n| *n == t).unwrap_or_else(|| panic!("{name}"));
        return char::from_u32(0x0E01 + i as u32).unwrap();
    }
    match name {
        "underscore" => '_',
        "percent" => '%',
        "plus" => '+',
        "slash" => '/',
        "minus" => '-',
        "quotedbl" => '"',
        "comma" => ',',
        "period" => '.',
        "parenleft" => '(',
        "parenright" => ')',
        "question" => '?',
        "equal" => '=',
        other => panic!("{other}"),
    }
}

/// XKB key names of the rows, in the order of [`ROWS`].
const XKB_ROWS: [&[&str]; 5] = [
    &["TLDE", "AE01", "AE02", "AE03", "AE04", "AE05", "AE06", "AE07", "AE08", "AE09", "AE10", "AE11", "AE12"],
    &["AD01", "AD02", "AD03", "AD04", "AD05", "AD06", "AD07", "AD08", "AD09", "AD10", "AD11", "AD12"],
    &["AC01", "AC02", "AC03", "AC04", "AC05", "AC06", "AC07", "AC08", "AC09", "AC10", "AC11"],
    &["BKSL"],
    &["AB01", "AB02", "AB03", "AB04", "AB05", "AB06", "AB07", "AB08", "AB09", "AB10"],
];

/// The keys of one `xkb_symbols "variant"` of xkeyboard-config's symbols/th.
fn reference(variant: &str) -> Vec<(String, char, char)> {
    let text = include_str!("../testdata/xkb-symbols-th");
    let start = text.find(&format!("xkb_symbols \"{variant}\"")).unwrap();
    let body = &text[start..start + text[start..].find("\n};").unwrap()];
    body.lines()
        .filter_map(|l| {
            let l = l.trim();
            let name = l.strip_prefix("key <")?.split('>').next()?.to_string();
            let inner = l.split("{[").nth(1)?.split("]}").next()?;
            let syms: Vec<&str> = inner.split(',').map(str::trim).collect();
            Some((name, keysym(syms[0]), keysym(syms[1])))
        })
        .collect()
}

fn check(l: &Layout, variant: &str) {
    let r = reference(variant);
    assert_eq!(r.len(), 47, "{variant}");
    for (row, names) in XKB_ROWS.iter().enumerate() {
        for (i, n) in names.iter().enumerate() {
            let code = ROWS[row][i];
            let (_, a, b) = r.iter().find(|k| k.0 == *n).unwrap_or_else(|| panic!("{n}"));
            assert_eq!((l.char(code, false), l.char(code, true)), (Some(*a), Some(*b)), "{variant} <{n}>");
        }
    }
}

#[test]
fn kedmanee_matches_the_reference() {
    check(&KEDMANEE, "basic");
}

#[test]
fn pattachote_matches_the_reference() {
    check(&PATTACHOTE, "pat");
}

#[test]
fn grave_switches_and_keys_type() {
    let mut k = Keyboard::default();
    assert_eq!(k.key(30, true), Some(Press::Char('a')));
    assert_eq!(k.key(KEY_GRAVE, true), Some(Press::Switch(1)));
    assert_eq!(k.key(KEY_GRAVE, false), None);
    // ไผ่ on Kedmanee: w (ไ), z (ผ), j (่)
    let typed: String = [17, 44, 36].iter().filter_map(|&c| match k.key(c, true) {
        Some(Press::Char(ch)) => Some(ch),
        _ => None,
    }).collect();
    assert_eq!(typed, "ไผ่");
    k.key(KEY_LEFTSHIFT, true);
    assert_eq!(k.key(2, true), Some(Press::Char('+')));
    k.key(KEY_LEFTSHIFT, false);
    assert_eq!(k.key(KEY_ENTER, true), Some(Press::Key(KEY_ENTER)));
    assert_eq!(k.key(KEY_GRAVE, true), Some(Press::Switch(0)));
    k.key(KEY_CAPSLOCK, true);
    assert_eq!(k.key(30, true), Some(Press::Char('A')), "caps on letters");
    assert_eq!(k.key(2, true), Some(Press::Char('1')), "not on digits");
}

#[test]
fn the_keymap_text() {
    let k = xkb::keymap(&KEDMANEE);
    assert!(k.ends_with("};\n};\n\0"));
    assert!(k.contains("<K17> = 25;"), "evdev + 8");
    assert!(k.contains("key <K17> { type[Group1] = \"ALPHABETIC\", type[Group2] = \"TWO_LEVEL\", symbols[Group1] = [ w, W ], symbols[Group2] = [ U0E44, U0022 ] };"));
    assert_eq!(k.matches("key <K").count(), 47);
    assert!(k.contains("key <SPCE> { symbols[Group1] = [ space ], symbols[Group2] = [ space ] };"));
    for line in k.lines().filter(|l| l.trim_start().starts_with("key <")) {
        assert!(line.contains("Group2"), "every key has the Thai group: {line}");
    }
    // braces balance
    assert_eq!(k.matches('{').count(), k.matches('}').count());
}

#[test]
fn events_parse() {
    let mut b = vec![0u8; 48];
    b[16..18].copy_from_slice(&1u16.to_ne_bytes());
    b[18..20].copy_from_slice(&30u16.to_ne_bytes());
    b[20..24].copy_from_slice(&1i32.to_ne_bytes());
    #[cfg(unix)]
    {
        let e = crate::evdev::parse(&b);
        assert_eq!(e[0], crate::evdev::Event { kind: 1, code: 30, value: 1 });
        assert_eq!(e[1].kind, 0);
        assert_eq!(crate::evdev::EVIOCGRAB, 0x4004_4590);
        assert_eq!(crate::evdev::eviocgabs(0), 0x8018_4540);
    }
    let _ = b;
}

/// A PIN typed with any layout: the number row's keys by place, Thai digits as digits.
#[test]
fn digits_from_any_layout() {
    let typed = |s: &str| s.chars().map(|c| digit_of(c).unwrap_or('x')).collect::<String>();
    assert_eq!(typed("1234567890"), "1234567890");
    assert_eq!(typed("ๅ/-ภถุึคตจ"), "1234567890", "Kedmanee's number row");
    assert_eq!(typed("=๒๓๔๕ู๗๘๙๐"), "1234567890", "Pattachote's");
    assert_eq!(typed("๑๒๓๔๕๖๗๘๙๐"), "1234567890");
    assert_eq!(typed("aกข_ "), "xxxxx");
    // every key of the row, read back from the layout itself
    for l in [&KEDMANEE, &PATTACHOTE, &US] {
        // evdev's KEY_1 (2) to KEY_0 (11)
        for (k, code) in (2u16..=11).enumerate() {
            assert_eq!(digit_of(l.char(code, false).unwrap()), char::from_digit((k as u32 + 1) % 10, 10), "{} key {}", l.name, k + 1);
        }
    }
}

/// What a device is from its bits (linux/input-event-codes.h): the ACPI lid, the power button
/// alone, a keyboard that also has a power key, a mouse; the lid's and the power key's events,
/// a held key's repeats not presses.
#[test]
fn lids_and_power_keys() {
    use crate::events::*;
    let bits = |n: &[usize], len: usize| {
        let mut v = vec![0u8; len];
        for &i in n {
            v[i / 8] |= 1 << (i % 8);
        }
        v
    };
    let ev = |t: &[u16]| bits(&t.iter().map(|&x| x as usize).collect::<Vec<_>>(), 4);
    assert_eq!(kind_of(&ev(&[EV_SYN, EV_SW]), &bits(&[], 96), &bits(&[SW_LID as usize], 4), &[0; 4]), Kind::Lid);
    assert_eq!(kind_of(&ev(&[EV_SYN, EV_KEY]), &bits(&[KEY_POWER as usize], 96), &[0; 4], &[0; 4]), Kind::PowerKeys);
    assert_eq!(kind_of(&ev(&[EV_SYN, EV_KEY]), &bits(&[KEY_SLEEP as usize], 96), &[0; 4], &[0; 4]), Kind::PowerKeys);
    assert_eq!(kind_of(&ev(&[EV_SYN, EV_KEY]), &bits(&[30, 57, KEY_POWER as usize], 96), &[0; 4], &[0; 4]), Kind::Keyboard);
    assert_eq!(kind_of(&ev(&[EV_SYN, EV_KEY, EV_REL]), &bits(&[0x110], 96), &[0; 4], &[0; 4]), Kind::Mouse);
    assert_eq!(kind_of(&ev(&[EV_SYN, EV_SW]), &[0; 96], &bits(&[1], 4), &[0; 4]), Kind::Other, "a tablet-mode switch is not a lid");
    let e = |kind, code, value| Event { kind, code, value };
    assert_eq!(lid_event(&e(EV_SW, SW_LID, 1)), Some(true));
    assert_eq!(lid_event(&e(EV_SW, SW_LID, 0)), Some(false));
    assert_eq!(lid_event(&e(EV_KEY, SW_LID, 1)), None);
    assert_eq!(power_press(&e(EV_KEY, KEY_POWER, 1)), Some(KEY_POWER));
    assert_eq!(power_press(&e(EV_KEY, KEY_POWER, 2)), None, "held");
    assert_eq!(power_press(&e(EV_KEY, KEY_POWER, 0)), None, "let go");
    assert_eq!(power_press(&e(EV_KEY, 30, 1)), None);
}
