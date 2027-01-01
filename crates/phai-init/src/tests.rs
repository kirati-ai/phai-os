use super::*;

#[test]
fn a_service_file() {
    let s = Service::parse("sshd", "# OpenSSH\nbefore = ssh-keygen -A\nrun = /usr/sbin/sshd -D -e\nenv = LANG=C.UTF-8\n").unwrap();
    assert_eq!(s.run, "/usr/sbin/sshd -D -e");
    assert_eq!(s.before, vec!["ssh-keygen -A"]);
    assert_eq!(s.env, vec![("LANG".to_string(), "C.UTF-8".to_string())]);
    assert_eq!(s.log, "/var/log/sshd.log");
    assert!(!s.once);
    assert!(Service::parse("x", "once = yes\n").is_err(), "no run line");
    assert!(Service::parse("x", "run = a\nrun_as = b\n").unwrap_err().contains("unknown key"));
    assert!(Service::parse("x", "run = a\nenv = NOEQUALS\n").is_err());
    let t = Service::parse("phai-fw", "run = /usr/local/bin/phai-fw apply\nonce = yes\n").unwrap();
    assert!(t.once && !t.background);
    let b = Service::parse("phai-encrypt", "run = /usr/local/bin/phai-luks encrypt-run\nonce = background\n").unwrap();
    assert!(b.once && b.background, "a long task: spawned, ended is done");
    assert_eq!(ended(false, false, b.once, &mut Backoff::default(), 1.0), Ended::Done);
    // the keys of docs/services.md's 10th section, now there
    let u = Service::parse("samba", "run = /usr/sbin/smbd --foreground --no-process-group\nuser = nobody\nready = /run/samba/smbd.pid\nafter = syslog phai-fw\nafter = phaid\n").unwrap();
    assert_eq!((u.user.as_deref(), u.ready.as_deref()), (Some("nobody"), Some("/run/samba/smbd.pid")));
    assert_eq!(u.after, ["syslog", "phai-fw", "phaid"]);
}

#[test]
fn who_a_service_runs_as() {
    let passwd = "root:x:0:0:root:/root:/bin/sh\nnobody:x:65534:65534:nobody:/:/sbin/nologin\nchrony:x:100:101:chrony:/var/lib/chrony:/sbin/nologin\n";
    let group = "root:x:0:root\nnogroup:x:65533:\nchrony:x:101:\nwheel:x:10:root\naudio:x:18:chrony\n";
    assert_eq!(run_as(passwd, group, "chrony"), Some(RunAs { uid: 100, gid: 101, groups: vec![101, 18], home: "/var/lib/chrony".into() }));
    assert_eq!(run_as(passwd, group, "nobody").map(|r| r.uid), Some(65534));
    assert_eq!(run_as(passwd, group, "ghost"), None);
}

#[test]
fn after_moves_a_service_behind_what_it_names() {
    let names: Vec<String> = ["acpid", "crond", "phaid", "samba", "local"].iter().map(|s| s.to_string()).collect();
    let after = |n: &str| -> Vec<String> {
        match n {
            "acpid" => vec!["samba".into()],
            "crond" => vec!["phaid".into(), "elsewhere".into()],
            _ => vec![],
        }
    };
    let (o, looped) = order_after(names.clone(), &after);
    assert!(looped.is_empty());
    let at = |n: &str| o.iter().position(|x| x == n).unwrap();
    assert!(at("acpid") > at("samba") && at("crond") > at("phaid"), "{o:?}");
    assert_eq!(o.len(), 5);
    // a loop is found and said, nothing lost
    let loopy = |n: &str| -> Vec<String> {
        match n {
            "acpid" => vec!["crond".into()],
            "crond" => vec!["acpid".into()],
            _ => vec![],
        }
    };
    let (o2, looped2) = order_after(names, &loopy);
    assert_eq!(o2.len(), 5);
    assert!(!looped2.is_empty());
}

