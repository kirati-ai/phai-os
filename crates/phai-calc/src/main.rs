//! `phai-calc`, เครื่องคิดเลข: Phai Desktop's calculator (blueprint 8.2). Its window is a Phai
//! Studio form (calc.phf), run by phai-app.
//!
//! `phai-calc --picture OUT.png` draws the window to a PNG (on Windows too), for a look.

mod calc;
mod calc_ui;
mod engine;
#[allow(dead_code)]
mod expr;

fn main() {
    let mut calc = calc::Calc::default();
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--picture") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "phai-calc.png".into());
        let c = phai_app::picture(&mut calc, None);
        if let Err(e) = phai_app::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("phai-calc: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_app::run("เครื่องคิดเลข", "phai-calc", &mut calc) {
        eprintln!("phai-calc: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-calc runs on Phai Desktop; here: phai-calc --picture OUT.png");
}
