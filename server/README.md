# Phai Server

**ระบบปฏิบัติการไผ่ บทบาทเซิร์ฟเวอร์** เซิร์ฟเวอร์หลักของสำนักงาน บูตจากแผ่นเดียว ติดตั้งเองได้โดยไม่ต้องมีอินเทอร์เน็ต
มีหน้าจอกราฟิกภาษาไทย (จัดการเซิร์ฟเวอร์) และดูแลผ่านหน้าเว็บหรือมือถือได้ ใช้ kernel ของ Linux บนฐาน Alpine
ส่วนของไผ่เองทั้งหมดเขียนด้วย Rust จากสเปก

**Phai OS, the server role.** The office's main server on one CD: it installs itself with no internet, opens into a Thai
graphical Server Manager, and can be run from a web page or a phone. The Linux kernel on Alpine, with everything of
Phai's own written in Rust from the specifications.

Roles are turned on one at a time, each with its own window: DHCP and DNS, web, the database (Phai SQL), mail, file
sharing (SMB), printing, the directory, the office's certificate authority, VPN, the firewall, time, SSH and backups.
Its sibling is [Phai Desktop](../desktop), in the same repository. Where each part stands: [docs/status.md](../docs/status.md).

## ลองใช้ / Try it

ระบบปฏิบัติการไผ่ 1.0 รุ่นทดลอง · Phai OS 1.0 Preview: สำหรับลองดู ไม่ใช่สำหรับงานจริง ใช้ใน LAN ข้อมูลอาจหาย
For trying only: not for real work; use it on a LAN; data may be lost.

## Build

```
cargo test --offline
cargo build --offline --release --target x86_64-unknown-linux-musl
```

Run from the repository's root. The second command makes static Linux programs on Windows, with no C toolchain.
The CD: `sh server/tools/iso-build.sh`, then `sh server/tools/iso-test.sh server/out/<iso> bios 2048` (QEMU).
The plan: [docs/plan.md](docs/plan.md); the design: [docs/blueprint.md](../docs/blueprint.md).

© 2026 Phai Family by Monrak Net (Kirati Kittikhun). GNU GPL รุ่น 2 · GNU General Public License version 2 ([LICENSE](../LICENSE), [NOTICE](../NOTICE)).
