<p align="center">
<img src="assets/mark/phai-os-logo.svg" width="128" height="128" alt="Phai OS logo">
</p>

<h1 align="center">ระบบปฏิบัติการไผ่ · Phai OS</h1>

<p align="center">
<b>ภาษาไทย</b> · <a href="README.en.md">English</a>
</p>

<p align="center">
<img alt="stage" src="https://img.shields.io/badge/stage-1.0%20Preview-orange">
<img alt="licence" src="https://img.shields.io/badge/licence-GPL--2.0--or--later-blue">
<img alt="arch" src="https://img.shields.io/badge/arch-x86--64%20%C2%B7%20ARM64%20(Server%2C%20in%20progress)-lightgrey">
</p>

<p align="center">
<img src="docs/pictures/cover.webp" alt="ระบบปฏิบัติการไผ่ · Phai OS 1.0 Preview: เดสก์ท็อปไผ่และเซิร์ฟเวอร์ไผ่">
</p>

> **ปณิธานของเรา:** อยากให้ออฟฟิศขนาดเล็กและ SME ได้ใช้งานเป็นหลัก **ไทยทำ ไทยใช้ เงินทองไม่รั่วไหล**

ระบบปฏิบัติการไผ่เป็นระบบปฏิบัติการภาษาไทยมาก่อน มีสองรุ่นในที่เก็บนี้:

- **เซิร์ฟเวอร์ไผ่ · Phai Server** เซิร์ฟเวอร์ของสำนักงาน ติดตั้งจากแผ่นเดียวโดยไม่ต้องต่ออินเทอร์เน็ต ดูแลผ่านหน้าจอกราฟิก
  จัดการเซิร์ฟเวอร์ หรือหน้าเว็บภาษาไทย `/phai/`
- **เดสก์ท็อปไผ่ · Phai Desktop** คอมพิวเตอร์สำหรับบ้าน โรงเรียน และสำนักงาน พิมพ์และแสดงภาษาไทยได้ตั้งแต่ติดตั้ง

ทั้งสองรุ่นใช้ kernel ของ Linux บน Alpine Linux 3.24 ส่วนที่เป็นของไผ่เอง (ตัวติดตั้ง daemon บริการของเซิร์ฟเวอร์ display server
โปรแกรม) เขียนด้วย Rust จากสเปก ทำงานได้โดยไม่ต้องต่ออินเทอร์เน็ต ข้อมูลอยู่ในเครื่อง ความต่างของสองรุ่น: [docs/editions.md](docs/editions.md)

> **รุ่นทดลอง (Preview)** ใช้ลองเท่านั้น ยังไม่ใช่สำหรับงานจริง ใช้ใน LAN อย่าเปิดสู่อินเทอร์เน็ต ข้อมูลอาจหาย
> ลำดับรุ่น: Preview → Alpha → Beta → RC → 1.0

## ดาวน์โหลด

ใช้ฟรี ไม่ต้องสมัครสมาชิก กดลิงก์ยาวๆ ของรุ่นที่ต้องการ แล้วไฟล์จะเริ่มโหลดทันที

### เดสก์ท็อปไผ่ · Phai Desktop

สำหรับคอมพิวเตอร์ที่บ้าน โรงเรียน และสำนักงาน (ไฟล์ 1.60 GB)

**<https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-desktop-1.0.1-preview-x86_64.iso>**

### เซิร์ฟเวอร์ไผ่ · Phai Server

สำหรับทำเครื่องเซิร์ฟเวอร์ของสำนักงาน (ไฟล์ 1.40 GB)

**<https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-server-1.0.1-preview-x86_64.iso>**

### ทำ USB ไผ่ · Phai USB

โปรแกรมบน Windows สำหรับเขียนไฟล์ข้างบนลง USB ปุ่มเดียว (ไฟล์ 7.6 MB ไม่ต้องติดตั้ง)

**<https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-usb.exe>**

### โหลดเสร็จแล้วทำอะไรต่อ

