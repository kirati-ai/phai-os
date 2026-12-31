//! Which command is asked for.

use crate::util::{bytes, last_name, os, set_thai, thai, why, Out};
use std::ffi::OsString;

#[path = "awk.rs"]
pub mod awk;
#[path = "copy.rs"]
pub mod copy;
#[path = "df.rs"]
pub mod df;
#[path = "diff.rs"]
pub mod diff;
#[path = "disk.rs"]
pub mod disk;
#[path = "find.rs"]
pub mod find;
#[path = "grep.rs"]
pub mod grep;
#[path = "gzip.rs"]
pub mod gzip;
#[path = "kernel.rs"]
pub mod kernel;
#[path = "ls.rs"]
pub mod ls;
#[path = "meta.rs"]
pub mod meta;
#[path = "mounts.rs"]
pub mod mounts;
#[path = "mv.rs"]
pub mod mv;
#[path = "procs.rs"]
pub mod procs;
#[path = "read.rs"]
pub mod read;
#[path = "rm.rs"]
pub mod rm;
#[path = "steps.rs"]
pub mod steps;
#[path = "sums.rs"]
pub mod sums;
#[path = "tar.rs"]
pub mod tar;
#[path = "text.rs"]
pub mod text;
#[path = "say.rs"]
pub mod say;
#[path = "sed.rs"]
pub mod sed;
#[path = "walk.rs"]
pub mod walk;
#[path = "who.rs"]
pub mod who;

type Run = fn(&[OsString]) -> Result<i32, i32>;

/// Every command this program is.
pub const COMMANDS: &[(&str, Run)] = &[
    ("[", say::bracket),
    ("arch", who::arch),
    ("awk", awk::run),
    ("base64", sums::base64),
    ("basename", say::basename),
    ("cat", read::cat),
    ("chgrp", meta::chgrp),
    ("chmod", meta::chmod),
    ("chown", meta::chown),
    ("chroot", disk::chroot),
    ("cksum", sums::cksum),
    ("cmp", sums::cmp),
    ("comm", text::comm),
    ("cp", copy::run),
    ("cut", text::cut),
    ("date", who::date),
    ("dd", disk::dd),
    ("df", df::run),
    ("diff", diff::run),
    ("dirname", say::dirname),
    ("dmesg", kernel::dmesg),
    ("du", disk::du),
    ("echo", say::echo),
    ("egrep", grep::egrep),
    ("env", who::env),
    ("expr", say::expr),
    ("false", say::no_false),
    ("fgrep", grep::fgrep),
    ("find", find::find),
    ("flock", kernel::flock),
    ("free", procs::free),
    ("fsync", meta::fsync),
    ("grep", grep::run),
    ("groups", who::groups),
    ("gunzip", gzip::gunzip),
    ("gzip", gzip::gzip),
    ("head", read::head),
    ("hostname", who::hostname),
    ("id", who::id),
    ("install", disk::install),
    ("kill", procs::kill),
    ("killall", procs::killall),
    ("link", meta::link_cmd),
    ("ln", meta::ln),
    ("logger", kernel::logger),
    ("ls", ls::run),
    ("md5sum", sums::md5sum),
    ("mkdir", meta::mkdir),
    ("mkfifo", meta::mkfifo),
    ("mknod", meta::mknod),
    ("mktemp", who::mktemp),
    ("mount", mounts::mount),
    ("mountpoint", mounts::mountpoint),
    ("mv", mv::run),
    ("nice", procs::nice),
    ("nl", text::nl),
    ("nohup", procs::nohup),
    ("nproc", who::nproc),
    ("od", sums::od),
    ("paste", text::paste),
    ("pgrep", procs::pgrep),
    ("pidof", procs::pidof),
    ("pkill", procs::pkill),
    ("printenv", who::printenv),
    ("printf", say::printf),
    ("ps", procs::ps),
    ("pwd", who::pwd),
    ("readlink", who::readlink),
    ("realpath", who::realpath),
    ("renice", procs::renice),
    ("rm", rm::run),
    ("rmdir", meta::rmdir),
    ("run-parts", kernel::run_parts),
    ("sed", sed::run),
    ("seq", say::seq),
    ("setsid", procs::setsid),
    ("sha1sum", sums::sha1sum),
    ("sha256sum", sums::sha256sum),
    ("sha512sum", sums::sha512sum),
    ("sleep", who::sleep),
    ("sort", text::sort),
    ("stat", who::stat),
    ("sync", meta::sync),
    ("sysctl", kernel::sysctl),
    ("tac", text::tac),
    ("tail", read::tail),
    ("tar", tar::run),
    ("tee", read::tee),
    ("test", say::test),
    ("time", procs::time_cmd),
    ("timeout", who::timeout),
    ("touch", meta::touch),
    ("tr", text::tr),
    ("true", say::yes_true),
    ("truncate", meta::truncate),
    ("tty", who::tty),
    ("umount", mounts::umount),
    ("uname", who::uname),
    ("uniq", text::uniq),
    ("unlink", meta::unlink),
    ("uptime", procs::uptime),
    ("usleep", who::usleep),
    ("wc", read::wc),
    ("which", who::which),
    ("whoami", who::whoami),
    ("xargs", find::xargs),
    ("yes", say::yes),
    ("zcat", gzip::zcat),
];

