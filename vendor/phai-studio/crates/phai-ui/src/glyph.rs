//! Glyphs in Segoe Fluent Icons / Segoe MDL2 Assets - the icons the rest of Windows draws - by the
//! codes and the names a form writes (`glyph = "SAVE"`). Only numbers, so on every system: on Windows they
//! draw from its icon font (`crate::icon`), on Linux each is matched to Phai's own icon
//! (`crate::os::menu::icon_of`).

pub const NEW: u16 = 0xE710; // Add
pub const OPEN: u16 = 0xE8E5; // OpenFile
pub const SAVE: u16 = 0xE74E;
pub const UNDO: u16 = 0xE7A7;
pub const REDO: u16 = 0xE7A6;
pub const CUT: u16 = 0xE8C6;
pub const COPY: u16 = 0xE8C8;
pub const PASTE: u16 = 0xE77F;
pub const DELETE: u16 = 0xE74D;
pub const PLAY: u16 = 0xE768;
pub const BUILD: u16 = 0xE90F; // Repair
pub const SETTINGS: u16 = 0xE713;
pub const REFRESH: u16 = 0xE72C;
pub const SEARCH: u16 = 0xE721;
pub const FOLDER: u16 = 0xE8B7;
pub const DOCUMENT: u16 = 0xE8A5;
pub const MONITOR: u16 = 0xE7F4;
pub const CHAT: u16 = 0xE8F2;
pub const APPS: u16 = 0xE71D;
pub const UP: u16 = 0xE74A;
pub const DOWN: u16 = 0xE74B;
pub const DOWNLOAD: u16 = 0xE896;
pub const UPLOAD: u16 = 0xE898;
pub const RENAME: u16 = 0xE8AC;
pub const BRIGHTNESS: u16 = 0xE706;
pub const LANGUAGE: u16 = 0xF2B7; // LocaleLanguage
pub const CODE: u16 = 0xE943;
pub const LIBRARY: u16 = 0xE8F1;
pub const POINTER: u16 = 0xE7C9; // TouchPointer
pub const FONT: u16 = 0xE8D2; // a label: words
pub const CHECKBOX: u16 = 0xE73A; // CheckboxComposite
pub const RADIO: u16 = 0xECCB; // RadioBtnOn
pub const DROPDOWN: u16 = 0xE70D; // ChevronDown
pub const LIST: u16 = 0xE8FD; // BulletedList
pub const GROUP: u16 = 0xE8A9; // ViewAll
pub const TABS: u16 = 0xE7C4; // TaskView
pub const STATUS: u16 = 0xE8A1; // PreviewLink
pub const BUTTON: u16 = 0xE815; // a button
pub const FORM: u16 = 0xE737; // a window
pub const ALIGN_LEFT: u16 = 0xE8E4;
pub const ALIGN_CENTER: u16 = 0xE8E3;
pub const ALIGN_RIGHT: u16 = 0xE8E2;
pub const CALENDAR: u16 = 0xE787;
pub const NUMBER: u16 = 0xE8EF; // Calculator
pub const SLIDER: u16 = 0xE9E9; // Equalizer
pub const PROGRESS: u16 = 0xE9D9; // Diagnostic
pub const TEXTAREA: u16 = 0xE70B; // QuickNote
pub const TREE: u16 = 0xE8B7; // Folder
pub const PICTURE: u16 = 0xE8B9;
pub const GLOBE: u16 = 0xE774; // Globe: the browser control
pub const CHART: u16 = 0xE9D2; // AreaChart: the chart control
pub const TIMER: u16 = 0xE916; // Stopwatch
pub const MENU_BAR: u16 = 0xE700; // GlobalNavigationButton
pub const TOOLBAR: u16 = 0xEC7A; // DeveloperTools
pub const MENU_CONTEXT: u16 = 0xE712; // More
pub const COLOR: u16 = 0xE790;
pub const BACK: u16 = 0xE72B;
pub const FORWARD: u16 = 0xE72A;
pub const SAVE_ALL: u16 = 0xE78C; // SaveLocal
pub const NEW_FOLDER: u16 = 0xE8F4;
pub const STOP: u16 = 0xE71A;

