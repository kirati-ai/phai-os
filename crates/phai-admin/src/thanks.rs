//! The thanks page (`/phai/thanks`, blueprint 2.8 rule 8 and milestone ก7): every program on this
//! machine that is not Phai's own, with its licence, read from `apk list --installed`; and the
//! count of GPL programs, which is to fall with every release (blueprint 2.8 rule 7).

/// One installed package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// The aports origin it is built from.
    pub origin: String,
    pub license: String,
}

/// Reads `apk list --installed`: `name-version arch {origin} (license) [installed]` a line. The
/// version starts at the last `-` followed by a digit before `-r`.
pub fn parse_apk_list(text: &str) -> Vec<Package> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((nv, rest)) = line.split_once(' ') else { continue };
        let origin = rest.split_once('{').and_then(|(_, r)| r.split_once('}')).map(|(o, _)| o.to_string()).unwrap_or_default();
        let license = rest.split_once('(').and_then(|(_, r)| r.rsplit_once(')')).map(|(l, _)| l.to_string()).unwrap_or_default();
        // "name-1.2.3-r4": the version is the last two '-' parts
        let mut parts = nv.rsplitn(3, '-');
        let (Some(rel), Some(ver), Some(name)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if !rel.starts_with('r') || !ver.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        out.push(Package { name: name.into(), version: format!("{ver}-{rel}"), origin, license });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Whether a licence expression includes a GPL (GPL, LGPL, AGPL).
pub fn is_gpl(license: &str) -> bool {
    phai_sys::clean::is_gpl(license)
}

fn piece(p: &Package) -> phai_sys::clean::Piece {
    phai_sys::clean::Piece { name: p.name.clone(), origin: if p.origin.is_empty() { p.name.clone() } else { p.origin.clone() }, license: p.license.clone() }
}

/// The page: the levels counted (phai_sys::clean, the same counting as `phai status --clean`),
/// Phai's own programs (`phai`: their names, level 1), then every other piece with its level and
/// licence.
pub fn body(packages: &[Package], phai: &[String]) -> String {
    let esc = crate::escape;
    let pieces: Vec<phai_sys::clean::Piece> = packages.iter().map(piece).collect();
    let l = phai_sys::clean::count(&pieces, phai.len());
    let gpl = l.gpl;
    let mut out = String::from("<h1>ขอบคุณ</h1>\
<p>เซิร์ฟเวอร์ไผ่สร้างขึ้นบนงานของโครงการซอฟต์แวร์เสรีเหล่านี้ ขอบคุณทุกคนที่เขียนและดูแลมันมา</p>\
<table><tr><th>ส่วนของไผ่เอง</th><td>phai, phaid, phai-install, หน้าแอดมิน: GNU GPL รุ่น 2 หรือใหม่กว่า · GPL-2.0-or-later (ไฟล์ LICENSE)<br><small>ส่วนของสตูดิโอไผ่ ฐานข้อมูลไผ่ และภาษาไผ่ที่อยู่ข้างใน: ใบอนุญาตไผ่ 1.1 หรือ GPL-2.0-or-later (ภาษาไผ่: GPL-2.0-or-later กับข้อยกเว้นตัวรัน) · รุ่นช่วงแรกของ 2026-12-21 เป็น GPL-2.0-only · รุ่นระหว่าง 2026-12-18 ถึง 2026-12-21 เป็นใบอนุญาตไผ่ 1.1 · 2026-12-17 ถึง 2026-12-18 ใบอนุญาตไผ่ 1.0 · ก่อน 2026-12-17 MIT · ชื่อและเครื่องหมาย Phai สงวนไว้</small></td></tr></table>");
    // blueprint 2.8: every piece's level, the same numbers as `phai status --clean`
    out += &format!(
        "<h2>ความสะอาดของเครื่องนี้</h2><table><tr><th>ระดับ 1</th><td>ของไผ่ Rust เขียนจากสเปก</td><td>{}</td></tr><tr><th>ระดับ 2</th><td>โปรแกรมเสรีของคนอื่นที่เป็น Rust</td><td>{}</td></tr><tr><th>ระดับ 3</th><td>โปรแกรมเสรีของคนอื่นที่เป็น C / C++</td><td>{}</td></tr><tr><th>ระดับ 4</th><td>โปรแกรมที่ผู้ผลิตไม่เปิดซอร์ส (เฟิร์มแวร์)</td><td>{}</td></tr></table>",
        l.phai, l.rust, l.c, l.binary
    );
    if !phai.is_empty() {
        out += &format!("<p><small>ของไผ่ในเครื่องนี้: {}</small></p>", esc(&phai.join(", ")));
    }
    out += &format!(
        "<p>โปรแกรมของคนอื่นในเครื่องนี้ {} ชิ้น ในนั้น {} ชิ้นใช้สัญญาอนุญาตตระกูล GPL ซึ่งไผ่ตั้งใจให้ลดลงทุกรุ่น \
ซอร์สโค้ดของแต่ละชิ้นอยู่ที่ Alpine Linux (aports) ตามชื่อต้นทางและรุ่นที่แสดง</p>",
        packages.len(),
        gpl
    );
    out += "<table><tr><th>โปรแกรม</th><th>ระดับ</th><th>สัญญาอนุญาต</th></tr>";
    for p in packages {
        let mark = if is_gpl(&p.license) { " *" } else { "" };
        out += &format!("<tr><td>{} {}<br><small>{}</small></td><td>{}</td><td>{}{mark}</td></tr>", esc(&p.name), esc(&p.version), esc(&p.origin), phai_sys::clean::level(&piece(p)), esc(&p.license));
    }
    out += "</table><p class=\"note\">* ตระกูล GPL</p>";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apk_lines() {
        let text = "busybox-1.37.0-r30 x86_64 {busybox} (GPL-2.0-only) [installed]\n\
musl-1.2.5-r21 x86_64 {musl} (MIT) [installed]\n\
linux-lts-6.18.63-r0 x86_64 {linux-lts} (GPL-2.0-only) [installed]\n\
libcrypto3-3.5.4-r0 x86_64 {openssl} (Apache-2.0) [installed]\n\
not a package line\n";
        let p = parse_apk_list(text);
        assert_eq!(p.len(), 4);
        assert_eq!(p[0], Package { name: "busybox".into(), version: "1.37.0-r30".into(), origin: "busybox".into(), license: "GPL-2.0-only".into() });
        assert_eq!(p[2].name, "linux-lts", "a name with '-' in it");
        assert_eq!(p[1].origin, "openssl");
        assert!(is_gpl("GPL-2.0-only") && is_gpl("LGPL-2.1-or-later AND MIT") && !is_gpl("MIT") && !is_gpl("Apache-2.0"));
        let b = body(&p, &["phai".into(), "phaid".into()]);
        assert!(b.contains("4 ชิ้น ในนั้น 2 ชิ้น"));
        // the levels, counted as `phai status --clean` counts them (blueprint 2.8)
        let pieces: Vec<phai_sys::clean::Piece> = p.iter().map(piece).collect();
        let l = phai_sys::clean::count(&pieces, 2);
        assert_eq!((l.phai, l.rust, l.c, l.binary), (2, 0, 4, 0));
        assert!(b.contains(&format!("<th>ระดับ 1</th><td>ของไผ่ Rust เขียนจากสเปก</td><td>{}</td>", l.phai)));
        assert!(b.contains(&format!("<th>ระดับ 3</th><td>โปรแกรมเสรีของคนอื่นที่เป็น C / C++</td><td>{}</td>", l.c)));
        assert!(b.contains("phai, phaid"));
        // Phai's own parts: the one licence by its name, Thai first, and what came out under the older ones
        assert!(b.contains("GNU GPL รุ่น 2 หรือใหม่กว่า · GPL-2.0-or-later") && b.contains("2026-12-21 เป็นใบอนุญาตไผ่ 1.1"), "{b}");
    }
}