#[test]
fn the_status_as_json() {
    let text = "phai-init 0.1.0 up 31.5 s\nphaid          running  phai     pid 1203   restarts 0\nphai-fw        done     phai     pid -      restarts 0\ngetty-tty1     running  inittab  pid 1310   restarts 2\n";
    assert_eq!(
        status_json(text),
        r#"{"up":31.5,"services":[{"name":"phaid","state":"running","kind":"phai","pid":1203,"restarts":0},{"name":"phai-fw","state":"done","kind":"phai","pid":null,"restarts":0},{"name":"getty-tty1","state":"running","kind":"inittab","pid":1310,"restarts":2}]}"#
    );
}

#[test]
fn alpines_inittab() {
    let text = "::sysinit:/sbin/openrc sysinit\n::wait:/sbin/openrc default\ntty1::respawn:/sbin/getty 38400 tty1\n#tty7::respawn:/sbin/getty 38400 tty7\nttyS0::respawn:/sbin/getty -L 0 ttyS0 vt100\n::ctrlaltdel:/sbin/reboot\n";
    assert_eq!(
        inittab_respawns(text),
        vec![("tty1".to_string(), "/sbin/getty 38400 tty1".to_string()), ("ttyS0".to_string(), "/sbin/getty -L 0 ttyS0 vt100".to_string())]
    );
}

#[test]
fn each_name_becomes_a_step() {
    assert_eq!(step("devfs", None).unwrap(), Step::Builtin("devfs".into()));
    assert_eq!(step("samba", None).unwrap(), Step::OpenRc("samba".into()));
    assert!(matches!(step("sshd", Some("run = /usr/sbin/sshd -D")).unwrap(), Step::Phai(_)));
    // a Phai file for a name that is also a builtin wins (the admin's choice)
    assert!(matches!(step("networking", Some("run = ifup -a\nonce = yes")).unwrap(), Step::Phai(_)));
}

#[test]
fn the_order_follows_openrcs_dependencies() {
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let boot = order("boot", &names(&["bootmisc", "fsck", "hostname", "hwclock", "localmount", "modules", "networking", "phai-fw", "root", "seedrng", "sysctl", "syslog"]));
    assert_eq!(boot, names(&["hwclock", "modules", "sysctl", "hostname", "fsck", "root", "localmount", "bootmisc", "syslog", "seedrng", "phai-fw", "networking"]));
    let default = order("default", &names(&["sshd", "local", "acpid", "phaid", "phai-display"]));
    assert_eq!(default.last().map(String::as_str), Some("local"));
    let shut = order("shutdown", &names(&["mount-ro", "killprocs", "savecache"]));
    assert_eq!(shut, names(&["savecache", "killprocs", "mount-ro"]));
}

#[test]
fn backoff_doubles_and_gives_up() {
    let mut b = Backoff::default();
    let waits: Vec<u64> = (0..9).map(|i| b.ended(i as f64).unwrap().as_secs()).collect();
    assert_eq!(waits, vec![1, 2, 4, 8, 16, 30, 30, 30, 30]);
    assert_eq!(b.ended(9.0), None);
    assert!(b.given_up);
    // ends spread over more than a minute are forgiven
    let mut b = Backoff::default();
    for i in 0..20 {
        assert!(b.ended(i as f64 * 61.0).is_some());
    }
}

#[test]
fn modules_and_aliases() {
    assert_eq!(module_lines("# x\naf_packet\nloop max_loop=8 # loops\n\n"), vec![vec!["af_packet".to_string()], vec!["loop".to_string(), "max_loop=8".to_string()]]);
    assert_eq!(modaliases(["pci:v1", "pci:v1", " ", "acpi:X"].into_iter()), vec!["acpi:X", "pci:v1"]);
}

