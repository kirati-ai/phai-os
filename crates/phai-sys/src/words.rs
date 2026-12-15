//! What went wrong, in polite Thai that people read (the owner, 2026-12-15: Windows' plain, polite
//! messages): never a program's English ("Permission denied (os error 13)"), and where it helps,
//! what to do next. Every Phai program's screens say faults through here; the English stays in
//! the program's log (stderr), where those who mend it look.

use std::io;

/// A fault of the disk or the system, by its kind and its number (errno), in words people read.
pub fn io(e: &io::Error) -> String {
    use io::ErrorKind as K;
    let by_kind = match e.kind() {
        K::PermissionDenied => Some("คุณไม่มีสิทธิ์ทำสิ่งนี้ ถ้าจำเป็น ขอให้เจ้าของหรือผู้ดูแลเครื่องช่วย"),
        K::NotFound => Some("ไม่พบสิ่งนี้แล้ว อาจถูกย้ายหรือลบไปก่อนหน้านี้"),
        K::AlreadyExists => Some("มีชื่อนี้อยู่แล้ว ลองตั้งชื่ออื่น"),
        K::StorageFull => Some("ดิสก์เต็ม ลองลบหรือย้ายไฟล์ที่ไม่ใช้ออกก่อน"),
        K::ReadOnlyFilesystem => Some("ดิสก์นี้เขียนไม่ได้ (เปิดไว้สำหรับอ่านอย่างเดียว)"),
        K::DirectoryNotEmpty => Some("โฟลเดอร์ยังมีของอยู่"),
        K::Interrupted => Some("ถูกหยุดไว้กลางทาง"),
        K::TimedOut => Some("รอนานเกินไปแล้วยังไม่มีคำตอบ ลองใหม่อีกครั้ง"),
        K::ConnectionRefused => Some("อีกฝั่งไม่รับการเชื่อมต่อ ตรวจว่าเครื่องนั้นเปิดอยู่"),
        K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe => Some("การเชื่อมต่อขาดไประหว่างทาง ลองใหม่อีกครั้ง"),
        K::OutOfMemory => Some("หน่วยความจำไม่พอ ลองปิดโปรแกรมที่ไม่ได้ใช้ก่อน"),
        K::InvalidFilename => Some("ชื่อนี้ใช้ไม่ได้ ลองตั้งชื่ออื่น"),
        K::IsADirectory => Some("นี่เป็นโฟลเดอร์ ไม่ใช่ไฟล์"),
        K::NotADirectory => Some("นี่เป็นไฟล์ ไม่ใช่โฟลเดอร์"),
        K::ResourceBusy => Some("มีโปรแกรมอื่นใช้อยู่ ลองปิดโปรแกรมนั้นก่อน"),
        K::CrossesDevices => Some("ย้ายข้ามดิสก์ตรงๆ ไม่ได้ ลองคัดลอกแทน"),
        K::FileTooLarge => Some("ไฟล์ใหญ่เกินกว่าที่ดิสก์นี้เก็บได้"),
        K::Unsupported => Some("ดิสก์หรือเครื่องนี้ไม่รองรับสิ่งนี้"),
        _ => None,
    };
    if let Some(w) = by_kind {
        return w.to_string();
    }
    match e.raw_os_error() {
        Some(n) => errno(n).map(str::to_string).unwrap_or_else(|| unknown(&e.to_string())),
        None => said(&e.to_string()),
    }
}

/// A Linux error number (errno) in words, if it is one people meet.
pub fn errno(n: i32) -> Option<&'static str> {
    Some(match n {
        1 | 13 => "คุณไม่มีสิทธิ์ทำสิ่งนี้ ถ้าจำเป็น ขอให้เจ้าของหรือผู้ดูแลเครื่องช่วย",
        2 => "ไม่พบสิ่งนี้แล้ว อาจถูกย้ายหรือลบไปก่อนหน้านี้",
        5 => "อ่านหรือเขียนดิสก์ไม่ได้ ถอดไดรฟ์ออกไปหรือเปล่า",
        16 => "มีโปรแกรมอื่นใช้อยู่ ลองปิดโปรแกรมนั้นก่อน",
        17 => "มีชื่อนี้อยู่แล้ว ลองตั้งชื่ออื่น",
        18 => "ย้ายข้ามดิสก์ตรงๆ ไม่ได้ ลองคัดลอกแทน",
        19 | 6 => "ไม่พบอุปกรณ์นี้ ตรวจว่ายังเสียบอยู่",
        20 => "นี่เป็นไฟล์ ไม่ใช่โฟลเดอร์",
        21 => "นี่เป็นโฟลเดอร์ ไม่ใช่ไฟล์",
        24 => "เปิดไฟล์ไว้มากเกินไป ลองปิดบางโปรแกรมก่อน",
        27 => "ไฟล์ใหญ่เกินกว่าที่ดิสก์นี้เก็บได้",
        28 => "ดิสก์เต็ม ลองลบหรือย้ายไฟล์ที่ไม่ใช้ออกก่อน",
        30 => "ดิสก์นี้เขียนไม่ได้ (เปิดไว้สำหรับอ่านอย่างเดียว)",
        36 => "ชื่อยาวเกินไป ลองตั้งชื่อให้สั้นลง",
        39 => "โฟลเดอร์ยังมีของอยู่",
        95 => "ดิสก์หรือเครื่องนี้ไม่รองรับสิ่งนี้",
        101 | 113 => "ไปถึงเครื่องนั้นไม่ได้ ตรวจสายแลนหรือ Wi-Fi",
        110 => "รอนานเกินไปแล้วยังไม่มีคำตอบ ลองใหม่อีกครั้ง",
        111 => "อีกฝั่งไม่รับการเชื่อมต่อ ตรวจว่าเครื่องนั้นเปิดอยู่",
        _ => return None,
    })
}

