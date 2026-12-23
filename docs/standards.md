# Phai OS: มาตรฐานที่ใช้ และข้อตกลงของไผ่

> หน้าเดียวที่บอกว่า ระบบปฏิบัติการไผ่ · Phai OS ทั้งสองบทบาท (Phai Server และ Phai Desktop) ทำตามมาตรฐานอะไร
> ใช้ที่ไหน ทดสอบกับอะไร และข้อตกลงของไผ่เองที่สองบทบาทใช้ร่วมกัน
>
> ทุกแถวในข้อ 3 ตรวจกับโค้ดแล้ว: มาตรฐานที่ crate อ้างไว้ใน doc comment ของตัวเอง (`//!` ของ `lib.rs`, `main.rs` และไฟล์ย่อย)
> แถวที่ crate ไม่ได้อ้าง ไม่ได้ใส่ไว้ ช่อง "ทดสอบอย่างไร" เขียนเฉพาะเมื่อมีเทสต์ในโค้ดเทียบกับสเปกหรือโปรแกรมอ้างอิง
> หรือมีผลวัดจดไว้ใน [server/HANDOFF.md](../server/HANDOFF.md) / [desktop/HANDOFF.md](../desktop/HANDOFF.md) (เขียนว่า "VM:")
>
> หน้านี้ไม่ตัดสินอะไรใหม่ แบบอยู่ที่ [blueprint.md](blueprint.md) และการตัดสินใจอยู่ที่ [decisions.md](decisions.md) เมื่อโค้ดเปลี่ยน แก้หน้านี้ตาม

## 1. หลัก: ไผ่ใช้มาตรฐานยังไง

| # | หลัก | ตัดสินไว้ที่ |
|---|---|---|
| 1 | **ส่วนของไผ่เขียนจากสเปก** เป็น Rust ไม่ห่อโปรแกรมของใคร ทุก crate บอกสเปกที่ใช้ในเอกสารของตัวเอง | blueprint 2.8 กติกา "สะอาด" ข้อ 1, ข้อ 7.1 ข้อ 38 |
| 2 | **ทุกชิ้นมีเทสต์เทียบกับสเปกหรือโปรแกรมอ้างอิง** ตัวอย่างในสเปก (test vector, ตัวอย่างในภาคผนวก) ก่อน แล้วโปรแกรมอ้างอิงที่คนใช้กัน (OpenSSL, bsdtar, e2fsck, libpng ...) "ใช้ได้" หมายถึงรันบน Alpine (VM หรือเครื่องจริง) พร้อมตัวเลข | กติกาของโครงการ, blueprint 2.2 |
| 3 | **ไม่มีโค้ด GPL ใน crate ของไผ่** โปรแกรม GPL อยู่ได้เฉพาะเป็นโปรแกรมแยกของชั้นฐาน และนับลดลงทุกรุ่นในหน้าขอบคุณ (`/phai/thanks`) | blueprint 2.8 กติกาข้อ 7 และ 8 |
| 4 | **ชั้น Windows เขียนแบบ clean room** ใช้เฉพาะเอกสารเปิดของ Microsoft (PE/COFF, Win32 API, Open Specifications) และผลที่วัดบน Windows จริง ไม่อ่านและไม่ลอกโค้ดของ Wine หรือ ReactOS | blueprint 2.9 "ทางไป Rust", ข้อ 7.1 ข้อ 32 |
| 5 | **ไม่มี C / C++ ในโปรแกรมของไผ่** ไม่มี `build.rs` ที่คอมไพล์ C ไม่มี crate แบบ `-sys` | blueprint 2.8 กติกาข้อ 2 |
| 6 | **crate จากข้างนอกน้อยที่สุด** ข้อตัดสินอนุญาตแค่ `libc` และ crate การเข้ารหัสที่มีคนตรวจแล้ว วันนี้ `Cargo.lock` ไม่มี crate จากข้างนอกเลย (การเข้ารหัสก็เขียนเองใน `phai-crypto`) | blueprint 2.5, ข้อ 7.1 ข้อ 6 |
| 7 | **`unsafe` อยู่เฉพาะที่แตะ kernel** ตัวแปลข้อความเป็นศูนย์ วันนี้ `phai-json`, `phai-xml`, `phai-tar`, `phai-gzip`, `phai-ipc`, `phai-install`, `phai-crypto` มี `#![forbid(unsafe_code)]` และตัวอ่านไฟล์ (`phai-font`, `phai-image`, `phai-audio`, `phai-video`, `phai-qr`, `phai-http`, `phai-fs`, `phai-print`) ไม่มี `unsafe` | blueprint 2.8 กติกาข้อ 6 |
| 8 | **แบ่งทุก crate เป็นสองส่วน** ส่วนที่ตัดสินบน byte และข้อความ (`parse_*`, ตัวเข้ารหัส, เครื่องสถานะ) ทดสอบบน Windows ได้ กับส่วนที่แตะเครื่องจริงซึ่งทดสอบบน Alpine | blueprint 2.2 |
| 9 | **ของที่ดาวน์โหลดมาเป็นสเปกหรือข้อมูลทดสอบต้องได้รับอนุญาตก่อน** และจดว่ามาจากไหน วันไหน (เช่น `desktop/protocol/README.md`, `assets/fonts/google-thai`) | CLAUDE.md |
| 10 | **ชั้นฐานใช้ของ Alpine ตรงๆ ไม่ห่อ ไม่แก้** และเครื่องยังเป็น Alpine ที่ตรวจสอบได้ (`ID_LIKE=alpine`, `apk` ใช้ได้) ของ Alpine แต่ละชิ้นมีทางไป Rust ในตารางแทนที่ | blueprint 2.1, 2.4, 2.8, ข้อ 7.1 ข้อ 7 |

## 2. มาตรฐานของระบบ (ทั้งสองรุ่น)

### 2.1 ที่วางไฟล์

ระบบวางไฟล์ตามแบบของ Alpine (ซึ่งตาม FHS) ไผ่ไม่ย้ายของ Alpine และวางของตัวเองไว้ที่ที่ไม่ชนกับแพ็กเกจ

