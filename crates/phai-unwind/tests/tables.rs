//! The reader against tables written by hand from the standards' own text, tables cut short and changed, and expressions one by one.
use phai_unwind::expr::work;
use phai_unwind::frame::{cfa, up, Regs, Stack};
use phai_unwind::table::{find, Cfa, Entry, Mem, Reader, Rule, Wrong, REGS};

struct Bytes(usize, Vec<u8>);
impl Mem for Bytes {
    fn piece(&self, at: usize) -> Option<&[u8]> {
        self.1.get(at.checked_sub(self.0)?..).filter(|b| !b.is_empty())
    }
}
struct Words(usize, Vec<u64>);
impl Stack for Words {
    fn load(&self, at: usize, size: usize) -> Option<u64> {
        let far = at.checked_sub(self.0)?;
        let bytes: Vec<u8> = self.1.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut v = [0; 8];
        v[..size].copy_from_slice(bytes.get(far..far + size)?);
        Some(u64::from_le_bytes(v))
    }
}

const BASE: usize = 0x40_0000;
const CODE: usize = 0x41_0000;

/// `.eh_frame_hdr` and `.eh_frame` of functions one after another, each `len` long, with these instructions; `table`: sorted table or none.
fn tables(funcs: &[(usize, Vec<u8>)], signal: bool, table: bool) -> Bytes {
    let head = if table { 12 + funcs.len() * 8 } else { 8 };
    let mut f: Vec<u8> = vec![0; head];
    let put = |f: &mut Vec<u8>, mut body: Vec<u8>| {
        while body.len() % 4 != 0 {
            body.push(0);
        }
        f.extend((body.len() as u32).to_le_bytes());
        f.extend(body);
    };
    let cie = f.len();
    let mut body = vec![0, 0, 0, 0, 1];
    body.extend(if signal { b"zRSL\0".as_slice() } else { b"zRL\0" });
    body.extend([1, 0x78, 16]); // code step 1, data step -8, return address 16
    body.extend([2, 0x1b, 0x1b]); // both pc-relative, 4 bytes signed
    body.extend([0x0c, 7, 8, 0x80 | 16, 1]); // CFA = rsp + 8; return address at CFA - 8
    put(&mut f, body);
    let mut rows = Vec::new();
    let mut at = CODE;
    for (len, code) in funcs {
        let start = f.len();
        rows.push((at, start));
        let place = start + 4;
        let mut body = ((place - cie) as u32).to_le_bytes().to_vec();
        body.extend((at.wrapping_sub(BASE + place + 4) as u32).to_le_bytes());
        body.extend((*len as u32).to_le_bytes());
        body.push(4);
        body.extend(0u32.to_le_bytes()); // no LSDA
        body.extend(code);
        put(&mut f, body);
        at += len;
    }
    f.extend([0; 4]);
    f[0] = 1;
    f[1] = 0x1b;
    let far = ((head - 4) as u32).to_le_bytes();
    f[4..8].copy_from_slice(&far);
    if table {
        f[2] = 0x03;
        f[3] = 0x3b;
        f[8..12].copy_from_slice(&(funcs.len() as u32).to_le_bytes());
        for (i, (pc, e)) in rows.iter().enumerate() {
            f[12 + i * 8..16 + i * 8].copy_from_slice(&((pc - BASE) as u32).to_le_bytes());
            f[16 + i * 8..20 + i * 8].copy_from_slice(&(*e as u32).to_le_bytes());
        }
    } else {
        f[2] = 0xff;
        f[3] = 0xff;
    }
    Bytes(BASE, f)
}

/// push rbp; mov rbp, rsp; push rbx; ... leave; ret; and code after it with the frame again.
fn usual() -> Vec<u8> {
    vec![0x41, 0x0e, 16, 0x86, 2, 0x43, 0x0d, 6, 0x41, 0x83, 3, 0x0a, 0x02, 0x80, 0x0c, 7, 8, 0x41, 0x0b]
}