#[test]
fn the_boot_screens_progress() {
    let steps: Vec<String> = ["devfs", "hwdrivers", "networking", "phai-display"].iter().map(|s| s.to_string()).collect();
    // the first boot: no times, each step a quarter
    assert_eq!(boot_progress(&steps, 0, &[]), 0.0);
    assert_eq!(boot_progress(&steps, 2, &[]), 0.5);
    assert_eq!(boot_progress(&steps, 4, &[]), 1.0);
    // the drivers took 3 s of 4: the bar is past three quarters once they are done
    let last = vec![("devfs".to_string(), 0.1), ("hwdrivers".to_string(), 3.0), ("networking".to_string(), 0.5), ("phai-display".to_string(), 0.4)];
    let p: Vec<f32> = (0..=4).map(|d| boot_progress(&steps, d, &last)).collect();
    assert!(p.windows(2).all(|w| w[0] <= w[1]), "never back: {p:?}");
    assert!((p[2] - 3.1 / 4.0).abs() < 0.001, "{p:?}");
    assert_eq!(p[4], 1.0);
    // a step new since the last boot weighs the mean
    let more: Vec<String> = steps.iter().cloned().chain(["crond".to_string()]).collect();
    assert!((boot_progress(&more, 4, &last) - 4.0 / 5.0).abs() < 0.001);
    // the file, both ways; odd lines skipped
    assert_eq!(parse_boot_times(&boot_times_text(&last)), last);
    assert_eq!(parse_boot_times("a 1.5\nbroken\nb -1\nc NaN\n d  2 \n"), vec![("a".to_string(), 1.5), ("d".to_string(), 2.0)]);
    assert_eq!(splash_line(0.4567, "กำลังเตรียม\tดิสก์\n", "localmount"), "457\tกำลังเตรียม ดิสก์\tlocalmount\n");
    assert_eq!(splash_words("phai-display"), "กำลังเปิดหน้าเข้าสู่ระบบ");
    assert_eq!(splash_fail_line("networking"), "fail\tเริ่ม networking ไม่สำเร็จ ข้ามไปก่อน\tnetworking\n");
    assert_eq!(splash_words("something-new"), "กำลังเริ่มระบบ");
    // the installer's CD speaks English while the drivers load (no language chosen yet): every
    // step Thai names has its English words, plain ASCII for any screen
    assert_eq!(splash_words_en("hwdrivers"), "Loading drivers");
    assert_eq!(splash_words_in("modloop", true), "Loading drivers");
    assert_eq!(splash_words_in("modloop", false), "กำลังโหลดไดรเวอร์");
    assert_eq!(splash_words_en("something-new"), "Starting the system");
    for s in ["devfs", "hwdrivers", "localmount", "hwclock", "networking", "iwd", "bluetooth", "dbus", "crond", "alsa", "phai-display", "x"] {
        assert!(splash_words_en(s).is_ascii() && !splash_words_en(s).is_empty(), "{s}");
        assert!(!splash_words(s).is_ascii(), "{s}: Thai on an installed machine");
    }
    assert_eq!(splash_fail_words("net\tworking", true), "net working did not start; going on");
    assert_eq!(splash_fail_words("networking", false), "เริ่ม networking ไม่สำเร็จ ข้ามไปก่อน");
    // a step about to run says where the bar goes to and how long it took last time
    assert_eq!(splash_step_line(&steps, 1, &last), "25\tกำลังโหลดไดรเวอร์\thwdrivers\t775\t3000\n");
    assert_eq!(splash_step_line(&steps, 3, &[]), "750\tกำลังเปิดหน้าเข้าสู่ระบบ\tphai-display\t1000\t2000\n");
}

#[test]
fn the_splash_pid_file() {
    assert_eq!(parse_splash_pid("812 2880 1800 200\n"), Some((812, 2880, 1800, 200)));
    for bad in ["", "812", "812 0 1800 200", "a b c d", "812 2880 1800"] {
        assert_eq!(parse_splash_pid(bad), None, "{bad:?}");
    }
}

#[test]
fn the_live_cds_modloop_comes_before_the_drivers() {
    // the Desktop CD's sysinit (desktop/iso/genapkovl-phai-desktop.sh)
    let names: Vec<String> = ["devfs", "dmesg", "mdev", "hwdrivers", "modloop"].iter().map(|s| s.to_string()).collect();
    assert_eq!(order("sysinit", &names), ["devfs", "dmesg", "modloop", "mdev", "hwdrivers"]);
}

