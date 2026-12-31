//! เพลงไผ่'s window: what its controls do. The form is music.phf (Studio writes music_ui.rs); this
//! gives it its data and answers its events, never lays out or paints.
//!
//! The pages: เพลงทั้งหมด (songs in columns, sorted by a column or the sort box), อัลบั้ม (covers in a
//! grid, or a list), ศิลปิน, โฟลเดอร์ (each opens to its songs; ← goes back), คิวที่จะเล่น, เพลย์ลิสต์
//! (each opens to its songs) and ตั้งค่า. The search filters the page shown. The bar at the foot is the
//! song playing; the keys are Windows' players' (Ctrl+P, Ctrl+B, Ctrl+F, Ctrl+H, Ctrl+T, F7-F9...).
//!
//! What it must bear: the library is read by a thread and the window takes what it found between
//! frames (a view made again at most twice a second while it comes); a list of fifty thousand rows
//! is made in one pass and only the rows in view are drawn; covers are decoded by a thread of their
//! own, only for the albums in view, and at most [`ART_KEPT`] are kept. A song that cannot be
//! played is skipped with a word, and after [`MOST_FAILED`] in a row it stops; no sound device is
//! said once and the song waits.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use phai_surface::list::{Column, ListHit, Row, View};
use phai_surface::{Combo, Control, Dialog, Edit, Form, Live, Menu, MenuItem, Picture, Rect};
use phai_ui::drawn::{Key, Order, Pointer, Program};

use crate::library::{self, By, Found, Group, Library, SortBy, Song};
use crate::music_ui::{clicked, menu_named, MusicEvents, FORM};
use crate::player::{Event, Player};
use crate::playlist::{self, Playlist};
use crate::queue::{Queue, Repeat};
use crate::settings::{Leveling, Out, Settings};
use crate::tags;

/// Covers kept decoded (the albums in view and around them).
pub const ART_KEPT: usize = 400;
/// Songs that fail one after another before the player stops trying.
pub const MOST_FAILED: usize = 12;
/// The side of a cover in the album grid, and of the one in the bar (in the form's units; drawn
/// at twice that for fine screens).
const GRID_ART: i32 = 120;
const BAR_ART: usize = 144;

/// The pages.
#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Songs,
    Albums,
    Artists,
    Folders,
    Queue,
    Playlists,
    Settings,
    /// The songs of an album, an artist or a folder (its group's key and name).
    Group(By, String, String),
    /// The songs of a playlist (its file).
    Playlist(PathBuf),
}

impl Page {
    fn name(&self) -> &'static str {
        match self {
            Page::Songs => "songs",
            Page::Albums => "albums",
            Page::Artists => "artists",
            Page::Folders => "folders",
            Page::Queue => "queue",
            Page::Playlists => "playlists",
            Page::Settings => "settings",
            Page::Group(..) | Page::Playlist(_) => "songs",
        }
    }

    fn from_name(s: &str) -> Page {
        match s {
            "albums" => Page::Albums,
            "artists" => Page::Artists,
            "folders" => Page::Folders,
            "queue" => Page::Queue,
            "playlists" => Page::Playlists,
            "settings" => Page::Settings,
            _ => Page::Songs,
        }
    }

    fn nav(&self) -> &'static str {
        match self {
            Page::Songs => "nav_songs",
            Page::Albums | Page::Group(By::Album, ..) => "nav_albums",
            Page::Artists | Page::Group(By::Artist, ..) => "nav_artists",
            Page::Folders | Page::Group(By::Folder, ..) => "nav_folders",
            Page::Queue => "nav_queue",
            Page::Playlists | Page::Playlist(_) => "nav_playlists",
            Page::Settings => "nav_settings",
        }
    }

    /// Whether its rows are songs.
    fn of_songs(&self) -> bool {
        matches!(self, Page::Songs | Page::Queue | Page::Group(..) | Page::Playlist(_))
    }

    /// A page of songs in an order of its own (the queue, a playlist, an album's tracks): no sorting.
    fn own_order(&self) -> bool {
        matches!(self, Page::Queue | Page::Playlist(_) | Page::Group(By::Album, ..))
    }
}

/// What a row of the page's list is.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Song(PathBuf),
    /// A song of the queue: its place there.
    Queued(usize),
    Group(usize),
    List(usize),
}

/// What the open dialog is for.
#[derive(Debug, Clone)]
enum Ask {
    AddFolder,
    OpenPath,
    ImportPath,
    NewPlaylist(Vec<PathBuf>),
    Rename(PathBuf),
    Delete(PathBuf),
    Nothing,
}

/// What the file picker was opened for (Windows).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pick {
    Play,
    Import,
}

/// The song playing (or ready to, paused).
#[derive(Debug, Clone)]
struct Playing {
    id: u64,
    path: PathBuf,
    seconds: f64,
    /// Whether the player has it (false: shown, waiting for ▶ to begin at `at`: the song kept
    /// from last time).
    started: bool,
}

/// The library being read.
struct Scan {
    rx: Receiver<Found>,
    stop: Arc<AtomicBool>,
    looked: usize,
}

/// Covers decoded by a thread: asked by key, answered with the picture (none: it has none).
struct Art {
    tx: Sender<(String, PathBuf, usize)>,
    rx: Receiver<(String, Option<Picture>)>,
    kept: HashMap<String, Option<Picture>>,
    order: VecDeque<String>,
    asked: HashSet<String>,
}

impl Art {
    fn start() -> Art {
        let (tx, rx_req) = mpsc::channel::<(String, PathBuf, usize)>();
        let (tx_ans, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("phai-music covers".into()).spawn(move || {
            for (key, path, px) in rx_req {
                if tx_ans.send((key, cover(&path, px))).is_err() {
                    return;
                }
            }
        });
        Art { tx, rx, kept: HashMap::new(), order: VecDeque::new(), asked: HashSet::new() }
    }

    fn ask(&mut self, key: &str, path: &Path, px: usize) {
        if self.kept.contains_key(key) || self.asked.contains(key) {
            return;
        }
        self.asked.insert(key.to_string());
        let _ = self.tx.send((key.to_string(), path.to_path_buf(), px));
    }

    /// What came; true when something did.
    fn take(&mut self) -> bool {
        let mut any = false;
        while let Ok((k, p)) = self.rx.try_recv() {
            self.asked.remove(&k);
            self.put(k, p);
            any = true;
        }
        any
    }

    fn put(&mut self, k: String, p: Option<Picture>) {
        if self.kept.insert(k.clone(), p).is_none() {
            self.order.push_back(k);
        }
        while self.order.len() > ART_KEPT {
            if let Some(old) = self.order.pop_front() {
                self.kept.remove(&old);
            }
        }
    }
}

/// A song's cover made `px` square (its shape kept, centred): from the file, else a picture beside it.
pub fn cover(path: &Path, px: usize) -> Option<Picture> {
    let bytes = tags::art(path).or_else(|| tags::art_beside(path))?;
    let img = phai_image::decode(&bytes).ok()?;
    if img.width == 0 || img.height == 0 {
        return None;
    }
    let k = px as f32 / img.width.max(img.height) as f32;
    let (w, h) = (((img.width as f32 * k).round() as usize).max(1), ((img.height as f32 * k).round() as usize).max(1));
    let small = phai_image::resize(&img, w, h);
    Some(Picture::new(small.width, small.height, small.rgba))
}

/// Where the settings say the sound goes, for the player's thread (0 auto, 1 server, 2 card).
fn out_code(o: Out) -> u8 {
    match o {
        Out::Auto => 0,
        Out::Server => 1,
        Out::Card => 2,
    }
}

pub struct Music {
    live: Live,
    area: Rect,
    home: PathBuf,
    pub settings: Settings,
    pub lib: Library,
    scan: Option<Scan>,
    /// What the last scan could not read, and the folders it did not find.
    skipped: Vec<(PathBuf, String)>,
    missing: Vec<PathBuf>,
    scanned_at: Option<Instant>,
    pub page: Page,
    back: Vec<Page>,
    items: Vec<Item>,
    groups: Vec<Group>,
    /// The library's version the page was made from, and when.
    made: (u64, Option<Instant>),
    query: Vec<String>,
    typed_at: Option<Instant>,
    sort: (SortBy, bool),
    pub queue: Queue,
    /// On the person's bus: the keyboard's keys for songs come by it, whatever window is in front.
    keys: phai_dbus::media::Player,
    player: Option<Player>,
    out: Arc<AtomicU8>,
    playing: Option<Playing>,
    next_id: u64,
    paused: bool,
    /// Where the song is (seconds), as last heard from the player.
    at: f64,
    failed: usize,
    /// The slider held: its id.
    held: Option<&'static str>,
    playlists: Vec<Playlist>,
    pl_dir: PathBuf,
    art: Art,
    order: Option<Order>,
    asking: Option<Ask>,
    picking: Pick,
    /// A word in the count's place for a while (a song skipped, a playlist saved).
    note: Option<(String, Instant)>,
    device: String,
    /// The sound problem already said (said once, until the sound works again).
    no_sound: Option<String>,
    saved_at: Instant,
    /// Draw everything now, without threads (pictures, tests).
    pub still: bool,
}

impl Music {
    /// เพลงไผ่ for the person whose home is `home`: its settings, the library from its cache at
    /// once, a scan started, the last song ready.
    pub fn open(home: PathBuf) -> Music {
        let settings = Settings::load(&home);
        let pl_dir = playlist::folder(&home);
        let mut m = Music {
            live: Live::default(),
            area: Rect::new(0, 0, FORM.size[0], FORM.size[1]),
            home,
            page: Page::from_name(&settings.page),
            sort: (SortBy::from_name(&settings.sort).unwrap_or(SortBy::Artist), settings.desc),
            settings,
            lib: Library::default(),
            scan: None,
            skipped: Vec::new(),
            missing: Vec::new(),
            scanned_at: None,
            back: Vec::new(),
            items: Vec::new(),
            groups: Vec::new(),
            made: (u64::MAX, None),
            query: Vec::new(),
            typed_at: None,
            queue: Queue::new(seed()),
            keys: phai_dbus::media::Player::start("phaimusic", "เพลงไผ่ · Phai Music"),
            player: None,
            out: Arc::new(AtomicU8::new(0)),
            playing: None,
            next_id: 0,
            paused: true,
            at: 0.0,
            failed: 0,
            held: None,
            playlists: Vec::new(),
            pl_dir,
            art: Art::start(),
            order: None,
            asking: None,
            picking: Pick::Play,
            note: None,
            device: String::new(),
            no_sound: None,
            saved_at: Instant::now(),
            still: false,
        };
        m.out.store(out_code(m.settings.out), Ordering::SeqCst);
        m.live.css = crate::music_ui::sheet();
        m.live.edits.insert("find".into(), Edit::new(""));
        m.queue.shuffle = m.settings.shuffle;
        m.queue.repeat = m.settings.repeat;
        let cache = m.cache_file();
        for s in library::load_cache(&cache) {
            m.lib.put(s);
        }
        m.playlists = playlist::all(&m.pl_dir);
        m.resume_last();
        // the bar as it is with nothing kept: nothing playing, the volume where it was left
        m.now_playing();
        m.settings_controls();
        m.show();
        m
    }

    fn cache_file(&self) -> PathBuf {
        self.home.join(".cache/phai/music-library.tsv")
    }

    fn en(&self) -> bool {
        self.live.english()
    }

