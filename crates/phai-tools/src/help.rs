//! What `--help` says of each command, in English or (`--th`) Thai, with examples to type.

use crate::util::{thai, Out};

pub struct Help {
    name: &'static str,
    usage: &'static str,
    en: &'static str,
    th: &'static str,
    /// An option, what it does in English and in Thai.
    options: &'static [(&'static str, &'static str, &'static str)],
    examples: &'static [&'static str],
}

fn find(name: &str) -> Option<&'static Help> {
    ALL.iter().find(|h| h.name == name)
}

/// The one line of a command in both languages.
pub fn about(name: &str) -> (&'static str, &'static str) {
    find(name).map_or(("", ""), |h| (h.en, h.th))
}

pub fn show(name: &str) -> i32 {
    let mut out = Out::new("help");
    let Some(h) = find(name) else { return 0 };
    let t = thai();
    out.line(format!("{} {}", if t { "วิธีใช้:" } else { "Usage:" }, h.usage).as_bytes());
    out.line(if t { h.th } else { h.en }.as_bytes());
    if !h.options.is_empty() {
        out.put(b"\n");
    }
    for (o, en, th) in h.options {
        let say = if t { th } else { en };
        // options too long for their column stand on a line of their own
        if o.len() > 16 {
            out.line(format!("  {o}\n{:<19}{say}", "").as_bytes());
        } else {
            out.line(format!("  {o:<16} {say}").as_bytes());
        }
    }
    out.line(if t { "\nตัวอย่าง:" } else { "\nExamples:" }.as_bytes());
    for e in h.examples {
        out.line(format!("  {e}").as_bytes());
    }
    out.done(0)
}

