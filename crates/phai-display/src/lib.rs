//! Phai's display server (desktop/docs/plan.md stages 2, 3 and 6): the screen through the kernel
//! (phai-drm), windows of Wayland programs (phai-wayland), keyboards and mice (phai-input), Thai
//! text (phai-font), drawn by the CPU in Phai's water-drop glass over a bamboo grove.

pub mod account;
pub mod bamboo;
pub mod lake;
/// The same picture on a second screen of another size.
pub mod mirror;
pub mod scenes;
pub mod behind;
pub mod boot;
pub mod bt;
pub mod xwayland;
/// A desktop over two screens.
pub mod wide;
pub mod boot_ui;
pub mod canvas;
pub mod control_panel;
pub mod control_panel_ui;
pub mod cursor;
pub mod desktop;
pub mod desktop_ui;
pub mod dock;
pub mod dock_ui;
pub mod drives;
pub mod login;
pub mod login_ui;
pub mod login_wifi;
pub mod login_wifi_ui;
pub mod notice;
pub mod order;
pub mod notice_ui;
pub mod update_card;
pub mod update_card_ui;
pub mod power_ask;
pub mod power_ask_ui;
pub mod secure;
pub mod secure_ui;
pub mod phai_menu;
pub mod gtk_look;
pub mod personalize;
pub mod places;
pub mod hover;
pub mod installed;
pub mod power;
pub mod programs;
pub mod programs_ui;
pub mod bell;
pub mod bell_day;
pub mod bell_day_ui;
pub mod bell_row;
pub mod bell_row_ui;
pub mod bell_ui;
pub mod quick;
pub mod quick_ui;
pub mod removing;
pub mod server;
pub mod server_manager;
pub mod server_manager_ui;
/// ให้คนอื่นเข้ามาช่วยเครื่องนี้: the screen to รีโมทไผ่'s agent, its mouse and keys in (docs/share.md).
pub mod share;
pub mod helper_ask;
pub mod helper_ask_ui;
pub mod record;
pub mod record_mark;
pub mod record_mark_ui;
pub mod share_bar;
pub mod share_bar_ui;
pub mod ssh_page;
pub mod confirm;
pub mod setup;
pub mod setup_disk;
pub mod setup_disk_ui;
pub mod setup_end;
pub mod setup_end_ui;
pub mod setup_address;
pub mod setup_address_ui;
pub mod setup_net;
pub mod setup_net_ui;
pub mod setup_zone;
pub mod setup_zone_ui;
pub mod setup_machine;
pub mod setup_machine_ui;
pub mod unlock;
pub mod unlock_ui;
pub mod setup_person;
pub mod setup_recovery;
pub mod setup_recovery_ui;
pub mod setup_second;
pub mod setup_two_step;
pub mod setup_two_step_ui;
pub mod setup_person_ui;
pub mod setup_progress;
pub mod setup_progress_ui;
pub mod shell;
pub mod about;
pub mod about_ui;
pub mod showcase;
pub mod showcase_ui;
pub mod snap;
pub mod snap_target;
pub mod snap_target_ui;
pub mod switcher;
pub mod switcher_ui;
pub mod tips;
pub mod toast;
pub mod toast_ui;
pub mod sound;
/// The sound cards' mixers unmuted at 0 dB (alsactl init's work, Phai's own).
pub mod media_keys;
pub mod mixer;
pub mod mouse;
pub mod spring;
pub mod sudo;
pub mod sudo_ui;
pub mod topbar;
pub mod topbar_ui;

use phai_font::Font;
use shell::{Icons, Look};

pub const NOTO: &[u8] = include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf");
pub const NOTO_BOLD: &[u8] = include_bytes!("../../../assets/fonts/NotoSansThai-Bold.ttf");
pub const PLEX: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSansThai-Latin-Regular.ttf");
pub const PLEX_BOLD: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSansThai-Latin-SemiBold.ttf");
/// The signs neither Noto Sans Thai nor Plex's Latin part has (√ π ⁿ ⁰-⁹, a calculator's keys):
/// Sarabun (Google's Thai fonts, OFL, assets/fonts/google-thai), asked last.
pub const SIGNS: &[u8] = include_bytes!("../../../assets/fonts/google-thai/sarabun/Sarabun-Regular.ttf");
pub const SIGNS_BOLD: &[u8] = include_bytes!("../../../assets/fonts/google-thai/sarabun/Sarabun-SemiBold.ttf");