1. เตรียม USB ขนาด 4 GB ขึ้นไป (ข้อมูลใน USB จะถูกลบทั้งหมด)
2. เปิด **ทำ USB ไผ่** เสียบ USB แล้วกด **ทำ USB** (Windows จะเตือนว่าไม่รู้จักผู้เผยแพร่ เพราะยังไม่มีใบรับรองลายเซ็นโค้ด)
3. เปิดเครื่องจาก USB แล้วทำตามหน้าจอภาษาไทย **ดิสก์ที่เลือกติดตั้งจะถูกล้างทั้งลูก** สำรองข้อมูลก่อน

ทำตามทีละขั้นพร้อมรูปได้ที่ **[คู่มือติดตั้ง](INSTALL.md)**

<details>
<summary>ตรวจว่าไฟล์มาครบ (SHA-256)</summary>

```text
2904e7fd2fb1052d89653888f91354f540d4078e83d84a93c23e42aff4489003  phai-desktop-1.0.1-preview-x86_64.iso
c06aa054d69f1cab45626c35493f8a5931e65de613552659d998620a322c49f0  phai-server-1.0.1-preview-x86_64.iso
7e509b00d642f7f65f9157e8af6e20e4fb2c067048290debecb3c26156cfa7fd  phai-usb.exe
```

ไฟล์ทั้งหมดและบันทึกรุ่น: <https://github.com/kirati-ai/phai-os/releases/tag/v1.0.1-preview>

</details>

## หน้าจอ

| หน้าเข้าสู่ระบบ | เดสก์ท็อปไผ่: คู่มือในเครื่อง |
|---|---|
| ![หน้าเข้าสู่ระบบ](website/public/shots/install-7-login.webp) | ![เดสก์ท็อปไผ่: คู่มือในเครื่อง](website/public/shots/desktop-help-grove.webp) |
| เดสก์ท็อปไผ่: ศูนย์โปรแกรม | เดสก์ท็อปไผ่: สลับหน้าต่าง |
| ![เดสก์ท็อปไผ่: ศูนย์โปรแกรม](website/public/shots/desktop-center-grove.webp) | ![เดสก์ท็อปไผ่: สลับหน้าต่าง](website/public/shots/desktop-alttab-grove.webp) |
| เซิร์ฟเวอร์ไผ่: ภาพรวม | เซิร์ฟเวอร์ไผ่: ประสิทธิภาพ |
| ![เซิร์ฟเวอร์ไผ่: ภาพรวม](website/public/shots/server-overview-grove.webp) | ![เซิร์ฟเวอร์ไผ่: ประสิทธิภาพ](website/public/shots/server-performance-grove.webp) |
| เซิร์ฟเวอร์ไผ่: เพิ่มบริการ | ตัวติดตั้งภาษาไทย |
| ![เซิร์ฟเวอร์ไผ่: เพิ่มบริการ](website/public/shots/server-roles-grove.webp) | ![ตัวติดตั้งภาษาไทย](website/public/shots/install-1-disk.webp) |

**เดสก์ท็อปไผ่เปลี่ยนได้ 12 ธีม**

![เดสก์ท็อปไผ่เปลี่ยนได้ 12 ธีม](docs/pictures/themes.webp)

ภาพวาดด้วยโค้ดของ Phai OS และจากแผ่นทดสอบรุ่นก่อนใน QEMU ข้อมูลในจอเป็นตัวอย่าง

## สถานะ

อัปเดต 25 ธันวาคม 2569

คำว่า **เสร็จ** ในตารางนี้หมายถึงลองบนเครื่องเสมือน (QEMU หรือ VirtualBox) แล้ว

### ลองบนเครื่องจริงแล้ว

โน้ตบุ๊ก Dell Vostro 14-5459 (Intel Core i3-6100U, RAM 8 GB) ติดตั้งจาก USB ทั้งสองรุ่น และ Lenovo C340 ของผู้ใช้หนึ่งเครื่อง

