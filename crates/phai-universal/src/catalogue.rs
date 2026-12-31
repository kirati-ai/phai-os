//! A family's programs as a person looks for them: Debian's own list of them (DEP-11, AppStream's words in YAML), read line by line for the few things shown.
//! The words come from many hands: they are shown as text, cut to a length, and never obeyed.

use std::io::BufRead;

/// A program on offer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub package: String,
    pub name: String,
    /// In Thai, where its makers have it.
    pub thai: String,
    pub about: String,
    pub about_thai: String,
    pub more: String,
    pub licence: String,
    pub kinds: Vec<String>,
    /// Its picture's file among the family's icons.
    pub icon: String,
}

/// The most programs kept, and the longest of its words.
const MOST: usize = 20_000;
const LINE: u64 = 1 << 16;
const WORDS: usize = 200;
const MORE: usize = 1500;

/// What a person looks for, by the kind it is given in the list (AppStream's, freedesktop.org's menu categories), as the window shows them.
pub const KINDS: [(&str, &[&str]); 8] = [
    ("สำนักงาน", &["Office"]),
    ("รูปภาพ", &["Graphics", "Photography"]),
    ("เสียงและวิดีโอ", &["AudioVideo", "Audio", "Video"]),
    ("อินเทอร์เน็ต", &["Network"]),
    ("การเรียนรู้", &["Education", "Science"]),
    ("เขียนโปรแกรม", &["Development"]),
    ("เกม", &["Game"]),
    ("เครื่องมือ", &["Utility", "System", "Settings"]),
];

/// What the programs people mean most are for, in our own Thai, where the family's list has none.
const OURS: [(&str, &str); 39] = [
    ("gimp", "แต่งรูปถ่ายและภาพกราฟิก"),
    ("krita", "วาดภาพและระบายสีด้วยเมาส์หรือปากกา"),
    ("inkscape", "วาดภาพลายเส้นที่ขยายได้ไม่แตก"),
    ("mypaint", "วาดรูปบนผืนผ้าใบไม่จำกัดขนาด"),
    ("gwenview", "ดูรูปและจัดรูปในโฟลเดอร์"),
    ("eog", "ดูรูปทีละภาพ"),
    ("galculator", "เครื่องคิดเลขธรรมดาและวิทยาศาสตร์"),
    ("gnome-calculator", "เครื่องคิดเลข แปลงหน่วยและสกุลเงิน"),
    ("vlc", "เล่นหนังและเพลงได้แทบทุกแบบ"),
    ("mpv", "เล่นหนัง เบาและเรียบง่าย"),
    ("kdenlive", "ตัดต่อวิดีโอหลายแทร็ก"),
    ("shotcut", "ตัดต่อวิดีโอ ใช้ง่าย"),
    ("audacious", "ฟังเพลงจากโฟลเดอร์และเพลย์ลิสต์"),
    ("rhythmbox", "ฟังเพลงและจัดคลังเพลง"),
    ("audacity", "อัดเสียงและตัดต่อเสียง"),
    ("libreoffice-writer", "พิมพ์เอกสาร เปิดไฟล์ Word ได้"),
    ("abiword", "พิมพ์เอกสาร ขนาดเล็ก"),
    ("libreoffice-calc", "ตารางคำนวณ เปิดไฟล์ Excel ได้"),
    ("gnumeric", "ตารางคำนวณ ขนาดเล็ก"),
    ("libreoffice-impress", "งานนำเสนอ เปิดไฟล์ PowerPoint ได้"),
    ("evince", "อ่านเอกสาร PDF"),
    ("okular", "อ่าน PDF และหนังสือ จดบนหน้าได้"),
    ("firefox-esr", "ท่องเว็บ รุ่นที่ดูแลนาน"),
    ("thunderbird", "อ่านและส่งอีเมล มีปฏิทิน"),
    ("mousepad", "จดและแก้ข้อความ"),
    ("gnome-mines", "เกมหาระเบิด"),
    ("aisleriot", "ไพ่โซลิแทร์หลายแบบ"),
    ("gnome-chess", "หมากรุกสากล เล่นกับเครื่องได้"),
    ("marble", "ลูกโลกและแผนที่"),
    ("stellarium", "ดูดาวบนท้องฟ้าจำลอง"),
    ("geany", "เขียนโค้ด ขนาดเล็ก"),
    ("kate", "เขียนโค้ดและแก้ข้อความหลายไฟล์"),
    ("blender", "ปั้นโมเดลและทำภาพเคลื่อนไหวสามมิติ"),
    ("gnucash", "บัญชีรายรับรายจ่าย"),
    ("file-roller", "เปิดและสร้างไฟล์บีบอัด"),
    ("engrampa", "เปิดและสร้างไฟล์บีบอัด"),
    ("goldendict-webengine", "เปิดพจนานุกรมหลายเล่มพร้อมกัน"),
    ("transmission-gtk", "ดาวน์โหลดทอร์เรนต์ ใช้ง่าย"),
    ("qbittorrent", "ดาวน์โหลดทอร์เรนต์ ปรับได้ละเอียด"),
];

