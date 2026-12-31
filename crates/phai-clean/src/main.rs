//! `phai-clean`: the rules of "สะอาด" (docs/blueprint.md 2.8) checked on the source tree, run
//! by both CD builds before anything is built (2.8: "กติกาข้อ 1-8 ของ สะอาด ตรวจด้วยสคริปต์ในทุก
//! build"). A development tool; not on the CDs.
//!
//!   phai-clean [ROOT] [--packages FILE]
//!
//! Rule 1: every crate opens with its own documentation (`//!`), where it names its specification.
//! Rule 2: no C: no build.rs that runs a C compiler, no `-sys` crate, no `#[link]` but libc's.
//! Rule 3: every crate from outside (a `source =` in Cargo.lock) is on the owner's list (ALLOWED),
//! except what only the family (crates of other Phai repositories: phai-sql, phai-studio...) brings,
//! named apart (the owner, 2026-12-10: "ทุกอย่างเป็นครอบครัวเดียวกัน").
//! Rule 5: Phai's programs, built for musl, together under 1 GB (when they are built; the owner,
//! 2026-12-10: "ปรับเพดาน เป็น 1Gb. น้อยกว่า usb drive นิดหน่อย"; 50 MB until then).
//! Rule 6: `unsafe` counted per crate, each with its reason (`// SAFETY:` above it, or `# Safety`
//!         for an `unsafe fn`, or a `//! # Safety` at the head of a file whose functions all have the one contract, as a C
//!         library's have); the text and file readers forbid it (`#![forbid(unsafe_code)]`).
//! Rules 7 and 8, with `--packages` (a CD's `apk list` text): each piece's level and licence
//!         (phai_sys::clean), and how many are under a GPL.
//! Parts: docs/parts.md, the one list of our crates that people and every AI work from (the owner, 2026-12-26), names each crate
//!         once, with a link to it, what it does and a note; and no crate that is gone.
//! Rule 4 (nothing sent home) is measured on a running machine, not here.
//!
//! Prints a line a rule (console English); exits 1 when one fails.

use std::path::{Path, PathBuf};

/// Phai is one family (the owner, 2026-12-10: "phai-xxx เป็นตระกูลเดียวกัน ฉะนั้นไม่ถือว่าขัดกัน ยังมี
/// phai-browser อีก และ phai-office อีก ทุกอย่างเป็นครอบครัวเดียวกัน"; "กฎเปลี่ยนแปลงได้เสมอ"): a crate
/// of another Phai repository (a path beside this one, in a folder named `phai-...`: phai-sql,
/// phai-studio, phai-browser, phai-office...) is family, and what it brings from outside is that
/// repository's own list, not phai-os's. Rule 3 judges what phai-os's own crates bring, and names
/// the family's in a NOTE line.
fn is_family_path(root: &Path, path: &str) -> bool {
    let p = Path::new(path);
    if p.starts_with(root) {
        return false;
    }
    let parent = root.parent().unwrap_or(root);
    match p.strip_prefix(parent).ok().and_then(|rest| rest.components().next()) {
        Some(std::path::Component::Normal(repo)) => repo.to_string_lossy().starts_with("phai"),
        _ => false,
    }
}

