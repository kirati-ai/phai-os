//! The system's readers written 2026-12-11: the swap's header page and Phai's hibernation stamp
//! (phai-initramfs, read before any disk is mounted), the command line's resume=, fstab's and
//! /proc/swaps' lines (phai-init), the printers' list and a printer's IPP answers (phai-print),
//! and the sound cards' dB tables (phai-display's mixer).

use phai_fuzz::Target;
use phai_initramfs::swap;

fn t(s: &str) -> Vec<u8> {
    s.as_bytes().to_vec()
}

fn text_of(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

const UUID: [u8; 16] = [0x6b, 0x1f, 0x2e, 0x4a, 0x9c, 0x3d, 0x41, 0x7e, 0x8a, 0x55, 0x10, 0x22, 0x33, 0x44, 0x55, 0x66];
const ROOT: [u8; 16] = [0xc0, 0xff, 0xee, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

/// An ext4 file system's first 2048 bytes: its superblock with the UUID, the last mount's time
/// and the count of mounts (what the stamp compares).
fn ext4_head(uuid: [u8; 16], mtime: u32, count: u16) -> Vec<u8> {
    let mut h = vec![0u8; 2048];
    let sb = &mut h[1024..];
    sb[0x2C..0x30].copy_from_slice(&mtime.to_le_bytes());
    sb[0x34..0x36].copy_from_slice(&count.to_le_bytes());
    sb[0x38..0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
    sb[0x68..0x78].copy_from_slice(&uuid);
    sb[0x78..0x81].copy_from_slice(b"phai-root");
    h
}

/// A swap's header page as the kernel leaves it after a hibernation (its signature replaced),
/// with Phai's stamp of the root.
fn hibernated(page: usize, sig: &[u8; 10], stamp: bool) -> Vec<u8> {
    let mut p = swap::make(page, 1 << 18, UUID, "phai-swap").expect("a swap page");
    p[page - 10..].copy_from_slice(sig);
    if stamp {
        swap::Stamp::write(&mut p, Some(&swap::Stamp { root_uuid: ROOT, mtime: 1_765_400_000, mnt_count: 42 }));
    }
    p
}

/// The swap target's input: the header page, then (after it) the root's first bytes the stamp is
/// checked against.
fn swap_seeds() -> Vec<Vec<u8>> {
    let root = ext4_head(ROOT, 1_765_400_000, 42);
    let mut auxv = Vec::new();
    for (k, v) in [(33u64, 0x7fff_0000u64), (6, 4096), (0, 0)] {
        auxv.extend(k.to_le_bytes());
        auxv.extend(v.to_le_bytes());
    }
    vec![
        swap::make(4096, 1 << 20, UUID, "phai-swap").unwrap(),
        [hibernated(4096, b"S1SUSPEND\0", true), root.clone()].concat(),
        [hibernated(4096, b"LINHIB0001", true), ext4_head(ROOT, 1_765_400_001, 43)].concat(),
        hibernated(4096, b"S2SUSPEND\0", false),
        [hibernated(16384, b"ULSUSPEND\0", true), root].concat(),
        auxv,
    ]
}

fn run_swap(b: &[u8]) {
    let page = swap::PAGE_SIZES.iter().copied().filter(|p| *p <= b.len()).max().unwrap_or(b.len());
    let (head, rest) = b.split_at(page.min(b.len()));
    let _ = swap::read(b);
    let mut copy = head.to_vec();
    if swap::restore(&mut copy) {
        let _ = swap::read(&copy);
    }
    if let Some(s) = swap::Stamp::read(head) {
        let mut again = head.to_vec();
        swap::Stamp::write(&mut again, Some(&s));
        assert_eq!(swap::Stamp::read(&again), Some(s));
    }
    let _ = swap::Stamp::of_root(rest);
    let _ = swap::Stamp::of_root(b);
    let _ = swap::verdict(head, |_| Some(rest.to_vec()));
    let _ = swap::verdict(b, |_| None);
    let _ = swap::page_size_from_auxv(b);
    let _ = phai_initramfs::ext4_uuid(rest);
    if let Some(i) = swap::read(b) {
        let _ = swap::uuid_text(&i.uuid);
    }
}

/// The text a boot reads about swaps: the command line (resume=, resume_offset=), fstab, /proc/swaps,
/// a device's MAJ:MIN.
fn boot_seeds() -> Vec<Vec<u8>> {
    vec![
        t("BOOT_IMAGE=/vmlinuz-lts root=UUID=c0ffee00-0102-0304-0506-0708090a0b0c rootfstype=ext4 modules=sd-mod,ext4 quiet resume=UUID=6b1f2e4a-9c3d-417e-8a55-102233445566 init=/usr/local/bin/phai-init\n"),
        t("root=LABEL=phai-root resume=/dev/sda3 resume_offset=34816 hibernate=noresume ro\n"),
        t("root=/dev/vda2 resume=8:3 noresume rw resume=LABEL=phai-swap\n"),
        t("# /etc/fstab\nUUID=c0ffee00-0102-0304-0506-0708090a0b0c / ext4 rw,relatime 0 1\nUUID=6b1f2e4a-9c3d-417e-8a55-102233445566 none swap defaults,pri=10,discard 0 0\n/swap\\040file none swap sw,noauto 0 0\nLABEL=phai-swap none swap pri=99999,discard=once 0 0\n"),
        t("Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n/dev/sda3                               partition\t4194300\t\t0\t\t-2\n/swap\\040file file 1024 0 -3\n"),
        t("8:3\n"),
        t("36 25 0:32 / /tmp rw,nosuid,nodev shared:13 - tmpfs tmpfs rw\n37 25 8:2 / /home rw,relatime - ext4 /dev/sda2 rw\n"),
    ]
}

fn run_boot(b: &[u8]) {
    let s = text_of(b);
    let c = phai_initramfs::parse_cmdline(&s);
    if let Some(swap::Spec::Uuid(u)) = &c.resume {
        assert_eq!(phai_initramfs::parse_uuid(&swap::uuid_text(u)), Some(*u));
    }
    for w in s.split_whitespace().take(64) {
        let _ = swap::Spec::parse(w);
        let _ = phai_initramfs::parse_uuid(w);
    }
    let _ = swap::dev_number(&s);
    for l in phai_init::fstab_swaps(&s) {
        let f = phai_init::swap_flags(&l);
        assert!(l.pri.is_none() || f & 0x8000 != 0);
        let _ = swap::Spec::parse(&l.spec);
    }
    let _ = phai_init::active_swaps(&s);
    let _ = phai_init::sticky_plan(&s, "/tmp");
    let _ = phai_init::parse_boot_times(&s);
    let _ = phai_init::module_lines(&s);
    let _ = phai_init::parse_splash_pid(&s);
}

// ------------------------------------------------------------ printers

fn printers_seeds() -> Vec<Vec<u8>> {
    let mut p = phai_print::printers::Printers::default();
    let mut a = phai_print::printers::Printer::new("HP LaserJet ไผ่ M404", "ipp://192.168.1.40/ipp/print");
    a.location = "ห้องบัญชี".into();
    a.by_hand = true;
    p.add(a);
    p.add(phai_print::printers::Printer::new("Brother", "http://[fe80::1%25eth0]:631/ipp/print"));
    p.default = Some("ipp://192.168.1.40/ipp/print".into());
    vec![
        p.to_text().into_bytes(),
        t("default = ipp://x/ipp/print\n[printer]\nname = a\nuri = ipp://x/ipp/print\npaper = na_letter_8.5x11in\ncolor = no\nsides = two-sided-long-edge\nquality = high\n[printer]\nuri = ipps://y\n"),
        t("192.168.1.40\nprinter.local\nipp://h:8631/p\nhttp://[::1]:631/x\niso_a4_210x297mm na_legal_8.5x14in oe_photo-l_3.5x5in custom_min_10x20mm\nmedia-empty-error marker-supply-low-warning toner-low-report\nrp=ipp/print ty=Epson L3110 note=ชั้น 2 adminurl=http://x/\n"),
    ]
}

fn run_printers(b: &[u8]) {
    use phai_print::printers::{self, Printers};
    let s = text_of(b);
    let p = Printers::parse(&s);
    let again = Printers::parse(&p.to_text());
    assert_eq!(again.list.len(), p.list.len(), "the list written and read again");
    let _ = p.default_printer();
    for l in s.lines().take(64) {
        let _ = printers::usable_uri(l);
        let _ = printers::address_from(l);
        let _ = phai_print::split_uri(l);
        for w in l.split_whitespace().take(16) {
            let _ = printers::paper_size(w);
            let _ = printers::paper_words(w, false);
            let _ = printers::paper_words(w, true);
            let _ = printers::reason_words(w, false);
            let _ = printers::Sides::from_keyword(w);
        }
    }
    let txt: Vec<String> = s.split_whitespace().take(16).map(str::to_string).collect();
    let host = txt.first().map(String::as_str).unwrap_or("");
    let _ = phai_print::uri_for(host, 8631, &txt);
    let found = printers::found_printer(host, host, 631, &txt);
    let mut p2 = Printers::default();
    p2.add(found);
}

/// A printer's answer to Get-Printer-Attributes, and to Get-Jobs.
fn ipp_seeds() -> Vec<Vec<u8>> {
    use phai_print::ipp::{self, Attr, Message};
    let many = |tag: u8, name: &str, vs: &[&[u8]]| {
        let mut a = Attr::new(tag, name, vs[0]);
        a.values.extend(vs[1..].iter().map(|v| (tag, v.to_vec())));
        a
    };
    let ops = vec![Attr::new(ipp::CHARSET, "attributes-charset", b"utf-8"), Attr::new(ipp::LANGUAGE, "attributes-natural-language", b"en")];
    let mut res = Vec::new();
    res.extend(300u32.to_be_bytes());
    res.extend(300u32.to_be_bytes());
    res.push(3);
    let printer = vec![
        Attr::new(ipp::TEXT, "printer-make-and-model", "HP LaserJet ไผ่".as_bytes()),
        Attr::new(ipp::TEXT, "printer-location", "ห้อง 2".as_bytes()),
        Attr::new(ipp::ENUM, "printer-state", &4i32.to_be_bytes()),
        many(ipp::KEYWORD, "printer-state-reasons", &[b"media-empty-error", b"toner-low-report", b"none"]),
        many(ipp::NAME, "marker-names", &[b"Black", b"Cyan ink"]),
        many(ipp::NAME, "marker-colors", &[b"#000000", b"#00FFFF#FF00FF"]),
        many(ipp::INTEGER, "marker-levels", &[&40i32.to_be_bytes(), &(-3i32).to_be_bytes()]),
        many(ipp::INTEGER, "marker-low-levels", &[&10i32.to_be_bytes(), &15i32.to_be_bytes()]),
        many(ipp::KEYWORD, "media-supported", &[b"iso_a4_210x297mm", b"na_letter_8.5x11in", b"iso_a4_210x297mm"]),
        Attr::new(ipp::KEYWORD, "media-default", b"iso_a4_210x297mm"),
        many(ipp::KEYWORD, "print-color-mode-supported", &[b"monochrome", b"color"]),
        Attr::new(ipp::BOOLEAN, "color-supported", &[1]),
        many(ipp::KEYWORD, "sides-supported", &[b"one-sided", b"two-sided-long-edge"]),
        many(ipp::ENUM, "print-quality-supported", &[&3i32.to_be_bytes(), &5i32.to_be_bytes()]),
        many(ipp::MIME, "document-format-supported", &[b"image/pwg-raster", b"application/pdf"]),
        Attr::new(ipp::RESOLUTION, "pwg-raster-document-resolution-supported", &res),
    ];
    let status = Message { version: (2, 0), code: 0, request_id: 7, groups: vec![(ipp::OPERATION, ops.clone()), (ipp::PRINTER, printer)], data: Vec::new() };
    let job = |id: i32, name: &str, state: i32| (ipp::JOB, vec![Attr::new(ipp::INTEGER, "job-id", &id.to_be_bytes()), Attr::new(ipp::NAME, "job-name", name.as_bytes()), Attr::new(ipp::NAME, "job-originating-user-name", b"rung"), Attr::new(ipp::ENUM, "job-state", &state.to_be_bytes()), Attr::new(ipp::INTEGER, "job-media-sheets-completed", &2i32.to_be_bytes())]);
    let mut groups = vec![(ipp::OPERATION, ops)];
    groups.extend([job(12, "ใบเสร็จ.pdf", 5), job(13, "b", 3)]);
    let jobs = Message { version: (2, 0), code: 0, request_id: 8, groups, data: Vec::new() };
    vec![status.to_bytes(), jobs.to_bytes()]
}

fn run_ipp(b: &[u8]) {
    use phai_print::printers;
    let Ok(m) = phai_print::ipp::Message::parse(b) else { return };
    let _ = m.ok();
    let s = printers::Status::from(&m);
    let _ = (s.dpi(), s.summary(false), s.summary(true));
    for j in printers::jobs_from(&m) {
        let _ = (j.state_words(false), j.open());
    }
    let p = printers::Printer::new(&s.model, "ipp://192.168.1.40/ipp/print");
    let q = printers::print_request("ipp://192.168.1.40/ipp/print", 1, "x", &p, &s, vec![1, 2, 3]);
    assert!(phai_print::ipp::Message::parse(&q.to_bytes()).is_ok(), "a request this side wrote reads back");
}

// ------------------------------------------------------------ mixer

/// Bytes as the kernel's TLV words (u32 in the machine's order).
fn words(b: &[u8]) -> Vec<u32> {
    b.as_chunks::<4>().0.iter().map(|c| u32::from_ne_bytes(*c)).collect()
}

fn from_words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

/// dB tables as HDA codecs and USB cards give them (tlv.h): a scale, a min-max, a range of two
/// pieces, inside a container; and an ELEM_INFO answer after them.
fn mixer_seeds() -> Vec<Vec<u8>> {
    let scale = [1u32, 8, (-6525i32) as u32, 75];
    let minmax = [4u32, 8, (-4800i32) as u32, 0];
    let range = [3u32, 48, 0, 1, 2, 8, (-9999999i32) as u32, 0x10000 | 100, 2, 87, 1, 8, (-8500i32) as u32, 100];
    let container = [&[0u32, 16 + 56][..], &scale, &range[..]].concat();
    let mut info = vec![0u8; 272];
    info[0..4].copy_from_slice(&7u32.to_ne_bytes());
    info[16..39].copy_from_slice(b"Master Playback Volume\0");
    info[64..68].copy_from_slice(&2u32.to_ne_bytes());
    info[68..72].copy_from_slice(&0x13u32.to_ne_bytes());
    info[72..76].copy_from_slice(&2u32.to_ne_bytes());
    info[80..88].copy_from_slice(&0i64.to_ne_bytes());
    info[88..96].copy_from_slice(&87i64.to_ne_bytes());
    vec![from_words(&scale), from_words(&minmax), from_words(&range), [from_words(&container), info].concat()]
}

fn run_mixer(b: &[u8]) {
    use phai_display::mixer;
    let w = words(b);
    let db = mixer::Db::parse(&w);
    let control = b.get(b.len().saturating_sub(mixer::abi::INFO)..).and_then(|x| <&[u8; mixer::abi::INFO]>::try_from(x).ok()).map(mixer::abi::control);
    if let Some(c) = &control {
        let v = mixer::wanted(c, db.as_ref());
        assert!(v.is_none_or(|v| c.kind != mixer::TYPE_INTEGER || (c.min..=c.max).contains(&v)), "a volume outside its control's steps");
    }
    if let Some(d) = &db {
        let ends: Vec<i64> = w.iter().take(4).map(|&x| x as i32 as i64).collect();
        for pair in ends.windows(2) {
            let _ = d.step_at_zero(pair[0], pair[1]);
        }
        let _ = d.step_at_zero(0, 87);
        let _ = d.step_at_zero(i64::MIN, i64::MAX);
    }
}

pub fn targets() -> Vec<Target> {
    vec![
        Target { name: "swap", text: false, seeds: swap_seeds, run: run_swap },
        Target { name: "boot-swap-text", text: true, seeds: boot_seeds, run: run_boot },
        Target { name: "printers", text: true, seeds: printers_seeds, run: run_printers },
        Target { name: "ipp-reply", text: false, seeds: ipp_seeds, run: run_ipp },
        Target { name: "mixer", text: false, seeds: mixer_seeds, run: run_mixer },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_read() {
        let s = swap_seeds();
        assert_eq!(swap::read(&s[0]).map(|i| i.sig), Some(swap::Sig::Swap));
        assert_eq!(swap::verdict(&s[1][..4096], |_| Some(s[1][4096..].to_vec())), swap::Verdict::Restore);
        assert!(matches!(swap::verdict(&s[2][..4096], |_| Some(s[2][4096..].to_vec())), swap::Verdict::SetAside(_)));
        assert_eq!(swap::page_size_from_auxv(&s[5]), Some(4096));
        assert!(phai_initramfs::parse_cmdline(&text_of(&boot_seeds()[0])).resume.is_some());
        assert_eq!(phai_init::fstab_swaps(&text_of(&boot_seeds()[3])).len(), 2);
        let st = phai_print::printers::Status::from(&phai_print::ipp::Message::parse(&ipp_seeds()[0]).unwrap());
        assert_eq!(st.markers.len(), 2);
        assert_eq!(st.resolutions, [300]);
        assert_eq!(phai_print::printers::jobs_from(&phai_print::ipp::Message::parse(&ipp_seeds()[1]).unwrap()).len(), 2);
        let m = mixer_seeds();
        assert!(phai_display::mixer::Db::parse(&words(&m[0])).is_some());
        assert!(phai_display::mixer::Db::parse(&words(&m[2])).is_some());
        assert!(phai_display::mixer::Db::parse(&words(&m[3])).is_some());
    }
}
