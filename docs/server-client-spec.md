# สเปก interface ระหว่าง Phai Server กับ client

> ร่าง 2026-12-06 ตามคำของเจ้านาย: "ฉันอยากเขียน spec interface ไว้ให้ server และ client ลองเขียนมา"
> **สถานะ: ร่างรอเจ้านายแก้** หน้านี้เขียนให้คนสองคน (หรือ AI สองตัว) เขียน server ตัวหนึ่ง
> และ client ตัวหนึ่ง แยกกัน โดยไม่ต้องเปิดโค้ดของอีกฝั่ง แล้วคุยกันได้ตั้งแต่ครั้งแรก
>
> ป้ายในหน้านี้:
> - **[มีแล้ว]** ตรงกับโค้ด ณ วันที่เขียน (`crates/phai-ipc`, `crates/phaid`, `crates/phai-admin`,
>   `crates/phai-discover`) และ [ipc.md](ipc.md), [admin.md](admin.md) ถ้าโค้ดเปลี่ยน หน้านี้ต้องเปลี่ยนตาม
> - **[ข้อเสนอ]** ยังไม่มีโค้ด เสนอตาม [blueprint.md](blueprint.md) ข้อ 2.2 และข้อ 3 รอเจ้านายรับหรือแก้
>   ก่อนลงมือ ตามกติกา "เพิ่มคำสั่งในสเปกก่อนเขียนโค้ด" ของ ipc.md ข้อ 5

## 0. interface นี้คืออะไร

**server** คือ `phaid` ตัวดูแลเครื่องตัวเดียวของเครื่องไผ่ทุกเครื่อง (Server และ Desktop มีเหมือนกัน)
ทำงานที่ต้องเป็น root และรู้สถานะของเครื่อง

**client** คือทุกอย่างที่ขอให้ `phaid` ทำ:

| client | ทางที่ใช้ | วันนี้ |
|---|---|---|
| คำสั่ง `phai` บน console | Unix socket (ข้อ 1.1) | [มีแล้ว] `status`, `backup`, `restore`, `update` |
| `phai-display` (หน้าจอของ Desktop/Server) | Unix socket | [มีแล้ว] `status`, `backup` |
| เบราว์เซอร์บนมือถือหรือคอมพิวเตอร์ | HTML ที่ `/phai/` (ข้อ 1.4) | [มีแล้ว] หน้าแอดมินของ ก5 |
| โปรแกรมที่ไม่ใช่เบราว์เซอร์ (แอปมือถือ, เว็บแอปที่ทำด้วย Phai Studio, สคริปต์) | HTTP JSON (ข้อ 1.3) | [ข้อเสนอ] |
| Phai Desktop อีกเครื่องในออฟฟิศ | TCP ใน LAN ห่อด้วย `phai-link` (ข้อ 1.2) | [ข้อเสนอ] blueprint ข้อ 3 |

หลักของ interface นี้: **ภาษาเดียว ทางส่งหลายทาง** request หนึ่งข้อหน้าตาเหมือนกันทุกไบต์
ไม่ว่ามาทาง socket, LAN หรือ HTTP ต่างกันแค่ห่อด้านนอกกับว่าใครมีสิทธิ์ทำอะไร (ข้อ 6)
คนเขียน client จึงเขียนตัวสร้าง request และตัวอ่าน reply ครั้งเดียว ใช้ได้ทุกทาง

ไม่อยู่ในหน้านี้: Wayland ระหว่าง `phai-display` กับโปรแกรม (สเปกของ Wayland เอง), ไฟล์สำรอง
([backup-format.md](backup-format.md)), ไฟล์อัปเดต ([update-format.md](update-format.md)), เวลาของออฟฟิศ
(NTP, blueprint ข้อ 3 ข้อ 6), ไฟล์บริการ ([services.md](services.md))

---

## 1. ทางส่ง (transport)

### 1.1 Unix socket ในเครื่อง [มีแล้ว]

| | |
|---|---|
| ที่อยู่ | `/run/phaid.sock` (Unix domain, `SOCK_STREAM`) |
| เจ้าของและสิทธิ์ | `root:root` `0600` ผู้ใช้ที่ไม่ใช่ root `connect` ไม่ได้ (kernel ปฏิเสธ) |
| ตรวจซ้ำ | `phaid` อ่าน `SO_PEERCRED` ปิดการเชื่อมต่อทันทีถ้า `uid` ไม่ใช่ 0 (ไม่ตอบอะไรเลย) |
| ใครสร้าง | `phaid` ตอนเริ่ม: ลบไฟล์เก่า สร้างใต้ umask 077 แล้วตั้ง 0600 |
| ทดสอบข้างไฟล์จริง | `phaid --socket PATH` |

### 1.2 TCP ใน LAN ผ่าน `phai-link` [ข้อเสนอ]

ให้ Desktop ในออฟฟิศคุยกับ Server (blueprint ข้อ 3 ข้อ 2-7)

| | |
|---|---|
| port | ข้อเสนอ TCP **7385** เป็นค่าเริ่มต้น แต่ client **ต้องอ่าน port จาก SRV** ของ `_phai-link._tcp` (ข้อ 7) ไม่จำตายตัว |
| ห่อ | Noise Protocol Framework แบบ `Noise_XX_25519_ChaChaPoly_SHA256` (blueprint ข้อ 2.2 `phai-link`) ทั้งสองฝั่งมีกุญแจถาวร X25519 ของเครื่อง |
| หลัง handshake | frame ของข้อ 2 ทุกไบต์ วิ่งอยู่ในข้อความ transport ของ Noise; ข้อความ Noise หนึ่งชิ้นยาวได้ไม่เกิน 65 535 ไบต์ จึงตัด frame ยาวเป็นหลายชิ้นต่อกัน (ฝั่งรับต่อกลับเป็นสายไบต์เดียวแล้วอ่าน frame ตามปกติ) |
| prologue | ไบต์ ASCII `phai-link/1` (Noise ข้อ 6) เครื่องที่ใช้ prologue ไม่ตรงกัน handshake ล้มเหลวเอง |
| ใครคุยได้ | เฉพาะเครื่องที่จับคู่แล้ว (ข้อ 6.3) ยกเว้นคำสั่ง `hello` และ `pair` |
| firewall | `phai.nft` เปิด TCP 7385 เพิ่ม |

