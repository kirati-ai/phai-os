//! seccomp-bpf (the Linux kernel's Documentation/userspace-api/seccomp_filter.rst, and
//! include/uapi/linux/seccomp.h, filter.h, audit.h for the numbers): system calls a walled
//! process has no use for are refused with EPERM, so a hole found in what it runs (a browser's
//! script engine, a Windows program) cannot load kernel modules, trace other processes, mount,
//! make new namespaces, start programs or open network sockets.
//!
//! The program is made here as plain data (tested anywhere); `install` hands it to the kernel.

/// One classic BPF instruction (`struct sock_filter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Insn {
    pub code: u16,
    pub jt: u8,
    pub jf: u8,
    pub k: u32,
}

const LD_ABS: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
const JEQ: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
const JGE: u16 = 0x35; // BPF_JMP | BPF_JGE | BPF_K
const JSET: u16 = 0x45; // BPF_JMP | BPF_JSET | BPF_K
const RET: u16 = 0x06; // BPF_RET | BPF_K

const RET_KILL_PROCESS: u32 = 0x8000_0000;
const RET_ERRNO: u32 = 0x0005_0000;
const RET_ALLOW: u32 = 0x7fff_0000;
const EPERM: u32 = 1;
const ENOSYS: u32 = 38;
/// clone's flags that make new namespaces (CLONE_NEWNS, NEWCGROUP, NEWUTS, NEWIPC, NEWUSER,
/// NEWPID, NEWNET): refused as unshare is (Fable's review F-13, 2026-12-13).
const CLONE_NEW_ANY: u32 = 0x0002_0000 | 0x0200_0000 | 0x0400_0000 | 0x0800_0000 | 0x1000_0000 | 0x2000_0000 | 0x4000_0000;

// struct seccomp_data: nr, arch, instruction_pointer, args[6]
const OFF_NR: u32 = 0;
const OFF_ARCH: u32 = 4;
const OFF_ARG0: u32 = 16;
const OFF_ARG1: u32 = 24;

/// x32 system calls on x86_64 carry this bit: refused, as nothing of Phai uses them.
const X32_BIT: u32 = 0x4000_0000;
const AF_UNIX: u32 = 1;
const AF_INET: u32 = 2;
const AF_INET6: u32 = 10;

/// The architecture the filter is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
}

impl Arch {
    /// The one this program is built for.
    pub fn this() -> Option<Arch> {
        if cfg!(target_arch = "x86_64") {
            Some(Arch::X86_64)
        } else if cfg!(target_arch = "aarch64") {
            Some(Arch::Aarch64)
        } else {
            None
        }
    }
    /// AUDIT_ARCH_* (audit.h): a call made as another architecture kills the process.
    fn audit(self) -> u32 {
        match self {
            Arch::X86_64 => 0xC000_003E,
            Arch::Aarch64 => 0xC000_00B7,
        }
    }
}

/// A system call, by its number on each architecture (the tables of arch/x86/entry/syscalls and
/// include/uapi/asm-generic/unistd.h).
#[derive(Debug, Clone, Copy)]
struct Call {
    x86_64: u32,
    aarch64: u32,
}

const fn call(x86_64: u32, aarch64: u32) -> Call {
    Call { x86_64, aarch64 }
}