// The designer's Layout bar, as Visual Studio draws it: boxes and a line, drawn by
// `super::shape_rects` rather than taken from the icon font, which has no such pictures.
pub const LAY_GRID: u16 = 0x0180;
pub const LAY_LEFTS: u16 = 0x0181;
pub const LAY_CENTERS: u16 = 0x0182;
pub const LAY_RIGHTS: u16 = 0x0183;
pub const LAY_TOPS: u16 = 0x0184;
pub const LAY_MIDDLES: u16 = 0x0185;
pub const LAY_BOTTOMS: u16 = 0x0186;
pub const LAY_SAME_WIDTH: u16 = 0x0187;
pub const LAY_SIZE_GRID: u16 = 0x0188;
pub const LAY_SAME_HEIGHT: u16 = 0x0189;
pub const LAY_SAME_SIZE: u16 = 0x018A;
pub const LAY_SPACE_ACROSS: u16 = 0x018B;
pub const LAY_MORE_ACROSS: u16 = 0x018C;
pub const LAY_LESS_ACROSS: u16 = 0x018D;
pub const LAY_NONE_ACROSS: u16 = 0x018E;
pub const LAY_SPACE_DOWN: u16 = 0x018F;
pub const LAY_MORE_DOWN: u16 = 0x0190;
pub const LAY_LESS_DOWN: u16 = 0x0191;
pub const LAY_NONE_DOWN: u16 = 0x0192;
pub const LAY_CENTER_ACROSS: u16 = 0x0193;
pub const LAY_CENTER_DOWN: u16 = 0x0194;
pub const LAY_FRONT: u16 = 0x0195;
pub const LAY_BACK: u16 = 0x0196;
pub const LAY_TAB_ORDER: u16 = 0x0197;
// The debugger's steps, drawn as Visual Studio draws them: an arrow and the statement's dot.
pub const STEP_INTO: u16 = 0x01A0;
pub const STEP_OVER: u16 = 0x01A1;
pub const STEP_OUT: u16 = 0x01A2;
pub const LINK: u16 = 0xE71B; // Link
pub const LISTBOX: u16 = 0xE8FD; // BulletedList
pub const CHECKLIST: u16 = 0xE9D5; // CheckList
pub const PANEL: u16 = 0xE7C3; // Page
pub const MASKED: u16 = 0xE8C1; // Characters
pub const MONTH: u16 = 0xE8BF; // CalendarDay
pub const OPEN_FILE: u16 = 0xE8E5; // OpenFile
pub const SAVE_FILE: u16 = 0xE792; // SaveAs
pub const FOLDER_PICK: u16 = 0xE8B7; // Folder
pub const PALETTE: u16 = 0xE790; // Color
pub const FONT_PICK: u16 = 0xE8D2; // Font
pub const ERROR_MARK: u16 = 0xE783; // Error
pub const TRAY: u16 = 0xE7E7; // Taskbar
pub const SPLIT: u16 = 0xE89F; // DockLeft
pub const PRINT: u16 = 0xE749; // Print
pub const BINDING: u16 = 0xE8F1; // Library
pub const USER_CONTROL: u16 = 0xE7EF; // Contact
pub const PAUSE: u16 = 0xE769;
/// A database: a cylinder.
pub const DATABASE: u16 = 0xEE94;
/// A table: a grid.
pub const TABLE: u16 = 0xE80A;
/// A key: a primary key, a password.
pub const KEY: u16 = 0xE192;
/// A field: a tag.
pub const FIELD: u16 = 0xE1CB;
/// An index: lines in order.
pub const INDEX: u16 = 0xE8CB;
/// A trigger: a lightning bolt.
pub const TRIGGER: u16 = 0xE945;