| รุ่น | ที่เห็นจริง |
|---|---|
| เดสก์ท็อปไผ่ 1.0.0 Preview (24 ธันวาคม 2569) | ติดตั้งและเข้าเดสก์ท็อปได้; ใช้ RAM 195 จาก 7830 MiB หลังเปิดเครื่อง 2 นาที; บริการครบใน 10.4 วินาทีหลัง kernel เริ่ม; ใช้ดิสก์ 2.2 GB; ต่อ Wi-Fi ได้; ไฟร์วอลล์ทำงาน; ให้ช่างเข้าดูแลจากอีกเครื่องได้ |
| เดสก์ท็อปไผ่ 1.0.0 Preview บน Lenovo C340 (Core i3-3240, RAM 4 GB, ปี 2013; 25 ธันวาคม 2569) | ติดตั้งจบ แต่เปิดเครื่องไม่ขึ้น (Error 1962) ทั้งแบบ UEFI และ Legacy; ตัวติดตั้ง 1.0.1 แก้แล้วและผ่านในเครื่องเสมือน **ยังไม่ได้ลองซ้ำบนเครื่องนี้** |
| เซิร์ฟเวอร์ไผ่ (23 ธันวาคม 2569) | ติดตั้งได้; เปิดหน้า `/phai/` จากคอมเครื่องอื่นในวงแลนได้; ใช้ RAM 248 จาก 7830 MiB |

ยังไม่ได้ลองบนเครื่องจริง: เปิดทิ้งไว้นานๆ, พับจอแล้วพักเครื่อง, บลูทูธ, เครื่องพิมพ์ และคอมยี่ห้ออื่นอีกมาก

### เซิร์ฟเวอร์ไผ่

| ส่วน | สถานะ |
|---|---|
| แผ่น ISO บูต BIOS และ UEFI, ติดตั้งลงดิสก์โดยไม่ต่อเน็ต, ไฟดับระหว่างติดตั้ง | เสร็จ |
| `phaid` daemon กลาง, หน้าเว็บ `/phai/`, หน้าจอกราฟิก จัดการเซิร์ฟเวอร์ | เสร็จ |
| สำรองข้อมูลแบบเข้ารหัส และกู้คืน (สำรองก่อนกู้ทุกครั้ง) | เสร็จ (ตอนนี้สำรองลงดิสก์เดียวกัน) |
| อัปเดตที่ลงลายเซ็น Ed25519 ไฟดับกลางทางแล้วทำต่อได้ | เสร็จ |
| DHCP, DNS | เสร็จ |
| เว็บเซิร์ฟเวอร์ | เสร็จ |
| ฐานข้อมูล ฐานข้อมูลไผ่ · Phai SQL (โปรโตคอล MySQL) | เสร็จ จะมีในแผ่นรุ่นต่อๆ ไป |
| ไฟร์วอลล์ (ปิดทุกพอร์ตยกเว้นบริการที่เปิด), เวลา, cron, SSH ของไผ่ | เสร็จ |
| แชร์ไฟล์ SMB 2/3 | บางส่วน: ลองกับ cifs ของ Linux แล้ว ยังไม่เคยลองกับ Windows จริง |
| ไดเรกทอรี (คน กลุ่ม สิทธิ์) | บางส่วน: Desktop เข้าระบบด้วยบัญชีของสำนักงานได้ |
| จดหมาย SMTP, IMAP, DKIM, SPF, DMARC | บางส่วน: ยังไม่มีเว็บเมล ยังไม่ได้ส่งถึงผู้ให้บริการเมลข้างนอก |
| เครื่องพิมพ์กลาง (IPP), ศูนย์ใบรับรองภายใน (ACME, CRL) | บางส่วน: ยังไม่ได้ลองกับเครื่องพิมพ์จริง |
| เข้ารหัสดิสก์ LUKS2 และเปิดเองด้วย TPM 2.0 | มีในโค้ด เขียนจากสเปก ([docs/disk-encryption.md](docs/disk-encryption.md)) |
| ARM64 | บางส่วน: ทุกโปรแกรม build เป็น aarch64 ได้, แผ่น ARM Preview รอแพ็กเกจของ Alpine สำหรับ aarch64 |

