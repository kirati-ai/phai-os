# บลูทูธของไผ่ (ด5): `phai-bluetooth`

ขั้นแรกของบลูทูธ (2026-12-11) เจ้านายสั่งว่า "เขียนโปรแกรม ยากๆ สวยๆ มี option เยอะๆ ตามแบบฉบับของ windows"
และ "ไม่ใช่ simple ถ้าจะแก้ มันจะแก้ยาก" ขั้นนี้จึงวางโครงให้ครบตั้งแต่แรก ไม่ใช่ของลองที่ต้องรื้อทีหลัง
เอกสารนี้บอกว่าตอนนี้อะไรใช้ได้ สร้างอย่างไร และอะไรยังไม่ได้ทำ ตามจริง

## ตอนนี้มีอะไร

crate `crates/phai-bluetooth` (ไลบรารีกับคำสั่ง `phai-bluetooth`) คุยกับ kernel ตรงผ่าน **Bluetooth Management
interface (mgmt)** ของ Linux เอง ไม่มี BlueZ (ไม่ใช้ทั้ง daemon `bluetoothd` และไม่ลอกโค้ดของมัน) เขียนจากเอกสาร:
`doc/mgmt-api.txt` ของ kernel (รูปแบบคำสั่งและเหตุการณ์ทุกตัว), Bluetooth Core Specification (EIR และข้อมูลโฆษณาของ LE,
ที่อยู่แบบ public/random) และ Assigned Numbers (Class of Device, Appearance, UUID ของบริการ)

ทำได้แล้ว (ทดสอบด้วยไบต์ที่เขียนตามเอกสารทีละตัว):

- อ่านรายชื่อตัวรับส่ง (adapter) และข้อมูลแต่ละตัว: ที่อยู่ ชื่อ รุ่นบลูทูธ ผู้ผลิต ค่าที่เปิดอยู่และที่ทำได้
- เปิด/ปิดบลูทูธ, ให้เครื่องอื่นมองเห็น (ทั่วไป หรือจำกัดเวลา), ให้เชื่อมต่อเข้ามาได้, อนุญาตการจับคู่, ตั้งชื่อเครื่อง,
  ตั้งชนิดเครื่อง (Class of Device), ตั้งวิธีตอบการจับคู่ (IO capability)
- **เตรียมตัวรับส่งเองเมื่อพบ** แบบที่ระบบทั่วไปทำ: เปิด Secure Simple Pairing, LE, Secure Connections, การจับคู่
  และการเชื่อมต่อเข้า (ถ้าตัวรับส่งทำได้และยังไม่เปิด) เพราะค่าเริ่มของ kernel ยังจับคู่แบบปัจจุบันไม่ได้
- ค้นหาอุปกรณ์ทั้งแบบคลาสสิก (BR/EDR) และ LE พร้อมกัน; kernel หยุดค้นเองทุกราว 10 วินาที ไผ่สั่งค้นต่อให้ตราบที่หน้า
  ตั้งค่ายังเปิดค้นอยู่ (เหมือน Windows)
- อ่านสิ่งที่อุปกรณ์บอก: ชื่อเต็มหรือชื่อย่อ, Class of Device, Appearance, flags, กำลังส่ง, UUID ของบริการ
  (16/32/128 บิต), รหัสผู้ผลิต แล้วบอก **ชนิดที่คนเข้าใจ**: หูฟัง ลำโพง เมาส์ คีย์บอร์ด จอยเกม ปากกา โทรศัพท์
  คอมพิวเตอร์ แท็บเล็ต นาฬิกา เครื่องพิมพ์ กล้อง จอภาพ รถยนต์ อุปกรณ์อื่น และกลุ่มแบบ Windows
  (เมาส์ คีย์บอร์ด และปากกา · เสียง · อุปกรณ์อื่น)
- จับคู่ ยกเลิกการจับคู่ ลืมอุปกรณ์ (เลิกจับคู่ทุกทางที่เคยจับ ทั้งคลาสสิกและ LE) ตัดการเชื่อมต่อ ดูการเชื่อมต่อที่มีอยู่
- คำถามระหว่างจับคู่เป็นเหตุการณ์ให้หน้าจอตอบ: เทียบเลข 6 หลัก, พิมพ์เลขที่อุปกรณ์แสดง, ใส่ PIN (16 หลักเมื่ออุปกรณ์
  ต้องการแบบปลอดภัย), แสดงเลขให้พิมพ์บนคีย์บอร์ด (นับปุ่มที่กดแล้ว); "just works" ที่เครื่องนี้เป็นฝ่ายขอ ตอบรับเอง
  ส่วนที่อุปกรณ์อื่นขอเข้ามาเอง ถามคนก่อนเสมอ
- **กุญแจอยู่ข้ามการเปิดเครื่องใหม่**: link key, long term key และ IRK ที่ kernel บอกว่าควรเก็บ (Store_Hint) เขียนลง
  `/var/lib/phai/bluetooth/<ที่อยู่ตัวรับส่ง>/<ที่อยู่อุปกรณ์>` ไฟล์ละเครื่อง เป็นข้อความ อ่านได้เฉพาะ root (ไฟล์ 0600
  ในโฟลเดอร์ 0700) เขียนเป็นไฟล์ใหม่แล้วเปลี่ยนชื่อทับ (ไฟดับกลางทางก็ยังได้ไฟล์เดิม) พร้อมชื่อและชนิดของอุปกรณ์
  เพื่อให้รายการ "จับคู่แล้ว" แสดงได้แม้อุปกรณ์ไม่อยู่ใกล้; เมื่อพบตัวรับส่งก็ Load Link Keys / Load Long Term Keys /
  Load IRKs ให้ kernel กลับไป
- จำค่าของตัวรับส่ง: เปิดหรือปิดไว้ และชื่อที่คนตั้ง (`adapter.conf` ในโฟลเดอร์เดียวกัน) ใส่คืนเมื่อเปิดเครื่อง
  (ตัวเลือก `restore` สำหรับบริการที่ดูแลบลูทูธ)
- rfkill: บอกตรงๆ ว่าถูกปิดด้วยซอฟต์แวร์ (โหมดเครื่องบิน) หรือด้วยสวิตช์/ปุ่มบนเครื่อง; กดเปิดบลูทูธแล้วปลดแบบซอฟต์แวร์ให้
  เอง ส่วนแบบสวิตช์บอกให้คนเปิดสวิตช์ ไม่ลองเปล่าๆ
- รหัสผิดพลาดทุกตัวของ mgmt (0x00-0x14) มีชื่อภาษาอังกฤษกับประโยคภาษาไทยที่บอกว่าเกิดอะไรและควรทำอะไร

### คำสั่ง `phai-bluetooth` (ข้อความ console เป็นภาษาอังกฤษตามกฎ)

```
phai-bluetooth list                       ตัวรับส่งทั้งหมด: ที่อยู่ ชื่อ เปิด/ปิด รุ่น ค่าต่างๆ rfkill
phai-bluetooth power on|off
phai-bluetooth scan [วินาที]               ค้นหา (10 วินาที) แสดงทีละเครื่องที่พบ แล้วแสดงทั้งหมด
phai-bluetooth devices                    อุปกรณ์ที่จับคู่และที่เชื่อมต่ออยู่
phai-bluetooth pair ที่อยู่ [bredr|le-public|le-random]
phai-bluetooth forget ที่อยู่
phai-bluetooth disconnect ที่อยู่
phai-bluetooth name ชื่อใหม่
phai-bluetooth discoverable on|off [วินาที]
phai-bluetooth connectable on|off
phai-bluetooth bondable on|off
phai-bluetooth watch                      พิมพ์ทุกเหตุการณ์จนกว่าจะหยุด
```

