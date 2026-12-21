//! A ribbon (a panel of class `ribbon`): a row of tabs, and under the tab shown its groups of
//! commands, as an office program has them (docs/spec-office.md `Ribbon`). The panel's words say
//! what is on it, line by line:
//!
//! ```text
//! [ไฟล์ | file]                    a tab that opens the program's menu `file` (Backstage's place)
//! [หน้าแรก]                        a tab
//! [ออกแบบตาราง | context:table]    a contextual tab (Word's): hidden until the program shows `table`
//! [หัวกระดาษ | file | context]     `context` alone: the tab's own name is its id; the other part is its menu
//! คลิปบอร์ด | clipboard_more        a group (and the id its corner arrow sends, if it has one)
//!   big+ paste | วาง | paste        one big button: its id, words, icon; `+` its lower part a menu
//!   small cut | ตัด | cut           small ones stack up to three in a column
//!   icon bold | ตัวหนา | bold ; icon italic | ตัวเอียง | italic     a row of several
//!   box font_name | TH Sarabun | 140                                a box that opens a menu
//!   check ruler | ไม้บรรทัด                                          a tick
//!   number indent_left | ซ้าย | indent-left | 150                    a number with − and + (Word's เยื้อง)
//!   gallery style | ปกติ/หัวเรื่อง 1/ชื่อเรื่อง | 380                 a row of cards to choose from
//!   -                               a new column
//!   small save | บันทึก | disk | ? เก็บเอกสารนี้     `? words`: its tip's short words (Word's ScreenTip)
//! [แถบด่วน | quick]                 the quick access commands: not a tab, small icons at the tab row's right
//!   icon save | บันทึก | disk ; icon+ undo | เลิกทำ | undo
//! ```
//!
//! The ribbon folds to its tab row (Word's ย่อ ribbon: [`State::collapsed`], a double click on a tab or the
//! program's Ctrl+F1 through [`crate::Form::toggle_ribbon`]); a tab clicked then shows the ribbon until a command
//! is chosen or the window is clicked elsewhere ([`State::popped`]). Too narrow a window first takes the words off
//! the small buttons of the groups from the right (icons alone, their words their tips), then folds groups.
//!
//! After a kind, `+` splits the button (the main part does the command, the arrow opens its
//! menu) and `*` makes the whole button open the menu. Icons are the colour ones of
//! `ribbon-icons/` (Phai Studio's own set; [`icon`]), their words the theme's colour.
//!
//! What the program says: [`State`] in [`crate::Live::ribbons`] (the tab shown, the buttons
//! pressed in such as Bold, those that cannot be used now, what each box shows). What a click
//! does: [`crate::Form::press_ribbon`]. When the window is narrower than every group needs, the
//! groups from the right are folded, each into one button that opens a menu of its commands, as
//! an office program's ribbon does.
//!
//! A **contextual tab** (Word's "หัวกระดาษและท้ายกระดาษ" while a header is edited, "เค้าโครงตาราง" with the
//! caret in a table, "รูปแบบรูปภาพ" with a picture chosen) is in the row only while the program says so,
//! each time it lights the ribbon: [`State::set_contexts`]. It is drawn with the accent (its words, a
//! band above the contextual tabs) and, if the program asks, chosen when it first appears; when it goes
//! the tab before it comes back. The row never outgrows the window: tabs narrow, then the ordinary ones
//! not chosen leave it.

use crate::{fit, menu::MenuItem, rgba, Painter, Picture, Rect, Rgb, Theme};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// How a command is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// A big icon, its words under it.
    Big,
    /// A small icon and its words.
    Small,
    /// A small icon alone (its words are its tip).
    Icon,
    /// A box showing words (a font's name) that opens a menu.
    Box,
    /// A tick and its words.
    Check,
    /// A number with its icon and words, then the number in a field and − + beside it (Word's เค้าโครง >
    /// ย่อหน้า: เยื้องซ้าย, ระยะห่างก่อน). What it shows is [`State::boxes`] by its id (`0 ซม.`); − sends
    /// `<id>:down`, + `<id>:up`, a press on the rest its id (the program opens its window there, or a box to type).
    Number,
}

/// Whether a command opens a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drop {
    No,
    /// The main part does the command, the arrow opens its menu.
    Split,
    /// The whole button opens its menu.
    Whole,
}

/// One command on the ribbon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub size: Size,
    pub drop: Drop,
    pub id: String,
    pub words: String,
    pub icon: String,
    /// A box's width (0: its own).
    pub width: i32,
    /// Its KeyTip (`^V` in the panel's words; [`crate::keytips`]): empty, one is given it.
    pub tip: String,
    /// Its tip's short words (`? words`): what it does, under its name (Word's ScreenTip).
    pub about: String,
}

/// A row of cards to choose one of (a document's styles).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gallery {
    pub id: String,
    pub names: Vec<String>,
    pub width: i32,
    /// Its KeyTip (opens every card in a menu); empty: one is given it.
    pub tip: String,
}

/// What stands side by side in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Column {
    Big(Item),
    /// Up to three rows, each a few commands.
    Rows(Vec<Vec<Item>>),
    Gallery(Gallery),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    /// What its corner arrow sends (a dialog with everything of the group); empty: none.
    pub more: String,
    pub columns: Vec<Column>,
    /// The KeyTip of its corner arrow (`^FN` on the group's line); empty: one is given it.
    pub tip: String,
}

impl Group {
    /// Every command in it, in order (a gallery's cards as `id:n`), for its menu when folded.
    pub fn commands(&self) -> Vec<(String, String, Drop)> {
        let mut out = Vec::new();
        for c in &self.columns {
            match c {
                Column::Big(i) => out.push((i.id.clone(), i.words.clone(), i.drop)),
                Column::Rows(rows) => out.extend(rows.iter().flatten().map(|i| (i.id.clone(), i.words.clone(), i.drop))),
                Column::Gallery(g) => out.extend(g.names.iter().enumerate().map(|(n, w)| (format!("{}:{n}", g.id), w.clone(), Drop::No))),
            }
        }
        out
    }

    /// The icon that stands for it when folded: its first big button's, else the first it has.
    pub fn icon(&self) -> String {
        let big = self.columns.iter().find_map(|c| match c {
            Column::Big(i) => Some(i.icon.clone()),
            _ => None,
        });
        let any = || {
            self.columns.iter().find_map(|c| match c {
                Column::Rows(rows) => rows.iter().flatten().find(|i| !i.icon.is_empty()).map(|i| i.icon.clone()),
                _ => None,
            })
        };
        big.or_else(any).unwrap_or_else(|| "group-more".into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub name: String,
    /// A tab that opens the program's menu of this name instead of showing groups (ไฟล์).
    pub menu: String,
    /// A contextual tab's id (what the program names it in [`State::set_contexts`]); empty: an ordinary tab.
    pub context: String,
    pub groups: Vec<Group>,
    /// Its KeyTip (`[หน้าแรก | ^H]`, Word's letters); empty: one is given it.
    pub tip: String,
    /// `[แถบด่วน | quick]`: not a tab but the quick access commands, small icons at the tab row's right.
    pub quick: bool,
}

/// The ribbon the panel's words describe.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spec {
    pub tabs: Vec<Tab>,
}

impl Spec {
    /// The first tab that shows groups (the one shown at first).
    pub fn first_shown(&self) -> usize {
        self.tabs.iter().position(|t| t.menu.is_empty() && t.context.is_empty() && !t.quick).or_else(|| self.tabs.iter().position(|t| t.menu.is_empty() && !t.quick)).unwrap_or(0)
    }

    /// Whether tab `i` is in the row now: an ordinary tab always, a contextual one while the program shows it;
    /// the quick access commands never (they are not a tab).
    pub fn visible(&self, i: usize, st: Option<&State>) -> bool {
        self.tabs.get(i).is_some_and(|t| !t.quick && (t.context.is_empty() || st.is_some_and(|s| s.contexts.contains(&t.context))))
    }

    /// The quick access commands, in order.
    pub fn quick_items(&self) -> Vec<Item> {
        self.tabs.iter().filter(|t| t.quick).flat_map(|t| &t.groups).flat_map(|g| &g.columns).flat_map(|c| match c {
            Column::Big(i) => vec![i.clone()],
            Column::Rows(rows) => rows.iter().flatten().cloned().collect(),
            Column::Gallery(_) => Vec::new(),
        }).collect()
    }

    /// A command by its id, on any tab or the quick access commands (for its tip).
    pub fn item(&self, id: &str) -> Option<Item> {
        (0..self.tabs.len()).find_map(|t| find_item(self, t, id))
    }

    /// A command's words, wherever it is (for the program's status line: "ตัวหนา").
    pub fn words_of(&self, id: &str) -> Option<String> {
        self.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| g.commands()).find(|c| c.0 == id).map(|c| c.1)
    }
}

/// What the program tells the ribbon.
#[derive(Debug, Clone, Default)]
pub struct State {
    /// The tab shown (a tab that opens a menu is never shown: the first that is, instead).
    pub tab: Option<usize>,
    /// Commands pressed in (Bold where the caret is; a tick ticked).
    pub on: HashSet<String>,
    /// Commands that cannot be used now: quiet, a click does nothing.
    pub off: HashSet<String>,
    /// What a box shows now (the font where the caret is), by its id.
    pub boxes: HashMap<String, String>,
    /// The card chosen in each gallery (the style where the caret is).
    pub chosen: HashMap<String, usize>,
    /// Pictures the program draws for a gallery's cards, by the gallery's id, one a card in order
    /// (a spreadsheet's table styles, each a small table): a card with a picture shows it in place of
    /// the words sample; its name is its tip. A card past the list shows the sample.
    pub pictures: HashMap<String, Vec<Picture>>,
    /// How each card of a gallery of styles shows its sample, by the gallery's id, one a card in order
    /// (a word processor's quick styles: each in its own size, weight, slant, colour and font). A card
    /// past the list shows the sample by its place, as before.
    pub looks: HashMap<String, Vec<CardLook>>,
    /// The contextual tabs in the row now, by id ([`State::set_contexts`] keeps it).
    pub contexts: HashSet<String>,
    /// The tab that was shown before a contextual one was chosen as it appeared.
    pub back: Option<usize>,
    /// KeyTips shown (Alt): which level, and the letters typed so far ([`crate::keytips`]).
    pub tips: Option<crate::keytips::Tips>,
    /// Folded to its tab row (Word's ย่อ ribbon): the form gives the room under it back.
    pub collapsed: bool,
    /// Folded, but a tab was clicked: shown whole until a command is chosen or the window clicked elsewhere.
    pub popped: bool,
    /// The last click on a tab, for a double click (which folds or unfolds it).
    pub last_tab: Option<(usize, std::time::Instant)>,
}

/// Two clicks on a tab this close are a double click.
pub const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(450);

impl State {
    /// Only the tab row shows (folded and not popped).
    pub fn tabs_only(&self) -> bool {
        self.collapsed && !self.popped
    }

    /// The contextual tabs to show now, `(id, choose)`: `choose` makes one the tab shown when it first
    /// appears (not at every call: the user may go to another tab). Ids the spec does not have are
    /// left out; the tabs not named go, and if one of them was shown the tab before comes back. Call it
    /// each time the ribbon is lit: the same ids again change nothing.
    pub fn set_contexts(&mut self, spec: &Spec, now: &[(&str, bool)]) {
        let index = |id: &str| spec.tabs.iter().position(|t| !t.context.is_empty() && t.context == id);
        let new: HashSet<String> = now.iter().filter(|(id, _)| index(id).is_some()).map(|(id, _)| id.to_string()).collect();
        // the tab shown goes: the one before comes back
        let on_gone = self.tab.and_then(|i| spec.tabs.get(i)).is_some_and(|t| !t.context.is_empty() && !new.contains(&t.context));
        if on_gone {
            self.tab = self.back.take();
        }
        for (id, choose) in now {
            let Some(i) = index(id) else { continue };
            if *choose && !self.contexts.contains(*id) && spec.tabs[i].menu.is_empty() {
                let before = shown(spec, Some(&*self));
                if spec.tabs[before].context.is_empty() {
                    self.back = Some(before);
                }
                self.tab = Some(i);
            }
        }
        self.contexts = new;
        if self.contexts.is_empty() {
            self.back = None;
        }
    }
}

/// How a style's card shows its sample ([`State::looks`]): the size in points (made smaller to fit
/// the card, never larger than it), bold, italic, underlined, its colour, its font by name (none: the
/// theme's).
#[derive(Debug, Clone, PartialEq)]
pub struct CardLook {
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: Rgb,
    pub face: Option<String>,
}

/// What a click on the ribbon asks of the program ([`crate::Form::press_ribbon`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    /// Do this command (a gallery's card: `id:n`; a tick: [`State::on`] already turned).
    Command(String),
    /// Open the menu of this command (or of a menu tab, or a box) under `at`.
    Menu(String, Rect),
    /// A group's corner arrow: its id.
    More(String),
    /// Nothing for the program: a tab shown, a folded group's menu opened. Draw again.
    Shown,
}

/// A part of the ribbon a click or the pointer can be on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Tab(usize),
    /// A command; `arrow`: its menu part.
    Item { id: String, arrow: bool, drop: Drop, size: Size },
    More(String),
    /// A folded group (its place in the tab).
    Folded(usize),
    Card(String, usize),
    /// A number's − (`up` false) or + ([`Size::Number`]).
    Step(String, bool),
}

impl Part {
    /// Its name among the springs (what lights under the pointer).
    pub fn key(&self) -> String {
        match self {
            Part::Tab(i) => format!("t{i}"),
            Part::Item { id, arrow, .. } => format!("{}{id}", if *arrow { "a" } else { "i" }),
            Part::More(id) => format!("m{id}"),
            Part::Folded(g) => format!("f{g}"),
            Part::Card(id, n) => format!("c{id}:{n}"),
            Part::Step(id, up) => format!("s{id}:{up}"),
        }
    }
}

