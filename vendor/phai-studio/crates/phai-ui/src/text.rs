//! Words in English and Thai. From PhaiDesk's console (`console/text.rs`), made into a library:
//! **the English text is the key**, so code reads as what it says and an untranslated sentence
//! shows in English rather than as a key. `{0}`, `{1}`... are placeholders.
//!
//! A program registers its own tables with [`add`]; the library's few words (OK, Cancel) are
//! there already. Where the choice is remembered is the program's business - this only switches.
//!
//! [`scan`] reads every `t("...")` and `tf("...")` in a folder of source, so a program's test can
//! fail on a sentence with no Thai, as the console's does. See this module's own test.

use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

static THAI: AtomicBool = AtomicBool::new(false);
static TABLES: RwLock<Vec<&'static [(&'static str, &'static str)]>> = RwLock::new(Vec::new());

/// The library's own words.
pub const LIBRARY: &[(&str, &str)] = &[
    ("OK", "ตกลง"),
    ("Colour (#rrggbb, or its name)", "สี (#rrggbb หรือชื่อสี)"),
    ("This page cannot be shown here yet: Phai's windows on Linux have no web page engine.", "ยังแสดงหน้านี้ที่นี่ไม่ได้: หน้าต่างของไผ่บน Linux ยังไม่มีเครื่องแสดงหน้าเว็บ"),
    ("\"{0}\" is not on Linux yet.", "\"{0}\" ยังไม่มีบน Linux"),
    ("Count", "จำนวน"),
    ("Sum", "รวม"),
    ("Average", "เฉลี่ย"),
    ("Min", "ต่ำสุด"),
    ("Max", "สูงสุด"),
    ("Find...", "ค้นหา..."),
    ("Rows per page", "แถวต่อหน้า"),
    ("Rows {0}-{1} of {2}", "แถว {0}-{1} จาก {2}"),
    ("Rows {0}-{1} of {2} \u{00B7} page {3} of {4}", "แถว {0}-{1} จาก {2} \u{00B7} หน้า {3} จาก {4}"),
    ("(empty)", "(ว่าง)"),
    // A grid column's filter (`gridfilter`).
    ("(Select all)", "(เลือกทั้งหมด)"),
    ("Sort A to Z", "เรียง ก ถึง ฮ / A ถึง Z"),
    ("Sort Z to A", "เรียง ฮ ถึง ก / Z ถึง A"),
    ("Clear filter", "ล้างตัวกรอง"),
    ("Search", "ค้นหา"),
    // A bound grid on the web (`phai_web::data`).
    ("The access key of the program's data:", "รหัสเข้าใช้ข้อมูลของโปรแกรม:"),
    ("Someone else changed or deleted these rows since they were read, so nothing was saved. Reload, then make the changes again.", "มีคนอื่นแก้หรือลบแถวเหล่านี้หลังจากที่อ่านมา จึงยังไม่ได้บันทึกอะไรเลย กดโหลดใหม่ แล้วแก้อีกครั้ง"),
    ("The data server answered {0}", "เซิร์ฟเวอร์ข้อมูลตอบกลับ {0}"),
    ("The data server cannot be reached.", "ติดต่อเซิร์ฟเวอร์ข้อมูลไม่ได้"),
    ("Page {page} of {pages}", "หน้า {page} จาก {pages}"),
    ("Filter...", "กรอง..."),
    ("Clear all filters", "ล้างตัวกรองทั้งหมด"),
    ("Group by this column", "จัดกลุ่มตามคอลัมน์นี้"),
    ("Ungroup", "เลิกจัดกลุ่ม"),
    ("Export to Excel...", "ส่งออกเป็น Excel..."),
    ("Export to PDF...", "ส่งออกเป็น PDF..."),
    ("Export to CSV...", "ส่งออกเป็น CSV..."),
    ("Print preview...", "ตัวอย่างก่อนพิมพ์..."),
    ("Excel workbook|*.xlsx", "เอกสาร Excel|*.xlsx"),
    ("CSV file|*.csv", "ไฟล์ CSV|*.csv"),
    ("PDF document|*.pdf", "เอกสาร PDF|*.pdf"),
    ("Cancel", "ยกเลิก"),
    ("Web page", "หน้าเว็บ"),
    ("No data yet", "ยังไม่มีข้อมูล"),
    ("Up", "ขึ้น"),
    ("Down", "ลง"),
    ("Total", "รวม"),
    ("Open", "เปิด"),
    ("High", "สูงสุด"),
    ("Low", "ต่ำสุด"),
    ("Close", "ปิด"),
    // A chart's menu (`chart`).
    ("Copy picture", "คัดลอกภาพ"),
    ("Copy data", "คัดลอกข้อมูล"),
    ("Save as PNG...", "บันทึกเป็น PNG..."),
    ("Save as SVG...", "บันทึกเป็น SVG..."),
    ("Save data as CSV...", "บันทึกข้อมูลเป็น CSV..."),
    ("Show all", "แสดงทั้งหมด"),
    ("PNG picture|*.png", "ภาพ PNG|*.png"),
    ("SVG picture|*.svg", "ภาพ SVG|*.svg"),
    ("Others", "อื่น ๆ"),
    ("This program was built without phai-ui's browser feature, so the page cannot be shown.", "โปรแกรมนี้สร้างโดยไม่ได้เปิดคุณสมบัติ browser ของ phai-ui จึงแสดงหน้าเว็บไม่ได้"),
    ("The page cannot be shown: WebView2Loader.dll is not beside the program.", "แสดงหน้าเว็บไม่ได้: ไม่มีไฟล์ WebView2Loader.dll อยู่ข้างโปรแกรม"),
    ("The page cannot be shown: Microsoft Edge WebView2 Runtime is not installed on this computer.", "แสดงหน้าเว็บไม่ได้: เครื่องนี้ยังไม่ได้ติดตั้ง Microsoft Edge WebView2 Runtime"),
    ("The page cannot be shown: Phai Web Runtime is not installed on this computer.", "แสดงหน้าเว็บไม่ได้: เครื่องนี้ยังไม่ได้ติดตั้ง Phai Web Runtime"),
    ("Phai Web Runtime has closed.", "Phai Web Runtime ปิดไปแล้ว"),
    ("The page cannot be opened: {0}", "เปิดหน้าเว็บไม่ได้: {0}"),
    ("Yes", "ใช่"),
    ("No", "ไม่"),
    // What the machine is (`device`): the same words on Windows, Phai OS and the web.
    ("Unknown", "ไม่ทราบ"),
    ("Date and time", "วันและเวลา"),
    ("Time zone", "เขตเวลา"),
    ("Languages", "ภาษา"),
    ("Calendar", "ปฏิทิน"),
    ("Digits", "ตัวเลข"),
    ("Online", "ต่อเน็ตอยู่"),
    ("Network", "เครือข่าย"),
    ("None", "ไม่มี"),
    ("Wired", "สาย LAN"),
    ("Mobile network", "เครือข่ายมือถือ"),
    ("Other", "อื่น ๆ"),
    ("Battery", "แบตเตอรี่"),
    ("No battery", "ไม่มีแบตเตอรี่"),
    ("{0}%, charging", "{0}% กำลังชาร์จ"),
    ("{0}%, not charging", "{0}% ไม่ได้ชาร์จ"),
    ("Screen", "จอ"),
    ("landscape", "แนวนอน"),
    ("portrait", "แนวตั้ง"),
    ("Touch", "จอสัมผัส"),
    ("Theme", "ธีม"),
    ("Dark", "มืด"),
    ("Light", "สว่าง"),
    ("Reduce motion", "ลดภาพเคลื่อนไหว"),
    ("CPU cores", "แกน CPU"),
    ("Memory (roughly)", "หน่วยความจำ (โดยประมาณ)"),
    ("Storage used", "พื้นที่เก็บที่ใช้"),
    ("Storage free", "พื้นที่เก็บที่เหลือ"),
    ("Being looked at", "กำลังถูกดูอยู่"),
    ("Installed as an app", "ติดตั้งเป็นแอป"),
    ("Can be installed now", "ติดตั้งได้ตอนนี้"),
    ("Buddhist Era (B.E.)", "พุทธศักราช (พ.ศ.)"),
    ("Christian Era (A.D.)", "คริสต์ศักราช (ค.ศ.)"),
    ("Thai digits ๐๑๒", "เลขไทย ๐๑๒"),
    ("Arabic digits 012", "เลขอารบิก 012"),
    // A web app's offer to be installed (`phai_web::install`).
    ("Install this app", "ติดตั้งแอปนี้"),
    ("Install", "ติดตั้ง"),
    ("Not now", "ไม่ใช่ตอนนี้"),
    ("Opens from the home screen, works without the network.", "เปิดจากหน้าจอโฮมได้ ใช้ได้แม้ไม่มีเน็ต"),
    ("To install: tap Share, then Add to Home Screen.", "วิธีติดตั้ง: แตะปุ่มแชร์ แล้วเลือก เพิ่มลงหน้าจอโฮม"),
    ("1. Tap Share", "1. แตะปุ่มแชร์"),
    ("2. Add to Home Screen", "2. เพิ่มลงหน้าจอโฮม"),
    // The Live Inspector (`inspect`).
    ("Live Inspector - {0}", "ตัวตรวจสด - {0}"),
    // Printing (`print`).
    ("Print preview - {0}", "ตัวอย่างก่อนพิมพ์ - {0}"),
    ("Print...", "พิมพ์..."),
    ("Close", "ปิด"),
    ("Page {0} of {1}", "หน้า {0} จาก {1}"),
    ("Pick", "ชี้เลือก"),
    ("Picking...", "กำลังชี้..."),
    ("Point at a control in the window and click it. Esc stops.", "ชี้ control ในหน้าต่างแล้วคลิก - Esc เลิก"),
    ("State", "สถานะ"),
    ("normal", "ปกติ"),
    ("own", "ของตัวเอง"),
    ("Text", "ข้อความ"),
    ("Enabled", "ใช้งานได้"),
    ("Visible", "มองเห็น"),
    ("Property", "คุณสมบัติ"),
    ("Set", "ตั้ง"),
    ("Undo all", "ย้อนทั้งหมด"),
    ("Save to form", "เก็บลงฟอร์ม"),
    ("Changes show in the program at once. Save writes them into the form.", "สิ่งที่แก้เห็นในโปรแกรมทันที กดเก็บเพื่อเขียนลงฟอร์ม"),
    ("{0} changed, not saved yet", "แก้แล้ว {0} อย่าง ยังไม่ได้เก็บ"),
    ("Nothing to save in {0}.", "ไม่มีอะไรต้องเก็บใน {0}"),
    ("Saved {0} lines into {1}.", "เก็บ {0} บรรทัดลงใน {1} แล้ว"),
    ("The form has no control {0}.", "ฟอร์มไม่มี control ชื่อ {0}"),
    ("{0} is not a property the inspector knows.", "{0} ไม่ใช่คุณสมบัติที่ตัวตรวจรู้จัก"),
    ("{0}: not a value yet", "{0}: ยังไม่ใช่ค่าที่ใช้ได้"),
    ("a whole number", "จำนวนเต็ม"),
];

