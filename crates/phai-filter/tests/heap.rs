//! The connection table full, from an empty one: no piece of memory past what the kernel's heap gives in one (4 MiB).
//! The table was one piece before: 15 MB asked for at its last doubling, which stops the kernel.

mod common;
use common::*;
use phai_filter::rules::tcp as f;
use phai_filter::*;
use phai_watched::Watched;
use std::alloc::Layout;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static MOST: AtomicUsize = AtomicUsize::new(0);
fn refuse(l: &Layout) -> bool {
    MOST.fetch_max(l.size(), Relaxed);
    false
}
#[global_allocator]
static A: Watched = Watched { refuse, freed: |_| {} };

#[test]
fn a_full_table_is_in_small_pieces() {
    let mut fl = Filter::new(Config::default());
    let max = fl.table().config().max;
    let far = |i: usize| Ip::V4([8, (i >> 16) as u8, (i >> 8) as u8, i as u8]);
    for i in 0..max {
        assert_eq!(fl.check(0, Dir::Out, b"eth0", &tcp(Ip::V4([10, 0, 0, 1]), far(i), 50000, 443, 1, 0, f::SYN, &[])), Action::Accept);
    }
    assert_eq!(fl.table().len(), max);
    let most = MOST.load(Relaxed);
    println!("{max} connections: the largest piece {most}");
    assert!(most <= 1 << 20, "one piece of {most} bytes");
    fl.table().check().unwrap();
}
