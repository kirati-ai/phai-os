use super::*;

/// The inputs of testdata/ (made by Python's gzip module, zlib underneath, as the reference).
fn text() -> Vec<u8> {
    (0..2000).map(|i| format!("บรรทัด {i}: ไผ่ Phai Server อัปเดต {}\n", i * i % 97)).collect::<String>().into_bytes()
}

fn random() -> Vec<u8> {
    let mut x: u64 = 1;
    (0..5000)
        .map(|_| {
            x = (x * 1_103_515_245 + 12_345) & 0x7FFF_FFFF;
            (x >> 16) as u8
        })
        .collect()
}

fn testdata(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)).unwrap()
}

#[test]
fn reads_what_zlib_writes() {
    // level 9 and 1 use dynamic Huffman blocks, level 0 stored ones
    for (file, want) in [("text-9.gz", text()), ("text-1.gz", text()), ("text-0.gz", text()[..20000].to_vec()), ("random-9.gz", random()), ("empty-6.gz", vec![])] {
        assert_eq!(gunzip(&testdata(file), 1 << 24).unwrap(), want, "{file}");
    }
    assert_eq!(gunzip(&testdata("two-members.gz"), 1 << 20).unwrap(), b"first part, second part");
}

#[test]
fn what_it_writes_reads_back() {
    for data in [text(), random(), vec![], vec![7; 100_000], b"abcabcabcabcabcabcabc".to_vec(), (0..=255u8).collect()] {
        let z = gzip(&data);
        assert_eq!(gunzip(&z, 1 << 24).unwrap(), data);
    }
    let t = text();
    let z = gzip(&t);
    assert!(z.len() * 5 < t.len(), "repeated text gets at least 5 times smaller: {} of {}", z.len(), t.len());
    assert_eq!(gzip(&t), z, "the same input, the same file");
    // PHAI_GZIP_OUT=DIR writes the files out, for other programs (gzip -t, Python) to read
    if let Ok(dir) = std::env::var("PHAI_GZIP_OUT") {
        std::fs::write(std::path::Path::new(&dir).join("text.gz"), &z).unwrap();
        std::fs::write(std::path::Path::new(&dir).join("random.gz"), gzip(&random())).unwrap();
        if let Ok(f) = std::env::var("PHAI_GZIP_FILE") {
            std::fs::write(std::path::Path::new(&dir).join("file.gz"), gzip(&std::fs::read(f).unwrap())).unwrap();
        }
    }
}

#[test]
fn bad_data_is_refused() {
    let mut z = gzip(&text());
    let n = z.len();
    z[n - 6] ^= 1; // the CRC
    assert_eq!(gunzip(&z, 1 << 24), Err(Error::Check("CRC-32")));
    let z = gzip(&text());
    assert_eq!(gunzip(&z[..z.len() - 20], 1 << 24), Err(Error::Short));
    assert!(matches!(gunzip(b"PK\x03\x04 is a zip file, not gzip", 100), Err(Error::Bad(_))));
    assert_eq!(gunzip(&gzip(&[0; 10_000]), 9_999), Err(Error::TooBig), "the limit stops a bomb");
    assert_eq!(inflate(&[0b111], 10), Err(Error::Bad("block type 3")));
    // a stored block whose length and complement differ
    assert!(matches!(inflate(&[1, 5, 0, 0, 0], 10), Err(Error::Bad(_))));
    // a distance before the start: fixed block, the match code 257, distance code 0 with nothing written
    let mut w = Writer { out: vec![], bit: 0, bits: 0 };
    w.put(1, 1);
    w.put(1, 2);
    w.literal(257);
    w.code(0, 5);
    assert_eq!(inflate(&w.finish(), 100), Err(Error::Bad("a distance before the start")));
}

#[test]
fn checksums() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926, "the check value of the CRC-32 catalogue");
    assert_eq!(crc32(b""), 0);
}
