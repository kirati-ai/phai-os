//! `phai-files [FOLDER]`, ไฟล์: Phai Desktop's file manager, as Windows' File Explorer is (the
//! owner, 2026-12-07). Its window is a Phai Studio form (files.phf), run by phai-app. With no
//! FOLDER: the person's home.
//!
//! `phai-files --picture OUT.png [FOLDER]` draws the window to a PNG (on Windows too);
//! `--view details|l|xl|m|s|list|tiles|content`, `--choose NAME`, `--menu view|sort|new|more|columns`,
//! `--pane` (the details pane open), `--scale 2` (200 %); `--properties PATH --tab 1` คุณสมบัติ at สิทธิ์.
//! `phai-files คนในเครื่อง` opens at คนในเครื่อง; `phai-files --people view|edit|hide FOLDER` opens a
//! folder of the person's home to the people of the machine, or closes it (what the right button's
//! menu does), telling what it did.

mod files;
mod files_ui;
mod fsys;
mod options;
mod options_ui;
mod props;
mod props_ui;
mod settings;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned());
    let valued = ["--picture", "--view", "--choose", "--menu", "--scale", "--people", "--tab"];
    let folder = args.iter().enumerate().find(|(i, a)| !a.starts_with("--") && !(*i > 0 && valued.contains(&args[i - 1].as_str()))).map(|(_, a)| PathBuf::from(a));
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    // no folder asked for: เครื่องนี้, as Explorer opens at This PC (the owner, 2026-12-14)
    let start = match folder {
        Some(f) if f.as_os_str() == files::PEOPLE => files::Loc::People,
        Some(f) => files::Loc::Dir(f),
        None => files::Loc::Machine,
    };
    if let Some(s) = after("--scale").and_then(|s| s.parse::<f32>().ok()) {
        phai_ui::drawn::set_scale(s);
    }
    // the Server's shares, as root (phai-display runs this after the owner's password)
    for (flag, on) in [("--share", true), ("--unshare", false)] {
        if let Some(dir) = after(flag) {
            let dir = PathBuf::from(dir);
            if on && !dir.is_dir() {
                eprintln!("phai-files: {}: not a folder", dir.display());
                std::process::exit(1);
            }
            let _ = std::fs::create_dir_all("/etc/phai");
            let text = std::fs::read_to_string(fsys::SHARES_FILE).unwrap_or_default();
            if let Err(e) = std::fs::write(fsys::SHARES_FILE, fsys::shares_with(&text, &dir, on)) {
                eprintln!("phai-files: {}: {e}", fsys::SHARES_FILE);
                std::process::exit(1);
            }
            return;
        }
    }
    // at login, as the person (phai-display): what they opened to the people of the machine
    // settled, สาธารณะ opened to look at the first time (docs/people-files.md 5)
    if args.iter().any(|a| a == "--people-login") {
        #[cfg(unix)]
        if let (Some(h), Some(g)) = (fsys::my_home(), fsys::people_gid()) {
            let public = phai_sys::home::folders_of(&h).into_iter().find(|f| f.1 == "XDG_PUBLICSHARE_DIR").map(|f| f.0);
            let stop = std::sync::atomic::AtomicBool::new(false);
            match phai_sys::share::at_login(&h, g, public.as_deref(), &stop) {
                Ok(d) => {
                    for (p, why) in d.failed.iter().take(20) {
                        eprintln!("phai-files: {}: {why}", p.display());
                    }
                }
                Err(e) => {
                    eprintln!("phai-files: {}: {e}", h.display());
                    std::process::exit(1);
                }
            }
            // then, for the whole session (ended with it at logout): what is moved or copied into
            // the folders opened to the people, or on the way to them, set by the list at once
            #[cfg(target_os = "linux")]
            if let Err(e) = phai_sys::share::watch(&h, g, &stop, &mut |p, why| eprintln!("phai-files: {}: {why}", p.display())) {
                eprintln!("phai-files: watching {}: {e}", h.display());
            }
        }
        return;
    }
    if let Some(level) = after("--people") {
        let (Some(level), Some(files::Loc::Dir(dir))) = (phai_sys::share::Level::parse(&level), Some(start.clone())) else {
            eprintln!("phai-files: --people view|edit|hide FOLDER");
            std::process::exit(2);
        };
        if !fsys::may_open_to_people(&dir) {
            eprintln!("phai-files: {}: not a folder of this person's home (or no group {})", dir.display(), phai_sys::share::GROUP);
            std::process::exit(1);
        }
        let (tx, _rx) = std::sync::mpsc::channel();
        let p = fsys::run(fsys::Job::People { dir, level }, fsys::Clash::KeepBoth, &tx, &std::sync::atomic::AtomicBool::new(false));
        println!("{} ({} items)", p.doing, p.done);
        for e in &p.errors {
            println!("  {e}");
        }
        std::process::exit(if p.errors.is_empty() { 0 } else { 1 });
    }
    // คุณสมบัติ and ตัวเลือก: windows of their own
    if let Some(i) = args.iter().position(|a| a == "--properties") {
        let paths: Vec<PathBuf> = args[i + 1..].iter().take_while(|a| !a.starts_with("--")).map(PathBuf::from).collect();
        let mut p = props::Props::open(paths);
        // --tab 1: สิทธิ์ first
        if let Some(n) = after("--tab").and_then(|n| n.parse::<usize>().ok()) {
            p.start_on(n);
        }
        return window_or_picture(&mut p, "คุณสมบัติ", after("--picture"));
    }
    if args.iter().any(|a| a == "--options") {
        let mut o = options::Options::open(home);
        return window_or_picture(&mut o, "ตัวเลือก", after("--picture"));
    }
    let mut f = files::Files::open(home, start);
    if let Some(out) = after("--picture") {
        use phai_ui::drawn::Program;
        if let Some(v) = after("--view") {
            let id = match v.as_str() {
                "xl" => "v_xl",
                "l" => "v_l",
                "m" => "v_m",
                "s" => "v_s",
                "list" => "v_list",
                "details" => "v_details",
                "tiles" => "v_tiles",
                _ => "v_content",
            };
            f.menu(id);
        }
        if args.iter().any(|a| a == "--pane") {
            f.menu("pane");
        }
        if let Some(name) = after("--choose") {
            let id = f.live().lists.iter().find(|(k, l)| k.starts_with("files") && !f.live().hidden.contains(k.as_str()) && l.rows.iter().any(|r| r.words == name)).map(|(k, _)| k.clone());
            if let Some(k) = id {
                let l = f.live_mut().lists.get_mut(&k).expect("the list");
                let i = l.rows.iter().position(|r| r.words == name).expect("the row");
                l.click(i, false, false);
                let r = files_ui::FORM.rect(phai_surface::Rect::new(0, 0, files_ui::FORM.size[0], files_ui::FORM.size[1]), &k).expect("its place");
                phai_surface::list::keep_chosen_in_view(r, l);
                f.chose(&k, i);
            }
        }
        // pictures' small copies: asked, then waited for a moment
        let _ = phai_ui::drawn::picture_scaled(&mut f, None);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
            f.tick();
        }
        if let Some(m) = after("--menu") {
            let id = format!("{m}_menu");
            match files_ui::FORM.controls.iter().find(|c| c.on_click == id) {
                Some(c) => f.clicked(c),
                // a menu of no button (columns: the header's right button)
                None => f.menu_at(&m, 300, 96),
            }
        }
        let c = phai_ui::drawn::picture_scaled(&mut f, None);
        if let Err(e) = phai_ui::drawn::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("phai-files: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run("ไฟล์ไผ่ · Phai Files", "phai-files", &mut f) {
        eprintln!("phai-files: {e}");
        std::process::exit(1);
    }
}

/// A small window of its own (คุณสมบัติ, ตัวเลือก), or its picture.
fn window_or_picture(p: &mut dyn phai_ui::drawn::Program, title: &str, picture: Option<String>) {
    if let Some(out) = picture {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(800);
        while std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
            p.tick();
        }
        let c = phai_ui::drawn::picture_scaled(p, None);
        if let Err(e) = phai_ui::drawn::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("phai-files: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run(title, "phai-files", p) {
        eprintln!("phai-files: {e}");
        std::process::exit(1);
    }
}
