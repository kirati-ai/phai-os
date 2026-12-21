# ไฟล์บริการของไผ่ (`/etc/phai/services`)

> init ของ Linux ไม่มีมาตรฐานทางการ: OpenRC มีแค่ man page ของตัวเอง (`openrc-run(8)` และพวก) ส่วน LSB
> ที่เคยเป็นมาตรฐานของสคริปต์ init (ISO/IEC 23360) เลิกดูแลไปแล้ว และ POSIX ไม่พูดเรื่อง init เลย
> หน้านี้จึงเป็น**มาตรฐานของไผ่เอง**: บริการหนึ่งตัวของ Phai OS เขียนอย่างไร และ `phai-init` ทำอะไรกับมัน
>
> ทุกข้อในหน้านี้ตรงกับโค้ด: ตัวอ่านไฟล์คือ `Service::parse` (`crates/phai-init/src/lib.rs`)
> และ PID 1 คือ `crates/phai-init/src/sys.rs` ถ้าโค้ดเปลี่ยน หน้านี้ต้องเปลี่ยนด้วย
> ที่มาของการออกแบบอยู่ที่ [init.md](init.md) และ blueprint ข้อ 2.8 (ร3)

## 1. บริการคืออะไร และอยู่ที่ไหน

- **บริการ** คือโปรแกรมที่เครื่องเปิดเองตอนบูตและดูแลให้ทำงานอยู่ตลอด เช่น `phaid` หน้าจอ `phai-display`
  นาฬิกา `phai-ntp` หรืองานที่ทำครั้งเดียวตอนบูต เช่น ตั้งกำแพงไฟ `phai-fw`
- บริการของไผ่หนึ่งตัวคือ**ไฟล์ข้อความหนึ่งไฟล์** ที่ `/etc/phai/services/NAME`
  ชื่อไฟล์คือชื่อบริการ และต้องตรงกับชื่อใน runlevel (หัวข้อ 4)
- บริการของแพ็กเกจ Alpine ที่ยังไม่มีไฟล์ของไผ่ ใช้สคริปต์เดิมใน `/etc/init.d/NAME` ซึ่ง `phai-rc`
  รันตาม `openrc-run(8)` (หัวข้อ 8) จึงไม่ต้องเขียนอะไรเพิ่มเพื่อให้ทำงาน
- ชื่อเดียวกันมีได้ทั้งสามแบบ แต่ใช้แบบเดียวตามลำดับนี้: **ไฟล์บริการของไผ่ก่อน** แล้วจึงขั้นที่
  `phai-init` ทำเอง (builtin หัวข้อ 4.2) แล้วจึงสคริปต์ของ Alpine

## 2. รูปแบบไฟล์

```text
# /etc/phai/services/sshd
before = ssh-keygen -A
run = /usr/sbin/sshd -D -e
```

- บรรทัดละหนึ่งคีย์ รูปแบบ `คีย์ = ค่า` ช่องว่างรอบ `=` และหัวท้ายบรรทัดถูกตัดทิ้ง
- บรรทัดว่างและบรรทัดที่ขึ้นต้นด้วย `#` ข้ามไป (ต้องขึ้นต้นบรรทัด: `#` กลางบรรทัดเป็นส่วนของค่า)
- ค่าคือข้อความทั้งหมดหลัง `=` ตัวแรก ค่าจึงมี `=` ได้ (`env = A=B` ได้)
- ไฟล์เป็น UTF-8 บรรทัดจบด้วย LF ตามกติกาของ repository (`.gitattributes`)
- **ไฟล์ที่ผิดรูปไม่ถูกใช้:** บรรทัดที่ไม่มี `=`, คีย์ที่ไม่รู้จัก, `env` ที่ไม่มี `=` และไฟล์ที่ไม่มี `run`
  ทำให้บริการนั้นไม่เปิด และ `phai-init` จดเหตุผลไว้ในบันทึก (หัวข้อ 7) พร้อมเลขบรรทัด บริการอื่นเดินต่อตามปกติ

