//! The frame table of a program: `.eh_frame_hdr` and `.eh_frame` (LSB Core 5.0, 10.5 "DWARF Extensions" and 10.6 "Exception Frames"),
//! and the call frame instructions in it (DWARF 5, 6.4.2). Plain bytes in, rules out: nothing here touches the running program.
//! Every read is checked against the piece it lies in: a table cut short or wrong is `Bad`, never a read past its end.

/// Registers followed: x86-64 has 17 (psABI AMD64, figure 3.36: 0 to 15 and the return address, 16).
pub const REGS: usize = 17;
/// The stack pointer's number, and the return address's.
pub const SP: usize = 7;
pub const RA: usize = 16;
/// `DW_CFA_remember_state` inside another, as deep as this. LLVM nests one.
const KEPT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    /// No entry covers this address: the end of what can be walked.
    NotCovered,
    /// The table is cut short, or says what the standard does not know.
    Bad,
}

/// The program's memory, as the reader may see it.
pub trait Mem {
    /// From `at` to the end of the loaded segment it lies in.
    fn piece(&self, at: usize) -> Option<&[u8]>;
}

/// A reader: bytes, and the address the first of them has.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8], at: usize) -> Self {
        Reader { b, at }
    }
    pub fn here(&self) -> usize {
        self.at
    }
    pub fn is_empty(&self) -> bool {
        self.b.is_empty()
    }
    pub fn take(&mut self, n: usize) -> Result<Reader<'a>, Wrong> {
        let (part, rest) = self.b.split_at_checked(n).ok_or(Wrong::Bad)?;
        let was = Reader { b: part, at: self.at };
        self.b = rest;
        self.at = self.at.wrapping_add(n);
        Ok(was)
    }
    fn few<const N: usize>(&mut self) -> Result<[u8; N], Wrong> {
        self.take(N)?.b.try_into().map_err(|_| Wrong::Bad)
    }
    pub fn u8(&mut self) -> Result<u8, Wrong> {
        Ok(self.few::<1>()?[0])
    }
    pub fn u16(&mut self) -> Result<u16, Wrong> {
        self.few().map(u16::from_le_bytes)
    }
    pub fn u32(&mut self) -> Result<u32, Wrong> {
        self.few().map(u32::from_le_bytes)
    }
    pub fn u64(&mut self) -> Result<u64, Wrong> {
        self.few().map(u64::from_le_bytes)
    }
    /// Unsigned LEB128 (DWARF 5, 7.6). More than 64 bits is wrong.
    pub fn uleb(&mut self) -> Result<u64, Wrong> {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let b = self.u8()?;
            let part = u64::from(b & 0x7f);
            if shift > 63 || (shift == 63 && part > 1) {
                return Err(Wrong::Bad);
            }
            v |= part << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
        }
    }
    /// Signed LEB128.
    pub fn sleb(&mut self) -> Result<i64, Wrong> {
        let (mut v, mut shift) = (0i64, 0);
        loop {
            let b = self.u8()?;
            if shift > 63 {
                return Err(Wrong::Bad);
            }
            v |= i64::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                return Ok(if shift < 64 && b & 0x40 != 0 { v | (-1i64 << shift) } else { v });
            }
        }
    }
    /// A pointer written by an encoding (LSB 10.5.1). `data` is the address `DW_EH_PE_datarel` counts from.
    /// An indirect one is read through `mem`. Zero stays zero: "there is none".
    pub fn pointer(&mut self, how: u8, data: usize, mem: &dyn Mem) -> Result<usize, Wrong> {
        let at = self.at;
        let raw = match how & 0x0f {
            0x00 | 0x04 | 0x0c => self.u64()? as usize,
            0x01 => self.uleb()? as usize,
            0x02 => self.u16()? as usize,
            0x03 => self.u32()? as usize,
            0x09 => self.sleb()? as usize,
            0x0a => self.u16()? as i16 as isize as usize,
            0x0b => self.u32()? as i32 as isize as usize,
            _ => return Err(Wrong::Bad),
        };
        if raw == 0 {
            return Ok(0);
        }
        let v = match how & 0x70 {
            0x00 => raw,
            0x10 => raw.wrapping_add(at),
            0x30 => raw.wrapping_add(data),
            // textrel and funcrel are used on no x86-64 or ARM64 system; aligned is not written by LLVM
            _ => return Err(Wrong::Bad),
        };
        if how & 0x80 == 0 {
            return Ok(v);
        }
        Ok(Reader::new(mem.piece(v).ok_or(Wrong::Bad)?, v).u64()? as usize)
    }
}

