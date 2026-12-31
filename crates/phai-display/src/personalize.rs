//! แผงควบคุม › ปรับแต่ง (Personalization; the owner, 2026-12-12: "ใน windows มีเลือก theme ของเราก็
//! น่าจะมีให้เลือก theme ด้วยนะ มีเปลี่ยน background สีของหน้าต่าง ได้", the sketch accepted: "ทำตาม
//! ร่างเลย"): a ready theme, the wallpaper (the grove in the theme's colour, a picture, a plain
//! colour), light or dark, the accent, how see-through the glass is and the windows' colour.
//!
//! The look is Phai Studio's ([`phai_surface::look`], phai-theme's `look.rs`): kept per person in
//! `~/.config/phai/look`, the machine's own in `/etc/phai/look` for the login page and for people
//! who chose none. Set here, it recolours every form phai-display draws at once (the dock, the menu
//! bar, the menus, the window frames, แผงควบคุม itself); every program of the person's follows the
//! same file and draws again within a second; main.rs makes the wallpaper again when [`poll`] says.
//!
//! The page is control_panel.phf's (Phai Studio): this file says what its controls do and fills
//! them, it lays out and paints nothing itself.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use phai_surface::look::{self as sl, families, Fit, Look, Mode, Tint, Wallpaper, ACCENTS, PLAINS, SETS, WINDOWS};
use phai_surface::Live;

/// The colour of the grove now (the bamboo's own green when no look, or the grove's own theme).
pub fn tint() -> Tint {
    sl::palette().map(|p| p.tint()).unwrap_or(Tint::NONE)
}

/// The machine's local hour (for a look light by day).
pub fn local_hour() -> u8 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let local = now + phai_sys::tz::local_offset(now) as i64;
    (local.rem_euclid(86_400) / 3600) as u8
}

/// The page's parts: ปรับแต่ง itself, พื้นหลัง, สี.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sub {
    #[default]
    Main,
    Background,
    Colours,
}

/// A picture of the person's: where it is, when it was written, its pixels (RGBA).
struct Decoded {
    path: PathBuf,
    stamp: Option<SystemTime>,
    img: Arc<phai_image::Image>,
}

struct State {
    /// Whose look: their file and who they are (to give them the file); None: the machine's.
    file: PathBuf,
    owner: Option<crate::account::Account>,
    /// Whether what is chosen is written to `file` (not while only tried on: the preview, tests).
    keep: bool,
    /// The person's home, for their pictures (None: the login page's machine).
    home: Option<PathBuf>,
    look: Look,
    follow: sl::Follow,
    sub: Sub,
    /// How many times the look changed what the wallpaper is: main makes it again when it moves.
    wall_gen: u64,
    /// The page's own things changed (a thumbnail made), or the look's colours: drawn again.
    page_gen: u64,
    /// The two counts as main last saw them ([`poll`]).
    seen: (u64, u64),
    /// The chosen picture, decoded once.
    picture: Option<Decoded>,
    /// The newest pictures in their รูปภาพ (path, 84 x 50 RGBA), made in a thread.
    thumbs: Vec<(PathBuf, Vec<u8>)>,
    thumbs_rx: Option<std::sync::mpsc::Receiver<Vec<(PathBuf, Vec<u8>)>>>,
    /// The sets' pictures on ปรับแต่ง and, smaller, on หน้าแรก: always the same, made once.
    sets: Vec<Vec<u8>>,
    home_sets: Vec<Vec<u8>>,
    /// The theme colours' tiles (สี), each as it would be worn now.
    tiles: Vec<Vec<u8>>,
    /// The preview's picture and the look and wall it was made for.
    preview: Option<(Look, u64, Vec<u8>)>,
    /// What the tiles were made of: a light look, the theme, the wallpaper; None: none made yet.
    tiles_light: Option<(bool, String, Wallpaper)>,
    /// Phai's own wallpapers, small, in the colours worn.
    ours: Vec<Vec<u8>>,
    /// หน้าแรก's picture of the machine's wallpaper (with what it was made for).
    home_wall: Option<(Look, u64, Vec<u8>)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// One test at a time may try a look on: `STATE` and phai-surface's own look are the machine's, one
/// for the whole program, so two tests that set them race (the themes' tiles came out as another
/// test's look). Every test that calls `try_on`, `show_part` or `fill`/`fill_home` takes this first.
#[cfg(test)]
pub(crate) static TRYING: Mutex<()> = Mutex::new(());

/// The lock above, taken; a test that panicked while holding it does not stop the next.
#[cfg(test)]
pub(crate) fn trying() -> std::sync::MutexGuard<'static, ()> {
    let held = TRYING.lock().unwrap_or_else(|e| e.into_inner());
    // whatever look the test before it left (a light one turned the glass white under `behind`'s)
    phai_surface::look::set(None, 12, None);
    held
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| State {
        file: PathBuf::from(sl::MACHINE),
        owner: None,
        keep: false,
        home: None,
        look: Look::default(),
        follow: sl::Follow::new(Some(PathBuf::from(sl::MACHINE))),
        sub: Sub::Main,
        wall_gen: 0,
        page_gen: 0,
        seen: (0, 0),
        picture: None,
        thumbs: Vec::new(),
        thumbs_rx: None,
        sets: Vec::new(),
        home_sets: Vec::new(),
        tiles: Vec::new(),
        preview: None,
        tiles_light: None,
        ours: Vec::new(),
        home_wall: None,
    });
    f(s)
}

/// A set's size on ปรับแต่ง, a theme colour's on สี, the thumbnails', the preview's.
pub const SET_TILE: (usize, usize) = (142, 64);
pub const TILE: (usize, usize) = (112, 58);
pub const OURS_TILE: (usize, usize) = (106, 74);
pub const THUMB: (usize, usize) = (84, 50);
pub const PREVIEW: (usize, usize) = (250, 156);
/// หน้าแรก's sets (ปรับแต่งเครื่อง) and its picture of the machine's wallpaper.
pub const HOME_TILE: (usize, usize) = (112, 58);
pub const HOME_WALL: (usize, usize) = (140, 88);
/// The most of a picture read (a photo is a few MB; a file of gigabytes is not one to show).
const MOST_BYTES: u64 = 64 << 20;
/// How many pictures of the folder are looked at for the newest (a folder of a hundred thousand
/// still answers at once).
const MOST_LOOKED: usize = 4000;