    /// Thai, or English when the window is.
    fn w(&self, th: &str, en: &str) -> String {
        if self.en() {
            en.into()
        } else {
            th.into()
        }
    }

    // ---- the library ----

    /// The folders read again (in the background; `still`: now, here).
    pub fn rescan(&mut self) {
        if let Some(s) = self.scan.take() {
            s.stop.store(true, Ordering::Relaxed);
        }
        let known: HashMap<PathBuf, (u64, u64)> = self.lib.songs.iter().map(|s| (s.path.clone(), (s.size, s.mtime))).collect();
        let folders = self.settings.folders.clone();
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        if self.still {
            library::scan(&folders, known, tx, stop.clone());
            self.scan = Some(Scan { rx, stop, looked: 0 });
            self.take_found();
            return;
        }
        let s2 = stop.clone();
        let _ = std::thread::Builder::new().name("phai-music library".into()).spawn(move || library::scan(&folders, known, tx, s2));
        self.scan = Some(Scan { rx, stop, looked: 0 });
        self.show();
    }

    /// What the scan found since last time; true when anything came.
    fn take_found(&mut self) -> bool {
        let Some(scan) = &mut self.scan else { return false };
        let mut any = false;
        let mut done = None;
        // at most a few batches a frame: the window keeps answering while fifty thousand come
        for _ in 0..8 {
            match scan.rx.try_recv() {
                Ok(Found::Songs(v)) => {
                    v.into_iter().for_each(|s| self.lib.put(s));
                    any = true;
                }
                Ok(Found::Walking(n)) => {
                    scan.looked = n;
                    any = true;
                }
                Ok(Found::Skipped(v)) => self.skipped = v,
                Ok(Found::Done { seen, missing }) => {
                    done = Some((seen, missing));
                    break;
                }
                Err(_) => break,
            }
        }
        if let Some((seen, missing)) = done {
            self.scan = None;
            self.lib.keep_only(&seen);
            self.missing = missing;
            self.scanned_at = Some(Instant::now());
            let _ = library::save_cache(&self.cache_file(), &self.lib.songs);
            self.settings_controls();
            any = true;
        }
        if any {
            self.show_soon();
        }
        any
    }

    // ---- the page ----

    /// The page made again when the library changed (at most twice a second while it comes).
    fn show_soon(&mut self) {
        let due = self.made.1.is_none_or(|t| t.elapsed() > Duration::from_millis(500)) || self.scan.is_none();
        if due && self.made.0 != self.lib.version {
            self.show();
        } else {
            self.counts();
        }
    }

    fn go(&mut self, page: Page) {
        if page != self.page {
            let old = std::mem::replace(&mut self.page, page);
            if matches!(self.page, Page::Group(..) | Page::Playlist(_)) {
                self.back.push(old);
            } else {
                self.back.clear();
            }
            if let Some(l) = self.live.lists.get_mut("list") {
                l.top = 0;
                l.chosen = None;
                l.marked.clear();
            }
        }
        if !matches!(self.page, Page::Group(..) | Page::Playlist(_)) {
            self.settings.page = self.page.name().into();
        }
        self.show();
    }

    /// The page shown as it is now: which controls, its heading, its rows.
    pub fn show(&mut self) {
        self.made = (self.lib.version, Some(Instant::now()));
        let page = self.page.clone();
        for n in ["nav_songs", "nav_albums", "nav_artists", "nav_folders", "nav_queue", "nav_playlists", "nav_settings"] {
            self.live.checked.remove(n);
        }
        self.live.checked.insert(page.nav().into());
        let settings = page == Page::Settings;
        let welcome = !settings && self.lib.is_empty() && self.scan.is_none() && matches!(page, Page::Songs | Page::Albums | Page::Artists | Page::Folders);
        let set = |l: &mut Live, id: &str, shown: bool| {
            if shown {
                l.hidden.remove(id);
            } else {
                l.hidden.insert(id.to_string());
            }
        };
        for id in SETTINGS_IDS {
            set(&mut self.live, id, settings);
        }
        for id in WELCOME_IDS {
            set(&mut self.live, id, welcome);
        }
        set(&mut self.live, "list", !settings && !welcome);
        let songs_page = page.of_songs() && page != Page::Queue;
        set(&mut self.live, "play_all", !settings && !welcome && page != Page::Playlists);
        set(&mut self.live, "shuffle_all", !settings && !welcome && page != Page::Playlists && page != Page::Queue);
        set(&mut self.live, "queue_all", !settings && !welcome && page != Page::Playlists && page != Page::Queue);
        set(&mut self.live, "new_playlist", page == Page::Playlists);
        set(&mut self.live, "save_queue", page == Page::Queue);
        set(&mut self.live, "clear_queue", page == Page::Queue);
        set(&mut self.live, "sort", songs_page && !welcome && !page.own_order());
        if self.back.is_empty() {
            self.live.off.insert("back".into());
        } else {
            self.live.off.remove("back");
        }
        let heading = match &page {
            Page::Songs => self.w("เพลงทั้งหมด", "Songs"),
            Page::Albums => self.w("อัลบั้ม", "Albums"),
            Page::Artists => self.w("ศิลปิน", "Artists"),
            Page::Folders => self.w("โฟลเดอร์", "Folders"),
            Page::Queue => self.w("คิวที่จะเล่น", "Play queue"),
            Page::Playlists => self.w("เพลย์ลิสต์", "Playlists"),
            Page::Settings => self.w("ตั้งค่า", "Settings"),
            Page::Group(_, _, name) => name.clone(),
            Page::Playlist(f) => playlist::name_of(f),
        };
        self.live.text.insert("heading".into(), heading);
        if !settings {
            self.rows();
        }
        self.sort_box();
        self.counts();
    }

    /// The sort box as the sort is.
    fn sort_box(&mut self) {
        let i = SORT_CHOICES.iter().position(|b| *b == self.sort.0).unwrap_or(0);
        let words = if self.en() { SORT_EN.iter().map(|s| s.to_string()).collect() } else { SORT_TH.iter().map(|s| s.to_string()).collect() };
        let mut c = Combo::new(words);
        c.chosen = Some(i);
        self.live.combos.insert("sort".into(), c);
    }

    /// The songs of the page shown, in its order (all of them, before the search).
    fn songs_of_page(&self) -> Vec<PathBuf> {
        match &self.page {
            Page::Songs => {
                let mut v: Vec<usize> = (0..self.lib.len()).collect();
                self.lib.sort(&mut v, self.sort.0, self.sort.1);
                v.into_iter().map(|i| self.lib.songs[i].path.clone()).collect()
            }
            Page::Group(by, key, _) => {
                let mut v: Vec<usize> = self.lib.groups(*by).into_iter().find(|g| &g.key == key).map(|g| g.songs).unwrap_or_default();
                if *by != By::Album {
                    self.lib.sort(&mut v, if self.sort.0 == SortBy::Artist { SortBy::Track } else { self.sort.0 }, self.sort.1);
                }
                v.into_iter().map(|i| self.lib.songs[i].path.clone()).collect()
            }
            Page::Playlist(f) => self.playlists.iter().find(|p| &p.file == f).map(|p| p.songs.clone()).unwrap_or_default(),
            Page::Queue => self.queue.items.clone(),
            _ => Vec::new(),
        }
    }

    /// The rows of the page.
    fn rows(&mut self) {
        let english = self.en();
        let playing = self.playing.as_ref().map(|p| p.path.clone());
        let mut items = Vec::new();
        let mut rows = Vec::new();
        let mut view = View::Details;
        let mut columns = song_columns(english);
        match self.page.clone() {
            Page::Albums | Page::Artists | Page::Folders => {
                let by = match self.page {
                    Page::Albums => By::Album,
                    Page::Artists => By::Artist,
                    _ => By::Folder,
                };
                self.groups = self.lib.groups(by);
                columns = Vec::new();
                view = match by {
                    By::Album if self.settings.album_grid => View::Icons(GRID_ART),
                    _ => View::Rows,
                };
                for (i, g) in self.groups.iter().enumerate() {
                    let words = format!("{}\n{}", g.name, g.more).to_lowercase();
                    if !self.query.iter().all(|q| words.contains(q.as_str())) {
                        continue;
                    }
                    let mut r = Row::new(g.key.clone(), g.name.clone());
                    match by {
                        By::Album => {
                            r.more = g.more.clone();
                            r.icon = "album".into();
                            r.cells = vec![songs_count(g.songs.len(), english), library::long_time(g.seconds, english)];
                            if self.settings.show_art {
                                if let Some(Some(p)) = self.art.kept.get(&g.key) {
                                    r.picture = Some(p.clone());
                                }
                            }
                        }
                        By::Artist => {
                            r.more = if english { g.more.replace(" อัลบั้ม", " albums").replace(" เพลง", " songs") } else { g.more.clone() };
                            r.face = g.name.clone();
                            r.cells = vec![library::long_time(g.seconds, english)];
                        }
                        By::Folder => {
                            r.more = g.more.clone();
                            r.icon = "folder".into();
                            r.cells = vec![songs_count(g.songs.len(), english)];
                        }
                    }
                    rows.push(r);
                    items.push(Item::Group(i));
                }
            }
            Page::Playlists => {
                columns = Vec::new();
                view = View::Rows;
                for (i, p) in self.playlists.iter().enumerate() {
                    if !self.query.iter().all(|q| p.name.to_lowercase().contains(q.as_str())) {
                        continue;
                    }
                    let secs: f64 = p.songs.iter().filter_map(|s| self.lib.get(s)).map(|s| s.tags.seconds).sum();
                    let mut r = Row::new(p.file.to_string_lossy(), p.name.clone());
                    r.icon = "playlist".into();
                    r.more = format!("{} · {}", songs_count(p.songs.len(), english), library::long_time(secs, english));
                    rows.push(r);
                    items.push(Item::List(i));
                }
            }
            Page::Queue => {
                let cur = self.queue.current();
                for (i, p) in self.queue.items.iter().enumerate() {
                    let r = self.song_row(p, cur == Some(i));
                    if !self.query.is_empty() && !self.row_matches(p) {
                        continue;
                    }
                    rows.push(r);
                    items.push(Item::Queued(i));
                }
            }
            Page::Settings => {}
            _ => {
                for p in self.songs_of_page() {
                    if !self.query.is_empty() && !self.row_matches(&p) {
                        continue;
                    }
                    rows.push(self.song_row(&p, playing.as_ref() == Some(&p)));
                    items.push(Item::Song(p));
                }
            }
        }
        // the queue, a playlist and an album are in their own order: no column says it is sorted
        let sort_col = if columns.is_empty() || self.page.own_order() { None } else { SORT_COLUMN.iter().position(|b| *b == self.sort.0).map(|k| (k, self.sort.1)) };
        let empty = if self.query.is_empty() {
            match self.page {
                Page::Queue => self.w("คิวว่าง เลือกเพลงแล้วกด เพิ่มในคิว หรือ เล่นถัดไป", "The queue is empty: choose songs and Add to queue or Play next"),
                Page::Playlists => self.w("ยังไม่มีเพลย์ลิสต์ กด เพลย์ลิสต์ใหม่", "No playlist yet: press New playlist"),
                Page::Playlist(_) => self.w("เพลย์ลิสต์นี้ยังว่าง คลิกขวาที่เพลงแล้วเลือก เพิ่มในเพลย์ลิสต์", "This playlist is empty: right-click songs and Add to playlist"),
                _ if self.scan.is_some() => self.w("กำลังค้นหาเพลง…", "Looking for music…"),
                _ => self.w("ไม่มีเพลง", "No songs"),
            }
        } else {
            self.w("ไม่มีเพลงที่ตรงกับที่ค้นหา", "No song matches the search")
        };
        self.live.text.insert("list".into(), empty);
        let l = self.live.lists.entry("list".into()).or_default();
        let keep_top = l.top;
        l.view = view;
        l.columns = columns;
        l.sort = sort_col;
        l.set_rows(rows);
        l.top = keep_top.min(l.rows.len().saturating_sub(1));
        self.items = items;
    }

