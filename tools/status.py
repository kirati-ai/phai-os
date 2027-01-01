#!/usr/bin/env python3
"""The state of this release, written once here and put in both places: README.md, README.en.md and the website's home page, between their
marks (<!-- now --> ... <!-- /now -->).   python tools/status.py          writes them
                                          python tools/status.py check    fails when one of them says something else
Every number has its measurement in docs/numbers-1.5.6.md."""
import sys
from pathlib import Path
root = Path(__file__).resolve().parent.parent
HEAD = ("สถานะตอนนี้: แผ่น 1.5.6 Alpha อัปเดต 1.5.7", "Where it stands now: images 1.5.6 Alpha, update 1.5.7")
NOTE = ("วัดและลองเมื่อ 31 ธันวาคม 2569", "Measured and tried on 31 December 2026")
ROWS = [
 (("ใช้ทำอะไรได้", "What it is for"),
  ("ลองเท่านั้น ยังไม่ใช่สำหรับงานจริง ใช้ในวงแลน อย่าเปิดสู่อินเทอร์เน็ต ข้อมูลอาจหาย", "Trying only, not real work. Use it on a LAN, never open to the internet. Data may be lost.")),
 (("แผ่นที่แจก", "The images"),
  ("ลองติดตั้งและเข้าระบบในเครื่องจำลองแล้ว ตัวแผ่นเองยังไม่เคยลงเครื่องจริง", "Installed and signed in to in a virtual machine. These very images have not been on a real machine yet.")),
 (("เคอร์เนลไผ่ · Phai Kernel", "Phai Kernel"),
  ("ใช้บนเครื่องจริงแล้วสองเครื่อง: โน้ตบุ๊ก Dell Vostro 14-5459 และพีซี Gigabyte B760M (Core i5-14400) ใช้ฟรี ปิดซอร์ส", "Used on two real machines: a Dell Vostro 14-5459 laptop and a Gigabyte B760M PC (Core i5-14400). Free to use, closed source.")),
 (("เคอร์เนลไผ่ยังไม่ได้", "Not yet on Phai Kernel"),
  ("Wi-Fi ใช้ได้จริงแค่ Intel 3165 และยังช้า พักเครื่องไม่ได้ จอที่สองและเสียงทาง HDMI ไม่ได้ ไม่มีตัวขับการ์ดจอ NVIDIA และ AMD เข้ารหัสดิสก์ไม่ได้", "Of Wi-Fi cards only the Intel 3165 is known to work, and slowly. No sleep, no second screen, no HDMI sound, no NVIDIA or AMD graphics driver, no disk encryption.")),
 (("ป่าไผ่ · Phai Universal", "Phai Universal"),
  ("โปรแกรมจากค่ายอื่น 24 ตัวเปิดใช้ได้ในเครื่องจำลอง ยังไม่เคยลองบนเครื่องจริง ยังไม่มีเสียงและการ์ดจอให้โปรแกรมพวกนี้", "24 programs of other families run in a virtual machine; never yet on a real one. They have no sound or graphics card yet.")),
 (("หนามไผ่ · Phai Security", "Phai Security"),
  ("มีเฉพาะแผ่น Phai Kernel ปิดอยู่จนกว่าจะเปิดเองด้วยรหัสจากมือถือ ลองในเครื่องจำลองเท่านั้น ยังไม่มีหน้าขึ้นมาถาม", "On the Phai Kernel images alone, off until you turn it on with your phone's code. Tried in a virtual machine only; no page comes up to ask you yet.")),
 (("อาการที่เจอหลังทำแผ่น", "Found after the images were made"),
  ("แผ่น Phai Kernel: สั่งปิดเครื่องแล้วเครื่องอาจไม่ดับ ค้างอยู่ที่หน้าปิดเครื่อง รอสองนาที ถ้ายังไม่ดับ กดปุ่มเปิดเครื่องค้างไว้จนดับ<br>ทั้ง 4 แผ่น: หน้าจออาจเด้งกลับไปหน้าเข้าระบบเอง โปรแกรมที่เปิดอยู่จะปิดหมด งานที่ยังไม่บันทึกจะหาย บันทึกงานบ่อยๆ<br>เจออย่างละหนึ่งครั้งบนพีซีเครื่องเดียวกัน หลังทำแผ่นเสร็จแล้ว แก้แล้วในอัปเดต 1.5.7 ลองในเครื่องจำลองแล้ว", "Phai Kernel images: after Shut down the machine may not go off and stay on the closing screen. Wait two minutes; if it is still on, hold the power button until it goes off.<br>All four images: the desktop may fall back to the sign-in page by itself. Open programs close and unsaved work is lost: save often.<br>Each was seen once, on the same PC, after the images were made. Mended in the 1.5.7 update, tried in a virtual machine.")),
 (("ช่องโหว่ที่รู้แล้ว", "Known holes"),
  ("FFmpeg 8.1.4 บนแผ่นเดสก์ท็อปมีช่องโหว่สองข้อที่ยังเปิดอยู่ รายละเอียดอยู่ใน SECURITY.md บน GitHub และยังไม่มีคนนอกมาตรวจความปลอดภัยของไผ่", "FFmpeg 8.1.4 on the Desktop images has two holes still open; SECURITY.md on GitHub tells of them. No one from outside has checked Phai's security yet.")),
 (("อัปเดต", "Updates"),
  ("1.5.7 โหลดผ่านเน็ตในเครื่องได้แล้ว ลงลายเซ็นของไผ่ ลองในเครื่องจำลองครบทั้งสี่แบบ (เดสก์ท็อปและเซิร์ฟเวอร์ บน Linux Kernel และ Phai Kernel) แผ่นติดตั้งยังเป็น 1.5.6", "1.5.7 comes over the internet, signed by Phai. Tried in virtual machines in all four kinds (Desktop and Server, on the Linux Kernel and on Phai Kernel). The install images are still 1.5.6.")),
 (("แรมที่ใช้", "Memory used"),
  ("215 MiB จาก 32,353 MiB: เซิร์ฟเวอร์ไผ่ · Phai Kernel บนพีซีเครื่องนั้น หลังเปิดเครื่อง 55 นาที", "215 of 32,353 MiB: Phai Server with Phai Kernel on that PC, 55 minutes after starting.")),
 (("ความเร็วดิสก์", "Disk speed"),
  ("เขียน 1.3 GB ต่อวินาที อ่าน 2.2 GB ต่อวินาที: ไฟล์ 2 GB เครื่องเดียวกัน ดิสก์ NVMe", "1.3 GB a second written, 2.2 GB read: a 2 GB file on the same PC, an NVMe disk.")),
 (("โค้ดที่เราเขียน", "Code we wrote"),
  ("Rust 477,316 บรรทัด: Phai OS 331,949 ใน 89 ชิ้นส่วน เคอร์เนลไผ่ 145,367 ใน 81 ชิ้นส่วน ไม่นับบรรทัดว่าง หมายเหตุ ไฟล์ทดสอบ และโค้ดที่ต่อยอดจาก FreeBSD กับ OpenBSD", "477,316 lines of Rust: Phai OS 331,949 in 89 parts, Phai Kernel 145,367 in 81 parts. Blank lines, comments, test files and what builds on FreeBSD and OpenBSD code are left out.")),
]
def readme(i):
    return "\n".join([f"## {HEAD[i]}", "", f"{NOTE[i]} · " + (["วิธีวัดและเลขดิบ", "how, and the raw numbers"][i]) + ": [docs/numbers-1.5.6.md](docs/numbers-1.5.6.md)", "",
        ["| เรื่อง | ตอนนี้ |", "| What | Now |"][i], "|---|---|"] + [f"| **{a[i]}** | {b[i]} |" for a, b in ROWS])