`--adapter hci1` เลือกตัวรับส่ง ถ้าไม่บอกใช้ตัวแรกที่เปิดอยู่ คำถามตอนจับคู่ตอบทาง standard input

## สร้างอย่างไร

| ส่วน | ไฟล์ | หน้าที่ |
|---|---|---|
| ที่อยู่ | `addr.rs` | ที่อยู่ 6 ไบต์ (บนสายเรียงไบต์ต่ำก่อน คนอ่านไบต์สูงก่อน), ชนิดที่อยู่ของ mgmt, ชนิดของ random address |
| mgmt | `mgmt.rs` | คำสั่งทุกตัวที่ใช้ (`Command::encode`), อ่านเหตุการณ์ (`decode`) ที่ไม่ยอมรับแพ็กเก็ตสั้นหรือความยาวไม่ตรง, คำตอบของ Read Info / Index List / Get Connections, รหัสสถานะเป็นอังกฤษและไทย, settings |
| ข้อมูลที่อุปกรณ์บอก | `eir.rs` | EIR และ advertising data: ชิ้นที่ขาดท้ายถูกตัดทิ้ง ชื่อที่มีอักขระควบคุมถูกล้าง UTF-8 ที่เสียแสดงเป็น U+FFFD |
| ชนิดอุปกรณ์ | `kind.rs` | Appearance ก่อน (LE บอกละเอียดกว่า) แล้ว Class of Device แล้วบริการ |
| กุญแจ | `keys.rs` | รูปแบบกุญแจบนสาย, กฎที่ kernel รับ (กุญแจผิดตัวเดียวทำให้ kernel ปฏิเสธทั้งชุด จึงกรองก่อนส่ง), ไฟล์เก็บ |
| rfkill | `rfkill.rs` | อ่าน `/sys/class/rfkill/*` เฉพาะ bluetooth (ของตัวรับส่งเอง `hciN` และของเครื่อง), ปลดผ่าน `soft` หรือ `/dev/rfkill` |
| สมอง | `core.rs` | `Core`: ตัวรับส่ง ตารางอุปกรณ์ การจับคู่ คำถาม เวลาหมด โดย **ไม่มี socket** (แพ็กเก็ตเข้า `feed`, แพ็กเก็ตออก `pop_out`, นาฬิกาให้ผู้เรียกส่งมา) จึงทดสอบได้ทุกทางบน Windows |
| socket | `socket.rs`, `bluetooth.rs` | `socket(AF_BLUETOOTH, SOCK_RAW, BTPROTO_HCI)` bind ที่ `HCI_DEV_NONE` ช่อง `HCI_CHANNEL_CONTROL` ไม่ block; `Bluetooth` = `Core` บน socket |
| คำสั่ง | `main.rs` | `phai-bluetooth` (รวม `serve` และ `ctl`) |
| SDP (ขั้น 2) | `sdp.rs` | data element ทุกชนิด (Core Vol 3 Part B 3), ServiceSearchAttributeRequest/Response พร้อม continuation, อ่าน HID record (HID Profile 1.1 5.3) และ Device ID (PnP) |
| HIDP (ขั้น 2) | `hidp.rs` | `struct hidp_connadd_req` วางไบต์ตาม 64 และ 32 บิต, เลข ioctl `HIDPCONNADD` ฯลฯ, `sockaddr_l2` |
| ATT (ขั้น 2) | `att.rs` | PDU ของ ATT (Core Vol 3 Part F 3.4) ทั้งถามและตอบ, ตอบคำถามที่อุปกรณ์ถามเครื่องนี้ (MTU, "ไม่มี attribute") |
| HID over GATT (ขั้น 2) | `hogp.rs` | `Hogp`: GATT client ของบริการ HID (0x1812) ไม่มี socket: หาบริการ ลักษณะ descriptor, อ่าน Report Map (Read Blob), เปิด notification, แบตเตอรี่, PnP ID, GET/SET_REPORT, ขอเข้ารหัส |
| uhid (ขั้น 2) | `uhid.rs` | เหตุการณ์ของ `/dev/uhid` (`UHID_CREATE2`, `UHID_INPUT2`, คำตอบ GET/SET_REPORT) และตรวจ report descriptor ทีละ item ก่อนส่งให้ kernel |
| อุปกรณ์ป้อนข้อมูล (ขั้น 2) | `hid.rs` | `Hid`: ชีวิตของเมาส์/คีย์บอร์ดที่จับคู่แล้วทุกตัว ทั้งคลาสสิกและ LE, ไม่มี socket (บอกสิ่งที่ต้องทำเป็น `Io`), ต่อกลับ, รอนานขึ้นเรื่อยๆ, เก็บ descriptor ในไฟล์ `.hid` |
| socket ควบคุม (ขั้น 2) | `control.rs` | ภาษาคำขอแบบบรรทัด, บรรทัดเหตุการณ์, ลูกค้าแต่ละรายมีที่พักจำกัด |
| บริการ (ขั้น 2) | `daemon.rs`, `serve.rs`, `link.rs` | `Daemon` = `Core` + `Hid` + ลูกค้า ไม่มี socket; `serve` คือ poll เดียวบน mgmt, L2CAP, `/dev/uhid` และ socket ควบคุม; `link.rs` คือ L2CAP, ioctl, uhid ผ่าน `extern "C"` |

ไม่มี crate จากภายนอก เรียก libc ด้วย `extern "C"` แบบเดียวกับ phai-input

### สำหรับหน้าตั้งค่า (ที่ session หลักจะเขียนใน phai-display ด้วย Studio)

```rust
let mut bt = phai_bluetooth::Bluetooth::open_with(Options { restore: true, ..Options::default() })?;
// ใส่ bt.fd() ใน poll ของ main loop, รอไม่เกิน bt.timeout()
for e in bt.events()? { /* Event::DeviceFound / DeviceChanged / Request / Paired / Failed ... */ }
bt.adapters(); bt.devices(index);            // อุปกรณ์เรียงแบบที่คนอยากเห็น: เชื่อมต่ออยู่ จับคู่แล้ว มีชื่อ สัญญาณแรง
bt.power(index, true)?; bt.scan(index, true)?; bt.pair(index, addr)?; bt.forget(index, addr)?;
bt.confirm(index, addr, true)?; bt.passkey(index, addr, Some(123456))?; bt.pin(index, addr, Some("0000"))?;
```

`Device` มี `label()`/`label_th()` (ไม่มีชื่อก็แสดงชนิดกับที่อยู่ เช่น "เมาส์ (00:1A:7D:DA:71:13)"; ชื่อย่อมี "…"
ต่อท้าย), `kind` กับ `kind.group()`, `signal_th()`, `paired`, `saved` (กุญแจอยู่บนดิสก์), `connected`, `pairing`
ส่วน `Request::thai(ชื่อ)` ให้ประโยคของกล่องถาม, `Status::thai()` และ `Error::thai()` ให้ประโยคเมื่อผิดพลาด
รูปไอคอนของแต่ละชนิดยังไม่มีในชุดไอคอน ต้องวาดใน Studio

### "ถ้า..." ที่เขียนโค้ดรองรับแล้ว

