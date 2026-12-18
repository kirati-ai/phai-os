# ใบรับรอง: phai-tls

phai-tls มีฝั่งขอเดียว (2026-12-18): handshake ของ `Tls` (`lib.rs`, `handshake_ask`) พูด TLS 1.3 และ 1.2 (`tls12`) ด้วย record layer เดียว
(`Keys` ของ 1.3 และ 1.2) ทางเข้ามีสองชื่อแต่เป็นเครื่องเดียวกัน: `phai_tls::connect` (`client/`: `Config` และ `Stream` ที่ PHS และ Phai Browser ใช้
ค่าเริ่มต้นเสนอ 1.3 และ 1.2 ใน hello เดียว ตรวจการเพิกถอน) และ `Tls::connect*` (1.3 อย่างเดียว ตั๋ว ใบรับรองของเครื่อง; ทางของเมลและ Phai Server)
ใบรับรองอ่านด้วยตัวอ่านเดียว (`cert.rs`) ลายเซ็นของแต่ละ scheme ตรวจที่เดียว (`signature_alg` + `cert::verify`) ฝั่งตอบ `Tls::accept`
(`server.rs`, TLS 1.3) ใช้ record layer เดียวกัน

ชุดทดสอบ (`cargo test -p phai-tls`, 2026-12-18: lib 57, connect_api 3, rfc8446 10, rfc5246 22, fuzz 6 ผ่านทั้งหมด):

## ผลดิบ (README.md: "ผ่าน" ต้องมีไฟล์ดิบของรอบที่นับ)

| ตัวเลขในใบนี้ | ไฟล์ดิบ |
|---|---|
| lib 57 ผ่าน (รวม RFC 8448 ส่วน 3-7 และการเพิกถอนนอก handshake) | [phai-tls-lib-2026-12-18.txt](phai-tls-lib-2026-12-18.txt) |
| connect_api 3 ผ่าน | [phai-tls-connect_api-2026-12-18.txt](phai-tls-connect_api-2026-12-18.txt) |
| RFC 8446 10 ผ่าน, RFC 5246 22 ผ่าน | [phai-tls-rfc8446-2026-12-18.txt](phai-tls-rfc8446-2026-12-18.txt), [phai-tls-rfc5246-2026-12-18.txt](phai-tls-rfc5246-2026-12-18.txt) |
| fuzz 6 เป้า ค่าเริ่มต้น (5,000 / 1,000 / 250 input) | [phai-tls-fuzz-2026-12-18.txt](phai-tls-fuzz-2026-12-18.txt) |
| fuzz 20,000 รอบต่อเป้าบนโค้ดหลังรวม (473af2e, เครื่องว่างหลัง restart): 6 เป้าไม่ panic, ClientHello 400,000 input ช้าสุด 0.83 ms, accept 80,000 ช้าสุด 7.3 ms, x509/CRL/OCSP 80,000 ช้าสุด 23.0 ms, connect 1.3 ช้าสุด 24.7 ms (933 handshake ผ่านครบ), 1.3 คีย์ถูก 21.7 ms (946), 1.2 ช้าสุด 40.3 ms (727) | [phai-tls-fuzz-2026-12-18-2.txt](phai-tls-fuzz-2026-12-18-2.txt) |
| เว็บจริง และ badssl.com (ตามส่วน 1.2) | [phai-tls-sites-2026-12-17.txt](phai-tls-sites-2026-12-17.txt), [phai-tls-sites-2026-12-18.txt](phai-tls-sites-2026-12-18.txt) |
| ClientHello แบบเบราว์เซอร์ badssl 22/22 (ส่วน 1.4) | [phai-tls-sites-browser-hello-2026-12-18.txt](phai-tls-sites-browser-hello-2026-12-18.txt) |
| หลังย้ายการเพิกถอน: 12/13 ตอบ ต่อซ้ำ 10 badssl 21/23 (ส่วน 1.5) | [phai-tls-sites-2026-12-18-2.txt](phai-tls-sites-2026-12-18-2.txt) |
| ฝั่งตอบกับ OpenSSL และ Schannel 15/15 (ส่วน 1.3) | [phai-tls-clients-2026-12-18.txt](phai-tls-clients-2026-12-18.txt) |
| ความเร็วเทียบ rustls ก่อนและหลัง (ส่วน 1.5) | [phai-tls-speed-2026-12-18-before.txt](phai-tls-speed-2026-12-18-before.txt), [phai-tls-speed-2026-12-18.txt](phai-tls-speed-2026-12-18.txt) |
| เวลาคงที่ของ Finished และ padding (0.97 เท่า) | [phai-crypto-ct-2026-12-18.txt](phai-crypto-ct-2026-12-18.txt) |

