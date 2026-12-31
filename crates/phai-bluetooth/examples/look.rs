//! Devices looked for with the kernel's control socket alone, the classic ones by default: `look [MASK] [SECONDS]`
//! (1 classic, 6 Low Energy, 7 both). Each answer in one line; the service's own scanning must be off.
#[cfg(target_os = "linux")]
fn main() {
    use std::os::raw::{c_int, c_void};
    extern "C" {
        fn socket(d: c_int, t: c_int, p: c_int) -> c_int;
        fn bind(fd: c_int, a: *const c_void, n: u32) -> c_int;
        fn read(fd: c_int, b: *mut c_void, n: usize) -> isize;
        fn write(fd: c_int, b: *const c_void, n: usize) -> isize;
        fn poll(p: *mut c_void, n: u64, ms: c_int) -> c_int;
    }
    let a: Vec<u64> = std::env::args().skip(1).filter_map(|x| x.parse().ok()).collect();
    let (mask, secs) = (*a.first().unwrap_or(&1) as u8, *a.get(1).unwrap_or(&20));
    // AF_BLUETOOTH, raw, HCI; bound to no controller, the control channel
    let fd = unsafe { socket(31, 3, 1) };
    let to: [u16; 3] = [31, 0xffff, 3];
    assert_eq!(unsafe { bind(fd, to.as_ptr().cast(), 6) }, 0, "{}", std::io::Error::last_os_error());
    let start = || {
        let p = [0x23u8, 0, 0, 0, 1, 0, mask];
        unsafe { write(fd, p.as_ptr().cast(), 7) }
    };
    let began = std::time::Instant::now();
    start();
    while began.elapsed().as_secs() < secs {
        let mut p: u64 = fd as u32 as u64 | 1 << 32;
        if unsafe { poll((&mut p as *mut u64).cast(), 1, 500) } <= 0 {
            continue;
        }
        let mut b = [0u8; 2048];
        let n = unsafe { read(fd, b.as_mut_ptr().cast(), b.len()) }.max(0) as usize;
        let (code, body) = (u16::from_le_bytes([b[0], b[1]]), &b[6.min(n)..n]);
        let t = began.elapsed().as_millis();
        match code {
            0x12 => {
                let mac: Vec<String> = body[..6].iter().rev().map(|x| format!("{x:02X}")).collect();
                println!("{t:6} found {} type {} rssi {} flags {:x} {:02x?}", mac.join(":"), body[6], body[7] as i8, body[8], &body[14..]);
            }
            0x13 => {
                println!("{t:6} discovering {body:?}");
                if body[1] == 0 {
                    // an older end still on its way is let past
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    start();
                }
            }
            // new keys: never shown
            0x18 if body.len() >= 14 => {
                let mac = |b: &[u8]| b.iter().rev().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(":");
                println!("{t:6} {} says it is {} type {} (key kept: {})", mac(&body[1..7]), mac(&body[7..13]), body[13], body[0]);
            }
            0x09 | 0x0a | 0x18 | 0x19 => println!("{t:6} event {code:#x} (a key)"),
            _ => println!("{t:6} event {code:#x} {body:02x?}"),
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {}
