use super::*;

#[test]
fn depend_lines_are_read() {
    let d = parse_depend("need net localmount\nuse logger dns\nafter firewall\nprovide ntp-client\n");
    assert_eq!(d.need, vec!["net", "localmount"]);
    assert_eq!(d.use_, vec!["logger", "dns"]);
    assert_eq!(d.after, vec!["firewall"]);
    assert_eq!(d.provide, vec!["ntp-client"]);
}

#[test]
fn phases_of_each_action() {
    assert_eq!(plan("start", &[]).unwrap(), vec!["start_pre", "start", "start_post"]);
    assert_eq!(plan("restart", &[]).unwrap().len(), 6);
    assert_eq!(plan("reload", &["reload".into()]), Some(vec![]));
    assert_eq!(plan("reload", &[]), None);
}

#[test]
fn extra_commands_from_the_script() {
    let t = "extra_commands=\"checkconfig\"\nextra_started_commands='reload rotate'\n";
    assert_eq!(extra_commands(t), vec!["checkconfig", "reload", "rotate"]);
}

#[test]
fn rc_update_paths() {
    assert_eq!(runlevel_change("add", "samba", "default").unwrap(), ("/etc/runlevels/default/samba".into(), Some("/etc/init.d/samba".into())));
    assert_eq!(runlevel_change("del", "samba", "default").unwrap().1, None);
    assert!(runlevel_change("add", "../etc", "default").is_err());
    assert!(runlevel_change("add", "x", "a/b").is_err());
    assert!(runlevel_change("move", "x", "default").is_err());
}

#[test]
fn checkpath_arguments() {
    let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let c = parse_checkpath(&a(&["-d", "-m", "0755", "-o", "chrony:chrony", "/run/chrony"])).unwrap();
    assert_eq!((c.kind, c.mode, c.owner.as_deref()), ('d', Some(0o755), Some("chrony:chrony")));
    assert_eq!(c.paths, vec!["/run/chrony"]);
    let f = parse_checkpath(&a(&["-F", "/var/log/x.log"])).unwrap();
    assert!(f.truncate && f.kind == 'f');
    assert!(parse_checkpath(&a(&["-d"])).is_err());
    assert!(parse_checkpath(&a(&["-m", "9z", "/x"])).is_err());
    // Alpine 3.24's /etc/init.d/dbus: `checkpath -d -m755 -o "${command_user:-root:messagebus}" /run/dbus`
    let d = parse_checkpath(&a(&["-d", "-m755", "-o", "root:messagebus", "/run/dbus"])).unwrap();
    assert_eq!((d.kind, d.mode, d.owner.as_deref()), ('d', Some(0o755), Some("root:messagebus")));
    let j = parse_checkpath(&a(&["-dq", "--mode=0700", "-oroot:root", "/run/x"])).unwrap();
    assert_eq!((j.kind, j.mode, j.owner.as_deref(), j.paths.len()), ('d', Some(0o700), Some("root:root"), 1));
    assert!(parse_checkpath(&a(&["-dZ", "/x"])).is_err());
}

/// rc-service, rc-update and rc-status fall back to Alpine's own programs, where OpenRC puts them.
#[test]
fn openrc_own_programs() {
    use crate::openrc_own;
    assert_eq!((openrc_own("rc-service"), openrc_own("rc-update"), openrc_own("rc-status")), (Some("/sbin/rc-service"), Some("/sbin/rc-update"), Some("/bin/rc-status")));
    assert_eq!((openrc_own("phai-rc"), openrc_own("checkpath"), openrc_own("openrc-run")), (None, None, None));
}

#[test]
fn retry_schedules() {
    assert_eq!(retry_schedule("TERM/5"), vec![(15, 5)]);
    assert_eq!(retry_schedule("SIGTERM/30/SIGKILL/5"), vec![(15, 30), (9, 5)]);
    assert_eq!(retry_schedule("10"), vec![(15, 10), (9, 5)]);
    assert_eq!(signal("SIGHUP"), Some(1));
    assert_eq!(signal("BOGUS"), None);
}

#[test]
fn the_prelude_defines_every_function_alpines_scripts_use() {
    for f in ["ebegin", "eend", "ewend", "einfo", "einfon", "ewarn", "eerror", "veinfo", "eindent", "eoutdent", "yesno", "get_bootparam", "checkpath", "service_set_value", "service_get_value", "start", "stop", "status", "depend", "mountinfo"] {
        assert!(PRELUDE.contains(&format!("\n{f}() {{")) || PRELUDE.contains(&format!(" {f}() {{")) || PRELUDE.contains(&format!("; {f}() {{")), "{f}");
    }
}

#[test]
fn a_zombie_has_ended() {
    assert_eq!(proc_state("1173 (iwd) Z 1 1173 1173 0 -1 4194564 0"), Some('Z'));
    assert_eq!(proc_state("1224 (sshd) S 1 1224 1224 0 -1"), Some('S'));
    assert_eq!(proc_state("77 (a) b (c)) R 1 2"), Some('R'), "a name with ') ' in it");
    assert_eq!(proc_state("broken"), None);
}

#[test]
fn rc_update_lets_the_firewall_follow() {
    let c = firewall_refresh("phai-ssh").unwrap();
    assert_eq!(c, ["/usr/local/bin/phai-fw".to_string(), "refresh".into(), "phai-ssh".into()]);
    assert_eq!(firewall_refresh("phai-fw"), None, "the firewall's own link turns nothing on");
}

#[test]
fn a_task_done_is_started_and_a_failed_one_is_not() {
    assert_eq!(phai_status("running"), ("started", 0));
    assert_eq!(phai_status("done").1, 0);
    for s in ["failed", "stopped", "broken", "waiting"] {
        assert_eq!(phai_status(s), (s, 3));
    }
}

/// The firewall's OpenRC script (the way back): no path of it takes the rules away.
#[test]
fn the_firewalls_script_never_takes_the_rules_away() {
    let s = include_str!("../../../server/iso/overlay/etc/init.d/phai-fw");
    assert!(!s.lines().any(|l| l.trim_start().starts_with("/usr/local/bin/phai-fw off")));
    assert_eq!(extra_commands(s), ["reload"]);
}
