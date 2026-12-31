//! phai-ext4's tests, one program: linking one for each file took most of the time.
mod common;
#[path = "../../phai-watched/src/scarce.rs"]
mod scarce;

mod c161_hostile;
mod c172_hostile;
mod c180_hostile;
mod c183_hostile;
mod c57_alpine_image;
mod check_5pass;
mod crc;
mod disk_counts;
mod durability;
mod format;
mod fuzz;
mod gaps;
mod extent_marks;
mod inode_marks;
mod item17;
mod journal;
mod l24;
mod l25;
mod l30;
mod l31;
mod l32;
mod l33;
mod memory;
mod names;
mod repair;
mod rw;
mod scale;
mod xattr;

/// The tests that count or refuse memory, each by its own thread.
#[global_allocator]
static HEAP: scarce::Scarce = scarce::Scarce(|l, wanted| l24::ask(l, wanted) && l25::ask(l, wanted) && memory::asked(l, wanted) && repair::ask(l, wanted));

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
