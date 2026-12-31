//! How late a program that sleeps 10 ms at a time is woken, as a sound server is: `late watch SECONDS`, beside any number of
//! `late burn SECONDS`. With no burner what is late is the machine under it (a virtual one that was not run); with them, the
//! kernel's order of turns too. Its nice is given by who starts it (`nice -n -11 late watch 20`).

use std::sync::mpsc;
use std::time::{Duration, Instant};

const ASKED: Duration = Duration::from_millis(10);

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let long = Duration::from_secs(a.get(2).and_then(|s| s.parse().ok()).unwrap_or(10).min(600));
    let start = Instant::now();
    match a.get(1).map(String::as_str) {
        Some("burn") => {
            let mut n = 0u64;
            while start.elapsed() < long {
                n = std::hint::black_box(n.wrapping_mul(31).wrapping_add(1));
            }
        }
        Some("watch") => {
            let mut late = Vec::with_capacity(60_000);
            while start.elapsed() < long {
                let t = Instant::now();
                std::thread::sleep(ASKED);
                late.push(t.elapsed().saturating_sub(ASKED).as_micros() as u32);
            }
            told("sleeps", late);
        }
        // A player's shape: every 10 ms one thread, having worked WORK microseconds, wakes a second, which wakes a third, and the third
        // answers the first. What is late is the whole round, less the work.
        Some("pass") => {
            let work = Duration::from_micros(a.get(3).and_then(|s| s.parse().ok()).unwrap_or(0));
            let (to_b, b) = mpsc::channel::<()>();
            let (to_c, c) = mpsc::channel::<()>();
            let (to_a, back) = mpsc::channel::<()>();
            std::thread::spawn(move || b.iter().take_while(|_| to_c.send(()).is_ok()).count());
            std::thread::spawn(move || c.iter().take_while(|_| to_a.send(()).is_ok()).count());
            let mut late = Vec::with_capacity(60_000);
            while start.elapsed() < long {
                std::thread::sleep(ASKED);
                let t = Instant::now();
                while t.elapsed() < work {}
                let t = Instant::now();
                if to_b.send(()).is_err() || back.recv().is_err() {
                    break;
                }
                late.push(t.elapsed().as_micros() as u32);
            }
            told("rounds", late);
        }
        _ => eprintln!("late watch|burn SECONDS, late pass SECONDS [WORK]"),
    }
}

/// The middle, the worst and how many are over what is heard, of microseconds late.
fn told(what: &str, mut late: Vec<u32>) {
    late.sort_unstable();
    if late.is_empty() {
        return println!("late: no {what}");
    }
    let at = |of: usize| f64::from(late[(late.len() - 1) * of / 1000]) / 1000.0;
    let over = |ms: u32| late.iter().filter(|&&l| l > ms * 1000).count();
    println!(
        "late: {} {what}; ms late: middle {:.1}, 99% {:.1}, 99.9% {:.1}, most {:.1}; over 5 ms {}, 20 ms {}, 50 ms {}",
        late.len(), at(500), at(990), at(999), at(1000), over(5), over(20), over(50)
    );
}
