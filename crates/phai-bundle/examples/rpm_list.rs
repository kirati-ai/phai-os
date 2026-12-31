//! `rpm_list primary.xml.zst OUT NAME...`: an RPM site's list in the index's words, and what each program would bring.
use phai_bundle::{debian::Index, rpm, versions::Way};
use std::io::{BufReader, BufWriter, Write};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let t = std::time::Instant::now();
    let f = BufReader::new(std::fs::File::open(&a[0]).unwrap());
    let mut out = BufWriter::new(std::fs::File::create(&a[1]).unwrap());
    rpm::list(BufReader::with_capacity(1 << 16, phai_gzip::ZstdReader::new(f)), "x86_64/", "x86_64", &mut out).unwrap();
    out.flush().unwrap();
    println!("said again in {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let mut i = Index::of(Way::Rpm);
    i.add(0, BufReader::new(std::fs::File::open(&a[1]).unwrap())).unwrap();
    println!("{} packages read in {:?}", i.all.len(), t.elapsed());
    for n in &a[2..] {
        let (all, lacks) = i.whole(&[n], &[], None);
        println!("{n}: {} packages, {} MB to bring, {} MB; lacks {lacks:?}", all.len(), all.iter().map(|p| p.size).sum::<u64>() >> 20, all.iter().map(|p| p.unpacked).sum::<u64>() >> 20);
        println!("  {}", all.iter().map(|p| format!("{} {}", p.name, p.unpacked >> 20)).collect::<Vec<_>>().join(", "));
    }
}
