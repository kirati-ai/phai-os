//! phai-fat's tests, one program: linking one for each file took most of the time.
mod common;
#[path = "../../phai-watched/src/scarce.rs"]
mod scarce;

mod basic;
mod c162_hostile;
mod c173_hostile;
mod c178_04_scale;
mod c190_fuzz;
mod c190_hostile;
mod c194_hostile;
mod c195_hostile;
mod c196_hostile;
mod c197_hostile;
mod c57_alpine_image;
mod esp;
mod f1_hostile;
mod f1_limits;
mod fuzz;
mod hostile;
mod item10;
mod memory;
mod mkfs;
mod scale;
mod thai_lfn;

/// The tests that count or refuse memory, each by its own thread.
#[global_allocator]
static HEAP: scarce::Scarce = scarce::Scarce(|l, wanted| f1_hostile::asked(l, wanted) && memory::asked(l, wanted));

/// Every file beside this one is named here: one that is not would never be run.
#[test]
fn every_file_of_tests_is_run() {
    let here = include_str!("all.rs");
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests")).unwrap() {
        let f = f.unwrap().file_name().into_string().unwrap();
        if let Some(n) = f.strip_suffix(".rs").filter(|&n| n != "all") {
            assert!(here.contains(&format!("\nmod {n};")), "{f}");
        }
    }
}
