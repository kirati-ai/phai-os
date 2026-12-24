# แชร์ไฟล์ของไผ่: SMB ของไผ่เอง (`phai-smb`)

`phai-smb` คือ SMB 2/3 ของไผ่เอง (blueprint 7.1 ข้อ 48) แทน Samba: เครื่อง Windows, macOS และ Linux ในออฟฟิศเปิดโฟลเดอร์
ที่ Phai Server แชร์ไว้ได้ เขียนเป็น Rust จากสเปกเปิดของ Microsoft เท่านั้น ไม่อ่านหรือลอกโค้ดของ Samba (GPL) หรือของใคร

directory ของ Phai Server (คน กลุ่ม สิทธิ์ นโยบาย: [directory.md](directory.md)) เป็นของ Phai Desktop เท่านั้น ผ่าน `phai-link`
(ข้อ 49) Windows ไม่ได้เป็นสมาชิก แต่ `phai-smb` เป็น **ประตูให้ Windows เปิดโฟลเดอร์ที่แชร์** ด้วยบัญชีและสิทธิ์ชุดเดียวกัน
เป็นบริการที่ปิดไว้เป็นค่าเริ่มต้น เปิด/ปิดจาก จัดการเซิร์ฟเวอร์ รหัสผ่านตามไดเรกทอรี ประกาศ `_smb._tcp` และพอร์ต 445
เปิดเฉพาะวงแลนของออฟฟิศ

สถานะ: ส1-ส6 เสร็จ ใช้งานได้กับ SMB client ของ Linux รวมล็อก, CHANGE_NOTIFY (โฟลเดอร์ที่เฝ้าดูบอกชื่อที่เกิด หาย เปลี่ยน
รวมทั้งต้นเมื่อขอ WATCH_TREE) และการเข้ารหัส (`server/tools/smb-test.sh` ระหว่าง Phai Server กับ Phai Desktop ที่ติดตั้งแล้ว
ผ่าน 62 ข้อ) ที่เหลือคือ ส7 กับ Windows ตัวจริง ซึ่งต้องให้ Server มี IP ของตัวเองที่พอร์ต 445 (Windows ไม่ต่อพอร์ตอื่น)

## สเปกที่ใช้

| สเปก | ใช้ทำอะไร |
|---|---|
| [MS-SMB2] | ตัวโปรโตคอล: หัวข้อความ, NEGOTIATE ถึง CHANGE_NOTIFY, การลงลายมือชื่อ, การเข้ารหัส, กุญแจ |
| [MS-NLMP] | NTLMv2: การลงชื่อเข้าใช้ด้วยชื่อและรหัสผ่านของคนในเครื่อง |
| [MS-SPNG], RFC 4178, X.690 | SPNEGO ที่ห่อ NTLM ไว้ และ ASN.1 DER ส่วนที่ต้องใช้ |
| [MS-FSCC] | ข้อมูลของไฟล์และโฟลเดอร์ (info classes) และ FSCTL |
| [MS-DTYP] | FILETIME, SID และ security descriptor |
| [MS-ERREF] | รหัส NTSTATUS |
| [MS-SRVS], [MS-RPCE] | รายการแชร์ (`NetrShareEnum` ผ่าน named pipe `srvsvc`) ที่ Explorer ใช้แสดง `\\phai-server` |
| WS-Discovery (OASIS) | ให้เครื่อง Windows เห็น Phai Server ในหน้า "เครือข่าย" |
| NIST SP 800-38B, SP 800-108, RFC 4493 | AES-CMAC และวิธีทำกุญแจของ SMB 3 |
| RFC 1320, RFC 1321, RFC 2104 | MD4, MD5, HMAC-MD5 ที่ NTLM ใช้ (เก่า ใช้กับ NTLM เท่านั้น) |

## ข้อตัดสินในแบบ