## 3. คีย์

| คีย์ | กี่ครั้ง | ค่าเริ่มต้น | ความหมาย |
|---|---|---|---|
| `run` | **ต้องมี** หนึ่งครั้ง (ครั้งหลังทับครั้งก่อน) | - | คำสั่งของโปรแกรม รันด้วย `/bin/sh -c "exec RUN"` โปรแกรมต้อง**ทำงานอยู่หน้า** (ไม่แยกตัวไปเป็น daemon เอง: ใช้ตัวเลือกอย่าง `-D`, `-f`, `-n` ของโปรแกรมนั้น) เพราะ `phai-init` ดูแลมันจาก process ที่เปิด |
| `before` | กี่ครั้งก็ได้ ทำตามลำดับ | - | คำสั่งที่ทำก่อน `run` ทุกครั้งที่เปิด (รวมตอนเปิดใหม่หลังตาย) ด้วย `/bin/sh -c` แต่ละคำสั่งมีเวลา 60 วินาที ถ้าล้มเหลวหรือเกินเวลา จดในบันทึกแล้วเปิด `run` ต่อ |
| `env` | กี่ครั้งก็ได้ | - | ตัวแปรสภาพแวดล้อมเพิ่ม รูปแบบ `NAME=VALUE` (หัวข้อ 5) |
| `wait` | ครั้งเดียว (ครั้งหลังทับ) | - | path ที่ต้องมีก่อนเปิด เช่น `/dev/dri/card0` รอได้สูงสุด 10 วินาที ครบแล้วไม่มีก็เปิดต่อ (โปรแกรมเป็นคนตัดสินเองว่าทำงานได้ไหม) |
| `once` | ครั้งเดียว | `no` | `yes`, `true` หรือ `1` = **งานครั้งเดียว** ทำตอนบูตแล้วจบ ไม่ดูแลต่อ (หัวข้อ 6.3); `background` = **งานยาว** เปิดแล้วไม่รอ ไม่จำกัดเวลา จบแล้วไม่เปิดใหม่ (หัวข้อ 6.3) ค่าอื่นทุกค่าแปลว่า no |
| `log` | ครั้งเดียว | `/var/log/NAME.log` | ไฟล์ที่รับ stdout และ stderr ของบริการและของคำสั่ง `before` เขียนต่อท้าย ไม่ล้างทิ้ง |
| `user` | ครั้งเดียว | root | รัน `run` เป็นผู้ใช้นี้: `phai-init` ตั้งกลุ่มทั้งหมดของเขา แล้ว gid แล้ว uid ก่อนเปิด จึงกลับเป็น root ไม่ได้ และตั้ง `HOME`, `USER`, `LOGNAME` ให้ คำสั่ง `before` ยังรันเป็น root (เตรียมโฟลเดอร์ให้ได้) **ถ้าไม่มีผู้ใช้นี้ในเครื่อง บริการไม่เปิดเลย** (`broken`) ไม่เปิดเป็น root แทน |
| `ready` | ครั้งเดียว | - | path ที่บริการสร้างเมื่อ**พร้อมแล้ว** (socket, pid file, ไฟล์ว่าง) ตอนบูต `phai-init` รอ path นี้ก่อนไปขั้นถัดไป สูงสุด 30 วินาที (หรือจนบริการตาย) ครบแล้วไม่มีก็จดในบันทึกแล้วไปต่อ |
| `after` | กี่ครั้งก็ได้ | - | ชื่อบริการ คั่นด้วยช่องว่าง ที่ต้องเปิดก่อนตัวนี้ (หัวข้อ 4.2) |

ไม่มีคีย์อื่น

## 4. เปิดเมื่อไร: runlevel

### 4.1 runlevel ยังเป็นของ Alpine

