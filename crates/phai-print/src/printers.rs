//! The machine's printers, as Windows' "Printers & scanners" keeps them: the list (found on the LAN
//! or added by address), the one printed to first, each printer's own choices (paper, colour, two
//! sides, quality), what a printer says of itself (RFC 8011 5.4: its state and why, its ink or
//! toner, what paper and sides it takes), its jobs (Get-Jobs, Cancel-Job: RFC 8011 4.2.6, 4.3.3),
//! and a job sent with the choices (Print-Job's Job Template attributes, RFC 8011 5.2; PWG 5100.13).
//!
//! The list is kept in `/etc/phai/printers.conf` (the machine's, as the printers are), as text:
//!
//! ```text
//! default = ipp://192.168.1.40/ipp/print
//! [printer]
//! name = Brother HL-L2350DW
//! uri = ipp://192.168.1.40/ipp/print
//! paper = iso_a4_210x297mm
//! ...
//! ```

use crate::ipp::{self, Attr, Message};

pub const FILE: &str = "/etc/phai/printers.conf";
/// No more printers than this are kept: a list a person reads, and a file read at every start.
pub const MOST: usize = 64;

pub use crate::ipp::{CANCEL_JOB, GET_JOBS};

/// Printing on one side or both (RFC 8011 5.2.8 `sides`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sides {
    #[default]
    One,
    /// Turned on the long edge, as a book.
    Long,
    /// Turned on the short edge, as a calendar.
    Short,
}

impl Sides {
    pub const ALL: [Sides; 3] = [Sides::One, Sides::Long, Sides::Short];

    pub fn keyword(self) -> &'static str {
        match self {
            Sides::One => "one-sided",
            Sides::Long => "two-sided-long-edge",
            Sides::Short => "two-sided-short-edge",
        }
    }

    pub fn from_keyword(k: &str) -> Option<Sides> {
        Sides::ALL.into_iter().find(|s| s.keyword() == k)
    }

    pub fn words(self, en: bool) -> &'static str {
        match (self, en) {
            (Sides::One, false) => "หน้าเดียว",
            (Sides::Long, false) => "สองหน้า พลิกด้านยาว",
            (Sides::Short, false) => "สองหน้า พลิกด้านสั้น",
            (Sides::One, true) => "One side",
            (Sides::Long, true) => "Both sides, long edge",
            (Sides::Short, true) => "Both sides, short edge",
        }
    }
}

/// The print quality (RFC 8011 5.2.13 `print-quality`: 3 draft, 4 normal, 5 high).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    Draft,
    #[default]
    Normal,
    High,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Draft, Quality::Normal, Quality::High];

    pub fn value(self) -> i32 {
        match self {
            Quality::Draft => 3,
            Quality::Normal => 4,
            Quality::High => 5,
        }
    }

    pub fn from_value(v: i32) -> Option<Quality> {
        Quality::ALL.into_iter().find(|q| q.value() == v)
    }

    pub fn key(self) -> &'static str {
        match self {
            Quality::Draft => "draft",
            Quality::Normal => "normal",
            Quality::High => "high",
        }
    }

    pub fn words(self, en: bool) -> &'static str {
        match (self, en) {
            (Quality::Draft, false) => "ร่าง (ประหยัดหมึก)",
            (Quality::Normal, false) => "ปกติ",
            (Quality::High, false) => "ละเอียด",
            (Quality::Draft, true) => "Draft (saves ink)",
            (Quality::Normal, true) => "Normal",
            (Quality::High, true) => "High",
        }
    }
}

/// One printer of the list, with its own choices.
#[derive(Debug, Clone, PartialEq)]
pub struct Printer {
    /// What people read: the printer's make and model, or what its owner named it.
    pub name: String,
    pub uri: String,
    pub location: String,
    /// Added by its address (not found on the LAN): kept when it does not answer a search.
    pub by_hand: bool,
    /// A PWG self-describing media name (PWG 5101.1), "iso_a4_210x297mm".
    pub paper: String,
    pub color: bool,
    pub sides: Sides,
    pub quality: Quality,
}