| ที่ | ของใคร | มีอะไร |
|---|---|---|
| `/usr/local/bin` | ไผ่ | โปรแกรมของไผ่ทุกตัว (`phai`, `phaid`, `phai-display`, `phai-install`, `phai-ntp`, `phai-dhcp`, `phai-fw`, `phai-ssh`, `phai-print`, `phai-init`, `phai-rc`, โปรแกรมเล็กของ Desktop) |
| `/etc/phai-release` | ไผ่ | ชื่อและรุ่นในรูปแบบ os-release (`ID=phai`, `ID_LIKE=alpine`, `VARIANT_ID=server` / `desktop`) ไม่แตะ `/etc/os-release` เพราะเป็นของแพ็กเกจ `alpine-release` ([server/docs/blueprint-stage1.md](../server/docs/blueprint-stage1.md) ข้อ 4) |
| `/etc/phai/` | ไผ่ | ค่าตั้งของไผ่: `services/NAME` (ไฟล์ service ของ `phai-init`), `update-keys/` (กุญแจตรวจชุดอัปเดต), `tls/` (CA และใบรับรองของเครื่อง), `firewall.conf`, `ntp.conf`, `desktop-user`, `desktop.conf`, `installed` (เครื่องที่ติดตั้งแล้ว ไม่ใช่แผ่น) |
| `/run/phaid.sock` | ไผ่ | ช่องคุยกับ `phaid` (root, `0600`; [ipc.md](ipc.md)) |
| `/run/phai/` | ไผ่ | ของที่หายทุกบูต: `pin` (PIN ของหน้าแอดมิน), `install.log` |
| `/run/user/UID` | ไผ่ (ตาม XDG) | runtime directory ของแต่ละคน (`$XDG_RUNTIME_DIR`, mode 0700) และ socket `wayland-0` |
| `/var/lib/phai/` | ไผ่ | สถานะของไผ่ที่ต้องอยู่ข้ามบูต (เช่น `update/` journal ของการอัปเดต) |
| `/var/backups/phai/` | ไผ่ | ไฟล์สำรอง ([backup-format.md](backup-format.md)) |
| `/var/log/phaid.log`, `/var/log/phai-init.log`, `/var/log/phai-dhcp.log` | ไผ่ | log ภาษาอังกฤษ |
| `/media/NAME/LABEL` | ไผ่ (Desktop) | แฟลชไดรฟ์ที่คนเสียบ เมานต์ให้คนนั้น |
| `/usr/share/applications/*.desktop` | ไผ่และแพ็กเกจ | รายการโปรแกรมตาม Desktop Entry Specification |
| `/usr/share/fonts/google-thai` | ไผ่ (Desktop) | ฟอนต์ไทย OFL ที่ไผ่ใส่ |
| `/etc/init.d`, `/etc/conf.d`, `/etc/runlevels` | Alpine | สคริปต์ OpenRC ของแพ็กเกจ ไผ่อ่านตามที่ Alpine วางไว้ ([init.md](init.md) ข้อ 2) |

### 2.2 การบูต

- **kernel:** kernel ของ Linux ของ Alpine (linux-lts) ใช้ตรงๆ
- **ตารางดิสก์:** GPT เขียนเองโดย `phai-install` ตาม UEFI Specification 2.10 บทที่ 5
- **เครื่อง UEFI (x86):** ไม่มี boot loader `phai-install` เขียน `Boot####` ให้ firmware เปิด EFI stub ของ kernel ตรง
  (UEFI 2.10 ข้อ 3.1.3, 3.3, 10.3) grub เหลือเป็นทางถอยเฉพาะที่เขียน entry ไม่ได้ (บอร์ด ARM, แผ่นที่บูตด้วย BIOS)
- **เครื่อง BIOS:** syslinux / extlinux ของ Alpine อยู่ต่อจนเลิกรองรับ BIOS (ข้อ 7.1 ข้อ 30)
- **init:** OpenRC ยังเป็นค่าเริ่มต้น `phai-init` (PID 1 ของไผ่) อยู่ใน boot entry ที่สองหนึ่งรุ่นก่อน แล้วจึงเป็นค่าเริ่มต้น
  service ของแพ็กเกจ Alpine รันด้วยสคริปต์ OpenRC เดิมผ่าน `phai-rc` ซึ่งเขียนจาก openrc-run(8) ([init.md](init.md))
- **initramfs:** ของ mkinitfs ยังเป็นค่าเริ่มต้น ของไผ่ (`phai-initramfs`, cpio "newc", `/init` เป็น Rust) อยู่ข้างกันเป็นรายการบูตที่สามของ Server ตั้งแต่ 2026-12-05

### 2.3 บัญชีผู้ใช้

- `/etc/passwd`, `/etc/group`, `/etc/shadow` ตาม passwd(5), group(5), shadow(5) ไผ่อ่านเอง (`phai-display` account.rs, `phai-ssh` auth.rs)
- รหัสผ่านเก็บเป็น **SHA-512 crypt (`$6$`)** เท่านั้น ตามสเปกของ Ulrich Drepper (`phai-crypto` shacrypt.rs) ไม่เก็บตัวรหัสที่ไหน
  ส่งให้ระบบด้วย `chpasswd -e` (`phai-users`, ตัวติดตั้ง)
- คนในเครื่อง: uid 1000-59999 มี shell มีรหัสผ่าน (account.rs) ชื่อผู้ใช้เป็นชื่อแบบพกพาของ POSIX ตัวเล็ก ไม่ซ้ำชื่อระบบ (`phai-install` answers.rs)
- กลุ่มของคน: `audio video netdev cdrom` เจ้าของเครื่องอยู่ `wheel` ด้วย (คนแรกจากตัวติดตั้ง) คนที่เพิ่มทีหลังไม่อยู่ `wheel` จนเจ้าของเลือก
- ชื่อเครื่องตาม RFC 1123 ข้อ 2.1 (ตัวอักษร ตัวเลข `-` 1-63 ตัว) เขตเวลาตาม tz database ค่าเริ่มต้น `Asia/Bangkok`

### 2.4 โฟลเดอร์ของคน (XDG)

- `$XDG_RUNTIME_DIR=/run/user/UID` และ `$XDG_CONFIG_HOME=~/.config` ตาม XDG Base Directory (`phai-display` account.rs)
- โฟลเดอร์ของคน (เอกสาร รูปภาพ ...) อ่านจาก `~/.config/user-dirs.dirs` ตาม xdg-user-dirs (`phai-win` wall.rs)
  โปรแกรมเล็กของไผ่ (`phai-notes`, `phai-view`) ใช้ `~/เอกสาร` และ `~/รูปภาพ` ตรงๆ (ดูข้อ 6)

### 2.5 ข้อความ

- **ไฟล์ข้อความที่รันบน Linux เป็น LF** บังคับด้วย `.gitattributes` (`* text=auto eol=lf`)
- ข้อความทุกไฟล์เป็น UTF-8 (ไฟล์คำตอบของตัวติดตั้ง, manifest ของอัปเดต, JSON ของ IPC)
- **คำที่คนอ่านเป็นภาษาไทย** (ตัวติดตั้ง หน้าแอดมิน หน้าจอทุกหน้า) **ข้อความ console เป็นภาษาอังกฤษ** เพราะ console ของ Linux วาดไทยไม่ได้
  `--th` ให้ภาษาไทยเมื่อ terminal วาดได้ (`phai` main.rs) log เป็นภาษาอังกฤษ หน้าเว็บบอกเป็นไทยว่าเกิดอะไร ([admin.md](admin.md) ข้อ 2)
- โปรแกรมของคนบน Desktop ได้ `LANG=th_TH.UTF-8` จาก `phai-display`

## 3. มาตรฐานแยกตามเรื่อง

"รุ่น": S = Phai Server, D = Phai Desktop, ทั้งสอง = ใช้ทั้งสองรุ่น (Phai Server มี `phai-display` ตั้งแต่ข้อ 7.1 ข้อ 42 crate ของจอจึงอยู่ทั้งสองรุ่น)

### 3.1 เครือข่าย