`phai-init` อ่าน runlevel จากที่ Alpine วางไว้ `/etc/runlevels/LEVEL/NAME` ตามลำดับ
**sysinit → boot → default** (ตอนปิดเครื่องอ่าน **shutdown**) ชื่อในโฟลเดอร์คือชื่อบริการ
บริการของไผ่จึงเปิดตอนบูตก็ต่อเมื่อชื่อของมันอยู่ใน runlevel ใด runlevel หนึ่ง ตัวติดตั้งใส่ให้เอง
(`phai_install::install::runlevels`)

### 4.2 ลำดับใน runlevel

OpenRC เรียงตาม `depend()` ของสคริปต์ `phai-init` เรียงแบบตายตัว (`phai_init::order`):

1. ชื่อเหล่านี้ก่อน ตามลำดับนี้ ถ้ามีใน runlevel นั้น: `devfs`, `dmesg`, `mdev`, `hwdrivers`, `hwclock`,
   `modules`, `sysctl`, `hostname`, `fsck`, `root`, `localmount`, `bootmisc`, `syslog`, `seedrng`, `phai-fw`, `nftables`
2. ที่เหลือเรียงตามตัวอักษร โดย `networking` ขึ้นหน้าสุดของกลุ่มนี้ และ `local` ไปท้ายสุด
3. runlevel `shutdown`: ทุกตัวตามลำดับข้างบน แล้ว `killprocs` และ `mount-ro` ท้ายสุด
4. แล้ว **`after =`**: บริการที่ระบุ `after` ถูกย้ายไปอยู่หลังตัวสุดท้ายที่มันระบุ ถ้าตัวนั้นอยู่ใน runlevel เดียวกัน
   (ตัวที่อยู่ใน runlevel ก่อนหน้าเปิดไปแล้วอยู่ดี ส่วนชื่อที่ไม่มีในเครื่องไม่มีผล) ตัวอื่นอยู่ที่เดิม
   `after` ที่วนกัน (A หลัง B, B หลัง A) ไม่ถูกจัดลำดับและถูกจดในบันทึก (`phai_init::order_after`, มีเทสต์)
   ถ้าตัวที่ถูกระบุมี `ready` ตัวนี้จึงเปิดหลังมันพร้อมแล้ว (วัดแล้ว: `demo-after` ที่ชื่อมาก่อนตามตัวอักษรถูกย้ายไปหลัง
   `demo-ready` และเห็นว่ามันพร้อมแล้ว)

ขั้นที่ `phai-init` ทำเองแทนสคริปต์ชื่อเดียวกันของ OpenRC (builtin): `devfs`, `dmesg`, `mdev`, `hwdrivers`,
`hwclock`, `modules`, `sysctl`, `hostname`, `bootmisc`, `fsck`, `root`, `localmount`, `seedrng`, `networking`,
`local`, `killprocs`, `mount-ro`, `savecache`

**บริการเปิดทีละตัวตามลำดับ** แต่บริการที่ทำงานต่อเนื่องไม่ถูกรอ: เปิดแล้ว `phai-init` ไปตัวถัดไปทันที
(งาน `once` และสคริปต์ของ Alpine ถูกรอจนจบ หัวข้อ 6.3 และ 8)

### 4.3 เพิ่มบริการเข้า runlevel

`rc-update add NAME default` (ของ `phai-rc`) ทำ symlink `/etc/runlevels/default/NAME → /etc/init.d/NAME`
และเมื่อไม่มีสคริปต์ แต่มีไฟล์บริการ symlink ชี้ไปที่ `/etc/phai/services/NAME` แทน **บริการของไผ่จึงไม่ต้องมีสคริปต์
OpenRC คู่กัน** แต่บริการที่ไม่มีสคริปต์จะไม่เปิดเมื่อเครื่องบูตด้วยรายการ "OpenRC, the way back" บริการที่ต้องทำงาน
ทั้งสองทาง (ระหว่างที่ OpenRC ยังเป็นทางถอยกลับหนึ่งรุ่น) จึงยังควรมีสคริปต์คู่ เช่นที่ `phaid`, `phai-ntp`, `phai-fw` มี

