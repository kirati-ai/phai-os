//! เกี่ยวกับเครื่องนี้ (About This Computer; the owner, 2026-12-22: "ของเรามี summary แบบนี้ไหมฮึ ทั้ง desktop และ
//! server", the draft accepted: "ทำตามร่างเลย"): Phai's logo, the edition and its version, and what the machine
//! has, the same window on both editions. Its inside is the form about.phf (Phai Studio); this file reads the
//! machine, gives the form its words and says which button was pressed. main.rs opens it from ไผ่'s menu and
//! from the settings, saves the window as a picture and puts its words on the clipboard.

use crate::about_ui::{AboutEvents, FORM};
use crate::canvas::Rect;
use crate::shell;
use phai_surface::{Live, Painter, Springs};
use std::path::Path;

/// The window's inside.
pub const W: i32 = 760;
pub const H: i32 = 589;
const LOGO: i32 = 88;

/// The form's events (none: main.rs handles a press by [`button_at`]).
#[derive(Default)]
pub struct About {}

impl AboutEvents for About {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Picture,
    Copy,
}

/// What the machine is, as the window says it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Machine {
    pub en: bool,
    pub server: bool,
    /// "1.0.0 รุ่นทดลอง · Preview".
    pub version: String,
    /// The form's ten rows in its order; an empty one is not known and not shown.
    pub rows: [String; 10],
}

impl Machine {
    /// Read from the machine's own files. `live`: running from the CD, whose disk is not the machine's.
    pub fn read(server: bool, live: bool, screen: (usize, usize, u32), en: bool) -> Machine {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
        let memory = phai_sys::parse_meminfo(&read("/proc/meminfo")).map(|m| memory_words(m.total_kib)).unwrap_or_default();
        let up = phai_sys::parse_uptime(&read("/proc/uptime")).map(if en { phai_sys::duration_en } else { phai_sys::duration_th }).unwrap_or_default();
        let disk = if live { None } else { phai_sys::space(Path::new("/")) };
        let model = [read("/sys/class/dmi/id/sys_vendor"), read("/sys/class/dmi/id/product_name")].join(" ");
        // a small ARM board has no DMI: its device tree names it
        let model = if model.trim().is_empty() { read("/proc/device-tree/model").trim_end_matches('\0').to_string() } else { model };
        let os = if en { format!("Phai OS {}", shell::version()) } else { format!("ระบบปฏิบัติการไผ่ · Phai OS {}", shell::version()) };
        let kernel = kernel_words(&read("/proc/sys/kernel/ostype"), &read("/proc/sys/kernel/osrelease"), &read("/proc/version"), en);
        Machine {
            en,
            server,
            version: shell::version_shown(),
            rows: [os, kernel, read("/etc/hostname"), one_line(&model), cpu_words(&read("/proc/cpuinfo"), en), memory, cards(Path::new("/sys/class/drm"), en), screen_words(screen), disk.map(|d| disk_words(d, en)).unwrap_or_default(), up],
        }
    }
}

