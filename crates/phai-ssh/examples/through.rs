//! Through an SSH server to a host and port with phai-ssh's client (the way Phai Database Studio
//! goes, through phai-data), printing the first words the far end says (a MySQL greeting):
//! `cargo run -p phai-ssh --example through -- HOST PORT USER KEY_FILE TO_HOST TO_PORT`.

use phai_ssh::client::{Auth, Client, Login};
use phai_ssh::keys::HostKey;
use std::io::Read;
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [host, port, user, key, to, to_port] = &a[..] else {
        eprintln!("through HOST PORT USER KEY_FILE TO_HOST TO_PORT");
        std::process::exit(2);
    };
    let key = HostKey::from_openssh(&std::fs::read_to_string(key).expect("the key file")).expect("an ed25519 key");
    let login = Login { host, port: port.parse().unwrap(), user, auth: Auth::Key(&key), known: None, timeout: Duration::from_secs(10) };
    let c = match Client::connect(&login) {
        Ok(c) => c,
        Err(e) => {
            println!("login: {e}");
            std::process::exit(1);
        }
    };
    match c.forward(to, to_port.parse().unwrap()) {
        Ok(mut t) => {
            let mut b = [0u8; 64];
            let n = t.read(&mut b).unwrap_or(0);
            let words: String = b[..n].iter().map(|&c| if c.is_ascii_graphic() || c == b' ' { c as char } else { '.' }).collect();
            println!("through to {to}:{to_port}: {n} bytes: {words}");
        }
        Err(e) => {
            println!("refused {to}:{to_port}: {e}");
            std::process::exit(1);
        }
    }
}