/// The family's crates in `cargo tree --prefix none --format {p}` lines: `name v1.2.3 (path)` with
/// a path in another Phai repository.
fn family_names(root: &Path, text: &str) -> Vec<String> {
    let mut v: Vec<String> = text
        .lines()
        .filter_map(|l| {
            let name = l.split_whitespace().next()?;
            let open = l.find(" (")?;
            let path = l[open + 2..].split(')').next()?;
            is_family_path(root, path).then(|| name.to_string())
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn the_family_is_every_phai_repository() {
    let root = Path::new("D:/Project.Rust/phai-os");
    let tree = "phai-roles v0.1.0 (D:/Project.Rust/phai-os/crates/phai-roles)
phai-sql v0.1.0 (D:/Project.Rust/phai-sql)
                phai-surface v0.2.25 (D:/Project.Rust/phai-studio/crates/phai-surface)
phai-web v0.1.0 (D:/Project.Rust/phai-browser/crates/web) (*)
                rustls v0.23.0
odd v1.0.0 (D:/Project.Rust/someone-else)
far v1.0.0 (C:/elsewhere/phai-x)
";
    assert_eq!(family_names(root, tree), ["phai-sql", "phai-surface", "phai-web"]);
}

/// Crates from outside the owner allows (rule 3, blueprint 2.5): none so far.
const ALLOWED: [&str; 0] = [];

/// The readers of text and files: no `unsafe` at all, forbidden by the compiler (rule 6).
const READERS: [&str; 16] = [
    "phai-json", "phai-xml", "phai-tar", "phai-gzip", "phai-ipc", "phai-crypto", "phai-image", "phai-font", "phai-audio", "phai-video", "phai-qr", "phai-http", "phai-update", "phai-install", "phai-win", "phai-initramfs",
];

/// Readers allowed hand SIMD in one module (blueprint 2.8 rule 6's exception, the owner 2026-12-12:
/// "Allow it"; phai-crypto's AES-NI by docs/security.md rule 4): the crate denies unsafe in lib.rs, and only this file (under src/) may allow it.
const SIMD_MODULES: [(&str, &str); 2] = [("phai-video", "simd.rs"), ("phai-crypto", "aes_ni.rs")];

/// Whether a reader keeps rule 6: `#![forbid(unsafe_code)]` in lib.rs, or, for a crate in
/// SIMD_MODULES, `#![deny(unsafe_code)]` with `allow(unsafe_code)` in its one SIMD file and no other.
/// `files` are (path under src/, text).
fn reader_keeps_rule6(name: &str, lib: &str, files: &[(String, String)]) -> bool {
    if lib.contains("#![forbid(unsafe_code)]") {
        return true;
    }
    let Some((_, module)) = SIMD_MODULES.iter().find(|(n, _)| *n == name) else { return false };
    lib.contains("#![deny(unsafe_code)]") && files.iter().all(|(rel, text)| rel == module || !text.contains("allow(unsafe_code)"))
}

#[test]
fn a_reader_forbids_unsafe_or_keeps_it_in_its_simd_module() {
    let f = |r: &str, t: &str| (r.to_string(), t.to_string());
    assert!(reader_keeps_rule6("phai-json", "#![forbid(unsafe_code)]", &[]));
    assert!(!reader_keeps_rule6("phai-json", "#![deny(unsafe_code)]", &[]));
    let lib = "#![deny(unsafe_code)]";
    assert!(reader_keeps_rule6("phai-video", lib, &[f("lib.rs", lib), f("simd.rs", "#![allow(unsafe_code)]")]));
    assert!(!reader_keeps_rule6("phai-video", lib, &[f("simd.rs", "#![allow(unsafe_code)]"), f("av1/lf.rs", "#[allow(unsafe_code)]")]));
    assert!(!reader_keeps_rule6("phai-video", "", &[]));
    assert!(reader_keeps_rule6("phai-crypto", lib, &[f("aes_ni.rs", "#[allow(unsafe_code)]")]));
    assert!(!reader_keeps_rule6("phai-crypto", lib, &[f("aes.rs", "#[allow(unsafe_code)]")]));
}

/// Files of phai-os's own crates that are compiled only for Windows: not on a Phai machine,
/// counted apart. None now: phai-app's Win32 window and taskbar moved to Phai Studio's phai-ui
/// (src/drawn/win.rs, src/taskbar.rs; 2026-12-10, the owner: "น่าจะรวมกันได้ ชื่อ phai-ui"), and the
/// family's crates are named in a NOTE, not counted here.
const WINDOWS_ONLY: [&str; 0] = [];

/// Libraries a program may link: the system's own (libc on Linux; Windows's DLLs, in code that
/// is compiled only for Windows: phai-app's window and printing (winspool, Windows's print
/// spooler), its input methods (imm32) and taskbar (ole32: COM), phai-tls's random numbers,
/// phai-box's AppContainer (userenv, shell32), the certificate store and sealed secrets of phai-tls and
/// phai-secret (crypt32), phai-dns's list of adapters (iphlpapi), phai-sys's listener (ws2_32); never on a CD).
const SYSTEM_LIBS: [&str; 15] = ["c", "kernel32", "user32", "gdi32", "comdlg32", "winspool", "bcrypt", "advapi32", "userenv", "shell32", "imm32", "ole32", "crypt32", "iphlpapi", "ws2_32"];

/// The budget of Phai's programs on a machine (rule 5, blueprint 5.2).
const BUDGET: u64 = 1024 * 1024 * 1024;

/// Crates named -sys that bind no C library: no build script, nothing linked, no C compiled; each
/// with why (rule 2).
const NOT_C: [(&str, &str); 1] = [(
    "renderdoc-sys",
    "wgpu-hal's: only the shape of RenderDoc's table of functions, used if that debugger is present when the \
     program runs (phai-display's gpu, the owner, 2026-12-11); no build.rs, no links, no C",
)];

/// The crates the CDs build: `cargo tree` of the whole workspace for both musl targets, default
/// features and, on x86_64, phai-display's `gpu` (the login page's grove laid by the graphics card,
/// desktop/tools/display-gpu.sh; the owner, 2026-12-11), normal and build dependencies (not dev). None when cargo cannot say (then every crate
/// in Cargo.lock is judged).
/// `prune`: crates left out with what only they bring (`cargo tree --prune`). Also the family's
/// crates met on the way ([`family_names`]).
fn cd_crates(root: &Path, prune: &[String]) -> Option<(Vec<String>, Vec<String>)> {
    let mut all: Vec<String> = Vec::new();
    let mut family: Vec<String> = Vec::new();
    let tree = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("cargo").args(args).current_dir(root).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    for target in ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"] {
        let mut args = vec!["tree", "--offline", "--workspace", "--target", target, "-e", "normal,build", "--prefix", "none", "--format", "{p}"];
        if target.starts_with("x86_64") {
            args.extend(["--features", "phai-display/gpu"]);
        }
        // only what this target builds is left out (cargo refuses a name not in its tree: phai-gpu
        // is in x86_64's only)
        let here = if prune.is_empty() { Vec::new() } else { cd_tree_names(&tree(&args)?) };
        for p in prune.iter().filter(|p| here.contains(p)) {
            args.extend(["--prune", p.as_str()]);
        }
        let text = tree(&args)?;
        all.extend(cd_tree_names(&text));
        family.extend(family_names(root, &text));
    }
    all.sort();
    all.dedup();
    family.sort();
    family.dedup();
    Some((all, family))
}

/// The packages' names in `cargo tree --prefix none --format {p}` lines (`name v1.2.3 (path)`,
/// `name v1.2.3 (*)` when shown before).
fn cd_tree_names(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.split_whitespace().next()).filter(|n| !n.is_empty()).map(str::to_string).collect()
}

#[test]
fn names_from_cargo_tree() {
    assert_eq!(cd_tree_names("phai v0.1.0 (D:\\phai-os\\crates\\phai)\nlibc v0.2.1\nphai-json v0.1.0 (D:\\x) (*)\n\n"), ["phai", "libc", "phai-json"]);
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The `unsafe` in a file's code (not its comments), and those with no reason written by them.
fn unsafe_in(text: &str) -> (usize, Vec<usize>) {
    let lines: Vec<&str> = text.lines().collect();
    let (mut n, mut bare) = (0, Vec::new());
    // Said once for all the functions of the file; a block or an impl in it still says its own.
    let whole = lines.iter().take_while(|l| l.starts_with("//!")).any(|l| l.trim_end() == "//! # Safety");
    for (i, l) in lines.iter().enumerate() {
        let code = l.split("//").next().unwrap_or("");
        let found = ["unsafe {", "unsafe fn", "unsafe impl", "unsafe extern"].iter().map(|k| code.matches(k).count()).sum::<usize>();
        if found == 0 {
            continue;
        }
        n += found;
        if whole && code.matches("unsafe fn").count() + code.matches("unsafe extern \"C\" fn").count() == found {
            continue;
        }
        let above = lines[i.saturating_sub(6)..=i].join("\n");
        if !above.contains("SAFETY") && !above.contains("# Safety") {
            bare.push(i + 1);
        }
    }
    (n, bare)
}

#[test]
fn a_file_may_say_its_reason_once_for_its_functions() {
    let one = "pub unsafe fn a() {}\nunsafe extern \"C\" fn b() {}\nfn c() { unsafe { a() } }\n";
    assert_eq!(unsafe_in(one), (3, vec![1, 2, 3]));
    assert_eq!(unsafe_in(&format!("//! x\n//! # Safety\n//! why\n{}{one}", "\n".repeat(9))), (3, vec![15]));
    assert_eq!(unsafe_in(&format!("use x;\n//! # Safety\n{}{one}", "\n".repeat(9))).1.len(), 3);
}

/// What is wrong in docs/parts.md: its rows are `| [`NAME`](../crates/NAME/) | what it does | a note, or - |`.
fn parts_wrong(crates: &[String], text: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| l.starts_with("| [`")) {
        let cells: Vec<&str> = l.trim_matches('|').split('|').map(str::trim).collect();
        let name = cells[0].trim_start_matches("[`").split('`').next().unwrap_or("");
        if cells[0] != format!("[`{name}`](../crates/{name}/)") {
            wrong.push(format!("{name}: its link is another's"));
        }
        if cells.len() != 3 || cells[1..].iter().any(|c| c.is_empty()) {
            wrong.push(format!("{name}: a row is a link, what it does, and a note (or -)"));
        }
        if seen.contains(&name) {
            wrong.push(format!("{name}: twice"));
        } else if !crates.iter().any(|c| c == name) {
            wrong.push(format!("{name}: no such crate"));
        }
        seen.push(name);
    }
    wrong.extend(crates.iter().filter(|c| !seen.contains(&c.as_str())).map(|c| format!("{c}: not in the list")));
    wrong
}

#[test]
fn the_list_of_parts_is_the_crates() {
    let crates = ["phai-a".to_string(), "phai-b".to_string()];
    let row = |n: &str| format!("| [`{n}`](../crates/{n}/) | ทำงาน | - |\n");
    assert!(parts_wrong(&crates, &format!("# หัว\n| ชิ้น | ทำอะไร | หมายเหตุ |\n|---|---|---|\n{}{}", row("phai-a"), row("phai-b"))).is_empty());
    assert_eq!(parts_wrong(&crates, &row("phai-a")), ["phai-b: not in the list"]);
    assert_eq!(parts_wrong(&crates[..1], &(row("phai-a") + &row("phai-old"))), ["phai-old: no such crate"]);
    assert_eq!(parts_wrong(&crates[..1], &(row("phai-a") + &row("phai-a"))), ["phai-a: twice"]);
    assert_eq!(parts_wrong(&crates[..1], "| [`phai-a`](../crates/phai-b/) | ทำงาน | - |"), ["phai-a: its link is another's"]);
    assert_eq!(parts_wrong(&crates[..1], "| [`phai-a`](../crates/phai-a/) | ทำงาน | |").len(), 1);
    assert_eq!(parts_wrong(&crates[..1], "").len(), 1);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(args.iter().find(|a| !a.starts_with("--") && args.iter().position(|x| x == "--packages").map_or(true, |i| args.get(i + 1) != Some(a))).cloned().unwrap_or_else(|| ".".into()));
    // whole, as cargo writes the paths it names ("." would have no repository beside it)
    let root: PathBuf = std::env::current_dir().map(|d| d.join(&root)).unwrap_or(root).components().collect();
    let packages = args.iter().position(|a| a == "--packages").and_then(|i| args.get(i + 1));
    let mut failed = false;
    let mut say = |ok: bool, rule: &str, what: String| {
        println!("{} rule {rule}: {what}", if ok { "PASS" } else { "FAIL" });
        failed |= !ok;
    };

    let mut crates: Vec<(String, PathBuf)> = std::fs::read_dir(root.join("crates"))
        .map(|d| d.flatten().filter(|e| e.path().join("Cargo.toml").exists()).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect())
        .unwrap_or_default();
    crates.sort();

    // rule 1
    let undocumented: Vec<&str> = crates
        .iter()
        .filter(|(_, p)| {
            let first = ["src/lib.rs", "src/main.rs"].iter().filter_map(|f| std::fs::read_to_string(p.join(f)).ok()).next().unwrap_or_default();
            !first.trim_start().starts_with("//!")
        })
        .map(|(n, _)| n.as_str())
        .collect();
    say(undocumented.is_empty(), "1", if undocumented.is_empty() { format!("all {} crates say what they are and what they follow", crates.len()) } else { format!("no opening documentation: {}", undocumented.join(", ")) });

    // the list of parts
    let names: Vec<String> = crates.iter().map(|(n, _)| n.clone()).collect();
    let wrong = parts_wrong(&names, &std::fs::read_to_string(root.join("docs/parts.md")).unwrap_or_default());
    say(wrong.is_empty(), "parts", if wrong.is_empty() { format!("docs/parts.md names all {} crates", names.len()) } else { format!("docs/parts.md: {}", wrong.join("; ")) });

    // rule 2
    let mut c_code: Vec<String> = Vec::new();
    for (n, p) in &crates {
        if let Ok(b) = std::fs::read_to_string(p.join("build.rs")) {
            if ["cc::Build", "\"cc\"", "\"gcc\"", "\"clang\"", "cmake"].iter().any(|k| b.contains(k)) {
                c_code.push(format!("{n}/build.rs compiles C"));
            }
        }
        let mut files = Vec::new();
        rs_files(&p.join("src"), &mut files);
        for f in files {
            let t = std::fs::read_to_string(&f).unwrap_or_default();
            for l in t.lines().map(str::trim).filter(|l| l.starts_with("#[link(")) {
                let lib = l.split('"').nth(1).unwrap_or("");
                if !SYSTEM_LIBS.contains(&lib) {
                    c_code.push(format!("{}: {}", f.display(), l.trim()));
                }
            }
        }
    }
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).unwrap_or_default();
    let mut names: Vec<(String, bool)> = Vec::new();
    for block in lock.split("[[package]]").skip(1) {
        let name = block.lines().find_map(|l| l.strip_prefix("name = ")).map(|s| s.trim_matches('"').to_string()).unwrap_or_default();
        names.push((name, block.contains("\nsource = ")));
    }
    // Cargo.lock holds every optional crate too (phai-surface's `gpu` feature brings wgpu for
    // Phai Studio on Windows, off on Phai OS): rules 2 and 3 judge what the CDs build, as cargo
    // resolves it for both musl targets with their default features; the rest is named, not failed
    let built = cd_crates(&root, &[]);
    let family = built.as_ref().map(|(_, f)| f.clone()).unwrap_or_default();
    let built_names = built.map(|(b, _)| b);
    let mut only_in_lock: Vec<String> = Vec::new();
    if let Some(b) = &built_names {
        only_in_lock = names.iter().filter(|(n, s)| *s && !b.contains(n)).map(|(n, _)| n.clone()).collect();
        only_in_lock.sort();
        only_in_lock.dedup();
        names.retain(|(n, s)| !*s || b.contains(n));
    }
    // a crate from outside that binds a C library (Phai's own phai-sys is not one; NOT_C's are not)
    c_code.extend(names.iter().filter(|(n, s)| *s && n.ends_with("-sys") && !NOT_C.iter().any(|(c, _)| c == n)).map(|(n, _)| format!("crate {n}")));
    say(c_code.is_empty(), "2", if c_code.is_empty() { "no C: no build.rs compiling C, no -sys crate, no #[link] but libc".into() } else { c_code.join("; ") });

    // rule 3: what phai-os's crates bring; what only Phai's own engines bring is theirs (OWN_ENGINES)
    let mut engines_bring: Vec<String> = Vec::new();
    if built_names.is_some() {
        if let Some((own, _)) = cd_crates(&root, &family) {
            engines_bring = names.iter().filter(|(n, s)| *s && !own.contains(n)).map(|(n, _)| n.clone()).collect();
            engines_bring.sort();
            engines_bring.dedup();
        }
    }
    let outside: Vec<&str> = names.iter().filter(|(n, s)| *s && !ALLOWED.contains(&n.as_str()) && !engines_bring.contains(n)).map(|(n, _)| n.as_str()).collect();
    let from_outside = names.iter().filter(|(n, s)| *s && !engines_bring.contains(n)).count();
    say(outside.is_empty(), "3", if outside.is_empty() { format!("{} crates built for the CDs, {from_outside} from outside, all allowed", names.len()) } else { format!("from outside and not allowed: {}", outside.join(", ")) });
    if !engines_bring.is_empty() {
        println!("NOTE rule 3: {} crates from outside come only through the family ({}), their repositories' lists: {}", engines_bring.len(), family.join(", "), engines_bring.join(", "));
    }
    if !only_in_lock.is_empty() {
        println!("NOTE rules 2, 3: {} crates from outside are in Cargo.lock only through features the CDs do not build: {}", only_in_lock.len(), only_in_lock.join(", "));
    }

    // rule 5
    let built = root.join("target/x86_64-unknown-linux-musl/release");
    if built.is_dir() {
        let mut sizes: Vec<(u64, String)> = crates
            .iter()
            .filter(|(_, p)| p.join("src/main.rs").exists())
            .filter_map(|(n, _)| {
                // phai-display as the CDs carry it: with the graphics card (desktop/tools/display-gpu.sh),
                // when built
                let dyn_display = root.join("target/dyn/x86_64-unknown-linux-musl/release/phai-display");
                let at = if n == "phai-display" && dyn_display.exists() { dyn_display } else { built.join(n) };
                std::fs::metadata(at).ok().map(|m| (m.len(), n.clone()))
            })
            .collect();
        sizes.sort_by(|a, b| b.cmp(a));
        let total: u64 = sizes.iter().map(|s| s.0).sum();
        let top: Vec<String> = sizes.iter().take(5).map(|(s, n)| format!("{n} {:.1} MB", *s as f64 / 1048576.0)).collect();
        say(total <= BUDGET, "5", format!("{} programs, {:.1} MB of {} (largest: {})", sizes.len(), total as f64 / 1048576.0, BUDGET / 1048576, top.join(", ")));
    } else {
        println!("SKIP rule 5: nothing built for musl yet");
    }

    // rule 6
    let (mut total, mut windows) = (0, 0);
    let mut bare: Vec<String> = Vec::new();
    let mut readers_bad: Vec<String> = Vec::new();
    let mut per: Vec<String> = Vec::new();
    // this program names the words it looks for: its own source is not counted
    for (n, p) in crates.iter().filter(|(n, _)| n != "phai-clean") {
        let mut files = Vec::new();
        rs_files(&p.join("src"), &mut files);
        let mut here = 0;
        for f in &files {
            let rel = f.strip_prefix(root.join("crates")).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let (k, b) = unsafe_in(&std::fs::read_to_string(f).unwrap_or_default());
            if WINDOWS_ONLY.contains(&rel.as_str()) {
                windows += k;
                continue;
            }
            here += k;
            bare.extend(b.into_iter().map(|line| format!("{rel}:{line}")));
        }
        total += here;
        if here > 0 {
            per.push(format!("{n} {here}"));
        }
        if READERS.contains(&n.as_str()) {
            let lib = std::fs::read_to_string(p.join("src/lib.rs")).unwrap_or_default();
            let src = p.join("src");
            let texts: Vec<(String, String)> = files
                .iter()
                .map(|f| (f.strip_prefix(&src).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default(), std::fs::read_to_string(f).unwrap_or_default()))
                .collect();
            if !reader_keeps_rule6(n, &lib, &texts) {
                readers_bad.push(n.clone());
            }
        }
    }
    say(readers_bad.is_empty(), "6", if readers_bad.is_empty() { format!("the {} readers of text and files forbid unsafe", READERS.len()) } else { format!("readers that do not forbid unsafe: {}", readers_bad.join(", ")) });
    say(bare.is_empty(), "6", if bare.is_empty() { format!("{total} unsafe on the machine, each with its reason ({}); {windows} more in Windows-only code", per.join(", ")) } else { format!("unsafe with no reason by it: {}", bare.join(", ")) });

    // rules 7 and 8
    match packages {
        Some(f) => match std::fs::read_to_string(f) {
            Ok(text) => {
                let pieces = phai_sys::clean::parse_apk_db_or_list(&text);
                let unnamed: Vec<&str> = pieces.iter().filter(|p| p.license.trim().is_empty()).map(|p| p.name.as_str()).collect();
                let l = phai_sys::clean::count(&pieces, 0);
                say(unnamed.is_empty(), "8", if unnamed.is_empty() { format!("{} pieces, each with its licence and level", pieces.len()) } else { format!("no licence: {}", unnamed.join(", ")) });
                println!("INFO rule 7: {} under a GPL; levels: {} Rust, {} C/C++, {} firmware", l.gpl, l.rust, l.c, l.binary);
            }
            Err(e) => say(false, "8", format!("{f}: {e}")),
        },
        None => println!("SKIP rules 7, 8: no --packages list (the CD build gives it)"),
    }
    println!("SKIP rule 4: measured on a running machine (24 hours of its packets)");
    if failed {
        std::process::exit(1);
    }
}