/// Reads the panel's words ([module docs](self)). A line it cannot read is left out: a ribbon
/// never fails to show for one wrong line.
pub fn parse(text: &str) -> Spec {
    let mut tabs: Vec<Tab> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indented = line.starts_with([' ', '\t']);
        if !indented && trimmed.starts_with('[') && trimmed.ends_with(']') {
            let (inner, tip) = tip_of(&trimmed[1..trimmed.len() - 1]);
            let mut parts = inner.split('|').map(str::trim);
            let name = parts.next().unwrap_or("");
            let (mut menu, mut context, mut quick) = ("", String::new(), false);
            for part in parts {
                if part == "quick" {
                    quick = true;
                    continue;
                }
                match part.strip_prefix("context") {
                    Some("") => context = name.to_string(),
                    Some(id) if id.starts_with(':') => context = id[1..].trim().to_string(),
                    _ => menu = part,
                }
            }
            tabs.push(Tab { name: name.into(), menu: menu.into(), context, groups: Vec::new(), tip, quick });
            continue;
        }
        let Some(tab) = tabs.last_mut() else { continue };
        // the quick access commands' rows need no group's line: one is made for them
        if tab.quick && tab.groups.is_empty() {
            tab.groups.push(Group { name: String::new(), more: String::new(), columns: Vec::new(), tip: String::new() });
        }
        if !indented {
            let (line, tip) = tip_of(trimmed);
            let (name, more) = match line.split_once('|') {
                Some((n, m)) => (n.trim(), m.trim()),
                None => (line.trim(), ""),
            };
            tab.groups.push(Group { name: name.into(), more: more.into(), columns: Vec::new(), tip });
            continue;
        }
        let Some(group) = tab.groups.last_mut() else { continue };
        if trimmed == "-" {
            // the next row starts a column of its own
            group.columns.push(Column::Rows(Vec::new()));
            continue;
        }
        if let Some(g) = gallery(trimmed) {
            group.columns.push(Column::Gallery(g));
            continue;
        }
        let row: Vec<Item> = trimmed.split(';').filter_map(item).collect();
        if row.is_empty() {
            continue;
        }
        if row.len() == 1 && row[0].size == Size::Big {
            group.columns.push(Column::Big(row.into_iter().next().expect("one")));
            continue;
        }
        match group.columns.last_mut() {
            Some(Column::Rows(rows)) if rows.len() < 3 => rows.push(row),
            _ => group.columns.push(Column::Rows(vec![row])),
        }
    }
    // a `-` with nothing after it leaves an empty column: gone
    for g in tabs.iter_mut().flat_map(|t| t.groups.iter_mut()) {
        g.columns.retain(|c| !matches!(c, Column::Rows(r) if r.is_empty()));
    }
    Spec { tabs }
}

/// A line's (or a command's) parts without its KeyTip, and the KeyTip: a part of its own that is `^`
/// and one to three letters or digits (`^H`, `^FF`, `^1`), upper case; empty when it has none.
fn tip_of(s: &str) -> (String, String) {
    let mut tip = String::new();
    let kept: Vec<&str> = s
        .split('|')
        .filter(|part| match part.trim().strip_prefix('^') {
            Some(t) if (1..=3).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric()) => {
                tip = t.to_ascii_uppercase();
                false
            }
            _ => true,
        })
        .collect();
    (kept.join("|"), tip)
}

fn item(s: &str) -> Option<Item> {
    let (s, tip) = tip_of(s);
    // `? words`: its tip's short words, wherever it stands
    let about = s.split('|').map(str::trim).find_map(|p| p.strip_prefix('?')).map(|a| a.trim().to_string()).unwrap_or_default();
    let mut parts = s.split('|').map(str::trim).filter(|p| !p.starts_with('?'));
    let head = parts.next()?;
    let (kind, id) = head.split_once(char::is_whitespace)?;
    let (kind, drop) = match kind.strip_suffix('+') {
        Some(k) => (k, Drop::Split),
        None => match kind.strip_suffix('*') {
            Some(k) => (k, Drop::Whole),
            None => (kind, Drop::No),
        },
    };
    let size = match kind {
        "big" => Size::Big,
        "small" => Size::Small,
        "icon" => Size::Icon,
        "box" => Size::Box,
        "check" => Size::Check,
        "number" => Size::Number,
        _ => return None,
    };
    let id = id.trim().to_string();
    if id.is_empty() {
        return None;
    }
    let words = parts.next().unwrap_or("").to_string();
    let third = parts.next().unwrap_or("");
    // a box's third part is its width; the others' their icon (a box may give both)
    let (icon, width) = match (size, third.parse::<i32>()) {
        (Size::Box, Ok(w)) => (String::new(), w),
        _ => (third.to_string(), parts.next().and_then(|w| w.parse().ok()).unwrap_or(0)),
    };
    let drop = if size == Size::Box { Drop::Whole } else { drop };
    Some(Item { size, drop, id, words, icon, width: width.clamp(0, 2000), tip, about })
}

fn gallery(s: &str) -> Option<Gallery> {
    let (s, tip) = tip_of(s);
    let rest = s.strip_prefix("gallery")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut parts = rest.split('|').map(str::trim);
    let id = parts.next()?.to_string();
    let names: Vec<String> = parts.next().unwrap_or("").split('/').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
    let width = parts.next().and_then(|w| w.parse().ok()).unwrap_or(360).clamp(120, 2000);
    (!id.is_empty() && !names.is_empty()).then_some(Gallery { id, names, width, tip })
}

thread_local! {
    /// The ribbons read, by their words: a form's words do not change, so each is read once,
    /// not at every frame. At most 16 kept (a designer showing many forms clears it).
    static READ: RefCell<HashMap<String, Rc<Spec>>> = RefCell::new(HashMap::new());
    /// Where each ribbon's parts were drawn last, by the panel's key: a click goes to what was
    /// seen, measured with the painter's own words. Kept per panel, so it does not grow.
    static PLACES: RefCell<HashMap<String, Placed>> = RefCell::new(HashMap::new());
}

/// The ribbon of these words, read once.
pub fn spec(text: &str) -> Rc<Spec> {
    READ.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(s) = m.get(text) {
            return s.clone();
        }
        if m.len() >= 16 {
            m.clear();
        }
        let s = Rc::new(parse(text));
        m.insert(text.to_string(), s.clone());
        s
    })
}

/// The keys of a ribbon's words in a form's string table (docs/phaiform.md "ตารางคำ"), for the ribbon control
/// `id`: each tab's name `<id>.tab1`, each group's `<id>.tab1.g2`, each command's words `<id>.<command>` and its
/// tip's short words `<id>.<command>.about` (a box's words are what it shows, a font's name: not translated).
/// Each with the first language's words, in order (2026-12-15, เอกสารไผ่'s session, for its English).
pub fn words_keys(spec: &Spec, id: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (i, t) in spec.tabs.iter().enumerate() {
        out.push((format!("{id}.tab{}", i + 1), t.name.clone()));
        for (j, g) in t.groups.iter().enumerate() {
            out.push((format!("{id}.tab{}.g{}", i + 1, j + 1), g.name.clone()));
            let mut item = |it: &Item| {
                if !it.id.is_empty() && it.size != Size::Box {
                    out.push((format!("{id}.{}", it.id), it.words.clone()));
                }
                if !it.id.is_empty() {
                    out.push((format!("{id}.{}.about", it.id), it.about.clone()));
                }
            };
            for c in &g.columns {
                match c {
                    Column::Big(it) => item(it),
                    Column::Rows(rows) => rows.iter().flatten().for_each(&mut item),
                    Column::Gallery(_) => {}
                }
            }
        }
    }
    out.retain(|(k, w)| !w.is_empty() && crate::words::is_key(k));
    out
}

/// The ribbon of these words in the language of `table` (a form's, `live.words`; none: as written), read once.
/// Every place that reads a ribbon reads it here, so what is drawn and what is clicked are the same words.
pub fn spec_in(text: &str, table: Option<crate::words::Table>, id: &str) -> Rc<Spec> {
    let Some(t) = table else { return spec(text) };
    let key = format!("{:p}\u{1}{id}\u{1}{text}", t.as_ptr());
    READ.with(|m| {
        if let Some(s) = m.borrow().get(&key) {
            return Some(s.clone());
        }
        None
    })
    .unwrap_or_else(|| {
        let mut s = (*spec(text)).clone();
        let w = |k: String, first: &mut String| {
            if let Some(v) = crate::words::find(t, &k) {
                *first = v.to_string();
            }
        };
        for (i, tab) in s.tabs.iter_mut().enumerate() {
            w(format!("{id}.tab{}", i + 1), &mut tab.name);
            for (j, g) in tab.groups.iter_mut().enumerate() {
                w(format!("{id}.tab{}.g{}", i + 1, j + 1), &mut g.name);
                let mut item = |it: &mut Item| {
                    if it.id.is_empty() {
                        return;
                    }
                    if it.size != Size::Box {
                        w(format!("{id}.{}", it.id), &mut it.words);
                    }
                    w(format!("{id}.{}.about", it.id), &mut it.about);
                };
                for c in &mut g.columns {
                    match c {
                        Column::Big(it) => item(it),
                        Column::Rows(rows) => rows.iter_mut().flatten().for_each(&mut item),
                        Column::Gallery(_) => {}
                    }
                }
            }
        }
        let s = Rc::new(s);
        READ.with(|m| {
            let mut m = m.borrow_mut();
            if m.len() >= 16 {
                m.clear();
            }
            m.insert(key, s.clone());
        });
        s
    })
}

/// A drawn ribbon: where it was, and each part's place.
#[derive(Debug, Clone, Default)]
pub struct Placed {
    pub r: Rect,
    pub parts: Vec<(Rect, Part)>,
}

impl Placed {
    /// The part at (x, y): the smallest that holds it (an arrow over its button).
    pub fn at(&self, x: i32, y: i32) -> Option<(Rect, Part)> {
        self.parts.iter().filter(|(r, _)| r.contains(x, y)).min_by_key(|(r, _)| r.w as i64 * r.h as i64).cloned()
    }
}

/// Where the panel `key`'s parts were drawn last, if it was drawn at `r`.
pub fn placed(key: &str, r: Rect) -> Option<Placed> {
    PLACES.with(|m| m.borrow().get(key).filter(|p| p.r == r).cloned())
}

fn remember(key: &str, placed: Placed) {
    PLACES.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 64 && !m.contains_key(key) {
            m.clear();
        }
        m.insert(key.to_string(), placed);
    });
}

/// The tab shown: the program's, unless it is a menu tab or gone; else the first that shows.
pub fn shown(spec: &Spec, st: Option<&State>) -> usize {
    match st.and_then(|s| s.tab) {
        Some(i) if spec.visible(i, st) && spec.tabs[i].menu.is_empty() => i,
        _ => spec.first_shown(),
    }
}

/// The tabs' row height.
pub const TABS_H: i32 = 22;
/// The groups' names' row at the bottom.
const LABEL_H: i32 = 14;
/// A big button's icon: 32 pixels, as Word's (look-bai, เอกสารไผ่ 2026-12-14); its words in two lines under it fit the band.
const BIG_ICON: i32 = 32;
const SMALL_ICON: i32 = 16;
/// The desktop's text ([`crate::desktop`]): the tabs and commands in it, the groups' names a
/// little smaller (the owner, 2026-12-07: "ทั้ง menubar และ toolbar size ใหญ่เกินไป", "menubar ลด
/// font size ลงอีก ใช้ font size ของ desktop", "ทุกอย่าง ต้องทำให้ slim และ compact"). At Windows'
/// 9 pt: 10.5 px.
fn words() -> f32 {
    crate::desktop::text(12.0)
}
fn tab_words() -> f32 {
    words()
}
/// A group's name under it: 11 px at the desktop's own size, readable Thai (phai-office's look survey,
/// 2026-12-12: "ป้ายกลุ่มควรสูงอย่างน้อย 11 px สีเทาเข้มขึ้น").
fn label_words() -> f32 {
    crate::desktop::text(12.6)
}

/// The colour of a group's name and a card's: half way from the theme's dim to its words, darker than dim
/// alone (a light grey on white was hard to read) and still quieter than the commands.
fn label_colour(t: &Theme) -> Rgb {
    let m = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
    (m(t.dim.0, t.text.0), m(t.dim.1, t.text.1), m(t.dim.2, t.text.2))
}
fn big_line() -> i32 {
    (words() * 1.15).round() as i32
}
const ARROW_W: i32 = 11;
/// A number's field ([`Size::Number`]) and each of its − + buttons.
const NUMBER_FIELD: i32 = 64;
const STEP_W: i32 = 16;

/// A number's field and its − + in its button `b`: the field at the right before them.
fn number_parts(b: Rect) -> (Rect, Rect, Rect) {
    let plus = Rect::new(b.right() - STEP_W, b.y, STEP_W, b.h);
    let minus = Rect::new(plus.x - STEP_W, b.y, STEP_W, b.h);
    let field = Rect::new(minus.x - 2 - NUMBER_FIELD, b.y + 1, NUMBER_FIELD, b.h - 2);
    (field, minus, plus)
}

/// A big button's words in one or two lines: broken at the space nearest the middle (the
/// form's author says where a name breaks: `แทรก เชิงอรรถ`, as Word's big buttons take two
/// lines). Never at a guessed place inside Thai: a word list that does not know a word would
/// cut it in two (เค้าโครงเห|มือนพิมพ์); a name without a space stays one line.
fn big_lines(p: &mut dyn Painter, name: &str) -> Vec<String> {
    let best = name.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i).min_by_key(|&b| {
        let (a, c) = name.split_at(b);
        (p.width(a.trim(), words(), false) - p.width(c.trim(), words(), false)).abs() as i32
    });
    match best {
        Some(b) => {
            let (a, c) = name.split_at(b);
            [a.trim(), c.trim()].into_iter().filter(|l| !l.is_empty()).map(str::to_string).collect()
        }
        None => vec![name.to_string()],
    }
}

fn big_width(p: &mut dyn Painter, i: &Item) -> i32 {
    let lines = big_lines(p, &i.words);
    let mut w = lines.iter().map(|l| p.width(l, words(), false) as i32).max().unwrap_or(0);
    if i.drop != Drop::No {
        // the arrow after the last line
        let last = lines.last().map(|l| p.width(l, words(), false) as i32).unwrap_or(0);
        w = w.max(last + ARROW_W);
    }
    (w + 12).max(BIG_ICON + 16)
}

fn small_width(p: &mut dyn Painter, i: &Item) -> i32 {
    let arrow = if i.drop == Drop::No { 0 } else { ARROW_W };
    match i.size {
        Size::Icon => SMALL_ICON + 12 + arrow,
        Size::Box => if i.width > 0 { i.width } else { 120 },
        Size::Check => 22 + p.width(&i.words, words(), false) as i32 + 8,
        Size::Number => {
            let icon = if i.icon.is_empty() { 0 } else { SMALL_ICON + 6 };
            let own = 6 + icon + p.width(&i.words, words(), false) as i32 + 6 + NUMBER_FIELD + 2 * STEP_W + 2;
            own.max(i.width)
        }
        _ => {
            let icon = if i.icon.is_empty() { 0 } else { SMALL_ICON + 6 };
            10 + icon + p.width(&i.words, words(), false) as i32 + 8 + arrow
        }
    }
}