เหตุผลที่ไม่ใช้ HTTPS ตรงนี้: blueprint ข้อ 2.2 วางไว้ว่าการคุยระหว่างเครื่องปลอดภัยด้วย `phai-link`
ไม่พึ่งใบรับรอง ใบรับรองที่ Server ออกเอง (ร7) ทำให้ Desktop ต้องเชื่อ CA ของแต่ละเครื่อง ส่วนกุญแจ Noise
ผูกกับการจับคู่ตรงๆ (ทางเลือก TLS 1.3 อยู่ในคำถามข้อ Q2)

### 1.3 HTTP JSON ที่ `/phai/api/v1` [ข้อเสนอ]

ให้โปรแกรมที่ไม่ใช่เบราว์เซอร์ใช้ภาษาเดียวกันผ่านพอร์ตเว็บที่เปิดอยู่แล้ว

- `POST /phai/api/v1` บนพอร์ต 80 หรือ 443 ของ `phaid` (ที่หน้าแอดมินอยู่) `Content-Type: application/json`
- **body คือ body ของ request ข้อ 3.1 ทุกไบต์** ไม่มี 4 ไบต์ความยาวนำหน้า (HTTP มี `Content-Length` แล้ว)
- คำตอบ `200` เสมอเมื่ออ่าน request ได้ body คือ reply ข้อ 3.2 ทุกไบต์ `Content-Type: application/json; charset=utf-8`
  (ok หรือไม่ ดูที่ `ok` ใน JSON ไม่ใช่ที่สถานะ HTTP) สถานะอื่นมีเฉพาะชั้น HTTP เอง:
  `401` ไม่มี session, `403` `Origin` เป็นเว็บอื่น, `413` body เกิน 1 MiB, `405` ไม่ใช่ POST
- ยืนยันตัวตน: cookie `phai_session` จาก PIN (ข้อ 6.2) หรือหัว `Authorization: Bearer <token>` (ข้อ 6.4)
- request หนึ่งต่อ HTTP request หนึ่ง คำสั่งที่ใช้เวลานาน (`backup`) ค้างคำตอบไว้จนเสร็จ
  ข้อเสนอ: ให้ client ใช้ `watch` ผ่าน LAN แทน หรือถามความคืบหน้าซ้ำ (คำถาม Q5)

### 1.4 หน้าแอดมิน HTML [มีแล้ว]

`/phai/` ตาม [admin.md](admin.md): หน้าเว็บภาษาไทยที่คนเปิด ไม่ใช่ API สำหรับโปรแกรม (HTML เปลี่ยนได้ทุกรุ่น
ห้าม client อ่าน HTML เพื่อเอาข้อมูล ให้ใช้ข้อ 1.3) อยู่ในหน้านี้เพราะใช้ PIN และ session ชุดเดียวกัน (ข้อ 6.2)

| ที่อยู่ | ใคร |
|---|---|
| `/`, `/phai/`, `/phai/thanks` | ทุกคน (`/` ส่ง 303 ไป `/phai/`) |
| `/phai/login` | ทุกคน: GET ฟอร์ม, POST `pin=` |
| `/phai/logout`, `/phai/backup`, `/phai/power` | เข้าระบบแล้ว (POST เท่านั้นที่เปลี่ยนอะไร) |
| `/phai/install`, `/phai/install/progress` | เข้าระบบแล้ว และเครื่องบูตจากแผ่น |
| `/phai/style.css`, `/phai/glass.js`, `/phai/favicon.svg`, `/phai/logo.svg`, `/phai/grove.svg`, `/phai/icon-*.png`, `/phai/qr.svg` | ทุกคน |
| `/phai/phai-ca.crt` | ทุกคน: ใบ CA ของเครื่อง (DER) ให้มือถือเชื่อ HTTPS ครั้งเดียว (ร7) |

HTTP ทั้ง 80 และ 443 (TLS 1.3 ของไผ่เอง ปิดได้ด้วยไฟล์ `/etc/phai/no-https`) ขีดจำกัดของ `phai-http`:
บรรทัดแรก 8 KiB, หัว 16 KiB ใน 64 บรรทัด, body 1 MiB, ทั้ง request ภายใน 10 วินาที, พร้อมกันไม่เกิน 32
การเชื่อมต่อ, หนึ่ง request ต่อหนึ่งการเชื่อมต่อ (ตอบแล้วปิด)

---

## 2. frame [มีแล้ว ยกเว้นข้อ 2.3]

ใช้กับ socket (1.1) และ LAN (1.2) ส่วน HTTP (1.3) ใช้ body ของ HTTP แทน

### 2.1 รูป

```
+------------------------------+---------------------------------+
| length: u32 big-endian (4 B) | body: length ไบต์ ของ UTF-8     |
+------------------------------+---------------------------------+
```

- `length` นับ**ไบต์** ไม่ใช่ตัวอักษร (`"ไผ่"` คือ 9 ไบต์)
- body คือ JSON object หนึ่งตัวตาม RFC 8259 ก่อนหลังมีได้แค่ช่องว่างของ JSON
- `length` สูงสุด **1 048 576** (1 MiB) พอดี 1 MiB ใช้ได้ เกินคือ `bad-frame` ซึ่งฝั่งรับตัดสินได้ตั้งแต่อ่าน 4 ไบต์แรก
  ไม่ต้องรอ body
- `length` = 0 คือ body ว่าง ซึ่งไม่ใช่ JSON object: `bad-json`

### 2.2 การเชื่อมต่อ

- หนึ่งการเชื่อมต่อส่ง request ได้หลายข้อต่อกัน **ทีละข้อ**: request หนึ่งได้ reply หนึ่ง ตามลำดับ
  client ไม่ควรส่ง request ถัดไปก่อนได้ reply (server วันนี้อ่านทีละ frame และตอบก่อนอ่านต่อ
  ส่งซ้อนไว้ก็ได้คำตอบตามลำดับ แต่ไม่รับประกันในสเปก)
- server ปิดการเชื่อมต่อที่เงียบ **5 วินาที** ระหว่างรอ request (ไม่นับเวลาที่ server ทำงานอยู่)
- frame ผิด (`bad-frame`): server ตอบ error หนึ่งครั้ง (`id` เป็น `null`) แล้วปิด
- JSON ผิด หรือ request ผิด (`bad-json`, `bad-request`, ...): server ตอบ error แล้ว**รอ request ถัดไปต่อ**
  (ความยาวยังถูก จึงรู้ว่า frame ถัดไปเริ่มตรงไหน)
