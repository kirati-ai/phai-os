# Phai OS's programs: names and icons

Phai OS's programs, each with its Thai name, its English name and its icon (the owner, 2026-12-12).
Names follow D:\Project.Rust\phai-names.md: the Thai name says what the program does and ends in ไผ่,
and wherever a name is shown the Thai name comes first (`ไฟล์ไผ่ · Phai Files`).

## One set for Desktop and Server

**Phai Desktop and Phai Server share one set of program icons** (the owner, 2026-12-12: "ทั้ง desktop และ
server จะต้องมี เป็นชุดเดียวกันนะ"). A program has one icon in both editions; there is no Server look and
Desktop look of the same program. The set is `assets/apps/` (colour, 24-unit grid, docs/icons.md;
assets/apps/README.md), read by phai-display for the dock, the program panel and the menus of both editions.

**Use an icon that already exists** (the owner, 2026-12-12: "อะไรที่ มันมี icon แล้ว ก็ใช้ icon มันได้เลย"):
before drawing one, look in the Phai family: `assets/apps/`, `assets/mark/`, the family's logos
(phai-browser `assets/family/`, phai-sql `docs/brand/`, phai-suite `docs/logos/`) and Studio's colour icons
(phai-studio `crates/phai-surface/ribbon-icons/`). A program that has its own logo uses it. Only what has
nothing is drawn, in assets/apps's style.

## Programs with a window

Edition: D = Desktop, S = Server. Icon: where it is today; "draw" means nothing in the family fits yet.

| Thai · English | command | in place of | edition | icon |
|---|---|---|---|---|
| ไฟล์ไผ่ · Phai Files | `phai-files` | File Explorer, Thunar | D S | `assets/apps/files.svg` |
| สมุดจดไผ่ · Phai Notes | `phai-notes` | Notepad, Mousepad | D S | `assets/apps/text.svg` |
| เครื่องคิดเลขไผ่ · Phai Calculator | `phai-calc` | Calculator | D | `assets/apps/calc.svg` |
| ดูรูปไผ่ · Phai Photos | `phai-view` | Photos, Eye of GNOME | D | `assets/apps/photos.svg` |
| วิดีโอไผ่ · Phai Video | `phai-player` | mpv, Movies & TV | D | `assets/apps/media.svg` |
| เพลงไผ่ · Phai Music | `phai-music` | Groove, Rhythmbox | D | `assets/apps/music.svg` (drawn 2026-12-12) |
| ฟอนต์ไผ่ · Phai Fonts | `phai-font-manager` | Fonts | D | `assets/apps/fonts.svg` |
| คู่มือไผ่ · Phai Guide | `phai-help` | Help, Get Started | D | `assets/apps/guide-logo.svg` (Studio's `ribbon-icons/help.svg`) |
| ศูนย์โปรแกรมไผ่ · Phai Software | `phai-center` | Microsoft Store, GNOME Software | D | `assets/apps/center.svg` (drawn 2026-12-12) |
| ผู้ใช้ไผ่ · Phai Users | `phai-users` | User Accounts | D | `assets/apps/users-logo.svg` (Studio's `ribbon-icons/recipients.svg`) |
| สะพานไผ่ · Saphan Phai | `phai-win` | Wine | D | `assets/apps/saphan-logo.svg` (phai-browser `assets/family/saphan.svg`) |
| ตั้งค่าไผ่ · Phai Settings | `settings` (phai-display) | Control Panel, Settings | D S | `assets/apps/settings.svg` |
| จับภาพจอไผ่ · Phai Screenshot | `screenshot` (phai-display) | Snipping Tool | D | `assets/apps/screenshot-logo.svg` (Studio's `ribbon-icons/screenshot.svg`) |
| ติดตั้งไผ่ · Phai Setup | `setup` (phai-display) | Windows Setup, setup-alpine | D S | `assets/apps/install.svg` |
| เกี่ยวกับไผ่ · About Phai | `about` (phai-display) | winver | D S | `assets/mark/phai-os-logo.svg` (flat `bamboo.svg` below 40 px) |
| เทอร์มินัลไผ่ · Phai Terminal | `foot` today; Phai's own to come | Terminal | D S | `assets/apps/terminal.svg` |
| เบราว์เซอร์ไผ่ · Phai Browser | phai-browser | a web browser | D S | phai-browser `assets/phai-browser-logo.svg` |
| จัดการเซิร์ฟเวอร์ไผ่ · Phai Server Manager | `server-manager` (phai-display) | Server Manager | S | `assets/apps/server.svg` |
| แจกที่อยู่ไผ่ · Phai DHCP | `phai-roles dhcp` | DHCP Manager | S | `assets/apps/dhcp.svg` (drawn 2026-12-12) |
| ชื่อเครื่องไผ่ · Phai DNS | `phai-roles dns` | DNS Manager | S | `assets/apps/dns.svg` (drawn 2026-12-12) |
| เว็บเซิร์ฟเวอร์ไผ่ · Phai Web | `phai-roles web` | IIS Manager | S | `assets/apps/web.svg` (free since Firefox left) |
| ฐานข้อมูลไผ่ · Phai SQL | `phai-roles sql` | SQL Server's manager | S | `assets/apps/sql-logo.svg` (phai-sql's mark, as phai-browser `assets/family/phai-sql.svg` keeps it) |
| เครือข่ายไผ่ · Phai Network | `phai-roles net` | Network Connections | S | `assets/apps/net.svg` (drawn 2026-12-12) |
| ไฟร์วอลล์ไผ่ · Phai Firewall | `phai-roles fw` | Windows Defender Firewall | S | `assets/apps/fw.svg` (a wall with one opening, drawn 2026-12-16) |
| ตั้งเวลาไผ่ · Phai Schedule | `phai-roles cron` (phai-cron's window) | Task Scheduler | S | `assets/apps/cron.svg` (drawn 2026-12-16) |
| ไดเรกทอรีไผ่ · Phai Directory | `phai-roles dir` (phaid's directory; the form of /phai/people) | Active Directory Users and Computers | S | `assets/apps/dir.svg` (drawn 2026-12-16) |
| รีโมทคำสั่งไผ่ · Phai SSH | `phai-roles ssh` (phai-ssh's window) | OpenSSH Server settings | S | `assets/apps/ssh.svg` (drawn 2026-12-16) |
| นาฬิกาไผ่ · Phai Clock | `phai-roles time` (phai-ntp's window) | Date and Time, w32tm | S | `assets/apps/clock.svg` (drawn 2026-12-16) |
| ทางเข้าออฟฟิศ · Phai VPN | `phai-roles vpn` | Remote Access (VPN) | S | `assets/apps/vpn.svg` (a shield with a way in; chosen by the owner of three drafts, 2026-12-13) |
| งานพิมพ์ไผ่ · Phai Print | `phai-roles print` | Print Management | S | `assets/apps/print-logo.svg` (Studio's `ribbon-icons/print.svg`, 2026-12-14) |
| ใบรับรองไผ่ · Phai Certificates | `phai-roles cert` | Certification Authority | S | `assets/apps/cert-logo.svg` (Studio's `ribbon-icons/signed.svg`, 2026-12-14) |
| จดหมายไผ่ · Phai Mail | `phai-roles mail` (phai-mail-server's window) | Exchange's management, Postfix settings | S | `assets/apps/mail.svg` |

The five that had nothing (เพลงไผ่, ศูนย์โปรแกรมไผ่, แจกที่อยู่ไผ่, ชื่อเครื่องไผ่, เครือข่ายไผ่) were drawn on
2026-12-12 in assets/apps's style, checked by `phai-icon check` and looked at with `phai-icon contact` at 16-96 px
on the dark ground and the light one (net's screens and dhcp's lines silver, not slate, so they show on the dark).
The family's icons were copied into assets/apps as `NAME-logo.svg` the same day (read as logos: gradients;
Studio's ribbon icons with `currentColor` made `#3c4a55`, so they read the same on every ground), and phai-display
reads the whole set (`APP_SVGS`, 27) for the dock and the program panel of both editions; tried on QEMU, Desktop and
Server (desktop/HANDOFF.md, 2026-12-12). สะพานไผ่'s mark is a thin ring: faint at 16 px.

**The names in use (2026-12-12):** the dock, the menu bar, the open windows' tabs and the program panel
take these names from phai-display's `APPS`/`SERVER_APPS` (`th`, `en`): the whole name `ไฟล์ไผ่ · Phai Files` in the
dock and the menu bar (`App::full`), the Thai alone on a panel tile and a window's tab, short places (`App::name`; the
English alone in English); the panel's search finds either; each
program's window title in its own Studio form (`title` in the `.phf`, `form.Title` in the `.en.phs`, `_ui.rs` written
by `phai-studio --gen`) and its first title (`drawn::run`). Kept as they are: ไผ่มีอะไรให้ (a page of what Phai gives,
its name older than this list; not renamed เกี่ยวกับไผ่), เทอร์มินัล (foot, not Phai's own yet), the actions
(ล็อกหน้าจอ, ออกจากระบบ, เทอร์มินัลผู้ดูแล); สะพานไผ่'s entry still opens Wine's `winefile` until phai-win has a window
of its own; วิดีโอไผ่'s own window title is phai-player's (another session works there).

**Programs installed (Linux):** phai-display reads their desktop entries (`ID.desktop` in `applications/` of
`~/.local/share`, `/usr/local/share` and `/usr/share`, the first one of an ID winning) and lists them after Phai's own, as
it lists phai-win's: `Name[th]` and `Name[en]`, the icon (a path, or a name in the hicolor theme or pixmaps; PNG, or an
SVG phai-icon can read), the category, `Exec` (`crates/phai-display/src/installed.rs`). Installed or removed, the list
follows within a second. A window is the program's whose `StartupWMClass` is its app id, else whose ID is, else whose
program file has that name; programs made with Phai Studio give their program file's name. Left out: `NoDisplay`, `Hidden`,
`OnlyShowIn` without `Phai`, a `TryExec` not here, and what the CD brings for its own use (`MACHINE`).

Also to be done: the names and icons moved out of `APPS`/`SERVER_APPS` in phai-display's `shell.rs` into each
program's `.phj` (everything comes out of Studio); the weston examples (ดอกไม้, ควันเขียว, ภาพทดสอบ, จุดคลิก)
taken off the list people see.

## Phai programs that will come to Phai OS (their logos exist)

| Thai · English | icon |
|---|---|
| สตูดิโอไผ่ · Phai Studio | phai-browser `assets/family/phai-studio.svg` |
| สตูดิโอฐานข้อมูลไผ่ · Phai DB Studio | phai-sql `docs/brand/phai-dbstudio-icon.svg` |
| รีโมทไผ่ · Phai Desk | phai-browser `assets/family/phai-desk.svg` |
| บัญชีไผ่ · Phai ERP | phai-browser `assets/family/phai-erp.svg` |
| ผู้ช่วยไผ่ · Phai AI | phai-browser `assets/family/phai-ai.svg` |
| สำนักงานไผ่ · Phai Office | phai-browser `assets/family/ko-phai.svg` |
| ลายเซ็นไผ่ · Phai Sign | phai-suite `docs/logos/phai-sign-logo.svg` |
| ชุดรวมไผ่ · Phai Suite | phai-browser `assets/family/phai-suite.svg` |

## Services without a window (names only)

Shown by name in ตั้งค่าไผ่, จัดการเซิร์ฟเวอร์ไผ่ and the boot screen; no icon of their own.

| Thai | crate | in place of |
|---|---|---|
| จอไผ่ · Phai Display | phai-display | Weston, an X server |
| หน้าบูตไผ่ | phai-splash | Plymouth |
| เริ่มระบบไผ่ | phai-init, phai-rc | init, OpenRC |
| ตั้งเวลาไผ่ | phai-cron | crond |
| นาฬิกาไผ่ | phai-ntp | chrony, ntpd |
| ตัวติดตั้งอัปเดตไผ่ | phai-update | Windows Update |
| รับที่อยู่ไผ่ | phai-dhcp | udhcpc, dhcpcd |
| ไฟร์วอลล์ไผ่ | phai-fw | nft |
| รีโมทคำสั่งไผ่ | phai-ssh | OpenSSH |
| แชร์ไฟล์ไผ่ | phai-smb | Samba |
| พิมพ์ไผ่ | phai-print | CUPS |
| บลูทูธไผ่ | phai-bluetooth | BlueZ |
| ไวไฟไผ่ | phai-wifi | NetworkManager (iwd underneath for now) |
| สมุดรายชื่อไผ่ | phai-directory | Active Directory, LDAP |
| อัปเดตไผ่ | phai-update | apk upgrade |
| สำรองข้อมูลไผ่ | phai-backup | Windows Backup |
| ฟอร์แมตไผ่ | phai-fs | mkfs |
| หน้าเว็บผู้ดูแลไผ่ | phai-admin | Cockpit |

The other crates are libraries nobody sees (fonts, pictures, sound, video, cryptography, archives, formats,
Wayland, X11, DRM, input, D-Bus, FUSE, sandboxing, IPC) or development tools (phai-clean, phai-fuzz,
phai-bt-sim, phai-initramfs): no name or icon.