const ICONS: [(&str, &str); 97] = [
    ("wifi", include_str!("../../../assets/icons/wifi.svg")),
    ("bluetooth", include_str!("../../../assets/icons/bluetooth.svg")),
    // บลูทูธ's devices (2026-12-11)
    ("keyboard", include_str!("../../../assets/icons/keyboard.svg")),
    ("mouse", include_str!("../../../assets/icons/mouse.svg")),
    ("headphones", include_str!("../../../assets/icons/headphones.svg")),
    ("phone", include_str!("../../../assets/icons/phone.svg")),
    ("gamepad", include_str!("../../../assets/icons/gamepad.svg")),
    ("printer", include_str!("../../../assets/icons/printer.svg")),
    // เพลงไผ่'s (phai-music, 2026-12-11)
    ("play", include_str!("../../../assets/icons/play.svg")),
    ("pause", include_str!("../../../assets/icons/pause.svg")),
    // วิดีโอไผ่'s (phai-player, 2026-12-12)
    ("stop", include_str!("../../../assets/icons/stop.svg")),
    ("back-10", include_str!("../../../assets/icons/back-10.svg")),
    ("ahead-10", include_str!("../../../assets/icons/ahead-10.svg")),
    ("fullscreen", include_str!("../../../assets/icons/fullscreen.svg")),
    ("fullscreen-exit", include_str!("../../../assets/icons/fullscreen-exit.svg")),
    ("subtitles", include_str!("../../../assets/icons/subtitles.svg")),
    ("video", include_str!("../../../assets/icons/video.svg")),
    ("prev", include_str!("../../../assets/icons/prev.svg")),
    ("next", include_str!("../../../assets/icons/next.svg")),
    ("shuffle", include_str!("../../../assets/icons/shuffle.svg")),
    ("repeat", include_str!("../../../assets/icons/repeat.svg")),
    ("repeat-one", include_str!("../../../assets/icons/repeat-one.svg")),
    ("music", include_str!("../../../assets/icons/music.svg")),
    ("album", include_str!("../../../assets/icons/album.svg")),
    ("playlist", include_str!("../../../assets/icons/playlist.svg")),
    ("brightness", include_str!("../../../assets/icons/brightness.svg")),
    ("night", include_str!("../../../assets/icons/night.svg")),
    ("airplane", include_str!("../../../assets/icons/airplane.svg")),
    ("saver", include_str!("../../../assets/icons/saver.svg")),

    ("eye", include_str!("../../../assets/icons/eye.svg")),
    ("eye-off", include_str!("../../../assets/icons/eye-off.svg")),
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
    ("font", include_str!("../../../assets/icons/font.svg")),
    ("office", include_str!("../../../assets/icons/office.svg")),
    ("restore", include_str!("../../../assets/icons/restore.svg")),
    ("help", include_str!("../../../assets/icons/help.svg")),
    ("power", include_str!("../../../assets/icons/power.svg")),
    ("search", include_str!("../../../assets/icons/search.svg")),
    ("settings", include_str!("../../../assets/icons/settings.svg")),
    ("clock", include_str!("../../../assets/icons/clock.svg")),
    ("user", include_str!("../../../assets/icons/user.svg")),
    ("people", include_str!("../../../assets/icons/people.svg")),
    ("lock", include_str!("../../../assets/icons/lock.svg")),
    ("bell", include_str!("../../../assets/icons/bell.svg")),
    ("shield", include_str!("../../../assets/icons/shield.svg")),
    ("gear", include_str!("../../../assets/icons/gear.svg")),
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
    // phai-files' (2026-12-07)
    ("up", include_str!("../../../assets/icons/up.svg")),
    ("cut", include_str!("../../../assets/icons/cut.svg")),
    ("copy", include_str!("../../../assets/icons/copy.svg")),
    ("paste", include_str!("../../../assets/icons/paste.svg")),
    ("rename", include_str!("../../../assets/icons/rename.svg")),
    ("share", include_str!("../../../assets/icons/share.svg")),
    ("sort", include_str!("../../../assets/icons/sort.svg")),
    ("view", include_str!("../../../assets/icons/view.svg")),
    ("pane", include_str!("../../../assets/icons/pane.svg")),
    ("home", include_str!("../../../assets/icons/home.svg")),
    ("pin", include_str!("../../../assets/icons/pin.svg")),
    ("usb", include_str!("../../../assets/icons/usb.svg")),
    ("eject", include_str!("../../../assets/icons/eject.svg")),
    ("folder", include_str!("../../../assets/icons/folder.svg")),
    ("file", include_str!("../../../assets/icons/file.svg")),
    ("grid", include_str!("../../../assets/icons/grid.svg")),
    ("list", include_str!("../../../assets/icons/list.svg")),
    ("more", include_str!("../../../assets/icons/more.svg")),
];
/// Phai's mark inside the system ("mark"): flat, sharp when small.
const MARK: &str = include_str!("../../../assets/mark/phai-os-mark.svg");
/// Phai's logo with light and shade ("logo"): setup, start-up, unlocking and login (the owner, 2026-12-28).
const LOGO: &str = include_str!("../../../assets/mark/phai-os-logo.svg");