- ปิดสะอาด = ปิดตรงรอยต่อระหว่าง frame; ปิดกลาง frame = การเชื่อมต่อขาด ไม่ใช่ reply
- ฝั่ง client ใน `phai-ipc` รอ reply 5 วินาทีสำหรับคำสั่งเร็ว และไม่จำกัดเวลาสำหรับ `backup`, `restore`, `update`
  (`phai-display` รอ `backup` 600 วินาที) เวลารอเป็นเรื่องของ client ไม่ใช่ของสเปก

### 2.3 frame ข้อมูลดิบ [ข้อเสนอ]

ไฟล์สำรองของ Desktop ที่ส่งไป Server (blueprint ข้อ 3 ข้อ 5) และชุดอัปเดตที่ Server แจก (ข้อ 4) ใหญ่กว่า 1 MiB
และ JSON ต้องเข้า base64 ซึ่งโตขึ้น 33 % ข้อเสนอ:

- `length` วันนี้ใช้แค่ 21 บิตล่าง **บิตบนสุด (0x80000000) = frame ข้อมูลดิบ** 31 บิตที่เหลือคือความยาว
  ไม่เกิน 1 MiB เหมือนเดิม body เป็นไบต์อะไรก็ได้ ไม่ใช่ JSON
- ใช้ได้**เฉพาะหลัง `hello` ที่ทั้งสองฝั่งบอก `"raw": true`** (ข้อ 4.2) server รุ่นที่ไม่รู้จักจะเห็นความยาวเกิน
  1 MiB และตอบ `bad-frame` จึงไม่มีทางเข้าใจผิดเงียบๆ
- frame ดิบตามหลัง request หรือ reply ที่ประกาศไว้ก่อนเสมอ (`"raw": N` = จะมี frame ดิบตามมา N ชิ้น)
  ไม่มี frame ดิบลอยๆ

---

## 3. request, reply และ event

### 3.1 request [มีแล้ว]

```json
{"v": 1, "id": 7, "cmd": "status", "args": {}}
```

| field | ชนิด | ต้องมี | |
|---|---|---|---|
| `v` | number | ต้อง | เวอร์ชันของภาษา ต้องเป็น `1` |
| `id` | number | ต้อง | จำนวนเต็ม 0 ถึง 2^53 - 1 ที่ client เลือกเอง server ส่งคืนใน reply (ไม่ต้องไม่ซ้ำ แต่ควรไม่ซ้ำในการเชื่อมต่อเดียว) |
| `cmd` | string | ต้อง | ชื่อคำสั่งในข้อ 5 ตรงทุกตัวอักษร (`STATUS` ไม่ใช่ `status`) |
| `args` | object | ไม่ต้อง | อาร์กิวเมนต์ของคำสั่ง ไม่มีเท่ากับ `{}` |

- field อื่นนอกตารางนี้: `bad-request` (พิมพ์ผิดจะไม่ถูกข้ามเงียบๆ)
- อาร์กิวเมนต์ที่คำสั่งไม่รับ, ชนิดผิด, หรือขาดตัวที่ต้องมี: `bad-args`
- ลำดับ field ใน object ไม่มีความหมาย
- ชนิดของอาร์กิวเมนต์วันนี้มีสองแบบ: `text` (JSON string) และ `bool` (`true`/`false`) ไม่มีการแปลงชนิดให้
  (`"true"` ไม่ใช่ bool)

### 3.2 reply [มีแล้ว]

สำเร็จ:

```json
{"v": 1, "id": 7, "ok": true, "data": { ... }}
```

ไม่สำเร็จ:

```json
{"v": 1, "id": 7, "ok": false, "error": {"code": "unknown-command", "message": "no command \"reboot\""}}
```

| field | ชนิด | |
|---|---|---|
| `v` | number | `1` |
| `id` | number หรือ `null` | `id` ของ request; `null` เมื่อ request ไม่มี `id` ที่ใช้ได้ (JSON เสีย, `id` ติดลบ, frame เสีย) |
| `ok` | bool | |
| `data` | object | เมื่อ `ok` เป็น true; หน้าตาตามคำสั่งในข้อ 5 |
| `error.code` | string | เมื่อ `ok` เป็น false; ข้อ 4 |
| `error.message` | string | ภาษาอังกฤษ สำหรับบันทึกและ console |

กฎของ client:
- reply ที่ `id` ไม่ตรงกับ request ที่ส่ง คือความผิดของการเชื่อมต่อ ให้ปิดแล้วถือว่าไม่ได้คำตอบ
- **field ใน `data` ที่ client ไม่รู้จัก ต้องข้ามไป ไม่ใช่ error** (server เพิ่ม field ได้โดยไม่ขึ้นเวอร์ชัน ข้อ 8)
  ตรงข้ามกับ request ที่ server เข้มงวด: server เข้ม client หลวม
- client ที่แสดงข้อความให้คนอ่าน เลือกคำไทยจาก `code` ไม่แสดง `message` ตรงๆ

### 3.3 event ที่ server ส่งเอง [ข้อเสนอ]

ให้ Desktop รู้ทันทีเมื่อมีอัปเดต สำรองเสร็จ หรือดิสก์ใกล้เต็ม โดยไม่ต้องถามซ้ำ (blueprint ข้อ 3 ข้อ 4, 7)

```json
{"v": 1, "event": "backup-done", "data": {"file": "...", "ms": 1300}}
```

- มีแต่ในการเชื่อมต่อที่ client ส่ง `watch` แล้ว (ข้อ 5.2) การเชื่อมต่อที่ไม่ได้ `watch` ไม่มีวันเห็น event
  client เดิมทุกตัวจึงไม่ต้องแก้
- แยกจาก reply ด้วยการ**มี `event` และไม่มี `id` / `ok`**
- event มาได้ทุกเมื่อ รวมทั้งระหว่างรอ reply ฝั่ง client อ่าน frame แล้วแยกตามนี้ ส่วน reply ยังตามลำดับ request
- การเชื่อมต่อที่ `watch` อยู่ ไม่ถูกปิดเพราะเงียบ 5 วินาที; server ส่ง `{"v":1,"event":"tick","data":{}}` ทุก 30 วินาที
  client ที่ไม่ได้อะไรเลย 90 วินาที ถือว่าการเชื่อมต่อตาย

