# Phai Server: แผนงาน

> ระบบปฏิบัติการไผ่มี 2 รุ่น คือ Phai Desktop และ Phai Server (repo นี้) · เริ่ม 30 พฤศจิกายน 2569
> ใช้ kernel ของ Linux บนฐาน Alpine ส่วนของไผ่เองเขียนด้วย Rust

## เป้าหมาย

เซิร์ฟเวอร์สำนักงานที่คนไม่ใช่ไอทีติดตั้งและดูแลเองได้ ทำได้ทุกอย่างที่ Phai Suite ทำได้ (ติดตั้งจากจอหรือมือถือ
หน้าแอดมินภาษาไทย สำรองข้อมูลทุกคืน หน้าจอสถานะ ได้ Phai ERP และ Phai Desk ในแผ่นเดียว) แต่ใช้โปรแกรม Rust
ของไผ่แทน shell script และ PHP ทีละชิ้น จนสุดท้ายใช้ phai-sql แทน MariaDB ได้ด้วย

**ทำไมต้องเปลี่ยนจาก shell กับ PHP:** ทดสอบบน Windows ได้, error ชัด, โปรแกรมเดียวทำงานได้ทั้ง x86_64 และ ARM
ไม่ต้องพึ่ง PHP ในส่วนของระบบ และใช้โค้ดร่วมกับ Phai Desktop ได้

## ลำดับงาน

แต่ละขั้นใช้ผลงานของขั้นก่อนหน้า ติ๊ก `[x]` เมื่อทำเสร็จ**และ**ทดสอบบน Alpine แล้วเท่านั้น

### ขั้น 0: โครงโปรเจกต์ (เสร็จ 2026-11-30)
- [x] workspace ของ Rust: `phai-sys` (อ่านสถานะเครื่อง) และคำสั่ง `phai`
- [x] build โปรแกรม Linux แบบ static บน Windows ได้เลย ไม่ต้องมี C toolchain
- [x] `phai status` รันบน VM Alpine-Phai ได้จริง

### ขั้น 1: แผ่น ISO ของ Phai Server
- [ ] เอา mkimage profile จาก `phai-suite/phai-iso` มาเป็นของ repo นี้ (ชื่อ ISO, label, `/etc/os-release` ของไผ่: `ID=phai`, `VARIANT_ID=server`)
- [ ] ใส่โปรแกรม `phai` ลงในแผ่น แล้ว `phai status` บอกชื่อ "Phai Server"
- [ ] บูตใน VM Phai-Server-Test ได้ทั้ง BIOS และ UEFI

### ขั้น 2: Rust แทน shell script ทีละชิ้น
ของเดิมใน Phai Suite → ของใหม่ (ทำทีละชิ้น ทดสอบให้ผ่านแบบเดียวกับของเดิมก่อนไปชิ้นถัดไป)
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
- [ ] Phai Server 2.0 แทน Phai Suite 1.x พร้อมทางย้ายข้อมูลจากเครื่องเดิม

### ขั้น 6: ARM (aarch64)
- [ ] build `--target aarch64-unknown-linux-musl` และแผ่น ARM (ความรู้จาก Phai Suite phase 7)

## เรื่องที่รอเจ้านายตัดสินใจ

1. **ฐานของระบบ:** ผมเลือก Alpine ให้ทั้งสองรุ่น เพราะ Phai Suite ทำมาแล้ว แผ่นเล็ก และ musl ทำให้โปรแกรม Rust เป็น static ได้ (ทางเลือกอื่นคือ Debian ซึ่งมีโปรแกรมให้ใช้มากกว่า แต่ใหญ่กว่า)
2. **license** ของ Phai OS (ยังไม่ได้ใส่ไฟล์ LICENSE)
3. **ชื่อรุ่น:** Phai Server 2.0 ต่อจาก Phai Suite 1.x หรือเริ่มนับ 1.0 ใหม่
