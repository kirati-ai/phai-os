//! A disk that is gone (its driver closed it) beside one that works: whose memory is given back, and what is left of the
//! gone one's.
use phai_block::{make_room, BlockDevice, Cache, Error};

struct Disk {
    gone: bool,
    writes: usize,
}

impl Disk {
    fn new(gone: bool) -> Disk {
        Disk { gone, writes: 0 }
    }

    fn say(&self) -> Result<(), Error> {
        if self.gone { Err(Error::Timeout) } else { Ok(()) }
    }
}

impl BlockDevice for Disk {
    fn block_size(&self) -> usize {
        4096
    }
    fn blocks(&self) -> u64 {
        1 << 20
    }
    fn read(&mut self, _: u64, b: &mut [u8]) -> Result<(), Error> {
        b.fill(0);
        self.say()
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        self.writes += 1;
        self.say()
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.say()
    }
}

fn give(c: &mut Cache<Disk>, write: bool) -> usize {
    if write {
        let _ = c.flush();
    }
    c.shrink(256)
}

fn cache(gone: bool, dirty: u64, clean: u64) -> Cache<Disk> {
    let mut c = Cache::new(Disk::new(gone), 4096).unwrap();
    for n in 0..dirty {
        c.write(n, 0, &[7; 4096]).unwrap();
    }
    for n in 0..clean {
        c.read(100_000 + n, 0, &mut [0; 4096]).unwrap();
    }
    c
}

fn room(all: &mut [Cache<Disk>]) -> usize {
    let all: Vec<_> = all.iter_mut().map(core::cell::RefCell::new).collect();
    make_room(|| all.iter(), |c| c.borrow().cached(), |c, write| give(&mut c.borrow_mut(), write))
}

#[test]
fn a_disk_that_takes_nothing_does_not_keep_the_others_memory() {
    let mut all = [cache(true, 2000, 0), cache(false, 0, 1500)];
    let before = all[1].cached();
    assert_eq!(room(&mut all), 256, "memory is short, {before} clean blocks could go, and none does");
    assert_eq!(all[1].cached(), before - 256);
    // Until nothing clean is left; then the end, not a loop.
    while room(&mut all) > 0 {}
    assert_eq!((all[0].cached(), all[1].cached()), (2000, 0));
}

#[test]
fn the_fullest_is_asked_first_and_every_other_after_it() {
    let held = [3usize, 0, 9, 5];
    let asked = core::cell::RefCell::new(Vec::new());
    make_room(|| 0..held.len(), |&i| held[i], |&i, write| {
        asked.borrow_mut().push((i, write));
        0
    });
    assert_eq!(asked.into_inner(), [(2, false), (0, false), (2, false), (3, false), (0, true), (2, true), (3, true)]);
}

#[test]
fn clean_blocks_go_before_any_disk_is_written() {
    let mut all = [cache(false, 2000, 0), cache(false, 0, 300)];
    assert_eq!(room(&mut all), 256);
    assert_eq!(all[0].device().writes, 0);
    assert!(room(&mut all) > 0 && all[1].cached() == 0);
    assert_eq!(room(&mut all), 256, "then dirty ones are written, and given");
    assert!(all[0].device().writes > 0);
    assert_eq!(make_room(|| [0usize; 0].iter(), |c| **c, |_, _| panic!()), 0);
    assert_eq!(make_room(|| [0usize, 0].iter(), |c| **c, |_, _| panic!()), 0);
}

#[test]
fn a_gone_disks_blocks_are_forgotten_whole_and_the_cache_goes_on() {
    let mut c = cache(false, 300, 50);
    c.barrier();
    for n in 0..40 {
        c.write(n * 3, 0, &[9; 4096]).unwrap();
    }
    c.device_mut().gone = true;
    assert_eq!(c.flush(), Err(Error::Timeout));
    let dirty = c.dirty();
    assert!(dirty >= 40);
    assert_eq!(c.forget(), dirty);
    assert_eq!((c.cached(), c.dirty(), c.forget()), (0, 0, 0));
    c.check().unwrap();
    // The cache still answers by its rules, whatever the device then does.
    c.device_mut().gone = false;
    for n in 0..5000 {
        c.write(n, 0, &[n as u8; 4096]).unwrap();
    }
    c.flush().unwrap();
    c.check().unwrap();
    let mut b = [0; 4096];
    c.read(4999, 0, &mut b).unwrap();
    assert_eq!(b, [4999u64 as u8; 4096]);
}
