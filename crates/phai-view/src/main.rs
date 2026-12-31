//! `phai-view [PICTURE | FOLDER]`, ดูรูป: Phai Desktop's picture viewer (blueprint 8.2). PNG and
//! JPEG read by phai-image from their specifications; its window is a Phai Studio form
//! (view.phf), run by phai-app. With nothing given: the person's รูปภาพ folder (or home).
//!
//! `phai-view --picture OUT.png [PICTURE] [--light]` draws the window to a PNG (on Windows too).

mod view;
mod view_ui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.iter().position(|a| a == "--picture").and_then(|i| args.get(i + 1).cloned());
    let given = args.iter().filter(|a| !a.starts_with("--") && Some(*a) != out.as_ref()).last().map(std::path::PathBuf::from);
    let path = given.unwrap_or_else(|| {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
        // the person's pictures by its name on the disk (user-dirs.dirs; people see รูปภาพ), an older home's Thai one after it
        ["Pictures", "รูปภาพ"].map(|n| home.join(n)).into_iter().find(|p| p.is_dir()).unwrap_or(home)
    });
    let mut v = view::View::open(&path);
    if let Some(out) = out {
        if args.iter().any(|a| a == "--light") {
            let light = phai_surface::look::Look { mode: phai_surface::look::Mode::Light, ..Default::default() };
            phai_surface::look::set(Some(&light), 12, None);
        }
        let c = phai_ui::drawn::picture_scaled(&mut v, None);
        if let Err(e) = phai_ui::drawn::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("phai-view: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run("ดูรูปไผ่ · Phai Photos", "phai-view", &mut v) {
        eprintln!("phai-view: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-view runs on Phai Desktop; here: phai-view --picture OUT.png [PICTURE]");
}
