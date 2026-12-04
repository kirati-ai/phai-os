//! `phai-notes [FILE]`, สมุดจด: Phai Desktop's notepad (blueprint 8.2), where people first type
//! Thai. Its window is a Phai Studio form (notes.phf), run by phai-app. With no FILE: สมุดจด.txt in
//! the person's เอกสาร folder (or home).
//!
//! `phai-notes --picture OUT.png [FILE]` draws the window to a PNG (on Windows too).

mod notes;
mod notes_ui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let picture = args.iter().position(|a| a == "--picture").map(|i| args.get(i + 1).cloned().unwrap_or_else(|| "phai-notes.png".into()));
    let file = args.iter().enumerate().find(|(i, a)| !a.starts_with("--") && picture.as_ref().is_none_or(|p| args.get(i.wrapping_sub(1)).map(String::as_str) != Some("--picture") || *a != p)).map(|(_, a)| std::path::PathBuf::from(a));
    let file = file.unwrap_or_else(|| notes::next_name(&notes::folder(), true).with_file_name("สมุดจด.txt"));
    let mut n = notes::Notes::open(file);
    if let Some(out) = picture {
        let c = phai_app::picture(&mut n, None);
        if let Err(e) = phai_app::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("phai-notes: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_app::run("สมุดจด", "phai-notes", &mut n) {
        eprintln!("phai-notes: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-notes runs on Phai Desktop; here: phai-notes --picture OUT.png [FILE]");
}
