//! Builds the colour icons of `ribbon-icons/` into phai-surface: a list of (name, SVG) made from
//! the folder, so an icon added there is in the next build without a line of code.

use std::fmt::Write;

fn main() {
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it")).join("ribbon-icons");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<(String, std::path::PathBuf)> = std::fs::read_dir(&dir)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "svg")).filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p))).collect())
        .unwrap_or_default();
    names.sort();
    let mut out = String::from("/// Every colour icon: its name (the file's) and its SVG.\npub const ICONS: &[(&str, &str)] = &[\n");
    for (name, path) in &names {
        println!("cargo:rerun-if-changed={}", path.display());
        let _ = writeln!(out, "    ({name:?}, include_str!({:?})),", path.display().to_string());
    }
    out.push_str("];\n");
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").expect("cargo sets it")).join("ribbon_icons.rs");
    std::fs::write(dest, out).expect("write the icons' list");
}
