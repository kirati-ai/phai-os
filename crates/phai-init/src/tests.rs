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
    assert!(t.once);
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