/// What is worn before anyone chooses, on the CD and installed: the bamboo grove, Phai's original, standing
/// still (the owner, 2026-12-23: "เปลี่ยนเป็นป่าไผ่เลย"; 2026-12-27, of its sway: "ใช่มันลายตา"). The lake and the others are there to choose.
pub fn first_look() -> Look {
    Look::default()
}

/// The login page and lock screen's look: the machine's (`/etc/phai/look`), else Phai's own.
pub fn for_machine() {
    with(|s| {
        s.file = PathBuf::from(sl::MACHINE);
        s.owner = None;
        s.keep = true;
        s.home = None;
        s.follow = sl::Follow::new(Some(s.file.clone()));
        s.thumbs.clear();
        s.thumbs_rx = None;
        load(s);
    });
}

/// The look of the person named in /etc/phai/desktop-user (after they log in): their own file,
/// else the machine's, else Phai's own.
pub fn for_person() {
    let who = (|| {
        let name = std::fs::read_to_string(crate::account::DESKTOP_USER).ok()?;
        let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
        let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
        crate::account::find(&passwd, &group, name.trim())
    })();
    let Some(a) = who else { return for_machine() };
    let home = PathBuf::from(&a.home);
    with(|s| {
        s.file = home.join(".config/phai/look");
        s.owner = Some(a);
        s.keep = true;
        s.home = Some(home);
        s.follow = sl::Follow::new(Some(s.file.clone()));
        s.thumbs.clear();
        s.thumbs_rx = None;
        load(s);
    });
}

/// Reads the look of `s.file` (else the machine's, else Phai's own) and sets it.
fn load(s: &mut State) {
    let look = sl::read(&s.file).or_else(|| sl::read(Path::new(sl::MACHINE))).unwrap_or_else(first_look);
    // the follower has seen the file as it is now
    s.follow.seen_now();
    apply(s, look);
}

/// Sets `look` as the one drawn: the picture's colour worked out first when the accent comes from
/// it; the wallpaper made again when it changed.
fn apply(s: &mut State, look: Look) {
    let accent = if look.accent_from_picture && look.wallpaper == Wallpaper::Picture {
        decoded(s, &look.picture).map(|img| {
            let small = phai_image::resize(&img, 64, 40);
            let px: Vec<u32> = small.rgba.chunks_exact(4).map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
            sl::accent_of(&px)
        })
    } else {
        None
    }
    .flatten();
    // the wallpaper only for what it is made of (a theme's colour, light or dark, the picture...):
    // the glass or an accent dragged along draws again without making it again
    let tint_was = sl::palette().map(|p| (p.hue, p.sat, p.light, p.plain));
    let changed = sl::set(Some(&look), local_hour(), accent);
    let tint_now = sl::palette().map(|p| (p.hue, p.sat, p.light, p.plain));
    let wall = |l: &Look| (l.wallpaper, l.picture.clone(), l.fit);
    if tint_was != tint_now || wall(&s.look) != wall(&look) {
        s.wall_gen += 1;
    } else if changed {
        s.page_gen += 1;
    }
    s.look = look;
    #[cfg(target_os = "linux")]
    if s.owner.is_some() {
        // root's own folder: the programs run as root read it there, never in the person's home
        if let Err(e) = sl::write(Path::new(SHARED), &s.look) {
            eprintln!("phai-display: {SHARED}: {e}");
        }
    }
}

/// The look of the person at the screen, for the programs phai-display runs as root after the
/// owner's password (Phai Users...): given to them as `PHAI_LOOK` (phai_surface::look::person_path),
/// so their windows follow it; theirs was root's own, whatever the person had chosen. Beside the
/// GTK look (gtk_look.rs) in the folder phai-display keeps there.
pub const SHARED: &str = "/run/phai-look/look";

/// The look chosen in แผงควบคุม: drawn at once and written to the person's file (theirs, so their
/// programs follow it).
fn choose(s: &mut State, look: Look) {
    if look == s.look {
        return;
    }
    apply(s, look);
    if !s.keep {
        return;
    }
    // in the person's home with the person's rights: written as root and given to them after, a link
    // from ~/.config/phai to /etc gave them /etc (found 2026-12-19)
    let kept = match &s.owner {
        Some(a) => crate::account::as_person(a, || sl::write(&s.file, &s.look)),
        None => sl::write(&s.file, &s.look),
    };
    if let Err(e) = kept {
        eprintln!("phai-display: the look could not be kept in {}: {e}", s.file.display());
    }
    // the follower has seen what was written: not read again as a change
    s.follow.seen_now();
}

/// What changed since main last asked (main.rs calls it each turn of its loop).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Nothing.
    None,
    /// The look's wallpaper: made again, everything drawn again.
    Look,
    /// The look's colours or แผงควบคุม's page (a thumbnail ready): everything drawn again.
    Redraw,
}

/// Looks at the person's file (at most once a second: another program may change it) and the hour
/// (a look light by day), and at the thumbnails being made: what changed since it was last asked.
pub fn poll() -> Change {
    with(|s| {
        let key = |s: &State| (sl::palette().map(|p| (p.hue, p.sat, p.light, p.plain)), s.look.wallpaper, s.look.picture.clone(), s.look.fit);
        let before = key(s);
        if s.follow.poll_with(Instant::now(), local_hour) {
            let look = s.follow.look().cloned().or_else(|| sl::read(Path::new(sl::MACHINE))).unwrap_or_else(first_look);
            // set by the follower already (another program wrote it, or the hour turned a look light
            // by day); again here with the picture's colour
            apply(s, look);
            if key(s) != before {
                s.wall_gen += 1;
            } else {
                s.page_gen += 1;
            }
        }
        if let Some(rx) = &s.thumbs_rx {
            if let Ok(t) = rx.try_recv() {
                s.thumbs = t;
                s.thumbs_rx = None;
                s.page_gen += 1;
            }
        }
        let out = if s.wall_gen != s.seen.0 {
            Change::Look
        } else if s.page_gen != s.seen.1 {
            Change::Redraw
        } else {
            Change::None
        };
        s.seen = (s.wall_gen, s.page_gen);
        out
    })
}

