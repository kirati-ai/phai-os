//! Every reader of Phai's that takes bytes or text from outside (a network, a file, a person),
//! each with seeds: valid inputs made by the crate's own writer, or files of the repository. A
//! reader may refuse any input; it must not panic, hang or run out of memory doing it.

pub use phai_fuzz::Target;

fn t(s: &str) -> Vec<u8> {
    s.as_bytes().to_vec()
}

fn text_of(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}


pub fn all() -> Vec<Target> {
    let mut v = vec![
        // ---- text ----
        Target {
            name: "json",
            text: true,
            seeds: || vec![t(r#"{"v":1,"id":7,"cmd":"status","args":{"to":"/var/backups/phai","nightly":true,"n":[1,2.5e3,-0,null,"ไผ่\u0e01\n"]}}"#), t("[[[[]]]]"), t("\"\\ud83d\\ude00\"")],
            run: |b| {
                let _ = phai_json::parse(&text_of(b));
            },
        },
        Target {
            name: "xml",
            text: true,
            seeds: || vec![t(r#"<?xml version="1.0"?><protocol name="x"><!-- c --><interface name="wl_a" version="3"><request name="r"><arg name="id" type="new_id" interface="wl_b"/><arg name="s" type="string" allow-null="true"/></request><enum name="e"><entry name="a" value="0x1" summary="&lt;a&gt;"/></enum><description summary="s">text &amp; more<![CDATA[x]]></description></interface></protocol>"#)],
            run: |b| {
                let _ = phai_xml::parse(&text_of(b));
            },
        },
        Target {
            name: "ipc",
            text: true,
            seeds: || vec![t(&phai_ipc::request(1, "status")), t(r#"{"v":1,"id":2,"cmd":"backup","args":{"to":"/x","nightly":false}}"#), t(r#"{"v":1,"id":3,"ok":true,"data":{"a":1}}"#), t(r#"{"v":1,"id":3,"ok":false,"error":{"code":"busy","message":"m"}}"#)],
            run: |b| {
                let s = text_of(b);
                let _ = phai_ipc::parse_request(&s);
                let _ = phai_ipc::parse_reply(&s);
                let _ = phai_ipc::read_frame(&mut &b[..]);
            },
        },
        Target {
            name: "http",
            text: false,
            seeds: || vec![t("GET /phai/?a=1&b=%E0%B9%84 HTTP/1.1\r\nHost: phai.local\r\nCookie: pin=1; s=2\r\n\r\n"), t("POST /phai/login HTTP/1.1\r\nHost: x\r\nContent-Length: 7\r\nContent-Type: application/x-www-form-urlencoded\r\n\r\npin=123"), t("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n")],
            run: |b| {
                let mut r = &b[..];
                if let Ok(Some(q)) = phai_http::read_request(&mut r, &phai_http::Limits::default()) {
                    let _ = (q.query_pairs(), q.form(), q.cookie("pin"));
                }
                let _ = phai_http::url::form_pairs(b);
                let _ = phai_http::url::percent_decode(b);
            },
        },
        Target {
            name: "answers",
            text: true,
            seeds: || vec![t("# phai-install answers\ndisk = /dev/sda\nhostname = phai-server\ntimezone = Asia/Bangkok\nedition = server\nuser = rung\nfull_name = รุ่ง\npassword_hash = $6$abc$def\nssh_key = ssh-ed25519 AAAA x\n")],
            run: |b| {
                let _ = phai_install::answers::parse(&text_of(b));
            },
        },
        Target {
            name: "conf",
            text: true,
            seeds: || vec![t("# firewall\ntcp 22\ntcp 80 443\nudp 5353\nudp 123\n"), t("server pool.ntp.org\nserver 192.168.1.1 iburst\nallow 192.168.0.0/16\n"), t("C:Q1=\nP:musl\nV:1.2\no:musl\nL:MIT\n\nP:busybox\nL:GPL-2.0-only\n"), t("musl-1.2.5-r10 x86_64 {musl} (MIT) [installed]\n")],
            run: |b| {
                let s = text_of(b);
                let _ = phai_fw::conf::parse(&s);
                let _ = phai_ntp::conf::parse(&s);
                let _ = phai_sys::clean::parse_apk_db_or_list(&s);
                let _ = phai_sys::parse_meminfo(&s);
                let _ = phai_sys::parse_os_release(&s);
                let _ = phai_sys::parse_status(&s);
                let _ = phai_backup::parse_manifest(&s);
                let _ = phai_backup::seal::Keyring::parse(&s);
            },
        },
        Target {
            // a sealed backup (docs/backup-format.md 6): every chunk checked, nothing given that
            // did not open; the key is the fuzz's own, so changed inputs reach the chunks
            name: "backup-seal",
            text: false,
            seeds: || {
                use std::io::Write;
                let key = phai_backup::seal::Key::new(phai_backup::seal::Kind::Machine, [7; 32]);
                [0usize, 10, 70_000].iter().map(|&n| {
                    let mut out = vec![];
                    let mut s = phai_backup::seal::Sealer::new(&mut out, std::slice::from_ref(&key)).expect("random");
                    s.write_all(&vec![0x5a; n]).expect("memory");
                    s.finish().expect("memory");
                    drop(s);
                    out
                }).collect()
            },
            run: |b| {
                use std::io::Read;
                let key = phai_backup::seal::Key::new(phai_backup::seal::Kind::Machine, [7; 32]);
                if let Ok(mut o) = phai_backup::seal::Opener::new(b, std::slice::from_ref(&key)) {
                    let mut sink = [0u8; 4096];
                    while let Ok(n) = o.read(&mut sink) {
                        if n == 0 {
                            break;
                        }
                    }
                }
            },
        },
        Target {
            name: "services",
            text: true,
            seeds: || vec![t("# a service\nbefore = ssh-keygen -A\nrun = /usr/sbin/sshd -D -e\nenv = LANG=C.UTF-8\nuser = nobody\nready = /run/x\nafter = syslog phaid\nwait = /dev/dri/card0\nonce = no\nlog = /var/log/x.log\n"), t("phai-init 0.1.0 up 31.5 s\nphaid          running  phai     pid 1203   restarts 0\n"), t("tty1::respawn:/sbin/getty 38400 tty1\n::sysinit:/sbin/openrc\n"), t("root:x:0:0:root:/root:/bin/sh\nnobody:x:65534:65534:n:/:/sbin/nologin\n")],
            run: |b| {
                let s = text_of(b);
                let _ = phai_init::Service::parse("x", &s);
                let _ = phai_init::status_json(&s);
                let _ = phai_init::inittab_respawns(&s);
                let _ = phai_init::run_as(&s, &s, "nobody");
                let _ = phai_sys::init::parse_status(&s);
                let names: Vec<String> = s.split_whitespace().take(20).map(str::to_string).collect();
                let _ = phai_init::order_after(names, &|n: &str| s.split_whitespace().filter(|w| *w != n).take(3).map(str::to_string).collect());
            },
        },
        Target {
            name: "desktop-entry",
            text: true,
            seeds: || vec![t("[Desktop Entry]\nName=7-Zip File Manager\nExec=env \"WINEPREFIX=/home/t/.local/share/phai-win/boxes/7-zip/wine\" wine \"C:\\\\\\\\ProgramData\\\\\\\\7-Zip.lnk\"\nIcon=B5BF_7zFM.0\n"), t("[Desktop Entry]\nName=x\nExec=env WINEPREFIX=\"/h/p\" wine C:\\\\\\\\a\\\\ b.lnk\n")],
            run: |b| {
                let s = text_of(b);
                let _ = phai_win::read_shortcut(&s);
                let _ = phai_win::exec_args(&s);
                let _ = phai_win::desktop_string(&s);
                let _ = phai_win::wall::user_dirs("/home/t", &s);
                let _ = phai_win::display_name(&s, None);
            },
        },
        Target {
            name: "cmdline",
            text: true,
            seeds: || vec![t("BOOT_IMAGE=/vmlinuz-lts root=LABEL=phai-root rootfstype=ext4 modules=sd-mod,usb-storage,ext4 quiet init=/usr/local/bin/phai-init\n"), t("kernel/fs/ext4/ext4.ko.gz: kernel/lib/crc16.ko.gz kernel/fs/jbd2/jbd2.ko.gz\nkernel/lib/crc16.ko.gz:\n")],
            run: |b| {
                let s = text_of(b);
                let _ = phai_initramfs::parse_cmdline(&s);
                let _ = phai_initramfs::load_order(&s, &["ext4", "sd_mod", "usb-storage"]);
            },
        },
        // ---- bytes from the network ----
        Target {
            name: "dhcp",
            text: false,
            seeds: || vec![phai_dhcp::Message::new(2, 0x1234_5678, [2, 0, 0, 0, 0, 1]).to_bytes()],
            run: |b| {
                let _ = phai_dhcp::Message::parse(b);
                let _ = phai_dhcp::ip::parse_udp(b);
            },
        },
        Target {
            name: "ntp",
            text: false,
            seeds: || vec![phai_ntp::Packet::request(phai_ntp::Stamp(0xE9_00_00_00_80_00_00_00), 6).to_bytes().to_vec()],
            run: |b| {
                let _ = phai_ntp::Packet::parse(b);
            },
        },
        Target {
            name: "dns",
            text: false,
            seeds: || vec![phai_discover::query("phai.local", 1).to_bytes(), phai_discover::query("_phai._tcp.local", 12).to_bytes()],
            run: |b| {
                let _ = phai_discover::dns::parse(b);
            },
        },
        Target {
            name: "ipp",
            text: false,
            seeds: || vec![phai_print::ipp::Message::request(0x000b, 1, "ipp://printer.local/ipp/print").to_bytes()],
            run: |b| {
                let _ = phai_print::ipp::Message::parse(b);
            },
        },
        Target {
            // the print server's reading of a request's head, piece by piece (blueprint 10.2, พม1):
            // within its limits, and the same message as reading it whole
            name: "ipp-head",
            text: false,
            seeds: || vec![phai_print::ipp::Message::request(0x0002, 1, "ipp://server.local/printers/office").to_bytes()],
            run: |b| {
                let mut r = b;
                if let Ok(head) = phai_print::ipp::Message::read_head(&mut r, phai_print::ipp::HeadLimits { bytes: 4096, values: 64 }) {
                    let whole = phai_print::ipp::Message::parse(b).expect("read_head took what parse refuses");
                    assert_eq!(head.groups, whole.groups);
                    assert_eq!(r, &whole.data[..]);
                }
            },
        },
        Target {
            name: "print-server-conf",
            text: true,
            seeds: || vec!["listen = 0.0.0.0:631\n[queue]\nname = office\ntitle = ชั้น 2\nuri = ipp://192.168.1.40/ipp/print\n".as_bytes().to_vec()],
            run: |b| {
                if let Ok(c) = phai_print::server::Config::parse(&String::from_utf8_lossy(b)) {
                    assert!(c.queues.iter().all(|q| !q.name.is_empty() && q.name.len() <= 32));
                }
            },
        },
        Target {
            name: "pwg-raster",
            text: false,
            seeds: || {
                let mut out = Vec::new();
                phai_print::raster::pack_line(&[0u8, 0, 0, 255, 255, 255, 7, 7, 7, 7, 7, 7], 1, &mut out);
                vec![out]
            },
            run: |b| {
                let _ = phai_print::raster::unpack(b, 12, 3, 1);
                let _ = phai_print::raster::unpack(b, 4, 2, 3);
            },
        },
        Target {
            name: "tls-hello",
            text: false,
            seeds: || vec![phai_tls::client_hello("phai.local", &[1; 32], &[2; 32], &[3; 32], &[4; 65], &["http/1.1"])],
            run: |b| {
                let _ = phai_tls::server::parse_client_hello(b);
                let m = b.get(4..).unwrap_or(&[]);
                let _ = phai_tls::server::parse_client_hello(m);
            },
        },
        Target {
            name: "x509",
            text: false,
            seeds: || phai_tls::x509::make_ca("Phai test CA", [5; 32], [6; 16], 1_764_000_000).map(|m| vec![m.der]).unwrap_or_default(),
            run: |b| {
                if let Some(c) = phai_tls::cert::Cert::parse(b) {
                    let _ = c;
                }
                let _ = phai_tls::cert::items(b);
            },
        },
        Target {
            name: "ssh-kexinit",
            text: false,
            seeds: || vec![phai_ssh::transport::KexInit::ours(&[9; 16], true)],
            run: |b| {
                let _ = phai_ssh::transport::KexInit::parse(b);
                let mut r = phai_ssh::wire::Reader::new(b);
                while r.name_list().is_ok() || r.string().is_ok() {}
            },
        },
        Target {
            name: "wayland",
            text: false,
            seeds: || {
                use phai_wayland::{ArgType, Message, Arg};
                let sig = [ArgType::Int, ArgType::Uint, ArgType::Fixed, ArgType::String { nullable: true }, ArgType::Object { nullable: true }, ArgType::NewId, ArgType::Array];
                let m = Message { object: 3, opcode: 1, args: vec![Arg::Int(-1), Arg::Uint(7), Arg::Fixed(phai_wayland::Fixed(256)), Arg::String(Some("ไผ่".into())), Arg::Object(0), Arg::NewId(9), Arg::Array(vec![1, 2, 3])] };
                let mut out = Vec::new();
                let _ = phai_wayland::encode(&m, &sig, &mut out);
                vec![out]
            },
            run: |b| {
                use phai_wayland::ArgType;
                let sig = [ArgType::Int, ArgType::Uint, ArgType::Fixed, ArgType::String { nullable: true }, ArgType::Object { nullable: true }, ArgType::NewId, ArgType::Array];
                let mut rest = b;
                while let Ok((_, n)) = phai_wayland::decode(rest, &sig) {
                    if n == 0 || n > rest.len() {
                        break;
                    }
                    rest = &rest[n..];
                }
                let _ = phai_wayland::decode(b, &[ArgType::String { nullable: false }]);
            },
        },
        // ---- files ----
        Target {
            name: "gzip",
            text: false,
            seeds: || vec![phai_gzip::gzip("ไผ่ ไผ่ ไผ่ bamboo bamboo bamboo 0123456789".repeat(20).as_bytes()), phai_gzip::deflate(&[0u8; 300])],
            run: |b| {
                let _ = phai_gzip::gunzip(b, 1 << 22);
                let _ = phai_gzip::inflate(b, 1 << 22);
            },
        },
        Target {
            name: "tar",
            text: false,
            seeds: || {
                let mut h = phai_tar::Header::new("etc/phai/firewall.conf", phai_tar::Kind::File);
                h.size = 11;
                h.uname = b"root".to_vec();
                phai_tar::encode_header(&h).map(|b| vec![b.to_vec()]).unwrap_or_default()
            },
            run: |b| {
                let mut block = [0u8; 512];
                let n = b.len().min(512);
                block[..n].copy_from_slice(&b[..n]);
                let _ = phai_tar::decode_header(&block);
            },
        },
        Target {
            name: "update",
            text: false,
            seeds: || phai_update::make(&[7; 32], "desktop", "0.2.0", Some("0.1.0"), "2026-12-05", &[("usr/local/bin/phai-calc".into(), 0o755, b"new".to_vec())]).map(|u| vec![u]).unwrap_or_default(),
            run: |b| {
                let key = phai_crypto::ed25519::public_key(&[7; 32]);
                let _ = phai_update::read(b, &[key]);
            },
        },
        Target {
            name: "png",
            text: false,
            seeds: || {
                let rgba: Vec<u8> = (0..16 * 16 * 4).map(|i| (i * 7) as u8).collect();
                let d = |b: &[u8]| b.to_vec();
                vec![
                    phai_image::png::encode(&phai_icon::draw::Image { width: 16, height: 16, rgba }),
                    d(include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/gray1.png")),
                    d(include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/gray8.png")),
                    d(include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/gray16.png")),
                    d(include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/interlaced.png")),
                    d(include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/pal4.png")),
                    d(include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/rgb8.png")),
                    d(include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/rgba8.png")),
                ]
            },
            run: |b| {
                let _ = phai_image::png::decode(b);
            },
        },
        Target {
            name: "jpeg",
            text: false,
            seeds: || {
                [
                    &include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/gray.jpg")[..],
                    include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/progressive.jpg"),
                    include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/q80_422_restart.jpg"),
                    include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/q90_420.jpg"),
                    include_bytes!("../../../vendor/phai-studio/crates/phai-image/tests/data/q95_444.jpg"),
                ]
                .iter()
                .map(|b| b.to_vec())
                .collect()
            },
            run: |b| {
                let _ = phai_image::jpeg::decode(b);
            },
        },
        Target {
            name: "flac",
            text: false,
            seeds: || vec![include_bytes!("../../phai-audio/tests/data/mono8.flac").to_vec()],
            run: |b| {
                let _ = phai_audio::flac::decode(b);
            },
        },
        Target {
            name: "vorbis",
            text: false,
            seeds: || vec![include_bytes!("../../phai-audio/tests/data/mono22.ogg").to_vec()],
            run: |b| {
                let _ = phai_audio::vorbis::decode(b);
            },
        },
        Target {
            name: "mp4",
            text: false,
            seeds: || vec![[&[0, 0, 0, 20][..], b"ftypisom", &[0, 0, 2, 0], b"isom", &[0, 0, 0, 8], b"moov"].concat()],
            run: |b| {
                let _ = phai_video::mp4::read(b);
            },
        },
        Target {
            name: "mkv",
            text: false,
            seeds: || vec![vec![0x1a, 0x45, 0xdf, 0xa3, 0x84, 0x42, 0x82, 0x81, 0x77, 0x18, 0x53, 0x80, 0x67, 0x81, 0x00]],
            run: |b| {
                let _ = phai_video::mkv::read(b);
            },
        },
        Target {
            name: "font",
            text: false,
            seeds: || vec![include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf").to_vec()],
            run: |b| {
                if let Ok(f) = phai_font::Font::parse(b.to_vec()) {
                    let _ = phai_font::shape::layout(&[&f], "ไผ่ที่นี่ ก้ำ Phai", 16.0);
                }
            },
        },
        Target {
            // the TrueType interpreter: a font's fpgm, prep and glyph programs run on changed bytes
            name: "font-hint",
            text: false,
            seeds: || vec![include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf").to_vec()],
            run: |b| {
                use phai_font::raster::{draw_glyph_hinted, GlyphStyle};
                if let Ok(f) = phai_font::Font::parse(b.to_vec()) {
                    for size in [9.0, 16.0] {
                        let h = phai_font::hint::Hinter::new(&f, size);
                        for g in 0..f.num_glyphs.min(48) {
                            let _ = draw_glyph_hinted(&f, &h, g, &GlyphStyle::new(size));
                        }
                    }
                }
            },
        },
        Target {
            // CFF and CFF2 outlines: the INDEXes, DICTs, FDSelect, charset and Type 2 charstrings
            // (subroutines, seac, blend) read from changed bytes, then drawn
            name: "font-cff",
            text: false,
            seeds: || {
                vec![
                    include_bytes!("../../phai-font/tests/cff/NotoSansJP-cjk-kerning-test-subset.otf").to_vec(),
                    include_bytes!("../../phai-font/tests/cff/FontWithFeatures2.otf").to_vec(),
                    include_bytes!("../../phai-font/tests/var-vertical/VarVert-CFF2.otf").to_vec(),
                ]
            },
            run: |b| {
                use phai_font::raster::{draw_glyph, GlyphStyle};
                if let Ok(mut f) = phai_font::Font::parse(b.to_vec()) {
                    for g in 0..f.num_glyphs.min(64) {
                        let _ = draw_glyph(&f, g, &GlyphStyle::new(12.0));
                    }
                    f.set_variations(&[(*b"wght", 600.0)]);
                    for g in 0..f.num_glyphs.min(16) {
                        let _ = f.outline(g);
                    }
                }
            },
        },
        Target {
            name: "font-shape",
            text: false,
            seeds: || {
                vec![
                    include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf").to_vec(),
                    include_bytes!("../../phai-font/tests/fonts/noto-devanagari/NotoSansDevanagari-Regular.ttf").to_vec(),
                    include_bytes!("../../phai-font/tests/fonts/scheherazade/Scheherazade-Regular.ttf").to_vec(),
                ]
            },
            run: |b| {
                use phai_font::shaper::{shape, Direction, ShapeOptions};
                if let Ok(f) = phai_font::Font::parse(b.to_vec()) {
                    let _ = f.metrics();
                    for g in 0..f.num_glyphs.min(64) {
                        let _ = (f.glyph_bounds(g), f.v_advance(g));
                    }
                    let feats = [(*b"liga", 0), (*b"salt", 2), (*b"smcp", 1)];
                    for (t, d) in [
                        ("ไผ่ที่นี่ ก้ำ น้ำ Phai office", Direction::LeftToRight),
                        ("(שלום) עִבְרִית", Direction::RightToLeft),
                        ("縦書き ไทย", Direction::TopToBottom),
                        ("हिन्दी र्कि क्‍ष ि अा कार्यक्रम", Direction::LeftToRight),
                        ("بِسْمِ ٱللَّهِ لا", Direction::RightToLeft),
                    ] {
                        let _ = shape(&f, t, &ShapeOptions { direction: d, features: &feats, ..Default::default() });
                    }
                }
            },
        },
        Target {
            // any text through the Indic, Khmer, Myanmar, Arabic and Thai shapers (syllables, reordering, dotted circles,
            // joining), the script forced so that every character meets each shaper
            name: "shape-text",
            text: true,
            seeds: || vec!["हिन्दी र्कि क्‍ष ि अा ಕನ್ನಡ ರ್‍ಕ മലയാളം കൊ ন্দ্রনাথ ஸ்ரீ ព្រះ កើត မြန်မာ မင်္ဂလာ بِسْمِ ٱللَّهِ ไผ่ก้ำ".as_bytes().to_vec()],
            run: |b| {
                use phai_font::shaper::{shape, Direction, ShapeOptions};
                use std::sync::OnceLock;
                static DEVA: OnceLock<phai_font::Font> = OnceLock::new();
                static ARAB: OnceLock<phai_font::Font> = OnceLock::new();
                let deva = DEVA.get_or_init(|| phai_font::Font::parse(include_bytes!("../../phai-font/tests/fonts/noto-devanagari/NotoSansDevanagari-Regular.ttf").to_vec()).unwrap());
                let arab = ARAB.get_or_init(|| phai_font::Font::parse(include_bytes!("../../phai-font/tests/fonts/scheherazade/Scheherazade-Regular.ttf").to_vec()).unwrap());
                let t = String::from_utf8_lossy(b);
                for script in [*b"Deva", *b"Beng", *b"Knda", *b"Mlym", *b"Taml", *b"Telu", *b"Khmr", *b"Mymr"] {
                    let g = shape(deva, &t, &ShapeOptions { script: Some(script), ..Default::default() });
                    assert!(g.iter().all(|g| g.cluster <= t.len() && t.is_char_boundary(g.cluster)));
                }
                for (script, d) in [(*b"Arab", Direction::RightToLeft), (*b"Thai", Direction::LeftToRight)] {
                    let g = shape(arab, &t, &ShapeOptions { script: Some(script), direction: d, ..Default::default() });
                    assert!(g.iter().all(|g| g.cluster <= t.len() && t.is_char_boundary(g.cluster)));
                }
            },
        },
        Target {
            name: "text-break",
            text: true,
            seeds: || vec!["ระบบติดตั้งเสร็จแล้ว hello, world! (1.5%) 中文 \u{200D}👩‍👩‍👧 🇹🇭🇹🇭 क्षि\r\n".as_bytes().to_vec()],
            run: |b| {
                use phai_font::linebreak::{line_breaks, LineBreakOptions, Strictness, WordOption};
                let t = String::from_utf8_lossy(b);
                let g = phai_font::grapheme::boundaries(&t);
                assert!(g.windows(2).all(|w| w[0] < w[1]) && t.is_char_boundary(*g.last().unwrap()));
                for strictness in [Strictness::Normal, Strictness::Strict, Strictness::Loose, Strictness::Anywhere] {
                    for word in [WordOption::Normal, WordOption::BreakAll, WordOption::KeepAll] {
                        let l = line_breaks(&t, &LineBreakOptions { strictness, word, dictionary: true });
                        assert!(l.windows(2).all(|w| w[0].at < w[1].at) && l.iter().all(|x| x.at > 0 && t.is_char_boundary(x.at)));
                    }
                }
                let _ = phai_font::shaper::script_of(&t);
            },
        },
        Target {
            name: "pe",
            text: false,
            seeds: || {
                // a PE's shape (MZ, a PE header at 0x80, one section), the real ones from --seeds
                let mut b = vec![0u8; 0x400];
                b[0..2].copy_from_slice(b"MZ");
                b[0x3c] = 0x80;
                b[0x80..0x84].copy_from_slice(b"PE\0\0");
                b[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
                b[0x86] = 1;
                b[0x94..0x96].copy_from_slice(&240u16.to_le_bytes());
                b[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
                vec![b]
            },
            run: |b| {
                let _ = phai_win::pe::read(b);
            },
        },
        Target {
            name: "cpio",
            text: false,
            seeds: || {
                let mut c = phai_initramfs::Cpio::new();
                c.dir("dev");
                c.char_dev("dev/console", 0o600, 5, 1);
                c.file("init", 0o755, b"#!x");
                vec![c.finish()]
            },
            run: |b| {
                let _ = phai_initramfs::read_cpio(b);
                let _ = phai_initramfs::ext4_uuid(b);
                let _ = phai_initramfs::ext4_label(b);
            },
        },
    ];
    // the network's readers of phai-link, phai-ssh and phai-smb (src/net.rs), after the others so
    // their seeds (by place in the list) stay as they were
    v.extend(crate::net::all());
    // the readers written 2026-12-11 (sound, VP9, swap and hibernation, printers, the mixer,
    // Bluetooth), after the others for the same reason
    v.extend(crate::media::targets());
    v.extend(crate::system::targets());
    v.extend(crate::bt::targets());
    // the kernel trial's readers (2026-12-20: ACPI tables, ELF programs), after the others for the same reason
    v.extend(crate::kernel::targets());
    // the kernel trial's core crates (2026-12-20: cpio, pe, kmem, vm, sched, ramfs), after the others
    v.extend(crate::kernel_core::targets());
    // the kernel trial's storage, bus, process and network crates (2026-12-20, Gemini)
    v.extend(crate::kernel_ext::targets());
    v
}
