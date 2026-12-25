# ระบบปฏิบัติการไผ่ 1.0.1 รุ่นทดลอง · Phai OS 1.0.1 Preview

## ภาษาไทย

**แก้อะไรในรุ่น 1.0.1**
- **ติดตั้งเสร็จแล้วเปิดเครื่องไม่ขึ้น** (Lenovo: `Error 1962: No operating system found`) ตัวติดตั้งรุ่น 1.0.0 บอกทางเปิดเครื่องไว้ใน BIOS/UEFI ที่เดียว เครื่องที่ไม่เก็บชื่อนั้นจึงหาระบบไม่เจอ
  รุ่นนี้วางตัวเปิดเครื่องไว้ในดิสก์ด้วย (`EFI/BOOT/BOOTX64.EFI`) และเมื่อติดตั้งแบบ Legacy จะทำเครื่องหมายว่าดิสก์นี้บูตได้
  ลองใน QEMU แล้วทั้ง UEFI ที่ลบชื่อทิ้งและ Legacy ยังไม่ได้ลองซ้ำบนเครื่อง Lenovo ที่พบปัญหา
- ใครติดตั้ง 1.0.0 แล้วเปิดเครื่องได้ปกติ ไม่ต้องติดตั้งใหม่ ใครเปิดไม่ขึ้นให้ติดตั้งใหม่ด้วยแผ่นนี้ (ดิสก์จะถูกล้าง)

**นี่คืออะไร** ระบบปฏิบัติการไผ่ (Phai OS) สองแบบ บน Linux และ Alpine Linux 3.24 ส่วนของไผ่เขียนด้วย Rust
- เซิร์ฟเวอร์ไผ่ · Phai Server: `phai-server-1.0.1-preview-x86_64.iso` เครื่องแม่ข่ายของสำนักงาน ดูแลผ่านหน้าเว็บภาษาไทยและหน้าจอ จัดการเซิร์ฟเวอร์
- เดสก์ท็อปไผ่ · Phai Desktop: `phai-desktop-1.0.1-preview-x86_64.iso` คอมพิวเตอร์สำหรับบ้าน โรงเรียน สำนักงาน ภาษาไทยก่อน

**รุ่นทดลอง (Preview) หมายความว่า**
- ใช้ลองเท่านั้น ยังไม่ใช่สำหรับงานจริง ใช้ในเครือข่ายภายใน (LAN) เท่านั้น อย่าเปิดสู่อินเทอร์เน็ต
- ข้อมูลอาจหายได้ ติดตั้งลงดิสก์ที่ไม่มีข้อมูลสำคัญ (การติดตั้งจะล้างดิสก์ที่เลือกทั้งลูก)
- รุ่นถัดไปคือ Alpha แล้ว Beta, RC และ 1.0

