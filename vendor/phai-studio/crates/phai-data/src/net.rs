//! The way to a server: straight over TCP, or through an SSH server (phai-ssh's client, Phai's own
//! from the RFCs), as people reach a database whose port the host keeps closed. Every driver here
//! (MySQL, PostgreSQL, SQL Server, Redis, MongoDB, Firebird) opens its socket with [`dial`], so
//! each goes through SSH the same way, TLS on top when asked.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[cfg(feature = "ssh")]
use phai_ssh::client::{Auth, Client, Login, Tunnel};
#[cfg(feature = "ssh")]
use phai_ssh::keys::HostKey;

/// An SSH server to go through, as a connection keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ssh<'a> {
    /// `user@host`, `user@host:port`, `user@[::1]:22`; port 22 when not said.
    pub server: &'a str,
    /// The SSH user's password (or the answer to keyboard-interactive's prompts).
    pub password: &'a str,
    /// An OpenSSH private key file (unencrypted ssh-ed25519); tried instead of the password.
    pub key_file: &'a str,
    /// The server's key as remembered (`SHA256:...`); empty the first time. A different one is
    /// refused.
    pub host_key: &'a str,
}

/// `user@host[:port]` taken apart: (user, host, port).
pub fn parse_server(spec: &str) -> Result<(String, String, u16), String> {
    let spec = spec.trim();
    let Some((user, rest)) = spec.rsplit_once('@') else {
        return Err(format!("the SSH server is written user@host or user@host:port, not {spec:?}"));
    };
    if user.is_empty() || rest.is_empty() {
        return Err(format!("the SSH server is written user@host or user@host:port, not {spec:?}"));
    }
    let bad_port = || format!("the SSH server's port is a number from 1 to 65535: {spec:?}");
    let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or_else(|| format!("an IPv6 address is closed with ]: {spec:?}"))?;
        match after.strip_prefix(':') {
            Some(p) => (h, p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(bad_port)?),
            None if after.is_empty() => (h, 22),
            None => return Err(bad_port()),
        }
    } else {
        match rest.rsplit_once(':') {
            // a bare IPv6 address without brackets: all of it is the host
            Some((h, _)) if h.contains(':') => (rest, 22),
            Some((h, p)) => (h, p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(bad_port)?),
            None => (rest, 22),
        }
    };
    if host.is_empty() {
        return Err(format!("the SSH server's host is missing: {spec:?}"));
    }
    Ok((user.to_string(), host.to_string(), port))
}

/// A socket to a server, straight or through SSH: read and written as a TcpStream is.
pub struct Socket(Inner);

/// A way to the server that is not this crate's own: an SSH tunnel made by the program's own
/// phai-ssh ([`set_ssh`]), read and written as a TcpStream is.
pub trait Way: Read + Write + Send {
    fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()>;
    /// The SSH server's key (`SHA256:...`).
    fn host_key(&self) -> &str;
}

/// Opens a way to `host:port` through the SSH server `ssh` names, within `timeout`.
pub type SshDial = fn(&Ssh, &str, u16, Duration) -> io::Result<Box<dyn Way>>;
/// Logs in to the SSH server and back: its key and the key's kind ([`ssh_check`]).
pub type SshCheck = fn(&Ssh, Duration) -> Result<(String, String), String>;

static SSH_BY: std::sync::OnceLock<(SshDial, SshCheck)> = std::sync::OnceLock::new();

/// SSH by the program's own client from now on, in place of this crate's (or where it is built
/// without the `ssh` feature): phs-db gives phai-phs's copy of phai-ssh, whose phai-crypto is
/// not phai-os's. Set once; a second call changes nothing and says so.
pub fn set_ssh(dial: SshDial, check: SshCheck) -> bool {
    SSH_BY.set((dial, check)).is_ok()
}

enum Inner {
    Tcp(TcpStream),
    Other(Box<dyn Way>),
    #[cfg(feature = "ssh")]
    Ssh(Box<Tunnel>),
}