/// Spaces and line ends in a row made one space each, nothing a screen cannot show, no longer than a row holds.
fn one_line(s: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

/// The processor from /proc/cpuinfo: its name (x86's `model name`, else ARM's `Model` or `Hardware`) without
/// its trade marks, and how many threads run at once: "Intel Core i3-4130 3.40 GHz · 4 เธรด".
pub fn cpu_words(cpuinfo: &str, en: bool) -> String {
    let field = |k: &str| cpuinfo.lines().find_map(|l| l.split_once(':').filter(|(a, _)| a.trim() == k).map(|(_, b)| b.trim().to_string())).filter(|v| !v.is_empty());
    let n = cpuinfo.lines().filter(|l| l.split_once(':').is_some_and(|(a, _)| a.trim() == "processor")).count();
    let name = field("model name").or_else(|| field("Model")).or_else(|| field("Hardware")).unwrap_or_default();
    let name = one_line(&name.replace("(R)", " ").replace("(TM)", " ").replace("(tm)", " ").replace(" CPU", " ").replace('@', " ").replace("GHz", " GHz"));
    let threads = match (n, en) {
        (0, _) => String::new(),
        (n, false) => format!("{n} เธรด"),
        (1, true) => "1 thread".into(),
        (n, true) => format!("{n} threads"),
    };
    [name, threads].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The memory, from KiB: "7.7 GB" (GiB, as people read it), under one GB in MB.
pub fn memory_words(kib: u64) -> String {
    let gib = kib as f64 / (1024.0 * 1024.0);
    if gib >= 1.0 { format!("{gib:.1} GB") } else { format!("{} MB", kib / 1024) }
}

/// The disk the system is on, in the GB disks are sold by: "120 GB · ว่าง 105 GB".
fn disk_words((all, free): (u64, u64), en: bool) -> String {
    let gb = |b: u64| match b as f64 / 1e9 {
        g if g >= 1000.0 => format!("{:.1} TB", g / 1000.0),
        g if g >= 10.0 => format!("{g:.0} GB"),
        g => format!("{g:.1} GB"),
    };
    if all == 0 { String::new() } else { format!("{} · {} {}", gb(all), if en { "free" } else { "ว่าง" }, gb(free)) }
}

fn screen_words((w, h, hz): (usize, usize, u32)) -> String {
    match (w * h, hz) {
        (0, _) => String::new(),
        (_, 0) => format!("{w} × {h}"),
        _ => format!("{w} × {h} · {hz} Hz"),
    }
}

/// The kernel: Phai's own by its name and number (`/proc/version` tells it: "... #1 Phai Kernel 0.1.0"; its release is the
/// ABI's, for programs), another's by what it says it is, without the build's own tail.
fn kernel_words(kind: &str, release: &str, version: &str, en: bool) -> String {
    if let Some((_, own)) = version.split_once("Phai Kernel ") {
        let number = own.split_whitespace().next().unwrap_or("");
        return one_line(&if en { format!("Phai Kernel {number}") } else { format!("เคอร์เนลไผ่ · Phai Kernel {number}") });
    }
    let number = one_line(release.split('-').next().unwrap_or(""));
    if number.is_empty() {
        return String::new();
    }
    format!("{} {number}", one_line(if kind.is_empty() { "Linux" } else { kind }))
}

/// The machine's graphics cards (each `cardN` under `drm`), by the names of the PCI list the system carries.
fn cards(drm: &Path, en: bool) -> String {
    let mut dirs: Vec<_> = std::fs::read_dir(drm).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("card")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))).collect();
    dirs.sort();
    let hex = |p: std::path::PathBuf| u16::from_str_radix(std::fs::read_to_string(p).ok()?.trim().trim_start_matches("0x"), 16).ok();
    let mut found: Vec<(u16, u16)> = dirs.iter().take(8).filter_map(|d| Some((hex(d.join("device/vendor"))?, hex(d.join("device/device"))?))).collect();
    found.dedup();
    if found.is_empty() {
        return String::new();
    }
    let list = std::fs::read("/usr/share/hwdata/pci.ids").unwrap_or_default();
    let list = String::from_utf8_lossy(&list);
    found.iter().map(|&(v, d)| card_words(&list, v, d, en)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" + ")
}

/// A card's name by its PCI numbers: the maker people know and the name it is sold by, which the list
/// (pci.ids: a maker's line, under it a tab and each device's) keeps in brackets when it has one.
fn card_words(list: &str, vendor: u16, device: u16, en: bool) -> String {
    let maker = match vendor {
        0x8086 => "Intel",
        0x1002 => "AMD",
        0x10de => "NVIDIA",
        0x15ad => "VMware",
        0x1af4 | 0x1b36 | 0x1234 => return if en { "Virtual (QEMU)".into() } else { "การ์ดจอเสมือน (QEMU)".into() },
        _ => "",
    };
    let (v, d) = (format!("{vendor:04x}  "), format!("\t{device:04x}  "));
    let mut lines = list.lines().skip_while(|l| !l.starts_with(&v));
    let own = lines.next().map(|l| l[v.len()..].trim().to_string()).unwrap_or_default();
    let name = lines.take_while(|l| l.starts_with('\t') || l.starts_with('#')).find_map(|l| l.strip_prefix(d.as_str())).unwrap_or("").trim();
    let sold = name.rsplit_once('[').and_then(|(_, b)| b.strip_suffix(']')).unwrap_or(name);
    let maker = if maker.is_empty() { own.as_str() } else { maker };
    if sold.starts_with(maker) { one_line(sold) } else { one_line(&format!("{maker} {sold}")) }
}

