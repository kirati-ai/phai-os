//! Phai's icons in the pages (docs/icons.md, blueprint 2.7 "Phai Server uses the same set"): the
//! same `.svg` files as everywhere, put inside the HTML so they take the colour of the text around
//! them; nothing is fetched from outside. The favicon and the phone's home-screen icons are the mark
//! (assets/mark/phai-os-mark.svg, no background), drawn to PNG by `phai-icon`.

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        /// (name, 24-unit file, 16 px file)
        const FILES: &[(&str, &str, &str)] = &[$(($name, include_str!(concat!("../../../assets/icons/", $name, ".svg")), include_str!(concat!("../../../assets/icons/16/", $name, ".svg")))),*];
    };
}

files!("ok", "warning", "error", "disk", "memory", "network", "clock", "install", "backup", "restore", "update", "settings", "user", "key", "office", "power", "restart", "yes", "cancel", "close", "back", "search", "add", "delete", "edit", "menu", "help", "folder");

pub const FAVICON_SVG: &str = include_str!("../../../assets/mark/phai-os-mark.svg");

/// The icon `name` as inline SVG, `px` pixels square (the 16 px file at 16 and below), hidden from
/// screen readers because a Thai word always stands beside it.
pub fn icon(name: &str, px: u32) -> String {
    let Some((_, big, small)) = FILES.iter().find(|(n, _, _)| *n == name) else { return String::new() };
    let text = if px <= 16 { small } else { big };
    text.replacen("<svg ", &format!("<svg class=\"i\" width=\"{px}\" height=\"{px}\" aria-hidden=\"true\" focusable=\"false\" "), 1).replace('\n', "")
}

/// The favicon as PNG at `px`, drawn once per size.
pub fn favicon_png(px: usize) -> Vec<u8> {
    static CACHE: std::sync::Mutex<Vec<(usize, Vec<u8>)>> = std::sync::Mutex::new(Vec::new());
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, p)) = c.iter().find(|(s, _)| *s == px) {
        return p.clone();
    }
    let png = match phai_icon::read(FAVICON_SVG, phai_icon::Kind::Mark) {
        Ok(i) => phai_image::png::encode(&phai_icon::draw::draw(&i, px, px, (255, 255, 255))),
        Err(_) => Vec::new(),
    };
    c.push((px, png.clone()));
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_inline() {
        let s = icon("ok", 24);
        assert!(s.starts_with("<svg class=\"i\" width=\"24\" height=\"24\" aria-hidden=\"true\""));
        assert!(s.contains("stroke=\"currentColor\"") && !s.contains('\n'));
        assert!(icon("ok", 16).contains("viewBox=\"0 0 16 16\""));
        assert_eq!(icon("nothing", 24), "");
        for (n, big, small) in FILES {
            assert!(phai_icon::read(big, phai_icon::Kind::Icon).is_ok() && phai_icon::read(small, phai_icon::Kind::Icon).is_ok(), "{n}");
        }
    }

    #[test]
    fn the_favicon_as_png() {
        let p = favicon_png(32);
        assert!(p.starts_with(b"\x89PNG"));
        assert_eq!(&p[16..24], &[0, 0, 0, 32, 0, 0, 0, 32]);
        assert_eq!(favicon_png(32), p, "drawn once, the same after");
    }
}