## 5. บริการถูกเปิดอย่างไร

ทุกครั้งที่เปิด (ครั้งแรกและทุกครั้งที่เปิดใหม่):

1. ถ้ามี `wait`: รอ path นั้น สูงสุด 10 วินาที
2. ทำ `before` ทีละบรรทัด (หัวข้อ 3)
3. เปิด `/bin/sh -c "exec RUN"` โดย
   - **ล้างสภาพแวดล้อมทั้งหมด** แล้วให้แค่ `PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`,
     `HOME=/root` และ `env` ของไฟล์ (ตามลำดับในไฟล์ ตัวหลังทับตัวก่อนที่ชื่อซ้ำ)
   - stdin เป็น `/dev/null` stdout และ stderr ต่อท้าย `log`
   - เป็น **session ใหม่** (`setsid`) และ signal ทุกตัวไม่ถูกบล็อก การหยุดจึงถึงทุก process ในกลุ่มของมัน (หัวข้อ 6.2)
   - รันเป็น root ไดเรกทอรีทำงานเป็นของ PID 1 (`/`)
4. เปิดไม่ได้เลย (เช่น ไม่มีโปรแกรม) นับเป็นการตายหนึ่งครั้ง (หัวข้อ 6.1)

## 6. ดูแล หยุด และงานครั้งเดียว

### 6.1 ตายแล้วเปิดใหม่

บริการที่จบเองโดยไม่ได้ถูกสั่งหยุด ถูกเปิดใหม่หลังรอ **1, 2, 4, 8, 16 แล้ว 30 วินาที** (นับเฉพาะครั้งที่ตายภายใน
60 วินาทีล่าสุด) ถ้า**ตายครบ 10 ครั้งใน 60 วินาที** `phai-init` เลิกเปิดและแสดงเป็น `broken`
แทนการเปิดวนไม่รู้จบ (`phai_init::Backoff`, มีเทสต์) สั่ง `phai-init start NAME` เพื่อลองใหม่ ตัวนับเริ่มศูนย์

วัดแล้ว: `kill -9` บริการทุกตัวของ Server (syslog, acpid, crond, phaid, sshd, phai-display, getty) และของ Desktop
(syslogd, acpid, crond, phai-ntp, phai-display) กลับมาเองภายใน 1-3 วินาที (server/HANDOFF.md, desktop/HANDOFF.md)

### 6.2 หยุด

- `phai-init stop NAME`: ส่ง SIGTERM ให้**ทั้งกลุ่ม process** ของบริการ แล้วไม่เปิดใหม่ (`stopped`)
- `phai-init restart NAME`: หยุดแบบเดียวกัน แล้วเปิดใหม่ 0.3 วินาทีหลังตัวเก่าจบ
- `phai-init start NAME`: เปิดถ้ายังไม่ทำงาน และล้างตัวนับของ 6.1
- **ปิดเครื่อง:** หยุดบริการทุกตัวย้อนลำดับที่เปิด (SIGTERM ทั้งกลุ่ม; สคริปต์ของ Alpine ด้วย `stop` ภายใน 30 วินาที)
  รอรวม **10 วินาที** ตัวที่ยังไม่จบโดน SIGKILL ทั้งกลุ่ม แล้วทำขั้นของ runlevel `shutdown` (`killprocs`, `mount-ro`)
  `sync` และ `reboot(2)`

**บริการควรจบเองเมื่อได้ SIGTERM ภายใน 10 วินาที** และเก็บงานที่ค้างให้เรียบร้อยในเวลานั้น

### 6.4 อ่านไฟล์ใหม่โดยไม่บูตใหม่ (`phai-init reload`)

