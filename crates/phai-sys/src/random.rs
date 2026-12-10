//! Random bytes from the kernel, for keys, PINs, salts, session tokens and query ids.
//!
//! On Linux getrandom(2): it needs no file descriptor (a process that has used up its descriptors
//! still gets random bytes) and no /dev (it works before devtmpfs is mounted), and at boot it
//! waits until the kernel's pool is ready. A kernel without the call (ENOSYS, before 3.17) is
//! read through /dev/urandom. On Windows (the tests) RtlGenRandom.
//!
//! What if there is no source at all? [`fill`] says so with an error and [`bytes`] stops the
//! program: neither ever hands back zeros or any other predictable bytes in their place
//! (the security audit of 2026-12-10, CRITICAL-01: phaid's own `random()` returned `[0; N]` when
//! /dev/urandom could not be opened, so a CA key, the PIN or a session could have been all zeros).

use std::io;

/// Fills `b` with random bytes from the kernel, or says why it cannot.
pub fn fill(b: &mut [u8]) -> io::Result<()> {
    fill_with(b, os_fill)
}

/// `N` random bytes. Stops the program when the kernel cannot give them: a key, a PIN or a token
/// made without them would be guessable, which is worse than not running.
pub fn bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    if let Err(e) = fill(&mut b) {
        panic!("no random bytes from the kernel ({e}): refusing to go on with predictable ones");
    }
    b
}

/// One answer of a source: `Ok(n)` bytes written at the start of the buffer (at most its
/// length), or an error. `Interrupted` is asked again; any other error ends [`fill_with`].
type Source = fn(&mut [u8]) -> io::Result<usize>;

/// The loop around a source: partial answers continued, interruptions asked again, a source that
/// answers 0 bytes or more than asked treated as broken. Separate from the system so each way
/// it can go is tested on any machine.
fn fill_with(b: &mut [u8], source: Source) -> io::Result<()> {
    let mut got = 0;
    // a source that keeps answering 0 would loop forever: a few tries, then an error
    let mut empty = 0;
    while got < b.len() {
        match source(&mut b[got..]) {
            Ok(0) => {
                empty += 1;
                if empty > 3 {
                    return Err(io::Error::other("the random source gave no bytes"));
                }
            }
            Ok(n) if n <= b.len() - got => got += n,
            Ok(_) => return Err(io::Error::other("the random source answered more than asked")),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn os_fill(b: &mut [u8]) -> io::Result<usize> {
    extern "C" {
        fn getrandom(buf: *mut u8, len: usize, flags: u32) -> isize;
    }
    // SAFETY: getrandom writes at most `b.len()` bytes into `b`, which is ours and that long.
    let r = unsafe { getrandom(b.as_mut_ptr(), b.len(), 0) };
    if r >= 0 {
        return Ok(r as usize);
    }
    let e = io::Error::last_os_error();
    const ENOSYS: i32 = 38;
    if e.raw_os_error() == Some(ENOSYS) {
        // a kernel older than 3.17: the device file, read whole
        use std::io::Read;
        std::fs::File::open("/dev/urandom")?.read_exact(b)?;
        return Ok(b.len());
    }
    Err(e)
}

#[cfg(windows)]
fn os_fill(b: &mut [u8]) -> io::Result<usize> {
    #[link(name = "advapi32")]
    extern "system" {
        #[link_name = "SystemFunction036"]
        fn rtl_gen_random(buf: *mut u8, len: u32) -> u8;
    }
    let n = b.len().min(1 << 20);
    // SAFETY: the function writes exactly `n` bytes into `b`, which is at least that long.
    if unsafe { rtl_gen_random(b.as_mut_ptr(), n as u32) } == 0 {
        return Err(io::Error::other("RtlGenRandom failed"));
    }
    Ok(n)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn os_fill(b: &mut [u8]) -> io::Result<usize> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(b)?;
    Ok(b.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_gives_bytes_that_differ() {
        let (a, b): ([u8; 32], [u8; 32]) = (bytes(), bytes());
        assert_ne!(a, [0; 32]);
        assert_ne!(a, b);
        // more than one call's worth on any system, and an empty ask
        let mut big = vec![0u8; 3 << 20];
        fill(&mut big).unwrap();
        assert!(big[(3 << 20) - 64..].iter().any(|&x| x != 0), "the end of a long ask is filled too");
        fill(&mut []).unwrap();
    }

    #[test]
    fn a_source_that_fails_is_an_error_never_zeros() {
        let mut b = [0u8; 16];
        let e = fill_with(&mut b, |_| Err(io::Error::from_raw_os_error(24))).unwrap_err(); // EMFILE
        assert_eq!(e.raw_os_error(), Some(24));
        assert!(fill_with(&mut b, |_| Ok(0)).is_err(), "a source that gives nothing");
        assert!(fill_with(&mut b, |x| Ok(x.len() + 1)).is_err(), "a source that answers more than asked");
    }

    #[test]
    fn partial_answers_and_interruptions_are_continued() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let mut b = [0u8; 10];
        // 3 bytes at a time, interrupted every other call
        fill_with(&mut b, |x| {
            let c = CALLS.fetch_add(1, Ordering::Relaxed);
            if c % 2 == 1 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let n = x.len().min(3);
            x[..n].fill(0xAB);
            Ok(n)
        })
        .unwrap();
        assert_eq!(b, [0xAB; 10]);
    }
}