/// What people call what they want, in Thai, and the words its makers use of it, and the packages most people mean by it.
const WANTED: [(&str, &str, &str); 27] = [
    ("ระเบิด", "minesweeper mines", "gnome-mines"),
    ("แต่งรูป", "image editor", "gimp krita"),
    ("วาดรูป", "paint draw", "krita inkscape mypaint"),
    ("ดูรูป", "image viewer photo", "gwenview eog"),
    ("เครื่องคิดเลข", "calculator", "galculator gnome-calculator"),
    ("ดูหนัง", "video player movie", "vlc mpv"),
    ("ตัดต่อ", "video editor", "kdenlive shotcut"),
    ("ฟังเพลง", "music player audio", "audacious rhythmbox"),
    ("อัดเสียง", "record audio", "audacity"),
    ("พิมพ์เอกสาร", "word processor text", "libreoffice-writer abiword"),
    ("ตาราง", "spreadsheet", "libreoffice-calc gnumeric"),
    ("นำเสนอ", "presentation", "libreoffice-impress"),
    ("อ่าน pdf", "pdf document viewer", "evince okular"),
    ("ท่องเว็บ", "web browser", "firefox-esr"),
    ("เว็บ", "web browser", "firefox-esr"),
    ("อีเมล", "email mail", "thunderbird"),
    ("จดโน้ต", "note", "mousepad"),
    ("เกม", "game", "gnome-mines aisleriot"),
    ("หมากรุก", "chess", "gnome-chess"),
    ("แผนที่", "map", "marble"),
    ("ดาว", "astronomy planetarium", "stellarium"),
    ("เขียนโค้ด", "code editor ide", "geany kate"),
    ("สามมิติ", "3d", "blender"),
    ("บัญชี", "accounting finance", "gnucash"),
    ("บีบไฟล์", "archive compress", "file-roller engrampa"),
    ("แปลภาษา", "dictionary translate", "goldendict-webengine"),
    ("ดาวน์โหลด", "download torrent", "transmission-gtk qbittorrent"),
];

/// A value as YAML writes it on one line.
fn value(v: &str) -> String {
    let v = v.trim();
    if let Some(q) = v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        return q.replace("''", "'");
    }
    if let Some(q) = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        return q.replace("\\\"", "\"").replace("\\\\", "\\");
    }
    v.into()
}

