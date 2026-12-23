//! The journal: a power cut at every write of a run of changes (and writes reordered between flushes)
//! leaves a disk that mounts, checks clean and holds the files as they were after some whole change:
//! before or after, never between. Revoke records keep a freed metadata block's old copy from being
//! replayed over the file data that reused it. A read-only mount replays in memory and writes nothing.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

type Snap = Vec<(Vec<u8>, FileType, u64, Vec<u8>)>;
type Step = Box<dyn Fn(&mut Fs<&mut Rec>)>;

fn apply(base: &MemDevice, log: &[Ev], upto: usize) -> MemDevice {
    let mut d = base.clone();
    for e in &log[..upto] {
        if let Ev::W(off, data) = e {
            d.write_at(*off, data).unwrap();
        }
    }
    d
}

fn judge(img: MemDevice, states: &[Snap], what: &str) -> Snap {
    let mut fs = match Fs::mount(img, MountOptions { time: T0, ..MountOptions::default() }) {
        Ok(f) => f,
        Err(e) => panic!("{what}: mount failed: {e:?}"),
    };
    let r = fs.check().unwrap();
    assert!(r.is_clean(), "{what}: {:#?}", r.problems);
    let s = fs.snapshot().unwrap();
    match states.iter().position(|x| *x == s) {
        Some(_) => s,
        None => panic!("{what}: the files match no state between changes: {:?}", s.iter().map(|x| String::from_utf8_lossy(&x.0).into_owned()).collect::<Vec<_>>()),
    }
}

/// Runs `steps` (each committed) on `base`, then cuts the power at every write and in reordered windows.
fn crash_all(base: MemDevice, steps: Vec<Step>, seed: u64) -> usize {
    let mut states: Vec<Snap> = vec![mount_ro(base.clone()).snapshot().unwrap()];
    let mut rec = Rec { inner: base.clone(), log: Vec::new() };
    {
        let mut fs = mount(&mut rec);
        for s in &steps {
            s(&mut fs);
            fs.sync().unwrap();
            states.push(fs.snapshot().unwrap());
        }
        fs.unmount().unwrap();
    }
    let log = rec.log;
    let writes: Vec<usize> = log.iter().enumerate().filter(|(_, e)| matches!(e, Ev::W(..))).map(|(i, _)| i + 1).collect();
    let at: Vec<usize> = std::iter::once(0).chain(writes).collect();
    let mut cuts = at.len();
    let shown = each(&at, |_, &upto| judge(apply(&base, &log, upto), &states, &format!("cut after event {upto}")));
    let seen: Vec<bool> = states.iter().map(|s| shown.contains(s)).collect();
    let last = shown.last().unwrap();
    assert!(seen.iter().all(|&x| x), "every state between changes is met by some cut: {seen:?}");
    assert!(*last == states[states.len() - 1], "the last cut shows the last state");
    // Writes between two flushes may land in any order: a random part of each window.
    let mut r = Rng(seed);
    let flushes: Vec<usize> = log.iter().enumerate().filter(|(_, e)| matches!(e, Ev::Flush)).map(|(i, _)| i).collect();
    let mut start = 0;
    let mut windows = Vec::new();
    for &f in &flushes {
        for _ in 0..3 {
            let landed: Vec<usize> = (start..f).filter(|&i| matches!(log[i], Ev::W(..)) && r.chance(2)).collect();
            windows.push((start, f, landed));
        }
        start = f + 1;
    }
    each(&windows, |_, (start, f, landed)| {
        let mut d = apply(&base, &log, *start);
        for &i in landed {
            if let Ev::W(off, data) = &log[i] {
                d.write_at(*off, data).unwrap();
            }
        }
        judge(d, &states, &format!("window ending {f}"));
    });
    cuts += windows.len();
    cuts
}