impl Printer {
    pub fn new(name: &str, uri: &str) -> Printer {
        Printer { name: clean(name, 120), uri: uri.trim().into(), location: String::new(), by_hand: false, paper: A4.into(), color: true, sides: Sides::One, quality: Quality::Normal }
    }
}

pub const A4: &str = "iso_a4_210x297mm";

/// The list of printers and the one printed to first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Printers {
    pub list: Vec<Printer>,
    /// The default printer's address; none chosen: the first of the list.
    pub default: Option<String>,
}

/// A line's text kept to what a file line and a label can carry: no line breaks or control
/// characters, at most `most` characters.
fn clean(s: &str, most: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(most).collect::<String>().trim().to_string()
}

/// Whether an address is one Phai can send to: ipp:// or http://, with a host.
pub fn usable_uri(uri: &str) -> bool {
    crate::split_any(uri.trim()).map(|(h, p, _)| (h, p)).is_some_and(|(h, _)| !h.starts_with(':') && !h.is_empty()) && !uri.contains(char::is_whitespace)
}

/// What a person typed as a printer's address made into one: `192.168.1.40`, `printer.local`,
/// `ipp://...`, `http://host:631/ipp/print`. None when it cannot be an address.
pub fn address_from(typed: &str) -> Option<String> {
    let t = typed.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let uri = if lower.starts_with("ipp://") || lower.starts_with("http://") {
        t.to_string()
    } else if lower.starts_with("ipps://") || lower.starts_with("https://") {
        // no TLS in phai-http yet: the plain port of the same printer
        return None;
    } else {
        format!("ipp://{t}/ipp/print")
    };
    usable_uri(&uri).then_some(uri)
}

impl Printers {
    /// The printer printed to first: the one chosen, or the first.
    pub fn default_printer(&self) -> Option<&Printer> {
        self.default.as_ref().and_then(|d| self.list.iter().find(|p| &p.uri == d)).or(self.list.first())
    }

    pub fn find(&self, uri: &str) -> Option<&Printer> {
        self.list.iter().find(|p| p.uri == uri)
    }

    pub fn find_mut(&mut self, uri: &str) -> Option<&mut Printer> {
        self.list.iter_mut().find(|p| p.uri == uri)
    }

    /// A printer added (or, already there, its name and place refreshed). False when the list is
    /// full or the address is not one.
    pub fn add(&mut self, p: Printer) -> bool {
        if !usable_uri(&p.uri) {
            return false;
        }
        if let Some(old) = self.find_mut(&p.uri) {
            if !p.name.is_empty() {
                old.name = p.name;
            }
            if !p.location.is_empty() {
                old.location = p.location;
            }
            old.by_hand |= p.by_hand;
            return true;
        }
        if self.list.len() >= MOST {
            return false;
        }
        self.list.push(p);
        true
    }

    /// A printer taken away; the default goes with it.
    pub fn remove(&mut self, uri: &str) {
        self.list.retain(|p| p.uri != uri);
        if self.default.as_deref() == Some(uri) {
            self.default = None;
        }
    }