- **บังคับลงลายมือชื่อทุกข้อความเสมอ** (SIGNING_REQUIRED) Windows 11 24H2 ก็บังคับ และไม่มีใครแก้ไฟล์ระหว่างทางได้
- **ไม่พูด SMB1** รับแค่ NEGOTIATE ของ SMB1 เพื่อย้ายขึ้น SMB2 (MS-SMB2 3.3.5.3) ลูกข่ายที่รู้จักแต่ SMB1 จะถูกปิดการเชื่อมต่อ
- **ไม่มีผู้ใช้ guest** ทุกคนต้องลงชื่อด้วยบัญชีของเครื่อง
- **NTLMv2 เท่านั้น** ไม่มี NTLMv1/LM และไม่มี Kerberos เพราะ Phai Server ไม่ได้เป็นสมาชิกโดเมน
- **3.1.1 ก่อนเสมอ** ใช้ SHA-512 pre-authentication integrity และลงลายมือชื่อด้วย AES-GMAC เมื่อลูกข่ายมี
  3.0/3.0.2 ใช้ AES-CMAC กับ FSCTL_VALIDATE_NEGOTIATE_INFO, 2.0.2/2.1 ใช้ HMAC-SHA256
  (รับไว้ให้ Windows 7 ที่ยังมีในออฟฟิศ วันหน้าตั้งรุ่นต่ำสุดได้ในหน้าตั้งค่า)
- **รหัสผ่าน:** NTLM ต้องใช้ NT hash = MD4(UTF-16LE(รหัสผ่าน)) ซึ่งทำจาก SHA-512 ใน /etc/shadow ไม่ได้
  ดังนั้นเมื่อตั้งหรือเปลี่ยนรหัสผ่านของคนที่ "ใช้แชร์ไฟล์ได้" (ตัวติดตั้ง, หน้าผู้ใช้, `phai passwd`) จะเขียน
  NT hash ลง `/etc/phai/smb-users` (root เท่านั้น 0600) ด้วย ไฟล์นี้มีค่าเท่ารหัสผ่านสำหรับ SMB
  จึงมีเฉพาะคนที่เปิดสิทธิ์ และถูกลบเมื่อปิดสิทธิ์หรือลบผู้ใช้
- **แชร์อะไร:** โฟลเดอร์ใน `/etc/phai/shares` (ไฟล์เดียวกับที่ "แชร์โฟลเดอร์นี้" ในโปรแกรม ไฟล์ เขียน)
  ชื่อแชร์คือชื่อโฟลเดอร์ สิทธิ์อ่านเขียนเป็นของบัญชีที่ลงชื่อ (ไฟล์สร้างในชื่อคนนั้น) ไม่มีใครข้ามสิทธิ์ของ Linux ได้
- **GUID ของเครื่อง** เก็บใน `/etc/phai/smb-guid` ทำครั้งแรกที่เริ่ม และคงเดิมทุกครั้ง

## ถ้า... (คิดไว้ก่อน)

- **เดารหัสไปเรื่อยๆ:** ผิดได้ 10 ครั้งต่อชื่อ และ 60 ครั้งรวม ต่อที่อยู่ ใน 5 นาที แล้วไม่รับจนครบเวลา ชื่อคนอ่านด้วยกติกาเดียวของไผ่ (docs/name-rules.md)
- **ลูกข่ายพังหรือมุ่งร้าย:** ข้อความยาวเกิน 8 MiB + 64 KiB ถูกปิดก่อนอ่าน รายการ dialect/context ยาวเกิน 64
  ถูกปฏิเสธ DER ความยาวไม่จำกัดหรือเกินขอบถูกปฏิเสธ ทุกตัวอ่านมี fuzz ใน phai-fuzz (เพิ่มในเฟส ส2)
- **ชื่อไฟล์หนีออกนอกแชร์:** `..`, ชื่อที่มี `/` หรือ `\0`, symlink ที่ชี้ออกนอก, ชื่อ stream (`file:stream`)
  ถูกปฏิเสธที่จุดเดียว ทุกคำสั่งเปิดไฟล์ผ่านฟังก์ชันนั้น (เฟส ส3)
