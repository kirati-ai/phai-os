// Made by Phai Studio from player.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Player",
    title: "วิดีโอไผ่",
    size: [960, 600],
    controls: &[
        Control { kind: Kind::Panel, id: "menubar", text: "file | ไฟล์\nplay | เล่น\naudio | เสียง\nsubs | คำบรรยาย\nview | มุมมอง\n", bounds: [0, 0, 960, 32], anchor: 7, class: "menubar", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "screen", text: "", bounds: [0, 32, 960, 528], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "welcome", text: "", bounds: [300, 176, 360, 200], anchor: 16, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "welcome_title", text: "วิดีโอไผ่", bounds: [320, 196, 320, 36], anchor: 16, class: "heading center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "welcome_note", text: "ลากไฟล์วิดีโอมาวางที่นี่ หรือเปิดไฟล์", bounds: [320, 240, 320, 48], anchor: 16, class: "dim center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "open", text: "เปิดไฟล์...", bounds: [400, 304, 160, 40], anchor: 16, class: "primary", image: "folder", font_size: 0, bold: false, on_click: "open_file" },
        Control { kind: Kind::Slider, id: "seek", text: "", bounds: [198, 568, 426, 24], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "time_at", text: "0:00", bounds: [134, 568, 60, 24], anchor: 9, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "time_len", text: "0:00", bounds: [632, 568, 64, 24], anchor: 12, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "", bounds: [8, 563, 34, 34], anchor: 9, class: "flat", image: "back-10", font_size: 0, bold: false, on_click: "back" },
        Control { kind: Kind::Button, id: "play", text: "", bounds: [46, 563, 42, 34], anchor: 9, class: "primary", image: "play", font_size: 0, bold: false, on_click: "play" },
        Control { kind: Kind::Button, id: "pause", text: "", bounds: [46, 563, 42, 34], anchor: 9, class: "primary", image: "pause", font_size: 0, bold: false, on_click: "play" },
        Control { kind: Kind::Button, id: "ahead", text: "", bounds: [92, 563, 34, 34], anchor: 9, class: "flat", image: "ahead-10", font_size: 0, bold: false, on_click: "ahead" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [500, 4, 310, 24], anchor: 6, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "speed", text: "", bounds: [420, 4, 76, 24], anchor: 6, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "subs", text: "", bounds: [700, 563, 34, 34], anchor: 12, class: "flat", image: "subtitles", font_size: 0, bold: false, on_click: "subs" },
        Control { kind: Kind::Button, id: "mute", text: "", bounds: [736, 563, 34, 34], anchor: 12, class: "flat", image: "sound", font_size: 0, bold: false, on_click: "mute" },
        Control { kind: Kind::Button, id: "muted", text: "", bounds: [736, 563, 34, 34], anchor: 12, class: "flat", image: "mute", font_size: 0, bold: false, on_click: "mute" },
        Control { kind: Kind::Slider, id: "volume", text: "", bounds: [774, 565, 94, 30], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "volume_at", text: "100%", bounds: [870, 568, 46, 24], anchor: 12, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "full", text: "", bounds: [918, 563, 34, 34], anchor: 12, class: "flat", image: "fullscreen", font_size: 0, bold: false, on_click: "full" },
        Control { kind: Kind::Button, id: "unfull", text: "", bounds: [918, 563, 34, 34], anchor: 12, class: "flat", image: "fullscreen-exit", font_size: 0, bold: false, on_click: "full" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &[];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    let _ = lang;
    None
}

/// Shows the form in `lang` (`en`; empty, or one it has no words in: its own, Thai): every
/// word changes at once, on the next drawing.
pub fn set_language(live: &mut phai_surface::Live, lang: &str) {
    live.set_words(lang, words(lang));
}

/// The form's title in the language of `table` (`live.words`).
pub fn title_in(table: Option<phai_surface::words::Table>) -> &'static str {
    phai_surface::words::word(table, "form.Title", FORM.title)
}

/// The form's theme as designed (its `theme`, the project's sheet): laid over Phai OS's own look.
pub const THEME_CSS: &str = "";
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// A menu by its name (`file` for `menu_file`), for a menu bar's titles (a panel of class `menubar`),
/// in English when `english` (`live.english()`).
pub fn menu_named(name: &str, english: bool) -> Option<Vec<phai_surface::MenuItem>> {
    menu_named_in(name, if english { words("en") } else { None })
}