| มาตรฐาน | ใช้ที่ไหน | รุ่น | ทดสอบอย่างไร |
|---|---|---|---|
| RFC 2131 DHCP | `phai-dhcp` (client.rs: ทุกสถานะของ Figure 5) | ทั้งสอง | เทสต์เดินผ่านทุกสถานะ · VM: ได้ที่อยู่ เส้นทาง DNS ภายในวินาที ถอดสายเสมือนแล้วเสียบใหม่กลับมาเอง |
| RFC 2132 ตัวเลือก DHCP (และ option overload 9.3) | `phai-dhcp` | ทั้งสอง | เทสต์ option 52 |
| RFC 3396 ตัวเลือกยาวเกิน 255 | `phai-dhcp` | ทั้งสอง | เทสต์ option 6 ที่มาสองครั้ง |
| RFC 3442 เส้นทางแบบ classless | `phai-dhcp` | ทั้งสอง | ตารางในข้อ 3 ของ RFC ทุกแถว |
| RFC 1542 (ขนาดขั้นต่ำของ BOOTP) | `phai-dhcp` | ทั้งสอง | - |
| RFC 791 IPv4, RFC 768 UDP | `phai-dhcp` ip.rs (packet socket ก่อนมีที่อยู่) | ทั้งสอง | VM: รับ OFFER ที่ส่งถึงที่อยู่ที่ยังไม่มี |
| RFC 1071 Internet checksum | `phai-dhcp` ip.rs | ทั้งสอง | ตัวอย่างของ RFC ข้อ 3 |
| RFC 3549 netlink, `linux/rtnetlink.h` | `phai-dhcp` netlink.rs (ที่อยู่และเส้นทาง), `phai-fw` | ทั้งสอง | - |
| resolv.conf(5) | `phai-dhcp` net.rs | ทั้งสอง | - |
| RFC 1035 ข้อความ DNS | `phai-discover` dns.rs | ทั้งสอง | ตัวอย่าง compression ของ 4.1.4 |
| RFC 6762 Multicast DNS | `phai-discover`, `phaid` (ตอบ `NAME.local`), `phai find` | ทั้งสอง | VM: Windows เปิด `http://phai-server.local/phai/` ด้วยตัวหาชื่อของ Windows เอง |
| RFC 6763 DNS-SD | `phai-discover` (`_http._tcp`, `_phai._tcp`), `phai-print` (`_ipp._tcp`) | ทั้งสอง | - |
| RFC 2782 SRV | `phai-discover` | ทั้งสอง | - |
| RFC 5905 NTPv4 | `phai-ntp` (ฝั่งขอและฝั่งแจกเวลาให้ออฟฟิศ) | ทั้งสอง | เทสต์ offset/delay ตามข้อ 8 · VM: offset เท่ากับ `w32tm` ของ Windows |
| RFC 1589 และ adjtimex(2) (PLL ของ kernel) | `phai-ntp` clock.rs | ทั้งสอง | - |
| RFC 8633 (แนวปฏิบัติ NTP: จำกัดอัตรา ไม่ตอบ control mode) | `phai-ntp` | ทั้งสอง | - |
| RFC 9109 (ค่าสุ่มในช่อง transmit) | `phai-ntp` | ทั้งสอง | - |
| RFC 9110, RFC 9112 HTTP/1.1 | `phai-http`, `phaid` web.rs | ทั้งสอง (หน้าแอดมินเป็นของ S) | ตัวอย่างวันที่ของ RFC 9110 5.6.7 |
| RFC 3986 percent-encoding, WHATWG URL Standard (form-urlencoded) | `phai-http` url.rs | ทั้งสอง | - |
| RFC 6265 cookie | `phai-http` (session ของหน้าแอดมิน) | S | - |
| RFC 1123 ชื่อเครื่อง | `phai-install` answers.rs, `phai-admin` | ทั้งสอง | เทสต์ชื่อที่รับและไม่รับ |
| nf_tables และ nfnetlink (`linux/netfilter/nf_tables.h`, `nfnetlink.h`) | `phai-fw` | S | VM: `nft list ruleset` อ่านกฎของ `phai-fw` กลับเป็นของ Alpine, สแกนทุกช่องได้ผลเท่ากับกฎเดิม |
| RFC 4291 (link-local ของ IPv6), RFC 4861 (hop limit 255 ของ ND) | `phai-fw` กฎ | S | เทสต์ของกฎ |
| unix(7): `SO_PEERCRED`, `SCM_RIGHTS` | `phai-ipc` / `phaid` (ตรวจว่าเป็น root), `phai-wayland` socket.rs | ทั้งสอง | VM: คนที่ไม่ใช่ root เปิด socket ไม่ได้ |

### 3.2 ความปลอดภัยและการเข้ารหัส

ทุกตัวอยู่ใน `phai-crypto` (ของไผ่เองจากสเปก) และ crate ที่เรียกมัน

