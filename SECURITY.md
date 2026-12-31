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

## เวลาที่เราตั้งใจทำให้ได้ / What we aim for

ทีมเล็ก จึงเป็นเป้าหมาย ไม่ใช่คำรับประกัน ถ้าช้ากว่านี้เราจะบอกผู้แจ้ง / We are a small team: these are aims, not a guarantee, and we tell the reporter when one slips.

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

## ช่องโหว่ที่รู้แล้วในแผ่นรุ่น Preview และ Alpha 1.5.6 / Known issues in the Preview CDs and in Alpha 1.5.6

แผ่น Alpha 1.5.6 (31 ธันวาคม 2569) ใช้แพ็กเกจ Alpine ชุดเดียวกัน ตารางนี้จึงใช้กับมันด้วย: ดูจากรายการแพ็กเกจในแผ่น FFmpeg ของเดสก์ท็อปยังเป็น 8.1.4-r0 ·
The Alpha 1.5.6 images (31 December 2026) use the same set of Alpine packages, so this table is theirs too: by the images' own package list, the Desktop's FFmpeg is still 8.1.4-r0.

ตรวจกับแพ็กเกจในแผ่นจริงและฐานข้อมูลแพ็กเกจของ Alpine (pkgs.alpinelinux.org) เมื่อ 2026-12-21 เรื่อง FFmpeg ตรวจซ้ำ 2026-12-24 ·
Checked against the packages on the CDs and Alpine's package index on 2026-12-21; FFmpeg again on 2026-12-24.

| ช่องโหว่ / Issue | อยู่ในแผ่น / On the CD | สถานะ / Status |
|---|---|---|
| **FFmpeg CVE-2026-151040** (CVSS 7.3): heap out-of-bounds write ใน filter เสียง `headphone` เมื่อใช้โหมด `hrir=multich` กับเสียงราว 130 ช่องขึ้นไป / in the `headphone` audio filter, in its `hrir=multich` mode with about 130 channels or more | Desktop: `ffmpeg-libavfilter 8.1.4-r0` (Alpine v3.24) · Server: ไม่มี FFmpeg / none | **ยังเปิดอยู่ / OPEN.** กระทบถึงรุ่น 9.1 และ Red Hat นับ 8.1.4 ว่าโดนด้วย / affects FFmpeg through 9.1; Red Hat counts 8.1.4 in. ต้องสั่งใช้ filter นี้เอง การเปิดไฟล์ตามปกติไม่เรียก / the filter has to be asked for; opening a file does not run it. |
| **FFmpeg CVE-2026-156405** (CVSS 7.3): heap buffer overflow ใน filter เสียง `afir` เมื่อใช้ impulse response ยาวมากกับ partition ขนาดใหญ่ / in the `afir` audio filter with a very long impulse response and large partitions | เหมือนข้างบน / as above | **ยังเปิดอยู่ / OPEN.** กระทบถึงรุ่น 9.1 / affects FFmpeg through 9.1. ต้องสั่งใช้ filter นี้เอง / the filter has to be asked for. |
| **FFmpeg CVE-2026-156404** (CVSS 7.3): heap buffer overflow ใน filter `siti` เมื่อ build มี `size_t` 32 บิต / in the `siti` filter on builds with a 32-bit `size_t` | เหมือนข้างบน / as above | **ไม่น่ากระทบแผ่นนี้ / NOT EXPECTED TO AFFECT THE CD:** แผ่นเป็น 64 บิตเท่านั้น / the CDs are 64-bit only. |
| **ศูนย์รีโมทไผ่ · Phai Desk Centre** (บทบาทของ Server, ปิดไว้ตั้งแต่ติดตั้ง / off by default): agent ทุกเครื่องถือรหัสลับร่วมตัวเดียว ผู้ที่ได้รหัสไปปลอมเป็น ID เครื่องอื่นได้ แต่อ่านข้อมูลใน session ไม่ได้ / every agent holds one shared secret: whoever obtains it can claim any machine's ID, but cannot read a session's data | ยังไม่อยู่ในแผ่น Preview ที่ build แล้ว / not on the Preview CDs built so far | **ปิดแล้วสำหรับเครื่อง Phai OS ใหม่ / CLOSED for new Phai OS machines** (โค้ด, ยังไม่ได้ลองบนแผ่น / in code, not yet tried on a CD): แต่ละเครื่องเซ็นด้วยกุญแจของตัวเอง relay จำไว้ใน `--machines-file` / each machine signs with its own key, kept by the relay in `--machines-file` (phai-desk a997fbd). **ยังเหลือ / REMAINING:** agent ของ Windows ที่ติดตั้งไว้ก่อนยังใช้รหัสลับร่วม relay จึงยังรับรหัสนั้น จนกว่า Windows ทุกเครื่องได้ agent รุ่นใหม่ เปิดบทบาทนี้เฉพาะใน LAN ที่ไว้ใจได้จนถึงตอนนั้น / Windows agents installed before still use the shared secret, so the relay still takes it until every Windows machine has the new agent; until then, turn the role on only in a trusted LAN. |
| Linux CVE-2026-98432 (CVSS 9.8): use-after-free ในโค้ด IPv4 / in IPv4 networking | ทั้งสองแผ่น / both: `linux-lts 6.18.70-r0` | **แก้แล้ว / FIXED** |
| OpenSSH (ช่องโหว่ 2026-12) | `openssh-server 10.3_p1-r2` | **แก้แล้ว / FIXED**, และ SSH ปิดไว้ตั้งแต่แรก เปิดเมื่อใส่กุญแจ (ตอนติดตั้งหรือในแผงควบคุม) หรือเมื่อเจ้าของเครื่องเปิด "ให้ช่างเข้าดูแล" ซึ่งปิดเองในหนึ่งชั่วโมง / and SSH is off until a key is given (at install or in the control panel), or the owner turns on "let a helper in", which closes by itself after an hour ([docs/ssh-access.md](docs/ssh-access.md)) |
| root บน live CD ไม่มีรหัสผ่าน / live CD root with an empty password | — | **แก้แล้ว / FIXED**: บัญชีรหัสว่างถูกล็อกก่อนหน้า login ขึ้น (`phai-live-lock`) / accounts with an empty password are locked before any login prompt |

