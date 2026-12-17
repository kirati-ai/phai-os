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

© 2026 Phai Family by Monrak Net (Kirati Kittikhun). ใบอนุญาตไผ่ 1.0 · Phai License 1.0 ([LICENSE](../LICENSE)): ใช้ เรียน แก้ และแบ่งปันได้ฟรี ของที่คุณสร้างด้วยมันเป็นของคุณ การเอาตัวโครงการไปขายต้องมีหนังสืออนุญาตที่ กีรติ กิจติคุณ ลงนาม / free to use, learn from, change and share; what you make with it is yours; selling the project itself needs a licence signed by Kirati Kittikhun. Parts by others keep their own licences ([NOTICE](../NOTICE)); what was made before 2026-12-17 came under MIT.