fn steps_mixed() -> Vec<Step> {
    vec![
        Box::new(|fs| {
            let f = fs.create(ROOT_INO, b"a", 0o644, 0, 0).unwrap();
            fs.write(f, 0, &data(1, 20_000)).unwrap();
        }),
        Box::new(|fs| {
            fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
        }),
        Box::new(|fs| {
            let d = fs.lookup(ROOT_INO, b"d").unwrap();
            fs.rename(ROOT_INO, b"a", d, b"b").unwrap();
            fs.symlink(d, b"l", &[b'z'; 200], 0, 0).unwrap();
        }),
        Box::new(|fs| {
            let d = fs.lookup(ROOT_INO, b"d").unwrap();
            let b = fs.lookup(d, b"b").unwrap();
            fs.write(b, 20_000, &data(2, 9000)).unwrap();
            fs.truncate(b, 5000).unwrap();
        }),
        Box::new(|fs| {
            let d = fs.lookup(ROOT_INO, b"d").unwrap();
            fs.unlink(d, b"b").unwrap();
            fs.unlink(d, b"l").unwrap();
            fs.rmdir(ROOT_INO, b"d").unwrap();
        }),
    ]
}

#[test]
fn power_cut_everywhere_4k_checksums() {
    let n = crash_all(fresh(32 << 20, &opts4k()), steps_mixed(), 11);
    eprintln!("{n} power cuts");
}

#[test]
fn power_cut_everywhere_1k_plain() {
    let n = crash_all(fresh(16 << 20, &opts1k()), steps_mixed(), 12);
    eprintln!("{n} power cuts");
}

#[test]
fn revoked_blocks_are_not_replayed_over_data() {
    // A directory grows over many blocks (journaled), is emptied and removed (its blocks freed and
    // revoked), and a file's data takes the freed blocks, all in one run of the log.
    for o in [opts4k(), MkfsOptions { inode_ratio: 2048, ..opts1k() }] {
        let steps: Vec<Step> = vec![
            Box::new(|fs| {
                let d = fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
                for k in 0..300 {
                    fs.create(d, format!("{k:0>40}").as_bytes(), 0o644, 0, 0).unwrap();
                }
            }),
            Box::new(|fs| {
                let d = fs.lookup(ROOT_INO, b"d").unwrap();
                for k in 0..300 {
                    fs.unlink(d, format!("{k:0>40}").as_bytes()).unwrap();
                }
                fs.rmdir(ROOT_INO, b"d").unwrap();
            }),
            Box::new(|fs| {
                let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
                fs.write(f, 0, &data(3, 200_000)).unwrap();
            }),
        ];
        let size = if o.block_size == 1024 { 16 << 20 } else { 32 << 20 };
        crash_all(fresh(size, &o), steps, 13);
    }
}

#[test]
fn read_only_mount_replays_in_memory() {
    let base = fresh(32 << 20, &opts4k());
    let mut rec = Rec { inner: base.clone(), log: Vec::new() };
    let after;
    {
        let mut fs = mount(&mut rec);
        let f = fs.create(ROOT_INO, b"kept", 0o644, 0, 0).unwrap();
        fs.write(f, 0, b"journaled").unwrap();
        fs.sync().unwrap();
        after = fs.snapshot().unwrap();
        // The power goes now: no unmount.
    }
    // Cut just after the commit block's flush, before the blocks went home.
    let log = rec.log;
    let flushes: Vec<usize> = log.iter().enumerate().filter(|(_, e)| matches!(e, Ev::Flush)).map(|(i, _)| i).collect();
    // Flushes: mount (sb), journal start, log, commit, home.
    let commit_flush = flushes[flushes.len() - 2];
    let img = apply(&base, &log, commit_flush + 1);
    let mut watch = Rec { inner: img.clone(), log: Vec::new() };
    {
        let mut fs = mount_ro(&mut watch);
        assert!(fs.replayed_blocks() > 0);
        assert_eq!(fs.snapshot().unwrap(), after);
        assert!(fs.check().unwrap().is_clean());
    }
    assert!(watch.log.iter().all(|e| matches!(e, Ev::Flush)), "a read-only mount wrote");
    // A read-write mount replays for good.
    let mut fs = mount(img);
    assert!(fs.replayed_blocks() > 0);
    assert_eq!(fs.snapshot().unwrap(), after);
    assert_clean(&mut fs);
}