`phai-init` อ่านไฟล์บริการและ runlevel ใหม่ทั้งหมด:
- บริการของไผ่ที่ไฟล์เปลี่ยน ถูกเปิดใหม่ด้วยไฟล์ใหม่ (หยุดแบบ 6.2 แล้วเปิด) งาน `once` แค่จำไฟล์ใหม่ไว้
- ชื่อที่เพิ่งเข้า runlevel ถูกเปิดเลย (ไฟล์บริการ งาน `once` หรือสคริปต์ของ Alpine) builtin ไม่ถูกทำซ้ำ
- บริการของไผ่ที่ออกจาก runlevel ทุกตัว หรือไฟล์หายไป ถูกหยุด (`stopped`)
- ไฟล์ที่ผิดรูป: ตัวที่ทำงานอยู่คงไว้ตามเดิม และจดเหตุผลในบันทึก
- สคริปต์ของ Alpine ที่ทำงานอยู่และ getty ไม่ถูกแตะ

วัดแล้ว: แก้ไฟล์หนึ่ง เอาหนึ่งตัวออกจาก runlevel เพิ่มหนึ่งตัวใหม่ แล้ว reload ได้ "1 changed, 1 added, 1 stopped"

### 6.3 งานครั้งเดียว (`once = yes`)

ทำตอนถึงลำดับใน runlevel: `before` ทุกบรรทัด แล้ว `run` **รอให้จบ ไม่เกิน 120 วินาที** สำเร็จ = `done`
ไม่สำเร็จหรือเกินเวลา = `failed` ไม่เปิดใหม่ ไม่หยุดตอนปิดเครื่อง (ไม่มีอะไรให้หยุด) ตัวอย่าง: `phai-fw`
ส่งกฎกำแพงไฟให้ kernel แล้วจบ (`run = /usr/local/bin/phai-fw apply`)

`once = background` คืองานยาวที่ทำระหว่างใช้เครื่อง: เปิดตอนถึงลำดับแบบบริการ (บูตไม่รอ) **ไม่มีเวลาจำกัด** จบแล้ว (สำเร็จหรือไม่) เป็น `done`
ไม่เปิดใหม่ ตอนปิดเครื่องถูกหยุดแบบ 6.2 ตัวอย่าง: `phai-encrypt` (`phai-luks encrypt-run` ย้ายทั้งดิสก์ไปเข้ารหัส
หลายนาที ทนไฟดับได้เอง; เมื่อเป็น `once = yes` มันถูกฆ่าที่ 120 วินาที ค้างกลางทาง เห็นบน QEMU 2026-12-16)

## 7. ดูสถานะ สั่งงาน และบันทึก

### 7.1 สถานะ

`phai-init status` (หรือ `/run/phai-init/status` ซึ่ง `phai-init` เขียนใหม่ทั้งไฟล์ทุกรอบของ loop หลัก คือทุกครึ่งวินาทีเป็นอย่างมาก และแทนที่ทั้งไฟล์ในครั้งเดียว จึงไม่มีใครอ่านเจอครึ่งไฟล์)
บรรทัดแรก `phai-init VERSION up SECONDS s` แล้วบรรทัดละบริการ:

```text
phaid          running  phai     pid 1203   restarts 0
phai-fw        done     phai     pid -      restarts 0
chronyd        done     openrc   pid -      restarts 0
getty-tty1     running  inittab  pid 1310   restarts 0
```

คอลัมน์: ชื่อ, สถานะ, ชนิด (`phai` ไฟล์บริการ, `openrc` สคริปต์ของ Alpine, `inittab` getty, `builtin` ขั้นที่
`phai-init` ทำเอง เช่น `networking`), pid, จำนวนครั้งที่เปิดใหม่