    fn row_matches(&self, p: &Path) -> bool {
        match self.lib.get(p) {
            Some(s) => s.matches(&self.query),
            None => {
                let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                self.query.iter().all(|q| n.contains(q.as_str()))
            }
        }
    }

    /// A song's row: its title, artist, album, year and length; the one playing marked.
    fn song_row(&self, p: &Path, playing: bool) -> Row {
        let english = self.en();
        let mut r = Row::new(p.to_string_lossy(), String::new());
        match self.lib.get(p) {
            Some(s) => {
                let t = &s.tags;
                r.words = t.title.clone();
                r.cells = vec![or_none(&t.artist, library::NO_ARTIST, "Unknown artist", english), or_none(&t.album, library::NO_ALBUM, "Unknown album", english), t.year.clone(), if t.seconds > 0.0 { library::clock(t.seconds) } else { String::new() }];
                r.icon = if t.format.playable() { "music".into() } else { "warning".into() };
                if !t.format.playable() {
                    r.cells[0] = format!("{} ({})", t.format.name(), if english { "not played yet" } else { "ยังเล่นไม่ได้" });
                }
            }
            None => {
                let mut t = tags::Tags::default();
                tags::from_name(p, &mut t);
                r.words = t.title;
                let gone = !p.exists();
                r.cells = vec![if gone { self.w("ไม่พบไฟล์", "File not found") } else { t.artist }, String::new(), String::new(), String::new()];
                r.icon = if gone { "warning".into() } else { "music".into() };
            }
        }
        if playing {
            r.icon = if self.paused { "pause".into() } else { "play".into() };
            r.strong = true;
        }
        r
    }

    /// How many and how long, or what is going on (the scan, a word for a while).
    fn counts(&mut self) {
        let english = self.en();
        if let Some((n, t)) = &self.note {
            if t.elapsed() < Duration::from_secs(6) {
                let n = n.clone();
                self.live.text.insert("count".into(), n);
                return;
            }
            self.note = None;
        }
        let words = if let Some(s) = &self.scan {
            if english {
                format!("Looking for music… {} files", library::count(s.looked.max(self.lib.len())))
            } else {
                format!("กำลังค้นหาเพลง… {} ไฟล์", library::count(s.looked.max(self.lib.len())))
            }
        } else {
            match &self.page {
                Page::Albums | Page::Artists | Page::Folders => {
                    let what = match (&self.page, english) {
                        (Page::Albums, false) => "อัลบั้ม",
                        (Page::Artists, false) => "ศิลปิน",
                        (_, false) => "โฟลเดอร์",
                        (Page::Albums, true) => "albums",
                        (Page::Artists, true) => "artists",
                        (_, true) => "folders",
                    };
                    format!("{} {what}", library::count(self.items.len()))
                }
                Page::Playlists => format!("{} {}", library::count(self.playlists.len()), if english { "playlists" } else { "เพลย์ลิสต์" }),
                Page::Settings => String::new(),
                // the first-run card says it
                _ if self.lib.is_empty() && self.page == Page::Songs => String::new(),
                _ => {
                    let secs: f64 = self.items.iter().filter_map(|it| match it {
                        Item::Song(p) => self.lib.get(p),
                        Item::Queued(i) => self.queue.items.get(*i).and_then(|p| self.lib.get(p)),
                        _ => None,
                    }).map(|s| s.tags.seconds).sum();
                    format!("{} · {}", songs_count(self.items.len(), english), library::long_time(secs, english))
                }
            }
        };
        self.live.text.insert("count".into(), words);
    }

    /// The settings page's controls as the settings are.
    fn settings_controls(&mut self) {
        let english = self.en();
        let rows: Vec<Row> = self
            .settings
            .folders
            .iter()
            .map(|f| {
                let mut r = Row::new(f.to_string_lossy(), f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| f.to_string_lossy().into_owned()));
                r.more = f.to_string_lossy().into_owned();
                r.icon = if f.is_dir() { "folder".into() } else { "warning".into() };
                let n = self.lib.songs.iter().filter(|s| s.path.starts_with(f)).count();
                r.cells = vec![if f.is_dir() { songs_count(n, english) } else if english { "Not found".into() } else { "ไม่พบโฟลเดอร์".into() }];
                r.action = "close".into();
                r
            })
            .collect();
        self.live.lists.entry("folders".into()).or_default().set_rows(rows);
        let mut note = if english {
            format!("{} songs in {} folders", library::count(self.lib.len()), self.settings.folders.len())
        } else {
            format!("พบ {} เพลงใน {} โฟลเดอร์", library::count(self.lib.len()), self.settings.folders.len())
        };
        if !self.skipped.is_empty() {
            note += &if english { format!(" · {} files could not be read", self.skipped.len()) } else { format!(" · อ่านไม่ได้ {} ไฟล์", self.skipped.len()) };
        }
        if !self.missing.is_empty() {
            note += &if english { format!(" · {} folders not found (a drive taken out?)", self.missing.len()) } else { format!(" · ไม่พบ {} โฟลเดอร์ (ถอดไดรฟ์ออกแล้ว?)", self.missing.len()) };
        }
        self.live.text.insert("scan_note".into(), note);
        for (id, on) in [("resume", self.settings.resume), ("show_art", self.settings.show_art)] {
            if on {
                self.live.checked.insert(id.into());
            } else {
                self.live.checked.remove(id);
            }
        }
        let lv = match self.settings.leveling {
            Leveling::Off => 0,
            Leveling::Track => 1,
            Leveling::Album => 2,
        };
        let out = out_code(self.settings.out) as usize;
        let seg = |items: &[&str], i: usize| {
            let mut c = Combo::new(items.iter().map(|s| s.to_string()).collect());
            c.chosen = Some(i);
            c
        };
        self.live.combos.insert("leveling".into(), seg(if english { &["Off", "By song", "By album"] } else { &["ปิด", "ตามเพลง", "ตามอัลบั้ม"] }, lv));
        self.live.combos.insert("output".into(), seg(if english { &["Automatic", "PipeWire", "Sound card"] } else { &["อัตโนมัติ", "PipeWire", "การ์ดเสียง"] }, out));
        let dev = if self.device.is_empty() {
            self.w("เสียงจะออกทาง PipeWire ถ้ามี (ใช้ร่วมกับโปรแกรมอื่นได้) ถ้าไม่มีจะออกทางการ์ดเสียงโดยตรง", "Sound goes to PipeWire when it runs (shared with other programs), else to the sound card itself")
        } else if english {
            format!("Playing through {}", self.device)
        } else {
            format!("กำลังเล่นผ่าน {}", self.device)
        };
        self.live.text.insert("out_note".into(), dev);
    }

    // ---- playing ----

    fn player(&mut self) -> &Player {
        if self.player.is_none() {
            let out = self.out.clone();
            let p = Player::start(Box::new(move |rate, song| {
                let o = match out.load(Ordering::SeqCst) {
                    1 => Out::Server,
                    2 => Out::Card,
                    _ => Out::Auto,
                };
                crate::output::open(o, rate, song)
            }));
            self.player = Some(p);
            self.apply_volume();
        }
        self.player.as_ref().expect("made above")
    }

    fn apply_volume(&mut self) {
        let v = crate::mix::volume(self.settings.volume, self.settings.muted);
        if let Some(p) = &self.player {
            p.set_volume(v);
        }
    }

    /// The gain ReplayGain asks for the song at `path`.
    fn gain(&self, path: &Path) -> f32 {
        let Some(s) = self.lib.get(path) else { return 1.0 };
        let t = &s.tags;
        match self.settings.leveling {
            Leveling::Off => 1.0,
            Leveling::Track => crate::mix::level(t.gain_track.or(t.gain_album), t.peak_track.or(t.peak_album)),
            Leveling::Album => crate::mix::level(t.gain_album.or(t.gain_track), t.peak_album.or(t.peak_track)),
        }
    }

    /// The queue's song now begun (from `at` seconds; `held`: ready but paused).
    fn start(&mut self, at: f64, held: bool) {
        let Some(path) = self.queue.current_path().cloned() else {
            self.stop();
            return;
        };
        self.next_id += 1;
        let id = self.next_id;
        let seconds = self.lib.get(&path).map(|s| s.tags.seconds).unwrap_or(0.0);
        self.playing = Some(Playing { id, path: path.clone(), seconds, started: true });
        self.paused = held;
        self.at = at;
        if !self.still {
            let gain = self.gain(&path);
            self.player().play(id, &path, at, gain, held);
        }
        self.now_playing();
        self.refresh_marks();
    }

    /// Songs played: `paths`, from `start`; shuffled when `shuffle`.
    pub fn play_these(&mut self, paths: Vec<PathBuf>, start: usize, shuffle: bool) {
        if paths.is_empty() {
            return;
        }
        let start = if shuffle { (seed() as usize) % paths.len() } else { start.min(paths.len() - 1) };
        self.queue.set(paths, start);
        if shuffle != self.queue.shuffle {
            self.queue.set_shuffle(shuffle);
            self.settings.shuffle = shuffle;
        }
        self.failed = 0;
        self.start(0.0, false);
    }

    fn play_pause(&mut self) {
        match &self.playing {
            None => {
                // nothing yet: a song chosen plays with the page's songs after it; else the page's
                // songs (an album chosen: its songs)
                let chosen = self.live.lists.get("list").and_then(|l| l.chosen);
                match chosen {
                    Some(i) if self.page.of_songs() => self.open_item(i),
                    _ => {
                        let all = self.page_or_chosen();
                        self.play_these(all, 0, false);
                    }
                }
            }
            Some(pl) if !pl.started => {
                let at = self.at;
                self.start(at, false);
            }
            Some(_) => {
                self.paused = !self.paused;
                if let Some(p) = &self.player {
                    p.pause(self.paused);
                }
                self.now_playing();
                self.refresh_marks();
            }
        }
    }

    fn stop(&mut self) {
        if let Some(p) = &self.player {
            p.stop();
        }
        self.paused = true;
        self.at = 0.0;
        if let Some(pl) = &mut self.playing {
            pl.started = false;
        }
        self.now_playing();
        self.refresh_marks();
    }

    fn next(&mut self, auto: bool) {
        match self.queue.next(auto) {
            Some(_) => self.start(0.0, false),
            None => {
                // the end of the queue: stopped, its first song ready for ▶
                self.stop();
                if auto && self.queue.jump(0).is_some() {
                    self.ready_current();
                }
            }
        }
    }

    fn prev(&mut self) {
        // past three seconds: the same song from its start, as Windows' players do
        if self.at > 3.0 && self.playing.is_some() {
            self.seek_to(0.0);
            return;
        }
        if self.queue.prev().is_some() {
            self.start(0.0, false);
        }
    }

    fn seek_to(&mut self, at: f64) {
        let Some(pl) = &self.playing else { return };
        let at = if pl.seconds > 0.0 { at.clamp(0.0, pl.seconds) } else { at.max(0.0) };
        self.at = at;
        if pl.started {
            if let Some(p) = &self.player {
                p.seek(at);
            }
        }
        self.times();
    }