| ถ้า | ทำอย่างไร |
|---|---|
| ไม่มีตัวรับส่งเลย / kernel ไม่มีบลูทูธ | `adapters()` ว่าง, `Error::NoAdapter` / `Error::NoBluetooth`; `list` บอก "no Bluetooth adapter" พร้อมสถานะ rfkill (สวิตช์บางเครื่องทำให้ตัวรับส่งหายไปทั้งตัว) |
| ถอดตัวรับส่งออกกลางการค้นหา | Index Removed: ลบตัวรับส่ง อุปกรณ์ คำสั่งที่รอ การจับคู่ คำถามและตัวจับเวลาของมัน, `AdapterRemoved`; คำตอบที่มาช้าไม่ทำอะไร; เสียบกลับเข้ามาก็อ่านใหม่ |
| ตัวรับส่งสองตัว | แต่ละตัวมีตารางอุปกรณ์ โฟลเดอร์กุญแจ และค่าของตัวเอง |
| rfkill ปิดไว้ | ซอฟต์แวร์: ปลดแล้วเปิด ถ้า kernel ยังบอก RFKILLED ลองอีกครั้งหลัง 0.5 วินาทีแล้วจึงบอก; สวิตช์: บอกโดยไม่ส่งคำสั่ง |
| อุปกรณ์ไม่มีชื่อ | แสดงชนิดกับที่อยู่ |
| ชื่อย่อ | เก็บไว้พร้อมเครื่องหมายว่าย่อ, บอก kernel ว่ายังไม่รู้ชื่อเพื่อให้ถามชื่อเต็ม (Confirm Name), ชื่อเต็มมาแล้วชื่อย่อไม่ทับ |
| Device Found หลายพันครั้ง | ตารางเก็บที่อยู่ละหนึ่งแถว ไม่เกิน 512 ต่อตัวรับส่ง ที่ไม่ได้ยินนานที่สุดและไม่ได้จับคู่ ไม่ได้เชื่อมต่อ ไม่ได้กำลังจับคู่ ออกก่อน; เหตุการณ์ DeviceChanged รวมเป็นหนึ่งต่ออุปกรณ์ต่อรอบ; เหตุการณ์ที่หน้าจอไม่มารับเก็บไม่เกิน 4096 (คำถามไม่ถูกทิ้ง); คิวคำสั่งไม่เกิน 4096 |
| จับคู่ถูกปฏิเสธ | `PairFailed` พร้อมสถานะ (บอกครั้งเดียวแม้ kernel บอกทั้ง Authentication Failed และคำตอบของ Pair Device) |
| จับคู่ค้าง | 60 วินาทีไม่มีความคืบหน้า: Cancel Pair Device และ `PairFailed(Timeout)`; คำถามที่คนกำลังตอบยืดเวลาให้; คำตอบยกเลิกที่มาช้าไม่บอกซ้ำ |
| คำถามที่ไม่มีใครตอบ | 60 วินาทีแล้วตอบปฏิเสธให้ และ `RequestClosed` ให้หน้าจอปิดกล่อง |
| passkey/PIN ผิดรูป | ตรวจก่อนส่ง (passkey 0-999999, PIN 1-16 ตัว, แบบปลอดภัยต้อง 16) |
| kernel ตอบด้วย Command Status ผิดพลาด | `Failed(การกระทำ, สถานะ)` บอกว่ากำลังทำอะไรอยู่ (ภาษาไทย `Action::thai`) และเกิดอะไร; ที่ไม่ใช่ข่าว (เช่น เลิกจับคู่เครื่องที่ไม่ได้จับคู่) ไม่บอก |
| kernel ไม่ตอบเลย | คำสั่งที่รอเกิน 30 วินาทีบอก `Failed(..., Timeout)`; การเปิดโปรแกรมไม่รอเกิน 2 วินาที |
| อุปกรณ์ LE ใช้ที่อยู่สุ่มที่เปลี่ยนได้ | เมื่อได้ IRK ย้ายแถวจากที่อยู่สุ่มไปที่อยู่จริง จบการจับคู่ที่เริ่มด้วยที่อยู่สุ่มได้ถูกต้อง |
| อุปกรณ์ทำได้ทั้งคลาสสิกและ LE | แถวเดียว จับคู่ทางคลาสสิกก่อน ลืมแล้วเลิกจับคู่ทุกทาง |
| กุญแจในไฟล์เสีย | บรรทัดที่อ่านไม่ได้หายเฉพาะตัวมัน กุญแจที่ kernel จะปฏิเสธไม่ถูกส่ง (เพราะจะทำให้ทั้งชุดถูกปฏิเสธ) |
| เขียนกุญแจไม่ได้ (ดิสก์เต็ม ไม่ใช่ root) | `KeysNotSaved`: ใช้ได้ตอนนี้แต่เปิดเครื่องใหม่จะไม่จำ |
| อีกโปรแกรมเลิกจับคู่ | Device Unpaired: ลบไฟล์กุญแจที่นี่ด้วย |
| ปิดบลูทูธระหว่างค้นหา/เชื่อมต่อ | หยุดค้นหา ทุกเครื่องเป็นไม่ได้เชื่อมต่อ ไม่ค้นต่อเอง |
| อุปกรณ์ส่งชื่อเป็น UTF-8 เสีย หรือมีอักขระควบคุม | แสดง U+FFFD / ตัดอักขระควบคุมออก ไฟล์เก็บเป็นบรรทัดเดียวเสมอ |
| ชื่อเครื่องยาวเกิน (ไทย) | ตัดที่ 248 ไบต์ตรงขอบตัวอักษร ไม่ตัดกลางตัว |
| แพ็กเก็ตจาก kernel เสียหรือรุ่นใหม่กว่า | สั้นไปหรือความยาวไม่ตรง: ทิ้ง; ยาวกว่าที่รู้จัก: อ่านส่วนที่รู้จัก; เหตุการณ์ที่ไม่รู้จัก: ข้าม |

## ขั้นที่ 2 (2026-12-11): เมาส์และคีย์บอร์ดที่จับคู่แล้วใช้ได้ และใช้ได้ทุกครั้งที่เปิดเครื่อง

### บริการ `phai-bluetooth serve`

เจ้าของบลูทูธเพียงหนึ่งเดียวที่รันตลอด (แผนข้อ 1 เดิม) เมื่อเริ่ม:

1. ถ้ามี `/run/phai-bluetooth.sock` ที่ยังตอบอยู่ แปลว่ามีเจ้าของอื่นรันอยู่: หยุด; ไฟล์ที่ค้างจากครั้งก่อน (ไม่มีใครตอบ) ลบแล้วสร้างใหม่
2. สร้าง socket ด้วย umask 0177 (ไฟล์เป็น 0600 ตั้งแต่เกิด ไม่ใช่แก้ทีหลัง) และรับเฉพาะลูกค้าที่ SO_PEERCRED บอกว่าเป็น root
   หรือผู้ใช้เดียวกับบริการ
3. ฟัง L2CAP PSM 0x11 และ 0x13 (security medium = ต้องเข้ารหัส) สำหรับคีย์บอร์ดคลาสสิกที่ต่อกลับมาเอง; ถ้าฟังไม่ได้
   (มักเพราะ `bluetoothd` จับไว้) บอกใน stderr แล้วทำงานต่อโดยต่อออกไปเองอย่างเดียว
4. `Options { restore: true, load_keys: true }`: เปิดตัวรับส่งตามที่จำไว้ โหลดกุญแจ แล้วให้ kernel ต่อกลับอุปกรณ์ป้อนข้อมูล:
   คลาสสิก `Add Device` action 1 (ยอมรับการต่อเข้า) + ลองต่อออกหนึ่งครั้ง, LE `Add Device` action 2 (kernel ต่อเองเมื่อเห็นโฆษณา)
5. ไม่ค้นหาเอง ค้นเฉพาะเมื่อลูกค้าขอ (`scan on`) และหยุดเมื่อไม่มีลูกค้าคนไหนขออยู่แล้ว (รวมถึงลูกค้าที่ปิดไปเฉยๆ)