pub fn start() -> i32 {
    phai_sys::procs::pipe_ends_it();
    let mut args: Vec<OsString> = std::env::args_os().collect();
    let called = args.first().map_or(Vec::new(), |a| last_name(bytes(a)).to_vec());
    // a login shell's name has a minus before it
    let called = called.strip_prefix(b"-").map_or(called.clone(), <[u8]>::to_vec);
    if !args.is_empty() {
        args.remove(0);
    }
    if let Some(c) = find(&called) {
        return c(&args).unwrap_or_else(|c| c);
    }
    own(&args)
}

pub fn find(name: &[u8]) -> Option<Run> {
    COMMANDS.iter().find(|c| c.0.as_bytes() == name).map(|c| c.1)
}

/// Called by its own name.
fn own(args: &[OsString]) -> i32 {
    let words: Vec<&[u8]> = args.iter().map(|a| bytes(a)).filter(|a| *a != b"--th").collect();
    let list = words.is_empty() || matches!(words[0], b"--help" | b"-h") || words == [b"help"];
    if list || words[0] == b"help" {
        if args.iter().any(|a| a == "--th") {
            set_thai();
        }
    }
    if list {
        let mut out = Out::new("phai-tools");
        let (a, b) = if thai() {
            ("phai-tools: คำสั่งพื้นฐานของ Phai OS ในโปรแกรมเดียว", "วิธีใช้: phai-tools คำสั่ง [ตัวเลือก] ...   |   phai-tools help คำสั่ง   |   phai-tools --install โฟลเดอร์ (ทำลิงก์ของทุกคำสั่ง)   |   phai-tools --list\n")
        } else {
            ("phai-tools: the basic commands of Phai OS in one program", "Usage: phai-tools COMMAND [OPTION]...   |   phai-tools help COMMAND   |   phai-tools --install DIR (a link for each)   |   phai-tools --list\n")
        };
        out.line(a.as_bytes());
        out.line(b.as_bytes());
        for (n, _) in COMMANDS {
            let (en, th) = crate::help::about(n);
            out.line(format!("  {n:<12}{}", if thai() { th } else { en }).as_bytes());
        }
        return out.done(0);
    }
    match words[0] {
        b"--list" => {
            let mut out = Out::new("phai-tools");
            COMMANDS.iter().for_each(|c| out.line(c.0.as_bytes()));
            out.done(0)
        }
        // for true, false, echo, test and [ too, which say nothing of themselves
        b"help" if words.len() == 2 => {
            if find(words[1]).is_none() {
                crate::util::say("phai-tools", &format!("no command called '{}' (phai-tools --list)", crate::util::shown(words[1])));
                return 2;
            }
            crate::help::show(&String::from_utf8_lossy(words[1]))
        }
        b"--install" if words.len() == 2 => install(&os(words[1])),
        w => match find(w) {
            Some(c) => c(&args[1..]).unwrap_or_else(|c| c),
            None => {
                crate::util::say("phai-tools", &format!("no command called '{}' (phai-tools --list)", crate::util::shown(w)));
                2
            }
        },
    }
}

/// A link for each command in `dir`; one that is there already is left as it is.
fn install(dir: &std::ffi::OsStr) -> i32 {
    let me = match std::env::current_exe() {
        Ok(m) => m,
        Err(e) => {
            crate::util::say("phai-tools", &format!("cannot tell where it is itself: {}", why(&e)));
            return 1;
        }
    };
    let mut code = 0;
    for (n, _) in COMMANDS {
        let at = std::path::Path::new(dir).join(n);
        match std::os::unix::fs::symlink(&me, &at) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                crate::util::say("phai-tools", &format!("{}: {}", at.display(), why(&e)));
                code = 1;
            }
            _ => {}
        }
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_help_and_stands_in_order() {
        for w in COMMANDS.windows(2) {
            assert!(w[0].0 < w[1].0, "{} {}", w[0].0, w[1].0);
        }
        for (n, _) in COMMANDS {
            let (en, th) = crate::help::about(n);
            assert!(!en.is_empty() && !th.is_empty(), "{n} has no help");
        }
    }
}