    /// The bar at the foot as the song playing is.
    fn now_playing(&mut self) {
        let english = self.en();
        let (title, who) = match &self.playing {
            Some(pl) => match self.lib.get(&pl.path) {
                Some(s) => {
                    let who = [s.tags.artist.as_str(), s.tags.album.as_str()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
                    (s.tags.title.clone(), who)
                }
                None => {
                    let mut t = tags::Tags::default();
                    tags::from_name(&pl.path, &mut t);
                    (t.title, t.artist)
                }
            },
            None => (if english { "Nothing playing yet".into() } else { "ยังไม่ได้เล่นเพลง".into() }, String::new()),
        };
        self.live.text.insert("np_title".into(), title);
        if self.no_sound.is_none() {
            self.live.text.insert("np_artist".into(), who);
        }
        let playing = self.playing.as_ref().is_some_and(|p| p.started) && !self.paused;
        self.flip("play", "pause", !playing);
        self.flip("mute", "muted", !self.settings.muted);
        self.flip("repeat", "repeat1", self.queue.repeat != Repeat::One);
        if self.queue.shuffle {
            self.live.checked.insert("shuffle".into());
        } else {
            self.live.checked.remove("shuffle");
        }
        if self.queue.repeat != Repeat::Off {
            self.live.checked.insert("repeat".into());
            self.live.checked.insert("repeat1".into());
        } else {
            self.live.checked.remove("repeat");
        }
        for id in ["prev", "next", "seek"] {
            if self.playing.is_none() {
                self.live.off.insert(id.into());
            } else {
                self.live.off.remove(id);
            }
        }
        self.live.value.insert("volume".into(), self.settings.volume);
        self.bar_art();
        self.times();
    }

    /// One of two controls in one place shown (▶ or ⏸, 🔊 or 🔇).
    fn flip(&mut self, a: &str, b: &str, first: bool) {
        let (show, hide) = if first { (a, b) } else { (b, a) };
        self.live.hidden.remove(show);
        self.live.hidden.insert(hide.into());
    }

    fn bar_art(&mut self) {
        let Some(pl) = &self.playing else {
            self.live.images.remove("art");
            return;
        };
        if !self.settings.show_art {
            self.live.images.remove("art");
            return;
        }
        let key = format!("bar:{}", pl.path.display());
        match self.art.kept.get(&key) {
            Some(Some(p)) => {
                let p = p.clone();
                self.live.set_image("art", p.w, p.h, p.rgba.clone());
            }
            Some(None) => {
                self.live.images.remove("art");
            }
            None => {
                self.live.images.remove("art");
                let path = pl.path.clone();
                if self.still {
                    let c = cover(&path, BAR_ART);
                    self.art.put(key, c);
                    self.bar_art();
                } else {
                    self.art.ask(&key, &path, BAR_ART);
                }
            }
        }
    }

    /// The time played and left, and the slider.
    fn times(&mut self) {
        let (at, len) = match &self.playing {
            Some(p) => (self.at, p.seconds),
            None => (0.0, 0.0),
        };
        self.live.text.insert("time_at".into(), library::clock(at));
        self.live.text.insert("time_left".into(), if len > 0.0 { format!("-{}", library::clock((len - at).max(0.0))) } else { "0:00".into() });
        if self.held != Some("seek") {
            self.live.value.insert("seek".into(), if len > 0.0 { (at / len).clamp(0.0, 1.0) as f32 } else { 0.0 });
        }
    }

    /// The marks on the rows (the one playing) made again without making the page again.
    fn refresh_marks(&mut self) {
        if !self.page.of_songs() {
            return;
        }
        let playing = self.playing.as_ref().map(|p| p.path.clone());
        let cur = self.queue.current();
        let paused = self.paused;
        let Some(l) = self.live.lists.get_mut("list") else { return };
        for (r, it) in l.rows.iter_mut().zip(&self.items) {
            let on = match it {
                Item::Song(p) => playing.as_ref() == Some(p),
                Item::Queued(i) => cur == Some(*i),
                _ => false,
            };
            if on {
                r.strong = true;
                r.icon = if paused { "pause".into() } else { "play".into() };
            } else if r.strong {
                r.strong = false;
                r.icon = "music".into();
            }
        }
    }

    /// The queue's song shown in the bar, ready at its start, not playing until ▶.
    fn ready_current(&mut self) {
        let Some(path) = self.queue.current_path().cloned() else { return };
        self.next_id += 1;
        let seconds = self.lib.get(&path).map(|s| s.tags.seconds).unwrap_or(0.0);
        self.playing = Some(Playing { id: self.next_id, path, seconds, started: false });
        self.at = 0.0;
        self.paused = true;
        self.now_playing();
        self.refresh_marks();
    }

    /// The song kept from last time, ready at its place (not playing until ▶).
    fn resume_last(&mut self) {
        if !self.settings.resume {
            return;
        }
        let Some(last) = self.settings.last_song.clone() else { return };
        let mut q: Vec<PathBuf> = self.settings.last_queue.clone();
        if !q.contains(&last) {
            q = vec![last.clone()];
        }
        let at = q.iter().position(|p| p == &last).unwrap_or(0);
        self.queue.set(q, at);
        if self.settings.shuffle {
            self.queue.set_shuffle(true);
        }
        self.next_id += 1;
        let seconds = self.lib.get(&last).map(|s| s.tags.seconds).unwrap_or(0.0);
        self.playing = Some(Playing { id: self.next_id, path: last, seconds, started: false });
        self.at = self.settings.last_at;
        self.paused = true;
        self.now_playing();
    }

    /// What the player said.
    fn heard(&mut self, e: Event) {
        let id = self.playing.as_ref().map(|p| p.id);
        match e {
            Event::Started { id: i, seconds, .. } if Some(i) == id => {
                if let Some(pl) = &mut self.playing {
                    pl.seconds = seconds;
                }
                self.failed = 0;
                if self.no_sound.take().is_some() {
                    self.now_playing();
                }
                self.times();
            }
            Event::Ended { id: i } if Some(i) == id => self.next(true),
            Event::Failed { id: i, why } if Some(i) == id => {
                let name = self.playing.as_ref().map(|p| self.title_of(&p.path)).unwrap_or_default();
                self.say(if self.en() { format!("Skipped “{name}”: {why}") } else { format!("ข้าม “{name}”: {why}") });
                self.failed += 1;
                if self.failed >= MOST_FAILED.min(self.queue.len()) {
                    self.stop();
                    self.say(self.w("หยุดเล่น: เล่นไม่ได้หลายเพลงติดกัน", "Stopped: several songs in a row could not be played"));
                } else {
                    self.next(false);
                }
            }
            Event::NoSound { id: i, why } if Some(i) == id => {
                self.paused = true;
                if let Some(pl) = &mut self.playing {
                    pl.started = false;
                }
                self.live.text.insert("np_artist".into(), why.clone());
                if self.no_sound.as_ref() != Some(&why) {
                    self.asking = Some(Ask::Nothing);
                    let msg = if self.en() { format!("{why}. Check that a speaker or headphones are plugged in, or choose another output in Settings.") } else { format!("{why} ตรวจดูว่าต่อลำโพงหรือหูฟังอยู่ หรือเลือกทางออกเสียงอื่นในตั้งค่า") };
                    self.live.dialog = Some(Dialog::alert(&self.w("ไม่มีเสียงออก", "No sound"), &msg, &self.w("ตกลง", "OK")));
                }
                self.no_sound = Some(why);
                self.now_playing();
                self.refresh_marks();
            }
            Event::Device(name) => {
                self.device = name;
                self.settings_controls();
            }
            Event::Skipped { id: i, blocks } if Some(i) == id => {
                self.say(if self.en() { format!("Skipped {blocks} damaged parts of the song") } else { format!("ข้ามส่วนที่เสียหายของเพลงนี้ {blocks} ส่วน") });
            }
            _ => {}
        }
    }

    fn title_of(&self, p: &Path) -> String {
        match self.lib.get(p) {
            Some(s) => s.tags.title.clone(),
            None => {
                let mut t = tags::Tags::default();
                tags::from_name(p, &mut t);
                t.title
            }
        }
    }

    /// A word in the count's place for a while.
    fn say(&mut self, words: String) {
        self.note = Some((words, Instant::now()));
        self.counts();
    }

    // ---- choosing ----

    /// The songs of the rows chosen (an album's or a playlist's songs for those).
    fn chosen_songs(&self) -> Vec<PathBuf> {
        let Some(l) = self.live.lists.get("list") else { return Vec::new() };
        let mut out = Vec::new();
        for i in l.selected() {
            match self.items.get(i) {
                Some(Item::Song(p)) => out.push(p.clone()),
                Some(Item::Queued(q)) => out.extend(self.queue.items.get(*q).cloned()),
                Some(Item::Group(g)) => out.extend(self.group_songs(*g)),
                Some(Item::List(k)) => out.extend(self.playlists.get(*k).map(|p| p.songs.clone()).unwrap_or_default()),
                None => {}
            }
        }
        out
    }

    fn group_songs(&self, g: usize) -> Vec<PathBuf> {
        self.groups.get(g).map(|g| g.songs.iter().map(|&i| self.lib.songs[i].path.clone()).collect()).unwrap_or_default()
    }

    /// The songs the page's buttons act on: those chosen, else all of the page (after the search).
    fn page_or_chosen(&self) -> Vec<PathBuf> {
        let chosen = self.chosen_songs();
        let more_than_one = self.live.lists.get("list").is_some_and(|l| l.selected().len() > 1);
        if more_than_one {
            return chosen;
        }
        match self.page {
            Page::Albums | Page::Artists | Page::Folders | Page::Playlists => {
                if !chosen.is_empty() {
                    return chosen;
                }
                (0..self.items.len()).flat_map(|i| match &self.items[i] {
                    Item::Group(g) => self.group_songs(*g),
                    Item::List(k) => self.playlists.get(*k).map(|p| p.songs.clone()).unwrap_or_default(),
                    _ => Vec::new(),
                }).collect()
            }
            _ => self.items.iter().filter_map(|it| match it {
                Item::Song(p) => Some(p.clone()),
                Item::Queued(i) => self.queue.items.get(*i).cloned(),
                _ => None,
            }).collect(),
        }
    }

    /// A row opened (double-click, Enter): a song played with the page's songs after it; a group
    /// or a playlist opened.
    fn open_item(&mut self, i: usize) {
        match self.items.get(i).cloned() {
            Some(Item::Song(p)) => {
                let all: Vec<PathBuf> = self.items.iter().filter_map(|it| if let Item::Song(p) = it { Some(p.clone()) } else { None }).collect();
                let at = all.iter().position(|x| *x == p).unwrap_or(0);
                // a song of a kind not played yet: said, nothing else
                if let Some(s) = self.lib.get(&p) {
                    if !s.tags.format.playable() {
                        let f = s.tags.format.name();
                        self.say(if self.en() { format!("{f} cannot be played yet (MP3, AAC, M4A, FLAC, Ogg Vorbis, Opus and WAV can)") } else { format!("ยังเล่นไฟล์ {f} ไม่ได้ (เล่นได้: MP3, AAC, M4A, FLAC, Ogg Vorbis, Opus, WAV)") });
                        return;
                    }
                }
                self.play_these(all, at, false);
            }
            Some(Item::Queued(q)) => {
                self.queue.jump(q);
                self.failed = 0;
                self.start(0.0, false);
            }
            Some(Item::Group(g)) => {
                if let Some(gr) = self.groups.get(g) {
                    let by = match self.page {
                        Page::Albums => By::Album,
                        Page::Artists => By::Artist,
                        _ => By::Folder,
                    };
                    let page = Page::Group(by, gr.key.clone(), gr.name.clone());
                    self.clear_find();
                    self.go(page);
                }
            }
            Some(Item::List(k)) => {
                if let Some(p) = self.playlists.get(k) {
                    let page = Page::Playlist(p.file.clone());
                    self.clear_find();
                    self.go(page);
                }
            }
            None => {}
        }
    }

    fn clear_find(&mut self) {
        self.query.clear();
        self.live.edits.insert("find".into(), Edit::new(""));
    }

    fn go_back_page(&mut self) {
        if let Some(p) = self.back.pop() {
            self.page = p;
            self.show();
        }
    }

    // ---- playlists ----

    fn save_playlist(&mut self, file: &Path, songs: &[PathBuf]) -> bool {
        let lines: Vec<playlist::Line> = songs
            .iter()
            .map(|p| {
                let s = self.lib.get(p);
                playlist::Line { path: p, seconds: s.map(|s| s.tags.seconds).unwrap_or(0.0), artist: s.map(|s| s.tags.artist.as_str()).unwrap_or(""), title: s.map(|s| s.tags.title.as_str()).unwrap_or("") }
            })
            .collect();
        let text = playlist::write_text(&lines, Path::new("/nowhere-relative"));
        let ok = std::fs::create_dir_all(&self.pl_dir).and_then(|_| {
            let part = file.with_extension("m3u8.part");
            std::fs::write(&part, text)?;
            std::fs::rename(&part, file)
        });
        self.playlists = playlist::all(&self.pl_dir);
        match ok {
            Ok(()) => true,
            Err(e) => {
                self.say(if self.en() { format!("The playlist could not be saved: {e}") } else { format!("บันทึกเพลย์ลิสต์ไม่ได้: {e}") });
                false
            }
        }
    }

    fn add_to_playlist(&mut self, file: &Path, songs: Vec<PathBuf>) {
        let Some(mut all) = self.playlists.iter().find(|p| p.file == file).map(|p| p.songs.clone()) else { return };
        let n = songs.len();
        all.extend(songs);
        if self.save_playlist(file, &all) {
            let name = playlist::name_of(file);
            self.say(if self.en() { format!("Added {n} songs to “{name}”") } else { format!("เพิ่ม {n} เพลงใน “{name}” แล้ว") });
        }
        if self.page == Page::Playlists || matches!(&self.page, Page::Playlist(f) if f == file) {
            self.show();
        }
    }

    fn ask_new_playlist(&mut self, songs: Vec<PathBuf>) {
        let mut name = Edit::new(self.w("เพลย์ลิสต์ใหม่", "New playlist"));
        name.select_all();
        self.asking = Some(Ask::NewPlaylist(songs));
        self.live.dialog = Some(Dialog {
            title: self.w("เพลย์ลิสต์ใหม่", "New playlist"),
            message: self.w("ตั้งชื่อเพลย์ลิสต์", "Name the playlist"),
            input: Some(name),
            buttons: vec![("cancel".into(), self.w("ยกเลิก", "Cancel")), ("ok".into(), self.w("สร้าง", "Create"))],
            cancel: Some(0),
            ..Dialog::default()
        });
    }

    /// The playlists as a menu's rows (to add the chosen songs to one), and a new one.
    fn playlist_rows(&self) -> Vec<MenuItem> {
        let mut v: Vec<MenuItem> = self.playlists.iter().enumerate().map(|(i, p)| MenuItem::new(&format!("to_pl_{i}"), &p.name).icon("playlist")).collect();
        if !v.is_empty() {
            v.push(MenuItem::line());
        }
        v.push(MenuItem::new("to_pl_new", &self.w("เพลย์ลิสต์ใหม่...", "New playlist...")).icon("add"));
        v
    }

    fn menu_at(&mut self, name: &str, x: i32, y: i32) {
        let Some(items) = menu_named(name, self.en()) else { return };
        let in_playlist = matches!(self.page, Page::Playlist(_));
        let one = self.live.lists.get("list").is_some_and(|l| l.selected().len() == 1);
        let lists = self.playlist_rows();
        let items: Vec<MenuItem> = items
            .into_iter()
            .filter(|i| i.id != "s_remove" || in_playlist)
            .map(|i| {
                let off = match i.id.as_str() {
                    "s_album" | "s_artist" | "s_props" | "q_props" | "p_rename" | "q_up" | "q_down" => !one,
                    _ => false,
                };
                let i = if i.id == "s_playlist" || i.id == "g_playlist" { i.sub(lists.clone()) } else { i };
                i.off(off)
            })
            .collect();
        self.live.menu = Some(Menu::new(items, x, y));
    }

    // ---- dialogs ----

    fn ask_path(&mut self, ask: Ask, title: &str, message: &str, start: &Path) {
        let mut e = Edit::new(start.to_string_lossy());
        e.select_all();
        self.asking = Some(ask);
        self.live.dialog = Some(Dialog {
            title: title.into(),
            message: message.into(),
            input: Some(e),
            buttons: vec![("cancel".into(), self.w("ยกเลิก", "Cancel")), ("ok".into(), self.w("ตกลง", "OK"))],
            cancel: Some(0),
            width: 560,
            ..Dialog::default()
        });
    }

    /// Where a new music folder is likely: a USB drive plugged in, else the home's เพลง.
    fn likely_folder(&self) -> PathBuf {
        let user = self.home.file_name().map(|n| n.to_os_string()).unwrap_or_default();
        for base in [PathBuf::from("/media"), PathBuf::from("/run/media").join(&user), PathBuf::from("/run/media")] {
            if let Ok(rd) = std::fs::read_dir(&base) {
                if let Some(d) = rd.flatten().map(|e| e.path()).find(|p| p.is_dir() && !self.settings.folders.contains(p)) {
                    return d;
                }
            }
        }
        self.home.join("เพลง")
    }

    fn add_folder_ask(&mut self) {
        let start = self.likely_folder();
        let (t, m) = (self.w("เพิ่มโฟลเดอร์เพลง", "Add a music folder"), self.w("พิมพ์ที่อยู่ของโฟลเดอร์ที่เก็บเพลง (โฟลเดอร์ย่อยจะถูกค้นหาด้วย)", "Type the folder your music is in (the folders inside it are looked in too)"));
        self.ask_path(Ask::AddFolder, &t, &m, &start);
    }

    fn open_files_ask(&mut self, import: bool) {
        self.picking = if import { Pick::Import } else { Pick::Play };
        #[cfg(windows)]
        {
            self.order = Some(Order::PickFiles { many: !import });
            return;
        }
        #[allow(unreachable_code)]
        {
            let start = self.home.join("เพลง");
            if import {
                let (t, m) = (self.w("นำเข้าเพลย์ลิสต์", "Import a playlist"), self.w("พิมพ์ที่อยู่ของไฟล์ .m3u หรือ .m3u8", "Type the path of the .m3u or .m3u8 file"));
                self.ask_path(Ask::ImportPath, &t, &m, &start);
            } else {
                let (t, m) = (self.w("เปิดไฟล์เพลง", "Open music files"), self.w("พิมพ์ที่อยู่ของไฟล์เพลง หรือโฟลเดอร์ที่จะเล่นทั้งหมด", "Type the path of a music file, or of a folder to play all of it"));
                self.ask_path(Ask::OpenPath, &t, &m, &start);
            }
        }
    }

    /// Files given to play (the command line, a drop, the picker): folders' songs too, played from the first.
    pub fn play_files(&mut self, given: &[PathBuf]) {
        let mut songs = Vec::new();
        for p in given {
            if p.is_dir() {
                let (tx, rx) = mpsc::channel();
                library::scan(std::slice::from_ref(p), HashMap::new(), tx, Arc::new(AtomicBool::new(false)));
                for f in rx {
                    if let Found::Songs(v) = f {
                        let mut v: Vec<Song> = v;
                        v.sort_by(|a, b| a.path.cmp(&b.path));
                        for s in v {
                            songs.push(s.path.clone());
                            if self.lib.get(&s.path).is_none() {
                                self.lib.put(s);
                            }
                        }
                    }
                }
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("m3u") || x.eq_ignore_ascii_case("m3u8")) {
                if let Ok(pl) = playlist::read(p) {
                    songs.extend(pl.songs);
                }
            } else {
                // a song outside the library: its tags read so the bar names it
                if self.lib.get(p).is_none() {
                    if let (Ok(t), Some((size, mtime))) = (tags::read(p), library::stamp(p)) {
                        self.lib.put(Song::new(p.clone(), size, mtime, t));
                    }
                }
                songs.push(p.clone());
            }
        }
        if songs.is_empty() {
            self.say(self.w("ไม่พบเพลงที่เล่นได้", "No music found there"));
            return;
        }
        self.play_these(songs, 0, false);
        self.go(Page::Queue);
    }

    fn import_playlist(&mut self, file: &Path) {
        match playlist::read(file) {
            Ok(pl) => {
                let to = playlist::new_file(&self.pl_dir, &pl.name);
                if self.save_playlist(&to, &pl.songs) {
                    let n = pl.songs.len();
                    self.say(if self.en() { format!("Imported “{}” ({n} songs)", pl.name) } else { format!("นำเข้า “{}” แล้ว ({n} เพลง)", pl.name) });
                    self.go(Page::Playlists);
                }
            }
            Err(e) => self.say(if self.en() { format!("Could not read the playlist: {e}") } else { format!("อ่านเพลย์ลิสต์ไม่ได้: {}", tags::open_words(&e)) }),
        }
    }

    fn properties(&mut self, p: &Path) {
        let english = self.en();
        let msg = match self.lib.get(p) {
            Some(s) => {
                let t = &s.tags;
                let mut lines = vec![
                    format!("{}: {}", if english { "Title" } else { "ชื่อเพลง" }, t.title),
                    format!("{}: {}", if english { "Artist" } else { "ศิลปิน" }, t.artist),
                    format!("{}: {}", if english { "Album" } else { "อัลบั้ม" }, t.album),
                ];
                if !t.year.is_empty() {
                    lines.push(format!("{}: {}", if english { "Year" } else { "ปี" }, t.year));
                }
                if !t.genre.is_empty() {
                    lines.push(format!("{}: {}", if english { "Genre" } else { "แนวเพลง" }, t.genre));
                }
                if t.track > 0 {
                    lines.push(format!("{}: {}", if english { "Track" } else { "แทร็ก" }, t.track));
                }
                lines.push(format!("{}: {}", if english { "Length" } else { "ความยาว" }, library::clock(t.seconds)));
                lines.push(format!("{}: {} · {} Hz · {} {} · {} bit", if english { "Sound" } else { "เสียง" }, t.format.name(), t.rate, t.channels, if english { "channels" } else { "ช่อง" }, t.bits));
                if let Some(g) = t.gain_track {
                    lines.push(format!("ReplayGain: {g:+.2} dB"));
                }
                lines.push(format!("{}: {}", if english { "File" } else { "ไฟล์" }, p.display()));
                lines.push(format!("{}: {:.1} MB", if english { "Size" } else { "ขนาด" }, s.size as f64 / 1e6));
                lines.join("\n")
            }
            None => format!("{}: {}", if english { "File" } else { "ไฟล์" }, p.display()),
        };
        self.asking = Some(Ask::Nothing);
        self.live.dialog = Some(Dialog::alert(&self.w("คุณสมบัติ", "Properties"), &msg, &self.w("ปิด", "Close")));
    }

    fn set_volume(&mut self, v: f32) {
        self.settings.volume = v.clamp(0.0, 1.0);
        self.settings.muted = false;
        self.apply_volume();
        self.now_playing();
    }

    /// The song playing begun again where it is (the sound's way or its loudness changed).
    fn restart_here(&mut self) {
        if let Some(pl) = &self.playing {
            if pl.started {
                let (at, held) = (self.at, self.paused);
                self.start(at, held);
            }
        }
    }

    /// What is kept for next time.
    fn keep(&mut self) {
        self.settings.last_song = self.playing.as_ref().map(|p| p.path.clone());
        self.settings.last_at = self.at;
        self.settings.last_queue = self.queue.items.clone();
        self.settings.shuffle = self.queue.shuffle;
        self.settings.repeat = self.queue.repeat;
        self.settings.sort = self.sort.0.name().into();
        self.settings.desc = self.sort.1;
        let _ = self.settings.save(&self.home);
        self.saved_at = Instant::now();
    }

    /// The covers of the albums in view asked for (only those: a library of thousands decodes a
    /// page's worth).
    fn covers_in_view(&mut self) {
        if self.page != Page::Albums || !self.settings.show_art || !self.settings.album_grid {
            return;
        }
        let Some(r) = FORM.rect_live(self.area, &self.live, "list") else { return };
        let Some(l) = self.live.lists.get("list") else { return };
        let fit = phai_surface::list::rows_fit(r, l);
        let from = l.top;
        let to = (from + fit + 8).min(self.items.len());
        let scale = phai_ui::drawn::scale().max(1.0);
        let px = (GRID_ART as f32 * scale).round() as usize;
        let mut want = Vec::new();
        for it in &self.items[from.min(to)..to] {
            if let Item::Group(g) = it {
                if let Some(gr) = self.groups.get(*g) {
                    let first = gr.songs.iter().map(|&i| &self.lib.songs[i]).find(|s| s.tags.art).or_else(|| gr.songs.first().map(|&i| &self.lib.songs[i]));
                    if let Some(s) = first {
                        want.push((gr.key.clone(), s.path.clone()));
                    }
                }
            }
        }
        let mut now = false;
        for (k, p) in want {
            if self.still {
                if !self.art.kept.contains_key(&k) {
                    let c = cover(&p, px);
                    self.art.put(k, c);
                    now = true;
                }
            } else {
                self.art.ask(&k, &p, px);
            }
        }
        if now {
            self.put_covers();
        }
    }

    /// The covers decoded put on the album rows.
    fn put_covers(&mut self) {
        if self.page != Page::Albums || !self.settings.show_art {
            return;
        }
        let Some(l) = self.live.lists.get_mut("list") else { return };
        for (r, it) in l.rows.iter_mut().zip(&self.items) {
            if let Item::Group(g) = it {
                if r.picture.is_none() {
                    if let Some(Some(p)) = self.groups.get(*g).and_then(|g| self.art.kept.get(&g.key)) {
                        r.picture = Some(p.clone());
                    }
                }
            }
        }
    }

    // ---- for pictures and tests ----

    /// The song `n` of the library shown playing at `at` seconds (no sound).
    pub fn show_playing(&mut self, n: usize, at: f64) {
        let paths: Vec<PathBuf> = self.songs_of_page();
        if paths.is_empty() {
            return;
        }
        let n = n.min(paths.len() - 1);
        self.queue.set(paths, n);
        self.still = true;
        self.start(at, false);
        self.paused = false;
        if let Some(pl) = &mut self.playing {
            pl.started = true;
        }
        self.now_playing();
        self.refresh_marks();
    }

    /// The covers of the albums in view, now (a picture).
    pub fn set_page_covers(&mut self) {
        self.covers_in_view();
        self.put_covers();
    }

    pub fn set_page(&mut self, name: &str) {
        let page = Page::from_name(name);
        self.go(page);
        self.covers_in_view();
    }

    /// The first group of the page opened (an album's songs, say).
    pub fn open_first(&mut self) {
        if !self.items.is_empty() {
            self.open_item(0);
        }
    }

    pub fn choose_row(&mut self, i: usize) {
        if let Some(l) = self.live.lists.get_mut("list") {
            l.chosen = Some(i.min(l.rows.len().saturating_sub(1)));
        }
    }

    pub fn find(&mut self, words: &str) {
        self.live.edits.insert("find".into(), Edit::new(words));
        self.query = library::query(words);
        self.show();
    }
}

const SETTINGS_IDS: [&str; 15] = ["set_folders", "folders", "add_folder", "rescan_now", "scan_note", "set_play", "lbl_resume", "resume", "lbl_art", "show_art", "lbl_level", "leveling", "lbl_out", "output", "out_note"];
const WELCOME_IDS: [&str; 8] = ["welcome", "welcome_pic", "welcome_title", "welcome_text", "welcome_text2", "welcome_formats", "welcome_add", "welcome_open"];
const SORT_CHOICES: [SortBy; 7] = [SortBy::Artist, SortBy::Title, SortBy::Album, SortBy::Length, SortBy::Year, SortBy::Genre, SortBy::Added];
const SORT_TH: [&str; 7] = ["ศิลปิน", "ชื่อเพลง", "อัลบั้ม", "ความยาว", "ปี", "แนวเพลง", "วันที่เพิ่ม"];
const SORT_EN: [&str; 7] = ["Artist", "Title", "Album", "Length", "Year", "Genre", "Date added"];
/// The details view's columns, by what each sorts.
const SORT_COLUMN: [SortBy; 5] = [SortBy::Title, SortBy::Artist, SortBy::Album, SortBy::Year, SortBy::Length];

fn song_columns(english: bool) -> Vec<Column> {
    if english {
        vec![Column::new("Title", 0), Column::new("Artist", 160), Column::new("Album", 160), Column::new("Year", 56), Column::new("Length", 80).right()]
    } else {
        vec![Column::new("ชื่อเพลง", 0), Column::new("ศิลปิน", 160), Column::new("อัลบั้ม", 160), Column::new("ปี", 56), Column::new("ความยาว", 80).right()]
    }
}

fn songs_count(n: usize, english: bool) -> String {
    if english {
        format!("{} {}", library::count(n), if n == 1 { "song" } else { "songs" })
    } else {
        format!("{} เพลง", library::count(n))
    }
}

fn or_none(s: &str, th: &str, en: &str, english: bool) -> String {
    if !s.trim().is_empty() {
        s.to_string()
    } else if english {
        en.into()
    } else {
        th.into()
    }
}

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) ^ (std::process::id() as u64) << 32
}