---

## 4. error

### 4.1 รหัส [มีแล้ว]

| code | เมื่อไหร่ | การเชื่อมต่อ |
|---|---|---|
| `bad-frame` | ความยาวเกิน 1 MiB หรือ body ไม่ใช่ UTF-8 | server ปิด |
| `bad-json` | body ไม่ใช่ JSON หรือไม่ใช่ object | ใช้ต่อได้ |
| `bad-request` | `v` ไม่ใช่ 1, ไม่มี `id` หรือ `cmd` หรือชนิดผิด, มี field นอกข้อ 3.1 | ใช้ต่อได้ |
| `unknown-command` | `cmd` ไม่อยู่ในรายการ | ใช้ต่อได้ |
| `bad-args` | `args` ไม่ใช่ object, อาร์กิวเมนต์ที่ไม่รับ ชนิดผิด หรือขาด | ใช้ต่อได้ |
| `failed` | คำสั่งทำแล้วไม่สำเร็จ `message` บอกเหตุ | ใช้ต่อได้ |

ข้อความของ `failed` ที่ client แยกได้วันนี้ (ขึ้นต้นด้วย):
- `busy: ` มีสำรอง กู้คืน หรืออัปเดตอีกงานทำอยู่ (ทำได้ทีละงานทั้งเครื่อง)
- `update`: `signature`, `contents`, `version`, `not an update file` (update-format.md 4)

### 4.2 รหัสเพิ่ม [ข้อเสนอ]

| code | เมื่อไหร่ | แทนอะไรของวันนี้ |
|---|---|---|
| `busy` | งานหนักอีกงานทำอยู่ ลองใหม่ภายหลัง | `failed` + `busy: ...` |
| `unauthorized` | ทาง LAN: เครื่องยังไม่จับคู่; ทาง HTTP: ไม่มี session | - |
| `forbidden` | รู้ว่าเป็นใคร แต่คำสั่งนี้ไม่ใช่ของเขา (ข้อ 6.5) | - |
| `unsupported` | คำสั่งมีในสเปกแต่ไม่มีในรุ่นนี้ หรือในรุ่นนี้ของเครื่อง (เช่น `install` บน Desktop) | `unknown-command` |

**กฎที่ทำให้เพิ่มรหัสได้โดยไม่ขึ้นเวอร์ชัน** (ตรงกับ `phai-ipc` วันนี้ ซึ่งแปลงรหัสที่ไม่รู้จักเป็น `Failed`):
client ที่เจอ `code` ที่ไม่รู้จัก ต้องถือเป็น `failed`

---

## 5. คำสั่ง

### 5.1 คำสั่งของวันนี้ [มีแล้ว]

| cmd | args | data |
|---|---|---|
| `ping` | ไม่มี | `{}` |
| `version` | ไม่มี | `{"phaid": text, "protocol": 1}` |
| `status` | ไม่มี | ข้างล่าง |
| `backup` | `to`: text (ค่าเริ่มต้น `/var/backups/phai`); `nightly`: bool | รายงานการสำรอง ข้างล่าง |
| `restore` | `file`: text **ต้องมี**; `to`: text (โฟลเดอร์ของ `file`); `root`: text (`/`); `check`: bool | ข้างล่าง |
| `update` | `file`: text **ต้องมี**; `check`: bool | ข้างล่าง |

path ทุกตัวเป็น path เต็มบนเครื่องของ server (`phai` ทำให้เต็มให้ก่อนส่ง) `backup`, `restore` และ `update`
ทำได้ทีละงานทั้งเครื่อง และใช้เวลาเท่าที่ต้องใช้ ระหว่างนั้น server ยังตอบการเชื่อมต่ออื่น

**`status`**

| field | ชนิด | |
|---|---|---|
| `hostname` | text | |
| `os.name`, `os.id`, `os.version` | text | จาก `/etc/phai-release` เช่น `"Phai Server 0.1.0"`, `"phai"`, `"0.1.0"` |
| `uptime_seconds` | number (จำนวนเต็ม) | |
| `memory.total_kib`, `memory.available_kib`, `memory.used_kib` | number (จำนวนเต็ม) | KiB |
| `memory.used_percent` | number (จำนวนเต็ม 0-100) | |
| `load` | array ของ number 3 ตัว | 1, 5, 15 นาที ทศนิยมสองตำแหน่ง |
| `phaid.version` | text | |
| `phaid.pid`, `phaid.rss_kib` | number (จำนวนเต็ม) | |

**รายงานการสำรอง** (`backup` และ `before` ของ `restore` / `update`)

| field | ชนิด | |
|---|---|---|
| `file` | text | ไฟล์ที่ได้ เช่น `/var/backups/phai/phai-backup-phai-20261202-031500.tar` |
| `files`, `dirs`, `links` | number | จำนวนในไฟล์ |
| `bytes` | number | ขนาดข้อมูล |
| `size` | number | ขนาดไฟล์สำรอง |
| `skipped` | array ของ `{"path": text, "why": text}` | ที่ข้ามไป |
| `changed` | array ของ text | ไฟล์ที่เปลี่ยนระหว่างสำรอง |
| `removed` | array ของ text | เฉพาะ `nightly`: ไฟล์สำรองกลางคืนเก่าที่ลบไป (เก็บ 7 คืน) |
| `ms` | number | มิลลิวินาที (เฉพาะ `backup` ไม่มีใน `before`) |

**`restore`**: `{"file", "before": <รายงานการสำรอง>, "files", "dirs", "links", "bytes", "ms"}`;
กับ `check`: `{"file", "made": text, "host": text, "files", "dirs", "links", "bytes", "ms"}` ไม่เขียนอะไร

**`update`**: `{"file", "version": text, "from": text, "files": number, "key": text (16 ตัว hex แรกของกุญแจ), "before": <รายงานการสำรอง>, "ms"}`;
กับ `check`: ไม่มี `before` ไม่เปลี่ยนอะไร หลังตอบ `phaid` เริ่มตัวเองใหม่ใน 1 วินาที (ตัวมันเองอาจเป็นไฟล์ใหม่)
client จึงต้องเชื่อมต่อใหม่ก่อนถามต่อ