| ไฟล์ | อะไร |
|---|---|
| `src/rfc8448tests.rs` | RFC 8448 ส่วน 3-7 เล่นซ้ำทุกค่า (ข้างล่าง 1.0) และกติกาของ record (5, 5.4) บนกุญแจของ RFC |
| `src/client/tests.rs` | record ของ RFC 8448 ผ่าน record layer เดียว (ที่ `Stream` หุ้ม), record ที่ไม่เข้ารหัสหลังเปลี่ยนกุญแจ, OCSP และ CRL, scheme คู่กับกุญแจ |
| `tests/rfc8446.rs` | TLS 1.3 ข้อต่อข้อ บน TCP loopback |
| `tests/rfc5246.rs` | TLS 1.2 ฝั่งขอ ข้อต่อข้อ กับเซิร์ฟเวอร์ 1.2 ที่เขียนใน test จาก RFC และบิดทีละข้อ |
| `tests/fuzz.rs` | fuzz (ส่วนที่ 4) และเพดาน |
| `examples/tls-sites.rs` | เว็บจริง (ส่วนที่ 1.2) |
| `examples/tls-serve.rs`, `tools/serve-clients.sh` | ฝั่งตอบกับ OpenSSL และ Schannel ของ Windows (ส่วนที่ 1.3) |

## 1.0 ค่าทดสอบของสเปก: RFC 8448 (Example Handshake Traces for TLS 1.3)

`testdata/rfc8448.txt` คือทุกค่าที่มีชื่อใน RFC 8448 (538 ค่า ทุกค่ายาวตรงตามที่ RFC บอก) ที่ `tools/rfc8448.py` แยกออกจาก
https://www.rfc-editor.org/rfc/rfc8448.txt (SHA-256 6564d137…7fba, โหลด 2026-12-17) test เล่นทุก record ตามลำดับ: เปิดด้วยกุญแจ
ที่ phai-tls คำนวณเอง (`Keys` ของ lib.rs) แล้วปิดกลับต้องได้ไบต์เดิมของ RFC, transcript โตตามข้อความ, ทุกค่าของตารางกุญแจเทียบกับ RFC

| ส่วน | อะไร | test |
|---|---|---|
| 3 | handshake เต็ม: X25519 สองทาง, early/handshake/master secret, c/s hs traffic, กุญแจและ IV ทุกชุด, EncryptedExtensions ถึง Finished ใน record เดียว, ใบรับรอง RSA (ตัวอ่านเดียว `cert.rs`), CertificateVerify (RSA-PSS) ถูก และผิดเมื่อ transcript เปลี่ยน, Finished ทั้งสองฝั่ง, c/s ap traffic, exporter, resumption master, PSK ของตั๋ว, NewSessionTicket ข้อมูล และ alert | `rfc8448_3_a_full_handshake_replayed` |
| 4 | resumption: PSK ของส่วน 3 = IKM ของส่วน 4, binder ที่ `binder_patch` เขียนลง ClientHello ตรงกับ RFC, กุญแจ 0-RTT, EndOfEarlyData | `rfc8448_4_...` |
| 5 | HelloRetryRequest ไป P-256: message_hash แทน ClientHello แรก (4.4.1), ECDH P-256 สองทาง | `rfc8448_5_...` |
| 6 | ฝั่งขอพิสูจน์ตัวด้วยใบรับรอง: CertificateRequest, Certificate และ CertificateVerify ของฝั่งขอ | `rfc8448_6_...` |
| 7 | middlebox compatibility: session id, change_cipher_spec | `rfc8448_7_...` |
| 3 ผ่าน record layer เดียว | อ่าน record ของเซิร์ฟเวอร์ และเขียน Finished, ข้อมูล, close_notify ได้ไบต์ของ RFC | `rfc8448_3_records_through_the_asking_sides_stream` |

## 1. มาตรฐาน: RFC 8446 (TLS 1.3) และที่ใช้ร่วม