impl fmt::Debug for Socket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Inner::Tcp(t) => write!(f, "Socket({t:?})"),
            Inner::Other(t) => write!(f, "Socket(through SSH, {})", t.host_key()),
            #[cfg(feature = "ssh")]
            Inner::Ssh(t) => write!(f, "Socket(through SSH, {})", t.host_key()),
        }
    }
}

impl From<TcpStream> for Socket {
    fn from(t: TcpStream) -> Socket {
        Socket(Inner::Tcp(t))
    }
}

impl Socket {
    pub fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        match &self.0 {
            Inner::Tcp(t) => t.set_read_timeout(d),
            Inner::Other(t) => t.set_read_timeout(d),
            #[cfg(feature = "ssh")]
            Inner::Ssh(t) => t.set_read_timeout(d),
        }
    }
    pub fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        match &self.0 {
            Inner::Tcp(t) => t.set_write_timeout(d),
            Inner::Other(t) => t.set_write_timeout(d),
            #[cfg(feature = "ssh")]
            Inner::Ssh(t) => t.set_write_timeout(d),
        }
    }
    /// For TCP; the SSH client already sends at once.
    pub fn set_nodelay(&self, on: bool) -> io::Result<()> {
        match &self.0 {
            Inner::Tcp(t) => t.set_nodelay(on),
            Inner::Other(_) => Ok(()),
            #[cfg(feature = "ssh")]
            Inner::Ssh(_) => Ok(()),
        }
    }
    /// The SSH server's key when the way goes through one.
    pub fn ssh_host_key(&self) -> Option<&str> {
        match &self.0 {
            Inner::Tcp(_) => None,
            Inner::Other(t) => Some(t.host_key()),
            #[cfg(feature = "ssh")]
            Inner::Ssh(t) => Some(t.host_key()),
        }
    }
}

impl Read for Socket {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match &mut self.0 {
            Inner::Tcp(t) => t.read(b),
            Inner::Other(t) => t.read(b),
            #[cfg(feature = "ssh")]
            Inner::Ssh(t) => t.read(b),
        }
    }
}

impl Write for Socket {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match &mut self.0 {
            Inner::Tcp(t) => t.write(b),
            Inner::Other(t) => t.write(b),
            #[cfg(feature = "ssh")]
            Inner::Ssh(t) => t.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match &mut self.0 {
            Inner::Tcp(t) => t.flush(),
            Inner::Other(t) => t.flush(),
            #[cfg(feature = "ssh")]
            Inner::Ssh(t) => t.flush(),
        }
    }
}

#[cfg(feature = "ssh")]
fn ssh_error(server: &str, e: impl fmt::Display) -> io::Error {
    io::Error::other(format!("SSH {server}: {e}"))
}

/// Logged in to the SSH server: the client, ready to open a way.
#[cfg(feature = "ssh")]
fn ssh_login(s: &Ssh, timeout: Duration) -> io::Result<Client> {
    let (user, host, port) = parse_server(s.server).map_err(io::Error::other)?;
    let key;
    let auth = if s.key_file.trim().is_empty() {
        Auth::Password(s.password)
    } else {
        let path = s.key_file.trim();
        let text = std::fs::read_to_string(path).map_err(|e| ssh_error(s.server, format!("the key file {path}: {e}")))?;
        // phai-ssh says what is wrong with a key file it can't read (a passphrase, PuTTY, RSA...)
        key = HostKey::read_openssh(&text).map_err(|e| ssh_error(s.server, format!("the key file {path} is {e}")))?;
        Auth::Key(&key)
    };
    let known = Some(s.host_key.trim()).filter(|k| !k.is_empty());
    Client::connect(&Login { host: &host, port, user: &user, auth, known, timeout }).map_err(|e| ssh_error(s.server, e))
}