/// How a register of the caller is found again (DWARF 5, 6.4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Unchanged by the function called.
    Same,
    /// Cannot be found. For the return address: the end of the stack.
    Undefined,
    /// Saved in memory at CFA + this.
    At(i64),
    /// Is CFA + this.
    Is(i64),
    /// Is in another register.
    In(usize),
    /// Saved where an expression says: its first byte's address and its length.
    AtExpr(usize, u32),
    /// Is what an expression says.
    IsExpr(usize, u32),
}

/// The canonical frame address: a register and a distance, or an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cfa {
    Reg(usize, i64),
    Expr(usize, u32),
}

/// The rules at one place of the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub cfa: Cfa,
    pub regs: [Rule; REGS],
    /// Bytes of arguments pushed at the call (`DW_CFA_GNU_args_size`): taken off before a landing pad runs.
    pub args: u64,
}

/// What the table says about a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub start: usize,
    pub end: usize,
    /// The language's own table (the LSDA), or 0.
    pub lsda: usize,
    /// The language's personality routine, or 0.
    pub personality: usize,
    /// A frame a signal made: its address is the instruction itself, not the one after a call.
    pub signal: bool,
    pub ra: usize,
    code_step: u64,
    data_step: i64,
    first: (usize, usize),
    more: (usize, usize),
}

struct Cie {
    code_step: u64,
    data_step: i64,
    ra: usize,
    lsda_how: u8,
    ptr_how: u8,
    personality: usize,
    signal: bool,
    has_z: bool,
    code: (usize, usize),
}

const OMIT: u8 = 0xff;

/// A record's own bytes after its length; `None` is the terminator.
fn record<'a>(r: &mut Reader<'a>) -> Result<Option<Reader<'a>>, Wrong> {
    let n = r.u32()?;
    let n = match n {
        0 => return Ok(None),
        0xffff_ffff => usize::try_from(r.u64()?).map_err(|_| Wrong::Bad)?,
        n => n as usize,
    };
    r.take(n).map(Some)
}

fn cie(at: usize, mem: &dyn Mem) -> Result<Cie, Wrong> {
    let mut all = Reader::new(mem.piece(at).ok_or(Wrong::Bad)?, at);
    let mut r = record(&mut all)?.ok_or(Wrong::Bad)?;
    if r.u32()? != 0 {
        return Err(Wrong::Bad); // an FDE, where its CIE should be
    }
    // LSB says version 1; LLVM writes 1, and 3 differs only in how the return address's number is written
    let version = r.u8()?;
    if version != 1 && version != 3 {
        return Err(Wrong::Bad);
    }
    let mut words = r;
    while r.u8()? != 0 {}
    let code_step = r.uleb()?;
    let data_step = r.sleb()?;
    let ra = if version == 1 { usize::from(r.u8()?) } else { r.uleb()? as usize };
    if ra >= REGS {
        return Err(Wrong::Bad);
    }
    let mut c = Cie { code_step, data_step, ra, lsda_how: OMIT, ptr_how: 0, personality: 0, signal: false, has_z: false, code: (0, 0) };
    let mut data = Reader::new(&[], 0);
    let mut first = true;
    loop {
        match words.u8()? {
            0 => break,
            b'z' if first => {
                let n = r.uleb()? as usize;
                data = r.take(n)?;
                c.has_z = true;
            }
            b'L' if c.has_z => c.lsda_how = data.u8()?,
            b'P' if c.has_z => {
                let how = data.u8()?;
                c.personality = data.pointer(how, 0, mem)?;
            }
            b'R' if c.has_z => c.ptr_how = data.u8()?,
            b'S' if c.has_z => c.signal = true,
            // ARM64: return addresses signed with the B key; nothing to read
            b'B' if c.has_z => {}
            // a letter not known: with 'z' the data's length is known, and what follows is still found
            _ if c.has_z => break,
            _ => return Err(Wrong::Bad),
        }
        first = false;
    }
    c.code = (r.here(), r.b.len());
    Ok(c)
}