`phai-init status --json` ให้ข้อมูลเดียวกันเป็น JSON (`phai_init::status_json`, มีเทสต์):
`{"up":30.7,"services":[{"name":"phaid","state":"running","kind":"phai","pid":1175,"restarts":0},...]}`
`phaid` และจัดการเซิร์ฟเวอร์อ่านสถานะจากที่นี่เมื่อ `phai-init` เป็น PID 1 และสั่ง `restart` ผ่าน FIFO
(`phai_sys::init`) ไม่ใช่ผ่าน `rc-service` ของ OpenRC ซึ่งไม่รู้จักบริการที่ `phai-init` เปิด

| สถานะ | ความหมาย |
|---|---|
| `running` | ทำงานอยู่ |
| `waiting` | กำลังรอเปิด (ครั้งแรก หรือรอเวลาของ 6.1) |
| `stopped` | ถูกสั่งหยุด |
| `broken` | ตาย 10 ครั้งใน 60 วินาที เลิกเปิดแล้ว |
| `done` | งานครั้งเดียวหรือสคริปต์ของ Alpine ทำสำเร็จ |
| `failed` | งานครั้งเดียวหรือสคริปต์ของ Alpine ล้มเหลว |

### 7.2 คำสั่ง

- `phai-init status [--json]`, `phai-init reload`, `phai-init start|stop|restart NAME`, `phai-init reboot|poweroff|halt`
- คำสั่งเหล่านี้คือ**หนึ่งบรรทัดข้อความ**ที่เขียนลง FIFO `/run/phai-init/ctl` (root เท่านั้น) โปรแกรมอื่นจึงสั่งได้แบบเดียวกัน
- `rc-service NAME status|start|stop|restart` (ของ `phai-rc`) ส่งต่อให้ `phai-init` เองเมื่อ NAME มีไฟล์บริการ
  และ `phai-init` เป็น PID 1 (`status` ตอบ `started` แทน `running` ตามคำของ OpenRC) โปรแกรมเดิมที่เรียก
  `rc-service` จึงใช้ได้ไม่ต้องแก้
- signal ถึง PID 1 แบบที่ BusyBox ส่ง: SIGTERM หรือ SIGINT (Ctrl+Alt+Del) = รีบูต, SIGUSR2 หรือ SIGPWR = ปิดเครื่อง,
  SIGUSR1 = halt คำสั่ง `reboot` และ `poweroff` ของ BusyBox จึงใช้ได้ตามเดิม

### 7.3 บันทึก

- ของ `phai-init` เอง: `/var/log/phai-init.log` และ `/run/phai-init/log` (บรรทัดละเหตุการณ์ มีเวลาตั้งแต่บูต)
  และใน kernel log (`dmesg`, ระดับ info) รวมเวลาที่แต่ละขั้นของการบูตใช้ (`boot/fsck: 0.42 s`)
- ของบริการ: ไฟล์ `log` ของมัน (หัวข้อ 3)
- ของขั้น builtin และสคริปต์ของ Alpine: `/run/phai-init/boot.log`

## 8. บริการของ Alpine (สคริปต์ OpenRC)

ชื่อใน runlevel ที่ไม่มีไฟล์บริการและไม่ใช่ builtin คือสคริปต์ `/etc/init.d/NAME` ของแพ็กเกจ:

- เปิด: `phai-rc run /etc/init.d/NAME start` (ถ้ามี `phai-rc` ในเครื่อง ไม่อย่างนั้น `openrc-run` ของ OpenRC)
  รอจนจบ ไม่เกิน 90 วินาที สำเร็จ = `done` ล้มเหลว = `failed`
- `phai-rc` ทำตาม `openrc-run(8)`: อ่าน `/etc/conf.d/NAME`, ฟังก์ชันและตัวแปรของสคริปต์, `start-stop-daemon`
  และ `supervise-daemon` แบบของตัวเอง สถานะของสคริปต์ทั้ง 58 ตัวบน Alpine ตรงกับของ OpenRC (init.md ข้อ 7)
