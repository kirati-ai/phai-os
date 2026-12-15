//! Drives the desktop as a person would, through a virtual mouse and keyboard (uinput): for tests.
//! Linux only, as root.
//!
//!   phai-drive "move 70 770" click rclick "sleep 500" "type เทอร์" "key 28" "drag 400 200 600 300" "wheel -3"
//!
//! The screen is taken as 1280 x 800 unless the first step is "size W H". "type" switches
//! English/Thai with the Grave key as needed (the desktop starts in English).

#[cfg(unix)]
fn main() {
    use phai_input::uinput::Virtual;
    use phai_input::{BTN_LEFT, KEDMANEE, KEY_GRAVE, KEY_LEFTSHIFT, US};
    let mut v = Virtual::new("phai-drive").expect("uinput (as root, with the uinput module)");
    // the desktop looks for new devices every 2 s
    std::thread::sleep(std::time::Duration::from_millis(2600));
    let (mut w, mut h) = (1280, 800);
    let mut group = 0;
    let mut at = (w / 2, h / 2);
    let pause = || std::thread::sleep(std::time::Duration::from_millis(30));
    // a lid, made at the first `lid` step (the desktop finds it within 2 s)
    let mut lid: Option<Virtual> = None;
    for step in std::env::args().skip(1) {
        let p: Vec<&str> = step.splitn(2, ' ').collect();
        let rest = p.get(1).copied().unwrap_or("");
        let nums: Vec<i32> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        match p[0] {
            "size" => {
                w = nums[0];
                h = nums[1];
            }
            "move" => {
                at = (nums[0], nums[1]);
                v.move_to(at.0, at.1, w, h).unwrap();
            }
            "click" => {
                v.key(BTN_LEFT, true).unwrap();
                pause();
                v.key(BTN_LEFT, false).unwrap();
            }
            // the right button (Phai's right-click menus)
            "rclick" => {
                v.key(phai_input::BTN_RIGHT, true).unwrap();
                pause();
                v.key(phai_input::BTN_RIGHT, false).unwrap();
            }
            "dblclick" => {
                for _ in 0..2 {
                    v.key(BTN_LEFT, true).unwrap();
                    pause();
                    v.key(BTN_LEFT, false).unwrap();
                    pause();
                }
            }
            "drag" => {
                let (x0, y0, x1, y1) = (nums[0], nums[1], nums[2], nums[3]);
                v.move_to(x0, y0, w, h).unwrap();
                pause();
                v.key(BTN_LEFT, true).unwrap();
                for i in 1..=20 {
                    v.move_to(x0 + (x1 - x0) * i / 20, y0 + (y1 - y0) * i / 20, w, h).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                v.key(BTN_LEFT, false).unwrap();
                at = (x1, y1);
            }
            // `lid close` / `lid open`: a laptop's lid, as its ACPI switch says it
            "lid" => {
                if lid.is_none() {
                    lid = Some(Virtual::lid("phai-drive lid").expect("uinput"));
                    std::thread::sleep(std::time::Duration::from_millis(2600));
                }
                lid.as_mut().unwrap().switch(phai_input::evdev::SW_LID, rest.trim() == "close").unwrap();
            }
            // `down 29 56` held, then `key 111`, then `up 56 29`: keys pressed together (Ctrl+Alt+Delete)
            "down" | "up" => {
                for n in &nums {
                    v.key(*n as u16, p[0] == "down").unwrap();
                    pause();
                }
            }
            "key" => {
                for n in &nums {
                    v.tap(*n as u16).unwrap();
                    pause();
                }
            }
            "type" => {
                for ch in rest.chars() {
                    let find = |l: &phai_input::Layout| l.keys().into_iter().find_map(|(c, a, b)| if a == ch { Some((c, false)) } else if b == ch { Some((c, true)) } else { None });
                    let (g, hit) = if ch == ' ' { (group, Some((57, false))) } else if let Some(k) = find(&US) { (0, Some(k)) } else { (1, find(&KEDMANEE)) };
                    let Some((code, shift)) = hit else {
                        eprintln!("phai-drive: no key for {ch:?}");
                        continue;
                    };
                    if g != group {
                        v.tap(KEY_GRAVE).unwrap();
                        group = g;
                        pause();
                    }
                    if shift {
                        v.key(KEY_LEFTSHIFT, true).unwrap();
                    }
                    v.tap(code).unwrap();
                    if shift {
                        v.key(KEY_LEFTSHIFT, false).unwrap();
                    }
                    pause();
                }
            }
            "english" => {
                if group == 1 {
                    v.tap(KEY_GRAVE).unwrap();
                    group = 0;
                }
            }
            "wheel" => {
                // "wheel N": N notches, up when positive, one at a time
                for _ in 0..nums[0].abs() {
                    v.wheel(nums[0].signum()).unwrap();
                    pause();
                }
            }
            "sleep" => std::thread::sleep(std::time::Duration::from_millis(nums[0] as u64)),
            other => eprintln!("phai-drive: unknown step {other}"),
        }
    }
    let _ = at;
    std::thread::sleep(std::time::Duration::from_millis(300));
}

#[cfg(not(unix))]
fn main() {
    eprintln!("phai-drive runs on Linux");
}