ยังไม่มีไฟล์ OpenRC (ตามที่สั่ง) เมื่อจะใส่ลง CD ไฟล์ `/etc/init.d/phai-bluetooth` ควรเป็นแบบ `phaid`:
`command=/usr/local/bin/phai-bluetooth`, `command_args=serve`, `supervisor=supervise-daemon` (ล้มแล้วเริ่มใหม่),
`depend() { need localmount; after udev modules; }`, โมดูล `bluetooth btusb hidp uhid` โหลดก่อน (`/etc/modules` หรือ
`modprobe` ใน `start_pre`), ห้ามมี `bluetoothd` ใน runlevel เดียวกัน; คำสั่ง console ที่รันขณะ `serve` อยู่จะไม่โหลด
กุญแจและไม่เตรียมตัวรับส่งเอง (เห็นจาก socket ที่ตอบ)

### socket ควบคุม `/run/phai-bluetooth.sock`

stream socket ของ Unix, ข้อความ UTF-8 ทีละบรรทัด (`\n`; `\r\n` ก็ได้) ภาษาอังกฤษตามกฎของ console; ทุกคำขอได้บรรทัด
ข้อมูลศูนย์บรรทัดขึ้นไป แล้วจบด้วย `ok` หรือ `error CODE ข้อความ` เสมอ ลองด้วย `phai-bluetooth ctl list` หรือ
`phai-bluetooth ctl watch on` (พิมพ์เหตุการณ์ไปเรื่อยๆ)

```
list                                   adapter hciN ADDR power=on|off scan=on|off visible=on|off connectable=on|off rfkill=no|soft|hard version=X "name"
devices [hciN]                         device hciN ADDR bredr|le-public|le-random KIND paired=yes|no saved=yes|no connected=yes|no input=STATE|- battery=N|- rssi=N|- "label"
scan on|off [hciN]                     ค้นหา (นับว่าลูกค้ากี่รายขออยู่ ปิดเมื่อไม่มีใครขอ)
power on|off [hciN]
pair ADDR [hciN] [bredr|le-public|le-random]
forget ADDR [hciN]                     เลิกจับคู่ทุกทาง ปิดช่อง HID ลบอุปกรณ์ uhid และไฟล์ .hid
connect ADDR [hciN]                    ต่ออุปกรณ์ป้อนข้อมูลที่จับคู่แล้วเดี๋ยวนี้ (error not-input ถ้าไม่ใช่)
disconnect ADDR [hciN]
confirm ADDR yes|no                    ตอบคำถามจับคู่
passkey ADDR NUMBER|no
pin ADDR PIN|no
watch on|off                           รับบรรทัด event
help | quit
```

`hciN` อยู่ตรงไหนหลังคำแรกก็ได้ ไม่บอกใช้ตัวแรกที่เปิดอยู่; `STATE` ของ input คือ `off`, `connecting`, `ready`,
`waiting` (รอก่อนลองใหม่), `lost` (อุปกรณ์ลืมการจับคู่) ข้อความใน `"..."` มี `\"` และ `\\` แทนตัวมันเอง ไม่มีขึ้นบรรทัด

รหัส error: `usage`, `invalid`, `line-too-long`, `not-utf8`, `no-bluetooth`, `no-adapter`, `unknown-device`,
`not-asked`, `blocked`, `blocked-hard`, `status` (ตามด้วย `0xNN ชื่อ` ของ mgmt), `io`, `not-input`, `busy` (ลูกค้าครบ 16 ราย)

เหตุการณ์ (เฉพาะลูกค้าที่ `watch on`):

```
event adapter-added|adapter-removed|adapter-changed hciN
event scanning hciN on|off
event device-found|device-changed|device-gone hciN ADDR
event connected hciN ADDR
event disconnected hciN ADDR REASON
event connect-failed hciN ADDR 0xSS
event request hciN ADDR confirm NNNNNN | confirm-just-works | passkey | pin | pin-secure | show-passkey NNNNNN ENTERED
event request-closed hciN ADDR
event paired hciN ADDR
event pair-failed hciN ADDR 0xSS
event forgotten hciN ADDR
event failed hciN|- ACTION 0xSS
event keys-not-saved hciN ADDR "text"
event controller-error hciN 0xCC
event input-ready|input-down|pairing-lost hciN ADDR
event input-failed hciN ADDR "reason"
event battery hciN ADDR PERCENT
event overflow N                       ลูกค้าไม่อ่าน: ทิ้งไป N บรรทัด (บอกก่อนบรรทัดถัดไปที่ได้)
```

### คีย์บอร์ดและเมาส์แบบคลาสสิก (BR/EDR, HIDP ของ kernel)

หลังจับคู่สำเร็จ (หรือเมื่อเปิดบริการกับอุปกรณ์ที่มีกุญแจและเป็นชนิดเมาส์/คีย์บอร์ด/จอยเกม/ปากกา): ถาม SDP (PSM 1) หา HID
record (`0x1124`, attribute 0x0100 และ 0x0201-0x020E) แล้ว Device ID (`0x1200`) ตาม continuation ไม่เกิน 64 รอบ
เก็บลง `<ตัวรับส่ง>/<อุปกรณ์>.hid` ข้างไฟล์กุญแจ (0600, เขียนใหม่แล้วเปลี่ยนชื่อ) แล้วเปิด PSM 0x11 ก่อน 0x13 แล้ว
`HIDPCONNADD` ด้วย descriptor ชื่อ vendor/product/version/country/subclass จาก record; kernel สร้าง `/dev/input/event*`
ให้ phai-input ครั้งต่อไปไม่ถาม SDP อีก อุปกรณ์ต่อเข้ามาเอง: รับเฉพาะอุปกรณ์ที่จับคู่และมีไฟล์ `.hid` บนตัวรับส่งที่ถูกตัว,
control ก่อน interrupt (interrupt ก่อนถูกปฏิเสธ), ถ้าเครื่องนี้กำลังต่อออกพร้อมกัน ยกเลิกของเครื่องนี้แล้วใช้ของอุปกรณ์

### เมาส์และคีย์บอร์ด LE (HID over GATT ของไผ่ + uhid)

เมื่อ kernel บอก Device Connected ของอุปกรณ์ LE ป้อนข้อมูลที่จับคู่แล้ว: เปิด ATT (CID 4, security medium), ขอ MTU 247,
หาบริการ (Read By Group Type), ลักษณะ (Read By Type), descriptor (Find Information), อ่าน Report Map ทั้งหมดด้วย Read
Blob (ไม่เกิน 4096), Report Reference ของแต่ละ report, HID Information, เขียน Protocol Mode = Report, เปิด notification
ของ Input Report และแบตเตอรี่ (0x180F) แล้ว `UHID_CREATE2` (bus Bluetooth, PnP ID จาก Device Information ถ้ามี) และ
ทุก notification เป็น `UHID_INPUT2` (ใส่ Report ID ไว้หน้าเมื่อ Report Map ใช้ ID); ไฟ Caps Lock (OUTPUT) เขียนลง
Output Report, GET_REPORT/SET_REPORT ของ kernel อ่าน/เขียน report ที่อุปกรณ์ แล้วตอบ kernel

### "ถ้า..." ของขั้นที่ 2