- **`phai-init` ไม่ได้ดูแลโปรแกรมของสคริปต์เหล่านี้เอง** การเปิดใหม่เมื่อตายเป็นไปตามสคริปต์ (มีถ้าสคริปต์ใช้
  `supervisor=supervise-daemon`) ตัวอย่างที่วัดได้: `chronyd` ของ Alpine ถูก `kill -9` แล้วไม่กลับมา ทั้งบน OpenRC
  และบน `phai-init` บริการที่ต้องการให้กลับมาเองจึงควรมีไฟล์บริการของไผ่ (หัวข้อ 9)

`/etc/inittab` ยังเป็นที่บอก getty: บรรทัด `respawn` ทุกบรรทัด (`tty1::respawn:/sbin/getty 38400 tty1`)
เป็นบริการชื่อ `getty-tty1` ที่ดูแลแบบ 6.1 บรรทัดชนิดอื่นใน inittab ไม่ถูกใช้

## 9. เขียนบริการใหม่

ตัวอย่าง แชร์ไฟล์ด้วย Samba (`smbd` ของ Alpine) ให้ `phai-init` ดูแลเอง:

```text
# /etc/phai/services/samba: แชร์ไฟล์ให้เครื่อง Windows ในออฟฟิศ
before = mkdir -p /var/log/samba /run/samba
run = /usr/sbin/smbd --foreground --no-process-group
log = /var/log/samba/phai.log
```

แล้ว `rc-update add samba default` และ `phai-init reload` (หัวข้อ 4.3, 6.4)

ข้อควรทำ:
1. โปรแกรมทำงาน**อยู่หน้า** ไม่แยกตัวเอง (หา `--foreground`, `-D`, `-f`, `-n` ในคู่มือของมัน)
2. จบเองเมื่อได้ SIGTERM ภายใน 10 วินาที
3. ไม่พึ่งตัวแปรสภาพแวดล้อมที่ไม่ได้ใส่ไว้ใน `env`
4. งานที่ต้องทำก่อนทุกครั้ง (สร้างโฟลเดอร์ สร้างกุญแจ) ใส่ `before` ให้**ทำซ้ำได้ไม่เสียหาย**
5. งานที่ทำแล้วจบ ใช้ `once = yes` อย่าใช้ `run` ที่จบเอง (จะถูกเปิดใหม่และกลายเป็น `broken`)
6. ไฟล์ใหม่หรือที่แก้มีผลเมื่อ `phai-init reload` (หัวข้อ 6.4) หรือในการบูตครั้งถัดไป

## 10. ที่ลองบนดิสก์ทดสอบของ Server แล้ว

1. `rc-update` รับบริการที่มีแค่ไฟล์บริการ (หัวข้อ 4.3)
2. คีย์ `user =` (หัวข้อ 3): บริการทดสอบรันเป็น `nobody` uid 65534
3. ลำดับขึ้นต่อกัน `after =` (หัวข้อ 4.2)
4. บริการบอกว่าพร้อมแล้ว: `ready = PATH` (หัวข้อ 3) บูตรอ 2.04 วินาทีให้บริการทดสอบพร้อม
5. `phai-init reload` (หัวข้อ 6.4)
6. `phaid` และจัดการเซิร์ฟเวอร์ถาม `phai-init` ตรง (หัวข้อ 7.1, ร3 ขั้น 2): `phaid` ที่อัปเดตตัวเองถูกเปิดใหม่ผ่าน
   `phai-init` (pid 1175 → 1375) หน้าจัดการเซิร์ฟเวอร์อ่านสถานะจาก `phai-init` และแสดง `phai-ntp` แทน chrony

ที่ยังไม่มี: ลำดับ `after` ข้าม runlevel (ไม่จำเป็น: runlevel ก่อนหน้าเปิดครบก่อนเสมอ), และ `ready` แบบที่บริการเขียนบอก
ผ่าน file descriptor แทน path

## 11. ไฟล์บริการบนแผ่น

