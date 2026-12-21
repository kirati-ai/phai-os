# Phai Desktop

**ระบบปฏิบัติการไผ่ บทบาทเดสก์ท็อป** คอมพิวเตอร์สำหรับบ้าน โรงเรียน และสำนักงานที่อยากเลิกใช้ Windows ภาษาไทยมาก่อน
ใช้ kernel ของ Linux บนฐาน Alpine ส่วน display server เดสก์ท็อป และโปรแกรมพื้นฐานเป็นของไผ่เอง เขียนด้วย Rust

**Phai OS, the desktop role.** A computer for homes, schools and offices leaving Windows. Thai first. The Linux kernel on
Alpine; the display server (a Wayland compositor written from the specification), the desktop and the basic programs are
Phai's own, in Rust, and every screen is a form designed in Phai Studio.

Its sibling is [Phai Server](../server), in the same repository. Where each part stands: [docs/status.md](../docs/status.md).

## ลองใช้ / Try it

ระบบปฏิบัติการไผ่ 1.0 รุ่นทดลอง · Phai OS 1.0 Preview: สำหรับลองดู ไม่ใช่สำหรับงานจริง ข้อมูลอาจหาย
For trying only: not for real work; data may be lost.

## Build

```
cargo test --offline
cargo build --offline --release --target x86_64-unknown-linux-musl
cargo run -p phai-display --example preview -- desktop.png
```

The last command draws the desktop to a picture on any machine. The CD: `sh desktop/tools/iso-build.sh`.
The plan: [docs/plan.md](docs/plan.md); the design: [docs/blueprint.md](docs/blueprint.md).

© 2026 Phai Family by Monrak Net (Kirati Kittikhun). GNU GPL รุ่น 2 · GNU General Public License version 2 ([LICENSE](../LICENSE), [NOTICE](../NOTICE)).