| ข้อ | RFC บอก | ไผ่ทำ | test |
|---|---|---|---|
| 4, 5 | handshake ครบแล้วส่งข้อมูลทั้งสองทาง | ได้ | `s4_handshake_and_application_data_both_ways` |
| 4.1.4 | ไม่มี key share ที่เซิร์ฟเวอร์รับ: ส่ง HelloRetryRequest | ส่ง | `s4_1_4_..._hello_retry_request` |
| 4.2.1 | ฝั่งเซิร์ฟเวอร์: ไม่มี supported_versions และไม่ทำ 1.2: MUST abort ด้วย protocol_version | alert 70 | `s4_2_1_..._protocol_version` |
| 4.2.8.2 | กุญแจ P-256 ต้องอยู่บนเส้นโค้ง | alert 47 | `s4_2_8_2_..._illegal_parameter` |
| 7.4.2 | X25519 ได้ผลเป็นศูนย์: MUST abort | alert 47 | `s7_4_2_..._illegal_parameter` |
| 4.4.2 | ใบรับรองจาก root ที่ไม่ไว้ใจ | ฝั่งขอปฏิเสธ | `s4_4_2_..._untrusted_root_...` |
| 4.4.3 | CertificateVerify ที่ผิด | ปฏิเสธ | `rfc8448_*` (ลายเซ็นบน transcript อื่นไม่ผ่าน), fuzz |
| 4.4.4 | Finished ที่ผิด (ผิดหนึ่งบิต) | ปฏิเสธ, เทียบแบบเวลาคงที่ | `rfc8448_*`, `compares_and_padding_take_the_same_steps` |
| RFC 6125 | ชื่อในใบไม่ตรงกับเครื่องที่ต่อ | ฝั่งขอปฏิเสธ | `rfc6125_...another_name_...`, badssl.com `wrong.host` |
| RFC 7301 3.1, 3.2 | ALPN: ชื่อเดียว ไม่ว่าง เป็นชื่อที่ฝั่งขอเสนอ | ตรวจทั้งหมด (`alpn_answer`, 1.3 และ 1.2) | `rfc7301_...` ทั้งสองไฟล์, `alpn_and_key_update_...` |
| 4.2 | ส่วนขยายซ้ำ; ส่วนขยายที่ ServerHello หรือ HelloRetryRequest ห้ามมี (เช่น ALPN ใน ServerHello); ส่วนขยายของ ServerHello, Certificate หรือฝั่งขอใน EncryptedExtensions | ยุติ (2026-12-18: เดิม `Tls` ไม่ตรวจข้อใดเลย) | `a_hello_retry_request`, `alpn_and_key_update_...` |
| 4.1.3 | ServerHello ต้องส่ง legacy_session_id ของฝั่งขอกลับ | ยุติเมื่อไม่ตรง (2026-12-18: เดิม `Tls` ไม่ตรวจ) | `a_hello_retry_request` |
| 4.2.3 | ecdsa_secp256r1_sha256 ใช้ได้กับกุญแจ P-256 เท่านั้น, secp384r1 กับ P-384 | ตรวจ (2026-12-17) | `rfc8446_4_2_3_a_scheme_goes_with_its_key` |
| 4.6.3 | KeyUpdate update_requested: ต้องส่ง KeyUpdate ของตัวเองกลับ | ฝั่งตอบส่งกลับ (OpenSSL เห็น) | ส่วนที่ 1.3 |
| 5 | หลังเปลี่ยนกุญแจ ทุก record ต้องเข้ารหัส | ปฏิเสธ record ที่ไม่เข้ารหัส (แก้ 2026-12-17) | `rfc8446_5_an_unprotected_record_...` |
| 5, D.4 | change_cipher_spec คือไบต์ 1 เท่านั้น | ปฏิเสธค่าอื่น | `rfc8446_5_...` |
| 5.1, 5.2 | record ยาวเกิน 2^14 + 256 | ยุติ | `s5_1_a_record_over_the_limit_...` |
| 5.4 | padding ยาวเท่าไรก็ได้ ชนิดคือไบต์สุดท้ายที่ไม่ใช่ศูนย์; ศูนย์ทั้งก้อนผิด | ได้ หาด้วยขั้นตอนเท่ากันทุกความยาว | `rfc8446_5_4_padding_...` |
| 5 | ข้อมูลขยะ hello ที่ขาด record ชนิดผิด | ยุติด้วย error ไม่ค้าง | `s5_garbage_and_truncated_...`, fuzz |
| 7.1 | ตารางกุญแจ | ตรงกับ RFC 8448 ทุกค่า | 1.0 ข้างบน |

ยังไม่อยู่ในตาราง: 4.2.10 early data ฝั่งส่ง (ไม่ทำ), 6 ชื่อ alert ที่ส่งกลับในทุกกรณี (phai-tls ยุติด้วย error ของตัวเอง ไม่ได้ส่ง alert
ทุกตัวตามตาราง); ฝั่งเซิร์ฟเวอร์ไม่มี TLS 1.2 (ไม่ทำ, security.md ช่อง 7)

## 1.1 มาตรฐาน: RFC 5246 (TLS 1.2) ฝั่งขอเท่านั้น (`tests/rfc5246.rs`, 21 test ผ่าน)

ฝั่งขอพูด 1.2 กับเซิร์ฟเวอร์ที่ยังไม่มี 1.3 (โค้ดที่ยกมาจาก phai-phs ย้ายเข้า `Tls::tls12` วันที่ 2026-12-18 ทั้ง 21 test ผ่านเหมือนเดิม) เซิร์ฟเวอร์ใน test เขียนจาก RFC
(ECDHE_ECDSA, AES-GCM, ChaCha20-Poly1305, EMS) บน TCP loopback แต่ละ test บิดหนึ่งข้อ