/// A menu by its name in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_named_in(name: &str, table: Option<phai_surface::words::Table>) -> Option<Vec<phai_surface::MenuItem>> {
    let _ = table;
    match name {
        "file" => Some(menu_file_in(table)),
        "play" => Some(menu_play_in(table)),
        "audio" => Some(menu_audio_in(table)),
        "subs" => Some(menu_subs_in(table)),
        "view" => Some(menu_view_in(table)),
        "picture" => Some(menu_picture_in(table)),
        "shape" => Some(menu_shape_in(table)),
        "pace" => Some(menu_pace_in(table)),
        _ => None,
    }
}

/// The menu "file" as designed.
pub fn menu_file() -> Vec<phai_surface::MenuItem> {
    menu_file_in(None)
}

/// The menu "file", in English when `english`.
pub fn menu_file_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_file_in(if english { words("en") } else { None })
}

/// The menu "file" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_file_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("open_file", word(table, "menu.file.open_file", "เปิดไฟล์...")).icon("folder").keys("Ctrl+O"),
        MenuItem::new("open_subs", word(table, "menu.file.open_subs", "เปิดไฟล์คำบรรยาย...")).icon("subtitles").keys(""),
        MenuItem::new("recent", word(table, "menu.file.recent", "ดูต่อจากที่ค้างไว้")).icon("clock").keys(""),
        MenuItem::line(),
        MenuItem::new("info", word(table, "menu.file.info", "ข้อมูลไฟล์")).icon("help").keys("Ctrl+I"),
        MenuItem::new("about", word(table, "menu.file.about", "เกี่ยวกับวิดีโอไผ่")).icon("video").keys(""),
        MenuItem::line(),
        MenuItem::new("quit", word(table, "menu.file.quit", "ปิดหน้าต่าง")).icon("").keys("Ctrl+W"),
    ]
}

/// The menu "play" as designed.
pub fn menu_play() -> Vec<phai_surface::MenuItem> {
    menu_play_in(None)
}

/// The menu "play", in English when `english`.
pub fn menu_play_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_play_in(if english { words("en") } else { None })
}

/// The menu "play" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_play_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("play_pause", word(table, "menu.play.play_pause", "เล่น / หยุดชั่วคราว")).icon("play").keys("Space"),
        MenuItem::new("stop_menu", word(table, "menu.play.stop_menu", "หยุด")).icon("stop").keys("Ctrl+S"),
        MenuItem::line(),
        MenuItem::new("back_10", word(table, "menu.play.back_10", "ย้อนหลัง 10 วินาที")).icon("back-10").keys("Left"),
        MenuItem::new("ahead_10", word(table, "menu.play.ahead_10", "ข้ามไป 10 วินาที")).icon("ahead-10").keys("Right"),
        MenuItem::new("back_60", word(table, "menu.play.back_60", "ย้อนหลัง 1 นาที")).icon("").keys("Down"),
        MenuItem::new("ahead_60", word(table, "menu.play.ahead_60", "ข้ามไป 1 นาที")).icon("").keys("Up"),
        MenuItem::new("frame_step", word(table, "menu.play.frame_step", "ทีละภาพ")).icon("").keys("."),
        MenuItem::line(),
        MenuItem::new("speed_slower", word(table, "menu.play.speed_slower", "ช้าลง")).icon("").keys("["),
        MenuItem::new("speed_normal", word(table, "menu.play.speed_normal", "ความเร็วปกติ")).icon("").keys("Backspace"),
        MenuItem::new("speed_faster", word(table, "menu.play.speed_faster", "เร็วขึ้น")).icon("").keys("]"),
        MenuItem::line(),
        MenuItem::new("repeat_menu", word(table, "menu.play.repeat_menu", "เล่นซ้ำ")).icon("repeat").keys(""),
    ]
}

/// The menu "audio" as designed.
pub fn menu_audio() -> Vec<phai_surface::MenuItem> {
    menu_audio_in(None)
}

/// The menu "audio", in English when `english`.
pub fn menu_audio_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_audio_in(if english { words("en") } else { None })
}

