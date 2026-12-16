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

## สิ่งที่ทำอยู่แล้ว / What is already done

ดู docs/security.md (กฎของทุกโปรแกรมไผ่) และ docs/cert (ใบรับรองของทุกประตูที่หันออกเครือข่าย: เทสต์จากสเปก ใช้กับโปรแกรมจริง และ fuzz)

See docs/security.md (the rules every Phai program keeps) and docs/cert (each network-facing door's certificate: the specification's tests, real programs, and fuzzing).