/// The form's state: the rows known, from the top with no gap; the rest hidden.
pub fn live(m: &Machine) -> Live {
    let mut l = Live { css: crate::about_ui::sheet(), ..Live::default() };
    crate::about_ui::set_language(&mut l, if m.en { "en" } else { "th" });
    let edition = match (m.server, m.en) {
        (true, false) => "เซิร์ฟเวอร์",
        (false, false) => "เดสก์ท็อป",
        (true, true) => "Server",
        (false, true) => "Desktop",
    };
    let name = if m.en { format!("Phai OS · {edition}") } else { format!("ระบบปฏิบัติการไผ่ · {edition}") };
    l.set_text("name", name);
    // the stage in English alone: "1.0.0 Preview"
    let version = match m.version.split_once(" · ") {
        Some((v, stage)) if m.en => format!("{} {stage}", v.split(' ').next().unwrap_or("")),
        _ => m.version.clone(),
    };
    l.set_text("version", format!("{} {version}", if m.server { "Phai Server" } else { "Phai Desktop" }));
    for (i, (k, v)) in known(m).into_iter().enumerate() {
        l.set_text(&format!("k{i}"), k);
        l.set_text(&format!("v{i}"), v);
    }
    for i in known(m).len()..10 {
        l.hidden.extend([format!("k{i}"), format!("v{i}"), format!("l{i}")]);
    }
    l
}

/// The rows that are known: each one's name in the language shown, and what it says.
fn known(m: &Machine) -> Vec<(String, String)> {
    let mut l = Live::default();
    crate::about_ui::set_language(&mut l, if m.en { "en" } else { "th" });
    m.rows.iter().enumerate().filter(|(_, v)| !v.is_empty()).filter_map(|(i, v)| Some((l.designed(FORM.get(&format!("k{i}"))?).to_string(), v.clone()))).collect()
}

/// คัดลอกข้อมูล's words: a line for each thing, as the window shows it.
pub fn words(m: &Machine) -> String {
    let l = live(m);
    let mut out = format!("{}\n{}\n", l.text["name"], l.text["version"]);
    for (k, v) in known(m) {
        out += &format!("{k}: {v}\n");
    }
    out
}

/// The window's title.
pub fn title() -> &'static str {
    let mut l = Live::default();
    crate::about_ui::set_language(&mut l, &phai_surface::words::language());
    crate::about_ui::title_in(l.words)
}

/// The window's inside `r`, its button under the pointer lit by `springs`.
pub fn draw(p: &mut dyn Painter, r: Rect, m: &Machine, springs: Option<&Springs>) {
    let mut l = live(m);
    let px = (LOGO as f32 * p.scale()).round().max(1.0) as usize;
    if let Some(rgba) = logo(px) {
        l.set_image("logo", px, px, rgba);
    }
    phai_surface::draw(p, &FORM, shell::to_surface(r), &l, springs);
}

/// Phai's logo at the screen's own pixels, the last size kept.
fn logo(px: usize) -> Option<std::sync::Arc<[u8]>> {
    static KEPT: std::sync::Mutex<Option<(usize, std::sync::Arc<[u8]>)>> = std::sync::Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if kept.as_ref().is_none_or(|k| k.0 != px) {
        *kept = Some((px, crate::logo_rgba(px)?.into()));
    }
    kept.as_ref().map(|k| k.1.clone())
}

/// The button at (x, y) in the window's inside `r`.
pub fn button_at(r: Rect, x: i32, y: i32) -> Option<Button> {
    let r = shell::to_surface(r);
    [("picture", Button::Picture), ("copy", Button::Copy)].into_iter().find(|(id, _)| FORM.rect(r, id).is_some_and(|b| x >= b.x && x < b.right() && y >= b.y && y < b.bottom())).map(|(_, k)| k)
}

