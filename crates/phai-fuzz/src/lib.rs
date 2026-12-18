//! `phai-fuzz`: Phai's readers given changed inputs until one panics, hangs or dies (a
//! development tool, not on the CDs; nothing downloaded: no cargo-fuzz, no libFuzzer).
//!
//!   phai-fuzz list
//!   phai-fuzz all [--minutes M] [--only a,b] [--seeds DIR] [--out DIR]
//!       every reader M minutes (default 2), in blocks, each block in a child process; it ends
//!       with 1 when anything was found (a release's step stops on it), else 0
//!   phai-fuzz run NAME [--seed S] [--from K] [--iters N] [--seeds DIR] [--out DIR] [--save-each FILE]
//!       one block in this process (what `all` runs)
//!   phai-fuzz replay NAME FILE      one input again, as the reader gets it (for a test)
//!
//! Iteration K of seed S is always the same input (mutate::Rng from S and K), so a finding is
//! made again from two numbers. Found: a panic (caught, the input saved, the run goes on); a hang
//! (no answer in 5 s: the input saved, the block ends); a death (stack overflow, out of memory:
//! the block run again saving each input before it runs, so the one that kills is on disk).
//! Each reader runs on a thread with 2 MiB of stack, as a spawned Rust thread in phaid has.

//!
//! A library too ([`main_with`]): a program that has readers of its own (Phai Browser) runs them
//! through the same mutator and runner, its targets its own.

pub mod mutate;

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const BLOCK: u64 = 20_000;
const HANG: Duration = Duration::from_secs(5);
/// No input grows past this (big seeds keep their own size and some room).
const CAP: usize = 1 << 16;

fn opt<'a>(a: &'a [String], k: &str) -> Option<&'a str> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).map(String::as_str)
}

/// One reader to fuzz.
pub struct Target {
    pub name: &'static str,
    /// Text readers get valid UTF-8 (their inputs are text before they see them).
    pub text: bool,
    pub seeds: fn() -> Vec<Vec<u8>>,
    pub run: fn(&[u8]),
}

/// A seed folder given at run time (`--seeds DIR`: DIR/NAME/*), for files too big to build in.
pub fn extra_seeds(dir: Option<&str>, name: &str) -> Vec<Vec<u8>> {
    let Some(d) = dir else { return Vec::new() };
    std::fs::read_dir(std::path::Path::new(d).join(name)).map(|rd| rd.flatten().filter_map(|e| std::fs::read(e.path()).ok()).collect()).unwrap_or_default()
}

/// The program's readers, and the words before `run` that start this program as a fuzzer again
/// (none for phai-fuzz; `--fuzz` for a program that fuzzes its own readers, as Phai Browser).
static READERS: OnceLock<(fn() -> Vec<Target>, Vec<String>)> = OnceLock::new();

fn targets_all() -> Vec<Target> {
    READERS.get().map(|r| (r.0)()).unwrap_or_default()
}

/// phai-fuzz with `readers` as its targets: `a` the words after the program's own (`list`, `all`,
/// `run`, `replay`), `again` the words that come before them when it starts itself for a block.
/// The exit code to end with.
pub fn main_with(a: &[String], readers: fn() -> Vec<Target>, again: &[&str]) -> i32 {
    let _ = READERS.set((readers, again.iter().map(|s| s.to_string()).collect()));
    match a.first().map(String::as_str) {
        Some("list") => {
            for t in targets_all() {
                println!("{}", t.name);
            }
            0
        }
        Some("run") => run(a),
        Some("all") => all(a),
        Some("replay") => replay(a),
        _ => {
            eprintln!("usage: phai-fuzz list | all [--minutes M] [--only a,b] [--seeds DIR] [--out DIR] | run NAME [--seed S] [--from K] [--iters N] | replay NAME FILE");
            2
        }
    }
}

fn target(name: &str) -> Option<Target> {
    targets_all().into_iter().find(|t| t.name == name)
}