### 5.2 คำสั่งใหม่ [ข้อเสนอ]

แต่ละคำสั่งผูกกับเรื่องใน blueprint ข้อ 3 ตามกติกา "Desktop ใช้ได้เต็มโดยไม่มี Server" ทุกคำสั่งข้างล่างเป็นของเสริม
Desktop ที่ไม่มี Server ไม่ต้องใช้สักตัว

| cmd | ทาง | args | data | ทำไม |
|---|---|---|---|---|
| `hello` | ทุกทาง (LAN: ก่อนจับคู่ก็ได้) | `client`: text (เช่น `"phai-display 0.1.0"`); `raw`: bool; `watch`: bool | `{"phaid", "protocol": 1, "edition": "server"\|"desktop", "hostname", "commands": [text...], "raw": bool, "paired": bool}` | ถามครั้งเดียวรู้ว่าอีกฝั่งทำอะไรได้ (ข้อ 8) |
| `pair` | LAN เท่านั้น ก่อนจับคู่ | `step`: text, `msg`: text (base64) | ข้อ 6.3 | blueprint ข้อ 3 ข้อ 2 |
| `unpair` | ทุกทาง (root/แอดมิน) | `peer`: text (ลายนิ้วมือกุญแจ) | `{}` | เอาเครื่องออกจากออฟฟิศ |
| `peers` | socket, HTTP | ไม่มี | `{"peers": [{"peer", "hostname", "edition", "paired_at", "last_seen", "status": <status ล่าสุดจาก report>}]}` | หน้าแอดมิน "ดูแลทุกเครื่อง" (ข้อ 7) |
| `office` | LAN | ไม่มี | `{"server": hostname, "apps": [{"name": text ไทย, "url": text, "icon": text}]}` | เมนูของ Desktop มีโปรแกรมของออฟฟิศขึ้นเอง (ข้อ 3) |
| `report` | LAN, จาก Desktop | `status`: object รูปเดียวกับ `status`; `last_backup`: text | `{}` | Server เห็นสภาพของ Desktop (ข้อ 7) |
| `watch` | socket, LAN | `events`: text คั่นด้วยช่องว่าง (ไม่มี = ทุกอย่าง) | `{}` แล้วตามด้วย event (ข้อ 3.3) | ไม่ต้องถามซ้ำ |
| `updates` | LAN | ไม่มี | `{"updates": [{"version", "edition", "size", "sha256"}]}` | Server แจกอัปเดตใน LAN (ข้อ 4) |
| `fetch` | LAN, `raw` | `version`: text, `edition`: text, `from`: number (ไบต์ที่เริ่ม) | `{"size", "raw": N}` ตามด้วย frame ดิบ N ชิ้น | รับชุดอัปเดต ต่อจากที่ขาดได้ |
| `put-backup` | LAN, `raw` | `name`: text, `size`: number, `sha256`: text | `{"file"}` | Desktop สำรองไป Server (ข้อ 5) request ตามด้วย frame ดิบ |

event ที่เสนอ: `tick`, `backup-done`, `update-ready` (`{"version"}`), `disk-low` (`{"path", "free_percent"}`),
`peer-joined`, `power` (`{"what": "restart"|"shutdown", "in_seconds"}`)

ยังไม่เสนอ: `install`, `power`, `disks` ทาง socket (วันนี้อยู่แค่ในหน้าเว็บ) จนกว่า "จัดการเซิร์ฟเวอร์" บน
phai-display ต้องใช้ (คำถาม Q6)

---

## 6. ยืนยันตัวตน

### 6.1 ในเครื่อง: uid 0 [มีแล้ว]

socket เป็น 0600 และ `phaid` ตรวจ `SO_PEERCRED` จึงคุยได้เฉพาะ root ไม่มี PIN ไม่มี token
`phai-display` วันนี้รันเป็น root (`/etc/phai/services/phai-display` ไม่มี `user`) จึงคุยได้

### 6.2 หน้าเว็บ: PIN แล้ว cookie [มีแล้ว]

- `phaid` สุ่ม PIN 6 หลักจาก `/dev/urandom` ตอนบูต เก็บที่ `/run/phai/pin` (root 0600) บูตใหม่ได้ PIN ใหม่
  `phaid` ที่เริ่มใหม่ในบูตเดิมใช้ PIN เดิม
- จอของเครื่องแสดง PIN กับ QR ของหน้าแอดมิน (เห็นจอ = อยู่ที่เครื่อง = เชื่อเท่าแป้นพิมพ์ของมัน)
- `POST /phai/login` ด้วย `pin=NNNNNN` ถูกได้ cookie `phai_session` (128 บิตสุ่ม, `HttpOnly`, `SameSite=Strict`,
  `Path=/phai/`, 8 ชั่วโมง) เก็บในหน่วยความจำของ `phaid` เท่านั้น
- ผิด: ทุกครั้งใช้ 1 วินาที ทีละครั้งทั้งเครื่อง ผิด 10 ครั้งติดปิด 10 นาที
- POST ที่ `Origin` เป็นโฮสต์อื่น: 403
- [ข้อเสนอ] `/phai/api/v1` (ข้อ 1.3) ใช้ cookie เดียวกันนี้

### 6.3 เครื่องในออฟฟิศ: จับคู่ด้วย PIN [ข้อเสนอ]

blueprint ข้อ 3 ข้อ 2: หน้าแอดมินของ Server แสดง PIN 6 หลัก หมดอายุใน 10 นาที พิมพ์ที่ Desktop ครั้งเดียว

ปัญหาที่ต้องแก้: PIN 6 หลักมีแค่ล้านค่า ถ้าเอา PIN ไปผสมกุญแจตรงๆ (เช่น Noise `psk`) คนที่ดักฟังได้
จะลองครบล้านค่าบนเครื่องตัวเองในเสี้ยววินาที ข้อเสนอจึงใช้ **PAKE**: ผู้ดักฟังไม่ได้อะไร ผู้ปลอมตัวได้เดาครั้งเดียว
ต่อการลองหนึ่งครั้ง

