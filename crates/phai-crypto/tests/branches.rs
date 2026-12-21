//! No branch on a secret in the machine code people run.
//!
//! The source has no secret branch, but a compiler may put one back: rustc 1.100 turned the masks of P-256, P-384, RSA
//! and Ed25519 into branches (docs/cert/phai-crypto.md, section 2). A clock sees that only on a quiet machine, so this
//! reads the code itself: phai-crypto is compiled as the CDs have it (opt-level 3, then fat LTO into a program at "s")
//! for x86_64 and aarch64 musl, and every conditional jump of the functions that hold secrets must be one that a person
//! has read and found to follow only public things (a loop's count, a length). Those are in tests/branches/TARGET.txt.
//!
//! When it fails, the compiler or the source changed: read the function in the .s file it names. A jump on a secret is
//! mended in the source (`hidden`); only when every new jump is public, write the list again with PHAI_BRANCHES_WRITE=1.
//!
//! What it does not see: a table read at a secret index, an instruction whose time follows its operands, and what
//! another program's inlining makes of the same functions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const TARGETS: [&str; 2] = ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"];

/// Parts of the (v0 mangled) names of the functions that hold secrets.
const SECRET: [&str; 23] = [
    "5CurveKj4_E3mul", "5CurveKj4_E5mul_g", "5CurveKj6_E3mul", "5CurveKj6_E5mul_g", "4MontKj4_E3mul", "4MontKj6_E3mul",
    "4MontKj4_E3add", "4MontKj6_E3add", "4MontKj4_E3sub", "4MontKj6_E3sub", "4MontKj4_E3inv", "4MontKj4_E3pow",
    "4Mont10pow_secret", "4Mont6mul_ct", "4Mont7mul_raw", "6x255196x25519", "7ed255198base_mul", "7ed255196reduce",
    "7ed255194sign", "3aes15gf_mul_portable", "6chacha8poly1305", "6chacha5block", "3aes4sbox",
];

/// Calls everything that takes a secret, with values the compiler cannot know.
const PROBE: &str = r#"
use phai_crypto::{aes, bignum, chacha, ed25519, p256, p384, rsa, x25519};
use std::hint::black_box as b;
fn main() {
    let k = b([7u8; 32]);
    let k48 = b([7u8; 48]);
    let m = b(vec![1u8; 100]);
    // through hidden pointers, so each stays a function with a name instead of going into main
    b(b(x25519::x25519 as fn(&[u8; 32], &[u8; 32]) -> _)(&k, &b([9; 32])));
    b(b(ed25519::sign as fn(&[u8; 32], &[u8]) -> _)(&k, &m));
    b(b(p256::sign as fn(&[u8; 32], &[u8; 32]) -> _)(&k, &b([3; 32])));
    b(b(p256::public_key as fn(&_) -> _)(&k));
    b(b(p256::shared as fn(&[u8; 32], &[u8]) -> _)(&k, &m));
    b(b(p256::verify as fn(&[u8], &[u8], &[u8], &[u8]) -> _)(&m, &m, &m, &m));
    b(b(p384::public_key as fn(&_) -> _)(&k48));
    b(b(p384::shared as fn(&[u8; 48], &[u8]) -> _)(&k48, &m));
    b(b(p384::verify as fn(&[u8], &[u8], &[u8], &[u8]) -> _)(&m, &m, &m, &m));
    let n = bignum::Mont::new(bignum::Limbs::from_slice(&b([0xffff_fff1u32; 32])));
    let x = n.to(&b([5u32; 32]));
    b(b(bignum::Mont::pow_secret as fn(&_, &[u32], &[u8]) -> _)(&n, &x, &m));
    b(b(bignum::Mont::mul_ct as fn(&_, &[u32], &[u32]) -> _)(&n, &x, &x));
    b(b(bignum::Mont::inv_secret as fn(&_, &[u32]) -> _)(&n, &x));
    if let Some(key) = rsa::PrivateKey::from_der(&m) {
        b(key.sign_pkcs1(b(rsa::Hash::Sha256), &m, &mut |r: &mut [u8]| r.fill(b(1))));
    }
    b(b(aes::gf_mul_portable as fn(u128, u128) -> _)(b(3), b(5)));
    b(aes::gcm_seal_portable(&k, &b([0; 12]), &m, &m));
    b(b(chacha::poly1305 as fn(&[u8; 32], &[u8]) -> _)(&k, &m));
    b(chacha::seal(&k, &b([0; 12]), &m, &m));
}
"#;

