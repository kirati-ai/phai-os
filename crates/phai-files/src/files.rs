//! Files: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in files_ui.rs, which Phai Studio writes from files.phf.
//!
//! ไฟล์ as Windows' File Explorer is to its people (the owner, 2026-12-07): tabs, ← → ↑ and the
//! path in parts, the search, ใหม่ / ตัด คัดลอก วาง เปลี่ยนชื่อ แชร์ ลบ / เรียง / มุมมอง / ···, the
//! places and drives on the left, the files in eight views, the details pane, the status; the
//! right button's menus, the keys Explorer has (Enter, Backspace, F2, F3, F4, F5, Delete and Shift+Delete,
//! Ctrl+C X V A Z, Ctrl+T W L F N, Ctrl+Shift+N, Ctrl+Shift+1 to 8, Alt+Enter, Alt+← → ↑, Alt+D), a band to choose many, a name
//! typed to jump. Long work goes on its own thread and the status says what it is doing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::files_ui::{clicked, menu_named, FilesEvents, FORM};
use crate::fsys::{self, on_path, pick_opener, Clash, Entry, Job, Opener, Progress, SortBy};
use crate::settings::Settings;
use phai_ui::drawn::{Order, OwnerAnswer, OwnerAsked, Program};
use phai_surface::{Column, Control, Dialog, Edit, Form, List, ListHit, Live, Menu, MenuItem, Picture, Rect, Row, View};

/// เครื่องนี้'s words (This PC).
pub const MACHINE: &str = "เครื่องนี้";

/// Where a tab is.
#[derive(Debug, Clone, PartialEq)]
pub enum Loc {
    /// เครื่องนี้ (the owner, 2026-12-14: "เปิดมาเจอ \"เครื่องนี้\" แบบ This PC"): the home's folders by kind and the
    /// drives, C: first; where ไฟล์ไผ่ opens when no folder is asked for.
    Machine,
    Dir(PathBuf),
    /// The person's trash.
    Trash,
    /// Names holding the words, under the folder.
    Search(PathBuf, String),
    /// คนในเครื่อง: the other people of the machine who opened folders to the people.
    People,
    /// One of them (their home): the folders they opened that this person may open.
    Person(PathBuf),
}

/// คนในเครื่อง's words.
pub const PEOPLE: &str = "คนในเครื่อง";

/// A tab: where it is, where it was and where it went back from.
#[derive(Debug, Clone)]
struct Tab {
    at: Loc,
    back: Vec<Loc>,
    forward: Vec<Loc>,
}

/// What a row of the side pane opens.
#[derive(Debug, Clone, PartialEq)]
enum Side {
    Go(Loc),
    Heading,
}

/// What may be undone (เลิกทำ, Ctrl+Z), the latest last.
#[derive(Debug, Clone, PartialEq)]
enum Undo {
    /// A rename: (now, before).
    Rename(PathBuf, PathBuf),
    /// Made here (a new folder, a copy): to the trash.
    Made(Vec<PathBuf>),
    /// Moved: (from, to).
    Moved(Vec<(PathBuf, PathBuf)>),
    /// Into the trash: (from, where in the trash, its .trashinfo).
    Trashed(Vec<(PathBuf, PathBuf, PathBuf)>),
}

/// What the dialog open now is asking.
#[derive(Debug, Clone, PartialEq)]
enum Ask {
    Rename(PathBuf),
    /// Gone for good: these.
    Delete(Vec<PathBuf>),
    /// A paste whose names are there already: which job, waiting for แทนที่ / ข้าม / เก็บทั้งสอง.
    Clash(Job),
    EmptyTrash,
    /// To the trash, asked first (ตัวเลือก: ถามก่อนย้ายไปถังขยะ).
    Trash(Vec<PathBuf>),
    /// No permission here: open the folder as the machine's keeper (after the owner's password).
    Admin(PathBuf),
    /// Only to be read (properties, a message).
    Nothing,
}

/// Work going on.
struct Running {
    rx: Receiver<Progress>,
    stop: Arc<AtomicBool>,
    last: Progress,
    cut: bool,
}

/// A small copy of a picture, made on the thumbnail thread: path, its time, its size, the copy.
type Thumb = (PathBuf, i64, (usize, usize), Picture);

/// What the owner was asked for (phai-display's password window), so its answer is said in words.
#[derive(Debug, Clone, PartialEq)]
enum OwnerJob {
    /// ไฟล์ or สมุดจด opened as the machine's keeper.
    Keeper,
    /// A folder shared (or no longer), by its name.
    Share { on: bool, name: String },
}

pub struct Files {
    live: Live,
    home: PathBuf,
    tabs: Vec<Tab>,
    shown: usize,
    /// เครื่องนี้'s entries: the words and icon each is shown by.
    named: HashMap<PathBuf, (String, &'static str)>,
    /// The things where the tab is, as read (hidden ones too), sorted.
    entries: Vec<Entry>,
    /// The trash's own: where each came from and its .trashinfo, by its path there.
    trashed: HashMap<PathBuf, (PathBuf, PathBuf)>,
    side: Vec<Side>,
    view: View,
    sort: (SortBy, bool),
    show_hidden: bool,
    pane: bool,
    /// Copied or cut (true) files, waiting to be pasted.
    clip: Option<(bool, Vec<PathBuf>)>,
    job: Option<Running>,
    asking: Option<Ask>,
    order: Option<Order>,
    /// The folder's own time when read, and when it was last looked at (it is read again when it
    /// changes: another program wrote there).
    watch: (Option<SystemTime>, Instant),
    /// What is typed in the search box, and since when (searched after a short pause).
    typed: Option<Instant>,
    searching: Option<(Receiver<Vec<Entry>>, Arc<AtomicBool>)>,
    /// Pictures' small copies: asked of the thread, kept by path (cleared past a thousand).
    thumbs: HashMap<PathBuf, (i64, (usize, usize), Picture)>,
    asked: std::collections::HashSet<PathBuf>,
    thumb_tx: Option<Sender<(PathBuf, usize)>>,
    thumb_rx: Option<Receiver<Thumb>>,
    /// Each kind's colour icon at a size, made once.
    icons: HashMap<(&'static str, usize, phai_surface::Tone), Picture>,
    /// The window's place as last drawn (which rows are in view).
    area: Rect,
    /// What the status says of work, for a moment after it ends.
    said: Option<(String, Instant)>,
    /// A request to the owner (phai-display's password window), its answers read in each tick,
    /// and what it was for.
    owner: Option<OwnerAsked>,
    owner_job: Option<OwnerJob>,
    /// What may be undone, the latest last (at most 50).
    undo: Vec<Undo>,
    /// The work running is an undo (not itself to be undone).
    undoing: bool,
    /// When the Server's shares file was last seen (it is watched).
    shares_time: Option<SystemTime>,
    /// Whose this window is (for the office's shares).
    login: String,
    /// ตัวเลือก (settings.rs) and when their file was read.
    settings: Settings,
    settings_time: Option<SystemTime>,
    /// The person's folders' own icons (เอกสาร, ดาวน์โหลด...), by path: the same mark in the
    /// middle as on the side.
    place_icons: HashMap<PathBuf, &'static str>,
    /// The scale the pictures were made at (the screen's, from phai-app): another, made again.
    made_at: f32,
    /// The other people of the machine and what they opened, as last read (คนในเครื่อง).
    people: Vec<fsys::Person>,
}

/// The list the files are in now: the narrower one beside the details pane, or the whole width.
fn list_id(pane: bool) -> &'static str {
    if pane {
        "files"
    } else {
        "files_wide"
    }
}

/// The views of the View menu, by its rows' ids.
pub const VIEWS: [(&str, View); 8] = [
    ("v_xl", View::Icons(192)),
    ("v_l", View::Icons(96)),
    ("v_m", View::Icons(48)),
    ("v_s", View::Small),
    ("v_list", View::Columns),
    ("v_details", View::Details),
    ("v_tiles", View::Tiles),
    ("v_content", View::Rows),
];

/// A menu item's id without the prefix that keeps it apart in the form (i_ the item's menu, b_ the
/// background's, t_ the trash's).
/// The details view's columns after ชื่อ, as Explorer's (the owner, 2026-12-15): the key ตัวเลือก keeps,
/// the header's words, its width, what a click on it sorts by, and whether its words stand right. The
/// right button on the header chooses which are shown (`menu` columns), in this order.
pub const COLUMNS: [(&str, &str, i32, SortBy, bool); 6] = [
    ("date", "วันที่แก้ไข", 132, SortBy::Date, false),
    ("kind", "ชนิด", 96, SortBy::Kind, false),
    ("size", "ขนาด", 76, SortBy::Size, true),
    ("made", "วันที่สร้าง", 132, SortBy::Made, false),
    ("owner", "เจ้าของ", 120, SortBy::Owner, false),
    ("rights", "สิทธิ์", 92, SortBy::Rights, false),
];

/// A sort's key in ตัวเลือก's file, and back.
fn sort_key(by: SortBy) -> &'static str {
    match by {
        SortBy::Name => "name",
        SortBy::Date => "date",
        SortBy::Kind => "kind",
        SortBy::Size => "size",
        SortBy::Made => "made",
        SortBy::Owner => "owner",
        SortBy::Rights => "rights",
    }
}

fn plain(id: &str) -> &str {
    id.strip_prefix("i_").or_else(|| id.strip_prefix("b_")).or_else(|| id.strip_prefix("t_")).unwrap_or(id)
}

impl Files {
    /// ไฟล์ at `start` (a folder), for the person whose home is `home`.
    pub fn open(home: PathBuf, start: Loc) -> Files {
        let mut live = Live::default();
        live.css = crate::files_ui::sheet();
        let mut f = Files {
            live,
            home,
            tabs: vec![Tab { at: start, back: vec![], forward: vec![] }],
            named: HashMap::new(),
            shown: 0,
            entries: vec![],
            trashed: HashMap::new(),
            side: vec![],
            view: View::Icons(96),
            sort: (SortBy::Name, false),
            show_hidden: false,
            pane: false,
            clip: None,
            job: None,
            asking: None,
            order: None,
            watch: (None, Instant::now()),
            typed: None,
            searching: None,
            thumbs: HashMap::new(),
            asked: Default::default(),
            thumb_tx: None,
            thumb_rx: None,
            icons: HashMap::new(),
            area: Rect::new(0, 0, FORM.size[0], FORM.size[1]),
            said: None,
            owner: None,
            owner_job: None,
            undo: Vec::new(),
            undoing: false,
            settings: Settings::default(),
            settings_time: None,
            shares_time: None,
            login: fsys::login_name(),
            made_at: phai_ui::drawn::scale(),
            people: Vec::new(),
            place_icons: HashMap::new(),
        };
        // ตัวเลือก: the view, the sort, hidden files; the details pane closed at first unless
        // they say (the owner, 2026-12-07: "ตอนเปิดมา ให้ปิด รายละเอียดไว้")
        f.take_settings();
        f.pane = f.settings.pane;
        f.live.focus = Some(list_id(f.pane).into());
        f.show_pane();
        f.read();
        f
    }

    /// ตัวเลือก read (again): the view, the sort, hidden files as they say.
    fn take_settings(&mut self) {
        self.settings = Settings::load(&self.home);
        self.settings_time = Settings::time(&self.home);
        let s = &self.settings;
        self.view = VIEWS.iter().find(|(id, _)| *id == s.view).map(|v| v.1).unwrap_or(View::Icons(96));
        let by = [SortBy::Date, SortBy::Kind, SortBy::Size, SortBy::Made, SortBy::Owner, SortBy::Rights].into_iter().find(|b| sort_key(*b) == s.sort).unwrap_or(SortBy::Name);
        self.sort = (by, s.desc);
        self.show_hidden = s.hidden;
    }

    /// The view, the sort and hidden files written to ตัวเลือก (every window opens so).
    fn keep_settings(&mut self) {
        self.settings.view = VIEWS.iter().find(|(_, v)| *v == self.view).map(|v| v.0.to_string()).unwrap_or_else(|| "v_l".into());
        self.settings.sort = sort_key(self.sort.0).into();
        self.settings.desc = self.sort.1;
        self.settings.hidden = self.show_hidden;
        if self.settings.save(&self.home).is_ok() {
            self.settings_time = Settings::time(&self.home);
        }
    }

    fn at(&self) -> &Loc {
        &self.tabs[self.shown].at
    }

    fn dir(&self) -> Option<&Path> {
        match self.at() {
            Loc::Dir(p) | Loc::Search(p, _) => Some(p),
            Loc::Trash | Loc::Machine | Loc::People | Loc::Person(_) => None,
        }
    }

    /// The address box takes the keyboard, its words chosen (Ctrl+L, Alt+D, F4).
    fn focus_path(&mut self) {
        self.live.focus = Some("path".into());
        if let Some(e) = self.live.edits.get_mut("path") {
            e.select_all();
        }
    }

    /// A place's words (its tab, the window's title, the details pane).
    fn loc_words(&self, loc: &Loc) -> String {
        match loc {
            Loc::Trash => "ถังขยะ".into(),
            Loc::Machine => MACHINE.into(),
            Loc::People => PEOPLE.into(),
            Loc::Person(h) => self.person_words(h),
            Loc::Search(_, w) => format!("ค้นหา {w}"),
            Loc::Dir(d) => crumbs(&self.home, d).last().map(|c| c.0.clone()).unwrap_or_else(|| fsys::SYSTEM_DISK.into()),
        }
    }

