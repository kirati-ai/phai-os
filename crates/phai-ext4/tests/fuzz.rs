//! Hostile disks: images with files, deep extent trees, hashed directories and a journal holding a
//! transaction are changed at random (bytes flipped, zeroed, set) and mounted, read, checked and written;
//! nothing may panic or hang. A deterministic xorshift generator; PHAI_FUZZ_ROUNDS gives the rounds
//! (default 100).
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

fn base(o: &MkfsOptions, size: u64, pending: bool) -> MemDevice {
    let mut rec = Rec { inner: fresh(size, o), log: Vec::new() };
    let start = rec.inner.clone();
    {
        let mut fs = mount(&mut rec);
        let d = fs.mkdir(ROOT_INO, b"dir", 0o755, 0, 0).unwrap();
        let h = fs.mkdir(ROOT_INO, b"hashed", 0o755, 0, 0).unwrap();
        for k in 0..400 {
            fs.create(h, format!("entry-{k}").as_bytes(), 0o644, 0, 0).unwrap();
        }
        fs.make_hashed(h).unwrap();
        let f = fs.create(d, b"frag", 0o644, 0, 0).unwrap();
        let bs = fs.block_size() as u64;
        for k in 0..400u64 {
            fs.write(f, k * 2 * bs, &[k as u8; 64]).unwrap();
        }
        let g = fs.create(ROOT_INO, b"plain", 0o644, 0, 0).unwrap();
        fs.write(g, 0, &data(5, 50_000)).unwrap();
        fs.symlink(d, b"s", b"short", 0, 0).unwrap();
        fs.symlink(d, b"l", &[b'q'; 100], 0, 0).unwrap();
        fs.sync().unwrap();
        if pending {
            fs.create(d, b"pending", 0o644, 0, 0).unwrap();
            fs.sync().unwrap();
        }
        if !pending {
            fs.unmount().unwrap();
        }
    }
    if !pending {
        return rec.inner;
    }
    // Keep everything up to the last commit's flush: the journal holds a transaction to replay.
    let flushes: Vec<usize> = rec.log.iter().enumerate().filter(|(_, e)| matches!(e, Ev::Flush)).map(|(i, _)| i).collect();
    let cut = flushes[flushes.len() - 2] + 1;
    let mut d = start;
    for e in &rec.log[..cut] {
        if let Ev::W(off, data) = e {
            d.write_at(*off, data).unwrap();
        }
    }
    d
}

fn exercise(img: MemDevice, ro: bool) {
    let Ok(mut fs) = Fs::mount(img, MountOptions { time: T0, read_only: ro, cache_blocks: 64, ..MountOptions::default() }) else { return };
    let _ = fs.check();
    let _ = fs.snapshot();
    for name in [&b"dir"[..], b"hashed", b"plain", b"lost+found"] {
        if let Ok(i) = fs.lookup(ROOT_INO, name) {
            let _ = fs.stat(i);
            let _ = fs.list(i);
            let mut b = vec![0u8; 70_000];
            let _ = fs.read(i, 0, &mut b);
            for n in [&b"entry-7"[..], b"entry-399", b"frag", b"s", b"l", b"nope"] {
                if let Ok(j) = fs.lookup(i, n) {
                    let _ = fs.readlink(j);
                    let _ = fs.read(j, 0, &mut b);
                    let _ = fs.write(j, 100, b"x");
                    let _ = fs.truncate(j, 10);
                }
            }
            let _ = fs.create(i, b"new", 0o644, 0, 0);
            let _ = fs.mkdir(i, b"newdir", 0o755, 0, 0);
            let _ = fs.unlink(i, b"entry-3");
            let _ = fs.rename(i, b"entry-4", ROOT_INO, b"moved");
            let _ = fs.rmdir(ROOT_INO, b"dir");
        }
    }
    let _ = fs.sync();
    let _ = fs.check();
    let _ = fs.unmount();
}

#[test]
fn mutated_images_never_panic() {
    let n = rounds(100);
    let images = [
        base(&opts4k(), 16 << 20, false),
        base(&MkfsOptions { inode_ratio: 2048, ..opts1k() }, 8 << 20, false),
        base(&opts4k(), 16 << 20, true),
        base(&MkfsOptions { block_size: 1024, inode_ratio: 2048, ..MkfsOptions::default() }, 8 << 20, true),
    ];
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    // Every round's disk is drawn first (an image and the words changed in it), then the rounds are shared out.
    let mut plan = Vec::with_capacity(n);
    for round in 0..n {
        let k = round % images.len();
        let mut img = images[k].clone();
        let mut edits = Vec::new();
        let bs: u64 = if k % 2 == 0 { 4096 } else { 1024 };
        // Most changes where the metadata is (the first ~600 blocks); some anywhere.
        let muts = 1 + r.below(6);
        for _ in 0..muts {
            let blk = if r.chance(8) { r.below(img.size() / bs) } else { r.below(600) };
            let off = blk * bs + r.below(bs);
            let mut b = [0u8; 4];
            let _ = img.read_at(off & !3, &mut b);
            match r.below(4) {
                0 => b[(off & 3) as usize] ^= 1 << r.below(8),
                1 => b = [0; 4],
                2 => b = [0xff; 4],
                _ => b = (r.next() as u32).to_le_bytes(),
            }
            let _ = img.write_at(off & !3, &b);
            edits.push((off & !3, b));
        }
        plan.push((k, edits, r.chance(3)));
    }
    each(&plan, |round, (k, edits, ro)| {
        let (k, ro) = (*k, *ro);
        let mut img = images[k].clone();
        for (off, b) in edits {
            let _ = img.write_at(*off, b);
        }
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| exercise(img, ro)));
        assert!(res.is_ok(), "round {round} (image {k}) panicked");
    });
    eprintln!("{n} mutated images");
}
