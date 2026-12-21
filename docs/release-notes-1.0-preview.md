# ระบบปฏิบัติการไผ่ 1.0 รุ่นทดลอง · Phai OS 1.0 Preview

## ภาษาไทย

**นี่คืออะไร** ระบบปฏิบัติการไผ่ (Phai OS) สองแบบ บน Linux และ Alpine Linux 3.24 ส่วนของไผ่เขียนด้วย Rust
- เซิร์ฟเวอร์ไผ่ · Phai Server: `phai-server-1.0.0-preview-x86_64.iso` เครื่องแม่ข่ายของสำนักงาน ดูแลผ่านหน้าเว็บภาษาไทยและหน้าจอ จัดการเซิร์ฟเวอร์
- เดสก์ท็อปไผ่ · Phai Desktop: `phai-desktop-1.0.0-preview-x86_64.iso` คอมพิวเตอร์สำหรับบ้าน โรงเรียน สำนักงาน ภาษาไทยก่อน

**รุ่นทดลอง (Preview) หมายความว่า**
- ใช้ลองเท่านั้น ยังไม่ใช่สำหรับงานจริง ใช้ในเครือข่ายภายใน (LAN) เท่านั้น อย่าเปิดสู่อินเทอร์เน็ต
- ข้อมูลอาจหายได้ ติดตั้งลงดิสก์ที่ไม่มีข้อมูลสำคัญ (การติดตั้งจะล้างดิสก์ที่เลือกทั้งลูก)
- รุ่นถัดไปคือ Alpha แล้ว Beta, RC และ 1.0

**ที่ใช้ได้แล้ว (ทดลองในเครื่องจำลอง QEMU)**
- บูตจากแผ่นได้ทั้ง BIOS และ UEFI ทำงานจากหน่วยความจำ ไม่ต้องใช้อินเทอร์เน็ต ติดตั้งลงดิสก์ได้โดยไม่ต้องใช้อินเทอร์เน็ต
- หน้าจอเข้าระบบและหน้าตั้งค่าเป็นภาษาไทย วาดด้วยหน่วยประมวลผล (CPU) ไม่ต้องใช้การ์ดจอ
- เซิร์ฟเวอร์: หน้าเว็บผู้ดูแล `http://ชื่อเครื่อง/phai/` ในเครือข่ายภายใน, จัดการเซิร์ฟเวอร์ และบริการที่เปิดทีละอย่าง
  (แชร์ไฟล์, DHCP, DNS, เว็บ, ฐานข้อมูลไผ่, จดหมาย, VPN, เครื่องพิมพ์)

**ที่ยังไม่มีหรือยังไม่ได้ลอง**
- SSH ปิดไว้ (Phai SSH ยังผ่านการตรวจไม่ครบ) ผู้ดูแลเปิดเองได้ด้วย `rc-update add phai-ssh default` แล้ว `rc-service phai-ssh start` หรือใส่กุญแจ SSH ตอนติดตั้ง ไฟร์วอลล์เปิดพอร์ต 22 ให้เฉพาะตอนที่ SSH เปิดอยู่
- ไม่มีใครเข้าระบบเป็น root ด้วยรหัสว่างได้ ทั้งบนแผ่นและหลังติดตั้ง หน้าจอข้อความ (Ctrl+Alt+F2) ของแผ่นจึงเข้า root ไม่ได้
- ยังไม่ใช้การ์ดจอ (ฟีเจอร์การ์ดจอยังเข้ากับ GPL-2.0 ไม่ได้)
- เดสก์ท็อปไผ่ยังไม่เคยลองบนเครื่องจริง เซิร์ฟเวอร์ไผ่ลองบนเครื่องจริงมาแล้วหนึ่งเครื่อง
- ยังไม่มีเบราว์เซอร์ไผ่บนแผ่น

**วิธีติดตั้ง** เขียนไฟล์ ISO ลง USB (เช่น Rufus หรือ `dd`) แล้วบูตจาก USB แผ่นจะเปิดหน้าติดตั้งภาษาไทยเอง เลือกดิสก์ ตั้งชื่อเครื่องและผู้ใช้ แล้วรอจนเสร็จ ถอด USB แล้วเปิดเครื่องใหม่

**เครื่องที่ต้องมีอย่างน้อย** x86-64 (64 บิต), หน่วยความจำ 2 GB (แนะนำ 4 GB), ดิสก์ 16 GB ขึ้นไป, บูตแบบ BIOS หรือ UEFI (ปิด Secure Boot)

**แจ้งปัญหา** [เจ้านายใส่ช่องทางที่นี่]

**ใบอนุญาต** ระบบปฏิบัติการไผ่อยู่ภายใต้ GNU GPL รุ่น 2 เท่านั้น (GPL-2.0-only) บนเครื่องอยู่ที่ `/usr/share/licenses/phai-os/` พร้อม NOTICE
และข้อเสนอให้ซอร์สโค้ด (SOURCE-OFFER.txt) แพ็กเกจของ Alpine และโปรแกรมไผ่อื่นบนแผ่น (ฐานข้อมูลไผ่, ภาษาไผ่, สตูดิโอไผ่,
สตูดิโอฐานข้อมูลไผ่, รีโมทไผ่) ใช้ใบอนุญาตของตัวเอง อยู่ใน `/usr/share/licenses/` ชื่อ "ไผ่" และเครื่องหมายไผ่ไม่ได้มากับ GPL

## English

**What it is** Phai OS in two editions, on Linux and Alpine Linux 3.24, Phai's own parts in Rust:
- Phai Server (`phai-server-1.0.0-preview-x86_64.iso`): the office's server, run from a Thai web page and its Server Manager.
- Phai Desktop (`phai-desktop-1.0.0-preview-x86_64.iso`): the computer for homes, schools and offices, Thai first.

**Preview means**: for trying only, not for production; on a LAN only, never open to the internet; data may be lost (installing
erases the whole disk chosen). Alpha, Beta, RC and 1.0 come next.

**What works (tried in QEMU)**: boots BIOS and UEFI from the disc, runs from RAM with no network, installs to a disk with no
network; Thai login and setup screens drawn by the processor (no graphics card needed); the Server's admin page at
`http://HOSTNAME/phai/` on the LAN, the Server Manager and its roles turned on one at a time.

**What does not, yet**: SSH is off (Phai SSH's certification is not complete; an admin turns it on with
`rc-update add phai-ssh default` then `rc-service phai-ssh start`, or gives an SSH key at install; the firewall opens port 22
only while SSH is turned on). Nobody logs in as root with an empty password, on the disc or
after install. No graphics-card drawing (its feature is not GPL-2.0-compatible yet). Phai Desktop has never been tried on a real
machine; Phai Server has been tried on one. No Phai Browser on the disc yet.

**Installing**: write the ISO to a USB stick (Rufus, or `dd`), boot from it; the Thai installer opens by itself: choose the disk,
name the machine and the person, wait, take the stick out and restart.

**Minimum hardware**: x86-64, 2 GB RAM (4 GB advised), a 16 GB disk, BIOS or UEFI boot (Secure Boot off).

**Reporting problems**: [the owner puts the channel here]

**Licence**: Phai OS is under the GNU GPL version 2 only (GPL-2.0-only), on the system in `/usr/share/licenses/phai-os/` with its
NOTICE and the written offer for the source (SOURCE-OFFER.txt). Alpine's packages and the other Phai programs on the disc (Phai SQL,
PHS, Phai Studio, Phai DB Studio, Phai Desk) keep their own licences, in `/usr/share/licenses/`. The names "ไผ่" / "Phai" and the
Phai mark are not granted by the GPL.