/// The FDE at `at`. `Ok(None)`: a CIE lies there.
fn fde(at: usize, mem: &dyn Mem) -> Result<Option<Entry>, Wrong> {
    let mut all = Reader::new(mem.piece(at).ok_or(Wrong::Bad)?, at);
    let mut r = record(&mut all)?.ok_or(Wrong::Bad)?;
    let place = r.here();
    let back = r.u32()? as usize;
    if back == 0 {
        return Ok(None);
    }
    let c = cie(place.checked_sub(back).ok_or(Wrong::Bad)?, mem)?;
    let start = r.pointer(c.ptr_how, 0, mem)?;
    let len = r.pointer(c.ptr_how & 0x0f, 0, mem)?;
    let mut lsda = 0;
    if c.has_z {
        let n = r.uleb()? as usize;
        let mut data = r.take(n)?;
        if c.lsda_how != OMIT {
            lsda = data.pointer(c.lsda_how, 0, mem)?;
        }
    }
    Ok(Some(Entry {
        start,
        end: start.checked_add(len).ok_or(Wrong::Bad)?,
        lsda,
        personality: c.personality,
        signal: c.signal,
        ra: c.ra,
        code_step: c.code_step,
        data_step: c.data_step,
        first: c.code,
        more: (r.here(), r.b.len()),
    }))
}