/// What no walled process may do: the kernel's own state, other processes, mounts and
/// namespaces, keys, tracing and io_uring (a large surface Chrome refuses as well).
const ALWAYS_DENIED: &[Call] = &[
    call(101, 117), // ptrace
    call(310, 270), // process_vm_readv
    call(311, 271), // process_vm_writev
    call(246, 104), // kexec_load
    call(320, 294), // kexec_file_load
    call(175, 105), // init_module
    call(313, 273), // finit_module
    call(176, 106), // delete_module
    call(165, 40),  // mount
    call(166, 39),  // umount2
    call(155, 41),  // pivot_root
    call(161, 51),  // chroot
    call(167, 224), // swapon
    call(168, 225), // swapoff
    call(169, 142), // reboot
    call(321, 280), // bpf
    call(298, 241), // perf_event_open
    call(323, 282), // userfaultfd
    call(248, 217), // add_key
    call(249, 218), // request_key
    call(250, 219), // keyctl
    call(272, 97),  // unshare
    call(308, 268), // setns
    call(163, 89),  // acct
    call(164, 170), // settimeofday
    call(227, 112), // clock_settime
    call(159, 171), // adjtimex
    call(303, 264), // name_to_handle_at
    call(304, 265), // open_by_handle_at
    call(212, 18),  // lookup_dcookie
    call(179, 60),  // quotactl
    call(300, 262), // fanotify_init
    call(425, 425), // io_uring_setup
    call(426, 426), // io_uring_enter
    call(427, 427), // io_uring_register
    call(428, 428), // open_tree
    call(429, 429), // move_mount
    call(430, 430), // fsopen
    call(431, 431), // fsconfig
    call(432, 432), // fsmount
    call(433, 433), // fspick
    call(442, 442), // mount_setattr
    // Fable's review F-13: another process's files and memory, the kernel's log
    call(438, 438), // pidfd_getfd
    call(312, 272), // kcmp
    call(440, 440), // process_madvise
    call(103, 116), // syslog
];

/// clone3 passes its flags in memory, out of a filter's reach: answered ENOSYS, so the C library
/// falls back to clone, whose flags are read.
const CLONE3: Call = call(435, 435);
const CLONE: Call = call(56, 220);

/// Starting a program (a site's process never starts one).
const EXEC: &[Call] = &[call(59, 221), call(322, 281)]; // execve, execveat
const SOCKET: Call = call(41, 198);
/// Requests that type at a terminal, or change what the console's keys and screen do, for whoever reads there next: a walled program
/// started in a person's terminal would otherwise give the shell outside its commands (TIOCSTI, TIOCLINUX).
const IOCTL: Call = call(16, 29);
const TYPES_FOR_ANOTHER: [u32; 2] = [0x5412, 0x541C];

/// What the filter refuses beyond [`ALWAYS_DENIED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Deny {
    /// execve and execveat.
    pub programs: bool,
    /// Internet sockets (AF_INET, AF_INET6); local ones (AF_UNIX) stay, for the process's own
    /// channel to its parent. Every other family is refused either way.
    pub network: bool,
}

enum To {
    Next,
    Deny,
    Allow,
    NoSys,
    /// Over this many instructions after the next.
    Over(u8),
}

