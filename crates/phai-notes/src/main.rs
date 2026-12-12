//! `phai-notes [FILE]`, สมุดจด: Phai Desktop's notepad (blueprint 8.2), where people first type
//! Thai. Its window is a Phai Studio form (notes.phf), run by phai-app. With no FILE: สมุดจด.txt in
//! the person's เอกสาร folder (or home).
//!
//! `phai-notes --picture OUT.png [FILE]` draws the window to a PNG (on Windows too);
//! `--menu file` with its menu bar's ไฟล์ open, `--scale 2` at 200 %.

mod notes;
mod notes_ui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let picture = args.iter().position(|a| a == "--picture").map(|i| args.get(i + 1).cloned().unwrap_or_else(|| "phai-notes.png".into()));
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned());
    let (menu, scale) = (after("--menu"), after("--scale").and_then(|s| s.parse::<f32>().ok()));
    let file = args.iter().enumerate().find(|(i, a)| !a.starts_with("--") && !matches!(args.get(i.wrapping_sub(1)).map(String::as_str), Some("--picture" | "--menu" | "--scale" | "--draft"))).map(|(_, a)| std::path::PathBuf::from(a));
    let file = file.unwrap_or_else(|| notes::next_name(&notes::folder(), true).with_file_name("สมุดจด.txt"));
    let mut n = notes::Notes::open(file);
    // opened again as the machine's keeper: what was typed in the window before
    if let Some(d) = after("--draft") {
        n.take_draft(std::path::Path::new(&d));
    }
    if let Some(out) = picture {
        use phai_ui::drawn::Program;
        if let Some(name) = menu {
            let area = phai_surface::Rect::new(0, 0, 640, 480);
            if let Some((_, _, _, title)) = notes_ui::FORM.bar_hit(area, n.live(), 20, 16).filter(|h| h.2 == name) {
                n.live_mut().menu = n.menu_named(&name).map(|items| phai_surface::Menu::from_bar(items, &name, title));
            }
        }
        if let Some(s) = scale {
            phai_ui::drawn::set_scale(s);
        }
        let c = phai_ui::drawn::picture_scaled(&mut n, None);
        if let Err(e) = phai_ui::drawn::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("phai-notes: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run("สมุดจดไผ่ · Phai Notes", "phai-notes", &mut n) {
        eprintln!("phai-notes: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-notes runs on Phai Desktop; here: phai-notes --picture OUT.png [FILE]");
}