    pub fn parse(text: &str) -> Printers {
        let mut out = Printers::default();
        let mut cur: Option<Printer> = None;
        let finish = |cur: &mut Option<Printer>, out: &mut Printers| {
            if let Some(p) = cur.take() {
                if usable_uri(&p.uri) && out.find(&p.uri).is_none() && out.list.len() < MOST {
                    out.list.push(p);
                }
            }
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "[printer]" {
                finish(&mut cur, &mut out);
                cur = Some(Printer::new("", ""));
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match cur.as_mut() {
                None => {
                    if k == "default" && !v.is_empty() {
                        out.default = Some(v.into());
                    }
                }
                Some(p) => match k {
                    "name" => p.name = clean(v, 120),
                    "uri" => p.uri = v.into(),
                    "location" => p.location = clean(v, 120),
                    "by-hand" => p.by_hand = v == "yes",
                    "paper" if !v.is_empty() && v.len() < 64 => p.paper = v.into(),
                    "color" => p.color = v != "no",
                    "sides" => p.sides = Sides::from_keyword(v).unwrap_or_default(),
                    "quality" => p.quality = Quality::ALL.into_iter().find(|q| q.key() == v).unwrap_or_default(),
                    _ => {}
                },
            }
        }
        finish(&mut cur, &mut out);
        // a default no printer has: none
        if out.default.as_ref().is_some_and(|d| out.find(d).is_none()) {
            out.default = None;
        }
        out
    }

    pub fn to_text(&self) -> String {
        let mut s = String::from("# Phai OS printers (แผงควบคุม > เครื่องพิมพ์)\n");
        if let Some(d) = &self.default {
            s += &format!("default = {d}\n");
        }
        for p in &self.list {
            s += &format!(
                "[printer]\nname = {}\nuri = {}\nlocation = {}\nby-hand = {}\npaper = {}\ncolor = {}\nsides = {}\nquality = {}\n",
                clean(&p.name, 120),
                p.uri,
                clean(&p.location, 120),
                if p.by_hand { "yes" } else { "no" },
                p.paper,
                if p.color { "yes" } else { "no" },
                p.sides.keyword(),
                p.quality.key()
            );
        }
        s
    }
}

/// A printer heard on the LAN (DNS-SD `_ipp._tcp`) as a list entry: its name from TXT `ty` (its
/// make and model, Bonjour Printing 1.2 / PWG 5100.14), else the service's instance name; its
/// place from TXT `note`; its address from [`crate::uri_for`].
pub fn found_printer(instance: &str, host: &str, port: u16, txt: &[String]) -> Printer {
    let get = |k: &str| txt.iter().find_map(|t| t.split_once('=').filter(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.to_string())).filter(|v| !v.trim().is_empty());
    let name = get("ty").unwrap_or_else(|| instance.to_string());
    let mut p = Printer::new(&name, &crate::uri_for(host, port, txt));
    p.location = clean(&get("note").unwrap_or_default(), 120);
    p
}

/// The printers on the LAN, each once (a printer heard twice, by IPv4 and IPv6, is one).
#[cfg(unix)]
pub fn find(wait: std::time::Duration) -> std::io::Result<Vec<Printer>> {
    let plain = phai_discover::net::browse("_ipp._tcp", wait)?;
    // ipps (RFC 7472): an office print server that asks for a sign-in is announced so alone (พม3);
    // a printer that offers both keeps plain ipp, its own certificate being one nobody signed
    let secure = phai_discover::net::browse("_ipps._tcp", wait).unwrap_or_default();
    let mut out: Vec<Printer> = Vec::new();
    for (f, tls) in plain.iter().map(|f| (f, false)).chain(secure.iter().map(|f| (f, true))) {
        if tls && plain.iter().any(|p| p.instance == f.instance) {
            continue;
        }
        // IPv4 first; else its IPv6 address (with the link it was heard on when link-local); else its name
        let host = f.addr.map(|a| a.to_string()).or_else(|| f.addr6_text()).unwrap_or_else(|| f.host.trim_end_matches('.').to_string());
        let mut p = found_printer(&f.instance, &host, f.port, &f.txt);
        if tls {
            p.uri = p.uri.replacen("ipp://", "ipps://", 1);
        }
        if !out.iter().any(|o| o.uri == p.uri) && out.len() < MOST {
            out.push(p);
        }
    }
    Ok(out)
}

/// What a printer is doing (RFC 8011 5.4.11 `printer-state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Unknown,
    Idle,
    Busy,
    Stopped,
}

impl State {
    pub fn words(self, en: bool) -> &'static str {
        match (self, en) {
            (State::Unknown, false) => "ไม่ทราบสถานะ",
            (State::Idle, false) => "พร้อมพิมพ์",
            (State::Busy, false) => "กำลังพิมพ์",
            (State::Stopped, false) => "หยุดอยู่",
            (State::Unknown, true) => "State unknown",
            (State::Idle, true) => "Ready",
            (State::Busy, true) => "Printing",
            (State::Stopped, true) => "Stopped",
        }
    }
}