/// The menu "audio" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_audio_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("mute_menu", word(table, "menu.audio.mute_menu", "ปิดเสียง")).icon("mute").keys("M"),
        MenuItem::new("volume_down", word(table, "menu.audio.volume_down", "ลดเสียง")).icon("sound-1").keys("F8"),
        MenuItem::new("volume_up", word(table, "menu.audio.volume_up", "เพิ่มเสียง")).icon("sound-3").keys("F9"),
        MenuItem::line(),
        MenuItem::new("loud_50", word(table, "menu.audio.loud_50", "ความดัง 50%")).icon("").keys(""),
        MenuItem::new("loud_100", word(table, "menu.audio.loud_100", "ความดัง 100% (เสียงเดิมของหนัง)")).icon("").keys(""),
        MenuItem::new("loud_150", word(table, "menu.audio.loud_150", "ความดัง 150%")).icon("").keys(""),
        MenuItem::new("loud_200", word(table, "menu.audio.loud_200", "ความดัง 200% (ดังสุด)")).icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("audio_next", word(table, "menu.audio.audio_next", "ช่องเสียงถัดไป")).icon("headphones").keys("A"),
    ]
}

/// The menu "subs" as designed.
pub fn menu_subs() -> Vec<phai_surface::MenuItem> {
    menu_subs_in(None)
}

/// The menu "subs", in English when `english`.
pub fn menu_subs_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_subs_in(if english { words("en") } else { None })
}

/// The menu "subs" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_subs_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("subs_next", word(table, "menu.subs.subs_next", "คำบรรยายถัดไป")).icon("subtitles").keys("S"),
        MenuItem::new("subs_off", word(table, "menu.subs.subs_off", "ปิดคำบรรยาย")).icon("").keys(""),
        MenuItem::new("open_subs2", word(table, "menu.subs.open_subs2", "เปิดไฟล์คำบรรยาย...")).icon("folder").keys(""),
        MenuItem::line(),
        MenuItem::new("subs_bigger", word(table, "menu.subs.subs_bigger", "ตัวใหญ่ขึ้น")).icon("").keys("Ctrl+="),
        MenuItem::new("subs_smaller", word(table, "menu.subs.subs_smaller", "ตัวเล็กลง")).icon("").keys("Ctrl+-"),
        MenuItem::new("subs_later", word(table, "menu.subs.subs_later", "คำบรรยายช้าลง 0.1 วินาที")).icon("").keys("H"),
        MenuItem::new("subs_sooner", word(table, "menu.subs.subs_sooner", "คำบรรยายเร็วขึ้น 0.1 วินาที")).icon("").keys("G"),
    ]
}

/// The menu "view" as designed.
pub fn menu_view() -> Vec<phai_surface::MenuItem> {
    menu_view_in(None)
}

/// The menu "view", in English when `english`.
pub fn menu_view_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_view_in(if english { words("en") } else { None })
}

/// The menu "view" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_view_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("fullscreen_menu", word(table, "menu.view.fullscreen_menu", "เต็มจอ")).icon("fullscreen").keys("F11"),
        MenuItem::line(),
        MenuItem::new("fit_window", word(table, "menu.view.fit_window", "พอดีหน้าต่าง")).icon("").keys(""),
        MenuItem::new("fill_window", word(table, "menu.view.fill_window", "เต็มหน้าต่าง (ตัดขอบ)")).icon("").keys(""),
        MenuItem::new("aspect_16_9", word(table, "menu.view.aspect_16_9", "สัดส่วน 16:9")).icon("").keys(""),
        MenuItem::new("aspect_4_3", word(table, "menu.view.aspect_4_3", "สัดส่วน 4:3")).icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("show_bar", word(table, "menu.view.show_bar", "แสดงแถบควบคุมตลอด")).icon("").keys(""),
    ]
}

/// The menu "picture" as designed.
pub fn menu_picture() -> Vec<phai_surface::MenuItem> {
    menu_picture_in(None)
}

/// The menu "picture", in English when `english`.
pub fn menu_picture_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_picture_in(if english { words("en") } else { None })
}