def t(p): return "<br>".join(f'<?t "{a}" | "{b}" ?>' for a, b in zip(p[0].split("<br>"), p[1].split("<br>"), strict=True))
def page():
    return "\n".join(['<section id="status" class="chapter light">', '  <div class="wrap">', f'    <h2 class="headline reveal-me">{t(HEAD)}</h2>',
        f'    <p class="lede reveal-me">{t(NOTE)} · <a class="more" href="https://github.com/kirati-ai/phai-os/blob/main/docs/numbers-1.5.6.md" target="_blank" rel="noopener">{t(("วิธีวัดและเลขดิบ", "How, and the raw numbers"))} ›</a></p>',
        '    <div class="need reveal-me"><ul>'] + [f"      <li><b>{t(a)}</b> {t(b)}</li>" for a, b in ROWS] + ["    </ul></div>", "  </div>", "</section>"])
bad = 0
for name, text in (("README.md", readme(0)), ("README.en.md", readme(1)), ("website/pages/index.phs", page())):
    p = root / name; s = p.read_text(encoding="utf-8")
    assert s.count("<!-- now -->") == 1 and s.count("<!-- /now -->") == 1, f"{name}: no marks"
    a, z = s.index("<!-- now -->") + 12, s.index("<!-- /now -->"); new = s[:a] + "\n" + text + "\n" + s[z:]
    if sys.argv[1:] == ["check"]:
        if new != s: print(f"{name} says something else: run tools/status.py"); bad = 1
    else: p.write_text(new, encoding="utf-8", newline="\n")
sys.exit(bad)