| ถ้า | ทำอย่างไร | ทดสอบ |
|---|---|---|
| อุปกรณ์ปิดอยู่หรืออยู่ไกล | คลาสสิกที่ record บอกว่าเครื่องเป็นฝ่ายต่อ (`HIDReconnectInitiate` = ไม่): ต่อใหม่ รอ 2, 4, 8 ... วินาที ไม่เกิน 5 นาที; ที่บอกว่าต่อกลับเอง: ต่อครั้งเดียวตอนเริ่ม แล้วรอมันต่อเข้ามา; LE: kernel ดูแลเอง (Add Device action 2) ไม่ใช้วิทยุเปล่าๆ; การต่อออกที่ไม่ถึงตัว (page timeout) ไม่นับเป็นความล้มเหลว | `a_device_off_is_paged_...` |
| ต่อแล้วหลุด ต่อแล้วหลุด (reconnect storm) | session สั้นกว่า 10 วินาทีนับเป็นล้มเหลว; คลาสสิกที่ต่อเข้ามาเอง 5 ครั้ง: ปฏิเสธช่วงหนึ่ง (รอแบบเดียวกัน) แล้วรับใหม่; LE 3 ครั้ง: `Remove Device` ให้ kernel เลิกต่อ แล้ว `Add Device` คืนเมื่อครบเวลา; ต่อได้นาน 30 วินาทีขึ้นไปล้างการนับ | `a_device_that_drops_...`, `an_le_device_failing_...` |
| report descriptor ใหญ่เกินหรือเสีย | SDP: ข้อมูลซ้อนลึกไม่เกิน 16, รวมไม่เกิน 64 KB, descriptor ไม่เกิน 4096; ตรวจทีละ item ก่อนให้ kernel (item ที่ยาวเกินข้อมูล, long item ที่ขาด); เสีย = ไม่ส่ง `HIDPCONNADD`/`UHID_CREATE2` บอก `input-failed` | `report_descriptors_walked_...`, `a_report_descriptor_that_does_not_read_...`, `hid_over_gatt_ends_...` |
| report ใหญ่หรือแปลก | notification ใหญ่กว่า 4096 ตัดที่ 4096 (`UHID_DATA_MAX`), ของ handle ที่ไม่ใช่ Input Report ไม่สนใจ, ที่มาก่อนพร้อม (ระหว่างค้นหา) ทิ้งและนับ; คำตอบ ATT ผิดชนิดหรือไม่ตรงคำถาม = ปิดลิงก์ (ไม่เดาต่อ) | `hid_over_gatt_without_report_ids_...`, `hid_over_gatt_ends_...` |
| อุปกรณ์ไม่ตอบ | SDP 15 วินาที, ต่อ L2CAP 20 วินาที, ATT 30 วินาที (Core Vol 3 Part F 3.3.3), ตั้งค่า LE ทั้งหมด 60 วินาที, ค้นหาไม่เกิน 1024 คำถาม | `hid_over_gatt_ends_...` |
| คีย์บอร์ดสองตัว (หรือ 32 ตัว) | แต่ละตัวมีลิงก์และอุปกรณ์ input ของตัวเอง ไม่เกิน 32 อุปกรณ์ต่อบริการ | `two_keyboards_each_their_own` |
| อุปกรณ์ลืมการจับคู่ไปเอง (รีเซ็ต/จับคู่กับเครื่องอื่น) | หลุดด้วยเหตุ "authentication failure" (4), Authentication Failed ของอุปกรณ์ที่มีกุญแจ, หรือ ATT บอกว่าต้องเข้ารหัสหลังขอแล้ว: สถานะ `lost`, เหตุการณ์ `pairing-lost`, ไม่ต่อใหม่อีก; กุญแจไม่ถูกลบเพราะเดา (คนเลือก "ลืม" แล้วจับคู่ใหม่) | `a_device_that_forgot_its_pairing_...`, `hid_over_gatt_asks_for_encryption_...` |
| ถอดตัวรับส่งกลางการเชื่อมต่อ | ปิดทุกลิงก์ ทำลายอุปกรณ์ uhid ของตัวรับส่งนั้น; ข่าวของลิงก์ที่ปิดแล้วที่มาช้าไม่ทำอะไร | `an_adapter_unplugged_...` |
| ปิด/เปิดบลูทูธ | ปิด: ปิดช่อง HID ทุกช่อง; เปิด: ต่อออกหนึ่งครั้ง | `turning_bluetooth_off_...` |
| หลุดขณะกดปุ่มค้าง | ส่ง report ที่เป็นศูนย์ (ปล่อยทุกปุ่ม) ก่อน; อุปกรณ์ uhid อยู่ต่ออีก 30 วินาทีเผื่อกลับมา (ไม่สร้างใหม่), คำถาม GET/SET_REPORT ระหว่างนั้นตอบ EIO ทันที | `an_le_mouse_works_...`, `an_le_keyboard_lights_...` |
| ลืมอุปกรณ์ | ปิดลิงก์ ทำลาย uhid, `Remove Device`, ลบไฟล์ `.hid` | `forgetting_an_input_device_...` |
| ไฟล์ `.hid` เสีย | ส่วนที่อ่านไม่ได้ทิ้ง (descriptor เสียหรือใหญ่เกิน = ถาม SDP ใหม่), ชื่อเป็นบรรทัดเดียวเสมอ, ไฟล์ใหญ่เกิน 64 KB ไม่อ่าน | `the_input_record_file_...` |
| ลูกค้าส่งขยะ | บรรทัดยาวเกิน 1024 ตัดทิ้งทั้งบรรทัด, ไม่ใช่ UTF-8, อักขระควบคุม, คำเกิน 8 คำ: `error` แล้วอ่านบรรทัดต่อไป; ไม่มีอะไรทำให้บริการล้ม | `control_requests_parsed_...`, `clients_are_bounded_...` |
| ลูกค้าไม่อ่านเลย | ที่พักต่อรายไม่เกิน 256 KB: เหตุการณ์ที่ไม่พอที่ทิ้งและบอก `event overflow N`, เว้น 32 KB ไว้ให้คำตอบ; คำตอบที่ไม่พอที่ = ตัดลูกค้านั้น; ลูกค้าไม่เกิน 16 ราย; อ่านจากลูกค้ารายเดียวไม่เกิน 64 KB ต่อรอบ | `a_client_that_never_reads_...`, `a_client_s_lines_...` |
| รันนานเป็นเดือน | ทุกคิวมีเพดาน (เหตุการณ์ 1024, คิว ATT 64, report 32 ต่อบริการ, บริการ HID 4 ต่ออุปกรณ์, อุปกรณ์ 32, ลูกค้า 16), ตารางลิงก์และ uhid ลบเมื่อปิด, นาฬิกาเป็นเวลา monotonic ไม่ใช่นาฬิกาผนัง | ในการทดสอบข้างบน |
| เจ้าของสองคน | socket ที่ตอบอยู่ = ไม่เริ่ม; PSM 0x11/0x13 ถูกจับ = บอกแล้วทำต่อแบบต่อออกอย่างเดียว | ต้องลองบน Linux |

## ตรวจแล้วแค่ไหน (ตามจริง)