/// Whether the login page's lake or grove moves (the look's wind, and one of them to move).
pub fn wind() -> bool {
    with(|s| s.look.wind && matches!(s.look.wallpaper, Wallpaper::Lake | Wallpaper::Grove))
}

/// The look now.
pub fn look() -> Look {
    with(|s| s.look.clone())
}

/// The chosen picture, decoded once (None: none, gone, too big or not a picture).
fn decoded(s: &mut State, path: &str) -> Option<Arc<phai_image::Image>> {
    if path.is_empty() {
        return None;
    }
    let p = PathBuf::from(path);
    let meta = std::fs::metadata(&p).ok().filter(|m| m.is_file() && m.len() <= MOST_BYTES)?;
    let stamp = meta.modified().ok();
    if let Some(d) = &s.picture {
        if d.path == p && d.stamp == stamp {
            return Some(d.img.clone());
        }
    }
    let img = Arc::new(phai_image::decode(&std::fs::read(&p).ok()?).ok()?);
    s.picture = Some(Decoded { path: p, stamp, img: img.clone() });
    Some(img)
}

/// The wallpaper at `w` x `h` (0x00RRGGBB): the lake or the grove in the theme's colour, the picture laid as
/// the look says over its plain colour, or the plain colour; the lake when the picture cannot be
/// read.
pub fn wall(w: usize, h: usize) -> std::sync::Arc<Vec<u32>> {
    use std::sync::Arc;
    let (look, pal) = with(|s| (s.look.clone(), sl::palette()));
    let plain = pal.map(|p| p.plain).unwrap_or(phai_surface::sheet::Color::rgb(0x08, 0x12, 0x0c));
    let plain_px = (plain.r as u32) << 16 | (plain.g as u32) << 8 | plain.b as u32;
    match look.wallpaper {
        Wallpaper::Plain => Arc::new(vec![plain_px; w * h]),
        Wallpaper::Picture => match with(|s| decoded(s, &look.picture)) {
            Some(img) => Arc::new(place(&img, w, h, look.fit, plain_px)),
            None => crate::lake::lake(w, h),
        },
        Wallpaper::Lake => crate::lake::lake(w, h),
        // the green grove kept for theme switches is the wallpaper itself, not a copy of it
        Wallpaper::Grove => crate::bamboo::grove_shared(w, h, 0x5EED_0B5),
        ours => crate::scenes::shared(ours, w, h, tint()),
    }
}

/// `img` laid on `w` x `h` as `fit` says, `plain` where it does not cover.
pub fn place(img: &phai_image::Image, w: usize, h: usize, fit: Fit, plain: u32) -> Vec<u32> {
    let mut out = vec![plain; w * h];
    let (sw, sh) = (img.width.max(1), img.height.max(1));
    if w == 0 || h == 0 || img.rgba.len() < sw * sh * 4 {
        return out;
    }
    // the part of the picture taken, and where it goes on the screen
    let (src, dst) = match fit {
        Fit::Stretch => ((0, 0, sw, sh), (0, 0, w, h)),
        Fit::Fill => {
            let k = (w as f32 / sw as f32).max(h as f32 / sh as f32);
            let (cw, ch) = (((w as f32 / k).round() as usize).clamp(1, sw), ((h as f32 / k).round() as usize).clamp(1, sh));
            (((sw - cw) / 2, (sh - ch) / 2, cw, ch), (0, 0, w, h))
        }
        Fit::Fit => {
            let k = (w as f32 / sw as f32).min(h as f32 / sh as f32);
            let (dw, dh) = (((sw as f32 * k).round() as usize).clamp(1, w), ((sh as f32 * k).round() as usize).clamp(1, h));
            ((0, 0, sw, sh), ((w - dw) / 2, (h - dh) / 2, dw, dh))
        }
        Fit::Center => {
            let (cw, ch) = (sw.min(w), sh.min(h));
            (((sw - cw) / 2, (sh - ch) / 2, cw, ch), ((w - cw) / 2, (h - ch) / 2, cw, ch))
        }
    };
    let (sx, sy, cw, ch) = src;
    let mut part = phai_image::Image { width: cw, height: ch, rgba: vec![0; cw * ch * 4] };
    for y in 0..ch {
        let from = ((sy + y) * sw + sx) * 4;
        part.rgba[y * cw * 4..(y + 1) * cw * 4].copy_from_slice(&img.rgba[from..from + cw * 4]);
    }
    let (dx, dy, dw, dh) = dst;
    let sized = if (cw, ch) == (dw, dh) { part } else { phai_image::resize(&part, dw, dh) };
    for y in 0..dh {
        for x in 0..dw {
            let p = &sized.rgba[(y * dw + x) * 4..][..4];
            let a = p[3] as u32;
            let under = out[(dy + y) * w + dx + x];
            let mix = |s: u32, v: u8| ((under >> s & 0xff) * (255 - a) + v as u32 * a) / 255;
            out[(dy + y) * w + dx + x] = mix(16, p[0]) << 16 | mix(8, p[1]) << 8 | mix(0, p[2]);
        }
    }
    out
}

/// 0x00RRGGBB as RGBA.
fn rgba_of(px: &[u32]) -> Vec<u8> {
    px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect()
}

/// A swatch: one colour, RGBA.
fn swatch(c: phai_surface::sheet::Color, w: usize, h: usize) -> Vec<u8> {
    [c.r, c.g, c.b, 255].repeat(w * h)
}

/// The person's pictures folder: xdg-user-dirs' `XDG_PICTURES_DIR`, else รูปภาพ, else Pictures.
fn pictures_dir(home: &Path) -> Option<PathBuf> {
    let dirs = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let named = dirs.lines().find(|l| l.trim_start().starts_with("XDG_PICTURES_DIR")).and_then(|l| {
        let v = l.split_once('=')?.1.trim().trim_matches('"');
        Some(match v.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(v),
        })
    });
    named.into_iter().chain([home.join("รูปภาพ"), home.join("Pictures")]).find(|p| p.is_dir() && p != home)
}

/// The newest `n` pictures (PNG, JPEG) in `dir`, newest first; at most [`MOST_LOOKED`] looked at.
pub fn newest_pictures(dir: &Path, n: usize) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(SystemTime, PathBuf)> = rd
        .take(MOST_LOOKED)
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            [".png", ".jpg", ".jpeg"].iter().any(|x| name.ends_with(x))
        })
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file() && m.len() <= MOST_BYTES)?;
            Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), e.path()))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().take(n).map(|(_, p)| p).collect()
}

