//! A site's database reached through SSH (a server that keeps its database's port closed to all
//! but itself): phai-phs's own copy of phai-ssh, given to phai-data ([`phai_data::net::set_ssh`]).
//! phai-data's own SSH is phai-os's phai-ssh, on phai-os's phai-crypto, which cannot sit beside
//! phs's copy in one build; the login is phai-data's, lifted as it is (net.rs `ssh_login`).

use std::io;
use std::time::Duration;

use phai_data::net::{parse_server, Ssh, Way};
use phai_ssh::client::{Auth, Client, Login, Tunnel};
use phai_ssh::keys::HostKey;

/// Given to phai-data once; every later [`crate::open`] finds it given.
pub fn give() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        phai_data::net::set_ssh(dial, check);
    });
}

struct Through(Tunnel);

impl io::Read for Through {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b)
    }
}
impl io::Write for Through {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Way for Through {
    fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(d)
    }
    fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(d)
    }
    fn host_key(&self) -> &str {
        self.0.host_key()
    }
}

fn ssh_error(server: &str, e: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("SSH {server}: {e}"))
}

/// Logged in to the SSH server: the client, ready to open a way.
fn login(s: &Ssh, timeout: Duration) -> io::Result<Client> {
    let (user, host, port) = parse_server(s.server).map_err(io::Error::other)?;
    let key;
    let auth = if s.key_file.trim().is_empty() {
        Auth::Password(s.password)
    } else {
        let path = s.key_file.trim();
        let text = std::fs::read_to_string(path).map_err(|e| ssh_error(s.server, format!("the key file {path}: {e}")))?;
        key = HostKey::read_openssh(&text).map_err(|e| ssh_error(s.server, format!("the key file {path} is {e}")))?;
        Auth::Key(&key)
    };
    let known = Some(s.host_key.trim()).filter(|k| !k.is_empty());
    Client::connect(&Login { host: &host, port, user: &user, auth, known, timeout }).map_err(|e| ssh_error(s.server, e))
}

fn dial(s: &Ssh, host: &str, port: u16, timeout: Duration) -> io::Result<Box<dyn Way>> {
    let t = login(s, timeout)?.forward(host, port).map_err(|e| ssh_error(s.server, e))?;
    Ok(Box::new(Through(t)))
}

fn check(s: &Ssh, timeout: Duration) -> Result<(String, String), String> {
    let c = login(s, timeout).map_err(|e| e.to_string())?;
    Ok((c.host_key.clone(), c.host_key_type.clone()))
}
