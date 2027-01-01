//! Each program's own icon in โปรแกรมในเครื่อง, as the dock and its window show it (the owner, 2026-12-21: every row
//! had the same list icon): the picture its package installs (`/usr/share/icons/hicolor/256x256/apps/NAME.png`,
//! as Phai Studio, Phai DB Studio and Phai Desk bring), else its icon of the family's one set (assets/apps,
//! docs/programs.md), drawn here from the SVG.

use std::path::Path;

/// The family's colour icons the list uses, by name (assets/apps).
const SVGS: [(&str, &str); 39] = [
    ("files", include_str!("../../../assets/apps/files.svg")),
    ("text", include_str!("../../../assets/apps/text.svg")),
    ("photos", include_str!("../../../assets/apps/photos.svg")),
    ("music", include_str!("../../../assets/apps/music.svg")),
    ("media", include_str!("../../../assets/apps/media.svg")),
    ("calc", include_str!("../../../assets/apps/calc.svg")),
    ("fonts", include_str!("../../../assets/apps/fonts.svg")),
    ("guide", include_str!("../../../assets/apps/guide-logo.svg")),
    ("center", include_str!("../../../assets/apps/center.svg")),
    ("universal", include_str!("../../../assets/apps/universal.svg")),
    ("users", include_str!("../../../assets/apps/users-logo.svg")),
    ("keys", include_str!("../../../assets/apps/keys.svg")),
    ("window", include_str!("../../../assets/apps/window.svg")),
    ("server", include_str!("../../../assets/apps/server.svg")),
    ("dir", include_str!("../../../assets/apps/dir.svg")),
    ("print", include_str!("../../../assets/apps/print-logo.svg")),
    ("web", include_str!("../../../assets/apps/web.svg")),
    ("terminal", include_str!("../../../assets/apps/terminal.svg")),
    ("sql", include_str!("../../../assets/apps/sql-logo.svg")),
    ("mail", include_str!("../../../assets/apps/mail.svg")),
    ("desk", include_str!("../../../assets/apps/desk-logo.svg")),
    ("dns", include_str!("../../../assets/apps/dns.svg")),
    ("dhcp", include_str!("../../../assets/apps/dhcp.svg")),
    ("vpn", include_str!("../../../assets/apps/vpn.svg")),
    ("fw", include_str!("../../../assets/apps/fw.svg")),
    ("ssh", include_str!("../../../assets/apps/ssh.svg")),
    ("net", include_str!("../../../assets/apps/net.svg")),
    ("settings", include_str!("../../../assets/apps/settings.svg")),
    ("clock", include_str!("../../../assets/apps/clock.svg")),
    ("install", include_str!("../../../assets/apps/install.svg")),
    ("cron", include_str!("../../../assets/apps/cron.svg")),
    ("security", include_str!("../../../assets/apps/security.svg")),
    ("stick", include_str!("../../../assets/apps/stick.svg")),
    ("boot", include_str!("../../../assets/apps/boot.svg")),
    ("bluetooth", include_str!("../../../assets/apps/bluetooth.svg")),
    ("wifi", include_str!("../../../assets/apps/wifi.svg")),
    ("sound", include_str!("../../../assets/apps/sound.svg")),
    ("update", include_str!("../../../assets/apps/update.svg")),
    ("commands", include_str!("../../../assets/apps/commands.svg")),
];

/// Each program's icon of the one set (the dock's and the program panel's where they have one).
pub const OF: [(&str, &str); 50] = [
    ("phai-display", "window"),
    ("phai-files", "files"),
    ("phai-notes", "text"),
    ("phai-view", "photos"),
    ("phai-music", "music"),
    ("phai-player", "media"),
    ("phai-calc", "calc"),
    ("phai-font-manager", "fonts"),
    ("phai-help", "guide"),
    ("phai-center", "center"),
    ("phai-universal", "universal"),
    ("phai-users", "users"),
    ("phai-keys", "keys"),
    ("phai-studio", "window"),
    ("phai-dbstudio", "sql"),
    ("phai-desk", "desk"),
    ("phai-browser", "web"),
    ("phai-win", "window"),
    ("phai-roles", "server"),
    ("phaid", "server"),
    ("phai-smb", "dir"),
    ("phai-print", "print"),
    ("phai-web", "web"),
    ("phs", "web"),
    ("cargo", "terminal"),
    ("phai-sql-server", "sql"),
    ("phai-mail-server", "mail"),
    ("phai-desk-relay", "desk"),
    ("phai-dns", "dns"),
    ("phai-dhcp", "dhcp"),
    ("phai-vpn", "vpn"),
    ("phai-fw", "fw"),
    ("phai-ssh", "ssh"),
    ("phai-wifi", "wifi"),
    ("phai-bluetooth", "bluetooth"),
    ("phai-sound", "sound"),
    ("phai-ntp", "clock"),
    ("phai-update", "update"),
    ("phai-cron", "cron"),
    ("phai-init", "boot"),
    ("phai-rc", "settings"),
    ("phai-initramfs", "boot"),
    ("phai-splash", "boot"),
    ("phai-luks", "keys"),
    ("phai-install", "install"),
    ("phai", "terminal"),
    ("phai-security-window", "security"),
    ("phai-security", "security"),
    ("phai-stickfs", "stick"),
    ("phai-tools", "commands"),
];

/// The icons' size drawn (the list shows them smaller; 64 stays sharp at 200 %).
pub const PX: usize = 64;
/// The most read of a package's picture.
const PNG_MAX: u64 = 4 * 1024 * 1024;

/// The icon of the program `file` on the machine under `root`: (width, height, RGBA).
pub fn of(file: &str, root: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let png = root.join(format!("usr/share/icons/hicolor/256x256/apps/{file}.png"));
    if let Some(img) = std::fs::metadata(&png).ok().filter(|m| m.is_file() && m.len() <= PNG_MAX).and_then(|_| std::fs::read(&png).ok()).and_then(|b| phai_image::decode(&b).ok()) {
        if img.width > 0 && img.height > 0 {
            return Some((img.width, img.height, img.rgba));
        }
    }
    let name = OF.iter().find(|(f, _)| *f == file).map_or("window", |(_, n)| *n);
    family(name)
}

/// One of the family's icons drawn at [`PX`].
pub fn family(name: &str) -> Option<(usize, usize, Vec<u8>)> {
    let svg = SVGS.iter().find(|(n, _)| *n == name)?.1;
    let i = phai_icon::read(svg, phai_icon::Kind::Mark).or_else(|_| phai_icon::read(svg, phai_icon::Kind::Logo)).ok()?;
    let img = phai_icon::draw::draw(&i, PX, PX, (255, 255, 255));
    Some((PX, PX, img.rgba))
}