/// The program icons in colour (assets/apps): one set for Phai Desktop and Phai Server (the owner,
/// 2026-12-12; docs/programs.md). The `*-logo.svg` ones come from the Phai family (a program's own
/// logo, Studio's ribbon icons) and are read as logos (gradients), the rest as marks.
const APP_SVGS: [(&str, &str); 41] = [
    ("files", include_str!("../../../assets/apps/files.svg")),
    ("photos", include_str!("../../../assets/apps/photos.svg")),
    ("media", include_str!("../../../assets/apps/media.svg")),
    ("calc", include_str!("../../../assets/apps/calc.svg")),
    ("universal", include_str!("../../../assets/apps/universal.svg")),
    ("security", include_str!("../../../assets/apps/security.svg")),
    ("fonts", include_str!("../../../assets/apps/fonts.svg")),
    ("text", include_str!("../../../assets/apps/text.svg")),
    ("office", include_str!("../../../assets/apps/office.svg")),
    ("doc", include_str!("../../../assets/apps/doc.svg")),
    ("sheet", include_str!("../../../assets/apps/sheet.svg")),
    ("slides", include_str!("../../../assets/apps/slides.svg")),
    ("terminal", include_str!("../../../assets/apps/terminal.svg")),
    ("server", include_str!("../../../assets/apps/server.svg")),
    ("services", include_str!("../../../assets/apps/services.svg")),
    ("web", include_str!("../../../assets/apps/web.svg")),
    ("mail", include_str!("../../../assets/apps/mail.svg")),
    ("window", include_str!("../../../assets/apps/window.svg")),
    ("settings", include_str!("../../../assets/apps/settings.svg")),
    ("install", include_str!("../../../assets/apps/install.svg")),
    // drawn 2026-12-12 for what the family had no icon of
    ("music", include_str!("../../../assets/apps/music.svg")),
    ("center", include_str!("../../../assets/apps/center.svg")),
    ("dhcp", include_str!("../../../assets/apps/dhcp.svg")),
    ("dns", include_str!("../../../assets/apps/dns.svg")),
    ("net", include_str!("../../../assets/apps/net.svg")),
    // drawn 2026-12-16: a wall with one opening
    ("fw", include_str!("../../../assets/apps/fw.svg")),
    ("clock", include_str!("../../../assets/apps/clock.svg")),
    ("ssh", include_str!("../../../assets/apps/ssh.svg")),
    ("cron", include_str!("../../../assets/apps/cron.svg")),
    ("dir", include_str!("../../../assets/apps/dir.svg")),
    ("vpn", include_str!("../../../assets/apps/vpn.svg")),
    // the family's own (docs/programs.md): สะพานไผ่'s and phai-sql's marks, Studio's ribbon icons
    ("saphan", include_str!("../../../assets/apps/saphan-logo.svg")),
    ("sql", include_str!("../../../assets/apps/sql-logo.svg")),
    ("guide", include_str!("../../../assets/apps/guide-logo.svg")),
    ("screenshot", include_str!("../../../assets/apps/screenshot-logo.svg")),
    ("capture", include_str!("../../../assets/apps/capture.svg")),
    ("users", include_str!("../../../assets/apps/users-logo.svg")),
    ("print", include_str!("../../../assets/apps/print-logo.svg")),
    ("cert", include_str!("../../../assets/apps/cert-logo.svg")),
    // รีโมทไผ่'s mark (phai-browser assets/family/phai-desk.svg), for ศูนย์รีโมทไผ่ on the Server (2026-12-21)
    ("desk", include_str!("../../../assets/apps/desk-logo.svg")),
    // กุญแจ SSH ไผ่ (phai-keys, 2026-12-15)
    ("keys", include_str!("../../../assets/apps/keys.svg")),
];

