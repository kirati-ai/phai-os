//! ใบรับรองของออฟฟิศ (/phai/ca, blueprint 10.3 บร3): the page is the form ca.phf, designed in Phai
//! Studio and written as plain HTML by phai_surface::html; this file fills it, reads which button a
//! POST pressed, and makes the file for that kind of machine: Windows a `.cer` (DER), Apple a
//! `.mobileconfig` (a configuration profile, its payload `com.apple.security.root`, unsigned, as
//! Apple's Configuration Profile Reference allows), Android a `.crt` (DER). The form itself is in
//! ca_ui.rs, which Phai Studio writes from ca.phf.

use crate::ca_ui::{self, CaEvents, FORM};
use phai_surface::{html, Control};

/// The machine a button gives the authority for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Windows,
    Apple,
    Android,
}

/// The certificate's SHA-256 as people compare it: pairs of hex digits, a colon between.
pub fn fingerprint(der: &[u8]) -> String {
    phai_crypto::Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// The fingerprint as a page shows it: 8 pairs a line (a phone's 375 px holds it, and it is read
/// and compared a line at a time).
pub fn print_lines(der: &[u8]) -> String {
    let pairs: Vec<String> = fingerprint(der).split(':').map(String::from).collect();
    pairs.chunks(8).map(|c| c.join(":")).collect::<Vec<_>>().join("\n")
}

/// How each kind of device trusts the file of [`THIS_MACHINE`], in short (the steps in full are on
/// /phai/ca). A server that is not this one can offer a certificate of its own, so the last line
/// sends people to the machine's own screen to compare the fingerprint first.
pub const STEPS: &str = "Windows: เปิดไฟล์ › ติดตั้งใบรับรอง › เครื่องนี้ › Trusted Root Certification Authorities\n\
Android: การตั้งค่า › ความปลอดภัย › ติดตั้งใบรับรอง › ใบรับรอง CA\n\
iPhone: การตั้งค่า › ดาวน์โหลดโปรไฟล์แล้ว › ติดตั้ง แล้วเปิดใบนี้ใน ทั่วไป › เกี่ยวกับ › การตั้งค่าความเชื่อถือใบรับรอง\n\
เดสก์ท็อปไผ่: เข้าร่วมออฟฟิศแล้วได้ใบนี้เอง ไม่ต้องดาวน์โหลด\n\
ก่อนติดตั้ง เทียบลายนิ้วมือกับจอของเครื่องนี้: จัดการเซิร์ฟเวอร์ › ใบรับรองไผ่";

/// The file the button ดาวน์โหลดใบรับรองของเครื่องนี้ gives (the owner, 2026-12-21): the
/// authority's public certificate alone (DER, as /phai/phai-ca.crt; Windows, Android and iPhone
/// all take a `.crt` of this type), never its key: its content type, its name and its bytes.
pub const THIS_MACHINE: (&str, &str) = ("application/x-x509-ca-cert", "phai-ca.crt");

/// Fills a page's ใบรับรองของเครื่องนี้ (the controls `cert`, `cert_print`, `cert_how`, on the
/// status page and the sign-in page): hidden where the machine has no authority yet.
pub fn fill(live: &mut phai_surface::Live, der: Option<&[u8]>) {
    match der {
        Some(d) => {
            live.set_text("cert_print", format!("ลายนิ้วมือ SHA-256:\n{}", print_lines(d)));
            live.set_text("cert_how", STEPS);
        }
        None => {
            for id in ["cert", "cert_print", "cert_how"] {
                live.hidden.insert(id.into());
            }
        }
    }
}

/// The page's body: the fingerprint, the address as asked (`host`), and what was wrong, if anything.
pub fn body(der: Option<&[u8]>, moving: bool, host: &str, said: Option<&str>) -> String {
    let mut live = FORM.live();
    match der {
        Some(d) => {
            // บร5ข: while the office moves, the page gives the new authority, and says so
            let moving = if moving { "ออฟฟิศกำลังเปลี่ยนเป็นใบรับรองกลางใบใหม่ ลงใบนี้ไว้ เครื่องที่ลงใบเดิมแล้วให้ลงใบนี้เพิ่ม\n" } else { "" };
            live.set_text("print", format!("{moving}ลายนิ้วมือ SHA-256 ของใบนี้ (เทียบกับที่เครื่องแสดงก่อนติดตั้ง):\n{}", print_lines(d)));
        }
        None => {
            for id in ["windows", "apple", "android"] {
                live.hidden.insert(id.into());
            }
            live.set_text("print", "เครื่องนี้ยังไม่มีใบรับรองของออฟฟิศ");
        }
    }
    if let Some(w) = said {
        live.hidden.remove("said");
        live.set_text("said", w);
    }
    live.set_text("qr", "/phai/ca-qr.svg");
    live.set_text("address", format!("http://{host}/phai/ca"));
    html::page_with_icons(&FORM, &live, "/phai/ca", &[], |n| crate::icons::icon(n, 20))
}

struct Pressed(Option<Kind>);

impl CaEvents for Pressed {
    fn windows(&mut self, _sender: &Control) {
        self.0 = Some(Kind::Windows);
    }
    fn apple(&mut self, _sender: &Control) {
        self.0 = Some(Kind::Apple);
    }
    fn android(&mut self, _sender: &Control) {
        self.0 = Some(Kind::Android);
    }
}

/// The button a POST of the page pressed; None for anything else.
pub fn asked(raw: &str) -> Option<Kind> {
    let mut live = FORM.live();
    let mut pressed = Pressed(None);
    if let Some(c) = html::post(&FORM, &mut live, raw) {
        ca_ui::clicked(&mut pressed, c);
    }
    pressed.0
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// A UUID's form made from a hash (the same certificate gives the same profile, so installing it
/// again replaces it rather than adding a second).
fn uuid(seed: &[u8]) -> String {
    let h = phai_crypto::Sha256::digest(seed);
    let x: String = h[..16].iter().map(|b| format!("{b:02X}")).collect();
    format!("{}-{}-{}-{}-{}", &x[..8], &x[8..12], &x[12..16], &x[16..20], &x[20..32])
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Apple's configuration profile holding the authority as a trusted root.
pub fn mobileconfig(der: &[u8], also: Option<&[u8]>, office: &str) -> String {
    let name = xml(&format!("ใบรับรองของออฟฟิศ {office}"));
    let id = format!("th.phai.office-ca.{}", fingerprint(der).replace(':', "")[..16].to_ascii_lowercase());
    // one payload a certificate: the new authority, and while the office moves to it the one still signing
    let payload = |d: &[u8], n: usize| {
        format!(
            "<dict>\n\
<key>PayloadCertificateFileName</key><string>phai-office-ca{suffix}.cer</string>\n\
<key>PayloadContent</key><data>{b64}</data>\n\
<key>PayloadDisplayName</key><string>{name}</string>\n\
<key>PayloadIdentifier</key><string>{id}.root{suffix}</string>\n\
<key>PayloadType</key><string>com.apple.security.root</string>\n\
<key>PayloadUUID</key><string>{u}</string>\n\
<key>PayloadVersion</key><integer>1</integer>\n\
</dict>\n",
            suffix = if n == 0 { String::new() } else { format!("-{n}") },
            b64 = base64(d),
            u = uuid(&[d, b"root"].concat()),
        )
    };
    let payloads = std::iter::once(der).chain(also).enumerate().map(|(n, d)| payload(d, n)).collect::<String>();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n<dict>\n\
<key>PayloadContent</key>\n<array>\n{payloads}</array>\n\
<key>PayloadDescription</key><string>ให้เครื่องนี้เชื่อหน้าเว็บ อีเมล และเครื่องพิมพ์ของออฟฟิศ ใช้ได้กับชื่อของออฟฟิศเท่านั้น</string>\n\
<key>PayloadDisplayName</key><string>{name}</string>\n\
<key>PayloadIdentifier</key><string>{id}</string>\n\
<key>PayloadRemovalDisallowed</key><false/>\n\
<key>PayloadType</key><string>Configuration</string>\n\
<key>PayloadUUID</key><string>{u2}</string>\n\
<key>PayloadVersion</key><integer>1</integer>\n\
</dict>\n</plist>\n",
        u2 = uuid(&[der, b"profile"].concat()),
    )
}

/// The file for `kind`: its content type, its name and its bytes.
pub fn file(kind: Kind, der: &[u8], also: Option<&[u8]>, office: &str) -> (&'static str, &'static str, Vec<u8>) {
    match kind {
        Kind::Windows => ("application/pkix-cert", "phai-office-ca.cer", der.to_vec()),
        Kind::Apple => ("application/x-apple-aspen-config", "phai-office-ca.mobileconfig", mobileconfig(der, also, office).into_bytes()),
        Kind::Android => ("application/x-x509-ca-cert", "phai-office-ca.crt", der.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_and_its_files() {
        let der = b"\x30\x03\x02\x01\x07".to_vec();
        let page = body(Some(&der), false, "phai-server", None);
        let fp = fingerprint(&der);
        assert!(page.contains(&fp[..23]) && page.contains(&fp[72..]) && !page.contains(&fp[..26]), "8 pairs a line");
        assert!(page.contains("http://phai-server/phai/ca") && page.contains("/phai/ca-qr.svg"), "{page}");
        assert!(!body(None, false, "x", None).contains("name=\"button\" value=\"windows\""));
        for (k, n) in [(Kind::Windows, "windows"), (Kind::Apple, "apple"), (Kind::Android, "android")] {
            assert_eq!(asked(&format!("button={n}")), Some(k));
        }
        assert_eq!(asked("button=nothing"), None);
        assert_eq!(asked(""), None);
        assert_eq!(file(Kind::Windows, &der, None, "o").2, der);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        let p = mobileconfig(&der, None, "phai-server <&>");
        assert!(p.contains("<data>MAMCAQc=</data>") && p.contains("com.apple.security.root") && p.contains("phai-server &lt;&amp;&gt;"), "{p}");
        assert_eq!(p, mobileconfig(&der, None, "phai-server <&>"), "the same certificate, the same profile");
        // บร5ข: while the office moves, the page says so, and Apple's profile carries both authorities
        assert!(body(Some(&der), true, "phai-server", None).contains("กำลังเปลี่ยนเป็นใบรับรองกลางใบใหม่"));
        assert!(!page.contains("กำลังเปลี่ยน"));
        let old = b"\x30\x03\x02\x01\x08".to_vec();
        let both = mobileconfig(&der, Some(&old), "o");
        assert_eq!(both.matches("com.apple.security.root").count(), 2);
        assert!(both.contains("<data>MAMCAQc=</data>") && both.contains("<data>MAMCAQg=</data>"));
        assert!(both.contains(".root</string>") && both.contains(".root-1</string>"), "each payload its own identifier");
        assert_eq!(p.matches("com.apple.security.root").count(), 1);
        assert!(uuid(b"a").len() == 36 && uuid(b"a") != uuid(b"b"));
    }
}