| มาตรฐาน | ใช้ที่ไหน | รุ่น | ทดสอบอย่างไร |
|---|---|---|---|
| FIPS 180-4 SHA-256, SHA-512 | `phai-crypto` (sha512.rs) → `phai-backup`, `phai-update`, Ed25519 | ทั้งสอง | ตัวอย่างของ FIPS, hashlib ของ Python เป็นตัวอ้างอิงที่สอง |
| RFC 8032 Ed25519 | `phai-crypto` ed25519.rs → ลายเซ็นของชุดอัปเดต, host key ของ SSH | ทั้งสอง | RFC 8032 7.1 เทสต์ 1-3, ลายเซ็นตรงกับ OpenSSL 3.5.4 ทุก byte |
| FIPS 197 AES, NIST SP 800-38D GCM | `phai-crypto` aes.rs → TLS, SSH | ทั้งสอง | ภาคผนวก C.1, C.3 ของ FIPS 197 |
| RFC 8439 ChaCha20-Poly1305 | `phai-crypto` chacha.rs → TLS, SSH | ทั้งสอง | test vector ของ RFC |
| RFC 7748 X25519 | `phai-crypto` x25519.rs → TLS, SSH | ทั้งสอง | vector ของ 5.2 และตัวอย่าง Diffie-Hellman ของ 6.1 |
| RFC 2104 / FIPS 198-1 HMAC, RFC 5869 HKDF | `phai-crypto` mac.rs → TLS | ทั้งสอง | test case ของ RFC 4231 และ RFC 5869 (ค่าเดียวกับ OpenSSL 3.5) |
| FIPS 186-5 ECDSA, NIST SP 800-186 (P-256, P-384) | `phai-crypto` ecdsa.rs (ตรวจ), p256.rs (เซ็นแบบ constant time) | ทั้งสอง | ลายเซ็นที่ OpenSSL 3.5 ทำบน VM (testdata), vector ของ SP 800-186 |
| RFC 6979 nonce แบบกำหนดได้ | `phai-crypto` p256.rs → ใบรับรองของ HTTPS | S | vector ของ A.2.5 |
| NIST SP 800-56A ECDH | `phai-crypto` ecdsa.rs → key share ของ TLS | ทั้งสอง | ค่าจาก OpenSSL (testdata/openssl-ecdh.txt) |
| RFC 8017 RSA (PKCS#1 v1.5, PSS) ตรวจลายเซ็นเท่านั้น | `phai-crypto` rsa.rs → ใบรับรอง, SSH | ทั้งสอง | ลายเซ็นของ OpenSSL 3.5 (RSA-2048) |
| SHA-512 crypt (Drepper, "Unix crypt using SHA-256 and SHA-512") | `phai-crypto` shacrypt.rs → `phai-users`, ตัวติดตั้ง, `ask_owner`, `phai-ssh` | ทั้งสอง | ตัวอย่างของสเปก และ `openssl passwd -6` (รวมรหัสผ่านภาษาไทย) |
| RFC 8446 TLS 1.3 | `phai-tls` (ฝั่งขอ และฝั่งเซิร์ฟเวอร์ใน `phaid` https.rs บน 443) | ทั้งสอง (HTTPS ของ S) | key schedule ของ RFC 8448 · VM: OpenSSL 3.5 ตรวจ chain และชื่อได้ทุก suite, TLS 1.2 ถูกปฏิเสธ |
| RFC 5280 X.509, ITU-T X.690 DER | `phai-tls` cert.rs (ตรวจ), x509.rs (ทำ CA ของเครื่อง) | ทั้งสอง | chain จริงของ th.wikipedia.org, www.microsoft.com, github.com ที่เวลาคงที่ (รับ, ผิดชื่อ, หมดอายุ, byte เปลี่ยน) |
| RFC 6125 ชื่อในใบรับรอง, RFC 7468 PEM, RFC 6066 SNI, RFC 7301 ALPN | `phai-tls` | ทั้งสอง | เทสต์ ALPN ตาม 3.1 |
| RFC 3207 STARTTLS ของ SMTP (กับ RFC 5321), RFC 9051 / RFC 3501 IMAP, RFC 2595 POP3 | `phai-tls` starttls.rs (สำหรับโปรแกรมเมล) | D | ตัวอย่างใน RFC 3207 ข้อ 5, RFC 9051 6.2.1 และ RFC 2595 |
| RFC 4251-4254 SSH-2 | `phai-ssh` | S (อยู่ในแผ่น ปิดไว้) | ตัวอย่าง mpint ของ RFC 4251 ข้อ 5 · VM: OpenSSH 10.2 / 10.3 และ PuTTY 0.83 เข้าได้, scp 100 MB ตรงกันทั้งสองทาง |
| RFC 8731 curve25519-sha256, RFC 5647 AES-GCM, RFC 8308 ext-info, RFC 8332 rsa-sha2, RFC 8709 ssh-ed25519 | `phai-ssh` transport.rs, keys.rs | S | ค่าการแลกกุญแจของ RFC 8731 |
| RFC 4648 base64 | `phai-ssh` keys.rs, `phai-tls` | ทั้งสอง | vector ของ RFC 4648 ข้อ 10 |
| เอกสารของ OpenSSH: `PROTOCOL.key`, `PROTOCOL.chacha20poly1305`, sshd(8) AUTHORIZED_KEYS, sshd_config(5) | `phai-ssh` (อ่าน host key เดิม จึงไม่มีอะไรเปลี่ยนในสายตาผู้ใช้) | S | VM: ทุก cipher, rekey 27-40 ครั้ง |
| draft-ietf-secsh-filexfer-02 (SFTP v3) | `phai-ssh` sftp.rs (`scp` ใช้) | S | VM: scp 100 MB |

### 3.3 ไฟล์ รูปแบบข้อมูล และการบีบอัด

| มาตรฐาน | ใช้ที่ไหน | รุ่น | ทดสอบอย่างไร |
|---|---|---|---|
| RFC 1951 DEFLATE, RFC 1952 gzip | `phai-gzip` → ชุดอัปเดต, PNG | ทั้งสอง | ไฟล์ทดสอบที่ gzip ของ Python (zlib) ทำ · `gzip -t` และ Python อ่านไฟล์ของไผ่กลับได้ |
| RFC 1950 zlib | `phai-image` png.rs, `phai-print` | ทั้งสอง | (ผ่านเทสต์ PNG) |
| POSIX.1-2017 ustar (`pax`, "ustar Interchange Format") | `phai-tar` → `phai-backup`, `phai-update` | ทั้งสอง | archive ที่ bsdtar 3.8.9 ทำ อ่านได้และ checksum ตรง |
| RFC 8259 JSON | `phai-json` → `phai-ipc` | ทั้งสอง | ตัวอย่างสองชิ้นในข้อ 13 ของ RFC |
| XML 1.0 (W3C, fifth edition) | `phai-xml` → ตัวสร้างตารางของ `phai-wayland` (ตอน build) | ทั้งสอง | - |
| ISO/IEC 18004:2015 QR code | `phai-qr` → หน้า login, หน้าแอดมิน, `phai qr` | ทั้งสอง (หน้าแอดมินเป็นของ S) | ตัวอย่างในภาคผนวก A, C, D, I |
| ISO/IEC 15948 PNG (W3C PNG Third Edition) | `phai-image` → `phai-view` และโปรแกรมที่แสดงรูป | D | ผลถอดรหัสของ libpng (ผ่าน Pillow) |
| ITU-T T.81 / ISO/IEC 10918-1 JPEG, ITU-T T.871 JFIF | `phai-image` | D | ผลถอดรหัสของ libjpeg (ผ่าน Pillow) |
| RFC 2083 PNG (เขียน) | `phai-print` (เขียนหน้าทดสอบเป็น PNG ให้ดู) | ทั้งสอง | - |
| RFC 9639 FLAC | `phai-audio` | D | ตรงกับ libsndfile ทุก sample |
| RFC 3533 Ogg, Vorbis I specification (Xiph.Org) | `phai-audio` | D | ตรงกับ libvorbis ในระดับการปัดเศษ float |
| RFC 8794 EBML, RFC 9559 Matroska / WebM | `phai-video` mkv.rs (ภ0) | D | ไฟล์ที่ประกอบในเทสต์ (lacing สามแบบ, keyframe ตาม 10.2) |
| ISO/IEC 14496-12 ISO base media file format, 14496-14 MP4 | `phai-video` mp4.rs (ภ0) | D | ไฟล์ที่ประกอบในเทสต์ |
| SVG Tiny 1.2 (ส่วนย่อยของไผ่) | ไอคอน `assets/icons/` (`phai-icon` ของ phai-studio), `phai-admin` icons.rs | ทั้งสอง | `phai-icon check` ([icons.md](icons.md)) |
| Microsoft "FAT32 File System Specification" 1.03 | `phai-fs` fat32.rs (ESP), `phai-display` drives.rs (บอกชนิดแฟลชไดรฟ์) | ทั้งสอง | VM: `fsck.vfat` สะอาดที่ 64 MiB ถึง 300 GiB |
| Microsoft exFAT file system specification (เฉพาะ boot sector) | `phai-display` drives.rs | D | - |
| เอกสาร ext4 และ jbd2 ของ kernel (`Documentation/filesystems/ext4/`) | `phai-fs` ext4.rs (แทน mkfs.ext4), drives.rs | ทั้งสอง | VM: `e2fsck` สะอาดที่ 64 MiB, 1, 20, 300 GiB และหลังใช้งาน |

### 3.4 การบูต service และเครื่อง

| มาตรฐาน | ใช้ที่ไหน | รุ่น | ทดสอบอย่างไร |
|---|---|---|---|
| UEFI Specification 2.10 บทที่ 5 (GPT, protective MBR) | `phai-install` gpt.rs | ทั้งสอง | GUID ของ ESP ตามภาคผนวก A · VM: kernel อ่านตารางได้ |
| IEEE 802.3 CRC32 (ตามที่ UEFI 5.3.2 กำหนด) | `phai-install` gpt.rs | ทั้งสอง | ค่า check "123456789" = 0xCBF43926 |
| RFC 9562 GUID รุ่น 4 | `phai-install` gpt.rs | ทั้งสอง | - |
| UEFI 2.10 ข้อ 3.1.3, 3.3, 10.3 (EFI_LOAD_OPTION, BootOrder, device path) และ EFI stub ของ kernel | `phai-install` efi.rs | ทั้งสอง | VM UEFI: ติดตั้งใน 71 s บูต `Boot0003 "Phai Server"` โดยไม่มี grub |
| openrc-run(8), supervise-daemon(8) | `phai-rc` (เขียนจาก man page ไม่ใช่โค้ดของ OpenRC) | ทั้งสอง (ทดสอบที่ S) | เทสต์ `depend()` และ checkpath · VM: `status` ของ 58 สคริปต์ตรงกับ OpenRC |
| inittab(5) แบบที่ BusyBox อ่าน | `phai-init` (บรรทัด `respawn`) | ทั้งสอง (ทดสอบที่ S) | เทสต์ลำดับของ runlevel |
| man page ของ Linux: mount(2), reboot(2), waitpid(2), sigprocmask(2), sigtimedwait(2), kill(2), sync(2) | `phai-init` sys.rs (PID 1) | ทั้งสอง (ทดสอบที่ S) | VM: kill -9 ทุก service กลับมาใน 3 s, บูตเร็วกว่า OpenRC (เฉลี่ย 23.0 s กับ 24.7 s) |
| cpio "newc" (`Documentation/driver-api/early-userspace/buffer-format.rst`) | `phai-initramfs` | Server (รายการบูตที่สาม) | เทสต์ตามผังของเอกสาร และ busybox `cpio -t` อ่านกลับได้ครบ; VM: บูตผ่าน 48 module |
| os-release ของ freedesktop.org | `phai-sys` (`parse_release`), `/etc/phai-release`, `phai-install` (`VARIANT_ID`) | ทั้งสอง | เทสต์ของ `parse_release` |
| proc(5) | `phai-sys`, `phai-display` server.rs (ตัวนับของจัดการเซิร์ฟเวอร์) | ทั้งสอง | เทสต์ `parse_*` บนข้อความ |
| passwd(5), group(5), shadow(5) | `phai-display` account.rs, `phai-ssh` auth.rs, `phai-install`, `phai-users` | ทั้งสอง | เทสต์บนข้อความของไฟล์ |
| tz database | `phai-install` answers.rs (`timezone`) | ทั้งสอง | เทสต์ชื่อเขตเวลา |
| ชื่อผู้ใช้แบบพกพาของ POSIX | `phai-install` answers.rs | ทั้งสอง | เทสต์ชื่อที่รับและไม่รับ (รวมชื่อไทย) |

### 3.5 จอ แป้นพิมพ์ ฟอนต์ ภาษาไทย

| มาตรฐาน | ใช้ที่ไหน | รุ่น | ทดสอบอย่างไร |
|---|---|---|---|
| Wayland "Wire Format" (wayland.freedesktop.org บทที่ 4) | `phai-wayland` lib.rs, `phai-app` wl.rs | ทั้งสอง | byte ของ `get_registry`, `global`, string ไทยเป็น UTF-8, ข้อความเสีย · VM: weston-simple-shm, weston-flower ขึ้นในกรอบแก้ว |
| ไฟล์โปรโตคอล XML 13 ไฟล์ (`wayland.xml`, `xdg-shell`, `viewporter`, `linux-dmabuf-v1`, `xdg-decoration`, `text-input-v3`, `primary-selection`, `xdg-output`, `pointer-constraints`, `relative-pointer`, `xdg-activation-v1`, `cursor-shape-v1`, `fractional-scale-v1`) | ตารางที่ `phai-wayland` build.rs สร้าง ([../desktop/protocol/README.md](../desktop/protocol/README.md)) global ที่เปิดให้วันนี้: `wl_compositor`, `wl_shm`, `wl_subcompositor`, `wl_data_device_manager`, `wl_seat`, `wl_output`, `xdg_wm_base`, `wp_viewporter`, `zxdg_decoration_manager_v1` | ทั้งสอง | - |
| memfd_create(2), cmsg(3) | `phai-wayland` (keymap, ส่ง fd) | ทั้งสอง | - |
| DRM/KMS ของ kernel (`include/uapi/drm/drm.h`, `drm_mode.h`, `Documentation/gpu/drm-kms.rst`) ไม่มี libdrm | `phai-drm` | ทั้งสอง | VM: จอจริงของ vmwgfx 1280x800 |
| evdev (`Documentation/input/input.rst`, `linux/input.h`) | `phai-input` evdev.rs | ทั้งสอง | - |
| uinput (`Documentation/input/uinput.rst`) | `phai-input` uinput.rs (เมาส์และแป้นเสมือนสำหรับเทสต์) | ทั้งสอง | ใช้ขับ `phai-display` ใน VM (`--example phai-drive`) |
| มอก. 820-2538 แป้นพิมพ์ไทย (เกษมณี, ปัตตะโชติ) | `phai-input` | ทั้งสอง | เทียบทุกปุ่มกับ `symbols/th` ของ xkeyboard-config |
| XKB keymap text format V1 | `phai-input` xkb.rs (keymap ให้โปรแกรม Wayland) | ทั้งสอง | - |
| OpenType (ISO/IEC 14496-22, Microsoft OpenType 1.9): ตารางหลัก, `cmap`, `glyf`, GSUB, GPOS, GDEF | `phai-font` | ทั้งสอง | Noto Sans Thai และฟอนต์ไทยของ Google ทุกไฟล์ อ่านได้และมีตัวไทยครบ |
| Microsoft "Developing OpenType Fonts for Thai Script", Unicode 15 ข้อ 16.4 | `phai-font` shape.rs (สระอำ, วรรณยุกต์บนสระ, ตัวสูงเลื่อนวรรณยุกต์, หางใต้สระล่าง, เคอร์เซอร์ข้ามทั้งตัว) | ทั้งสอง | เทสต์ทีละกรณี (`tone_mark_above_a_vowel`, `sara_am`, `caret_steps_over_whole_letters` ...) |
| XDG Base Directory (`XDG_RUNTIME_DIR`, `XDG_CONFIG_HOME`) | `phai-display` account.rs, `phai-app` | ทั้งสอง | เทสต์ของ `Account::env` |

การตัดบรรทัดภาษาไทยใช้พจนานุกรมของไผ่ (`phai-font` words.txt, คำที่ยาวที่สุดและคำที่ไม่รู้จักน้อยที่สุด) ไม่ได้อ้างมาตรฐาน (ดูข้อ 6)

### 3.6 การพิมพ์

| มาตรฐาน | ใช้ที่ไหน | รุ่น | ทดสอบอย่างไร |
|---|---|---|---|
| RFC 8010 IPP/1.1 การเข้ารหัส | `phai-print` ipp.rs | ทั้งสอง (อยู่ในทั้งสองแผ่น) | คำขอในภาคผนวก A.1 ตรงทุก byte |
| RFC 8011 IPP/1.1 operation (Get-Printer-Attributes, Validate-Job, Print-Job) | `phai-print` ipp.rs | ทั้งสอง | - |
| PWG 5102.4-2012 PWG Raster | `phai-print` raster.rs (8-bit sGray) | ทั้งสอง | header ตาม Table 1, bitmap ตัวอย่างของ 4.4.1 ตรงทุก byte |
| RFC 6763 DNS-SD (`_ipp._tcp`) | `phai-print` ผ่าน `phai-discover` | ทั้งสอง | - |

ยังไม่ได้ลองกับเครื่องพิมพ์จริง (เกณฑ์เสร็จของ ร8 คือเครื่องพิมพ์จริงสามยี่ห้อ)

### 3.7 โปรแกรมของ Windows (`phai-win`, กำลังเอาออก)

ทางรันโปรแกรมของ Windows บน Phai OS ปิดแล้ว ไม่มี Wine บนแผ่น (blueprint ข้อ 3, decisions.md) crate `phai-win` ยังอยู่ในโค้ด
และในรายการ build ของแผ่น Desktop จนกว่าจะถูกเอาออก ตารางนี้บอกมาตรฐานที่มันอ่าน กำแพงแบบเดียวกัน (Landlock, namespace) มีใน `phai-box` อยู่แล้ว

| มาตรฐาน | ใช้ที่ไหน | รุ่น | ทดสอบอย่างไร |
|---|---|---|---|
| Microsoft "PE Format" (COFF header, data directories, `.rsrc`) | `phai-win` pe.rs (ชื่อ ผู้ทำ รุ่น และไอคอนของ `.exe`) | D | เทสต์บน byte · VM: หน้าติดตั้งแสดงชื่อและไอคอนของ PuTTY, 7-Zip |
| เอกสาร Win32 ของ resource: `VS_VERSIONINFO`, `StringFileInfo`, `GRPICONDIR`, `GRPICONDIRENTRY` | `phai-win` pe.rs | D | (ร่วมกับแถวบน) |
| Desktop Entry Specification 1.5 | `phai-win` lib.rs (อ่านรายการเมนูที่ Wine เขียน), `/usr/share/applications/phai-exe.desktop` | D | เทสต์การ quote ของ `Exec` |
| xdg-user-dirs (`~/.config/user-dirs.dirs`) | `phai-win` wall.rs (โฟลเดอร์ของคนที่กล่องเห็น) | D | เทสต์ทั้งไฟล์ที่มีและค่าเริ่มต้น |
| Landlock (`Documentation/userspace-api/landlock.rst`, `include/uapi/linux/landlock.h`) | `phai-win` landlock.rs, wall.rs (กำแพงของแต่ละกล่อง) | D | เทสต์ของรายการกำแพง · VM: กล่องหนึ่งอ่านอีกกล่องไม่ได้ ("Failed to open") |
| user_namespaces(7), mount_namespaces(7), mount(2), unshare(2) | `phai-win` ns.rs (`/tmp` ของแต่ละกล่อง) | D | VM: mount namespace แยกกัน, socket ของ wineserver อยู่ในกล่อง |
| Win32 API (`winuser.h`, `wingdi.h`) | `phai-app` win.rs: ฟอร์มของ Studio เปิดบน Windows ของเครื่องพัฒนา (ไม่ใช่ส่วนของ Phai OS ที่ติดตั้ง) | - | - |


### 3.8 รูปแบบของไผ่เอง

เป็นสเปกที่ไผ่เขียนก่อนเขียนโค้ด แต่ละอันมีเลขรุ่นของตัวเอง

| สเปก | เอกสาร | ใช้ที่ไหน | รุ่น |
|---|---|---|---|
| phai-ipc รุ่น 1: frame ยาวนำหน้า + JSON, รับเฉพาะคำสั่งในรายการ | [ipc.md](ipc.md) | `phai-ipc`, `phaid`, `phai` | ทั้งสอง |
| ไฟล์สำรอง รุ่น 1: ustar + manifest SHA-256, สำรองก่อนกู้คืนเสมอ | [backup-format.md](backup-format.md) | `phai-backup`, `phaid` | ทั้งสอง |
| ชุดอัปเดต รุ่น 1 (`.phu`): gzip ของ ustar + `PHAISIG1` + Ed25519 ครอบทุก byte | [update-format.md](update-format.md) | `phai-update`, `phaid`, `phai-center` | ทั้งสอง |
| หน้าแอดมิน `/phai/` รุ่น 1: HTML ไทย ไม่ต้องมี JavaScript, PIN | [admin.md](admin.md) | `phai-admin`, `phaid` | S |
| ไอคอน รุ่น 1: ส่วนย่อยของ SVG Tiny 1.2 สีเดียว | [icons.md](icons.md) | `phai-icon` (phai-studio), `assets/icons/` | ทั้งสอง |
| ไฟล์ service ของไผ่ `/etc/phai/services/NAME` | [services.md](services.md) (สเปก) และ `crates/phai-init/src/lib.rs` | `phai-init` | ทั้งสอง |
| ไฟล์คำตอบของตัวติดตั้ง (`key = value`) | `crates/phai-install/src/answers.rs` | `phai-install`, หน้าติดตั้งทั้งสามแบบ | ทั้งสอง |
| `/etc/phai/firewall.conf`, `/etc/phai/ntp.conf` | `crates/phai-fw/src/conf.rs`, `crates/phai-ntp/src/conf.rs` | `phai-fw`, `phai-ntp` | ทั้งสอง |
| ฟอร์ม `.phf` และโปรเจกต์ `.phj` | phai-studio `docs/phaiform.md`, `docs/phaiproject.md` | ทุกหน้าจอ, `phai-os.phj` | ทั้งสอง |

## 4. ข้อตกลงของไผ่เอง (ทั้งสองรุ่น)

| ข้อตกลง | เป็นยังไงในโค้ดวันนี้ | ตัดสินไว้ที่ |
|---|---|---|
| **ภาษาไทยมาก่อน** คำที่คนอ่านเป็นไทย ข้อความ console และ log เป็นอังกฤษ | `phai` อังกฤษ มี `--th`; หน้าแอดมินและทุกฟอร์มเป็นไทย | CLAUDE.md, [editions.md](editions.md), desktop/docs/blueprint.md ข้อ 3 |
| **ภาษาไทยวาดถูก หรือไม่วาดเลย** สระบนล่าง วรรณยุกต์ เคอร์เซอร์ข้ามทั้งตัว ตัดบรรทัดระหว่างคำ | `phai-font` shape.rs; หน้าทดสอบของ `phai-print` วาดด้วย `phai-font` | กติกาของโครงการ |
| **งานที่ต้องเป็น root ผ่านเจ้าของเครื่องเสมอ** | Server: ผ่าน `phaid` เท่านั้น (socket root 0600 + `SO_PEERCRED`, เฉพาะคำสั่งในรายการ), หน้าเว็บผ่าน PIN · Desktop และจอของ Server: `ask_owner` ใน `phai-display` ถามรหัสผ่านของคนในกลุ่ม `wheel` แล้วตรวจกับ `/etc/shadow` | blueprint 2.2, ข้อ 7.1 ข้อ 42, [ipc.md](ipc.md), [admin.md](admin.md) ข้อ 3 |
| **โปรแกรมของคนรันเป็นคนนั้น ไม่ใช่ root** | `phai-display` account.rs; ออกจากระบบแล้วโปรแกรมของคนนั้นจบหมด | desktop/docs/blueprint.md ข้อ 3 |
| **ไม่เก็บรหัสผ่าน** เก็บแค่ SHA-512 crypt | `phai-users`, ตัวติดตั้ง, ช่องรหัสผ่านเก็บแค่จุด | blueprint 2.8 (ประตูของเครื่องเขียนเอง), shacrypt.rs |
| **หนึ่งโปรแกรม Windows หนึ่งกล่อง** กั้นด้วย kernel ไม่ใช่ด้วย Wine | `phai-win`: prefix, Landlock, `/tmp` ของตัวเอง | blueprint 2.9, ข้อ 7.1 ข้อ 31 |
| **ทุกหน้าจอเป็นฟอร์มของ Phai Studio** (`.phf`) ไฟล์ `*_ui.rs` Studio เขียน ห้ามแก้ด้วยมือ อะไรที่ Studio ยังทำไม่ได้ ไปแก้ Studio ก่อน | `phai-calc`, `phai-notes`, `phai-view`, `phai-help`, `phai-center`, `phai-users`, `phai-win` install.phf, `server_manager.phf`; เปลือกของ `phai-display` (shell.rs) ยังเป็นมือ | ข้อ 7.1 ข้อ 38, 41; CLAUDE.md ของ D:\Project.Rust |
| **อัปเดตต้องมีลายเซ็นของไผ่** ศูนย์โปรแกรมลงเฉพาะชุดที่ไผ่เซ็น | `phai-update` ตรวจลายเซ็นก่อนแตกไฟล์; `phai-center` ตรวจก่อนเสนอ | ข้อ 7.1 ข้อ 19, [update-format.md](update-format.md) |
| **ทุกอย่างมีทางถอย** สำรองก่อนกู้คืน, journal ของอัปเดตทำต่อหลังไฟดับ, ตัวเดิมอยู่ในแผ่นอีกหนึ่งรุ่น, boot entry เดิมอยู่หนึ่งรุ่น | `phai-backup`, `phai-update` resume, `phai-init` entry ที่สอง | blueprint 2.8 "ลำดับ" ข้อ 2, ข้อ 7.1 ข้อ 24, [init.md](init.md) ข้อ 3 |
| **ไม่ส่งอะไรกลับบ้าน** ไม่มี telemetry ต่อออกเฉพาะที่ผู้ใช้เปิด (เวลา อัปเดต) | เซิร์ฟเวอร์เวลาที่ `phai-ntp` ถามอยู่ใน `/etc/phai/ntp.conf` ให้แก้ได้ การดักแพ็กเก็ต 24 ชั่วโมงตามกติกายังไม่ได้ทำ | blueprint 2.8 กติกาข้อ 4 |
| **โปรแกรมเล็ก static หนึ่งโปรแกรมหนึ่งงาน** musl แบบ static, `opt-level = "s"` ยกเว้น `phai-wayland` | `Cargo.toml` ของ workspace | blueprint 2.8 กติกาข้อ 5, ข้อ 7.1 ข้อ 28 |
| **หน่วยความจำวัดและจดทุกครั้ง แต่เป็นเกณฑ์ใช้งาน ไม่ใช่ด่าน** ใช้ลื่นบนเครื่อง 2 GB | ตัวเลขใน HANDOFF | ข้อ 7.1 ข้อ 39, 42, 43 |
| **ชื่อของไผ่ไม่ทับของ Alpine** `/etc/phai-release` ไม่แตะ `/etc/os-release` | `phai-sys` อ่าน phai-release ก่อน | blueprint 2.1, server/docs/blueprint-stage1.md ข้อ 4 |
| **Phai Server เป็นเซิร์ฟเวอร์หลักของออฟฟิศ** บทบาทแบบ Windows Server เปิดทีละอย่าง แต่ละบทบาทมีหน้าต่างจัดการของตัวเอง ไม่มี Apache หรือ MariaDB; PHP-FPM ของ Alpine เป็นทางชั่วคราวของ Phai ERP | `crates/phaid/src/services.rs`, `phai-roles` | ข้อ 7.1 ข้อ 50 (แทนข้อ 40) |
| **หน้าตา: แก้วหยดน้ำสีเขียวมรกตบนดำ** ไอคอนสีเดียวของไผ่ | `phai-admin` look.rs, `phai-display` canvas.rs, `assets/icons/` | blueprint 2.6, 2.7, ข้อ 7.1 ข้อ 13-15 |
| **license: GNU GPL รุ่น 2 · GPL-2.0** ทั้ง Phai OS (Server และ Desktop) crate ของโครงการไผ่อื่นที่ compile เข้ามาเป็นใบอนุญาตไผ่ 1.1 หรือ GPL-2.0 แล้วแต่ผู้รับเลือก รุ่นที่ออกไปก่อนคงใบอนุญาตที่มันมี (`LICENSES/`) ชื่อและเครื่องหมาย "ไผ่ / Phai" ไม่อยู่ใน GPL (NOTICE) ของคนอื่นใช้ license ของมันเอง (NOTICE) | `LICENSE`, `NOTICE`, `[workspace.package] license`; `assets/mark/` สงวน | ข้อ 7.1 ข้อ 1, decisions.md 2026-12-21 |
| **ชื่อรุ่นเป็นเลขกับขั้น** Phai OS 1.0 Preview, Alpha, Beta, RC, 1.0 ... เลขของเครื่องอยู่ใน `[workspace.package] version` ซึ่งเป็นเลขของแผ่นด้วย ขั้นอยู่ใน `PHAI_STAGE` | `Cargo.toml`, `VERSION_ID` และ `PHAI_STAGE` ใน `/etc/phai-release` | blueprint 5.3, ข้อ 7.1 ข้อ 2 |
| **ไฟล์ข้อความเป็น LF** | `.gitattributes` | CLAUDE.md |
| **อ้างผลต้องมีหลักฐาน** "ใช้ได้" = รันบน Alpine พร้อมตัวเลข จดใน HANDOFF | HANDOFF ของแต่ละรุ่น | CLAUDE.md |
| **ขอก่อนดาวน์โหลด** ของจากข้างนอกทุกชิ้นจดว่ามาจากไหน วันไหน | ไฟล์ XML ของ Wayland และฟอนต์ไทยจดวันที่ได้รับอนุญาต | CLAUDE.md |

## 5. Server กับ Desktop

รายละเอียดอยู่ที่ [editions.md](editions.md) ข้อนี้บอกแค่ว่ามาตรฐานต่างกันตรงไหน

| เรื่อง | เหมือนกัน | ต่างกัน |
|---|---|---|
| ฐาน | kernel, Alpine, GPT, UEFI / BIOS, `phai-init` / `phai-rc`, `/etc/phai-release` | `VARIANT_ID=server` / `desktop`, คนละ profile ของแผ่น |
| แกนร่วม | `phaid`, `phai-ipc`, `phai-update`, `phai-backup`, `phai-install`, `phai-discover`, `phai-ntp`, `phai-dhcp`, `phai-crypto` | Server เปิดหน้าแอดมินที่พอร์ต 80 / 443 และแจกเวลาให้ออฟฟิศ |
| จอ | `phai-display` ตัวเดียวกัน (Wayland, DRM, evdev, OpenType) และหน้า login ของไผ่ | Server เปิด **จัดการเซิร์ฟเวอร์** (ข้อ 7.1 ข้อ 42) Desktop เปิดเดสก์ท็อปและโปรแกรมของคน |
| เครือข่ายขาเข้า | - | Server: `phai-fw` (nf_tables), `phai-ssh` (อยู่ในแผ่น ปิดไว้), HTTPS ของ `phaid` · Desktop: ยังไม่มีกฎกำแพงไฟของตัวเอง |
| ภาษาไทย | `phai-font` วาดทั้งสองรุ่น | Server มีไทยในหน้าเว็บด้วย ซึ่งเบราว์เซอร์ของคนดูวาด |
| โปรแกรม | ฟอร์มของ Phai Studio | Desktop: รูป เสียง วิดีโอ เมล (`phai-image`, `phai-audio`, `phai-video`, STARTTLS) และโปรแกรมของ Windows · Server: ไม่มีโปรแกรมของ Windows (ข้อ 7.1 ข้อ 35) |

## 6. ยังไม่ได้เขียนลงเป็นมาตรฐาน (เปิดให้ทบทวน)

สิ่งที่โค้ดทำอยู่แต่ไม่มีเอกสารบอก หรือเรื่องที่ยังเปิดอยู่ เรียงจากที่กระทบหลายที่ก่อน

1. **ที่วางไฟล์ไม่มีเอกสารของตัวเอง** ข้อ 2.1 ของหน้านี้รวบรวมจากโค้ดและ overlay เป็นครั้งแรก ยังไม่มีข้อตัดสินว่าเมื่อของไผ่ลงเป็นแพ็กเกจ `.apk`
   (ข้อ 7.1 ข้อ 7) จะยังอยู่ที่ `/usr/local/bin` หรือย้ายไป `/usr/bin` ตาม FHS ซึ่ง `/usr/local` เป็นของผู้ดูแลเครื่อง
2. **crate จากข้างนอก:** blueprint 2.5 เสนอ (ก) ใช้ RustCrypto และข้อ 7.1 ข้อ 6 อนุญาตไว้ แต่ที่ทำจริงคือ (ข) เขียนเองทั้งหมด และ `Cargo.lock`
   ไม่มี crate จากข้างนอกเลย ตาราง 2.2 ของ blueprint ยังเขียนว่า `phai-crypto` "มีแล้วบางส่วน ส่วนที่เหลือมากับ `phai-link`" ควรจดเป็นข้อตัดสินว่า
   workspace นี้ไม่มี crate จากข้างนอก (และ `libc` ก็ไม่ใช้: syscall เรียกตรงด้วย `extern "C"`)
3. **`phai-thai` ยังไม่มี** blueprint 2.2 อ้าง Unicode UAX #29, UAX #14, มอก. 620-2533 (TIS-620 / code page 874) และ WTT 2.0 ให้ crate นี้
   และ blueprint 2.9 เขียนว่า "code page 874 (มีใน `phai-thai` แล้ว)" แต่ในโค้ดไม่มีที่ไหนอ้างมาตรฐานเหล่านี้ ขอบเขตตัวอักษรและการตัดคำอยู่ใน
   `phai-font` (พจนานุกรมของไผ่) ต้องตัดสินว่าจะยึด UAX #29 / #14 เป็นสเปกของการตัดคำหรือคงพจนานุกรม และ TIS-620 ใช้ที่ไหน
4. **ชื่อโฟลเดอร์ของคน:** `phai-notes` และ `phai-view` ใช้ `~/เอกสาร`, `~/รูปภาพ` ตรงๆ ส่วน `phai-win` (กำลังเอาออก) อ่าน `user-dirs.dirs` และมีค่าเริ่มต้นเป็นชื่ออังกฤษ
   (Documents, Pictures ...) ไม่มีเอกสารบอกว่าโฟลเดอร์ของคนชื่อไทยหรืออังกฤษ และใครเขียน `user-dirs.dirs` ควรให้ทุกโปรแกรมอ่านจาก `user-dirs.dirs` อย่างเดียว
5. **locale:** `phai-display` ให้ `LANG=th_TH.UTF-8` กับโปรแกรมของคน แต่ musl ไม่มีฐานข้อมูล locale แบบ glibc
   ยังไม่มีที่ไหนเขียนว่า locale ของ Phai คืออะไร วันที่ พ.ศ. และรูปแบบตัวเลขไทย (desktop/docs/blueprint.md ข้อ 3) อยู่ที่ crate ไหน
6. **กฎกำแพงไฟของ Desktop** ยังไม่ได้ออกแบบ: กฎของ Server จะทิ้งคำตอบ mDNS ที่ Desktop ต้องใช้ (`phai find`, `find on` ของ `phai-ntp`) (server/HANDOFF.md, ร4)
7. **สคริปต์ตรวจ "สะอาด":** `phai-clean` ตรวจกติกาข้อ 1, 2, 3, 5, 6 (และ 7-8 เมื่อให้รายการแพ็กเกจ) ก่อนทุก build ของทั้งสองแผ่น
   `phai status --clean` กับหน้าขอบคุณนับระดับด้วยฟังก์ชันเดียวกัน (`phai_sys::clean`) ที่ยังเหลือ: โค้ดที่ใช้แค่บน Windows ของ `phai-app` (`win.rs`) มี `unsafe` 42 จุดที่ยังไม่มีคำอธิบาย
8. **รูปแบบไฟล์ของไผ่ที่ยังอยู่แค่ในโค้ด:** ไฟล์คำตอบของตัวติดตั้ง, `firewall.conf`, `ntp.conf`, `/etc/phai/desktop.conf`
   ยังไม่มีเอกสารแบบ `docs/*-format.md` ที่มีเลขรุ่น ทั้งที่คนและโปรแกรมอื่นจะอ่านและเขียนมัน
9. **ไฟล์โปรโตคอลของ Wayland มาจาก branch `main`** ไม่ใช่รุ่นที่ออกแล้วของ wayland-protocols (desktop/protocol/README.md) ควรตัดสินว่าจะยึดรุ่นไหน
   และทั้ง 13 ไฟล์มีตาราง แต่ `phai-display` เปิดเป็น global 9 interface (`text-input-v3` สำหรับพิมพ์ไทยในโปรแกรมของคนอื่นยังไม่มี)
10. **TLS ยังไม่ตรวจการเพิกถอนใบรับรอง** (`phai-tls`: "Not yet: 0-RTT; client certificates of our own; revocation") ต้องเลือกว่าจะใช้ OCSP, CRL หรือไม่ตรวจ
    (ใบรับรองของออฟฟิศมี CRL แล้ว: บร4) และโทรศัพท์ที่ไว้ใจ CA ของ Phai Server ยังไม่ได้ลองบนเครื่องจริง
11. **`phai-link`** (CPace และ Noise_XXpsk3, [link.md](link.md)) มีแล้ว แต่ HTTP / NTP ระหว่างเครื่องในออฟฟิศบางทางยังไม่ผ่านมัน
    ควรเขียนว่าทางไหนต้องเข้ารหัส
12. **WCAG ของความต่างสี** blueprint 2.3 อ้างให้ `phai-theme` แต่ crate นี้ไม่มี และไม่มีเทสต์ที่ตรวจความต่างสีของแก้วหยดน้ำ (ตอนนี้ธีมอยู่ที่ phai-studio)
13. **IPP Everywhere (PWG 5100.14)** blueprint 2.8 อ้างไว้ แต่ `phai-print` อ้างแค่ RFC 8010 / 8011 และ PWG 5102.4 ยังไม่ได้ตรวจกับเครื่องพิมพ์จริง
14. **`mimeapps.list` และไฟล์ `.desktop` ใน overlay ของ Desktop** ใช้สเปกของ freedesktop.org (MIME Applications Associations) แต่ไม่มีโค้ดหรือเอกสารของไผ่อ้างถึง
15. **ตัวบูตของไผ่**สำหรับทาง removable ของ UEFI (`\EFI\BOOT\BOOTX64.EFI`) ยังเป็นแค่แบบ อย่างหลังต้องดาวน์โหลด target `x86_64-unknown-uefi`