/// The panic's place and words, kept by the hook (nothing printed by it).
static LAST: Mutex<String> = Mutex::new(String::new());

fn run(a: &[String]) -> i32 {
    let Some(t) = a.get(1).and_then(|n| target(n)) else {
        eprintln!("phai-fuzz: which reader? (phai-fuzz list)");
        return 2;
    };
    let seed: u64 = opt(a, "--seed").and_then(|s| s.parse().ok()).unwrap_or(0x5EED);
    let from: u64 = opt(a, "--from").and_then(|s| s.parse().ok()).unwrap_or(0);
    let iters: u64 = opt(a, "--iters").and_then(|s| s.parse().ok()).unwrap_or(BLOCK);
    let out = opt(a, "--out").unwrap_or("fuzz-found").to_string();
    let save_each = opt(a, "--save-each").map(str::to_string);
    let mut seeds: Vec<Vec<u8>> = (t.seeds)();
    seeds.extend(extra_seeds(opt(a, "--seeds"), t.name));
    seeds.retain(|s| !s.is_empty());
    if seeds.is_empty() {
        seeds.push(b"x".to_vec());
    }
    let cap = seeds.iter().map(|s| s.len() * 2).max().unwrap_or(0).max(CAP);
    let _ = std::fs::create_dir_all(&out);
    std::panic::set_hook(Box::new(|info| {
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let words = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        if let Ok(mut l) = LAST.lock() {
            *l = format!("{place}: {}", words.lines().next().unwrap_or(""));
        }
    }));

    let current = Arc::new(Mutex::new(Vec::<u8>::new()));
    let started = Arc::new(AtomicU64::new(0));
    let at_iter = Arc::new(AtomicU64::new(from));
    let done = Arc::new(AtomicBool::new(false));
    let t0 = Instant::now();
    // the watchdog: an input that takes longer than HANG is a hang
    {
        let (current, started, at_iter, done, out, name) = (current.clone(), started.clone(), at_iter.clone(), done.clone(), out.clone(), t.name);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            if done.load(Ordering::SeqCst) {
                return;
            }
            let s = started.load(Ordering::SeqCst);
            let now = t0.elapsed().as_millis() as u64;
            if s > 0 && now.saturating_sub(s) > HANG.as_millis() as u64 {
                let it = at_iter.load(Ordering::SeqCst);
                let file = format!("{out}/{name}-hang-{it}.bin");
                let _ = std::fs::write(&file, &*current.lock().unwrap_or_else(|e| e.into_inner()));
                println!("HANG  {name} iter={it} seed={seed}: no answer in {} s (saved {file})", HANG.as_secs());
                let _ = std::io::stdout().flush();
                std::process::exit(3);
            }
        });
    }
    let text = t.text;
    let runner = t.run;
    let name = t.name;
    let worker = std::thread::Builder::new().stack_size(2 << 20).spawn(move || {
        let mut found: Vec<String> = Vec::new();
        for it in from..from + iters {
            let mut rng = mutate::Rng::new(seed ^ it.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let input = mutate::input(&seeds, &mut rng, text, cap);
            if let Some(f) = &save_each {
                let _ = std::fs::write(f, &input);
            }
            *current.lock().unwrap_or_else(|e| e.into_inner()) = input.clone();
            at_iter.store(it, Ordering::SeqCst);
            started.store(t0.elapsed().as_millis().max(1) as u64, Ordering::SeqCst);
            let r = std::panic::catch_unwind(|| runner(&input));
            started.store(0, Ordering::SeqCst);
            if r.is_err() {
                let what = LAST.lock().map(|l| l.clone()).unwrap_or_default();
                let place = what.split(": ").next().unwrap_or("").to_string();
                if !found.contains(&place) {
                    found.push(place);
                    let file = format!("{out}/{name}-panic-{it}.bin");
                    let _ = std::fs::write(&file, &input);
                    println!("PANIC {name} iter={it} seed={seed}: {what} (saved {file})");
                    let _ = std::io::stdout().flush();
                }
            }
        }
        found.len()
    });
    let panics = worker.and_then(|w| w.join().map_err(|_| std::io::Error::other("worker"))).unwrap_or(0);
    done.store(true, Ordering::SeqCst);
    println!("DONE  {name} iters={from}..{} in {:.1} s, {panics} kinds of panic", from + iters, t0.elapsed().as_secs_f64());
    0
}