// ---------------------------------------------------------------------------------------------
// The page (control_panel.phf's lk_* controls)

/// ปรับแต่ง itself: the preview with light, dark or by the time under it, the nine sets, the rows that open พื้นหลัง and สี, the glass, the windows' opening and the fonts.
pub const MAIN: &[&str] = &[
    "lk_preview", "lk_shown", "lk_sets", "lk_set0", "lk_set1", "lk_set2", "lk_set3", "lk_set4", "lk_set5", "lk_set6", "lk_set7", "lk_set8", "lk_tmode", "g_look", "t_lk_bg", "lbl_lk_bg", "lk_go_bg", "l_lk0", "t_lk_col", "lbl_lk_col", "lk_go_col", "l_lk1", "t_lk_glass", "lbl_lk_glass", "lk_glass", "l_lk2", "t_look", "lbl_win", "win_anim", "g_fonts", "t_fonts", "lbl_fonts",
    "open_fonts",
];
/// พื้นหลัง.
pub const BACKGROUND: &[&str] = &[
    "lk_back", "lk_preview", "lk_ours", "lk_g0", "lk_g1", "lk_g2", "lk_g3", "g_lkb", "t_lkb0", "lbl_lk_kind", "lk_kind", "l_lkb0", "t_lkb1", "lbl_lk_pics", "lk_p0", "lk_p1", "lk_p2", "lk_p3", "lk_nopics", "l_lkb1", "t_lkb2", "lbl_lk_fit", "lk_fit", "l_lkb2", "t_lkb3", "lbl_lk_plain", "lk_s0", "lk_s1", "lk_s2", "lk_s3", "lk_s4",
    "lk_s5", "l_lkb3", "t_lkb4", "lbl_lk_wind", "lk_wind",
];
/// สี.
pub const COLOURS: &[&str] = &[
    "lk_back", "g_lkc", "t_lkc0", "lbl_lk_mode", "lk_mode", "l_lkc0", "t_lkc1", "lbl_lk_accent", "lk_a_auto", "lk_a0", "lk_a1", "lk_a2", "lk_a3", "lk_a4", "lk_a5", "lk_a6", "l_lkc1", "t_lkc2", "lbl_lk_frompic", "lk_frompic", "l_lkc2", "t_lkc3", "lbl_lk_window", "lk_w_auto",
    "lk_w0", "lk_w1", "lk_w2", "lk_w3", "lk_themes", "lk_t0", "lk_t1", "lk_t2", "lk_t3", "lk_t4", "lk_t5",
];

/// Every control of the page (all three parts).
pub fn all() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = MAIN.iter().chain(BACKGROUND).chain(COLOURS).copied().collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// `look` drawn without keeping it in any file (the preview example, tests).
pub fn try_on(look: Look) {
    with(|s| {
        s.keep = false;
        apply(s, look)
    });
}

/// One part of the page shown (the preview example, tests).
pub fn show_part(sub: Sub) {
    with(|s| s.sub = sub);
}

/// The page opened from its row: ปรับแต่ง itself.
pub fn open() {
    with(|s| s.sub = Sub::Main);
}

/// The part shown.
pub fn sub() -> Sub {
    with(|s| s.sub)
}

/// Fills the page (its part's controls shown, the rest hidden; what is chosen marked; the
/// pictures), in the desktop's language (`en`).
pub fn fill(l: &mut Live, en: bool) {
    with(|s| fill_in(s, l, en));
}

