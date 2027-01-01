<p align="center">
<img src="assets/mark/phai-os-logo.svg" width="128" height="128" alt="Phai OS logo">
</p>

<h1 align="center">ระบบปฏิบัติการไผ่ · Phai OS</h1>

<p align="center">
<a href="README.md">ภาษาไทย</a> · <b>English</b>
</p>

<p align="center">
<img alt="stage" src="https://img.shields.io/badge/stage-1.5.6%20Alpha-orange">
<img alt="licence" src="https://img.shields.io/badge/licence-GPL--2.0--or--later-blue">
<img alt="arch" src="https://img.shields.io/badge/arch-x86--64%20%C2%B7%20ARM64%20(Server%2C%20in%20progress)-lightgrey">
</p>

<p align="center">
<img src="docs/pictures/cover-1.5.6.webp" alt="Phai is born: Phai OS Alpha 1.5.6, 1 January 2027">
</p>

> **Our resolve:** made first of all for small offices and SMEs to use. **Made by Thais, used by Thais, and the money stays home**
> (ไทยทำ ไทยใช้ เงินทองไม่รั่วไหล).

Phai OS is a Thai-first operating system. This repository holds its two editions:

- **เซิร์ฟเวอร์ไผ่ · Phai Server**, the office's server: installs from one CD with no internet, run from a graphical
  Server Manager on its screen or from a Thai web page at `/phai/`.
- **เดสก์ท็อปไผ่ · Phai Desktop**, the computer for homes, schools and offices: Thai typing and Thai text from the first boot.

Choose between two kernels: Phai Kernel, which we wrote, or Linux. Some basic programs still come from Alpine Linux 3.24. What we wrote ourselves (the installer, the daemon, the server's services,
the display server, the programs) is written in Rust from the specifications. It works with no internet connection and keeps
data on the machine. How the editions differ: [docs/editions.md](docs/editions.md).

> **Alpha** means for trying only: not for production, on a LAN only, never open to the internet; data may be lost.
> Stages: Preview → Alpha → Beta → RC → 1.0.

## Update 1.5.7 is out: what is new

The install images are still 1.5.6. Install, go online, and about two minutes after you sign in a card says that 1.5.7 is out: press View and install, then restart once. Your files stay. No card? Open Phai Software and press Updates.

- **Mended: the desktop could fall back to the sign-in page by itself.** It happened as a part beside a picture was drawn again, and closed the open programs.
- **Mended: turning the machine off could stand still.** A step that hangs for 90 seconds with nothing being written to the disk is no longer waited for.
- **Windows grow and shrink smoothly.** The window stretches itself and is laid out again on the way, meets the screen's edges, and opens where and as large as it was.
- **Side menus stay as the pointer goes to them.** The arrow keys go into a side menu and back too.
- **The screen made into a film.** A WebM file, without sound for now.
- **The software centre is a table.** What each program is for, and its size.
- **The performance page runs evenly.** The graphs and their figures go together.
- **A charger whose power cannot be read is said.** Some notebooks become very slow then: pull it out and put it in again.
- **Still an Alpha.** Tried in virtual machines, not yet on many real ones: keep a copy of what matters.

## New: 1.5.6 Alpha and Phai Kernel