/// One of a printer's inks or toners (PWG 5100.9's `marker-*`, the levels 0-100; -1 none can be
/// told, -2 unknown, -3 some left).
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub name: String,
    /// "#RRGGBB" (the first, when it is several), or empty.
    pub color: String,
    pub level: i32,
    pub low: i32,
}

/// What a printer says of itself.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Status {
    pub model: String,
    pub location: String,
    pub state: State,
    /// Its state reasons, "none" left out, the -report/-warning/-error suffix with them.
    pub reasons: Vec<String>,
    pub markers: Vec<Marker>,
    /// The paper it takes (PWG self-describing names), at most 40.
    pub media: Vec<String>,
    pub media_default: String,
    pub color: bool,
    pub sides: Vec<Sides>,
    pub qualities: Vec<Quality>,
    /// It takes PWG Raster, the only format Phai sends today.
    pub raster: bool,
    pub resolutions: Vec<u32>,
}

fn ints(a: Option<&Attr>) -> Vec<i32> {
    a.map(|a| a.values.iter().filter_map(|(_, v)| <[u8; 4]>::try_from(v.as_slice()).ok().map(i32::from_be_bytes)).collect()).unwrap_or_default()
}

fn texts(a: Option<&Attr>) -> Vec<String> {
    a.map(|a| a.text()).unwrap_or_default()
}

impl Status {
    /// Read from a Get-Printer-Attributes answer. A value missing or of an odd size is left out.
    pub fn from(m: &Message) -> Status {
        let first = |n: &str| texts(m.attr(n)).into_iter().next().map(|s| clean(&s, 120)).unwrap_or_default();
        let state = match ints(m.attr("printer-state")).first() {
            Some(3) => State::Idle,
            Some(4) => State::Busy,
            Some(5) => State::Stopped,
            _ => State::Unknown,
        };
        let reasons = texts(m.attr("printer-state-reasons")).into_iter().filter(|r| r != "none" && !r.is_empty()).take(16).collect();
        let names = texts(m.attr("marker-names"));
        let colors = texts(m.attr("marker-colors"));
        let levels = ints(m.attr("marker-levels"));
        let lows = ints(m.attr("marker-low-levels"));
        let markers = names
            .iter()
            .enumerate()
            .take(12)
            .map(|(i, n)| Marker {
                name: clean(n, 60),
                // "#RRGGBB": only its hex digits, at most six (a printer's odd bytes never cut a character)
                color: colors.get(i).and_then(|c| c.split('#').nth(1)).map(|x| x.chars().take_while(|h| h.is_ascii_hexdigit()).take(6).collect::<String>()).filter(|x| !x.is_empty()).map(|x| format!("#{x}")).unwrap_or_default(),
                level: levels.get(i).copied().unwrap_or(-2).clamp(-3, 100),
                low: lows.get(i).copied().unwrap_or(15).clamp(0, 100),
            })
            .collect();
        let mut media: Vec<String> = texts(m.attr("media-supported")).into_iter().filter(|s| s.len() < 64 && !s.is_empty()).collect();
        // each paper once, in the printer's order (a repeat anywhere, not only side by side)
        let mut seen = std::collections::HashSet::new();
        media.retain(|x| seen.insert(x.clone()));
        media.truncate(40);
        let color_modes = texts(m.attr("print-color-mode-supported"));
        let color = color_modes.iter().any(|c| c == "color" || c == "auto") && !color_modes.is_empty() || m.attr("color-supported").and_then(|a| a.values.first()).is_some_and(|(_, v)| v.first() == Some(&1));
        let mut sides: Vec<Sides> = texts(m.attr("sides-supported")).iter().filter_map(|s| Sides::from_keyword(s)).collect();
        if sides.is_empty() {
            sides.push(Sides::One);
        }
        let mut qualities: Vec<Quality> = ints(m.attr("print-quality-supported")).into_iter().filter_map(Quality::from_value).collect();
        if qualities.is_empty() {
            qualities.push(Quality::Normal);
        }
        let resolutions = m
            .attr("pwg-raster-document-resolution-supported")
            .map(|a| a.values.iter().filter(|(t, v)| *t == ipp::RESOLUTION && v.len() == 9).map(|(_, v)| u32::from_be_bytes(v[..4].try_into().unwrap())).filter(|d| (72..=2400).contains(d)).collect())
            .unwrap_or_default();
        Status {
            model: first("printer-make-and-model"),
            location: first("printer-location"),
            state,
            reasons,
            markers,
            media,
            media_default: first("media-default"),
            color,
            sides,
            qualities,
            raster: texts(m.attr("document-format-supported")).iter().any(|f| f == "image/pwg-raster"),
            resolutions,
        }
    }