pub fn is_thai() -> bool {
    THAI.load(Ordering::SeqCst)
}

/// Switches. Windows relabel themselves when they are told to (a program's `relabel`).
pub fn set_thai(thai: bool) {
    THAI.store(thai, Ordering::SeqCst);
}

/// Adds a program's table of `(English, Thai)`. Later tables are looked in first.
pub fn add(table: &'static [(&'static str, &'static str)]) {
    let mut t = TABLES.write().unwrap_or_else(|e| e.into_inner());
    if !t.iter().any(|x| std::ptr::eq(*x, table)) {
        t.push(table);
    }
}

/// The words in the language the program shows now: Thai when it is set to Thai and the
/// words have a Thai line in its text table, else as written.
///
/// ไทย: ข้อความในภาษาที่โปรแกรมแสดงอยู่: ไทยเมื่อตั้งเป็นไทยและมีคำแปลในตาราง ไม่เช่นนั้นตามที่เขียน
/// Example: `ui.ok.set_text(t("Save"));`
pub fn t(en: &'static str) -> &'static str {
    if !is_thai() {
        return en;
    }
    lookup(en).unwrap_or(en)
}

/// As `t`, with `{0}`, `{1}`... filled in by the values after it, in turn.
///
/// ไทย: เหมือน t แล้วเติม {0}, {1}... ด้วยค่าที่ให้ตามลำดับ
/// Example: `ui.status.set_part_text(0, &tf("Hello, {0}", &[&name]));`
pub fn tf(en: &'static str, args: &[&dyn Display]) -> String {
    fill(t(en), args)
}

pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut s = template.to_string();
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{i}}}"), &a.to_string());
    }
    s
}