#[test]
fn many_transactions_wrap_the_log() {
    // More transactions than the journal holds: the log starts again many times.
    let mut fs = mount(fresh(16 << 20, &opts1k()));
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    for k in 0..3000u64 {
        fs.write(f, k * 1024, &[k as u8; 100]).unwrap();
        fs.sync().unwrap();
    }
    assert_clean(&mut fs);
    let dev = fs.into_device(); // a power cut after the last commit
    let mut fs = mount(dev);
    assert_clean(&mut fs);
    let mut b = [0u8; 100];
    fs.read(f, 2999 * 1024, &mut b).unwrap();
    assert_eq!(b, [2999u64 as u8; 100]);
}

static OPEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[test]
fn power_cut_across_an_unlinked_open_file() {
    // Unlinked while open (on the orphan list in the same transaction), written through the open file,
    // then closed (freed). A cut anywhere mounts clean; one between unlink and close frees the orphan.
    use std::sync::atomic::Ordering::SeqCst;
    for o in [opts4k(), MkfsOptions { inode_ratio: 4096, ..opts1k() }] {
        let steps: Vec<Step> = vec![
            Box::new(|fs| {
                let k = fs.create(ROOT_INO, b"keep", 0o644, 0, 0).unwrap();
                fs.write(k, 0, &data(5, 9_000)).unwrap();
                let f = fs.create(ROOT_INO, b"o", 0o644, 0, 0).unwrap();
                fs.write(f, 0, &data(6, 40_000)).unwrap();
                OPEN.store(f, SeqCst);
            }),
            Box::new(|fs| {
                let f = OPEN.load(SeqCst);
                fs.open_ref(f).unwrap();
                fs.unlink(ROOT_INO, b"o").unwrap();
            }),
            Box::new(|fs| {
                let f = OPEN.load(SeqCst);
                fs.write(f, 40_000, &data(7, 70_000)).unwrap();
                fs.truncate(f, 20_000).unwrap();
                let g = fs.create(ROOT_INO, b"g", 0o644, 0, 0).unwrap();
                fs.open_ref(g).unwrap();
                fs.unlink(ROOT_INO, b"g").unwrap();
            }),
            Box::new(|fs| {
                fs.close_ref(OPEN.load(SeqCst)).unwrap();
            }),
            Box::new(|fs| {
                // g is closed by the unmount's caller never: it stays an orphan to the next mount.
                fs.mkdir(ROOT_INO, b"after", 0o755, 0, 0).unwrap();
            }),
        ];
        let n = crash_all(fresh(16 << 20, &o), steps, 21);
        eprintln!("{n} power cuts");
    }
}

#[test]
fn power_cut_across_hashed_directory_splits() {
    let o = MkfsOptions { block_size: 1024, inode_ratio: 2048, ..MkfsOptions::default() };
    let steps: Vec<Step> = vec![
        Box::new(|fs| {
            let d = fs.mkdir(ROOT_INO, b"h", 0o755, 0, 0).unwrap();
            for k in 0..60 {
                fs.create(d, format!("first-{k:03}-{}", "z".repeat(k % 30)).as_bytes(), 0o644, 0, 0).unwrap();
            }
        }),
        Box::new(|fs| {
            let d = fs.lookup(ROOT_INO, b"h").unwrap();
            for k in 0..40 {
                fs.create(d, format!("more-{k:03}-{}", "q".repeat(k % 40)).as_bytes(), 0o644, 0, 0).unwrap();
            }
        }),
        Box::new(|fs| {
            let d = fs.lookup(ROOT_INO, b"h").unwrap();
            for k in (0..60).step_by(2) {
                fs.unlink(d, format!("first-{k:03}-{}", "z".repeat(k % 30)).as_bytes()).unwrap();
            }
            assert!(fs.is_hashed(d).unwrap());
        }),
    ];
    let n = crash_all(fresh(8 << 20, &o), steps, 33);
    eprintln!("{n} power cuts");
}
