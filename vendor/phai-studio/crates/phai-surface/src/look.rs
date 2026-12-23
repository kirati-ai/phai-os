//! The system's look, changed while programs run (แผงควบคุม › ปรับแต่ง; phai-os's session,
//! 2026-12-12): a person's theme, accent, glass and window colour ([`phai_theme::look::Look`]) laid
//! over every sheet as the standard variables, so Phai OS's own look (`phai:os`), the desktop's
//! sheet and every form's are read again with them, at once, in every program that draws with
//! phai-surface.
//!
//! One process holds one look ([`set`]); each change is a new generation, and each sheet is read
//! again once for it ([`phai_theme::Theme::following`]), so a hundred windows open cost a hundred
//! readings once, never at every drawing. A program follows the person's file with [`Follow`]:
//! phai-display writes it, every other program sees it change and draws again.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

pub use phai_theme::look::{accent_of, families, hsl, tile, variant, Fit, Look, Mode, Palette, Preset, Set, Tint, Wallpaper, ACCENTS, FAMILY_NAMES, PLAINS, PRESETS, SETS, WINDOWS};
use phai_theme::Color;

use crate::{Rgb, Theme};

struct Now {
    generation: u64,
    look: Option<Look>,
    palette: Option<Palette>,
    /// Its variables (None: no look, every sheet as written).
    vars: Option<Arc<Vec<(String, String)>>>,
    /// The glass's light rim and its deep inside (0xRRGGBB), the look's or Look 2's.
    rim: u32,
    deep: u32,
}

// One look a process; each test thread its own, so tests that set one do not change what the
// others draw.
#[cfg(not(test))]
static NOW: RwLock<Now> = RwLock::new(Now { generation: 0, look: None, palette: None, vars: None, rim: RIM, deep: DEEP });
#[cfg(not(test))]
fn now<R>(f: impl FnOnce(&RwLock<Now>) -> R) -> R {
    f(&NOW)
}
#[cfg(test)]
thread_local! {
    static NOW: RwLock<Now> = const { RwLock::new(Now { generation: 0, look: None, palette: None, vars: None, rim: RIM, deep: DEEP }) };
}
#[cfg(test)]
fn now<R>(f: impl FnOnce(&RwLock<Now>) -> R) -> R {
    NOW.with(f)
}

/// The look laid over every sheet now, at `hour` (the machine's local hour, for a look light by
/// day), with `picture_accent` (the wallpaper picture's own colour, [`accent_of`]); None: none,
/// every sheet as written. True when it changed what is drawn (a new generation).
pub fn set(look: Option<&Look>, hour: u8, picture_accent: Option<Color>) -> bool {
    let palette = look.map(|l| l.palette(hour, picture_accent));
    now(|n| {
        let mut now = n.write().unwrap_or_else(|e| e.into_inner());
        if now.look.as_ref() == look && now.palette == palette {
            return false;
        }
        now.generation += 1;
        now.look = look.cloned();
        now.vars = palette.map(|p| Arc::new(p.vars()));
        (now.rim, now.deep) = match &palette {
            // a mint of the theme's hue on dark (Look 2's is hue 150's), its deep shade on light
            Some(p) => {
                let rim = if p.light { crate::look::hsl(p.hue, 0.45 * p.sat, 0.32) } else { crate::look::hsl(p.hue, p.sat, 0.794) };
                let deep = p.window;
                ((rim.r as u32) << 16 | (rim.g as u32) << 8 | rim.b as u32, (deep.r as u32) << 16 | (deep.g as u32) << 8 | deep.b as u32)
            }
            None => (RIM, DEEP),
        };
        now.palette = palette;
        true
    })
}

/// Look 2's rim on glass (a light mint) and its deep green inside, when no look is set.
const RIM: u32 = 0x96ffc8;
const DEEP: u32 = 0x06120d;

/// The light rim of glass, `a` its alpha: a pale mint of the look's hue (Look 2's own when none),
/// deep on a light look. Every edge, line and outline on glass takes it, so none stays green.
pub fn rim(a: u8) -> u32 {
    let c = now(|n| n.read().map(|n| n.rim).unwrap_or(RIM));
    crate::rgba((c >> 16) as u8, (c >> 8) as u8, c as u8, a)
}

/// The deep inside of glass (a card, a heading row), `a` its alpha: the look's window colour.
pub fn deep(a: u8) -> u32 {
    let c = now(|n| n.read().map(|n| n.deep).unwrap_or(DEEP));
    crate::rgba((c >> 16) as u8, (c >> 8) as u8, c as u8, a)
}

/// Which look is laid over the sheets: 0 none yet, one more at each change.
pub fn generation() -> u64 {
    now(|n| n.read().map(|n| n.generation).unwrap_or(0))
}

/// The look now (None: none set).
pub fn current() -> Option<Look> {
    now(|n| n.read().ok().and_then(|n| n.look.clone()))
}

/// The look's colours now (None: none set, Phai OS's own).
pub fn palette() -> Option<Palette> {
    now(|n| n.read().ok().and_then(|n| n.palette))
}