### เดสก์ท็อปไผ่

| ส่วน | สถานะ |
|---|---|
| display server ของไผ่ เขียนจากสเปกของ Wayland, จอผ่าน DRM/KMS | เสร็จ (โปรแกรม Wayland ของคนอื่นอย่าง foot ใช้ได้) |
| ตัวอักษรไทย: สระและวรรณยุกต์ถูกที่ ตัดคำไทย (OpenType GSUB/GPOS ของไผ่เอง) | เสร็จ |
| แป้นพิมพ์เกษมณีและปัตตะโชติ สลับด้วยปุ่ม ~ | เสร็จ |
| ตัวติดตั้งภาษาไทย | เสร็จ |
| ทุกหน้าจอของเดสก์ท็อปเป็นฟอร์มที่ออกแบบใน สตูดิโอไผ่ · Phai Studio | เสร็จ |
| โปรแกรมของไผ่: ไฟล์ ดูรูป สมุดจด เครื่องคิดเลข ฟอนต์ ช่วยเหลือ ศูนย์โปรแกรม ผู้ใช้ เพลงไผ่ วิดีโอไผ่ | บางส่วน |
| ไฟร์วอลล์ ปิดทุกพอร์ต (พอร์ต 22 เปิดเฉพาะตอนเปิด ให้ช่างเข้าดูแล) | เสร็จ (ทำงานบนเครื่องจริงแล้ว) |
| Wi-Fi, เสียง, บลูทูธ, พักเครื่อง | บางส่วน: บนเครื่องจริงต่อ Wi-Fi ได้ และระบบเห็นการ์ดเสียงกับบลูทูธ แต่ยังไม่ได้ลองครบทุกอย่าง; หูฟังและลำโพงบลูทูธยังใช้ไม่ได้ |
| ธีมสี สว่างและมืด และชุดธีมพร้อมภาพพื้นหลัง | บางส่วน: ลองใน QEMU แล้วบางชุด |
| วาดด้วยการ์ดจอ | บางส่วน: แผ่น Preview วาดด้วย CPU |

เบราว์เซอร์และงานเอกสาร: แผ่นยังใช้ Firefox ESR และ LibreOffice ของ Alpine ไปก่อน
โปรแกรมอื่นของไผ่ (ฐานข้อมูลไผ่, สตูดิโอไผ่, สตูดิโอฐานข้อมูลไผ่, รีโมทไผ่, ภาษาไผ่ · PHS) ยังไม่อยู่บนแผ่นรุ่น Preview จะมีในรุ่นต่อๆ ไป

### ข้อจำกัดที่รู้แล้ว

- ลองบนเครื่องจริงมาแล้วแค่เครื่องเดียว (ตารางข้างบน) เครื่องอื่นอาจเจอปัญหาที่เรายังไม่เห็น
- ตัวบูตยังไม่ได้ลงลายเซ็น ต้องปิด Secure Boot
- ยังไม่เคยมี Windows เชื่อมต่อแชร์ไฟล์ SMB ของไผ่
- อัปเดตของไผ่ยังไม่เปลี่ยน kernel ให้ และบนเดสก์ท็อป พาร์ทิชันบูต (252 MB) เหลือที่ราว 43 MB
- แผ่น Preview ใช้ kernel และแพ็กเกจของ Alpine ช่องโหว่ของ Alpine จึงเป็นของแผ่นนี้ด้วยจนกว่าจะส่งอัปเดต

## ความปลอดภัย

