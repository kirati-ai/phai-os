//! `notify [--tree] FOLDER`, smb-test.sh's client side of CHANGE_NOTIFY (Linux only): waits once,
//! through cifs's CIFS_IOC_NOTIFY_INFO (the kernel's fs/smb/client/cifs_ioctl.h: _IOWR(0xCF, 11,
//! struct smb3_notify_info { u32 filter; bool tree; u32 len; u8 data[] } packed), for a name
//! made, removed or renamed in FOLDER (with --tree, anywhere under it) on an SMB share; prints what the server answered
//! (FILE_NOTIFY_INFORMATION, MS-FSCC 2.7.1), one line a change.

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("notify: Linux's cifs only");
}

#[cfg(target_os = "linux")]
fn main() {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn ioctl(fd: i32, req: u64, ...) -> i32;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tree = args.iter().any(|a| a == "--tree");
    let dir = args.iter().find(|a| *a != "--tree").expect("notify [--tree] FOLDER");
    let f = std::fs::File::open(&dir).expect("open the folder");
    let len: u32 = 4096;
    let mut b = vec![0u8; 9 + len as usize];
    b[..4].copy_from_slice(&3u32.to_le_bytes()); // FILE_NAME | DIR_NAME
    b[4] = tree as u8;
    b[5..9].copy_from_slice(&len.to_le_bytes());
    let req: u64 = (3 << 30) | (9 << 16) | (0xCF << 8) | 11;
    // SAFETY: a buffer as long as the length it says
    let r = unsafe { ioctl(f.as_raw_fd(), req, b.as_mut_ptr()) };
    if r != 0 {
        eprintln!("notify: {}", std::io::Error::last_os_error());
        std::process::exit(1);
    }
    let n = u32::from_le_bytes(b[5..9].try_into().unwrap()) as usize;
    let d = &b[9..9 + n.min(len as usize)];
    let mut at = 0;
    loop {
        let next = u32::from_le_bytes(d[at..at + 4].try_into().unwrap()) as usize;
        let action = u32::from_le_bytes(d[at + 4..at + 8].try_into().unwrap());
        let nl = u32::from_le_bytes(d[at + 8..at + 12].try_into().unwrap()) as usize;
        let name: Vec<u16> = d[at + 12..at + 12 + nl].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        println!("action {action}: {}", String::from_utf16_lossy(&name));
        if next == 0 {
            break;
        }
        at += next;
    }
}
