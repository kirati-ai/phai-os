# ใบรับรอง: phai-http

ชุดทดสอบ: `crates/phai-http/tests/rfc9112.rs` (27 test), `rfc9112_response.rs` (7 test), `fuzz.rs`: ผ่านทั้งหมด (2026-12-15) · รัน: `cargo test -p phai-http --test rfc9112`

## 1. มาตรฐาน: RFC 9112 (ฝั่งเซิร์ฟเวอร์ อ่านคำขอ)

| ข้อ | RFC บอก | ไผ่ทำ | test |
|---|---|---|---|
| 2.2 | bare CR: MUST ถือว่าผิดหรือแทนด้วย SP | ปฏิเสธ 400 | `s2_2_bare_cr_must_be_rejected` |
| 2.2 | LF เดี่ยวเป็นท้ายบรรทัดได้ (MAY) | รับ | `s2_2_lone_lf_may_be_taken_as_line_end` |
| 2.2 | บรรทัดว่างก่อนบรรทัดคำขอ SHOULD ข้ามอย่างน้อยหนึ่ง | ข้ามได้ถึง 3 | `s2_2_empty_lines_...` |
| 2.3 | major version ไม่ใช่ 1 | 505 | `s2_3_major_version_...` |
| 2.3 | HTTP-version = "HTTP/" DIGIT "." DIGIT (ตัวพิมพ์ใหญ่) | อื่นได้ 400 | `s2_3_version_grammar_...` |
| 3 | บรรทัดคำขอ: method SP target SP version | อื่นได้ 400 | `s3_request_line_...` |
| 3 | SHOULD รับบรรทัดคำขอได้อย่างน้อย 8000 octets ยาวเกินได้ 414 | 8192, เกินได้ 414 | `s3_a_request_line_of_8000_...` |
| 3.2 | HTTP/1.1 ไม่มี Host หรือมีหลายตัว: MUST 400 | 400 | `s3_2_host_must_be_there_...` |
| 3.2 | target แบบ origin, absolute, asterisk | ทั้งสาม แบบอื่น 400 | `s3_2_target_forms` |
| 5.1 | ช่องว่างก่อน `:` MUST 400 | 400 | `s5_1_whitespace_before_the_colon_...` |
| 5.1 | ตัด OWS รอบค่า | ตัด | `s5_1_ows_around_the_value_...` |
| 5.2 | obs-fold: MUST ปฏิเสธ 400 หรือแทนด้วย SP | ปฏิเสธ 400 | `s5_2_obs_fold_...` |
| 5.5 | อักขระควบคุมในค่า (NUL, CR, LF) | 400 | `s5_nul_in_a_value_...` |
| 6.1 | transfer coding ที่ไม่รู้จัก SHOULD 501 | 501 (รับแค่ chunked) | `s6_1_a_transfer_coding_...` |
| 6.1 | Transfer-Encoding ใน HTTP/1.0: MUST ถือว่า framing ผิด | 400 | `s6_1_transfer_encoding_in_http_1_0_...` |
| 6.3 (3) | มีทั้ง TE และ CL: MAY ปฏิเสธ ถ้าไม่ปฏิเสธ MUST ปิดการเชื่อมต่อ | ปฏิเสธ 400 | `s6_3_both_...` |
| 6.3 (5) | Content-Length ผิด หรือหลายค่าต่างกัน: MUST 400 | 400 | `s6_3_an_invalid_content_length_...` |
| 6.3 (5) | หลายค่าที่เท่ากันนับเป็นค่าเดียว (MAY) | รับ | `s6_3_equal_content_lengths_...` |
| 6.3 (6) | คำขอที่ไม่มีทั้งสองฟิลด์ ไม่มี body | ไม่มี คำขอถัดไปไม่ปนเป็น body | `s6_3_a_request_with_neither_...` |
| 6.3 | body สั้นกว่า Content-Length: MUST ถือว่าไม่ครบและปิด | error ไม่ตอบ | `s6_3_a_body_shorter_...` |
| 7.1 | chunk: ขนาดฐานสิบหก, extension, trailer | อ่านครบ ทิ้ง extension และ trailer | `s7_1_chunks_extensions_and_trailers` |
| 7.1 | ขนาด chunk ผิดหรือล้น | 400 | `s7_1_a_chunk_size_...` |
| 7.1 | ข้อมูล chunk ยาวกว่าขนาด | 400 | `s7_1_chunk_data_longer_...` |
| 7.1 | chunked จบก่อนครบ | error ไม่ตอบ | `s7_1_a_chunked_body_that_ends_early_...` |

### ฝั่งขอ (อ่านคำตอบ)