fn row_width(p: &mut dyn Painter, row: &[Item]) -> i32 {
    row.iter().map(|i| small_width(p, i)).sum::<i32>() + 2 * (row.len() as i32 - 1).max(0)
}

/// The narrowest a gallery is made before groups are folded: two cards and its arrow.
const GALLERY_MIN: i32 = 2 * 70 + 18;

/// A column's width; a gallery `squeeze` narrower (down to [`GALLERY_MIN`]).
fn column_width(p: &mut dyn Painter, c: &Column, squeeze: i32) -> i32 {
    match c {
        Column::Big(i) => big_width(p, i),
        Column::Rows(rows) => rows.iter().map(|r| row_width(p, r)).max().unwrap_or(0),
        Column::Gallery(g) => (g.width - squeeze).max(GALLERY_MIN.min(g.width)),
    }
}

fn group_width(p: &mut dyn Painter, g: &Group, squeeze: i32) -> i32 {
    let inner: i32 = g.columns.iter().map(|c| column_width(p, c, squeeze)).sum::<i32>() + 4 * (g.columns.len() as i32 - 1).max(0);
    let label = p.width(&g.name, label_words(), false) as i32 + if g.more.is_empty() { 16 } else { 34 };
    (inner + 12).max(label)
}

fn folded_width(p: &mut dyn Painter, g: &Group) -> i32 {
    (p.width(&g.name, words(), false) as i32 + ARROW_W + 16).max(BIG_ICON + 24)
}

/// The tabs in the row at the top of `r`, as (tab, place): those in the row now ([`Spec::visible`]).
/// Too many for the width: first they narrow (less room round the words), then the ordinary tabs that
/// are not the one shown leave from the right (a menu tab and the contextual ones stay), then all share
/// what there is (no less than 24 pixels each; the words are cut to fit when drawn).
fn tab_places(p: &mut dyn Painter, r: Rect, spec: &Spec, st: Option<&State>) -> Vec<(usize, Rect)> {
    let cur = shown(spec, st);
    let avail = (r.w - 12).max(0);
    let text: Vec<(usize, i32, bool)> = (0..spec.tabs.len())
        .filter(|&i| spec.visible(i, st))
        .map(|i| {
            let t = &spec.tabs[i];
            (i, p.width(&t.name, tab_words(), !t.menu.is_empty() || i == cur) as i32, !t.menu.is_empty())
        })
        .collect();
    let widths = |keep: &[(usize, i32, bool)], pad: i32| -> Vec<i32> { keep.iter().map(|&(_, w, menu)| w + pad + if menu { 8 } else { 0 }).collect() };
    let total = |ws: &[i32]| ws.iter().sum::<i32>() + 2 * (ws.len() as i32 - 1).max(0);
    let mut keep = text.clone();
    let mut ws = widths(&keep, 18);
    if total(&ws) > avail {
        ws = widths(&keep, 8);
    }
    while total(&ws) > avail {
        let Some(at) = keep.iter().rposition(|&(i, _, menu)| !menu && i != cur && spec.tabs[i].context.is_empty()) else { break };
        keep.remove(at);
        ws = widths(&keep, 8);
    }
    if total(&ws) > avail && !ws.is_empty() {
        let room = (avail - 2 * (ws.len() as i32 - 1)).max(0);
        let each = (room / ws.len() as i32).max(24);
        ws = vec![each; ws.len()];
    }
    let mut x = r.x + 8;
    // a tab with no room left (a window of a few pixels) is not placed: nothing to click outside
    keep.iter()
        .zip(ws)
        .filter_map(|(&(i, _, _), w)| {
            let w = w.min((r.right() - x).max(0));
            let place = (i, Rect::new(x, r.y + 2, w, TABS_H - 4));
            x += w + 2;
            (w >= 8).then_some(place)
        })
        .collect()
}

/// Lays the ribbon out in `r`: every part's place, which groups are folded to fit, and each
/// group's width. A window too narrow first shows fewer cards of its galleries, then folds groups.
pub fn lay_out(p: &mut dyn Painter, r: Rect, spec: &Spec, st: Option<&State>) -> (Placed, Vec<bool>, Vec<i32>) {
    // the quick access commands at the tab row's right, the tabs in what is left
    let quick: Vec<Item> = spec.quick_items().into_iter().map(|mut i| {
        i.size = Size::Icon;
        i
    }).collect();
    let qw: i32 = quick.iter().map(|i| small_width(p, i) + 2).sum::<i32>();
    let qw = if quick.is_empty() || qw + 80 > r.w { 0 } else { qw + 6 };
    let mut parts: Vec<(Rect, Part)> = tab_places(p, Rect::new(r.x, r.y, r.w - qw, r.h), spec, st).into_iter().map(|(i, t)| (t, Part::Tab(i))).collect();
    if qw > 0 {
        let mut x = r.right() - qw + 2;
        for i in &quick {
            let w = small_width(p, i);
            push_item(&mut parts, Rect::new(x, r.y + 1, w, TABS_H - 2), i, false);
            x += w + 2;
        }
    }
    let tab = shown(spec, st);
    let Some(t) = spec.tabs.get(tab).filter(|_| !st.is_some_and(State::tabs_only)) else { return (Placed { r, parts }, Vec::new(), Vec::new()) };
    let body = Rect::new(r.x, r.y + TABS_H, r.w, r.h - TABS_H);
    let inside = Rect::new(body.x, body.y + 4, body.w, body.h - LABEL_H - 6);
    // fold from the right until every group fits (Word folds by its own order; the right first
    // keeps the most used, on the left, open)
    // galleries narrower first, all by the same amount, as far as they go
    let full: i32 = t.groups.iter().map(|g| group_width(p, g, 0) + 1).sum::<i32>() + 8;
    let galleries: Vec<i32> = t.groups.iter().flat_map(|g| &g.columns).filter_map(|c| match c {
        Column::Gallery(g) => Some((g.width - GALLERY_MIN).max(0)),
        _ => None,
    }).collect();
    let squeeze = match (full - body.w, galleries.iter().max()) {
        (over, Some(&most)) if over > 0 => ((over + galleries.len() as i32 - 1) / galleries.len() as i32).min(most),
        _ => 0,
    };
    let full_w: Vec<i32> = t.groups.iter().map(|g| group_width(p, g, squeeze)).collect();
    let tight: Vec<Group> = t.groups.iter().map(compacted).collect();
    let tight_w: Vec<i32> = tight.iter().map(|g| group_width(p, g, squeeze)).collect();
    let folds: Vec<i32> = t.groups.iter().map(|g| folded_width(p, g)).collect();
    let mut compact = vec![false; t.groups.len()];
    let mut folded = vec![false; t.groups.len()];
    let total = |compact: &[bool], folded: &[bool]| -> i32 { (0..t.groups.len()).map(|i| if folded[i] { folds[i] } else if compact[i] { tight_w[i] } else { full_w[i] } + 1).sum::<i32>() + 8 };
    // first the small buttons' words go, group by group from the right (icons alone), then groups fold
    for i in (0..t.groups.len()).rev() {
        if total(&compact, &folded) <= body.w {
            break;
        }
        compact[i] = true;
    }
    for i in (0..t.groups.len()).rev() {
        if total(&compact, &folded) <= body.w {
            break;
        }
        folded[i] = true;
    }
    let widths: Vec<i32> = (0..t.groups.len()).map(|i| if compact[i] { tight_w[i] } else { full_w[i] }).collect();
    let mut x = body.x + 6;
    for (gi, g) in t.groups.iter().enumerate() {
        let g = if compact[gi] { &tight[gi] } else { g };
        if folded[gi] {
            let w = folds[gi];
            parts.push((Rect::new(x, inside.y, w, inside.h + LABEL_H), Part::Folded(gi)));
            x += w + 1;
            continue;
        }
        let gw = widths[gi];
        let mut cx = x + 6;
        for c in &g.columns {
            let cw = column_width(p, c, squeeze);
            match c {
                Column::Big(i) => {
                    let b = Rect::new(cx, inside.y, cw, inside.h);
                    push_item(&mut parts, b, i, true);
                }
                Column::Rows(rows) => {
                    // three rows fill the height; fewer are spread over it evenly (a group of two
                    // rows, as a font's, stands in the middle, not at the top)
                    let rh = (inside.h / 3).max(16);
                    let n = rows.len() as i32;
                    let gap = (inside.h - n * rh) / (n + 1);
                    for (ri, row) in rows.iter().enumerate() {
                        let mut ix = cx;
                        let top = inside.y + gap * (ri as i32 + 1) + ri as i32 * rh;
                        for i in row {
                            let w = small_width(p, i);
                            let b = Rect::new(ix, top + 1, w, rh - 2);
                            push_item(&mut parts, b, i, false);
                            ix += w + 2;
                        }
                    }
                }
                Column::Gallery(gal) => {
                    for (n, card) in cards(Rect::new(cx, inside.y + 2, cw, inside.h - 4), gal.names.len()).into_iter().enumerate() {
                        parts.push((card, Part::Card(gal.id.clone(), n)));
                    }
                    // the arrow at its right: every card in a menu
                    let more = Rect::new(cx + cw - 16, inside.y + 2, 16, inside.h - 4);
                    parts.push((more, Part::Item { id: gal.id.clone(), arrow: true, drop: Drop::Whole, size: Size::Small }));
                }
            }
            cx += cw + 4;
        }
        if !g.more.is_empty() {
            parts.push((Rect::new(x + gw - 18, inside.bottom() + 3, 16, LABEL_H - 4), Part::More(g.more.clone())));
        }
        x += gw + 1;
    }
    let shown_w = (0..t.groups.len()).map(|i| if folded[i] { folds[i] } else { widths[i] }).collect();
    (Placed { r, parts }, folded, shown_w)
}

/// A gallery's cards in `r` (as many as fit, the room for its arrow kept at the right).
fn cards(r: Rect, n: usize) -> Vec<Rect> {
    const W: i32 = 66;
    let room = r.w - 18;
    let fit = ((room + 4) / (W + 4)).max(1) as usize;
    (0..n.min(fit)).map(|i| Rect::new(r.x + i as i32 * (W + 4), r.y, W, r.h)).collect()
}

fn push_item(parts: &mut Vec<(Rect, Part)>, b: Rect, i: &Item, big: bool) {
    let whole = Part::Item { id: i.id.clone(), arrow: i.drop == Drop::Whole, drop: i.drop, size: i.size };
    parts.push((b, whole));
    if i.size == Size::Number {
        // − and +, smaller than the whole: a click there is theirs
        let (_, minus, plus) = number_parts(b);
        parts.push((minus, Part::Step(i.id.clone(), false)));
        parts.push((plus, Part::Step(i.id.clone(), true)));
    }
    if i.drop == Drop::Split {
        // the arrow part: a big button's lower part (its words), a small one's right end
        let a = if big { Rect::new(b.x, b.y + BIG_ICON + 5, b.w, b.h - BIG_ICON - 5) } else { Rect::new(b.right() - ARROW_W, b.y, ARROW_W, b.h) };
        parts.push((a, Part::Item { id: i.id.clone(), arrow: true, drop: i.drop, size: i.size }));
    }
}

/// What a press asks of the program, and a folded group's menu to open (its commands, where).
pub type Pressed = (Press, Option<(Vec<MenuItem>, Rect)>);

/// What a click at (x, y) does, from where the ribbon was drawn last; the tab shown and a
/// tick's state are changed here, a folded group's menu is given to be opened.
pub fn press(placed: &Placed, spec: &Spec, st: &mut State, x: i32, y: i32) -> Option<Pressed> {
    let (r, part) = placed.at(x, y)?;
    // a click puts KeyTips away
    st.tips = None;
    press_part(spec, st, r, part)
}

/// What pressing `part` (at `r`) does: a click on it, or its KeyTip typed ([`crate::keytips`]).
pub fn press_part(spec: &Spec, st: &mut State, r: Rect, part: Part) -> Option<Pressed> {
    let tab = shown(spec, Some(st));
    match part {
        Part::Tab(i) => {
            let t = spec.tabs.get(i)?;
            if !t.menu.is_empty() {
                return Some((Press::Menu(t.menu.clone(), r), None));
            }
            // a double click on a tab folds the ribbon to its tabs, or opens it again (Word's)
            let now = std::time::Instant::now();
            if st.last_tab.is_some_and(|(j, at)| j == i && now.duration_since(at) <= DOUBLE_CLICK) {
                st.collapsed = !st.collapsed;
                st.popped = false;
                st.last_tab = None;
                st.tab = Some(i);
                return Some((Press::Shown, None));
            }
            st.last_tab = Some((i, now));
            // folded: the tab clicked shows the whole ribbon for a moment
            if st.collapsed {
                st.popped = true;
            }
            st.tab = Some(i);
            Some((Press::Shown, None))
        }
        Part::Item { id, arrow, size, .. } => {
            if st.off.contains(&id) {
                return Some((Press::Shown, None));
            }
            // a command chosen from a ribbon shown for a moment: it folds again
            if !arrow {
                st.popped = false;
            }
            if arrow {
                return Some((Press::Menu(id, r), None));
            }
            if size == Size::Check && !st.on.remove(&id) {
                st.on.insert(id.clone());
            }
            Some((Press::Command(id), None))
        }
        Part::More(id) => Some((Press::More(id), None)),
        Part::Step(id, up) => {
            if st.off.contains(&id) {
                return Some((Press::Shown, None));
            }
            Some((Press::Command(format!("{id}:{}", if up { "up" } else { "down" })), None))
        }
        Part::Card(id, n) => {
            st.chosen.insert(id.clone(), n);
            Some((Press::Command(format!("{id}:{n}")), None))
        }
        Part::Folded(gi) => {
            let g = spec.tabs.get(tab)?.groups.get(gi)?;
            let items = g.commands().into_iter().map(|(id, words, _)| MenuItem::new(&id, &words).checked(st.on.contains(&id)).off(st.off.contains(&id))).collect();
            Some((Press::Shown, Some((items, r))))
        }
    }
}

thread_local! {
    /// The colour icons drawn, by name, size in pixels and ink: each drawn from its SVG once.
    static ICONS: RefCell<HashMap<(String, u32, Rgb, IconStyle), Option<Rc<Vec<u8>>>>> = RefCell::new(HashMap::new());
}

/// The SVG of each icon in `ribbon-icons/` (Phai Studio's colour set), built in.
mod files {
    include!(concat!(env!("OUT_DIR"), "/ribbon_icons.rs"));
}

