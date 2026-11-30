# Phai Server ขั้น 1: แผ่น ISO ของไผ่ (blueprint)

> เจ้านายสั่งเริ่ม 2026-11-30 · ส่วนหนึ่งของ [plan.md](plan.md) · อ่านคู่กับ
> `D:\Project.NET\phai-suite\CLAUDE.md` หัวข้อ "Things learned the hard way"

## ตอนนี้ถึงไหน (อัปเดต 2026-11-30 กลางคืน)

| ขั้นตอน (ข้อ 7) | สถานะ |
|---|---|
| 1. ตรวจบน Alpine-Phai | **เสร็จ** `/etc/os-release` เป็นของ package จึงใช้ `/etc/phai-release` แทน |
| 2. `iso/` | **เขียนแล้ว** ยังไม่ได้พิสูจน์ด้วยการ build จนจบ |
| 3. overlay | **เขียนแล้ว** โลโก้ หน้า login firewall motd `/etc/phai-release` |
| 4. `tools/iso-build.sh` | **เขียนแล้ว** build ครั้งแรกไปถึงส่วน kernel 19% แล้ว**หยุดตามที่เจ้านายสั่ง** |
| 5. `tools/iso-test.sh` | **เขียนแล้ว** ยังไม่ได้รัน |
| 6. HANDOFF, commit | ทำทุกครั้งที่จบช่วงงาน |

เจ้านายอนุญาตให้ดาวน์โหลด package ของ Alpine แล้ว แต่สั่งให้ปิด VM ไว้ก่อน เพื่อไม่ให้ชนกับ session อื่น และ "เรายังไม่รีบ"

**ทำต่อเมื่อเจ้านายสั่ง:**
1. เช็กก่อนว่าไม่มี session อื่นใช้ VM **Alpine-Phai** อยู่ (`VBoxManage list runningvms`)
2. `PHAI_TEST_KEY=1 sh tools/iso-build.sh` รันเบื้องหลัง ประมาณ 10 นาทีขึ้นไป
3. `tools/iso-test.sh out/phai-server-0.1.0-x86_64-test.iso bios 2048` แล้ว `efi 2048` แล้ว `bios 1024`
4. build อีกแผ่นโดยไม่มีกุญแจ แล้ว `tools/iso-test.sh out/phai-server-0.1.0-x86_64.iso bios 2048 nokey` (T9)
5. ดูภาพหน้าจอ (T3/T4) จดขนาดแผ่น เวลา build และ RAM (T10) ลง HANDOFF
6. **ปิด VM ทุกตัวที่เปิดเองเมื่อใช้เสร็จ**

## 1. เป้าหมาย

แผ่น ISO ที่ **build จาก repo นี้** บูตขึ้นมาเป็นระบบที่เรียกตัวเองว่า **Phai Server** มีโปรแกรม `phai`
ที่เขียนด้วย Rust อยู่ในแผ่น และใช้งานผ่าน SSH ได้ ขั้นนี้คือ **รากของ OS** ยังไม่ใช่เซิร์ฟเวอร์สำเร็จรูป

**เสร็จเมื่อ** การทดสอบ T1-T10 ในข้อ 8 ผ่านครบ บน VM โดยไม่ต้องแก้มือ

## 2. ขอบเขต

| ทำในขั้นนี้ | ยังไม่ทำ (ขั้นหลัง หรือเป็นของ Phai Suite) |
|---|---|
| แผ่น live ที่บูตได้ทั้ง BIOS และ UEFI | ติดตั้งลงดิสก์ (ขั้น 2: `phai install-disk`) |
| ชื่อและรุ่นของไผ่: `/etc/os-release`, หน้า login, โลโก้ตอนบูต | Apache, PHP, MariaDB, phpMyAdmin |
| `phai` อยู่ในแผ่น `phai status` บอกว่าเป็น Phai Server | ตัวติดตั้งกราฟิก, ตัวติดตั้งผ่านมือถือ, หน้าจอสถานะ |
| เครือข่ายด้วย DHCP, SSH, นาฬิกา (chrony), firewall (nftables), เวลาไทย | หน้าแอดมิน, สำรองข้อมูล |
| สคริปต์ build ตั้งแต่ Windows ถึง VM ในคำสั่งเดียว | ARM (ขั้น 6) |