- `cargo test --offline -p phai-bluetooth`: **73 การทดสอบผ่าน** บน Windows (ขั้น 1: 37; ขั้น 2: 36 ใน `tests_hid.rs`)
  - ไบต์ที่เขียนด้วยมือทีละตัวตามเอกสาร: data element ของ SDP ทุกชนิดและที่เสีย, คำขอ ServiceSearchAttribute, HID record
    กับ Device ID ทั้งก้อน, continuation; PDU ของ ATT; `hidp_connadd_req` (168/160 ไบต์ offset 16/24/40) และเลข ioctl
    (`0x400448C8` ...); `sockaddr_l2` 14 ไบต์; `UHID_CREATE2` (offset 4/132/196/260...280), `UHID_INPUT2`, คำตอบ
    GET/SET_REPORT, ขนาดเหตุการณ์ 4376
  - HID over GATT คุยกับ ATT server จำลองที่ตอบตาม Vol 3 Part F (คีย์บอร์ดที่มีแบตเตอรี่ ไฟ และ Report ID; เมาส์ไม่มี ID)
  - ชีวิตของอุปกรณ์ผ่าน `Core` จริงด้วยแพ็กเก็ต mgmt (จับคู่ → SDP → HIDP; เปิดเครื่องใหม่ไม่ถาม SDP; LE → ATT → uhid) และทุก
    "ถ้า" ในตาราง; socket ควบคุมผ่าน `Daemon` (list, devices, scan ที่แบ่งกัน, คำถามจับคู่และคำตอบ, error, ขยะ 200 KB)
- `cargo build --offline --release --target x86_64-unknown-linux-musl -p phai-bluetooth` ผ่าน ไม่มี warning (ราว 840 KB)
- `cargo test --offline -p phai-bluetooth --target x86_64-unknown-linux-musl --no-run` สร้างได้ (ยังไม่ได้รันบน Linux)
- ~~ยังไม่เคยรันบน Linux จริง~~ **รันบน QEMU แล้ว (2026-12-11) กับ controller จำลอง `phai-bt-sim`** (ข้างล่าง)
  ยังไม่ได้ลองกับ dongle และอุปกรณ์จริง

### บน QEMU กับ `phai-bt-sim` (2026-12-11)

`crates/phai-bt-sim` (เครื่องมือของนักพัฒนา ไม่ลง CD เหมือน phai-fuzz) เปิด `/dev/vhci` ของ kernel (`modprobe hci_vhci`)
แล้วเป็น controller บลูทูธ 4.2 ทั้งตัว เขียนจาก Core spec: ตอบทุกคำสั่ง HCI ที่ kernel และ mgmt ถาม (ที่ไม่รู้จักตอบ Unknown
HCI Command และพิมพ์ชื่อไว้ตอนจบ) และเล่นเป็นอุปกรณ์สองตัว: คีย์บอร์ดคลาสสิก `02:50:48:41:49:4B` "แป้นพิมพ์จำลอง Phai Sim
Keyboard" (inquiry + EIR, SSP แบบ just works หรือ passkey, SDP, L2CAP PSM 17/19, HIDP) และเมาส์ LE `02:50:48:41:49:4D`
(โฆษณา + scan response, LE connection และ accept list, SMP legacy just works ที่ตรวจ c1/s1 จริง, LTK, GATT HID 0x1812,
Read Blob, notification) แล้วตรวจผลที่ `/dev/input/event*` ของเครื่องจริงผ่าน evdev

```
modprobe hci_vhci hidp uhid
./phai-bt-sim list                 # สถานการณ์ที่มีในตัว
./phai-bt-sim run keyboard [--verbose]   # หรือไฟล์ .sim ของเราเอง (phai-bt-sim show keyboard เป็นตัวอย่าง)
```

phai-bluetooth ต้องอยู่ข้าง `phai-bt-sim` (หรือบอกที่ด้วย `PHAI_BLUETOOTH`). ผลบน Desktop VM (kernel 6.18.67-lts) ทุกตัว PASSED:

| สถานการณ์ | สิ่งที่พิสูจน์ |
|---|---|
| `keyboard` (31 ขั้น) | หาเจอพร้อมชื่อไทย, จับคู่ (link key 0x04), SDP, hidp สร้าง input "BLUETOOTH HID v1.00 Keyboard", พิมพ์ "ok" ได้ key 24, 37 ที่ evdev; ปิด/เปิดคีย์บอร์ดแล้ว `connect` ต่อด้วยกุญแจเดิมไม่ถาม SDP; พิมพ์ "phai"; `forget` |
| `keyboard-passkey` (21) | `show-passkey` 6 หลักขึ้นใน event, link key 0x05 (authenticated), พิมพ์ได้ |
| `mouse` (30) | SMP + LTK, GATT, Report Map 3 ครั้ง Read Blob, แบตเตอรี่ 85, uhid "Phai Sim Mouse", REL_X/REL_Y/BTN_LEFT ถูก; ปิดเมาส์ = input-down, เปิด = kernel ต่อกลับเองด้วย LTK, ขยับได้บนโหนด uhid เดิม |
| `reboot` (38) | สิทธิ์ `drwx------`, `-rw-------`, `srw-------`; ฆ่า serve + controller หายแล้วมาใหม่ = เปิดเครื่องใหม่: ทั้งสองต่อกลับโดยไม่จับคู่ใหม่ ไม่ถาม SDP |
| `forgot` (31) | อุปกรณ์ลืมเครื่องนี้: `pairing-lost` ครั้งเดียว, `input=lost`, ไม่ต่อซ้ำ (หลังแก้ข้างล่าง) |
| `unplug` (32) | ถอด controller ขณะ serve ทำงาน: adapter-removed/added, โหลดกุญแจใหม่, ทั้งสองต่อกลับ |
| `console` (12) | คำสั่ง console: rfkill บล็อกแล้ว `power on` ปลดให้เอง, `scan`, `pair ... bredr`, `devices`, `forget`, `power off` |

และลองด้วยมือ: `serve` ตัวที่สองจบด้วย "another phai-bluetooth serve runs"; ผู้ใช้ tester ต่อ socket ไม่ได้ (Permission denied)

บั๊กที่พบและแก้ใน phai-bluetooth:
1. อุปกรณ์ LE ที่ลืมการจับคู่ยังอยู่ในรายการ auto-connect ของ kernel จึงต่อเข้ามาทุก 1-2 วินาทีไม่รู้จบ และขวางการค้นหา:
   `hid.rs` `lose()` เอาออกด้วย Remove Device (ทดสอบใน `tests_hid.rs`); การจับคู่ใหม่ใส่กลับเหมือนเดิม
2. `phai-bluetooth list | grep -q hci0` panic "failed printing to stdout": คำสั่ง console คืน SIGPIPE เป็นค่าปกติ
   แบบเดียวกับ `phai` (ยกเว้น `serve` ที่ต้องไม่ตายเพราะ client ปิด)

ที่ยังไม่จำลอง: คีย์บอร์ดเรียก (page) เครื่องเองตอนเปิด (เครื่องเป็นฝ่ายต่อเสมอ), LE Secure Connections และ BR/EDR
Secure Connections, controller สองตัวพร้อมกัน, เสียง (A2DP), อุปกรณ์ที่ใช้ PIN แบบเก่า

สิ่งที่ต้องลองบนเครื่องจริงหรือ QEMU (ส่ง USB dongle เข้า VM ด้วย `-device usb-host,vendorid=...,productid=...`
ตัวรับส่งเสมือน `/dev/vhci` ของ kernel ต้องมีโปรแกรมจำลอง controller อยู่หลังมัน ซึ่งไผ่ยังไม่มี; โน้ตบุ๊กของเจ้านายมี
Intel BE200 ที่ต้องใช้ firmware ibt-0040):