/// There is a colour icon `name` (a button's `image` that is not one of the 16-pixel line icons: เค้าโครงเว็บ on a
/// status bar).
pub fn has_icon(name: &str) -> bool {
    files::ICONS.iter().any(|(n, _)| *n == name)
}

/// The names of the colour icons there are.
pub fn icon_names() -> Vec<&'static str> {
    files::ICONS.iter().map(|(n, _)| *n).collect()
}

/// How the icons are drawn, as the theme says (`--icon-style` in its `:root`): in their colours, or as
/// lines of one colour (the words'), colour left only where it means something (`data-keep` in the SVG:
/// the bar of a font's colour, a highlighter's ink).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconStyle {
    #[default]
    Colour,
    Line,
}

impl IconStyle {
    /// From the theme's `--icon-style` (`line`, `colour`/`color`); anything else is the colour set.
    pub fn from_var(v: Option<&str>) -> IconStyle {
        match v.map(str::trim) {
            Some("line") => IconStyle::Line,
            _ => IconStyle::Colour,
        }
    }
}

thread_local! {
    static STYLE: std::cell::Cell<IconStyle> = const { std::cell::Cell::new(IconStyle::Colour) };
}

/// Sets how icons are drawn from here on (the form's drawing sets it from its sheet each time).
pub fn set_icon_style(s: IconStyle) {
    STYLE.with(|c| c.set(s));
}

/// How icons are drawn now.
pub fn icon_style() -> IconStyle {
    STYLE.with(|c| c.get())
}

/// An icon's SVG as one colour of lines: every colour (a gradient, a hex colour) becomes `currentColor`,
/// white stays white (the details cut out of a filled shape), and an element marked `data-keep`, with all
/// inside it, keeps its own. Text in, text out: the icon files stay one set.
pub fn line_svg(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    // the open elements that keep their colours (a `<g data-keep>`'s children too)
    let mut keep_depth: Option<usize> = None;
    let mut depth = 0usize;
    let mut rest = svg;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let tag = &rest[i..i + j + 1];
        rest = &rest[i + j + 1..];
        let closing = tag.starts_with("</");
        let lone = tag.ends_with("/>") || tag.starts_with("<?") || tag.starts_with("<!");
        if closing {
            depth = depth.saturating_sub(1);
            if keep_depth.is_some_and(|k| depth < k) {
                keep_depth = None;
            }
            out.push_str(tag);
            continue;
        }
        let keep = keep_depth.is_some() || tag.contains("data-keep");
        if keep_depth.is_none() && keep && !lone {
            keep_depth = Some(depth + 1);
        }
        if !lone {
            depth += 1;
        }
        out.push_str(&if keep { tag.to_string() } else { one_colour(tag) });
    }
    out.push_str(rest);
    out
}

/// One tag's `fill`/`stroke` colours as `currentColor`, white and `none` left as they are.
fn one_colour(tag: &str) -> String {
    let mut s = tag.to_string();
    for attr in ["fill=\"", "stroke=\""] {
        let mut from = 0;
        while let Some(k) = s[from..].find(attr) {
            let at = from + k;
            // `stroke=` inside `stroke-width=` is not it: the attribute starts after a space
            if at > 0 && !s[..at].ends_with(char::is_whitespace) {
                from = at + attr.len();
                continue;
            }
            let v0 = at + attr.len();
            let Some(len) = s[v0..].find('"') else { break };
            let v = s[v0..v0 + len].trim().to_ascii_lowercase();
            let white = matches!(v.as_str(), "#fff" | "#ffffff" | "white" | "none" | "currentcolor" | "transparent");
            if !white && (v.starts_with("url(") || v.starts_with('#') || v.starts_with("rgb")) {
                s.replace_range(v0..v0 + len, "currentColor");
            }
            from = v0;
        }
    }
    s
}

/// Colour icon `name` at `px` pixels, `ink` for its `currentColor` (the theme's words): R G B A,
/// drawn once, in the style set now ([`set_icon_style`]). None: no such icon (or one phai-icon refuses).
pub fn icon(name: &str, px: u32, ink: Rgb) -> Option<Rc<Vec<u8>>> {
    let style = icon_style();
    ICONS.with(|m| {
        let mut m = m.borrow_mut();
        let key = (name.to_string(), px, ink, style);
        if let Some(i) = m.get(&key) {
            return i.clone();
        }
        // a theme changed often leaves old inks behind: kept to one screen's worth
        if m.len() > 1024 {
            m.clear();
        }
        let drawn = files::ICONS
            .iter()
            .find(|(n, _)| *n == name)
            .and_then(|(_, svg)| if style == IconStyle::Line { phai_icon::read(&line_svg(svg), phai_icon::Kind::Logo).ok() } else { phai_icon::read(svg, phai_icon::Kind::Logo).ok() }).map(|i| Rc::new(phai_icon::draw::draw(&i, px as usize, px as usize, ink).rgba));
        m.insert(key, drawn.clone());
        drawn
    })
}

/// Draws icon `name` with its top-left at (x, y), `units` across in the form's units, sharp at
/// the painter's scale.
pub(crate) fn draw_icon(p: &mut dyn Painter, name: &str, x: i32, y: i32, units: i32, ink: Rgb, quiet: bool) {
    let px = ((units as f32 * p.scale()).round() as u32).clamp(8, 256);
    let ink = if quiet { mix(ink, (128, 128, 128), 0.5) } else { ink };
    if let Some(rgba) = icon(name, px, ink) {
        if quiet {
            let faded: Vec<u8> = rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2], c[3] / 3]).collect();
            p.image(&faded, px as usize, px as usize, Rect::new(x, y, units, units));
        } else {
            p.image(&rgba, px as usize, px as usize, Rect::new(x, y, units, units));
        }
    }
}

pub(crate) fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// A small arrow pointing down, its middle at (cx, cy).
fn arrow_down(p: &mut dyn Painter, cx: i32, cy: i32, color: u32) {
    for k in 0..3 {
        p.fill(Rect::new(cx - 3 + k, cy - 1 + k, 7 - 2 * k, 1), color);
    }
}

/// A group's corner arrow (↘): a small square corner.
fn corner(p: &mut dyn Painter, r: Rect, color: u32) {
    let (x, y) = (r.x + r.w / 2 - 4, r.y + r.h / 2 - 4);
    p.fill(Rect::new(x, y, 7, 1), color);
    p.fill(Rect::new(x, y, 1, 7), color);
    for k in 0..5 {
        p.fill(Rect::new(x + 2 + k, y + 2 + k, 1, 1), color);
    }
    p.fill(Rect::new(x + 4, y + 7, 4, 1), color);
    p.fill(Rect::new(x + 7, y + 4, 1, 4), color);
}

/// Draws the ribbon in `r`; `lit(part key)` how lit each part is under the pointer. Remembers
/// where every part went, under `key`, for [`placed`].
pub fn draw(p: &mut dyn Painter, r: Rect, spec: &Spec, st: Option<&State>, t: &Theme, key: &str, lit: &dyn Fn(&str) -> f32) {
    let (placed, folded, widths) = lay_out(p, r, spec, st);
    let tab = shown(spec, st);
    let empty = State::default();
    let st = st.unwrap_or(&empty);
    let accent = t.accent;
    // folded to its tab row: the tabs and the quick access commands alone
    if st.tabs_only() {
        for (pr, part) in &placed.parts {
            let k = lit(&part.key());
            match part {
                Part::Tab(i) => draw_tab(p, *pr, &spec.tabs[*i], false, k, t),
                Part::Item { id, size, .. } => {
                    if let Some(mut item) = spec.quick_items().into_iter().find(|i| i.id == *id) {
                        item.size = *size;
                        draw_item(p, *pr, &item, st, k, 0.0, t);
                    }
                }
                _ => {}
            }
        }
        crate::keytips::draw(p, spec, st, &placed, &folded, t);
        remember(key, placed);
        return;
    }
    // the body: a band of glass, lit along its top edge, a quiet line under it
    let body = Rect::new(r.x, r.y + TABS_H, r.w, r.h - TABS_H);
    if t.glass {
        // darker toward the bottom, as light falling on glass from above: one colour a row, so a
        // row at a time (asked of the painter pixel by pixel it was most of a frame: 8 ms at 150 %)
        for (y, color) in glass_rows(body) {
            p.fill(Rect::new(body.x, y, body.w, 1), color);
        }
        p.fill(Rect::new(body.x, body.y, body.w, 1), crate::look::rim(70));
    } else {
        p.fill(body, Theme::solid(t.bar));
        p.fill(Rect::new(body.x, body.y, body.w, 1), t.lit(60));
    }
    p.fill(Rect::new(body.x, body.bottom() - 1, body.w, 1), if t.glass { rgba(0, 0, 0, 90) } else { t.lit(80) });
    let inside = Rect::new(body.x, body.y + 4, body.w, body.h - LABEL_H - 6);
    // the contextual tabs: a tint behind each run of them and a band of the accent above it
    let mut run: Option<Rect> = None;
    let tabs: Vec<(Rect, usize)> = placed.parts.iter().filter_map(|(pr, part)| if let Part::Tab(i) = part { Some((*pr, *i)) } else { None }).collect();
    for (n, (pr, i)) in tabs.iter().enumerate() {
        let context = !spec.tabs[*i].context.is_empty();
        if context {
            run = Some(match run {
                Some(a) => Rect::new(a.x, a.y, pr.right() - a.x, a.h),
                None => *pr,
            });
        }
        if run.is_some() && (!context || n + 1 == tabs.len()) {
            let a = run.take().expect("run");
            let (ar, ag, ab) = t.accent;
            p.round(Rect::new(a.x - 2, r.y, a.w + 4, TABS_H), 4.0, &mut |_, _, _| rgba(ar, ag, ab, 30));
            p.fill(Rect::new(a.x - 2, r.y, a.w + 4, 3), Theme::solid(t.accent));
        }
    }
    for (pr, part) in &placed.parts {
        let k = lit(&part.key());
        match part {
            Part::Tab(i) => draw_tab(p, *pr, &spec.tabs[*i], *i == tab, k, t),
            Part::Item { id, arrow, drop, size } => {
                if *arrow && *drop == Drop::Split {
                    // drawn with its button
                    continue;
                }
                // a quick access command, or one whose words went for a narrow window: drawn as the part says
                let item = find_item(spec, tab, id).or_else(|| spec.quick_items().into_iter().find(|i| i.id == *id)).map(|mut i| {
                    if *size == Size::Icon {
                        i.size = Size::Icon;
                    }
                    i
                });
                let Some(item) = item else {
                    // a gallery's arrow
                    if k > 0.01 {
                        p.round(*pr, 4.0, &mut |_, _, _| t.lit((40.0 * k) as u8));
                    }
                    arrow_down(p, pr.x + pr.w / 2, pr.y + pr.h / 2, Theme::solid(t.dim));
                    continue;
                };
                let arrow_k = if item.drop == Drop::Split { lit(&Part::Item { id: id.clone(), arrow: true, drop: *drop, size: *size }.key()) } else { 0.0 };
                draw_item(p, *pr, &item, st, k.max(arrow_k), arrow_k, t);
            }
            Part::More(_) => {
                if k > 0.01 {
                    p.round(*pr, 3.0, &mut |_, _, _| t.lit((40.0 * k) as u8));
                }
                corner(p, *pr, Theme::solid(t.dim));
            }
            Part::Step(id, up) => {
                let off = st.off.contains(id);
                if k > 0.01 && !off {
                    p.round(*pr, 3.0, &mut |_, _, _| t.lit((40.0 * k) as u8));
                }
                // − a bar, + a bar and its upright, in the middle
                let c = if off { Theme::solid(mix(t.dim, (128, 128, 128), 0.4)) } else { Theme::solid(t.text) };
                let (cx, cy) = (pr.x + pr.w / 2, pr.y + pr.h / 2);
                p.fill(Rect::new(cx - 4, cy - 1, 8, 2), c);
                if *up {
                    p.fill(Rect::new(cx - 1, cy - 4, 2, 8), c);
                }
            }
            Part::Card(id, n) => {
                let names = spec.tabs[tab].groups.iter().flat_map(|g| &g.columns).find_map(|c| match c {
                    Column::Gallery(g) if g.id == *id => Some(&g.names),
                    _ => None,
                });
                let pic = st.pictures.get(id).and_then(|v| v.get(*n));
                if let Some(pic) = pic {
                    draw_picture_card(p, *pr, pic, st.chosen.get(id) == Some(n), k, t);
                } else if let Some(name) = names.and_then(|ns| ns.get(*n)) {
                    let look = st.looks.get(id).and_then(|v| v.get(*n));
                    draw_card(p, *pr, name, *n, look, st.chosen.get(id) == Some(n), k, t);
                }
            }
            Part::Folded(gi) => {
                let g = &spec.tabs[tab].groups[*gi];
                draw_folded(p, *pr, g, k, t);
            }
        }
    }
    // the groups' names under them, and a line between groups
    if let Some(tb) = spec.tabs.get(tab) {
        let mut x = body.x + 6;
        for (gi, g) in tb.groups.iter().enumerate() {
            let w = widths.get(gi).copied().unwrap_or(0);
            if !folded.get(gi).copied().unwrap_or(false) {
                let room = w - if g.more.is_empty() { 8 } else { 26 };
                let name = fit(p, &g.name, label_words(), false, room as f32);
                let nw = p.width(&name, label_words(), false) as i32;
                let lx = x + (room - nw) / 2 + 4;
                p.text(&name, label_words(), lx, inside.bottom() + LABEL_H - 4, label_colour(t), false);
            }
            let line = if t.glass { crate::look::rim(34) } else { t.lit(90) };
            p.fill(Rect::new(x + w, inside.y + 4, 1, inside.h + LABEL_H - 8), line);
            x += w + 1;
        }
    }
    let _ = accent;
    // KeyTips (Alt): a letter on each tab, or on each command of the tab shown
    crate::keytips::draw(p, spec, st, &placed, &folded, t);
    remember(key, placed);
}

/// The ribbon's glass body, row by row (the form's units): darker toward the bottom.
fn glass_rows(body: Rect) -> impl Iterator<Item = (i32, u32)> {
    let (y0, h) = (body.y, body.h.max(1) as f32);
    (body.y..body.bottom()).map(move |y| {
        let k = ((y - y0) as f32 / h).clamp(0.0, 1.0);
        (y, rgba(4, (22.0 - 8.0 * k) as u8, (15.0 - 5.0 * k) as u8, (120.0 + 70.0 * k) as u8))
    })
}

fn find_item(spec: &Spec, tab: usize, id: &str) -> Option<Item> {
    spec.tabs.get(tab)?.groups.iter().flat_map(|g| &g.columns).find_map(|c| match c {
        Column::Big(i) if i.id == id => Some(i.clone()),
        Column::Rows(rows) => rows.iter().flatten().find(|i| i.id == id).cloned(),
        _ => None,
    })
}