- **ปิดไว้ก่อน:** ไฟร์วอลล์เปิดพอร์ตให้เฉพาะบริการที่เปิดอยู่ SSH ปิดอยู่จนกว่าจะใส่กุญแจ (ตอนติดตั้งหรือในแผงควบคุม)
  หรือเจ้าของเปิด "ให้ช่างเข้าดูแล" ที่หน้าจอ ซึ่งปิดเองในหนึ่งชั่วโมง ([docs/ssh-access.md](docs/ssh-access.md)) พอร์ต 22 เปิดเฉพาะตอนนั้น
  บัญชีที่รหัสผ่านว่างถูกล็อกบนแผ่น live และ root บนดิสก์ที่ติดตั้งแล้วไม่รับรหัสผ่าน
- บริการเครือข่ายรันโดยไม่ใช้ root ชุดสำรองเข้ารหัส อัปเดตต้องมีลายเซ็น
- แจ้งช่องโหว่: [SECURITY.md](SECURITY.md) · ผลทดสอบของแต่ละประตูที่หันออกเครือข่าย: [docs/cert](docs/cert/README.md)
- ช่องโหว่ที่รู้แล้วบนแผ่น Preview (รวม FFmpeg CVE-2026-151040 และ CVE-2026-156405 ที่ยังเปิดอยู่บน Desktop): [SECURITY.md](SECURITY.md)
- **แจ้งช่องโหว่แบบส่วนตัว** ด้วยปุ่ม Report a vulnerability ในแท็บ Security อย่าเปิด issue สาธารณะ ([SECURITY.md](SECURITY.md))

## ลองใช้

**ดาวน์โหลด:** [Desktop](https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-desktop-1.0.1-preview-x86_64.iso) · [Server](https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-server-1.0.1-preview-x86_64.iso) · [SHA256SUMS](https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/SHA256SUMS)

**เครื่องที่ต้องมีอย่างน้อย:** x86-64, RAM 2 GB (แนะนำ 4 GB), ดิสก์ 20 GB, บูต BIOS หรือ UEFI (ปิด Secure Boot)
การติดตั้งจะล้างดิสก์ที่เลือกทั้งลูก

**ลงเครื่องจริง:** ทำตาม **[คู่มือติดตั้ง](INSTALL.md)** ทีละขั้นพร้อมรูป ตั้งแต่ทำ USB จนเข้าระบบครั้งแรก
(ย่อ: เขียน ISO ลง USB ด้วย ทำ USB ไผ่ (บน Linux ใช้ `dd`) บูตจาก USB หน้าติดตั้งภาษาไทยเปิดเอง)

**ลองใน QEMU บน Linux** (ตัวอย่าง):

```sh
qemu-img create -f qcow2 phai.qcow2 20G
qemu-system-x86_64 -enable-kvm -m 4096 -smp 2 -device virtio-vga \
  -cdrom phai-desktop-1.0.1-preview-x86_64.iso -drive file=phai.qcow2,if=virtio -boot d \
  -nic user,model=virtio-net-pci
```

สคริปต์ที่ทีมใช้ทดสอบเอง (Git Bash บน Windows กับ WHPX): `desktop/tools/qemu-vm.sh`, `server/tools/iso-test.sh`

## Build จากซอร์ส

clone ที่เก็บนี้อย่างเดียวก็ build ได้: crate ของโครงการไผ่อื่นที่ Phai OS ใช้ มีสำเนาอยู่ใน [vendor/](vendor/README.md)

```sh
git clone https://github.com/kirati-ai/phai-os && cd phai-os
sh tools/fork-setup.sh        # วางสำเนาใน vendor/ ไว้ข้าง phai-os
cargo fetch                   # ครั้งแรก ดึง crate จาก crates.io (รายชื่อและใบอนุญาต: vendor/CRATES-IO.txt)
cargo build --offline
cargo test --offline
```

ที่วัดไว้จาก clone ใหม่บน Windows (debug, เครื่องกำลัง build อย่างอื่นด้วย): `cargo build --offline` 10 นาที 47 วินาที

- **โปรแกรม Linux** (static, musl, ไม่ต้องมี C toolchain): `cargo build --offline --release --target x86_64-unknown-linux-musl`
  (หรือ `aarch64-unknown-linux-musl`)