/// The filter for `arch`: every call is checked against the list, top to bottom.
pub fn program(arch: Arch, deny: Deny) -> Vec<Insn> {
    let nr = |c: &Call| match arch {
        Arch::X86_64 => c.x86_64,
        Arch::Aarch64 => c.aarch64,
    };
    // (code, k, jump if true, jump if false), resolved below
    let mut p: Vec<(u16, u32, To, To)> = vec![
        (LD_ABS, OFF_ARCH, To::Next, To::Next),
        (JEQ, arch.audit(), To::Next, To::Next),
    ];
    // a wrong architecture: killed (index 2 is that return; the JEQ above jumps over it)
    p.push((RET, RET_KILL_PROCESS, To::Next, To::Next));
    p.push((LD_ABS, OFF_NR, To::Next, To::Next));
    if arch == Arch::X86_64 {
        p.push((JGE, X32_BIT, To::Deny, To::Next));
    }
    let mut list: Vec<u32> = ALWAYS_DENIED.iter().map(nr).collect();
    if deny.programs {
        list.extend(EXEC.iter().map(nr));
    }
    for n in list {
        p.push((JEQ, n, To::Deny, To::Next));
    }
    p.push((JEQ, nr(&CLONE3), To::NoSys, To::Next));
    // clone making a namespace: refused; any other clone (a thread, a child) allowed
    p.push((JEQ, nr(&CLONE), To::Next, To::Over(2)));
    p.push((LD_ABS, OFF_ARG0, To::Next, To::Next));
    p.push((JSET, CLONE_NEW_ANY, To::Deny, To::Allow));
    // the kernel reads a request's low 32 bits alone (ioctl(2) takes an unsigned int), as this does
    p.push((JEQ, nr(&IOCTL), To::Next, To::Over(3)));
    p.push((LD_ABS, OFF_ARG1, To::Next, To::Next));
    p.push((JEQ, TYPES_FOR_ANOTHER[0], To::Deny, To::Next));
    p.push((JEQ, TYPES_FOR_ANOTHER[1], To::Deny, To::Allow));
    p.push((JEQ, nr(&SOCKET), To::Next, To::Allow));
    p.push((LD_ABS, OFF_ARG0, To::Next, To::Next));
    // local sockets only: not AF_INET(6) alone but every other family too - AF_NETLINK
    // (the machine's routes and devices), AF_PACKET, AF_VSOCK, Bluetooth... (the audit of
    // 2026-12-10, MEDIUM-10). With the network allowed, the internet's two families as well and
    // still none of the others: they reach the kernel, not the network (PHAI-BOX-01)
    if deny.network {
        p.push((JEQ, AF_UNIX, To::Allow, To::Deny));
    } else {
        p.push((JEQ, AF_UNIX, To::Allow, To::Next));
        p.push((JEQ, AF_INET, To::Allow, To::Next));
        p.push((JEQ, AF_INET6, To::Allow, To::Deny));
    }
    p.push((RET, RET_ALLOW, To::Next, To::Next));
    p.push((RET, RET_ERRNO | EPERM, To::Next, To::Next));
    p.push((RET, RET_ERRNO | ENOSYS, To::Next, To::Next));
    let (allow, deny_at, nosys) = (p.len() - 3, p.len() - 2, p.len() - 1);
    let mut out: Vec<Insn> = p
        .iter()
        .enumerate()
        .map(|(i, (code, k, t, f))| {
            let rel = |to: &To| match to {
                To::Next => 0,
                To::Deny => (deny_at - i - 1) as u8,
                To::Allow => (allow - i - 1) as u8,
                To::NoSys => (nosys - i - 1) as u8,
                To::Over(n) => *n,
            };
            Insn { code: *code, jt: rel(t), jf: rel(f), k: *k }
        })
        .collect();
    // the architecture check: equal goes over the kill
    out[1].jt = 1;
    out
}

/// What [`program`] decides for one call, run as the kernel runs it (for the tests).
pub fn run(prog: &[Insn], arch_audit: u32, nr: u32, arg0: u32) -> u32 {
    run_with(prog, arch_audit, nr, [arg0, 0])
}

/// As [`run`], with the call's first two arguments.
pub fn run_with(prog: &[Insn], arch_audit: u32, nr: u32, args: [u32; 2]) -> u32 {
    let (mut a, mut pc) = (0u32, 0usize);
    loop {
        let i = prog[pc];
        match i.code {
            LD_ABS => {
                a = match i.k {
                    OFF_NR => nr,
                    OFF_ARCH => arch_audit,
                    OFF_ARG0 => args[0],
                    OFF_ARG1 => args[1],
                    _ => 0,
                };
                pc += 1;
            }
            JEQ => pc += 1 + if a == i.k { i.jt } else { i.jf } as usize,
            JGE => pc += 1 + if a >= i.k { i.jt } else { i.jf } as usize,
            JSET => pc += 1 + if a & i.k != 0 { i.jt } else { i.jf } as usize,
            RET => return i.k,
            _ => return RET_KILL_PROCESS,
        }
    }
}

