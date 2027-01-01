// Written by phs from pages/download.phs and layouts/v2.phs: do not edit here; change the .phs (docs/phs.md).
#![allow(unused_variables, unused_imports, unused_parens, unreachable_code, clippy::all)]
use crate::phs_site::prelude::*;

pub fn render(req: &Request, out: &mut Out<'_>) -> ::std::io::Result<()> {
     let title = req.tr("ดาวน์โหลด · ระบบปฏิบัติการไผ่", "Download · Phai OS"); 
     let home = "/"; 
    out.text("<!doctype html>\n<html lang=\"")?;
    phs_put!(out, ( req.lang() ))?;
    out.text("\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"theme-color\" content=\"#000000\">\n<title>")?;
    phs_put!(out, ( title ))?;
    out.text("</title>\n<meta name=\"description\" content=\"")?;
    phs_put!(out, (req.tr("ระบบปฏิบัติการไผ่ · Phai OS: ระบบปฏิบัติการภาษาไทย มีเคอร์เนลของเราเองให้เลือก เขียนด้วย Rust จากมาตรฐาน ทำงานแบบออฟไลน์ ข้อมูลอยู่ในเครื่องของคุณ ใช้ฟรี", "Phai OS: a Thai-first operating system, with a kernel of our own to choose, written in Rust from the specifications. Works offline, keeps your data on your machine, free.")))?;
    out.text("\">\n<link rel=\"icon\" href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/mark.svg") ))?;
    out.text("\">\n<link rel=\"preload\" href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/fonts/NotoSansThai-Regular.ttf") ))?;
    out.text("\" as=\"font\" type=\"font/ttf\" crossorigin>\n<script src=\"")?;
    out.local_url(&( BUILD.asset("/themes.js") ))?;
    out.text("\"")?;
    out.text(&req.nonce_attr())?;
    out.text("></script>\n<script nonce=\"")?;
    phs_put!(out, ( req.nonce() ))?;
    out.text("\">/* the theme worn, before the first paint: the colour kept (phai-look: a family, or an old theme's id) and the mode (phai-look-mode: light, dark, auto by the hour as Phai OS); nothing kept: green as the machine is light or dark. v2.js asks it again (phaiLookNow). */\nwindow.phaiLookNow=function(){var P=window.PHAI_THEMES,T=P?P.themes:[{id:\"grove\",family:\"grove\",light:false}],f=null,m=null,i,t=null,v=null;try{f=localStorage.getItem(\"phai-look\");m=localStorage.getItem(\"phai-look-mode\");var o=localStorage.getItem(\"phai-theme\");if(!f&&o)f=o===\"dark\"?\"grove\":\"morning\";}catch(e){}for(i=0;i<T.length;i++)if(T[i].id===f)t=T[i];var chosen=!!t;if(!t)t=T[0];if(m!==\"light\"&&m!==\"dark\"&&m!==\"auto\")m=chosen?(t.light?\"light\":\"dark\"):(matchMedia(\"(prefers-color-scheme: dark)\").matches?\"dark\":\"light\");var d=P?P.day:[6,18],h=new Date().getHours(),L=m===\"light\"||(m===\"auto\"&&h>=d[0]&&h<d[1]);for(i=0;i<T.length;i++)if(T[i].family===t.family&&T[i].light===L)v=T[i];v=v||T[0];return{family:t.family,mode:m,id:v.id,light:L,chosen:chosen};};\n(function(){var n=window.phaiLookNow(),r=document.documentElement;r.dataset.look=n.id;r.dataset.theme=n.light?\"light\":\"dark\";})();</script>\n<link rel=\"stylesheet\" href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/v2.css") ))?;
    out.text("\">\n<link rel=\"stylesheet\" href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/themes.css") ))?;
    out.text("\">\n<script src=\"")?;
    out.local_url(&( BUILD.asset("/site.js") ))?;
    out.text("\" defer")?;
    out.text(&req.nonce_attr())?;
    out.text("></script>\n<script src=\"")?;
    out.local_url(&( BUILD.asset("/v2.js") ))?;
    out.text("\" defer")?;
    out.text(&req.nonce_attr())?;
    out.text("></script>\n</head>\n<body class=\"v2\" data-icons=\"")?;
    phs_put!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("\">\n<header class=\"topbar\">\n  <div class=\"bar\">\n    <a class=\"brand\" href=\"")?;
    phs_put_url!(out, ( home ))?;
    out.text("#top\" title=\"")?;
    phs_put!(out, (req.tr("ระบบปฏิบัติการไผ่ · Phai OS", "Phai OS")))?;
    out.text("\"><img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/logo.svg") ))?;
    out.text("\" alt=\"\" width=\"36\" height=\"36\"><span>")?;
    phs_put!(out, (req.tr("ระบบปฏิบัติการไผ่", "Phai OS")))?;
    out.text("</span></a>\n    <nav class=\"pills\" aria-label=\"")?;
    phs_put!(out, (req.tr("ในหน้านี้", "On this page")))?;
    out.text("\">\n      <a href=\"")?;
    phs_put_url!(out, ( home ))?;
    out.text("#tech\" title=\"")?;
    phs_put!(out, (req.tr("เทคโนโลยี", "Technology")))?;
    out.text("\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#memory\"/></svg><span>")?;
    phs_put!(out, (req.tr("เทคโนโลยี", "Technology")))?;
    out.text("</span></a>\n      <a href=\"")?;
    phs_put_url!(out, ( home ))?;
    out.text("#server\" title=\"")?;
    phs_put!(out, (req.tr("เซิร์ฟเวอร์", "Server")))?;
    out.text("\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#network\"/></svg><span>")?;
    phs_put!(out, (req.tr("เซิร์ฟเวอร์", "Server")))?;
    out.text("</span></a>\n      <a href=\"")?;
    phs_put_url!(out, ( home ))?;
    out.text("#desktop\" title=\"")?;
    phs_put!(out, (req.tr("เดสก์ท็อป", "Desktop")))?;
    out.text("\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#window\"/></svg><span>")?;
    phs_put!(out, (req.tr("เดสก์ท็อป", "Desktop")))?;
    out.text("</span></a>\n      <a href=\"")?;
    phs_put_url!(out, ( home ))?;
    out.text("#security\" title=\"")?;
    phs_put!(out, (req.tr("ความปลอดภัย", "Security")))?;
    out.text("\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#shield\"/></svg><span>")?;
    phs_put!(out, (req.tr("ความปลอดภัย", "Security")))?;
    out.text("</span></a>\n    </nav>\n    <div class=\"tools\">\n")?;
     if req.lang() == "en" { 
    out.text("    <a class=\"glang\" href=\"")?;
    phs_put_url!(out, ( req.lang_href("th") ))?;
    out.text("\" hreflang=\"th\" lang=\"th\" title=\"อ่านเป็นภาษาไทย\"><svg class=\"flag\" viewBox=\"0 0 24 16\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#flag-th\"/></svg>ไทย</a>\n")?;
     } else { 
    out.text("    <a class=\"glang\" href=\"")?;
    phs_put_url!(out, ( req.lang_href("en") ))?;
    out.text("\" hreflang=\"en\" lang=\"en\" title=\"Read in English\"><svg class=\"flag\" viewBox=\"0 0 24 16\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#flag-gb\"/></svg>EN</a>\n")?;
     } 
    out.text("    <div class=\"look-pick\">\n      <button class=\"theme\" type=\"button\" aria-haspopup=\"menu\" aria-expanded=\"false\" aria-label=\"")?;
    phs_put!(out, (req.tr("เลือกธีม", "Choose a theme")))?;
    out.text("\" title=\"")?;
    phs_put!(out, (req.tr("ธีมของ Phai OS", "Phai OS's themes")))?;
    out.text("\"><i class=\"dot\"></i></button>\n      <div class=\"looks\" role=\"menu\" aria-label=\"")?;
    phs_put!(out, (req.tr("ธีมของ Phai OS", "Phai OS's themes")))?;
    out.text("\" hidden><p>")?;
    phs_put!(out, (req.tr("ธีมของ Phai OS", "Phai OS's themes")))?;
    out.text("</p></div>\n    </div>\n    </div>\n  </div>\n</header>\n<main id=\"top\">\n")?;
    out.text("<section class=\"chapter page\">\n  <div class=\"wrap\">\n    <div class=\"page-head\">\n      <div>\n        <p class=\"kicker\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#install\"/></svg>")?;
    phs_put!(out, (req.tr("ดาวน์โหลด", "Download")))?;
    out.text("</p>\n      <h1 class=\"headline\">")?;
    phs_put!(out, (req.tr("แผ่นติดตั้งระบบปฏิบัติการไผ่", "Phai OS's install images")))?;
    out.text("</h1>\n      </div>\n      <a rel=\"noopener\" target=\"_blank\" class=\"gh\" href=\"https://github.com/kirati-ai/phai-os\" title=\"")?;
    phs_put!(out, (req.tr("ดูโค้ดและความคืบหน้าบน GitHub", "The code and its progress on GitHub")))?;
    out.text("\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#share\"/></svg>GitHub</a>\n    </div>\n    <p class=\"lede\"><b>")?;
    phs_put!(out, ( alpha::name() ))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("มี 4 แผ่น ติดตั้งได้โดยไม่ต้องต่อเน็ต เลือกสองข้อ: ใช้เป็นเดสก์ท็อปหรือเซิร์ฟเวอร์ แล้วใช้เคอร์เนลไหน", "comes as four images, installed with no internet. Choose twice: Desktop or Server, then which kernel.")))?;
    out.text("</p>\n    <p class=\"lede\"><b>")?;
    phs_put!(out, (req.tr("รุ่นสำหรับลอง ยังไม่ใช่สำหรับงานจริง", "For trying, not for real work yet.")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("ใช้ในวงแลน อย่าเปิดสู่อินเทอร์เน็ต ข้อมูลอาจหาย และการติดตั้งจะล้างดิสก์ที่เลือกทั้งลูก (กู้คืนไม่ได้)", "Use it on a LAN, never open to the internet. Data may be lost, and installing erases the whole disk you choose; it cannot be undone.")))?;
    out.text("</p>\n    ")?;
    crate::phs_site::part_1_new157_part::render(req, out)?;
    out.text("\n    <div class=\"need\" id=\"choose\">\n      <h2><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#help\"/></svg>")?;
    phs_put!(out, (req.tr("เลือกแผ่นไหนดี", "Which one to take")))?;
    out.text("</h2>\n      <ul>\n        <li><b>")?;
    phs_put!(out, (req.tr("ไม่แน่ใจ", "Not sure")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("แผ่น 1 สำหรับคอมหรือโน้ตบุ๊กทั่วไป", "image 1, for an ordinary computer or laptop")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("ทำเครื่องกลางของออฟฟิศ", "The office's central machine")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("แผ่น 3", "image 3")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("อยากลองเคอร์เนลที่ไผ่เขียนเอง", "To try the kernel Phai wrote itself")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("แผ่น 2 หรือ 4 เปิดจากแท่ง USB ลองดูก่อนว่าเห็นอุปกรณ์ครบไหม แล้วค่อยติดตั้ง", "image 2 or 4. Start it from the USB stick first and see whether every device is there, then install")))?;
    out.text(" <a class=\"more\" href=\"/kernel\">")?;
    phs_put!(out, (req.tr("ลองอย่างไร", "How to try it")))?;
    out.text(" ›</a></li>\n      </ul>\n      <p>")?;
    phs_put!(out, (req.tr("เคอร์เนล คือส่วนล่างสุดของระบบ ที่คุยกับอุปกรณ์ในเครื่อง โปรแกรมเหมือนกันทั้งสองเคอร์เนล ต่างกันอย่างเดียว คือหนามไผ่ · Phai Security มีเฉพาะแผ่น 2 และ 4", "The kernel is the lowest part of the system, the one that talks to the hardware. The programs are the same with either, but for Phai Security, which is on images 2 and 4 alone.")))?;
    out.text("</p>\n    </div>\n    <div class=\"isos svc\" id=\"discs\">\n")?;
     for d in alpha::discs() { 
     let (id, who) = match d.n { 1 => ("desktop", req.tr("สำหรับลองไผ่บนคอมหรือโน้ตบุ๊กทั่วไป ไม่แน่ใจ เริ่มที่แผ่นนี้", "To try Phai on an ordinary computer or laptop. Not sure? Start here")), 2 => ("desktop-phai", req.tr("เคอร์เนลที่ไผ่เขียนเอง ลองจากแท่ง USB ก่อนว่าเห็นอุปกรณ์ครบไหม แล้วค่อยติดตั้ง", "The kernel Phai wrote itself. Try it from the USB stick first: if every device is there, install it")), 3 => ("server", req.tr("สำหรับลองทำเครื่องกลางของออฟฟิศในวงแลน ไม่แน่ใจ เลือกแผ่นนี้", "To try a central machine for the office, on its LAN. Not sure? Take this one")), _ => ("server-phai", req.tr("เคอร์เนลไผ่กับงานเซิร์ฟเวอร์ ลองจากแท่ง USB ก่อนว่าเห็นอุปกรณ์ครบไหม แล้วค่อยติดตั้ง", "Phai Kernel as a server. Try it from the USB stick first: if every device is there, install it")) }; 
    out.text("      <article class=\"iso\" id=\"")?;
    phs_put!(out, ( id ))?;
    out.text("\">\n        <img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/logo.svg") ))?;
    out.text("\" width=\"48\" height=\"48\" alt=\"\">\n        <h2>")?;
    phs_put!(out, ( d.n ))?;
    out.text(". ")?;
     if d.server { 
    phs_put!(out, (req.tr("เซิร์ฟเวอร์ไผ่", "Phai Server")))?;
     } else { 
    phs_put!(out, (req.tr("เดสก์ท็อปไผ่", "Phai Desktop")))?;
     } 
    out.text(" · ")?;
     if d.phai { 
    out.text("Phai Kernel")?;
     } else { 
    out.text("Linux Kernel")?;
     } 
    out.text("</h2>\n        <p>")?;
    phs_put!(out, ( who ))?;
    out.text("</p>\n        <p class=\"ver\">")?;
    phs_put!(out, (req.tr("รุ่น", "Release")))?;
    out.text(" <b>")?;
    phs_put!(out, ( if d.ready() { "Phai OS Alpha 1.5.6" } else { "Phai OS 1.5.6 Alpha" } ))?;
    out.text("</b></p>\n        <dl class=\"facts\">\n          <dt>")?;
    phs_put!(out, (req.tr("ข้างใน", "Inside")))?;
    out.text("</dt><dd>")?;
     if d.server { 
    phs_put!(out, (req.tr("จัดการเซิร์ฟเวอร์ หน้าเว็บผู้ดูแล แชร์ไฟล์ เว็บ จดหมาย DHCP DNS เครื่องพิมพ์กลาง และ VPN เปิดใช้ทีละอย่าง กับโปรแกรมของไผ่ 12 ตัว Firefox และ LibreOffice", "Server Manager, the admin web page, file sharing, web, mail, DHCP, DNS, shared printers and VPN, turned on one at a time; with 12 of Phai's programs, Firefox and LibreOffice")))?;
     } else { 
    phs_put!(out, (req.tr("โปรแกรมของไผ่ 12 ตัว เช่น ไฟล์ สมุดจด ดูรูป เพลง และวิดีโอ กับป่าไผ่ (ลงโปรแกรมจากค่ายอื่น) Firefox และ LibreOffice", "12 of Phai's programs, such as Files, Notes, Photos, Music and Video; Phai Universal (installs programs of other families), Firefox and LibreOffice")))?;
     } 
     if d.phai { 
    out.text(" ")?;
    phs_put!(out, (req.tr("และหนามไผ่ · Phai Security (ปิดอยู่จนกว่าจะเปิดเอง)", "and Phai Security (off until you turn it on)")))?;
     } 
    out.text("</dd>\n          <dt>")?;
    phs_put!(out, (req.tr("ยังไม่เสร็จ", "Not finished")))?;
    out.text("</dt><dd>")?;
     if d.phai && d.server { 
    phs_put!(out, (req.tr("ทุกข้อของแผ่น 3 และ Wi-Fi ใช้ได้จริงแล้วแค่ Intel 3165 และยังช้า พักเครื่องไม่ได้ เข้ารหัสดิสก์ไม่ได้ ต่อจอที่สองไม่ได้", "all that is said of image 3; Wi-Fi has worked on Intel 3165 only, slowly; no sleep, no disk encryption, no second screen")))?;
     } else if d.phai { 
    phs_put!(out, (req.tr("Wi-Fi ใช้ได้จริงแล้วแค่ Intel 3165 และยังช้า พักเครื่องไม่ได้ เข้ารหัสดิสก์ไม่ได้ ต่อจอที่สองไม่ได้", "Wi-Fi has worked on Intel 3165 only, slowly; no sleep, no disk encryption, no second screen")))?;
     } else if d.server { 
    phs_put!(out, (req.tr("ทำได้บางส่วน: แชร์ไฟล์ จดหมาย ไดเรกทอรี ใบรับรอง และเครื่องพิมพ์", "file sharing, mail, directory, certificates and printing are only partly done")))?;
     } else { 
    phs_put!(out, (req.tr("หน้าจอวาดด้วยซีพียู จึงกระตุกบ้าง ยังไม่มีเบราว์เซอร์และชุดสำนักงานของไผ่เอง", "the processor draws the screen, so it can stutter; no browser or office programs of Phai's own yet")))?;
     } 
    out.text("</dd>\n          <dt>")?;
    phs_put!(out, (req.tr("เครื่อง", "Machine")))?;
    out.text("</dt><dd>")?;
     if d.phai { 
    phs_put!(out, (req.tr("x86-64 · UEFI เท่านั้น · แรม 4 GB ขึ้นไป", "x86-64 · UEFI only · 4 GB of memory or more")))?;
     } else { 
    phs_put!(out, (req.tr("x86-64 · UEFI หรือ BIOS · แรม 2 GB ขึ้นไป", "x86-64 · UEFI or BIOS · 2 GB of memory or more")))?;
     } 
    out.text("</dd>\n          <dt>")?;
    phs_put!(out, (req.tr("เคอร์เนล", "Kernel")))?;
    out.text("</dt><dd>")?;
     if d.phai { 
    out.text("<b>")?;
    phs_put!(out, (req.tr("ปิดซอร์ส ใช้ฟรี", "Closed source, free to use")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("(ใบอนุญาตไผ่ 1.2)", "(Phai License 1.2)")))?;
     } else { 
    phs_put!(out, (req.tr("โอเพนซอร์ส (GPL-2.0)", "Open source (GPL-2.0)")))?;
     } 
    out.text("</dd>\n        </dl>\n")?;
     if d.ready() { 
    out.text("        <a rel=\"noopener\" target=\"_blank\" class=\"cta get\" href=\"")?;
    phs_put_url!(out, ( d.url() ))?;
    out.text("\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#install\"/></svg>")?;
    phs_put!(out, (req.tr("ดาวน์โหลด", "Download")))?;
    out.text(" ")?;
    phs_put!(out, ( d.gb() ))?;
    out.text("</a>\n        <a rel=\"noopener\" target=\"_blank\" class=\"file\" href=\"")?;
    phs_put_url!(out, ( d.url() ))?;
    out.text("\">")?;
    phs_put!(out, ( d.file ))?;
    out.text("</a>\n        <p class=\"sum\">SHA-256<code>")?;
    phs_put!(out, ( d.sha ))?;
    out.text("</code></p>\n")?;
     } else { 
    out.text("        <p class=\"not-yet\"><b>")?;
    phs_put!(out, (req.tr("ยังทำอยู่ ไม่เสร็จ", "Still being made, not finished")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("แผ่นนี้ยังไม่มีไฟล์ให้โหลด", "There is no file of this image to download yet.")))?;
    out.text("</p>\n")?;
     } 
    out.text("        <div class=\"svc-more\" hidden>\n")?;
     if d.server { 
    out.text("          <ul><li>")?;
    phs_put!(out, (req.tr("จัดการเซิร์ฟเวอร์ เปิดขึ้นเองเมื่อเข้าระบบ และมีหน้าเว็บผู้ดูแลเปิดจากเครื่องอื่นในวงแลน", "Server Manager opens by itself at sign-in; the admin web page opens from other computers on the LAN.")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("บริการที่เปิดใช้ได้ทีละอย่าง: แชร์ไฟล์ ไดเรกทอรี เว็บและ PHP จดหมาย DHCP DNS เครื่องพิมพ์กลาง ใบรับรอง VPN", "Services turned on one at a time: file sharing, directory, web and PHP, mail, DHCP, DNS, shared printers, certificates, VPN.")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("มีไฟร์วอลล์ สำรองข้อมูล และตั้งเวลาทำงาน โปรแกรมของไผ่ชุดเดียวกับเดสก์ท็อป กับ Firefox ESR, LibreOffice และเทอร์มินัล", "A firewall, backups and scheduled tasks; the same programs of Phai's as the Desktop, with Firefox ESR, LibreOffice and a terminal.")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("เข้าหน้าเว็บผู้ดูแลและแก้ระบบต้องมีรหัสจากมือถือด้วย ตั้งตอนติดตั้ง ข้ามไม่ได้", "The admin page and changing the system also need a code from a phone, set up while installing; that step cannot be skipped.")))?;
    out.text("</li></ul>\n")?;
     } else { 
    out.text("          <ul><li>")?;
    phs_put!(out, (req.tr("ไฟล์ สมุดจด เครื่องคิดเลข ดูรูป เพลง วิดีโอ ฟอนต์ คู่มือ ศูนย์โปรแกรม ผู้ใช้ ตั้งค่า และจับภาพจอ", "Files, Notes, Calculator, Photos, Music, Video, Fonts, Guide, Software, Users, Settings and Screenshot.")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("Firefox ESR, LibreOffice (Writer, Calc, Impress), เทอร์มินัล และไฟร์วอลล์", "Firefox ESR, LibreOffice (Writer, Calc, Impress), a terminal and a firewall.")))?;
    out.text("</li></ul>\n          <ul><li>")?;
     if d.phai { 
    phs_put!(out, (req.tr("ป่าไผ่ · Phai Universal ลงโปรแกรมจากค่ายอื่น ลองในเครื่องจำลองเท่านั้น", "Phai Universal installs programs of other families; tried in a virtual machine only.")))?;
     } else { 
    phs_put!(out, (req.tr("ป่าไผ่ · Phai Universal ลงโปรแกรมจากค่ายอื่น ยังไม่เคยลองทั้งระบบบนแผ่นนี้", "Phai Universal installs programs of other families; never tried as a whole on this image.")))?;
     } 
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("ลองใช้จากแท่ง USB ได้เลยโดยไม่แตะดิสก์ ชอบแล้วค่อยติดตั้ง", "Use it straight from the stick without touching the disk; install when you like it.")))?;
    out.text("</li></ul>\n")?;
     } 
    out.text("          <dl>\n            <dt>")?;
    phs_put!(out, (req.tr("ยังไม่เสร็จ", "Not finished")))?;
    out.text("</dt><dd>")?;
    phs_put!(out, (req.tr("ลงคู่กับระบบเดิมไม่ได้ เปิดแบบ Secure Boot ไม่ได้ เปิด zip ไม่ได้ ยังไม่มีแว่นขยาย และแป้นพิมพ์บนจอ เครื่องพิมพ์จริงและกล้องยังไม่เคยลอง", "No installing beside another system, no Secure Boot, no opening zip files; no magnifier or on-screen keyboard yet; real printers and cameras never tried.")))?;
    out.text("</dd>\n            <dt>")?;
    phs_put!(out, (req.tr("อาการที่เจอหลังทำแผ่น", "Found after it was made")))?;
    out.text("</dt><dd>")?;
     if d.phai { 
    phs_put!(out, (req.tr("สั่งปิดเครื่องแล้วเครื่องอาจไม่ดับ ค้างอยู่ที่หน้าปิดเครื่อง รอสองนาที ถ้ายังไม่ดับ กดปุ่มเปิดเครื่องค้างไว้จนดับ", "After Shut down the machine may not go off and stay on the closing screen. Wait two minutes; if it is still on, hold the power button until it goes off.")))?;
    out.text("<br>")?;
     } 
    phs_put!(out, (req.tr("หน้าจออาจเด้งกลับไปหน้าเข้าระบบเอง โปรแกรมที่เปิดอยู่จะปิดหมด งานที่ยังไม่บันทึกจะหาย บันทึกงานบ่อยๆ", "The desktop may fall back to the sign-in page by itself. Open programs close and unsaved work is lost: save often.")))?;
    out.text("<br>")?;
    phs_put!(out, (req.tr("แก้แล้วในอัปเดต 1.5.7 ลองในเครื่องจำลองแล้ว", "Mended in the 1.5.7 update, tried in a virtual machine.")))?;
    out.text("</dd>\n            ")?;
     if d.phai { 
    out.text("<dt>")?;
    phs_put!(out, (req.tr("เคอร์เนลไผ่", "Phai Kernel")))?;
    out.text("</dt><dd>")?;
     if alpha::WIFI_FILES { 
    phs_put!(out, (req.tr("Wi-Fi ใช้ได้กับ Intel 3165 แต่ช้า (0.3 ถึง 1.3 MB ต่อวินาที บนโน้ตบุ๊กเครื่องเดียว) และมีไดรเวอร์ของแท่ง USB Realtek RTL8821AU ที่ยังไม่เคยลองกับของจริง รุ่นอื่นใช้สาย LAN", "Wi-Fi: Intel 3165 works, slowly (0.3 to 1.3 MB a second, on one laptop); Realtek RTL8821AU USB sticks have a driver never tried on a real one; for others use a network cable.")))?;
     } else { 
    phs_put!(out, (req.tr("Wi-Fi ใช้ไม่ได้บนแผ่นนี้ ไดรเวอร์ของ Intel 3165 เขียนแล้ว แต่แผ่นไม่มีไฟล์ของผู้ผลิตการ์ดที่ต้องใช้คู่กัน ใช้สาย LAN ก่อน", "No Wi-Fi on this image: the driver for Intel 3165 is written, but the card maker's own file that it needs is not on it. Use a network cable.")))?;
     } 
    out.text(" ")?;
    phs_put!(out, (req.tr("ยังใหม่มาก พักเครื่องไม่ได้ · เข้ารหัสดิสก์ไม่ได้ · ต่อจอที่สองไม่ได้ · ตัวขับการ์ดจอมีแค่ของ Intel · อ่านแท่ง USB แบบ NTFS ไม่ได้ · เครื่องเกิน 16 เธรดอาจค้างตอนเปิด", "Still very new. No sleep, disk encryption or second screen. A graphics driver for Intel only. Cannot read NTFS sticks. A machine with more than 16 threads may hang while starting.")))?;
    out.text("</dd>\n            <dt>")?;
    phs_put!(out, (req.tr("ที่มาของไดรเวอร์", "Where drivers came from")))?;
    out.text("</dt><dd><ul><li>")?;
    phs_put!(out, (req.tr("LAN ของ Intel รุ่น I219: FreeBSD (รุ่น 8254x และ 82574 เขียนจากคู่มือของ Intel)", "Intel wired network, I219: FreeBSD (8254x and 82574 are written from Intel's manuals)")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("LAN ของ Intel รุ่น I225 และ I226: FreeBSD เฉพาะเลขรีจิสเตอร์และส่วนที่คุยกับ PHY", "Intel wired network, I225 and I226: FreeBSD, for the register numbers and the part that talks to the PHY only")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("LAN ของ Realtek รุ่น RTL8125: OpenBSD (รุ่น 8111/8168 ไม่ได้มาจากโค้ดนั้น)", "Realtek wired network, RTL8125: OpenBSD (8111/8168 does not come from that code)")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("Wi-Fi แท่ง USB ของ Realtek รุ่น RTL8821AU: FreeBSD (ในไฟล์ของเขามีส่วนที่มาจาก OpenBSD และ NetBSD)", "Realtek Wi-Fi USB sticks, RTL8821AU: FreeBSD (whose files hold parts from OpenBSD and NetBSD)")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("เครื่องอ่านการ์ด SD: OpenBSD, FreeBSD", "SD card readers: OpenBSD, FreeBSD")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("เครื่องอ่านการ์ดของ Realtek: OpenBSD", "Realtek card readers: OpenBSD")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("บลูทูธของ Intel รุ่นเก่า ส่วนคำสั่งและการส่งไฟล์เข้าชิป: FreeBSD", "Older Intel Bluetooth, its commands and sending the chip its file: FreeBSD")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("ทัชแพด Synaptics และวิธีรู้ว่าเป็นทัชแพดยี่ห้อไหน: OpenBSD (นิ้วที่สอง อ่านตาม FreeBSD)", "Synaptics touchpads, and telling whose touchpad it is: OpenBSD (the second finger read as FreeBSD does)")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("กล้อง USB: เขียนจากสเปก อ่านคู่กับ OpenBSD ตัวเลขและตารางตามของเขา", "USB cameras: written from the specification, read beside OpenBSD, with its numbers and tables")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("ช่อง USB ส่วนส่งข้อมูลต่อเนื่อง เช่น เสียงและกล้อง: เขียนจากสเปก เทียบกับ OpenBSD", "USB's steady streams, such as sound and cameras: written from the specification, compared with OpenBSD")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("เลขและรูปแบบคำสั่งของจอ: libdrm (ใบอนุญาต MIT)", "The numbers and forms of the screen's commands: libdrm (MIT licence)")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("เลขของปุ่มบนเครื่อง Dell: NetBSD", "The numbers of a Dell's own keys: NetBSD")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("Wi-Fi ของ Intel 3165: อ่านข้อเท็จจริงจาก OpenBSD และ FreeBSD ไม่ได้คัดโค้ด", "Intel 3165 Wi-Fi: facts read from OpenBSD and FreeBSD, no code copied")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("ไดรเวอร์อื่นเขียนจากคู่มือของผู้ผลิตและสเปก ไม่ได้คัดโค้ดจาก Linux", "The other drivers are written from makers' manuals and specifications; no code is copied from Linux")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("ไฟล์ Wi-Fi บนแผ่นเป็นของ Intel และ Realtek ไม่ได้มาจาก BSD มีใบอนุญาตของตัวเองอยู่บนแผ่น", "The Wi-Fi files on the disc are Intel's and Realtek's, not from the BSDs, their own licences on the disc")))?;
    out.text("</li></ul></dd>\n            <dt>")?;
    phs_put!(out, (req.tr("บันทึกบนแท่ง", "The log")))?;
    out.text("</dt><dd>")?;
    phs_put!(out, (req.tr("แผ่นนี้จดบันทึกลงแท่ง USB ที่ใช้ติดตั้ง (EFI/PHAI/log.txt) ว่าเครื่องมีอุปกรณ์อะไรและติดตั้งถึงไหน เปิดอ่านก่อนส่งแท่งให้ใคร ไผ่ไม่ได้ส่งไฟล์นี้ไปไหน", "This image writes a log on the stick it is installed from (EFI/PHAI/log.txt), of what devices the machine has and how the install went: read it before giving the stick to anyone. Phai sends it nowhere.")))?;
    out.text("</dd>")?;
     } 
    out.text("\n            ")?;
     if d.server { 
    out.text("<dt>")?;
    phs_put!(out, (req.tr("บริการ", "Services")))?;
    out.text("</dt><dd>")?;
    phs_put!(out, (req.tr("แชร์ไฟล์ จดหมาย ไดเรกทอรี ใบรับรอง และเครื่องพิมพ์ ทำได้บางส่วน Windows เครื่องจริงยังไม่เคยเข้ามาเปิดไฟล์ที่แชร์ ข้อมูลสำรองอยู่ในดิสก์ลูกเดียวกัน ให้คัดลอกไปเก็บที่อื่น", "File sharing, mail, directory, certificates and printing are only partly done; no real Windows computer has opened its shared files yet. Backups stay on the same disk: copy them elsewhere.")))?;
    out.text("</dd>")?;
     } 
    out.text("\n            ")?;
     if d.phai { 
    out.text("<dt>")?;
    phs_put!(out, (req.tr("หนามไผ่", "Phai Security")))?;
    out.text("</dt><dd>")?;
    phs_put!(out, (req.tr("สมุดที่เครื่องจดเองว่าโปรแกรมไหนเปิดไฟล์อะไร ส่งไปไหน และหนามหกข้อที่ห้ามโปรแกรมขนไฟล์ออก ปิดอยู่จนกว่าจะเปิดเองด้วยรหัสจากมือถือ ลองในเครื่องจำลองเท่านั้น ยังไม่มีหน้าถามก่อนส่ง", "A book the machine keeps by itself of which program opened what and sent it where, and six thorns that stop programs carrying files out. Off until you turn them on with your phone's code. Tried in a virtual machine only; it does not ask you before sending yet.")))?;
    out.text("</dd>")?;
     } 
    out.text("\n            <dt>")?;
    phs_put!(out, (req.tr("ไม่อยู่ในแผ่น", "Not on it")))?;
    out.text("</dt><dd>")?;
     if !d.phai { 
    phs_put!(out, (req.tr("หนามไผ่ (มีเฉพาะแผ่น Phai Kernel)", "Phai Security (only on the Phai Kernel images)")))?;
    out.text(" · ")?;
     } 
    phs_put!(out, (req.tr("เบราว์เซอร์ไผ่ สำนักงานไผ่ สตูดิโอไผ่ สตูดิโอฐานข้อมูลไผ่ รีโมทไผ่ ฐานข้อมูลไผ่ และภาษาไผ่ จะมีในรุ่นต่อๆ ไป", "Phai Browser, Phai Office, Phai Studio, Phai DB Studio, Phai Desk, Phai SQL and PHS: in later releases")))?;
    out.text("</dd>\n            <dt>")?;
    phs_put!(out, (req.tr("แรม", "Memory")))?;
    out.text("</dt><dd>")?;
     if d.phai { 
    phs_put!(out, (req.tr("4 GB ขึ้นไป แนะนำ 8 GB", "4 GB or more, 8 GB advised")))?;
     } else { 
    phs_put!(out, (req.tr("2 GB ขึ้นไป แนะนำ 4 GB", "2 GB or more, 4 GB advised")))?;
     } 
    out.text("</dd>\n            <dt>")?;
    phs_put!(out, (req.tr("ดิสก์", "Disk")))?;
    out.text("</dt><dd>")?;
     if d.phai { 
    phs_put!(out, (req.tr("20 GB ขึ้นไป ตั้งเป็น AHCI ไม่ใช่ RAID", "20 GB or more, set to AHCI, not RAID")))?;
     } else { 
    phs_put!(out, (req.tr("20 GB ขึ้นไป", "20 GB or more")))?;
     } 
    out.text("</dd>\n            <dt>")?;
    phs_put!(out, (req.tr("ลองแล้ว", "Tried")))?;
    out.text("</dt><dd>")?;
     match d.tried { alpha::Tried::Real => { 
    phs_put!(out, (req.tr("แผ่นนี้ติดตั้งและเปิดบนเครื่องจริงแล้วหนึ่งเครื่อง (โน้ตบุ๊ก Dell Vostro 14-5459)", "This image was installed and started on one real machine (a Dell Vostro 14-5459 laptop).")))?;
     } alpha::Tried::Virtual => { 
    phs_put!(out, (req.tr("แผ่นนี้ติดตั้งและเปิดในเครื่องจำลองแล้ว ยังไม่เคยลงเครื่องจริง", "This image was installed and started in a virtual machine, never on a real one.")))?;
     } alpha::Tried::No => { 
    phs_put!(out, (req.tr("แผ่นนี้ยังไม่มีผลลอง", "No result for this image yet.")))?;
     } } 
    out.text("\n            ")?;
     match d.n { 1 => { 
    phs_put!(out, (req.tr("รุ่นก่อนหน้า (1.0.1) ใช้ได้บนโน้ตบุ๊ก Dell เครื่องเดียว", "The release before (1.0.1) ran on one Dell laptop.")))?;
     } 2 => { 
    phs_put!(out, (req.tr("แผ่น 1.5.3 ใช้ได้บนโน้ตบุ๊ก Dell เครื่องเดียว", "The 1.5.3 image ran on one Dell laptop.")))?;
     } 3 => { 
    phs_put!(out, (req.tr("รุ่นก่อนหน้า (1.0) ใช้ได้บนโน้ตบุ๊ก Dell เครื่องเดียว", "The release before (1.0) ran on one Dell laptop.")))?;
     } _ => { 
    phs_put!(out, (req.tr("แผ่น 1.5.6 ที่ไผ่ทำใช้เอง ลงพีซี Gigabyte B760M แล้วหนึ่งเครื่อง", "Phai's own 1.5.6 image was installed on one Gigabyte B760M PC.")))?;
     } } 
    out.text("</dd>\n          </dl>\n        </div>\n      </article>\n")?;
     } 
    out.text("    </div>\n    <p class=\"note\">")?;
    phs_put!(out, (req.tr("แผ่น 2 และ 4: ระบบปฏิบัติการไผ่เป็นโอเพนซอร์ส แต่เคอร์เนลไผ่ ตัวติดตั้ง และตัวอ่านแท่ง USB ของสองแผ่นนี้ปิดซอร์ส ใช้ได้ฟรี และส่งต่อแผ่นที่ไผ่ปล่อยได้ถ้าไม่แก้ไข", "Images 2 and 4: Phai OS is open source, but Phai Kernel, its installer and its reader for USB sticks are closed source. They are free to use, and the images Phai released may be passed on unchanged.")))?;
    out.text("</p>\n    <p class=\"note\">")?;
    phs_put!(out, (req.tr("ไดรเวอร์บางตัวของเคอร์เนลไผ่ต่อยอดจากโค้ดของ FreeBSD และ OpenBSD ซึ่งใบอนุญาตของเขาอนุญาตให้นำมาใช้ได้ เราเขียนใหม่เป็นภาษา Rust และแนบประกาศลิขสิทธิ์ของผู้เขียนเดิมไว้บนแผ่น ขอบคุณทั้งสองโครงการครับ สองโครงการนี้ไม่ได้ร่วมทำหรือรับรอง Phai OS", "Some of Phai Kernel's drivers build on code from FreeBSD and OpenBSD, whose licences allow it. We rewrote it in Rust, and the original authors' copyright notices are on the disc. Our thanks to both projects. Neither took part in Phai OS or endorses it.")))?;
    out.text("</p>\n    <div class=\"isos one svc\">\n      <article class=\"iso\" id=\"phai-usb\"><img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/family/phai-usb.png") ))?;
    out.text("\" width=\"48\" height=\"48\" alt=\"\"><h2>")?;
    phs_put!(out, (req.tr("ทำ USB ไผ่ · Phai USB", "Phai USB")))?;
    out.text("</h2><p>")?;
    phs_put!(out, (req.tr("โปรแกรมทำ USB ติดตั้งบน Windows โหลดแผ่น .iso ข้างบนไว้ก่อน เปิดโปรแกรมนี้ เสียบ USB แล้วกด ทำ USB ปุ่มเดียว", "Makes the install USB stick on Windows. Download an .iso above first, open this, plug in a stick and press Make USB: one button.")))?;
    out.text("</p>\n        ")?;
     if alpha::USB_TAKES_PHAI_KERNEL { 
    out.text("<p>")?;
    phs_put!(out, (req.tr("ใช้ได้กับทั้งสี่แผ่น", "It takes all four images.")))?;
    out.text("</p>")?;
     } else { 
    out.text("<p class=\"not-yet\"><b>")?;
    phs_put!(out, (req.tr("แผ่น Phai Kernel ยังเขียนด้วยโปรแกรมนี้ไม่ได้", "It cannot write the Phai Kernel images yet")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("แผ่น 2 และ 4 ตอนนี้เขียนได้จาก Linux ด้วยคำสั่ง dd", "Images 2 and 4 are written from Linux for now, with dd.")))?;
    out.text("</p>")?;
     } 
    out.text("\n        <p class=\"ver\">")?;
    phs_put!(out, (req.tr("รุ่น", "Release")))?;
    out.text(" <b>Phai USB ")?;
    phs_put!(out, ( alpha::USB_VERSION ))?;
    out.text("</b></p><dl><dt>")?;
    phs_put!(out, (req.tr("เครื่อง", "Machine")))?;
    out.text("</dt><dd>Windows · x86-64</dd></dl><a rel=\"noopener\" target=\"_blank\" class=\"cta get\" href=\"")?;
    phs_put_url!(out, ( alpha::USB_URL ))?;
    out.text("\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#install\"/></svg>")?;
    phs_put!(out, (req.tr("ดาวน์โหลด 7.6 MB", "Download 7.6 MB")))?;
    out.text("</a><a rel=\"noopener\" target=\"_blank\" class=\"file\" href=\"")?;
    phs_put_url!(out, ( alpha::USB_URL ))?;
    out.text("\">")?;
    phs_put!(out, ( alpha::USB_URL ))?;
    out.text("</a><p class=\"sum\">SHA-256<code>")?;
    phs_put!(out, ( alpha::USB_SHA ))?;
    out.text("</code></p><p>")?;
    phs_put!(out, (req.tr("Windows จะเตือนว่าไม่รู้จักผู้เผยแพร่ เพราะโปรแกรมยังไม่มีใบรับรองลายเซ็นโค้ด โหลดจากลิงก์นี้เท่านั้น", "Windows will say it does not know the publisher: the program has no code-signing certificate yet. Download it from this link only.")))?;
    out.text("</p><div class=\"svc-more\" hidden><ul><li>")?;
    phs_put!(out, (req.tr("ไฟล์เดียว ไม่ต้องติดตั้ง หาแผ่น .iso ของไผ่ในโฟลเดอร์ดาวน์โหลดและบนเดสก์ท็อปให้เอง", "One file, nothing to install. It finds Phai's .iso in Downloads and on the desktop by itself.")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("แสดงเฉพาะ USB แบบแท่ง ฮาร์ดดิสก์ในเครื่องและฮาร์ดดิสก์ USB เลือกไม่ได้", "Only USB sticks are offered; the computer's own disks and USB hard disks cannot be chosen.")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("ถามก่อนลบทุกครั้ง เขียนเสร็จแล้วอ่านกลับมาเทียบกับไฟล์จนครบ จึงบอกว่าเสร็จ", "It asks before erasing, and says done only after reading the whole stick back and comparing it with the file.")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("ข้อความในโปรแกรมมีภาษาไทยและอังกฤษ สลับได้ที่มุมขวาบน", "In Thai and English, changed at the top right.")))?;
    out.text("</li><li>")?;
    phs_put!(out, (req.tr("ถ้าขึ้นหน้า Windows protected your PC ให้กด More info แล้ว Run anyway จากนั้น Windows ถามสิทธิ์ตอนเขียน ให้กด ใช่", "If Windows protected your PC appears, press More info, then Run anyway. Windows asks for permission again when it writes: press Yes.")))?;
    out.text("</li></ul><dl><dt>USB</dt><dd>")?;
    phs_put!(out, (req.tr("4 GB ขึ้นไป ข้อมูลเดิมจะหายหมด", "4 GB or more; everything on it is erased")))?;
    out.text("</dd><dt>")?;
    phs_put!(out, (req.tr("ตอนนี้", "Now")))?;
    out.text("</dt><dd>")?;
    phs_put!(out, (req.tr("ลองเขียน USB จริงบน Windows 11 แล้วหนึ่งอัน ยังไม่ได้ลองบน Windows 10 ส่วน Linux ใช้คำสั่งในหน้าวิธีติดตั้ง", "Has written one real stick on Windows 11; not yet tried on Windows 10. On Linux, use the command on the install page.")))?;
    out.text("</dd></dl></div></article>\n    </div>\n    <div class=\"need\" id=\"stick\">\n      <h2><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#install\"/></svg>")?;
    phs_put!(out, (req.tr("โหลดแล้วทำอะไรต่อ", "After downloading")))?;
    out.text("</h2>\n      <ul>\n        <li><b>")?;
    phs_put!(out, (req.tr("ตรวจไฟล์", "Check the file")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("เทียบ SHA-256 กับบนการ์ดให้ตรงทุกตัว ใน PowerShell:", "compare its SHA-256 with the card, every letter. In PowerShell:")))?;
    out.text(" <code>Get-FileHash NAME.iso</code></li>\n        <li><b>")?;
    phs_put!(out, (req.tr("เขียนลง USB", "Write the stick")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("บน Windows ใช้ Phai USB บน Linux ใช้คำสั่ง dd ลากไฟล์ไปวางในแท่งเฉยๆ เปิดเครื่องไม่ขึ้น", "Phai USB on Windows, dd on Linux. Dragging the file onto the stick does not work.")))?;
    out.text("</li>\n        <li><b>")?;
    phs_put!(out, (req.tr("ลองก่อน", "Try it first")))?;
    out.text("</b> ")?;
    phs_put!(out, (req.tr("เปิดเครื่องจากแท่งแล้วกด ลองใช้ก่อน ดิสก์จะไม่ถูกแตะ", "start from the stick and press Try it first: no disk is touched")))?;
    out.text(" <a class=\"more\" href=\"/kernel\">")?;
    phs_put!(out, (req.tr("ไล่ดูอุปกรณ์อย่างไร", "What to check")))?;
    out.text(" ›</a></li>\n      </ul>\n      <p>")?;
    phs_put!(out, (req.tr("SHA-256 บอกว่าไฟล์มาครบไม่เพี้ยน แผ่นยังไม่ได้ลงลายเซ็นด้วยกุญแจออกรุ่นของไผ่ ไฟล์เก็บอยู่บน GitHub", "The SHA-256 shows the file arrived whole. The images are not yet signed with Phai's release key. The files are kept on GitHub.")))?;
    out.text("</p>\n      <div class=\"links left\"><a class=\"more\" href=\"/install\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#help\"/></svg>")?;
    phs_put!(out, (req.tr("วิธีติดตั้ง ทีละขั้น", "How to install, step by step")))?;
    out.text(" ›</a><a rel=\"noopener\" target=\"_blank\" class=\"more\" href=\"https://github.com/kirati-ai/phai-os/releases/tag/v1.0.1-preview\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#install\"/></svg>")?;
    phs_put!(out, (req.tr("รุ่นก่อนหน้า 1.0.1", "The release before, 1.0.1")))?;
    out.text(" ›</a></div>\n    </div>\n    <h2 class=\"list-h\" id=\"programs\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#grid\"/></svg><span>")?;
    phs_put!(out, (req.tr("โปรแกรมของไผ่", "Phai's programs,")))?;
    out.text(" <span class=\"hi\">")?;
    phs_put!(out, (req.tr("เขียนด้วย Rust", "written in Rust.")))?;
    out.text("</span><sup><a href=\"#n2\" class=\"info\" aria-label=\"")?;
    phs_put!(out, (req.tr("หมายเหตุ", "Note")))?;
    out.text("\">i</a></sup></span></h2>\n    ")?;
    crate::phs_site::part_2_programs_part::render(req, out)?;
    out.text("\n    <div class=\"links left\"><a class=\"more\" href=\"/install\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"")?;
    phs_put_url!(out, ( BUILD.asset("/icons.svg") ))?;
    out.text("#help\"/></svg>")?;
    phs_put!(out, (req.tr("วิธีติดตั้ง", "How to install")))?;
    out.text(" ›</a></div>\n  </div>\n</section>\n")?;
    out.text("</main>\n<footer class=\"gfoot\">\n  <div class=\"fwrap\">\n    <p class=\"notes-h\">")?;
    phs_put!(out, (req.tr("หมายเหตุ", "Notes")))?;
    out.text("</p>\n    <ol class=\"notes\">\n      <li id=\"n1\">")?;
    phs_put!(out, (req.tr("\"เสร็จ\" ในหน้านี้หมายถึงทดสอบบนเครื่องเสมือนแล้ว เดสก์ท็อปและเซิร์ฟเวอร์รุ่นก่อนหน้าติดตั้งและเปิดบนเครื่องจริงแล้วหนึ่งเครื่อง ความคืบหน้าราว 70% ของเซิร์ฟเวอร์และ 65% ของเดสก์ท็อป ตามสถานะในซอร์สโค้ด (docs/status.md)", "\"Done\" on this page means tried on a virtual machine; earlier releases of both editions were installed and started on one real machine. About 70 % of the server and 65 % of the desktop, by the status in the source (docs/status.md).")))?;
    out.text("</li>\n      <li id=\"n2\">")?;
    phs_put!(out, (req.tr("ในแผ่นยังมี Linux kernel (แผ่น Phai Kernel ใช้เคอร์เนลของไผ่แทน) โปรแกรมของ Alpine Linux และโปรแกรมของคนอื่น เช่น Firefox กับ LibreOffice และสคริปต์ shell ของไผ่เองบางส่วน ซึ่งไม่ใช่ Rust ของไผ่", "The image also holds the Linux kernel (Phai Kernel in its place on two of them), Alpine Linux's programs, others' programs such as Firefox and LibreOffice, and some shell scripts of Phai's own: these are not Phai's Rust.")))?;
    out.text("</li>\n      <li id=\"n3\">")?;
    phs_put!(out, (req.tr("หน่วยความจำที่เซิร์ฟเวอร์ใช้ตอนว่าง วัดบนเครื่องเสมือน 2 GB", "Memory the server uses when idle, measured on a 2 GB virtual machine.")))?;
    out.text("</li>\n      <li id=\"n4\">")?;
    phs_put!(out, (req.tr("ตัวเลขจากรายงานสาธารณะของผู้ผลิตระบบปฏิบัติการและเบราว์เซอร์รายใหญ่ (2019-2020) เรื่องสาเหตุของช่องโหว่ด้านความปลอดภัยที่แก้ไปแล้ว", "From large operating-system and browser makers' public reports (2019-2020) on the causes of the security holes they fixed.")))?;
    out.text("</li>\n    </ol>\n    <p class=\"gift\">")?;
    phs_put!(out, (req.tr("เราเรียนรู้มามากจากซอฟต์แวร์ที่คนอื่นแบ่งปัน จึงให้ซอฟต์แวร์ตระกูลไผ่แก่ทุกคนเป็นวิทยาทาน ใช้ เรียน และต่อยอดได้ฟรี", "We have learned a great deal from software others shared, so we give the Phai family of software to everyone as a gift of knowledge: free to use, to learn from and to build on.")))?;
    out.text("</p>\n    <h3 class=\"fam-h\">")?;
    phs_put!(out, (req.tr("ตระกูลไผ่", "The Phai family")))?;
    out.text("</h3>\n    <div class=\"family\">\n      <a rel=\"noopener\" target=\"_blank\" class=\"fam\" href=\"https://phai-studio.monrak.net/\"><img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/family/phai-studio.svg") ))?;
    out.text("\" alt=\"\" width=\"40\" height=\"40\" loading=\"lazy\"><span><b>")?;
    phs_put!(out, (req.tr("สตูดิโอไผ่ · Phai Studio", "Phai Studio")))?;
    out.text("</b><small>")?;
    phs_put!(out, (req.tr("ออกแบบและเขียนโปรแกรมด้วย Rust ลากวางหน้าจอ ทุกโปรแกรมของไผ่ทำผ่านที่นี่", "Design and write programs in Rust, screens by drag and drop; every Phai program is made here")))?;
    out.text("</small></span></a>\n      <a rel=\"noopener\" target=\"_blank\" class=\"fam\" href=\"https://phai-sql.monrak.net/\"><img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/family/phai-sql.svg") ))?;
    out.text("\" alt=\"\" width=\"40\" height=\"40\" loading=\"lazy\"><span><b>")?;
    phs_put!(out, (req.tr("ฐานข้อมูลไผ่ · Phai SQL", "Phai SQL")))?;
    out.text("</b><small>")?;
    phs_put!(out, (req.tr("ฐานข้อมูลของไผ่ เขียนด้วย Rust เข้ารหัสได้ มีเซิร์ฟเวอร์", "Phai's database in Rust: encrypted files and a server")))?;
    out.text("</small></span></a>\n      <a rel=\"noopener\" target=\"_blank\" class=\"fam\" href=\"https://phai-dbstudio.monrak.net/\"><img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/family/phai-dbstudio.png") ))?;
    out.text("\" alt=\"\" width=\"40\" height=\"40\" loading=\"lazy\"><span><b>")?;
    phs_put!(out, (req.tr("สตูดิโอฐานข้อมูลไผ่ · Phai DB Studio", "Phai DB Studio")))?;
    out.text("</b><small>")?;
    phs_put!(out, (req.tr("ดูและออกแบบฐานข้อมูล เขียน SQL วาดไดอะแกรม", "Look into and design databases, write SQL, draw diagrams")))?;
    out.text("</small></span></a>\n      <a rel=\"noopener\" target=\"_blank\" class=\"fam\" href=\"https://phai-erp.monrak.net/\"><img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/family/phai-erp.svg") ))?;
    out.text("\" alt=\"\" width=\"40\" height=\"40\" loading=\"lazy\"><span><b>")?;
    phs_put!(out, (req.tr("บัญชีไผ่ · Phai ERP", "Phai ERP")))?;
    out.text("</b><small>")?;
    phs_put!(out, (req.tr("ERP ภาษาไทย จัดซื้อ คลัง ผลิต ขาย บัญชี ภาษีไทย", "Thai ERP: purchasing, stock, production, sales, accounts, Thai tax")))?;
    out.text("</small></span></a>\n      <a rel=\"noopener\" target=\"_blank\" class=\"fam\" href=\"https://phai-desk.monrak.net/\"><img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/family/phai-desk.svg") ))?;
    out.text("\" alt=\"\" width=\"40\" height=\"40\" loading=\"lazy\"><span><b>")?;
    phs_put!(out, (req.tr("รีโมทไผ่ · Phai Desk", "Phai Desk")))?;
    out.text("</b><small>")?;
    phs_put!(out, (req.tr("รีโมตเข้าเครื่องในสำนักงาน พร้อมข้อมูลทุกเครื่องในหน้าเดียว", "Remote support for the office, every machine on one page")))?;
    out.text("</small></span></a>\n      <a rel=\"noopener\" target=\"_blank\" class=\"fam\" href=\"https://phai-phs.monrak.net/\"><img src=\"")?;
    phs_put_url!(out, ( BUILD.asset("/family/phai-phs.svg") ))?;
    out.text("\" alt=\"\" width=\"40\" height=\"40\" loading=\"lazy\"><span><b>")?;
    phs_put!(out, (req.tr("ภาษาไผ่ · PHS", "PHS")))?;
    out.text("</b><small>")?;
    phs_put!(out, (req.tr("เขียนเว็บด้วย Rust ติดตั้งบน Linux เครื่องไหนก็ได้", "Write the web in Rust, on any Linux")))?;
    out.text("</small></span></a>\n    </div>\n    <p class=\"copy\">Copyright © 2026 Phai Family by <a rel=\"noopener\" target=\"_blank\" href=\"https://www.monrak.net/\">Monrak Net</a> (")?;
    phs_put!(out, (req.tr("กีรติ กิจติคุณ", "Kirati Kittikhun")))?;
    out.text(") · ")?;
    phs_put!(out, (req.tr("ชื่อและเครื่องหมายไผ่สงวนไว้", "The name and mark Phai are reserved")))?;
    out.text("</p>\n  </div>\n</footer>\n")?;
    out.sign()?;
    out.text("</body>\n</html>\n")?;
    Ok(())
}