- เทสต์สองข้อของ phai-crypto อ่านโปรแกรม Linux ที่ build แล้ว ต้องมี `rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl` ก่อน ไม่อย่างนั้นสองข้อนี้จะไม่ผ่าน
- คอมเมนต์ในโค้ดอ้างถึงเอกสารออกแบบภายใน (`docs/blueprint.md`, `docs/decisions.md`, `docs/security.md`, `HANDOFF.md`) ซึ่งไม่ได้เผยแพร่ในที่เก็บนี้
- **ดูหน้าจอเดสก์ท็อปเป็นภาพบนเครื่องไหนก็ได้:** `cargo run -p phai-display --example preview -- desktop.png`

### แผ่น ISO ทั้งสองรุ่น

ต้องมีเครื่อง **Alpine Linux 3.24 (x86_64)** หนึ่งเครื่องไว้ประกอบแผ่น: เครื่องจริง VM หรือเซิร์ฟเวอร์เช่าก็ได้ ต่อเน็ตได้ และมีที่ว่างราว 10 GB
(สคริปต์ติดตั้งเครื่องมือและดึงแพ็กเกจของ Alpine เอง)

1. ลง Alpine บนเครื่องนั้นด้วย `setup-alpine` แล้วใส่กุญแจ SSH ของเครื่องที่ใช้ build ใน `/root/.ssh/authorized_keys`
2. ที่เครื่องที่ใช้ build (Linux หรือ Git Bash บน Windows): `rustup target add x86_64-unknown-linux-musl`
3. ทำแผ่น:

```sh
PHAI_BUILD_HOST=ที่อยู่เครื่อง-alpine PHAI_BUILD_KEY=~/.ssh/id_ed25519 sh tools/iso-build-all.sh
```

แผ่นอยู่ที่ `desktop/out/` และ `server/out/` พร้อม `SHA256SUMS` เลือกรุ่นเดียวด้วย `EDITIONS=server` หรือ `EDITIONS=desktop` พอร์ต SSH อื่นใช้ `PHAI_BUILD_PORT`
ทุกอย่างบนแผ่นมาจากที่เก็บนี้และแพ็กเกจของ Alpine ไม่ต้องมีที่เก็บอื่น

## โครงสร้างที่เก็บ

| ที่ | คืออะไร |
|---|---|
| `crates/` | crate ของ Rust: ใช้ร่วมกัน (`phaid`, `phai`, `phai-install`, `phai-crypto`, `phai-font`...), ของ Server (`phai-smb`, `phai-dhcp`, `phai-dns`, `phai-mail-server`, `phai-roles`...), ของ Desktop (`phai-wayland`, `phai-drm`, `phai-input`, `phai-display`...), โปรแกรมบน Windows สำหรับทำ USB ติดตั้ง (`phai-usb`, `phai-stick`) |
| `server/`, `desktop/` | แผ่น ISO และเครื่องมือ build กับทดสอบของแต่ละรุ่น |
| `roles/` | รายการไฟล์ของแต่ละรุ่นบนแผ่น |
| `vendor/` | สำเนา crate จาก สตูดิโอไผ่, ฐานข้อมูลไผ่ และ ภาษาไผ่ · PHS ([vendor/README.md](vendor/README.md)) |
| `assets/` | ไอคอน เครื่องหมายไผ่ ฟอนต์ (OFL) |
| `docs/` | รูปแบบไฟล์ โปรโตคอล และวิธีทำงานของแต่ละส่วน |
| `website/` | ซอร์สของเว็บไซต์ phai-os.monrak.net |
| `tools/` | build ทั้งสองแผ่น, ตั้งค่า fork, คัดลอก vendor/ |

## ร่วมพัฒนา

พบปัญหาหรืออยากเสนออะไร เปิด issue บอกได้เลย ที่เก็บนี้ไม่รับ pull request จากภายนอก แต่ใช้ GPL-2.0-or-later จึง fork ไปแก้และพัฒนาต่อเองได้ โค้ดในนี้เขียนตามนี้:

- ส่วนของไผ่เขียนจากสเปก ไม่ห่อโปรแกรมของคนอื่น ทุกชิ้นมี test เทียบกับสเปกหรือโปรแกรมอ้างอิง
- หน้าจอของ Desktop และ Server เป็นฟอร์ม `.phf` ของสตูดิโอไผ่ ไฟล์ `*_ui.rs` สตูดิโอเขียนให้ อย่าแก้ด้วยมือ
- ข้อความที่คนอ่านเป็นภาษาไทย ข้อความบน console เป็นภาษาอังกฤษ ไฟล์ที่รันบน Linux ใช้ LF
- `vendor/` ไม่แก้ด้วยมือ (`sh tools/vendor-sync.sh` คัดลอกใหม่จากที่เก็บต้นทาง)
- ช่องโหว่ แจ้งแบบส่วนตัวตาม [SECURITY.md](SECURITY.md)

## สนับสนุน

ระบบปฏิบัติการไผ่ใช้ฟรี และจะฟรีต่อไป ไม่มีส่วนไหนล็อกไว้รอเงิน ใครอยากช่วยให้ทำต่อได้นานๆ สนับสนุนผ่านพร้อมเพย์หรือโอนเข้าบัญชีได้ตามสะดวก
ก่อนโอนดูให้ชื่อผู้รับเป็น นาย กีรติ กิจติคุณ

<img src="docs/support/promptpay.png" width="300" alt="QR พร้อมเพย์ ชื่อบัญชี นาย กีรติ กิจติคุณ">

| ธนาคาร | ชื่อบัญชี | เลขที่บัญชี |
|---|---|---|
| กรุงศรี (ธนาคารกรุงศรีอยุธยา) ออมทรัพย์ | นาย กีรติ กิจติคุณ | 510-1-20415-4 |

ไม่ใช่เงินก็ช่วยได้มาก: กดดาวให้ที่เก็บนี้ ลองติดตั้งแล้วบอกว่าติดตรงไหน หรือเปิด issue เล่าให้ฟัง ขอบคุณครับ

## ติดต่อ

[Facebook: defahroong](https://www.facebook.com/defahroong) · [LINE: fahroong55](https://line.me/ti/p/~fahroong55) · [Issues](https://github.com/kirati-ai/phai-os/issues)

## ใบอนุญาต

ระบบปฏิบัติการไผ่ (Phai Server และ Phai Desktop) อยู่ภายใต้ GNU General Public License รุ่น 2 หรือใหม่กว่า
(GPL-2.0-or-later, [LICENSE](LICENSE)) รุ่นที่ build ด้วย feature `gpu` ของ phai-display แจกภายใต้ GPL รุ่น 3
([LICENSES/GPL-3.0.txt](LICENSES/GPL-3.0.txt)) crate ของโครงการไผ่อื่นใน `vendor/` อยู่ภายใต้ใบอนุญาตไผ่ 1.1 หรือ GPL-2.0-or-later
แล้วแต่ผู้รับเลือก ส่วนที่คนอื่นทำใช้ใบอนุญาตของตัวเอง ([NOTICE](NOTICE))

GPL ให้สิทธิ์ในโค้ด ไม่ได้ให้ชื่อ: ชื่อ "ไผ่" / "Phai", "ระบบปฏิบัติการไผ่" / "Phai OS" และเครื่องหมายไผ่ ฉบับที่แก้แล้วแจกจ่ายใช้ชื่อและเครื่องหมายอื่น
(บอกว่า "สร้างจาก Phai OS" ได้) รายละเอียดใน [NOTICE](NOTICE)

ระบบปฏิบัติการไผ่เป็นส่วนหนึ่งของ [ตระกูลไผ่ · Phai family](https://github.com/kirati-ai)

Copyright (c) 2026 Phai Family by Monrak Net (Kirati Kittikhun)