**Phai Suite ไม่ถูกแตะ:** แผ่นของ Phai Suite ใช้ชื่อ "Phai Server 1.0" และ `EDITION=server|suite` ของมันเอง
repo นี้อ่านบทเรียนและคัดลอกส่วนที่ใช้ได้มา แต่ไม่แก้ไฟล์ใน phai-suite

## 3. สิ่งที่ได้ (ไฟล์ใน repo)

```
phai-server/
  iso/
    build-iso.sh          รันบน Alpine-Phai ในฐานะ root: ได้ out/phai-server-<รุ่น>-x86_64.iso
    mkimg.phai-server.sh  mkimage profile: profile_phai_server
    genapkovl-phai.sh     overlay ที่แผ่น live ใช้ตอนบูต (ไฟล์ ค่าตั้ง service)
    overlay/              ไฟล์ที่ลงไปตามนั้น
      etc/phai-release    ชื่อของไผ่ รูปแบบ os-release (ข้อ 4)
      etc/phai/logo.txt   โลโก้ ASCII
      etc/motd            ข้อความหลัง login (อังกฤษ)
      etc/local.d/phai.start   เขียน /etc/issue ตอนบูต
      usr/local/bin/phai  ใส่ตอน build จาก target/x86_64-unknown-linux-musl/release/phai
  tools/
    iso-build.sh          รันบน Windows (Git Bash): build phai, ส่งไป VM, build ISO, เอา ISO กลับ
    iso-test.sh           รันบน Windows: ใส่ ISO ใน VM ทดสอบ บูต ตรวจ T3-T9 เก็บภาพหน้าจอ
```

**รุ่นมีที่เดียว:** `version` ใน `Cargo.toml` (ตอนนี้ 0.1.0 ใช้เต็มทั้งสามหลักทุกที่) `build-iso.sh` อ่านจากตรงนั้น
`phai --version`, `/etc/os-release`, ชื่อไฟล์ ISO และโลโก้ จึงตรงกันเสมอ

## 4. ชื่อของไผ่ในระบบ

`/etc/os-release` ตามสเปก os-release ของ freedesktop.org:

```
NAME="Phai Server"
ID=phai
ID_LIKE=alpine
VERSION_ID=0.1.0
VERSION="0.1.0"
PRETTY_NAME="Phai Server 0.1.0"
VARIANT="Server"
VARIANT_ID=server
HOME_URL="https://monrak.net/"
ANSI_COLOR="0;32"
```

- `ID_LIKE=alpine` บอกโปรแกรมอื่นว่าใช้วิธีของ Alpine ได้ (`apk` ยังใช้ได้ตามเดิม)
- Phai Desktop จะใช้ไฟล์เดียวกัน ต่างแค่ `NAME`, `PRETTY_NAME`, `VARIANT` และ `VARIANT_ID=desktop`
- **ตรวจแล้ว 2026-11-30 (ขั้นตอน 1 ในข้อ 7) บน Alpine 3.24.3:** `/etc/os-release` เป็น link ไปที่
  `/usr/lib/os-release` และ **ทั้งสองไฟล์เป็นของ package `alpine-release`** อัปเดตเมื่อไหร่จะเขียนทับ
  - **จึงใส่ชื่อของไผ่ไว้ที่ `/etc/phai-release`** รูปแบบเดียวกับ os-release (เนื้อหาข้างบน) ไม่แตะ `/etc/os-release`
  - `phai-sys` อ่าน `/etc/phai-release` ก่อน (`parse_release`, มีเทสต์แล้ว) ถ้าไฟล์นั้นไม่มี `NAME=` เช่น
    `/etc/phai-release` ของ Phai Suite ที่เป็นบรรทัดเดียว "Phai Server 1.0" จะใช้ชื่อจาก `/etc/os-release` แทน
  - ผลคือโปรแกรมอื่นยังเห็นว่าเป็น Alpine (ซึ่งตรงกับความจริง) ส่วน `phai` และหน้าจอของไผ่บอกว่าเป็น Phai Server

## 5. โปรแกรม `phai` ในแผ่น

- build บน Windows: `cargo build --offline --release --target x86_64-unknown-linux-musl`
  ได้ static-pie ไม่พึ่งไลบรารีในเครื่อง (ทดสอบแล้ว 2026-11-30: 432 KB รันบน Alpine 3.24 ได้)