**Out now** ([download](#download)). The source of this release of Phai OS is in this repository. It comes as four images: Desktop or Server, each with the
Linux kernel or with Phai Kernel.

**เคอร์เนลไผ่ · Phai Kernel** is the kernel Phai wrote itself, in Rust. It is free to use and closed source, so its code is not in this repository. Some of its
drivers build on code from FreeBSD and OpenBSD, whose licences allow it. Our thanks to both projects. Neither took part in Phai OS or endorses it.

It is very new and does not know every device yet. **Try it first, then install:**

1. Start from the USB stick and press **Try it first**. No disk is touched.
2. See that the picture fills the screen and is sharp, that the keyboard, mouse and touchpad work, and that your cable or Wi-Fi shows in Settings › Network & internet.
3. Press the bamboo button at the bottom, choose **Phai Setup**, and go on to the page where you choose a disk: yours must be there. Nothing is erased until you confirm.
4. If everything is there, install. If not, take the Linux Kernel image instead.

Sound, Firefox and LibreOffice cannot be tried from the stick; they work after installing.
Tried on two real machines: a Dell Vostro 14-5459 laptop (images before 1.5.6) and a Gigabyte B760M PC with a Core i5-14400 (Server 1.5.6).

Also new: Phai Universal, which installs programs of other families (tried in a virtual machine only); your phone's code asked at install (a must on the Server);
a bell for notifications; and a choice of screen sizes on Phai Kernel.

### Met something odd? Tell us

Tell it in **[Issues](https://github.com/kirati-ai/phai-os/issues)**: the make and model of the computer, which image, and what you saw; a photo of the screen helps.
Leave out passwords, recovery codes and serial numbers. For a security hole, report it privately: [SECURITY.md](SECURITY.md).

## Download

The newest release is **1.5.6 Alpha**: four images, take one. Not sure? Take **Linux Kernel**. Free, with no account needed. Click the long link and the file
starts downloading at once. What is in each: <https://phai-os.monrak.net/download?lang=en>

### เดสก์ท็อปไผ่ · Phai Desktop

For computers at home, in schools and in offices

Linux Kernel (1.61 GB): knows more hardware, the one for most people

**<https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/phai-desktop-1.5.6-alpha-linux-kernel-x86_64.iso>**

Phai Kernel (0.71 GB): the kernel Phai wrote itself, free to use, closed source, very new; always try it before installing

**<https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/phai-desktop-1.5.6-alpha-phai-kernel-x86_64.iso>**

### เซิร์ฟเวอร์ไผ่ · Phai Server

For the office's server

Linux Kernel (1.40 GB): knows more hardware, the one for most people

**<https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/phai-server-1.5.6-alpha-linux-kernel-x86_64.iso>**

Phai Kernel (0.71 GB): the kernel Phai wrote itself, free to use, closed source, very new; always try it before installing

**<https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/phai-server-1.5.6-alpha-phai-kernel-x86_64.iso>**

### ทำ USB ไผ่ · Phai USB

A Windows program that writes a file above to a USB stick with one button (7.6 MB, nothing to install)

**<https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-usb.exe>**

### After the download

1. Have a USB stick of 4 GB or more ready (everything on it will be erased).
2. Open **Phai USB**, plug the stick in and press **Make USB** (Windows will say it does not know the publisher: there is no code-signing certificate yet).
3. Start the computer from the stick and follow the screen. **The disk you choose is erased whole**: back up first.

Every step with pictures: the **[installation guide](INSTALL.en.md)**

<details>
<summary>Check that the file is whole (SHA-256)</summary>

```text
284fbbc9bf9e37582084eaa045fef66c38d46482a90e125824d2891b04b1e447  phai-desktop-1.5.6-alpha-linux-kernel-x86_64.iso
46483c4eaf0e9deae83175e8ac0d0f4d9a52d0f2d86f420ea87cf236a4b5fc9b  phai-desktop-1.5.6-alpha-phai-kernel-x86_64.iso
8763744ab597de30d9f75843c99523d02a9bf6ca38a09cac0fad3e0d952a0043  phai-server-1.5.6-alpha-linux-kernel-x86_64.iso
3b2ed0fcdf178e083b47d317239d21d8921e7090f7ce3932394e927563f69ff0  phai-server-1.5.6-alpha-phai-kernel-x86_64.iso
7e509b00d642f7f65f9157e8af6e20e4fb2c067048290debecb3c26156cfa7fd  phai-usb.exe
```

Every file and the release notes: <https://github.com/kirati-ai/phai-os/releases/tag/v1.5.6-alpha>

</details>

## Screens

| Signing in | Phai Desktop: the guide on the machine |
|---|---|
| ![Signing in](website/public/shots/install-7-login.webp) | ![Phai Desktop: the guide on the machine](website/public/shots/desktop-help-grove.webp) |
| Phai Desktop: the software centre | Phai Desktop: window switcher |
| ![Phai Desktop: the software centre](website/public/shots/desktop-center-grove.webp) | ![Phai Desktop: window switcher](website/public/shots/desktop-alttab-grove.webp) |
| Phai Server: overview | Phai Server: performance |
| ![Phai Server: overview](website/public/shots/server-overview-grove.webp) | ![Phai Server: performance](website/public/shots/server-performance-grove.webp) |
| Phai Server: adding services | The installer |
| ![Phai Server: adding services](website/public/shots/server-roles-grove.webp) | ![The installer](website/public/shots/setup-6-disk-en.webp) |

**Phai Desktop in its twelve themes**

![Phai Desktop in its twelve themes](docs/pictures/themes.webp)

Drawn by Phai OS's own code, and from earlier test CDs in QEMU; what the screens show is sample data.

<!-- now -->
## Where it stands now: images 1.5.6 Alpha, update 1.5.7

Measured and tried on 31 December 2026 · how, and the raw numbers: [docs/numbers-1.5.6.md](docs/numbers-1.5.6.md)

| What | Now |
|---|---|
| **What it is for** | Trying only, not real work. Use it on a LAN, never open to the internet. Data may be lost. |
| **The images** | Installed and signed in to in a virtual machine. These very images have not been on a real machine yet. |
| **Phai Kernel** | Used on two real machines: a Dell Vostro 14-5459 laptop and a Gigabyte B760M PC (Core i5-14400). Free to use, closed source. |
| **Not yet on Phai Kernel** | Of Wi-Fi cards only the Intel 3165 is known to work, and slowly. No sleep, no second screen, no HDMI sound, no NVIDIA or AMD graphics driver, no disk encryption. |
| **Phai Universal** | 24 programs of other families run in a virtual machine; never yet on a real one. They have no sound or graphics card yet. |
| **Phai Security** | On the Phai Kernel images alone, off until you turn it on with your phone's code. Tried in a virtual machine only; no page comes up to ask you yet. |
| **Found after the images were made** | Phai Kernel images: after Shut down the machine may not go off and stay on the closing screen. Wait two minutes; if it is still on, hold the power button until it goes off.<br>All four images: the desktop may fall back to the sign-in page by itself. Open programs close and unsaved work is lost: save often.<br>Each was seen once, on the same PC, after the images were made. Mended in the 1.5.7 update, tried in a virtual machine. |
| **Known holes** | FFmpeg 8.1.4 on the Desktop images has two holes still open; SECURITY.md on GitHub tells of them. No one from outside has checked Phai's security yet. |
| **Updates** | 1.5.7 comes over the internet, signed by Phai. Tried in virtual machines in all four kinds (Desktop and Server, on the Linux Kernel and on Phai Kernel). The install images are still 1.5.6. |
| **Memory used** | 215 of 32,353 MiB: Phai Server with Phai Kernel on that PC, 55 minutes after starting. |
| **Disk speed** | 1.3 GB a second written, 2.2 GB read: a 2 GB file on the same PC, an NVMe disk. |
| **Code we wrote** | 477,316 lines of Rust: Phai OS 331,949 in 89 parts, Phai Kernel 145,367 in 81 parts. Blank lines, comments, test files and what builds on FreeBSD and OpenBSD code are left out. |
<!-- /now -->

## Status

The tables below are of 1.0 to 1.0.1 (25 December 2026)

**Done** here means tried in a virtual machine (QEMU or VirtualBox).

### Tried on a real machine

A Dell Vostro 14-5459 laptop (Intel Core i3-6100U, 8 GB RAM), both editions installed from USB; and one user's Lenovo C340.

| Edition | What was seen |
|---|---|
| Phai Desktop 1.0.0 Preview (24 December 2026) | installs and reaches the desktop; 195 of 7830 MiB of RAM two minutes after starting; every service up 10.4 seconds after the kernel starts; 2.2 GB of disk; Wi-Fi connects; the firewall is on; a helper can come in from another machine when allowed |
| Phai Desktop 1.0.0 Preview on a Lenovo C340 (Core i3-3240, 4 GB RAM, 2013; 25 December 2026) | installs to the end, then does not start (Error 1962), UEFI and Legacy; mended in the 1.0.1 installer, which passes in a virtual machine and has **not yet been tried again on this machine** |
| Phai Server (23 December 2026) | installs; its `/phai/` pages open from another computer on the LAN; 248 of 7830 MiB of RAM |

Not yet tried on a real machine: long uptime, sleep on closing the lid, Bluetooth, printers, most other makes of computer.

### Phai Server

| Part | Status |
|---|---|
| ISO boots BIOS and UEFI, offline install to disk, survives a power cut during install | done |
| `phaid` daemon, the `/phai/` web pages, the graphical Server Manager | done |
| Encrypted backups and restore (a backup is always made before a restore) | done (to the same disk for now) |
| Ed25519-signed updates that resume after a power cut | done |
| DHCP, DNS | done |
| Web server | done |
| Database: ฐานข้อมูลไผ่ · Phai SQL (MySQL protocol) | done, on the CD in a later release |
| Firewall (every port closed except the services turned on), time, cron, Phai's SSH | done |
| SMB 2/3 file sharing | partial: tried with Linux's cifs; never yet with a real Windows client |
| Directory (people, groups, rights) | partial: Phai Desktop signs in with office accounts |
| Mail: SMTP, IMAP, DKIM, SPF, DMARC | partial: no web mail yet; not yet tried against outside mail providers |
| Shared printing (IPP), the office's certificate authority (ACME, CRL) | partial: not yet tried with a real printer |
| LUKS2 disk encryption, unlocked by TPM 2.0 | in the code, from the specifications ([docs/disk-encryption.md](docs/disk-encryption.md)) |
| ARM64 | partial: every program builds for aarch64; the ARM Preview CD waits for Alpine's aarch64 packages |

### Phai Desktop

| Part | Status |
|---|---|
| Phai's display server from the Wayland specification, screen through DRM/KMS | done (other people's Wayland programs such as foot work) |
| Thai text: vowels and tone marks placed right, Thai word breaks (Phai's own OpenType GSUB/GPOS) | done |
| Kedmanee and Pattachote layouts, switched with ~ | done |
| Thai installer | done |
| Every Desktop screen is a form designed in สตูดิโอไผ่ · Phai Studio | done |
| Phai's programs: files, pictures, notes, calculator, fonts, help, program centre, users, music, video | partial |
| Firewall, every port closed (22 opens only while a helper is let in) | done (running on the real machine) |
| Wi-Fi, sound, Bluetooth, sleep | partial: on the real machine Wi-Fi connects, and the sound card and Bluetooth are recognised, not everything has been tried; Bluetooth headphones and speakers do not work yet |
| Colour themes, light and dark, and sets with wallpapers | partial: some tried in QEMU |
| Drawing with the graphics card | partial: the Preview CD draws with the CPU |

Web and documents: the CD carries Alpine's Firefox ESR and LibreOffice for now.
Other Phai programs (Phai SQL, Phai Studio, Phai DB Studio, Phai Desk, PHS) are not on the Preview's CDs; they come in later releases.

### Known limits

- Tried on only a few real machines (the table above). Other machines may show problems we have not seen.
- The boot loader is not signed yet: Secure Boot must be off.
- No Windows client has connected to Phai's SMB server yet.
- Phai's updates can replace Phai Kernel, but not the Linux kernel yet, and on the Linux Kernel Desktop the boot partition (252 MB) has about 43 MB left.
- The Preview CDs use Alpine's kernel and packages, so Alpine's vulnerabilities are theirs too until an update is shipped.

## Security

- **Closed by default:** the firewall opens ports only for services that are turned on. SSH stays off until
  a key is given (at install or in the control panel) or the owner turns on "let a helper in" at the screen, which closes by
  itself after an hour ([docs/ssh-access.md](docs/ssh-access.md)); port 22 opens only then. Accounts with an empty password are locked on the live CD, and root takes no
  password on an installed disk.
- Network services run without root, backups are encrypted, updates must be signed.
- Reporting a vulnerability: [SECURITY.md](SECURITY.md) · each network-facing part's test results: [docs/cert](docs/cert/README.md)
- Known issues on the Preview CDs (including FFmpeg CVE-2026-151040 and CVE-2026-156405, still open on Desktop): [SECURITY.md](SECURITY.md)
- **Report vulnerabilities privately** with "Report a vulnerability" in the Security tab, never in a public issue ([SECURITY.md](SECURITY.md)).

## Try it

**Download:** [Desktop, Linux Kernel](https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/phai-desktop-1.5.6-alpha-linux-kernel-x86_64.iso) · [Desktop, Phai Kernel](https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/phai-desktop-1.5.6-alpha-phai-kernel-x86_64.iso) · [Server, Linux Kernel](https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/phai-server-1.5.6-alpha-linux-kernel-x86_64.iso) · [Server, Phai Kernel](https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/phai-server-1.5.6-alpha-phai-kernel-x86_64.iso) · [SHA256SUMS](https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha/SHA256SUMS)

**Minimum hardware:** x86-64, 2 GB RAM (4 GB advised), a 20 GB disk, BIOS or UEFI boot (Secure Boot off).
Installing erases the whole disk chosen.

**On a real machine:** follow the **[installation guide](INSTALL.en.md)**, step by step with pictures, from making the USB stick to
signing in. (In short: write the ISO to a stick with Phai USB (`dd` on Linux) and boot from it; the installer opens by itself.)

**In QEMU on Linux** (an example):

```sh
qemu-img create -f qcow2 phai.qcow2 20G
qemu-system-x86_64 -enable-kvm -m 4096 -smp 2 -device virtio-vga \
  -cdrom phai-desktop-1.5.6-alpha-linux-kernel-x86_64.iso -drive file=phai.qcow2,if=virtio -boot d \
  -nic user,model=virtio-net-pci
```

The project's own test scripts (Git Bash on Windows with WHPX): `desktop/tools/qemu-vm.sh`, `server/tools/iso-test.sh`.

## Build from source

A clone of this repository alone builds: the crates of other Phai projects that Phai OS uses are copied in [vendor/](vendor/README.md).

```sh
git clone https://github.com/kirati-ai/phai-os && cd phai-os
sh tools/fork-setup.sh        # puts vendor/'s copies beside phai-os
cargo fetch                   # once: the crates.io crates (listed with licences in vendor/CRATES-IO.txt)
cargo build --offline
cargo test --offline
```

Measured on a fresh clone on Windows (debug, with other builds running): `cargo build --offline` 10 min 47 s.

- **Linux programs** (static, musl, no C toolchain): `cargo build --offline --release --target x86_64-unknown-linux-musl`
  (or `aarch64-unknown-linux-musl`)
- Two of phai-crypto's tests read the built Linux program and need `rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl` first; without it those two fail.
- Comments in the code name internal design documents (`docs/blueprint.md`, `docs/decisions.md`, `docs/security.md`, `HANDOFF.md`) that are not published in this repository.
- **The Desktop's screen as a picture, on any computer:** `cargo run -p phai-display --example preview -- desktop.png`

### Both ISOs

The CDs are put together on an **Alpine Linux 3.24 (x86_64)** machine: a PC, a VM or a rented server, with a network and about 10 GB free
(the script installs its tools and fetches Alpine's packages).

1. Install Alpine there with `setup-alpine`, and put your build computer's SSH key in `/root/.ssh/authorized_keys`.
2. On your build computer (Linux, or Git Bash on Windows): `rustup target add x86_64-unknown-linux-musl`
3. Build:

```sh
PHAI_BUILD_HOST=alpine-address PHAI_BUILD_KEY=~/.ssh/id_ed25519 sh tools/iso-build-all.sh
```

Out to `desktop/out/` and `server/out/` with `SHA256SUMS`; one edition with `EDITIONS=server` or `EDITIONS=desktop`; another SSH port with `PHAI_BUILD_PORT`.
Everything on the CDs comes from this repository and Alpine's packages: no other repository is needed.

## Repository map

| Where | What |
|---|---|
| `crates/` | Rust crates: shared (`phaid`, `phai`, `phai-install`, `phai-crypto`, `phai-font`...), Server (`phai-smb`, `phai-dhcp`, `phai-dns`, `phai-mail-server`, `phai-roles`...), Desktop (`phai-wayland`, `phai-drm`, `phai-input`, `phai-display`...), the Windows program that makes the install stick (`phai-usb`, `phai-stick`) |
| `server/`, `desktop/` | each edition's ISO, build and test tools |
| `roles/` | the file lists of each edition's CD |
| `vendor/` | copies of crates from Phai Studio, Phai SQL and PHS ([vendor/README.md](vendor/README.md)) |
| `assets/` | icons, the Phai mark, fonts (OFL) |
| `docs/` | file formats, protocols, how each part works |
| `website/` | the source of phai-os.monrak.net |
| `tools/` | build both CDs, fork setup, vendor/ copy |

## Contributing

Found a problem, or have an idea? Open an issue. This repository takes no pull requests from outside; it is GPL-2.0-or-later, so you may fork it and carry on with your own. The code here is written so:

- Phai's parts are written from the specifications, not wrapped around other programs; each has tests against the spec or a reference program.
- Desktop and Server screens are Phai Studio `.phf` forms; `*_ui.rs` is written by Studio, never by hand.
- Words people read are Thai; console text is English; files that run on Linux use LF.
- `vendor/` is never edited by hand (`sh tools/vendor-sync.sh` copies it again from the source repositories).
- Vulnerabilities: report privately as [SECURITY.md](SECURITY.md) says.

## Support us

Phai OS is free and stays free; nothing in it is locked waiting for money. If you would like to help the work go on, you can give through
PromptPay, from any Thai bank, or to the bank account below. Before you send, check that the name is นาย กีรติ กิจติคุณ (Kirati Kittikhun).

<img src="docs/support/promptpay.png" width="300" alt="PromptPay QR code, account name Mr Kirati Kittikhun">

| Bank | Account name | Account number |
|---|---|---|
| Krungsri (Bank of Ayudhya), savings | นาย กีรติ กิจติคุณ (Kirati Kittikhun) | 510-1-20415-4 |

Help without money counts as much: give this repository a star, try installing and tell us in an issue where it stops. Thank you.

## Contact

[Facebook: defahroong](https://www.facebook.com/defahroong) · [LINE: fahroong55](https://line.me/ti/p/~fahroong55) · [Issues](https://github.com/kirati-ai/phai-os/issues)

## Licence

Phai OS (Phai Server and Phai Desktop) is under the GNU General Public License version 2 or later
(GPL-2.0-or-later, [LICENSE](LICENSE)). A build with phai-display's `gpu` feature is given out under GPL version 3
([LICENSES/GPL-3.0.txt](LICENSES/GPL-3.0.txt)). The crates of other Phai projects in `vendor/` are under the Phai License 1.1
or GPL-2.0-or-later, at your choice; parts by others keep their own licences ([NOTICE](NOTICE)).

The GPL grants the code, not the name: "ไผ่" / "Phai", "Phai OS" and the Phai mark stay with their owner. A changed version given
out takes another name and mark ("based on Phai OS" is fine). Details in [NOTICE](NOTICE).

Phai OS is part of the [ตระกูลไผ่ · Phai family](https://github.com/kirati-ai).

Copyright (c) 2026 Phai Family by Monrak Net (Kirati Kittikhun)
