//! `phai-center`, ศูนย์โปรแกรม: what the machine has, and Phai's signed updates found on a flash
//! drive or in Downloads (blueprint 8.2; the trial's update page). Its window is a Phai Studio
//! form (center.phf), run by phai-app.
//!
//! `phai-center --picture OUT.png [updates|windows] [--light]` draws the window to a PNG (on Windows too).

mod center;
mod center_ui;
mod icons;
mod updates;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.iter().position(|a| a == "--picture").and_then(|i| args.get(i + 1).cloned());
    let release = std::fs::read_to_string("/etc/phai-release").unwrap_or_else(|_| "PRETTY_NAME=\"Phai Desktop\"\nVERSION_ID=0.1.0\nVARIANT_ID=desktop\n".into());
    let mut c = center::Center::new(&release);
    if args.iter().any(|a| a == "updates") {
        c.show(1);
    }
    if args.iter().any(|a| a == "windows") {
        c.show(2);
    }
    if let Some(out) = out {
        // `sample`: the update page with an update offered, as a machine shows one; `sample busy`: while it comes
        if args.iter().any(|a| a == "sample") {
            c.sample();
            if args.iter().any(|a| a == "busy") {
                c.heard(updates::Said::Now(updates::Work::Fetching(21 << 20, 48 << 20)));
            }
        }
        if args.iter().any(|a| a == "--light") {
            let light = phai_surface::look::Look { mode: phai_surface::look::Mode::Light, ..Default::default() };
            phai_surface::look::set(Some(&light), 12, None);
        }
        let pic = phai_ui::drawn::picture_scaled(&mut c, None);
        if let Err(e) = phai_ui::drawn::save_png(&pic, std::path::Path::new(&out)) {
            eprintln!("phai-center: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(unix)]
    {
        c.looks = true;
        c.look_on_opening();
    }
    #[cfg(unix)]
    if let Err(e) = phai_ui::drawn::run("ศูนย์โปรแกรมไผ่ · Phai Software", "phai-center", &mut c) {
        eprintln!("phai-center: {e}");
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    eprintln!("phai-center runs on Phai Desktop; here: phai-center --picture OUT.png [updates]");
}