impl MusicEvents for Music {
    fn page_songs(&mut self, _sender: &Control) {
        self.go(Page::Songs);
    }

    fn page_albums(&mut self, _sender: &Control) {
        self.go(Page::Albums);
        self.covers_in_view();
    }

    fn page_artists(&mut self, _sender: &Control) {
        self.go(Page::Artists);
    }

    fn page_folders(&mut self, _sender: &Control) {
        self.go(Page::Folders);
    }

    fn page_queue(&mut self, _sender: &Control) {
        self.go(Page::Queue);
    }

    fn page_playlists(&mut self, _sender: &Control) {
        self.playlists = playlist::all(&self.pl_dir);
        self.go(Page::Playlists);
    }

    fn page_settings(&mut self, _sender: &Control) {
        self.settings_controls();
        self.go(Page::Settings);
    }

    fn go_back(&mut self, _sender: &Control) {
        self.go_back_page();
    }

    fn play_all(&mut self, _sender: &Control) {
        if self.page == Page::Queue {
            if !self.queue.is_empty() {
                self.queue.jump(0);
                self.start(0.0, false);
            }
            return;
        }
        let all = self.page_or_chosen();
        self.play_these(all, 0, false);
    }

    fn shuffle_all(&mut self, _sender: &Control) {
        let all = self.page_or_chosen();
        self.play_these(all, 0, true);
        self.now_playing();
    }