| ข้อ | RFC บอก | ไผ่ทำ | test |
|---|---|---|---|
| 5, 7.3, 7.4 | handshake ครบและข้อมูลสองทาง: PRF บน HMAC, ServerHello ถึง Finished | ได้ ทั้ง AES-128-GCM/SHA-256, AES-256-GCM/SHA-384, ChaCha20 กับ X25519 | `rfc5246_7_3_...`, `rfc5289_...`, `rfc7905_...` |
| 6.2.3.3 | record แบบ AEAD: เลขลำดับและหัว record ใน AAD, nonce ตาม RFC 5288 / 7905 | ได้; record ที่ถูกแก้ = bad_record_mac | `rfc5246_6_2_3_3_...` |
| 7.4.1.2 | hello เสนอเฉพาะ ECDHE กับ AEAD พร้อม ec_point_formats, EMS, renegotiation_info | ได้ | `rfc5246_7_4_1_2_...` |
| 7.4.1.3 | ชุดรหัสที่ไม่ได้เสนอ (RSA key transport, CBC, ชุดของ 1.3) | ยุติ | `rfc5246_7_4_1_3_...` |
| 7.4.1.4 | ส่วนขยายที่ไม่ได้ขอ หรือซ้ำ | ยุติ (unsupported_extension; แก้ 2026-12-17) | `rfc5246_7_4_1_4_...` สองตัว |
| 7.4.3 | ลายเซ็นบนส่วนแบ่ง ECDHE ผิด; ServerKeyExchange มาก่อนใบรับรอง หรือไม่มีใบรับรอง | ปฏิเสธ | `rfc5246_7_4_3_...` สองตัว |
| 7.4.9 | Finished ของเซิร์ฟเวอร์ผิด | ยุติ (เทียบแบบเวลาคงที่ แก้ 2026-12-17) | `rfc5246_7_4_9_...` |
| 7.2 | alert แทน hello | บอกชื่อ alert | `rfc5246_7_2_...` |
| RFC 8422 5.1.2 | จุดไม่อยู่บนเส้นโค้ง, แบบบีบอัด, ศูนย์, สั้น; X25519 ลำดับต่ำ | ปฏิเสธ | `rfc8422_5_1_2_...` |
| RFC 7627 | extended master secret | ใช้เมื่อเซิร์ฟเวอร์รับ; ไม่รับก็ใช้สูตรมาตรฐาน (5.3 อนุญาต) เพราะไผ่ไม่มี resumption และ renegotiation ใน 1.2 ซึ่งคือสิ่งที่ EMS กัน | `rfc7627_...` |
| RFC 5746 3.4 | renegotiation_info ต้องว่างในการต่อครั้งแรก; ไม่ renegotiate | ยุติเมื่อไม่ว่าง; HelloRequest ถูกเมิน ไม่ส่ง hello ใหม่ | `rfc5746_...` สองตัว |
| RFC 7301 | ALPN ใน ServerHello ของ 1.2 ต้องเป็นชื่อที่เสนอ | ตรวจ (เดิมไม่อ่านเลย แก้ 2026-12-17) | `rfc7301_alpn_in_a_1_2_...` |
| RFC 8446 4.1.3 | random ลงท้าย DOWNGRD = มีคนบังคับลดรุ่น | ยุติ; ยกเว้นเมื่อตั้งให้เสนอ 1.2 อย่างเดียว | `rfc8446_4_1_3_...`, `rfc8446_4_2_1_...` |
| RFC 8996 | ไม่มี TLS 1.1, 1.0, SSL 3 | ยุติ | `rfc8996_...` |
| `Versions::Only13` | ไม่รับเซิร์ฟเวอร์ 1.2 | ยุติ | `only_1_3_refuses_a_1_2_server` |

## 1.2 ของจริง: เว็บที่คนใช้ (`examples/tls-sites.rs`, Windows 11, root จาก ROOT store ของ Windows 82 ใบ)

ผลเต็ม: `docs/cert/phai-tls-sites-2026-12-17.txt` และหลังรวมฝั่งขอ `docs/cert/phai-tls-sites-2026-12-18.txt` (ได้เท่าเดิมทุกตัว และเพิ่มแถว
"both": เสนอ 1.3 และ 1.2 ใน hello เดียว อย่างที่ PHS และ Phai Browser ต่อ) ทุกครั้งตรวจสายใบรับรองถึง root ของเครื่องและชื่อโฮสต์เต็ม แล้ว `GET /`

- เว็บใน phai-browser `docs/sites.md` 13 ชื่อ: ตอบ 12 (www.gov.go.th ไม่มีชื่อใน DNS วันนี้ ตรงกับที่ sites.md จดไว้)
  - TLS 1.3 ด้วย `connect`: **11/12**, ด้วย `Tls::connect`: **11/12** ตัวที่ไม่ผ่านคือ www.rd.go.th ซึ่งไม่มี TLS 1.3 (ตอบ handshake_failure ทั้งสองฝั่งขอ)
  - TLS 1.2 ด้วย `connect` (เสนอ 1.2 อย่างเดียว): **12/12** รวม rd.go.th (ECDHE_AES_256_GCM_SHA384, 307)
  - ค่าเริ่มต้น (`Versions::Both`, hello เดียว) **12/12** (2026-12-18 วัดจริง: rd.go.th ได้ 1.2 ในครั้งเดียว อีก 11 ได้ 1.3)
