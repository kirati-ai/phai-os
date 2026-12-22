//! `phai-center`, ศูนย์โปรแกรม: what the machine has, and Phai's signed updates found on a flash
//! drive or in Downloads (blueprint 8.2; the trial's update page). Its window is a Phai Studio
//! form (center.phf), run by phai-app.
//!
//! `phai-center --picture OUT.png [updates|windows] [--light] [--edition server|desktop] [--scale 2]` draws the
//! window to a PNG (on Windows too); `--edition` lists what that edition's CD installs (one program and one form
//! for both editions: only the programs differ).

mod center;
mod center_ui;
mod icons;
mod updates;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.iter().position(|a| a == "--picture").and_then(|i| args.get(i + 1).cloned());
    let release = std::fs::read_to_string("/etc/phai-release").unwrap_or_else(|_| "PRETTY_NAME=\"Phai Desktop\"\nVERSION_ID=0.1.0\nVARIANT_ID=desktop\n".into());
    let edition = args.iter().position(|a| a == "--edition").and_then(|i| args.get(i + 1).cloned());
    let release = match edition.as_deref() {
        Some("server") => "PRETTY_NAME=\"Phai Server 1.0.0\"\nVERSION_ID=1.0.0\nVARIANT_ID=server\n".to_string(),
        Some(_) => "PRETTY_NAME=\"Phai Desktop 1.0.0\"\nVERSION_ID=1.0.0\nVARIANT_ID=desktop\n".to_string(),
        None => release,
    };
    if let Some(s) = args.iter().position(|a| a == "--scale").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<f32>().ok()) {
        phai_ui::drawn::set_scale(s);
    }
    let mut c = center::Center::new(&release);
    if let Some(e) = edition.as_deref() {
        c.set_ours(center::edition_programs(e), 0);
    }
    if args.iter().any(|a| a == "updates") {
        c.show(1);
    }
    if args.iter().any(|a| a == "windows") {
        // a picture of the page as a machine with Wine has it; a window without Wine opens on the first page
        c.wine |= out.is_some();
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