/// Every glyph by the name a form writes (`glyph = "SAVE"`).
pub const NAMES: &[(&str, u16)] = &[
    ("NEW", NEW), ("OPEN", OPEN), ("SAVE", SAVE), ("UNDO", UNDO), ("REDO", REDO), ("CUT", CUT),
    ("COPY", COPY), ("PASTE", PASTE), ("DELETE", DELETE), ("PLAY", PLAY), ("BUILD", BUILD),
    ("SETTINGS", SETTINGS), ("REFRESH", REFRESH), ("SEARCH", SEARCH), ("FOLDER", FOLDER),
    ("DOCUMENT", DOCUMENT), ("MONITOR", MONITOR), ("CHAT", CHAT), ("APPS", APPS), ("UP", UP), ("DOWN", DOWN),
    ("DOWNLOAD", DOWNLOAD), ("UPLOAD", UPLOAD), ("RENAME", RENAME), ("BRIGHTNESS", BRIGHTNESS),
    ("LANGUAGE", LANGUAGE), ("CODE", CODE), ("LIBRARY", LIBRARY), ("POINTER", POINTER),
    ("FONT", FONT), ("CHECKBOX", CHECKBOX), ("RADIO", RADIO), ("DROPDOWN", DROPDOWN),
    ("LIST", LIST), ("GROUP", GROUP), ("TABS", TABS), ("STATUS", STATUS), ("BUTTON", BUTTON),
    ("FORM", FORM), ("ALIGN_LEFT", ALIGN_LEFT), ("ALIGN_CENTER", ALIGN_CENTER), ("ALIGN_RIGHT", ALIGN_RIGHT),
    ("CALENDAR", CALENDAR), ("NUMBER", NUMBER), ("SLIDER", SLIDER), ("PROGRESS", PROGRESS), ("TEXTAREA", TEXTAREA), ("COLOR", COLOR),
    ("BACK", BACK), ("FORWARD", FORWARD), ("SAVE_ALL", SAVE_ALL), ("NEW_FOLDER", NEW_FOLDER), ("STOP", STOP),
    ("LAY_GRID", LAY_GRID), ("LAY_LEFTS", LAY_LEFTS), ("LAY_CENTERS", LAY_CENTERS), ("LAY_RIGHTS", LAY_RIGHTS),
    ("LAY_TOPS", LAY_TOPS), ("LAY_MIDDLES", LAY_MIDDLES), ("LAY_BOTTOMS", LAY_BOTTOMS), ("LAY_SAME_WIDTH", LAY_SAME_WIDTH),
    ("LAY_SIZE_GRID", LAY_SIZE_GRID), ("LAY_SAME_HEIGHT", LAY_SAME_HEIGHT), ("LAY_SAME_SIZE", LAY_SAME_SIZE),
    ("LAY_SPACE_ACROSS", LAY_SPACE_ACROSS), ("LAY_MORE_ACROSS", LAY_MORE_ACROSS), ("LAY_LESS_ACROSS", LAY_LESS_ACROSS),
    ("LAY_NONE_ACROSS", LAY_NONE_ACROSS), ("LAY_SPACE_DOWN", LAY_SPACE_DOWN), ("LAY_MORE_DOWN", LAY_MORE_DOWN),
    ("LAY_LESS_DOWN", LAY_LESS_DOWN), ("LAY_NONE_DOWN", LAY_NONE_DOWN), ("LAY_CENTER_ACROSS", LAY_CENTER_ACROSS),
    ("LAY_CENTER_DOWN", LAY_CENTER_DOWN), ("LAY_FRONT", LAY_FRONT), ("LAY_BACK", LAY_BACK), ("LAY_TAB_ORDER", LAY_TAB_ORDER),
    ("STEP_INTO", STEP_INTO), ("STEP_OVER", STEP_OVER), ("STEP_OUT", STEP_OUT), ("PAUSE", PAUSE), ("DATABASE", DATABASE), ("TABLE", TABLE), ("KEY", KEY), ("FIELD", FIELD), ("INDEX", INDEX), ("TRIGGER", TRIGGER),
    ("TREE", TREE), ("PICTURE", PICTURE), ("GLOBE", GLOBE), ("CHART", CHART), ("TIMER", TIMER), ("MENU_BAR", MENU_BAR), ("TOOLBAR", TOOLBAR), ("MENU_CONTEXT", MENU_CONTEXT), ("LINK", LINK), ("LISTBOX", LISTBOX), ("CHECKLIST", CHECKLIST), ("PANEL", PANEL), ("MASKED", MASKED), ("MONTH", MONTH), ("OPEN_FILE", OPEN_FILE), ("SAVE_FILE", SAVE_FILE), ("FOLDER_PICK", FOLDER_PICK), ("PALETTE", PALETTE), ("FONT_PICK", FONT_PICK), ("ERROR_MARK", ERROR_MARK), ("TRAY", TRAY), ("SPLIT", SPLIT), ("PRINT", PRINT), ("BINDING", BINDING), ("USER_CONTROL", USER_CONTROL),
];

pub fn by_name(name: &str) -> Option<u16> {
    NAMES.iter().find(|(n, _)| *n == name).map(|(_, g)| *g)
}