Alpine v3.24 ยังมีแค่ FFmpeg 8.1.4-r0 (2026-12-02) เมื่อ Alpine ออกแพ็กเกจที่แก้ จะส่งเป็นอัปเดตที่เซ็นของ Phai ·
Alpine v3.24 still has only FFmpeg 8.1.4-r0 (2026-12-02); when it ships a patched package, it goes out as a signed Phai update.

แผ่นรุ่น Preview และแผ่น Linux Kernel ของ Alpha 1.5.6 ใช้ Linux kernel ส่วนแผ่น Phai Kernel ใช้เคอร์เนลไผ่ ทุกแผ่นใช้แพ็กเกจของ Alpine Linux: ช่องโหว่ของ Alpine เป็นของแผ่นเราด้วยจนกว่าจะได้อัปเดต ·
The Preview CDs and the Linux Kernel images of Alpha 1.5.6 run Alpine Linux's kernel, the Phai Kernel images run Phai Kernel, and all of them use Alpine's packages: Alpine's vulnerabilities are ours too until an update is shipped.

## สิ่งที่ทำอยู่แล้ว / What is already done

กฎที่ทุกโปรแกรมไผ่ถือ: ปิดไว้ก่อนและใช้สิทธิ์น้อยที่สุด ไม่เชื่อข้อมูลที่เข้ามา (มีขีดจำกัดและ fuzz) เข้ารหัสตามสเปกเท่านั้น
สุ่มจาก kernel เท่านั้น ความลับไม่หลุดลง log หรือ URL และอัปเดตต้องมีลายเซ็น
ผลทดสอบของประตูที่หันออกเครือข่าย (เทสต์จากสเปก โปรแกรมจริง และ fuzz) อยู่ใน [docs/cert](docs/cert/README.md)

The rules every Phai program keeps: closed by default with the least rights, every input distrusted (limits and fuzzing),
cryptography only from the specifications, random only from the kernel, no secret in a log or a URL, and updates only when signed.
The test results of the doors that face the network (the specification's tests, real programs, fuzzing) are in [docs/cert](docs/cert/README.md).