    /// Another person by their home: their full name as the machine knows it.
    fn person_words(&self, home: &Path) -> String {
        self.people.iter().find(|p| p.home == home).map(|p| p.full_name.clone()).unwrap_or_else(|| home.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    }

    /// A folder reached through คนในเครื่อง: (their home, the folder they opened that holds it).
    fn through_people(&self, d: &Path) -> Option<(PathBuf, PathBuf)> {
        self.people.iter().find_map(|p| p.folders.iter().find(|(f, _)| d.starts_with(f)).map(|(f, _)| (p.home.clone(), f.clone())))
    }

    /// The way to a folder as the path bar shows it, each step where a click on it goes.
    fn way(&self, d: &Path) -> Vec<(String, Loc)> {
        let mut out = vec![(MACHINE.to_string(), Loc::Machine)];
        if let Some((home, top)) = self.through_people(d) {
            out.push((PEOPLE.into(), Loc::People));
            out.push((self.person_words(&home), Loc::Person(home)));
            let below: Vec<PathBuf> = d.ancestors().take_while(|a| a.starts_with(&top)).map(Path::to_path_buf).collect();
            out.extend(below.into_iter().rev().map(|a| (a.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), Loc::Dir(a))));
        } else {
            out.extend(crumbs(&self.home, d).into_iter().map(|c| (c.0, Loc::Dir(c.1))));
        }
        out
    }

    fn trash(&self) -> PathBuf {
        fsys::home_trash(&self.home)
    }

    fn list(&self) -> &List {
        static EMPTY: std::sync::OnceLock<List> = std::sync::OnceLock::new();
        self.live.lists.get(list_id(self.pane)).unwrap_or_else(|| EMPTY.get_or_init(List::default))
    }

    fn list_mut(&mut self) -> &mut List {
        self.live.lists.entry(list_id(self.pane).into()).or_default()
    }

    /// The paths chosen, in order.
    pub fn chosen(&self) -> Vec<PathBuf> {
        let l = self.list();
        l.selected().into_iter().filter_map(|i| l.rows.get(i)).map(|r| PathBuf::from(&r.id)).collect()
    }

    /// Goes to `loc` in the tab shown (where it was kept for ←).
    pub fn go(&mut self, loc: Loc) {
        if *self.at() == loc {
            return self.read();
        }
        let t = &mut self.tabs[self.shown];
        let was = std::mem::replace(&mut t.at, loc);
        t.back.push(was);
        if t.back.len() > 200 {
            t.back.remove(0);
        }
        t.forward.clear();
        self.list_mut().choose_none();
        self.list_mut().top = 0;
        self.read();
    }

    /// Reads where the tab is, again (the choice kept by path).
    pub fn read(&mut self) {
        self.trashed.clear();
        if self.place_icons.is_empty() {
            self.place_icons = fsys::places(&self.home).into_iter().map(|p| (p.path, p.icon)).collect();
        }
        if let Loc::Dir(d) = self.at() {
            if d.starts_with("/home") && !d.starts_with(&self.home) && self.through_people(d).is_none() {
                self.people = fsys::people_of_machine();
            }
        }
        let mut entries = match self.at().clone() {
            Loc::Dir(d) => match fsys::read_dir(&d) {
                Ok(v) => v,
                Err(e) => {
                    self.say(format!("เปิด {} ไม่ได้: {}", d.display(), fsys::thai_error(&e)));
                    vec![]
                }
            },
            Loc::Trash => fsys::trash_list(&self.trash())
                .into_iter()
                .map(|t| {
                    self.trashed.insert(t.entry.path.clone(), (t.from.clone(), t.info.clone()));
                    t.entry
                })
                .collect(),
            Loc::Search(..) => std::mem::take(&mut self.entries),
            Loc::Machine => self.machine(),
            Loc::People => self.people_entries(),
            Loc::Person(h) => self.person_entries(&h),
        };
        // เครื่องนี้ and คนในเครื่อง keep their own order (the folders as Explorer lists them, then the drives;
        // the people as the machine knows them)
        if !matches!(self.at(), Loc::Machine | Loc::People) {
            fsys::sort(&mut entries, self.sort.0, self.sort.1);
        }
        self.entries = entries;
        self.watch = (self.dir_time(), Instant::now());
        self.rows();
        self.side_rows();
        self.path_words();
    }

    /// เครื่องนี้'s entries: the home's folders by kind that are there, then the drives (the system's first),
    /// each named in `named` by its Thai words and icon.
    fn machine(&mut self) -> Vec<Entry> {
        let mut out = Vec::new();
        for (path, key, thai) in phai_sys::home::folders_of(&self.home) {
            if let Ok(e) = fsys::entry(&path).map_err(|_| ()).and_then(|e| if e.dir { Ok(e) } else { Err(()) }) {
                self.named.insert(path, (thai.to_string(), fsys::folder_icon(key)));
                out.push(e);
            }
        }
        for d in fsys::drives(&std::fs::read_to_string("/proc/mounts").unwrap_or_default()) {
            if let Ok(e) = fsys::entry(&d.path) {
                self.named.insert(d.path.clone(), (d.words.clone(), if d.removable { "place-usb" } else { "place-disk" }));
                out.push(e);
            }
        }
        out
    }

    /// คนในเครื่อง's entries: each other person who opened something this person may open, by name.
    fn people_entries(&mut self) -> Vec<Entry> {
        self.people = fsys::people_of_machine();
        let mut out = Vec::new();
        for p in &self.people {
            self.named.insert(p.home.clone(), (p.full_name.clone(), "place-person"));
            out.push(Entry { name: p.full_name.clone(), path: p.home.clone(), dir: true, ..Entry::default() });
        }
        out
    }

    /// One person's folders opened to the people (only those this person may open).
    fn person_entries(&mut self, home: &Path) -> Vec<Entry> {
        self.people = fsys::people_of_machine();
        let Some(p) = self.people.iter().find(|p| p.home == home) else { return vec![] };
        p.folders.iter().filter_map(|(f, _)| fsys::entry(f).ok()).collect()
    }

    fn dir_time(&self) -> Option<SystemTime> {
        match self.at() {
            Loc::Dir(d) => std::fs::metadata(d).and_then(|m| m.modified()).ok(),
            Loc::Trash => std::fs::metadata(self.trash().join("files")).and_then(|m| m.modified()).ok(),
            Loc::Search(..) | Loc::Machine | Loc::People | Loc::Person(_) => None,
        }
    }

    /// A kind's colour icon at `px` (device pixels), made once.
    fn icon(&mut self, name: &'static str, px: usize) -> Picture {
        self.icon_toned(name, px, phai_surface::Tone::Mine)
    }

    /// [`Files::icon`] in the colour of whose it is (Studio's [`phai_surface::Picture::toned`]), made once.
    fn icon_toned(&mut self, name: &'static str, px: usize, tone: phai_surface::Tone) -> Picture {
        if let Some(p) = self.icons.get(&(name, px, tone)) {
            return p.clone();
        }
        if tone != phai_surface::Tone::Mine {
            let pic = self.icon(name, px).toned(tone);
            self.icons.insert((name, px, tone), pic.clone());
            return pic;
        }
        let pic = phai_display::app_icon(name, px)
            .map(|(argb, w, h)| {
                // premultiplied ARGB back to R G B A
                let rgba: Vec<u8> = argb
                    .iter()
                    .flat_map(|&p| {
                        let a = (p >> 24) as u8;
                        let un = |c: u32| if a == 0 { 0 } else { ((c & 0xFF) * 255 / a as u32).min(255) as u8 };
                        [un(p >> 16), un(p >> 8), un(p), a]
                    })
                    .collect();
                Picture::new(w, h, rgba)
            })
            .unwrap_or_else(|| Picture::new(1, 1, vec![0u8; 4]));
        self.icons.insert((name, px, phai_surface::Tone::Mine), pic.clone());
        pic
    }

    /// How large a row's picture is in the view now (units).
    fn picture_px(&self) -> usize {
        match self.view {
            View::Icons(px) => px as usize,
            View::Tiles => 48,
            View::Rows => 36,
            _ => 18,
        }
    }

    /// The details view's columns shown after ชื่อ (indexes into [`COLUMNS`]), as ตัวเลือก keeps them.
    fn columns_shown(&self) -> Vec<usize> {
        self.settings.columns.iter().filter_map(|c| COLUMNS.iter().position(|k| k.0 == c)).collect()
    }