/// A socket to `host:port`: straight, or through `ssh` to `host:port` as the SSH server sees it
/// (often 127.0.0.1). `timeout` is for connecting and logging in.
pub fn dial(host: &str, port: u16, timeout: Duration, ssh: Option<&Ssh>) -> io::Result<Socket> {
    match ssh {
        None => {
            let addr = (host, port).to_socket_addrs()?.next().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{host} not found")))?;
            Ok(Socket(Inner::Tcp(TcpStream::connect_timeout(&addr, timeout)?)))
        }
        Some(s) if SSH_BY.get().is_some() => Ok(Socket(Inner::Other((SSH_BY.get().expect("set").0)(s, host, port, timeout)?))),
        #[cfg(feature = "ssh")]
        Some(s) => {
            let c = ssh_login(s, timeout)?;
            let t = c.forward(host, port).map_err(|e| ssh_error(s.server, e))?;
            Ok(Socket(Inner::Ssh(Box::new(t))))
        }
        #[cfg(not(feature = "ssh"))]
        Some(s) => Err(io::Error::other(NO_SSH.replace("{}", s.server))),
    }
}

/// Logs in to the SSH server and back: its key (`SHA256:...`) and the key's kind, to remember,
/// or why it could not.
pub fn ssh_check(s: &Ssh, timeout: Duration) -> Result<(String, String), String> {
    if let Some((_, check)) = SSH_BY.get() {
        return check(s, timeout);
    }
    #[cfg(feature = "ssh")]
    {
        let c = ssh_login(s, timeout).map_err(|e| e.to_string())?;
        Ok((c.host_key.clone(), c.host_key_type.clone()))
    }
    #[cfg(not(feature = "ssh"))]
    {
        let _ = timeout;
        Err(NO_SSH.replace("{}", s.server))
    }
}

/// What a program built without the `ssh` feature says when a connection goes through SSH.
#[cfg(not(feature = "ssh"))]
const NO_SSH: &str = "SSH {}: this program is built without SSH (phai-data's feature ssh) and gave none of its own (net::set_ssh); reach the database straight";

#[cfg(all(test, feature = "ssh"))]
mod tests {
    use super::*;