1. Desktop ทำ Noise XX กับ Server (ข้อ 1.2) ได้ช่องเข้ารหัส และกุญแจถาวรของกันและกัน แต่ยังไม่รู้ว่าเชื่อได้
2. ในช่องนั้น Desktop ส่ง `pair` สองรอบ ตาม **SPAKE2 (RFC 9382) บน edwards25519** ใช้ PIN เป็นรหัสผ่าน
   และใส่ `handshake hash` ของ Noise ใน transcript (ข้อ 3.3 ของ RFC) ผลคือทั้งสองฝั่งยืนยันว่าเห็น PIN เดียวกัน
   **และ** handshake เดียวกัน (ไม่มีใครอยู่ตรงกลาง)
   - `{"cmd":"pair","args":{"step":"spake","msg":"<pA base64>"}}` → `{"msg":"<pB base64>","confirm":"<cB base64>"}`
   - `{"cmd":"pair","args":{"step":"confirm","msg":"<cA base64>"}}` → `{"peer": "<ลายนิ้วมือของ Desktop>", "server": "<ของ Server>"}`
3. ผ่านแล้ว ทั้งสองฝั่งจดกุญแจถาวรของอีกฝั่ง: Server ที่ `/etc/phai/link/peers/<ลายนิ้วมือ>`,
   Desktop ที่ `/etc/phai/link/servers/<ลายนิ้วมือ>` ครั้งต่อไปแค่ Noise XX แล้วตรวจกุญแจกับไฟล์ ไม่มี PIN อีก
4. PIN ของการจับคู่**ไม่ใช่ PIN ของหน้าเว็บ**: สุ่มใหม่เมื่อแอดมินกด "เพิ่มเครื่อง" ใช้ได้ครั้งเดียว 10 นาที
   ผิด 3 ครั้งยกเลิก PIN นั้น
5. ลายนิ้วมือ = 16 ตัว hex แรกของ SHA-256 ของกุญแจถาวร (แบบเดียวกับ `key` ของ `update`)

### 6.4 token ของโปรแกรม [ข้อเสนอ]

โปรแกรมบนเครื่องอื่นที่ไม่ใช่ Phai (สคริปต์, แอปมือถือ) และไม่ทำ Noise: แอดมินออก token ในหน้าแอดมิน
(128 บิตสุ่ม เห็นครั้งเดียว เก็บแค่ SHA-256) ใช้กับ `Authorization: Bearer` ทาง HTTPS เท่านั้น (ทาง HTTP ธรรมดาไม่รับ)
token มีชื่อและสิทธิ์ (ข้อ 6.5) ลบได้

### 6.5 ใครทำอะไรได้ [ข้อเสนอ]

| คำสั่ง | root ใน socket | แอดมิน (cookie / token admin) | Desktop ที่จับคู่ | token อ่านอย่างเดียว | ยังไม่ยืนยัน |
|---|---|---|---|---|---|
| `ping`, `version`, `hello` | ได้ | ได้ | ได้ | ได้ | ได้ |
| `status` | ได้ | ได้ | ได้ | ได้ | - |
| `backup`, `restore`, `update`, `peers`, `unpair` | ได้ | ได้ | - | - | - |
| `office`, `report`, `updates`, `fetch`, `put-backup`, `watch` | ได้ | ได้ | ได้ | `watch` | - |
| `pair` | - | - | - | - | LAN เท่านั้น |

ไม่มีสิทธิ์: `unauthorized` (ยังไม่ยืนยัน) หรือ `forbidden` (ยืนยันแล้วแต่ไม่ใช่ของเขา)

---

## 7. หากันเจอ: mDNS และ DNS-SD

### 7.1 สิ่งที่ Server ประกาศ [มีแล้ว]

`phaid` ตอบ mDNS (RFC 6762) ที่ `224.0.0.251` UDP 5353 และ DNS-SD (RFC 6763) รูปข้อความตาม RFC 1035
ปิดได้ด้วย `phaid --no-mdns` หรือไฟล์ `/etc/phai/no-mdns`

| ชื่อ | ชนิด | ข้อมูล | TTL |
|---|---|---|---|
| `<host>.local` | A (cache-flush) | ที่อยู่ IPv4 ของทุก interface | 120 |
| `_services._dns-sd._udp.local` | PTR | `_http._tcp.local`, `_phai._tcp.local` | 4500 |
| `_http._tcp.local` | PTR | `Phai Server <host>._http._tcp.local` | 4500 |
| `_phai._tcp.local` | PTR | `Phai Server <host>._phai._tcp.local` | 4500 |
| `Phai Server <host>._http._tcp.local` | SRV | priority 0, weight 0, port 80, `<host>.local` | 120 |
|  | TXT | `path=/phai/` | 4500 |
| `Phai Server <host>._phai._tcp.local` | SRV | priority 0, weight 0, port 80, `<host>.local` | 120 |
|  | TXT | `path=/phai/`, `version=<phaid>`, `edition=server` | 4500 |

- ชื่อ instance เป็น UTF-8 ที่คนอ่าน (RFC 6763 4.1.1) ช่องว่างอยู่ในป้ายชื่อได้
- คำถาม PTR ได้ SRV, TXT และ A เป็น additional (RFC 6763 12)
- `phai find` ค้น `_phai._tcp` 2 วินาที แล้วแสดงเครื่องที่ตอบ
- วันนี้ IPv4 เท่านั้น และ Desktop ไม่ประกาศตัว

### 7.2 ที่เสนอเพิ่ม [ข้อเสนอ]

- **`_phai-link._tcp`** (ชื่อ 9 ตัว ไม่เกิน 15 ตาม RFC 6763 7.2): SRV ชี้ port ของข้อ 1.2,
  TXT `v=1`, `edition=server`, `key=<ลายนิ้วมือ>` Desktop ที่จับคู่แล้ว**ต้องตรวจ `key` กับไฟล์ที่จดไว้**
  และตรวจซ้ำใน Noise เสมอ (mDNS ปลอมได้ ใช้แค่เพื่อหาที่อยู่ ไม่ใช่เพื่อเชื่อ)
- `_phai._tcp` คงเดิม (หน้าเว็บ) เพิ่มแค่ TXT `api=/phai/api/v1` เมื่อข้อ 1.3 มีจริง
- Phai Desktop ประกาศ `_phai._tcp` ของตัวเองด้วย `edition=desktop` โดยไม่มี `path` (ไม่มีหน้าแอดมิน)
  เพื่อให้หน้า "ดูแลทุกเครื่อง" เห็นเครื่องที่ยังไม่จับคู่