/// The shutdown screen says what is happening, in Thai (the owner, 2026-12-08: "ฉันไม่ชอบหน้าดำๆ").
#[test]
fn the_shutdown_screen_words() {
    assert_eq!(down_words("poweroff"), "กำลังปิดเครื่อง");
    assert_eq!(down_words("halt"), "กำลังปิดเครื่อง");
    assert_eq!(down_words("reboot"), "กำลังเริ่มเครื่องใหม่");
    // in English when English was chosen; plain ASCII for the console
    assert_eq!((down_words_in("reboot", true), down_words_in("poweroff", true), down_words_in("halt", true)), ("Restarting", "Shutting down", "Shutting down"));
    assert_eq!(down_words_in("reboot", false), down_words("reboot"));
    assert!(down_words_en("reboot").is_ascii() && down_words_en("poweroff").is_ascii());
    // its line is the boot screen's, so phai-splash reads both the same way
    assert_eq!(splash_line(0.5, down_words("reboot"), "phaid"), "500\tกำลังเริ่มเครื่องใหม่\tphaid\n");
    assert!(SPLASH_DOWN.starts_with("/run/phai-init/") && SPLASH_READY.starts_with("/run/phai-init/") && SPLASH_SHOWN.starts_with("/run/phai-init/"));
}

/// /tmp and /var/tmp nosuid,nodev, whatever the machine has made of them (item 15 of the audit).
#[test]
fn the_sticky_folders_lose_suid_and_devices() {
    // the installed disk: /tmp a folder of the root's ext4
    let disk = "22 1 8:3 / / rw,relatime shared:1 - ext4 /dev/sda3 rw\n23 22 0:5 / /dev rw,nosuid,relatime - devtmpfs devtmpfs rw\n";
    assert_eq!(sticky_plan(disk, "/tmp"), Sticky::Bind);
    // after the bind: the root's options copied, so remounted with them kept
    let bound = format!("{disk}40 22 8:3 /tmp /tmp rw,relatime shared:1 - ext4 /dev/sda3 rw\n");
    assert_eq!(sticky_plan(&bound, "/tmp"), Sticky::Remount { ro: false, noexec: false });
    // done: nothing more at the next look (a restart of the step, or fstab already said so)
    let done = format!("{disk}40 22 8:3 /tmp /tmp rw,nosuid,nodev,relatime shared:1 - ext4 /dev/sda3 rw\n");
    assert_eq!(sticky_plan(&done, "/tmp"), Sticky::Fine);
    // a tmpfs someone mounted with noexec only: noexec kept, the rest added
    let tmpfs = format!("{disk}41 22 0:40 / /tmp rw,noexec,relatime - tmpfs tmpfs rw\n");
    assert_eq!(sticky_plan(&tmpfs, "/tmp"), Sticky::Remount { ro: false, noexec: true });
    // two mounts on /tmp: the one on top counts
    let stacked = format!("{done}42 40 0:41 / /tmp ro,relatime - tmpfs tmpfs ro\n");
    assert_eq!(sticky_plan(&stacked, "/tmp"), Sticky::Remount { ro: true, noexec: false });
    // another path that only starts like it is not /tmp, nor is /tmp/x
    let other = format!("{disk}43 22 0:42 / /tmpx rw,nosuid,nodev - tmpfs tmpfs rw\n44 22 0:43 / /tmp/x rw,nosuid,nodev - tmpfs tmpfs rw\n");
    assert_eq!(sticky_plan(&other, "/tmp"), Sticky::Bind);
    // the live CD: the root a tmpfs, /tmp in it
    let cd = "20 1 0:19 / / rw,relatime - tmpfs tmpfs rw,mode=755\n";
    assert_eq!(sticky_plan(cd, "/tmp"), Sticky::Bind);
    assert_eq!(sticky_plan("", "/var/tmp"), Sticky::Bind);
    assert_eq!(sticky_plan("garbage\n1 2\n", "/tmp"), Sticky::Bind);
}