    /// The resolution to print at: 300 when it takes it, else the nearest it takes.
    pub fn dpi(&self) -> u32 {
        self.resolutions.iter().copied().min_by_key(|d| d.abs_diff(300)).unwrap_or(300)
    }

    /// The line under a printer's name: its state, and what needs a person, most pressing first.
    pub fn summary(&self, en: bool) -> String {
        let mut words = vec![self.state.words(en).to_string()];
        let mut rs: Vec<&String> = self.reasons.iter().collect();
        rs.sort_by_key(|r| if r.ends_with("-error") { 0 } else if r.ends_with("-warning") { 1 } else { 2 });
        for r in rs.into_iter().take(2) {
            words.push(reason_words(r, en));
        }
        words.join(" · ")
    }
}

/// A state reason in words (RFC 8011 5.4.12, PWG 5100.9): what a person does about it.
pub fn reason_words(reason: &str, en: bool) -> String {
    let r = reason.trim_end_matches("-report").trim_end_matches("-warning").trim_end_matches("-error");
    let (th, e) = match r {
        "media-empty" | "media-needed" => ("กระดาษหมด ใส่กระดาษ", "Out of paper"),
        "media-low" => ("กระดาษใกล้หมด", "Paper low"),
        "media-jam" => ("กระดาษติด", "Paper jam"),
        "toner-low" | "marker-supply-low" => ("หมึกใกล้หมด", "Ink or toner low"),
        "toner-empty" | "marker-supply-empty" => ("หมึกหมด", "Out of ink or toner"),
        "marker-waste-almost-full" => ("ที่เก็บหมึกเสียใกล้เต็ม", "Waste ink almost full"),
        "marker-waste-full" => ("ที่เก็บหมึกเสียเต็ม", "Waste ink full"),
        "door-open" | "cover-open" | "interlock-open" => ("ฝาเครื่องเปิดอยู่", "A door is open"),
        "input-tray-missing" => ("ไม่มีถาดกระดาษ", "Paper tray missing"),
        "output-tray-missing" => ("ไม่มีถาดรับกระดาษ", "Output tray missing"),
        "output-area-almost-full" => ("ถาดรับกระดาษใกล้เต็ม", "Output tray almost full"),
        "output-area-full" => ("ถาดรับกระดาษเต็ม", "Output tray full"),
        "offline" => ("ออฟไลน์", "Offline"),
        "paused" => ("หยุดพักไว้", "Paused"),
        "shutdown" => ("ปิดเครื่องอยู่", "Shut down"),
        "connecting-to-device" => ("กำลังเชื่อมต่อ", "Connecting"),
        "spool-area-full" => ("คิวงานเต็ม", "Job queue full"),
        "moving-to-paused" => ("กำลังหยุดพัก", "Pausing"),
        "timed-out" => ("ไม่ตอบ", "Not answering"),
        "stopped-partly" => ("ทำงานได้ไม่ครบ", "Partly stopped"),
        "other" => ("มีบางอย่างผิดปกติ", "Something is wrong"),
        _ => return if en { r.replace('-', " ") } else { format!("เครื่องแจ้งว่า {r}") },
    };
    if en { e } else { th }.to_string()
}

