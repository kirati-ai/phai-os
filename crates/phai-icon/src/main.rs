//! `phai-icon`: check icon files, and draw them to PNG (docs/icons.md). Console words are English.

use std::process::ExitCode;

const USAGE: &str = "\
phai-icon - Phai's icons (docs/icons.md)

Usage:
  phai-icon check FILE...              say what in each file is outside the subset, by line
  phai-icon draw FILE SIZE OUT.png [RRGGBB]
                                       draw FILE at SIZE x SIZE pixels (colour 000000)
  phai-icon sheet DIR OUT SIZE...      draw every icon of DIR at each SIZE into OUT/SIZE/NAME.png
";

fn kind_of(path: &str) -> phai_icon::Kind {
    let p = path.replace('\\', "/");
    // the mark and the program icons in colour (assets/apps) may use fixed colours
    if p.contains("/mark/") || p.contains("/apps/") {
        phai_icon::Kind::Mark
    } else {
        phai_icon::Kind::Icon
    }
}

fn load(path: &str) -> Result<phai_icon::Icon, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    phai_icon::read(&text, kind_of(path)).map_err(|ps| ps.iter().map(|p| format!("{path}: {p}")).collect::<Vec<_>>().join("\n"))
}

fn colour(s: Option<&String>) -> Result<(u8, u8, u8), String> {
    let Some(s) = s else { return Ok((0, 0, 0)) };
    let h = s.trim_start_matches('#');
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{s:?} is not RRGGBB"));
    }
    let x = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    Ok((x(0), x(2), x(4)))
}

fn draw_to(icon: &phai_icon::Icon, size: usize, out: &std::path::Path, c: (u8, u8, u8)) -> Result<(), String> {
    let img = phai_icon::draw::draw(icon, size, size, c);
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(out, phai_icon::png::encode(&img)).map_err(|e| format!("{}: {e}", out.display()))
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("check") if args.len() > 1 => {
            let mut bad = 0;
            for f in &args[1..] {
                if let Err(e) = load(f) {
                    eprintln!("{e}");
                    bad += 1;
                }
            }
            if bad > 0 {
                return Err(format!("{bad} of {} files are outside the subset", args.len() - 1));
            }
            println!("{} files: all in the subset", args.len() - 1);
            Ok(())
        }
        Some("draw") if args.len() >= 4 => {
            let size: usize = args[2].parse().ok().filter(|s| (1..=1024).contains(s)).ok_or("SIZE is 1 to 1024")?;
            draw_to(&load(&args[1])?, size, std::path::Path::new(&args[3]), colour(args.get(4))?)
        }
        Some("sheet") if args.len() >= 4 => {
            let dir = std::path::Path::new(&args[1]);
            let out = std::path::Path::new(&args[2]);
            let mut names: Vec<String> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".svg")).collect();
            names.sort();
            for s in &args[3..] {
                let size: usize = s.parse().map_err(|_| format!("size {s:?}"))?;
                for n in &names {
                    // the 16 px file at 16, the 24-unit file at every other size (docs/icons.md 2)
                    let small = dir.join("16").join(n);
                    let src = if size == 16 && small.exists() { small } else { dir.join(n) };
                    let icon = load(&src.to_string_lossy())?;
                    draw_to(&icon, size, &out.join(s).join(n.replace(".svg", ".png")), (0, 0, 0))?;
                }
            }
            println!("{} icons at {} sizes", names.len(), args.len() - 3);
            Ok(())
        }
        _ => Err(USAGE.trim_end().to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-icon: {e}");
            ExitCode::FAILURE
        }
    }
}