/// The swap: a builtin of its own, after the root is read-write and before localmount (Alpine's
/// script: `after root; before localmount`), saying "กำลังเตรียมดิสก์" on the boot screen.
#[test]
fn the_swap_step() {
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let boot = order("boot", &names(&["localmount", "swap", "root", "fsck", "bootmisc"]));
    assert_eq!(boot, names(&["fsck", "root", "swap", "localmount", "bootmisc"]));
    assert_eq!(step("swap", None), Ok(Step::Builtin("swap".into())), "phai-init's own, not BusyBox's through openrc-run");
    assert_eq!(splash_words("swap"), "กำลังเตรียมดิสก์");
}

/// fstab's swap lines as phai-install writes them and as people do; swapon(2)'s flags; /proc/swaps.
#[test]
fn swap_lines_of_fstab() {
    let fstab = "# Phai Desktop, installed by phai-install\nLABEL=phai-root\t/\text4\trw,relatime\t0 1\nLABEL=PHAI-BOOT\t/boot\tvfat\trw\t0 2\n\
                 UUID=6a1d3e1c-58b2-4f0e-9d3a-1c2b3a4d5e6f\tnone\tswap\tsw\t0 0\n\
                 /swapfile none swap pri=5,discard 0 0\n\
                 #UUID=1111 none swap sw 0 0\n\
                 /dev/sdb2 none swap noauto 0 0\n\
                 /dev/sdc1 none swap\n\
                 LABEL=x none swap pri=99999 0 0\n\
                 junk\n";
    let s = fstab_swaps(fstab);
    assert_eq!(s.iter().map(|l| l.spec.as_str()).collect::<Vec<_>>(), ["UUID=6a1d3e1c-58b2-4f0e-9d3a-1c2b3a4d5e6f", "/swapfile", "/dev/sdc1", "LABEL=x"]);
    assert_eq!(s[0], SwapLine { spec: "UUID=6a1d3e1c-58b2-4f0e-9d3a-1c2b3a4d5e6f".into(), pri: None, discard: false });
    assert_eq!((s[1].pri, s[1].discard), (Some(5), true));
    assert_eq!(s[3].pri, None, "a priority out of range is not one");
    assert_eq!(swap_flags(&s[0]), 0);
    assert_eq!(swap_flags(&s[1]), 0x8000 | 5 | 0x10000);
    assert!(fstab_swaps("").is_empty());
    let proc_swaps = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n/dev/sda3                               partition\t4194300\t\t0\t\t-2\n/my\\040swap file 1024 0 -3\n";
    assert_eq!(active_swaps(proc_swaps), ["/dev/sda3", "/my swap"]);
    assert!(active_swaps("Filename\tType\tSize\tUsed\tPriority\n").is_empty());
}

/// The line both kernels' installers write is init's own; what it cannot do whole is left to `mount -a`.
#[test]
fn mount_lines_of_fstab() {
    let own = |t: &str| fstab_mounts(t);
    let (l, left) = own("# x\n/dev/sda1 /boot vfat ro,nosuid,nodev,noexec 0 0\n/dev/sdb1 /srv/my\\040disk ext4 rw,relatime 0 2\n/dev/sda2 / ext4 rw 0 1\n/dev/sda3 none swap sw 0 0\n/dev/sr0 /media/cdrom iso9660 noauto,ro 0 0\nshort line\n\n");
    assert_eq!(l, [
        MountLine { spec: "/dev/sda1".into(), target: "/boot".into(), fstype: "vfat".into(), flags: 15 },
        MountLine { spec: "/dev/sdb1".into(), target: "/srv/my disk".into(), fstype: "ext4".into(), flags: 1 << 21 },
    ]);
    assert!(!left);
    for other in ["LABEL=PHAI-BOOT /boot vfat rw 0 2", "UUID=1 /x ext4 defaults 0 0", "host:/share /x nfs rw 0 0", "/a /b none bind 0 0", "/dev/sdb1 /x auto rw 0 0", "/dev/sdb1 /x vfat uid=1000 0 0", "/dev/sdb1 /x ext4,vfat rw 0 0", "tmpfs /x tmpfs size=1M 0 0"] {
        assert_eq!(own(other), (vec![], true), "{other}");
    }
    // no machine's: 36 letters, as such a name has
    let part = format!("PARTUUID={}", "A".repeat(36));
    let (l, left) = own(&format!("{part} /boot vfat ro,nosuid,nodev,noexec 0 0"));
    assert_eq!(l, [MountLine { spec: part, target: "/boot".into(), fstype: "vfat".into(), flags: 15 }]);
    assert!(!left && own("PARTUUID=1 /boot vfat ro 0 0").1);
    assert_eq!(own(""), (vec![], false));
}