fn rustc_name() -> std::ffi::OsString {
    std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into())
}

fn run(c: &mut Command) {
    let out = c.output().expect("rustc runs");
    assert!(out.status.success(), "{c:?}\n{}", String::from_utf8_lossy(&out.stderr));
}

/// The program's assembly for `target`, after LTO. `bare` takes `hidden`'s barrier out of a copy of the source.
fn assembly(target: &str, bare: bool) -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("branches-{target}-{}", if bare { "bare" } else { "shipped" }));
    std::fs::create_dir_all(&dir).unwrap();
    let mut src = here.join("src");
    if bare {
        let copy = dir.join("src");
        std::fs::create_dir_all(&copy).unwrap();
        for f in std::fs::read_dir(&src).unwrap().map(|f| f.unwrap().path()).filter(|f| f.is_file()) {
            let mut text = std::fs::read_to_string(&f).unwrap();
            if f.ends_with("lib.rs") {
                assert_eq!(text.matches("core::hint::black_box(x)").count(), 1, "`hidden` is written another way now");
                text = text.replace("core::hint::black_box(x)", "x");
            }
            std::fs::write(copy.join(f.file_name().unwrap()), text).unwrap();
        }
        src = copy;
    }
    std::fs::write(dir.join("probe.rs"), PROBE).unwrap();
    // about a minute of compiling, done again only when the source, the probe, this file or the compiler changed
    let mut all = Command::new(rustc_name()).arg("-vV").output().expect("rustc runs").stdout;
    all.extend(include_bytes!("branches.rs"));
    let mut files: Vec<_> = std::fs::read_dir(&src).unwrap().map(|f| f.unwrap().path()).filter(|f| f.is_file()).collect();
    files.sort();
    for f in files {
        all.extend(std::fs::read(f).unwrap());
    }
    let (stamp, now) = (dir.join("stamp"), phai_crypto::hex(&phai_crypto::Sha256::digest(&all)));
    if dir.join("probe.s").is_file() && std::fs::read_to_string(&stamp).is_ok_and(|s| s == now) {
        return dir.join("probe.s");
    }
    let _ = std::fs::remove_file(&stamp);
    let rustc = || {
        let mut c = Command::new(rustc_name());
        c.args(["--edition", "2021", "--target", target, "-C", "codegen-units=1", "--cap-lints", "allow"]).current_dir(&dir);
        c
    };
    run(rustc().args(["--crate-name", "phai_crypto", "--crate-type", "rlib", "-C", "opt-level=3", "-C", "linker-plugin-lto", "--cfg", "feature=\"std\""]).arg(src.join("lib.rs")));
    // as cargo builds a program with `lto = true`; the names must stay, so no strip (the code is the same). Without
    // `link` rustc writes the assembly from before LTO, with nothing of phai-crypto in it
    run(rustc().args(["-C", "opt-level=s", "-C", "lto=fat", "-C", "linker=rust-lld", "--emit", "asm,link", "--extern", "phai_crypto=libphai_crypto.rlib", "probe.rs"]));
    std::fs::write(&stamp, now).unwrap();
    dir.join("probe.s")
}