/// A message of several lines, each line that the tables have in the chosen language - a
/// library's error (phai-data's), say, its first line a sentence and the rest names.
pub fn lines(message: &str) -> String {
    if !is_thai() {
        return message.to_string();
    }
    message.lines().map(|l| lookup(l).unwrap_or(l)).collect::<Vec<_>>().join("\n")
}

/// The Thai for `en`, from the program's tables and then the library's.
pub fn lookup(en: &str) -> Option<&'static str> {
    let tables = TABLES.read().unwrap_or_else(|e| e.into_inner());
    tables.iter().rev().chain(std::iter::once(&LIBRARY)).find_map(|t| t.iter().find(|(k, _)| *k == en).map(|(_, v)| *v))
}

/// Every `t("...")` and `tf("...")` literal in the `.rs` files of `dir` (not its subfolders),
/// skipping files named in `skip`. A literal must sit on one line, as the first argument.
pub fn scan(dir: &std::path::Path, skip: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "rs") || path.file_name().is_some_and(|n| skip.iter().any(|s| n == *s)) {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&path) else { continue };
        for opener in ["t(\"", "tf(\""] {
            let mut rest = src.as_str();
            while let Some(i) = rest.find(opener) {
                let before = rest[..i].chars().last();
                rest = &rest[i + opener.len()..];
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue; // another function whose name ends in t
                }
                let mut s = String::new();
                let mut chars = rest.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some('r') => s.push('\r'),
                            // `\u{00B7}`: the character, as Rust reads the literal.
                            Some('u') => {
                                let hex: String = chars.by_ref().skip_while(|c| *c == '{').take_while(|c| *c != '}').collect();
                                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                                    s.push(ch);
                                }
                            }
                            Some(o) => s.push(o),
                            None => {}
                        },
                        // A line break written in the literal: Rust reads CR LF as LF.
                        '\r' => {}
                        '"' => break,
                        c => s.push(c),
                    }
                }
                out.push(s);
            }
        }
    }
    out
}

