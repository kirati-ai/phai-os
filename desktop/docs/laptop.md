# Phai Desktop on the owner's laptop (Acer Swift Go 14), from a USB stick

HANDOFF item 7 (2026-12-05, the owner: "Yes, the laptop"). The laptop's own disk is **not
touched**: Phai runs from the stick, in memory. The installer window opens by itself on a live
CD; leave it (it erases nothing unless a disk is chosen, the box ticked and ติดตั้ง pressed).

## What the CD has for this laptop

| Part | What | State |
|---|---|---|
| Screen 2880 x 1800, 14" | i915/xe firmware; ตามจอ gives 200 % (installing: the installer's scale) | ready |
| Wi-Fi Intel BE200 | `linux-firmware-intel` (iwlwifi-gl-c0-fm-c0) | firmware ready; joining through iwd and แผงควบคุม > เครือข่าย on an installed disk (tested in QEMU with mac80211_hwsim, 2026-12-06), not yet on the card |
| Bluetooth | `linux-firmware-intel` (ibt-0040) | firmware only |
| Sound (Intel SOF) | `sof-firmware`, `alsa-ucm-conf` | firmware ready; PipeWire only on an installed disk |
| Touchpad | phai_input::touchpad: move, tap, two-finger tap and scroll, the pad's click | written and tested on events; not yet on the pad |

**The CD of 2026-12-06, evening** (`phai-desktop-0.1.0-x86_64.iso`, 881 MB, SHA-256
`9ac1a1c541201c1b470a5dcacdc0709328339eb076a237ea0bddd028da8aca35`): for people, no test key, no SSH
(tried: SSH gets no answer). New since the morning's CD (`-prev.iso`, `67b74718…`):
- **ลองใช้ก่อน**: the stick opens the installer alone on the bamboo, as before. Its first page now has
  **ลองใช้ก่อน**; it (or closing the installer) brings the whole desktop: the dock, the Phai menu,
  the Win key's program panel and the programs. **ติดตั้งลงเครื่อง** is first in the program panel to
  go back to installing. (The morning's CD showed the desktop only because it did not know it ran
  from a stick.)
- One button everywhere, see-through (decision 47): drops of water; windows of frosted glass
  that show the bamboo.
- The advanced calculator (เครื่องคิดเลข): sin cos tan, powers, roots, memory, the last answers.
- สมุดจด with its menu bar (ไฟล์ แก้ไข มุมมอง) and Ctrl/F keys; every program's window with the three lights.

From the morning's CD, still in it: Look 2 everywhere, snapping windows (Win+arrows), text size and
80-200 %, Wi-Fi kept alive when a radio comes back (`phai-wifi watch`), the real screen found under
UEFI's firmware screen (card1), no Firefox, Thunderbird or LibreOffice (decision 44).

The laptop has no network socket. Phai joins Wi-Fi from แผงควบคุม > เครือข่าย. From the stick press
ลองใช้ก่อน, then open แผงควบคุม from the Win key. Joining was tested on an installed Desktop in QEMU,
not yet from a stick or on the laptop's card. Installing needs no network.

## 1. The laptop's firmware settings (once)

Phai's boot loader on the stick is not signed for Secure Boot (GRUB from Alpine, as every Linux
not shipped by a large company), so Secure Boot must be off to start it:

1. Turn the laptop on and press **F2** at the Acer logo: the BIOS setup opens.
2. **Main**: set **F12 Boot Menu** to Enabled (to choose the stick at start).
3. **Security**: Acer lets Secure Boot change only with a supervisor password: set one (write it
   down), then **Boot > Secure Boot: Disabled**.
4. **F10**, save and leave. Windows still starts as before (Secure Boot off does not touch it;
   BitLocker, if it is on, may ask for its recovery key once: have it from the Microsoft account
   first).

## 2. The stick

The CD's file (`desktop/out/phai-desktop-0.1.0-x86_64.iso`, 880 MB) is a hybrid image: written
byte for byte to a stick of 2 GB or more, it starts like a CD. On Windows: **Rufus** (free
software, rufus.ie), choose the stick and the ISO, and when it asks, **DD image mode**. Everything
on the stick is erased.

## 3. Start from it

1. Stick in, power on, **F12**, choose the USB stick (UEFI).
2. The quiet boot: the maker's logo, then Phai's green boot screen, then the desktop with the
   installer window (close it).
3. Try, and photograph the screen of anything wrong:
   - the screen: sharp, 200 %, the menu bar's tabs, the program panel;
   - the touchpad: move, tap, two-finger tap (right click), two-finger scroll, the pad's click;
   - the keyboard: Thai and English (the key under Esc), the brightness and volume keys;
   - Ctrl+Alt+F2: the system's text (`dmesg | grep -i -e iwlwifi -e sof -e firmware` says
     whether the Wi-Fi and sound firmware loaded).
4. To stop: the power button in the program panel, then pull the stick.

## Next for this laptop

- **Wi-Fi on the BE200 itself**: joining works in QEMU (desktop/HANDOFF.md, 2026-12-06); on the
  real card once Phai is installed. Phai's own WPA2/WPA3 later (IEEE 802.11 and the Wi-Fi
  Alliance's specifications), iwd until then.
- Sound on the live stick (PipeWire runs only on an installed disk today).
- The brightness keys (the backlight's `/sys/class/backlight`).