/// Files' and places' colour icons (assets/files): a page with its kind's badge, the side's
/// green folders (phai-files, 2026-12-07; the owner: "ให้แสดง icon ของ ไฟล์นามสกุลนั้นๆ ด้วย",
/// "folder ด้านซ้ายมือ ใช้ icon สีเขียว ด้วย").
const FILE_SVGS: [(&str, &str); 28] = [
    ("file-audio", include_str!("../../../assets/files/file-audio.svg")),
    ("file-blank", include_str!("../../../assets/files/file-blank.svg")),
    ("file-code", include_str!("../../../assets/files/file-code.svg")),
    ("file-font", include_str!("../../../assets/files/file-font.svg")),
    ("file-disc", include_str!("../../../assets/files/file-disc.svg")),
    ("file-doc", include_str!("../../../assets/files/file-doc.svg")),
    ("file-exe", include_str!("../../../assets/files/file-exe.svg")),
    ("file-image", include_str!("../../../assets/files/file-image.svg")),
    ("file-pdf", include_str!("../../../assets/files/file-pdf.svg")),
    ("file-sheet", include_str!("../../../assets/files/file-sheet.svg")),
    ("file-slides", include_str!("../../../assets/files/file-slides.svg")),
    ("file-text", include_str!("../../../assets/files/file-text.svg")),
    ("file-video", include_str!("../../../assets/files/file-video.svg")),
    ("file-web", include_str!("../../../assets/files/file-web.svg")),
    ("file-zip", include_str!("../../../assets/files/file-zip.svg")),
    ("folder-desk", include_str!("../../../assets/files/folder-desk.svg")),
    ("folder-doc", include_str!("../../../assets/files/folder-doc.svg")),
    ("folder-down", include_str!("../../../assets/files/folder-down.svg")),
    ("folder-music", include_str!("../../../assets/files/folder-music.svg")),
    ("folder-photo", include_str!("../../../assets/files/folder-photo.svg")),
    ("folder-plain", include_str!("../../../assets/files/folder-plain.svg")),
    ("folder-video", include_str!("../../../assets/files/folder-video.svg")),
    ("place-disk", include_str!("../../../assets/files/place-disk.svg")),
    ("place-home", include_str!("../../../assets/files/place-home.svg")),
    // คนในเครื่อง and one person of the machine (docs/people-files.md 5, 2026-12-15)
    ("place-people", include_str!("../../../assets/files/place-people.svg")),
    ("place-person", include_str!("../../../assets/files/place-person.svg")),
    ("place-trash", include_str!("../../../assets/files/place-trash.svg")),
    ("place-usb", include_str!("../../../assets/files/place-usb.svg")),
];

