//! Phai's libr ("lib" and Rust's r where "libc" has C's c): the C names Rust's std and Phai's own programs ask for, in Rust, by the kernel's own calls. In musl's place
//! (docs/libc-plan.md), for our programs only: it is not a C library for the world's C programs, and a name it has not is a
//! program that does not link, never one that goes wrong later.
//!
//! From the documents: POSIX.1-2024, the System V psABI for AMD64 and gABI, "ELF Handling For Thread-Local Storage" (Drepper),
//! and the Linux man-pages of sections 2, 3, 5 and 7. No code of musl or of glibc; the words of
//! errors are musl's (NOTICE).
//!
//! - `sys`: the call into the kernel, errno.          - `start`: from the kernel's first jump to `main`, and the end.
//! - `thread`: threads, their own store, the changes of identity all threads take part in.
//! - `heap`: malloc, which stops the program when memory is misused.
//! - `mem`: memcpy and its like.                      - `calls`: names that are one call.
//! - `files`, `spawn`, `signal`, `words`, `time`: the rest. `names`: not done (step ม5).
//!
//! x86-64 Linux; ARM64 is step ม8. Built by tools/libr.sh into `libc.a`; nothing in it may panic, which the script sees to.
#![no_std]
#![no_builtins]
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments, improper_ctypes_definitions)]
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[macro_use]
mod sys;
mod ask;
mod calls;
mod files;
mod heap;
mod mem;
mod names;
mod signal;
mod spawn;
mod start;
mod thread;
mod time;
mod words;
mod zone;