- badssl.com (เว็บที่ทำไว้ทดสอบโปรแกรม): **22/22 ตามที่ควร** ปฏิเสธ: หมดอายุ, ชื่ออื่น (`wrong.host`), self-signed, root ที่ไม่รู้จัก,
  ถูกเพิกถอน (`revoked`, รู้จาก CRL), TLS 1.0, TLS 1.1, RC4, 3DES, NULL, DHE, RSA key transport; เปิด: TLS 1.2 only, ECDSA P-256, P-384,
  RSA 2048, 4096, SHA-256 ส่วน rsa8192, sha384, sha512 ของ badssl เองหมดอายุแล้ว Schannel ของ Windows ปฏิเสธด้วย SEC_E_CERT_EXPIRED เหมือนกัน
  (badssl.com ไม่มี TLS 1.3 ทุกตัวจึงผ่านทาง 1.2) 2026-12-18: ทั้ง 22 ตัวตอบแบบเสนอสองรุ่นใน hello เดียวตรงกับเมื่อเสนอทีละรุ่น

## 1.3 ของจริง: ฝั่งตอบกับโปรแกรมที่คนใช้ (2026-12-18, `tools/serve-clients.sh`)

`examples/tls-serve.rs` ทำผู้ออกใบรับรองและใบของ `localhost` กับ 127.0.0.1 ใหม่ทุกครั้ง (กุญแจจาก random ของระบบ) แล้วรับด้วย `Tls::accept`
บน loopback ตอบหน้า HTTP ที่บอกว่าตกลงอะไร ผลเต็ม: `docs/cert/phai-tls-clients-2026-12-18.txt` **15 จาก 15 ตามที่ควร**

| โปรแกรม | กรณี | ผล |
|---|---|---|
| OpenSSL 3.5.4 `s_client` (ตรวจใบด้วย CA ของ test และชื่อเต็ม) | AES-128-GCM + X25519 + ALPN http/1.1, AES-256-GCM, ChaCha20-Poly1305, P-256 | ต่อได้ Verify return code 0 ทุกตัว ALPN ตรง |
| | ส่วนแบ่ง P-384 ก่อน (ฝั่งตอบไม่รับ P-384): HelloRetryRequest ไป X25519 | ต่อได้ |
| | ค่าเริ่มต้นของ OpenSSL 3.5 (X25519MLKEM768 ก่อน) | ต่อได้ด้วย X25519 ที่ส่งมาด้วย |
| | ตรวจด้วย IP (`-verify_ip 127.0.0.1`, SAN iPAddress) | ต่อได้ |
| | KeyUpdate `k` (update_not_requested) และ `K` (update_requested) | รับกุญแจใหม่; `K` ฝั่งตอบส่ง KeyUpdate กลับ (4.6.3) |
| | `-tls1_2` | ฝั่งตอบปฏิเสธ alert 70 protocol_version (4.2.1) |
| | ชื่ออื่น (`other.example`) | OpenSSL ปฏิเสธใบ (hostname mismatch) แล้วส่ง alert แบบไม่เข้ารหัส ฝั่งตอบยุติ (RFC 8446 5) |
| curl 8.17 กับ Schannel ของ Windows 11 | ค่าเริ่มต้น และ `--tlsv1.3` | TLS 1.3 AES-256-GCM, ALPN http/1.1 |
| | `--tls-max 1.2` | ฝั่งตอบปฏิเสธ (SEC_E_UNSUPPORTED_FUNCTION ที่ Schannel) |

Schannel ถามสถานะการเพิกถอนเสมอ ใบของ test ไม่มี CRL จึงใช้ `--ssl-no-revoke` (การเพิกถอนของใบออฟฟิศทดสอบแล้วใน บร4, server/HANDOFF)
ก่อนหน้านี้: OpenSSL s_client และ CryptoAPI ของ Windows กับใบของออฟฟิศตามที่ บร1-บร4 จดไว้ใน server/HANDOFF

## 2. เวลาคงที่

| จุดที่แตะความลับ | อ่านโค้ด | วัด | test |
|---|---|---|---|
| เทียบ Finished (1.3 ทั้งสองฝั่ง, 1.2) | `crate::same`: OR ของ XOR ทุกไบต์ ไม่หยุดก่อน (ฝั่ง `connect` เดิมใช้ `!=` ทั้ง 1.3 และ 1.2 แก้ 2026-12-17; หลังรวมเหลือที่เดียว) | 64 KiB ต่างที่ไบต์แรกเทียบกับไบต์สุดท้าย: 0.95-1.01 เท่า (สามรอบ); ตัวควบคุม `==` (memcmp) 31-46 เท่า | `compares_and_padding_take_the_same_steps` |
| หาชนิดของ record 1.3 ใต้ padding | `inner_plaintext`: ผ่านทุกไบต์ เลือกด้วย mask (เดิม `pop` ทีละศูนย์ ทั้งสองฝั่ง) | padding 16,000 เทียบ 1 ไบต์: 0.98-1.10 เท่า | เดียวกัน, `rfc8446_5_4_padding_...` |
| AEAD, ECDHE, ลายเซ็น, HKDF/PRF | phai-crypto (docs/cert/phai-crypto.md ส่วนที่ 2) | ตามใบของ phai-crypto | |
| PSK binder | HMAC ของ phai-crypto; ฝั่งตอบไม่รับ PSK | | |