fn fill_in(s: &mut State, l: &mut Live, en: bool) {
    let shown: &[&str] = match s.sub {
        Sub::Main => MAIN,
        Sub::Background => BACKGROUND,
        Sub::Colours => COLOURS,
    };
    for id in all() {
        if shown.contains(&id) {
            l.hidden.remove(id);
        } else {
            l.hidden.insert(id.to_string());
        }
    }
    let look = s.look.clone();
    let check = |l: &mut Live, id: &str, on: bool| {
        if on {
            l.checked.insert(id.to_string());
        } else {
            l.checked.remove(id);
        }
    };
    let page = if en { "Personalize" } else { "ปรับแต่ง" };
    // the page's title says the part: ปรับแต่ง › พื้นหลัง
    match s.sub {
        Sub::Main => l.set_text("title", page),
        Sub::Background => l.set_text("title", format!("{page} › {}", if en { "Background" } else { "พื้นหลัง" })),
        Sub::Colours => l.set_text("title", format!("{page} › {}", if en { "Colours" } else { "สี" })),
    }
    // the nine sets: a picture and its colours together, the one worn ringed (none, once mixed by hand)
    if s.sets.is_empty() {
        s.sets = SETS.iter().map(|x| theme_tile(&Look::default().wear(x), SET_TILE)).collect();
    }
    let worn_set = look.set_worn();
    for (i, (x, px)) in SETS.iter().zip(&s.sets).enumerate() {
        let id = format!("lk_set{i}");
        l.set_image(&id, SET_TILE.0, SET_TILE.1, px.clone());
        l.set_text(&id, if en { x.en } else { x.th });
        check(l, &id, worn_set == Some(i));
    }
    // the six colour families (on สี): each its own picture and the name of the theme it gives now (its light
    // one on a light desktop, its dark one on a dark), the chosen one ringed; the picture stays
    tiles_as_now(s);
    let hour = local_hour();
    if s.tiles.is_empty() {
        s.tiles = families().map(|p| theme_tile(&s.look.choose(p.id), TILE)).collect();
    }
    for (i, (p, px)) in families().zip(&s.tiles).enumerate() {
        let id = format!("lk_t{i}");
        let worn = look.choose(p.id).preset_at(hour);
        l.set_image(&id, TILE.0, TILE.1, px.clone());
        l.set_text(&id, if en { worn.en } else { worn.th });
        check(l, &id, look.theme == p.id);
    }
    l.set_items("lk_tmode", mode_words(en));
    l.choose("lk_tmode", Some(mode_index(look.mode)));
    // the preview: the wallpaper as it is, a window of the look on it
    let wall_gen = s.wall_gen;
    let fresh = s.preview.as_ref().is_some_and(|(pl, g, _)| *pl == look && *g == wall_gen);
    if !fresh {
        let wall = preview_wall(s, &look, PREVIEW);
        // no look set (the machine with none): Phai's own
        let pal = sl::palette().unwrap_or_else(|| look.palette(local_hour(), None));
        let px = phai_surface::look::tile(&wall, PREVIEW.0, PREVIEW.1, &pal);
        s.preview = Some((look.clone(), wall_gen, rgba_of(&px)));
    }
    if let Some((_, _, px)) = &s.preview {
        l.set_image("lk_preview", PREVIEW.0, PREVIEW.1, px.clone());
    }
    // the rows' words: what is chosen now
    let preset = look.preset_at(hour);
    let kind = |k: Wallpaper| match (k, en) {
        (Wallpaper::Lake, false) => "ทะเลสาบ",
        (Wallpaper::Lake, true) => "Moon over a lake",
        (Wallpaper::Grove, false) => "ป่าไผ่",
        (Wallpaper::Grove, true) => "Bamboo grove",
        (Wallpaper::Dawn, false) => "หมอกเช้า",
        (Wallpaper::Dawn, true) => "Morning mist",
        (Wallpaper::Ribbon, false) => "ริ้วแสง",
        (Wallpaper::Ribbon, true) => "Ribbons of light",
        (Wallpaper::Picture, false) => "ภาพ",
        (Wallpaper::Picture, true) => "Picture",
        (Wallpaper::Plain, false) => "สีเรียบ",
        (Wallpaper::Plain, true) => "Plain colour",
    };
    l.set_text("lk_go_bg", format!("{}  ›", kind(look.wallpaper)));
    let mode = match (look.mode, en) {
        (Mode::Light, false) => "สว่าง",
        (Mode::Dark, false) => "มืด",
        (Mode::Auto, false) => "ตามเวลา",
        (Mode::Light, true) => "Light",
        (Mode::Dark, true) => "Dark",
        (Mode::Auto, true) => "By the time",
    };
    l.set_text("lk_go_col", format!("{mode} · {}  ›", if en { preset.en } else { preset.th }));
    l.value.insert("lk_glass".into(), look.glass as f32 / 100.0);
    // พื้นหลัง
    l.set_items("lk_kind", if en { vec!["Phai's".into(), "Yours".into(), "Plain".into()] } else { vec!["ภาพของไผ่".into(), "ภาพของคุณ".into(), "สีเรียบ".into()] });
    l.choose("lk_kind", Some(match look.wallpaper { Wallpaper::Picture => 1, Wallpaper::Plain => 2, _ => 0 }));
    // Phai's own, each as it is in the colours worn now
    if s.sub == Sub::Background && s.ours.is_empty() {
        let t = sl::palette().unwrap_or_else(|| look.palette(hour, None)).tint();
        s.ours = crate::scenes::OURS.iter().map(|o| rgba_of(&crate::scenes::still(o.0, OURS_TILE.0, OURS_TILE.1, t))).collect();
    }
    for (i, (o, px)) in crate::scenes::OURS.iter().zip(&s.ours).enumerate() {
        let id = format!("lk_g{i}");
        l.set_image(&id, OURS_TILE.0, OURS_TILE.1, px.clone());
        l.set_text(&id, if en { o.2 } else { o.1 });
        check(l, &id, look.wallpaper == o.0);
    }
    l.set_items("lk_fit", if en { vec!["Fill".into(), "Fit".into(), "Stretch".into(), "Centre".into()] } else { vec!["เต็มจอ".into(), "พอดีจอ".into(), "ยืด".into(), "กลางจอ".into()] });
    l.choose("lk_fit", Some(match look.fit { Fit::Fill => 0, Fit::Fit => 1, Fit::Stretch => 2, Fit::Center => 3 }));
    let plain_now = look.plain.or(preset.plain).or_else(|| sl::palette().map(|p| p.plain));
    for (i, c) in PLAINS.iter().enumerate() {
        let id = format!("lk_s{i}");
        l.set_image(&id, 28, 28, swatch(*c, 28, 28));
        check(l, &id, look.wallpaper == Wallpaper::Plain && plain_now == Some(*c));
    }
    check(l, "lk_wind", look.wind);
    // the newest pictures of their รูปภาพ: made in a thread the first time the part shows
    if s.sub == Sub::Background && s.thumbs.is_empty() && s.thumbs_rx.is_none() {
        if let Some(dir) = s.home.as_deref().and_then(pictures_dir) {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let thumbs = newest_pictures(&dir, 4)
                    .into_iter()
                    .filter_map(|p| {
                        let img = phai_image::decode(&std::fs::read(&p).ok()?).ok()?;
                        Some((p, rgba_of(&place(&img, THUMB.0, THUMB.1, Fit::Fill, 0))))
                    })
                    .collect();
                let _ = tx.send(thumbs);
            });
            s.thumbs_rx = Some(rx);
        }
    }
    for i in 0..4 {
        let id = format!("lk_p{i}");
        match s.thumbs.get(i) {
            Some((p, px)) => {
                l.set_image(&id, THUMB.0, THUMB.1, px.clone());
                check(l, &id, look.wallpaper == Wallpaper::Picture && Path::new(&look.picture) == p);
            }
            None => {
                l.clear_image(&id);
                l.hidden.insert(id);
            }
        }
    }
    if s.sub == Sub::Background && s.thumbs.is_empty() {
        let words = match (s.thumbs_rx.is_some(), s.home.is_some(), en) {
            (true, _, false) => "กำลังดูภาพในโฟลเดอร์ รูปภาพ…",
            (true, _, true) => "Looking at the Pictures folder…",
            (false, true, false) => "ไม่มีภาพ PNG หรือ JPEG ในโฟลเดอร์ รูปภาพ",
            (false, true, true) => "No PNG or JPEG pictures in the Pictures folder",
            (false, false, false) => "เข้าสู่ระบบก่อน แล้วเลือกภาพของคุณได้",
            (false, false, true) => "Log in to choose a picture of yours",
        };
        l.set_text("lk_nopics", words);
    } else {
        l.hidden.insert("lk_nopics".into());
    }
    // สี
    l.set_items("lk_mode", mode_words(en));
    l.choose("lk_mode", Some(mode_index(look.mode)));
    check(l, "lk_a_auto", look.accent.is_none() && !look.accent_from_picture);
    for (i, c) in ACCENTS.iter().enumerate() {
        let id = format!("lk_a{i}");
        l.set_image(&id, 28, 28, swatch(*c, 28, 28));
        check(l, &id, look.accent == Some(*c) && !look.accent_from_picture);
    }
    check(l, "lk_frompic", look.accent_from_picture);
    if look.wallpaper != Wallpaper::Picture {
        l.off.insert("lk_frompic".into());
    } else {
        l.off.remove("lk_frompic");
    }
    check(l, "lk_w_auto", look.window.is_none());
    for (i, c) in WINDOWS.iter().enumerate() {
        let id = format!("lk_w{i}");
        l.set_image(&id, 28, 28, swatch(*c, 28, 28));
        check(l, &id, look.window == Some(*c));
    }
}

