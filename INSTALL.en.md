# Installing ระบบปฏิบัติการไผ่ · Phai OS

[ภาษาไทย](INSTALL.md) · **English**

From a USB stick onto a real machine, step by step, for both Phai Server and Phai Desktop. The pictures show the Thai screens.

> **This is a test release (Alpha 1.5.6)**
> - Many parts are unfinished: some things will not work, or will work wrongly.
> - Do not use it for real work, and keep nothing important on it.
> - **Installing erases the whole disk you choose.** Windows and the files on it cannot be brought back. Use a spare or virtual machine.
> - Use it at home or in the office; do not open it to the internet.

## What you need

| | |
|---|---|
| The machine to install on | nothing important on it; a 64-bit Intel or AMD processor, 2 GB of RAM or more (4 GB advised for Desktop), a disk of 20 GB or more |
| With a Phai Kernel image | a UEFI machine, 4 GB of RAM or more (8 GB advised), its disk set to AHCI |
| A phone, paper and a pen | a code app on the phone (Google Authenticator or Microsoft Authenticator, both free); Phai Server needs it, on Phai Desktop it can wait |
| A USB stick | 4 GB or more; **everything on it is erased** |
| Another computer | with Windows, to download and write the stick (it may be the same machine) |
| Time | about 30 minutes to an hour |