/// Every conditional jump of the secret functions: which jump, whether it goes back, where it leaves for a panic, and
/// the constant compared just before it. Registers and labels are left out: they change without meaning anything.
fn jumps(asm: &str) -> BTreeMap<String, Vec<String>> {
    let mut all = BTreeMap::new();
    let mut lines = asm.lines().map(|l| l.trim_end()).peekable();
    while let Some(l) = lines.next() {
        let Some(name) = l.strip_suffix(':').filter(|n| n.starts_with("_R") && n.contains("phai_crypto")) else { continue };
        let Some(which) = SECRET.iter().find(|s| {
            // the whole name: "3mul" is not "3mul_g..." nor a closure within
            name.find(*s).is_some_and(|at| name[at + s.len()..].is_empty() || name[at + s.len()..].starts_with('B'))
        }) else { continue };
        let mut body = Vec::new();
        for l in lines.by_ref() {
            if l.contains("Lfunc_end") {
                break;
            }
            body.push(l.trim());
        }
        let label = |l: &str| body.iter().position(|b| b.strip_suffix(':') == Some(l));
        let mut found = Vec::new();
        for (i, l) in body.iter().enumerate() {
            let mut w = l.split_whitespace();
            let op = w.next().unwrap_or("");
            let x86 = op.starts_with('j') && op != "jmp" && !op.starts_with("jmpq");
            let arm = op.starts_with("b.") || matches!(op, "cbz" | "cbnz" | "tbz" | "tbnz");
            if !(x86 || arm) {
                continue;
            }
            let to = w.last().unwrap_or("");
            let mut s = op.to_string();
            match label(to) {
                Some(at) if body[at..(at + 12).min(body.len())].iter().any(|b| b.contains("panic")) => s += " panic",
                Some(at) if at < i => s += " back",
                Some(_) => {}
                None => s += " away",
            }
            // only a comparison right there tells what is asked
            if let Some(c) = body[i.saturating_sub(3)..i].iter().rev().find(|b| b.starts_with("cmp") || b.starts_with("subs")) {
                let imm: String = c.split(['$', '#']).nth(1).unwrap_or("").chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
                if !imm.is_empty() {
                    s += &format!(" {imm}");
                }
            }
            found.push(s);
        }
        found.sort();
        let was = all.insert(which.to_string(), found);
        assert!(was.is_none(), "{which} is there twice");
    }
    all
}

fn text(j: &BTreeMap<String, Vec<String>>) -> String {
    j.iter().map(|(k, v)| format!("{k}: {}\n", v.join(", "))).collect()
}

#[test]
fn the_shipped_code_branches_on_nothing_secret() {
    let write = std::env::var_os("PHAI_BRANCHES_WRITE").is_some();
    let all: Vec<_> = TARGETS.map(|t| std::thread::spawn(move || (t, assembly(t, false)))).into_iter().map(|h| h.join().unwrap()).collect();
    let mut wrong = String::new();
    for (t, s) in all {
        let now = text(&jumps(&std::fs::read_to_string(&s).unwrap()));
        assert!(now.lines().count() >= 12, "{t}: only these functions were found, so nothing was checked:\n{now}");
        let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/branches").join(format!("{t}.txt"));
        if write {
            std::fs::write(&list, &now).unwrap();
        }
        let read = std::fs::read_to_string(&list).unwrap_or_default().replace("\r\n", "\n");
        for l in now.lines().filter(|l| !read.lines().any(|r| r == *l)) {
            wrong += &format!("{t}: not read yet: {l}\n");
        }
        for l in read.lines().filter(|l| !now.lines().any(|n| n == *l)) {
            wrong += &format!("{t}: was: {l}\n");
        }
        if !wrong.is_empty() {
            wrong += &format!("  read {}\n", s.display());
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The control: without `hidden` this compiler makes the branches, and this test sees them on both processors. If it
/// fails one day, the compiler no longer does it (good), or the reading is broken: look before believing the first.
#[test]
fn without_the_barrier_the_branches_come_back_and_are_seen() {
    for h in TARGETS.map(|t| std::thread::spawn(move || (t, assembly(t, true)))) {
        let (t, s) = h.join().unwrap();
        let bare = jumps(&std::fs::read_to_string(s).unwrap());
        let list = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/branches").join(format!("{t}.txt"))).unwrap();
        println!("{t}\n{}", text(&bare));
        for f in ["5CurveKj4_E3mul", "5CurveKj6_E3mul", "7ed255196reduce", "4Mont10pow_secret"] {
            let line = format!("{f}: {}", bare[f].join(", "));
            assert!(!list.lines().any(|l| l == line), "{t}: {f} is the same without the barrier");
        }
    }
}