/// Light, dark, by the time: the words of ปรับแต่ง's two mode switches (under the preview, and on สี).
fn mode_words(en: bool) -> Vec<String> {
    if en { vec!["Light".into(), "Dark".into(), "By the time".into()] } else { vec!["สว่าง".into(), "มืด".into(), "ตามเวลา".into()] }
}

/// A mode's place among [`mode_words`].
fn mode_index(m: Mode) -> usize {
    match m {
        Mode::Light => 0,
        Mode::Dark => 1,
        Mode::Auto => 2,
    }
}

/// The tiles show what choosing each theme gives now: light ones on a light desktop, dark on a dark.
fn tiles_as_now(s: &mut State) {
    let now = Some((s.look.is_light(local_hour()), s.look.theme.clone(), s.look.wallpaper));
    if s.tiles_light != now {
        s.tiles_light = now;
        s.tiles.clear();
        s.ours.clear();
    }
}

/// A theme's tile: its own wallpaper (the grove in its colour, or its plain colour) with a window
/// of its glass and its accent on it.
fn theme_tile(look: &Look, (w, h): (usize, usize)) -> Vec<u8> {
    let pal = look.palette(local_hour(), None);
    let c = pal.plain;
    let wall: Vec<u32> = match look.wallpaper {
        Wallpaper::Plain => vec![(c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32; w * h],
        ours => crate::scenes::still(ours, w, h, pal.tint()),
    };
    rgba_of(&phai_surface::look::tile(&wall, w, h, &pal))
}

/// หน้าแรก's part of the look (Windows Settings' "Personalize your device"): the first six sets, a
/// click on one choosing it as on ปรับแต่ง, and the machine's own wallpaper small beside its name.
pub fn fill_home(l: &mut Live, en: bool) {
    with(|s| {
        if s.home_sets.is_empty() {
            s.home_sets = SETS.iter().take(6).map(|x| theme_tile(&Look::default().wear(x), HOME_TILE)).collect();
        }
        let worn_set = s.look.set_worn();
        for (i, (x, px)) in SETS.iter().zip(&s.home_sets).enumerate() {
            let id = format!("h_t{i}");
            l.set_image(&id, HOME_TILE.0, HOME_TILE.1, px.clone());
            l.set_text(&id, if en { x.en } else { x.th });
            if worn_set == Some(i) {
                l.checked.insert(id);
            } else {
                l.checked.remove(&id);
            }
        }
        let look = s.look.clone();
        let wall_gen = s.wall_gen;
        if !s.home_wall.as_ref().is_some_and(|(pl, g, _)| *pl == look && *g == wall_gen) {
            let wall = preview_wall(s, &look, HOME_WALL);
            s.home_wall = Some((look, wall_gen, rgba_of(&wall)));
        }
        if let Some((_, _, px)) = &s.home_wall {
            l.set_image("machine_wall", HOME_WALL.0, HOME_WALL.1, px.clone());
        }
    })
}

/// The preview's wallpaper, small.
fn preview_wall(s: &mut State, look: &Look, (w, h): (usize, usize)) -> Vec<u32> {
    let pal = sl::palette();
    let plain = pal.map(|p| p.plain).unwrap_or(phai_surface::sheet::Color::rgb(0x08, 0x12, 0x0c));
    let plain_px = (plain.r as u32) << 16 | (plain.g as u32) << 8 | plain.b as u32;
    match look.wallpaper {
        Wallpaper::Plain => vec![plain_px; w * h],
        Wallpaper::Picture => match decoded(s, &look.picture) {
            Some(img) => place(&img, w, h, look.fit, plain_px),
            None => crate::lake::Lake::new(w, h).still(),
        },
        Wallpaper::Lake => crate::lake::Lake::new(w, h).still(),
        Wallpaper::Grove => crate::bamboo::grove(w, h, 0x5EED_0B5),
        ours => crate::scenes::still(ours, w, h, tint()),
    }
}

/// What a click on one of the page's controls does (`id`, the control; `l`, the form as it is
/// after the click: a combo's choice, a slider's value). True when it was the page's.
pub fn act(id: &str, l: &mut Live, en: bool) -> bool {
    with(|s| {
        let mut look = s.look.clone();
        let num = |p: &str| id.strip_prefix(p).and_then(|n| n.parse::<usize>().ok());
        match id {
            "lk_go_bg" => s.sub = Sub::Background,
            "lk_go_col" => s.sub = Sub::Colours,
            "lk_back" => s.sub = Sub::Main,
            "lk_glass" => look.glass = (l.value.get("lk_glass").copied().unwrap_or(1.0).clamp(0.0, 1.0) * 100.0).round() as u8,
            "lk_kind" => {
                look.wallpaper = match l.chosen_index("lk_kind") {
                    Some(1) => Wallpaper::Picture,
                    Some(2) => Wallpaper::Plain,
                    _ if look.wallpaper.is_ours() => look.wallpaper,
                    _ => Wallpaper::Grove,
                };
                // a picture asked for with none chosen yet: the newest of their folder
                if look.wallpaper == Wallpaper::Picture && look.picture.is_empty() {
                    match s.thumbs.first() {
                        Some((p, _)) => look.picture = p.to_string_lossy().into_owned(),
                        None => look.wallpaper = s.look.wallpaper,
                    }
                }
            }
            "lk_fit" => {
                look.fit = match l.chosen_index("lk_fit") {
                    Some(1) => Fit::Fit,
                    Some(2) => Fit::Stretch,
                    Some(3) => Fit::Center,
                    _ => Fit::Fill,
                }
            }
            "lk_wind" => look.wind = l.checked.contains("lk_wind"),
            "lk_mode" | "lk_tmode" => {
                look.mode = match l.chosen_index(id) {
                    Some(0) => Mode::Light,
                    Some(2) => Mode::Auto,
                    _ => Mode::Dark,
                }
            }
            "lk_a_auto" => {
                look.accent = None;
                look.accent_from_picture = false;
            }
            "lk_frompic" => look.accent_from_picture = l.checked.contains("lk_frompic") && look.wallpaper == Wallpaper::Picture,
            "lk_w_auto" => look.window = None,
            _ => {
                // a set, from ปรับแต่ง or from หน้าแรก's ปรับแต่งเครื่อง; a theme's colours alone, from สี
                if let Some(x) = num("lk_set").or_else(|| num("h_t")).and_then(|i| SETS.get(i)) {
                    look = look.wear(x);
                } else if let Some(p) = num("lk_t").and_then(|i| families().nth(i)) {
                    look = look.choose(p.id);
                } else if let Some(o) = num("lk_g").and_then(|i| crate::scenes::OURS.get(i)) {
                    look.wallpaper = o.0;
                } else if let Some(i) = num("lk_p") {
                    let Some((p, _)) = s.thumbs.get(i) else { return true };
                    look.picture = p.to_string_lossy().into_owned();
                    look.wallpaper = Wallpaper::Picture;
                } else if let Some(c) = num("lk_s").and_then(|i| PLAINS.get(i)) {
                    look.plain = Some(*c);
                    look.wallpaper = Wallpaper::Plain;
                } else if let Some(c) = num("lk_a").and_then(|i| ACCENTS.get(i)) {
                    look.accent = Some(*c);
                    look.accent_from_picture = false;
                } else if let Some(c) = num("lk_w").and_then(|i| WINDOWS.get(i)) {
                    look.window = Some(*c);
                } else {
                    return false;
                }
            }
        }
        choose(s, look);
        fill_in(s, l, en);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A theme's tile is the desktop it gives: light ones while the desktop is light, so nobody thinks a
    /// colour has no light look; made again when the mode changes.
    #[test]
    fn the_themes_tiles_are_light_on_a_light_desktop() {
        let _one = trying();
        let mean = |px: &[u8]| px.chunks_exact(4).map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64).sum::<u64>() / (px.len() as u64 / 4 * 3);
        let shades = |mode| {
            try_on(Look { mode, ..Look::default().choose("ocean") });
            let mut l = Live::default();
            fill(&mut l, false);
            with(|s| s.tiles.iter().map(|t| mean(t)).collect::<Vec<_>>())
        };
        let (dark, light) = (shades(Mode::Dark), shades(Mode::Light));
        // all six families follow, the bamboo's too: each its dark theme by night, its light by day
        assert_eq!((dark.len(), light.len()), (6, 6));
        for (i, f) in families().enumerate() {
            assert!(dark[i] < 110 && light[i] > 150, "{}: {} {}", f.id, dark[i], light[i]);
        }
    }

    /// A machine nobody chose a look on wears ป่าไผ่, dark: no file, an empty or a broken one (the owner's Dell,
    /// 2026-12-21, came up purple); every id kept from before finds its own family, never another's.
    #[test]
    fn nothing_chosen_is_the_grove() {
        assert_eq!(first_look().wallpaper, Wallpaper::Grove);
        assert!(first_look().wind, "it moves on the login page until someone turns that off");
        for l in [Look::default(), Look::parse(""), Look::parse("theme =\nmode = ???\n"), Look::parse("theme = no-such-theme\n")] {
            assert_eq!((l.theme.as_str(), l.mode, l.wallpaper), ("grove", Mode::Dark, Wallpaper::Grove), "{l:?}");
            for hour in [0, 12, 23] {
                let p = l.preset_at(hour);
                assert_eq!((p.id, p.hue), ("grove", 150.0));
                // the grove stays green: a culm's green stays green, never purple
                let px = l.palette(hour, None).tint().apply_px(0x00_3c_7c_42);
                let (r, g, b) = (px >> 16 & 0xff, px >> 8 & 0xff, px & 0xff);
                assert!(g > r && g > b, "{px:06x}");
            }
        }
        for (old, family) in [("green", "grove"), ("blue", "ocean"), ("orange", "sunset"), ("purple", "royal"), ("grey", "graphite"), ("gray", "graphite"), ("pink", "lotus"), ("rose", "lotus")] {
            assert_eq!(Look::parse(&format!("theme = {old}\n")).theme, family, "{old}");
        }
        for p in phai_surface::look::PRESETS.iter() {
            let l = Look::parse(&format!("theme = {}\n", p.id));
            assert_eq!(l.theme, p.family, "{}", p.id);
            assert_eq!(l.preset_at(if p.light { 12 } else { 0 }).family, p.family);
        }
    }

    /// Nine sets on ปรับแต่ง, the first six on หน้าแรก too: a click wears the picture, the colours and light
    /// or dark together; mixed by hand after, none is ringed.
    #[test]
    fn a_click_wears_a_whole_set() {
        let _one = trying();
        try_on(Look::default());
        let mut l = Live::default();
        fill(&mut l, false);
        assert!((0..9).all(|i| !l.text[&format!("lk_set{i}")].is_empty()));
        assert_eq!(look().set_worn(), Some(0), "a new machine wears the first set, ป่าไผ่");
        assert!(l.checked.contains("lk_set0"), "and it is marked");
        for (i, x) in SETS.iter().enumerate() {
            assert!(act(&format!("lk_set{i}"), &mut l, false));
            assert_eq!((look().set_worn(), look().wallpaper), (Some(i), x.wallpaper), "{}", x.th);
            let ringed: Vec<&String> = l.checked.iter().filter(|c| c.starts_with("lk_set")).collect();
            assert_eq!(ringed, [&format!("lk_set{i}")], "{}", x.th);
        }
        // blue bamboo from หน้าแรก, then its colours changed by hand
        assert!(act("h_t2", &mut l, false));
        fill_home(&mut l, false);
        assert_eq!((look().wallpaper, look().theme.as_str()), (Wallpaper::Grove, "ocean"));
        assert!(l.checked.contains("h_t2") && !l.checked.contains("h_t0"));
        assert_eq!(l.text["h_t2"], "ป่าไผ่สีน้ำเงิน");
        act("lk_t2", &mut l, false);
        assert_eq!((look().wallpaper, look().theme.as_str(), look().set_worn()), (Wallpaper::Grove, "sunset", None));
        assert!(!l.checked.iter().any(|c| c.starts_with("lk_set")));
        assert!(!act("lk_set9", &mut l, false), "past the nine: nobody's");
        try_on(Look::default());
    }

    /// The six colour families on สี, and light, dark or by the time: twelve themes. The tiles say the
    /// theme each gives now; a family clicked keeps the mode; the switch changes it.
    #[test]
    fn six_families_and_a_mode_make_twelve() {
        let _one = trying();
        try_on(Look { mode: Mode::Dark, ..Look::default() });
        let mut l = Live::default();
        fill(&mut l, false);
        assert_eq!(l.text.get("lk_t0").map(String::as_str), Some("ป่าไผ่"));
        assert_eq!(l.text.get("lk_t5").map(String::as_str), Some("บัวราตรี"));
        assert_eq!(l.chosen_index("lk_tmode"), Some(1));
        // light, from the switch beside the themes: the tiles name the light ones
        l.choose("lk_tmode", Some(0));
        assert!(act("lk_tmode", &mut l, false));
        assert_eq!(look().mode, Mode::Light);
        assert_eq!(l.text.get("lk_t0").map(String::as_str), Some("ป่าไผ่ยามเช้า"));
        assert_eq!(l.text.get("lk_t1").map(String::as_str), Some("ท้องฟ้า"));
        assert_eq!(l.chosen_index("lk_mode"), Some(0), "สี's switch says the same");
        // a family clicked: light stays light
        assert!(act("lk_t3", &mut l, false));
        assert_eq!((look().theme.as_str(), look().mode, look().preset_at(12).id), ("royal", Mode::Light, "queen"));
        assert!(l.checked.contains("lk_t3") && !l.checked.contains("lk_t0"));
        assert!(act("lk_t5", &mut l, false));
        assert_eq!(look().preset_at(12).id, "bloom");
        // by the time: the family's light one by day, its dark one by night
        l.choose("lk_tmode", Some(2));
        assert!(act("lk_tmode", &mut l, false));
        assert_eq!((look().mode, look().preset_at(12).id, look().preset_at(23).id), (Mode::Auto, "bloom", "lotus"));
        // a tile past the six is nobody's
        assert!(!act("lk_t9", &mut l, false));
        assert_eq!(look().theme, "lotus");
        try_on(Look::default());
    }

    #[test]
    fn a_picture_is_laid_as_the_look_says() {
        // 4 x 2, red on the left half, blue on the right
        let mut rgba = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                rgba.extend_from_slice(if x < 2 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
            }
        }
        let img = phai_image::Image { width: 4, height: 2, rgba };
        let plain = 0x00ff00;
        // fill a square: the middle columns, cut at the sides, nothing of the plain colour
        let f = place(&img, 4, 4, Fit::Fill, plain);
        assert!(!f.contains(&plain));
        // fit a square: plain above and below
        let f = place(&img, 4, 4, Fit::Fit, plain);
        assert_eq!(f[0], plain);
        assert_eq!(f[15], plain);
        assert_eq!(f[4] & 0xff0000, 0xff0000);
        // stretch: no plain
        assert!(!place(&img, 8, 8, Fit::Stretch, plain).contains(&plain));
        // centre on a larger screen: plain round it, the picture at its own size in the middle
        let c = place(&img, 8, 6, Fit::Center, plain);
        assert_eq!(c[0], plain);
        assert_eq!(c[2 * 8 + 2], 0xff0000);
        assert_eq!(c[2 * 8 + 5], 0x0000ff);
        // centre on a smaller screen: its middle
        let c = place(&img, 2, 2, Fit::Center, plain);
        assert_eq!(c, vec![0xff0000, 0x0000ff, 0xff0000, 0x0000ff]);
        // nothing to lay, nowhere to lay it, a broken picture: no panic
        assert!(place(&img, 0, 0, Fit::Fill, plain).is_empty());
        assert_eq!(place(&phai_image::Image { width: 3, height: 3, rgba: vec![] }, 2, 2, Fit::Fill, plain), vec![plain; 4]);
        // see-through over the plain colour
        let half = phai_image::Image { width: 1, height: 1, rgba: vec![255, 255, 255, 0] };
        assert_eq!(place(&half, 1, 1, Fit::Fill, plain), vec![plain]);
    }

    #[test]
    fn the_newest_pictures_of_a_folder() {
        let dir = std::env::temp_dir().join(format!("phai-pics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub.jpg")).unwrap();
        for (i, n) in ["a.png", "b.JPG", "c.txt", "d.jpeg"].iter().enumerate() {
            std::fs::write(dir.join(n), [i as u8]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let names: Vec<String> = newest_pictures(&dir, 2).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["d.jpeg", "b.JPG"]);
        assert_eq!(newest_pictures(&dir, 10).len(), 3, "a folder named .jpg and a .txt are not pictures");
        assert!(newest_pictures(&dir.join("none"), 3).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
        // their folder: xdg's name, else รูปภาพ
        let home = std::env::temp_dir().join(format!("phai-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("รูปภาพ")).unwrap();
        assert_eq!(pictures_dir(&home), Some(home.join("รูปภาพ")));
        std::fs::create_dir_all(home.join(".config")).unwrap();
        std::fs::create_dir_all(home.join("ภาพของฉัน")).unwrap();
        std::fs::write(home.join(".config/user-dirs.dirs"), "XDG_PICTURES_DIR=\"$HOME/ภาพของฉัน\"\n").unwrap();
        assert_eq!(pictures_dir(&home), Some(home.join("ภาพของฉัน")));
        // xdg pointing at the home itself is no pictures folder
        std::fs::write(home.join(".config/user-dirs.dirs"), "XDG_PICTURES_DIR=\"$HOME/\"\n").unwrap();
        assert_eq!(pictures_dir(&home), Some(home.join("รูปภาพ")));
        let _ = std::fs::remove_dir_all(&home);
    }
}