/// Puts the filter on this process (and all it starts); no way back. NO_NEW_PRIVS must be set.
#[cfg(target_os = "linux")]
pub fn install(prog: &[Insn]) -> Result<(), String> {
    #[repr(C)]
    struct Fprog {
        len: u16,
        filter: *const Insn,
    }
    extern "C" {
        fn prctl(option: i32, ...) -> i32;
    }
    const PR_SET_SECCOMP: i32 = 22;
    const SECCOMP_MODE_FILTER: std::ffi::c_ulong = 2;
    let f = Fprog { len: prog.len() as u16, filter: prog.as_ptr() };
    // SAFETY: a valid sock_fprog over a live program; the kernel copies it
    let rc = unsafe { prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &f as *const Fprog) };
    if rc != 0 {
        return Err(format!("seccomp: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: u32 = 0xC000_003E;
    const A: u32 = 0xC000_00B7;

    #[test]
    fn namespaces_by_clone_and_the_rest_of_the_review() {
        // Fable's review F-13
        for (arch, audit, clone, clone3, kcmp) in [(Arch::X86_64, X, 56, 435, 312), (Arch::Aarch64, A, 220, 435, 272)] {
            let p = program(arch, Deny { programs: true, network: false });
            assert_eq!(run(&p, audit, clone, 0x0001_0f00), RET_ALLOW, "a thread");
            assert_eq!(run(&p, audit, clone, 0x0000_0011), RET_ALLOW, "fork as clone(SIGCHLD)");
            assert_eq!(run(&p, audit, clone, 0x1000_0011), RET_ERRNO | EPERM, "CLONE_NEWUSER");
            assert_eq!(run(&p, audit, clone, 0x4000_0011), RET_ERRNO | EPERM, "CLONE_NEWNET");
            assert_eq!(run(&p, audit, clone3, 0), RET_ERRNO | ENOSYS, "clone3: the library falls back to clone");
            assert_eq!(run(&p, audit, kcmp, 0), RET_ERRNO | EPERM, "kcmp");
            assert_eq!(run(&p, audit, 438, 0), RET_ERRNO | EPERM, "pidfd_getfd");
            assert_eq!(run(&p, audit, 440, 0), RET_ERRNO | EPERM, "process_madvise");
            // the socket rules still hold after the clone check
            assert_eq!(run(&p, audit, if arch == Arch::X86_64 { 41 } else { 198 }, 2), RET_ALLOW, "AF_INET with the network");
            assert_eq!(run(&p, audit, if arch == Arch::X86_64 { 41 } else { 198 }, 16), RET_ERRNO | EPERM, "AF_NETLINK");
        }
    }

    #[test]
    fn what_is_refused_and_what_is_not() {
        let p = program(Arch::X86_64, Deny { programs: true, network: true });
        let denied = RET_ERRNO | EPERM;
        assert_eq!(run(&p, X, 101, 0), denied, "ptrace");
        assert_eq!(run(&p, X, 165, 0), denied, "mount");
        assert_eq!(run(&p, X, 59, 0), denied, "execve");
        assert_eq!(run(&p, X, 425, 0), denied, "io_uring_setup");
        assert_eq!(run(&p, X, 41, AF_INET), denied, "an internet socket");
        assert_eq!(run(&p, X, 41, AF_INET6), denied);
        assert_eq!(run(&p, X, 41, 1), RET_ALLOW, "a local (AF_UNIX) socket stays");
        for (family, name) in [(16, "AF_NETLINK"), (17, "AF_PACKET"), (40, "AF_VSOCK"), (31, "AF_BLUETOOTH"), (38, "AF_ALG"), (0, "AF_UNSPEC"), (0xFFFF_FFFF, "a number no family has")] {
            assert_eq!(run(&p, X, 41, family), denied, "{name}");
        }
        assert_eq!(run(&p, X, 0, 0), RET_ALLOW, "read");
        assert_eq!(run(&p, X, 1, 0), RET_ALLOW, "write");
        assert_eq!(run(&p, X, X32_BIT | 1, 0), denied, "x32 calls");
        assert_eq!(run(&p, A, 0, 0), RET_KILL_PROCESS, "another architecture");
    }

    #[test]
    fn without_the_options_programs_and_sockets_stay() {
        let p = program(Arch::X86_64, Deny::default());
        assert_eq!(run(&p, X, 59, 0), RET_ALLOW);
        assert_eq!(run(&p, X, 41, AF_INET), RET_ALLOW);
        assert_eq!(run(&p, X, 41, AF_INET6), RET_ALLOW);
        assert_eq!(run(&p, X, 41, AF_UNIX), RET_ALLOW);
        assert_eq!(run(&p, X, 101, 0), RET_ERRNO | EPERM);
        assert_eq!(run(&p, X, 0, AF_INET), RET_ALLOW, "read's first argument is not a family");
    }

    /// PHAI-BOX-01: the network allowed is the internet's two families, not the kernel's others.
    #[test]
    fn with_the_network_no_other_family() {
        for (arch, audit, socket) in [(Arch::X86_64, X, 41), (Arch::Aarch64, A, 198)] {
            let p = program(arch, Deny { programs: true, network: false });
            for (family, name) in [(16, "AF_NETLINK"), (17, "AF_PACKET"), (40, "AF_VSOCK"), (31, "AF_BLUETOOTH"), (38, "AF_ALG"), (0, "AF_UNSPEC"), (0xFFFF_FFFF, "a number no family has")] {
                assert_eq!(run(&p, audit, socket, family), RET_ERRNO | EPERM, "{name}");
            }
            assert!(p.len() < 255, "every jump fits in a byte");
        }
    }

    #[test]
    fn nothing_typed_for_another() {
        for (arch, audit, ioctl) in [(Arch::X86_64, X, 16), (Arch::Aarch64, A, 29)] {
            let p = program(arch, Deny::default());
            for req in TYPES_FOR_ANOTHER {
                assert_eq!(run_with(&p, audit, ioctl, [0, req]), RET_ERRNO | EPERM, "{req:#x}");
            }
            assert_eq!(run_with(&p, audit, ioctl, [0, 0x5413]), RET_ALLOW, "TIOCGWINSZ");
            assert_eq!(run_with(&p, audit, ioctl + 1, [0, 0x5412]), RET_ALLOW, "another call with the same number in it");
        }
    }

    #[test]
    fn aarch64_has_its_own_numbers() {
        let p = program(Arch::Aarch64, Deny { programs: true, network: true });
        assert_eq!(run(&p, A, 117, 0), RET_ERRNO | EPERM, "ptrace");
        assert_eq!(run(&p, A, 221, 0), RET_ERRNO | EPERM, "execve");
        assert_eq!(run(&p, A, 198, AF_INET), RET_ERRNO | EPERM, "socket");
        assert_eq!(run(&p, A, 198, 16), RET_ERRNO | EPERM, "AF_NETLINK");
        assert_eq!(run(&p, A, 198, AF_UNIX), RET_ALLOW, "AF_UNIX");
        assert_eq!(run(&p, A, 63, 0), RET_ALLOW, "read is 63 there");
        assert!(p.len() < 255, "every jump fits in a byte");
    }

    /// On the machine itself (Alpine-Phai): with the network allowed, the filter refuses netlink and
    /// still lets a name be looked up (musl's getaddrinfo needs no netlink) and a local socket open.
    /// The filter goes on one thread only (prctl without TSYNC), so the other tests are not walled.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_network_still_finds_names_without_netlink() {
        std::thread::spawn(|| {
            extern "C" {
                fn prctl(option: i32, ...) -> i32;
                fn socket(domain: i32, ty: i32, proto: i32) -> i32;
                fn close(fd: i32) -> i32;
            }
            const PR_SET_NO_NEW_PRIVS: i32 = 38;
            let Some(arch) = Arch::this() else { return };
            // SAFETY: plain calls with constant arguments; the descriptors are closed at once
            unsafe { assert_eq!(prctl(PR_SET_NO_NEW_PRIVS, 1usize, 0usize, 0usize, 0usize), 0) };
            install(&program(arch, Deny { programs: true, network: false })).unwrap();
            let netlink = unsafe { socket(16, 2, 0) };
            assert!(netlink < 0, "netlink is refused");
            assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(1), "EPERM");
            use std::net::ToSocketAddrs;
            let found: Vec<_> = ("localhost", 80).to_socket_addrs().expect("getaddrinfo works").collect();
            assert!(!found.is_empty());
            let udp = std::net::UdpSocket::bind("127.0.0.1:0").expect("AF_INET is allowed");
            drop(udp);
            // SAFETY: plain calls with constant arguments; the descriptor is closed at once
            let fd = unsafe { socket(1, 1, 0) };
            assert!(fd >= 0, "AF_UNIX is allowed");
            // SAFETY: fd came from socket above and is closed once
            unsafe { close(fd) };
        })
        .join()
        .unwrap();
    }
}