#[test]
fn finds_the_function_and_its_rules() {
    for table in [true, false] {
        let m = tables(&[(16, vec![]), (200, usual()), (1, vec![])], false, table);
        let at = |pc: usize| find(BASE, pc, &m);
        assert_eq!(at(CODE - 1), Err(Wrong::NotCovered));
        assert_eq!(at(CODE + 217), Err(Wrong::NotCovered));
        assert_eq!(at(CODE + 15).unwrap().start, CODE);
        assert_eq!(at(CODE + 216).unwrap().start, CODE + 216);
        let e = at(CODE + 16).unwrap();
        assert_eq!((e.start, e.end, e.lsda, e.personality, e.ra), (CODE + 16, CODE + 216, 0, 0, 16));
        let row = |far: usize| e.row(e.start + far, &m).unwrap();
        assert_eq!((row(0).cfa, row(0).regs[16], row(0).regs[6]), (Cfa::Reg(7, 8), Rule::At(-8), Rule::Same));
        assert_eq!((row(1).cfa, row(1).regs[6]), (Cfa::Reg(7, 16), Rule::At(-16)));
        assert_eq!((row(3).cfa, row(4).cfa), (Cfa::Reg(7, 16), Cfa::Reg(6, 16)));
        assert_eq!((row(4).regs[3], row(5).regs[3]), (Rule::Same, Rule::At(-24)));
        assert_eq!((row(132).cfa, row(133).cfa, row(134).cfa), (Cfa::Reg(6, 16), Cfa::Reg(7, 8), Cfa::Reg(6, 16)));
    }
}

#[test]
fn goes_up_and_stops() {
    let m = tables(&[(200, usual()), (16, vec![]), (16, vec![0x07, 16])], false, true);
    let stack = Words(0x7000, vec![0, 0, 0xbb, 0x7100, (CODE + 205) as u64, (CODE + 217) as u64]);
    let mut r = [0; REGS];
    (r[7], r[6], r[3], r[12]) = (0x7000, 0x7018, 1, 12);
    let now = Regs { r, ip: CODE + 100, exact: false };
    let e = find(BASE, now.place(), &m).unwrap();
    let row = e.row(now.place(), &m).unwrap();
    assert_eq!(cfa(&row, &now, &m, &stack), Ok(0x7028));
    let next = up(&e, &row, &now, &m, &stack).unwrap().unwrap();
    assert_eq!((next.ip, next.r[7], next.r[6], next.r[3], next.r[12]), (CODE + 205, 0x7028, 0x7100, 0xbb, 12));
    let e = find(BASE, next.place(), &m).unwrap();
    let last = up(&e, &e.row(next.place(), &m).unwrap(), &next, &m, &stack).unwrap().unwrap();
    assert_eq!((last.ip, last.r[7]), (CODE + 217, 0x7030));
    let e = find(BASE, last.place(), &m).unwrap();
    assert_eq!(up(&e, &e.row(last.place(), &m).unwrap(), &last, &m, &stack), Ok(None), "an undefined return address is the end");
    // a frame that lies below, or not on 8: a broken stack, not a walk for ever
    for rbp in [0x6fe8u64, 0x7019, 0, u64::MAX - 7] {
        let mut now = now;
        now.r[6] = rbp;
        let e = find(BASE, now.place(), &m).unwrap();
        assert_eq!(up(&e, &row, &now, &m, &stack), Err(Wrong::Bad), "{rbp:x}");
    }
}

/// A signal's frame: the registers lie where expressions say, and the stack may be another one.
#[test]
fn through_a_signal() {
    // CFA = *(rsp + 160); rip = *(rsp + 168), as a kernel's sigcontext has them
    let code = vec![0x0f, 4, 0x77, 0xa0, 1, 0x06, 0x10, 16, 3, 0x77, 0xa8, 1];
    let m = tables(&[(16, code), (16, vec![])], true, true);
    let mut w = vec![0; 32];
    w[20] = 0x5000;
    w[21] = (CODE + 16) as u64;
    let stack = Words(0x9000, w);
    let mut r = [0; REGS];
    r[7] = 0x9000;
    let now = Regs { r, ip: CODE + 1, exact: false };
    let e = find(BASE, now.place(), &m).unwrap();
    assert!(e.signal);
    let next = up(&e, &e.row(now.place(), &m).unwrap(), &now, &m, &stack).unwrap().unwrap();
    assert_eq!((next.ip, next.r[7], next.exact, next.place()), (CODE + 16, 0x5000, true, CODE + 16));
}

#[test]
fn numbers() {
    // DWARF 5, table 7.7 and 7.8: the examples of LEB128
    for (v, b) in [(2u64, vec![2]), (127, vec![0x7f]), (128, vec![0x80, 1]), (129, vec![0x81, 1]), (12857, vec![0xb9, 0x64]), (u64::MAX, vec![255, 255, 255, 255, 255, 255, 255, 255, 255, 1])] {
        assert_eq!(Reader::new(&b, 0).uleb(), Ok(v));
    }
    for (v, b) in [(2i64, vec![2]), (-2, vec![0x7e]), (127, vec![0xff, 0]), (-127, vec![0x81, 0x7f]), (128, vec![0x80, 1]), (-128, vec![0x80, 0x7f]), (129, vec![0x81, 1]), (-129, vec![0xff, 0x7e])] {
        assert_eq!(Reader::new(&b, 0).sleb(), Ok(v));
    }
    assert_eq!(Reader::new(&[0xff; 9], 0).uleb(), Err(Wrong::Bad));
    assert_eq!(Reader::new(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 2], 0).uleb(), Err(Wrong::Bad));
}