/// A restart asked for is not a fall: no wait, nothing counted, and never "broken" however often
/// it is asked; a fall still waits longer each time and gives up at ten in a minute.
#[test]
fn a_restart_asked_for_is_not_a_fall() {
    let mut b = Backoff::default();
    for k in 0..50 {
        assert_eq!(ended(false, true, false, &mut b, k as f64 * 0.5), Ended::Restart);
    }
    assert_eq!(ended(false, false, false, &mut b, 30.0), Ended::Again(Duration::from_secs(1)), "the restarts left no wait behind");
    assert_eq!(ended(false, false, false, &mut b, 31.0), Ended::Again(Duration::from_secs(2)));
    assert_eq!(ended(true, true, false, &mut b, 32.0), Ended::Leave, "stopped wins");
    assert_eq!(ended(false, false, true, &mut b, 33.0), Ended::Done);
    let mut b = Backoff::default();
    let falls: Vec<Ended> = (0..10).map(|k| ended(false, false, false, &mut b, k as f64)).collect();
    assert_eq!(falls[9], Ended::GiveUp);
    assert!(STOP_GRACE >= Duration::from_secs(5));
}

#[test]
fn the_hardware_clock_local_or_utc() {
    assert_eq!(hwclock_local("# Alpine\nclock=\"local\"\n"), Some(true));
    assert_eq!(hwclock_local("clock=\"UTC\"\nclock_hctosys=\"YES\"\n"), Some(false));
    assert_eq!(hwclock_local("clock='localtime' # Windows here\n"), Some(true));
    assert_eq!(hwclock_local("clock_systohc=\"YES\"\n"), None);
    assert_eq!(hwclock_local("clock=\"what\"\n"), None);
    assert_eq!(hwclock_local(""), None);
    assert_eq!(hwclock_local("local\n"), Some(true));
    assert_eq!(hwclock_local("utc\n"), Some(false));
    let mut ntfs = [0u8; 512];
    ntfs[3..11].copy_from_slice(b"NTFS    ");
    assert!(windows_volume(&ntfs));
    let mut bitlocker = [0u8; 512];
    bitlocker[3..11].copy_from_slice(b"-FVE-FS-");
    assert!(windows_volume(&bitlocker));
    let mut fat = [0u8; 512];
    fat[3..11].copy_from_slice(b"MSDOS5.0");
    assert!(!windows_volume(&fat) && !windows_volume(&[0u8; 5]));
    for yes in ["sda", "sda1", "nvme0n1p3", "mmcblk0p1", "vda2"] {
        assert!(disk_worth_reading(yes), "{yes}");
    }
    for no in ["loop0", "ram1", "sr0", "zram0", "dm-0", "md127", "", "../sda"] {
        assert!(!disk_worth_reading(no), "{no}");
    }
}

