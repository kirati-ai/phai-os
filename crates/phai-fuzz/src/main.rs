//! `phai-fuzz`: Phai's readers given changed inputs until one panics, hangs or dies (the runner
//! and the mutator are the library, src/lib.rs; the readers of phai-os are src/targets.rs).

mod bt;
mod kernel;
mod kernel_core;
mod kernel_ext;
mod media;
mod net;
mod system;
mod targets;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(phai_fuzz::main_with(&a, targets::all, &[]));
}