/// A program's colour icon (or Phai's "mark" or "logo") at
/// `px`, premultiplied ARGB.
pub fn app_icon(name: &str, px: usize) -> Option<(Vec<u32>, usize, usize)> {
    if name.starts_with('/') {
        return file_icon(name, px);
    }
    if name.starts_with(installed::ICON) {
        return installed::icon(name, px);
    }
    let i = if name == "logo" {
        phai_icon::read(LOGO, phai_icon::Kind::Logo).ok()?
    } else {
        let svg = if name == "mark" { MARK } else { APP_SVGS.iter().chain(FILE_SVGS.iter()).find(|(n, _)| *n == name)?.1 };
        // a mark, or a logo with gradients (the family's `*-logo.svg`)
        phai_icon::read(svg, phai_icon::Kind::Mark).or_else(|_| phai_icon::read(svg, phai_icon::Kind::Logo)).ok()?
    };
    let img = phai_icon::draw::draw(&i, px, px, (255, 255, 255));
    Some((premultiplied(&img.rgba), px, px))
}

/// Phai's mark in its own colours at `px`, straight RGBA (the About window's).
pub fn logo_rgba(px: usize) -> Option<Vec<u8>> {
    let i = phai_icon::read(MARK, phai_icon::Kind::Mark).ok()?;
    Some(phai_icon::draw::draw(&i, px, px, (255, 255, 255)).rgba)
}

/// RGBA as premultiplied ARGB.
fn premultiplied(rgba: &[u8]) -> Vec<u32> {
    rgba.chunks_exact(4)
        .map(|p| {
            let a = p[3] as u32;
            let m = |c: u8| (c as u32 * a + 127) / 255;
            a << 24 | m(p[0]) << 16 | m(p[1]) << 8 | m(p[2])
        })
        .collect()
}

/// A Windows program's own icon (a PNG that `phai-win` saved from its .exe, by path), at `px`,
/// as it is: no water-drop glass (docs/blueprint.md 2.7), with Phai's "แอป Windows" icon small in
/// its lower right corner, the badge 2.9 asks for (it is a Windows program). Premultiplied ARGB.
pub fn file_icon(path: &str, px: usize) -> Option<(Vec<u32>, usize, usize)> {
    let img = phai_image::decode(&std::fs::read(path).ok()?).ok()?;
    if img.width == 0 || img.height == 0 || px == 0 {
        return None;
    }
    let mut out = scale_rgba(&img.rgba, img.width, img.height, px, px);
    let b = (px * 9 / 20).max(8);
    if let Some((badge, _, _)) = app_icon("window", b) {
        let (ox, oy) = (px - b, px - b);
        for y in 0..b {
            for x in 0..b {
                let s = badge[y * b + x];
                let sa = s >> 24;
                if sa == 0 {
                    continue;
                }
                let d = &mut out[(oy + y) * px + ox + x];
                // source over, both premultiplied
                let inv = 255 - sa;
                let ch = |sh: u32| ((s >> sh) & 255) + (((*d >> sh) & 255) * inv + 127) / 255;
                *d = ch(24).min(255) << 24 | ch(16).min(255) << 16 | ch(8).min(255) << 8 | ch(0).min(255);
            }
        }
    }
    Some((out, px, px))
}

/// RGBA (straight alpha) scaled to `w` x `h` by averaging the source pixels each one covers
/// (shrinking) or taking the nearest (growing), out as premultiplied ARGB.
fn scale_rgba(rgba: &[u8], sw: usize, sh: usize, w: usize, h: usize) -> Vec<u32> {
    let mut out = vec![0u32; w * h];
    for y in 0..h {
        let (y0, y1) = (y * sh / h, ((y + 1) * sh).div_ceil(h).max(y * sh / h + 1).min(sh));
        for x in 0..w {
            let (x0, x1) = (x * sw / w, ((x + 1) * sw).div_ceil(w).max(x * sw / w + 1).min(sw));
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = &rgba[(sy * sw + sx) * 4..(sy * sw + sx) * 4 + 4];
                    let pa = p[3] as u32;
                    r += p[0] as u32 * pa;
                    g += p[1] as u32 * pa;
                    b += p[2] as u32 * pa;
                    a += pa;
                    n += 1;
                }
            }
            if n == 0 {
                continue;
            }
            // premultiplied averages: sum(c * a) / (255 * n)
            let d = 255 * n;
            out[y * w + x] = (a / n) << 24 | ((r + d / 2) / d) << 16 | ((g + d / 2) / d) << 8 | (b + d / 2) / d;
        }
    }
    out
}