/// What is wrong with the Thai for `used`: a sentence with none, an entry left in English, or a
/// placeholder lost. Empty when all is well - assert on it in a program's test.
/// Words the same in every language - a name (`PhaiDesk`), a language's own name (`English`):
/// [`problems`] does not ask Thai of them.
pub fn keep(words: &'static [&'static str]) {
    KEEP.write().unwrap_or_else(|e| e.into_inner()).extend_from_slice(words);
}

static KEEP: std::sync::RwLock<Vec<&'static str>> = std::sync::RwLock::new(Vec::new());

pub fn problems(used: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let kept = KEEP.read().unwrap_or_else(|e| e.into_inner()).clone();
    for en in used {
        // Nothing to translate: no English letters ("-", "100%"), Thai already, or kept as it is.
        let thai_already = en.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c));
        if !en.chars().any(|c| c.is_ascii_alphabetic()) || thai_already || kept.contains(&en.as_str()) {
            continue;
        }
        let Some(th) = lookup(en) else {
            out.push(format!("no Thai for {en:?}"));
            continue;
        };
        if th == en {
            out.push(format!("{en:?} is not translated"));
        }
        for i in 0..10 {
            let p = format!("{{{i}}}");
            if en.contains(&p) != th.contains(&p) {
                out.push(format!("{p} in {en:?} vs {th:?}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sentence_in_the_library_has_thai() {
        // phai-ui's sources - also when phai-web, which shares this file, runs the test.
        let here = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
        let ui = here.join("..").join("..").join("phai-ui").join("src");
        let dir = if here.join("dialogs.rs").is_file() { here.to_path_buf() } else { ui };
        let used = scan(&dir, &["text.rs"]);
        assert!(used.iter().any(|s| s == "OK"), "the scanner should see dialogs.rs: {used:?}");
        assert_eq!(problems(&used), Vec::<String>::new());
    }

    #[test]
    fn placeholders_fill_and_unknown_sentences_stay_english() {
        static T: &[(&str, &str)] = &[("{0} files, {1} folders", "{0} ไฟล์ {1} โฟลเดอร์")];
        add(T);
        assert_eq!(fill(lookup("{0} files, {1} folders").unwrap(), &[&3, &2]), "3 ไฟล์ 2 โฟลเดอร์");
        assert_eq!(lookup("Nobody translated this"), None);
        assert_eq!(problems(&["Nobody translated this".to_string()]).len(), 1);
    }
}
