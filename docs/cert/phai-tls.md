# ใบรับรอง: phai-tls

ชุดทดสอบ: `crates/phai-tls/tests/rfc8446.rs` (10 test ผ่าน, 2026-12-15) ผ่านการเชื่อมต่อ TCP จริงบน loopback
รัน: `cargo test -p phai-tls --test rfc8446` · test เดิมในตัว crate: ตารางกุญแจตาม RFC 8448, ALPN, KeyUpdate, ใบรับรอง

## 1. มาตรฐาน: RFC 8446 (TLS 1.3) และที่ใช้ร่วม

| ข้อ | RFC บอก | ไผ่ทำ | test |
|---|---|---|---|
| 4, 5 | handshake ครบแล้วส่งข้อมูลทั้งสองทาง | ได้ | `s4_handshake_and_application_data_both_ways` |
| 4.1.4 | ไม่มี key share ที่เซิร์ฟเวอร์รับ: ส่ง HelloRetryRequest (ServerHello ที่ random เป็นค่าพิเศษ) | ส่ง | `s4_1_4_..._hello_retry_request` |
| 4.2.1 | ไม่มี supported_versions (TLS 1.2) และไม่ทำ 1.2: MUST abort ด้วย protocol_version | alert 70 | `s4_2_1_..._protocol_version` |
| 4.2.8.2 | กุญแจ P-256 ต้องอยู่บนเส้นโค้ง MUST ตรวจ | alert 47 | `s4_2_8_2_..._illegal_parameter` |
| 7.4.2 | X25519 ได้ผลเป็นศูนย์ทั้งหมด: MUST abort | alert 47 | `s7_4_2_..._illegal_parameter` |
| 4.4.2 | ใบรับรองจาก root ที่ไม่ไว้ใจ | ฝั่งขอปฏิเสธ | `s4_4_2_..._untrusted_root_...` |
| RFC 6125 | ชื่อในใบไม่ตรงกับเครื่องที่ต่อ | ฝั่งขอปฏิเสธ | `rfc6125_...another_name_...` |
| RFC 7301 3.2 | ALPN: เซิร์ฟเวอร์เลือกจากรายการของฝั่งขอ ตามลำดับของตัวเอง | เลือก http/1.1 จาก [h2, http/1.1] | `rfc7301_...` |
| 5.1, 5.2 | record ยาวเกิน 2^14 + 256 | ยุติ (ยังไม่ได้ตรวจว่าส่ง alert 22) | `s5_1_a_record_over_the_limit_...` |
| 5 | ข้อมูลขยะ hello ที่ขาด record ชนิดผิด | ยุติด้วย error ไม่ค้าง | `s5_garbage_and_truncated_...` |
| 7.1 | ตารางกุญแจ | ตรงกับ RFC 8448 | test ในตัว crate `key_schedule_rfc8448` |

ยังไม่อยู่ในตาราง: 4.2.10 early data (ไม่ทำ), 4.4.3 CertificateVerify ที่ผิด, 4.4.4 Finished ที่ผิด (ต้องมีฝั่งขอที่ส่งค่าผิดเอง),
6 alert ทุกตัวตามตาราง, ตั๋ว (4.6.1) และ PSK, ฝั่งขอเมื่อเซิร์ฟเวอร์ส่งของผิด, ไม่มี TLS 1.2

## 2. เวลาคงที่

ลายเซ็น ECDSA P-256 ของเซิร์ฟเวอร์ "in constant time" ตามที่โค้ดเขียนไว้ (phai-crypto p256) ยังไม่มี test จับเวลา
การเทียบ Finished และ AEAD tag ยังไม่ได้ตรวจ: **ยังไม่ผ่าน**

## 3. ขีดจำกัด

| เพดาน | ค่า | test |
|---|---|---|
| ความยาว record | 2^14 + 256 | `s5_1_a_record_over_the_limit_...` |

ยังไม่มี: ขนาดข้อความ handshake รวม, จำนวนใบในสาย, เวลาของ handshake (อยู่ที่เซิร์ฟเวอร์ที่ใช้)

## 4. fuzz

ยังไม่มี