fn all(a: &[String]) -> i32 {
    let minutes: f64 = opt(a, "--minutes").and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let only: Option<Vec<String>> = opt(a, "--only").map(|s| s.split(',').map(str::to_string).collect());
    let out = opt(a, "--out").unwrap_or("fuzz-found").to_string();
    let seeds_dir = opt(a, "--seeds").map(str::to_string);
    let me = std::env::current_exe().expect("this program");
    let mut summary = Vec::new();
    let mut found_all = 0usize;
    for (k, t) in targets_all().into_iter().enumerate() {
        if only.as_ref().is_some_and(|o| !o.iter().any(|n| n == t.name)) {
            continue;
        }
        let seed = 0x5EED_0000 + k as u64;
        let t0 = Instant::now();
        let (mut from, mut found) = (0u64, 0usize);
        while t0.elapsed().as_secs_f64() < minutes * 60.0 {
            let mut args: Vec<String> = vec!["run".into(), t.name.into(), "--seed".into(), seed.to_string(), "--from".into(), from.to_string(), "--iters".into(), BLOCK.to_string(), "--out".into(), out.clone()];
            if let Some(d) = &seeds_dir {
                args.extend(["--seeds".into(), d.clone()]);
            }
            let pre = READERS.get().map(|r| r.1.clone()).unwrap_or_default();
            let o = std::process::Command::new(&me).args(&pre).args(&args).output();
            let Ok(o) = o else { break };
            let text = String::from_utf8_lossy(&o.stdout);
            for l in text.lines().filter(|l| l.starts_with("PANIC") || l.starts_with("HANG")) {
                println!("{l}");
                found += 1;
            }
            let code = o.status.code();
            if code != Some(0) && code != Some(3) {
                // it died: the block again, each input saved first, to find the one
                let file = format!("{out}/{}-death-{from}.bin", t.name);
                let mut again = args.clone();
                again.extend(["--save-each".into(), file.clone()]);
                let o2 = std::process::Command::new(&me).args(&pre).args(&again).output();
                let why = o2.as_ref().map(|o| String::from_utf8_lossy(&o.stderr).lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("").to_string()).unwrap_or_default();
                println!("DEATH {} block {from}: {} ({why}) (the last input saved {file})", t.name, code.map(|c| format!("exit {c}")).unwrap_or_else(|| "killed".into()));
                found += 1;
            }
            let _ = std::io::stdout().flush();
            from += BLOCK;
        }
        found_all += found;
        let line = format!("{:<14} {:>9} inputs in {:>5.1} min, {found} found", t.name, from, t0.elapsed().as_secs_f64() / 60.0);
        println!("....  {line}");
        summary.push(line);
    }
    println!("==== phai-fuzz all");
    for l in &summary {
        println!("{l}");
    }
    // what a script (a release's fuzzing) reads: anything found is a stop
    i32::from(found_all > 0)
}

fn replay(a: &[String]) -> i32 {
    let (Some(t), Some(f)) = (a.get(1).and_then(|n| target(n)), a.get(2)) else {
        eprintln!("usage: phai-fuzz replay NAME FILE");
        return 2;
    };
    let b = std::fs::read(f).unwrap_or_default();
    let t0 = Instant::now();
    (t.run)(&b);
    println!("{}: {} bytes, no panic, {:.3} s", t.name, b.len(), t0.elapsed().as_secs_f64());
    0
}
