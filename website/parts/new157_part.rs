// Written by phs from parts/new157.phs: do not edit here; change the .phs (docs/phs.md).
#![allow(unused_variables, unused_imports, unused_parens, unreachable_code, clippy::all)]
use crate::phs_site::prelude::*;

pub fn render(req: &Request, out: &mut Out<'_>) -> ::std::io::Result<()> {
    out.text("    <div class=\"need\" id=\"new157\">\n      <h2><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#update\"/></svg>")?;
    phs_put!(out, (req.tr("อัปเดต 1.5.7 ออกแล้ว มีอะไรใหม่", "Update 1.5.7 is out: what is new")))?;
    out.text("</h2>\n      <p>")?;
    phs_put!(out, (req.tr("แผ่นติดตั้งยังเป็น 1.5.6 ติดตั้งแล้วต่อเน็ต รอสักสองนาทีหลังเข้าระบบ การ์ด มีรุ่นใหม่ 1.5.7 จะขึ้นมาเอง กด ดูและติดตั้ง แล้วเริ่มเครื่องใหม่หนึ่งครั้ง ไฟล์ของคุณยังอยู่ ถ้าการ์ดไม่ขึ้น เปิดศูนย์โปรแกรมไผ่ แล้วกด อัปเดต", "The install images are still 1.5.6. Install, go online, and about two minutes after you sign in a card says that 1.5.7 is out: press View and install, then restart once. Your files stay. No card? Open Phai Software and press Updates.")))?;
    out.text("</p>\n      <ul>\n        <li><b>")?;
    phs_put!(out, (req.tr("แก้: จอที่อาจหลุดกลับไปหน้าเข้าเครื่องเอง", "Mended: the desktop could fall back to the sign-in page by itself.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("เกิดตอนวาดส่วนข้างรูปใหม่ โปรแกรมที่เปิดอยู่จะปิดไปด้วย", "It happened as a part beside a picture was drawn again, and closed the open programs.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("แก้: ปิดเครื่องแล้วอาจค้าง", "Mended: turning the machine off could stand still.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("ถ้าขั้นใดค้างเกิน 90 วินาทีโดยไม่ได้เขียนดิสก์ เครื่องจะปิดต่อเอง", "A step that hangs for 90 seconds with nothing being written to the disk is no longer waited for.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("หน้าต่างขยายและย่อลื่นขึ้น", "Windows grow and shrink smoothly.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("หน้าต่างยืดเองและจัดหน้าใหม่ไประหว่างทาง ชิดขอบจอพอดี จำที่และขนาดเดิมไว้เมื่อเปิดใหม่", "The window stretches itself and is laid out again on the way, meets the screen's edges, and opens where and as large as it was.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("เมนูย่อยไม่หายตอนเลื่อนเมาส์ไปหา", "Side menus stay as the pointer goes to them.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("ใช้ปุ่มลูกศรเข้าและออกจากเมนูย่อยได้ด้วย", "The arrow keys go into a side menu and back too.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("บันทึกจอเป็นวิดีโอ", "The screen made into a film.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("ได้ไฟล์ WebM ยังไม่อัดเสียง", "A WebM file, without sound for now.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("ศูนย์โปรแกรมเป็นตาราง", "The software centre is a table.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("บอกว่าแต่ละโปรแกรมทำอะไรและขนาดเท่าไร", "What each program is for, and its size.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("หน้าประสิทธิภาพเดินเรียบขึ้น", "The performance page runs evenly.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("กราฟและตัวเลขไปพร้อมกัน", "The graphs and their figures go together.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("เตือนเมื่ออ่านกำลังไฟของสายชาร์จไม่ได้", "A charger whose power cannot be read is said.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("โน้ตบุ๊กบางรุ่นจะช้าลงมากเมื่อเป็นแบบนี้ ลองถอดแล้วเสียบใหม่", "Some notebooks become very slow then: pull it out and put it in again.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("ยังเป็นรุ่น Alpha", "Still an Alpha.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("ลองในเครื่องทดลองแล้ว แต่ยังไม่ได้ลองกับเครื่องจริงหลายรุ่น สำรองงานสำคัญไว้ก่อนเสมอ", "Tried in virtual machines, not yet on many real ones: keep a copy of what matters.")))?;
    out.text("</li>\n      </ul>\n    </div>")?;
    Ok(())
}