/// Words fit to be shown: no control signs, none that turn the direction of writing, one space at a time, cut at `most`.
pub fn plain(s: &str, most: usize) -> String {
    let fine = |c: char| !c.is_control() && !matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let s: String = s.chars().map(|c| if fine(c) { c } else { ' ' }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// The text of a paragraph with marks in it (`<p>`, `<li>`).
fn unmarked(s: &str) -> String {
    let (mut out, mut inside) = (String::new(), false);
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                out.push(' ');
            }
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Every program with a window of the list.
pub fn read(mut r: impl BufRead) -> std::io::Result<Vec<App>> {
    let (mut all, mut a, mut line) = (vec![], App::default(), vec![]);
    // where the reader is: the key at the left, and the one under it
    let (mut top, mut under, mut desktop) = (String::new(), String::new(), false);
    loop {
        line.clear();
        let n = std::io::Read::take(&mut r, LINE).read_until(b'\n', &mut line)?;
        let l = String::from_utf8_lossy(&line);
        let l = l.trim_end();
        if n > 0 && l.is_empty() {
            continue;
        }
        if n == 0 || l == "---" {
            let one = std::mem::take(&mut a);
            if desktop && !one.package.is_empty() && !one.name.is_empty() && one.package.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)) {
                all.push(App { name: plain(&one.name, WORDS), thai: plain(&one.thai, WORDS), about: plain(&one.about, WORDS), about_thai: plain(&one.about_thai, WORDS), more: plain(&unmarked(&one.more), MORE), ..one });
            }
            (top, under, desktop) = (String::new(), String::new(), false);
            if n == 0 || all.len() >= MOST {
                return Ok(all);
            }
            continue;
        }
        let deep = l.len() - l.trim_start().len();
        let text = l.trim_start();
        if deep == 0 && !text.starts_with('-') {
            let (k, v) = text.split_once(':').unwrap_or((text, ""));
            (top, under) = (k.into(), String::new());
            match k {
                "Type" => desktop = v.trim() == "desktop-application",
                "ID" => a.id = value(v),
                "Package" => a.package = value(v),
                "ProjectLicense" => a.licence = plain(&value(v), WORDS),
                _ => {}
            }
            continue;
        }
        match &top[..] {
            "Categories" if a.kinds.len() < 30 => a.kinds.extend(text.strip_prefix("- ").map(value)),
            "Name" | "Summary" | "Description" => {
                if deep == 2 {
                    let (k, v) = text.split_once(':').unwrap_or((text, ""));
                    under = k.into();
                    let v = if matches!(v.trim(), ">-" | ">" | "|" | "|-") { String::new() } else { value(v) };
                    match (&top[..], k) {
                        ("Name", "C") => a.name = v,
                        ("Name", "th") => a.thai = v,
                        ("Summary", "C") => a.about = v,
                        ("Summary", "th") => a.about_thai = v,
                        ("Description", "C") => a.more = v,
                        _ => {}
                    }
                } else {
                    // the rest of a long one, on lines of its own
                    let to = match (&top[..], &under[..]) {
                        ("Name", "C") => &mut a.name,
                        ("Name", "th") => &mut a.thai,
                        ("Summary", "C") => &mut a.about,
                        ("Summary", "th") => &mut a.about_thai,
                        ("Description", "C") => &mut a.more,
                        _ => continue,
                    };
                    if to.len() < 3 * MORE {
                        to.push(' ');
                        to.push_str(text);
                    }
                }
            }
            "Icon" => {
                if deep == 2 && !text.starts_with('-') {
                    under = text.trim_end_matches(':').into();
                } else if under == "cached" && a.icon.is_empty() {
                    a.icon = text.trim_start_matches("- ").strip_prefix("name:").map(value).filter(|n| picture(n)).unwrap_or_default();
                }
            }
            _ => {}
        }
    }
}