บทบาทของ Server (เว็บ ฐานข้อมูล DHCP DNS เมล แชร์ไฟล์ งานพิมพ์ VPN, PHS และ PHP) มีไฟล์บริการบนแผ่นทุกตัว แต่ไม่อยู่ใน
runlevel จนกว่าผู้ดูแลเปิดบทบาทนั้นในจัดการเซิร์ฟเวอร์ (`phaid` ใส่และเอาลิงก์ออกเอง)

| บริการ | Server | Desktop | `run` |
|---|---|---|---|
| `syslog` | ✓ | ✓ | `/sbin/syslogd -n -t` |
| `acpid` | ✓ | ✓ | `/sbin/acpid -f` |
| `crond`, `phai-cron` | ✓ | ✓ | `/usr/sbin/crond -f -c /etc/crontabs` หรือ `/usr/local/bin/phai-cron run` (phai-cron แทน crond) |
| `phai-ntp` | ✓ | ✓ | `/usr/local/bin/phai-ntp run` |
| `phai-update` | ✓ | ✓ | `/usr/local/bin/phai-update serve` |
| `phai-display` | ✓ | ✓ | `/usr/local/bin/phai-display` (มี `before` ที่รอการ์ดจอได้ถึง 10 วินาที) |
| `phaid` | ✓ | - | `/usr/local/bin/phaid` |
| `phai-fw` | ✓ | - | `/usr/local/bin/phai-fw apply` (`once = yes`) |
| `phai-ssh` | ✓ | - | `/usr/local/bin/phai-ssh` (เปิดเฉพาะเครื่องที่ติดตั้งพร้อมกุญแจของ root; ไม่มีกุญแจก็ไม่มี SSH); `before = phai-fw refresh phai-ssh` เปิดพอร์ต 22 ตอนเริ่ม ซึ่งไฟร์วอลล์เปิดให้เฉพาะเมื่ออยู่ใน runlevel |
| `sshd` | ✓ (ไม่อยู่ใน runlevel) | - | `/usr/sbin/sshd -D -e` (`before = ssh-keygen -A`): ทางกลับไปหา OpenSSH หนึ่งรุ่น |
| `phai-web` | บทบาท | - | `/usr/local/bin/phai-web serve` ([web.md](web.md)) |
| `phai-php` | บทบาท | - | `/usr/sbin/php-fpm85 --nodaemonize` เป็นผู้ใช้ `phai-php`; `phaid` ใส่ลิงก์เมื่อมีเว็บ PHP ([web.md](web.md) ว3) |
| `phai-phs` | บทบาท | - | `phs serve --config /etc/phs` |
| `phai-sql` | บทบาท | - | `phai-sql-server` เป็นผู้ใช้ `phai-sql` ฟังที่ `127.0.0.1:3306` และ socket ([sql.md](sql.md)) |
| `phai-dhcp-server`, `phai-dns` | บทบาท | - | `phai-dhcp serve`, `phai-dns serve` |
| `phai-mail-server` | บทบาท | - | `phai-mail-server serve` ([mail.md](mail.md)) |
| `phai-smb` | บทบาท | - | `/usr/local/bin/phai-smb` ([smb.md](smb.md)) |
| `phai-print` | บทบาท | - | `phai-print serve` |
| `phai-desk-relay` | บทบาท | - | relay ของรีโมทไผ่ เป็นผู้ใช้ `phai-desk` ที่พอร์ต 5601 อ่านรหัสลับจาก `/etc/phai/desk/agent-secret` (`root:phai-desk 0640`); `before = phai-fw refresh phai-desk-relay` พอร์ตเปิดเฉพาะเมื่ออยู่ใน runlevel (ศูนย์รีโมทไผ่) |
| `phai-vpn` | บทบาท | - | `phai-vpn serve` (`before = modprobe tun`; [vpn.md](vpn.md)) |

ต้นฉบับ: `server/iso/overlay/etc/phai/services/` และ `desktop/iso/overlay/etc/phai/services/`