รันบน Windows 11 debug ขณะเครื่องมีงานของ session อื่น: test สลับสองกรณีทีละรอบ แล้วเทียบ median เพื่อให้ความยุ่งตกทั้งสองฝั่ง
2026-12-18 บนโค้ดหลังรวม ตอนเครื่องว่าง: `same()` 0.97 เท่า (memcmp 40.0 เท่า), padding 0.97 เท่า (`docs/cert/phai-crypto-ct-2026-12-18.txt`)

## 3. ขีดจำกัด

| เพดาน | ค่า | test |
|---|---|---|
| ความยาว record | 2^14 + 256 | `s5_1_a_record_over_the_limit_...` |
| ข้อความ handshake หนึ่งข้อความ | 1 MiB ทั้งสองฝั่ง (หลังรวม: record layer เดียว) (เดิม `Tls` รวมได้ถึง 16 MiB ต่อการเชื่อมต่อ รวมฝั่งเซิร์ฟเวอร์ แก้ 2026-12-17; ฝั่ง `connect` หลัง handshake ก็ไม่มีเพดาน แก้วันเดียวกัน) | `a_handshake_message_that_never_ends_is_cut_at_the_ceiling`: อ่านไม่เกิน 2 MiB แล้วยุติ ทั้งสามฝั่ง |
| เวลา | ของ socket ที่ผู้เรียกตั้ง (read timeout) | |

## 4. fuzz (`tests/fuzz.rs`)

ตัวอ่านเดี่ยว: ใบรับรอง (ตัวอ่านของ lib และของ client, check_chain ทั้งสอง), CRL, คำขอใบรับรอง PKCS #10, คำตอบ OCSP, รายการ CRL ของ client,
DER, ClientHello ที่ฝั่งตอบอ่าน
ทั้ง handshake แบบลึก: เซิร์ฟเวอร์ปลอมตอบ ClientHello จริงของแต่ละรอบด้วย flight ที่ใช้กุญแจถูก (ServerHello; EncryptedExtensions, Certificate,
CertificateVerify, Finished ใต้กุญแจ handshake) แล้วแก้หนึ่งส่วนก่อนปิดผนึก การแก้จึงถึงตัวอ่านหลัง AEAD ของทั้ง `Tls::connect` และ `connect`
(1.3 และ 1.2) และฝั่งตอบ `Tls::accept` ได้ ClientHello ที่ถูกแก้ ของ 1.2 เซิร์ฟเวอร์ปลอมตอบอีกรอบเมื่อ client ส่ง key exchange มา:
change_cipher_spec, Finished, ข้อมูล, close_notify ใต้กุญแจที่ถูก (extended master secret, AES-128-GCM) แก้หนึ่งส่วนก่อนปิดผนึก
ทุกตัวต้องมีรอบที่ไม่ได้แก้แล้ว handshake ผ่านครบ (assert) เพื่อรู้ว่าเซิร์ฟเวอร์ปลอมถึงจริง `PHAI_FUZZ_WHY=1` นับเหตุที่ปฏิเสธรอบที่เหลือ

ผล:
- ค่าเริ่มต้น (debug, 250 รอบต่อ handshake): 6 test ผ่าน (1.2 ผ่านครบ 22 รอบ, 1.3 11 รอบ)
- รอบยาว `PHAI_FUZZ_ROUNDS=20000` (release, 2026-12-17, ไม่ล้ม ไม่ค้าง ทุกตัว):

| เป้า | input | ช้าสุดต่อ input | เวลารวม | handshake ผ่านครบ |
|---|---|---|---|---|
| ClientHello (parse_client_hello) | 400,000 | 4.4 ms | 0.7 s | - |
| X.509 + CRL + PKCS #10 + OCSP + DER | 80,000 | 325 ms | 146.7 s | - |
| `Tls::accept` | 80,000 | 111 ms | 26.1 s | - |
| `Tls::connect` (1.3) | 20,000 | 323 ms | 502.3 s | 958 |
| `connect` (1.3) | 20,000 | 483 ms | 481.1 s | 879 |
| `connect` (1.2, ถึง Finished และข้อมูล) | 20,000 | 167 ms | 349.4 s | 1,417 |
| เพดาน: ข้อความ handshake ไม่รู้จบ | ทั้งสามฝั่งหยุดก่อน 2 MiB | | | |

- หลังรวมฝั่งขอ (2026-12-18, release, `PHAI_FUZZ_ROUNDS=20000`, seed เดิม, เครื่องมีงานของ session อื่นเต็ม 100 %): **ทั้งหกไม่ล้ม ไม่ค้าง**