/// The same from AppStream's words in XML, as openSUSE gives them.
pub fn read_xml(r: impl BufRead) -> std::io::Result<Vec<App>> {
    let (mut t, mut all, mut a) = (phai_bundle::rpm::Tags::new(r), vec![], App::default());
    let (mut desktop, mut lang, mut more, mut icon) = (false, String::new(), false, false);
    while let Some((tag, text)) = t.next()? {
        let text = phai_bundle::rpm::plain(text.get(..text.len().min(3 * MORE)).unwrap_or(""));
        // a description's paragraphs, each with tags of its own
        if more && a.more.len() < 3 * MORE {
            a.more.push_str(&text);
            a.more.push(' ');
        }
        match tag.split([' ', '\n']).next().unwrap_or("") {
            "component" => {
                a = App::default();
                desktop = matches!(phai_bundle::rpm::attribute(tag, "type").as_deref(), Some("desktop" | "desktop-application"));
            }
            "name" | "summary" => lang = phai_bundle::rpm::attribute(tag, "xml:lang").unwrap_or_default(),
            "description" => more = phai_bundle::rpm::attribute(tag, "xml:lang").is_none() && a.more.is_empty(),
            "icon" => icon = phai_bundle::rpm::attribute(tag, "type").as_deref() == Some("cached"),
            "/id" if a.id.is_empty() => a.id = text,
            "/pkgname" if a.package.is_empty() => a.package = text,
            // a maker's own name is under a tag of its own, after the program's
            "/name" => match &lang[..] {
                "" if a.name.is_empty() => a.name = text,
                "th" if a.thai.is_empty() => a.thai = text,
                _ => {}
            },
            "/summary" => match &lang[..] {
                "" => a.about = text,
                "th" => a.about_thai = text,
                _ => {}
            },
            "/description" => more = false,
            "/project_license" => a.licence = plain(&text, WORDS),
            "/category" if a.kinds.len() < 30 => a.kinds.push(text),
            "/icon" if icon && a.icon.is_empty() && picture(&text) => a.icon = text,
            "/component" => {
                let one = std::mem::take(&mut a);
                if desktop && !one.package.is_empty() && !one.name.is_empty() && one.package.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-._".contains(&b)) {
                    all.push(App { name: plain(&one.name, WORDS), thai: plain(&one.thai, WORDS), about: plain(&one.about, WORDS), about_thai: plain(&one.about_thai, WORDS), more: plain(&one.more, MORE), ..one });
                }
                if all.len() >= MOST {
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(all)
}

/// A picture's name that is one, and nothing else.
pub fn picture(n: &str) -> bool {
    n.ends_with(".png") && !n.starts_with('.') && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-_.".contains(&b))
}

impl App {
    /// Its name as the window shows it: Thai first where there is one.
    pub fn shown(&self) -> String {
        if self.thai.is_empty() || self.thai == self.name { self.name.clone() } else { format!("{} · {}", self.thai, self.name) }
    }
    pub fn says(&self) -> &str {
        if !self.about_thai.is_empty() {
            return &self.about_thai;
        }
        OURS.iter().find(|o| o.0 == self.package).map_or(&self.about, |o| o.1)
    }
    /// Which of [`KINDS`] it is under; the last when it does not say.
    pub fn kind(&self) -> usize {
        KINDS.iter().position(|(_, k)| self.kinds.iter().any(|x| k.contains(&&x[..]))).unwrap_or(KINDS.len() - 1)
    }
}

/// The programs a person's words find, the nearest first: its name, then the words of what it is for. No words: all, by name.
pub fn find(all: &[App], words: &str, kind: Option<usize>) -> Vec<usize> {
    let words = plain(words, WORDS).to_lowercase();
    let close: String = words.split(' ').collect();
    let wanted: Vec<_> = WANTED.iter().map(|w| (w.0.replace(' ', ""), w)).filter(|(t, _)| !close.is_empty() && (close.contains(t) || close.chars().count() >= 3 && t.contains(&close))).map(|w| w.1).collect();
    let meant: Vec<&str> = wanted.iter().flat_map(|w| w.1.split(' ')).collect();
    let known: Vec<&str> = wanted.iter().flat_map(|w| w.2.split(' ')).collect();
    let mut found: Vec<(i32, usize)> = vec![];
    for (i, a) in all.iter().enumerate() {
        if kind.is_some_and(|k| a.kind() != k) {
            continue;
        }
        if close.is_empty() {
            found.push((0, i));
            continue;
        }
        let (name, thai, package) = (a.name.to_lowercase(), a.thai.to_lowercase(), a.package.to_lowercase());
        let about = format!("{} {}", a.about, a.says()).to_lowercase();
        let mut score = 0;
        if name == words || package == words || thai == words {
            score = 100;
        } else if name.starts_with(&words) || package.starts_with(&words) || !thai.is_empty() && thai.starts_with(&words) {
            score = 80;
        } else if name.contains(&words) || thai.contains(&words) || package.contains(&words) {
            score = 60;
        } else if words.split(' ').all(|w| name.contains(w) || about.contains(w)) {
            score = 40;
        }
        // all that is meant is worth more than a part of it
        let hits = meant.iter().filter(|w| about.contains(*w) || name.contains(*w)).count() as i32;
        if hits > 0 {
            score = score.max(10 + 5 * hits);
        }
        if let Some(n) = known.iter().position(|k| *k == a.package) {
            score = score.max(95 - n as i32);
        }
        if score > 0 {
            found.push((-score, i));
        }
    }
    found.sort_by_cached_key(|(s, i)| (*s, all[*i].name.to_lowercase()));
    found.into_iter().map(|f| f.1).collect()
}

/// The programs most people mean, one or two of each want, in that order: what the window shows before a word is typed.
pub fn picks(all: &[App]) -> Vec<usize> {
    let mut v = vec![];
    for n in WANTED.iter().flat_map(|w| w.2.split(' ')) {
        if let Some(i) = all.iter().position(|a| a.package == n).filter(|i| !v.contains(i)) {
            v.push(i);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "---\nFile: DEP-11\nVersion: '1.0'\n---\nType: desktop-application\nID: org.gimp.GIMP\nPackage: gimp\nProjectLicense: GPL-3.0+\nName:\n  de: Bildbearbeitung\n  C: GNU Image Manipulation Program\n  th: 'โปรแกรมจัดการภาพ ''กนู'''\nSummary:\n  C: Create images and\n    edit photographs\n  th: สร้างภาพ\nDescription:\n  de: >-\n    <p>nicht</p>\n  C: >-\n    <p>GIMP is an image editor &amp; more.</p>\n\n    <ul><li>One</li></ul>\nCategories:\n- Graphics\n- GTK\nIcon:\n  cached:\n  - name: gimp_gimp.png\n    width: 64\n  remote:\n  - url: x.png\n---\nType: addon\nID: x\nPackage: x\nName:\n  C: X\n---\nType: desktop-application\nID: calc.desktop\nPackage: galculator\nName:\n  C: \"galculator\"\nSummary:\n  C: a \u{202E}scientific calculator\nCategories:\n- Utility\nIcon:\n  cached:\n  - name: ../../x.png\n---\nType: desktop-application\nID: bad\nPackage: ../x\nName:\n  C: bad\n";

    #[test]
    fn the_words_of_two_programs() {
        let all = read(LIST.as_bytes()).unwrap();
        assert_eq!(all.len(), 2);
        let g = &all[0];
        assert_eq!((&g.thai[..], &g.about[..], g.says(), &g.more[..], &g.icon[..], g.kind()), ("โปรแกรมจัดการภาพ 'กนู'", "Create images and edit photographs", "สร้างภาพ", "GIMP is an image editor & more. One", "gimp_gimp.png", 1));
        assert_eq!(g.shown(), "โปรแกรมจัดการภาพ 'กนู' · GNU Image Manipulation Program");
        assert_eq!((&all[1].about[..], &all[1].icon[..], all[1].kind()), ("a scientific calculator", "", 7));
    }

    #[test]
    fn found_by_name_by_what_it_is_for_and_in_thai() {
        let all = read(LIST.as_bytes()).unwrap();
        let f = |w: &str| find(&all, w, None);
        assert_eq!((f("gimp"), f("GALC"), f("จัดการภาพ"), f("scientific calculator"), f("เครื่องคิดเลข")), (vec![0], vec![1], vec![0], vec![1], vec![1]));
        assert_eq!((f(""), f("zzz"), find(&all, "", Some(1)), find(&all, "gimp", Some(7))), (vec![1, 0], vec![], vec![0], vec![]));
    }

    /// Debian's own, when it is on this computer.
    #[test]
    fn debians_whole_list() {
        let Ok(f) = std::fs::File::open("D:/fork-try/debian/dep11/c.yml") else { return };
        let all = read(std::io::BufReader::new(f)).unwrap();
        assert!(all.len() > 1900, "{}", all.len());
        let top = |w: &str| find(&all, w, None).iter().take(4).map(|i| all[*i].name.clone()).collect::<Vec<_>>();
        println!("{} programs, {} in Thai; no icon: {}", all.len(), all.iter().filter(|a| !a.thai.is_empty()).count(), all.iter().filter(|a| a.icon.is_empty()).count());
        assert!(picks(&all).len() >= 26, "{} picks", picks(&all).len());
        let english: Vec<&str> = picks(&all).into_iter().map(|i| all[i].says()).filter(|s| s.is_ascii()).collect();
        assert!(english.is_empty(), "what the first page shows is said in Thai: {english:?}");
        for w in ["gimp", "แต่งรูป", "เครื่องคิดเลข", "ฟังเพลง", "หมากรุก", "ท่องเว็บ"] {
            println!("{w}: {:?}", top(w));
            assert!(!top(w).is_empty());
        }
    }
}
