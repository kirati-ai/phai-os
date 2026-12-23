//! Two disks taken from a VM running Linux: one Phai's installer partitioned, one BusyBox fdisk did; and the partitions Linux itself said they have
//! (/sys/block/*/*/start, size): the same numbers, first blocks and lengths come out of phai-block.
//! `tests/images/*.sectors`: the disk's sectors, then each sector that is not zero with its number before it.
use phai_block::{BlockDevice, Error, gpt, mbr};
use std::collections::BTreeMap;

struct Disk(u64, BTreeMap<u64, [u8; 512]>);

impl Disk {
    fn of(b: &[u8]) -> Disk {
        let n = |b: &[u8]| u64::from_le_bytes(b[..8].try_into().unwrap());
        Disk(n(b), b[8..].chunks_exact(520).map(|c| (n(c), c[8..].try_into().unwrap())).collect())
    }
}

impl BlockDevice for Disk {
    fn block_size(&self) -> usize {
        512
    }
    fn blocks(&self) -> u64 {
        self.0
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        phai_block::check_range(512, self.0, lba, buf.len())?;
        for (i, s) in buf.chunks_exact_mut(512).enumerate() {
            s.copy_from_slice(self.1.get(&(lba + i as u64)).unwrap_or(&[0; 512]));
        }
        Ok(())
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        Err(Error::ReadOnly)
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

#[test]
fn a_gpt_disk() {
    let t = gpt::read(&mut Disk::of(include_bytes!("images/gpt.sectors"))).unwrap();
    assert!(t.other.is_none() && !t.mismatch, "both copies are whole");
    let got: Vec<_> = t.partitions.iter().map(|(i, p)| (i + 1, p.first_lba, p.last_lba - p.first_lba + 1)).collect();
    assert_eq!(got, [(1, 2048, 524_288), (2, 526_336, 41_414_656)]);
}

#[test]
fn an_mbr_disk_with_logical_partitions() {
    let mut d = Disk::of(include_bytes!("images/mbr.sectors"));
    assert!(gpt::read(&mut d).is_err());
    let t = mbr::read(&mut d).unwrap();
    // Linux gives the extended partition itself (3) two sectors, enough for a boot loader; the kernel offers it to nobody.
    let got: Vec<_> = t.partitions.iter().filter(|p| !p.extended).map(|p| (p.number, p.first, p.blocks)).collect();
    assert_eq!(got, [(1, 2048, 2048), (2, 4096, 2048), (5, 6207, 1985), (6, 8255, 1985), (7, 10_303, 6081)]);
    assert!(t.partitions.iter().all(|p| !p.shared && p.extended == (p.number == 3)), "{:?}", t.partitions);
}