    fn queue_all(&mut self, _sender: &Control) {
        let all = self.page_or_chosen();
        let n = all.len();
        let was_empty = self.queue.is_empty();
        self.queue.add(all);
        self.say(if self.en() { format!("Added {n} songs to the queue") } else { format!("เพิ่ม {n} เพลงในคิวแล้ว") });
        if was_empty && self.playing.is_none() {
            self.queue.jump(0);
            self.start(0.0, false);
        }
    }

    fn new_playlist(&mut self, _sender: &Control) {
        self.ask_new_playlist(Vec::new());
    }

    fn save_queue(&mut self, _sender: &Control) {
        let songs = self.queue.items.clone();
        self.ask_new_playlist(songs);
    }

    fn clear_queue(&mut self, _sender: &Control) {
        self.stop();
        self.queue.clear();
        self.playing = None;
        self.now_playing();
        self.show();
    }

    fn sort_changed(&mut self, _sender: &Control) {
        let i = self.live.combos.get("sort").and_then(|c| c.chosen).unwrap_or(0);
        let by = SORT_CHOICES[i.min(SORT_CHOICES.len() - 1)];
        self.sort = (by, matches!(by, SortBy::Added));
        self.show();
    }

    fn add_folder(&mut self, _sender: &Control) {
        self.add_folder_ask();
    }

    fn open_files(&mut self, _sender: &Control) {
        self.open_files_ask(false);
    }

    fn rescan_now(&mut self, _sender: &Control) {
        self.rescan();
    }

    fn resume_changed(&mut self, _sender: &Control) {
        self.settings.resume = self.live.checked.contains("resume");
        self.keep();
    }

    fn show_art_changed(&mut self, _sender: &Control) {
        self.settings.show_art = self.live.checked.contains("show_art");
        self.now_playing();
        self.keep();
    }

    fn leveling_changed(&mut self, _sender: &Control) {
        self.settings.leveling = match self.live.combos.get("leveling").and_then(|c| c.chosen) {
            Some(1) => Leveling::Track,
            Some(2) => Leveling::Album,
            _ => Leveling::Off,
        };
        self.keep();
        self.restart_here();
    }

    fn output_changed(&mut self, _sender: &Control) {
        self.settings.out = match self.live.combos.get("output").and_then(|c| c.chosen) {
            Some(1) => Out::Server,
            Some(2) => Out::Card,
            _ => Out::Auto,
        };
        self.out.store(out_code(self.settings.out), Ordering::SeqCst);
        self.keep();
        // the stream opened again the new way, where the song is
        self.player = None;
        self.device.clear();
        self.no_sound = None;
        self.restart_here();
        self.settings_controls();
    }

    fn shuffle(&mut self, _sender: &Control) {
        let on = !self.queue.shuffle;
        self.queue.set_shuffle(on);
        self.settings.shuffle = on;
        self.now_playing();
    }

    fn prev(&mut self, _sender: &Control) {
        Music::prev(self);
    }

    fn play(&mut self, _sender: &Control) {
        self.play_pause();
    }

    fn next(&mut self, _sender: &Control) {
        Music::next(self, false);
    }

    fn repeat(&mut self, _sender: &Control) {
        self.queue.repeat = self.queue.repeat.turned();
        self.settings.repeat = self.queue.repeat;
        self.now_playing();
    }