/// The menu "picture" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_picture_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("play_pause", word(table, "menu.picture.play_pause", "เล่น")).icon("play").keys("Space"),
        MenuItem::new("stop_menu", word(table, "menu.picture.stop_menu", "หยุด")).icon("stop").keys("Ctrl+S"),
        MenuItem::new("back_10", word(table, "menu.picture.back_10", "ย้อนหลัง 10 วินาที")).icon("back-10").keys("Left"),
        MenuItem::new("ahead_10", word(table, "menu.picture.ahead_10", "ข้ามไป 10 วินาที")).icon("ahead-10").keys("Right"),
        MenuItem::new("recent", word(table, "menu.picture.recent", "ดูต่อจากที่ค้างไว้")).icon("clock").keys(""),
        MenuItem::line(),
        MenuItem::new("fullscreen_menu", word(table, "menu.picture.fullscreen_menu", "เต็มจอ")).icon("fullscreen").keys("F11"),
        MenuItem::line(),
        MenuItem::new("in_audio", word(table, "menu.picture.in_audio", "เสียง")).icon("sound").keys(""),
        MenuItem::new("in_shape", word(table, "menu.picture.in_shape", "ภาพ")).icon("video").keys(""),
        MenuItem::new("in_subs", word(table, "menu.picture.in_subs", "คำบรรยาย")).icon("subtitles").keys(""),
        MenuItem::new("in_pace", word(table, "menu.picture.in_pace", "การเล่น")).icon("clock").keys(""),
        MenuItem::line(),
        MenuItem::new("open_file", word(table, "menu.picture.open_file", "เปิดไฟล์...")).icon("folder").keys("Ctrl+O"),
        MenuItem::new("info", word(table, "menu.picture.info", "ข้อมูลไฟล์")).icon("help").keys("Ctrl+I"),
        MenuItem::new("quit", word(table, "menu.picture.quit", "ปิดหน้าต่าง")).icon("").keys("Ctrl+W"),
    ]
}

/// The menu "shape" as designed.
pub fn menu_shape() -> Vec<phai_surface::MenuItem> {
    menu_shape_in(None)
}

/// The menu "shape", in English when `english`.
pub fn menu_shape_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_shape_in(if english { words("en") } else { None })
}

/// The menu "shape" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_shape_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("fit_window", word(table, "menu.shape.fit_window", "พอดีหน้าต่าง")).icon("").keys(""),
        MenuItem::new("fill_window", word(table, "menu.shape.fill_window", "เต็มหน้าต่าง (ตัดขอบ)")).icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("aspect_16_9", word(table, "menu.shape.aspect_16_9", "สัดส่วน 16:9")).icon("").keys(""),
        MenuItem::new("aspect_4_3", word(table, "menu.shape.aspect_4_3", "สัดส่วน 4:3")).icon("").keys(""),
    ]
}

/// The menu "pace" as designed.
pub fn menu_pace() -> Vec<phai_surface::MenuItem> {
    menu_pace_in(None)
}

/// The menu "pace", in English when `english`.
pub fn menu_pace_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_pace_in(if english { words("en") } else { None })
}

/// The menu "pace" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_pace_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("back_60", word(table, "menu.pace.back_60", "ย้อนหลัง 1 นาที")).icon("").keys("Down"),
        MenuItem::new("ahead_60", word(table, "menu.pace.ahead_60", "ข้ามไป 1 นาที")).icon("").keys("Up"),
        MenuItem::new("frame_step", word(table, "menu.pace.frame_step", "ทีละภาพ")).icon("").keys("."),
        MenuItem::line(),
        MenuItem::new("speed_slower", word(table, "menu.pace.speed_slower", "ช้าลง")).icon("").keys("["),
        MenuItem::new("speed_normal", word(table, "menu.pace.speed_normal", "ความเร็วปกติ")).icon("").keys("Backspace"),
        MenuItem::new("speed_faster", word(table, "menu.pace.speed_faster", "เร็วขึ้น")).icon("").keys("]"),
        MenuItem::line(),
        MenuItem::new("repeat_menu", word(table, "menu.pace.repeat_menu", "เล่นซ้ำ")).icon("repeat").keys(""),
    ]
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait PlayerEvents {
    fn open_file(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn back(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn play(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ahead(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn subs(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn mute(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn full(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: PlayerEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "open_file" => events.open_file(c),
        "back" => events.back(c),
        "play" => events.play(c),
        "ahead" => events.ahead(c),
        "subs" => events.subs(c),
        "mute" => events.mute(c),
        "full" => events.full(c),
        _ => {}
    }
}
