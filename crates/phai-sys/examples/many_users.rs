//! `many_users N`: N programs make a role's user each at the same moment, then every one is looked for (Linux, as root, in a trial's machine).
fn main() {
    #[cfg(unix)]
    {
        let a: Vec<String> = std::env::args().collect();
        if let Some(name) = a.get(2) {
            if let Err(e) = phai_sys::account::system_user(name, "/var/empty") {
                println!("{name}: {e}");
            }
            return;
        }
        let n: usize = a.get(1).and_then(|n| n.parse().ok()).unwrap_or(12);
        let me = std::env::current_exe().unwrap();
        let all: Vec<_> = (0..n).map(|i| std::process::Command::new(&me).args(["-", &format!("try-{i}")]).spawn().unwrap()).collect();
        for mut c in all {
            c.wait().unwrap();
        }
        let there = |f: &str| std::fs::read_to_string(f).unwrap().lines().filter(|l| l.starts_with("try-")).count();
        println!("{n} asked: {} groups, {} users", there("/etc/group"), there("/etc/passwd"));
    }
}