/// A group with its small buttons' words taken off (icons alone; one with no icon keeps its words), for a window
/// too narrow for its words.
fn compacted(g: &Group) -> Group {
    let mut g = g.clone();
    for c in &mut g.columns {
        if let Column::Rows(rows) = c {
            for i in rows.iter_mut().flatten() {
                if i.size == Size::Small && !i.icon.is_empty() {
                    i.size = Size::Icon;
                }
            }
        }
    }
    g
}

fn draw_tab(p: &mut dyn Painter, r: Rect, tab: &Tab, shown: bool, k: f32, t: &Theme) {
    if !tab.menu.is_empty() {
        // the program's own menu (ไฟล์): a pill of the accent, its words bold
        let (a, b) = (mix(t.accent, (255, 255, 255), 0.18), mix(t.accent, (0, 0, 0), 0.28 - 0.12 * k.min(1.0)));
        let (y0, h) = (r.y, r.h.max(1) as f32);
        p.round(r, 6.0, &mut |_, y, d| {
            let c = mix(a, b, ((y - y0) as f32 / h).clamp(0.0, 1.0));
            if d > -1.2 {
                rgba(255, 255, 255, 90)
            } else {
                rgba(c.0, c.1, c.2, 255)
            }
        });
        let w = p.width(&tab.name, tab_words(), true) as i32;
        p.text(&tab.name, tab_words(), r.x + (r.w - w) / 2, r.y + r.h / 2 + 4, (255, 255, 255), true);
        return;
    }
    if k > 0.01 && !shown {
        p.round(r, 6.0, &mut |_, _, _| t.lit((34.0 * k.min(1.2)) as u8));
    }
    let name = fit(p, &tab.name, tab_words(), shown, (r.w - 4).max(0) as f32);
    let w = p.width(&name, tab_words(), shown) as i32;
    let color = if !tab.context.is_empty() {
        mix(t.accent, (255, 255, 255), if shown { 0.0 } else { 0.25 * k.min(1.0) })
    } else if shown {
        t.text
    } else {
        mix(t.dim, t.text, (k * 0.6).min(1.0))
    };
    p.text(&name, tab_words(), r.x + (r.w - w) / 2, r.y + r.h / 2 + 4, color, shown);
    if shown {
        // the accent under the words, with a soft glow round it
        let bar = Rect::new(r.x + (r.w - w) / 2 - 2, r.bottom() - 3, w + 4, 3);
        let glow = Rect::new(bar.x - 4, bar.y - 4, bar.w + 8, bar.h + 6);
        let (ar, ag, ab) = t.accent;
        p.round(glow, 6.0, &mut |_, _, d| rgba(ar, ag, ab, (40.0 * (-d / 5.0).clamp(0.0, 1.0)) as u8));
        p.round(bar, 1.5, &mut |_, _, _| Theme::solid(t.accent));
    }
}

/// The light behind a button: under the pointer, pressed in, or both.
fn button_back(p: &mut dyn Painter, r: Rect, on: bool, k: f32, t: &Theme) {
    if on {
        let (ar, ag, ab) = t.accent;
        let lift = (40.0 * k.min(1.0)) as u8;
        p.round(r, 5.0, &mut |_, _, d| if d > -1.2 { rgba(ar, ag, ab, 170) } else { rgba(ar, ag, ab, 52 + lift) });
    } else if k > 0.01 {
        let rim = t.lit((70.0 * k.min(1.2)) as u8);
        let fill = t.lit((30.0 * k.min(1.2)) as u8);
        p.round(r, 5.0, &mut |_, _, d| if d > -1.2 { rim } else { fill });
    }
}

fn draw_item(p: &mut dyn Painter, r: Rect, i: &Item, st: &State, k: f32, arrow_k: f32, t: &Theme) {
    let on = st.on.contains(&i.id);
    let off = st.off.contains(&i.id);
    let k = if off { 0.0 } else { k };
    let words_c = if off { mix(t.dim, (128, 128, 128), 0.4) } else { t.text };
    match i.size {
        Size::Big => {
            button_back(p, r, on, k, t);
            if i.drop == Drop::Split && arrow_k > 0.01 && !off {
                // the menu part lit a little more than the rest, and a line between
                let a = Rect::new(r.x, r.y + BIG_ICON + 5, r.w, r.h - BIG_ICON - 5);
                p.round(a, 5.0, &mut |_, _, _| t.lit((26.0 * arrow_k.min(1.2)) as u8));
                p.fill(Rect::new(r.x + 4, a.y, r.w - 8, 1), t.lit(80));
            }
            draw_icon(p, &i.icon, r.x + (r.w - BIG_ICON) / 2, r.y + 3, BIG_ICON, t.text, off);
            let lines = big_lines(p, &i.words);
            let mut y = r.y + BIG_ICON + 3 + 12;
            let n = lines.len();
            for (li, line) in lines.iter().enumerate() {
                let lw = p.width(line, words(), false) as i32;
                let with_arrow = li + 1 == n && i.drop != Drop::No;
                let total = lw + if with_arrow { ARROW_W } else { 0 };
                let x = r.x + (r.w - total) / 2;
                p.text(line, words(), x, y, words_c, false);
                if with_arrow {
                    arrow_down(p, x + lw + 7, y - 4, Theme::solid(t.dim));
                }
                y += big_line();
            }
        }
        Size::Small | Size::Icon => {
            button_back(p, r, on, k, t);
            let mut x = r.x + 6;
            if !i.icon.is_empty() {
                draw_icon(p, &i.icon, x, r.y + (r.h - SMALL_ICON) / 2, SMALL_ICON, t.text, off);
                x += SMALL_ICON + 6;
            }
            // where a menu's arrow goes: right after the words (Word's: each button's arrow by its own words, not
            // lined up at the column's edge); a split button's at its end, over its own part
            let mut arrow_x = r.right() - ARROW_W / 2 - 1;
            if i.size == Size::Small {
                let room = r.right() - x - if i.drop == Drop::No { 4 } else { ARROW_W };
                let s = fit(p, &i.words, words(), false, room as f32);
                let tw = p.text(&s, words(), x, r.y + r.h / 2 + 4, words_c, false) as i32;
                if i.drop == Drop::Whole {
                    arrow_x = arrow_x.min(x + tw + ARROW_W / 2 + 2);
                }
            }
            if i.drop != Drop::No {
                if i.drop == Drop::Split && k > 0.01 {
                    p.fill(Rect::new(r.right() - ARROW_W, r.y + 3, 1, r.h - 6), t.lit(70));
                }
                arrow_down(p, arrow_x, r.y + r.h / 2, Theme::solid(t.dim));
            }
        }
        Size::Box => {
            let (fr, fg, fb) = t.field;
            let rim = if k > 0.01 { Theme::solid(t.accent) } else { rgba(t.rim.0, t.rim.1, t.rim.2, 110) };
            let fill = rgba(fr, fg, fb, t.field_a.max(120));
            p.round(Rect::new(r.x, r.y + 1, r.w, r.h - 2), 5.0, &mut |_, _, d| if d > -1.1 { rim } else { fill });
            let shows = st.boxes.get(&i.id).cloned().unwrap_or_else(|| i.words.clone());
            let s = fit(p, &shows, words(), false, (r.w - ARROW_W - 12) as f32);
            p.text(&s, words(), r.x + 7, r.y + r.h / 2 + 4, words_c, false);
            arrow_down(p, r.right() - ARROW_W / 2 - 3, r.y + r.h / 2, Theme::solid(t.dim));
        }
        Size::Number => {
            let mut x = r.x + 6;
            if !i.icon.is_empty() {
                draw_icon(p, &i.icon, x, r.y + (r.h - SMALL_ICON) / 2, SMALL_ICON, t.text, off);
                x += SMALL_ICON + 6;
            }
            let (field, _, _) = number_parts(r);
            let s = fit(p, &i.words, words(), false, (field.x - x - 4).max(0) as f32);
            p.text(&s, words(), x, r.y + r.h / 2 + 4, words_c, false);
            let (fr, fg, fb) = t.field;
            let rim = if k > 0.01 && !off { Theme::solid(t.accent) } else { rgba(t.rim.0, t.rim.1, t.rim.2, 110) };
            let fill = rgba(fr, fg, fb, t.field_a.max(120));
            p.round(field, 4.0, &mut |_, _, d| if d > -1.1 { rim } else { fill });
            let shows = st.boxes.get(&i.id).cloned().unwrap_or_default();
            let v = fit(p, &shows, words(), false, (field.w - 10) as f32);
            let vw = p.width(&v, words(), false) as i32;
            // the number at the field's right, as a number box has it
            p.text(&v, words(), field.right() - 6 - vw, r.y + r.h / 2 + 4, words_c, false);
        }
        Size::Check => {
            if k > 0.01 {
                p.round(r, 5.0, &mut |_, _, _| t.lit((26.0 * k.min(1.2)) as u8));
            }
            let b = Rect::new(r.x + 5, r.y + (r.h - 14) / 2, 14, 14);
            if on {
                let (ar, ag, ab) = t.accent;
                p.round(b, 3.0, &mut |_, _, _| rgba(ar, ag, ab, 255));
                // the tick: two strokes of white squares
                for s in 0..3 {
                    p.fill(Rect::new(b.x + 3 + s, b.y + 6 + s, 2, 2), rgba(255, 255, 255, 255));
                }
                for s in 0..5 {
                    p.fill(Rect::new(b.x + 6 + s, b.y + 8 - s, 2, 2), rgba(255, 255, 255, 255));
                }
            } else {
                // as a settings window's tick (dialogparts::draw_tick): the field's fill in the theme's rim
                let rim = rgba(t.rim.0, t.rim.1, t.rim.2, 140);
                let fill = rgba(t.field.0, t.field.1, t.field.2, t.field_a.max(60));
                p.round(b, 3.0, &mut |_, _, d| if d > -1.3 { rim } else { fill });
            }
            p.text(&i.words, words(), r.x + 24, r.y + r.h / 2 + 4, words_c, false);
        }
    }
}

/// A card of a gallery that shows the program's picture (a table style), centred on white.
fn draw_picture_card(p: &mut dyn Painter, r: Rect, pic: &Picture, chosen: bool, k: f32, t: &Theme) {
    let rim = if chosen {
        Theme::solid(t.accent)
    } else if k > 0.01 {
        rgba(t.accent.0, t.accent.1, t.accent.2, (150.0 * k.min(1.0)) as u8)
    } else {
        rgba(0, 0, 0, 40)
    };
    let width = if chosen { -2.2 } else { -1.2 };
    p.round(r, 4.0, &mut |_, _, d| if d > width { rim } else { rgba(255, 255, 255, 255) });
    let (w, h) = ((pic.w as i32).min(r.w - 4), (pic.h as i32).min(r.h - 4));
    if w > 0 && h > 0 && w == pic.w as i32 && h == pic.h as i32 {
        p.image(&pic.rgba, pic.w, pic.h, Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h));
    }
}

/// A card of a gallery of styles: a sheet of paper showing the style on Thai words, its name under.
fn draw_card(p: &mut dyn Painter, r: Rect, name: &str, n: usize, look: Option<&CardLook>, chosen: bool, k: f32, t: &Theme) {
    let rim = if chosen {
        Theme::solid(t.accent)
    } else {
        rgba(t.accent.0, t.accent.1, t.accent.2, (150.0 * k.min(1.0)) as u8)
    };
    let width = if chosen { -2.2 } else { -1.2 };
    // as Word: no rim round a card at rest, only the one pointed at or chosen (the look survey, 2026-12-12)
    let at_rest = !chosen && k <= 0.01;
    let paper = rgba(252, 253, 252, 255);
    p.round(r, 5.0, &mut |_, _, d| if d > width && !at_rest { rim } else { paper });
    // the sample: how a style of this kind looks (its look is the document's; here its kind)
    let (size, bold, color): (f32, bool, Rgb) = match n {
        0 => (12.0, false, (30, 41, 36)),
        1 => (12.0, false, (30, 41, 36)),
        2 => (13.5, true, (5, 120, 87)),
        3 => (13.0, true, (37, 99, 235)),
        4 => (15.0, true, (20, 30, 26)),
        5 => (12.0, false, (100, 116, 108)),
        _ => (12.0, false, (124, 58, 237)),
    };
    let sample = "กขค Aa";
    match look {
        Some(l) => {
            // the style's own look, made smaller until the sample fits the card's width and its upper part
            let face = l.face.as_deref();
            let room = (r.w - 8) as f32;
            // the sizes drawn close together, their order kept (ปกติ was much smaller than หัวเรื่อง: the look
            // survey, 2026-12-12): from 13 px up, half the difference
            const FLOOR: f32 = 13.0;
            let even = if l.size > FLOOR { FLOOR + (l.size - FLOOR) / 2.0 } else { FLOOR };
            let mut size = even.clamp(4.0, ((r.h - 18) as f32 * 0.72).max(6.0));
            let mut sw = width_styled(p, face, sample, size, l.bold);
            if sw > room && sw > 0.0 {
                size = (size * room / sw).max(4.0);
                sw = width_styled(p, face, sample, size, l.bold);
            }
            let x = r.x + ((r.w as f32 - sw) / 2.0) as i32;
            let base = r.y + (r.h - 14) / 2 + (size * 0.45) as i32;
            p.text_styled(face, sample, size, x, base, l.color, l.bold, l.italic);
            if l.underline {
                p.fill(Rect::new(x, base + 2, sw as i32, 1), rgba(l.color.0, l.color.1, l.color.2, 255));
            }
        }
        None => {
            let sw = p.width(sample, size, bold) as i32;
            p.text(sample, size, r.x + (r.w - sw) / 2, r.y + r.h / 2 + 2, color, bold);
        }
    }
    // its name 10 px at least (8 px was hard to read in Thai), in the groups' colour
    let name_px = crate::desktop::text(11.5);
    let s = fit(p, name, name_px, false, (r.w - 8) as f32);
    let nw = p.width(&s, name_px, false) as i32;
    p.text(&s, name_px, r.x + (r.w - nw) / 2, r.bottom() - 4, label_colour(t), false);
}

/// A sample's width in a font by name (none: the theme's).
fn width_styled(p: &mut dyn Painter, face: Option<&str>, s: &str, size: f32, bold: bool) -> f32 {
    match face {
        Some(f) => p.width_face(f, s, size, bold),
        None => p.width(s, size, bold),
    }
}

