# Phai Server: แผนงาน

> ระบบปฏิบัติการไผ่มี 2 รุ่น คือ Phai Desktop และ Phai Server (repo นี้) · เริ่ม 30 พฤศจิกายน 2569
> ใช้ kernel ของ Linux บนฐาน Alpine ส่วนของไผ่เองเขียนด้วย Rust

## เป้าหมาย

> **สถานะ:** เจ้านายสั่งเริ่มขั้น 1 (2026-11-30) เริ่มจาก blueprint: [blueprint-stage1.md](blueprint-stage1.md)
> การ build ISO รอเจ้านายอนุญาตให้ดาวน์โหลด package ของ Alpine ก่อน (blueprint ข้อ 10) ขั้น 2 เป็นต้นไปยังไม่เริ่ม
>
> ต่างจาก Phai Desktop ตรงไหน: [../../phai-desktop/docs/editions.md](../../phai-desktop/docs/editions.md)

ระบบปฏิบัติการไผ่รุ่นเซิร์ฟเวอร์ ที่คนไม่ใช่ไอทีติดตั้งและดูแลเองได้ (ติดตั้งจากจอหรือมือถือ หน้าแอดมินภาษาไทย
สำรองข้อมูลทุกคืน หน้าจอสถานะ) ส่วนของระบบเป็นโปรแกรม Rust ของไผ่ ไม่ใช่ shell script และ PHP
จนสุดท้ายใช้ phai-sql แทน MariaDB ได้ด้วย

**Phai Suite ไม่ใช่โปรเจกต์นี้:** Phai Suite คือชุดรวม เซิร์ฟเวอร์ + โปรแกรมของไผ่ทั้งหมด (Phai ERP, Phai Desk และตัวอื่น)
เอาไปลงทีเดียวใช้ได้หมด ตอนนี้เซิร์ฟเวอร์ข้างในเป็น Alpine + shell + PHP ของ Phai Suite เอง
repo นี้อ่านบทเรียนจาก phai-suite ได้ แต่ไม่แก้ phai-suite

**ทำไมต้องเปลี่ยนจาก shell กับ PHP:** ทดสอบบน Windows ได้, error ชัด, โปรแกรมเดียวทำงานได้ทั้ง x86_64 และ ARM
ไม่ต้องพึ่ง PHP ในส่วนของระบบ และใช้โค้ดร่วมกับ Phai Desktop ได้

## เป้าหมาย RAM (เพิ่ม 2026-11-30 ยังไม่ได้วัด)

ส่วนของไผ่เขียนด้วย Rust ไม่มี garbage collector ไม่มี runtime แต่ RAM จะน้อยได้เพราะการออกแบบ ไม่ใช่เพราะภาษาเอง
จึงต้องวัดทุกขั้น ตัวเลขข้างล่างเป็น**ข้อเสนอของผม** รอเจ้านายยืนยัน และแก้ได้เมื่อวัดจริงครั้งแรก

**วิธีวัด:** ใช้ = `MemTotal - MemAvailable` (ตัวเลขเดียวกับ `phai status`) วัดหลังบูต 1 นาที ไม่มีใครใช้งาน
บน VM RAM 2 GB และบนเครื่องจริง จดผลทุกขั้นลง HANDOFF ถ้าเกินเป้า หาสาเหตุให้ได้ก่อนไปขั้นถัดไป

| ขั้น | ระบบมีอะไร | เป้า (ใช้ไม่เกิน) |
|---|---|---|
| 1 | Alpine + SSH + chrony + firewall + `phai` (ไม่มีเว็บ ไม่มีฐานข้อมูล) | 100 MiB |
| 2 | + `phaid` daemon ของไผ่ | 110 MiB (`phaid` เองไม่เกิน 10 MiB) |
| 3 | + หน้าเว็บของระบบที่ `phaid` ตอบเอง | 120 MiB |
| 4 | + phai-sql server แทน MariaDB (ไม่รวม Phai ERP) | ตั้งหลังวัด MariaDB ในเครื่องเดียวกันเป็นฐานเทียบ |

ตัวเลขของ Phai Suite (Apache + PHP + MariaDB + ERP) ไม่ใช่เป้าของ repo นี้ แต่ใช้เป็นฐานเทียบได้เมื่อถึงขั้น 4

## ลำดับงาน

แต่ละขั้นใช้ผลงานของขั้นก่อนหน้า ติ๊ก `[x]` เมื่อทำเสร็จ**และ**ทดสอบบน Alpine แล้วเท่านั้น

### ขั้น 0: โครงโปรเจกต์ (เสร็จ 2026-11-30)
- [x] workspace ของ Rust: `phai-sys` (อ่านสถานะเครื่อง) และคำสั่ง `phai`
- [x] build โปรแกรม Linux แบบ static บน Windows ได้เลย ไม่ต้องมี C toolchain
- [x] `phai status` รันบน VM Alpine-Phai ได้จริง

