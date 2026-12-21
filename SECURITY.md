# ความปลอดภัย · Security

## แจ้งช่องโหว่ / Reporting a vulnerability

**อย่าเปิด issue สาธารณะ** ใช้ปุ่ม **Report a vulnerability** ในแท็บ Security ของ repository นี้
(GitHub private vulnerability reporting) เรื่องจะเห็นแค่ผู้ดูแลจนกว่าตัวแก้จะออก

**Do not open a public issue.** Use **Report a vulnerability** in this repository's Security tab
(GitHub private vulnerability reporting): only the maintainers see it until a fix is out.

บอกเรามาด้วย / Please include:
- รุ่นของ Phai OS (Phai Server หรือ Phai Desktop) / the Phai OS version (Phai Server or Phai Desktop)
- วิธีทำให้เกิดที่สั้นที่สุด / the shortest way to show it (คำขอ แพ็กเก็ต หรือขั้นตอนที่สั้นที่สุด / the shortest request, packet or steps)
- ผลที่เกิด / what it lets an attacker do (เข้าเครื่องจากเครือข่าย ได้สิทธิ์ root อ่านความลับ ทำให้บริการล่ม ... / getting in from the network, root, secrets read, a service crashed ...)

## สิ่งที่เราสัญญา / What we promise (ร่าง รอเจ้านายยืนยัน · draft)

| | |
|---|---|
| ตอบรับว่าได้เรื่องแล้ว / first answer | ภายใน 3 วัน / within 3 days |
| บอกว่ารับเป็นช่องโหว่หรือไม่ / confirmed or not | ภายใน 7 วัน / within 7 days |
| ตัวแก้สำหรับเรื่องร้ายแรง / a fix for a critical one | ภายใน 14 วัน / within 14 days |
| ตัวแก้สำหรับเรื่องอื่น / a fix for the others | ในรุ่นถัดไป / in the next release |

ตัวแก้ เทสต์ที่โจมตีช่องนั้น และรุ่นใหม่ ออกพร้อมกัน ผู้แจ้งได้ชื่อในบันทึกรุ่น ถ้าต้องการ

The fix, a test that attacks the hole, and a new release come out together. Reporters are thanked
in the release notes if they wish.

## รุ่นที่ได้รับการแก้ / Supported versions

ก่อน 1.0 แก้เฉพาะรุ่นล่าสุด / Before 1.0, only the latest release gets fixes.

## ช่องโหว่ที่รู้แล้วในแผ่นรุ่น Preview / Known issues in the Preview CDs

ตรวจกับแพ็กเกจในแผ่นจริงและฐานข้อมูลแพ็กเกจของ Alpine (pkgs.alpinelinux.org) เมื่อ 2026-12-21 ·
Checked against the packages on the CDs and Alpine's package index on 2026-12-21.

| ช่องโหว่ / Issue | อยู่ในแผ่น / On the CD | สถานะ / Status |
|---|---|---|
| **FFmpeg CVE-2026-156404** (CVSS 7.3): heap buffer overflow ใน filter `siti` บนระบบ 32-bit เมื่อประมวลผลวิดีโอขนาดใหญ่ / in the `siti` filter on 32-bit systems with large video | Desktop: `ffmpeg-libavfilter 8.1.4-r0` (Alpine v3.24) · Server: ไม่มี FFmpeg / none | **ยังเปิดอยู่ / OPEN.** Alpine v3.24 ยังไม่มีรุ่นที่แก้ (8.1.4-r0, 2026-12-02); ยังไม่มีหน้าใน security.alpinelinux.org. ความเสี่ยงต่ำ: แผ่นเป็น 64-bit (x86_64) เท่านั้น และ `siti` เป็น filter วัดคุณภาพภาพ ไม่ทำงานตอนเปิดดูวิดีโอตามปกติ แต่ยืนยัน 100% ไม่ได้จนกว่าต้นทางจะลงรายละเอียด. แก้เมื่อ Alpine ออกแพ็กเกจที่แก้ แล้วส่งเป็นอัปเดตที่เซ็นของ Phai / Low risk: the CDs are 64-bit only and `siti` is a quality-measuring filter that ordinary playback does not run; not confirmed until upstream publishes details. Fixed when Alpine ships a patched package, delivered as a signed Phai update. |
| **ศูนย์รีโมทไผ่ · Phai Desk Centre** (บทบาทของ Server, ปิดไว้ตั้งแต่ติดตั้ง / off by default): agent ทุกเครื่องถือรหัสลับร่วมตัวเดียว ผู้ที่ได้รหัสไปปลอมเป็น ID เครื่องอื่นได้ แต่อ่านข้อมูลใน session ไม่ได้ / every agent holds one shared secret: whoever obtains it can claim any machine's ID, but cannot read a session's data | ยังไม่อยู่ในแผ่น Preview ที่ build แล้ว / not on the Preview CDs built so far | **ปิดแล้วสำหรับเครื่อง Phai OS ใหม่ / CLOSED for new Phai OS machines** (โค้ด, ยังไม่ได้ลองบนแผ่น / in code, not yet tried on a CD): แต่ละเครื่องเซ็นด้วยกุญแจของตัวเอง relay จำไว้ใน `--machines-file` / each machine signs with its own key, kept by the relay in `--machines-file` (phai-desk a997fbd). **ยังเหลือ / REMAINING:** agent ของ Windows ที่ติดตั้งไว้ก่อนยังใช้รหัสลับร่วม relay จึงยังรับรหัสนั้น จนกว่า Windows ทุกเครื่องได้ agent รุ่นใหม่ เปิดบทบาทนี้เฉพาะใน LAN ที่ไว้ใจได้จนถึงตอนนั้น / Windows agents installed before still use the shared secret, so the relay still takes it until every Windows machine has the new agent; until then, turn the role on only in a trusted LAN. |
| Linux CVE-2026-98432 (CVSS 9.8): use-after-free ในโค้ด IPv4 / in IPv4 networking | ทั้งสองแผ่น / both: `linux-lts 6.18.70-r0` | **แก้แล้ว / FIXED** |
| OpenSSH (ช่องโหว่ 2026-12) | `openssh-server 10.3_p1-r2` | **แก้แล้ว / FIXED**, และ SSH ปิดไว้ตั้งแต่แรก เปิดเมื่อผู้ติดตั้งให้กุญแจเท่านั้น / and SSH is off unless a key is given at install |
| root บน live CD ไม่มีรหัสผ่าน / live CD root with an empty password | — | **แก้แล้ว / FIXED**: บัญชีรหัสว่างถูกล็อกก่อนหน้า login ขึ้น (`phai-live-lock`) / accounts with an empty password are locked before any login prompt |

แผ่นรุ่น Preview ใช้ Linux kernel และแพ็กเกจของ Alpine Linux: ช่องโหว่ของ Alpine เป็นของแผ่นเราด้วยจนกว่าจะได้อัปเดต ·
The Preview CDs run Alpine Linux's kernel and packages: Alpine's vulnerabilities are ours too until an update is shipped.
รายการการโจมตีที่ทดสอบกับโค้ดของไผ่เอง / attacks tested against Phai's own code: docs/known-attacks.md.

## สิ่งที่ทำอยู่แล้ว / What is already done

ดู docs/security.md (กฎของทุกโปรแกรมไผ่) และ docs/cert (ใบรับรองของทุกประตูที่หันออกเครือข่าย: เทสต์จากสเปก ใช้กับโปรแกรมจริง และ fuzz)

See docs/security.md (the rules every Phai program keeps) and docs/cert (each network-facing door's certificate: the specification's tests, real programs, and fuzzing).