fn alpha(img: &phai_icon::draw::Image) -> Vec<u8> {
    img.rgba.chunks_exact(4).map(|p| p[3]).collect()
}

/// The icon [`icons_at`] keeps as `key` ("home" 24 px, "home-16", "mark" 32 px, "mark-40"...), drawn
/// on its own at `scale`, the same mask: a window that has not drawn every icon at its start
/// (phai-app's look, which took 1.5 s for them) draws each the first time it is asked for. None for
/// a name that is no icon, or a size past 512.
pub fn icon_keyed(key: &str, scale: f32) -> Option<(Vec<u8>, usize, usize)> {
    let known = |n: &str| n == "mark" || ICONS.iter().any(|(i, _)| *i == n);
    let (name, px) = if known(key) {
        (key, if key == "mark" { 32 } else { 24 })
    } else {
        let (name, size) = key.rsplit_once('-')?;
        let px: usize = size.parse().ok().filter(|p| (1..=512).contains(p))?;
        if !known(name) {
            return None;
        }
        (name, px)
    };
    let p = ((px as f32 * scale).round() as usize).clamp(1, 2048);
    icon_mask(name, p)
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
    icons_at(1.0)
}

/// The icons drawn at `scale` (physical pixels per logical one): "home-16" at 2 is 32 pixels
/// drawn from the SVG, never 16 enlarged.
pub fn icons_at(scale: f32) -> Icons {
    let mut m = Icons::new();
    let mut put = |key: String, i: &phai_icon::Icon, px: u32| {
        let p = (px as f32 * scale).round() as usize;
        m.insert(key, (alpha(&phai_icon::draw::draw(i, p, p, (255, 255, 255))), p, p));
    };
    for (name, svg) in ICONS {
        if let Ok(i) = phai_icon::read(svg, phai_icon::Kind::Icon) {
            put(name.into(), &i, 24);
            put(format!("{name}-16"), &i, 16);
            put(format!("{name}-32"), &i, 32);
            put(format!("{name}-40"), &i, 40);
        }
    }
    if let Ok(i) = phai_icon::read(MARK, phai_icon::Kind::Mark) {
        put("mark".into(), &i, 32);
        put("mark-40".into(), &i, 40);
        put("mark-32".into(), &i, 32);
        put("mark-18".into(), &i, 18);
    }
    m
}

/// The boot screen's ground, design C (the owner's choice, 2026-12-05): the desktop's own wallpaper (the
/// bamboo grove, as on the CD), frosted and darkened. Made fast for the boot: it is drawn at a quarter of the size, blurred there,
/// then enlarged smoothly (a blur loses nothing by it). The same for phai-splash and phai-display,
/// so the fade from one to the other has no step.
pub fn boot_ground(w: usize, h: usize) -> Vec<u32> {
    let (qw, qh) = ((w / 4).max(2), (h / 4).max(2));
    let wall = bamboo::grove(qw, qh, 0x5EED_0B5);
    let small = canvas::blur(&wall, qw, qh, 4);
    let mut out = vec![0u32; w * h];
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * qh as f32 / h as f32 - 0.5).clamp(0.0, (qh - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(qh - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) * qw as f32 / w as f32 - 0.5).clamp(0.0, (qw - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(qw - 1);
            let ch = |s: u32| {
                let g = |i: usize| ((small[i] >> s) & 0xFF) as f32;
                let top = g(y0 * qw + x0) * (1.0 - tx) + g(y0 * qw + x1) * tx;
                let bot = g(y1 * qw + x0) * (1.0 - tx) + g(y1 * qw + x1) * tx;
                // darkened to 55 %, so the mark and the bar stand out
                (((top * (1.0 - ty) + bot * ty) * 0.55) as u32).min(255) << s
            };
            out[y * w + x] = 0xFF00_0000 | ch(16) | ch(8) | ch(0);
        }
    }
    out
}