fn draw_folded(p: &mut dyn Painter, r: Rect, g: &Group, k: f32, t: &Theme) {
    button_back(p, Rect::new(r.x + 2, r.y, r.w - 4, r.h - 4), false, k, t);
    draw_icon(p, &g.icon(), r.x + (r.w - BIG_ICON) / 2, r.y + 6, BIG_ICON, t.text, false);
    let s = fit(p, &g.name, words(), false, (r.w - ARROW_W - 8) as f32);
    let w = p.width(&s, words(), false) as i32;
    let x = r.x + (r.w - w - ARROW_W) / 2;
    let y = r.y + BIG_ICON + 15;
    p.text(&s, words(), x, y, t.text, false);
    arrow_down(p, x + w + 7, y - 4, Theme::solid(t.dim));
}

#[cfg(test)]
mod tests {
    /// `--icon-style: line`: every colour one colour of lines (white kept for what is cut out), an element marked
    /// `data-keep` (and a group's children) in its own; every icon still reads and draws that way.
    #[test]
    fn icons_as_one_colour_of_lines() {
        let svg = r##"<svg viewBox="0 0 32 32"><rect fill="url(#a)" stroke="#e11d48" stroke-width="2"/><path stroke="#ffffff" fill="none"/><g data-keep="1"><rect fill="url(#b)"/></g><rect fill="#123456"/><rect data-keep="1" fill="#fbbf24"/></svg>"##;
        let l = line_svg(svg);
        assert_eq!(l, r##"<svg viewBox="0 0 32 32"><rect fill="currentColor" stroke="currentColor" stroke-width="2"/><path stroke="#ffffff" fill="none"/><g data-keep="1"><rect fill="url(#b)"/></g><rect fill="currentColor"/><rect data-keep="1" fill="#fbbf24"/></svg>"##);
        assert_eq!(IconStyle::from_var(Some(" line ")), IconStyle::Line);
        assert_eq!(IconStyle::from_var(Some("colour")), IconStyle::Colour);
        assert_eq!(IconStyle::from_var(None), IconStyle::Colour);
        set_icon_style(IconStyle::Line);
        for n in icon_names() {
            assert!(icon(n, 32, (0, 0, 0)).is_some(), "{n} draws as lines");
        }
        // a line icon is grey only, but where it keeps its colour
        let grey = |n: &str| icon(n, 32, (40, 40, 40)).unwrap().chunks_exact(4).all(|c| c[3] < 8 || (c[0].abs_diff(c[1]) < 12 && c[1].abs_diff(c[2]) < 12));
        assert!(grey("cut") && grey("word-count"), "no colour left");
        assert!(!grey("font-color") && !grey("highlight"), "a colour's bar kept");
        set_icon_style(IconStyle::Colour);
        assert!(!grey("cut"), "the colour set again");
    }

    use super::*;

    #[test]
    fn a_ribbon_in_another_language_is_its_commands_words_from_the_table() {
        // 2026-12-15, เอกสารไผ่'s session: a word a command, so the ribbon may change and its English follow
        let text = "[หน้าแรก | ^H]\nคลิปบอร์ด\n  big paste | วาง | paste | ^V | ? วางสิ่งที่คัดลอก\n  small cut | ตัด | cut\nแบบอักษร\n  box font_name | TH Sarabun New | 150\n";
        let keys = words_keys(&parse(text), "ribbon");
        let names: Vec<&str> = keys.iter().map(|k| k.0.as_str()).collect();
        assert_eq!(names, ["ribbon.tab1", "ribbon.tab1.g1", "ribbon.paste", "ribbon.paste.about", "ribbon.cut", "ribbon.tab1.g2"], "a box's words are what it shows: none");
        let t: crate::words::Table = &[("ribbon.paste", "Paste"), ("ribbon.paste.about", "Paste what was copied"), ("ribbon.tab1", "Home"), ("ribbon.tab1.g1", "Clipboard")];
        let en = spec_in(text, Some(t), "ribbon");
        assert_eq!(en.tabs[0].name, "Home");
        assert_eq!(en.tabs[0].groups[0].name, "Clipboard");
        assert_eq!(en.words_of("paste").as_deref(), Some("Paste"));
        assert_eq!(en.words_of("cut").as_deref(), Some("ตัด"), "not translated yet: its own words");
        assert_eq!(en.tabs[0].groups[1].name, "แบบอักษร");
        assert_eq!(spec_in(text, None, "ribbon").words_of("paste").as_deref(), Some("วาง"));
        assert_eq!(spec(text).words_of("paste").as_deref(), Some("วาง"), "the Thai one is not changed by the English");
        assert!(Rc::ptr_eq(&en, &spec_in(text, Some(t), "ribbon")), "read once");
    }

    /// The glass body is a row of one colour each, every row of it once, top to bottom, darker as it goes
    /// down (a ribbon of any height, none at all, one row): no pixel of it asked for one by one.
    #[test]
    fn the_glass_body_is_drawn_a_row_at_a_time() {
        for body in [Rect::new(0, 30, 1360, 76), Rect::new(5, 0, 10, 1), Rect::new(0, 40, 800, 0), Rect::new(0, -10, 200, 500)] {
            let rows: Vec<(i32, u32)> = glass_rows(body).collect();
            assert_eq!(rows.len() as i32, body.h.max(0));
            assert!(rows.iter().enumerate().all(|(n, &(y, _))| y == body.y + n as i32), "each row once, in order");
            assert!(rows.windows(2).all(|w| (w[1].1 >> 24) >= (w[0].1 >> 24)), "darker toward the bottom");
            if let (Some(a), Some(b)) = (rows.first(), rows.last()) {
                assert_eq!(a.1 >> 24, 120, "the top as light falls on it");
                assert!(body.h < 2 || (b.1 >> 24) > 180, "the bottom");
            }
        }
    }

    /// Measures words as 7 pixels a letter and keeps the pictures drawn.
    #[derive(Default)]
    struct Mono {
        pictures: usize,
    }

    impl Painter for Mono {
        fn fill(&mut self, _: Rect, _: u32) {}
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
            self.width(s, size, b)
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        fn image(&mut self, _: &[u8], _: usize, _: usize, _: Rect) {
            self.pictures += 1;
        }
        /// A word list that knows nothing: a break after every letter.
        fn breaks(&mut self, s: &str) -> Vec<usize> {
            s.char_indices().map(|(i, c)| i + c.len_utf8()).collect()
        }
    }

    const WORD: &str = "
[ไฟล์ | file]
[หน้าแรก]
คลิปบอร์ด | clip_more
  big+ paste | วาง | paste
  small cut | ตัด | cut
  small copy | คัดลอก | copy
แบบอักษร
  box font_name | Sarabun | 120 ; box font_size | 16 | 44
  icon bold | ตัวหนา | bold ; icon italic | ตัวเอียง | italic ; icon+ font_color | สีแบบอักษร | font-color
สไตล์
  gallery style | ปกติ/หัวเรื่อง 1/ชื่อเรื่อง | 300
[มุมมอง]
แสดง
  check ruler | ไม้บรรทัด
";

    #[test]
    fn a_gallery_s_cards_show_the_program_s_pictures() {
        let spec = parse(WORD);
        let mut st = State::default();
        let area = Rect::new(0, 0, 1400, 106);
        let mut p = Mono::default();
        draw(&mut p, area, &spec, Some(&st), &Theme::LIGHT, "", &|_| 0.0);
        let before = p.pictures;
        st.pictures.insert("style".into(), vec![Picture::new(50, 36, vec![0u8; 50 * 36 * 4]); 2]);
        let mut q = Mono::default();
        draw(&mut q, area, &spec, Some(&st), &Theme::LIGHT, "", &|_| 0.0);
        assert_eq!(q.pictures, before + 2, "two cards drew the program's pictures, the third its sample");
    }

    /// Keeps each sample's words, size, colour, weight, slant and face.
    #[derive(Default)]
    struct Seen {
        texts: Vec<(String, f32, Rgb, bool, bool, Option<String>)>,
    }

    impl Painter for Seen {
        fn fill(&mut self, _: Rect, _: u32) {}
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, size: f32, _: i32, _: i32, c: Rgb, b: bool) -> f32 {
            self.texts.push((s.into(), size, c, b, false, None));
            self.width(s, size, b)
        }
        fn text_styled(&mut self, face: Option<&str>, s: &str, size: f32, _: i32, _: i32, c: Rgb, b: bool, i: bool) -> f32 {
            self.texts.push((s.into(), size, c, b, i, face.map(String::from)));
            self.width(s, size, b)
        }
        fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
            s.chars().count() as f32 * size * 0.5
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        fn breaks(&mut self, s: &str) -> Vec<usize> {
            s.char_indices().map(|(i, c)| i + c.len_utf8()).collect()
        }
    }

    #[test]
    fn a_gallery_of_styles_shows_each_card_in_its_own_look() {
        let spec = parse(WORD);
        let mut st = State::default();
        let area = Rect::new(0, 0, 1400, 106);
        let big = CardLook { size: 14.0, bold: false, italic: true, underline: false, color: (15, 71, 97), face: Some("TH Sarabun New".into()) };
        let huge = CardLook { size: 72.0, bold: true, italic: false, underline: true, color: (200, 0, 0), face: None };
        st.looks.insert("style".into(), vec![big.clone(), huge]);
        let mut p = Seen::default();
        draw(&mut p, area, &spec, Some(&st), &Theme::LIGHT, "", &|_| 0.0);
        let samples: Vec<_> = p.texts.iter().filter(|t| t.0 == "กขค Aa").collect();
        assert_eq!(samples.len(), 3, "three cards");
        // the first in its slant, colour and face; its size drawn close to the others' (13 px up, half the rest)
        assert_eq!((samples[0].1, samples[0].2, samples[0].4, samples[0].5.as_deref()), (13.5, (15, 71, 97), true, Some("TH Sarabun New")));
        // the second made small enough to fit its card (66 wide), bold and red still
        assert!(samples[1].1 < 72.0 && samples[1].1 * 0.5 * 6.0 <= 58.5, "{}", samples[1].1);
        assert!(samples[1].3 && samples[1].2 == (200, 0, 0));
        // the third, past the list, shows the sample by its place
        assert!(samples[2].5.is_none() && !samples[2].4);
    }

    /// ปกติ (11 px) and หัวเรื่อง 1 (16 px) are drawn near one size, the larger still larger; a small style is
    /// never drawn under 13 px; the names under the cards and the groups' names are 10 px and 11 px at least, darker
    /// than the theme's dim (the look survey of phai-office, 2026-12-12).
    #[test]
    fn style_cards_draw_their_sizes_close_and_the_names_readable() {
        let spec = parse(WORD);
        let mut st = State::default();
        let look = |size: f32| CardLook { size, bold: false, italic: false, underline: false, color: (0, 0, 0), face: None };
        st.looks.insert("style".into(), vec![look(11.0), look(16.0), look(6.0)]);
        let mut p = Seen::default();
        draw(&mut p, Rect::new(0, 0, 1400, 106), &spec, Some(&st), &Theme::LIGHT, "", &|_| 0.0);
        let sizes: Vec<f32> = p.texts.iter().filter(|t| t.0 == "กขค Aa").map(|t| t.1).collect();
        assert_eq!(sizes, [13.0, 14.5, 13.0]);
        let names: Vec<_> = p.texts.iter().filter(|t| t.0 == "ปกติ" || t.0 == "หัวเรื่อง 1").collect();
        assert!(!names.is_empty() && names.iter().all(|t| t.1 >= 10.0), "{names:?}");
        assert!(names.iter().all(|t| t.2 == label_colour(&Theme::LIGHT) && t.2 != Theme::LIGHT.dim));
        assert!(label_words() >= 11.0, "{}", label_words());
    }

    #[test]
    fn the_words_say_tabs_groups_and_commands() {
        let s = parse(WORD);
        assert_eq!(s.tabs.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["ไฟล์", "หน้าแรก", "มุมมอง"]);
        assert_eq!(s.tabs[0].menu, "file");
        assert_eq!(s.first_shown(), 1, "a menu tab is never the one shown");
        let home = &s.tabs[1];
        assert_eq!(home.groups[0].more, "clip_more");
        assert!(matches!(&home.groups[0].columns[0], Column::Big(i) if i.id == "paste" && i.drop == Drop::Split && i.icon == "paste"));
        assert!(matches!(&home.groups[0].columns[1], Column::Rows(r) if r.len() == 2 && r[1][0].id == "copy"));
        let Column::Rows(font) = &home.groups[1].columns[0] else { panic!("rows") };
        assert_eq!((font[0][0].size, font[0][0].width, font[0][0].drop), (Size::Box, 120, Drop::Whole));
        assert_eq!(font[1].iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["bold", "italic", "font_color"]);
        assert!(matches!(&home.groups[2].columns[0], Column::Gallery(g) if g.names.len() == 3 && g.width == 300));
        assert_eq!(s.words_of("italic").as_deref(), Some("ตัวเอียง"));
        assert_eq!(s.words_of("style:2").as_deref(), Some("ชื่อเรื่อง"));
        // more than three rows start a new column; a line it cannot read is left out
        let more = parse("[t]\ng\n  small a | a\n  small b | b\n  small c | c\n  small d | d\n  wobble x | y\n  big | no id\n  -\n");
        let cols = &more.tabs[0].groups[0].columns;
        assert_eq!(cols.len(), 2);
        assert!(matches!(&cols[1], Column::Rows(r) if r.len() == 1 && r[0][0].id == "d"));
        assert_eq!(parse("  small orphan | x\nno tab\n").tabs.len(), 0, "commands before any tab are left out");
    }