/// A fault said in a program's words (an error's text, often English): what people should read.
/// Known faults by their words or their "(os error N)"; any other: a plain sorry, the text to the log.
pub fn said(e: &str) -> String {
    // a Thai message already: as it is
    if e.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c)) {
        return e.to_string();
    }
    if let Some(n) = e.rsplit_once("os error ").and_then(|(_, n)| n.trim_end_matches(')').trim().parse::<i32>().ok()) {
        if let Some(w) = errno(n) {
            return w.to_string();
        }
    }
    let lower = e.to_lowercase();
    let known = [
        ("permission denied", "คุณไม่มีสิทธิ์ทำสิ่งนี้ ถ้าจำเป็น ขอให้เจ้าของหรือผู้ดูแลเครื่องช่วย"),
        ("no such file", "ไม่พบสิ่งนี้แล้ว อาจถูกย้ายหรือลบไปก่อนหน้านี้"),
        ("not found", "ไม่พบสิ่งที่ต้องการ"),
        ("no space", "ดิสก์เต็ม ลองลบหรือย้ายไฟล์ที่ไม่ใช้ออกก่อน"),
        ("timed out", "รอนานเกินไปแล้วยังไม่มีคำตอบ ลองใหม่อีกครั้ง"),
        ("timeout", "รอนานเกินไปแล้วยังไม่มีคำตอบ ลองใหม่อีกครั้ง"),
        ("connection refused", "อีกฝั่งไม่รับการเชื่อมต่อ ตรวจว่าเครื่องนั้นเปิดอยู่"),
        ("unreachable", "ไปถึงเครื่องนั้นไม่ได้ ตรวจสายแลนหรือ Wi-Fi"),
        ("phaid", "ตัวดูแลระบบของเครื่องไม่ตอบ ลองใหม่อีกครั้งในอีกสักครู่"),
        ("busy", "มีงานอื่นทำอยู่ รอสักครู่แล้วลองใหม่"),
        ("cancel", "ยกเลิกแล้ว"),
        ("wrong password", "รหัสผ่านไม่ถูกต้อง ลองอีกครั้ง"),
        ("not allowed", "คุณไม่มีสิทธิ์ทำสิ่งนี้ ถ้าจำเป็น ขอให้เจ้าของหรือผู้ดูแลเครื่องช่วย"),
    ];
    if let Some((_, w)) = known.iter().find(|(k, _)| lower.contains(k)) {
        return w.to_string();
    }
    unknown(e)
}

/// A fault nobody wrote words for: sorry, and where its details are; the details to the log.
fn unknown(e: &str) -> String {
    eprintln!("phai: {e}");
    "ขออภัย เกิดเหตุขัดข้องที่ไม่คาดไว้ ลองใหม่อีกครั้ง ถ้ายังไม่ได้ ดูรายละเอียดใน บันทึกของระบบ".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faults_in_polite_thai() {
        assert!(io(&io::Error::from(io::ErrorKind::PermissionDenied)).starts_with("คุณไม่มีสิทธิ์"));
        assert!(io(&io::Error::from_raw_os_error(28)).starts_with("ดิสก์เต็ม"));
        assert!(said("Permission denied (os error 13)").starts_with("คุณไม่มีสิทธิ์"));
        assert!(said("connect: Connection refused (os error 111)").starts_with("อีกฝั่งไม่รับ"));
        assert!(said("phaid did not answer").contains("ไม่ตอบ"));
        assert_eq!(said("ไม่มีเครือข่าย"), "ไม่มีเครือข่าย", "Thai stays as it is");
        // nothing English reaches people
        for e in ["EFAULT xyz", "Something odd happened", "(os error 99999)"] {
            let w = said(e);
            assert!(!w.chars().any(|c| c.is_ascii_alphabetic()), "{e} -> {w}");
        }
    }
}
