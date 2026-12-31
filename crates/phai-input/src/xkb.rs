//! An XKB keymap in its text form (the "XKB_V1" format wl_keyboard.keymap carries, as
//! libxkbcommon reads it: docs "The XKB keymap text format, V1"), made from Phai's own layout
//! tables: group 1 English (US), group 2 Thai (Kedmanee or Pattachote). XKB key codes are evdev
//! codes plus 8. The real modifiers keep their fixed order: Shift, Lock, Control, Mod1 (Alt),
//! Mod2 (NumLock), Mod3, Mod4 (Super), Mod5.

use crate::{Layout, ROWS, US};
use std::fmt::Write;

/// Keys that type nothing, by XKB name, evdev code and keysym.
const OTHERS: [(&str, u16, &str); 46] = [
    ("ESC", 1, "Escape"),
    ("BKSP", 14, "BackSpace"),
    ("TAB", 15, "Tab"),
    ("RTRN", 28, "Return"),
    ("LCTL", 29, "Control_L"),
    ("LFSH", 42, "Shift_L"),
    ("RTSH", 54, "Shift_R"),
    ("LALT", 56, "Alt_L"),
    ("SPCE", 57, "space"),
    ("CAPS", 58, "Caps_Lock"),
    ("FK01", 59, "F1"),
    ("FK02", 60, "F2"),
    ("FK03", 61, "F3"),
    ("FK04", 62, "F4"),
    ("FK05", 63, "F5"),
    ("FK06", 64, "F6"),
    ("FK07", 65, "F7"),
    ("FK08", 66, "F8"),
    ("FK09", 67, "F9"),
    ("FK10", 68, "F10"),
    ("FK11", 87, "F11"),
    ("FK12", 88, "F12"),
    ("RCTL", 97, "Control_R"),
    ("RALT", 100, "Alt_R"),
    ("HOME", 102, "Home"),
    ("UP", 103, "Up"),
    ("PGUP", 104, "Prior"),
    ("LEFT", 105, "Left"),
    ("RGHT", 106, "Right"),
    ("END", 107, "End"),
    ("DOWN", 108, "Down"),
    ("PGDN", 109, "Next"),
    ("INS", 110, "Insert"),
    ("DELE", 111, "Delete"),
    ("NMLK", 69, "Num_Lock"),
    ("SCLK", 70, "Scroll_Lock"),
    ("KPMU", 55, "KP_Multiply"),
    ("KPSU", 74, "KP_Subtract"),
    ("KPAD", 78, "KP_Add"),
    ("KPEN", 96, "KP_Enter"),
    ("KPDV", 98, "KP_Divide"),
    ("KPEQ", 117, "KP_Equal"),
    ("PRSC", 99, "Print"),
    ("PAUS", 119, "Pause"),
    ("RWIN", 126, "Super_R"),
    ("MENU", 127, "Menu"),
];

/// The keypad's keys with two meanings: NumLock off, and on.
const PAD: [(&str, u16, &str, &str); 11] = [
    ("KP7", 71, "KP_Home", "KP_7"),
    ("KP8", 72, "KP_Up", "KP_8"),
    ("KP9", 73, "KP_Prior", "KP_9"),
    ("KP4", 75, "KP_Left", "KP_4"),
    ("KP5", 76, "KP_Begin", "KP_5"),
    ("KP6", 77, "KP_Right", "KP_6"),
    ("KP1", 79, "KP_End", "KP_1"),
    ("KP2", 80, "KP_Down", "KP_2"),
    ("KP3", 81, "KP_Next", "KP_3"),
    ("KP0", 82, "KP_Insert", "KP_0"),
    ("KPDL", 83, "KP_Delete", "KP_Decimal"),
];

/// A keysym name for a character: Unicode keysyms (U0E01) for all but letters and digits.
fn sym(c: char) -> String {
    if c.is_ascii_alphanumeric() {
        c.to_string()
    } else {
        format!("U{:04X}", c as u32)
    }
}