### ขั้น 1: แผ่น ISO ของ Phai Server (blueprint: [blueprint-stage1.md](blueprint-stage1.md))
- [ ] เอา mkimage profile จาก `phai-suite/phai-iso` มาเป็นของ repo นี้ (ชื่อ ISO, label, `/etc/os-release` ของไผ่: `ID=phai`, `VARIANT_ID=server`)
- [ ] ใส่โปรแกรม `phai` ลงในแผ่น แล้ว `phai status` บอกชื่อ "Phai Server"
- [ ] บูตใน VM Phai-Server-Test ได้ทั้ง BIOS และ UEFI

### ขั้น 2: Rust แทน shell script ทีละชิ้น
ของเดิมในเซิร์ฟเวอร์ของ Phai Suite → ของใหม่ (ทำทีละชิ้น ทดสอบให้ผ่านแบบเดียวกับของเดิมก่อนไปชิ้นถัดไป)
- [ ] `status.php` → `phai-sys` + `phai status --json` (หน้าแอดมินและหน้าจอสถานะอ่านจากตรงนี้)
- [ ] `phai-backup` → `phai backup` / `phai restore` (สำรองก่อนกู้คืนเสมอ รับเฉพาะชื่อไฟล์ของตัวเอง)
- [ ] `phai-setup-disk` → `phai install-disk`
- [ ] `phai-installd` และ `phai-admind` → daemon เดียว `phaid` คุยผ่าน unix socket รับคำสั่งเป็นรายการที่กำหนดไว้เท่านั้น
- [ ] `phai.start` (ตั้งรหัสผ่าน DB, วาดหน้า login) → `phai boot`

### ขั้น 3: หน้าเว็บของระบบ
- [ ] หน้าแอดมิน `/phai/`, ตัวติดตั้งผ่านมือถือ (QR + PIN) และหน้าจอสถานะ ให้ `phaid` ตอบเอง ไม่ต้องใช้ PHP
- [ ] Phai ERP ยังใช้ Apache + PHP ตามเดิม

### ขั้น 4: phai-sql แทน MariaDB
- [ ] เมื่อเซิร์ฟเวอร์ MySQL ของ phai-sql (ขั้น 5 ของ phai-sql) พร้อม ให้ Phai ERP ต่อได้และผ่านชุดทดสอบของ ERP
- [ ] สำรองข้อมูลเป็นไฟล์ `.phdb` ได้ตรงๆ

### ขั้น 5: อัปเดตและออกรุ่น
- [ ] แพ็กเกจของไผ่ที่ลงลายเซ็น อัปเดตจากหน้าแอดมินได้
- [ ] ออกรุ่นแรกของ Phai Server
- [ ] (ถ้าเจ้านายต้องการ) Phai Suite ใช้ Phai Server เป็นฐาน พร้อมทางย้ายข้อมูลจากเครื่องเดิม

### ขั้น 6: ARM (aarch64)
- [ ] build `--target aarch64-unknown-linux-musl` และแผ่น ARM (ความรู้จาก Phai Suite phase 7)

## เรื่องที่รอเจ้านายตัดสินใจ

1. ~~ฐานของระบบ~~ **ตัดสินแล้ว 2026-11-30: Alpine ทั้งสองรุ่น** (เจ้านาย: "เราจะเอา alpine นี้ล่ะ มาทำ desktop และ server")
   **และ Phai AI ด้วย** (เจ้านาย: "และรวมไปถึง phai ai ด้วย") Phai AI ยังไม่เริ่มและยังไม่มี repo
   สิ่งที่ต้องรู้ไว้: CUDA ของ NVIDIA และ ROCm ของ AMD ทำมาให้ glibc ไม่ใช่ musl ของ Alpine
   ถ้าจะใช้การ์ดจอบน Alpine ต้องไปทาง Vulkan compute (Mesa รองรับการ์ด AMD และ Intel) หรือใช้ CPU
2. **license** ของ Phai OS (ยังไม่ได้ใส่ไฟล์ LICENSE)
3. **ชื่อรุ่น:** แผ่นของ Phai Suite ใช้ชื่อ "Phai Server 1.0" อยู่แล้ว รุ่น Rust จะนับรุ่นต่อจากนั้น หรือใช้ชื่อหรือเลขอื่น
4. **Phai Suite กับ Phai Server:** วันหนึ่ง Phai Suite จะเปลี่ยนมาลงบน Phai Server หรือแยกกันไป
5. **Phai AI จะคำนวณด้วยอะไร** (ตัดสินตอนเริ่ม Phai AI ยังไม่ต้องทำตอนนี้):
   - **Vulkan compute:** ใช้การ์ดจอ AMD และ Intel ผ่าน Mesa ที่ Alpine มีอยู่แล้ว เร็ว และเป็นซอฟต์แวร์ฟรี
   - **CPU:** ใช้ได้ทุกเครื่อง ช้ากว่า เหมาะกับโมเดลเล็กและงานถามตอบ ERP
   - ทั้งสองทางเข้ากับ engine ของไผ่ที่เขียนด้วย Rust และ build เป็นไฟล์เดียวบน Windows ได้แบบ `phai`
   - ข้อเสีย: ลูกค้าที่มีการ์ด NVIDIA จะใช้ความเร็วเต็มของการ์ดได้ยาก เพราะ CUDA ไม่รองรับ musl