- **ไฟล์ใหญ่:** อ่าน/เขียนครั้งละไม่เกิน 8 MiB เป็นชิ้น ไม่โหลดทั้งไฟล์เข้าหน่วยความจำ
- **โฟลเดอร์ที่มีไฟล์เป็นแสนไฟล์:** QUERY_DIRECTORY ส่งเป็นหน้าตามขนาดที่ลูกข่ายขอ อ่านโฟลเดอร์ทีละส่วน ไม่มีงานที่โตเป็นกำลังสองของจำนวน
- **ต่อค้างนาน / เปิดไฟล์ค้าง:** handle ทุกตัวปิดเมื่อหลุดการเชื่อมต่อ มีเพดานจำนวน handle ต่อ session และ session ต่อเครื่อง
- **คนหลายคนพร้อมกัน:** การเชื่อมต่อละหนึ่ง thread (แบบ phai-ssh) มีเพดานจำนวนการเชื่อมต่อ
- **ชื่อภาษาไทย:** ชื่อไฟล์ใน SMB เป็น UTF-16 แปลงเป็น UTF-8 ของ Linux และกลับ ชื่อที่ไม่ใช่ UTF-8 ในดิสก์แสดงเป็นชื่อแทนที่ปลอดภัย
- **ตัวพิมพ์เล็กใหญ่:** Windows ไม่สนใจตัวพิมพ์ Linux สนใจ เปิด `Report.DOCX` เมื่อในดิสก์เป็น `report.docx` ต้องหาเจอ (เฟส ส3)

## เฟส (ทำตามลำดับ แต่ละเฟสมีเทสเทียบสเปก)

