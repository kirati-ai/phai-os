//! ตั้งรหัส 6 หลัก (docs/decisions.md 2026-12-16): the page is the form two_step.phf, designed in Phai Studio, written as
//! plain HTML by phai_surface::html; this file fills it. An admin whose password was right and who has no code yet
//! scans the QR (an `otpauth://` address, /phai/two-step.svg, made for their session only) with the phone's
//! authenticator app, or types the secret shown under it, then the first code. The form itself is in two_step_ui.rs,
//! which Phai Studio writes from two_step.phf.

use crate::two_step_ui::FORM;
use phai_surface::html;

/// The `otpauth://` address an authenticator app reads (Key Uri Format): the machine and the person as its label,
/// the secret in base32, SHA-1, 6 digits, 30 s. Names are percent-encoded whole (Thai, spaces, `:`).
pub fn uri(machine: &str, login: &str, secret: &[u8]) -> String {
    fn enc(s: &str) -> String {
        s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
    }
    let issuer = format!("Phai Server {machine}");
    format!("otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period=30", enc(&issuer), enc(login), phai_crypto::otp::base32(secret), enc(&issuer))
}

/// The secret as people type it: base32 in groups of four.
pub fn grouped(secret: &[u8]) -> String {
    let b = phai_crypto::otp::base32(secret);
    b.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

/// The page's body: the QR (its picture at `qr`), the secret, and what was wrong (`said`) on top.
pub fn body(secret: &[u8], qr: &str, said: Option<&str>) -> String {
    let mut live = FORM.live();
    live.set_text("qr", qr);
    live.set_text("secret", grouped(secret));
    if let Some(w) = said {
        live.hidden.remove("said");
        live.set_text("said", w);
    }
    html::page_with_icons(&FORM, &live, "/phai/two-step", &[], |n| crate::icons::icon(n, 20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_and_its_address() {
        let secret: Vec<u8> = (1..=20).collect();
        let u = uri("ไผ่-01", "somchai k", &secret);
        assert!(u.starts_with("otpauth://totp/Phai%20Server%20%E0%B9%84"), "{u}");
        assert!(u.contains(":somchai%20k?secret=") && u.contains("&digits=6&period=30"), "{u}");
        assert!(u.contains(&format!("secret={}&", phai_crypto::otp::base32(&secret))));
        let p = body(&secret, "/phai/two-step.svg", Some("รหัสไม่ถูก <ลอง>"));
        assert!(p.contains("src=\"/phai/two-step.svg\"") && p.contains("name=\"code\"") && p.contains("autocomplete=\"one-time-code\""), "{p}");
        assert!(p.contains(&grouped(&secret)) && p.contains("รหัสไม่ถูก &lt;ลอง&gt;") && !p.contains("<script"));
        assert_eq!(grouped(b"foobar"), "MZXW 6YTB OI");
    }
}