1. kernel มีโมดูล `bluetooth` และ `btusb` และโหลดเองเมื่อเสียบ; `phai-bluetooth list` เห็น `hci0`, ชื่อ รุ่น ค่าต่างๆ
2. `power on` / `off`; เปิดโหมดเครื่องบิน (`echo 1 > /sys/class/rfkill/rfkillN/soft`) แล้ว `power on` ปลดให้เอง
3. `scan 15` เห็นโทรศัพท์ หูฟัง เมาส์ ด้วยชนิดถูก ชื่อเต็มของอุปกรณ์คลาสสิกตามมาทีหลัง
4. `pair` โทรศัพท์ (เทียบเลข), คีย์บอร์ดคลาสสิก (พิมพ์เลขบนคีย์บอร์ด), อุปกรณ์เก่าที่ใช้ PIN, เมาส์ LE
5. รีบูตแล้ว `devices` ยังเห็นอุปกรณ์ที่จับคู่ และอุปกรณ์เชื่อมต่อกลับมาได้โดยไม่ต้องจับคู่ใหม่ (พิสูจน์การโหลดกุญแจ)
6. ถอด dongle ระหว่าง `scan` แล้วเสียบกลับ; ตัวรับส่งสองตัวพร้อมกัน
7. `ls -l /var/lib/phai/bluetooth/*/` ได้ `-rw-------` และโฟลเดอร์ `drwx------`
8. (ขั้น 2) `modprobe hidp uhid`, `phai-bluetooth serve &`, `phai-bluetooth ctl watch on` ในอีกจอ, `ctl scan on`,
   `ctl pair ADDR` คีย์บอร์ดคลาสสิก: ได้ `input-ready` และ `/dev/input/event*` ใหม่ (`cat /proc/bus/input/devices`),
   phai-input พิมพ์ได้; ปิดคีย์บอร์ดแล้วเปิด: ต่อกลับเอง; รีบูต: ต่อกลับโดยไม่ถาม SDP (ไฟล์ `.hid`)
9. (ขั้น 2) เมาส์ LE: `input-ready`, เมาส์ขยับ, `battery`; ปิดเมาส์ขณะกดปุ่มค้าง: ปุ่มปล่อย; เปิดใหม่ภายใน 30 วินาที:
   อุปกรณ์ input เดิม; คีย์บอร์ด LE: ไฟ Caps Lock ติดตามปุ่ม
10. (ขั้น 2) รีเซ็ตเมาส์ที่จับคู่ไว้ (ให้ลืมเครื่องนี้): `pairing-lost` ไม่ต่อซ้ำไม่รู้จบ; ถอด dongle ขณะเมาส์ต่ออยู่;
    `ls -l /run/phai-bluetooth.sock` = `srw-------`; ผู้ใช้ทั่วไปต่อ socket แล้วถูกตัด
11. (ขั้น 2) `ctl` จากสคริปต์ที่ไม่อ่านเลยและที่ส่งขยะ ขณะใช้เมาส์อยู่: เมาส์ไม่สะดุด, หน่วยความจำของบริการไม่โต (`ps -o rss`)

### ข้อที่ต้องตรวจกับเอกสารจริง (เขียนจากความรู้ ไม่มีเอกสารในเครื่อง และห้ามดาวน์โหลด)

- `HIDPCONNADD`: kernel เก็บ reference ของ socket สองตัวเองหรือไม่ (ตอนนี้บริการถือ fd ทั้งสองไว้จนเลิกใช้อุปกรณ์ โดยไม่ poll มัน และปิดเมื่อ mgmt บอกว่าหลุด; ต้องดูว่าการปิดของเราตัดการเชื่อมต่อของ HIDP หรือไม่) และ flags ที่ใช้ได้
  (ไผ่ส่ง 0; `HIDP_VIRTUAL_CABLE_UNPLUG`/`HIDP_BOOT_PROTOCOL_MODE` ยังไม่ใช้); การรู้ว่า HIDP ปิดการเชื่อมต่อ
  (ตอนนี้รู้จาก mgmt Device Disconnected เท่านั้น ไม่ได้ถาม `HIDPGETCONNINFO`) และ virtual cable unplug จากอุปกรณ์
- ขนาดของ `hidp_connadd_req` บน aarch64 (เชื่อว่าเท่า x86_64: 168) และค่าเลข ioctl ทั้งสี่ (`_IOW('H', 200, int)` ฯลฯ)
- ATT บน fixed channel: kernel ใช้ imtu/omtu ของ socket อย่างไรเมื่อ ATT ตกลง MTU 247 (ไผ่ไม่ได้ตั้ง `BT_RCVMTU`)
- เปิด ATT ทันทีเมื่อ Device Connected กับ security medium: kernel รอเข้ารหัสก่อนบอกว่าต่อได้หรือไม่ (ถ้าไม่ ไผ่ขอยกระดับเมื่อ
  ATT ตอบ Insufficient Encryption แล้วรอ 0.5 วินาทีค่อยถามใหม่)
- uhid: ข้อมูลของ GET_REPORT_REPLY ต้องมี Report ID นำหน้าเมื่อ report มี ID (ไผ่ใส่ให้), ข้อมูลของ SET_REPORT/OUTPUT
  มี ID นำหน้าเมื่อ `UHID_START` บอก numbered (ไผ่ตัดออกก่อนเขียนลงอุปกรณ์), ขนาดและ offset ของ struct ตาม `uhid.h`
- mgmt `Add Device` action 1 กับคลาสสิก (อนุญาตให้ต่อเข้า page scan) และ action 2 กับ LE, สถานะที่ตอบเมื่อ kernel รุ่นเก่าไม่มี
  (ไผ่ไม่บอกเป็นข่าวสำหรับ Unknown Command / Not Supported)
- เหตุที่ kernel บอกใน Device Disconnected: 4 = "authentication failure" (ใช้ตัดสินว่าอุปกรณ์ลืมการจับคู่) และการที่
  HCI 0x06 (PIN or Key Missing) ถูกแปลงเป็น mgmt `AUTH_FAILED`
- HID Profile: ค่าเริ่มของ `HIDReconnectInitiate` เมื่ออุปกรณ์ไม่บอก (ไผ่ถือว่าอุปกรณ์ต่อกลับเอง) และความหมายของ
  `HIDNormallyConnectable`

## ยังไม่ได้ทำ และแผน

### 1. ใครเป็นเจ้าของบลูทูธ: ทำแล้วในขั้น 2 (`serve` ข้างบน)

เหลือ: ไฟล์ OpenRC และใส่ลง CD, หน้าตั้งค่าใน phai-display คุยกับ socket ควบคุม (ไม่เปิด mgmt เอง), ห้ามรัน `bluetoothd`

### 2. เมาส์ คีย์บอร์ด และจอยเกม: ทำแล้วในขั้น 2 (ข้างบน) ยังไม่ได้ลองกับอุปกรณ์จริง

เหลือ: เก็บ connection parameters ของ LE (New Connection Parameter / Load Connection Parameters), Boot Protocol, ปากกาและ
จอยเกมที่ต้องการ feature report มาก, ไฟล์ `.hid` ของ LE (ตอนนี้ค้นหา GATT ใหม่ทุกครั้งที่ต่อ ราว 1-2 วินาที; เก็บ handle
ไว้ได้เมื่อมี Service Changed), IRK ของอุปกรณ์ LE ที่เปลี่ยนที่อยู่

### 3. เสียง (หูฟังและลำโพง)

PipeWire ที่ใช้อยู่ (โมดูล bluez5) คาดหวัง **D-Bus API ของ BlueZ (`org.bluez`)**: `Adapter1`/`Device1`,
`Media1.RegisterEndpoint` สำหรับ A2DP, `MediaTransport1.Acquire` ที่ส่ง file descriptor ของช่องเสียงให้ PipeWire,
และ `ProfileManager1.RegisterProfile` สำหรับ HFP/HSP (ไมโครโฟนของหูฟัง) phai-dbus ตอนนี้เป็นฝั่งผู้ถามอย่างเดียว
(เรียก method, อ่าน property) ยังจองชื่อบน bus และตอบ method ไม่ได้

