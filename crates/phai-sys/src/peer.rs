//! Who is at the other end of a Unix socket, as the kernel says it (`SO_PEERCRED`, unix(7)), and whether that
//! person is one of the machine's administrators (the group wheel).

/// The uid of the program at the other end of `s`.
#[cfg(target_os = "linux")]
pub fn uid(s: &std::os::unix::net::UnixStream) -> Option<u32> {
    who(s).map(|w| w.1)
}

/// The pid and the uid of the program at the other end of `s`, as they were when it connected.
#[cfg(target_os = "linux")]
pub fn who(s: &std::os::unix::net::UnixStream) -> Option<(u32, u32)> {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, value: *mut u8, len: *mut u32) -> i32;
    }
    /// asm-generic/socket.h
    const SOL_SOCKET: i32 = 1;
    const SO_PEERCRED: i32 = 17;
    // struct ucred: pid, uid, gid, four bytes each
    let mut c = [0u8; 12];
    let mut len = 12u32;
    // SAFETY: the kernel writes at most `len` (12) bytes into `c`, which has 12, and its length into `len`.
    let r = unsafe { getsockopt(s.as_raw_fd(), SOL_SOCKET, SO_PEERCRED, c.as_mut_ptr(), &mut len) };
    (r == 0 && len == 12).then(|| (u32::from_ne_bytes([c[0], c[1], c[2], c[3]]), u32::from_ne_bytes([c[4], c[5], c[6], c[7]])))
}

/// Whether `uid` may look after the machine: root, or a person of the group wheel (by /etc/passwd's and
/// /etc/group's texts; wheel as their own group counts too).
pub fn administers(uid: u32, passwd: &str, group: &str) -> bool {
    if uid == 0 {
        return true;
    }
    let Some((name, own)) = passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 4 && f[2].parse() == Ok(uid)).then(|| (f[0], f[3]))
    }) else {
        return false;
    };
    group.lines().any(|l| {
        let f: Vec<&str> = l.split(':').collect();
        f.len() >= 4 && f[0] == "wheel" && (f[2] == own || f[3].split(',').any(|m| m == name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_roots_and_wheels_administer() {
        let passwd = "root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000::/home/rung:/bin/sh\nguest:x:1001:1001::/home/guest:/bin/sh\nold:x:1002:10::/home/old:/bin/sh\nbad line\n";
        let group = "root:x:0:root\nwheel:x:10:root,rung\nwheely:x:1001:guest\naudio:x:18:guest\n";
        let who = |u| administers(u, passwd, group);
        assert!(who(0) && who(1000) && who(1002));
        assert!(!who(1001), "another group, or one whose name only starts so");
        assert!(!who(4000) && !administers(1000, passwd, "") && !administers(1000, "", group));
    }
}
