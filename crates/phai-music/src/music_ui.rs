// Made by Phai Studio from music.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Music",
    title: "เพลงไผ่ · Phai Music",
    size: [980, 640],
    controls: &[
        Control { kind: Kind::Panel, id: "menubar", text: "file | ไฟล์\nplay | เล่น\nview | มุมมอง\n", bounds: [0, 0, 980, 32], anchor: 7, class: "menubar", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "findbox", text: "", bounds: [12, 42, 196, 32], anchor: 3, class: "field", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "find", text: "ค้นหาเพลง", bounds: [14, 42, 166, 32], anchor: 3, class: "address", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "find_icon", text: "", bounds: [184, 50, 16, 16], anchor: 3, class: "dim", image: "search-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "nav_songs", text: "เพลงทั้งหมด", bounds: [10, 84, 200, 36], anchor: 3, class: "nav", image: "music", font_size: 0, bold: false, on_click: "page_songs" },
        Control { kind: Kind::Button, id: "nav_albums", text: "อัลบั้ม", bounds: [10, 122, 200, 36], anchor: 3, class: "nav", image: "album", font_size: 0, bold: false, on_click: "page_albums" },
        Control { kind: Kind::Button, id: "nav_artists", text: "ศิลปิน", bounds: [10, 160, 200, 36], anchor: 3, class: "nav", image: "user", font_size: 0, bold: false, on_click: "page_artists" },
        Control { kind: Kind::Button, id: "nav_folders", text: "โฟลเดอร์", bounds: [10, 198, 200, 36], anchor: 3, class: "nav", image: "folder", font_size: 0, bold: false, on_click: "page_folders" },
        Control { kind: Kind::Panel, id: "nav_line", text: "", bounds: [22, 244, 176, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "nav_queue", text: "คิวที่จะเล่น", bounds: [10, 254, 200, 36], anchor: 3, class: "nav", image: "list", font_size: 0, bold: false, on_click: "page_queue" },
        Control { kind: Kind::Button, id: "nav_playlists", text: "เพลย์ลิสต์", bounds: [10, 292, 200, 36], anchor: 3, class: "nav", image: "playlist", font_size: 0, bold: false, on_click: "page_playlists" },
        Control { kind: Kind::Button, id: "nav_settings", text: "ตั้งค่า", bounds: [10, 500, 200, 36], anchor: 9, class: "nav", image: "settings", font_size: 0, bold: false, on_click: "page_settings" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [220, 40, 1, 500], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "", bounds: [232, 46, 32, 32], anchor: 3, class: "flat", image: "back", font_size: 0, bold: false, on_click: "go_back" },
        Control { kind: Kind::Label, id: "heading", text: "เพลงทั้งหมด", bounds: [272, 40, 440, 42], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "count", text: "", bounds: [712, 50, 256, 24], anchor: 6, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "play_all", text: "เล่นทั้งหมด", bounds: [236, 90, 136, 34], anchor: 3, class: "primary", image: "play", font_size: 0, bold: false, on_click: "play_all" },
        Control { kind: Kind::Button, id: "shuffle_all", text: "สุ่มเล่น", bounds: [380, 90, 116, 34], anchor: 3, class: "", image: "shuffle", font_size: 0, bold: false, on_click: "shuffle_all" },
        Control { kind: Kind::Button, id: "queue_all", text: "เพิ่มในคิว", bounds: [504, 90, 140, 34], anchor: 3, class: "", image: "list", font_size: 0, bold: false, on_click: "queue_all" },
        Control { kind: Kind::Button, id: "new_playlist", text: "เพลย์ลิสต์ใหม่", bounds: [236, 90, 148, 34], anchor: 3, class: "", image: "add", font_size: 0, bold: false, on_click: "new_playlist" },
        Control { kind: Kind::Button, id: "save_queue", text: "บันทึกเป็นเพลย์ลิสต์", bounds: [380, 90, 188, 34], anchor: 3, class: "", image: "playlist", font_size: 0, bold: false, on_click: "save_queue" },
        Control { kind: Kind::Button, id: "clear_queue", text: "ล้างคิว", bounds: [576, 90, 108, 34], anchor: 3, class: "", image: "delete", font_size: 0, bold: false, on_click: "clear_queue" },
        Control { kind: Kind::Combo, id: "sort", text: "ศิลปิน\nชื่อเพลง\nอัลบั้ม\nความยาว\nปี\nแนวเพลง\nวันที่เพิ่ม", bounds: [796, 90, 172, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "sort_changed" },
        Control { kind: Kind::List, id: "list", text: "ไม่มีเพลงที่ตรงกับที่ค้นหา", bounds: [232, 134, 736, 406], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "welcome", text: "", bounds: [330, 150, 540, 330], anchor: 16, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "welcome_pic", text: "", bounds: [576, 178, 48, 48], anchor: 16, class: "", image: "music", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "welcome_title", text: "ยังไม่มีเพลง", bounds: [350, 238, 500, 40], anchor: 16, class: "heading center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "welcome_text", text: "วางไฟล์เพลงไว้ในโฟลเดอร์ เพลง หรือ Music ของคุณ", bounds: [350, 286, 500, 26], anchor: 16, class: "dim center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "welcome_text2", text: "หรือเพิ่มโฟลเดอร์อื่น เช่น แฟลชไดรฟ์ แล้วเพลงไผ่จะค้นหาให้เอง", bounds: [350, 312, 500, 26], anchor: 16, class: "dim center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "welcome_formats", text: "เล่นได้: MP3, AAC, M4A, FLAC, Ogg Vorbis, Opus, WAV", bounds: [350, 346, 500, 24], anchor: 16, class: "dim center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "welcome_add", text: "เพิ่มโฟลเดอร์", bounds: [416, 400, 176, 38], anchor: 16, class: "primary", image: "add", font_size: 0, bold: false, on_click: "add_folder" },
        Control { kind: Kind::Button, id: "welcome_open", text: "เปิดไฟล์เพลง", bounds: [604, 400, 176, 38], anchor: 16, class: "", image: "folder", font_size: 0, bold: false, on_click: "open_files" },
        Control { kind: Kind::Label, id: "set_folders", text: "โฟลเดอร์เพลง", bounds: [232, 86, 400, 28], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "folders", text: "ยังไม่มีโฟลเดอร์ เพิ่มโฟลเดอร์ที่เก็บเพลง", bounds: [236, 118, 520, 150], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add_folder", text: "เพิ่มโฟลเดอร์", bounds: [772, 118, 180, 34], anchor: 6, class: "", image: "add", font_size: 0, bold: false, on_click: "add_folder" },
        Control { kind: Kind::Button, id: "rescan_now", text: "ค้นหาเพลงใหม่", bounds: [772, 158, 180, 34], anchor: 6, class: "", image: "restart", font_size: 0, bold: false, on_click: "rescan_now" },
        Control { kind: Kind::Label, id: "scan_note", text: "", bounds: [236, 272, 716, 24], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "set_play", text: "การเล่น", bounds: [232, 300, 400, 28], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_resume", text: "เปิดโปรแกรมแล้วเล่นต่อจากที่ค้างไว้", bounds: [236, 334, 600, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "resume", text: "", bounds: [906, 335, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "resume_changed" },
        Control { kind: Kind::Label, id: "lbl_art", text: "แสดงภาพปกอัลบั้ม", bounds: [236, 370, 600, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "show_art", text: "", bounds: [906, 371, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "show_art_changed" },
        Control { kind: Kind::Label, id: "lbl_level", text: "ปรับความดังให้เท่ากัน (ReplayGain)", bounds: [236, 408, 400, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "leveling", text: "ปิด\nตามเพลง\nตามอัลบั้ม", bounds: [652, 404, 300, 34], anchor: 6, class: "segmented", image: "", font_size: 0, bold: false, on_click: "leveling_changed" },
        Control { kind: Kind::Label, id: "lbl_out", text: "เสียงออกทาง", bounds: [236, 448, 400, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "output", text: "อัตโนมัติ\nPipeWire\nการ์ดเสียง", bounds: [652, 444, 300, 34], anchor: 6, class: "segmented", image: "", font_size: 0, bold: false, on_click: "output_changed" },
        Control { kind: Kind::Label, id: "out_note", text: "", bounds: [236, 484, 716, 24], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "playbar", text: "", bounds: [0, 548, 980, 92], anchor: 13, class: "bar", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "art", text: "", bounds: [14, 558, 72, 72], anchor: 9, class: "", image: "music", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "np_title", text: "ยังไม่ได้เล่นเพลง", bounds: [98, 568, 250, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "np_artist", text: "", bounds: [98, 594, 250, 24], anchor: 9, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "shuffle", text: "", bounds: [388, 556, 34, 34], anchor: 8, class: "flat", image: "shuffle", font_size: 0, bold: false, on_click: "shuffle" },
        Control { kind: Kind::Button, id: "prev", text: "", bounds: [428, 556, 34, 34], anchor: 8, class: "flat", image: "prev", font_size: 0, bold: false, on_click: "prev" },
        Control { kind: Kind::Button, id: "play", text: "", bounds: [468, 552, 44, 42], anchor: 8, class: "primary", image: "play", font_size: 0, bold: false, on_click: "play" },
        Control { kind: Kind::Button, id: "pause", text: "", bounds: [468, 552, 44, 42], anchor: 8, class: "primary", image: "pause", font_size: 0, bold: false, on_click: "play" },
        Control { kind: Kind::Button, id: "next", text: "", bounds: [518, 556, 34, 34], anchor: 8, class: "flat", image: "next", font_size: 0, bold: false, on_click: "next" },
        Control { kind: Kind::Button, id: "repeat", text: "", bounds: [558, 556, 34, 34], anchor: 8, class: "flat", image: "repeat", font_size: 0, bold: false, on_click: "repeat" },
        Control { kind: Kind::Button, id: "repeat1", text: "", bounds: [558, 556, 34, 34], anchor: 8, class: "flat", image: "repeat-one", font_size: 0, bold: false, on_click: "repeat" },
        Control { kind: Kind::Label, id: "time_at", text: "0:00", bounds: [258, 602, 64, 24], anchor: 8, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Slider, id: "seek", text: "", bounds: [330, 600, 320, 28], anchor: 8, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "time_left", text: "0:00", bounds: [658, 602, 64, 24], anchor: 8, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "to_queue", text: "", bounds: [756, 574, 34, 34], anchor: 12, class: "flat", image: "list", font_size: 0, bold: false, on_click: "page_queue" },
        Control { kind: Kind::Button, id: "mute", text: "", bounds: [796, 574, 34, 34], anchor: 12, class: "flat", image: "sound", font_size: 0, bold: false, on_click: "mute" },
        Control { kind: Kind::Button, id: "muted", text: "", bounds: [796, 574, 34, 34], anchor: 12, class: "flat", image: "mute", font_size: 0, bold: false, on_click: "mute" },
        Control { kind: Kind::Slider, id: "volume", text: "", bounds: [834, 576, 134, 30], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("add_folder.Text", "Add a folder"),
    ("clear_queue.Text", "Clear queue"),
    ("find.Text", "Search music"),
    ("folders.Text", "No folder yet: add the folders your music is in"),
    ("form.Title", "Phai Music"),
    ("heading.Text", "Songs"),
    ("lbl_art.Text", "Show album covers"),
    ("lbl_level.Text", "Same loudness for every song (ReplayGain)"),
    ("lbl_out.Text", "Sound goes to"),
    ("lbl_resume.Text", "Carry on where it stopped when opened"),
    ("leveling.Text", "Off\nBy song\nBy album"),
    ("list.Text", "No song matches the search"),
    ("menu.file.about", "About Phai Music"),
    ("menu.file.add_folder_menu", "Add a music folder..."),
    ("menu.file.import_playlist", "Import a playlist (.m3u)..."),
    ("menu.file.new_playlist_menu", "New playlist"),
    ("menu.file.open_files", "Open music files..."),
    ("menu.file.quit", "Close window"),
    ("menu.file.rescan", "Look for new music"),
    ("menu.file.save_queue_menu", "Save the queue as a playlist..."),
    ("menu.file.settings_menu", "Settings"),
    ("menu.group.g_next", "Play next"),
    ("menu.group.g_play", "Play"),
    ("menu.group.g_playlist", "Add to playlist"),
    ("menu.group.g_queue", "Add to queue"),
    ("menu.group.g_shuffle", "Shuffle"),
    ("menu.list.p_delete", "Delete playlist"),
    ("menu.list.p_play", "Play"),
    ("menu.list.p_queue", "Add to queue"),
    ("menu.list.p_rename", "Rename"),
    ("menu.play.mute_menu", "Mute"),
    ("menu.play.next_menu", "Next song"),
    ("menu.play.play_pause", "Play / Pause"),
    ("menu.play.prev_menu", "Previous song"),
    ("menu.play.repeat_all", "Repeat all"),
    ("menu.play.repeat_off", "Repeat off"),
    ("menu.play.repeat_one", "Repeat one"),
    ("menu.play.seek_ahead", "Ahead 10 seconds"),
    ("menu.play.seek_back", "Back 10 seconds"),
    ("menu.play.shuffle_menu", "Shuffle"),
    ("menu.play.stop", "Stop"),
    ("menu.play.volume_down", "Volume down"),
    ("menu.play.volume_up", "Volume up"),
    ("menu.queued.q_clear", "Clear queue"),
    ("menu.queued.q_down", "Move down"),
    ("menu.queued.q_play", "Play"),
    ("menu.queued.q_props", "Properties"),
    ("menu.queued.q_remove", "Remove from queue"),
    ("menu.queued.q_up", "Move up"),
    ("menu.song.s_album", "Go to album"),
    ("menu.song.s_artist", "Go to artist"),
    ("menu.song.s_next", "Play next"),
    ("menu.song.s_play", "Play"),
    ("menu.song.s_playlist", "Add to playlist"),
    ("menu.song.s_props", "Properties"),
    ("menu.song.s_queue", "Add to queue"),
    ("menu.song.s_remove", "Remove from playlist"),
    ("menu.view.album_grid", "Albums as covers"),
    ("menu.view.album_list", "Albums as a list"),
    ("menu.view.find_menu", "Search"),
    ("menu.view.go_playing", "Go to the song playing"),
    ("menu.view.v_albums", "Albums"),
    ("menu.view.v_artists", "Artists"),
    ("menu.view.v_folders", "Folders"),
    ("menu.view.v_playlists", "Playlists"),
    ("menu.view.v_queue", "Play queue"),
    ("menu.view.v_songs", "Songs"),
    ("menubar.Text", "file | File\nplay | Play\nview | View\n"),
    ("nav_albums.Text", "Albums"),
    ("nav_artists.Text", "Artists"),
    ("nav_folders.Text", "Folders"),
    ("nav_playlists.Text", "Playlists"),
    ("nav_queue.Text", "Play queue"),
    ("nav_settings.Text", "Settings"),
    ("nav_songs.Text", "Songs"),
    ("new_playlist.Text", "New playlist"),
    ("np_title.Text", "Nothing playing yet"),
    ("output.Text", "Automatic\nPipeWire\nSound card"),
    ("play_all.Text", "Play all"),
    ("queue_all.Text", "Add to queue"),
    ("rescan_now.Text", "Look for new music"),
    ("save_queue.Text", "Save as playlist"),
    ("set_folders.Text", "Music folders"),
    ("set_play.Text", "Playing"),
    ("shuffle_all.Text", "Shuffle"),
    ("sort.Text", "Artist\nTitle\nAlbum\nLength\nYear\nGenre\nDate added"),
    ("welcome_add.Text", "Add a folder"),
    ("welcome_formats.Text", "Plays MP3, AAC, M4A, FLAC, Ogg Vorbis, Opus and WAV"),
    ("welcome_open.Text", "Open music files"),
    ("welcome_text.Text", "Put your music files in your เพลง or Music folder,"),
    ("welcome_text2.Text", "or add another folder, a USB drive say, and Phai Music finds the songs itself"),
    ("welcome_title.Text", "No music yet"),
];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    match lang {
        "en" => Some(WORDS_EN),
        _ => None,
    }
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
        "view" => Some(menu_view_in(table)),
        "song" => Some(menu_song_in(table)),
        "queued" => Some(menu_queued_in(table)),
        "group" => Some(menu_group_in(table)),
        "list" => Some(menu_list_in(table)),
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
        MenuItem::new("open_files", word(table, "menu.file.open_files", "เปิดไฟล์เพลง...")).icon("folder").keys("Ctrl+O"),
        MenuItem::new("add_folder_menu", word(table, "menu.file.add_folder_menu", "เพิ่มโฟลเดอร์เพลง...")).icon("add").keys(""),
        MenuItem::new("rescan", word(table, "menu.file.rescan", "ค้นหาเพลงใหม่")).icon("restart").keys("F5"),
        MenuItem::line(),
        MenuItem::new("new_playlist_menu", word(table, "menu.file.new_playlist_menu", "เพลย์ลิสต์ใหม่")).icon("playlist").keys("Ctrl+N"),
        MenuItem::new("import_playlist", word(table, "menu.file.import_playlist", "นำเข้าเพลย์ลิสต์ (.m3u)...")).icon("install").keys(""),
        MenuItem::new("save_queue_menu", word(table, "menu.file.save_queue_menu", "บันทึกคิวเป็นเพลย์ลิสต์...")).icon("share").keys(""),
        MenuItem::line(),
        MenuItem::new("settings_menu", word(table, "menu.file.settings_menu", "ตั้งค่า")).icon("settings").keys(""),
        MenuItem::new("about", word(table, "menu.file.about", "เกี่ยวกับเพลงไผ่")).icon("help").keys(""),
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
        MenuItem::new("play_pause", word(table, "menu.play.play_pause", "เล่น / หยุดชั่วคราว")).icon("play").keys("Ctrl+P"),
        MenuItem::new("stop", word(table, "menu.play.stop", "หยุด")).icon("").keys("Ctrl+S"),
        MenuItem::new("prev_menu", word(table, "menu.play.prev_menu", "เพลงก่อนหน้า")).icon("prev").keys("Ctrl+B"),
        MenuItem::new("next_menu", word(table, "menu.play.next_menu", "เพลงถัดไป")).icon("next").keys("Ctrl+F"),
        MenuItem::line(),
        MenuItem::new("seek_back", word(table, "menu.play.seek_back", "ย้อนหลัง 10 วินาที")).icon("").keys("Ctrl+Shift+B"),
        MenuItem::new("seek_ahead", word(table, "menu.play.seek_ahead", "ข้ามไป 10 วินาที")).icon("").keys("Ctrl+Shift+F"),
        MenuItem::line(),
        MenuItem::new("shuffle_menu", word(table, "menu.play.shuffle_menu", "สุ่มลำดับ")).icon("shuffle").keys("Ctrl+H"),
        MenuItem::new("repeat_off", word(table, "menu.play.repeat_off", "ไม่เล่นซ้ำ")).icon("").keys(""),
        MenuItem::new("repeat_all", word(table, "menu.play.repeat_all", "เล่นซ้ำทั้งหมด")).icon("repeat").keys("Ctrl+T"),
        MenuItem::new("repeat_one", word(table, "menu.play.repeat_one", "เล่นซ้ำเพลงเดียว")).icon("repeat-one").keys(""),
        MenuItem::line(),
        MenuItem::new("mute_menu", word(table, "menu.play.mute_menu", "ปิดเสียง")).icon("mute").keys("F7"),
        MenuItem::new("volume_down", word(table, "menu.play.volume_down", "ลดเสียง")).icon("sound-1").keys("F8"),
        MenuItem::new("volume_up", word(table, "menu.play.volume_up", "เพิ่มเสียง")).icon("sound-3").keys("F9"),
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
        MenuItem::new("v_songs", word(table, "menu.view.v_songs", "เพลงทั้งหมด")).icon("music").keys("Ctrl+1"),
        MenuItem::new("v_albums", word(table, "menu.view.v_albums", "อัลบั้ม")).icon("album").keys("Ctrl+2"),
        MenuItem::new("v_artists", word(table, "menu.view.v_artists", "ศิลปิน")).icon("user").keys("Ctrl+3"),
        MenuItem::new("v_folders", word(table, "menu.view.v_folders", "โฟลเดอร์")).icon("folder").keys("Ctrl+4"),
        MenuItem::new("v_queue", word(table, "menu.view.v_queue", "คิวที่จะเล่น")).icon("list").keys("Ctrl+5"),
        MenuItem::new("v_playlists", word(table, "menu.view.v_playlists", "เพลย์ลิสต์")).icon("playlist").keys("Ctrl+6"),
        MenuItem::line(),
        MenuItem::new("find_menu", word(table, "menu.view.find_menu", "ค้นหา")).icon("search").keys("Ctrl+E"),
        MenuItem::new("go_playing", word(table, "menu.view.go_playing", "ไปที่เพลงที่กำลังเล่น")).icon("").keys("Ctrl+J"),
        MenuItem::line(),
        MenuItem::new("album_grid", word(table, "menu.view.album_grid", "อัลบั้มเป็นภาพปก")).icon("").keys(""),
        MenuItem::new("album_list", word(table, "menu.view.album_list", "อัลบั้มเป็นรายการ")).icon("").keys(""),
    ]
}

/// The menu "song" as designed.
pub fn menu_song() -> Vec<phai_surface::MenuItem> {
    menu_song_in(None)
}

/// The menu "song", in English when `english`.
pub fn menu_song_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_song_in(if english { words("en") } else { None })
}

/// The menu "song" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_song_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("s_play", word(table, "menu.song.s_play", "เล่น")).icon("play").keys("Enter"),
        MenuItem::new("s_next", word(table, "menu.song.s_next", "เล่นถัดไป")).icon("next").keys(""),
        MenuItem::new("s_queue", word(table, "menu.song.s_queue", "เพิ่มในคิว")).icon("list").keys(""),
        MenuItem::new("s_playlist", word(table, "menu.song.s_playlist", "เพิ่มในเพลย์ลิสต์")).icon("playlist").keys(""),
        MenuItem::line(),
        MenuItem::new("s_album", word(table, "menu.song.s_album", "ไปที่อัลบั้ม")).icon("album").keys(""),
        MenuItem::new("s_artist", word(table, "menu.song.s_artist", "ไปที่ศิลปิน")).icon("user").keys(""),
        MenuItem::new("s_remove", word(table, "menu.song.s_remove", "เอาออกจากเพลย์ลิสต์")).icon("delete").keys("Delete"),
        MenuItem::line(),
        MenuItem::new("s_props", word(table, "menu.song.s_props", "คุณสมบัติ")).icon("edit").keys(""),
    ]
}

/// The menu "queued" as designed.
pub fn menu_queued() -> Vec<phai_surface::MenuItem> {
    menu_queued_in(None)
}

/// The menu "queued", in English when `english`.
pub fn menu_queued_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_queued_in(if english { words("en") } else { None })
}

/// The menu "queued" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_queued_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("q_play", word(table, "menu.queued.q_play", "เล่น")).icon("play").keys("Enter"),
        MenuItem::new("q_up", word(table, "menu.queued.q_up", "เลื่อนขึ้น")).icon("up").keys(""),
        MenuItem::new("q_down", word(table, "menu.queued.q_down", "เลื่อนลง")).icon("").keys(""),
        MenuItem::new("q_remove", word(table, "menu.queued.q_remove", "เอาออกจากคิว")).icon("delete").keys("Delete"),
        MenuItem::line(),
        MenuItem::new("q_clear", word(table, "menu.queued.q_clear", "ล้างคิว")).icon("").keys(""),
        MenuItem::new("q_props", word(table, "menu.queued.q_props", "คุณสมบัติ")).icon("edit").keys(""),
    ]
}

/// The menu "group" as designed.
pub fn menu_group() -> Vec<phai_surface::MenuItem> {
    menu_group_in(None)
}

/// The menu "group", in English when `english`.
pub fn menu_group_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_group_in(if english { words("en") } else { None })
}

/// The menu "group" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_group_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("g_play", word(table, "menu.group.g_play", "เล่น")).icon("play").keys("Enter"),
        MenuItem::new("g_shuffle", word(table, "menu.group.g_shuffle", "สุ่มเล่น")).icon("shuffle").keys(""),
        MenuItem::new("g_next", word(table, "menu.group.g_next", "เล่นถัดไป")).icon("next").keys(""),
        MenuItem::new("g_queue", word(table, "menu.group.g_queue", "เพิ่มในคิว")).icon("list").keys(""),
        MenuItem::new("g_playlist", word(table, "menu.group.g_playlist", "เพิ่มในเพลย์ลิสต์")).icon("playlist").keys(""),
    ]
}