- `tools/iso-build.sh` คัดลอกไปที่ `iso/overlay/usr/local/bin/phai` ก่อนส่งไป VM (ไฟล์นี้ไม่เข้า git)
- `genapkovl-phai.sh` ตั้ง mode 0755 เอง เพราะคัดลอกผ่าน Windows แล้ว mode หาย (บทเรียนของ Phai Suite)
- ไม่ชนกับ `phai-status` / `phai-install` ของ Phai Suite เพราะชื่อต่างกัน

## 6. package ในแผ่น

เริ่มจาก `profile_standard` ของ Alpine เหมือน Phai Suite แต่ตัดเหลือเท่าที่รากของ OS ต้องใช้:

| กลุ่ม | package | ทำไม |
|---|---|---|
| kernel | `linux-lts`, `linux-firmware-none` + รายการ firmware ของ Phai Suite (rtl_nic, i915, xe, amdgpu, radeon), `intel-ucode`, `amd-ucode` | มินิพีซีจริง ไม่เอา linux-firmware ทั้งก้อน |
| บูต | `syslinux` (BIOS), `grub`, `grub-efi`, `efibootmgr`, `dosfstools` | BIOS และ UEFI, และเตรียมไว้ให้ขั้น 2 ติดตั้งลงดิสก์ได้โดยไม่มีเน็ต |
| เครือข่าย | `dhcpcd`, `ifupdown-ng`, `openssh`, `chrony`, `nftables`, `nftables-openrc` | เข้าถึงจากเครื่องอื่นได้ เวลาถูก firewall ปิดทุกอย่างยกเว้น SSH |
| อื่นๆ | `tzdata`, `mkinitfs`, `lsblk` | เวลาไทย, ขั้น 2 |

ไม่มี sway, WebKit, Python, Apache, PHP, MariaDB ในขั้นนี้ คาดว่าแผ่นเล็กกว่าของ Phai Suite (737 MiB)
มาก แต่ขนาดจริงต้องวัดตอน build แล้วจดลง HANDOFF

## 7. ลำดับงาน

1. **ตรวจบน Alpine-Phai:** เจ้าของ `/etc/os-release` (ข้อ 4), สคริปต์ mkimage ของ 3.24 ยังเป็นแบบที่ Phai Suite ใช้
2. **`iso/`:** คัดลอก `build-iso.sh`, `mkimg.phai.sh`, `genapkovl-phai.sh` จาก phai-suite แล้วตัด
   `EDITION`, phpMyAdmin, ERP, Desk, กราฟิก และหน้าจอสถานะออก เปลี่ยนชื่อ profile เป็น `phai_server`
   และ `image_name="phai-server"`, label `phai-server <รุ่น> x86_64`, ชื่อในเมนูบูต "Phai Server <รุ่น>"
3. **overlay:** `os-release`, โลโก้ "Phai Server" (รุ่นใส่ตอน build), `phai.start` ที่เขียน `/etc/issue`
   (โลโก้ ชื่อเครื่อง IP และ "Phai Server 0.1.0 - based on Alpine Linux 3.24.x"), firewall เปิดแค่ port 22
4. **`tools/iso-build.sh`:** build `phai` → คัดลอกลง overlay → เปิด VM ถ้าปิดอยู่ → `scp` iso/ ไป
   `/root/phai-server/` → รัน `build-iso.sh` → `scp` ISO กลับมาที่ `out/` → ปิด VM ถ้าเปิดเอง
5. **`tools/iso-test.sh`:** ใส่ ISO ใน VM ของตัวเองชื่อ Phai-OS-Server-Test (สร้างให้ถ้ายังไม่มี SSH ที่ port 2224 ไม่ใช้ Phai-Server-Test ของ Phai Suite) → บูต → ตรวจ T3-T10 → เก็บภาพหน้าจอใน `out/shots/`
6. เขียน HANDOFF, commit

**กุญแจ SSH สำหรับทดสอบ:** แผ่น live ไม่มีกุญแจ SSH ของใคร `iso-build.sh` ใส่ public key ของเครื่องนี้
ลงแผ่นเฉพาะเมื่อสั่ง `PHAI_TEST_KEY=1` เท่านั้น แผ่นที่จะแจกต้อง build โดยไม่มีตัวแปรนี้ และ T9 ตรวจว่าไม่มีกุญแจ

## 8. การทดสอบ (เสร็จเมื่อผ่านครบ)

