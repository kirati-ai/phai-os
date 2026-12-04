//! Phai's display server (desktop/docs/plan.md stages 2, 3 and 6): the screen through the kernel
//! (phai-drm), windows of Wayland programs (phai-wayland), keyboards and mice (phai-input), Thai
//! text (phai-font), drawn by the CPU in Phai's water-drop glass over a bamboo grove.

pub mod account;
pub mod bamboo;
pub mod canvas;
pub mod drives;
pub mod server;
pub mod server_manager;
pub mod server_manager_ui;
pub mod shell;
pub mod sound;
pub mod spring;

use phai_font::Font;
use shell::{Icons, Look};

pub const NOTO: &[u8] = include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf");
pub const NOTO_BOLD: &[u8] = include_bytes!("../../../assets/fonts/NotoSansThai-Bold.ttf");
pub const PLEX: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSansThai-Latin-Regular.ttf");
pub const PLEX_BOLD: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSansThai-Latin-SemiBold.ttf");

const ICONS: [(&str, &str); 42] = [
    ("web", include_str!("../../../assets/icons/web.svg")),
    ("mail", include_str!("../../../assets/icons/mail.svg")),
    ("window", include_str!("../../../assets/icons/window.svg")),
    ("memory", include_str!("../../../assets/icons/memory.svg")),
    ("backup", include_str!("../../../assets/icons/backup.svg")),
    ("update", include_str!("../../../assets/icons/update.svg")),
    ("key", include_str!("../../../assets/icons/key.svg")),
    ("restart", include_str!("../../../assets/icons/restart.svg")),
    ("install", include_str!("../../../assets/icons/install.svg")),
    ("disk", include_str!("../../../assets/icons/disk.svg")),
    ("ok", include_str!("../../../assets/icons/ok.svg")),
    ("error", include_str!("../../../assets/icons/error.svg")),
    ("menu", include_str!("../../../assets/icons/menu.svg")),
    ("add", include_str!("../../../assets/icons/add.svg")),
    ("network", include_str!("../../../assets/icons/network.svg")),
    ("edit", include_str!("../../../assets/icons/edit.svg")),
    ("office", include_str!("../../../assets/icons/office.svg")),
    ("restore", include_str!("../../../assets/icons/restore.svg")),
    ("help", include_str!("../../../assets/icons/help.svg")),
    ("power", include_str!("../../../assets/icons/power.svg")),
    ("search", include_str!("../../../assets/icons/search.svg")),
    ("settings", include_str!("../../../assets/icons/settings.svg")),
    ("clock", include_str!("../../../assets/icons/clock.svg")),
    ("user", include_str!("../../../assets/icons/user.svg")),
    ("sound", include_str!("../../../assets/icons/sound.svg")),
    ("mute", include_str!("../../../assets/icons/mute.svg")),
    ("battery", include_str!("../../../assets/icons/battery.svg")),
    ("lang-th", include_str!("../../../assets/icons/lang-th.svg")),
    ("lang-en", include_str!("../../../assets/icons/lang-en.svg")),
    ("sound-0", include_str!("../../../assets/icons/sound-0.svg")),
    ("sound-1", include_str!("../../../assets/icons/sound-1.svg")),
    ("sound-3", include_str!("../../../assets/icons/sound-3.svg")),
    ("battery-charge", include_str!("../../../assets/icons/battery-charge.svg")),
    ("battery-low", include_str!("../../../assets/icons/battery-low.svg")),
    ("back", include_str!("../../../assets/icons/back.svg")),
    ("forward", include_str!("../../../assets/icons/forward.svg")),
    ("bookmark", include_str!("../../../assets/icons/bookmark.svg")),
    ("cancel", include_str!("../../../assets/icons/cancel.svg")),
    ("close", include_str!("../../../assets/icons/close.svg")),
    ("delete", include_str!("../../../assets/icons/delete.svg")),
    ("warning", include_str!("../../../assets/icons/warning.svg")),
    ("yes", include_str!("../../../assets/icons/yes.svg")),
];
const MARK: &str = include_str!("../../../assets/mark/bamboo.svg");

