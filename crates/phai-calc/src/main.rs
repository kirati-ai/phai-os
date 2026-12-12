//! `phai-calc`, เครื่องคิดเลข: Phai Desktop's calculator (blueprint 8.2), an advanced one: the sum
//! typed as written (`sin(30) × 2 + √16`), worked out on `=`. Its window is a Phai Studio form
//! (calc.phf), run by phai-app.
//!
//! `phai-calc --picture OUT.png` draws the window to a PNG (on Windows too); `--scale 2` at 200 %,
//! `--keys "s30)*2+r16="` typed first, as the keyboard types them.

mod calc;
mod calc_ui;
mod expr;
mod sum;

fn main() {
    let mut calc = calc::Calc::default();
    let args: Vec<String> = std::env::args().collect();
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned());
    if args.iter().any(|a| a == "--picture") {
        use phai_ui::drawn::{Key, Program};
        let out = after("--picture").unwrap_or_else(|| "phai-calc.png".into());
        for k in after("--keys").unwrap_or_default().chars() {
            calc.key(if k == '\n' { Key::Enter } else { Key::Char(k) });
        }
        if let Some(s) = after("--scale").and_then(|s| s.parse::<f32>().ok()) {
            phai_ui::drawn::set_scale(s);
        }
        let c = phai_ui::drawn::picture_scaled(&mut calc, None);
        if let Err(e) = phai_ui::drawn::save_png(&c, std::path::Path::new(&out)) {
            eprintln!("phai-calc: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run("เครื่องคิดเลขไผ่ · Phai Calculator", "phai-calc", &mut calc) {
        eprintln!("phai-calc: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-calc runs on Phai Desktop; here: phai-calc --picture OUT.png");
}
