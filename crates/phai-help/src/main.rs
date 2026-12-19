//! `phai-help [PAGE]`, คู่มือ: Phai Desktop's guide in Thai, read without the internet (blueprint
//! 8.2). Its window is a Phai Studio form (help.phf), run by phai-app. PAGE: start, windows,
//! thai, files, exe or trouble.
//!
//! `phai-help --picture OUT.png [PAGE] [--light]` draws the window to a PNG (on Windows too).

mod help;
mod help_ui;
mod pages;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.iter().position(|a| a == "--picture").and_then(|i| args.get(i + 1).cloned());
    let page = args.iter().find_map(|a| pages::PAGES.iter().position(|(id, _)| id == a)).unwrap_or(0);
    let mut h = help::Help::new(page);
    if let Some(out) = out {
        if args.iter().any(|a| a == "--light") {
            let light = phai_surface::look::Look { mode: phai_surface::look::Mode::Light, ..Default::default() };
            phai_surface::look::set(Some(&light), 12, None);
        }
        let c = phai_ui::drawn::picture_scaled(&mut h, None);
        if let Err(e) = phai_ui::drawn::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("phai-help: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run("คู่มือไผ่ · Phai Guide", "phai-help", &mut h) {
        eprintln!("phai-help: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-help runs on Phai Desktop; here: phai-help --picture OUT.png [PAGE]");
}