    /// The column before them that the place adds (ถังขยะ's ที่เดิม, a search's อยู่ที่), if any.
    fn place_column(&self) -> Option<&'static str> {
        if !self.trashed.is_empty() {
            Some("ที่เดิม")
        } else if matches!(self.at(), Loc::Search(..)) {
            Some("อยู่ที่")
        } else {
            None
        }
    }

    /// The rows of the files' list, from the entries: their words, picture and cells for the view.
    fn rows(&mut self) {
        let cols = self.columns_shown();
        let px = ((self.picture_px() as f32) * phai_ui::drawn::scale()).round() as usize;
        let shown: Vec<Entry> = self.entries.iter().filter(|e| self.show_hidden || !e.hidden).cloned().collect();
        let mut rows = Vec::with_capacity(shown.len());
        // whether everyone can pass down to where the tab is (once, not per folder)
        let reach = self.dir().map(fsys::others_reach).unwrap_or(false);
        // the home's folders by kind in Thai (Documents is เอกสาร), read once for the list
        let kinds = if shown.first().is_some_and(|e| e.path.parent() == Some(self.home.as_path())) { phai_sys::home::folders_of(&self.home) } else { Vec::new() };
        for e in &shown {
            let k = e.kind();
            // the extension always shown (the owner, 2026-12-07: "นามสกุลไฟล์ ไม่ต้องซ่อนดีกว่า")
            let kind = kinds.iter().find(|(p, _, _)| e.dir && *p == e.path);
            let given = self.named.get(&e.path).filter(|_| matches!(self.at(), Loc::Machine | Loc::People)).cloned();
            let name = given.as_ref().map(|g| g.0.clone()).or(kind.map(|f| f.2.to_string())).unwrap_or_else(|| e.name.clone());
            let size = if e.dir { String::new() } else { fsys::size_words(e.size) };
            let date = fsys::date_words(e.modified);
            let from = self.trashed.get(&e.path).map(|(f, _)| f.parent().map(|p| p.display().to_string()).unwrap_or_default());
            let mut r = Row::new(e.path.to_string_lossy(), name);
            let icon = given.map(|g| g.1).or(self.place_icons.get(&e.path).copied()).or(kind.map(|f| fsys::folder_icon(f.1))).unwrap_or(k.icon);
            // a folder in the colour of whose it is, with badges of who may do what (Studio draws them)
            let access = if e.dir && !matches!(self.at(), Loc::Machine | Loc::People) { fsys::access(&e.path, reach) } else { None };
            let tone = access.as_ref().map(|a| a.0).unwrap_or(phai_surface::Tone::Mine);
            if let Some((_, badges)) = &access {
                r.badges = badges.iter().map(|b| b.to_string()).collect();
            }
            r.picture = Some(match self.thumbs.get(&e.path).filter(|t| t.0 == e.modified && self.picture_px() >= 36 && !self.settings.icons_only) {
                Some(t) => t.2.clone(),
                None => self.icon_toned(icon, px, tone),
            });
            match self.view {
                View::Details => {
                    let mut cells = Vec::with_capacity(cols.len() + 1);
                    match (&from, self.at()) {
                        (Some(f), _) => cells.push(f.clone()),
                        (None, Loc::Search(..)) => cells.push(e.path.parent().map(|p| p.display().to_string()).unwrap_or_default()),
                        _ => {}
                    }
                    for &c in &cols {
                        cells.push(match COLUMNS[c].0 {
                            "date" => date.clone(),
                            "kind" => k.words.into(),
                            "size" => size.clone(),
                            "made" => fsys::date_words(e.made),
                            "owner" if e.mode != 0 => fsys::owner_words(e.uid),
                            "rights" if e.mode != 0 => crate::props::bits_words(e.mode, false).split(' ').next().unwrap_or("").to_string(),
                            _ => String::new(),
                        });
                    }
                    r.cells = cells;
                }
                View::Tiles => {
                    r.more = k.words.into();
                    r.cells = vec![if e.dir { date } else { size }];
                }
                View::Rows => {
                    r.more = format!("{}{}", k.words, from.map(|f| format!("  ·  จาก {f}")).unwrap_or_default());
                    r.cells = vec![date, size];
                }
                _ => {}
            }
            rows.push(r);
        }
        let place = self.place_column();
        let mut columns = vec![Column::new("ชื่อ", 0)];
        columns.extend(place.map(|w| Column::new(w, 160)));
        for &c in &cols {
            let col = Column::new(COLUMNS[c].1, COLUMNS[c].2);
            columns.push(if COLUMNS[c].4 { col.right() } else { col });
        }
        // where a column sorted by is (none: the sort's column is not shown)
        let k = match self.sort.0 {
            SortBy::Name => Some(0),
            by => cols.iter().position(|&c| COLUMNS[c].3 == by).map(|i| i + 1 + place.is_some() as usize),
        };
        let (view, sort) = (self.view, self.sort);
        let l = self.list_mut();
        l.view = view;
        // the same columns keep their widths (a person may have dragged them)
        if l.columns.len() != columns.len() || l.columns.iter().zip(&columns).any(|(a, b)| a.words != b.words) {
            l.columns = columns;
        }
        l.sort = k.map(|k| (k, sort.1));
        l.set_rows(rows);
        self.status();
        self.details();
    }

    /// The side pane: หน้าแรก, ปักหมุด (the person's folders and those pinned), เครื่องนี้ (the
    /// drives, with their space and ⏏), ถังขยะ.
    fn side_rows(&mut self) {
        // the side's icons in colour, green folders each with its mark (the owner: "folder ด้านซ้ายมือ ใช้ icon สีเขียว ด้วย")
        let px = (24.0 * phai_ui::drawn::scale()).round() as usize;
        let mut rows = vec![Row { picture: Some(self.icon("place-home", px)), ..Row::new("home", "หน้าแรก") }];
        let mut side = vec![Side::Go(Loc::Dir(self.home.clone()))];
        rows.push(Row::heading("ปักหมุด"));
        side.push(Side::Heading);
        let mut pinned: Vec<(String, PathBuf, &'static str)> = fsys::places(&self.home).into_iter().map(|p| (p.words, p.path, p.icon)).collect();
        for p in self.pins() {
            if !pinned.iter().any(|x| x.1 == p) {
                pinned.push((p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), p, "folder-plain"));
            }
        }
        for (words, path, icon) in pinned {
            let pic = self.icon(icon, px);
            rows.push(Row { picture: Some(pic), ..Row::new(path.to_string_lossy(), words) });
            side.push(Side::Go(Loc::Dir(path)));
        }
        // Phai Server: the machine's own places (as Windows Server's), and the folders it shares
        if fsys::is_server() {
            rows.push(Row::heading("เซิร์ฟเวอร์"));
            side.push(Side::Heading);
            for (words, path, icon) in [("บันทึกของระบบ", "/var/log", "folder-doc"), ("สำรองข้อมูล", "/var/backups/phai", "folder-down"), ("ตั้งค่าของระบบ", "/etc", "folder-plain")] {
                if Path::new(path).is_dir() {
                    let pic = self.icon(icon, px);
                    rows.push(Row { picture: Some(pic), ..Row::new(path, words) });
                    side.push(Side::Go(Loc::Dir(path.into())));
                }
            }
            let shares = fsys::shares();
            if !shares.is_empty() {
                rows.push(Row::heading("แชร์ไฟล์"));
                side.push(Side::Heading);
                for p in shares {
                    let pic = self.icon("folder-plain", px);
                    let words = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
                    rows.push(Row { picture: Some(pic), ..Row::new(p.to_string_lossy(), words) });
                    side.push(Side::Go(Loc::Dir(p)));
                }
            }
        }
        // ส่วนกลาง, everyone's (docs/people-files.md 5), and คนในเครื่อง, what the others opened, as
        // Explorer has Public and Network beside This PC
        if Path::new(phai_sys::share::COMMON).is_dir() {
            let mut r = Row { picture: Some(self.icon("folder-plain", px)), ..Row::new(phai_sys::share::COMMON, phai_sys::share::COMMON_WORDS) };
            r.badges = vec!["people".into()];
            rows.push(r);
            side.push(Side::Go(Loc::Dir(phai_sys::share::COMMON.into())));
        }
        rows.push(Row { picture: Some(self.icon("place-people", px)), ..Row::new("people", PEOPLE) });
        side.push(Side::Go(Loc::People));
        let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        // the office's shares, mounted by phaid at sign-in (docs/link.md, ฉ3): the Server's folders
        // as this person may use them
        let login = fsys::login_name();
        let office = fsys::office_shares(&mounts, &login, &std::fs::read_to_string(format!("{}/{login}.shares", fsys::OFFICE_TOP)).unwrap_or_default());
        if !office.is_empty() {
            rows.push(Row::heading("ออฟฟิศ"));
            side.push(Side::Heading);
            for p in office {
                let pic = self.icon(p.icon, px);
                rows.push(Row { picture: Some(pic), ..Row::new(p.path.to_string_lossy(), p.words) });
                side.push(Side::Go(Loc::Dir(p.path)));
            }
        }
        // เครื่องนี้ with the disk's space under it; the drives put in under it (the system disk is
        // เครื่องนี้ itself: no row of its own)
        let mut r = Row { picture: Some(self.icon("place-disk", px)), ..Row::new("machine", MACHINE) };
        if let Some((all, free)) = fsys::space(Path::new("/")).filter(|s| s.0 > 0) {
            r = r.meter(1.0 - free as f32 / all as f32);
        }
        rows.push(r);
        side.push(Side::Go(Loc::Machine));
        for d in fsys::drives(&mounts).into_iter().filter(|d| d.removable) {
            let mut r = Row { picture: Some(self.icon(if d.removable { "place-usb" } else { "place-disk" }, px)), ..Row::new(d.path.to_string_lossy(), &d.words) };
            if let Some((all, free)) = fsys::space(&d.path).filter(|s| s.0 > 0) {
                r = r.meter(1.0 - free as f32 / all as f32);
            }
            if d.removable {
                r = r.action("eject");
            }
            rows.push(r);
            side.push(Side::Go(Loc::Dir(d.path)));
        }
        rows.push(Row { picture: Some(self.icon("place-trash", px)), ..Row::new("trash", "ถังขยะ") });
        side.push(Side::Go(Loc::Trash));
        // the row of where the tab is, lit
        let here = self.at().clone();
        let lit = side.iter().position(|s| *s == Side::Go(here.clone()));
        let l = self.live.lists.entry("places".into()).or_default();
        l.rows = rows;
        l.marked.clear();
        l.chosen = lit;
        self.side = side;
    }

    /// The folders the person pinned (`~/.config/phai-files/pins`, a path a line).
    fn pins(&self) -> Vec<PathBuf> {
        std::fs::read_to_string(self.home.join(".config/phai-files/pins")).unwrap_or_default().lines().filter(|l| !l.trim().is_empty()).map(PathBuf::from).filter(|p| p.is_dir()).collect()
    }

    fn pin(&mut self, p: &Path) {
        let mut pins = self.pins();
        if pins.iter().any(|x| x == p) {
            pins.retain(|x| x != p);
        } else {
            pins.push(p.to_path_buf());
        }
        let dir = self.home.join(".config/phai-files");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("pins"), pins.iter().map(|p| format!("{}\n", p.display())).collect::<String>());
        self.side_rows();
    }

    /// The parts of the path (the address box while it has not the keyboard) and its words.
    fn path_words(&mut self) {
        let (parts, words) = match self.at().clone() {
            Loc::Trash => (vec!["ถังขยะ".to_string()], String::new()),
            Loc::Machine => (vec![MACHINE.to_string()], String::new()),
            // เครื่องนี้ first, then the way in (the owner, 2026-12-14: "เครื่องนี้ เข้าไป แล้วเป็น path เลย"):
            // เครื่องนี้ › usr › share, each a step back
            Loc::Search(d, w) => {
                let mut p: Vec<String> = std::iter::once(MACHINE.to_string()).chain(crumbs(&self.home, &d).into_iter().map(|c| c.0)).collect();
                p.push(format!("ผลการค้นหา “{w}”"));
                (p, d.display().to_string())
            }
            Loc::Dir(d) => (self.way(&d).into_iter().map(|w| w.0).collect(), d.display().to_string()),
            Loc::People => (vec![MACHINE.to_string(), PEOPLE.to_string()], String::new()),
            Loc::Person(h) => (vec![MACHINE.to_string(), PEOPLE.to_string(), self.person_words(&h)], String::new()),
        };
        self.live.crumbs.insert("path".into(), parts);
        if self.live.focus.as_deref() != Some("path") {
            self.live.edits.insert("path".into(), Edit::new(words));
        }
        let names: Vec<String> = self.tabs.iter().map(|t| self.loc_words(&t.at)).collect();
        let tb = self.live.tabs.entry("tabs".into()).or_default();
        tb.names = names;
        tb.shown = self.shown;
        // ← → ↑ only when they go somewhere
        let t = &self.tabs[self.shown];
        let (back, fwd) = (t.back.is_empty(), t.forward.is_empty());
        let up = self.dir().and_then(Path::parent).is_none() && !matches!(self.at(), Loc::People | Loc::Person(_));
        for (id, off) in [("back", back), ("forward", fwd), ("up", up)] {
            set_off(&mut self.live, id, off);
        }
    }

    /// The status: how many, how many chosen and their size; or what the work is doing.
    fn status(&mut self) {
        let words = if let Some(j) = &self.job {
            let p = &j.last;
            let pct = if p.total_bytes > 0 { format!(" {}%", p.done_bytes * 100 / p.total_bytes) } else { String::new() };
            format!("{}{pct}", p.doing)
        } else if let Some((s, at)) = self.said.as_ref().filter(|s| s.1.elapsed() < Duration::from_secs(6)) {
            let _ = at;
            s.clone()
        } else if self.searching.is_some() {
            "กำลังค้นหา…".to_string()
        } else {
            let l = self.list();
            let n = l.rows.len();
            let sel = l.selected();
            let size: u64 = sel.iter().filter_map(|&i| self.entry_at(i)).filter(|e| !e.dir).map(|e| e.size).sum();
            let mut s = format!("{n} รายการ");
            if !sel.is_empty() {
                s.push_str(&format!("   ·   เลือก {} รายการ", sel.len()));
                if size > 0 {
                    s.push_str(&format!(" {}", fsys::size_words(size)));
                }
            }
            if let Some((cut, files)) = &self.clip {
                s.push_str(&format!("   ·   {} {} รายการรอวาง", if *cut { "ตัด" } else { "คัดลอก" }, files.len()));
            }
            s
        };
        self.live.set_text("status", words);
        // what cannot be done now is quiet (Explorer's grey): nothing chosen, nothing to paste
        let none = self.list().selected().is_empty();
        let trash = matches!(self.at(), Loc::Trash);
        let dir = matches!(self.at(), Loc::Dir(_));
        for (id, off) in [("cut", none || trash), ("copy", none || trash), ("rename", self.list().selected().len() != 1 || trash), ("share", none || trash), ("delete", none), ("paste", self.clip.is_none() || !dir), ("new", !dir), ("open", none || trash)] {
            set_off(&mut self.live, id, off);
        }
        let list = matches!(self.view, View::Details | View::Columns | View::Small | View::Rows);
        set(&mut self.live, "as_list", list);
        set(&mut self.live, "as_icons", !list);
        set(&mut self.live, "pane_button", self.pane);
    }

    fn say(&mut self, s: String) {
        self.said = Some((s, Instant::now()));
        self.status();
    }

    fn entry_at(&self, i: usize) -> Option<&Entry> {
        let id = &self.list().rows.get(i)?.id;
        self.entries.iter().find(|e| e.path.as_os_str().to_string_lossy() == id.as_str())
    }

    /// The details pane: the one chosen (its picture, kind, size, date, where), or how many and
    /// their size, or the folder itself.
    fn details(&mut self) {
        if !self.pane {
            return;
        }
        let sel = self.list().selected();
        let mut facts: Vec<(&str, String)> = vec![];
        let (name, pic) = match sel.as_slice() {
            [i] => match self.entry_at(*i).cloned() {
                Some(e) => {
                    let k = e.kind();
                    facts.push(("ชนิด", k.words.into()));
                    if !e.dir {
                        facts.push(("ขนาด", fsys::size_words(e.size)));
                    }
                    if let Some(t) = self.thumbs.get(&e.path) {
                        facts.push(("ภาพ", format!("{} × {}", t.1 .0, t.1 .1)));
                    }
                    facts.push(("แก้ไขเมื่อ", fsys::date_words(e.modified)));
                    if let Some((from, _)) = self.trashed.get(&e.path) {
                        facts.push(("ที่เดิม", from.display().to_string()));
                    } else if let Some(p) = e.path.parent() {
                        facts.push(("อยู่ที่", crumbs(&self.home, p).into_iter().map(|c| c.0).collect::<Vec<_>>().join(" › ")));
                    }
                    if e.link {
                        facts.push(("ลิงก์ไปที่", std::fs::read_link(&e.path).map(|p| p.display().to_string()).unwrap_or_default()));
                    }
                    let pic = match self.thumbs.get(&e.path) {
                        Some(t) => t.2.clone(),
                        None => {
                            if k.picture {
                                self.ask_thumb(&e.path);
                            }
                            self.icon(k.icon, (96.0 * phai_ui::drawn::scale()) as usize)
                        }
                    };
                    (e.name.clone(), pic)
                }
                None => (String::new(), self.icon("files", 96)),
            },
            [] => {
                let n = self.list().rows.len();
                facts.push(("มี", format!("{n} รายการ")));
                let name = match self.at() {
                    Loc::Search(_, w) => format!("ค้นหา “{w}”"),
                    at => self.loc_words(at),
                };
                if let Some(d) = self.dir().map(Path::to_path_buf) {
                    if let Some((all, free)) = fsys::space(&d) {
                        facts.push(("ดิสก์ว่าง", format!("{} จาก {}", fsys::size_words(free), fsys::size_words(all))));
                    }
                }
                (name, self.icon("files", (96.0 * phai_ui::drawn::scale()) as usize))
            }
            many => {
                let size: u64 = many.iter().filter_map(|&i| self.entry_at(i)).filter(|e| !e.dir).map(|e| e.size).sum();
                facts.push(("ขนาดรวม", fsys::size_words(size)));
                (format!("เลือก {} รายการ", many.len()), self.icon("files", (96.0 * phai_ui::drawn::scale()) as usize))
            }
        };
        self.live.set_text("pane_name", name);
        self.live.set_image("preview", pic.w, pic.h, pic.rgba.clone());
        let rows = facts.into_iter().map(|(k, v)| Row::new(k, k).cells([v])).collect();
        let l = self.live.lists.entry("facts".into()).or_default();
        l.rows = rows;
        l.chosen = None;
        l.marked.clear();
    }

    /// Shows or hides the details pane: the files move to the narrow list or the wide one.
    fn show_pane(&mut self) {
        let (from, to) = (list_id(!self.pane), list_id(self.pane));
        if let Some(l) = self.live.lists.remove(from) {
            self.live.lists.insert(to.into(), l);
        }
        if self.live.focus.as_deref() == Some(from) {
            self.live.focus = Some(to.into());
        }
        self.live.hidden.insert(from.into());
        self.live.hidden.remove(to);
        for id in ["sep4", "preview", "pane_name", "facts", "open", "share2"] {
            if self.pane {
                self.live.hidden.remove(id);
            } else {
                self.live.hidden.insert(id.into());
            }
        }
        self.status();
        self.details();
    }

    /// Opens what is chosen: a folder here (the first), each file in its program.
    pub fn open_chosen(&mut self) {
        let chosen = self.chosen();
        if matches!(self.at(), Loc::Trash) {
            return self.say("ของในถังขยะ กู้คืนก่อนจึงเปิดได้".into());
        }
        if matches!(self.at(), Loc::People) {
            if let Some(h) = chosen.into_iter().next() {
                self.go(Loc::Person(h));
            }
            return;
        }
        if let Some(d) = chosen.iter().find(|p| p.is_dir()).cloned() {
            return self.go(Loc::Dir(d));
        }
        for f in chosen {
            self.open_file(&f);
        }
    }

    fn open_file(&mut self, f: &Path) {
        let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let opener = fsys::kind_of(&name, false).opener;
        match opener {
            Opener::Folder => return self.go(Loc::Dir(f.to_path_buf())),
            Opener::None => {
                self.asking = Some(Ask::Nothing);
                self.live.dialog = Some(Dialog::alert("เปิดไม่ได้", &format!("ยังไม่มีโปรแกรมที่เปิดไฟล์ชนิดนี้ ({name})"), "ตกลง"));
                return;
            }
            _ => {}
        }
        // Phai's own program first, then a temporary one, whichever this machine has
        let Some((cmd, args)) = pick_opener(opener, &on_path) else {
            if opener == Opener::Windows {
                // no CD has phai-win: say what is true, as คู่มือไผ่ does, not a program to go and look for
                self.asking = Some(Ask::Nothing);
                self.live.dialog = Some(Dialog::alert("เปิดไม่ได้", &format!("{name} เป็นโปรแกรมของ Windows เปิดบนไผ่ไม่ได้ ลองหารุ่นสำหรับ Linux หรือโปรแกรมที่ทำงานเดียวกันในศูนย์โปรแกรมไผ่"), "ตกลง"));
                return;
            }
            let need = fsys::opener_name(opener);
            self.asking = Some(Ask::Nothing);
            self.live.dialog = Some(Dialog::alert("เปิดไม่ได้", &format!("ต้องมี {need} จึงจะเปิด {name} ได้ แต่ยังไม่มีในเครื่องนี้"), "ตกลง"));
            return;
        };
        match std::process::Command::new(cmd).args(args).arg(f).spawn() {
            Ok(_) => self.say(format!("กำลังเปิด {name}…")),
            Err(_) => {
                self.asking = Some(Ask::Nothing);
                self.live.dialog = Some(Dialog::alert("เปิดไม่ได้", &format!("ไม่พบโปรแกรมที่เปิด {name} ในเครื่องนี้"), "ตกลง"));
            }
        }
    }

    fn remember(&mut self, u: Undo) {
        self.undo.push(u);
        if self.undo.len() > 50 {
            self.undo.remove(0);
        }
    }

    /// เลิกทำ (Ctrl+Z): the last thing done, undone (a rename named back, what was made to the
    /// trash, what was moved moved back, what was thrown away brought back).
    pub fn undo_last(&mut self) {
        if self.job.is_some() {
            return self.say("รอให้งานที่ทำอยู่เสร็จก่อน".into());
        }
        let Some(u) = self.undo.pop() else { return self.say("ไม่มีอะไรให้เลิกทำ".into()) };
        self.undoing = true;
        match u {
            Undo::Rename(now, before) => {
                self.undoing = false;
                match std::fs::rename(&now, &before) {
                    Ok(()) => {
                        self.read();
                        self.choose_path(&before);
                        self.say("เลิกเปลี่ยนชื่อแล้ว".into());
                    }
                    Err(e) => self.say(format!("เลิกทำไม่ได้: {}", fsys::thai_error(&e))),
                }
            }
            Undo::Made(v) => self.start(Job::Trash { from: v, trash: self.trash() }, Clash::KeepBoth),
            Undo::Moved(v) => self.start(Job::Back { pairs: v.into_iter().map(|(from, to)| (to, from)).collect() }, Clash::KeepBoth),
            Undo::Trashed(v) => self.start(Job::Restore { items: v.into_iter().map(|(from, at, info)| (at, from, info)).collect() }, Clash::KeepBoth),
        }
    }

    /// What is chosen (or the folder) opened as the machine's keeper, after the owner's password:
    /// a folder in ไฟล์, a text file in สมุดจด (phai-app's ask_owner; phai-display asks).
    fn as_keeper(&mut self) {
        let target = self.chosen().into_iter().next().or_else(|| self.dir().map(Path::to_path_buf));
        let Some(p) = target else { return };
        let path = p.to_string_lossy().into_owned();
        let text = !p.is_dir() && fsys::kind_of(&path, false).opener == Opener::Notes;
        let what = if p.is_dir() { "files" } else if text { "notes" } else { "files" };
        let path = if p.is_dir() || text { path } else { p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or(path) };
        self.ask_owner(&[what, &path], OwnerJob::Keeper, "รอรหัสผ่านของเจ้าของเครื่อง".into());
    }

    /// Asks the owner (phai-display's password window), the answer heard in the tick.
    fn ask_owner(&mut self, request: &[&str], job: OwnerJob, waiting: String) {
        match phai_ui::drawn::ask_owner_answered(request) {
            Ok(a) => {
                self.owner = Some(a);
                self.owner_job = Some(job);
                self.say(waiting);
            }
            Err(e) => self.say(format!("ขอสิทธิ์ไม่ได้: {}", phai_sys::words::said(&e.to_string()))),
        }
    }

    /// What the owner's machine answered, said: cancelled, opened, shared (the folder read again)
    /// or not.
    fn heard(&mut self, a: OwnerAnswer) {
        let Some(job) = self.owner_job.clone() else { return };
        let verb = |on: bool| if on { "แชร์" } else { "เลิกแชร์" };
        let words = match (&job, a) {
            (_, OwnerAnswer::No) => "ยกเลิกแล้ว (ไม่ได้ใส่รหัสผ่านของเจ้าของเครื่อง)".to_string(),
            (OwnerJob::Keeper, OwnerAnswer::Yes) => "เปิดในฐานะผู้ดูแลเครื่องแล้ว".into(),
            // the keeper's window was closed: nothing to say
            (OwnerJob::Keeper, OwnerAnswer::Done(_)) => String::new(),
            (OwnerJob::Share { on, name }, OwnerAnswer::Yes) => format!("กำลัง{}โฟลเดอร์ {name}…", verb(*on)),
            (OwnerJob::Share { on, name }, OwnerAnswer::Done(true)) => format!("{}โฟลเดอร์ {name} แล้ว", verb(*on)),
            (OwnerJob::Share { on, name }, OwnerAnswer::Done(false)) => format!("{}โฟลเดอร์ {name} ไม่สำเร็จ", verb(*on)),
        };
        if a != OwnerAnswer::Yes || job == OwnerJob::Keeper {
            self.owner = None;
            self.owner_job = None;
        }
        if a == OwnerAnswer::Done(true) && job != OwnerJob::Keeper {
            self.read();
        }
        if !words.is_empty() {
            self.say(words);
        }
    }

    /// A refusal for want of permission here: the keeper offered (the folder as the keeper).
    fn no_permission(&mut self, what: &str) {
        let Some(d) = self.dir().map(Path::to_path_buf) else { return };
        if fsys::is_root() {
            return self.say(format!("{what}: ไม่มีสิทธิ์"));
        }
        self.asking = Some(Ask::Admin(d));
        self.live.dialog = Some(Dialog {
            title: "ไม่มีสิทธิ์".into(),
            message: format!("{what} ที่นี่ต้องเป็นผู้ดูแลเครื่อง เปิดโฟลเดอร์นี้ในฐานะผู้ดูแลไหม (ถามรหัสผ่านของเจ้าของเครื่องก่อน)"),
            buttons: vec![("cancel".into(), "ไม่เป็นไร".into()), ("ok".into(), "เปิดในฐานะผู้ดูแล".into())],
            cancel: Some(0),
            ..Dialog::default()
        });
    }

    /// Starts long work on its own thread.
    fn start(&mut self, job: Job, clash: Clash) {
        if self.job.is_some() {
            return self.say("รอให้งานที่ทำอยู่เสร็จก่อน".into());
        }
        let cut = matches!(job, Job::Move { .. });
        let (rx, stop) = fsys::start(job, clash);
        self.job = Some(Running { rx, stop, last: Progress { doing: "กำลังเริ่ม…".into(), ..Progress::default() }, cut });
        self.status();
    }

    /// Pastes what was copied or cut, here (asking first when names are already here).
    pub fn paste_here(&mut self) {
        let (Some((cut, files)), Some(to)) = (self.clip.clone(), self.dir().map(Path::to_path_buf)) else {
            return self.say("ยังไม่ได้คัดลอกหรือตัดอะไร".into());
        };
        if matches!(self.at(), Loc::Search(..)) {
            return self.say("วางในผลการค้นหาไม่ได้ เปิดโฟลเดอร์ก่อน".into());
        }
        let job = if cut { Job::Move { from: files.clone(), to: to.clone() } } else { Job::Copy { from: files.clone(), to: to.clone() } };
        let same = fsys::clashes(&files, &to);
        if same.is_empty() {
            self.start(job, Clash::KeepBoth);
        } else {
            let what = if same.len() == 1 { format!("มี “{}” อยู่ที่นี่แล้ว", same[0]) } else { format!("มีชื่อเดียวกันอยู่ที่นี่แล้ว {} รายการ", same.len()) };
            self.asking = Some(Ask::Clash(job));
            self.live.dialog = Some(Dialog {
                title: "ชื่อซ้ำ".into(),
                message: format!("{what} จะทำอย่างไร"),
                buttons: vec![("skip".into(), "ข้าม".into()), ("both".into(), "เก็บทั้งสอง".into()), ("replace".into(), "แทนที่".into())],
                cancel: Some(0),
                ..Dialog::default()
            });
        }
        if cut {
            self.clip = None;
        }
    }

    fn copy_or_cut(&mut self, cut: bool) {
        let files = self.chosen();
        if files.is_empty() || matches!(self.at(), Loc::Trash) {
            return;
        }
        self.say(format!("{} {} รายการ กด วาง ในโฟลเดอร์ที่ต้องการ", if cut { "ตัด" } else { "คัดลอก" }, files.len()));
        self.clip = Some((cut, files));
    }

    /// Delete: into the trash (as Explorer, no question); `forever` (Shift+Delete, or in the
    /// trash): gone for good, asked first.
    pub fn delete_chosen(&mut self, forever: bool) {
        let files = self.chosen();
        if files.is_empty() {
            return;
        }
        if forever || matches!(self.at(), Loc::Trash) {
            let what = if files.len() == 1 { format!("“{}”", files[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()) } else { format!("{} รายการ", files.len()) };
            self.asking = Some(Ask::Delete(files));
            self.live.dialog = Some(Dialog::confirm("ลบถาวร", &format!("ลบ {what} ถาวร กู้คืนไม่ได้อีก"), "ยกเลิก", "ลบถาวร"));
        } else if self.settings.ask_trash {
            let what = if files.len() == 1 { format!("“{}”", files[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()) } else { format!("{} รายการ", files.len()) };
            self.asking = Some(Ask::Trash(files));
            self.live.dialog = Some(Dialog::confirm("ย้ายไปถังขยะ", &format!("ย้าย {what} ไปถังขยะ"), "ยกเลิก", "ย้ายไปถังขยะ"));
        } else {
            self.start(Job::Trash { from: files, trash: self.trash() }, Clash::KeepBoth);
        }
    }

    /// Asks a new name for the one chosen (its name without the extension chosen, as Explorer).
    pub fn rename_chosen(&mut self) {
        let Some(p) = self.chosen().into_iter().next() else { return };
        if matches!(self.at(), Loc::Trash) {
            return;
        }
        self.rename_ask(p);
    }

    fn rename_ask(&mut self, p: PathBuf) {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut d = Dialog::prompt("เปลี่ยนชื่อ", "ชื่อใหม่", &name, "ยกเลิก", "เปลี่ยนชื่อ");
        if let Some(e) = d.input.as_mut() {
            let stem = if p.is_dir() { name.len() } else { fsys::split_ext(&name).0.len() };
            e.anchor = Some(0);
            e.caret = stem;
        }
        self.asking = Some(Ask::Rename(p));
        self.live.dialog = Some(d);
    }

    /// A new folder here, named then (โฟลเดอร์ใหม่, โฟลเดอร์ใหม่ (2)...).
    pub fn new_folder(&mut self) {
        let Some(d) = self.dir().map(Path::to_path_buf).filter(|_| matches!(self.at(), Loc::Dir(_))) else { return };
        let p = fsys::free_name(&d, "โฟลเดอร์ใหม่");
        match std::fs::create_dir(&p) {
            Ok(()) => {
                self.remember(Undo::Made(vec![p.clone()]));
                self.read();
                self.choose_path(&p);
                self.rename_ask(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => self.no_permission("สร้างโฟลเดอร์"),
            Err(e) => self.say(format!("สร้างโฟลเดอร์ไม่ได้: {}", fsys::thai_error(&e))),
        }
    }

    fn new_text(&mut self) {
        let Some(d) = self.dir().map(Path::to_path_buf).filter(|_| matches!(self.at(), Loc::Dir(_))) else { return };
        let p = fsys::free_name(&d, "เอกสารข้อความใหม่.txt");
        match std::fs::write(&p, b"") {
            Ok(()) => {
                self.remember(Undo::Made(vec![p.clone()]));
                self.read();
                self.choose_path(&p);
                self.rename_ask(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => self.no_permission("สร้างไฟล์"),
            Err(e) => self.say(format!("สร้างไฟล์ไม่ได้: {}", fsys::thai_error(&e))),
        }
    }

    fn choose_path(&mut self, p: &Path) {
        let id = p.to_string_lossy().into_owned();
        let area = self.area;
        let lid = list_id(self.pane);
        let r = FORM.rect(area, lid).unwrap_or(area);
        let l = self.list_mut();
        if let Some(i) = l.rows.iter().position(|r| r.id == id) {
            l.click(i, false, false);
            phai_surface::list::keep_chosen_in_view(r, l);
        }
        self.status();
        self.details();
    }

    /// คุณสมบัติ: a window of its own (props.rs) for what is chosen, or the folder.
    fn properties(&mut self) {
        let mut chosen = self.chosen();
        if chosen.is_empty() {
            chosen.extend(self.dir().map(Path::to_path_buf));
        }
        if chosen.is_empty() {
            return;
        }
        match std::env::current_exe().and_then(|me| std::process::Command::new(me).arg("--properties").args(&chosen).spawn()) {
            Ok(_) => {}
            Err(_) => self.properties_here(),
        }
    }

    /// The same in a dialog to read (where no window of its own can open).
    fn properties_here(&mut self) {
        let chosen = self.chosen();
        let target = chosen.first().cloned().or_else(|| self.dir().map(Path::to_path_buf));
        let Some(p) = target else { return };
        let Ok(e) = fsys::entry(&p) else { return };
        let mut lines = vec![format!("ชนิด: {}", e.kind().words), format!("ที่อยู่: {}", p.display())];
        if e.dir {
            let stop = AtomicBool::new(false);
            let (bytes, n) = fsys::measure(&[p.clone()], &stop);
            lines.push(format!("ขนาด: {} ({} รายการข้างใน)", fsys::size_words(bytes), n.saturating_sub(1)));
        } else {
            lines.push(format!("ขนาด: {} ({} ไบต์)", fsys::size_words(e.size), e.size));
        }
        lines.push(format!("แก้ไขเมื่อ: {}", fsys::date_words(e.modified)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(m) = std::fs::metadata(&p) {
                let mode = m.permissions().mode();
                lines.push(format!("สิทธิ์: {}", if mode & 0o200 != 0 { "อ่านและเขียนได้" } else { "อ่านอย่างเดียว" }));
            }
        }
        self.asking = Some(Ask::Nothing);
        self.live.dialog = Some(Dialog::alert(&format!("คุณสมบัติของ {}", e.name), &lines.join("\n"), "ตกลง"));
    }

    /// The menu `name` of the form with its rows' state now (the view and sort in force dotted,
    /// วาง off with nothing to paste), at (x, y) (its top-left corner).
    pub fn menu_at(&mut self, name: &str, x: i32, y: i32) {
        let Some(items) = menu_named(name, false) else { return };
        let server = fsys::is_server();
        let shared = fsys::shares();
        let one_dir = match self.chosen().as_slice() {
            [p] if p.is_dir() => Some(p.clone()),
            _ => None,
        };
        // the people of the machine: only for one folder of the person's own home
        let people = one_dir.as_ref().filter(|d| fsys::may_open_to_people(d)).and_then(|d| fsys::people_level(d));
        let items: Vec<MenuItem> = items
            .into_iter()
            .filter(|i| server || plain(&i.id) != "share")
            .filter(|i| people.is_some() || !plain(&i.id).starts_with("people_"))
            .map(|mut i| {
                if plain(&i.id) == "share" && one_dir.as_ref().is_some_and(|d| shared.contains(d)) {
                    i.words = "เลิกแชร์โฟลเดอร์นี้".into();
                }
                i
            })
            .map(|i| {
                let id = plain(&i.id).to_string();
                let on = match id.as_str() {
                    "pane" => self.pane,
                    "show_hidden" => self.show_hidden,
                    "s_name" => self.sort.0 == SortBy::Name,
                    "s_date" => self.sort.0 == SortBy::Date,
                    "s_kind" => self.sort.0 == SortBy::Kind,
                    "s_size" => self.sort.0 == SortBy::Size,
                    "s_up" => !self.sort.1,
                    "s_down" => self.sort.1,
                    "people_view" => people == Some(phai_sys::share::Level::View),
                    "people_edit" => people == Some(phai_sys::share::Level::Edit),
                    "people_hide" => people == Some(phai_sys::share::Level::Hide),
                    c if c.starts_with("c_") => self.settings.columns.iter().any(|k| k == &c[2..]),
                    v => VIEWS.iter().any(|(k, w)| *k == v && *w == self.view),
                };
                let off = match id.as_str() {
                    "paste" => self.clip.is_none() || !matches!(self.at(), Loc::Dir(_)),
                    "empty_trash" => !matches!(self.at(), Loc::Trash) && fsys::trash_list(&self.trash()).is_empty(),
                    "new_folder" | "new_text" | "terminal" => !matches!(self.at(), Loc::Dir(_)),
                    "rename" | "open_tab" => self.chosen().len() != 1,
                    "undo" => self.undo.is_empty(),
                    "share" => one_dir.is_none(),
                    "admin" => fsys::is_root(),
                    _ => false,
                };
                i.checked(on).off(off)
            })
            .collect();
        let mut m = Menu::new(items, x + 300, y);
        m.width = 300;
        self.live.menu = Some(m);
    }

    /// A menu dropping from under button `id`.
    fn menu_under(&mut self, name: &str, id: &str) {
        let r = FORM.rect(self.area, id).unwrap_or(self.area);
        self.menu_at(name, r.x, r.bottom() + 2);
    }

    fn set_view(&mut self, v: View) {
        self.view = v;
        self.rows();
        self.keep_settings();
    }

    fn set_sort(&mut self, by: SortBy, desc: bool) {
        self.sort = (by, desc);
        fsys::sort(&mut self.entries, by, desc);
        self.rows();
        self.keep_settings();
    }

    /// A small copy of a picture is asked of the thread (once).
    fn ask_thumb(&mut self, p: &Path) {
        if self.asked.contains(p) {
            return;
        }
        if self.thumb_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<(PathBuf, usize)>();
            let (back_tx, back_rx) = std::sync::mpsc::channel::<Thumb>();
            std::thread::spawn(move || thumbnails(rx, back_tx));
            self.thumb_tx = Some(tx);
            self.thumb_rx = Some(back_rx);
        }
        self.asked.insert(p.to_path_buf());
        let px = (256.0 * phai_ui::drawn::scale()) as usize;
        if let Some(tx) = &self.thumb_tx {
            let _ = tx.send((p.to_path_buf(), px));
        }
    }

    /// The pictures in view are asked for their small copies (the icon views and tiles only).
    fn thumbs_in_view(&mut self) {
        if self.picture_px() < 36 || self.settings.icons_only {
            return;
        }
        let lid = list_id(self.pane);
        let Some(r) = FORM.rect(self.area, lid) else { return };
        let l = self.list();
        let g = phai_surface::list::geo(r, l);
        let end = (l.top + g.fit() + g.per).min(l.rows.len());
        let want: Vec<PathBuf> = l.rows[l.top.min(end)..end].iter().map(|r| PathBuf::from(&r.id)).filter(|p| fsys::kind_of(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), false).picture).filter(|p| !self.thumbs.contains_key(p)).collect();
        for p in want {
            self.ask_thumb(&p);
        }
    }

    fn search_now(&mut self) {
        let words = self.live.edits.get("find").map(|e| e.text.trim().to_string()).unwrap_or_default();
        if let Some((_, stop)) = self.searching.take() {
            stop.store(true, Ordering::Relaxed);
        }
        let base = match self.at().clone() {
            Loc::Search(d, _) | Loc::Dir(d) => d,
            // searching from เครื่องนี้ looks in the person's home
            Loc::Machine => self.home.clone(),
            Loc::Trash | Loc::People | Loc::Person(_) => return,
        };
        if words.is_empty() {
            if matches!(self.at(), Loc::Search(..)) {
                self.go(Loc::Dir(base));
            }
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let (d, w, hidden) = (base.clone(), words.clone(), self.show_hidden);
        std::thread::spawn(move || {
            let _ = tx.send(fsys::search(&d, &w, 5000, hidden, &s));
        });
        self.searching = Some((rx, stop));
        let t = &mut self.tabs[self.shown];
        if !matches!(t.at, Loc::Search(..)) {
            let was = std::mem::replace(&mut t.at, Loc::Search(base.clone(), words.clone()));
            t.back.push(was);
        } else {
            t.at = Loc::Search(base, words);
        }
        self.entries.clear();
        self.rows();
        self.path_words();
    }

    /// What a menu row, a key or a button asks, by its plain id.
    fn command(&mut self, id: &str) {
        if let Some((_, v)) = VIEWS.iter().find(|(k, _)| *k == id) {
            return self.set_view(*v);
        }
        // a column shown or taken away (its place: COLUMNS' order), or Explorer's back
        if let Some(c) = id.strip_prefix("c_") {
            let mut cols = self.settings.columns.clone();
            if c == "default" {
                cols = crate::settings::DEFAULT_COLUMNS.iter().map(|c| c.to_string()).collect();
            } else if cols.iter().any(|k| k == c) {
                cols.retain(|k| k != c);
            } else if COLUMNS.iter().any(|k| k.0 == c) {
                cols.push(c.to_string());
                cols.sort_by_key(|k| COLUMNS.iter().position(|x| x.0 == k));
            }
            self.settings.columns = cols;
            self.keep_settings();
            return self.rows();
        }
        match id {
            "new_folder" => self.new_folder(),
            "new_text" => self.new_text(),
            "pane" => {
                self.pane = !self.pane;
                self.show_pane();
            }
            "show_hidden" => {
                self.show_hidden = !self.show_hidden;
                self.rows();
                self.keep_settings();
            }
            "options" => {
                if let Ok(me) = std::env::current_exe() {
                    if std::process::Command::new(me).arg("--options").spawn().is_err() {
                        self.say("เปิดตัวเลือกไม่ได้".into());
                    }
                }
            }
            "s_name" => self.set_sort(SortBy::Name, self.sort.1),
            "s_date" => self.set_sort(SortBy::Date, self.sort.1),
            "s_kind" => self.set_sort(SortBy::Kind, self.sort.1),
            "s_size" => self.set_sort(SortBy::Size, self.sort.1),
            "s_up" => self.set_sort(self.sort.0, false),
            "s_down" => self.set_sort(self.sort.0, true),
            "select_all" => {
                self.list_mut().choose_all();
                self.status();
                self.details();
            }
            "select_none" => {
                self.list_mut().choose_none();
                self.status();
                self.details();
            }
            "invert" => {
                let l = self.list_mut();
                let was: std::collections::BTreeSet<usize> = l.selected().into_iter().collect();
                l.marked = (0..l.rows.len()).filter(|i| !was.contains(i)).collect();
                l.chosen = l.marked.iter().next().copied();
                self.status();
                self.details();
            }
            "terminal" => {
                if let Some(d) = self.dir().map(Path::to_path_buf) {
                    if std::process::Command::new("foot").current_dir(&d).spawn().is_err() {
                        self.say("ไม่พบเทอร์มินัลในเครื่องนี้".into());
                    }
                }
            }
            "empty_trash" => {
                self.asking = Some(Ask::EmptyTrash);
                self.live.dialog = Some(Dialog::confirm("ล้างถังขยะ", "ลบทุกอย่างในถังขยะถาวร กู้คืนไม่ได้อีก", "ยกเลิก", "ล้างถังขยะ"));
            }
            "props" => self.properties(),
            "undo" => self.undo_last(),
            "share" => {
                if let [d] = self.chosen().as_slice() {
                    let on = !fsys::shares().contains(d);
                    let path = d.to_string_lossy().into_owned();
                    let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
                    let waiting = format!("{} รอรหัสผ่านของเจ้าของเครื่อง", if on { "แชร์" } else { "เลิกแชร์" });
                    self.ask_owner(&[if on { "share" } else { "unshare" }, &path], OwnerJob::Share { on, name }, waiting);
                }
            }
            "people_view" | "people_edit" | "people_hide" => {
                use phai_sys::share::Level;
                if let [d] = self.chosen().as_slice() {
                    let level = match plain(id) {
                        "people_view" => Level::View,
                        "people_edit" => Level::Edit,
                        _ => Level::Hide,
                    };
                    if fsys::may_open_to_people(d) && fsys::people_level(d) != Some(level) {
                        self.start(Job::People { dir: d.clone(), level }, Clash::KeepBoth);
                    }
                }
            }
            "admin" => self.as_keeper(),
            "open" => self.open_chosen(),
            "open_tab" => {
                if let Some(d) = self.chosen().into_iter().find(|p| p.is_dir()) {
                    self.new_tab(Loc::Dir(d));
                }
            }
            "cut" => self.copy_or_cut(true),
            "copy" => self.copy_or_cut(false),
            "paste" => self.paste_here(),
            "rename" => self.rename_chosen(),
            "delete" => self.delete_chosen(false),
            "delete_forever" => self.delete_chosen(true),
            "refresh" => self.read(),
            "pin" => {
                if let Some(d) = self.chosen().into_iter().find(|p| p.is_dir()).or_else(|| self.dir().map(Path::to_path_buf)) {
                    self.pin(&d);
                }
            }
            "restore" => {
                let items: Vec<(PathBuf, PathBuf, PathBuf)> = self.chosen().into_iter().filter_map(|p| self.trashed.get(&p).map(|(from, info)| (p.clone(), from.clone(), info.clone()))).collect();
                if !items.is_empty() {
                    self.start(Job::Restore { items }, Clash::KeepBoth);
                }
            }
            _ => {}
        }
    }

    fn new_tab(&mut self, at: Loc) {
        self.tabs.push(Tab { at, back: vec![], forward: vec![] });
        self.shown = self.tabs.len() - 1;
        self.list_mut().choose_none();
        self.list_mut().top = 0;
        self.read();
    }

    fn close_tab(&mut self, i: usize) {
        if self.tabs.len() == 1 {
            self.order = Some(Order::Close);
            return;
        }
        self.tabs.remove(i);
        self.shown = self.shown.min(self.tabs.len() - 1);
        self.read();
    }

    /// The work's news, a picture's small copy, a folder changed, a search done: true when the
    /// window should be drawn again.
    fn news(&mut self) -> bool {
        let mut dirty = false;
        // the window moved to a screen of another scale (or learnt its own): pictures made again
        // at the screen's pixels
        if (phai_ui::drawn::scale() - self.made_at).abs() > 0.01 {
            self.made_at = phai_ui::drawn::scale();
            self.icons.clear();
            self.thumbs.clear();
            self.asked.clear();
            self.rows();
            dirty = true;
        }
        // the work
        if let Some(j) = self.job.as_mut() {
            let mut last = None;
            while let Ok(p) = j.rx.try_recv() {
                last = Some(p);
            }
            if let Some(p) = last {
                j.last = p;
                dirty = true;
            }
            if j.last.finished {
                let j = self.job.take().expect("the job");
                if !std::mem::take(&mut self.undoing) && !j.last.pairs.is_empty() {
                    let pairs = &j.last.pairs;
                    let u = if pairs.iter().all(|p| p.2.is_some()) {
                        Undo::Trashed(pairs.iter().map(|(a, b, c)| (a.clone(), b.clone(), c.clone().unwrap_or_default())).collect())
                    } else if j.cut {
                        Undo::Moved(pairs.iter().map(|(a, b, _)| (a.clone(), b.clone())).collect())
                    } else {
                        Undo::Made(pairs.iter().map(|(_, b, _)| b.clone()).collect())
                    };
                    self.remember(u);
                }
                self.read();
                if !j.last.made.is_empty() {
                    let ids: std::collections::HashSet<String> = j.last.made.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                    let l = self.list_mut();
                    l.marked = l.rows.iter().enumerate().filter(|(_, r)| ids.contains(&r.id)).map(|(i, _)| i).collect();
                    l.chosen = l.marked.iter().next().copied();
                    if l.marked.len() == 1 {
                        l.marked.clear();
                    }
                }
                if j.last.errors.is_empty() {
                    self.say(j.last.doing.clone());
                } else if j.last.errors.iter().all(|e| e.ends_with("ไม่มีสิทธิ์")) && !fsys::is_root() {
                    self.no_permission("งานนี้");
                } else {
                    self.asking = Some(Ask::Nothing);
                    let list = j.last.errors.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
                    let more = if j.last.errors.len() > 8 { format!("\nและอีก {} รายการ", j.last.errors.len() - 8) } else { String::new() };
                    self.live.dialog = Some(Dialog::alert("ทำไม่ได้บางรายการ", &format!("{list}{more}"), "ตกลง"));
                    self.say(j.last.doing.clone());
                }
                dirty = true;
            }
            self.status();
        }
        // a picture's small copies
        let mut got = vec![];
        if let Some(rx) = &self.thumb_rx {
            while let Ok(t) = rx.try_recv() {
                got.push(t);
            }
        }
        if !got.is_empty() {
            if self.thumbs.len() > 1000 {
                self.thumbs.clear();
                self.asked.clear();
            }
            for (p, t, dims, pic) in got {
                self.thumbs.insert(p, (t, dims, pic));
            }
            let px = self.picture_px();
            let lid = list_id(self.pane);
            if let Some(l) = self.live.lists.get_mut(lid) {
                for r in l.rows.iter_mut() {
                    if let Some(t) = self.thumbs.get(Path::new(&r.id)).filter(|_| px >= 36) {
                        if r.picture.as_ref() != Some(&t.2) {
                            r.picture = Some(t.2.clone());
                        }
                    }
                }
            }
            self.details();
            dirty = true;
        }
        // a search's names
        if let Some((rx, _)) = &self.searching {
            if let Ok(found) = rx.try_recv() {
                self.searching = None;
                self.entries = found;
                fsys::sort(&mut self.entries, self.sort.0, self.sort.1);
                self.rows();
                dirty = true;
            }
        }
        // a pause after typing in the search box: search
        if self.typed.is_some_and(|t| t.elapsed() > Duration::from_millis(350)) {
            self.typed = None;
            self.search_now();
            dirty = true;
        }
        // the folder changed (another program wrote there): read again, each second and a half
        if self.watch.1.elapsed() > Duration::from_millis(1500) && self.job.is_none() {
            self.watch.1 = Instant::now();
            if self.dir_time() != self.watch.0 && !matches!(self.at(), Loc::Search(..)) {
                self.read();
                dirty = true;
            }
        }
        // the Server's shares changed (แชร์โฟลเดอร์นี้, after the owner's password): the side again
        // (and the office's shares came or went: signed in, out, or the Server's list changed)
        let office = format!("{}/{}.shares", fsys::OFFICE_TOP, self.login);
        let shares_time = [fsys::SHARES_FILE, office.as_str()].iter().filter_map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).max();
        if self.watch.1.elapsed().as_millis() < 20 && shares_time != self.shares_time {
            self.shares_time = shares_time;
            self.side_rows();
            dirty = true;
        }
        // ตัวเลือก changed in its window (or another ไฟล์): taken
        if self.watch.1.elapsed().as_millis() < 20 && Settings::time(&self.home) != self.settings_time {
            self.take_settings();
            self.rows();
            dirty = true;
        }
        if self.said.as_ref().is_some_and(|s| s.1.elapsed() > Duration::from_secs(6)) {
            self.said = None;
            self.status();
            dirty = true;
        }
        dirty
    }
}

/// A control not to be used now, or again.
fn set_off(live: &mut Live, id: &str, off: bool) {
    if off {
        live.off.insert(id.into());
    } else {
        live.off.remove(id);
    }
}

/// A button lit (checked) or not.
fn set(live: &mut Live, id: &str, on: bool) {
    if on {
        live.checked.insert(id.into());
    } else {
        live.checked.remove(id);
    }
}

/// The parts of a path as people read them, each with where it goes: under the home, from its
/// name; in the office's shares, from ออฟฟิศ and the share's shown name; on a USB stick, from its
/// name; else from the top of the disk, which has no word of its own (เครื่องนี้ comes before it).
pub fn crumbs(home: &Path, p: &Path) -> Vec<(String, PathBuf)> {
    let shown = |login: &str| -> Vec<(String, String)> {
        std::fs::read_to_string(format!("{}/{login}.shares", fsys::OFFICE_TOP)).unwrap_or_default().lines().filter_map(|l| l.split_once('\t')).map(|(n, d)| (n.to_string(), d.trim().to_string())).collect()
    };
    crumbs_with(home, p, &shown)
}

/// [`crumbs`], with the office's shown names given by `shown(login)` (`name`, `shown name`).
pub fn crumbs_with(home: &Path, p: &Path, shown: &dyn Fn(&str) -> Vec<(String, String)>) -> Vec<(String, PathBuf)> {
    let name = |q: &Path| q.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let office = Path::new(fsys::OFFICE_TOP);
    let (mut out, base) = if let Some(login) = p.strip_prefix(office).ok().and_then(|r| r.components().next()).map(|c| c.as_os_str().to_string_lossy().into_owned()) {
        // /run/phai-office/LOGIN/SHARE/...: ออฟฟิศ, then the share as the Server names it
        let top = office.join(&login);
        let parts: Vec<_> = p.strip_prefix(&top).unwrap_or(Path::new("")).components().collect();
        let mut out = vec![("ออฟฟิศ".to_string(), top.clone())];
        if let Some(first) = parts.first() {
            let n = first.as_os_str().to_string_lossy().into_owned();
            let words = shown(&login).into_iter().find(|(k, d)| *k == n && !d.is_empty()).map(|(_, d)| d).unwrap_or_else(|| n.clone());
            out.push((words, top.join(&n)));
        }
        let rest: PathBuf = parts.iter().skip(1).collect();
        (out, rest)
    } else if let Ok(rest) = p.strip_prefix(home) {
        (vec![(name(home), home.to_path_buf())], rest.to_path_buf())
    } else if let Some(m) = ["/media", "/run/media", "/mnt"].iter().find(|m| p.starts_with(m)) {
        // /media/PERSON/LABEL: the stick's name first
        let parts: Vec<_> = p.strip_prefix(m).unwrap_or(p).components().collect();
        let skip = if *m == "/mnt" { 1 } else { 2 }.min(parts.len());
        let root: PathBuf = Path::new(m).join(parts[..skip].iter().collect::<PathBuf>());
        let rest: PathBuf = parts[skip..].iter().collect();
        (vec![(name(&root), root)], rest)
    } else {
        (vec![(fsys::SYSTEM_DISK.to_string(), PathBuf::from("/"))], p.strip_prefix("/").unwrap_or(p).to_path_buf())
    };
    let mut at = out[0].1.clone();
    let root = at == Path::new("/");
    for c in base.components() {
        at = at.join(c);
        // a folder of kind at the top of the home by its Thai name (Documents is เอกสาร)
        // and the system disk's top by its (ผู้ใช้, โปรแกรม...)
        let words = fsys::shown_name(home, &at).map(str::to_string).unwrap_or_else(|| c.as_os_str().to_string_lossy().into_owned());
        out.push((words, at.clone()));
    }
    if root {
        out.remove(0);
    }
    out
}

/// The thumbnail thread: each picture read and made small (at most `px` on its longer side), sent
/// back with its own size; a file too large or not a picture it can read is passed over.
fn thumbnails(rx: Receiver<(PathBuf, usize)>, tx: Sender<Thumb>) {
    for (p, px) in rx {
        let Ok(m) = std::fs::metadata(&p) else { continue };
        if m.len() > 64 << 20 {
            continue;
        }
        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        let Ok(bytes) = std::fs::read(&p) else { continue };
        let Ok(img) = phai_image::decode(&bytes) else { continue };
        let dims = (img.width, img.height);
        let k = (px as f32 / img.width.max(img.height).max(1) as f32).min(1.0);
        let (w, h) = (((img.width as f32 * k).round() as usize).max(1), ((img.height as f32 * k).round() as usize).max(1));
        let small = if (w, h) == dims { img } else { phai_image::resize(&img, w, h) };
        if tx.send((p, t, dims, Picture::new(small.width, small.height, small.rgba))).is_err() {
            return;
        }
    }
}

impl FilesEvents for Files {
    fn back(&mut self, _sender: &Control) {
        let t = &mut self.tabs[self.shown];
        if let Some(loc) = t.back.pop() {
            let was = std::mem::replace(&mut t.at, loc);
            t.forward.push(was);
            self.read();
        }
    }

    fn forward(&mut self, _sender: &Control) {
        let t = &mut self.tabs[self.shown];
        if let Some(loc) = t.forward.pop() {
            let was = std::mem::replace(&mut t.at, loc);
            t.back.push(was);
            self.read();
        }
    }

    fn up(&mut self, _sender: &Control) {
        // one step back along the path bar's way: from a folder another person opened, to them; from
        // them, to คนในเครื่อง; never into their home, which this person may not open
        let way: Option<Loc> = match self.at().clone() {
            Loc::Person(_) => Some(Loc::People),
            Loc::People => Some(Loc::Machine),
            Loc::Dir(d) => self.through_people(&d).filter(|(_, top)| *top == d).map(|(h, _)| Loc::Person(h)),
            _ => None,
        };
        if let Some(to) = way {
            let here = self.dir().map(Path::to_path_buf);
            self.go(to);
            if let Some(h) = here {
                self.choose_path(&h);
            }
            return;
        }
        let here = self.dir().map(Path::to_path_buf);
        if let Some(parent) = here.as_deref().and_then(Path::parent).map(Path::to_path_buf) {
            self.go(Loc::Dir(parent));
            if let Some(h) = here {
                self.choose_path(&h);
            }
        }
    }

    fn refresh(&mut self, _sender: &Control) {
        self.read();
    }

    fn new_menu(&mut self, _sender: &Control) {
        self.menu_under("new", "new");
    }

    fn cut(&mut self, _sender: &Control) {
        self.copy_or_cut(true);
    }

    fn copy(&mut self, _sender: &Control) {
        self.copy_or_cut(false);
    }

    fn paste(&mut self, _sender: &Control) {
        self.paste_here();
    }

    fn rename(&mut self, _sender: &Control) {
        self.rename_chosen();
    }

    fn share(&mut self, _sender: &Control) {
        // no sharing service on Phai Desktop yet: say where the file is, to send it by hand
        let chosen = self.chosen();
        let what = match chosen.as_slice() {
            [] => return self.say("เลือกไฟล์ที่จะแชร์ก่อน".into()),
            [one] => one.display().to_string(),
            many => format!("{} รายการ", many.len()),
        };
        self.asking = Some(Ask::Nothing);
        self.live.dialog = Some(Dialog::alert("แชร์", &format!("การแชร์ผ่านเครือข่ายจะมากับเซิร์ฟเวอร์ไผ่ ตอนนี้คัดลอกลงแฟลชไดรฟ์ได้: {what}"), "ตกลง"));
    }

    fn delete(&mut self, _sender: &Control) {
        let (shift, _) = phai_ui::drawn::mods();
        self.delete_chosen(shift);
    }

    fn sort_menu(&mut self, _sender: &Control) {
        self.menu_under("sort", "sort");
    }

    fn view_menu(&mut self, _sender: &Control) {
        self.menu_under("view", "view");
    }

    fn more_menu(&mut self, _sender: &Control) {
        self.menu_under("more", "more");
    }

    fn pane(&mut self, _sender: &Control) {
        self.command("pane");
    }

    fn open(&mut self, _sender: &Control) {
        self.open_chosen();
    }

    fn as_list(&mut self, _sender: &Control) {
        self.set_view(View::Details);
    }

    fn as_icons(&mut self, _sender: &Control) {
        self.set_view(View::Icons(96));
    }
}

impl Program for Files {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }

    /// The mouse's side buttons (and a keyboard's browser keys): back and forward through the
    /// folders, as the buttons at the top do. The rest are not ไฟล์ไผ่'s (false: nothing done).
    fn app_command(&mut self, c: phai_ui::drawn::AppCommand) -> bool {
        use phai_ui::drawn::AppCommand::*;
        let t = &self.tabs[self.shown];
        let can = match c {
            Back => !t.back.is_empty(),
            Forward => !t.forward.is_empty(),
            _ => false,
        };
        if can {
            let me = &FORM.controls[0];
            if c == Back {
                FilesEvents::back(self, me)
            } else {
                FilesEvents::forward(self, me)
            }
        }
        can
    }

    fn menu_named(&self, name: &str) -> Option<Vec<MenuItem>> {
        menu_named(name, false)
    }

    fn menu(&mut self, id: &str) {
        let id = plain(id).to_string();
        self.command(&id);
    }

    fn chose(&mut self, id: &str, index: usize) {
        if id == "places" {
            match self.side.get(index).cloned() {
                Some(Side::Go(loc)) => self.go(loc),
                _ => {}
            }
            return;
        }
        if id == list_id(self.pane) {
            self.status();
            self.details();
            // ตัวเลือก: one click opens, as a link
            if self.settings.single_click && !phai_ui::drawn::mods().0 && !phai_ui::drawn::mods().1 {
                self.open_chosen();
            }
        }
    }

    fn selection(&mut self, id: &str) {
        if id == list_id(self.pane) {
            self.status();
            self.details();
        }
    }

    fn open_row(&mut self, id: &str, _index: usize) {
        if id == list_id(self.pane) {
            self.open_chosen();
        }
    }

    fn list_part(&mut self, id: &str, hit: ListHit) {
        match hit {
            // a details view's header: sort by it; again, the other way
            ListHit::Head(k) if id == list_id(self.pane) => {
                let skip = 1 + self.place_column().is_some() as usize;
                let by = match k {
                    0 => SortBy::Name,
                    k if k >= skip => match self.columns_shown().get(k - skip) {
                        Some(&c) => COLUMNS[c].3,
                        None => return,
                    },
                    _ => return,
                };
                let desc = if self.sort.0 == by { !self.sort.1 } else { matches!(by, SortBy::Date | SortBy::Size | SortBy::Made) };
                self.set_sort(by, desc);
            }
            // a USB stick's ⏏
            ListHit::Action(i) if id == "places" => {
                if let Some(Side::Go(Loc::Dir(p))) = self.side.get(i).cloned() {
                    let ok = std::process::Command::new("umount").arg(&p).status().is_ok_and(|s| s.success());
                    if ok {
                        self.say(format!("ถอด {} ได้อย่างปลอดภัยแล้ว", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                        if self.dir().is_some_and(|d| d.starts_with(&p)) {
                            self.go(Loc::Dir(self.home.clone()));
                        }
                    } else {
                        self.asking = Some(Ask::Nothing);
                        self.live.dialog = Some(Dialog::alert("ถอดแฟลชไดรฟ์", "กดปุ่ม ⏏ ถอด บนแถบด้านบนของจอ แล้วรอให้ขึ้นว่าถอดได้อย่างปลอดภัย", "ตกลง"));
                    }
                    self.side_rows();
                }
            }
            _ => {}
        }
    }

    fn crumb(&mut self, _id: &str, index: usize) {
        let to = match self.at().clone() {
            // the first is เครื่องนี้ (path_words)
            Loc::Dir(d) | Loc::Search(d, _) => self.way(&d).get(index).map(|w| w.1.clone()),
            Loc::People | Loc::Person(_) if index == 0 => Some(Loc::Machine),
            Loc::Person(_) if index == 1 => Some(Loc::People),
            Loc::Trash | Loc::Machine | Loc::People | Loc::Person(_) => None,
        };
        if let Some(loc) = to {
            self.go(loc);
        }
    }

    fn context(&mut self, on: Option<&str>, x: i32, y: i32) -> bool {
        let files = list_id(self.pane);
        // the right button on a details view's header: which columns are shown (Explorer's)
        if on == Some(files) && self.view == View::Details && FORM.rect(self.area, files).is_some_and(|r| y < r.y + phai_surface::list::HEAD_H) {
            self.menu_at("columns", x, y);
            return true;
        }
        if on == Some(files) {
            let any = !self.list().selected().is_empty();
            let name = match (self.at(), any) {
                (Loc::Trash, true) => "trashed",
                (_, true) => "item",
                _ => "back",
            };
            self.menu_at(name, x, y);
            self.status();
            self.details();
            return true;
        }
        if on == Some("places") {
            return false;
        }
        false
    }

    fn tab(&mut self, _id: &str, hit: phai_surface::TabHit) {
        use phai_surface::TabHit as T;
        match hit {
            T::Show(i) if i < self.tabs.len() => {
                self.shown = i;
                self.list_mut().choose_none();
                self.read();
            }
            T::Close(i) if i < self.tabs.len() => self.close_tab(i),
            T::New => self.new_tab(Loc::Dir(self.home.clone())),
            _ => {}
        }
    }

    fn typed(&mut self, id: &str) {
        if id == "find" {
            self.typed = Some(Instant::now());
        }
    }

    fn key(&mut self, k: phai_ui::drawn::Key) {
        use phai_ui::drawn::Key as K;
        let (shift, _) = phai_ui::drawn::mods();
        // the path typed: Enter goes there, Escape gives it back
        if self.live.focus.as_deref() == Some("path") {
            match k {
                K::Enter => {
                    let typed = self.live.edits.get("path").map(|e| e.text.trim().to_string()).unwrap_or_default();
                    // ~ is home; C:\Users\... is taken as Windows writes it (hands used to Windows), shown back
                    // as the place really is
                    let drives = fsys::drives(&std::fs::read_to_string("/proc/mounts").unwrap_or_default());
                    let p = if let Some(rest) = typed.strip_prefix('~') {
                        self.home.join(rest.trim_start_matches('/'))
                    } else if let Some(w) = fsys::windows_path(&typed, &drives, &self.home) {
                        w
                    } else if typed == MACHINE {
                        self.live.focus = Some(list_id(self.pane).into());
                        self.go(Loc::Machine);
                        self.path_words();
                        return;
                    } else {
                        PathBuf::from(&typed)
                    };
                    self.live.focus = Some(list_id(self.pane).into());
                    if p.is_dir() {
                        self.go(Loc::Dir(p));
                    } else if p.is_file() {
                        self.open_file(&p);
                    } else {
                        self.say(format!("ไม่พบ “{typed}”"));
                    }
                    self.path_words();
                }
                K::Escape => {
                    self.live.focus = Some(list_id(self.pane).into());
                    self.path_words();
                }
                _ => {}
            }
            return;
        }
        if self.live.focus.as_deref() == Some("find") {
            match k {
                K::Enter => {
                    self.typed = None;
                    self.search_now();
                }
                K::Escape => {
                    self.live.edits.insert("find".into(), Edit::default());
                    self.live.focus = Some(list_id(self.pane).into());
                    self.typed = None;
                    self.search_now();
                }
                _ => {}
            }
            return;
        }
        match k {
            K::Enter => self.open_chosen(),
            K::Backspace => <Files as FilesEvents>::back(self, &FORM.controls[0]),
            K::Delete => self.delete_chosen(shift),
            K::Escape => {
                if let Some(j) = &self.job {
                    j.stop.store(true, Ordering::Relaxed);
                    self.say("กำลังหยุด…".into());
                } else {
                    self.list_mut().choose_none();
                    self.status();
                    self.details();
                }
            }
            K::F(2) => self.rename_chosen(),
            K::F(5) => self.read(),
            K::Ctrl('c', false) => self.copy_or_cut(false),
            K::Ctrl('x', false) => self.copy_or_cut(true),
            K::Ctrl('v', false) => self.paste_here(),
            K::Ctrl('z', false) => self.undo_last(),
            K::Ctrl('n', true) => self.new_folder(),
            K::Ctrl('h', false) => self.command("show_hidden"),
            K::Ctrl('t', false) => self.new_tab(Loc::Dir(self.home.clone())),
            K::Ctrl('w', false) => self.close_tab(self.shown),
            K::Ctrl('l', false) | K::F(4) => self.focus_path(),
            K::Ctrl('f' | 'e', false) | K::F(3) => {
                self.live.focus = Some("find".into());
                if let Some(e) = self.live.edits.get_mut("find") {
                    e.select_all();
                }
            }
            K::Ctrl(c @ '1'..='8', true) => {
                let v = VIEWS[(c as u8 - b'1') as usize].1;
                self.set_view(v);
            }
            K::Ctrl('n', false) => {
                if let (Ok(me), Some(d)) = (std::env::current_exe(), self.dir()) {
                    let _ = std::process::Command::new(me).arg(d).spawn();
                }
            }
            _ => {}
        }
    }

    fn dialog(&mut self, id: &str, typed: Option<String>) {
        let Some(ask) = self.asking.take() else { return };
        match ask {
            Ask::Rename(p) if id == "ok" => {
                let new = typed.unwrap_or_default().trim().to_string();
                let old = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if new == old {
                    return;
                }
                if let Err(why) = fsys::check_name(&new) {
                    self.asking = Some(Ask::Nothing);
                    self.live.dialog = Some(Dialog::alert("เปลี่ยนชื่อไม่ได้", why, "ตกลง"));
                    return;
                }
                let to = p.with_file_name(&new);
                if std::fs::symlink_metadata(&to).is_ok() {
                    self.asking = Some(Ask::Nothing);
                    self.live.dialog = Some(Dialog::alert("เปลี่ยนชื่อไม่ได้", &format!("มี “{new}” อยู่ที่นี่แล้ว"), "ตกลง"));
                    return;
                }
                match std::fs::rename(&p, &to) {
                    Ok(()) => {
                        // a folder just made and named: undone as the folder made (to the trash)
                        match self.undo.last_mut() {
                            Some(Undo::Made(v)) if v.len() == 1 && v[0] == p => v[0] = to.clone(),
                            _ => self.remember(Undo::Rename(to.clone(), p.clone())),
                        }
                        self.read();
                        self.choose_path(&to);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => self.no_permission("เปลี่ยนชื่อ"),
                    Err(e) => self.say(format!("เปลี่ยนชื่อไม่ได้: {}", fsys::thai_error(&e))),
                }
            }
            Ask::Delete(files) if id == "ok" => self.start(Job::Delete { from: files }, Clash::KeepBoth),
            Ask::Trash(files) if id == "ok" => self.start(Job::Trash { from: files, trash: self.trash() }, Clash::KeepBoth),
            Ask::Admin(d) if id == "ok" => self.ask_owner(&["files", &d.to_string_lossy()], OwnerJob::Keeper, "รอรหัสผ่านของเจ้าของเครื่อง".into()),
            Ask::EmptyTrash if id == "ok" => {
                let t = self.trash();
                let files: Vec<PathBuf> = fsys::trash_list(&t).into_iter().flat_map(|x| [x.entry.path, x.info]).collect();
                self.start(Job::Delete { from: files }, Clash::KeepBoth);
            }
            Ask::Clash(job) => {
                let clash = match id {
                    "replace" => Clash::Replace,
                    "both" => Clash::KeepBoth,
                    _ => Clash::Skip,
                };
                self.start(job, clash);
            }
            _ => {}
        }
    }

    fn paint(&mut self, _p: &mut dyn phai_surface::Painter, area: Rect) {
        self.area = area;
        self.thumbs_in_view();
    }

    fn busy(&self) -> bool {
        self.job.is_some() || self.searching.is_some()
    }

    fn tick(&mut self) -> bool {
        let got = self.owner.as_mut().map(|a| a.answers()).unwrap_or_default();
        let heard = !got.is_empty();
        for a in got {
            self.heard(a);
        }
        self.news() | heard
    }

    fn order(&mut self) -> Option<Order> {
        self.order.take()
    }

    /// Explorer's keys with Alt (the owner, 2026-12-15: "อยากได้ shortcut หรือกดปุ่มต่างๆ เหมือน windows เลย"):
    /// Alt+Enter คุณสมบัติ, Alt+← → back and forward, Alt+↑ up a folder, Alt+D the address.
    fn alt(&mut self, a: phai_ui::drawn::Alt) {
        use phai_ui::drawn::{Alt, Key as K};
        let Alt::With(k, false, false) = a else { return };
        match k {
            K::Enter => self.properties(),
            K::Left => <Files as FilesEvents>::back(self, &FORM.controls[0]),
            K::Right => <Files as FilesEvents>::forward(self, &FORM.controls[0]),
            K::Up => <Files as FilesEvents>::up(self, &FORM.controls[0]),
            K::Char('d') => self.focus_path(),
            _ => {}
        }
    }

    fn closing(&mut self) {
        if let Some(j) = &self.job {
            // a copy left running goes on? no: it stops, each half file removed
            j.stop.store(true, Ordering::Relaxed);
        }
    }

    fn title(&self) -> Option<String> {
        let t = self.title_words();
        Some(if fsys::is_root() { format!("{t} (ผู้ดูแลเครื่อง)") } else { t })
    }
}

impl Files {
    fn title_words(&self) -> String {
        self.title_plain().unwrap_or_else(|| "ไฟล์ไผ่ · Phai Files".into())
    }

    fn title_plain(&self) -> Option<String> {
        if self.settings.full_path {
            if let Some(d) = self.dir() {
                return Some(d.display().to_string());
            }
        }
        Some(self.loc_words(self.at()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phai-files-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// What the owner answered a share is said in words, the folder read again when it was done;
    /// a cancel says so and asks nothing more.
    #[test]
    fn the_owner_s_answer_is_said() {
        let d = tmp("owner");
        let mut f = Files::open(d.clone(), Loc::Dir(d.clone()));
        f.owner_job = Some(OwnerJob::Share { on: true, name: "งาน".into() });
        f.heard(OwnerAnswer::Yes);
        assert_eq!(f.said.as_ref().unwrap().0, "กำลังแชร์โฟลเดอร์ งาน…");
        assert!(f.owner_job.is_some(), "still waiting for its end");
        f.heard(OwnerAnswer::Done(true));
        assert_eq!(f.said.as_ref().unwrap().0, "แชร์โฟลเดอร์ งาน แล้ว");
        assert!(f.owner_job.is_none());
        f.owner_job = Some(OwnerJob::Share { on: false, name: "งาน".into() });
        f.heard(OwnerAnswer::Done(false));
        assert_eq!(f.said.as_ref().unwrap().0, "เลิกแชร์โฟลเดอร์ งาน ไม่สำเร็จ");
        f.owner_job = Some(OwnerJob::Keeper);
        f.heard(OwnerAnswer::No);
        assert!(f.said.as_ref().unwrap().0.starts_with("ยกเลิกแล้ว"));
        assert!(f.owner_job.is_none());
        f.heard(OwnerAnswer::Yes);
        assert!(f.said.as_ref().unwrap().0.starts_with("ยกเลิกแล้ว"), "nothing asked: nothing said");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn wait(f: &mut Files) {
        while f.job.is_some() {
            std::thread::sleep(Duration::from_millis(20));
            f.news();
        }
    }

    /// เลิกทำ, as Explorer's Undo: a rename named back, a new folder to the trash, a move moved
    /// back, a thing thrown away brought back; with nothing left, nothing.
    #[test]
    fn undo_as_explorer() {
        let home = tmp("undo");
        let a = home.join("ก");
        let b = home.join("ข");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("x.txt"), b"x").unwrap();
        let mut f = Files::open(home.clone(), Loc::Dir(a.clone()));
        // a rename
        f.asking = Some(Ask::Rename(a.join("x.txt")));
        f.dialog("ok", Some("y.txt".into()));
        assert!(a.join("y.txt").exists());
        f.undo_last();
        assert!(a.join("x.txt").exists() && !a.join("y.txt").exists(), "named back");
        // a new folder (named as it was made): to the trash
        f.new_folder();
        f.dialog("ok", Some("งาน".into()));
        assert!(a.join("งาน").is_dir());
        f.undo_last();
        wait(&mut f);
        assert!(!a.join("งาน").exists(), "the folder made is gone (to the trash)");
        // a move to ข, undone
        f.clip = Some((true, vec![a.join("x.txt")]));
        f.go(Loc::Dir(b.clone()));
        f.paste_here();
        wait(&mut f);
        assert!(b.join("x.txt").exists());
        f.undo_last();
        wait(&mut f);
        assert!(a.join("x.txt").exists() && !b.join("x.txt").exists(), "moved back");
        // thrown away, brought back
        f.go(Loc::Dir(a.clone()));
        let i = f.list().rows.iter().position(|r| r.words == "x.txt").unwrap();
        f.list_mut().click(i, false, false);
        f.command("delete");
        wait(&mut f);
        assert!(!a.join("x.txt").exists());
        f.undo_last();
        wait(&mut f);
        assert!(a.join("x.txt").exists(), "back from the trash");
        f.undo_last();
        assert!(f.said.as_ref().is_some_and(|s| s.0 == "ไม่มีอะไรให้เลิกทำ") || f.undo.is_empty());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_path_in_parts() {
        let home = Path::new("/home/phai");
        let c = crumbs(home, Path::new("/home/phai/เอกสาร/งานประชุม"));
        assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["phai", "เอกสาร", "งานประชุม"]);
        assert_eq!(c[1].1, PathBuf::from("/home/phai/เอกสาร"));
        let c = crumbs(home, Path::new("/media/phai/PHAITEST/รูป"));
        assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["PHAITEST", "รูป"]);
        let c = crumbs(home, Path::new("/etc/apk"));
        assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["etc", "apk"], "the disk's top has no word: เครื่องนี้ › etc › apk");
        assert_eq!(c[0].1, PathBuf::from("/etc"));
        assert!(crumbs(home, Path::new("/")).is_empty());
        // the office's shares: ออฟฟิศ, the share's shown name, then its folders
        let shown = |l: &str| if l == "somchai" { vec![("docs".to_string(), "เอกสารของออฟฟิศ".to_string())] } else { vec![] };
        let c = crumbs_with(home, Path::new("/run/phai-office/somchai/docs/ปี 2569/งาน"), &shown);
        assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["ออฟฟิศ", "เอกสารของออฟฟิศ", "ปี 2569", "งาน"]);
        assert_eq!(c[1].1, Path::new("/run/phai-office/somchai").join("docs"));
        let c = crumbs_with(home, Path::new("/run/phai-office/somchai/sales"), &shown);
        assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["ออฟฟิศ", "sales"], "no shown name: its own");
        let c = crumbs_with(home, Path::new("/run/phai-office/somchai"), &shown);
        assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["ออฟฟิศ"]);
    }

    /// The window as a person uses it: a folder read, a view chosen, a folder made and named, the
    /// files copied and pasted, one to the trash and back, the pane closed and opened.
    /// The mouse's side buttons go back and forward as the buttons at the top do; with nowhere to
    /// go, or a command not ไฟล์ไผ่'s, nothing happens (false, so nothing is drawn again).
    #[test]
    fn the_side_buttons_go_back_and_forward() {
        use phai_ui::drawn::AppCommand::*;
        let home = tmp("side");
        let docs = home.join("เอกสาร");
        std::fs::create_dir_all(&docs).unwrap();
        let mut f = Files::open(home.clone(), Loc::Dir(home.clone()));
        assert!(!f.app_command(Back), "nowhere to go back");
        f.go(Loc::Dir(docs.clone()));
        assert!(f.app_command(Back));
        assert_eq!(f.dir(), Some(home.as_path()));
        assert!(f.app_command(Forward));
        assert_eq!(f.dir(), Some(docs.as_path()));
        assert!(!f.app_command(Forward), "nowhere further");
        assert!(!f.app_command(PlayPause), "not ไฟล์ไผ่'s");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_person_s_afternoon() {
        let home = tmp("home");
        let docs = home.join("เอกสาร");
        std::fs::create_dir(&docs).unwrap();
        std::fs::write(docs.join("ข.txt"), b"two").unwrap();
        std::fs::write(docs.join("ก.txt"), b"one").unwrap();
        let mut f = Files::open(home.clone(), Loc::Dir(docs.clone()));
        let names: Vec<String> = f.list().rows.iter().map(|r| r.words.clone()).collect();
        assert_eq!(names, vec!["ก.txt", "ข.txt"]);
        assert!(f.live.off.contains("cut") && f.live.off.contains("paste") && f.live.off.contains("back"), "nothing chosen, nothing to paste, nowhere to go back: quiet ({:?})", f.live.off);
        assert_eq!(f.live.crumbs["path"], vec![MACHINE.to_string(), "phai-files-ui-home-".to_string() + &std::process::id().to_string(), "เอกสาร".into()], "เครื่องนี้ first, then the way in");
        assert!(f.live.lists["places"].rows.iter().any(|r| r.words == "เอกสาร"), "the person's folder on the side");
        // the views
        f.command("v_details");
        assert_eq!(f.list().view, View::Details);
        assert_eq!(f.list().columns.len(), 4);
        f.list_part(list_id(f.pane), ListHit::Head(3));
        assert_eq!(f.sort, (SortBy::Size, true), "a click on ขนาด: the largest first");
        // the header's right button: เจ้าของ and วันที่สร้าง shown, ชนิด taken away, in COLUMNS' order
        f.command("c_owner");
        f.command("c_made");
        f.command("c_kind");
        let words: Vec<&str> = f.list().columns.iter().map(|c| c.words.as_str()).collect();
        assert_eq!(words, ["ชื่อ", "วันที่แก้ไข", "ขนาด", "วันที่สร้าง", "เจ้าของ"]);
        assert_eq!(f.list().sort, Some((2, true)), "still sorted by ขนาด, now the third");
        f.list_part(list_id(f.pane), ListHit::Head(3));
        assert_eq!(f.sort, (SortBy::Made, true), "a click on วันที่สร้าง");
        assert_eq!(Settings::load(&f.home).columns, ["date", "size", "made", "owner"], "kept for every window");
        f.command("c_default");
        assert_eq!(f.list().columns.len(), 4);
        // a new folder, named
        f.new_folder();
        assert!(matches!(f.asking, Some(Ask::Rename(_))));
        f.live.dialog = None;
        f.dialog("ok", Some("งานประชุม".into()));
        assert!(docs.join("งานประชุม").is_dir());
        // ก.txt copied and pasted into งานประชุม
        f.command("v_content");
        let i = f.list().rows.iter().position(|r| r.words == "ก.txt").unwrap();
        f.list_mut().click(i, false, false);
        f.command("copy");
        f.go(Loc::Dir(docs.join("งานประชุม")));
        f.paste_here();
        while f.job.is_some() {
            std::thread::sleep(Duration::from_millis(20));
            f.news();
        }
        assert_eq!(std::fs::read(docs.join("งานประชุม/ก.txt")).unwrap(), b"one");
        assert_eq!(f.list().selected().len(), 1, "what was pasted is chosen");
        // to the trash and back
        f.command("delete");
        while f.job.is_some() {
            std::thread::sleep(Duration::from_millis(20));
            f.news();
        }
        assert!(!docs.join("งานประชุม/ก.txt").exists());
        f.go(Loc::Trash);
        assert_eq!(f.list().rows.len(), 1);
        f.list_mut().click(0, false, false);
        f.command("restore");
        while f.job.is_some() {
            std::thread::sleep(Duration::from_millis(20));
            f.news();
        }
        assert!(docs.join("งานประชุม/ก.txt").exists(), "back where it was");
        // ← goes back, the pane closes and the files keep their list
        <Files as FilesEvents>::back(&mut f, &FORM.controls[0]);
        assert_eq!(*f.at(), Loc::Dir(docs.join("งานประชุม")));
        let n = f.list().rows.len();
        assert!(f.live.hidden.contains("files") && !f.live.hidden.contains("files_wide"), "the details pane closed at first: the wide list");
        f.command("pane");
        assert!(!f.live.hidden.contains("files") && f.live.hidden.contains("files_wide"));
        assert_eq!(f.list().rows.len(), n, "the same rows in the narrow list");
        f.command("pane");
        assert!(f.live.hidden.contains("files"));
        std::fs::remove_dir_all(&home).unwrap();
    }
}

