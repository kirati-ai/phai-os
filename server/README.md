# Phai Server

**ระบบปฏิบัติการไผ่ รุ่นเซิร์ฟเวอร์** เซิร์ฟเวอร์สำนักงานสำเร็จรูป บูตจากแผ่นเดียว ติดตั้งเองได้โดยไม่ต้องมีอินเทอร์เน็ต
ดูแลผ่านหน้าเว็บภาษาไทยหรือมือถือ ใช้ kernel ของ Linux บนฐาน Alpine และส่วนของไผ่เองทั้งหมดเขียนด้วย Rust

**Phai OS, server edition.** An office server on one ISO: it installs itself with no internet and is
run from a Thai web page or a phone. The Linux kernel on Alpine, with everything of Phai's own in Rust.

Its sibling is [Phai Desktop](../desktop), in the same repository, phai-os. Phai Suite is a different thing: the bundle of a
server and all of Phai's programs (Phai ERP, Phai Desk and the rest), installed in one go.

## ตอนนี้ทำอะไรได้ / What works now

```
$ phai status
Machine   alpine-phai (Alpine Linux v3.24)
Up        less than a minute
Memory    332 of 971 MiB used (34%)
Load      0.75 0.16 0.05
```

`phai status --th` ให้ภาษาไทย สำหรับหน้าจอที่วาดอักษรไทยได้

## Build

```
cargo test --offline
cargo build --offline --release --target x86_64-unknown-linux-musl
```

Run from the repository's root. The second command makes a static Linux program on Windows,
with no C toolchain. How to run it on the Alpine VM is in [CLAUDE.md](../CLAUDE.md); the plan is
in [docs/plan.md](docs/plan.md).

© 2026 Phai Family by Monrak Net (Kirati Kittikhun). ใบอนุญาตไผ่ 1.1 · Phai License 1.1 ([LICENSE](../LICENSE)): ใช้ฟรี ซอร์สโค้ดเปิดให้อ่านและเรียนได้ฟรี การแก้ตัวโครงการแล้ว compile หรือแจกฉบับที่แก้ต้องมีหนังสืออนุญาตที่ กีรติ กิจติคุณ ลงนาม ฉบับที่ไผ่ปล่อยเองแจกต่อได้ฟรีโดยไม่แก้ ของที่คุณสร้างด้วยมันเป็นของคุณ การเอาตัวโครงการไปขายต้องมีหนังสืออนุญาตที่ กีรติ กิจติคุณ ลงนาม / free to use; the source is open to read and to learn from; changing the project and compiling or giving out the changed version needs a licence signed by Kirati Kittikhun, while Phai's own releases may be passed on free, unchanged; what you make with it is yours; selling the project itself needs a licence signed by Kirati Kittikhun. Parts by others keep their own licences ([NOTICE](../NOTICE)); what came out from 2026-12-17 to 2026-12-18 came under the Phai License 1.0, and what was made before 2026-12-17 under MIT.