- client ต้องข้าม TXT key ที่ไม่รู้จัก

---

## 8. เวอร์ชัน

[มีแล้ว] request และ reply มี `v` = 1 ทุกข้อ server ปฏิเสธ `v` อื่นด้วย `bad-request`

กติกา (ipc.md ข้อ 5 ขยายให้ชัด) **ไม่ขึ้น `v`** เมื่อ:
- เพิ่มคำสั่งใหม่ (client เก่าไม่เคยส่ง; server เก่าตอบ `unknown-command`)
- เพิ่มอาร์กิวเมนต์ที่**ไม่บังคับ**ให้คำสั่งเดิม (server เก่าตอบ `bad-args` client รู้ทันที)
- เพิ่ม field ใน `data` (client ต้องข้าม field ที่ไม่รู้จัก ข้อ 3.2)
- เพิ่มรหัส error (client ถือรหัสที่ไม่รู้จักเป็น `failed` ข้อ 4.2)
- เพิ่ม event (client ที่ `watch` ข้าม event ที่ไม่รู้จัก)

**ขึ้น `v` เป็น 2** เมื่อ: เปลี่ยนความหมายหรือชนิดของ field เดิม, ลบคำสั่ง, ทำให้อาร์กิวเมนต์เดิมบังคับ,
เปลี่ยนรูป frame (ข้อ 2.3 ไม่นับ เพราะเปิดผ่าน `hello` เท่านั้น)

[ข้อเสนอ] วิธีที่ client รู้ว่า server ทำอะไรได้: ส่ง `hello` ก่อน แล้วดู `commands` ถ้าได้ `unknown-command`
แปลว่า server รุ่นก่อน `hello` ให้ถือว่ามีแค่ 6 คำสั่งของข้อ 5.1 เมื่อถึงวันที่มี `v` 2 server ตอบได้สองเวอร์ชัน
ช่วงหนึ่ง และ `hello` บอก `"protocols": [1, 2]`

---

## 9. ตัวอย่างบนสาย

ตัวอย่างทุกข้อเป็นไบต์จริงที่ `phai-ipc` เขียน (JSON ไม่มีช่องว่าง ลำดับ field ตามนี้)

**ping** (37 ไบต์ = `0x25`):

```
client → server
00 00 00 25  7b 22 76 22 3a 31 2c 22 69 64 22 3a 31 2c 22 63
             6d 64 22 3a 22 70 69 6e 67 22 2c 22 61 72 67 73
             22 3a 7b 7d 7d
             {"v":1,"id":1,"cmd":"ping","args":{}}

server → client (34 ไบต์ = 0x22)
00 00 00 22  {"v":1,"id":1,"ok":true,"data":{}}
```

**version** (40 ไบต์ = `0x28`, คำตอบ 62 ไบต์ = `0x3e`):

```
00 00 00 28  {"v":1,"id":2,"cmd":"version","args":{}}
00 00 00 3e  {"v":1,"id":2,"ok":true,"data":{"phaid":"0.1.0","protocol":1}}
```

**คำสั่งที่ไม่มี** (39 ไบต์ = `0x27`, คำตอบ 94 ไบต์ = `0x5e`):

```
00 00 00 27  {"v":1,"id":3,"cmd":"reboot","args":{}}
00 00 00 5e  {"v":1,"id":3,"ok":false,"error":{"code":"unknown-command","message":"no command \"reboot\""}}
```

**request ผิดแบบต่างๆ** (body เท่านั้น):

| request | reply |
|---|---|
| `not json` | `{"v":1,"id":null,"ok":false,"error":{"code":"bad-json",...}}` |
| `{"v":2,"id":1,"cmd":"ping"}` | `id` 1, `bad-request` |
| `{"v":1,"cmd":"ping"}` | `id` null, `bad-request` |
| `{"v":1,"id":1,"cmd":"ping","colour":"red"}` | `id` 1, `bad-request` |
| `{"v":1,"id":5,"cmd":"status","args":{"all":true}}` | `id` 5, `bad-args` |
| `{"v":1,"id":5,"cmd":"restore","args":{}}` | `id` 5, `bad-args` (ไม่มี `file`) |
| `{"v":1,"id":5,"cmd":"backup","args":{"to":1}}` | `id` 5, `bad-args` (ชนิดผิด) |
| ความยาว `00 10 00 01` (1 MiB + 1) | `id` null, `bad-frame` แล้วปิด |

**status**:

```json
{"v":1,"id":4,"ok":true,"data":{"hostname":"phai","os":{"name":"Phai Server 0.1.0","id":"phai","version":"0.1.0"},"uptime_seconds":754,"memory":{"total_kib":2030000,"available_kib":1950000,"used_kib":80000,"used_percent":4},"load":[0.01,0.03,0],"phaid":{"version":"0.1.0","pid":1234,"rss_kib":1100}}}
```

**[ข้อเสนอ] HTTP**:

```
POST /phai/api/v1 HTTP/1.1
Host: phai.local
Cookie: phai_session=3f9c...
Content-Type: application/json
Content-Length: 37

{"v":1,"id":1,"cmd":"ping","args":{}}

HTTP/1.1 200 OK
Content-Type: application/json; charset=utf-8
Content-Length: 34

{"v":1,"id":1,"ok":true,"data":{}}
```

**[ข้อเสนอ] hello แล้ว watch**:

```
→ {"v":1,"id":1,"cmd":"hello","args":{"client":"phai-display 0.1.0","raw":false,"watch":true}}
← {"v":1,"id":1,"ok":true,"data":{"phaid":"0.2.0","protocol":1,"edition":"server","hostname":"phai","commands":["ping","version","status",...],"raw":false,"paired":true}}
→ {"v":1,"id":2,"cmd":"watch","args":{"events":"backup-done update-ready"}}
← {"v":1,"id":2,"ok":true,"data":{}}
← {"v":1,"event":"tick","data":{}}
← {"v":1,"event":"backup-done","data":{"file":"/var/backups/phai/phai-backup-phai-20261206-020000-nightly.tar","ms":1300}}
```

---

## 10. ทดสอบว่าทำตามสเปก

ให้คนเขียน server และคนเขียน client ตรวจตัวเองได้โดยไม่ต้องมีอีกฝั่ง