/// What the boot screen draws with: the fonts and the given wallpaper (its ground serves as both),
/// no icon masks (the mark is drawn in colour, on its own): for phai-splash, which must show its
/// first picture quickly.
pub fn look_with(scale: f32, wallpaper: Vec<u32>, frosted: Vec<u32>) -> Look {
    let f = |b: &[u8]| Font::parse(b.to_vec()).expect("a built-in font");
    Look { behind: Default::default(), sheet: None, apps: Default::default(), regular: vec![f(NOTO), f(PLEX), f(SIGNS)], bold: vec![f(NOTO_BOLD), f(PLEX_BOLD), f(SIGNS_BOLD)], cache: Default::default(), cache_bold: Default::default(), icons: Default::default(), wallpaper: wallpaper.into(), frosted: frosted.into(), layouts: Default::default(), words: None, scale, faces: Default::default() }
}

/// Everything to draw with, for a screen of `w` x `h`.
/// The person's wallpaper drawn for a `w` x `h` screen, and the same blurred for the glass (again when
/// the screen changes size).
pub fn wallpaper(w: usize, h: usize) -> (std::sync::Arc<Vec<u32>>, Vec<u32>) {
    // the person's look (แผงควบคุม › ปรับแต่ง): the grove in its colour, a picture or a plain colour
    let wallpaper = personalize::wall(w, h);
    let blurred = canvas::blur(&wallpaper, w, h, 14);
    // the frost is the blur with a little (40 of 256) of the sharp grove in it, so the bamboo keeps
    // its grain; mixed here once, not from what is on the screen, so a window behind a see-through
    // one never shows through it, only the bamboo (desktop/docs/look2.md, ข้อ 47)
    // on every core, in bands
    let mut frosted = blurred;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    let band = frosted.len().div_ceil(cores).max(1);
    std::thread::scope(|sc| {
        for (f, p) in frosted.chunks_mut(band).zip(wallpaper.chunks(band)) {
            sc.spawn(move || {
                for (f, &p) in f.iter_mut().zip(p) {
                    let ch = |sh: u32| ((((p >> sh) & 0xFF) * 40 + ((*f >> sh) & 0xFF) * 216) >> 8) << sh;
                    *f = 0xFF00_0000 | ch(16) | ch(8) | ch(0);
                }
            });
        }
    });
    (wallpaper, frosted)
}

pub fn look(w: usize, h: usize) -> Look {
    look_scaled(w, h, 1.0)
}

/// Everything to draw with, for a screen of `w` x `h` physical pixels shown at `scale`
/// (desktop/docs/scaling.md): the wallpaper at the physical size, the icons drawn at it.
pub fn look_scaled(w: usize, h: usize, scale: f32) -> Look {
    let f = |b: &[u8]| Font::parse(b.to_vec()).expect("a built-in font");
    let (wallpaper, frosted) = wallpaper(w, h);
    Look { behind: Default::default(), sheet: None, apps: Default::default(), regular: vec![f(NOTO), f(PLEX), f(SIGNS)], bold: vec![f(NOTO_BOLD), f(PLEX_BOLD), f(SIGNS_BOLD)], cache: Default::default(), cache_bold: Default::default(), icons: icons_at(scale), wallpaper: wallpaper.into(), frosted: frosted.into(), layouts: Default::default(), words: None, scale, faces: Default::default() }
}

#[cfg(test)]
mod file_icon_tests {
    /// Every program icon of the one set (assets/apps, docs/programs.md) is read, marks and the
    /// family's logos alike, and draws something at 16 px and at 96 (200 % of 48); every program of
    /// both editions whose icon the set has is drawn in colour, never by a line icon of the same name.
    #[test]
    fn every_program_icon_of_the_one_set_draws() {
        for (name, _) in super::APP_SVGS {
            for px in [16, 48, 96] {
                let (img, w, h) = super::app_icon(name, px).unwrap_or_else(|| panic!("{name} is not read"));
                assert_eq!((w, h), (px, px));
                let solid = img.iter().filter(|p| *p >> 24 > 200).count();
                // 5 %: สะพานไผ่'s mark is a thin ring and bridge (18 solid pixels of 256 at 16 px)
                assert!(solid * 20 > px * px, "{name} at {px}: {solid} solid pixels");
            }
        }
        let has = |n: &str| super::APP_SVGS.iter().any(|(a, _)| *a == n);
        for a in crate::shell::APPS.iter().chain(crate::shell::SERVER_APPS.iter()) {
            if a.cmd.starts_with("phai-") || ["settings", "server-manager", "screenshot", "record", "setup", "users", "wine winefile"].contains(&a.cmd) {
                assert!(has(a.icon), "{} ({}) has no colour icon: {}", a.th, a.cmd, a.icon);
            }
        }
    }