    #[test]
    fn a_click_does_what_the_part_under_it_says() {
        let mut p = Mono::default();
        let spec = parse(WORD);
        let r = Rect::new(0, 0, 1400, 156);
        let mut st = State::default();
        let t = Theme::default();
        draw(&mut p, r, &spec, Some(&st), &t, "test.ribbon", &|_| 0.0);
        assert!(p.pictures > 0, "the colour icons are drawn");
        let placed = super::placed("test.ribbon", r).expect("remembered");
        assert!(super::placed("test.ribbon", Rect::new(0, 0, 900, 156)).is_none(), "only where it was drawn");
        let at = |part: &Part| placed.parts.iter().find(|(_, p)| p == part).map(|(r, _)| *r).expect("drawn");
        let click = |st: &mut State, part: &Part| {
            let r = at(part);
            press(&placed, &spec, st, r.x + r.w / 2, r.y + r.h / 2).map(|p| p.0)
        };
        let item = |id: &str, arrow: bool, drop: Drop, size: Size| Part::Item { id: id.into(), arrow, drop, size };
        assert_eq!(click(&mut st, &item("bold", false, Drop::No, Size::Icon)), Some(Press::Command("bold".into())));
        // the big paste: its icon pastes, its words open its menu
        let paste = at(&item("paste", false, Drop::Split, Size::Big));
        assert_eq!(press(&placed, &spec, &mut st, paste.x + paste.w / 2, paste.y + 12).map(|p| p.0), Some(Press::Command("paste".into())));
        assert!(matches!(press(&placed, &spec, &mut st, paste.x + paste.w / 2, paste.bottom() - 6).map(|p| p.0), Some(Press::Menu(id, _)) if id == "paste"));
        assert!(matches!(click(&mut st, &item("font_name", true, Drop::Whole, Size::Box)), Some(Press::Menu(id, _)) if id == "font_name"));
        assert!(matches!(click(&mut st, &Part::Tab(0)), Some(Press::Menu(id, _)) if id == "file"));
        assert_eq!(click(&mut st, &Part::More("clip_more".into())), Some(Press::More("clip_more".into())));
        assert_eq!(click(&mut st, &Part::Card("style".into(), 1)), Some(Press::Command("style:1".into())));
        assert_eq!(st.chosen.get("style"), Some(&1));
        // a command that cannot be used now does nothing
        st.off.insert("cut".into());
        assert_eq!(click(&mut st, &item("cut", false, Drop::No, Size::Small)), Some(Press::Shown));
        // another tab: shown, and its tick turns on and off
        assert_eq!(click(&mut st, &Part::Tab(2)), Some(Press::Shown));
        assert_eq!(st.tab, Some(2));
        draw(&mut p, r, &spec, Some(&st), &t, "test.ribbon", &|_| 0.0);
        let placed = super::placed("test.ribbon", r).expect("remembered");
        let ruler = placed.parts.iter().find(|(_, p)| matches!(p, Part::Item { id, .. } if id == "ruler")).map(|(r, _)| *r).expect("the tick");
        for want in [true, false] {
            press(&placed, &spec, &mut st, ruler.x + 4, ruler.y + 4);
            assert_eq!(st.on.contains("ruler"), want);
        }
        assert_eq!(press(&placed, &spec, &mut st, 5, 150), None, "nothing there");
    }

    #[test]
    fn a_big_name_breaks_only_where_its_author_put_a_space() {
        let mut p = Mono::default();
        // what if: the painter's word list would break anywhere (it does not know the word)
        assert_eq!(big_lines(&mut p, "เค้าโครงเหมือนพิมพ์"), ["เค้าโครงเหมือนพิมพ์"]);
        assert_eq!(big_lines(&mut p, "เค้าโครง เหมือนพิมพ์"), ["เค้าโครง", "เหมือนพิมพ์"]);
        // the space nearest the middle; short names stay one line; odd spaces leave no empty line
        assert_eq!(big_lines(&mut p, "ทำ เครื่องหมาย รายการ"), ["ทำ เครื่องหมาย", "รายการ"]);
        assert_eq!(big_lines(&mut p, "วาง"), ["วาง"]);
        assert_eq!(big_lines(&mut p, "หน้าต่าง ใหม่"), ["หน้าต่าง", "ใหม่"], "a space is never shown on one line");
        assert_eq!(big_lines(&mut p, "เครื่องหมายรายการ "), ["เครื่องหมายรายการ"]);
        assert_eq!(big_lines(&mut p, ""), [""]);
    }

    #[test]
    fn a_narrow_window_folds_groups_from_the_right_into_menus() {
        let mut p = Mono::default();
        let spec = parse(WORD);
        let st = State::default();
        let wide = lay_out(&mut p, Rect::new(0, 0, 1400, 156), &spec, Some(&st)).1;
        assert_eq!(wide, [false, false, false]);
        let narrow_r = Rect::new(0, 0, 420, 156);
        let (placed, folded, _) = lay_out(&mut p, narrow_r, &spec, Some(&st));
        assert_eq!(folded.first(), Some(&false), "the first group stays open as long as it can");
        assert_eq!(folded.last(), Some(&true), "the last folds first");
        // everything still inside the window, and a folded group opens its commands as a menu
        assert!(placed.parts.iter().all(|(r, _)| r.right() <= narrow_r.right()), "{:?}", placed.parts);
        let (fr, _) = placed.parts.iter().find(|(_, p)| *p == Part::Folded(2)).expect("folded styles");
        let mut st = st;
        let (press_, menu) = press(&placed, &spec, &mut st, fr.x + 5, fr.y + 5).expect("a click");
        assert_eq!(press_, Press::Shown);
        let (items, _) = menu.expect("its menu");
        assert_eq!(items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["style:0", "style:1", "style:2"]);
        // a window too narrow for even the folded ones: nothing drawn outside, nothing panics
        let tiny = lay_out(&mut p, Rect::new(0, 0, 60, 156), &spec, Some(&st));
        assert!(tiny.1.iter().all(|f| *f));
    }

    /// A number (Word's เยื้องซ้าย): − and + are its own parts and send `<id>:down` and `<id>:up`; the rest sends its
    /// id; quiet while it is off; it is drawn with what the program says it shows, never outside its place.
    #[test]
    fn a_number_steps_down_and_up_and_its_field_opens() {
        let mut p = Mono::default();
        let spec = parse("[เค้าโครง]\nย่อหน้า\n  number indent_left | ซ้าย | indent-left\n  number spacing_before | ก่อน | spacing-before | 180\n");
        let item = &spec.tabs[0].groups[0].columns;
        assert!(matches!(&item[0], Column::Rows(r) if r[0][0].size == Size::Number && r[1][0].width == 180), "{item:?}");
        let mut st = State::default();
        st.boxes.insert("indent_left".into(), "1.27 ซม.".into());
        let (placed, _, _) = lay_out(&mut p, Rect::new(0, 0, 800, 156), &spec, Some(&st));
        let at = |part: &Part| placed.parts.iter().find(|(_, p)| p == part).map(|(r, _)| *r).expect("placed");
        let minus = at(&Part::Step("indent_left".into(), false));
        let plus = at(&Part::Step("indent_left".into(), true));
        let whole = at(&Part::Item { id: "indent_left".into(), arrow: false, drop: Drop::No, size: Size::Number });
        assert!(whole.x <= minus.x && plus.right() <= whole.right() && minus.right() <= plus.x);
        assert!(at(&Part::Item { id: "spacing_before".into(), arrow: false, drop: Drop::No, size: Size::Number }).w >= 180);
        let go = |st: &mut State, r: Rect| press(&placed, &spec, st, r.x + r.w / 2, r.y + r.h / 2).map(|x| x.0);
        assert_eq!(go(&mut st, plus), Some(Press::Command("indent_left:up".into())));
        assert_eq!(go(&mut st, minus), Some(Press::Command("indent_left:down".into())));
        assert_eq!(go(&mut st, Rect::new(whole.x, whole.y, 10, whole.h)), Some(Press::Command("indent_left".into())));
        st.off.insert("indent_left".into());
        assert_eq!(go(&mut st, plus), Some(Press::Shown), "off: quiet");
        // drawn: nothing panics, the words and the number fit
        draw(&mut p, Rect::new(0, 0, 800, 156), &spec, Some(&st), &Theme::default(), "num", &|_| 0.0);
        draw(&mut p, Rect::new(0, 0, 90, 156), &spec, Some(&st), &Theme::default(), "num", &|_| 1.0);
    }

    const CONTEXT: &str = "
[ไฟล์ | file]
[หน้าแรก]
กลุ่ม
  small a | เอ
[แทรก]
กลุ่ม
  small b | บี
[หัวกระดาษและท้ายกระดาษ | context:hf]
ปิด
  big close_hf | ปิด หัวกระดาษ | close
[เค้าโครงตาราง | context:table]
แถว
  small row_above | แทรกแถวบน
[รูปแบบรูปภาพ | context]
ขนาด
  small width | กว้าง
";

    fn tab_names(spec: &Spec, st: &State, r: Rect) -> Vec<usize> {
        let mut p = Mono::default();
        lay_out(&mut p, r, spec, Some(st)).0.parts.iter().filter_map(|(_, p)| if let Part::Tab(i) = p { Some(*i) } else { None }).collect()
    }

    #[test]
    fn a_contextual_tab_is_hidden_until_the_program_shows_it() {
        let spec = parse(CONTEXT);
        assert_eq!(spec.tabs[3].context, "hf");
        assert_eq!(spec.tabs[5].context, "รูปแบบรูปภาพ", "`context` alone: its own name");
        assert_eq!(spec.tabs[0].menu, "file");
        assert_eq!(spec.first_shown(), 1);
        let wide = Rect::new(0, 0, 1000, 156);
        let mut st = State::default();
        assert_eq!(tab_names(&spec, &st, wide), [0, 1, 2], "none shown: not in the row, and not clickable");
        // the program says: the header's tab, chosen as it appears
        st.set_contexts(&spec, &[("hf", true)]);
        assert_eq!(tab_names(&spec, &st, wide), [0, 1, 2, 3]);
        assert_eq!(shown(&spec, Some(&st)), 3);
        // lit again with the same words (each frame): nothing changes, the user's own choice stays
        st.tab = Some(2);
        st.set_contexts(&spec, &[("hf", true)]);
        assert_eq!(shown(&spec, Some(&st)), 2, "chosen only when it first appears");
        // a second one appears without asking to be chosen
        st.set_contexts(&spec, &[("hf", true), ("table", false), ("no-such", true)]);
        assert_eq!(tab_names(&spec, &st, wide), [0, 1, 2, 3, 4], "an id the form does not have is left out");
        assert_eq!(shown(&spec, Some(&st)), 2);
        // it goes while it is the tab shown: the tab before comes back
        st.set_contexts(&spec, &[("hf", true)]);
        st.tab = Some(3);
        st.back = Some(2);
        st.set_contexts(&spec, &[]);
        assert_eq!(tab_names(&spec, &st, wide), [0, 1, 2]);
        assert_eq!(shown(&spec, Some(&st)), 2);
        assert_eq!(st.back, None);
        // a tab the program set that is hidden is never the one shown
        st.tab = Some(4);
        assert_eq!(shown(&spec, Some(&st)), 1);
        assert_eq!(shown(&spec, None), 1);
        // a contextual tab is clickable once shown, and shows its groups
        let mut p = Mono::default();
        let mut st = State::default();
        st.set_contexts(&spec, &[("hf", false)]);
        let t = Theme::default();
        draw(&mut p, wide, &spec, Some(&st), &t, "test.context", &|_| 0.0);
        let placed = super::placed("test.context", wide).expect("drawn");
        let (r, _) = placed.parts.iter().find(|(_, p)| *p == Part::Tab(3)).expect("its tab");
        assert_eq!(press(&placed, &spec, &mut st, r.x + 3, r.y + 3).map(|p| p.0), Some(Press::Shown));
        assert_eq!(st.tab, Some(3));
        draw(&mut p, wide, &spec, Some(&st), &t, "test.context", &|_| 0.0);
        let placed = super::placed("test.context", wide).expect("drawn");
        assert!(placed.parts.iter().any(|(_, p)| matches!(p, Part::Item { id, .. } if id == "close_hf")));
    }