#[test]
fn expressions() {
    let mut regs = [0; REGS];
    regs[7] = 0x9000;
    let stack = Words(0x9000, vec![0x1122_3344_5566_7788, 5]);
    let calc = |b: &[u8]| {
        let m = Bytes(BASE, b.to_vec());
        work((BASE, b.len()), &regs, Some(100), &m, &|a, n| stack.load(a, n))
    };
    for (b, v) in [
        (vec![0x23, 5], 105u64),
        (vec![0x32, 0x33, 0x16, 0x1c], 1),          // 2 3 swap -> 3 2; 3 - 2
        (vec![0x31, 0x32, 0x33, 0x17], 2),          // 1 2 3 rot -> 3 1 2
        (vec![0x31, 0x32, 0x33, 0x17, 0x13], 1),
        (vec![0x31, 0x32, 0x14], 1),
        (vec![0x31, 0x32, 0x33, 0x15, 2], 1),
        (vec![0x09, 0xf9, 0x32, 0x1b], (-3i64) as u64), // -7 / 2
        (vec![0x37, 0x32, 0x1d], 1),
        (vec![0x09, 0xf0, 0x32, 0x26], (-4i64) as u64), // -16 >> 2
        (vec![0x31, 0x08, 64, 0x24], 0),
        (vec![0x09, 0xff, 0x31, 0x2d], 1),          // -1 < 1
        (vec![0x77, 0, 0x06], 0x1122_3344_5566_7788),
        (vec![0x77, 1, 0x94, 1], 0x77),
        (vec![0x92, 7, 8, 0x06], 5),
        (vec![0x30, 0x28, 1, 0, 0x35, 0x34], 4),    // not taken: both pushed
        (vec![0x31, 0x28, 1, 0, 0x35, 0x34, 0x22], 104), // taken: 100 + 4
        (vec![0x35, 0x31, 0x1c, 0x12, 0x28, 0xfa, 0xff], 100), // round and round to 0... then what was there
    ] {
        if b.last() == Some(&0xff) {
            assert_eq!(calc(&[0x35, 0x31, 0x1c, 0x12, 0x28, 0xfa, 0xff, 0x13]), Ok(100));
            continue;
        }
        assert_eq!(calc(&b), Ok(v), "{b:x?}");
    }
    for b in [vec![0x13, 0x13], vec![0x2f, 0xfd, 0xff], vec![0x31, 0x30, 0x1b], vec![0x31, 0x30, 0x1d], vec![0x06], vec![0xff], vec![0x08], vec![0x2f, 0, 0x80], [vec![0x31; 65]].concat(), vec![0x90 + 0x02, 17, 0]] {
        assert_eq!(calc(&b), Err(Wrong::Bad), "{b:x?}");
    }
}

/// Every byte of a table changed, and the table cut at every length: an answer or `Wrong`, never a panic, a hang or a read outside.
#[test]
fn changed_and_cut() {
    let rounds: u64 = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
    let whole = tables(&[(200, usual()), (16, vec![0x0f, 4, 0x77, 0xa0, 1, 0x06, 0x10, 16, 3, 0x77, 0xa8, 1]), (300, vec![0x2e, 8, 0x15, 3, 4, 0x44, 0xc6, 0x05, 3, 9, 0x09, 3, 12])], false, true);
    let stack = Words(0x7000, vec![0x7100; 16]);
    let ask = |m: &Bytes| {
        for pc in [CODE, CODE + 100, CODE + 210, CODE + 400] {
            let mut r = [0x7000; REGS];
            r[7] = 0x6ff0;
            let go = |e: Entry| -> Result<(), Wrong> {
                let row = e.row(pc, m)?;
                up(&e, &row, &Regs { r, ip: pc, exact: false }, m, &stack).map(|_| ())
            };
            let _ = find(BASE, pc, m).and_then(go);
        }
    };
    for n in 0..whole.1.len() {
        ask(&Bytes(BASE, whole.1[..n].to_vec()));
    }
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as usize
    };
    for _ in 0..rounds {
        let mut b = whole.1.clone();
        for _ in 0..1 + next() % 4 {
            let i = next() % b.len();
            b[i] = [next() as u8, 0, 0xff, 0x80, b[i] ^ (1 << (next() % 8))][next() % 5];
        }
        ask(&Bytes(BASE, b));
    }
}