With no spare machine, use a virtual one: the `.iso` as its CD, 2 GB of RAM (4 GB for Desktop), a new 20 GB disk, then go to [step 6](#6-choose-the-language).

## Part 1: make the USB stick

### 1. Download

1. Open [Releases](https://github.com/kirati-ai/phai-os/releases) and download one of the four images. Not sure? Take `linux-kernel`; to try the kernel Phai wrote, the names ending in `phai-kernel-x86_64.iso`:
   - Phai Server: `phai-server-1.5.6-alpha-linux-kernel-x86_64.iso`
   - Phai Desktop: `phai-desktop-1.5.6-alpha-linux-kernel-x86_64.iso`
2. Download **Phai USB**, which writes the stick on Windows: [phai-usb.exe](https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-usb.exe); nothing to install.

Do not unpack or open the `.iso`, and **do not just drag it onto the stick**: the machine would not start from it.

**Check the file:** open PowerShell in its folder and compare the result with `SHA256SUMS` on the Releases page. They must be the same.

```powershell
Get-FileHash phai-server-1.5.6-alpha-linux-kernel-x86_64.iso
```

### 2. Open Phai USB

1. Unplug other sticks and external disks, then plug in the stick to use.
2. Open `phai-usb.exe`. **Windows will say it does not know the publisher**: the program has no code-signing certificate yet. If "Windows protected your PC" appears, press **More info**, then **Run anyway**.

### 3. Write the stick

1. The upper box is the `.iso` you downloaded, the lower one your stick. Check its brand and size, then press **Make USB**.
2. Press **Erase and make** (everything on the stick is lost), and **Yes** when Windows asks for permission.
3. Wait about 3 minutes for **Done. You can take the USB stick out**.

![Phai USB: the image and the stick chosen, then Make USB](docs/install/phai-usb-en.webp)

![Phai USB says Done](docs/install/phai-usb-done-en.webp)

If Windows then asks to format the stick, press **Cancel**.

<details>
<summary>On Linux</summary>

Find the stick's name with `lsblk` before and after plugging it in, and write to the whole stick (`/dev/sdX`, not `/dev/sdX1`). **A wrong name erases that disk.**

```sh
sudo dd if=phai-server-1.5.6-alpha-linux-kernel-x86_64.iso of=/dev/sdX bs=4M conv=fsync status=progress
```
</details>

## Part 2: start from the stick

### 4. Turn Secure Boot off

1. Plug the stick into the machine and turn the machine off.
2. Turn it on and at once press the BIOS key again and again: mostly **F2** or **Del** (**F10** on HP).
3. Find **Secure Boot**, usually under Boot or Security, and set it to **Disabled**.
4. Press **F10** and choose **Yes** to save and leave.

![Secure Boot set to Disabled](docs/install/secureboot.webp)

An old machine without Secure Boot goes on to step 5. An Acer needs a Supervisor Password set first; write it down.

### 5. Start from USB

1. Turn the machine on again and press its key from the table as soon as the maker's logo shows.
2. Choose the line with **USB** or the stick's brand and press **Enter**. If there are two, take the one that begins with **UEFI**.
3. Wait 1 to 3 minutes: bamboo and a percentage, then the installer opens by itself.

| Maker | Key |
|---|---|
| Acer, Dell, Gigabyte, Toshiba | F12 |
| ASUS | F8 or Esc |
| HP | F9 (or Esc, then F9) |
| Lenovo | F12 (or the Novo button) |
| MSI, ASRock | F11 |
| Samsung | Esc or F10 |

![The boot menu, the USB line chosen](docs/install/bootmenu.webp)

Some laptops need Fn held as well, as Fn + F12. If Windows starts, restart and press sooner.

## Part 3: install

### 6. Choose the language

Choose **ไทย** or **English**, the Thai keyboard layout (**เกษมณี**, Kedmanee, is the common one), look at the clock, then press Next.

![Choosing the language](website/public/shots/setup-1-language-en.webp)

**Try it first** runs the system without touching the machine's disk. **With a Phai Kernel image, always do this first** and see whether your devices are there
([what to check](https://phai-os.monrak.net/kernel?lang=en)).

### 7. The network

Choose a Wi-Fi network and type its password, or plug in a cable. You can skip this: installing needs no internet.

![The network](website/public/shots/setup-2-network-en.webp)

### 8. Your name and password

Give your name, a login name (small English letters, no spaces, as `somchai`), a password that is hard to guess, twice, and keep the machine
name offered. Write the password down: without it you cannot get in.

![The person of this machine](website/public/shots/setup-3-person-en.webp)

### 9. Confirm it is you, with your phone

Open the code app on your phone (Google Authenticator or Microsoft Authenticator), press **+** and scan the QR on the screen. Type the 6 digits the app shows, then **Confirm**.

![Confirming with a phone](website/public/shots/setup-4-phone-en.webp)

Phai Server cannot skip this; on Phai Desktop it can wait. At the machine's own screen you sign in with the password alone; the phone's digits are for the admin web page and for changing the system.

### 10. Write down the ten recovery codes

Write all ten on paper now: they are shown only once. Press **All written**, then type back the one it asks for. They are for a lost phone.

![The recovery codes](website/public/shots/setup-5-codes-en.webp)

### 11. Choose the disk (look twice)

Read the disk's name and size with care. **The disk you choose is erased whole, and that cannot be undone.** When you are sure, press **Erase and install**.

![Choosing the disk](website/public/shots/setup-6-disk-en.webp)

Not sure which one? Turn the machine off and take the stick out: nothing has been erased yet.

### 12. Wait

The screen says what it is doing. Do not turn it off or pull out the stick.

![Installing](website/public/shots/setup-7-progress-en.webp)

### 13. Take the stick out and restart

When it says **Installed**, take the stick out and press **Restart**.

![Finished](website/public/shots/setup-8-done-en.webp)

### 14. Sign in

At the clock and the bamboo grove press **Enter**, type the password from step 8 and press **Enter**.

![The login page](docs/install/login.webp)

- **Phai Server:** Server Manager opens by itself; when it says normal (**ปกติ**) it is ready. Add services (web, file sharing and others) with **เพิ่มบริการ** on the left.
- **Phai Desktop:** programs are in the dock at the bottom, and all of them under the **ไผ่** button; Wi-Fi is in the settings.

Phai Server:

![Server Manager](docs/install/manager.webp)

Phai Desktop:

![Phai Desktop with the ไผ่ button open](docs/install/desktop.webp)

## When something goes wrong

| What you see | What to do |
|---|---|
| A black screen with SYSLINUX | the stick was written the wrong way: write it again with Phai USB (step 2) |
| Secure Boot Violation or Access Denied | Secure Boot is still on: step 4 |
| No USB in the menu | another port on the machine itself, not a hub, and restart; if it is still not there, write the stick again |
| Windows starts every time | press the key of step 5 sooner, from the moment the machine is turned on |
| Installed, the stick out, and no operating system is found (Lenovo: Error 1962) | the 1.0.0 image had this fault on some machines: install again from 1.0.1 (the disk is erased again). If 1.0.1 does it too, send us a photo of the Startup or Boot page of the BIOS |
| No disk that can be installed on | in the BIOS, under SATA or Storage, change RAID or RST to AHCI (Windows on that machine may not start until it is changed back) |
| The installer again after installing | the stick is still in: take it out and restart |
| Using the stick as a normal one again | right-click Start, **Disk Management**, find your stick (check its size), right-click and Delete Volume until it is empty, then New Simple Volume |

## Tell us

Take a picture of the screen, note the machine's make and model and the step (1 to 11), and open an [issue](https://github.com/kirati-ai/phai-os/issues),
or write to us on [Facebook: defahroong](https://www.facebook.com/defahroong) or [LINE: fahroong55](https://line.me/ti/p/~fahroong55).
Check that no password or QR code is in the picture. Report security holes privately: [SECURITY.md](SECURITY.md).

Copyright (c) 2026 Phai Family by Monrak Net (Kirati Kittikhun)