| # | ตรวจอะไร | วิธี |
|---|---|---|
| T1 | เทสต์ของ Rust ผ่าน | `cargo test --offline` |
| T2 | build ISO จากศูนย์ได้ | `tools/iso-build.sh` จบด้วย exit 0, จดขนาดและเวลา |
| T3 | บูตแบบ BIOS ถึงหน้า login | VM firmware BIOS, `VBoxManage controlvm ... screenshotpng` เห็นโลโก้และ "Phai Server 0.1.0" |
| T4 | บูตแบบ UEFI ถึงหน้า login | `VBoxManage modifyvm --firmware efi` แล้วตรวจแบบเดียวกัน |
| T5 | `phai status` บอกว่าเป็น Phai Server | ผ่าน SSH (`PHAI_TEST_KEY=1`): บรรทัดแรกมี "Phai Server 0.1.0" |
| T6 | รุ่นตรงกันทุกที่ | `phai --version`, `VERSION_ID` ใน `/etc/phai-release`, ชื่อไฟล์ ISO, หน้าบูต = รุ่นใน Cargo.toml |
| T7 | ยังเป็น Alpine ที่ใช้ได้ | `apk --version`, `ID_LIKE=alpine` ใน `/etc/phai-release`, `rc-status` ไม่มี service ที่ล้ม |
| T8 | เวลาไทย เครือข่าย firewall | `date` เป็น +07, ได้ IP จาก DHCP, `nft list ruleset` เปิดแค่ 22 |
| T9 | เครื่อง RAM 1 GB บูตได้ และแผ่นปกติไม่มีกุญแจทดสอบ | VM 1024 MB; build อีกแผ่นโดยไม่มี `PHAI_TEST_KEY` แล้วตรวจ `/root/.ssh` ว่าง |
| T10 | RAM ตอนว่างไม่เกิน 100 MiB (เป้าใน plan.md รอเจ้านายยืนยัน) | VM 2 GB บูตแล้วรอ 1 นาที `phai status` บรรทัด Memory จดผลลง HANDOFF พร้อม 5 process ที่ใช้มากที่สุด |

## 9. บทเรียนจาก Phai Suite ที่ใช้ในขั้นนี้

- `mkimage.sh` ไม่ยอมรันเป็น root: ใช้ผู้ใช้ `phaibuild` และกุญแจ `abuild-keygen -n`
- สคริปต์ของ Alpine โหลดจาก GitLab ก่อน ถ้าไม่ได้ใช้ GitHub mirror และลองซ้ำเมื่อ mirror ปฏิเสธ
- `TMPDIR` ต้องอยู่บนดิสก์ เพราะ `/tmp` เป็น RAM และเล็กเกินสำหรับ firmware
- `update-kernel` ต้องแก้สำเนาส่วนตัว (ตัด `linux-firmware` ทั้งก้อน) ไม่แก้ของเครื่อง build
- busybox getty อ่าน `\` และ `%` ใน `/etc/issue` เป็นคำสั่ง: เครื่องหมาย `\` ในโลโก้ต้องเขียนซ้อน
- ไฟล์ที่รันบน Linux ต้องเป็น LF (`.gitattributes` บังคับแล้ว) ตรวจ shell ด้วย `sh -n` บน VM
- `/tmp` ของ Alpine-Phai รันโปรแกรมไม่ได้: ทดสอบใน `/root`
- `pkill -f` ผ่าน SSH ไปเจอคำสั่ง SSH เอง: ใช้ `pkill -x`

## 10. ต้องขออนุญาตเจ้านายก่อนทำขั้นตอน 2-5

**การ build ISO ต้องดาวน์โหลดจากอินเทอร์เน็ตบน VM:** package ของ Alpine 3.24 จาก `dl-cdn.alpinelinux.org`
และสคริปต์ mkimage จาก GitLab/GitHub ของ Alpine แบบเดียวกับที่ Phai Suite ทำทุกครั้งที่ build
กฎของ repo นี้คือต้องถามก่อนดาวน์โหลด จึงรอคำตอบของเจ้านายก่อนเริ่มขั้นตอน 2

## 11. เรื่องที่ยังเปิดอยู่

- **รุ่น 0.1** ไม่ชนกับ "Phai Server 1.0" ของ Phai Suite แต่ชื่อเหมือนกันอาจทำให้คนสับสน
  จะใช้ชื่อนี้ต่อหรือไม่ เป็นคำถามข้อ 3 ใน plan.md
- **ติดตั้งลงดิสก์** อยู่ขั้น 2 ระหว่างนี้แผ่นใช้แบบ live (รันจาก RAM) เท่านั้น
