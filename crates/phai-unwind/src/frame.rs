//! One step up the stack: from the registers in a function to those of the function that called it (DWARF 5, 6.4.1 and 6.4.3).
use crate::expr::work;
use crate::table::{Cfa, Entry, Mem, Row, Rule, Wrong, REGS, SP};

/// The program's own memory, beside its tables.
pub trait Stack {
    /// `size` bytes (1, 2, 4 or 8) at `at`.
    fn load(&self, at: usize, size: usize) -> Option<u64>;
}

/// The registers in one function, by their DWARF numbers; `ip` is where it goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Regs {
    pub r: [u64; REGS],
    pub ip: usize,
    /// `ip` is the instruction itself (a signal came there), not the one after a call.
    pub exact: bool,
}

impl Regs {
    /// The address to look the function up by. After a call that never comes back, `ip` may already be the next function's
    /// (DWARF 5, 6.4.4), so the call itself is asked about.
    pub fn place(&self) -> usize {
        if self.exact {
            self.ip
        } else {
            self.ip.wrapping_sub(1)
        }
    }
}

/// The frame's address: the stack pointer of the caller before its call.
pub fn cfa(row: &Row, now: &Regs, mem: &dyn Mem, stack: &dyn Stack) -> Result<u64, Wrong> {
    match row.cfa {
        Cfa::Reg(n, far) => Ok(now.r.get(n).ok_or(Wrong::Bad)?.wrapping_add(far as u64)),
        Cfa::Expr(at, len) => work((at, len as usize), &now.r, None, mem, &|a, n| stack.load(a, n)),
    }
}

/// The caller's registers; `None` at the end of the stack.
pub fn up(e: &Entry, row: &Row, now: &Regs, mem: &dyn Mem, stack: &dyn Stack) -> Result<Option<Regs>, Wrong> {
    let cfa = cfa(row, now, mem, stack)?;
    // The stack grows down: a caller's frame lies above. One that does not is a broken stack, and a walk that could go round for ever.
    // Only where a signal came may the stack be another one (sigaltstack).
    if !e.signal && (cfa <= now.r[SP] || cfa % 8 != 0) {
        return Err(Wrong::Bad);
    }
    let saved = |at: u64| -> Result<u64, Wrong> {
        // a register saved by this function lies in its own frame
        if at % 8 != 0 || (!now.exact && !e.signal && (at < now.r[SP] || at >= cfa)) {
            return Err(Wrong::Bad);
        }
        stack.load(at as usize, 8).ok_or(Wrong::Bad)
    };
    let expr = |at: usize, len: u32| work((at, len as usize), &now.r, Some(cfa), mem, &|a, n| stack.load(a, n));
    let mut next = Regs { r: now.r, ip: 0, exact: e.signal };
    next.r[SP] = cfa;
    for (n, (rule, to)) in row.regs.iter().zip(next.r.iter_mut()).enumerate() {
        *to = match *rule {
            Rule::Same if n == e.ra => return Err(Wrong::Bad), // a return address nobody saved
            Rule::Same => continue,
            Rule::Undefined if n == e.ra => return Ok(None),
            Rule::Undefined => 0,
            Rule::At(far) => saved(cfa.wrapping_add(far as u64))?,
            Rule::Is(far) => cfa.wrapping_add(far as u64),
            Rule::In(from) => *now.r.get(from).ok_or(Wrong::Bad)?,
            Rule::AtExpr(at, len) => stack.load(expr(at, len)? as usize, 8).ok_or(Wrong::Bad)?,
            Rule::IsExpr(at, len) => expr(at, len)?,
        };
    }
    next.ip = *next.r.get(e.ra).ok_or(Wrong::Bad)? as usize;
    // the first function of a program or a thread was called by nobody
    Ok((next.ip != 0).then_some(next))
}