#[test]
fn a_stop_that_undoes_nothing_says_so() {
    // the firewall's file as it is on the CD
    let fw = Service::parse("phai-fw", include_str!("../../../server/iso/overlay/etc/phai/services/phai-fw")).unwrap();
    assert!(fw.once && !fw.background);
    assert!(fw.not_stopped(false).unwrap().contains("phai-fw off"), "the way to do it on purpose");
    assert!(fw.not_stopped(true).is_some(), "putting the rules in is let finish");
    assert_eq!(fw.status.as_deref(), Some("/usr/local/bin/phai-fw status"));

    // any other task that has ended; one still at work (phai-encrypt) and a service do stop
    let task = Service::parse("x", "run = a\nonce = yes\n").unwrap();
    assert!(task.not_stopped(false).unwrap().contains("not undone"));
    assert_eq!(task.not_stopped(true), None);
    let long = Service::parse("x", "run = a\nonce = background\n").unwrap();
    assert_eq!(long.not_stopped(true), None);
    assert!(long.not_stopped(false).is_some());
    let service = Service::parse("x", "run = a\n").unwrap();
    assert_eq!((service.not_stopped(true), service.not_stopped(false)), (None, None));
    assert_eq!(Service::parse("x", "run = a\n#: stays = b\n").unwrap().not_stopped(true), None, "a service that runs is stopped");
    assert!(Service::parse("x", "run = a\n#: later = b\n#: words\n").is_ok(), "a key of tomorrow's");
}

#[test]
fn how_a_tasks_run_ended() {
    assert_eq!(task_ended("", ""), None, "never asked for, not ended yet");
    assert_eq!(task_ended("4 ok\n", "4 ok\n"), None);
    assert_eq!(task_ended("4 ok\n", "5 ok\n"), Some(true));
    assert_eq!(task_ended("", "1 failed\n"), Some(false));
    assert_eq!(task_ended("4 ok\n", "5"), None, "half a line");
    let text = "phai-init 0.1.0 up 31.5 s\nphai-fw        done     phai     pid -      restarts 0\n";
    assert_eq!((state_of(text, "phai-fw"), state_of(text, "phai"), state_of(text, "phai-init"), state_of("", "x")), (Some(("done", "phai")), None, None, None));
}

/// Going down is cut off only when a step stands still.
#[test]
fn a_step_that_hangs_is_told_from_a_slow_one() {
    let most = crate::DOWN_MOST_MS;
    // nothing to write, nothing moving: cut off at the limit, not before
    let mut d = crate::Down::default();
    assert!((0..most / 1000).all(|s| !d.hangs(1, s * 1000, 0)));
    assert!(d.hangs(1, most, 0));
    // the next step has its own time
    assert!(!d.hangs(2, 0, 0) && !d.hangs(2, most - 1, 0) && d.hangs(2, most, 0));
    // a slow stick still writing for an hour is left to it; standing still, it is cut off
    let mut d = crate::Down::default();
    assert!((0..3600u64).all(|s| !d.hangs(1, s * 1000, 4_000_000 - s * 100)));
    let stood = 3599 * 1000;
    assert!(!d.hangs(1, stood + most - 1, 4_000_000 - 359_900) && d.hangs(1, stood + most, 4_000_000 - 359_900));
    // more to write is not a move: a program that goes on writing does not hold the machine up for ever
    let mut d = crate::Down::default();
    assert!((0..most / 1000).all(|s| !d.hangs(1, s * 1000, s * 500)));
    assert!(d.hangs(1, most, 1_000_000));
    // the clock gone odd
    assert!(!crate::Down::default().hangs(1, 0, u64::MAX));
}

#[test]
fn what_is_not_written_yet_is_read_from_meminfo() {
    assert_eq!(crate::unwritten_kb("MemFree:  12 kB\nDirty:                40 kB\nWriteback:             2 kB\nWritebackTmp:  9 kB\n"), 42);
    assert_eq!(crate::unwritten_kb("Dirty: x kB\n"), 0);
    assert_eq!(crate::unwritten_kb(""), 0);
    assert_eq!(crate::unwritten_kb("Dirty: 18446744073709551615 kB\nWriteback: 5 kB"), u64::MAX);
}