/// The program icons in colour (assets/apps).
const APP_SVGS: [(&str, &str); 16] = [
    ("files", include_str!("../../../assets/apps/files.svg")),
    ("photos", include_str!("../../../assets/apps/photos.svg")),
    ("media", include_str!("../../../assets/apps/media.svg")),
    ("calc", include_str!("../../../assets/apps/calc.svg")),
    ("text", include_str!("../../../assets/apps/text.svg")),
    ("office", include_str!("../../../assets/apps/office.svg")),
    ("doc", include_str!("../../../assets/apps/doc.svg")),
    ("sheet", include_str!("../../../assets/apps/sheet.svg")),
    ("slides", include_str!("../../../assets/apps/slides.svg")),
    ("terminal", include_str!("../../../assets/apps/terminal.svg")),
    ("server", include_str!("../../../assets/apps/server.svg")),
    ("web", include_str!("../../../assets/apps/web.svg")),
    ("mail", include_str!("../../../assets/apps/mail.svg")),
    ("window", include_str!("../../../assets/apps/window.svg")),
    ("settings", include_str!("../../../assets/apps/settings.svg")),
    ("install", include_str!("../../../assets/apps/install.svg")),
];

/// A program's colour icon (or the bamboo mark, "mark") at `px`, premultiplied ARGB.
pub fn app_icon(name: &str, px: usize) -> Option<(Vec<u32>, usize, usize)> {
    let svg = if name == "mark" { MARK } else { APP_SVGS.iter().find(|(n, _)| *n == name)?.1 };
    let i = phai_icon::read(svg, phai_icon::Kind::Mark).ok()?;
    let img = phai_icon::draw::draw(&i, px, px, (255, 255, 255));
    let out = img
        .rgba
        .chunks_exact(4)
        .map(|p| {
            let a = p[3] as u32;
            let m = |c: u8| (c as u32 * a + 127) / 255;
            a << 24 | m(p[0]) << 16 | m(p[1]) << 8 | m(p[2])
        })
        .collect();
    Some((out, px, px))
}

fn alpha(img: &phai_icon::draw::Image) -> Vec<u8> {
    img.rgba.chunks_exact(4).map(|p| p[3]).collect()
}

/// One of Phai's icons (or "mark") as a mask of `px` pixels, drawn when first wanted.
pub fn icon_mask(name: &str, px: usize) -> Option<(Vec<u8>, usize, usize)> {
    if name == "mark" {
        let i = phai_icon::read(MARK, phai_icon::Kind::Mark).ok()?;
        return Some((alpha(&phai_icon::draw::draw(&i, px, px, (255, 255, 255))), px, px));
    }
    let svg = ICONS.iter().find(|(n, _)| *n == name)?.1;
    let i = phai_icon::read(svg, phai_icon::Kind::Icon).ok()?;
    Some((alpha(&phai_icon::draw::draw(&i, px, px, (255, 255, 255))), px, px))
}

/// Phai's icons as masks: 24 px, the bamboo mark 32 px.
pub fn icons() -> Icons {
    let mut m = Icons::new();
    for (name, svg) in ICONS {
        if let Ok(i) = phai_icon::read(svg, phai_icon::Kind::Icon) {
            m.insert(name.into(), (alpha(&phai_icon::draw::draw(&i, 24, 24, (255, 255, 255))), 24, 24));
            m.insert(format!("{name}-16"), (alpha(&phai_icon::draw::draw(&i, 16, 16, (255, 255, 255))), 16, 16));
            m.insert(format!("{name}-32"), (alpha(&phai_icon::draw::draw(&i, 32, 32, (255, 255, 255))), 32, 32));
            m.insert(format!("{name}-40"), (alpha(&phai_icon::draw::draw(&i, 40, 40, (255, 255, 255))), 40, 40));
        }
    }
    if let Ok(i) = phai_icon::read(MARK, phai_icon::Kind::Mark) {
        m.insert("mark".into(), (alpha(&phai_icon::draw::draw(&i, 32, 32, (255, 255, 255))), 32, 32));
        m.insert("mark-40".into(), (alpha(&phai_icon::draw::draw(&i, 40, 40, (255, 255, 255))), 40, 40));
        m.insert("mark-32".into(), (alpha(&phai_icon::draw::draw(&i, 32, 32, (255, 255, 255))), 32, 32));
        m.insert("mark-18".into(), (alpha(&phai_icon::draw::draw(&i, 18, 18, (255, 255, 255))), 18, 18));
    }
    m
}

/// Everything to draw with, for a screen of `w` x `h`.
pub fn look(w: usize, h: usize) -> Look {
    let f = |b: &[u8]| Font::parse(b.to_vec()).expect("a built-in font");
    let wallpaper = bamboo::grove(w, h, 0x5EED_0B5);
    let frosted = canvas::blur(&wallpaper, w, h, 14);
    Look { apps: Default::default(), regular: vec![f(NOTO), f(PLEX)], bold: vec![f(NOTO_BOLD), f(PLEX_BOLD)], cache: Default::default(), cache_bold: Default::default(), icons: icons(), wallpaper, frosted, layouts: Default::default(), words: None }
}