/// The springs to light for the pointer at (x, y).
pub fn hover_keys(r: Rect, m: &Machine, x: i32, y: i32) -> Vec<String> {
    FORM.hover_keys(shell::to_surface(r), &live(m), x, y)
}

/// The part `r` (in the desktop's units, `scale` pixels each) of a picture `w` x `h`, as RGBA with its size;
/// what is past the picture's edges is left out.
pub fn cut(px: &[u32], w: usize, h: usize, r: Rect, scale: f32) -> (Vec<u8>, usize, usize) {
    let at = |v: i32, most: usize| ((v as f32 * scale).round().max(0.0) as usize).min(most);
    let (x0, x1, y0, y1) = (at(r.x, w), at(r.right(), w), at(r.y, h), at(r.bottom(), h));
    let rgba = (y0..y1).flat_map(|y| &px[y * w + x0..y * w + x1]).flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
    (rgba, x1.saturating_sub(x0), y1.saturating_sub(y0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> Machine {
        let rows = ["ระบบปฏิบัติการไผ่ · Phai OS 1.0.0", "Linux 6.18.70", "phai-server", "", "Intel Core i3-4130 3.40 GHz · 4 เธรด", "3.8 GB", "Intel HD Graphics 4400", "1920 × 1080 · 60 Hz", "120 GB · ว่าง 105 GB", "3 วัน"];
        Machine { en: false, server: true, version: "1.0.0".into(), rows: rows.map(String::from) }
    }

    #[test]
    fn what_it_says_of_the_machine() {
        let x86 = "processor\t: 0\nmodel name\t: Intel(R) Core(TM) i3-4130 CPU @ 3.40GHz\nprocessor\t: 1\nmodel name\t: Intel(R) Core(TM) i3-4130 CPU @ 3.40GHz\n";
        assert_eq!(cpu_words(x86, false), "Intel Core i3-4130 3.40 GHz · 2 เธรด");
        assert_eq!(cpu_words("processor : 0\nHardware : BCM2835\n", true), "BCM2835 · 1 thread");
        assert_eq!((cpu_words("processor : 0\n", false), cpu_words("", false)), ("1 เธรด".to_string(), String::new()));
        assert_eq!((memory_words(8_000_000), memory_words(512 * 1024)), ("7.6 GB".to_string(), "512 MB".to_string()));
        assert_eq!((disk_words((120_000_000_000, 105_000_000_000), false), disk_words((0, 0), false)), ("120 GB · ว่าง 105 GB".to_string(), String::new()));
        assert_eq!((screen_words((1920, 1080, 60)), screen_words((800, 600, 0)), screen_words((0, 0, 0))), ("1920 × 1080 · 60 Hz".to_string(), "800 × 600".to_string(), String::new()));
        assert_eq!((kernel_words("Linux", "6.18.70-0-lts", "Linux version 6.18.70-0-lts (x@y) #1-Alpine SMP", false), kernel_words("", "", "", false)), ("Linux 6.18.70".to_string(), String::new()));
        let own = "Linux version 6.18.0-phai #1 Phai Kernel 0.1.0";
        assert_eq!((kernel_words("", "", own, false), kernel_words("Linux", "6.18.0-phai", own, true)), ("เคอร์เนลไผ่ · Phai Kernel 0.1.0".to_string(), "Phai Kernel 0.1.0".to_string()));
    }

    #[test]
    fn a_card_is_named_as_it_is_sold() {
        let list = "# the list\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t041e  Not this one\n8086  Intel Corporation\n\t0412  Xeon Integrated [HD Graphics 4600]\n\t\t1028 05a4  A board's own\n\t041e  4th Gen Core Processor Integrated Graphics Controller\n10de  NVIDIA Corporation\n\t1c82  GP107 [GeForce GTX 1050 Ti]\nabcd  Some Maker\n";
        assert_eq!(card_words(list, 0x8086, 0x0412, false), "Intel HD Graphics 4600");
        assert_eq!(card_words(list, 0x8086, 0x041e, false), "Intel 4th Gen Core Processor Integrated Graphics Controller");
        assert_eq!(card_words(list, 0x10de, 0x1c82, false), "NVIDIA GeForce GTX 1050 Ti");
        // a device or a maker the list lacks, a list that is not there
        assert_eq!((card_words(list, 0x8086, 0x1c82, false), card_words(list, 0xabcd, 1, false), card_words("", 0x9999, 1, false)), ("Intel".into(), "Some Maker".into(), String::new()));
        assert_eq!(card_words(list, 0x1af4, 0x10, false), "การ์ดจอเสมือน (QEMU)");
    }

    /// The rows close up over one that is not known; the words copied are the window's.
    #[test]
    fn the_window_says_what_is_known() {
        let m = machine();
        let l = live(&m);
        assert_eq!((l.text["name"].as_str(), l.text["version"].as_str()), ("ระบบปฏิบัติการไผ่ · เซิร์ฟเวอร์", "Phai Server 1.0.0"));
        assert_eq!((l.text["k3"].as_str(), l.text["v3"].as_str()), ("หน่วยประมวลผล", "Intel Core i3-4130 3.40 GHz · 4 เธรด"));
        assert!(l.hidden.contains("k9") && l.hidden.contains("l9") && !l.hidden.contains("k8"));
        let w = words(&m);
        assert!(w.contains("ดิสก์: 120 GB · ว่าง 105 GB\n") && w.contains("เคอร์เนล: Linux 6.18.70\n") && !w.contains("รุ่นเครื่อง"), "{w}");
        // English: nothing of the form's left in Thai
        let e = live(&Machine { en: true, rows: Default::default(), ..m });
        assert_eq!(live(&Machine { en: true, version: "1.0.0 รุ่นทดลอง · Preview".into(), ..machine() }).text["version"], "Phai Server 1.0.0 Preview");
        for c in FORM.controls.iter().filter(|c| !c.text.is_empty()) {
            let said = e.text.get(c.id).map(String::as_str).unwrap_or(e.designed(c));
            assert!(!said.chars().any(|ch| ('\u{0E01}'..='\u{0E5B}').contains(&ch)), "{}: {said}", c.id);
        }
    }

    #[test]
    fn its_form_is_the_window_and_its_buttons_answer() {
        let r = Rect::new(100, 80, W, H);
        assert_eq!(FORM.size, [W, H]);
        for c in FORM.controls.iter() {
            let b = FORM.rect(shell::to_surface(r), c.id).unwrap();
            assert!(b.x >= r.x && b.right() <= r.right() && b.y >= r.y && b.bottom() <= r.bottom(), "{}", c.id);
        }
        let at = |id: &str| FORM.rect(shell::to_surface(r), id).unwrap();
        assert_eq!((at("logo").w, at("logo").h), (LOGO, LOGO));
        for (id, k) in [("picture", Button::Picture), ("copy", Button::Copy)] {
            assert_eq!(button_at(r, at(id).x + 4, at(id).y + 4), Some(k));
            assert!(!hover_keys(r, &machine(), at(id).x + 4, at(id).y + 4).is_empty(), "{id} lights");
        }
        assert_eq!(button_at(r, at("v3").x, at("v3").y), None);
    }

    /// A window's picture: its own part at the screen's pixels, also when it hangs over an edge.
    #[test]
    fn a_part_of_the_screen_is_cut() {
        let px: Vec<u32> = (0..12).collect(); // 4 x 3
        assert_eq!(cut(&px, 4, 3, Rect::new(1, 1, 2, 1), 1.0), (vec![0, 0, 5, 255, 0, 0, 6, 255], 2, 1));
        assert_eq!((cut(&px, 4, 3, Rect::new(1, 0, 1, 1), 2.0).1, cut(&px, 4, 3, Rect::new(1, 0, 1, 1), 2.0).2), (2, 2));
        let (rgba, w, h) = cut(&px, 4, 3, Rect::new(-3, 2, 5, 9), 1.0);
        assert_eq!((rgba.len(), w, h), (8, 2, 1));
        assert_eq!(cut(&px, 4, 3, Rect::new(9, 9, 5, 5), 1.0), (vec![], 0, 0));
    }
}