/// The sheet `s` as the look now reads it: itself when no look is set.
pub fn follow(s: &crate::sheet::Sheet) -> Option<Arc<crate::sheet::Sheet>> {
    let (generation, vars) = now(|n| {
        let n = n.read().ok()?;
        Some((n.generation, n.vars.clone()?))
    })?;
    Some(s.following(generation, &vars))
}

fn rgb(c: Color) -> Rgb {
    (c.r, c.g, c.b)
}

/// A form's colours (`Live::theme`) as the look now has them: Phai OS's glass ones (`phai`) take
/// the look's words, accent, window and frost; a light or dark theme a program chose itself (Phai
/// Browser's) only the accent.
pub fn theme(t: Theme) -> Theme {
    let Some(p) = palette() else { return t };
    if !t.glass {
        return Theme { accent: rgb(p.accent), ..t };
    }
    let w = p.window;
    let toward = |c: Color, k: f32| rgb(w.mix(c, k));
    let mint = rgb(hsl(p.hue, p.sat, 0.794));
    let (ink, deep) = if p.light { (Color::rgb(0, 0, 0), Color::rgb(255, 255, 255)) } else { (Color::rgb(255, 255, 255), Color::rgb(0, 0, 0)) };
    Theme {
        text: rgb(p.text),
        dim: rgb(p.muted),
        accent: rgb(p.accent),
        window: rgb(w),
        // behind tabs a little deeper than the window, the tab shown a little lighter
        frame: toward(deep, 0.25),
        bar: toward(ink, 0.06),
        // the light under the pointer and on lines, and the rims: on dark the pale mint of the look's
        // hue (Look 2's own (150, 255, 200) for ป่าไผ่, as [`rim`]), never a fixed green under another
        // theme; on light the accent and the look's rim
        hover: if p.light { rgb(p.accent) } else { mint },
        field: toward(deep, if p.light { 0.6 } else { 0.55 }),
        rim: if p.light { rgb(p.rim) } else { mint },
        menu: toward(ink, 0.05),
        ..t
    }
}

/// Where a person's look is kept: `$XDG_CONFIG_HOME/phai/look`, else `~/.config/phai/look`.
/// `PHAI_LOOK` names the file instead: Phai Desktop gives it to the programs it runs as root after
/// the owner's password (Phai Users), so their windows wear the person's look and not root's own.
pub fn person_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PHAI_LOOK").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()) {
        return Some(PathBuf::from(x).join("phai/look"));
    }
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".config/phai/look"))
}

/// The machine's own look (the login page's, and a new person's first): `/etc/phai/look`.
pub const MACHINE: &str = "/etc/phai/look";

/// The look in `path`: None when there is none (or it cannot be read as text).
pub fn read(path: &Path) -> Option<Look> {
    // a look is a few lines: a huge file is not one
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    std::fs::read_to_string(path).ok().map(|t| Look::parse(&t))
}

/// Writes `look` to `path` whole or not at all (a file beside it renamed over it), its folder
/// made when missing: a program reading it never sees half.
pub fn write(path: &Path, look: &Look) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("new{}", std::process::id()));
    std::fs::write(&tmp, look.to_text())?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// A program following a look's file: [`Follow::poll`] looks at it at most once a second (its
/// time and size, one `stat`), reads it when it changed, and sets it ([`set`]); a look light by day
/// is set again when the hour turns it.
pub struct Follow {
    path: Option<PathBuf>,
    /// What the file was when last read: its time and size; None: not there.
    seen: Option<(SystemTime, u64)>,
    looked: Option<Instant>,
    look: Option<Look>,
    hour: u8,
}

impl Follow {
    /// Following `path` (None: nothing, as on a computer with no home).
    pub fn new(path: Option<PathBuf>) -> Follow {
        Follow { path, seen: None, looked: None, look: None, hour: 12 }
    }

    /// Following this person's own ([`person_path`]).
    pub fn person() -> Follow {
        Follow::new(person_path())
    }

    /// The look read last.
    pub fn look(&self) -> Option<&Look> {
        self.look.as_ref()
    }

