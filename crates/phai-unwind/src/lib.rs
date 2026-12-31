//! Phai's unwinder: walks back up the stack of a program that panicked, cleans up at each floor, and lands where it is caught.
//!
//! By the Itanium C++ ABI "Exception Handling", Level I (`_Unwind_*`, what Rust's std calls), the frame tables of LSB Core 5.0 10.5-10.6
//! and DWARF 5 6.4, and the System V psABI for AMD64 3.6-3.7. In LLVM libunwind's place, and no code of it (docs/libc-plan.md, ม3).
//!
//! - `table`: the frame tables read, every read checked.
//! - `expr`: DWARF expressions.
//! - `frame`: one step up the stack, on a memory given to it: tested on any computer.
//! - `abi`: the running program: registers taken and put back, `_Unwind_*`. x86-64 Linux; ARM64 is not written yet.
//!
//! Nothing here asks for memory: a program out of memory panics too. And nothing here may panic itself: tools/libr.sh looks
//! at the names the compiled object asks for, and stops when one of core's panicking is among them.
#![no_std]

pub mod expr;
pub mod frame;
pub mod table;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub mod abi;