**ที่ใช้ได้แล้ว (ทดลองใน QEMU และโน้ตบุ๊กจริงหนึ่งเครื่อง)**
- บูตจากแผ่นได้ทั้ง BIOS และ UEFI ทำงานจากหน่วยความจำ ไม่ต้องใช้อินเทอร์เน็ต ติดตั้งลงดิสก์ได้โดยไม่ต้องใช้อินเทอร์เน็ต
- หน้าจอเข้าระบบและหน้าตั้งค่าเป็นภาษาไทย วาดด้วยหน่วยประมวลผล (CPU) ไม่ต้องใช้การ์ดจอ
- เซิร์ฟเวอร์: หน้าเว็บผู้ดูแล `http://ชื่อเครื่อง/phai/` ในเครือข่ายภายใน, จัดการเซิร์ฟเวอร์ และบริการที่เปิดทีละอย่าง
  (แชร์ไฟล์, DHCP, DNS, เว็บ, จดหมาย, VPN, เครื่องพิมพ์) บางบริการยังทำไม่ครบ ดูตารางสถานะใน [README](https://github.com/kirati-ai/phai-os/blob/main/README.md)

**ที่ยังไม่มีหรือยังไม่ได้ลอง**
- SSH ปิดไว้ (Phai SSH ยังผ่านการตรวจไม่ครบ) เปิดได้ด้วยการใส่กุญแจ SSH ตอนติดตั้งหรือในแผงควบคุม หรือเปิด "ให้ช่างเข้าดูแล" ที่หน้าจอเครื่อง ซึ่งปิดเองในหนึ่งชั่วโมง ([วิธีใช้](https://github.com/kirati-ai/phai-os/blob/main/docs/ssh-access.md)) ไฟร์วอลล์เปิดพอร์ต 22 ให้เฉพาะตอนนั้น
- ไม่มีใครเข้าระบบเป็น root ด้วยรหัสว่างได้ ทั้งบนแผ่นและหลังติดตั้ง หน้าจอข้อความ (Ctrl+Alt+F2) ของแผ่นจึงเข้า root ไม่ได้
- แผ่นรุ่นนี้วาดหน้าจอด้วย CPU ยังไม่ใช้การ์ดจอ
- รุ่น 1.0.0 ลองบนเครื่องจริงแล้วใช้ได้เครื่องเดียว (Dell Vostro 14-5459) รุ่น 1.0.1 ลองในเครื่องเสมือนเท่านั้น เครื่องอื่นอาจเจอปัญหาที่เรายังไม่เห็น
- ยังไม่มีเบราว์เซอร์ไผ่บนแผ่น ใช้ Firefox ESR ไปก่อน
- ฐานข้อมูลไผ่, สตูดิโอไผ่, สตูดิโอฐานข้อมูลไผ่ และรีโมทไผ่ ไม่อยู่บนแผ่น

**ทำ USB ไผ่ · Phai USB** ([phai-usb.exe](https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-usb.exe) เพิ่มเมื่อ 25 ธันวาคม 2569) โปรแกรมบน Windows (x86-64) เขียนไฟล์ ISO ลง USB ด้วยปุ่มเดียว ภาษาไทยและอังกฤษ
- แสดงเฉพาะ USB แบบแท่ง ถามก่อนลบ แล้วอ่านกลับมาเทียบจนครบ ลองเขียน USB จริงบน Windows 11 แล้วหนึ่งอัน ยังไม่ได้ลองบน Windows 10
- Windows จะเตือนว่าไม่รู้จักผู้เผยแพร่ เพราะยังไม่มีใบรับรองลายเซ็นโค้ด

**วิธีติดตั้ง** เขียนไฟล์ ISO ลง USB (เช่น ทำ USB ไผ่, Rufus แบบ DD หรือ `dd`) แล้วบูตจาก USB แผ่นจะเปิดหน้าติดตั้งภาษาไทยเอง เลือกดิสก์ ตั้งชื่อเครื่องและผู้ใช้ แล้วรอจนเสร็จ ถอด USB แล้วเปิดเครื่องใหม่

**เครื่องที่ต้องมีอย่างน้อย** x86-64 (64 บิต), หน่วยความจำ 2 GB (แนะนำ 4 GB), ดิสก์ 20 GB ขึ้นไป, บูตแบบ BIOS หรือ UEFI (ปิด Secure Boot)

**แจ้งปัญหา** [Issues](https://github.com/kirati-ai/phai-os/issues) · [Facebook: defahroong](https://www.facebook.com/defahroong) · [LINE: fahroong55](https://line.me/ti/p/~fahroong55)
ช่องโหว่ความปลอดภัยให้แจ้งแบบส่วนตัวตาม [SECURITY.md](https://github.com/kirati-ai/phai-os/blob/main/SECURITY.md)

**ใบอนุญาต** ระบบปฏิบัติการไผ่อยู่ภายใต้ GNU GPL รุ่น 2 หรือใหม่กว่า (GPL-2.0-or-later) บนเครื่องอยู่ที่ `/usr/share/licenses/phai-os/` พร้อม NOTICE
และข้อเสนอให้ซอร์สโค้ด (SOURCE-OFFER.txt) แพ็กเกจของ Alpine และส่วนที่คนอื่นทำ
ใช้ใบอนุญาตของตัวเอง อยู่ใน `/usr/share/licenses/` ชื่อ "ไผ่" และเครื่องหมายไผ่ไม่ได้มากับ GPL

## English

**What 1.0.1 mends**: a machine that was installed whole and then would not start (Lenovo: `Error 1962: No operating system found`).
The 1.0.0 installer named Phai in the machine's BIOS/UEFI only, and a firmware that does not keep that name found no system. This one also puts
a way to start on the disk itself (`EFI/BOOT/BOOTX64.EFI`), and marks the disk as one that starts when installed in Legacy mode. Tried in QEMU, UEFI
with the names wiped and Legacy; not yet tried again on the Lenovo that showed it. If your 1.0.0 starts, there is no need to install again.

**What it is** Phai OS in two editions, on Linux and Alpine Linux 3.24, Phai's own parts in Rust:
- Phai Server (`phai-server-1.0.1-preview-x86_64.iso`): the office's server, run from a Thai web page and its Server Manager.
- Phai Desktop (`phai-desktop-1.0.1-preview-x86_64.iso`): the computer for homes, schools and offices, Thai first.

**Preview means**: for trying only, not for production; on a LAN only, never open to the internet; data may be lost (installing
erases the whole disk chosen). Alpha, Beta, RC and 1.0 come next.

**What works (tried in QEMU and on one real laptop)**: boots BIOS and UEFI from the disc, runs from RAM with no network, installs to a disk with no
network; Thai login and setup screens drawn by the processor (no graphics card needed); the Server's admin page at
`http://HOSTNAME/phai/` on the LAN, the Server Manager and its roles turned on one at a time (some are not complete: the status tables in the
[README](https://github.com/kirati-ai/phai-os/blob/main/README.en.md)).

**What does not, yet**: SSH is off (Phai SSH's certification is not complete). It comes on when an SSH key is given, at install or in the
control panel, or when the owner turns on "let a helper in" at the machine's screen, which closes by itself after an hour
([how](https://github.com/kirati-ai/phai-os/blob/main/docs/ssh-access.md)); the firewall opens port 22 only then. Nobody logs in as root with an empty password, on the disc or
after install. This disc draws with the processor, not the graphics card. 1.0.0 has worked on one real
machine (a Dell Vostro 14-5459); 1.0.1 has been tried in virtual machines only. No Phai Browser on the disc yet: Firefox ESR is there meanwhile. Phai SQL, Phai Studio,
Phai DB Studio and Phai Desk are not on it.

**Phai USB** ([phai-usb.exe](https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-usb.exe), added 25 December 2026): a Windows (x86-64) program that writes the ISO to a stick with one button, in Thai and
English. It offers USB sticks only, asks before erasing, and reads the whole stick back. It has written one real stick on Windows 11; not yet tried on
Windows 10. Windows will say it does not know the publisher: there is no code-signing certificate yet.

**Installing**: write the ISO to a USB stick (Phai USB, Rufus in DD mode, or `dd`), boot from it; the Thai installer opens by itself: choose the disk,
name the machine and the person, wait, take the stick out and restart.

**Minimum hardware**: x86-64, 2 GB RAM (4 GB advised), a 20 GB disk, BIOS or UEFI boot (Secure Boot off).

**Reporting problems**: [Issues](https://github.com/kirati-ai/phai-os/issues) · [Facebook: defahroong](https://www.facebook.com/defahroong) ·
[LINE: fahroong55](https://line.me/ti/p/~fahroong55). Security holes privately, as [SECURITY.md](https://github.com/kirati-ai/phai-os/blob/main/SECURITY.md) says.

**Licence**: Phai OS is under the GNU GPL version 2 or later (GPL-2.0-or-later), on the system in `/usr/share/licenses/phai-os/` with its
NOTICE and the written offer for the source (SOURCE-OFFER.txt). Alpine's packages and parts by others
keep their own licences, in `/usr/share/licenses/`. The names "ไผ่" / "Phai" and the
Phai mark are not granted by the GPL.