/// The keymap text, with `thai` as group 2; it ends with a zero byte, as clients map it.
pub fn keymap(thai: &Layout) -> String {
    let mut k = String::from("xkb_keymap {\nxkb_keycodes \"phai\" {\n  minimum = 8;\n  maximum = 255;\n");
    let mut names = Vec::new();
    for row in ROWS {
        for &c in row {
            names.push((format!("K{c}"), c));
        }
    }
    for (n, c, _) in OTHERS {
        names.push((n.to_string(), c));
    }
    for (n, c, _, _) in PAD {
        names.push((n.to_string(), c));
    }
    names.push(("LWIN".into(), 125));
    for (n, c) in &names {
        let _ = writeln!(k, "  <{n}> = {};", c + 8);
    }
    k.push_str("};\nxkb_types \"phai\" {\n");
    k.push_str("  type \"ONE_LEVEL\" { modifiers = none; level_name[Level1] = \"Any\"; };\n");
    k.push_str("  type \"TWO_LEVEL\" { modifiers = Shift; map[Shift] = Level2; level_name[Level1] = \"Base\"; level_name[Level2] = \"Shift\"; };\n");
    k.push_str("  type \"ALPHABETIC\" { modifiers = Shift+Lock; map[Shift] = Level2; map[Lock] = Level2; level_name[Level1] = \"Base\"; level_name[Level2] = \"Caps\"; };\n");
    k.push_str("  type \"KEYPAD\" { modifiers = Shift+Mod2; map[Mod2] = Level2; map[Shift] = Level2; level_name[Level1] = \"Base\"; level_name[Level2] = \"Number\"; };\n");
    k.push_str("};\nxkb_compatibility \"phai\" {\n");
    k.push_str("  interpret Shift_L { action = SetMods(modifiers=Shift); };\n  interpret Shift_R { action = SetMods(modifiers=Shift); };\n");
    k.push_str("  interpret Control_L { action = SetMods(modifiers=Control); };\n  interpret Control_R { action = SetMods(modifiers=Control); };\n");
    k.push_str("  interpret Alt_L { action = SetMods(modifiers=Mod1); };\n  interpret Alt_R { action = SetMods(modifiers=Mod1); };\n");
    k.push_str("  interpret Super_L { action = SetMods(modifiers=Mod4); };\n  interpret Super_R { action = SetMods(modifiers=Mod4); };\n  interpret Num_Lock { action = LockMods(modifiers=Mod2); };\n  interpret Caps_Lock { action = LockMods(modifiers=Lock); };\n");
    k.push_str("};\nxkb_symbols \"phai\" {\n  name[Group1] = \"English (US)\";\n");
    let _ = writeln!(k, "  name[Group2] = \"Thai\";");
    let us = US.keys();
    for (code, t0, t1) in thai.keys() {
        let Some(&(_, u0, u1)) = us.iter().find(|u| u.0 == code) else { continue };
        let ty = if u0.is_ascii_alphabetic() { "ALPHABETIC" } else { "TWO_LEVEL" };
        let _ = writeln!(k, "  key <K{code}> {{ type[Group1] = \"{ty}\", type[Group2] = \"TWO_LEVEL\", symbols[Group1] = [ {}, {} ], symbols[Group2] = [ {}, {} ] }};", sym(u0), sym(u1), sym(t0), sym(t1));
    }
    // every key has both groups: a key with one group made programs (Wine) fall back to English
    // after it, in the middle of Thai typing
    for (n, _, s) in OTHERS {
        let _ = writeln!(k, "  key <{n}> {{ symbols[Group1] = [ {s} ], symbols[Group2] = [ {s} ] }};");
    }
    for (n, _, off, on) in PAD {
        let _ = writeln!(k, "  key <{n}> {{ type = \"KEYPAD\", symbols[Group1] = [ {off}, {on} ], symbols[Group2] = [ {off}, {on} ] }};");
    }
    k.push_str("  key <LWIN> { symbols[Group1] = [ Super_L ], symbols[Group2] = [ Super_L ] };\n");
    k.push_str("  modifier_map Shift { <LFSH>, <RTSH> };\n  modifier_map Lock { <CAPS> };\n  modifier_map Control { <LCTL>, <RCTL> };\n");
    k.push_str("  modifier_map Mod1 { <LALT>, <RALT> };\n  modifier_map Mod2 { <NMLK> };\n  modifier_map Mod4 { <LWIN>, <RWIN> };\n};\n};\n");
    k.push('\0');
    k
}