ทางเลือก (เจ้านายเป็นผู้ตัดสิน ยังไม่ได้สร้าง):

- **ก. BlueZ ชั่วคราว** (แบบที่ใช้ iwd กับ Wi-Fi): ติดตั้ง `bluez` ของ Alpine ให้ `bluetoothd` ดูแลทั้งหมด แล้ว
  phai-bluetooth กลายเป็นผู้ถาม `org.bluez` ผ่าน phai-dbus เร็วที่สุด แต่ทิ้งงาน mgmt ที่ทำไว้ (bluetoothd เป็นเจ้าของ
  mgmt และกุญแจ) และเป็นโปรแกรม C/GPL ที่ต้องเปลี่ยนออกภายหลัง
- **ข. ไผ่ทำ `org.bluez` เฉพาะส่วนที่ PipeWire ใช้** (ข้อเสนอ): phai-bluetooth เป็นเจ้าของ mgmt ต่อไป แล้วเปิดชื่อ
  `org.bluez` บน system bus ด้วย phai-dbus (ต้องเพิ่ม: RequestName, ส่งออก object, ตอบ method, ส่ง signal,
  ส่ง file descriptor ด้วย SCM_RIGHTS) ไผ่ทำ AVDTP signalling เอง (L2CAP PSM 0x19: discover, get capabilities,
  set configuration, open, start; A2DP/AVDTP spec) แล้วส่งช่อง media ให้ PipeWire ผ่าน `MediaTransport1.Acquire`
  PipeWire เข้ารหัส SBC/AAC เอง; HFP ไผ่เปิด RFCOMM (`BTPROTO_RFCOMM` ของ kernel) ให้ backend "native" ของ PipeWire
  ทาง `Profile1.NewConnection` เขียนจากเอกสาร D-Bus API ของ BlueZ (doc/*.rst ใช้เป็นข้อกำหนด ไม่ลอกโค้ด)
  ไม่ต้องแก้ PipeWire และส่วนที่ทำ (AVDTP, AVRCP สำหรับปุ่มเล่น/หยุดบนหูฟัง) ใช้ต่อได้เมื่อไผ่มีเสียงของตัวเอง
- **ค. เสียงบลูทูธของไผ่ทั้งหมด ไม่ผ่านโมดูลของ PipeWire**: AVDTP + ตัวเข้ารหัส SBC ของไผ่ (จาก A2DP spec) รับเสียงจาก
  PipeWire เป็น sink ของไผ่ ทางนี้ไกลที่สุด เหมาะเมื่อ phai-audio เป็นระบบเสียงของไผ่เองแล้ว

### 4. อื่นๆ ที่ยังไม่มี

- หน้าตั้งค่าบลูทูธใน Studio (`.phf`) และไอคอนของแต่ละชนิดอุปกรณ์ในชุดไอคอน; ไอคอนบลูทูธบนแถบบน (ด5-ด6)
- ตั้งชนิดเครื่องตอนเริ่ม (โน้ตบุ๊กหรือเดสก์ท็อป ดูจาก `/sys/class/power_supply`) ให้โทรศัพท์แสดงรูปถูก
- ความเป็นส่วนตัวของ LE ของเครื่องนี้เอง (Set Privacy กับ IRK ของเครื่อง), CSRK, Block/Unblock Device,
  การจับคู่ด้วย OOB, ตัวรับส่งที่ยังไม่ได้ตั้งค่า (ต้องตั้งที่อยู่ public เอง, Read Unconfigured Index List)
- Fast Connectable (ต่อกลับเร็วขึ้น แลกกับไฟ), ส่งไฟล์ (OBEX), เชื่อมเน็ตผ่านโทรศัพท์ (PAN/BNEP)

## หน้า บลูทูธ ในแผงควบคุม (2026-12-11)

แผงควบคุม > บลูทูธ (หน้าที่ 13, `p_bt` ใน control_panel.phf ออกแบบใน Studio) ไม่ได้เป็นเจ้าของบลูทูธเอง แต่ถาม
`phai-bluetooth serve` ผ่าน socket ควบคุม: `crates/phai-display/src/bt.rs` มี thread เดียวต่อ socket ไว้ตลอด session
(`watch on`) ถาม `list` กับ `devices hciN` ใหม่เมื่อมีเหตุการณ์ (ไม่ถี่กว่า 300 ms; `overflow` ก็ถามใหม่ทั้งหมด) และส่ง
คำขอของหน้าไปทีละคำขอ บรรทัดคำตอบอ่านด้วย `phai_bluetooth::client` (ชิ้นใหม่ คู่กับ `control`: บรรทัด adapter,
device, event, ok/error และคำ error เป็นไทย)

- บน: สวิตช์เปิด/ปิด ชื่อที่เครื่องอื่นเห็น หรือเหตุที่ใช้ไม่ได้ (ไม่มีบริการ ไม่มีตัวรับส่ง สวิตช์บนเครื่อง โหมดเครื่องบิน)
- ปุ่ม ค้นหาอุปกรณ์ / หยุดค้นหา: เปิดหน้านี้ก็ค้นหาเลย ปิดหน้าหรือไปหน้าอื่นก็หยุด (`scan off`)
- รายการอุปกรณ์ตามลำดับของเจ้าของ (เชื่อมต่ออยู่ จับคู่แล้ว มีชื่อ สัญญาณแรง) ไอคอนตามชนิด (คีย์บอร์ด เมาส์ หูฟัง
  โทรศัพท์ จอยเกม: ไอคอนใหม่ 5 ตัวใน assets/icons)
- อุปกรณ์ที่เลือก: ชื่อ สถานะ ชนิด ที่อยู่ คลาสสิกหรือ LE สัญญาณเป็นคำ (dBm ในวงเล็บ) แบตเตอรี่ และปุ่ม จับคู่ /
  เลิกจับคู่ / เชื่อมต่อ (เฉพาะอุปกรณ์ป้อนข้อมูล) / ตัดการเชื่อมต่อ
- คำถามตอนจับคู่ อยู่แทนที่กล่องตัวรับส่ง: ตรงกันไหม / อนุญาตไหม / พิมพ์เลข / ใส่ PIN (ตรวจก่อนส่ง: เลขไม่เกิน 6 หลัก,
  PIN 1-16 ตัว หรือ 16 หลักแบบ secure) / พิมพ์เลขบนอุปกรณ์ (มีแค่ยกเลิก) อุปกรณ์ที่ขอจับคู่ตอนหน้าไม่เปิด จะเปิดหน้านี้ขึ้นมา
- บริการ `/etc/init.d/phai-bluetooth` (supervise-daemon, โหลด bluetooth hidp uhid ก่อน) อยู่ใน default ทั้งบน CD และ
  เครื่องที่ติดตั้ง

"ถ้า...": บริการไม่ทำงาน (บอกในหน้า ลองต่อใหม่ทุก 5 วิ คำขอระหว่างนั้นตอบทันทีว่าทำไม่ได้), หลุดกลางคำตอบ (คำขอที่ค้าง
ตอบว่าไม่สำเร็จ แล้วต่อใหม่), บรรทัดยาวไม่จบ (เกิน 64 KiB ข้ามไป), เหตุการณ์ถี่ (ถามรายการไม่ถี่กว่า 300 ms), ตัวรับส่ง
หลายตัว (ใช้ตัวที่เปิดอยู่ตัวแรก แสดงว่ามีอีกกี่ตัว), อุปกรณ์หายไประหว่างถาม (คำถามยังแสดงด้วยที่อยู่ของมัน)