/// The entry of the function `pc` lies in, by the sorted table at `hdr` (LSB 10.6.2), or one by one where there is none.
pub fn find(hdr: usize, pc: usize, mem: &dyn Mem) -> Result<Entry, Wrong> {
    let mut r = Reader::new(mem.piece(hdr).ok_or(Wrong::Bad)?, hdr);
    if r.u8()? != 1 {
        return Err(Wrong::Bad);
    }
    let (frame_how, count_how, table_how) = (r.u8()?, r.u8()?, r.u8()?);
    let frames = r.pointer(frame_how, hdr, mem)?;
    if count_how != OMIT && table_how == 0x3b {
        let n = r.pointer(count_how, hdr, mem)?;
        let table = r.take(n.checked_mul(8).ok_or(Wrong::Bad)?)?.b;
        let row = |i: usize| -> Option<(usize, usize)> {
            let at = |k: usize| Some(hdr.wrapping_add(i32::from_le_bytes(table.get(k..k + 4)?.try_into().ok()?) as isize as usize));
            Some((at(i * 8)?, at(i * 8 + 4)?))
        };
        // the last row that begins at or before pc
        let (mut low, mut high) = (0, n);
        while low < high {
            let mid = low + (high - low) / 2;
            if row(mid).ok_or(Wrong::Bad)?.0 <= pc {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        if low == 0 {
            return Err(Wrong::NotCovered);
        }
        let e = fde(row(low - 1).ok_or(Wrong::Bad)?.1, mem)?.ok_or(Wrong::Bad)?;
        return if (e.start..e.end).contains(&pc) { Ok(e) } else { Err(Wrong::NotCovered) };
    }
    let mut all = Reader::new(mem.piece(frames).ok_or(Wrong::Bad)?, frames);
    loop {
        let at = all.here();
        if all.is_empty() || record(&mut all)?.is_none() {
            return Err(Wrong::NotCovered);
        }
        if let Some(e) = fde(at, mem)? {
            if (e.start..e.end).contains(&pc) {
                return Ok(e);
            }
        }
    }
}

impl Entry {
    /// The rules that hold at `pc` (DWARF 5, 6.4.3).
    pub fn row(&self, pc: usize, mem: &dyn Mem) -> Result<Row, Wrong> {
        let mut row = Row { cfa: Cfa::Reg(SP, 0), regs: [Rule::Same; REGS], args: 0 };
        self.run(self.first, usize::MAX, None, &mut row, mem)?;
        let first = row;
        self.run(self.more, pc, Some(&first), &mut row, mem)?;
        Ok(row)
    }

    fn run(&self, code: (usize, usize), pc: usize, first: Option<&Row>, row: &mut Row, mem: &dyn Mem) -> Result<(), Wrong> {
        if code.1 == 0 {
            return Ok(());
        }
        let mut r = Reader::new(mem.piece(code.0).and_then(|b| b.get(..code.1)).ok_or(Wrong::Bad)?, code.0);
        let mut at = self.start;
        let mut kept = [None; KEPT];
        let mut depth = 0;
        let scaled = |v: u64| (v as i64).wrapping_mul(self.data_step);
        let reg = |v: u64| usize::try_from(v).map_err(|_| Wrong::Bad);
        // a register beyond those followed (a vector one) has rules too: read, and let go
        let set = |row: &mut Row, n: usize, rule: Rule| {
            if let Some(r) = row.regs.get_mut(n) {
                *r = rule;
            }
        };
        while !r.is_empty() {
            let op = r.u8()?;
            let low = u64::from(op & 0x3f);
            let mut go = None;
            match op >> 6 {
                1 => go = Some(low),
                2 => {
                    let far = r.uleb()?;
                    set(row, low as usize, Rule::At(scaled(far)));
                }
                3 => {
                    let was = first.ok_or(Wrong::Bad)?;
                    if let Some(rule) = was.regs.get(low as usize) {
                        set(row, low as usize, *rule);
                    }
                }
                _ => match op {
                    0x00 => {}
                    0x01 => {
                        let to = r.u64()? as usize; // DW_CFA_set_loc
                        if to > pc {
                            return Ok(());
                        }
                        at = to;
                    }
                    0x02 => go = Some(u64::from(r.u8()?)),
                    0x03 => go = Some(u64::from(r.u16()?)),
                    0x04 => go = Some(u64::from(r.u32()?)),
                    0x05 => {
                        let n = reg(r.uleb()?)?;
                        let far = scaled(r.uleb()?);
                        set(row, n, Rule::At(far));
                    }
                    0x06 => {
                        let n = reg(r.uleb()?)?;
                        let rule = first.ok_or(Wrong::Bad)?.regs.get(n).copied();
                        if let Some(rule) = rule {
                            set(row, n, rule);
                        }
                    }
                    0x07 => {
                        let n = reg(r.uleb()?)?;
                        set(row, n, Rule::Undefined);
                    }
                    0x08 => {
                        let n = reg(r.uleb()?)?;
                        set(row, n, Rule::Same);
                    }
                    0x09 => {
                        let (n, from) = (reg(r.uleb()?)?, reg(r.uleb()?)?);
                        if from >= REGS {
                            return Err(Wrong::Bad);
                        }
                        set(row, n, Rule::In(from));
                    }
                    0x0a => {
                        *kept.get_mut(depth).ok_or(Wrong::Bad)? = Some(*row);
                        depth += 1;
                    }
                    0x0b => {
                        depth = depth.checked_sub(1).ok_or(Wrong::Bad)?;
                        // the place in the code goes on; the arguments pushed are not a register's rule
                        let args = row.args;
                        *row = kept.get(depth).copied().flatten().ok_or(Wrong::Bad)?;
                        row.args = args;
                    }
                    0x0c | 0x12 => {
                        let n = reg(r.uleb()?)?;
                        let far = if op == 0x0c { r.uleb()? as i64 } else { r.sleb()?.wrapping_mul(self.data_step) };
                        if n >= REGS {
                            return Err(Wrong::Bad);
                        }
                        row.cfa = Cfa::Reg(n, far);
                    }
                    0x0d => {
                        let n = reg(r.uleb()?)?;
                        match row.cfa {
                            Cfa::Reg(_, far) if n < REGS => row.cfa = Cfa::Reg(n, far),
                            _ => return Err(Wrong::Bad),
                        }
                    }
                    0x0e | 0x13 => {
                        let far = if op == 0x0e { r.uleb()? as i64 } else { r.sleb()?.wrapping_mul(self.data_step) };
                        match row.cfa {
                            Cfa::Reg(n, _) => row.cfa = Cfa::Reg(n, far),
                            _ => return Err(Wrong::Bad),
                        }
                    }
                    0x0f => {
                        let n = u32::try_from(r.uleb()?).map_err(|_| Wrong::Bad)?;
                        let e = r.take(n as usize)?;
                        row.cfa = Cfa::Expr(e.at, n);
                    }
                    0x10 | 0x16 => {
                        let reg = reg(r.uleb()?)?;
                        let n = u32::try_from(r.uleb()?).map_err(|_| Wrong::Bad)?;
                        let e = r.take(n as usize)?;
                        set(row, reg, if op == 0x10 { Rule::AtExpr(e.at, n) } else { Rule::IsExpr(e.at, n) });
                    }
                    0x11 => {
                        let n = reg(r.uleb()?)?;
                        let far = r.sleb()?.wrapping_mul(self.data_step);
                        set(row, n, Rule::At(far));
                    }
                    0x14 => {
                        let n = reg(r.uleb()?)?;
                        let far = scaled(r.uleb()?);
                        set(row, n, Rule::Is(far));
                    }
                    0x15 => {
                        let n = reg(r.uleb()?)?;
                        let far = r.sleb()?.wrapping_mul(self.data_step);
                        set(row, n, Rule::Is(far));
                    }
                    0x2e => row.args = r.uleb()?,
                    0x2f => {
                        let n = reg(r.uleb()?)?;
                        let far = scaled(r.uleb()?).wrapping_neg();
                        set(row, n, Rule::At(far));
                    }
                    _ => return Err(Wrong::Bad),
                },
            }
            if let Some(step) = go {
                let to = at.wrapping_add(step.wrapping_mul(self.code_step) as usize);
                if to > pc {
                    return Ok(());
                }
                at = to;
            }
        }
        Ok(())
    }
}