    #[test]
    fn ssh_servers_as_written() {
        assert_eq!(parse_server("deploy@db.example.com").unwrap(), ("deploy".into(), "db.example.com".into(), 22));
        assert_eq!(parse_server(" deploy@db.example.com:2222 ").unwrap(), ("deploy".into(), "db.example.com".into(), 2222));
        assert_eq!(parse_server("ไผ่@10.0.0.5:22").unwrap(), ("ไผ่".into(), "10.0.0.5".into(), 22));
        assert_eq!(parse_server("root@[::1]:2200").unwrap(), ("root".into(), "::1".into(), 2200));
        assert_eq!(parse_server("root@[fe80::1]").unwrap(), ("root".into(), "fe80::1".into(), 22));
        assert_eq!(parse_server("root@fe80::1").unwrap(), ("root".into(), "fe80::1".into(), 22));
        // an e-mail-like user keeps its @: the last one parts user from host
        assert_eq!(parse_server("a@b.c@host").unwrap(), ("a@b.c".into(), "host".into(), 22));
        for bad in ["db.example.com", "@host", "user@", "user@host:0", "user@host:99999", "user@host:x", "user@[::1", "user@[::1]x", "user@:22"] {
            assert!(parse_server(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_file_that_cannot_be_read_says_why() {
        let dir = std::env::temp_dir().join(format!("phai-data-ssh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ppk = dir.join("k.ppk");
        std::fs::write(&ppk, "PuTTY-User-Key-File-3: ssh-ed25519\n").unwrap();
        let s = Ssh { server: "u@127.0.0.1:1", key_file: ppk.to_str().unwrap(), ..Default::default() };
        let e = dial("127.0.0.1", 3306, Duration::from_secs(2), Some(&s)).err().unwrap().to_string();
        assert!(e.contains("PuTTY") && e.contains("Export OpenSSH key"), "{e}");
        let s = Ssh { key_file: "Z:\\no\\such\\key", ..s };
        let e = dial("127.0.0.1", 3306, Duration::from_secs(2), Some(&s)).err().unwrap().to_string();
        assert!(e.starts_with("SSH u@127.0.0.1:1: the key file"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A MySQL server through a real SSH server, where one is named (skipped with a note when not):
    /// `PHAI_DATA_SSH=user@host:port`, `PHAI_DATA_SSH_KEY=<OpenSSH ed25519 key file>` or
    /// `PHAI_DATA_SSH_PASSWORD`, and `PHAI_DATA_SSH_DB=host:port:user:password`, the database as
    /// the SSH server sees it. Its key learnt and remembered, a different one refused, Thai text
    /// and a few hundred kilobytes there and back, a port where nothing answers explained.
    #[test]
    fn mysql_through_a_real_ssh_server() {
        let (Ok(server), Ok(db)) = (std::env::var("PHAI_DATA_SSH"), std::env::var("PHAI_DATA_SSH_DB")) else {
            eprintln!("mysql_through_a_real_ssh_server: PHAI_DATA_SSH / PHAI_DATA_SSH_DB not set, skipped");
            return;
        };
        let f: Vec<&str> = db.splitn(4, ':').collect();
        let mut c = crate::Connection {
            host: f[0].into(),
            port: f[1].parse().unwrap(),
            user: f[2].into(),
            password: f[3].into(),
            ssh: server,
            ssh_password: std::env::var("PHAI_DATA_SSH_PASSWORD").unwrap_or_default(),
            ssh_key_file: std::env::var("PHAI_DATA_SSH_KEY").unwrap_or_default(),
            ..Default::default()
        };
        let started = std::time::Instant::now();
        let (key, kind) = c.ssh_check().unwrap();
        eprintln!("SSH server key {key} ({kind}), {:?}", started.elapsed());
        assert!(key.starts_with("SHA256:"));
        c.ssh_host_key = key.clone();
        assert!(c.label().ends_with(&format!(" via SSH {}", parse_server(&c.ssh).unwrap().1)), "{}", c.label());
        let started = std::time::Instant::now();
        let version = c.test().unwrap();
        eprintln!("MySQL {version} through SSH in {:?}", started.elapsed());
        let _ = c.query(None, "DROP DATABASE IF EXISTS phai_ssh_test");
        c.create_database("phai_ssh_test").unwrap();
                c.execute(Some("phai_ssh_test"), "CREATE TABLE t (id INT PRIMARY KEY, name VARCHAR(100), body MEDIUMTEXT)", &[]).unwrap();
        let body = "ไผ่ไทย bamboo ".repeat(20_000);
        c.execute(Some("phai_ssh_test"), "INSERT INTO t VALUES (1, ?, ?)", &[Some("ไผ่".into()), Some(body.clone())]).unwrap();
        let g = c.query(Some("phai_ssh_test"), "SELECT name, body, LENGTH(body) FROM t").unwrap();
        assert_eq!(g.rows[0][0], "ไผ่");
        assert!(g.rows[0][1] == body, "the body came back different");
        eprintln!("{} bytes there and back", g.rows[0][2]);
        c.query(None, "DROP DATABASE phai_ssh_test").unwrap();

        let changed = crate::Connection { ssh_host_key: "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into(), ..c.clone() };
        let e = changed.test().err().unwrap();
        assert!(e.contains("not SHA256:AAAA") && e.contains(&key), "{e}");
        let nowhere = crate::Connection { port: 1, ..c.clone() };
        let e = nowhere.test().err().unwrap();
        eprintln!("port 1: {e}");
        assert!(e.contains("would not open the way"), "{e}");

        // PHAI_DATA_SSH_PG=host:port: PostgreSQL through the same SSH server, a role that does not
        // exist turned away after the server's SCRAM challenge (startup, SCRAM and the error all
        // came through).
        if let Ok(pg) = std::env::var("PHAI_DATA_SSH_PG") {
            let (h, p) = pg.rsplit_once(':').unwrap();
            let c = crate::Connection { host: h.into(), port: p.parse().unwrap(), user: "phai_studio_no_such_role".into(), password: "x".into(), kind: crate::Kind::Postgres, ..c };
            let e = c.test().err().unwrap();
            eprintln!("PostgreSQL through SSH said: {e}");
            assert!(e.starts_with("28P01") || e.starts_with("28000"), "{e}");
        }
    }
}
