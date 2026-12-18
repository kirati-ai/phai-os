# Phai Desktop

**ระบบปฏิบัติการไผ่ รุ่นเดสก์ท็อป** คอมพิวเตอร์สำหรับบ้าน โรงเรียน และสำนักงานที่อยากเลิกใช้ Windows
ภาษาไทยมาก่อน ใช้ kernel ของ Linux บนฐาน Alpine ส่วนหน้าจอ เดสก์ท็อป และโปรแกรมพื้นฐานเป็นของไผ่เอง เขียนด้วย Rust

**Phai OS, desktop edition.** A computer for homes, schools and offices leaving Windows. Thai
first. The Linux kernel on Alpine; the display server, desktop and basic apps are Phai's own, in Rust.

Its sibling is [Phai Server](../server), in the same repository, phai-os.

## ตอนนี้ทำอะไรได้ / What works now

The first piece of Phai's own display server: Wayland's wire format, written from the
specification, with tests (`crates/phai-wayland` at the repository's root). Nothing draws on a screen yet; the stages are
in [docs/plan.md](docs/plan.md).

## Build

```
cargo test --offline
cargo build --offline --release --target x86_64-unknown-linux-musl
```

© 2026 Phai Family by Monrak Net (Kirati Kittikhun). ใบอนุญาตไผ่ 1.1 · Phai License 1.1 ([LICENSE](../LICENSE)): ใช้ฟรี ซอร์สโค้ดเปิดให้อ่านและเรียนได้ฟรี การแก้ตัวโครงการแล้ว compile หรือแจกฉบับที่แก้ต้องมีหนังสืออนุญาตที่ กีรติ กิจติคุณ ลงนาม ฉบับที่ไผ่ปล่อยเองแจกต่อได้ฟรีโดยไม่แก้ ของที่คุณสร้างด้วยมันเป็นของคุณ การเอาตัวโครงการไปขายต้องมีหนังสืออนุญาตที่ กีรติ กิจติคุณ ลงนาม / free to use; the source is open to read and to learn from; changing the project and compiling or giving out the changed version needs a licence signed by Kirati Kittikhun, while Phai's own releases may be passed on free, unchanged; what you make with it is yours; selling the project itself needs a licence signed by Kirati Kittikhun. Parts by others keep their own licences ([NOTICE](../NOTICE)); what came out from 2026-12-17 to 2026-12-18 came under the Phai License 1.0, and what was made before 2026-12-17 under MIT.