    /// Takes the file as it is now as seen, setting nothing (a program that has just written it
    /// itself, or read it and set it its own way).
    pub fn seen_now(&mut self) {
        let Some(path) = &self.path else { return };
        self.seen = std::fs::metadata(path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
        self.look = self.seen.and_then(|_| read(path));
    }

    /// Looks again now if a second has gone by (`now`); `hour`, the local hour. True when the look
    /// drawn changed: draw again.
    pub fn poll(&mut self, now: Instant, hour: u8) -> bool {
        self.poll_with(now, || hour)
    }

    /// [`Follow::poll`], the local hour asked only when it looks (reading the zone costs).
    pub fn poll_with(&mut self, now: Instant, hour: impl FnOnce() -> u8) -> bool {
        if self.looked.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1)) {
            return false;
        }
        self.looked = Some(now);
        let hour = hour();
        let Some(path) = &self.path else { return false };
        let stamp = std::fs::metadata(path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
        let hour_turned = hour != self.hour && self.look.as_ref().is_some_and(|l| l.mode == Mode::Auto);
        self.hour = hour;
        if stamp == self.seen && !hour_turned {
            return false;
        }
        if stamp != self.seen {
            self.seen = stamp;
            self.look = stamp.and_then(|_| read(path));
        }
        // a look taken away: Phai OS's own again
        set(self.look.as_ref(), hour, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The glass's rim follows the look: Look 2's mint with none, the theme's hue on dark, a deep
    /// shade on light; the deep inside its window colour.
    #[test]
    fn the_rim_of_glass_follows_the_look() {
        set(None, 12, None);
        assert_eq!(rim(70), crate::rgba(0x96, 0xff, 0xc8, 70));
        assert_eq!(deep(200), crate::rgba(0x06, 0x12, 0x0d, 200));
        set(Some(&Look::default().choose("royal")), 12, None);
        let (r, g, b) = ((rim(255) >> 16) & 255, (rim(255) >> 8) & 255, rim(255) & 255);
        assert!(r > g && b > g && r > 150, "a pale violet: {r} {g} {b}");
        set(Some(&Look::default().choose("morning")), 12, None);
        let (r, g, b) = ((rim(255) >> 16) & 255, (rim(255) >> 8) & 255, rim(255) & 255);
        assert!(r + g + b < 3 * 128, "deep on a light look: {r} {g} {b}");
        set(None, 12, None);
    }

    #[test]
    fn a_new_look_is_a_new_generation_and_the_same_is_not() {
        let ocean = Look::default().choose("ocean");
        set(None, 12, None);
        let g0 = generation();
        assert!(set(Some(&ocean), 12, None));
        assert_eq!(generation(), g0 + 1);
        assert!(!set(Some(&ocean), 12, None));
        assert_eq!(current().as_ref(), Some(&ocean));
        // the glass of Phai OS reads with the ocean's accent
        let acc = ocean.palette(12, None).accent;
        let q = crate::sheet::Query { kind: "checkbox", classes: &[], id: None, state: crate::sheet::State::default() };
        assert_eq!(crate::sheet::glass().style(&q).accent_color, Some(acc));
        // a form's theme of glass takes the look's words and window
        let t = theme(Theme::PHAI);
        assert_eq!(t.accent, (acc.r, acc.g, acc.b));
        assert_ne!(t.window, Theme::PHAI.window);
        // a light theme a program chose: only the accent
        let l = theme(Theme::LIGHT);
        assert_eq!((l.text, l.window), (Theme::LIGHT.text, Theme::LIGHT.window));
        assert!(set(None, 12, None));
        assert_eq!(theme(Theme::PHAI), Theme::PHAI);
        assert_eq!(crate::sheet::glass().style(&q).accent_color, Some(phai_theme::parse_color("#10b981").unwrap()));
    }

    #[test]
    fn following_a_file_reads_it_once_a_change_and_lets_it_go_when_removed() {
        set(None, 12, None);
        let dir = std::env::temp_dir().join(format!("phai-look-{}", std::process::id()));
        let path = dir.join("phai/look");
        let _ = std::fs::remove_dir_all(&dir);
        let mut f = Follow::new(Some(path.clone()));
        let t0 = Instant::now();
        // no file: nothing changes
        assert!(!f.poll(t0, 12));
        write(&path, &Look::default().choose("sunset")).unwrap();
        // within the second: not looked at
        assert!(!f.poll(t0 + Duration::from_millis(500), 12));
        assert!(f.poll(t0 + Duration::from_millis(1100), 12));
        assert_eq!(current().unwrap().theme, "sunset");
        // unchanged: nothing
        assert!(!f.poll(t0 + Duration::from_millis(2200), 12));
        // auto turns dark at 18:00 with no change to the file
        let auto = Look { mode: Mode::Auto, ..Look::default().choose("sunset") };
        write(&path, &auto).unwrap();
        // a file of the same size written within the same tick of the clock is still seen as
        // changed when its time moved; make sure it did
        std::thread::sleep(Duration::from_millis(20));
        write(&path, &auto).unwrap();
        assert!(f.poll(t0 + Duration::from_millis(3300), 12));
        assert!(palette().unwrap().light);
        assert!(f.poll(t0 + Duration::from_millis(4400), 18));
        assert!(!palette().unwrap().light);
        // taken away: Phai OS's own
        std::fs::remove_file(&path).unwrap();
        assert!(f.poll(t0 + Duration::from_millis(5500), 18));
        assert!(current().is_none());
        // no leftover file beside it
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
        set(None, 12, None);
    }

    #[test]
    fn a_huge_or_odd_file_is_no_look() {
        let dir = std::env::temp_dir().join(format!("phai-look-odd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big");
        std::fs::write(&big, vec![b'a'; 100_000]).unwrap();
        assert_eq!(read(&big), None);
        assert_eq!(read(&dir), None);
        let bad = dir.join("bad");
        std::fs::write(&bad, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(read(&bad), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
