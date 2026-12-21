//! `phai-icon`: check icon files, and draw them to PNG (docs/icons.md). Console words are English.

use std::process::ExitCode;

const USAGE: &str = "\
phai-icon - Phai's icons (docs/icons.md)

Usage:
  phai-icon check FILE...              say what in each file is outside the subset, by line
                                       (in a folder cursors/: fixed colours, and a hotspot)
  phai-icon draw FILE SIZE OUT.png [RRGGBB]
                                       draw FILE at SIZE x SIZE pixels (colour 000000)
  phai-icon ico FILE OUT.ico           a program's icon in colour drawn at 16 to 256 pixels into
                                       an .ico (what Cargo.toml's [package.metadata.phai] icon names)
  phai-icon sheet DIR OUT SIZE...      draw every icon of DIR at each SIZE into OUT/SIZE/NAME.png
  phai-icon contact DIR OUT.png SIZE...
                                       every icon of DIR at each SIZE in one picture, in rows, on a
                                       dark ground (left) and a light one (right), to look at all
";

fn kind_of(path: &str) -> phai_icon::Kind {
    // the whole path, so a bare name given inside ribbon-icons/ is known by its folder too
    let full = std::fs::canonicalize(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string());
    let p = full.replace('\\', "/");
    // a program's logo (a file named *-logo.svg) and the colour icons of a ribbon (a folder
    // ribbon-icons/) may use gradients, defs and use too
    if p.ends_with("-logo.svg") || p.contains("/ribbon-icons/") {
        return phai_icon::Kind::Logo;
    }
    // the mark, the program icons in colour (assets/apps), the cursors and the flags beside a
    // language's name (assets/flags) may use fixed colours
    if p.contains("/mark/") || p.contains("/apps/") || p.contains("/cursors/") || p.contains("/flags/") {
        phai_icon::Kind::Mark
    } else {
        phai_icon::Kind::Icon
    }
}

fn load(path: &str) -> Result<phai_icon::Icon, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    // a cursor (in a folder named cursors) also needs its hotspot inside it
    if kind_of(path) == phai_icon::Kind::Mark && path.replace(std::path::MAIN_SEPARATOR, "/").contains("/cursors/") {
        return phai_icon::cursor::read_cursor(&text).map(|c| c.icon).map_err(|ps| ps.iter().map(|p| format!("{path}: {p}")).collect::<Vec<_>>().join("\n"));
    }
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
    std::fs::write(out, phai_image::png::encode(&img)).map_err(|e| format!("{}: {e}", out.display()))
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
        Some("ico") if args.len() >= 3 => {
            let text = std::fs::read_to_string(&args[1]).map_err(|e| format!("{}: {e}", args[1]))?;
            let ico = phai_icon::ico::from_svg(&text).map_err(|e| format!("{}:
{e}", args[1]))?;
            std::fs::write(&args[2], &ico).map_err(|e| format!("{}: {e}", args[2]))?;
            println!("{}: {} pictures, {} bytes", args[2], phai_icon::ico::SIZES.len(), ico.len());
            Ok(())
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
        Some("contact") if args.len() >= 4 => contact(std::path::Path::new(&args[1]), std::path::Path::new(&args[2]), &args[3..]),
        _ => Err(USAGE.trim_end().to_string()),
    }
}

/// Every icon of `dir` at each size, one row per size, wrapped at 12 a row: on Phai's dark ground
/// on the left and a light one on the right, so a colour icon is seen on both at once.
fn contact(dir: &std::path::Path, out: &std::path::Path, sizes: &[String]) -> Result<(), String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".svg")).collect();
    names.sort();
    let icons: Vec<phai_icon::Icon> = names.iter().map(|n| load(&dir.join(n).to_string_lossy())).collect::<Result<_, _>>()?;
    let sizes: Vec<usize> = sizes.iter().map(|s| s.parse().ok().filter(|s| (8..=256).contains(s)).ok_or(format!("size {s:?}"))).collect::<Result<_, _>>()?;
    const PER_ROW: usize = 12;
    let rows_of = |n: usize| n.div_ceil(PER_ROW).max(1);
    let cell = |s: usize| s + s / 2;
    let half_w = sizes.iter().map(|&s| cell(s) * PER_ROW.min(icons.len().max(1))).max().unwrap_or(0) + 16;
    let h: usize = sizes.iter().map(|&s| cell(s) * rows_of(icons.len()) + 8).sum::<usize>() + 8;
    let w = half_w * 2;
    let mut img = phai_icon::draw::Image { width: w, height: h, rgba: vec![0; w * h * 4] };
    for y in 0..h {
        for x in 0..w {
            let c: [u8; 3] = if x < half_w { [0x0d, 0x24, 0x1b] } else { [0xf3, 0xf6, 0xf4] };
            img.rgba[(y * w + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    let mut top = 8;
    for &s in &sizes {
        for (i, icon) in icons.iter().enumerate() {
            let (cx, cy) = ((i % PER_ROW) * cell(s) + 8, top + (i / PER_ROW) * cell(s));
            // `currentColor` as a theme's words are: light on the dark ground, dark on the light
            for (half, ink) in [(0, (0xe6, 0xf2, 0xec)), (half_w, (0x1f, 0x2d, 0x27))] {
                let pic = phai_icon::draw::draw(icon, s, s, ink);
                for y in 0..s {
                    for x in 0..s {
                        let src = &pic.rgba[(y * s + x) * 4..][..4];
                        let a = src[3] as u32;
                        let d = &mut img.rgba[((cy + y) * w + half + cx + x) * 4..][..3];
                        for k in 0..3 {
                            d[k] = ((src[k] as u32 * a + d[k] as u32 * (255 - a) + 127) / 255) as u8;
                        }
                    }
                }
            }
        }
        top += cell(s) * rows_of(icons.len()) + 8;
    }
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(out, phai_image::png::encode(&img)).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{} icons at {} sizes, in order: {}", icons.len(), sizes.len(), names.join(" "));
    Ok(())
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

#[cfg(test)]
mod kind_tests {
    use super::kind_of;

    #[test]
    fn folders_that_may_use_colour() {
        assert_eq!(kind_of("assets/flags/th.svg"), phai_icon::Kind::Mark);
        assert_eq!(kind_of("D:\\x\\assets\\flags\\gb.svg"), phai_icon::Kind::Mark);
        assert_eq!(kind_of("assets/apps/clock.svg"), phai_icon::Kind::Mark);
        assert_eq!(kind_of("assets/icons/close.svg"), phai_icon::Kind::Icon);
        assert_eq!(kind_of("assets/apps/sql-logo.svg"), phai_icon::Kind::Logo);
    }
}