/// A PWG self-describing media name in words: "iso_a4_210x297mm" → "A4 (210 × 297 มม.)",
/// "na_letter_8.5x11in" → "Letter (8.5 × 11 นิ้ว)". A name of another shape is shown as it is.
pub fn paper_words(name: &str, en: bool) -> String {
    let parts: Vec<&str> = name.split('_').collect();
    if parts.len() < 3 {
        return name.to_string();
    }
    let size = parts[parts.len() - 1];
    let label = parts[1..parts.len() - 1].join(" ");
    let (dims, unit) = if let Some(d) = size.strip_suffix("mm") {
        (d, if en { "mm" } else { "มม." })
    } else if let Some(d) = size.strip_suffix("in") {
        (d, if en { "in" } else { "นิ้ว" })
    } else {
        return name.to_string();
    };
    let Some((w, h)) = dims.split_once('x') else { return name.to_string() };
    let label = match label.as_str() {
        l if l.len() <= 3 && l.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && l.chars().skip(1).all(|c| c.is_ascii_digit()) => l.to_ascii_uppercase(),
        l => {
            let mut c = l.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        }
    };
    format!("{label} ({w} × {h} {unit})")
}

/// A paper's size in tenths of a millimetre, from its self-describing name.
pub fn paper_size(name: &str) -> Option<(u32, u32)> {
    let size = name.rsplit('_').next()?;
    let (dims, per_unit) = if let Some(d) = size.strip_suffix("mm") { (d, 10.0) } else { (size.strip_suffix("in")?, 254.0) };
    let (w, h) = dims.split_once('x')?;
    let (w, h): (f32, f32) = (w.parse().ok()?, h.parse().ok()?);
    let ok = |v: f32| (10.0..=2000.0).contains(&(v * per_unit / 10.0));
    (ok(w) && ok(h)).then(|| ((w * per_unit).round() as u32, (h * per_unit).round() as u32))
}

/// A job in a printer's queue (RFC 8011 5.3.7 `job-state`).
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: i32,
    pub name: String,
    pub user: String,
    pub state: i32,
    pub pages: Option<i32>,
}

impl Job {
    pub fn state_words(&self, en: bool) -> &'static str {
        match (self.state, en) {
            (3, false) => "รอพิมพ์",
            (4, false) => "พักไว้",
            (5, false) => "กำลังพิมพ์",
            (6, false) => "หยุดอยู่",
            (7, false) => "ยกเลิกแล้ว",
            (8, false) => "พิมพ์ไม่สำเร็จ",
            (9, false) => "พิมพ์เสร็จ",
            (3, true) => "Waiting",
            (4, true) => "Held",
            (5, true) => "Printing",
            (6, true) => "Stopped",
            (7, true) => "Canceled",
            (8, true) => "Failed",
            (9, true) => "Done",
            (_, false) => "ไม่ทราบ",
            (_, true) => "Unknown",
        }
    }

    /// A job still to be printed, which can be cancelled.
    pub fn open(&self) -> bool {
        (3..=6).contains(&self.state)
    }
}

/// Get-Printer-Attributes asking for what the page shows.
pub fn status_request(uri: &str, id: u32) -> Message {
    let mut m = Message::request(ipp::GET_PRINTER_ATTRIBUTES, id, uri);
    m.op(Attr::new(ipp::NAME, "requesting-user-name", b"phai"));
    let want = [
        "printer-make-and-model",
        "printer-location",
        "printer-state",
        "printer-state-reasons",
        "marker-names",
        "marker-colors",
        "marker-levels",
        "marker-low-levels",
        "media-supported",
        "media-default",
        "print-color-mode-supported",
        "color-supported",
        "sides-supported",
        "print-quality-supported",
        "document-format-supported",
        "pwg-raster-document-resolution-supported",
    ];
    let mut a = Attr::new(ipp::KEYWORD, "requested-attributes", want[0].as_bytes());
    a.values.extend(want[1..].iter().map(|w| (ipp::KEYWORD, w.as_bytes().to_vec())));
    m.op(a);
    m
}