    fn mute(&mut self, _sender: &Control) {
        self.settings.muted = !self.settings.muted;
        self.apply_volume();
        self.now_playing();
    }
}

impl Program for Music {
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

    fn typed(&mut self, id: &str) {
        if id == "find" {
            self.typed_at = Some(Instant::now());
        }
    }

    fn title(&self) -> Option<String> {
        Some(match &self.playing {
            Some(p) if p.started && !self.paused => format!("{} - เพลงไผ่ · Phai Music", self.title_of(&p.path)),
            _ => "เพลงไผ่ · Phai Music".into(),
        })
    }

    fn menu_named(&self, name: &str) -> Option<Vec<MenuItem>> {
        let items = menu_named(name, self.en())?;
        Some(
            items
                .into_iter()
                .map(|i| {
                    let on = match i.id.as_str() {
                        "shuffle_menu" => self.queue.shuffle,
                        "repeat_off" => self.queue.repeat == Repeat::Off,
                        "repeat_all" => self.queue.repeat == Repeat::All,
                        "repeat_one" => self.queue.repeat == Repeat::One,
                        "mute_menu" => self.settings.muted,
                        "album_grid" => self.settings.album_grid,
                        "album_list" => !self.settings.album_grid,
                        "v_songs" => self.page == Page::Songs,
                        "v_albums" => self.page == Page::Albums,
                        "v_artists" => self.page == Page::Artists,
                        "v_folders" => self.page == Page::Folders,
                        "v_queue" => self.page == Page::Queue,
                        "v_playlists" => self.page == Page::Playlists,
                        _ => false,
                    };
                    let off = match i.id.as_str() {
                        "stop" | "prev_menu" | "next_menu" | "seek_back" | "seek_ahead" | "go_playing" => self.playing.is_none(),
                        "save_queue_menu" => self.queue.is_empty(),
                        _ => false,
                    };
                    i.checked(on).off(off)
                })
                .collect(),
        )
    }

    fn menu(&mut self, id: &str) {
        let c = FORM.controls[0].clone();
        match id {
            "open_files" => self.open_files_ask(false),
            "add_folder_menu" => self.add_folder_ask(),
            "rescan" => self.rescan(),
            "new_playlist_menu" | "to_pl_new" => {
                let songs = if id == "to_pl_new" { self.chosen_songs() } else { Vec::new() };
                self.ask_new_playlist(songs);
            }
            "import_playlist" => self.open_files_ask(true),
            "save_queue_menu" => self.save_queue(&c),
            "settings_menu" => self.page_settings(&c),
            "about" => {
                self.asking = Some(Ask::Nothing);
                // the licence and the signature from the one place every Phai program reads (phai_ui::license)
                let msg = self.w(
                    "เพลงไผ่ · Phai Music\nเครื่องเล่นเพลงของ Phai Desktop\nเล่นได้: MP3, AAC, M4A, FLAC, Ogg Vorbis, Opus, WAV\nเสียงออกทาง PipeWire หรือการ์ดเสียงโดยตรง",
                    "Phai Music (เพลงไผ่)\nPhai Desktop's music player\nPlays MP3, AAC, M4A, FLAC, Ogg Vorbis, Opus and WAV\nSound through PipeWire or the sound card itself",
                ) + "\n" + phai_ui::license::of(env!("CARGO_PKG_LICENSE")).name + "\n" + phai_ui::license::COPYRIGHT;
                self.live.dialog = Some(Dialog::alert(&self.w("เกี่ยวกับเพลงไผ่", "About Phai Music"), &msg, &self.w("ตกลง", "OK")));
            }
            "quit" => self.order = Some(Order::Close),
            "play_pause" => self.play_pause(),
            "stop" => self.stop(),
            "prev_menu" => Music::prev(self),
            "next_menu" => Music::next(self, false),
            "seek_back" => self.seek_to(self.at - 10.0),
            "seek_ahead" => self.seek_to(self.at + 10.0),
            "shuffle_menu" => MusicEvents::shuffle(self, &c),
            "repeat_off" | "repeat_all" | "repeat_one" => {
                self.queue.repeat = Repeat::from_name(id.trim_start_matches("repeat_"));
                self.settings.repeat = self.queue.repeat;
                self.now_playing();
            }
            "mute_menu" => MusicEvents::mute(self, &c),
            "volume_down" => self.set_volume(self.settings.volume - 0.05),
            "volume_up" => self.set_volume(self.settings.volume + 0.05),
            "v_songs" => self.go(Page::Songs),
            "v_albums" => self.page_albums(&c),
            "v_artists" => self.go(Page::Artists),
            "v_folders" => self.go(Page::Folders),
            "v_queue" => self.go(Page::Queue),
            "v_playlists" => self.page_playlists(&c),
            "find_menu" => {
                if self.page == Page::Settings {
                    self.go(Page::Songs);
                }
                self.live.focus = Some("find".into());
            }
            "go_playing" => {
                if let Some(p) = self.playing.as_ref().map(|p| p.path.clone()) {
                    if !self.page.of_songs() || self.page == Page::Queue {
                        self.clear_find();
                        self.go(Page::Songs);
                    }
                    if let Some(i) = self.items.iter().position(|it| matches!(it, Item::Song(x) if *x == p)) {
                        if let Some(l) = self.live.lists.get_mut("list") {
                            l.chosen = Some(i);
                            l.marked.clear();
                            let fit = FORM.rect_live(self.area, &self.live, "list").map(|r| phai_surface::list::rows_fit(r, &self.live.lists["list"])).unwrap_or(10);
                            let l = self.live.lists.get_mut("list").expect("there");
                            l.top = i.saturating_sub(fit / 2);
                        }
                    }
                }
            }
            "album_grid" | "album_list" => {
                self.settings.album_grid = id == "album_grid";
                self.go(Page::Albums);
                self.covers_in_view();
                self.keep();
            }
            // a song's, a group's, a playlist's menu
            "s_play" | "g_play" | "p_play" | "q_play" => {
                if id == "q_play" || id == "s_play" {
                    if let Some(i) = self.live.lists.get("list").and_then(|l| l.chosen) {
                        self.open_item(i);
                    }
                } else {
                    let songs = self.chosen_songs();
                    self.play_these(songs, 0, false);
                }
            }
            "g_shuffle" => {
                let songs = self.chosen_songs();
                self.play_these(songs, 0, true);
            }
            "s_next" | "g_next" => {
                let songs = self.chosen_songs();
                let n = songs.len();
                self.queue.play_next(songs);
                self.say(if self.en() { format!("{n} songs will play next") } else { format!("จะเล่น {n} เพลงถัดไป") });
            }
            "s_queue" | "g_queue" | "p_queue" => {
                let songs = self.chosen_songs();
                let n = songs.len();
                self.queue.add(songs);
                self.say(if self.en() { format!("Added {n} songs to the queue") } else { format!("เพิ่ม {n} เพลงในคิวแล้ว") });
            }
            "s_album" | "s_artist" => {
                if let Some(p) = self.chosen_songs().first().cloned() {
                    if let Some(s) = self.lib.get(&p) {
                        let (by, name) = if id == "s_album" { (By::Album, s.tags.album.clone()) } else { (By::Artist, s.tags.artist.clone()) };
                        let groups = self.lib.groups(by);
                        let key_of = |g: &Group| g.songs.iter().any(|&i| self.lib.songs[i].path == p);
                        if let Some(g) = groups.iter().find(|g| key_of(g)) {
                            let page = Page::Group(by, g.key.clone(), if name.is_empty() { g.name.clone() } else { g.name.clone() });
                            self.clear_find();
                            self.go(page);
                        }
                    }
                }
            }
            "s_remove" => {
                if let Page::Playlist(f) = self.page.clone() {
                    let gone: HashSet<usize> = self.live.lists.get("list").map(|l| l.selected().into_iter().collect()).unwrap_or_default();
                    // the playlist's own places (the search may hide some)
                    let all = self.songs_of_page();
                    let shown: Vec<usize> = {
                        let mut v = Vec::new();
                        let mut k = 0;
                        for (i, p) in all.iter().enumerate() {
                            if self.query.is_empty() || self.row_matches(p) {
                                if gone.contains(&k) {
                                    v.push(i);
                                }
                                k += 1;
                            }
                        }
                        v
                    };
                    let keep: Vec<PathBuf> = all.iter().enumerate().filter(|(i, _)| !shown.contains(i)).map(|(_, p)| p.clone()).collect();
                    self.save_playlist(&f, &keep);
                    self.show();
                }
            }
            "s_props" | "q_props" => {
                if let Some(p) = self.chosen_songs().first().cloned() {
                    self.properties(&p);
                }
            }
            "q_up" | "q_down" | "q_remove" | "q_clear" => {
                let chosen: Vec<usize> = self.live.lists.get("list").map(|l| l.selected()).unwrap_or_default().into_iter().filter_map(|i| match self.items.get(i) {
                    Some(Item::Queued(q)) => Some(*q),
                    _ => None,
                }).collect();
                match id {
                    "q_clear" => self.clear_queue(&c),
                    "q_remove" => {
                        if self.queue.remove(&chosen) {
                            // the song playing taken out: the next one
                            if self.queue.is_empty() {
                                self.clear_queue(&c);
                            } else {
                                self.next(false);
                            }
                        }
                        self.show();
                    }
                    _ => {
                        if let [q] = chosen[..] {
                            let to = if id == "q_up" { q.saturating_sub(1) } else { (q + 1).min(self.queue.len().saturating_sub(1)) };
                            self.queue.move_item(q, to);
                            self.show();
                            if let Some(i) = self.items.iter().position(|it| *it == Item::Queued(to)) {
                                self.choose_row(i);
                            }
                        }
                    }
                }
            }
            "p_rename" => {
                if let Some(Item::List(k)) = self.live.lists.get("list").and_then(|l| l.chosen).and_then(|i| self.items.get(i)).cloned() {
                    if let Some(p) = self.playlists.get(k) {
                        let mut e = Edit::new(p.name.clone());
                        e.select_all();
                        self.asking = Some(Ask::Rename(p.file.clone()));
                        self.live.dialog = Some(Dialog {
                            title: self.w("เปลี่ยนชื่อเพลย์ลิสต์", "Rename playlist"),
                            message: self.w("ชื่อใหม่", "New name"),
                            input: Some(e),
                            buttons: vec![("cancel".into(), self.w("ยกเลิก", "Cancel")), ("ok".into(), self.w("เปลี่ยนชื่อ", "Rename"))],
                            cancel: Some(0),
                            ..Dialog::default()
                        });
                    }
                }
            }
            "p_delete" => {
                if let Some(Item::List(k)) = self.live.lists.get("list").and_then(|l| l.chosen).and_then(|i| self.items.get(i)).cloned() {
                    if let Some(p) = self.playlists.get(k) {
                        self.asking = Some(Ask::Delete(p.file.clone()));
                        let msg = if self.en() { format!("Delete the playlist “{}”? Its songs stay in the library.", p.name) } else { format!("ลบเพลย์ลิสต์ “{}” ไหม เพลงในเพลย์ลิสต์ยังอยู่ในคลังเพลง", p.name) };
                        self.live.dialog = Some(Dialog {
                            title: self.w("ลบเพลย์ลิสต์", "Delete playlist"),
                            message: msg,
                            buttons: vec![("cancel".into(), self.w("ยกเลิก", "Cancel")), ("ok".into(), self.w("ลบ", "Delete"))],
                            cancel: Some(0),
                            ..Dialog::default()
                        });
                    }
                }
            }
            other => {
                if let Some(k) = other.strip_prefix("to_pl_").and_then(|n| n.parse::<usize>().ok()) {
                    let songs = self.chosen_songs();
                    if let Some(f) = self.playlists.get(k).map(|p| p.file.clone()) {
                        self.add_to_playlist(&f, songs);
                    }
                }
            }
        }
    }

