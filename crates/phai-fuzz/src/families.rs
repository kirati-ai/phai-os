//! What ป่าไผ่ (phai-bundle, phai-universal) reads of other families: their packages, their lists, their signatures, their programs' words.

use phai_bundle::{debian::Index, pgp, rpm, versions::Way};
use phai_fuzz::Target;
use std::io::Cursor;

#[path = "../../phai-bundle/tests/made/image.rs"]
mod image;

const PACKAGES: &str = "Package: raan\nVersion: 1:1.2-3\nArchitecture: amd64\nInstalled-Size: 12\nDepends: libc6 (>= 2.38), liba | libb (<< 3)\nProvides: shop (= 2), sell\nFilename: pool/r/raan.deb\nSize: 100\nSHA256: 1111111111111111111111111111111111111111111111111111111111111111\nDescription: a shop\n\nPackage: libc6\nVersion: 2.41-1\nArchitecture: amd64\nFilename: pool/c/c.deb\nSize: 1\nSHA256: 2222222222222222222222222222222222222222222222222222222222222222\n";
const PRIMARY: &str = r#"<?xml version="1.0"?><metadata packages="1"><package type="rpm"><name>raan</name><arch>x86_64</arch><version epoch="0" ver="1.2" rel="3.1"/><checksum type="sha256" pkgid="YES">2222222222222222222222222222222222222222222222222222222222222222</checksum><summary>a &amp; b</summary><size package="10" installed="2049" archive="3"/><location href="../x86_64/raan.rpm"/><format><rpm:provides><rpm:entry name="raan" flags="EQ" epoch="0" ver="1.2" rel="3.1"/></rpm:provides><rpm:requires><rpm:entry name="libc.so.6(GLIBC_2.38)(64bit)"/><rpm:entry name="(none or data &gt;= 1)"/><rpm:entry name="(a if b)"/></rpm:requires><file>/usr/bin/raan</file></format></package></metadata>"#;
const APPDATA: &str = r#"<components><component type="desktop"><id>org.raan</id><pkgname>raan</pkgname><name>Raan</name><name xml:lang="th">ร้าน</name><summary>Sell</summary><description><p>One.</p><p>Two &lt;x&gt;</p></description><icon type="cached" height="64">raan.png</icon><categories><category>Office</category></categories><project_license>MIT</project_license></component></components>"#;
const DEP11: &str = "---\nFile: DEP-11\n---\nType: desktop-application\nID: org.raan\nPackage: raan\nName:\n  C: Raan\n  th: ร้าน\nSummary:\n  C: >-\n    Sell\n    things\nDescription:\n  C: '<p>One it''s</p>'\nCategories:\n- Office\nIcon:\n  cached:\n  - name: raan.png\n    width: 64\n";

fn header(tags: &[(u32, u32, &[u8])]) -> Vec<u8> {
    let (mut index, mut store): (Vec<u8>, Vec<u8>) = (vec![], vec![]);
    for (tag, kind, b) in tags {
        for x in [*tag, *kind, store.len() as u32, 1] {
            index.extend(x.to_be_bytes());
        }
        store.extend(*b);
    }
    let mut out = vec![0x8E, 0xAD, 0xE8, 1, 0, 0, 0, 0];
    out.extend((tags.len() as u32).to_be_bytes());
    out.extend((store.len() as u32).to_be_bytes());
    out.extend(index);
    out.extend(store);
    out
}

fn package() -> Vec<u8> {
    let mut out = vec![0; 96];
    out[..5].copy_from_slice(&[0xED, 0xAB, 0xEE, 0xDB, 3]);
    out.extend(header(&[(1000, 7, &[0; 8])]));
    out.extend(header(&[(1009, 4, &[0, 0, 16, 0]), (1000, 6, b"raan\0"), (1001, 6, b"1\0"), (1002, 6, b"2\0"), (1022, 6, b"noarch\0"), (1049, 8, b"/bin/sh\0"), (1050, 8, b"\0")]));
    out
}

pub fn targets() -> Vec<Target> {
    vec![
        Target {
            name: "rpm",
            text: false,
            seeds: || vec![package()],
            run: |b| {
                let _ = rpm::look(&mut &b[..]);
                let _ = phai_bundle::deb::look(&mut Cursor::new(b));
            },
        },
        Target {
            name: "appimage",
            text: false,
            seeds: || {
                let large: Vec<u8> = (0..9000u32).map(|i| (i / 50) as u8).collect();
                vec![image::appimage(&image::squash(image::shop(&large)))]
            },
            run: |b| {
                let _ = phai_bundle::appimage::look(&mut Cursor::new(b));
                if let Ok(mut s) = phai_bundle::squash::Squash::open(Cursor::new(b), 138) {
                    for f in [".DirIcon", "usr/bin/raan", "usr/share/raan.desktop"] {
                        let _ = s.read(f, 1 << 20);
                    }
                }
            },
        },
        Target {
            name: "packages",
            text: true,
            seeds: || vec![PACKAGES.into(), PRIMARY.into()],
            run: |b| {
                let mut said = vec![];
                let _ = rpm::list(b, "x86_64/", "x86_64", &mut said);
                for (way, text) in [(Way::Rpm, &said[..]), (Way::Debian, b)] {
                    let mut i = Index::of(way);
                    if i.add(0, text).is_ok() {
                        let (all, _) = i.whole(&["raan"], &[], None);
                        let _ = phai_bundle::debian::beside(&i, &all, "th");
                    }
                }
                let _ = phai_bundle::debian::Release::read(&String::from_utf8_lossy(b));
            },
        },
        Target {
            name: "pgp",
            text: true,
            seeds: || {
                [&include_bytes!("../../phai-bundle/tests/pgp/ed.txt")[..], include_bytes!("../../phai-bundle/tests/pgp/repomd.xml.asc"), include_bytes!("../../phai-bundle/tests/pgp/b.asc"), include_bytes!("../../phai-bundle/keys/opensuse.asc")]
                    .map(|b| b.iter().copied().filter(|c| *c != b'\r').collect())
                    .into()
            },
            run: |b| {
                let s = String::from_utf8_lossy(b);
                let mut k = pgp::keys(&s);
                k.extend(pgp::keys(&include_str!("../../phai-bundle/keys/opensuse.asc").replace('\r', "")));
                let _ = pgp::text(&s, &k);
                let _ = pgp::apart(b"a list", &s, &k);
            },
        },
        Target {
            name: "programs",
            text: true,
            seeds: || vec![APPDATA.into(), DEP11.into()],
            run: |b| {
                for all in [phai_universal::catalogue::read_xml(b), phai_universal::catalogue::read(b)].into_iter().flatten() {
                    let _ = phai_universal::catalogue::find(&all, "แต่งรูป", None);
                }
            },
        },
    ]
}