/// Get-Jobs: the jobs not yet done (RFC 8011 4.2.6.1 `which-jobs`), at most 50.
pub fn jobs_request(uri: &str, id: u32) -> Message {
    let mut m = Message::request(GET_JOBS, id, uri);
    m.op(Attr::new(ipp::NAME, "requesting-user-name", b"phai")).op(Attr::new(ipp::INTEGER, "limit", &50i32.to_be_bytes())).op(Attr::new(ipp::KEYWORD, "which-jobs", b"not-completed"));
    let want = ["job-id", "job-name", "job-originating-user-name", "job-state", "job-media-sheets-completed"];
    let mut a = Attr::new(ipp::KEYWORD, "requested-attributes", want[0].as_bytes());
    a.values.extend(want[1..].iter().map(|w| (ipp::KEYWORD, w.as_bytes().to_vec())));
    m.op(a);
    m
}

/// The jobs of a Get-Jobs answer: one job group each (RFC 8011 4.2.6.2).
pub fn jobs_from(m: &Message) -> Vec<Job> {
    m.groups
        .iter()
        .filter(|(t, _)| *t == ipp::JOB)
        .filter_map(|(_, attrs)| {
            let get = |n: &str| attrs.iter().find(|a| a.name == n);
            Some(Job {
                id: get("job-id")?.int()?,
                name: get("job-name").and_then(|a| a.text().into_iter().next()).map(|s| clean(&s, 120)).unwrap_or_default(),
                user: get("job-originating-user-name").and_then(|a| a.text().into_iter().next()).map(|s| clean(&s, 60)).unwrap_or_default(),
                state: get("job-state").and_then(|a| a.int()).unwrap_or(0),
                pages: get("job-media-sheets-completed").and_then(|a| a.int()),
            })
        })
        .take(200)
        .collect()
}

/// Cancel-Job (RFC 8011 4.3.3).
pub fn cancel_request(uri: &str, id: u32, job: i32) -> Message {
    let mut m = Message::request(CANCEL_JOB, id, uri);
    m.op(Attr::new(ipp::INTEGER, "job-id", &job.to_be_bytes())).op(Attr::new(ipp::NAME, "requesting-user-name", b"phai"));
    m
}

/// Print-Job with the printer's choices as Job Template attributes (RFC 8011 5.2), each sent
/// only when the printer said it takes it (a value it does not take could refuse the whole job).
pub fn print_request(uri: &str, id: u32, job_name: &str, p: &Printer, s: &Status, document: Vec<u8>) -> Message {
    let mut m = Message::request(ipp::PRINT_JOB, id, uri);
    m.op(Attr::new(ipp::NAME, "requesting-user-name", b"phai")).op(Attr::new(ipp::NAME, "job-name", clean(job_name, 120).as_bytes())).op(Attr::new(ipp::MIME, "document-format", b"image/pwg-raster"));
    let mut job = vec![];
    if s.media.iter().any(|x| x == &p.paper) {
        job.push(Attr::new(ipp::KEYWORD, "media", p.paper.as_bytes()));
    }
    if s.sides.len() > 1 && s.sides.contains(&p.sides) {
        job.push(Attr::new(ipp::KEYWORD, "sides", p.sides.keyword().as_bytes()));
    }
    if s.color {
        job.push(Attr::new(ipp::KEYWORD, "print-color-mode", if p.color { b"color".as_slice() } else { b"monochrome".as_slice() }));
    }
    if s.qualities.contains(&p.quality) {
        job.push(Attr::new(ipp::ENUM, "print-quality", &p.quality.value().to_be_bytes()));
    }
    if !job.is_empty() {
        m.groups.push((ipp::JOB, job));
    }
    m.data = document;
    m
}
