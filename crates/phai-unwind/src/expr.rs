//! DWARF expressions (DWARF 5, 2.5.1) as far as a frame's rules may use them (6.4.2: no address of the frame itself, no calls, no pieces).
use crate::table::{Mem, Reader, Wrong, REGS};

/// No expression of a compiler's comes near these; a wrong one ends here.
const DEEP: usize = 64;
const STEPS: usize = 4096;

/// What `code` (its address, its length) says, begun with `first` on the stack where the rule gives one.
/// `load` reads `size` bytes of the running program's memory.
pub fn work(code: (usize, usize), regs: &[u64; REGS], first: Option<u64>, mem: &dyn Mem, load: &dyn Fn(usize, usize) -> Option<u64>) -> Result<u64, Wrong> {
    let bytes = mem.piece(code.0).and_then(|b| b.get(..code.1)).ok_or(Wrong::Bad)?;
    let mut r = Reader::new(bytes, code.0);
    let mut s = [0u64; DEEP];
    let mut n = 0;
    macro_rules! push {
        ($v:expr) => {{
            let v = $v;
            *s.get_mut(n).ok_or(Wrong::Bad)? = v;
            n += 1;
        }};
    }
    macro_rules! pop {
        () => {{
            n = n.checked_sub(1).ok_or(Wrong::Bad)?;
            *s.get(n).ok_or(Wrong::Bad)?
        }};
    }
    macro_rules! two {
        ($f:expr) => {{
            let b = pop!();
            let a = pop!();
            push!($f(a, b));
        }};
    }
    if let Some(v) = first {
        push!(v);
    }
    let reg = |i: u64| usize::try_from(i).ok().and_then(|i| regs.get(i)).copied().ok_or(Wrong::Bad);
    for _ in 0..STEPS {
        if r.is_empty() {
            return Ok(pop!());
        }
        let op = r.u8()?;
        match op {
            0x03 | 0x0e | 0x0f => push!(r.u64()?),
            0x06 => {
                let at = pop!() as usize;
                push!(load(at, 8).ok_or(Wrong::Bad)?);
            }
            0x08 => push!(u64::from(r.u8()?)),
            0x09 => push!(r.u8()? as i8 as i64 as u64),
            0x0a => push!(u64::from(r.u16()?)),
            0x0b => push!(r.u16()? as i16 as i64 as u64),
            0x0c => push!(u64::from(r.u32()?)),
            0x0d => push!(r.u32()? as i32 as i64 as u64),
            0x10 => push!(r.uleb()?),
            0x11 => push!(r.sleb()? as u64),
            0x12 | 0x14 | 0x15 => {
                let back = match op {
                    0x12 => 0,
                    0x14 => 1,
                    _ => usize::from(r.u8()?),
                };
                let i = n.checked_sub(back + 1).ok_or(Wrong::Bad)?;
                push!(*s.get(i).ok_or(Wrong::Bad)?);
            }
            0x13 => {
                let _ = pop!();
            }
            0x16 => {
                let (b, a) = (pop!(), pop!());
                push!(b);
                push!(a);
            }
            0x17 => {
                let (c, b, a) = (pop!(), pop!(), pop!());
                push!(c);
                push!(a);
                push!(b);
            }
            0x19 => {
                let v = pop!() as i64;
                push!(v.unsigned_abs());
            }
            0x1a => two!(|a, b| a & b),
            0x1b => {
                let (b, a) = (pop!() as i64, pop!() as i64);
                push!(if b == 0 { return Err(Wrong::Bad) } else { a.wrapping_div(b) as u64 });
            }
            0x1c => two!(u64::wrapping_sub),
            0x1d => {
                let (b, a) = (pop!(), pop!());
                push!(a.checked_rem(b).ok_or(Wrong::Bad)?);
            }
            0x1e => two!(u64::wrapping_mul),
            0x1f => {
                let v = pop!();
                push!(v.wrapping_neg());
            }
            0x20 => {
                let v = pop!();
                push!(!v);
            }
            0x21 => two!(|a, b| a | b),
            0x22 => two!(u64::wrapping_add),
            0x23 => {
                let more = r.uleb()?;
                let v = pop!();
                push!(v.wrapping_add(more));
            }
            0x24 => two!(|a: u64, b: u64| if b < 64 { a << b } else { 0 }),
            0x25 => two!(|a: u64, b: u64| if b < 64 { a >> b } else { 0 }),
            0x26 => two!(|a: u64, b: u64| ((a as i64) >> b.min(63)) as u64),
            0x27 => two!(|a, b| a ^ b),
            0x28 | 0x2f => {
                let far = r.u16()? as i16 as isize;
                if op == 0x2f || pop!() != 0 {
                    let to = (r.here() - code.0).checked_add_signed(far).ok_or(Wrong::Bad)?;
                    r = Reader::new(bytes.get(to..).ok_or(Wrong::Bad)?, code.0 + to);
                }
            }
            0x29 => two!(|a: u64, b: u64| u64::from(a == b)),
            0x2a => two!(|a: u64, b: u64| u64::from(a as i64 >= b as i64)),
            0x2b => two!(|a: u64, b: u64| u64::from(a as i64 > b as i64)),
            0x2c => two!(|a: u64, b: u64| u64::from(a as i64 <= b as i64)),
            0x2d => two!(|a: u64, b: u64| u64::from((a as i64) < b as i64)),
            0x2e => two!(|a: u64, b: u64| u64::from(a != b)),
            0x30..=0x4f => push!(u64::from(op - 0x30)),
            0x70..=0x8f => push!(reg(u64::from(op - 0x70))?.wrapping_add(r.sleb()? as u64)),
            0x92 => {
                let i = r.uleb()?;
                push!(reg(i)?.wrapping_add(r.sleb()? as u64));
            }
            0x94 => {
                let size = usize::from(r.u8()?);
                if !matches!(size, 1 | 2 | 4 | 8) {
                    return Err(Wrong::Bad);
                }
                let at = pop!() as usize;
                push!(load(at, size).ok_or(Wrong::Bad)?);
            }
            0x96 => {}
            _ => return Err(Wrong::Bad),
        }
    }
    Err(Wrong::Bad)
}
