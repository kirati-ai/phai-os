//! Draws the desktop as a picture (PNG), with windows standing in for programs, on any computer:
//! to see the look without a Linux machine.
//!
//!   cargo run -p phai-display --example preview -- OUT.png [W H] [menu]

use phai_display::canvas::{Canvas, Rect};
use phai_display::shell::{draw, when, Part, Scene, WinView};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = a.get(1).cloned().unwrap_or("desktop.png".into());
    let w: usize = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(1280);
    let h: usize = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(800);
    let with_menu = a.iter().any(|v| v == "menu");
    // the Server's screens from the start, so its program panel lists the Server's programs
    if a.iter().any(|v| v.starts_with("server")) {
        phai_display::shell::set_server(true);
    }
    let t0 = std::time::Instant::now();
    // `scale=2` (or 1.25, 1.5): W x H are the screen's physical pixels, drawn at that scale
    let sc: f32 = a.iter().find_map(|v| v.strip_prefix("scale=").and_then(|n| n.parse().ok())).unwrap_or(1.0);
    // `text=N`: the text size (shell::set_text_px), 11 to 24 pixels at 100 %
    if let Some(px) = a.iter().find_map(|v| v.strip_prefix("text=").and_then(|n| n.parse().ok())) {
        phai_display::shell::set_text_px(px);
    }
    // `lang=en`: the desktop in English (desktop.conf's `language = en`): every form in its .en.phs
    if let Some(lang) = a.iter().find_map(|v| v.strip_prefix("lang=")) {
        phai_surface::words::set_language(lang);
    }
    // `theme=ID` (one of the twelve: grove, morning, ocean, sky, sunset, dawn, royal, queen, graphite, mist,
    // lotus, bloom): a ready theme of แผงควบคุม ›
    // ปรับแต่ง; `plain`: its plain colour for a wallpaper; `light` / `dark`: that mode
    if let Some(id) = a.iter().find_map(|v| v.strip_prefix("theme=")) {
        let mut l = phai_surface::look::Look::default().choose(id);
        if a.iter().any(|v| v == "plain") {
            l.wallpaper = phai_surface::look::Wallpaper::Plain;
        }
        // `wall=lake|grove|dawn|ribbon`: one of Phai's own pictures
        if let Some(n) = a.iter().find_map(|v| v.strip_prefix("wall=")) {
            use phai_surface::look::Wallpaper as W;
            l.wallpaper = match n { "grove" => W::Grove, "dawn" => W::Dawn, "ribbon" => W::Ribbon, _ => W::Lake };
        }
        if a.iter().any(|v| v == "light") {
            l.mode = phai_surface::look::Mode::Light;
        } else if a.iter().any(|v| v == "dark") {
            l.mode = phai_surface::look::Mode::Dark;
        }
        phai_display::personalize::try_on(l);
    }
    let mut look = phai_display::look_scaled(w, h, sc);
    // the screen in logical units, for placing windows
    let (lw, lh) = ((w as f32 / sc).round() as i32, (h as f32 / sc).round() as i32);
    eprintln!("look ready in {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
    // a program's picture: ดูรูปไผ่ with the lake open, the same in every look
    let (pw, ph) = (420usize, 300usize);
    let lake = phai_image::decode(include_bytes!("../../../assets/wallpaper/lake-morning.jpg")).expect("the lake's picture");
    let pic: Vec<u32> = phai_display::personalize::place(&lake, pw, ph, phai_surface::look::Fit::Fill, 0).into_iter().map(|p| p | 0xFF00_0000).collect();
    let lines = vec!["เกี่ยวกับเครื่องนี้".to_string(), "เดสก์ท็อปไผ่ · Phai Desktop 1.0.0 · วิทยาทาน".into(), "วาดด้วย CPU ผ่าน DRM/KMS ไม่ใช้การ์ดจอ".into(), "ฟอนต์ Noto Sans Thai, IBM Plex Sans Thai (OFL)".into(), "ภาษาไทย: สระ วรรณยุกต์ น้ำ ที่ ปิ่น ญุ่ง ถูกที่".into()];
    // `notice`: the card of steps that did not start
    let failed_demo = vec!["networking".to_string(), "phai-ntp".to_string()];
    // `update`: a new version's card
    let update_demo = a.iter().any(|v| v == "update").then(|| phai_display::update_card::News { version: "1.0.1".into(), later: false, titles: ["สตูดิโอไผ่มากับเครื่อง", "ธีมสว่างขึ้นทุกสี", "Firefox ในกรอบไผ่", "อัปเดตผ่านเว็บ"].map(String::from).to_vec() });
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    // the program panel (programs.phf), as it opens
    let programs = with_menu.then(|| if std::env::args().any(|a| a == "services") { phai_display::programs::live_services("ไผ่ทดสอบ") } else { phai_display::programs::live("ไผ่ทดสอบ") });
    // `ask=shutdown` / `ask=restart` / `ask=shutdown-open`: ปิดเครื่องตอนนี้ไหม over the desktop
    // (with programs open: no count); with `server`, the Server's words
    let power_demo = a.iter().find_map(|v| v.strip_prefix("ask=")).map(|k| {
        use phai_display::power_ask::{Act, Ask};
        let open: Vec<String> = if k.contains("open") { ["สมุดจด", "ไฟล์", "เพลงไผ่", "ดูรูป"].map(String::from).to_vec() } else { vec![] };
        // `-locked`: asked from the lock screen; `-closing`: the programs asked to close, waited for
        let mut ask = Ask::new(if k.starts_with("restart") { Act::Restart } else { Act::Shutdown }, &open, phai_display::shell::server(), std::time::Instant::now() - std::time::Duration::from_secs(3));
        ask.locked = k.contains("locked");
        ask.closing = k.contains("closing");
        ask
    });
    // `secure`: the security page (Ctrl+Alt+Delete); `secure=N`: row N chosen by the arrows; with `powermenu`, its menu open
    let secure_demo = a.iter().find(|v| v.starts_with("secure")).map(|v| {
        let mut p = phai_display::secure::Page::new("ไผ่ทดสอบ");
        if let Some(n) = v.strip_prefix("secure=").and_then(|n| n.parse::<usize>().ok()) {
            p.chosen = Some(n.min(phai_display::secure::ROWS.len() - 1));
        }
        if a.iter().any(|v| v == "powermenu") {
            p.menu = phai_display::secure::power_menu(lw, lh, &p, true);
        }
        p
    });
    let scene = Scene {
        full_screen: false,
        cursor: None,
        windows: vec![
            WinView { title: "ดูรูปไผ่ · Phai Photos", rect: Rect::new(520, 130, pw as i32, ph as i32), pic: Some((&pic, pw, Rect::new(0, 0, pw as i32, ph as i32), Rect::new(0, 0, pw as i32, ph as i32))), active: false, lines: &[], setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![], clear: false },
            WinView { title: "เกี่ยวกับเครื่องนี้", rect: Rect::new(700, 330, 460, 200), pic: None, active: true, lines: &lines, setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![], clear: false },
        ],
        dock_held: None,
        tasks: vec![
            phai_display::shell::Task { title: "ดูรูปไผ่", active: false, owner: phai_display::shell::owner("phai-view", ""), minimized: false },
            phai_display::shell::Task { title: "ไฟล์ไผ่", active: false, owner: phai_display::shell::owner("phai-files", ""), minimized: false },
            phai_display::shell::Task { title: "foot", active: false, owner: phai_display::shell::owner("foot", ""), minimized: false },
            phai_display::shell::Task { title: "เกี่ยวกับเครื่องนี้", active: true, owner: phai_display::shell::Owner::App(phai_display::shell::app_index("about").unwrap()), minimized: false },
        ],
        app: "เกี่ยวกับเครื่องนี้",
        // the live CD (no dock, no menu) unless the menu is asked for
        live: !with_menu && update_demo.is_none(),
        icon_px: a.iter().find_map(|v| v.strip_prefix("icons").and_then(|n| n.parse().ok())).unwrap_or(phai_display::shell::ICON_DEFAULT),
        springs: None,
        programs: programs.as_ref(),
        ctx: None,
        person: "ไผ่ทดสอบ",
        thai: true,
        caps: false,
        when: when(secs),
        pointer: (900, 300),
        hover: Some((1, Part::Close)),
        volume: Some((40, false)),
        battery: Some(phai_sys::Battery { percent: 76, charging: true, plugged: true }),
        drives: 1,
        login: None,
        notice: if a.iter().any(|v| v == "notice") { Some(&failed_demo[..]) } else { None },
        update: update_demo.as_ref(),
        power_ask: power_demo.as_ref(),
        secure: secure_demo.as_ref(),
        toast: if with_menu || a.iter().any(|v| v == "hover") { None } else { Some("ภาษาไทย (เกษมณี)") },
        ghosts: vec![],
        quick: None,
        bell: None,
        unread: a.iter().any(|v| v == "unread"),
        switcher: None,
        snap_target: None,
        phai_menu: None,
    };
    let page: Option<u8> = a.iter().find_map(|v| v.strip_prefix("setup").and_then(|n| n.parse().ok()));
    let setup = phai_display::shell::Setup {
        show: a.iter().any(|v| v == "show"),
        try_first: true,
        page: page.unwrap_or(0),
        installed_on: Some("/dev/sda".into()),
        disks: vec![("/dev/sda".into(), "/dev/sda · 21.5 GB · VBOX HARDDISK".into()), ("/dev/nvme0n1".into(), "/dev/nvme0n1 · 512 GB · Samsung SSD 980".into())],
        chosen: Some(0),
        step: "ติดตั้งระบบจากแผ่น (ขั้นนี้นานที่สุด)".into(),
        done: 10,
        total: 21,
        part: (2, 4),
        part_name: "Installing the system".into(),
        doing: if a.iter().any(|v| v == "own") { Some((5, 31, "phai-dns".into())) } else { Some((312, 540, "firefox".into())) },
        doing_own: a.iter().any(|v| v == "own"),
        share: None,
        error: vec!["phai-install: mkfs.ext4 ended with exit status: 1".into()],
        fill: a.iter().find_map(|v| v.strip_prefix("fill=").and_then(|n| n.parse().ok())).unwrap_or(0.53),
        phase: 0.42,
        full_name: "รุ่ง กิตติคุณ".into(),
        login: "rung".into(),
        password: "ไผ่1234".into(),
        again: "ไผ่12".into(),
        machine: "rung-phai".into(),
        // `en`: the installer in English; `zone5`: the sixth time zone
        zone: a.iter().find_map(|v| v.strip_prefix("zone").and_then(|n| n.parse().ok())).unwrap_or(0),
        lang: a.iter().any(|v| v == "en") as u8,
        thai_layout: 0,
        field: 3,
        // the person's page shows what is wrong (`ok`: nothing)
        note: if page != Some(4) || a.iter().any(|v| v == "ok") { String::new() } else if a.iter().any(|v| v == "en") { "The two passwords are not the same".into() } else { "รหัสผ่านสองช่องไม่ตรงกัน".into() },
        carets: [None; 13],
        address: Default::default(),
        can_keep: true,
        // 06:45 in Bangkok; two hours more in Tokyo; every other zone as Bangkok's
        now: 23 * 3600 + 45 * 60,
        // PHAI_ZONEINFO=a folder as /usr/share/zoneinfo: the places' own
        zone_offsets: phai_display::shell::ZONES
            .iter()
            .map(|z| match std::env::var("PHAI_ZONEINFO") {
                Ok(at) => std::fs::read(format!("{at}/{}", z.0)).ok().and_then(|b| phai_sys::tz::offset_at(&b, 1_798_700_000)),
                Err(_) => Some(if z.0 == "Asia/Tokyo" { 9 * 3600 } else { 7 * 3600 }),
            })
            .collect(),
        // `find=ญี่ปุ่น`: typed on the time zones' page
        zone_find: a.iter().find_map(|v| v.strip_prefix("find=")).unwrap_or("").into(),
        ..Default::default()
    };
    // `chosen`: each field's words all chosen (Ctrl+A), as the form draws a choice
    let mut setup = setup;
    if a.iter().any(|v| v == "passok") {
        setup.again = setup.password.clone();
        setup.note.clear();
    }
    // the network page: `cable`: one in; `off`: Wi-Fi off; `joined`: connected; else one chosen, its password typed
    {
        use phai_display::login_wifi::Net;
        let en = setup.lang == 1;
        let has = |k: &str| a.iter().any(|v| v == k);
        let net = |id: &str, dbm: i32, kind: &str, connected: bool| {
            let words = phai_wifi::net_words(&phai_wifi::Net { kind: kind.into(), dbm: Some(dbm), connected, ..Default::default() });
            Net { id: id.into(), name: id.into(), words: if en { phai_wifi::english(&words) } else { words }, locked: kind != "open", known: false, connected }
        };
        let nets = if has("off") { vec![] } else { vec![net("บ้านไผ่", -48, "psk", has("joined")), net("Office-5G", -63, "psk", false), net("Cafe", -72, "open", false), net("Phone", -80, "psk", false)] };
        setup.wifi.nets = nets.clone();
        if !has("off") && !has("joined") && !has("cable") {
            setup.wifi.chosen = Some("บ้านไผ่".into());
            (setup.net_picked, setup.wifi.pass) = (true, "bamboo2027".into());
        }
        phai_display::setup::net_seen(&mut setup, Some(has("cable")), Some(!has("off")), nets, String::new(), false);
    }
    if a.iter().any(|v| v == "chosen") {
        for f in 0..5 {
            setup.carets[f] = Some(phai_display::shell::Caret { at: setup.field_str(f).len(), anchor: Some(0), top: 0 });
        }
    }
    // `setup11`, `setup12`: the code from the phone and the recovery codes (`ask`: one asked back)
    let rnd: [u8; 128] = std::array::from_fn(|i| phai_crypto::md::hmac_sha1(b"draft", &[i as u8])[0]);
    let issuer = if phai_display::shell::server() { "เซิร์ฟเวอร์ไผ่" } else { "ไผ่" };
    let (login, machine) = (setup.login.clone(), setup.machine.clone());
    setup.second.begin(&login, &machine, issuer, &rnd);
    setup.second.asking = a.iter().any(|v| v == "ask");
    if let Some(c) = a.iter().find_map(|v| v.strip_prefix("code=")) {
        setup.second.code = c.into();
    }
    let mut scene = scene;
    // `hover`: the dock's fourth icon under the pointer, as a spring that has settled
    let mut sp = phai_display::spring::Springs::default();
    sp.set("Dock.dock#dock3", 1.0);
    let mut sp_quick = phai_display::spring::Springs::default();
    if let Some(k) = a.iter().find_map(|v| v.strip_prefix("tip=")) {
        sp.set(&format!("Programs.programs#{k}"), 1.0);
    }
    if a.iter().any(|v| v == "hover") {
        scene.springs = Some(&sp);
        scene.live = false;
    }
    // `menu tip=power|logout|lock`: the program panel's button under the pointer, its tip beside it
    if a.iter().any(|v| v.starts_with("tip=")) {
        scene.springs = Some(&sp);
    }
    // `pins=CMD,CMD`: the dock pinned so (ไผ่ always first); with `pinmenu`, the right-click menu of
    // the second pinned tile ("เอาออกจาก dock") and of the first unpinned open one ("ปักไว้ที่ dock")
    if let Some(p) = a.iter().find_map(|v| v.strip_prefix("pins=")) {
        phai_display::shell::set_pins(Some(p.split(',').map(String::from).collect()));
        scene.springs = Some(&sp);
        scene.live = false;
        scene.toast = None;
    }
    let pin_rows: Vec<(String, &'static str, bool)> = vec![("เปิด".into(), "forward", true), ("เอาออกจาก dock".into(), "pin", true), ("เปลี่ยนชื่อ…".into(), "edit", true), ("ถอนโปรแกรม (มากับเครื่อง)".into(), "delete", false), ("ติดตั้งโปรแกรม…".into(), "install", true)];
    let unpinned_rows: Vec<(String, &'static str, bool)> = vec![("สลับไปหน้าต่างนี้".into(), "window", true), ("ปักไว้ที่ dock".into(), "pin", true), ("ย่อ".into(), "back", true), ("ขยายเต็มจอ".into(), "add", true), ("ปิด".into(), "close", true)];
    if a.iter().any(|v| v == "pinmenu" || v == "pinmenu2") {
        use phai_display::dock::Tile;
        let live = phai_display::dock::live(&scene.tasks, None);
        let (rows, tile) = if a.iter().any(|v| v == "pinmenu2") { (&unpinned_rows, Tile::Win(0)) } else { (&pin_rows, Tile::App(1)) };
        let r = phai_display::dock::place(&live, lw, lh, tile).expect("the tile");
        scene.ctx = Some((&rows[..], (r.x + r.w / 2, r.y + 6)));
        scene.springs = None;
        scene.pointer = (r.x + r.w / 2, r.y + 6);
    }
    // Phai Server's desktop: `preview OUT.png W H server[N]` draws จัดการเซิร์ฟเวอร์ at page N
    let server_page: Option<usize> = a.iter().find_map(|v| v.strip_prefix("server").map(|n| n.parse().unwrap_or(0)));
    let mut sv = phai_display::shell::ServerView {
        bios: true,
        page: server_page.unwrap_or(0),
        read: true,
        note: String::new(),
        perf: Default::default(),
        data: phai_display::server::ServerData {
            ok: Some(true),
            warnings: vec![],
            facts: vec![("เครื่อง".into(), "phai-office · เซิร์ฟเวอร์ไผ่ · Phai Server 1.0.0".into()), ("เปิดมาแล้ว".into(), "3 วัน 4 ชั่วโมง".into()), ("หน่วยความจำ".into(), "ใช้ 118 MiB จาก 1973 MiB".into()), ("งานในเครื่อง".into(), "0.02 0.05 0.01".into()), ("บริการหลักไผ่ (phaid)".into(), "รุ่น 1.0.0 ใช้ 3 MiB".into()), ("ดิสก์".into(), "ใช้ไป 3%".into())],
            services: vec![("บริการหลักไผ่ (phaid)".into(), true), ("เข้าจากที่อื่น (SSH)".into(), true), ("นาฬิกา (chrony)".into(), true), ("งานตามเวลา (cron)".into(), true), ("บันทึกระบบ (syslog)".into(), true), ("เครือข่าย".into(), true)],
            network: vec![("eth0".into(), "192.168.1.20/24 · อัตโนมัติ (DHCP) · สายต่ออยู่".into()), ("eth1".into(), "192.168.50.1/24 · กำหนดเอง · สายต่ออยู่".into())],
            name_time: vec![("ชื่อเครื่อง".into(), "phai-office".into()), ("หาในวงแลน".into(), "phai-office.local".into()), ("เขตเวลา".into(), "Asia/Bangkok".into())],
            users: vec![("รุ่ง กิตติคุณ".into(), "ชื่อเข้าระบบ rung".into()), ("กุญแจ SSH ของผู้ดูแล".into(), "1 กุญแจ".into())],
            backups: vec!["phai-office-20261203-020000-nightly.phai-backup".into(), "phai-office-20261202-020000-nightly.phai-backup".into()],
            version: "1.0.0".into(),
            office: Some(phai_display::server::Office {
                server: "phai-office".into(),
                pin: Some(("482915".into(), 540, 1)),
                machines: ["acc-01", "acc-02", "boss", "desk-1", "front", "sales-1", "sales-2"].iter().enumerate().map(|(i, n)| (n.to_string(), 1_796_000_000 + i as u64 * 86_400)).collect(),
            }),
            // แชร์ไฟล์ on (phaid can turn it on and off); the others not yet
            role_words: vec![],
            roles: vec![Some(true), Some(false), Some(false), None],
            shares: [("docs", "เอกสารกลาง", "/srv/docs", "ทุกคน อ่าน · ฝ่ายบัญชี อ่านเขียน"), ("sales", "ฝ่ายขาย", "/srv/sales", "ฝ่ายขาย อ่านเขียน · หัวหน้า จัดการ"), ("boss", "ผู้บริหาร", "/srv/boss", "มานะ อ่านเขียน · สิทธิ์ของโฟลเดอร์ย่อย 2 ข้อ")]
                .iter()
                .map(|(n, d, dir, w)| phai_display::server::ShareRow { name: n.to_string(), display: d.to_string(), dir: dir.to_string(), who: w.to_string() })
                .collect(),
        },
        confirm: Some("boss".into()),
        // ชื่อเครื่องและเวลา: a new name being typed in the box
        name_edit: phai_surface::edit::Edit::new(if server_page == Some(4) { "office-2" } else { "" }),
        name_focus: server_page == Some(4),
        lists: Default::default(),
        ..Default::default()
    };
    {
        // a minute of made-up work for ประสิทธิภาพ
        let mut raw = phai_display::server::Raw { cpus: 4, mem_total_kib: 2_020_000, ..Default::default() };
        for t in 0..61u64 {
            let x = t as f64;
            raw.cpu_total += 400;
            raw.cpu_busy += (40.0 + 34.0 * (x / 6.0).sin() + 18.0 * (x / 2.3).sin()).max(4.0) as u64;
            raw.mem_used_kib = 118_000 + (6_000.0 * (x / 15.0).sin()) as u64 + t * 300;
            raw.rx += (120_000.0 + 90_000.0 * (x / 4.0).sin().abs() + if t % 17 < 3 { 400_000.0 } else { 0.0 }) as u64;
            raw.tx += (30_000.0 + 20_000.0 * (x / 5.0).cos().abs()) as u64;
            raw.read += if t % 11 < 2 { 2_500_000 } else { 40_000 };
            raw.written += (300_000.0 + 250_000.0 * (x / 7.0).sin().abs()) as u64;
            sv.perf.add(raw, 1.0);
        }
    }
    if server_page.is_some() {
        phai_display::shell::set_server(true);
        let (sw, sh) = (phai_display::shell::SERVER_W, phai_display::shell::SERVER_H);
        scene.windows = vec![WinView { title: "จัดการเซิร์ฟเวอร์ไผ่ · Phai Server Manager", rect: Rect::new((lw - sw) / 2, (lh - sh + 28) / 2, sw, sh), pic: None, active: true, lines: &[], setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: Some(&sv), extras: vec![], clear: false }];
        scene.tasks = vec![phai_display::shell::Task { title: "จัดการเซิร์ฟเวอร์ไผ่", active: true, owner: phai_display::shell::Owner::App(phai_display::shell::app_index("server-manager").unwrap()), minimized: false }];
        scene.app = "จัดการเซิร์ฟเวอร์ไผ่ · Phai Server Manager";
        scene.live = false;
        scene.battery = None;
        scene.volume = None;
        scene.drives = 0;
    }
    let mut login = phai_display::shell::Login { who: "รุ่ง กิตติคุณ".into(), password: "ไผ่ไผ่".into(), note: String::new(), locked: a.iter().any(|v| v == "lock"), curtain: a.iter().any(|v| v == "curtain"), ..Default::default() };
    // `curtain`: the login page before a key or a press (the time, the date, the system's name)
    // `people`: three on the machine, the second chosen (the page to choose who logs in)
    if a.iter().any(|v| v == "people") {
        login = phai_display::shell::Login::of(vec![("rung".into(), "รุ่ง กิตติคุณ".into()), ("noi".into(), "น้อย".into()), ("somchai".into(), "Somchai Jaidee".into())], "noi");
        login.password = "ไผ่".into();
    }
    // `other`: one person and ผู้ใช้อื่น (with `lock`, the lock screen); `other=NAME`: ผู้ใช้อื่น chosen,
    // NAME typed and its password asked
    if let Some(o) = a.iter().find(|v| v.starts_with("other")) {
        login = phai_display::shell::Login::of(vec![("rung".into(), "รุ่ง กิตติคุณ".into())], "rung").with_other(None);
        login.locked = a.iter().any(|v| v == "lock");
        if let Some(name) = o.strip_prefix("other=") {
            login.choose(1);
            name.chars().for_each(|c| {
                login.type_char(c);
            });
            login.name_done();
            login.password = "ไผ่".into();
        }
    }
    // `linux`: as on a machine that runs on Linux; else Phai Kernel
    // `phone`: a server's login page, its admin with no second key yet
    if a.iter().any(|v| v == "phone") {
        login.phone = Some(Box::new(phai_display::setup::alone("rung", "office-1", 0)));
    }
    // `code`: the login page after a right password, the phone's code asked
    if a.iter().any(|v| v == "code") {
        login.must_code();
        login.code = "492".into();
    }
    // `wifi`: the login page's Wi-Fi card open, the one chosen asking for its password
    login.wifi_here = true;
    if a.iter().any(|v| v == "wifi") {
        let net = |id: &str, words: &str, locked, connected| phai_display::login_wifi::Net { id: id.into(), name: id.into(), words: words.into(), locked, known: false, connected };
        let mut c = phai_display::login_wifi::Card::default();
        c.fill(Some(true), vec![net("บ้านไผ่ 5G", "สัญญาณแรง · มีรหัสผ่าน", true, false), net("ร้านกาแฟหน้าปากซอย", "สัญญาณปานกลาง · ไม่มีรหัสผ่าน", false, false), net("Office", "สัญญาณอ่อน · มีรหัสผ่าน", true, false)], String::new(), false);
        "ไผ่12345".chars().for_each(|k| c.type_char(k));
        login.wifi = Some(c);
    }
    login.kernel = Some(if a.iter().any(|v| v == "linux") { "Linux Kernel" } else { "Phai Kernel" });
    // `powermenu`: the power key's menu open above it (พักเครื่อง, เริ่มใหม่, ปิดเครื่อง)
    if a.iter().any(|v| v == "powermenu") {
        login.power_menu = phai_display::login::power_menu(lw, lh, &login, true);
        scene.pointer = (lw - 70, lh - 80);
    }
    if a.iter().any(|v| v == "login" || v == "lock" || v == "curtain" || v == "people" || v.starts_with("other")) {
        scene.login = Some(&login);
    }
    let mut sudo = phai_display::shell::Sudo { who: "รุ่ง กิตติคุณ".into(), what: "เทอร์มินัลผู้ดูแล".into(), password: "ไผ่ไผ่".into(), note: "รหัสผ่านไม่ถูกต้อง".into(), ..Default::default() };
    if a.iter().any(|v| v == "code") {
        (sudo.coding, sudo.password, sudo.note) = (true, "492".into(), String::new());
    }
    if a.iter().any(|v| v == "sudo") {
        let (sw, sh) = (phai_display::shell::SUDO_W, phai_display::shell::SUDO_H);
        scene.windows = vec![WinView { title: "ยืนยันเจ้าของเครื่อง", rect: Rect::new((lw - sw) / 2, (lh - sh + 28) / 2, sw, sh), pic: None, active: true, lines: &[], setup: None, framed: true, showcase: false, machine: None, control: None, sudo: Some(&sudo), server: None, extras: vec![], clear: false }];
    }
    // `setup10`: a server's address, filled in (`auto`: from DHCP)
    setup.address = phai_display::shell::Address { card: "eth0".into(), auto: a.iter().any(|v| v == "auto"), boxes: ["192.168.1.10", "255.255.255.0", "192.168.1.1", "192.168.1.1"].map(String::from), ..Default::default() };
    if page.is_some() {
        let (sw, sh) = (phai_display::shell::SETUP_W, phai_display::shell::SETUP_H);
        // the window's title in the installer's language, as main.rs names it
        let title = if phai_display::shell::server() { setup.say("ติดตั้งเซิร์ฟเวอร์ไผ่", "Install Phai Server") } else { setup.say("ติดตั้งเดสก์ท็อปไผ่", "Install Phai Desktop") };
        scene.windows = vec![WinView { title, rect: Rect::new((lw - sw) / 2, (lh - sh + 28) / 2, sw, sh), pic: None, active: true, lines: &[], setup: Some(&setup), framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![], clear: false }];
        scene.tasks = vec![phai_display::shell::Task { title: if phai_display::shell::server() { "ติดตั้งเซิร์ฟเวอร์ไผ่" } else { "ติดตั้งเดสก์ท็อปไผ่" }, active: true, owner: phai_display::shell::Owner::App(phai_display::shell::app_index("setup").unwrap()), minimized: false }];
        scene.app = if phai_display::shell::server() { "ติดตั้งเซิร์ฟเวอร์ไผ่" } else { "ติดตั้งเดสก์ท็อปไผ่" };
        scene.toast = None;
        scene.hover = None;
        scene.pointer = (900, 560);
    }
    // `machine`: เกี่ยวกับเครื่องนี้ (about.phf)
    let machine = {
        let en = phai_surface::words::language() == "en";
        let rows = if en { ["Phai OS 1.0.0", "Phai Kernel 0.1.0", "phai-server", "Gigabyte B85M-HD3-A", "Intel Core i3-4130 3.40 GHz · 4 threads", "3.8 GB", "Intel HD Graphics 4400", "1920 × 1080 · 60 Hz", "120 GB · free 105 GB", "3 days 4 hours"] } else { ["ระบบปฏิบัติการไผ่ · Phai OS 1.0.0", "เคอร์เนลไผ่ · Phai Kernel 0.1.0", "phai-server", "Gigabyte B85M-HD3-A", "Intel Core i3-4130 3.40 GHz · 4 เธรด", "3.8 GB", "Intel HD Graphics 4400", "1920 × 1080 · 60 Hz", "120 GB · ว่าง 105 GB", "3 วัน 4 ชั่วโมง"] };
        phai_display::about::Machine { en, server: phai_display::shell::server(), version: "1.0.0 รุ่นทดลอง · Preview".into(), rows: rows.map(String::from) }
    };
    if a.iter().any(|v| v == "machine") {
        let (ww, wh) = (phai_display::about::W, phai_display::about::H);
        scene.windows = vec![WinView { title: phai_display::about::title(), rect: Rect::new((lw - ww) / 2, (lh - wh + 28) / 2, ww, wh), pic: None, active: true, lines: &[], setup: None, framed: true, showcase: false, machine: Some(&machine), control: None, sudo: None, server: None, extras: vec![], clear: false }];
        scene.tasks = vec![];
        scene.toast = None;
        scene.hover = None;
        scene.pointer = (1220, 160);
    }
    // `showcase`: ไผ่มีอะไรให้ (showcase.phf); ตั้งค่า is แผงควบคุม now (`control`)
    if a.iter().any(|v| v == "showcase") {
        let (ww, wh) = (phai_display::shell::SHOWCASE_W, phai_display::shell::SHOWCASE_H);
        scene.windows = vec![WinView { title: "ไผ่มีอะไรให้", rect: Rect::new((lw - ww) / 2 - 60, (lh - wh + 28) / 2, ww, wh), pic: None, active: true, lines: &[], setup: None, framed: true, showcase: true, machine: None, control: None, sudo: None, server: None, extras: vec![], clear: false }];
        scene.tasks = vec![phai_display::shell::Task { title: "", active: true, owner: phai_display::shell::Owner::App(phai_display::shell::app_index("about").unwrap()), minimized: false }];
        scene.app = "ไผ่มีอะไรให้";
        scene.toast = None;
        scene.hover = None;
        scene.pointer = (1220, 160);
    }
    // `control`: แผงควบคุม's System page; `control-open`: its text-size combo open (Studio's combo);
    // `control-wifi`: its network page with Wi-Fi networks, one chosen, a password typed
    let mut cp = phai_surface::Live::default();
    if a.iter().any(|v| v == "control" || v == "control-open" || v == "control-wifi" || v == "control-office" || v == "control-office-in" || v == "control-power" || v == "control-power-pc" || v == "control-print" || v == "control-bt" || v == "control-bt-none" || v.starts_with("control-disk") || v.starts_with("control-ssh")) {
        let form = &phai_display::control_panel_ui::FORM;
        let (ww, wh) = (form.size[0], form.size[1]);
        let mut v = phai_display::control_panel::View { bios: true, page: 1, person: "ไผ่ทดสอบ".into(), size: (w as u16, h as u16), auto: true, modes: vec![(w as u16, h as u16), (1920, 1200), (1920, 1080), (1600, 900), (1280, 800), (1024, 768), (800, 600)], scale: (sc * 100.0).round() as u16, volume: Some((40, false)), chimes: true, rates: vec![90, 60], hz: 90, dock_hide: !a.iter().any(|v| v == "nohide"), ..Default::default() };
        // `page=N`: another page of แผงควบคุม (3 หน้าตา)
        if let Some(p) = a.iter().find_map(|v| v.strip_prefix("page=").and_then(|n| n.parse().ok())) {
            v.page = p;
        }
        // `part=bg` / `part=col`: ปรับแต่ง › พื้นหลัง or › สี
        use phai_display::personalize::{show_part, Sub};
        match a.iter().find_map(|v| v.strip_prefix("part=")) {
            Some("bg") => show_part(Sub::Background),
            Some("col") => show_part(Sub::Colours),
            _ => show_part(Sub::Main),
        }
        // as phai-display fills it on a machine: the edition, หน้าแรก's cards, เกี่ยวกับเครื่อง
        v.server = server_page.is_some();
        v.machine = if v.server { "phai-office".into() } else { "phai-desktop".into() };
        v.model = "QEMU Standard PC (Q35 + ICH9, 2009)".into();
        v.net = "eth0 · 10.0.2.15".into();
        v.update = if v.server { "เซิร์ฟเวอร์ไผ่ · Phai Server 1.0.0".into() } else { "เดสก์ท็อปไผ่ · Phai Desktop 1.0.0".into() };
        // `rename`: หน้าแรก's เปลี่ยนชื่อ open
        v.renaming = a.iter().any(|v| v == "rename");
        // each page's lines as phai-display fills them on a machine
        v.lines = match v.page {
            2 => vec!["Wi-Fi: เชื่อมต่อกับ office แล้ว".into(), "ที่อยู่: wlan0 192.168.1.37/24".into(), "เราเตอร์: 192.168.1.1 · DNS: 192.168.1.1".into()],
            5 => vec!["ผู้ใช้ของเครื่อง: ไผ่ทดสอบ".into(), "เพิ่มคน เปลี่ยนรหัสผ่าน ต้องใส่รหัสของเจ้าของเครื่องก่อน".into()],
            6 => vec!["วันอาทิตย์ 6 ธันวาคม 2569  12:30".into(), "เวลาประเทศไทย (UTC+7) ปีพุทธศักราช".into()],
            7 => vec![String::new(), String::new(), String::new(), "ปิดเมื่อโปรแกรม Windows ตัวไหนวาดผิด จะวาดผ่าน X11 แทน".into()],
            8 => vec!["เดสก์ท็อปไผ่ · Phai Desktop 1.0.0".into(), "อัปเดตของไผ่ลงนามแล้วทุกชิ้น ดูและติดตั้งในศูนย์โปรแกรม".into()],
            _ => v.lines.clone(),
        };
        if v.page == 2 {
            v.wifi_on = Some(true);
        }
        // `page=4`: the programs as phai-display lists them; `find=WORDS`: typed in ค้นหาโปรแกรม
        if v.page == 4 {
            let apps = phai_display::shell::apps().iter().filter(|a| !matches!(a.cmd, "logout" | "lock" | "setup" | "about"));
            v.programs = apps.map(|a| phai_display::control_panel::ProgramRow { id: a.cmd.into(), name: a.name().into(), more: "รุ่น 1.5.4 · ไผ่ · 29 ธ.ค. 2569".into(), size: "6.4 MB".into(), icon: a.icon.into(), removable: phai_display::removing::may_go(a.cmd) }).collect();
            v.programs.push(phai_display::control_panel::ProgramRow { id: "app none".into(), name: "โปรแกรมที่ไม่มีภาพ".into(), size: "317.7 MB".into(), removable: true, ..Default::default() });
            if let Some(q) = a.iter().find_map(|v| v.strip_prefix("find=")) {
                cp.edits.entry("apps_find".into()).or_default().text = q.into();
            }
        }
        if a.iter().any(|v| v == "control-wifi") {
            use phai_wifi::{net_words, Net};
            let nets = [("office", "psk", Some(-58), true, true), ("บ้านไผ่ 5G", "psk", Some(-49), false, false), ("ร้านกาแฟริมทาง", "open", Some(-72), false, false), ("Monrak-Guest", "psk", Some(-81), false, true), ("HR-Corp", "8021x", Some(-66), false, false)];
            v.page = 2;
            v.wifi_on = Some(true);
            v.wifi = nets
                .iter()
                .enumerate()
                .map(|(i, &(name, kind, dbm, connected, known))| {
                    let n = Net { path: format!("/n/{i}"), name: name.into(), kind: kind.into(), connected, known: known.then(|| "/k".into()), device: "/d".into(), dbm };
                    (n.path.clone(), n.name.clone(), net_words(&n), (if connected { "ok" } else if kind == "open" { "network" } else { "key" }).to_string())
                })
                .collect();
            v.lines = vec!["Wi-Fi: เชื่อมต่อกับ office แล้ว".into(), "ที่อยู่: wlan0 192.168.1.37/24".into(), "เราเตอร์: 192.168.1.1 · DNS: 192.168.1.1".into()];
            phai_display::control_panel::refresh(&mut cp, &v);
            cp.lists.get_mut("wifi").unwrap().chosen = Some(1);
            cp.edits.entry("wifi_pass".into()).or_default().text = "ไผ่12345".into();
            cp.focus = Some("wifi_pass".into());
        }
        // `control-disk`: เข้ารหัสดิสก์ off; `control-disk=key` its recovery key shown, `=pass` the
        // password asked, `=working` encrypting at 37 %, `=on` on, `=tpm` on and sealed to the TPM,
        // `=tpm-next` on, to be sealed at the next boot, `=backups` off with the backups lacking a
        // recovery key, `=backups-key` that key shown
        if let Some(m) = a.iter().find_map(|v| v.strip_prefix("control-disk")) {
            use phai_display::control_panel::{DiskFor, DiskStep, DISK};
            v.page = DISK;
            v.disk.may = true;
            v.disk.state = "off".into();
            let key = "045353-412698-000759-286143-610940-133221-500115-071643";
            match m {
                "=key" | "=backups-key" => {
                    v.disk.step = DiskStep::Key(if m == "=key" { DiskFor::Encrypt } else { DiskFor::Backups });
                    v.disk.key = key.into();
                    let (side, px) = phai_qr::encode(key.as_bytes(), phai_qr::Level::M).unwrap().to_rgba(4);
                    let k = ((164.0 * sc) as usize / side).max(1);
                    let n = side * k;
                    let mut rgba = vec![0u8; n * n * 4];
                    for y in 0..n {
                        for x in 0..n {
                            let i = ((y / k) * side + x / k) * 4;
                            rgba[(y * n + x) * 4..(y * n + x) * 4 + 4].copy_from_slice(&px[i..i + 4]);
                        }
                    }
                    cp.set_image("disk_qr", n, n, rgba);
                }
                "=pass" => {
                    v.disk.step = DiskStep::Password(DiskFor::Encrypt);
                    v.disk.note = "ตั้งรหัสผ่านของดิสก์ (อย่างน้อย 8 ตัว) ที่จะขอทุกครั้งที่เปิดเครื่อง".into();
                    cp.edits.entry("disk_pass".into()).or_default().text = "ไผ่12345".into();
                    cp.focus = Some("disk_pass2".into());
                }
                "=working" => {
                    v.disk.state = "working".into();
                    v.disk.permille = 371;
                    v.disk.seconds_left = 1250;
                }
                "=on" => v.disk.state = "on".into(),
                // the disk off and the backups without a recovery key (docs/backup-format.md 6)
                "=backups" => v.disk.backup_key = Some(false),
                "=tpm" | "=tpm-next" => {
                    v.disk.state = "on".into();
                    v.disk.tpm = if m == "=tpm" { "sealed" } else { "next" }.into();
                }
                _ => {}
            }
            v.lines = phai_display::control_panel::disk_lines(&v.disk);
        }
        // `control-ssh`: การเข้าดูแลเครื่องทาง SSH off with no keys; `=on` on with two keys, one chosen;
        // `=make` making a key (a USB drive, the passphrase typed); `=add` a .pub chosen on the drive;
        // `=off` turning it off (the password asked); `=row`: ระบบ with its row
        if let Some(m) = a.iter().find_map(|v| v.strip_prefix("control-ssh")) {
            use phai_display::ssh_page::{Seen, Shown, Step};
            v.page = if m == "=row" { 15 } else { phai_display::control_panel::SSH };
            let on = m != "" && m != "=row";
            let keys = if on { vec![("SHA256:9cJ1yQe0uH2wq8mXz3Vb7Lr5kT4pN6sA1dF0gH2jK8".to_string(), "Ed25519".to_string(), "phai-desktop-20261221".to_string(), true), ("SHA256:Qm4tR8vW2xY6zA0bC3dE5fG7hJ9kL1mN3pQ5rS7tU9".to_string(), "ECDSA".to_string(), "somchai@helpdesk".to_string(), true)] } else { vec![] };
            let seen = Seen { on, here: true, password: false, host: if on { "SHA256:Xk2pL9qR4sT7uV0wY3zA6bC9dE2fG5hJ8kM1nP4qR7".into() } else { String::new() }, keys, drives: vec!["/media/rung/KINGSTON".into()], pubs: vec![("/media/rung/KINGSTON/somchai.pub".into(), "SHA256:Qm4tR8vW2xY6zA0bC3dE5fG7hJ9kL1mN3pQ5rS7tU9".into()), ("/media/rung/KINGSTON/keys/old-rsa.pub".into(), String::new())] };
            let step = match m {
                "=make" => Step::Make,
                "=add" => Step::Add,
                "=off" => Step::Switch(false),
                _ => Step::Start,
            };
            v.ssh = Shown { seen: Some(seen), step, may: true, keys: true, ..Default::default() };
            // `=door`, `=door-open`, `=door-in`: ให้ช่างเข้าดูแล shut, waiting, a helper in
            if m.starts_with("=door") {
                use phai_ssh::door::{Guest, Shown as Door};
                v.ssh.keys = false;
                v.ssh.seen.as_mut().unwrap().on = false;
                v.ssh.door = phai_display::helper_ask::Page { address: "192.168.0.113".into(), shown: Door { open: m != "=door", left: 290, ask: None, guest: (m == "=door-in").then(|| Guest { from: "192.168.0.105".into(), left: 3110 }) }, ..Default::default() };
            }
            phai_display::control_panel::refresh(&mut cp, &v);
            if m == "=on" {
                cp.lists.get_mut("ssh_keys").unwrap().chosen = Some(1);
            }
            if m == "=add" {
                cp.lists.get_mut("ssh_pubs").unwrap().chosen = Some(0);
            }
            if m == "=make" {
                cp.edits.entry("ssh_phrase".into()).or_default().text = "ไผ่-กุญแจ-2026".into();
                cp.edits.entry("ssh_phrase2".into()).or_default().text = "ไผ่-กุญแจ-2026".into();
            }
            if step != Step::Start {
                cp.focus = Some("ssh_pass".into());
            }
        }
        // `control-office`: ออฟฟิศ in no office, two Servers found, one chosen, a PIN typed;
        // `control-office-in`: in one, with ออกจากออฟฟิศ
        if a.iter().any(|v| v == "control-office" || v == "control-office-in") {
            v.page = 9;
            v.office_may = true;
            if a.iter().any(|v| v == "control-office-in") {
                v.office = Some("phai-office".into());
                v.lines = vec!["เครื่องนี้อยู่ในออฟฟิศ phai-office".into(), "ชื่อในออฟฟิศ desk-1 · เซิร์ฟเวอร์ที่ 192.168.1.20".into()];
            } else {
                v.lines = vec!["เครื่องนี้ยังไม่ได้อยู่ในออฟฟิศใด".into(), "เมื่อเข้าร่วมแล้ว คนในออฟฟิศเข้าระบบเครื่องนี้ด้วยบัญชีของออฟฟิศได้".into()];
                v.servers = vec![("192.168.1.20".into(), "phai-office".into(), "192.168.1.20 · เซิร์ฟเวอร์ไผ่ 1.0.0".into()), ("192.168.1.31".into(), "phai-branch".into(), "192.168.1.31 · เซิร์ฟเวอร์ไผ่ 1.0.0".into())];
                v.office_note = "พบเซิร์ฟเวอร์ 2 เครื่อง เลือกเครื่องหนึ่ง แล้วใส่ PIN ที่ขึ้นใน จัดการเซิร์ฟเวอร์ไผ่ > ออฟฟิศ".into();
                phai_display::control_panel::refresh(&mut cp, &v);
                cp.lists.get_mut("servers").unwrap().chosen = Some(0);
                cp.edits.entry("office_pin".into()).or_default().text = "482915".into();
            }
        }
        // `control-power`: พลังงานและแบตเตอรี่ on a laptop on battery (lid, hibernate, the CPUs'
        // preference); `control-power-pc`: on a desktop computer (no battery, no lid)
        if a.iter().any(|v| v == "control-power" || v == "control-power-pc") {
            use phai_display::power::*;
            v.page = 10;
            let laptop = a.iter().any(|v| v == "control-power");
            v.power_caps = Caps { lid: laptop, battery: laptop, sleep: Some("mem"), hibernate: laptop, modes: ModeHow { prefs: vec!["power".into(), "balance_performance".into(), "performance".into()], ..ModeHow::default() }, backlight: laptop, server: false };
            v.battery = laptop.then_some(Reading { percent: 76, plugged: false, charging: false, minutes: Some(195), health: Some(91), unread: false });
            v.saver = false;
            v.power = Settings::default();
        }
        // `control-print`: เครื่องพิมพ์ with three printers, the default printing (its inks, a
        // warning, two jobs)
        if a.iter().any(|v| v == "control-print") {
            use phai_print::printers::*;
            v.page = 11;
            let mut a1 = Printer::new("Brother HL-L2350DW", "ipp://192.168.1.40/ipp/print");
            a1.location = "ห้องบัญชี".into();
            let mut b = Printer::new("HP Color LaserJet MFP M283fdw", "ipp://192.168.1.41/ipp/print");
            b.location = "ชั้น 2".into();
            let c = Printer::new("Epson L3250", "ipp://192.168.1.52/ipp/print");
            for p in [a1, b.clone(), c] {
                v.printers.add(p);
            }
            v.printers.default = Some(b.uri.clone());
            let st = Status {
                model: "HP Color LaserJet MFP M283fdw".into(),
                location: "ชั้น 2".into(),
                state: State::Busy,
                reasons: vec!["toner-low-warning".into()],
                markers: ["Black", "Cyan", "Magenta", "Yellow"].iter().zip([12, 64, 81, 45]).map(|(n, l)| Marker { name: n.to_string(), color: String::new(), level: l, low: 15 }).collect(),
                media: vec![A4.into(), "iso_a5_148x210mm".into(), "na_letter_8.5x11in".into()],
                color: true,
                sides: Sides::ALL.to_vec(),
                qualities: vec![Quality::Draft, Quality::Normal, Quality::High],
                raster: true,
                ..Status::default()
            };
            v.printer_status = Some((b.uri.clone(), Ok(st)));
            v.jobs = vec![Job { id: 41, name: "รายงานประจำเดือน.pdf".into(), user: "ไผ่ทดสอบ".into(), state: 5, pages: None }, Job { id: 42, name: "ใบเสนอราคา.docx".into(), user: "ไผ่ทดสอบ".into(), state: 3, pages: None }];
            v.print_note = "พบเครื่องพิมพ์ 3 เครื่อง ทุกเครื่องอยู่ในรายการแล้ว".into();
            phai_display::control_panel::refresh(&mut cp, &v);
            cp.lists.get_mut("jobs").unwrap().chosen = Some(1);
            // `other`: the first printer chosen (not the default: its button shows)
            if a.iter().any(|v| v == "other") {
                cp.lists.get_mut("printers").unwrap().chosen = Some(0);
                phai_display::control_panel::refresh(&mut cp, &v);
            }
        }
        // `control-bt`: บลูทูธ on, four devices (a keyboard connected with its battery, a mouse
        // paired, headphones and a phone found), the phone chosen (`ask`: asking to compare a
        // number); `control-bt-none`: the service not running
        if a.iter().any(|v| v == "control-bt" || v == "control-bt-none") {
            use phai_bluetooth::client::{adapter_line, device_line, Ask};
            v.page = 12;
            if a.iter().any(|v| v == "control-bt-none") {
                v.bt = Some(Err("บริการบลูทูธไม่ได้ทำงานอยู่".into()));
            } else {
                v.bt = Some(Ok(()));
                v.bt_adapters = vec![adapter_line("adapter hci0 9C:B6:D0:12:34:56 power=on scan=on visible=on connectable=on rfkill=no version=5.2 \"phai-desktop\"").unwrap()];
                v.bt_devices = [
                    "device hci0 DC:2C:26:01:02:03 bredr keyboard paired=yes saved=yes connected=yes input=ready battery=82 rssi=- \"Keychron K2\"",
                    "device hci0 F4:73:35:0A:0B:0C le-random mouse paired=yes saved=yes connected=no input=waiting battery=- rssi=- \"MX Anywhere 3\"",
                    "device hci0 00:1B:66:AA:BB:CC bredr headphones paired=no saved=no connected=no input=- battery=- rssi=-58 \"WH-1000XM4\"",
                    "device hci0 5C:F9:38:11:22:33 le-public phone paired=no saved=no connected=no input=- battery=- rssi=-79 \"Phone (5C:F9:38:11:22:33)\"",
                ]
                .iter()
                .map(|l| device_line(l).unwrap())
                .collect();
                if a.iter().any(|v| v == "ask") {
                    v.bt_ask = Some((0, v.bt_devices[3].address, Ask::Confirm(482913)));
                } else {
                    v.bt_note = "จับคู่กับ Keychron K2 แล้ว".into();
                }
            }
            phai_display::control_panel::refresh(&mut cp, &v);
            if let Some(l) = cp.lists.get_mut("bt_devices") {
                if l.chosen.is_none() && !l.rows.is_empty() {
                    l.chosen = Some(0);
                }
            }
        }
        phai_display::control_panel::refresh(&mut cp, &v);
        // `max`: แผงควบคุม maximized, as every maximized window
        let rect = if a.iter().any(|v| v == "max") { phai_display::shell::maximized(lw, lh) } else { Rect::new((lw - ww) / 2, (lh - wh + 28) / 2, ww, wh) };
        if a.iter().any(|v| v == "control-open") {
            let area = phai_display::shell::to_surface(rect);
            let b = form.rect(area, "text_scale").unwrap();
            let _ = form.click_combo(area, &mut cp, b.x + 10, b.y + 10);
        }
        scene.windows = vec![WinView { title: "ตั้งค่าไผ่ · Phai Settings", rect, pic: None, active: true, lines: &[], setup: None, framed: true, showcase: false, machine: None, control: Some(&cp), sudo: None, server: None, extras: vec![], clear: false }];
        scene.tasks = vec![phai_display::shell::Task { title: "", active: true, owner: phai_display::shell::Owner::App(phai_display::shell::app_index("settings").unwrap()), minimized: false }];
        scene.toast = None;
        scene.hover = None;
        scene.live = false;
    }
    // `maxed`: a maximized window, the whole width down to the dock's top
    if a.iter().any(|v| v == "maxed") {
        let m = phai_display::shell::maximized(lw, lh);
        scene.windows = vec![WinView { title: "สมุดจด", rect: m, pic: None, active: true, lines: &lines, setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![], clear: false }];
        scene.tasks = vec![phai_display::shell::Task { title: "สมุดจด", active: true, owner: phai_display::shell::Owner::App(phai_display::shell::app_index("phai-notes").unwrap()), minimized: false }];
        scene.toast = None;
        scene.hover = None;
        scene.live = false;
        scene.pointer = (lw / 2, lh / 2);
    }
    // `program=PNG,APP,TITLE`: a program's own window in front, as it draws itself (its `--picture`, e.g.
    // `phai-center --picture`), framed and placed in the middle as the desktop opens it; APP is its id in the
    // program list (the dock's tile), TITLE its window's title. With `PHAI_LOOK` set, the program wears the same look.
    let program: Option<(Vec<u32>, usize, usize, String, String)> = a.iter().find_map(|v| v.strip_prefix("program=")).map(|v| {
        let mut parts = v.splitn(3, ',');
        let (path, app, title) = (parts.next().unwrap_or(""), parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("program={path}: {e}"));
        let im = phai_image::png::decode(&bytes).unwrap_or_else(|e| panic!("program={path}: {e:?}"));
        let px = im.rgba.chunks_exact(4).map(|p| 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
        (px, im.width, im.height, app, title)
    });
    if let Some((px, pw, ph, app, title)) = &program {
        let (ww, wh) = ((*pw as f32 / sc).round() as i32, (*ph as f32 / sc).round() as i32);
        let rect = Rect::new((lw - ww) / 2, ((lh - wh + 28) / 2).max(phai_display::shell::menubar_h() + 8), ww, wh);
        let whole = Rect::new(0, 0, *pw as i32, *ph as i32);
        scene.windows = vec![WinView { title, rect, pic: Some((px, *pw, whole, whole)), active: true, lines: &[], setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![], clear: false }];
        let owner = match phai_display::shell::app_index(app) {
            Some(i) => phai_display::shell::Owner::App(i),
            None => phai_display::shell::owner(app, title),
        };
        scene.tasks = vec![phai_display::shell::Task { title, active: true, owner, minimized: false }];
        scene.app = title;
        scene.toast = None;
        scene.hover = None;
        scene.live = false;
        scene.pointer = (rect.x + rect.w * 2 / 3, rect.y + rect.h / 2);
    }
    // `quick`: การตั้งค่าด่วน open, as on a laptop (`quick-vm`: as in a VM: no backlight, no radios)
    let qv = if a.iter().any(|v| v == "quick-vm") {
        phai_display::quick::Quick { wifi: None, thai: true, layout: "เกษมณี".into(), volume: Some((40, false)), ..Default::default() }
    } else {
        phai_display::quick::Quick { wifi: Some((true, "office".into())), bluetooth: Some((true, "แป้นพิมพ์ Phai".into())), night: false, airplane: Some(false), saver: Some(false), thai: true, layout: "เกษมณี".into(), brightness: Some(0.7), volume: Some((40, false)), battery: "76% · กำลังชาร์จ".into() }
    };
    if a.iter().any(|v| v == "quick" || v == "quick-vm") {
        scene.quick = Some(&qv);
        scene.toast = None;
        scene.live = false;
        // the pointer on แสงกลางคืน (quick.phf's `night`), lit
        let mb = phai_display::shell::menubar_h();
        let t = phai_display::quick::place(lw, mb, "night").unwrap();
        scene.pointer = (t.x + 40, t.y + 30);
        for k in phai_display::quick::hover_keys(&qv, lw, mb, scene.pointer.0, scene.pointer.1) {
            sp_quick.set(&k, 1.0);
        }
        scene.springs = Some(&sp_quick);
    }
    // `bell`: ระฆังแจ้งเตือน open, as in the draft the owner said yes to (`bell-empty`: with nothing told)
    let mut bl = phai_display::bell::Bell::default();
    if a.iter().any(|v| v == "bell") {
        use phai_display::bell::Kind as K;
        bl.tell(secs - 90_000, K::Backup, "ไม่ได้สำรองข้อมูล", "ไฟล์สำรองล่าสุดเก่า 3 วันแล้ว");
        bl.tell(secs - 86_400, K::DiskFull, "พื้นที่ใกล้เต็ม", "เหลือ 6.2 GB ลบไฟล์ที่ไม่ใช้ออกบ้าง");
        bl.tell(secs - 5200, K::Drive, "เสียบ SanDisk แล้ว", "62 GB · เปิดดูได้ในไฟล์ไผ่");
        bl.tell(secs - 3100, K::Update("1.0.1".into()), "มีรุ่นใหม่ 1.0.1", "สตูดิโอไผ่มากับเครื่อง · ธีมสว่างขึ้นทุกสี");
        bl.tell(secs - 600, K::Battery, "แบตเตอรี่เหลือ 10% เสียบสายชาร์จได้แล้ว", "เสียบสายชาร์จก่อนเครื่องดับ");
    }
    if a.iter().any(|v| v == "bell" || v == "bell-empty") {
        bl.open = true;
        scene.bell = Some((&bl, secs));
        scene.toast = None;
        scene.live = false;
    }
    // `snap-edge`: a window dragged to the left edge
    if a.iter().any(|v| v == "snap-edge") {
        scene.snap_target = Some(phai_display::shell::zone_outer(lw, lh, (0, 0, 6, 12)));
        scene.pointer = (0, 300);
        scene.toast = None;
        scene.live = false;
    }
    // `phai-menu`: the Phai menu open, the pointer on รายการล่าสุด (its programs beside it)
    // (topbar.phf's menu `start`, phai_display::phai_menu), its row lit as main.rs lights it
    let recent = ["เครื่องคิดเลข", "ไฟล์", "แผงควบคุม", "สมุดจด"];
    let phai_menu = a.iter().any(|v| v == "phai-menu").then(|| {
        let mut m = phai_display::phai_menu::open(lw, lh, "ไผ่ทดสอบ", &recent);
        let r = phai_display::phai_menu::place(&m, lw, "recent").unwrap();
        let at = (r.x + 120, r.y + r.h / 2);
        phai_display::phai_menu::point(&mut m, lw, at.0, at.1);
        (m, at)
    });
    let mut sp_menu = phai_display::spring::Springs::default();
    if let Some((m, at)) = &phai_menu {
        scene.phai_menu = Some(m);
        scene.pointer = *at;
        for k in phai_display::phai_menu::hover_keys(m, lw, at.0, at.1) {
            sp_menu.set(&k, 1.0);
        }
        scene.springs = Some(&sp_menu);
        scene.toast = None;
    }
    // `maxwin`: one window maximized in front (the dock hiding for it when `dockhide=K`, K from 0
    // shown to 1 out of sight; `nohide`: the setting off, the window down to the dock's top)
    if a.iter().any(|v| v == "nohide") {
        phai_display::shell::set_dock_hides(false);
    }
    if a.iter().any(|v| v == "maxwin") && a.iter().any(|v| v.starts_with("server")) {
        // จัดการเซิร์ฟเวอร์ maximized: its pages follow the window
        let m = phai_display::shell::maximized(lw, lh);
        if let Some(w) = scene.windows.first_mut() {
            w.rect = m;
        }
        scene.toast = None;
    } else if a.iter().any(|v| v == "maxwin") {
        let m = phai_display::shell::maximized(lw, lh);
        scene.windows = vec![WinView { title: "เกี่ยวกับเครื่องนี้", rect: m, pic: None, active: true, lines: &lines, setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![], clear: false }];
        scene.toast = None;
        scene.live = false;
    }
    if let Some(k) = a.iter().find_map(|v| v.strip_prefix("dockhide=").and_then(|n| n.parse::<f32>().ok())) {
        let mut h = phai_display::dock::AutoHide::default();
        h.hidden = k.clamp(0.0, 1.0);
        phai_display::dock::set_dropped(h.offset());
        scene.live = false;
    }
    // `behind=PNG` / `behind=page`: a program's window under those of the scene (a picture of one, or a
    // white page with a dark head and lines of words), to see the glass over it
    let page: Option<(Vec<u32>, usize, usize)> = a.iter().find_map(|v| v.strip_prefix("behind=")).map(|v| {
        if v != "page" {
            let bytes = std::fs::read(v).unwrap_or_else(|e| panic!("behind={v}: {e}"));
            let im = phai_image::png::decode(&bytes).unwrap_or_else(|e| panic!("behind={v}: {e:?}"));
            return (im.rgba.chunks_exact(4).map(|p| 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect(), im.width, im.height);
        }
        let (pw, ph) = (w * 6 / 10, h * 7 / 10);
        let px = (0..pw * ph).map(|i| {
            let (x, y) = (i % pw, i / pw);
            let d = ((x as f32 - pw as f32 * 0.6).powi(2) + (y as f32 - ph as f32 * 0.4).powi(2)).sqrt();
            if y < 60 { 0xFF2B_2A33 } else if d < 90.0 { 0xFFFF_7139 } else if y % 26 < 8 && x > 40 && x < pw - 40 && (x / 9) % 7 != 0 { 0xFF20_2020 } else { 0xFFFF_FFFF }
        }).collect();
        (px, pw, ph)
    });
    if let Some((px, pw, ph)) = &page {
        let whole = Rect::new(0, 0, *pw as i32, *ph as i32);
        let rect = Rect::new(24, 80, (*pw as f32 / sc) as i32, (*ph as f32 / sc) as i32);
        scene.windows.insert(0, WinView { title: "Mozilla Firefox", rect, pic: Some((px, *pw, Rect::new(0, 0, rect.w, rect.h), whole)), active: false, lines: &[], setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![], clear: false });
        scene.live = false;
    }
    let mut c = Canvas::scaled(w, h, sc);
    let t1 = std::time::Instant::now();
    draw(&mut c, &mut look, &scene);
    let first = t1.elapsed().as_secs_f64() * 1000.0;
    let t2 = std::time::Instant::now();
    draw(&mut c, &mut look, &scene);
    eprintln!("a frame: {first:.1} ms first, {:.1} ms again", t2.elapsed().as_secs_f64() * 1000.0);
    // `bands`: the same frame drawn on several cores (shell::draw_bands) must be the same picture
    if a.iter().any(|v| v == "bands") {
        for part in [1i32, 2, 4, 8] {
            let mut q = Canvas::new(w, h);
            q.clip = Rect::new(0, 0, w as i32, h as i32 / part);
            let mut best = f64::MAX;
            for _ in 0..5 {
                let t = std::time::Instant::now();
                draw(&mut q, &mut look, &scene);
                best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            eprintln!("1/{part} of the screen: {best:.1} ms (best of 5)");
        }
        for n in [2usize, 3, 4] {
            let mut workers: Vec<(phai_display::shell::Look, Canvas)> = (1..n).map(|_| (look.worker(), Canvas::new(w, h))).collect();
            let mut b = Canvas::new(w, h);
            phai_display::shell::draw_bands(&mut b, &mut look, &mut workers, &scene);
            let mut ms = f64::MAX;
            for _ in 0..5 {
                let t = std::time::Instant::now();
                phai_display::shell::draw_bands(&mut b, &mut look, &mut workers, &scene);
                ms = ms.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            let diff = b.px.iter().zip(&c.px).filter(|(x, y)| x != y).count();
            eprintln!("{n} painters: {ms:.1} ms (best of 5), {diff} pixels differ");
            assert_eq!(diff, 0, "{n} painters drew another picture");
        }
    }
    // `glass`: what the glass over windows costs by itself (behind.rs), the best of 40: the whole of it on
    // one core, and a small change under it (a caret, a line of words)
    if a.iter().any(|v| v == "glass") {
        let needs = phai_display::shell::glass_over(&scene, c.logical(), c.scale);
        let (wall, frosted) = (look.wallpaper.clone(), look.frosted.clone());
        for (what, clip, turns) in [("all of it changing", c.logical(), true), ("all of it, nothing changed", c.logical(), false), ("a small change", Rect::new(300, 300, 120, 20), true)] {
            let clip = look.behind.reach(&needs, clip, c.logical(), c.scale);
            let (mut p, mut f) = (f64::MAX, f64::MAX);
            let mut q = Canvas::scaled(w, h, sc);
            q.px.copy_from_slice(&c.px);
            q.clip = clip;
            let mut sheet = None;
            for n in 0..40u32 {
                if turns {
                    let v = q.phys(clip).intersect(&q.full());
                    for y in v.y..v.bottom() {
                        q.px[y as usize * w + v.x as usize..y as usize * w + v.right() as usize].iter_mut().for_each(|p| *p ^= 0x0010_1010 << (n % 2));
                    }
                }
                let t = std::time::Instant::now();
                let panes = look.behind.panes(&needs, &wall, &q, clip);
                p = p.min(t.elapsed().as_secs_f64() * 1000.0);
                let t = std::time::Instant::now();
                std::hint::black_box(phai_display::behind::frost(&panes, &wall, &frosted, &q, &mut sheet));
                f = f.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            eprintln!("the glass, {what} ({} x {}): {p:.2} ms to see what is behind, {f:.2} ms to lay it on (one core)", clip.w, clip.h);
        }
    }
    // the drafts of desktop/docs/windows-like.md (decision 45), over the desktop drawn above
    if a.iter().any(|v| v == "alttab") {
        // each window's picture taken from the screen, and two more as a program's would be
        let shot = |r: Rect| c.snapshot(r, 0.0);
        let mut owned: Vec<((Vec<u32>, usize, usize), &str, &str)> = vec![];
        for (wv, ic) in scene.windows.iter().zip(["photos", "help"]) {
            owned.push((shot(phai_display::shell::outline(wv.rect, true)), wv.title, ic));
        }
        owned.push((shot(Rect::new(30, 50, 440, 300)), "ไฟล์ · /home/ไผ่ทดสอบ", "files"));
        owned.push(((vec![], 0, 0), "เครื่องคิดเลข (ย่ออยู่)", "calc"));
        // made small once, as main.rs does, then the switcher form (switcher.phf) drawn over
        let pics: Vec<Option<phai_surface::Picture>> = owned.iter().map(|(p, _, _)| phai_display::switcher::picture(&p.0, p.1, p.2, c.scale)).collect();
        let cards: Vec<phai_display::switcher::Card> = owned.iter().zip(&pics).map(|((_, t, i), p)| phai_display::switcher::Card { picture: p.as_ref(), title: t, icon: i }).collect();
        phai_display::shell::switcher(&mut c, &mut look, &cards, 1);
    }
    // `helper-ask`, `helper-in`: ให้ช่างเข้าดูแล's card asking อนุญาต, and the bar while a helper is in
    if a.iter().any(|v| v == "helper-ask") {
        let ask = phai_ssh::door::Asked { id: 1, from: "192.168.0.105".into(), code: "482 913".into(), left: 90 };
        let (lw, lh) = (c.logical().w, c.logical().h);
        phai_display::helper_ask::draw(&mut phai_display::shell::Surface { c: &mut c, look: &mut look }, lw, lh, &ask, true);
    }
    if a.iter().any(|v| v == "helper-in") {
        let b = phai_display::helper_ask::bar(&phai_ssh::door::Guest { from: "192.168.0.105".into(), left: 3110 }, phai_surface::words::language() == "en");
        let lw = c.logical().w;
        phai_display::share_bar::draw(&mut phai_display::shell::Surface { c: &mut c, look: &mut look }, lw, &b);
    }
    let rgba: Vec<u8> = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
    std::fs::write(&out, phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba })).expect("write");
}