/// The menu "list" as designed.
pub fn menu_list() -> Vec<phai_surface::MenuItem> {
    menu_list_in(None)
}

/// The menu "list", in English when `english`.
pub fn menu_list_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_list_in(if english { words("en") } else { None })
}

/// The menu "list" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_list_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("p_play", word(table, "menu.list.p_play", "เล่น")).icon("play").keys("Enter"),
        MenuItem::new("p_queue", word(table, "menu.list.p_queue", "เพิ่มในคิว")).icon("list").keys(""),
        MenuItem::line(),
        MenuItem::new("p_rename", word(table, "menu.list.p_rename", "เปลี่ยนชื่อ")).icon("rename").keys("F2"),
        MenuItem::new("p_delete", word(table, "menu.list.p_delete", "ลบเพลย์ลิสต์")).icon("delete").keys("Delete"),
    ]
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait MusicEvents {
    fn page_songs(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_albums(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_artists(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_folders(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_queue(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_playlists(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_settings(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn go_back(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn play_all(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn shuffle_all(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn queue_all(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn new_playlist(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save_queue(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn clear_queue(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sort_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add_folder(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_files(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn rescan_now(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn resume_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn show_art_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn leveling_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn output_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn shuffle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn prev(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn play(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn next(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn repeat(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn mute(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: MusicEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "page_songs" => events.page_songs(c),
        "page_albums" => events.page_albums(c),
        "page_artists" => events.page_artists(c),
        "page_folders" => events.page_folders(c),
        "page_queue" => events.page_queue(c),
        "page_playlists" => events.page_playlists(c),
        "page_settings" => events.page_settings(c),
        "go_back" => events.go_back(c),
        "play_all" => events.play_all(c),
        "shuffle_all" => events.shuffle_all(c),
        "queue_all" => events.queue_all(c),
        "new_playlist" => events.new_playlist(c),
        "save_queue" => events.save_queue(c),
        "clear_queue" => events.clear_queue(c),
        "sort_changed" => events.sort_changed(c),
        "add_folder" => events.add_folder(c),
        "open_files" => events.open_files(c),
        "rescan_now" => events.rescan_now(c),
        "resume_changed" => events.resume_changed(c),
        "show_art_changed" => events.show_art_changed(c),
        "leveling_changed" => events.leveling_changed(c),
        "output_changed" => events.output_changed(c),
        "shuffle" => events.shuffle(c),
        "prev" => events.prev(c),
        "play" => events.play(c),
        "next" => events.next(c),
        "repeat" => events.repeat(c),
        "mute" => events.mute(c),
        _ => {}
    }
}
