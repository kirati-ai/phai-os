//! `phai-mkfs`: makes a file system on a partition (or a file).
//!
//!   phai-mkfs ext4 DEVICE [--label NAME]
//!   phai-mkfs fat32 DEVICE [--label NAME] [--hidden FIRST_SECTOR]

use std::process::ExitCode;

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let (Some(kind), Some(dev)) = (a.first(), a.get(1)) else {
        eprintln!("usage: phai-mkfs ext4|fat32 DEVICE [--label NAME] [--hidden FIRST_SECTOR]");
        return ExitCode::from(2);
    };
    let mut f = match std::fs::OpenOptions::new().read(true).write(true).open(dev) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("phai-mkfs: {dev}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let label = opt("--label").unwrap_or_default();
    let r = match kind.as_str() {
        "ext4" => phai_fs::ext4::make(&mut f, &phai_fs::ext4::Options { label, ..Default::default() }).map(|l| {
            format!("ext4: {} blocks of 4 KiB in {} groups, {} inodes, journal {} blocks", l.blocks, l.groups, l.groups * l.inodes_per_group, l.journal_blocks)
        }),
        "fat32" => {
            let hidden = opt("--hidden").and_then(|h| h.parse().ok()).unwrap_or(0);
            let id = u32::from_le_bytes(phai_fs::random16()[..4].try_into().unwrap());
            phai_fs::fat32::make(&mut f, &phai_fs::fat32::Options { label, hidden, volume_id: id })
                .map(|m| format!("fat32: {} sectors, {} per cluster, {} clusters", m.sectors, m.sectors_per_cluster, m.clusters))
        }
        _ => Err(std::io::Error::other("ext4 or fat32")),
    };
    if let Err(e) = r.and_then(|s| {
        println!("{s}");
        f.sync_all()
    }) {
        eprintln!("phai-mkfs: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