const ALL: &[Help] = &[
    Help {
        name: "[",
        usage: "[ EXPRESSION ]",
        en: "Ask something of files, words and numbers: test with a ] at its end (phai-tools help test)",
        th: "ถามเรื่องไฟล์ ข้อความ หรือตัวเลข เหมือน test แต่ปิดท้ายด้วย ] (ดู phai-tools help test)",
        options: &[],
        examples: &["[ -f report.txt ] && echo yes"],
    },
    Help {
        name: "arch",
        usage: "arch",
        en: "The processor this machine has, as uname -m",
        th: "ซีพียูของเครื่องเป็นชนิดไหน",
        options: &[],
        examples: &["arch"],
    },
    Help {
        name: "awk",
        usage: "awk [-F SEP] [-v NAME=VALUE] PROGRAM|-f FILE [FILE|NAME=VALUE...]",
        en: "A small language for lines and their fields",
        th: "ภาษาเล็ก ๆ สำหรับจัดการบรรทัดและช่องข้อมูล",
        options: &[
            ("-F SEP", "between fields: a character or a pattern (blanks)", "ตัวคั่นช่อง ตัวเดียวหรือรูปแบบ (ช่องว่าง)"),
            ("-v NAME=VALUE", "give a variable a value first", "กำหนดค่าตัวแปรก่อนเริ่ม"),
            ("-f FILE, -e TEXT", "the program from a file; a piece of it", "อ่านโปรแกรมจากไฟล์, จากข้อความ"),
            ("/A/ {...}, BEGIN, END, A, B", "when: a line with A; before all; after; from A to B", "เมื่อไร: บรรทัดที่ตรง, ก่อน, หลัง, จาก A ถึง B"),
            ("$1 $NF $0 NR NF FS OFS RS", "fields, the line, its number, how many", "ช่อง, ทั้งบรรทัด, เลขบรรทัด, จำนวนช่อง"),
            ("print printf > >> | getline", "write, to a file or a command; read", "เขียนออก ลงไฟล์ ส่งให้คำสั่ง, อ่าน"),
            ("length substr index split sub gsub match sprintf tolower toupper", "for words", "เรื่องข้อความ"),
            ("int sqrt exp log sin cos atan2 rand srand and or xor compl lshift rshift", "for numbers", "เรื่องตัวเลข"),
            ("system close fflush strftime systime mktime", "commands, files, time", "คำสั่ง ไฟล์ เวลา"),
        ],
        examples: &["awk -F: '$3 >= 1000 { print $1 }' /etc/passwd", "awk '{ s += $2 } END { print s }' sales.txt"],
    },
    Help {
        name: "base64",
        usage: "base64 [-d] [-w N] [FILE]",
        en: "Bytes as plain letters, and back",
        th: "แปลงข้อมูลเป็นตัวอักษร base64 และแปลงกลับ",
        options: &[
            ("-d", "back to bytes", "แปลงกลับ"),
            ("-w N", "N letters a line (76); 0: all in one", "บรรทัดละ N ตัว, 0 ไม่ตัดบรรทัด"),
        ],
        examples: &["base64 photo.png"],
    },
    Help {
        name: "basename",
        usage: "basename NAME [ENDING]   |   basename -a [-s ENDING] NAME...",
        en: "A path's last name",
        th: "เอาเฉพาะชื่อสุดท้าย ตัดโฟลเดอร์ข้างหน้าออก",
        options: &[
            ("-a, -s ENDING", "many names; ENDING taken off each", "ให้หลายชื่อพร้อมกัน, ตัดท้ายชื่อนี้ออกด้วย เช่น .txt"),
            ("-z", "a NUL after each, not a new line", "คั่นด้วยไบต์ศูนย์แทนการขึ้นบรรทัด (ชื่อมีเว้นวรรคก็ไม่สับสน)"),
        ],
        examples: &["basename /home/somchai/plan.txt .txt"],
    },
    Help {
        name: "cat",
        usage: "cat [-nbvteAs] [FILE...]",
        en: "Print files one after another; - or no name is standard input",
        th: "แสดงไฟล์ต่อกันไป ถ้าไม่บอกชื่อหรือใส่ - จะอ่านจากที่ป้อนเข้ามา",
        options: &[
            ("-n, -b", "number every line; -b only lines with something in them", "ใส่เลขทุกบรรทัด, -b เฉพาะบรรทัดที่ไม่ว่าง"),
            ("-v, -t, -e, -A", "show what cannot be seen (^A, M-x); -t tabs, -e line ends, -A all", "แสดงตัวที่มองไม่เห็น, -t แท็บ, -e ท้ายบรรทัด, -A ทั้งหมด"),
            ("-T, -E, -u", "only tabs seen as ^I; only line ends seen as $; nothing (for scripts)", "แสดงแท็บเป็น ^I, แสดงท้ายบรรทัดเป็น $, ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
            ("-s", "many empty lines as one", "บรรทัดว่างติดกันเหลือบรรทัดเดียว"),
        ],
        examples: &["cat /etc/hosts", "cat part1 part2 > whole"],
    },
    Help {
        name: "chgrp",
        usage: "chgrp [-RhHLPvcf] GROUP FILE...",
        en: "Give files to a group",
        th: "เปลี่ยนกลุ่มเจ้าของไฟล์",
        options: OWNER,
        examples: &["chgrp staff report.txt", "chgrp -R staff /srv/share"],
    },
    Help {
        name: "chmod",
        usage: "chmod [-Rvcf] MODE FILE...",
        en: "Change who may read, write and run files",
        th: "เปลี่ยนสิทธิ์ว่าใครอ่าน เขียน หรือสั่งให้ทำงานได้",
        options: &[
            ("MODE", "755, or letters: u+x, go-w, a=rX, g=u", "755 หรือเป็นตัวอักษร เช่น u+x, go-w, a=rX, g=u"),
            ("-R", "folders and all in them; links inside are left alone; the old ones are not kept anywhere", "เปลี่ยนโฟลเดอร์ รวมทุกอย่างข้างใน (สิทธิ์เดิมไม่ได้จดไว้ให้) เจอลิงก์ก็ไม่ไปแตะของจริงที่ปลายทาง"),
            ("-v, -c, -f", "say each file; only those changed; no words for errors", "บอกทุกไฟล์, บอกเฉพาะที่เปลี่ยน, ไม่บอกข้อผิดพลาด"),
        ],
        examples: &["chmod +x backup.sh", "chmod -R u=rwX,go=rX /srv/www"],
    },
    Help {
        name: "chown",
        usage: "chown [-RhHLPvcf] OWNER[:GROUP] FILE...",
        en: "Give files to a person, and to a group",
        th: "เปลี่ยนเจ้าของไฟล์ และกลุ่ม",
        options: OWNER,
        examples: &["chown somchai report.txt", "chown -R somchai: /home/somchai", "chown :staff plan.txt"],
    },
    Help {
        name: "chroot",
        usage: "chroot DIR [CMD [ARG]...]",
        en: "Run a command with DIR as its /",
        th: "สั่งคำสั่งโดยให้มันเห็นโฟลเดอร์นี้เป็น / มองไม่เห็นข้างนอก",
        options: &[],
        examples: &["chroot /mnt /bin/sh"],
    },
    Help {
        name: "cksum",
        usage: "cksum [FILE]...",
        en: "A file's CRC and its size, as POSIX has it",
        th: "ตัวเลขตรวจว่าไฟล์เพี้ยนไหม (CRC) และขนาดไฟล์",
        options: &[],
        examples: &["cksum disk.img"],
    },
    Help {
        name: "cmp",
        usage: "cmp [-l | -s] [-n N] FILE1 [FILE2 [SKIP1 [SKIP2]]]",
        en: "Are two files the same, byte for byte",
        th: "เทียบสองไฟล์ทีละไบต์",
        options: &[
            ("-l", "every byte that differs", "บอกทุกไบต์ที่ต่าง"),
            ("-s", "say nothing, only the code: 0 the same, 1 not", "ไม่บอกอะไร ไม่พิมพ์อะไร ดูผลจากรหัสที่คืน: 0 เหมือนกัน, 1 ต่างกัน"),
            ("-n N", "the first N bytes only", "เฉพาะ N ไบต์แรก"),
        ],
        examples: &["cmp a.iso b.iso"],
    },
    Help {
        name: "comm",
        usage: "comm [-123] FILE1 FILE2",
        en: "Compare two sorted files: only in the first, only in the second, in both",
        th: "เทียบสองไฟล์ที่เรียงแล้ว: มีเฉพาะไฟล์แรก เฉพาะไฟล์สอง และทั้งคู่",
        options: &[
            ("-1, -2, -3", "leave that column out", "ไม่แสดงคอลัมน์นั้น"),
        ],
        examples: &["comm -12 old.txt new.txt"],
    },
    Help {
        name: "cp",
        usage: "cp [-arRdPLHpfinlsTuv] SOURCE... DEST   |   cp ... -t FOLDER SOURCE...",
        en: "Copy files and folders",
        th: "คัดลอกไฟล์และโฟลเดอร์",
        options: &[
            ("-r, -R", "folders and all in them", "คัดลอกโฟลเดอร์ รวมทุกอย่างข้างใน"),
            ("-a", "as they are: -r with links, owners, rights, times, ACLs", "เหมือนเดิมทุกอย่าง ทั้งลิงก์ เจ้าของ สิทธิ์ เวลา"),
            ("-p", "keep owner, rights, times, ACLs", "เก็บเจ้าของ สิทธิ์ และเวลาไว้"),
            ("-P -d, -L, -H", "links as links; all followed; only those named", "คัดลอกลิงก์เป็นลิงก์, ตามทุกลิงก์, ตามเฉพาะที่บอกชื่อ"),
            ("-i, -n, -f", "ask before writing over; never write over; whatever it takes (cannot be undone)", "ถามก่อนเขียนทับ, มีไฟล์อยู่แล้วก็ไม่ทับ, เขียนทับให้ได้ (ของเดิมหาย กู้คืนไม่ได้)"),
            ("-u", "only what is newer", "เฉพาะไฟล์ที่ใหม่กว่า"),
            ("-l, -s", "a link instead of a copy", "ทำลิงก์แทนการคัดลอก"),
            ("-T, -t FOLDER", "DEST is a name, not a folder to go into; copy into FOLDER", "ปลายทางเป็นชื่อ ไม่ใช่โฟลเดอร์, คัดลอกเข้าโฟลเดอร์นี้"),
            ("-v", "say each file", "บอกทุกไฟล์"),
        ],
        examples: &["cp report.txt backup/", "cp -a /home/somchai /media/usb/"],
    },
    Help {
        name: "cut",
        usage: "cut -f LIST [-d C] [-s] [FILE...]   |   cut -c LIST [FILE...]   |   cut -b LIST [FILE...]",
        en: "Parts of each line",
        th: "ตัดเอาบางส่วนของแต่ละบรรทัด",
        options: &[
            ("-f LIST, -d C", "fields (1,3-5) between C (a tab)", "ช่อง (1,3-5) คั่นด้วยตัวนี้ (แท็บ)"),
            ("-c LIST, -b LIST", "characters; bytes", "ตัวอักษร, ไบต์"),
            ("-s", "leave out lines without the separator", "ข้ามบรรทัดที่ไม่มีตัวคั่น"),
            ("-O TEXT", "write this between, not the separator", "ใช้ข้อความนี้คั่นตอนเขียน"),
            ("--complement", "all but those", "ทั้งหมดยกเว้นที่บอก"),
            ("-z, -n", "lines end with NUL; nothing (for scripts)", "แต่ละรายการจบด้วยไบต์ศูนย์ ไม่ใช่ขึ้นบรรทัด, ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
        ],
        examples: &["cut -d: -f1 /etc/passwd"],
    },
    Help {
        name: "date",
        usage: "date [-u] [-d TIME | -r FILE] [-R | -I[SPEC]] [+FORM]  |  date -s TIME",
        en: "The date and time, or any other by a form; sets the clock",
        th: "วันและเวลา หรือเวลาอื่นตามรูปแบบ และตั้งนาฬิกา",
        options: &[
            ("-u", "by UTC", "ตามเวลาสากล"),
            ("-d TIME", "this time, not now: '2026-12-30 08:00', @SECONDS, 08:00", "แสดงเวลานี้แทนตอนนี้: '2026-12-30 08:00', @วินาที, 08:00"),
            ("-D FORM", "how -d and -s are written: '%d/%m/%Y'", "รูปแบบของ -d และ -s"),
            ("-r FILE", "when a file was changed", "เวลาที่ไฟล์ถูกแก้"),
            ("-s TIME", "set the clock (root)", "ตั้งนาฬิกา (root)"),
            ("-R, -I[date hours minutes seconds]", "as in mail; as in ISO 8601", "แบบในจดหมาย, แบบ ISO 8601"),
            ("+FORM", "%Y %m %d %H %M %S %F %T %s %a %b %Z ...", "รูปแบบ: %Y ปี %m เดือน %d วัน %H ชั่วโมง %M นาที %S วินาที %F วันที่ %T เวลา %s วินาทีนับจากปี 1970 %a วันในสัปดาห์ %b ชื่อเดือน %Z เขตเวลา"),
        ],
        examples: &["date +%F"],
    },
    Help {
        name: "dd",
        usage: "dd [if=FILE] [of=FILE] [bs=N] [count=N] [skip=N] [seek=N] [conv=LIST] ...",
        en: "Copy by blocks, from and to anywhere in a file or a disk (it asks nothing: look twice at of=) (cannot be undone)",
        th: "คัดลอกข้อมูลดิบทีละก้อน ใช้กับไฟล์หรือทั้งดิสก์ก็ได้ เขียนทับ of= ทันทีไม่ถามก่อน (กู้คืนไม่ได้) ดูชื่อให้ดีสองรอบ",
        options: &[
            ("if=FILE, of=FILE", "from; to (cannot be undone)", "อ่านจากไหน, เขียนทับที่ไหน (ของเดิมตรงนั้นหาย กู้คืนไม่ได้)"),
            ("bs=N, ibs=N, obs=N", "bytes in a block, read and written; 512, 4k, 1M, 2x512", "ขนาดบล็อกเป็นไบต์, ตอนอ่าน, ตอนเขียน: 512, 4k, 1M, 2x512"),
            ("count=N, skip=N, seek=N", "blocks to copy; passed over in the first, in the second", "จำนวนบล็อก, ข้ามต้นทาง, ข้ามปลายทาง"),
            ("conv=notrunc fsync sync noerror swab lcase ucase excl nocreat", "the rest of the file stays; written to the disk; short blocks filled; on after an error; ...", "notrunc เก็บส่วนที่เหลือของไฟล์, fsync รอให้ลงดิสก์จริง, sync เติมบล็อกที่ไม่เต็ม, noerror อ่านพลาดก็ทำต่อ, swab สลับไบต์คู่, lcase/ucase ตัวเล็ก/ตัวใหญ่, excl ต้องยังไม่มีไฟล์, nocreat ไม่สร้างไฟล์"),
            ("iflag=fullblock skip_bytes count_bytes direct", "how it is read", "วิธีอ่าน: รอให้เต็มบล็อก, skip เป็นไบต์, count เป็นไบต์, อ่านจากดิสก์ตรง"),
            ("oflag=append seek_bytes direct sync dsync", "how it is written", "วิธีเขียน: ต่อท้าย, seek เป็นไบต์, ลงดิสก์ตรง, รอให้ลงดิสก์ทุกครั้ง"),
            ("status=none, status=noxfer", "say nothing; not how fast", "ไม่บอกอะไร, ไม่บอกความเร็ว"),
        ],
        examples: &["dd if=disc.iso of=/dev/sdX bs=4M conv=fsync"],
    },
    Help {
        name: "df",
        usage: "df [-PkmhTai] [-B SIZE] [-t TYPE] [FILE...]",
        en: "How much room each file system has",
        th: "ดูที่ว่างของแต่ละดิสก์",
        options: &[
            ("-h, -m, -k", "sizes people read; in MiB; in KiB (as it is without)", "ขนาดอ่านง่าย, เป็น MiB, เป็น KiB (ปกติ)"),
            ("-B SIZE", "in blocks of SIZE", "นับเป็นก้อนขนาดนี้"),
            ("-T, -t TYPE", "say the type; only this type", "บอกชนิด, เฉพาะชนิดนี้"),
            ("-i", "how many files, not bytes", "นับจำนวนไฟล์แทนขนาด"),
            ("-a", "those that hold nothing too", "แสดงที่ไม่มีเนื้อที่ด้วย"),
            ("-P", "always one line each", "หนึ่งบรรทัดต่อหนึ่งดิสก์เสมอ"),
        ],
        examples: &["df -h", "df /home"],
    },
    Help {
        name: "diff",
        usage: "diff [-u | -U N] [-qrsN] [-abBiw] [-tT] [-L NAME] [-S NAME] [--no-dereference] FILE1 FILE2",
        en: "What has to change in one to give the other (0 nothing, 1 something, 2 trouble)",
        th: "ต้องแก้อะไรในไฟล์แรกจึงจะได้ไฟล์ที่สอง (0 เหมือน, 1 ต่าง, 2 มีปัญหา)",
        options: &[
            ("-u, -U N", "with 3 lines around, with N: what patch reads", "มีบรรทัดรอบข้าง 3 หรือ N บรรทัด"),
            ("-r, -N", "folders and all in them; one that is missing is empty", "ทั้งโฟลเดอร์, ที่ไม่มีให้ถือว่าว่าง"),
            ("-q, -s", "only whether they differ; also say when they are the same", "บอกแค่ว่าต่าง, บอกที่เหมือนด้วย"),
            ("-i, -b, -w, -B", "passing over: case, how much space, all space, blank lines", "ไม่สน ตัวเล็กใหญ่, จำนวนช่องว่าง, ช่องว่าง, บรรทัดว่าง"),
            ("-a", "every file is text", "ถือว่าทุกไฟล์เป็นข้อความ"),
            ("-L NAME", "this name in the heading", "ใช้ชื่อนี้ที่หัวแทนชื่อไฟล์"),
            ("-S NAME", "begin at this name in the folder", "เทียบโฟลเดอร์โดยเริ่มที่ชื่อนี้"),
            ("-t, -T", "tabs as spaces; a tab before each line", "เปลี่ยนแท็บเป็นช่องว่าง, ใส่แท็บนำหน้าทุกบรรทัด"),
            ("--no-dereference", "links themselves, not what they lead to", "เทียบตัวลิงก์เอง ไม่ใช่ปลายทาง"),
            ("--normal, -d", "without marks round it (as it is without -u); nothing: it is as small as it can be", "แบบสั้นไม่มีบรรทัดรอบข้าง (ปกติ), ไม่มีผล ผลสั้นที่สุดอยู่แล้ว"),
        ],
        examples: &["diff -u old.conf new.conf"],
    },
    Help {
        name: "dirname",
        usage: "dirname NAME...",
        en: "The folder a path is in",
        th: "เอาเฉพาะโฟลเดอร์ที่ชื่อนั้นอยู่",
        options: &[
            ("-z", "a NUL after each, not a new line", "คั่นด้วยไบต์ศูนย์แทนการขึ้นบรรทัด (ชื่อมีเว้นวรรคก็ไม่สับสน)"),
        ],
        examples: &["dirname /home/somchai/plan.txt"],
    },
    Help {
        name: "dmesg",
        usage: "dmesg [-cCr] [-n LEVEL]",
        en: "What the kernel has said",
        th: "ข้อความจากเคอร์เนล",
        options: &[
            ("-c, -C", "and forget it; only forget it (cannot be undone)", "แสดงแล้วล้างทิ้ง, ล้างทิ้งโดยไม่แสดง (กู้คืนไม่ได้)"),
            ("-r", "as it is, with how much each matters", "แบบดิบ มีระดับความสำคัญ"),
            ("-n LEVEL", "on the console only below this level (1 to 8)", "แสดงบนจอเฉพาะที่สำคัญกว่าระดับนี้"),
            ("-D, -E", "nothing on the console from now on; as before again", "หยุดแสดงบนจอ, กลับมาแสดงตามเดิม"),
            ("-s N", "nothing: all is read (for scripts)", "ไม่มีผล อ่านทั้งหมดเสมอ (มีไว้ให้สคริปต์เดิม)"),
        ],
        examples: &["dmesg | tail"],
    },
    Help {
        name: "du",
        usage: "du [-ashcklmbx] [-d N] [-H | -L] [NAME]...",
        en: "How much of the disk files and folders take",
        th: "ไฟล์และโฟลเดอร์ใช้ที่เท่าไร",
        options: &[
            ("-s, -a, -d N", "only the sum of each; every file too; N folders deep", "เฉพาะยอดรวม, ทุกไฟล์, ลึก N ชั้น"),
            ("-h, -k, -m", "as people read it; in KiB; in MiB", "แบบอ่านง่าย, KiB, MiB"),
            ("-b", "how long they are, not what they take", "ความยาวจริงของไฟล์ ไม่ใช่ที่ที่ใช้บนดิสก์"),
            ("-c", "the sum of all", "ยอดรวมทั้งหมด"),
            ("-l", "a file with several names each time", "ไฟล์ที่มีหลายชื่อ นับทุกชื่อ"),
            ("-x", "this disk only", "เฉพาะดิสก์นี้"),
            ("-L, -H", "follow links; those given", "ตามลิงก์, เฉพาะที่ให้มา"),
        ],
        examples: &["du -sh ~/*"],
    },
    Help {
        name: "echo",
        usage: "echo [-neE] [WORD...]",
        en: "Write words",
        th: "เขียนข้อความออกมา",
        options: &[
            ("-n", "no new line at the end", "ไม่ขึ้นบรรทัดใหม่ท้ายสุด"),
            ("-e, -E", "\\n \\t \\0101 \\x41 are read; are left (as it is without)", "อ่าน \\n \\t \\0101 \\x41, ปล่อยไว้ตามเดิม (ปกติ)"),
        ],
        examples: &["echo hello"],
    },
    Help {
        name: "egrep",
        usage: "egrep [OPTIONS] PATTERN [FILE...]",
        en: "grep -E: lines an extended pattern is in",
        th: "grep -E: หาบรรทัดด้วยรูปแบบเต็ม (ใช้ + ? | ( ) ได้เลย)",
        options: &[],
        examples: &["egrep 'tea|coffee' menu.txt"],
    },
    Help {
        name: "env",
        usage: "env [-i] [-0] [-u NAME] [-C DIR] [NAME=VALUE]... [CMD [ARG]...]",
        en: "Run a command with other variables, or show them all",
        th: "สั่งคำสั่งด้วยตัวแปรอื่น หรือแสดงตัวแปรทั้งหมด",
        options: &[
            ("-i, -", "begin with none", "เริ่มโดยไม่มีตัวแปรเลย"),
            ("-u NAME", "without this one", "เอาตัวนี้ออก"),
            ("-0", "end each with NUL", "คั่นด้วยไบต์ศูนย์"),
            ("-C DIR", "in this folder", "ทำในโฟลเดอร์นี้"),
        ],
        examples: &["env LC_ALL=C sort list.txt"],
    },
    Help {
        name: "expr",
        usage: "expr EXPRESSION",
        en: "Work out numbers and words",
        th: "คิดเลขและข้อความ",
        options: &[
            ("A | B, A & B", "A or else B; A if both are something", "A หรือ B, A ถ้ามีทั้งคู่"),
            ("= != < <= > >=", "compared: 1 or 0", "เทียบกัน ได้ 1 หรือ 0"),
            ("+ - * / %", "whole numbers", "จำนวนเต็ม"),
            ("A : PATTERN", "how much matches from the beginning, or what \\( \\) held", "ตรงกันกี่ตัวจากต้น หรือส่วนใน \\( \\)"),
            ("length, substr, index, match", "of words", "เรื่องข้อความ"),
        ],
        examples: &["expr 6 '*' 7"],
    },
    Help {
        name: "false",
        usage: "false",
        en: "Do nothing, and end with 1",
        th: "ไม่ทำอะไร จบด้วยรหัส 1",
        options: &[],
        examples: &["false || echo no"],
    },
    Help {
        name: "fgrep",
        usage: "fgrep [OPTIONS] TEXT [FILE...]",
        en: "grep -F: lines a text is in, as it is written",
        th: "grep -F: หาบรรทัดที่มีข้อความนี้ตรงตัว",
        options: &[],
        examples: &["fgrep '1.5*' prices.txt"],
    },
    Help {
        name: "find",
        usage: "find [-H|-L] [PLACE...] [WHAT] [DO]",
        en: "Names in folders and all in them",
        th: "หาไฟล์ในโฟลเดอร์และทุกชั้นข้างใน",
        options: &[
            ("-H, -L", "follow links given; follow all links", "ตามลิงก์ที่ให้มา, ตามทุกลิงก์"),
            ("-name P, -iname P, -path P, -ipath P", "its name; in either case; all of its path (-wholename too); in either case: * ? [a-z]", "ชื่อ, ชื่อโดยตัวใหญ่ตัวเล็กถือว่าเหมือนกัน, ทั้งที่อยู่ (-wholename ก็ได้), ทั้งที่อยู่โดยตัวใหญ่ตัวเล็กถือว่าเหมือนกัน: * ? [a-z]"),
            ("-regex P, -lname P", "its path by a pattern; what a link says; -iregex, -ilname in either case", "ที่อยู่ตามรูปแบบ, ลิงก์ที่ชี้ไปที่นี้, -iregex -ilname ตัวใหญ่ตัวเล็กถือว่าเหมือนกัน"),
            ("-type f d l p c b s", "a file, a folder, a link, a pipe, devices, a socket", "ไฟล์ โฟลเดอร์ ลิงก์ ท่อส่งข้อมูล อุปกรณ์ทีละตัว อุปกรณ์ทีละก้อน ช่องคุย (socket)"),
            ("-size N[ckMG], -empty", "N of 512 bytes, or c bytes, k, M, G; nothing in it", "ขนาด N ก้อน (ก้อนละ 512 ไบต์) หรือเป็น c ไบต์ k M G, ไฟล์หรือโฟลเดอร์ว่าง"),
            ("-atime -amin, -ctime -cmin N", "the same of its reading; of any change to it", "แบบเดียวกันกับเวลาที่อ่าน, เวลาที่เปลี่ยนอะไรก็ตาม"),
            ("-newermt DATE", "changed after this date: '2026-12-30 08:00'", "แก้หลังวันเวลานี้"),
            ("-mtime N, -mmin N, -newer F", "changed N days, N minutes ago; after F was", "แก้เมื่อ N วัน, N นาที, ใหม่กว่าไฟล์ F"),
            ("-perm M, -user U, -group G", "rights: M just so, -M all, /M any; whose", "สิทธิ์ (M ตรงตัว, -M มีครบ, /M มีบางส่วน), เจ้าของ, กลุ่ม"),
            ("-nouser, -nogroup", "whose owner, whose group has no name here", "เจ้าของหรือกลุ่มที่ไม่มีชื่อในเครื่องนี้"),
            ("-readable, -writable, -executable", "what we may do with it", "ที่เราอ่านได้, เขียนได้, รันได้"),
            ("-links N, -inum N, -samefile F", "other names; its number; the same file as F", "มีกี่ชื่อ, เลขประจำไฟล์, เป็นไฟล์เดียวกับ F"),
            ("+N, -N", "more than N; less", "มากกว่า, น้อยกว่า"),
            ("-maxdepth N, -mindepth N, -xdev", "how deep; from how deep; this disk alone (-mount too)", "ลึกสุด, เริ่มที่ลึก, เฉพาะดิสก์นี้ (-mount ก็ได้)"),
            ("!, -a, -o, ( )", "not, and (as it is), or, together; -not -and -or too", "ไม่, และ (ปกติ), หรือ, จัดกลุ่ม; ใช้ -not -and -or ก็ได้"),
            ("-true, -false, -follow", "always; never; as -L", "จริงเสมอ, เท็จเสมอ, เหมือน -L"),
            ("-prune, -depth, -quit", "not into this one; what is in it first; stop", "ไม่เข้าไปดูในโฟลเดอร์นี้, ดูของข้างในก่อนตัวโฟลเดอร์, เจอแล้วหยุดเลย"),
            ("-print, -print0", "its path; with a NUL (as it is when nothing is said: -print)", "แสดงที่อยู่ (ไม่บอกอะไรก็คืออันนี้), คั่นด้วยไบต์ศูนย์"),
            ("-exec CMD {} ;  -exec CMD {} +", "run for each; for many at once", "สั่งคำสั่งนี้ทีละไฟล์, ทีละหลายไฟล์ ({} คือชื่อไฟล์)"),
            ("-ok CMD {} ;", "ask first", "ถามก่อนสั่ง"),
            ("-delete", "remove it (cannot be undone)", "ลบทุกอย่างที่หาเจอทันที ไม่ถามก่อน (กู้คืนไม่ได้) ลองแบบไม่ใส่ -delete ดูรายชื่อก่อน"),
        ],
        examples: &["find /home -name '*.jpg' -size +5M"],
    },
    Help {
        name: "flock",
        usage: "flock [-snxu] FILE CMD [ARG]...  |  flock [-snxu] FILE -c 'CMD' (or --command 'CMD')  |  flock [-snxu] FD",
        en: "Run a command while nobody else holds this lock",
        th: "สั่งคำสั่งโดยไม่ให้ทำซ้อนกัน ตัวที่มาทีหลังรอจนตัวแรกเสร็จ",
        options: &[
            ("-n", "do not wait: 1 when it is held", "ไม่รอ ถ้ามีคนทำอยู่ก็เลิก คืนรหัส 1"),
            ("-s, -x -e, -u", "together with others; alone (as it is); let go", "ให้ทำพร้อมกันได้หลายคน, ทีละคน (ปกติ), ปล่อยให้คนต่อไป"),
        ],
        examples: &["flock -n /run/backup.lock ./backup.sh"],
    },
    Help {
        name: "free",
        usage: "free [-bkmgh]",
        en: "How much memory is used and free",
        th: "หน่วยความจำที่ใช้และเหลือ",
        options: &[
            ("-b, -k, -m, -g", "in bytes, KiB, MiB, GiB", "หน่วยเป็นไบต์ KiB MiB GiB"),
            ("-h", "as people read it", "แบบอ่านง่าย"),
        ],
        examples: &["free -h"],
    },
    Help {
        name: "fsync",
        usage: "fsync [-d] FILE...",
        en: "Write a file's data to its disk now",
        th: "เขียนข้อมูลของไฟล์ลงดิสก์ทันที",
        options: &[("-d", "the data alone, not its times", "เฉพาะเนื้อไฟล์ ไม่รวมเวลาที่แก้")],
        examples: &["fsync ledger.db"],
    },
    Help {
        name: "grep",
        usage: "grep [-EFivwxnclLoqsHhrR] [-m N] [-A N] [-B N] [-C N] PATTERN|-e PATTERN|-f FILE [FILE...]",
        en: "The lines a pattern is in: 0 found, 1 not, 2 an error",
        th: "หาบรรทัดที่ตรงกับรูปแบบ: 0 เจอ 1 ไม่เจอ 2 ผิดพลาด",
        options: &[
            ("-E, -F", "extended patterns ( | + ? { } ); the text as it is", "รูปแบบเต็ม (ใช้ + ? | ( ) ได้เลย), ข้อความตรงตัว"),
            ("-G, -a, -y", "basic patterns (as it is); every file is text; as -i", "รูปแบบธรรมดา (ปกติ), ถือว่าทุกไฟล์เป็นข้อความ, เหมือน -i"),
            ("-i, -v, -w, -x", "either case; lines without it; whole words; whole lines", "ตัวใหญ่ตัวเล็กถือว่าเหมือนกัน, บรรทัดที่ไม่มี, ทั้งคำ, ทั้งบรรทัด"),
            ("-n, -c, -o", "the line's number; how many; only what matched", "เลขบรรทัด, นับจำนวน, เฉพาะส่วนที่ตรง"),
            ("-l, -L, -q", "names of files with it; without; nothing, only the code", "ชื่อไฟล์ที่มี, ที่ไม่มี, ไม่แสดงอะไร"),
            ("-r, -R", "folders and all in them; links followed too", "ทั้งโฟลเดอร์, ตามลิงก์ด้วย"),
            ("-H, -h, -s", "always, never the file's name; no words for files that cannot be read", "แสดงชื่อไฟล์เสมอ, ไม่แสดง, ไม่บอกไฟล์ที่อ่านไม่ได้"),
            ("-A N, -B N, -C N, -m N", "N lines after, before, both; stop after N", "บรรทัดหลัง, ก่อน, ทั้งคู่, หยุดหลังเจอ N บรรทัด"),
            ("-e, -f", "a pattern; patterns from a file", "รูปแบบ, อ่านรูปแบบจากไฟล์"),
        ],
        examples: &["grep -rn 'listen' /etc"],
    },
    Help {
        name: "groups",
        usage: "groups [NAME]",
        en: "The groups somebody is in",
        th: "กลุ่มที่คนนี้อยู่",
        options: &[],
        examples: &["groups somchai"],
    },
    Help {
        name: "gunzip",
        usage: "gunzip [-cfktv] [FILE.gz]...",
        en: "Files made small by gzip, whole again",
        th: "แตกไฟล์ที่ย่อด้วย gzip",
        options: &[
            ("-c, -k", "to stdout; keep FILE.gz too", "แสดงออกจอ, เก็บต้นฉบับไว้"),
            ("-f", "over a file that is there (cannot be undone)", "เขียนทับไฟล์ที่มีอยู่แล้ว (ของเดิมหาย กู้คืนไม่ได้)"),
            ("-t", "only see whether it is whole", "ตรวจว่าสมบูรณ์"),
            ("-v", "say the sizes", "บอกขนาด"),
            ("-n, -q", "nothing (for scripts)", "ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
        ],
        examples: &["gunzip notes.txt.gz"],
    },
    Help {
        name: "gzip",
        usage: "gzip [-cdfkntv] [-1...-9] [FILE]...",
        en: "Files made small: FILE becomes FILE.gz, its rights, owner and time kept",
        th: "ย่อไฟล์ให้เล็กลง: ไฟล์จะกลายเป็น ไฟล์.gz โดยสิทธิ์ เจ้าของ และเวลาคงเดิม",
        options: &[
            ("-c, -k", "to stdout; keep FILE too", "แสดงออกจอ, เก็บต้นฉบับไว้"),
            ("-d", "whole again, as gunzip", "แตกกลับ"),
            ("-1 ... -9", "fast ... small (6)", "เร็วแต่ใหญ่กว่า ... ช้าแต่เล็กกว่า (ปกติ 6)"),
            ("-f", "over a file that is there; to a terminal (cannot be undone)", "เขียนทับไฟล์ที่มีอยู่แล้ว (ของเดิมหาย กู้คืนไม่ได้) และยอมส่งออกจอ"),
            ("-t", "only see whether it is whole", "ตรวจว่าสมบูรณ์"),
            ("-v", "say the sizes", "บอกขนาด"),
            ("-n, -q", "nothing: no name and time are written ever", "ไม่มีผล: ไม่เคยเก็บชื่อและเวลาไว้ในไฟล์อยู่แล้ว"),
        ],
        examples: &["gzip -k notes.txt"],
    },
    Help {
        name: "head",
        usage: "head [-n N | -c N] [-qv] [FILE...]",
        en: "The first lines of files (10)",
        th: "แสดงบรรทัดแรก ๆ ของไฟล์ (10 บรรทัด)",
        options: &[
            ("-n N, -N", "N lines; -n -N all but the last N", "N บรรทัด, -n -N ทั้งหมดยกเว้น N บรรทัดท้าย"),
            ("-c N", "N bytes (4k, 1M); -c -N all but the last N", "N ไบต์ (4k, 1M), -c -N ทั้งหมดยกเว้น N ไบต์ท้าย"),
            ("-q, -v", "never, always the file's name above", "ไม่แสดงชื่อไฟล์, แสดงเสมอ"),
        ],
        examples: &["head -n 3 names.txt", "head -c 512 disk.img"],
    },
    Help {
        name: "hostname",
        usage: "hostname [-s] [-F FILE | NAME]",
        en: "This machine's name, or a new one until it restarts",
        th: "ดูชื่อเครื่อง หรือตั้งชื่อใหม่ ใช้ถึงแค่ปิดเครื่อง",
        options: &[
            ("-s", "up to its first dot", "เอาแค่ส่วนก่อนจุดแรก"),
            ("-F FILE", "the name that stands in this file", "ใช้ชื่อจากไฟล์นี้"),
        ],
        examples: &["hostname"],
    },
    Help {
        name: "id",
        usage: "id [-u | -g | -G] [-n] [-r] [NAME]...",
        en: "Who somebody is: their number, group and other groups",
        th: "เลขประจำตัว กลุ่ม และกลุ่มอื่นของคนนี้",
        options: &[
            ("-u, -g, -G", "only the number, the group, all groups", "เฉพาะเลขตัว, กลุ่ม, ทุกกลุ่ม"),
            ("-n", "names, not numbers", "เป็นชื่อ ไม่ใช่เลข"),
            ("-r", "the real one, not the one in effect", "ตัวจริงที่สั่ง ไม่ใช่ตัวที่ยืมสิทธิ์อยู่"),
        ],
        examples: &["id -un"],
    },
    Help {
        name: "install",
        usage: "install [-psv] [-m MODE] [-o USER] [-g GROUP] [-D] FILE... TO  |  install -d DIR...",
        en: "Copy files into place with their rights set, each there at once and whole",
        th: "คัดลอกไฟล์ไปวางพร้อมตั้งสิทธิ์ให้เลย ไฟล์ขึ้นมาครบทีเดียว ไม่มีช่วงครึ่ง ๆ กลาง ๆ",
        options: &[
            ("-m MODE, -o USER, -g GROUP", "rights (755), owner, group", "สิทธิ์ (ปกติ 755), เจ้าของ, กลุ่ม"),
            ("-d", "make folders", "สร้างโฟลเดอร์"),
            ("-D", "make the folders on the way", "สร้างโฟลเดอร์ระหว่างทาง"),
            ("-t DIR, -T", "into DIR; TO is a file", "วางลงโฟลเดอร์นี้, ปลายทางเป็นชื่อไฟล์ ไม่ใช่โฟลเดอร์"),
            ("-p", "keep the times", "เก็บเวลาเดิม"),
            ("-s", "without its symbols (strip)", "ตัดข้อมูลที่ใช้หาจุดผิดของโปรแกรมออก ไฟล์เล็กลง"),
            ("-v", "say each", "บอกทุกไฟล์"),
            ("-c", "nothing (for scripts)", "ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
        ],
        examples: &["install -Dm644 app.conf /etc/app/app.conf"],
    },
    Help {
        name: "kill",
        usage: "kill [-s SIGNAL | -SIGNAL] [--] PID...  |  kill -l [N]...",
        en: "Tell a process to end, or send it another signal",
        th: "สั่งให้โปรแกรมปิดตัว หรือส่งสัญญาณอื่น",
        options: &[
            ("-s SIGNAL, -9, -HUP", "this signal (TERM when nothing is said); 0 only asks if it is there; -9 ends it at once, unsaved work is lost", "ส่งสัญญาณนี้ (ไม่บอกคือขอให้ปิดดี ๆ), -9 ปิดทันที งานที่ยังไม่บันทึกหาย, 0 แค่ถามว่ายังทำงานอยู่ไหม"),
            ("-l", "the signals there are", "รายชื่อสัญญาณทั้งหมด"),
            ("PID", "a number; 0 our own group; -N the group N", "เลขของโปรแกรม (ดูจาก ps), 0 คือกลุ่มเดียวกับเรา, -N คือกลุ่ม N"),
        ],
        examples: &["kill -HUP 1234"],
    },
    Help {
        name: "killall",
        usage: "killall [-q] [-SIGNAL] NAME...  |  killall -l",
        en: "The same to every process of this name; unsaved work is lost",
        th: "สั่งทุกโปรแกรมที่ชื่อนี้ให้ปิดตัว (งานที่ยังไม่บันทึกหาย) หรือส่งสัญญาณอื่น",
        options: &[
            ("-q", "say nothing when there is none", "ไม่มีโปรแกรมชื่อนี้ก็ไม่ต้องเตือน"),
        ],
        examples: &["killall -HUP crond"],
    },
    Help {
        name: "link",
        usage: "link FILE NAME",
        en: "Give a file one more name",
        th: "ให้ไฟล์มีอีกชื่อหนึ่ง",
        options: &[],
        examples: &["link report.txt report-2.txt"],
    },
    Help {
        name: "ln",
        usage: "ln [-sfnTvLP] TARGET... NAME|FOLDER   |   ln [-sfv] TARGET",
        en: "Make links: another name for a file, or (-s) a pointer to it",
        th: "ทำลิงก์: ให้ไฟล์มีอีกชื่อหนึ่ง หรือ (-s) ทำทางลัดชี้ไปที่ไฟล์",
        options: &[
            ("-s", "a symbolic link", "ทำเป็นทางลัด ชี้ไปที่ไฟล์หรือโฟลเดอร์"),
            ("-f", "take the place of what is there, in one step (cannot be undone)", "ปลายทางมีชื่อนี้อยู่แล้วก็แทนที่ (ของเดิมหาย กู้คืนไม่ได้)"),
            ("-n, -T", "NAME is a name, even when it is a link to a folder, or a folder", "ถือว่าปลายทางเป็นชื่อ แม้เป็นลิงก์ไปโฟลเดอร์"),
            ("-t DIR", "all of them into DIR, named first", "ทำลิงก์ทั้งหมดไว้ในโฟลเดอร์นี้"),
            ("-L, -P", "of a link: what it leads to, or itself (as it is without)", "ถ้าต้นทางเป็นลิงก์: ตามไป หรือใช้ตัวลิงก์เอง (ปกติ)"),
            ("-v", "say each", "บอกทุกลิงก์ที่ทำ"),
        ],
        examples: &["ln -s /srv/share share", "ln -sfn release-2 current"],
    },
    Help {
        name: "logger",
        usage: "logger [-si] [-t TAG] [-p PLACE.LEVEL] [WORDS]...",
        en: "Write a line to the system's log",
        th: "จดลงบันทึกของระบบ",
        options: &[
            ("-t TAG", "who says it", "ชื่อผู้บอก"),
            ("-p PLACE.LEVEL", "daemon.err, user.notice (as it is), auth.warning ...", "มาจากไหนและสำคัญแค่ไหน: daemon.err, user.notice (ปกติ), auth.warning ..."),
            ("-s, -i", "on stderr too; with our number", "แสดงบนจอด้วย (stderr), ใส่เลขของโปรแกรม"),
        ],
        examples: &["logger -t backup -p user.info done"],
    },
    Help {
        name: "ls",
        usage: "ls [-1aACxdLHRFplinshrStXvcu] [-w WIDTH] [FILE...]",
        en: "List what is in folders",
        th: "แสดงรายชื่อในโฟลเดอร์",
        options: &[
            ("-g", "as -l, but not whose each is", "แบบ -l แต่ไม่บอกเจ้าของ"),
            ("-l, -h, -n", "all of each: rights, owner, size, date; sizes people read; numbers for names", "แสดงละเอียด, ขนาดอ่านง่าย, เจ้าของเป็นตัวเลข"),
            ("-a, -A", "names that begin with a dot too; -A without . and ..", "แสดงชื่อที่ขึ้นต้นด้วยจุดด้วย, -A ไม่รวม . กับ .."),
            ("-t, -S, -X, -v", "newest first; biggest first; by ending; by number", "ใหม่สุดก่อน, ใหญ่สุดก่อน, ตามนามสกุล, ตามตัวเลขในชื่อ"),
            ("-r", "the other way round", "กลับลำดับ"),
            ("-c, -u", "the time of the last change of anything, of the last reading", "ใช้เวลาที่เปลี่ยนล่าสุด, เวลาที่อ่านล่าสุด"),
            ("-R", "folders in folders too", "ลงไปทุกชั้น"),
            ("-d", "the folder itself, not what is in it", "ตัวโฟลเดอร์เอง ไม่ใช่ข้างใน"),
            ("-F, -p", "a mark after each: / folder, * program, @ link, | pipe; -p folders alone", "ใส่เครื่องหมายท้ายชื่อ, -p เฉพาะโฟลเดอร์"),
            ("-i, -s", "each file's number; the room it takes", "เลขประจำไฟล์, เนื้อที่ที่ใช้"),
            ("-1, -C, -x", "one a line; columns down; columns across", "บรรทัดละชื่อ, เรียงลง, เรียงขวาง"),
            ("-f", "as they come, in no order", "ไม่เรียงลำดับ"),
            ("-q", "a ? for what cannot be shown (on a terminal it is so)", "ตัวที่แสดงไม่ได้เป็น ? (บนจอเป็นอย่างนี้เอง)"),
            ("-T N", "nothing (for scripts)", "ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
            ("-w N", "as if the terminal were N columns wide", "จัดเหมือนจอกว้าง N ช่อง"),
            ("-L, -H", "links as what they lead to; only those named", "แสดงปลายทางของลิงก์, เฉพาะที่บอกชื่อ"),
            ("--full-time", "the whole date", "วันเวลาเต็ม"),
            ("--group-directories-first", "folders first", "โฟลเดอร์ขึ้นก่อน"),
            ("--color[=WHEN]", "always, never, auto", "ใส่สี"),
        ],
        examples: &["ls -lh", "ls -lt /var/log"],
    },
    Help {
        name: "md5sum",
        usage: "md5sum [-c [-sw]] [FILE]...",
        en: "MD5 sums, or files checked against a list of them (against accidents, never an attacker)",
        th: "ลายนิ้วมือของไฟล์แบบ MD5 หรือตรวจว่าไฟล์ยังตรงกับรายการที่จดไว้ (กันพลาด ไม่กันคนโจมตี)",
        options: &[
            ("-c", "check", "ตรวจ"),
            ("-s, -w, -q --quiet", "only the code; tell of lines that are no sum; only what fails", "ไม่พิมพ์อะไร ดูผลจากรหัสที่คืน, บอกบรรทัดที่ผิดรูป, บอกเฉพาะที่ไม่ตรง"),
            ("-b, -t", "nothing: bytes are bytes here", "ไม่มีผล อ่านตรงตัวเสมอ"),
        ],
        examples: &["md5sum -c list.md5"],
    },
    Help {
        name: "mkdir",
        usage: "mkdir [-pv] [-m MODE] FOLDER...",
        en: "Make folders",
        th: "สร้างโฟลเดอร์",
        options: &[
            ("-p", "those above it too; one there already is no error", "สร้างชั้นบนให้ด้วย มีอยู่แล้วก็ไม่เป็นไร"),
            ("-m MODE", "with these rights", "กำหนดสิทธิ์"),
            ("-v", "say each", "บอกทุกโฟลเดอร์"),
        ],
        examples: &["mkdir photos", "mkdir -p projects/2026/plans"],
    },
    Help { name: "mkfifo", usage: "mkfifo [-m MODE] NAME...", en: "Make named pipes", th: "สร้างท่อที่มีชื่อ", options: &[("-m MODE", "with these rights", "กำหนดสิทธิ์")], examples: &["mkfifo -m 600 /run/ask"] },
    Help {
        name: "mknod",
        usage: "mknod [-m MODE] NAME p   |   mknod [-m MODE] NAME b|c MAJOR MINOR",
        en: "Make a device's file, or a pipe (p)",
        th: "สร้างไฟล์ที่แทนอุปกรณ์ หรือท่อส่งข้อมูลระหว่างโปรแกรม (p)",
        options: &[("-m MODE", "with these rights", "กำหนดสิทธิ์")],
        examples: &["mknod -m 666 null c 1 3"],
    },
    Help {
        name: "mktemp",
        usage: "mktemp [-dqut] [-p DIR] [NAME.XXXXXX]",
        en: "A new file (or folder) that nobody else has, its name said",
        th: "สร้างไฟล์ชั่วคราวชื่อไม่ซ้ำใคร แล้วบอกชื่อ",
        options: &[
            ("-d", "a folder", "เป็นโฟลเดอร์"),
            ("-p DIR, -t", "in DIR; in $TMPDIR or /tmp", "ในโฟลเดอร์นี้, ใน $TMPDIR หรือ /tmp"),
            ("-q", "say nothing when it cannot", "ทำไม่ได้ก็ไม่บอก"),
            ("-u", "only a name, nothing made (somebody else may take it)", "บอกแค่ชื่อ ไม่สร้างไฟล์ (คนอื่นอาจใช้ชื่อนี้ก่อน)"),
        ],
        examples: &["mktemp -d"],
    },
    Help {
        name: "mount",
        usage: "mount [-t KIND] [-o OPTION,...] DEVICE DIR  |  mount DIR  |  mount -a  |  mount",
        en: "Put a disk's files under a folder, or show what is mounted",
        th: "ต่อดิสก์เข้ากับโฟลเดอร์ หรือดูว่าต่ออะไรอยู่",
        options: &[
            ("-t KIND", "ext4, vfat, tmpfs ... (found by itself when not said)", "ชนิดระบบไฟล์: ext4, vfat, tmpfs ... (ไม่บอกก็หาเอง)"),
            ("-o OPTION,...", "ro rw nosuid nodev noexec noatime remount bind loop offset=N ..., and the file system's own", "ตัวเลือก: ro อ่านอย่างเดียว, rw เขียนได้, noexec ห้ามรันโปรแกรม, nosuid, nodev, noatime, remount เปลี่ยนตัวเลือก, bind, loop ใช้ไฟล์แทนดิสก์, offset=N และตัวเลือกของระบบไฟล์เอง"),
            ("-r, -w", "read-only; to be written", "อ่านอย่างเดียว, เขียนได้"),
            ("-a, -O OPT", "all of /etc/fstab but noauto; with -t KIND or -O OPTION those that fit", "ทั้งหมดใน /etc/fstab ยกเว้นที่เขียน noauto ใส่ -t หรือ -O เพื่อเลือกเฉพาะที่ตรง"),
            ("--bind -B, --rbind -R, --move -M", "a folder at a second place; with all under it; taken there", "โฟลเดอร์เดียวกันสองที่, รวมข้างใน, ย้าย"),
            ("--make-shared, --make-slave, --make-private, --make-unbindable and --make-rshared, --make-rslave, --make-rprivate, --make-runbindable", "how other views see it", "โปรแกรมที่อยู่ในกล่องของตัวเองจะเห็นดิสก์ที่ต่อตรงนี้ไหม (มี r นำหน้าคือรวมทุกอย่างข้างใน)"),
            ("-L LABEL, -U UUID", "the disk with this label, this number", "หาดิสก์จากชื่อที่ตั้งไว้, จากเลขประจำดิสก์"),
            ("-f, -v, -i", "only try; say it; no mount.KIND", "ลองเฉยๆ ไม่ทำจริง, บอกผล, ไม่ใช้ตัวช่วย mount.ชนิด"),
            ("-n, -s", "nothing (for scripts)", "ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
        ],
        examples: &["mount -o ro /dev/sdb1 /mnt"],
    },
    Help {
        name: "mountpoint",
        usage: "mountpoint [-q] [-d | -n] DIR  |  mountpoint -x DEVICE",
        en: "Is something mounted on this folder",
        th: "โฟลเดอร์นี้มีดิสก์ต่ออยู่ไหม",
        options: &[
            ("-q", "say nothing, only the code", "ไม่พิมพ์อะไร ดูผลจากรหัสที่คืน"),
            ("-d, -x, -n", "the disk's number; a device's own; its name", "เลขดิสก์, เลขของอุปกรณ์, ชื่อ"),
        ],
        examples: &["mountpoint -q /mnt && echo yes"],
    },
    Help {
        name: "mv",
        usage: "mv [-finTv] SOURCE... DEST   |   mv ... -t FOLDER SOURCE...",
        en: "Move or rename files and folders, between disks too; a file of that name there is replaced (cannot be undone)",
        th: "ย้ายหรือเปลี่ยนชื่อไฟล์และโฟลเดอร์ ข้ามดิสก์ก็ได้ ถ้าปลายทางมีไฟล์ชื่อนี้อยู่จะถูกทับ (กู้คืนไม่ได้)",
        options: &[
            ("-i, -n, -f", "ask before writing over; never write over; do not ask", "ถามก่อนเขียนทับ, มีไฟล์อยู่แล้วก็ไม่ทับ, เขียนทับโดยไม่ถาม"),
            ("-T, -t FOLDER", "DEST is a name, not a folder to go into; move into FOLDER", "ปลายทางเป็นชื่อ ไม่ใช่โฟลเดอร์, ย้ายเข้าโฟลเดอร์นี้"),
            ("-v", "say each", "บอกทุกชิ้น"),
        ],
        examples: &["mv draft.txt report.txt", "mv *.jpg photos/"],
    },
    Help {
        name: "nice",
        usage: "nice [-n N] [CMD [ARG]...]",
        en: "Run a command so that others go first",
        th: "สั่งคำสั่งโดยยอมให้โปรแกรมอื่นได้เครื่องก่อน",
        options: &[
            ("-n N", "N more (10): 19 is last of all, below 0 is for root", "ยอมมากแค่ไหน: 19 หลังสุด, ต่ำกว่า 0 คือแซงคนอื่น (เฉพาะ root)"),
        ],
        examples: &["nice -n 19 gzip big.tar"],
    },
    Help {
        name: "nl",
        usage: "nl [-b a|t|n] [-v N] [-i N] [-w N] [-s TEXT] [FILE...]",
        en: "Number the lines",
        th: "ใส่เลขบรรทัด",
        options: &[
            ("-b a, t, n", "all; those with something in them (as it is without); none", "ทุกบรรทัด, เฉพาะที่ไม่ว่าง (ปกติ), ไม่ใส่"),
            ("-v N, -i N", "begin at N; go up by N", "เริ่มที่ N, เพิ่มทีละ N"),
            ("-w N, -s TEXT", "columns for the number; what stands after it", "ความกว้างของเลข, ตัวคั่นหลังเลข"),
        ],
        examples: &["nl -b a poem.txt"],
    },
    Help {
        name: "nohup",
        usage: "nohup CMD [ARG]...",
        en: "Run a command that goes on when the terminal is closed",
        th: "สั่งคำสั่งที่ทำต่อไป แม้ปิดหน้าต่างคำสั่งแล้ว",
        options: &[],
        examples: &["nohup ./long.sh &"],
    },
    Help {
        name: "nproc",
        usage: "nproc",
        en: "How many processors may be used",
        th: "ซีพียูมีกี่เธรดที่ใช้ได้",
        options: &[],
        examples: &["nproc"],
    },
    Help {
        name: "od",
        usage: "od [-A d|o|x|n] [-t KIND]... [-j N] [-N N] [-v] [-w[N]] [-bcdosx] [FILE]...",
        en: "Bytes written out as numbers or letters",
        th: "แสดงข้อมูลเป็นตัวเลขหรือตัวอักษร",
        options: &[
            ("-t KIND", "a c, or d o u x with 1 2 4 8, or f with 4 8: x1, d4, x1c", "แสดงเป็น a ชื่อ, c ตัวอักษร, d เลขมีลบ, o ฐานแปด, u เลขไม่มีลบ, x ฐานสิบหก (ตามด้วย 1 2 4 8 ไบต์), f ทศนิยม (4 8): x1, d4, x1c"),
            ("-A R", "the place in d, o, x, or not at all (n)", "ตำแหน่งเป็นเลขฐาน d สิบ, o แปด, x สิบหก หรือ n ไม่แสดง"),
            ("-j N, -N N", "pass over N bytes; show N", "ข้าม N ไบต์, แสดง N ไบต์"),
            ("-v", "lines that are the same too, not *", "บรรทัดที่ซ้ำก็แสดง ไม่ย่อเป็น *"),
            ("-b -c -d -o -s -x", "-t o1, c, u2, o2, d2, x2", "แบบย่อของ -t o1, c, u2, o2, d2, x2"),
        ],
        examples: &["od -An -tx1 -N16 file"],
    },
    Help {
        name: "paste",
        usage: "paste [-s] [-d LIST] [FILE...]",
        en: "Put files' lines side by side",
        th: "วางบรรทัดของหลายไฟล์ไว้ข้างกัน",
        options: &[
            ("-d LIST", "between them, in turn (a tab)", "ตัวคั่นเรียงกันไป (แท็บ)"),
            ("-s", "each file as one line", "แต่ละไฟล์เป็นบรรทัดเดียว"),
            ("-z", "lines end with NUL", "แต่ละรายการจบด้วยไบต์ศูนย์ ไม่ใช่ขึ้นบรรทัด"),
        ],
        examples: &["paste -d, names.txt phones.txt"],
    },
    Help {
        name: "pgrep",
        usage: "pgrep [-flanovx] [-P PID] [-s SID] [-u USER] [PATTERN]",
        en: "The numbers of processes by a pattern of their names",
        th: "หาเลขของโปรแกรมที่ทำงานอยู่ จากชื่อ",
        options: &[
            ("-f", "in the whole line it was started with", "หาจากทั้งบรรทัดคำสั่ง ไม่ใช่แค่ชื่อ"),
            ("-x", "the whole name must fit", "ต้องตรงทั้งชื่อ"),
            ("-l, -a", "its name too; its whole line", "บอกชื่อด้วย, บอกทั้งบรรทัดคำสั่ง"),
            ("-n, -o", "the newest, the oldest only", "ใหม่สุด, เก่าสุด"),
            ("-P PID, -s SID, -u USER, -U USER", "children of, of a session, whose", "เฉพาะที่โปรแกรมเลขนี้เปิด, ของรอบการใช้งานนี้, ของคนนี้"),
            ("-v", "all the others", "ตัวอื่นทั้งหมด"),
        ],
        examples: &["pgrep -a phai"],
    },
    Help {
        name: "pidof",
        usage: "pidof [-s] [-o PID] NAME...",
        en: "The numbers of the processes of this name",
        th: "เลขของทุกโปรแกรมที่ทำงานอยู่และชื่อนี้",
        options: &[
            ("-s", "only one", "บอกแค่ตัวเดียว"),
            ("-o PID", "not this one (%PPID: who asks)", "ยกเว้นเลขนี้ (%PPID คือตัวที่เรียกคำสั่งนี้)"),
        ],
        examples: &["pidof phaid"],
    },
    Help {
        name: "pkill",
        usage: "pkill [-SIGNAL] [-fxnoev] [-P PID] [-s SID] [-u USER] [PATTERN]",
        en: "Tell processes to end, by a pattern of their names; unsaved work is lost",
        th: "สั่งโปรแกรมที่ชื่อเข้ารูปแบบนี้ให้ปิดตัว (งานที่ยังไม่บันทึกหาย)",
        options: &[
            ("-SIGNAL", "this one (TERM)", "ส่งสัญญาณนี้แทน"),
            ("-e", "say which", "บอกว่าสั่งตัวไหนไปบ้าง"),
            ("-f, -x, -n, -o, -P, -s, -u, -U, -v", "as pgrep", "เหมือน pgrep"),
        ],
        examples: &["pkill -HUP -x phai-dns"],
    },
    Help {
        name: "printenv",
        usage: "printenv [-0] [NAME]...",
        en: "What variables say; all of them when none is named",
        th: "ดูค่าของตัวแปรที่บอกชื่อ ไม่บอกชื่อก็แสดงทั้งหมด",
        options: &[],
        examples: &["printenv PATH"],
    },
    Help {
        name: "printf",
        usage: "printf FORMAT [WORD...]",
        en: "Write words in a form",
        th: "เขียนข้อความตามรูปแบบ",
        options: &[
            ("%s %b %c", "a word; with its \\n read; its first byte", "ข้อความ, อ่าน \\n ข้างในด้วย, ไบต์แรก"),
            ("%d %u %o %x", "a number: whole, not below 0, octal, hexadecimal", "จำนวนเต็ม, ไม่ติดลบ, ฐานแปด, ฐานสิบหก"),
            ("%f %e %g", "a number with a point", "เลขทศนิยม"),
            ("%-10s %05d %.2f", "its width, zeros before, places after the point", "ความกว้าง, เติมศูนย์, จำนวนทศนิยม"),
        ],
        examples: &["printf '%-10s %5.2f\\n' tea 25"],
    },
    Help {
        name: "ps",
        usage: "ps [-f] [-T] [-w] [-p PID,...] [-u USER] [-o COL[=HEAD],...]",
        en: "The processes there are",
        th: "โปรแกรมที่ทำงานอยู่ตอนนี้",
        options: &[
            ("-o COL,...", "these columns: pid ppid user group comm args time etime stat nice vsz rss tty ...", "เลือกคอลัมน์: pid ppid user group comm args time etime stat nice vsz rss tty ..."),
            ("-p PID, -u USER", "only these; only theirs", "เฉพาะเลขนี้, เฉพาะของคนนี้"),
            ("-f", "whose, its parent, since when", "แบบละเอียด: ของใคร, ใครเปิด, เริ่มเมื่อไร"),
            ("-T", "each thread", "แยกให้เห็นทุกเธรด (งานย่อยในโปรแกรม)"),
            ("-w", "lines longer than the terminal", "ไม่ตัดบรรทัดยาว"),
            ("-A, -e", "everybody's processes (as it is)", "ของทุกคน (ปกติเป็นอย่างนี้)"),
        ],
        examples: &["ps -o pid,user,args"],
    },
    Help {
        name: "pwd",
        usage: "pwd [-L | -P]",
        en: "The folder this is in",
        th: "โฟลเดอร์ที่อยู่ตอนนี้",
        options: &[
            ("-L", "as it was come to, links and all (as it is when nothing is said)", "ตามทางที่เข้ามา ผ่านลิงก์ก็บอกชื่อลิงก์ (ปกติเป็นอย่างนี้)"),
            ("-P", "without links", "ที่อยู่จริง ไม่ผ่านลิงก์"),
        ],
        examples: &["pwd"],
    },
    Help {
        name: "readlink",
        usage: "readlink [-fem] [-nvz] NAME...",
        en: "What a link says; with -f where it ends",
        th: "ลิงก์นี้ชี้ไปที่ไหน หรือที่อยู่จริงของไฟล์ (-f)",
        options: &[
            ("-f", "the whole path from /, all links followed", "ที่อยู่เต็มของไฟล์จริง ตามลิงก์ไปจนสุด"),
            ("-e, -m", "the same; all must be there; nothing need be", "ทุกโฟลเดอร์และไฟล์ต้องมีอยู่จริง, ไม่มีอยู่ก็ได้"),
            ("-n, -z", "no line end; NUL", "ไม่ขึ้นบรรทัดใหม่, คั่นด้วยไบต์ศูนย์"),
            ("-v", "say why not", "บอกเหตุผลถ้าไม่ได้"),
            ("-q, -s", "say nothing when it cannot (as it is)", "ทำไม่ได้ก็ไม่บอก (ปกติเป็นอย่างนี้)"),
        ],
        examples: &["readlink -f /usr/bin/sh"],
    },
    Help {
        name: "realpath",
        usage: "realpath [-eEmqz] NAME...",
        en: "The whole path from /, without links",
        th: "ที่อยู่เต็มของไฟล์จริง เริ่มจาก / ไม่ผ่านลิงก์",
        options: &[
            ("-e", "all of it must be there (as it is when nothing is said)", "ทุกชั้นต้องมีจริง (ปกติเป็นอย่างนี้)"),
            ("-E, -m", "the last name may be missing; anything may", "ชื่อท้ายไม่มีก็ได้, ไม่มีอะไรก็ได้"),
            ("-q", "say nothing of what is missing", "ชื่อที่ไม่มีก็ไม่ต้องบอก"),
        ],
        examples: &["realpath ../notes.txt"],
    },
    Help {
        name: "renice",
        usage: "renice [-n] N [-p | -g | -u] ID...",
        en: "Let running processes go first or last",
        th: "เปลี่ยนว่าโปรแกรมที่ทำงานอยู่จะได้เครื่องก่อนหรือหลังคนอื่น",
        options: &[
            ("-n", "N more than now, not N itself", "เพิ่มจากเดิม ไม่ใช่ตั้งเป็น N"),
            ("-p, -g, -u", "processes, groups, people", "โปรแกรมเลขนี้, ทั้งกลุ่ม, ทุกโปรแกรมของคนนี้"),
        ],
        examples: &["renice 10 -p 1234"],
    },
    Help {
        name: "rm",
        usage: "rm [-rRfidv] FILE...",
        en: "Remove files for good. Never / . or .. (cannot be undone)",
        th: "ลบไฟล์ถาวร ไม่มีถังขยะ (กู้คืนไม่ได้) ไม่ลบ / . และ .. ไม่ว่ากรณีใด",
        options: &[
            ("-r, -R", "folders and all in them; links are removed, never followed (cannot be undone)", "ลบโฟลเดอร์ รวมทุกอย่างข้างใน (กู้คืนไม่ได้) เจอลิงก์ก็ลบแค่ลิงก์ ไม่ไปลบของจริงที่ปลายทาง"),
            ("-i", "ask before each", "ถามก่อนลบทุกครั้ง"),
            ("-f", "do not ask; what is not there is no error", "ไม่ถามก่อนลบ ไม่มีไฟล์นั้นอยู่ก็ไม่เตือน"),
            ("-d", "empty folders too", "ลบโฟลเดอร์ที่ว่างอยู่ได้ด้วย"),
            ("-v", "say each", "บอกชื่อทุกอย่างที่ลบ"),
        ],
        examples: &["rm old.txt", "rm -r old-photos"],
    },
    Help {
        name: "rmdir",
        usage: "rmdir [-p] FOLDER...",
        en: "Remove empty folders",
        th: "ลบโฟลเดอร์ที่ว่างอยู่ (มีของข้างในจะไม่ลบ)",
        options: &[("-p", "those above it too, while they are empty", "ลบโฟลเดอร์ชั้นบนที่ว่างตามไปด้วย"), ("--ignore-fail-on-non-empty", "one with something in it is no error", "เจอโฟลเดอร์ที่ไม่ว่างก็ข้ามไป ไม่ถือว่าผิดพลาด")],
        examples: &["rmdir empty", "rmdir -p a/b/c"],
    },
    Help {
        name: "run-parts",
        usage: "run-parts [-a ARG]... [-u MASK] [--reverse] [--test | --list] [--exit-on-error] DIR",
        en: "Run every program in a folder, by name",
        th: "สั่งทุกโปรแกรมในโฟลเดอร์ เรียงตามชื่อ",
        options: &[
            ("-a ARG", "give this to each", "ส่งค่านี้ให้ทุกตัว"),
            ("-t --test, --list", "only say which", "บอกแค่ว่าตัวไหน"),
            ("--reverse", "from the last", "จากท้าย"),
            ("--exit-on-error", "stop at the first that fails", "หยุดเมื่อมีตัวที่ผิด"),
        ],
        examples: &["run-parts /etc/periodic/daily"],
    },
    Help {
        name: "sed",
        usage: "sed [-nEs] [-i[ENDING]] SCRIPT|-e SCRIPT|-f FILE [FILE...]",
        en: "Change text line by line",
        th: "แก้ข้อความทีละบรรทัด",
        options: &[
            ("-n, -E -r", "print only when told (p); extended patterns", "แสดงเฉพาะที่สั่ง p, รูปแบบเต็ม (ใช้ + ? | ( ) ได้เลย)"),
            ("-i[ENDING]", "change the files themselves; the old kept with ENDING; without an ending the old is not kept (cannot be undone)", "แก้ลงไฟล์จริงเลย ใส่ท้ายชื่อ เช่น -i.bak จะเก็บของเดิมไว้ให้ ไม่ใส่คือไม่เก็บ (กู้คืนไม่ได้)"),
            ("-s", "each file by itself: $ is each one's last line", "แยกแต่ละไฟล์: $ คือบรรทัดสุดท้ายของไฟล์นั้น"),
            ("s/A/B/gI2pw", "A by B: all, either case, the 2nd, print, write", "เปลี่ยน A เป็น B: ทุกที่, ตัวใหญ่ตัวเล็กถือว่าเหมือนกัน, ตัวที่ 2, แสดง, เขียน"),
            ("d p q = l", "take the line away; print; end; its number; what cannot be seen", "ลบบรรทัด, แสดง, จบ, เลขบรรทัด, แสดงตัวที่มองไม่เห็น"),
            ("a i c TEXT, r w FILE, y/ab/cd/", "after, before, instead; a file read, written; letters for letters", "แทรกหลัง, ก่อน, แทนที่, อ่าน เขียนไฟล์, เปลี่ยนตัวต่อตัว"),
            ("n N D P g G h H x, b t T :", "the next line; the space held; go to a name", "บรรทัดถัดไป, ที่พักข้อความ, กระโดด"),
            ("3 $ /A/ 2,5 /A/,/B/ 1~2 !", "which lines", "เลือกบรรทัด"),
        ],
        examples: &["sed 's/colour/color/g' story.txt", "sed -i 's/^#Port 22/Port 2222/' sshd_config"],
    },
    Help {
        name: "seq",
        usage: "seq [-w] [-s TEXT] [FIRST [STEP]] LAST",
        en: "Count",
        th: "นับเลข",
        options: &[
            ("-w", "all as wide as the widest", "กว้างเท่ากันทุกตัว"),
            ("-s TEXT", "between them, not a new line", "คั่นด้วยข้อความนี้"),
        ],
        examples: &["seq 1 2 9"],
    },
    Help {
        name: "setsid",
        usage: "setsid [-c] CMD [ARG]...",
        en: "Run a command in a session of its own",
        th: "สั่งคำสั่งแยกจากหน้าต่างนี้ ปิดหน้าต่างแล้วยังทำต่อ",
        options: &[
            ("-c", "this terminal becomes its own", "ให้คำสั่งนั้นรับแป้นพิมพ์ของจอนี้แทน"),
        ],
        examples: &["setsid ./server"],
    },
    Help {
        name: "sha1sum",
        usage: "sha1sum [-c [-sw]] [FILE]...",
        en: "SHA-1 sums, or files checked against a list of them (against accidents, never an attacker)",
        th: "ลายนิ้วมือของไฟล์แบบ SHA-1 หรือตรวจว่าไฟล์ยังตรงกับรายการที่จดไว้ (กันพลาด ไม่กันคนโจมตี)",
        options: &[
            ("-c", "check", "ตรวจ"),
            ("-s, -w, -q --quiet", "only the code; tell of lines that are no sum; only what fails", "ไม่พิมพ์อะไร ดูผลจากรหัสที่คืน, บอกบรรทัดที่ผิดรูป, บอกเฉพาะที่ไม่ตรง"),
            ("-b, -t", "nothing: bytes are bytes here", "ไม่มีผล อ่านตรงตัวเสมอ"),
        ],
        examples: &["sha1sum file"],
    },
    Help {
        name: "sha256sum",
        usage: "sha256sum [-c [-sw]] [FILE]...",
        en: "SHA-256 sums, or files checked against a list of them",
        th: "ลายนิ้วมือของไฟล์แบบ SHA-256 หรือตรวจว่าไฟล์ยังตรงกับรายการที่จดไว้",
        options: &[
            ("-c", "check", "ตรวจ"),
            ("-s, -w, -q --quiet", "only the code; tell of lines that are no sum; only what fails", "ไม่พิมพ์อะไร ดูผลจากรหัสที่คืน, บอกบรรทัดที่ผิดรูป, บอกเฉพาะที่ไม่ตรง"),
            ("-b, -t", "nothing: bytes are bytes here", "ไม่มีผล อ่านตรงตัวเสมอ"),
        ],
        examples: &["sha256sum -c SHA256SUMS"],
    },
    Help {
        name: "sha512sum",
        usage: "sha512sum [-c [-sw]] [FILE]...",
        en: "SHA-512 sums, or files checked against a list of them",
        th: "ลายนิ้วมือของไฟล์แบบ SHA-512 หรือตรวจว่าไฟล์ยังตรงกับรายการที่จดไว้",
        options: &[
            ("-c", "check", "ตรวจ"),
            ("-s, -w, -q --quiet", "only the code; tell of lines that are no sum; only what fails", "ไม่พิมพ์อะไร ดูผลจากรหัสที่คืน, บอกบรรทัดที่ผิดรูป, บอกเฉพาะที่ไม่ตรง"),
            ("-b, -t", "nothing: bytes are bytes here", "ไม่มีผล อ่านตรงตัวเสมอ"),
        ],
        examples: &["sha512sum disc.iso"],
    },
    Help {
        name: "sleep",
        usage: "sleep TIME...",
        en: "Wait",
        th: "รอ",
        options: &[
            ("TIME", "5, 0.5, 2m, 1h, 1d, infinity", "นานเท่าไร: 5 วินาที, 0.5, 2m นาที, 1h ชั่วโมง, 1d วัน, infinity ตลอดไป"),
        ],
        examples: &["sleep 0.5"],
    },
    Help {
        name: "sort",
        usage: "sort [-nghMVrubdfiszcm] [-k START[,END]] [-t C] [-o FILE] [FILE...]",
        en: "Put lines in order",
        th: "เรียงบรรทัด",
        options: &[
            ("-n, -g, -h", "by number; with an exponent (1e3); with a unit (2K 1G)", "ตามตัวเลข, มีเลขยกกำลัง, มีหน่วย"),
            ("-M, -V", "by month; by version", "ตามเดือน, ตามรุ่น"),
            ("-r, -u, -s", "the other way; one of each; lines alike stay as they stood", "กลับลำดับ, ตัดที่ซ้ำ, ที่เท่ากันคงลำดับเดิม"),
            ("-k F.C,F.C", "by these fields (from 1), with their own letters: -k2,2n", "ตามช่องนี้ (เริ่มที่ 1) ใส่ตัวเลือกต่อท้ายได้"),
            ("-t C", "between fields (blanks)", "ตัวคั่นช่อง (ช่องว่าง)"),
            ("-f, -d, -i, -b", "case, marks, control characters, blanks at the beginning left out", "ตัวใหญ่ตัวเล็กถือว่าเหมือนกัน, เครื่องหมาย, ตัวควบคุม, ช่องว่างหน้า"),
            ("-c, -C", "is it in order already? the line that is not, or only the code", "ตรวจว่าเรียงแล้วหรือยัง: บอกบรรทัดที่ผิด, บอกแค่รหัส"),
            ("-m", "files that are in order already, put together", "รวมไฟล์ที่เรียงไว้แล้ว"),
            ("-o FILE", "to FILE, one of those read too (cannot be undone)", "เขียนผลลงไฟล์นี้ ทับของเดิม (กู้คืนไม่ได้) เป็นไฟล์เดียวกับที่อ่านก็ได้"),
            ("-z", "lines end with NUL", "แต่ละรายการจบด้วยไบต์ศูนย์ ไม่ใช่ขึ้นบรรทัด"),
            ("-T DIR, -S N", "nothing (for scripts)", "ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
        ],
        examples: &["sort -t, -k3,3nr prices.csv"],
    },
    Help {
        name: "stat",
        usage: "stat [-Lft] [-c FORM] NAME...",
        en: "All that is known of a file, or with -f of its disk",
        th: "รายละเอียดของไฟล์ หรือของดิสก์ (-f)",
        options: &[
            ("-L", "of what a link points to", "ของปลายทางลิงก์"),
            ("-c FORM", "%n name %s size %a rights %U owner %G group %Y changed %F kind %i number %N link %t %T device", "รูปแบบ: %n ชื่อ %s ขนาด %a สิทธิ์ %U เจ้าของ %G กลุ่ม %Y แก้เมื่อไร %F ชนิด %i เลขไฟล์ %N ลิงก์ %t %T อุปกรณ์"),
            ("-f", "of its file system: %b %f %a blocks, free, for all; %c %d names; %s %S sizes; %T kind", "ของระบบไฟล์: %b %f %a บล็อกทั้งหมด ว่าง ใช้ได้ %c %d จำนวนชื่อ %s %S ขนาดบล็อก %T ชนิด"),
            ("-t", "all in one line", "บรรทัดเดียว"),
        ],
        examples: &["stat -c '%s %n' big.txt"],
    },
    Help {
        name: "sync",
        usage: "sync [-df] [FILE...]",
        en: "Write to the disks all that is still waiting",
        th: "เขียนทุกอย่างที่ค้างอยู่ลงดิสก์",
        options: &[("-d", "of the files named, the data alone", "เฉพาะข้อมูลของไฟล์ที่บอก"), ("-f", "all of the disk each file is on", "ทั้งดิสก์ที่ไฟล์นั้นอยู่")],
        examples: &["sync", "sync -f /media/usb"],
    },
    Help {
        name: "sysctl",
        usage: "sysctl [-neq] [KEY]...  |  sysctl -w KEY=VALUE...  |  sysctl -p [FILE]...  |  sysctl -a",
        en: "The kernel's settings: shown, or set until the machine restarts",
        th: "ดูหรือเปลี่ยนค่าตั้งของเคอร์เนล ค่าที่เปลี่ยนอยู่ถึงแค่ปิดเครื่อง",
        options: &[
            ("-a", "all of them", "ทั้งหมด"),
            ("-w", "set", "ตั้งค่า"),
            ("-p", "set what stands in a file (/etc/sysctl.conf)", "ตั้งตามที่เขียนในไฟล์ (/etc/sysctl.conf)"),
            ("-n, -q, -e", "the value alone; say nothing when set; nor of a key that is not there", "เฉพาะค่า, ตั้งแล้วไม่บอก, ไม่มีก็ไม่บอก"),
        ],
        examples: &["sysctl -n kernel.hostname"],
    },
    Help {
        name: "tac",
        usage: "tac [FILE...]",
        en: "Lines from the last to the first",
        th: "แสดงบรรทัดจากท้ายมาต้น",
        options: &[],
        examples: &["tac log.txt"],
    },
    Help {
        name: "tail",
        usage: "tail [-n N | -c N] [-fF] [-s SECONDS] [-qv] [FILE...]",
        en: "The last lines of files (10)",
        th: "แสดงบรรทัดท้าย ๆ ของไฟล์ (10 บรรทัด)",
        options: &[
            ("-n N, -N", "N lines; -n +N from line N on", "N บรรทัด, -n +N ตั้งแต่บรรทัดที่ N"),
            ("-c N", "N bytes; -c +N from byte N on", "N ไบต์, -c +N ตั้งแต่ไบต์ที่ N"),
            ("-f, -F", "go on as it grows; -F by its name, when the file is changed for a new one", "ดูต่อเมื่อไฟล์ยาวขึ้น, -F ตามชื่อไฟล์แม้ถูกเปลี่ยนเป็นไฟล์ใหม่"),
            ("-s SECONDS", "how often to look (1)", "ดูทุกกี่วินาที (1)"),
            ("-q, -v", "never, always the file's name above", "ไม่แสดงชื่อไฟล์, แสดงเสมอ"),
        ],
        examples: &["tail -n 20 /var/log/messages", "tail -F /var/log/messages"],
    },
    Help {
        name: "tar",
        usage: "tar c|x|t [-zvhOkmop] [-f FILE] [-C DIR] [-T LIST] [--exclude NAME]... [NAME]...",
        en: "Many files in one archive: made, unpacked, listed",
        th: "รวมหลายไฟล์เป็นไฟล์เดียว แตก หรือดูรายชื่อ",
        options: &[
            ("c, x, t", "make; unpack; list", "สร้าง, แตก, ดูรายชื่อ"),
            ("-f FILE", "the archive (else stdin, stdout)", "ไฟล์ที่รวม (ไม่บอกก็ใช้ stdin, stdout)"),
            ("-z", "small by gzip (seen by itself when it is read; zstd is read too)", "ย่อด้วย gzip (ตอนอ่านรู้เอง และอ่าน zstd ได้ด้วย)"),
            ("-C DIR", "in this folder", "ทำในโฟลเดอร์นี้"),
            ("-v", "say the names; with t: all of each", "บอกชื่อทีละไฟล์ ใช้กับ t จะบอกละเอียด"),
            ("-T LIST, -X LIST, --exclude NAME", "names from a file; names left out: *.o, sub", "อ่านรายชื่อจากไฟล์, รายชื่อที่เว้น, เว้นชื่อนี้: *.o, sub"),
            ("-h", "what links lead to, not links", "เก็บสิ่งที่ลิงก์ชี้ไป ไม่ใช่ตัวลิงก์"),
            ("--no-recursion", "a folder without what is in it", "ไม่เอาของในโฟลเดอร์"),
            ("-O", "to stdout", "แสดงออกจอ"),
            ("-k, -m", "leave what is there; do not set the times; without -k files there are replaced (cannot be undone)", "มีไฟล์อยู่แล้วก็ไม่ทับ (ถ้าไม่ใส่ ของเดิมถูกทับ กู้คืนไม่ได้), ไม่ตั้งเวลาตามเดิม"),
            ("--no-same-permissions, --same-owner", "rights less our umask; the files stay whose they were (root)", "ใช้สิทธิ์แบบไฟล์ใหม่ของเรา, ให้เป็นของเจ้าของเดิม (root)"),
            ("-p, -o", "all rights kept (as root it is so); the files are ours", "เก็บสิทธิ์ของไฟล์ไว้ครบ (root เป็นอย่างนี้เอง), ไฟล์ที่แตกเป็นของเรา"),
            ("--strip-components N", "N names less at the beginning", "ตัดชื่อหน้าออก N ชั้น"),
            ("--numeric-owner", "owners by number, not name", "เจ้าของเป็นเลข"),
        ],
        examples: &["tar czf home.tar.gz -C /home somchai"],
    },
    Help {
        name: "tee",
        usage: "tee [-ai] [FILE...]",
        en: "Pass on what is read, and write it to files too; what the file held is replaced unless -a (cannot be undone)",
        th: "แสดงสิ่งที่อ่านเข้ามา พร้อมเขียนลงไฟล์ไปด้วย (ทับของเดิมในไฟล์ กู้คืนไม่ได้ ถ้าไม่ใส่ -a)",
        options: &[("-a", "add to the files", "เขียนต่อท้าย ของเดิมในไฟล์ยังอยู่"), ("-i", "go on at Ctrl+C", "ไม่หยุดเมื่อกด Ctrl+C")],
        examples: &["dmesg | tee boot.txt"],
    },
    Help {
        name: "test",
        usage: "test EXPRESSION",
        en: "Ask something of files, words and numbers: 0 yes, 1 no",
        th: "ถามเรื่องไฟล์ ข้อความ หรือตัวเลข: 0 ใช่ 1 ไม่ใช่",
        options: &[
            ("-e -f -d -L -s", "is there; a file; a folder; a link; not empty", "มีอยู่, เป็นไฟล์, เป็นโฟลเดอร์, เป็นลิงก์, ไม่ว่าง"),
            ("-r -w -x", "may be read, written, run", "อ่านได้, เขียนได้, สั่งทำงานได้"),
            ("-b -c -p -S -u -g -k -O -G -t N", "kinds of file, its bits, yours, a terminal", "ชนิดไฟล์, สิทธิ์พิเศษ, เป็นของเรา, เป็นจอ"),
            ("A -nt B, -ot, -ef", "newer; older; the same file", "ใหม่กว่า, เก่ากว่า, ไฟล์เดียวกัน"),
            ("-n A, -z A, A = B, !=", "something; nothing; the same words", "ไม่ว่าง, ว่าง, เหมือนกัน"),
            ("N -eq M, -ne -lt -le -gt -ge", "numbers", "เทียบตัวเลข"),
            ("!, -a, -o, ( )", "not, and, or", "ไม่, และ, หรือ"),
        ],
        examples: &["test -d /home/somchai && echo there"],
    },
    Help {
        name: "time",
        usage: "time [-p] [-a] [-o FILE] CMD [ARG]...",
        en: "Run a command and say how long it took",
        th: "สั่งคำสั่งแล้วบอกว่าใช้เวลาเท่าไร",
        options: &[
            ("-p", "in seconds, as POSIX has it", "เป็นวินาทีตาม POSIX"),
            ("-o FILE, -a", "into FILE; at its end", "ลงไฟล์, ต่อท้ายไฟล์"),
        ],
        examples: &["time sleep 1"],
    },
    Help {
        name: "timeout",
        usage: "timeout [-s SIGNAL] [-k TIME] [-f] [-p] TIME CMD [ARG]...",
        en: "Run a command, and end it when it takes too long (then 124)",
        th: "สั่งคำสั่ง และหยุดถ้านานเกิน (คืนรหัส 124)",
        options: &[
            ("-s SIGNAL", "with this signal (TERM)", "ให้หยุดด้วยสัญญาณนี้"),
            ("-k TIME", "KILL when it is still there after so long more; unsaved work is lost", "ผ่านไปอีกเท่านี้ยังไม่จบ ก็ปิดทันที งานที่ยังไม่บันทึกหาย"),
            ("-f", "only the command, not what it started", "หยุดเฉพาะคำสั่งนั้น ไม่รวมโปรแกรมที่มันเปิด"),
            ("-p", "its own code, not 124", "คืนรหัสของคำสั่งเอง"),
        ],
        examples: &["timeout 30 ping example.com"],
    },
    Help {
        name: "touch",
        usage: "touch [-acmh] [-d DATE | -t [[CC]YY]MMDDhhmm[.ss] | -r FILE] FILE...",
        en: "Set files' times to now, and make those that are not there",
        th: "ตั้งเวลาของไฟล์เป็นตอนนี้ และสร้างไฟล์ที่ยังไม่มี",
        options: &[
            ("-a, -m", "only the time of reading; only of writing", "เฉพาะเวลาที่อ่าน, เฉพาะเวลาที่เขียน"),
            ("-c", "make nothing", "ถ้ายังไม่มีไฟล์ก็ไม่ต้องสร้าง"),
            ("-d, -t, -r", "this time; this time; the time of FILE", "ตั้งเป็นเวลาที่บอก, แบบ [ปี]เดือนวันชั่วโมงนาที, เวลาเดียวกับไฟล์นี้"),
            ("-h", "of a link itself", "ของตัวลิงก์เอง"),
            ("-f", "nothing (for scripts)", "ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
        ],
        examples: &["touch new.txt", "touch -d '2026-04-13 09:00' trip.txt"],
    },
    Help {
        name: "tr",
        usage: "tr [-cst] FROM TO   |   tr -d [-c] CHARS   |   tr -s CHARS",
        en: "Change, remove or squeeze characters",
        th: "เปลี่ยน ลบ หรือยุบตัวอักษร",
        options: &[
            ("-d, -s", "remove these; many alike as one", "ลบตัวเหล่านี้, ตัวซ้ำติดกันเหลือตัวเดียว"),
            ("-c, -C", "all but these", "ทุกตัวยกเว้นตัวเหล่านี้"),
            ("a-z [:upper:] \\n [x*]", "a range, a class, a new line, x as often as needed", "ช่วง, กลุ่ม, ขึ้นบรรทัด, x เท่าที่ต้องใช้"),
        ],
        examples: &["tr a-z A-Z < names.txt"],
    },
    Help {
        name: "true",
        usage: "true",
        en: "Do nothing, and end with 0",
        th: "ไม่ทำอะไร จบด้วยรหัส 0",
        options: &[],
        examples: &["true"],
    },
    Help {
        name: "truncate",
        usage: "truncate [-c] -s SIZE FILE...",
        en: "Cut files to a size, or lengthen them; what is cut off is gone (cannot be undone)",
        th: "ตัดไฟล์ให้สั้นลงหรือต่อให้ยาวขึ้นตามขนาดที่บอก ส่วนที่ตัดหายไปเลย (กู้คืนไม่ได้)",
        options: &[("-s SIZE", "4k, 1M; +SIZE longer by it, -SIZE shorter by it", "4k, 1M, +ขนาด ยาวขึ้นเท่านี้, -ขนาด สั้นลงเท่านี้"), ("-c", "make nothing", "ไม่สร้างไฟล์ใหม่")],
        examples: &["truncate -s 0 app.log", "truncate -s 1G disk.img"],
    },
    Help {
        name: "tty",
        usage: "tty [-s]",
        en: "The terminal this reads from",
        th: "ชื่อของจอคำสั่งที่กำลังพิมพ์อยู่",
        options: &[
            ("-s", "say nothing, only the code", "ไม่แสดงอะไร ไม่พิมพ์อะไร ดูผลจากรหัสที่คืน"),
        ],
        examples: &["tty"],
    },
    Help {
        name: "umount",
        usage: "umount [-lfrdv] DIR|DEVICE...  |  umount -a [-t KIND]",
        en: "Take a disk off its folder",
        th: "ถอดดิสก์ออกจากโฟลเดอร์",
        options: &[
            ("-l", "now from sight, for good when nobody uses it; do not pull a stick out yet", "เอาออกจากโฟลเดอร์ทันที ส่วนที่ยังมีคนใช้จะปิดจริงเมื่อเลิกใช้ (อย่าเพิ่งดึงแท่ง USB)"),
            ("-f", "though its server does not answer; what was not yet written may be lost", "บังคับถอด แม้เซิร์ฟเวอร์ไม่ตอบ ข้อมูลที่ยังเขียนไม่เสร็จอาจหาย"),
            ("-r", "read-only when it cannot be taken off", "ถอดไม่ได้ก็เปลี่ยนเป็นอ่านอย่างเดียว"),
            ("-a, -t KIND, -O OPT", "all but the system's own; of a kind; with an option", "ถอดทุกดิสก์, เฉพาะชนิดนี้, เฉพาะที่ใช้ตัวเลือกนี้"),
            ("-d, -v", "let go of its loop device; say it", "เลิกใช้ไฟล์ที่ทำเป็นดิสก์ (loop) ด้วย, บอกผล"),
            ("-n, -i", "nothing (for scripts)", "ไม่มีผล (มีไว้ให้สคริปต์เดิม)"),
        ],
        examples: &["umount /mnt"],
    },
    Help {
        name: "uname",
        usage: "uname [-asnrvmpio]",
        en: "The kernel's name and release, this machine's name",
        th: "ชื่อและรุ่นของเคอร์เนล ชื่อเครื่อง",
        options: &[
            ("-s, -n, -r, -v", "the kernel, this machine, its release, its build", "เคอร์เนล, เครื่อง, รุ่น, รุ่นที่สร้าง"),
            ("-m, -p, -i, -o", "the processor, the system", "ชนิดซีพียู, ชื่อระบบ"),
            ("-a", "all", "ทั้งหมด"),
        ],
        examples: &["uname -r"],
    },
    Help {
        name: "uniq",
        usage: "uniq [-cduiz] [-f N] [-s N] [-w N] [FILE [OUTPUT]]",
        en: "One of each run of lines alike",
        th: "บรรทัดเหมือนกันที่ติดกันเหลือบรรทัดเดียว",
        options: &[
            ("-c", "say how many", "บอกจำนวน"),
            ("-d, -u", "only those that stood more than once; only once", "เฉพาะที่ซ้ำ, เฉพาะที่ไม่ซ้ำ"),
            ("-i", "either case", "ตัวใหญ่ตัวเล็กถือว่าเหมือนกัน"),
            ("-f N, -s N, -w N", "leave out N fields, N characters; look at N", "ข้าม N ช่อง, ข้าม N ตัว, ดูแค่ N ตัว"),
        ],
        examples: &["sort names.txt | uniq -c"],
    },
    Help { name: "unlink", usage: "unlink FILE", en: "Take one name of a file away", th: "ลบชื่อหนึ่งของไฟล์", options: &[], examples: &["unlink old.txt"] },
    Help {
        name: "uptime",
        usage: "uptime",
        en: "How long the machine has been on, and how busy it is",
        th: "เปิดเครื่องมานานเท่าไร งานหนักแค่ไหน",
        options: &[],
        examples: &["uptime"],
    },
    Help {
        name: "usleep",
        usage: "usleep N",
        en: "Wait N millionths of a second",
        th: "รอ N ไมโครวินาที",
        options: &[],
        examples: &["usleep 500000"],
    },
    Help {
        name: "wc",
        usage: "wc [-lwcmL] [FILE...]",
        en: "Count lines, words and bytes",
        th: "นับบรรทัด คำ และไบต์",
        options: &[
            ("-l, -w, -c, -m", "lines; words (between spaces); bytes; characters", "บรรทัด, คำ (คั่นด้วยช่องว่าง), ไบต์, ตัวอักษร"),
            ("-L", "the longest line's columns", "ความกว้างของบรรทัดที่ยาวที่สุด"),
        ],
        examples: &["wc -l names.txt", "ls | wc -l"],
    },
    Help {
        name: "which",
        usage: "which [-a] CMD...",
        en: "Where a command is found",
        th: "คำสั่งนี้เป็นไฟล์ไหนในเครื่อง",
        options: &[
            ("-a", "every place, not the first only", "ทุกที่ ไม่ใช่แค่แห่งแรก"),
        ],
        examples: &["which sh"],
    },
    Help {
        name: "whoami",
        usage: "whoami",
        en: "The name of who runs this",
        th: "ชื่อผู้ที่สั่งอยู่",
        options: &[],
        examples: &["whoami"],
    },
    Help {
        name: "xargs",
        usage: "xargs [-0rtpox] [-n N] [-L N] [-I WORD] [-P N] [-d C] [-a FILE] [CMD [ARG...]]",
        en: "Run a command with the names it reads",
        th: "อ่านรายชื่อที่ส่งเข้ามา แล้วสั่งคำสั่งกับชื่อเหล่านั้น",
        options: &[
            ("-0, -d C", "names end with NUL, with C, and are taken as they are", "ชื่อคั่นด้วยไบต์ศูนย์ (ใช้คู่กับ find -print0), คั่นด้วยตัว C"),
            ("-n N, -L N, -s N", "N names, N lines, N bytes at most each time", "ครั้งละไม่เกิน N ชื่อ, N บรรทัด, N ไบต์"),
            ("-I WORD", "once for each line, which stands where WORD does", "บรรทัดละครั้ง แทนที่คำนี้"),
            ("-P N", "N at a time (0: as many as may be)", "ทำพร้อมกัน N ตัว (0 คือมากเท่าที่ได้)"),
            ("-r", "nothing read: nothing run", "ไม่มีอะไรเข้ามาก็ไม่สั่ง"),
            ("-t, -p", "show each command; ask first", "แสดงคำสั่ง, ถามก่อน"),
            ("-a FILE, -E WORD, -o, -x", "read FILE; stop at WORD; the terminal as input; stop when too long", "อ่านจากไฟล์, หยุดที่คำนี้, รับจากจอ, หยุดถ้ายาวเกิน"),
        ],
        examples: &["find . -name '*.log' -print0 | xargs -0 rm"],
    },
    Help {
        name: "yes",
        usage: "yes [WORD...]",
        en: "Write y, or the words, for ever",
        th: "พิมพ์ y หรือข้อความนี้ซ้ำไปเรื่อย ๆ จนกว่าจะกด Ctrl+C",
        options: &[],
        examples: &["yes | head -n 3"],
    },
    Help {
        name: "zcat",
        usage: "zcat [FILE.gz]...",
        en: "What is in files made small by gzip",
        th: "แสดงเนื้อในของไฟล์ที่ย่อด้วย gzip",
        options: &[],
        examples: &["zcat log.gz | grep error"],
    },
];

const OWNER: &[(&str, &str, &str)] = &[
    ("-R", "folders and all in them", "ทั้งโฟลเดอร์และทุกอย่างข้างใน"),
    ("-h", "a link itself, not what it leads to", "ตัวลิงก์เอง ไม่ใช่ปลายทาง"),
    ("-P, -H, -L", "with -R: follow no link (as it is without); those named; all", "ใช้กับ -R: ไม่ตามลิงก์ (ปกติ), ตามเฉพาะที่บอกชื่อ, ตามทุกลิงก์"),
    ("-v, -c, -f", "say each file; only those changed; no words for errors", "บอกทุกไฟล์, บอกเฉพาะที่เปลี่ยน, ไม่บอกข้อผิดพลาด"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's order (2026-12-30): every command's help in Thai and in English, whole.
    #[test]
    fn whole_in_both_languages() {
        let is_thai = |s: &str| s.chars().any(|c| ('\u{e00}'..='\u{e7f}').contains(&c));
        let mut bad = Vec::new();
        for h in ALL {
            if h.en.is_empty() || is_thai(h.en) || !is_thai(h.th) || h.usage.is_empty() || h.examples.is_empty() {
                bad.push(h.name.to_string());
            }
            // The text console cannot draw Thai: what is said there without --th has none.
            if is_thai(h.usage) || h.examples.iter().any(|e| is_thai(e)) {
                bad.push(format!("{}: Thai where both read", h.name));
            }
            for (o, en, th) in h.options {
                if o.is_empty() || en.is_empty() || is_thai(en) || !is_thai(th) {
                    bad.push(format!("{} {o}", h.name));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// Every option a command takes is told of: the letters and the long names read out of the commands' own code.
    #[test]
    fn every_option_is_told_of() {
        let sources = [
            include_str!("awk.rs"), include_str!("copy.rs"), include_str!("df.rs"), include_str!("diff.rs"), include_str!("disk.rs"), include_str!("find.rs"),
            include_str!("grep.rs"), include_str!("gzip.rs"), include_str!("kernel.rs"), include_str!("ls.rs"), include_str!("meta.rs"), include_str!("mounts.rs"),
            include_str!("mv.rs"), include_str!("procs.rs"), include_str!("read.rs"), include_str!("rm.rs"), include_str!("say.rs"), include_str!("sed.rs"),
            include_str!("sums.rs"), include_str!("tar.rs"), include_str!("text.rs"), include_str!("time.rs"), include_str!("util.rs"), include_str!("walk.rs"),
            include_str!("who.rs"),
        ];
        // called by a name kept elsewhere
        let shared: &[(&str, &[&str])] = &[("CMD, args, &Spec { short: \"F:", &["awk"]), ("CMD, args, &Spec { short: \"e:f:i", &["sed"]), ("cmd, args, &Spec { short: \"RhHLPvcf", &["chown", "chgrp"]),
            ("cmd, args, &Spec { short: \"cswbtq", &["md5sum", "sha1sum", "sha256sum", "sha512sum"])];
        let (mut bad, mut seen) = (Vec::new(), 0);
        for s in sources {
            for (at, _) in s.match_indices("options(") {
                let call = &s[at + 8..];
                let Some(spec) = call.find("&Spec { short: \"").filter(|&i| i < 60) else { continue };
                let short = call[spec + 16..].split('"').next().unwrap_or_default();
                let called: Vec<&str> = match call.trim_start().strip_prefix('"') {
                    Some(n) => vec![n.split('"').next().unwrap_or_default()],
                    None => shared.iter().filter(|(c, _)| call.starts_with(c)).flat_map(|(_, n)| n.iter().copied()).collect(),
                };
                // the table of long names stands before the call, in the same function
                let head = &s[..at];
                let head = &head[head.rfind("\nfn ").max(head.rfind("\npub fn ")).unwrap_or(0)..];
                let mut long = Vec::new();
                for l in head.split("(\"").skip(1) {
                    if let Some((name, c)) = l.split_once("\", '") {
                        long.push((name.trim_end_matches(['=', '?']), c.chars().next().unwrap_or(' ')));
                    }
                }
                for name in called {
                    let Some(h) = find(name) else { continue };
                    seen += 1;
                    let mut told = String::new();
                    let mut words = h.usage.to_string();
                    h.options.iter().for_each(|o| words = format!("{words} , {}", o.0));
                    for w in words.split([' ', ',', '|', '[', ']']) {
                        if let Some(l) = w.strip_prefix('-').filter(|l| !l.starts_with('-')) {
                            told.push_str(l);
                        }
                    }
                    if name == "tar" {
                        told.push_str("cxt");
                    }
                    let letters: Vec<char> = short.chars().filter(|&c| c != ':').collect();
                    bad.extend(letters.iter().filter(|&&c| !told.contains(c)).map(|c| format!("{name} -{c}")));
                    // a long name that is no other word for a letter
                    bad.extend(long.iter().filter(|(n, c)| !letters.contains(c) && *c != '-' && !words.contains(&format!("--{n}"))).map(|(n, _)| format!("{name} --{n}")));
                }
            }
        }
        // find reads its words by hand: each stands in its code as b"-name"
        let words: String = find("find").map(|h| h.options.iter().map(|o| format!(" {} {} ", o.0, o.1)).collect()).unwrap_or_default();
        let words: Vec<&str> = words.split([' ', ',', ';', '(', ')']).collect();
        for w in include_str!("find.rs").split("b\"-").skip(1).filter_map(|w| w.split('"').next()).filter(|w| w.len() > 1 && w.bytes().all(|b| b.is_ascii_lowercase() || b == b'0')) {
            if !words.contains(&format!("-{w}").as_str()) {
                bad.push(format!("find -{w}"));
            }
        }
        assert!(seen > 60, "the calls are written another way now: {seen}");
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