| ข้อ | RFC บอก | ไผ่ทำ | test |
|---|---|---|---|
| 4 | บรรทัดสถานะ: version SP 3DIGIT SP [reason] | อ่านได้ reason ว่างได้ | `s4_status_line_and_reason` |
| 4 | status-code เป็นตัวเลขสามหลัก | อื่นเป็น error | `s4_status_code_is_three_digits` |
| 2.3 | major version ไม่ใช่ 1 | 505 | `s2_3_a_major_version_...` |
| 6.3 (1) | คำตอบของ HEAD, 1xx, 204, 304 ไม่มี body ไม่ว่าฟิลด์บอกอะไร | ไม่อ่าน body | `s6_3_1_head_1xx_204_304_...` |
| 6.3 (7) | ไม่มีทั้งสองฟิลด์: body ถึงตอนปิดการเชื่อมต่อ | อ่านถึงปิด (เพดาน 256 MiB) | `s6_3_7_...` |
| 6.3 | chunked, Content-Length, ทั้งสองพร้อมกัน, ค่าต่างกัน, สั้นกว่าที่บอก | อ่านถูก ที่ผิดเป็น error | `s6_3_chunked_and_length_framed_responses` |
| 5 | กฎของฟิลด์ (ช่องว่างก่อน `:`, obs-fold, bare CR) ใช้กับคำตอบด้วย | error | `s5_field_rules_hold_for_responses_too` |

ข้อ 9 (การเชื่อมต่อ): phai-http ปิดหลังทุกคำตอบ ซึ่ง 9.6 อนุญาตเสมอ

### RFC 9110 (`tests/rfc9110.rs`, 11 test ผ่าน)

ข้อที่ตัวอ่านและตัวเขียนข้อความต้องทำ: 5.1 ชื่อฟิลด์ไม่สนตัวพิมพ์ · 5.5 ช่องว่างหน้าหลังไม่นับในค่า, CR/LF/NUL ในค่าเป็น 400 ·
5.6.2 ชื่อฟิลด์ต้องเป็น token · 6.6.1 เซิร์ฟเวอร์ที่มีนาฬิกาส่ง Date · 7.2 Host มีพอร์ต · 8.6 Content-Length ตรงกับ body, ไม่มีใน 204 และ 1xx ·
9.3.2 HEAD ได้ฟิลด์เหมือน GET ไม่มี body · 15.4 304 ไม่มี body · 15 บรรทัดสถานะที่เขียนอ่านกลับได้ตรง
ข้อที่เหลือของ 9110 (ความหมายของ method, cache, conditional, range, content negotiation, auth) เป็นของเซิร์ฟเวอร์แต่ละตัวที่ใช้ phai-http (phaid, PHS) ใบของตัวนั้นถือ

## 2. เวลาคงที่

ไม่เกี่ยว: phai-http ไม่ถือความลับ (TLS อยู่ที่ phai-tls)

## 3. ขีดจำกัด

| เพดาน | ค่า | เกินแล้ว | test |
|---|---|---|---|
| บรรทัดคำขอ | 8192 | 414 | `s3_a_request_line_of_8000_...` |
| ฟิลด์ทั้งหมด | 16 KiB | 431 | `limits_too_many_or_too_large_fields_...` |
| จำนวนฟิลด์ | 64 | 431 | `limits_too_many_or_too_large_fields_...` |
| body | 1 MiB | 413 ก่อนอ่าน | `limits_a_body_over_the_limit_...` |
| body แบบ chunked | 1 MiB | 413 | `limits_a_chunked_body_over_the_limit_...` |
| บรรทัดขนาด chunk | 1024 | 400 | `s7_1_a_chunk_size_...` |

ยังไม่มี: เวลา (คำขอที่ส่งช้าทีละไบต์) เป็นหน้าที่ของเซิร์ฟเวอร์ที่ใช้ phai-http ต้องมี test ที่นั่น

## 3ข. เพดานเวลา

`read_request_within(stream, limits, total)` และ `Deadline`: ทั้งข้อความต้องมาครบในเวลาเดียว ไม่ใช่ต่อการอ่านแต่ละครั้ง
`tests/deadline.rs`: คนส่งทีละไบต์ทุก 50 ms ถูกตัดที่ 600 ms; คำขอที่มาทันอ่านได้ครบ (2 test ผ่าน)

## 4. fuzz

`tests/fuzz.rs`: คำขอและคำตอบที่สุ่มและกลายพันธุ์จากตัวอย่างที่ถูก (ไบต์ที่มีความหมายต่อไวยากรณ์ถูกเลือกบ่อยกว่า, บรรทัดยาวถึง 20,000 ไบต์, ขยะล้วน)
ผ่านทุกตัวอ่าน (read_request ต่อกันจนหมด, read_response ทั้งแบบ HEAD และไม่ใช่)
ผล: 20,000 รอบ ไม่ panic ตัวที่ช้าที่สุด 3.7 ms · รอบยาว (release): 1,000,000 รอบ ไม่ panic ตัวที่ช้าที่สุด 3.1 ms ใช้เวลา 29 วินาที


## ผล (2026-12-15)

**ผ่านครบทั้งใบ**: RFC 9112 ทั้งสองฝั่ง 34 test, RFC 9110 11 test, เพดาน 6 ข้อและเพดานเวลา, fuzz 1,000,000 รอบ เวลาคงที่ไม่เกี่ยว
เซิร์ฟเวอร์ที่ใช้ phai-http ต้องอ่านคำขอด้วย `read_request_within` (หรือ `Deadline`) จึงได้เพดานเวลา
phaid, phai-web, PHS: a whole-message deadline already (their own Deadline); phai-print (head 30 s) and phai-smb WSD (10 s) now use phai_http::Within.
