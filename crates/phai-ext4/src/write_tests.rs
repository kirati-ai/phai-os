//! What needs a refusal in the middle of a change.
extern crate std;

use alloc::vec;

use crate::mkfs::{MkfsOptions, make};
use crate::*;

/// A file cut short when nothing could be given back (review L52): what was cut off is never read again, however it grows.
#[test]
fn what_was_cut_off_does_not_come_back() {
    for block_size in [1024, 4096] {
        let bs = block_size as u64;
        let mut d = MemDevice::new(16 << 20);
        make(&mut d, &MkfsOptions { block_size, ..MkfsOptions::default() }).unwrap();
        let mut fs = Fs::mount(d, MountOptions::default()).unwrap();
        let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
        // In pieces, and with a hole after the new end.
        for k in [0, 1, 3, 4, 6, 9, 11] {
            fs.write(f, k * bs, &vec![7; bs as usize]).unwrap();
        }
        fs.sync().unwrap();
        let old = 12 * bs;
        let none = core::mem::replace(&mut fs.frees_most, 0);
        fs.truncate(f, 10).unwrap();
        assert_eq!(fs.stat(f).unwrap().size, 10);
        for size in [old, 2 * bs, old + 100 * bs] {
            assert!(fs.truncate(f, size).is_err(), "{size}");
            assert!(fs.write(f, size, b"x").is_err(), "{size}");
            assert_eq!(fs.stat(f).unwrap().size, 10);
        }
        // Within its last block nothing old is shown.
        fs.write(f, 10, b"in it").unwrap();
        fs.truncate(f, 10).unwrap();
        fs.frees_most = none;
        let cut = fs.unmount().unwrap();
        for again in [false, true] {
            for way in 0..3 {
                let mut fs = Fs::mount(cut.clone(), MountOptions::default()).unwrap();
                match way {
                    0 => fs.truncate(f, old).unwrap(),
                    1 => drop(fs.write(f, old - 1, b"y").unwrap()),
                    // A little at a time.
                    _ => (10..old).step_by(700).for_each(|n| fs.truncate(f, n).unwrap()),
                }
                if again {
                    fs = Fs::mount(fs.unmount().unwrap(), MountOptions::default()).unwrap();
                }
                let mut b = vec![9; old as usize];
                let n = fs.read(f, 0, &mut b).unwrap();
                assert_eq!(b[..10], [7; 10]);
                let to = if way == 1 { n - 1 } else { n };
                assert!(b[10..to].iter().all(|&x| x == 0), "{block_size} {way} {again}");
                fs.sync().unwrap();
                let r = fs.check().unwrap();
                assert!(r.is_clean(), "{block_size} {way} {again}: {:?}", r.problems);
            }
        }
    }
}