    /// Word's KeyTips: Alt shows the tabs' letters, a tab's letter its commands', a command's letter does
    /// what a click does; two letters narrow then choose; Escape goes back a level; a click puts them away.
    #[test]
    fn keytips_choose_a_tab_then_a_command_and_escape_goes_back() {
        use crate::keytips::{key, tips, TipKey, Tips};
        const TIPS: &str = "
[ไฟล์ | file | ^F]
[หน้าแรก | ^H]
คลิปบอร์ด | clip_more | ^FO
  big+ paste | วาง | paste | ^V
  small cut | ตัด | cut
  small copy | คัดลอก | copy
แบบอักษร
  box font_name | Sarabun | 120 | ^FF ; box font_size | 16 | 44 | ^FS
  icon bold | ตัวหนา | bold | ^1 ; icon italic | ตัวเอียง | italic | ^2 ; icon+ font_color | สีแบบอักษร | font-color
สไตล์
  gallery style | ปกติ/หัวเรื่อง 1/ชื่อเรื่อง | 300 | ^L
[มุมมอง | ^W]
แสดง
  check ruler | ไม้บรรทัด
";
        let spec = parse(TIPS);
        assert_eq!((spec.tabs[1].name.as_str(), spec.tabs[1].tip.as_str()), ("หน้าแรก", "H"), "a tip is its own part, not the name's");
        assert_eq!(spec.tabs[1].groups[0].more, "clip_more");
        assert_eq!(spec.tabs[1].groups[0].tip, "FO");
        assert_eq!(find_item(&spec, 1, "paste").map(|i| (i.icon, i.tip)), Some(("paste".to_string(), "V".to_string())));
        assert_eq!(find_item(&spec, 1, "font_name").map(|i| (i.width, i.tip)), Some((120, "FF".to_string())));
        let r = Rect::new(0, 0, 1000, 106);
        let mut p = Mono::default();
        let mut st = State { tips: Some(Tips::default()), ..State::default() };
        let (placed, folded, _) = lay_out(&mut p, r, &spec, Some(&st));
        let at_tabs: Vec<String> = tips(&spec, &st, &placed, &folded).into_iter().map(|t| t.0).collect();
        assert_eq!(at_tabs, ["F", "H", "W"]);
        // W: the View tab and its commands' letters
        assert_eq!(key(&spec, &mut st, &placed, &folded, TipKey::Letter('w')).map(|p| p.0), Some(Press::Shown));
        assert_eq!((st.tab, st.tips.clone()), (Some(2), Some(Tips { tab: Some(2), typed: String::new() })));
        let (placed, folded, _) = lay_out(&mut p, r, &spec, Some(&st));
        let view: Vec<String> = tips(&spec, &st, &placed, &folded).into_iter().map(|t| t.0).collect();
        assert_eq!(view, ["R"], "ruler: R from its id");
        // R turns the tick, as a click does, and the tips go
        assert_eq!(key(&spec, &mut st, &placed, &folded, TipKey::Letter('R')).map(|p| p.0), Some(Press::Command("ruler".into())));
        assert!(st.on.contains("ruler") && st.tips.is_none());
        // again: Alt, H, then F narrows to FO FF FS (and font_color's F-pair), S chooses the size box
        st.tips = Some(Tips::default());
        let (placed, folded, _) = lay_out(&mut p, r, &spec, Some(&st));
        key(&spec, &mut st, &placed, &folded, TipKey::Letter('h'));
        let (placed, folded, _) = lay_out(&mut p, r, &spec, Some(&st));
        let home = tips(&spec, &st, &placed, &folded);
        let names: Vec<&str> = home.iter().map(|t| t.0.as_str()).collect();
        assert!(names.contains(&"V") && names.contains(&"1") && names.contains(&"L") && names.contains(&"FO"), "{names:?}");
        for (i, a) in names.iter().enumerate() {
            assert!(!a.is_empty());
            assert!(names.iter().enumerate().all(|(j, b)| i == j || !b.starts_with(a)), "{a}: {names:?}");
        }
        assert_eq!(key(&spec, &mut st, &placed, &folded, TipKey::Letter('f')).map(|p| p.0), Some(Press::Shown));
        assert_eq!(st.tips.as_ref().map(|t| t.typed.as_str()), Some("F"));
        assert!(matches!(key(&spec, &mut st, &placed, &folded, TipKey::Letter('s')), Some((Press::Menu(id, _), None)) if id == "font_size"));
        assert!(st.tips.is_none());
        // a letter of none stays; Escape: the letters typed, then the tabs, then away
        st.tips = Some(Tips { tab: Some(1), typed: "F".into() });
        assert_eq!(key(&spec, &mut st, &placed, &folded, TipKey::Letter('Q')).map(|p| p.0), Some(Press::Shown));
        assert_eq!(st.tips.as_ref().map(|t| t.typed.as_str()), Some("F"), "nothing begins FQ: as it was");
        key(&spec, &mut st, &placed, &folded, TipKey::Back);
        assert_eq!(st.tips, Some(Tips { tab: Some(1), typed: String::new() }));
        key(&spec, &mut st, &placed, &folded, TipKey::Back);
        assert_eq!(st.tips, Some(Tips::default()));
        key(&spec, &mut st, &placed, &folded, TipKey::Back);
        assert_eq!(st.tips, None);
        // the file tab's letter opens its menu; any other key puts them away and is not theirs
        st.tips = Some(Tips::default());
        let (placed, folded, _) = lay_out(&mut p, r, &spec, Some(&st));
        assert!(matches!(key(&spec, &mut st, &placed, &folded, TipKey::Letter('F')), Some((Press::Menu(m, _), None)) if m == "file"));
        st.tips = Some(Tips::default());
        assert_eq!(key(&spec, &mut st, &placed, &folded, TipKey::Other), None);
        assert_eq!(st.tips, None);
        // a click puts them away
        st.tips = Some(Tips::default());
        draw(&mut p, r, &spec, Some(&st), &Theme::default(), "test.tips", &|_| 0.0);
        let placed = super::placed("test.tips", r).expect("drawn");
        let (tr, _) = placed.parts.iter().find(|(_, p)| *p == Part::Tab(1)).cloned().expect("home");
        press(&placed, &spec, &mut st, tr.x + 2, tr.y + 2);
        assert_eq!(st.tips, None);
        // narrow: the folded groups have letters, and one opens its commands in a menu
        let narrow = Rect::new(0, 0, 200, 106);
        st.tab = Some(1);
        st.tips = Some(Tips { tab: Some(1), typed: String::new() });
        let (placed, folded, _) = lay_out(&mut p, narrow, &spec, Some(&st));
        assert!(folded.iter().any(|f| *f));
        let list = tips(&spec, &st, &placed, &folded);
        let (k, _, _) = list.iter().find(|t| matches!(t.2, Part::Folded(_))).cloned().expect("a folded group's tip");
        let mut got = None;
        for c in k.chars() {
            got = key(&spec, &mut st, &placed, &folded, TipKey::Letter(c));
        }
        assert!(matches!(&got, Some((Press::Shown, Some((items, _)))) if !items.is_empty()), "{got:?}");
    }

    #[test]
    fn a_row_of_many_contextual_tabs_fits_a_narrow_window() {
        let spec = parse(CONTEXT);
        let mut st = State::default();
        st.set_contexts(&spec, &[("hf", true), ("table", false), ("รูปแบบรูปภาพ", false)]);
        for w in [1000, 420, 300, 200, 120, 40, 0] {
            let r = Rect::new(0, 0, w, 156);
            let mut p = Mono::default();
            let placed = lay_out(&mut p, r, &spec, Some(&st)).0;
            let tabs: Vec<(Rect, usize)> = placed.parts.iter().filter_map(|(r, p)| if let Part::Tab(i) = p { Some((*r, *i)) } else { None }).collect();
            assert!(tabs.iter().all(|(t, _)| t.right() <= r.right().max(8 + 1) && t.w >= 0), "width {w}: {tabs:?}");
            assert!(tabs.windows(2).all(|p| p[0].0.right() <= p[1].0.x), "width {w}: no overlap");
            // the contextual ones and the tab shown are never the ones that leave
            if w >= 200 {
                for i in [3, 4, 5] {
                    assert!(tabs.iter().any(|(_, t)| *t == i), "width {w}: contextual tab {i} stays");
                }
                assert!(tabs.iter().any(|(_, t)| *t == 0), "the menu tab stays");
            }
        }
        // drawing it at every width does not panic (the band and the cut words)
        for w in [1000, 200, 40] {
            let mut p = Mono::default();
            draw(&mut p, Rect::new(0, 0, w, 156), &spec, Some(&st), &Theme::default(), "test.many", &|_| 0.0);
        }
    }

    #[test]
    fn every_colour_icon_is_read_and_drawn_once() {
        let names = icon_names();
        assert!(names.len() >= 140, "{}", names.len());
        for n in &names {
            assert!(icon(n, 16, (255, 255, 255)).is_some(), "{n} is refused by phai-icon");
        }
        let a = icon("bold", 32, (1, 2, 3)).expect("bold");
        let b = icon("bold", 32, (1, 2, 3)).expect("bold");
        assert!(Rc::ptr_eq(&a, &b), "drawn once, kept");
        assert!(icon("no-such-icon", 16, (0, 0, 0)).is_none());
    }

    /// Mail's icons (สารไผ่, 2026-12-09, phai-office's session): each there, inked at 16 and 32
    /// pixels, its outline in the theme's words (currentColor) and a colour of its own.
    #[test]
    fn mail_s_icons_are_there_and_inked() {
        let mail = ["new-mail", "reply", "reply-all", "forward-mail", "send", "inbox", "sent-items", "outbox", "junk", "archive", "flag", "attach", "mark-read", "mark-unread", "send-receive", "address-book", "move-to-folder", "mail-folder", "high-importance", "low-importance", "html", "text", "rules"];
        for n in mail {
            for px in [16u32, 32] {
                let rgba = icon(n, px, (10, 20, 30)).unwrap_or_else(|| panic!("{n}"));
                let inked = rgba.chunks(4).filter(|c| c[3] > 128).count();
                assert!(inked * 8 > (px * px) as usize, "{n} at {px}: {inked} pixels inked");
                assert!(rgba.chunks(4).any(|c| c[3] > 200 && (c[0], c[1], c[2]) != (10, 20, 30) && (c[0], c[1], c[2]) != (255, 255, 255)), "{n}: a colour of its own");
            }
        }
    }

    const QUICK: &str = "
[ไฟล์ | file]
[แถบด่วน | quick]
  icon save | บันทึก | disk | ? เก็บเอกสารนี้ลงไฟล์ ; icon+ undo | เลิกทำ | undo ; icon redo | ทำซ้ำ | redo
[หน้าแรก]
แบบอักษร | font_more
  small bold | ตัวหนา | bold | ? ทำให้ข้อความเป็นตัวหนา ; small italic | ตัวเอียง | italic ; small underline | ขีดเส้นใต้ | underline
  small strike | ขีดทับ | strike ; small sub | ตัวห้อย | subscript
ย่อหน้า | para_more
  small left | ชิดซ้าย | align-left ; small center | กึ่งกลาง | align-center ; small right | ชิดขวา | align-right
  small bullets | หัวข้อย่อย | bullets ; small numbers | ลำดับเลข | numbering
[แทรก]
หน้า
  big page | หน้าว่าง | blank-page
";

    /// The quick access commands (Word's บันทึก, เลิกทำ with its list): not a tab, small icons at the tab row's right,
    /// the undo's arrow its menu; a command's `? words` are its tip's.
    #[test]
    fn the_quick_access_commands_stand_at_the_tab_row_s_right() {
        let mut p = Mono::default();
        let spec = parse(QUICK);
        assert_eq!(spec.tabs.iter().filter(|t| t.quick).count(), 1);
        assert_eq!(spec.quick_items().iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["save", "undo", "redo"]);
        assert_eq!(spec.first_shown(), 2, "the quick commands are never the tab shown");
        assert!(!spec.visible(1, None));
        assert_eq!(spec.item("save").map(|i| i.about), Some("เก็บเอกสารนี้ลงไฟล์".into()));
        assert_eq!(spec.item("bold").map(|i| (i.words, i.icon, i.about)), Some(("ตัวหนา".into(), "bold".into(), "ทำให้ข้อความเป็นตัวหนา".into())));
        let r = Rect::new(0, 0, 1000, 120);
        let st = State::default();
        let (placed, _, _) = lay_out(&mut p, r, &spec, Some(&st));
        let tabs: Vec<Rect> = placed.parts.iter().filter(|(_, pt)| matches!(pt, Part::Tab(_))).map(|(r, _)| *r).collect();
        assert_eq!(tabs.len(), 3, "ไฟล์ หน้าแรก แทรก: no tab for the quick commands");
        let save = placed.parts.iter().find(|(_, pt)| matches!(pt, Part::Item { id, .. } if id == "save")).map(|(r, _)| *r).expect("save");
        assert!(save.y < TABS_H && save.right() <= r.right() && save.x > tabs.last().unwrap().right(), "{save:?}");
        let mut st = st;
        let undo_arrow = placed.parts.iter().find(|(_, pt)| matches!(pt, Part::Item { id, arrow: true, .. } if id == "undo")).map(|(r, _)| *r).expect("its arrow");
        assert!(matches!(press(&placed, &spec, &mut st, undo_arrow.x + 2, undo_arrow.y + 5), Some((Press::Menu(id, _), _)) if id == "undo"));
        assert_eq!(press(&placed, &spec, &mut st, save.x + 4, save.y + 5).map(|x| x.0), Some(Press::Command("save".into())));
        draw(&mut p, r, &spec, Some(&st), &Theme::default(), "quick", &|_| 0.0);
        // a window too narrow for them: the tabs keep the row
        let (placed, _, _) = lay_out(&mut p, Rect::new(0, 0, 100, 120), &spec, Some(&st));
        assert!(!placed.parts.iter().any(|(_, pt)| matches!(pt, Part::Item { id, .. } if id == "save")));
    }

    /// Folded to the tab row (Word's ย่อ ribbon): a double click on a tab folds it and opens it again; folded, a tab
    /// clicked shows it whole for a moment, a command chosen folds it again; only the tabs and the quick commands are
    /// placed while folded.
    #[test]
    fn the_ribbon_folds_to_its_tabs_and_a_click_shows_it_for_a_moment() {
        let mut p = Mono::default();
        let spec = parse(QUICK);
        let r = Rect::new(0, 0, 1000, 120);
        let mut st = State::default();
        let (placed, _, _) = lay_out(&mut p, r, &spec, Some(&st));
        let home = placed.parts.iter().find(|(_, pt)| *pt == Part::Tab(2)).map(|(r, _)| *r).unwrap();
        press(&placed, &spec, &mut st, home.x + 3, home.y + 3);
        press(&placed, &spec, &mut st, home.x + 3, home.y + 3);
        assert!(st.collapsed && st.tabs_only(), "a double click folds it");
        let (folded, _, _) = lay_out(&mut p, Rect::new(0, 0, 1000, TABS_H), &spec, Some(&st));
        assert!(folded.parts.iter().all(|(r, pt)| r.bottom() <= TABS_H && matches!(pt, Part::Tab(_) | Part::Item { .. })), "{:?}", folded.parts);
        draw(&mut p, Rect::new(0, 0, 1000, TABS_H), &spec, Some(&st), &Theme::default(), "fold", &|_| 0.0);
        // a slow click: shown for a moment
        st.last_tab = None;
        press(&folded, &spec, &mut st, home.x + 3, home.y + 3);
        assert!(st.collapsed && st.popped && !st.tabs_only());
        let (whole, _, _) = lay_out(&mut p, r, &spec, Some(&st));
        let bold = whole.parts.iter().find(|(_, pt)| matches!(pt, Part::Item { id, .. } if id == "bold")).map(|(r, _)| *r).expect("bold shown");
        assert_eq!(press(&whole, &spec, &mut st, bold.x + 3, bold.y + 3).map(|x| x.0), Some(Press::Command("bold".into())));
        assert!(st.tabs_only(), "the command chosen: folded again");
        // a double click again: open
        st.last_tab = None;
        press(&folded, &spec, &mut st, home.x + 3, home.y + 3);
        press(&folded, &spec, &mut st, home.x + 3, home.y + 3);
        assert!(!st.collapsed && !st.popped);
    }

    /// Too narrow: first the small buttons' words go (icons alone), from the right group, then groups fold; a button
    /// with no icon keeps its words.
    #[test]
    fn a_narrow_window_takes_the_words_off_before_it_folds() {
        let mut p = Mono::default();
        let spec = parse(QUICK);
        let st = State { tab: Some(2), ..Default::default() };
        let size_of = |placed: &Placed, id: &str| placed.parts.iter().find_map(|(_, pt)| match pt {
            Part::Item { id: i, size, arrow: false, .. } if i == id => Some(*size),
            _ => None,
        });
        let (wide, folded, _) = lay_out(&mut p, Rect::new(0, 0, 2000, 120), &spec, Some(&st));
        assert_eq!(folded, [false, false]);
        assert_eq!(size_of(&wide, "bold"), Some(Size::Small));
        let need = |w: i32| lay_out(&mut Mono::default(), Rect::new(0, 0, w, 120), &spec, Some(&st));
        // narrower step by step: the right group goes to icons first, while the left keeps its words
        let mut seen_right_icons_left_words = false;
        let mut seen_fold = false;
        for w in (60..2000).rev().step_by(10) {
            let (pl, folded, _) = need(w);
            if size_of(&pl, "left") == Some(Size::Icon) && size_of(&pl, "bold") == Some(Size::Small) {
                seen_right_icons_left_words = true;
            }
            if folded.iter().any(|f| *f) {
                seen_fold = true;
                assert!(seen_right_icons_left_words, "the words go before a group folds");
                break;
            }
        }
        assert!(seen_fold);
        let (pl, _, _) = need(1200);
        draw(&mut p, Rect::new(0, 0, 1200, 120), &spec, Some(&st), &Theme::default(), "tight", &|_| 0.0);
        let _ = pl;
    }
}
