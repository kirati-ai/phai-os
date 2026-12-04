//! The kernel's clock on Linux: stepped with `clock_settime`, slewed through the kernel's
//! phase-locked loop with `adjtimex` (adjtimex(2); the kernel model of RFC 1589, which RFC 5905
//! A.5.5.6 hands the discipline to when the kernel has it).

use std::io;

/// struct timex of linux/timex.h on 64-bit Linux (x86_64, aarch64): `long` is 64 bits.
#[repr(C)]
#[derive(Default)]
struct Timex {
    modes: u32,
    offset: i64,
    freq: i64,
    maxerror: i64,
    esterror: i64,
    status: i32,
    constant: i64,
    precision: i64,
    tolerance: i64,
    time_sec: i64,
    time_usec: i64,
    tick: i64,
    ppsfreq: i64,
    jitter: i64,
    shift: i32,
    stabil: i64,
    jitcnt: i64,
    calcnt: i64,
    errcnt: i64,
    stbcnt: i64,
    tai: i32,
    pad: [i32; 11],
}

#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

extern "C" {
    fn adjtimex(t: *mut Timex) -> i32;
    fn clock_gettime(clock: i32, t: *mut Timespec) -> i32;
    fn clock_settime(clock: i32, t: *const Timespec) -> i32;
}

const CLOCK_REALTIME: i32 = 0;
const ADJ_OFFSET: u32 = 0x0001;
const ADJ_MAXERROR: u32 = 0x0004;
const ADJ_ESTERROR: u32 = 0x0008;
const ADJ_STATUS: u32 = 0x0010;
const ADJ_TIMECONST: u32 = 0x0020;
const ADJ_NANO: u32 = 0x2000;
const STA_PLL: i32 = 0x0001;
const STA_UNSYNC: i32 = 0x0040;
const STA_NANO: i32 = 0x2000;

fn call(t: &mut Timex) -> io::Result<i32> {
    // SAFETY: `t` is a whole struct timex the kernel reads and writes for this call only.
    let r = unsafe { adjtimex(t) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(r)
}

/// Moves the clock by `offset` seconds at once (for an offset beyond STEPT, and at boot).
pub fn step(offset: f64) -> io::Result<()> {
    let mut now = Timespec { sec: 0, nsec: 0 };
    // SAFETY: the kernel writes one struct timespec into `now`.
    if unsafe { clock_gettime(CLOCK_REALTIME, &mut now) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let total = now.sec as i128 * 1_000_000_000 + now.nsec as i128 + (offset * 1e9) as i128;
    let t = Timespec { sec: total.div_euclid(1_000_000_000) as i64, nsec: total.rem_euclid(1_000_000_000) as i64 };
    // SAFETY: the kernel reads one struct timespec from `t`.
    if unsafe { clock_settime(CLOCK_REALTIME, &t) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Hands `offset` to the kernel's PLL (nanosecond mode), which turns it into a slew and learns
/// the frequency error from the offsets that follow. `poll` is the poll exponent (log2 s): the
/// loop's time constant follows it, as A.5.5.6 does. `error` is the estimated error (s), which
/// the kernel shows to `adjtimex` readers; clearing STA_UNSYNC also lets the kernel write the
/// time to the RTC every 11 minutes.
pub fn slew(offset: f64, poll: i8, error: f64) -> io::Result<()> {
    let mut t = Timex {
        modes: ADJ_OFFSET | ADJ_STATUS | ADJ_NANO | ADJ_TIMECONST | ADJ_MAXERROR | ADJ_ESTERROR,
        offset: (offset.clamp(-0.5, 0.5) * 1e9) as i64,
        status: STA_PLL | STA_NANO,
        constant: (poll as i64 - 4).max(0),
        maxerror: (error * 1e6) as i64,
        esterror: (error * 1e6) as i64,
        ..Timex::default()
    };
    call(&mut t).map(|_| ())
}

/// Tells the kernel the clock is no longer kept (when phai-ntp stops): the PLL off, unsynchronized.
pub fn release() -> io::Result<()> {
    let mut t = Timex { modes: ADJ_STATUS, status: STA_UNSYNC, ..Timex::default() };
    call(&mut t).map(|_| ())
}

/// The kernel's view: (frequency error in PPM, estimated error in s, synchronized).
pub fn state() -> io::Result<(f64, f64, bool)> {
    let mut t = Timex::default();
    call(&mut t)?;
    Ok((t.freq as f64 / 65536.0, t.esterror as f64 / 1e6, t.status & STA_UNSYNC == 0))
}

#[cfg(test)]
mod tests {
    #[test]
    fn timex_is_the_kernels_size() {
        // linux/timex.h on 64-bit: 208 bytes (the 11 ints of padding included).
        assert_eq!(std::mem::size_of::<super::Timex>(), 208);
    }
}