| เป้า | input | ช้าสุดต่อ input | เวลารวม | handshake ผ่านครบ |
|---|---|---|---|---|
| ClientHello (parse_client_hello) | 400,000 | 8.4 ms | 1.1 s | - |
| X.509 + CRL + PKCS #10 + OCSP + DER | 80,000 | 216 ms | 121.0 s | - |
| `Tls::accept` | 80,000 | 31.8 ms | 18.7 s | - |
| `Tls::connect` (1.3) | 20,000 | 877 ms | 636.2 s | 956 |
| `connect` (1.3 เสนอทั้งสองรุ่น) | 20,000 | 438 ms | 595.9 s | 921 |
| `connect` (1.2, ถึง Finished และข้อมูล) | 20,000 | 598 ms | 770.1 s | 727 |

  1.2 ผ่านครบน้อยลง (1,417 → 727) เพราะตัวอ่านเดียวเข้มกว่าของเดิม: `PHAI_FUZZ_WHY=1` 4,000 รอบ ทุกเหตุคือข้อความที่ผิดรูปจริง ที่มากคือ
  ข้อความขาด (1,039), ไบต์เกินท้ายข้อความ (394: ServerHelloDone ที่ไม่ว่าง, Certificate หรือ ServerKeyExchange ที่มีของต่อท้าย ซึ่งของเดิมรับ),
  ข้อความ handshake ข้ามการเปลี่ยนกุญแจ (50), ec_point_formats ที่ไม่มีแบบไม่บีบอัด (9) ส่วน handshake ที่ถูกยังผ่านทุกครั้ง (rfc5246 21 test, เว็บจริง 12/12)
  ช้าสุดต่อ input สูงกว่าวันก่อนเพราะเครื่องยุ่ง (ทุกตัวต่ำกว่าเพดาน 5 วินาทีต่อ input มาก)

  รอบแรกของ 1.2 (ก่อนเพิ่มคำตอบรอบสอง) 20,000 input ไม่ล้ม แต่ไม่มีรอบใดผ่านครบ: เซิร์ฟเวอร์ปลอมหยุดหลัง flight แรก ทางที่อ่าน record
  เข้ารหัสของ 1.2 จึงยังไม่ถูก fuzz: เจอแล้วแก้ในงานเดียวกัน

## 1.4 ClientHello แบบเบราว์เซอร์ (2026-12-18, phai-browser: Shopee ส่ง phai-tls ไปหน้าตรวจบอท)

ClientHello มีชุดส่วนขยายที่เบราว์เซอร์ส่ง (`hello_full`): GREASE (RFC 8701) ใน suite, กลุ่ม, key share (1 ไบต์), รุ่น และส่วนขยาย 2 ตัว
(หัวและท้าย ค่าไม่ซ้ำกัน), ลำดับส่วนขยายสุ่มทุกการเชื่อมต่อจาก random ของเคอร์เนล (ลำดับเดิมหลัง HelloRetryRequest), padding (RFC 7685) แบบ
BoringSSL, ขอ OCSP staple และ SCT ทุกครั้ง (อ่าน staple เฉพาะเมื่อขอตรวจการเพิกถอน), session_ticket ของ 1.2 (รับ NewSessionTicket ก่อน
ChangeCipherSpec ของเซิร์ฟเวอร์และนับเข้า Finished แต่ไม่เก็บ: phai-tls resume เฉพาะ 1.3), compress_certificate แบบ Brotli (RFC 8879:
`uncompressed_certificate`, ความยาวที่บอกต้องไม่เกิน MAX_HANDSHAKE และต้องตรงกับที่คลายได้ทุกไบต์, phai-gzip เป็นตัวคลาย), ECH แบบ GREASE
(ไม่มี ECH config; retry_configs ของเซิร์ฟเวอร์ไม่สนใจ) เสนอเฉพาะสิ่งที่ phai-tls ทำได้จริง: ไม่เสนอ suite แบบ CBC หรือ RSA key transport ที่
Chrome ยังเสนอ (ไม่ปลอดภัยพอ), ยังไม่มี X25519MLKEM768 (ML-KEM, FIPS 203: ส่วนใหม่ รอ blueprint), ไม่มี ALPS

หลักฐาน: `the_hello_has_a_browsers_extensions` (ชุดส่วนขยายตรึงไว้ 15 ตัว + GREASE 2, 64 random: ลำดับต่างกัน >50 แบบ, หลัง retry ลำดับเดิม,
ECH หลัง retry ไม่มี key), `compressed_certificates`, rfc5246 `rfc5077_a_session_ticket_offered_is_taken_and_counted_in_the_finished`;
fuzz 20,000 รอบต่อตัว (หนึ่งในสามของ flight 1.3 ส่งใบรับรองแบบบีบอัด) ไม่มี panic; เว็บจริงชุดเดิมผลเท่าเดิม (12 ตอบ, 1.3 11, 1.2 12, resume 10,
badssl 22/22: phai-tls-sites-browser-hello-2026-12-18.txt); Cloudflare และ Facebook ส่งใบรับรองแบบ Brotli จริงและผ่าน (examples/probe.rs);
servo-net tests/main 401/401 กับเซิร์ฟเวอร์ทดสอบของ rustls

## ผล (2026-12-18)