**server ต้องผ่าน** (เทียบกับ `crates/phai-ipc` และ `crates/phaid` ที่ทำอยู่แล้ว):
1. ทุกแถวของตารางในข้อ 9 ได้คำตอบตรง `code` และ `id`
2. frame มาทีละไบต์ และสอง frame มาในการอ่านครั้งเดียว ได้คำตอบเหมือนกัน
3. ความยาว 1 048 576 พอดีรอ body; 1 048 577 ได้ `bad-frame` ทันทีแล้วปิด
4. body ที่ไม่ใช่ UTF-8 (`ff fe`) ได้ `bad-frame`
5. หลัง `bad-json` การเชื่อมต่อเดิมยังตอบ `ping` ได้
6. เงียบ 5 วินาทีแล้วถูกปิด
7. (socket) ผู้ใช้ที่ไม่ใช่ root เชื่อมต่อไม่ได้ (บน Alpine)
8. `backup` สองงานพร้อมกัน งานที่สองได้ `busy` ระหว่างนั้น `status` ยังตอบ

**client ต้องผ่าน**:
1. reply ที่มี field เกินใน `data` อ่านได้
2. reply ที่ `code` ไม่รู้จัก (`"code":"zzz"`) ถือเป็น `failed`
3. reply ที่ `id` ไม่ตรงถือเป็นการเชื่อมต่อเสีย
4. ปิดกลาง frame ถือว่าไม่ได้คำตอบ ไม่ใช่ reply ว่าง
5. (เมื่อมี `watch`) event มาระหว่างรอ reply ยังจับคู่ reply ถูก

ข้อเสนอ: เก็บตัวอย่างในข้อ 9 เป็นไฟล์ไบต์ที่ `crates/phai-ipc/tests/wire/` (คู่ `NAME.in` / `NAME.out`)
ให้ทั้ง `phai-ipc` และ server หรือ client ที่เขียนใหม่ทดสอบกับไฟล์ชุดเดียวกัน

---

## 11. คำถามที่รอเจ้านาย

ผมเลือกไว้ให้แล้วในแต่ละข้อ ถ้าเจ้านายไม่แก้ จะทำตามที่เลือก

- **Q1. ขอบเขต** หน้านี้ตีความ "server และ client" ว่าเป็น `phaid` กับทุกอย่างที่ถามมัน (ในเครื่อง, หน้าเว็บ, Desktop ใน LAN)
  ถ้าเจ้านายหมายถึงอย่างอื่น เช่น Phai Desk หรือ Phai AI กับ client ของมัน บอกได้ หน้านี้จะเป็นฐานให้ตัวนั้น
- **Q2. ทางใน LAN: Noise (`phai-link`) หรือ TLS 1.3** เลือก Noise ตาม blueprint ข้อ 2.2 วันนี้ `phai-tls` มีแล้ว
  (ร7) จึงทำ TLS 1.3 + ใบรับรองของเครื่องได้เหมือนกัน แต่การจับคู่ด้วย PIN ผูกกับกุญแจ Noise ได้ตรงกว่า
- **Q3. จับคู่ด้วย SPAKE2 หรือเทียบเลขบนสองจอ** เลือก SPAKE2 (RFC 9382) ตาม blueprint ที่ให้พิมพ์ PIN ที่ Desktop
  ทางที่ง่ายกว่าคือหลัง Noise XX ทั้งสองจอแสดงเลข 6 หลักจาก handshake hash ให้คนดูว่าตรงกัน (แบบ Bluetooth)
  ไม่ต้องเขียน SPAKE2 แต่คนต้องเห็นทั้งสองจอพร้อมกัน
- **Q4. port 7385** เลือกเลขนี้เพราะไม่ชนกับบริการที่ Server ใช้ (ยังไม่ได้ตรวจกับทะเบียน IANA ตรวจก่อนใช้จริง)
  client อ่านจาก SRV อยู่แล้ว เลขจึงเปลี่ยนได้ไม่กระทบ
- **Q5. คำสั่งที่ใช้เวลานานทาง HTTP** เลือกให้ค้างคำตอบไว้จนเสร็จ (ง่าย ตรงกับ socket) ทางอื่นคือตอบทันทีพร้อมเลขงาน
  แล้วถาม `job` ซ้ำ ซึ่งต้องเพิ่มคำสั่ง
- **Q6. `install`, `power`, `disks` ทาง socket** วันนี้มีแค่ในหน้าเว็บ "จัดการเซิร์ฟเวอร์" บน phai-display (decision 42)
  ทำ "ผ่าน `phaid` เหมือนหน้าเว็บ" จึงน่าจะต้องใช้ เสนอเพิ่มเมื่อหน้านั้นต้องการจริง พร้อมเขียนสเปกตรงนี้ก่อน
- **Q7. ผู้ใช้ที่ไม่ใช่ root** เลือกคงไว้ว่าคุยกับ socket ไม่ได้เลย ถ้าวันหน้าโปรแกรมของผู้ใช้บน Desktop (หน้าตั้งค่า)
  ต้องอ่าน `status` เสนอ socket ที่สอง `/run/phaid-user.sock` (0666) ที่ตอบแค่ `ping`, `version`, `status`
  แทนการเปิด socket หลัก
- **Q8. ชื่อ** เรียกภาษานี้ว่า "ภาษาของ phaid" ต่อไป หรือตั้งชื่อ เช่น "phai-ipc" ทุกทาง เสนอใช้ชื่อ `phai-ipc` ต่อ
  เพราะ crate ชื่อนี้อยู่แล้ว

## 12. ที่มา

- [ipc.md](ipc.md) ภาษาเดิมของ socket, [admin.md](admin.md) หน้าเว็บและ PIN, [blueprint.md](blueprint.md) ข้อ 2.2 และข้อ 3,
  [editions.md](editions.md)
- RFC 8259 (JSON), RFC 9110/9112 (HTTP), RFC 6762 (mDNS), RFC 6763 (DNS-SD), RFC 1035 (DNS),
  Noise Protocol Framework rev. 34, RFC 9382 (SPAKE2), RFC 7748 (X25519), RFC 8439 (ChaCha20-Poly1305)
- พบระหว่างเขียน: `backup` รับ `nightly` (bool) และคืน `removed` ในโค้ด แต่ ipc.md ข้อ 5 ยังไม่เขียน
  แก้ ipc.md ให้ตรงโค้ดแล้วในคราวเดียวกัน