    fn dialog(&mut self, id: &str, typed: Option<String>) {
        let ask = self.asking.take();
        if id != "ok" {
            return;
        }
        let typed = typed.unwrap_or_default().trim().to_string();
        let path_of = |t: &str, home: &Path| if let Some(rest) = t.strip_prefix('~') { home.join(rest.trim_start_matches('/')) } else { PathBuf::from(t) };
        match ask {
            Some(Ask::AddFolder) => {
                let p = path_of(&typed, &self.home);
                if !p.is_dir() {
                    self.say(if self.en() { format!("No folder “{}”", p.display()) } else { format!("ไม่พบโฟลเดอร์ “{}”", p.display()) });
                    return;
                }
                if !self.settings.folders.iter().any(|f| p.starts_with(f)) {
                    // a folder inside it already listed: the new one holds it
                    self.settings.folders.retain(|f| !f.starts_with(&p));
                    self.settings.folders.push(p);
                    self.keep();
                }
                self.settings_controls();
                self.rescan();
            }
            Some(Ask::OpenPath) => {
                let p = path_of(&typed, &self.home);
                self.play_files(&[p]);
            }
            Some(Ask::ImportPath) => {
                let p = path_of(&typed, &self.home);
                self.import_playlist(&p);
            }
            Some(Ask::NewPlaylist(songs)) => {
                let name = if typed.is_empty() { self.w("เพลย์ลิสต์ใหม่", "New playlist") } else { typed };
                let file = playlist::new_file(&self.pl_dir, &name);
                if self.save_playlist(&file, &songs) {
                    let n = songs.len();
                    let name = playlist::name_of(&file);
                    self.say(if self.en() { format!("Made “{name}” ({n} songs)") } else { format!("สร้าง “{name}” แล้ว ({n} เพลง)") });
                    if self.page == Page::Playlists {
                        self.show();
                    }
                }
            }
            Some(Ask::Rename(file)) => {
                if typed.is_empty() {
                    return;
                }
                let to = playlist::new_file(&self.pl_dir, &typed);
                if std::fs::rename(&file, &to).is_ok() {
                    self.playlists = playlist::all(&self.pl_dir);
                    if self.page == Page::Playlist(file) {
                        self.page = Page::Playlist(to);
                    }
                    self.show();
                }
            }
            Some(Ask::Delete(file)) => {
                // into the trash folder of the playlists (kept, not gone for ever)
                let trash = self.pl_dir.join(".deleted");
                let _ = std::fs::create_dir_all(&trash);
                let to = trash.join(file.file_name().unwrap_or_default());
                if std::fs::rename(&file, &to).is_err() {
                    let _ = std::fs::remove_file(&file);
                }
                self.playlists = playlist::all(&self.pl_dir);
                if self.page == Page::Playlist(file) {
                    self.page = Page::Playlists;
                }
                self.show();
            }
            Some(Ask::Nothing) | None => {}
        }
    }

    fn files_chosen(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        match self.picking {
            Pick::Import => self.import_playlist(&paths[0]),
            Pick::Play => self.play_files(&paths),
        }
    }

    fn takes_files(&self) -> bool {
        true
    }

    fn files_dropped(&mut self, _x: i32, _y: i32, files: Vec<PathBuf>) -> bool {
        self.play_files(&files);
        true
    }

    fn chose(&mut self, _id: &str, _index: usize) {}

    fn open_row(&mut self, id: &str, index: usize) {
        if id == "list" {
            self.open_item(index);
        }
    }

    fn list_part(&mut self, id: &str, hit: ListHit) {
        match hit {
            ListHit::Head(k) if id == "list" && !self.page.own_order() => {
                let Some(&by) = SORT_COLUMN.get(k) else { return };
                let desc = if self.sort.0 == by { !self.sort.1 } else { matches!(by, SortBy::Length | SortBy::Year) };
                self.sort = (by, desc);
                self.show();
            }
            ListHit::Action(i) if id == "folders" => {
                if i < self.settings.folders.len() {
                    let gone = self.settings.folders.remove(i);
                    self.lib.forget_under(&gone);
                    let _ = library::save_cache(&self.cache_file(), &self.lib.songs);
                    self.keep();
                    self.settings_controls();
                }
            }
            _ => {}
        }
    }

    fn context(&mut self, on: Option<&str>, x: i32, y: i32) -> bool {
        if on != Some("list") {
            return false;
        }
        let Some(i) = self.live.lists.get("list").and_then(|l| l.chosen) else { return false };
        let name = match self.items.get(i) {
            Some(Item::Song(_)) => "song",
            Some(Item::Queued(_)) => "queued",
            Some(Item::Group(_)) => "group",
            Some(Item::List(_)) => "list",
            None => return false,
        };
        self.menu_at(name, x, y);
        true
    }

    fn key(&mut self, k: Key) {
        let (_shift, ctrl) = phai_ui::drawn::mods();
        let in_find = self.live.focus.as_deref() == Some("find");
        match k {
            Key::Enter if in_find => {
                self.live.focus = Some("list".into());
            }
            Key::Escape if in_find => {
                self.clear_find();
                self.show();
                self.live.focus = Some("list".into());
            }
            Key::Escape => self.go_back_page(),
            Key::Enter => {
                if let Some(i) = self.live.lists.get("list").and_then(|l| l.chosen) {
                    self.open_item(i);
                }
            }
            Key::Char(' ') if !in_find => self.play_pause(),
            Key::Left if ctrl => Music::prev(self),
            Key::Right if ctrl => Music::next(self, false),
            Key::Left if !in_find && self.live.focus.as_deref() != Some("list") => self.seek_to(self.at - 5.0),
            Key::Right if !in_find && self.live.focus.as_deref() != Some("list") => self.seek_to(self.at + 5.0),
            Key::Delete if !in_find => match self.page {
                Page::Queue => self.menu("q_remove"),
                Page::Playlist(_) => self.menu("s_remove"),
                Page::Playlists => self.menu("p_delete"),
                _ => {}
            },
            Key::F(2) if self.page == Page::Playlists => self.menu("p_rename"),
            Key::Backspace if !in_find => self.go_back_page(),
            _ => {}
        }
    }

    fn pointer(&mut self, p: Pointer) -> bool {
        match p {
            Pointer::Down(x, y, _) => {
                let Some((c, v)) = FORM.slide(self.area, &mut self.live, x, y, None) else { return false };
                self.held = Some(c.id);
                self.slid(c.id, v, false);
                true
            }
            Pointer::Move(x, y) => {
                let Some(id) = self.held else { return false };
                let Some((_, v)) = FORM.slide(self.area, &mut self.live, x, y, Some(id)) else { return false };
                self.slid(id, v, false);
                true
            }
            Pointer::Up(x, y, _) => {
                let Some(id) = self.held.take() else { return false };
                let v = FORM.slide(self.area, &mut self.live, x, y, Some(id)).map(|(_, v)| v).unwrap_or(0.0);
                self.slid(id, v, true);
                true
            }
            Pointer::Wheel(x, y, _, dy) => {
                // the wheel over the volume turns it
                let on_volume = FORM.rect_live(self.area, &self.live, "volume").is_some_and(|r| r.contains(x, y)) || FORM.rect_live(self.area, &self.live, "mute").is_some_and(|r| r.contains(x, y));
                if on_volume {
                    self.set_volume(self.settings.volume - dy.signum() * 0.05);
                    return true;
                }
                false
            }
        }
    }

    fn paint(&mut self, _p: &mut dyn phai_surface::Painter, area: Rect) {
        self.area = area;
        self.covers_in_view();
    }

    fn busy(&self) -> bool {
        self.scan.is_some()
    }

    fn tick(&mut self) -> bool {
        let mut changed = self.take_found();
        changed |= self.media_keys();
        if self.art.take() {
            self.put_covers();
            self.bar_art();
            changed = true;
        }
        // the search, a moment after the typing stops
        if self.typed_at.is_some_and(|t| t.elapsed() > Duration::from_millis(120)) {
            self.typed_at = None;
            let words = self.live.edits.get("find").map(|e| e.text.clone()).unwrap_or_default();
            let q = library::query(&words);
            if q != self.query {
                self.query = q;
                if self.page == Page::Settings {
                    self.page = Page::Songs;
                }
                if let Some(l) = self.live.lists.get_mut("list") {
                    l.top = 0;
                    l.chosen = None;
                }
                self.show();
                changed = true;
            }
        }
        let mut events = Vec::new();
        if let Some(p) = &self.player {
            while let Ok(e) = p.events.try_recv() {
                events.push(e);
            }
        }
        changed |= !events.is_empty();
        for e in events {
            self.heard(e);
        }
        if let (Some(pl), Some(p)) = (&self.playing, &self.player) {
            if pl.started {
                if let Some(at) = p.position(pl.id) {
                    let before = self.at.floor();
                    self.at = at;
                    if at.floor() != before && self.held != Some("seek") {
                        self.times();
                        changed = true;
                    }
                }
            }
        }
        if self.note.as_ref().is_some_and(|(_, t)| t.elapsed() >= Duration::from_secs(6)) {
            self.note = None;
            self.counts();
            changed = true;
        }
        // where it is kept now and then (a power cut loses at most half a minute)
        if self.saved_at.elapsed() > Duration::from_secs(30) && self.playing.as_ref().is_some_and(|p| p.started) {
            self.keep();
        }
        changed
    }

    fn order(&mut self) -> Option<Order> {
        self.order.take()
    }

    fn closing(&mut self) {
        if let Some(s) = self.scan.take() {
            s.stop.store(true, Ordering::Relaxed);
        }
        self.keep();
        self.player = None;
    }
}

impl Music {
    /// How it plays told to whoever asks on the bus, and what a key asked of it done.
    fn media_keys(&mut self) -> bool {
        use phai_dbus::media::{Press, State, Status};
        let mut any = false;
        while let Some(p) = self.keys.asked() {
            any = true;
            match p {
                Press::PlayPause | Press::Play | Press::Pause => self.play_pause(),
                Press::Stop => self.stop(),
                Press::Next => Music::next(self, false),
                Press::Previous => Music::prev(self),
            }
        }
        let started = self.playing.as_ref().is_some_and(|p| p.started);
        let status = match (&self.playing, started && !self.paused) {
            (None, _) => Status::Stopped,
            (_, true) => Status::Playing,
            _ => Status::Paused,
        };
        let word = |id: &str| self.live.text.get(id).cloned().unwrap_or_default();
        self.keys.tell(State { status, title: word("np_title"), artist: word("np_artist"), next: self.queue.len() > 1, previous: !self.queue.is_empty() });
        any
    }

    /// A slider moved (`done`: let go).
    fn slid(&mut self, id: &str, v: f32, done: bool) {
        match id {
            "volume" => self.set_volume(v),
            "seek" => {
                let len = self.playing.as_ref().map(|p| p.seconds).unwrap_or(0.0);
                let at = v as f64 * len;
                self.live.text.insert("time_at".into(), library::clock(at));
                if done {
                    self.seek_to(at);
                }
            }
            _ => {}
        }
    }
}