ส่วนที่ 1 ผ่าน (RFC 8448 ทุกค่า, RFC 8446 และ 5246 ข้อต่อข้อ, เว็บจริง 12/12 และ badssl 22/22, ฝั่งตอบกับ OpenSSL และ Schannel 15/15),
ส่วนที่ 2 ผ่าน (ที่ phai-tls ถือเองวัดแล้ว และใบของ phai-crypto ผ่านส่วนที่ 2 ตอนเครื่องว่าง 2026-12-18), ส่วนที่ 3 ผ่าน, ส่วนที่ 4 ผ่าน
(รอบยาวบนโค้ดหลังรวม) ฝั่งขอเหลือชุดเดียว ตัวอ่านใบรับรองเหลือตัวเดียว **ผ่านทั้งใบ**

## 1.5 ความเร็วเทียบกับ rustls และการเพิกถอนนอก handshake (2026-12-18, phai-browser: เงื่อนไขก่อนให้ phai-tls เป็นค่าเริ่มต้น)

วัดด้วยเครื่องมือชั่วคราวของ session (tlsbench, release; rustls 0.23 กับ aws-lc-rs แบบที่ Servo build) 15 เว็บจาก docs/sites.md ของ
phai-browser (www.gov.go.th ต่อไม่ได้ทั้งสองฝั่ง) เว็บละ 5 รอบ สลับลำดับกัน แต่ละรอบวัด handshake ใหม่ ต่อซ้ำ และ GET / ทั้งหน้า
CPU คือ cycle ของ thread (QueryThreadCycleTime) เครื่องมีงานอื่นรันทั้งสองครั้ง ค่ามัธยฐาน:

| | phai ก่อน | rustls ก่อน | phai หลัง | phai หลัง (ไม่ตรวจเพิกถอน) | rustls หลัง |
|---|---|---|---|---|---|
| handshake ใหม่ | 154 ms | 99 ms | 133 ms | 126 ms | 122 ms |
| CPU ต่อ handshake ใหม่ (ล้าน cycle) | 187 | 70 | 145 | 140 | 103 |
| ต่อซ้ำ | 71 ms | 62 ms | 68 ms | 65 ms | 81 ms |
| GET ทั้งหน้า | 277 ms | 194 ms | 262 ms | 244 ms | 243 ms |

สิ่งที่แก้ใน phai-crypto (docs/cert/phai-crypto.md):
- AES-GCM บน AES-NI ถอดรหัส 1 MiB จาก 280 ms เหลือ 0.84 ms (aws-lc 0.52 ms)
- P-256 verify จาก 2.76 ms เหลือ 0.28 ms

การเพิกถอน (`client/revoke.rs`): ลำดับคือ staple ก่อน แล้วสิ่งที่รู้แล้ว (คำตอบ OCSP หรือ CRL ที่เก็บไว้จนถึง nextUpdate)
- **Hard** ถามตอนนั้นและรอ
- **Soft** (ค่าเริ่มต้น) ไม่รอ ให้ connection นี้ผ่านแล้วถามบน thread ของมันเอง คำตอบใช้กับ connection ถัดไป ใบที่ถูกเพิกถอนจะถูกปฏิเสธ
  ตั้งแต่ตอนนั้น
- ถามได้ทีละคำถามต่อใบ พร้อมกันได้มากสุด 8 คำถาม และจำ "ไม่มีใครตอบ" ไว้ 10 นาที
- test `soft_asks_on_the_side_and_hard_waits` ใช้ responder บน 127.0.0.1 ที่ตอบช้า 300 ms: 50 connection ไม่มีอันไหนรอ responder ถูกถาม
  ครั้งเดียว แล้ว connection ถัดไปถูกปฏิเสธ Hard ปฏิเสธทันที ส่วนคำตอบที่อ่านไม่ได้ถูกจำไว้ 10 นาทีแล้วถามใหม่
- เว็บจริง: revoked.badssl.com ด้วย Soft ผ่านครั้งแรก เมื่อคำตอบมาแล้วถูกปฏิเสธทุกครั้ง ส่วน Hard ปฏิเสธทันที (examples/tls-sites.rs
  นับแยกเป็นอีกข้อ)

สรุป: ยังช้ากว่าอยู่ handshake ใหม่ +9%, CPU 1.4 เท่า, GET +8% แต่ต่อซ้ำเร็วกว่า จึงยังไม่เสนอให้เป็นค่าเริ่มต้น
ที่เหลืออยู่ที่ RSA verify (`bignum` บน `Vec<u32>` ใบส่วนใหญ่ของเว็บเป็น RSA) และ x25519 (0.17 ms เทียบ aws-lc 0.075)

ผลวันที่ 2026-12-18:
- ชุดเทสต์: lib 57, connect_api 3, fuzz 6, rfc5246 22, rfc8446 10 ผ่าน
- tls-sites: 12 ใน 13 ตอบ, ต่อซ้ำ 10, badssl 21 ใน 23 (WRONG สองข้อคือ TCP timeout ไป badssl ซึ่งแต่ละรอบเป็นคนละ host)