    /// An icon drawn on its own when first asked for is the very mask the whole set has under its
    /// name (phai-app's windows no longer draw every icon at their start); a name that is no icon,
    /// or an odd size, is none.
    #[test]
    fn an_icon_drawn_when_first_wanted_is_the_one_of_the_set() {
        for scale in [1.0, 1.5] {
            let all = super::icons_at(scale);
            let mut keys: Vec<&String> = all.keys().collect();
            keys.sort();
            assert!(keys.len() > 40);
            for k in keys.iter().step_by(5).chain(keys.iter().filter(|k| k.starts_with("mark"))) {
                assert_eq!(super::icon_keyed(k, scale).as_ref(), all.get(*k), "{k} at {scale}");
            }
        }
        for odd in ["", "-", "nothing", "nothing-16", "home-", "home-x", "home-0", "home-99999", "home--16", "-16"] {
            assert!(super::icon_keyed(odd, 1.0).is_none(), "{odd:?}");
        }
        assert_eq!(super::icon_keyed("home-20", 2.0).map(|m| (m.1, m.2)), Some((40, 40)), "a size the set has not");
    }

    /// A Windows program's own icon in the menu: its picture, scaled, with the "แอป Windows"
    /// badge in the lower right corner and nowhere else.
    #[test]
    fn a_windows_program_s_own_icon_with_its_badge() {
        let rgba: Vec<u8> = std::iter::repeat([220u8, 30, 30, 255]).take(32 * 32).flatten().collect();
        let png = phai_image::png::encode(&phai_icon::draw::Image { width: 32, height: 32, rgba });
        let path = std::env::temp_dir().join(format!("phai-display-icon-{}.png", std::process::id()));
        std::fs::write(&path, png).unwrap();
        let (img, w, h) = super::file_icon(&path.to_string_lossy(), 40).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!((w, h), (40, 40));
        assert_eq!(img[0], 0xFFDC1E1E, "the top left is the program's own red");
        assert_eq!(img[10 * 40 + 10], 0xFFDC1E1E);
        let corner: Vec<u32> = (22..40).flat_map(|y| (22..40).map(move |x| (x, y))).map(|(x, y)| img[y * 40 + x]).collect();
        assert!(corner.iter().filter(|p| **p != 0xFFDC1E1E).count() > corner.len() / 3, "the badge covers the corner");
        assert!(super::file_icon("/nowhere/icon.png", 20).is_none());
    }
}


#[cfg(test)]
mod theme_switch_tests {
    use phai_surface::look::Tint;

    /// A theme switch lays the colour over the grove kept: the very pixels of the grove made in that
    /// colour, and quickly (the owner, 2026-12-12: "สลับ theme ช้า": 2.2 to 3.6 s on QEMU at 2400 x
    /// 1430, the screen still meanwhile).
    #[test]
    fn a_theme_switch_is_the_grove_kept_in_the_new_colour() {
        let (w, h) = (640, 400);
        for tint in [Tint::NONE, Tint::new(200.0, 0.8, false), Tint::new(20.0, 0.7, true)] {
            let made = crate::bamboo::Grove::new_tinted(w, h, 0x5EED_0B5, tint).still();
            assert!(made == crate::bamboo::grove_in(w, h, 0x5EED_0B5, tint), "{tint:?}");
        }
        // how quick it is is measured, not asserted (other tests share the cores): at 2400 x 1430 in a
        // release build the grove took 1525 ms to make, a switch after it 117-135 ms (2080 ms before)
    }
}