| เฟส | อะไร | เสร็จเมื่อ |
|---|---|---|
| **ส1** ✅ 2026-12-07 | กรอบข้อความบน TCP, หัว SMB2, NEGOTIATE (2.0.2-3.1.1, context ของ 3.1.1, ย้าย SMB1 ขึ้น SMB2), SPNEGO/DER, MD4, MD5, HMAC-MD5, AES-CMAC, KDF ของ SP 800-108 | เทสตามเลขของ RFC และผังไบต์ของ MS-SMB2 ผ่าน |
| **ส2** ✅ 2026-12-07 (cifs ของ Linux ลงชื่อเข้าได้; Windows ยังไม่เคยต่อได้ ดู ส7) | SESSION_SETUP: NTLMSSP (NEGOTIATE/CHALLENGE/AUTHENTICATE), ตรวจ NTLMv2 กับตัวอย่างใน MS-NLMP 4.2.4, MIC, กุญแจของ session, ลงลายมือชื่อทุกแบบ, preauth hash ของ 3.1.1, LOGOFF, ECHO; ตัวรับการเชื่อมต่อ (`phai-smb --port`) | ลูกข่ายจริงลงชื่อเข้าได้และข้อความลงลายมือชื่อถูก |
| **ส3** ✅ บางส่วน 2026-12-08 (cifs ของ Linux ผ่าน 62 ข้อ; Explorer และไฟล์ Office ยังไม่ได้ลอง เพราะยังไม่มี Windows ต่อ) | TREE_CONNECT (แชร์และ IPC$), CREATE/CLOSE/READ/WRITE/FLUSH, QUERY_DIRECTORY, QUERY_INFO/SET_INFO (ชื่อ ขนาด เวลา ลบ ย้าย), LOCK, IOCTL (VALIDATE_NEGOTIATE_INFO), CANCEL, CHANGE_NOTIFY, credit, compound | Explorer เปิด `\\เครื่อง\แชร์` คัดลอก ลบ เปลี่ยนชื่อ และเปิดไฟล์ Office ได้ |
| **ส4** ✅ 2026-12-08 (smbclient และ rpcclient ของ Samba 4.23.8 บนเครื่องลูกข่าย) | รายการแชร์: named pipe `srvsvc` บน IPC$ (CREATE, WRITE/READ, FSCTL_PIPE_TRANSCEIVE, CLOSE), PDU แบบ connection-oriented ของ DCE/RPC (bind/alter_context, request/response แบ่งชิ้นตาม max_recv_frag ของลูกข่าย, fault, bind-time feature negotiation ตอบ negotiate_ack, NDR64 ไม่รับ) และ NDR 2.0; `NetrShareEnum` (opnum 15 และ `NetrShareEnumSticky` 36 ที่ไม่มี IPC$, ระดับ 0 และ 1; 2 และ 502 ACCESS_DENIED), `NetrShareGetInfo` (16: 0, 1, 501, 1005), `NetrServerGetInfo` (21: 100, 101); แต่ละคนเห็นเฉพาะแชร์ที่ตัวเองเปิดได้กับ IPC$; หมายเหตุของแชร์คือชื่อที่แสดงในไดเรกทอรี (`crates/phai-smb/src/rpc.rs`) | เปิด `\\phai-server` แล้วเห็นทุกแชร์ |
| **ส5** ✅ 2026-12-08 (cifs ของ Linux กับแชร์ที่บังคับเข้ารหัส; Windows ยังไม่ได้ลอง) | เข้ารหัส: AES-128/256-GCM (3.1.1), AES-128-CCM (3.0), TRANSFORM_HEADER, แชร์ที่บังคับเข้ารหัส | ลูกข่ายใช้แชร์ที่บังคับเข้ารหัสได้ |
| **ส6** ✅ 2026-12-08 (Server และ Desktop ที่ติดตั้งแล้วใน QEMU; แผ่นใหม่ b5970ba, IPv6 4fd10e2) | บริการ: `phai-smb` เป็นบริการของ phai-init ปิดไว้ก่อน, `phaid` เปิด/ปิดจาก เพิ่มบริการ (`services`, `service-on`, `service-off`: ชื่อ `files` เท่านั้น), `/etc/phai/smb-users` เขียนโดย phaid ทุกครั้งที่ตั้ง/เปลี่ยน/ลบรหัสผ่าน, `phai-smb` อ่านรายชื่อและแชร์ใหม่เมื่อไฟล์เปลี่ยน (คนที่ถูกปิดหรือหมดอายุเข้าไม่ได้), mDNS `_smb._tcp` เฉพาะตอนเปิด (ปิดแล้วส่ง goodbye), firewall `lan tcp 445` เฉพาะเครือข่ายส่วนตัว (RFC 1918, 169.254/16, fc00::/7, fe80::/10). หน้า "แชร์ไฟล์" ใน จัดการเซิร์ฟเวอร์ (แถวของฟอร์ม server_manager.phf, ปุ่ม เปิด/ปิด/ยืนยันปิด) และหน้า `/phai/shares` สำหรับมือถือ: สถานะ, ที่อยู่ที่พิมพ์ใน Windows (`\\เครื่อง`) และ Mac/Linux (`smb://เครื่อง.local`), แชร์กับใครใช้ได้เป็นภาษาไทย. WS-Discovery ✅ 2026-12-08 (`phai_smb::wsd` ข้อความ, `wsd_net.rs` ซ็อกเก็ต): Hello ตอนเปิด (และเมื่อมีที่อยู่ใหม่), ตอบ Probe (`wsdp:Device`/`pub:Computer` หรือไม่ระบุชนิด) และ Resolve ของเราเอง หลังสุ่มรอ 0-500 ms ส่งซ้ำสองครั้ง MessageID เดิมตอบครั้งเดียว, metadata ทาง HTTP 5357 (WS-Transfer Get → DPWS ThisDevice/ThisModel/Relationship, `pub:Computer` = `เครื่อง/Workgroup:WORKGROUP` ตาม [MS-PBSD]), Bye ตอนปิด (ส่งซ้ำเป็นข้อความเดียวกัน), firewall `lan udp 3702` และ `lan tcp 5357`; `phai-smb --workgroup NAME`, `--no-wsd`. ทดสอบด้วย `examples/wsd-probe.rs` จากเครื่องลูก: Hello, ProbeMatches+ซ้ำ, Get 200, Bye. IPv6 ✅ 2026-12-08: WS-Discovery เข้ากลุ่ม `FF02::C` และ mDNS เข้ากลุ่ม `FF02::FB` ทุกการ์ดที่มีที่อยู่ link-local (ซ็อกเก็ต IPv6 แยกจาก IPv4, IPV6_V6ONLY), อ่านที่อยู่จาก `/proc/net/if_inet6` (`phai_discover::Here`: ไม่ให้ที่อยู่ tentative, DAD ไม่ผ่าน, deprecated, temporary; สูงสุด 64), ตอบด้วยที่อยู่ของการ์ดที่คำถามเข้ามาเท่านั้น (link-local รู้การ์ดจาก scope id, ULA/global จาก prefix), mDNS ตอบ AAAA และแนบ A เป็น additional (และกลับกัน, RFC 6762 6.2), XAddrs ของคำถามทาง IPv6 = ทุกที่อยู่ของการ์ดนั้น IPv4 ก่อน แล้ว `http://[fe80::…]:5357/` ไม่ใส่ zone (zone เป็นของฝั่งผู้ถาม), metadata 5357 ฟังทั้ง IPv4 และ IPv6; สายถูกถอดแล้วเสียบใหม่หรือปิดเปิดการ์ด (`/sys/class/net/*/carrier_changes`) → WS-Discovery ส่ง Hello ใหม่ และ mDNS probe และประกาศใหม่; เคอร์เนลไม่มี IPv6 ก็ใช้ IPv4 อย่างเดียวแล้วลองใหม่ภายหลัง. ทดสอบด้วย `wsd-probe 3 eth1` และ `phai-discover/examples/mdns-ask.rs` บน QEMU. ยังเหลือ: ดูในหน้า Network ของ Windows ตัวจริง (ส7) | ตั้งค่าจากจอเครื่องหรือมือถือแล้วใช้ได้ทันที |
| **ส7** ยังไม่เริ่ม (ช่องว่างใหญ่ที่สุดของ SMB: ยังไม่มี Windows เครื่องจริงต่อเข้ามาได้เลย) | ทดสอบกับของจริง: Windows 10/11, macOS, Linux (`mount.cifs`), ไฟล์ใหญ่, หลายเครื่องพร้อมกัน, ดึงสายกลางคัน, fuzz ข้ามคืน | ผลเป็นตัวเลขใน HANDOFF |

## ทดสอบกับลูกข่ายจริง (ตัวอ้างอิง)

ตัวอ้างอิงที่ดีที่สุดคือลูกข่ายของ Windows เอง แต่ Windows ต่อแค่พอร์ต 445 และพอร์ต 445 ของเครื่องนี้
เป็นของบริการแชร์ไฟล์ของ Windows เอง ทางที่เป็นไปได้ (เลือกในเฟส ส2):
1. Windows 11 รุ่นใหม่ต่อพอร์ตอื่นได้: `net use \\127.0.0.1\แชร์ /TCPPORT:8445` แล้วส่งต่อจาก QEMU (`hostfwd=tcp::8445-:445`)
   ต้องดูก่อนว่า Windows ของเครื่องนี้มีหรือไม่ (การอ่านค่าของลูกข่าย SMB ต้องใช้สิทธิ์ผู้ดูแลของเครื่อง Windows)
2. `smbclient` ใน Alpine (ต้องดาวน์โหลด ใช้ทดสอบเท่านั้น ไม่ใส่ในแผ่น)
3. Windows ใน VM อีกเครื่องบนเครือข่ายเดียวกับ QEMU
