//! A connection kept open (phs_blueprint พ2, phai-phs blueprint ล1ข): a web server's thread holds
//! one and uses it for request after request, as PHP's persistent PDO does, instead of opening
//! and closing one for every statement as [`Connection::query`] does for Studio.
//!
//! What if...
//! - the server closed it while it sat idle (MySQL's `wait_timeout`, a restart): before a
//!   statement after [`IDLE`] without use, it is tried with `SELECT 1` and opened again if dead;
//! - a statement fails because the line broke: the connection is tried, and if dead it is let go,
//!   so the next statement opens a new one. The failed statement is not sent again (a write may
//!   have been done before the answer was lost); its error goes back to the caller;
//! - it breaks in a transaction: the transaction is gone with it, so the error says so and the
//!   connection is not opened again until [`Session::rollback`] (or [`Session::commit`]) ends it;
//! - a program forgets to end a transaction: dropping the session ends it undone, as the database
//!   does when its connection closes;
//! - a result is huge: rows come back whole today (every driver collects them); `max` in
//!   [`Session::rows_max`] stops at a limit. Reading row by row is the next step (phai-phs ล1).

use std::time::{Duration, Instant};

use crate::wire::Result1;
use crate::{Connection, Kind, Open};

/// A result's columns and rows; `None` is NULL. For a statement without rows, `affected`.
pub type Rows = Result1;

/// After this long without use, a server's connection is tried before it is used.
pub const IDLE: Duration = Duration::from_secs(30);

/// A connection held open, for one thread.
pub struct Session {
    conn: Connection,
    open: Option<Open>,
    used: Instant,
    in_transaction: bool,
}

impl Connection {
    /// A connection to this database, held open until the session is dropped.
    pub fn session(&self) -> Result<Session, String> {
        let open = self.open_in("")?;
        Ok(Session { conn: self.clone(), open: Some(open), used: Instant::now(), in_transaction: false })
    }

    /// A connection from a URL, as web servers' settings write them:
    /// `mysql://user:password@host:3306/database`, `postgres://...` (`postgresql://`),
    /// `sqlserver://`, `firebird://`, and for a file `phai-sql:path/to/site.phdb` (also
    /// `sqlite:`, `file:`, or a path ending in `.phdb`, `.db`, `.sqlite`). The user and the password
    /// may be %-escaped (`p%40ss` for `p@ss`); after `?`: `ssl=1`, `trust_cert=1`, for a file
    /// `key=...` (its encryption key), and through SSH `ssh=user@host:22` with `ssh_key_file=...`
    /// (or `ssh_password=...`) and `ssh_host_key=SHA256:...` (the server's key, else any is taken).
    pub fn from_url(url: &str) -> Result<Connection, String> {
        let url = url.trim();
        let (body, query) = match url.split_once('?') {
            Some((b, q)) => (b, q),
            None => (url, ""),
        };
        let mut c = Connection::default();
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, "1"));
            let v = unescape(v)?;
            match k {
                "ssl" => c.ssl = v == "1" || v == "true",
                "trust_cert" => c.trust_cert = v == "1" || v == "true",
                "key" => c.password = v,
                // through an SSH server: host and port are then where it finds the database
                "ssh" => c.ssh = v,
                "ssh_password" => c.ssh_password = v,
                "ssh_key_file" => c.ssh_key_file = v,
                "ssh_host_key" => c.ssh_host_key = v,
                _ => return Err(format!("{k}: not a setting of a database's address (ssl, trust_cert, key, ssh, ssh_password, ssh_key_file, ssh_host_key)")),
            }
        }
        let lower = body.to_ascii_lowercase();
        let file = ["phai-sql:", "phaisql:", "sqlite:", "file:"].iter().find(|p| lower.starts_with(*p)).map(|p| &body[p.len()..]);
        let file = file.or_else(|| (!body.contains("://") && [".phdb", ".db", ".sqlite", ".sqlite3"].iter().any(|e| lower.ends_with(e))).then_some(body));
        if let Some(path) = file {
            let path = path.strip_prefix("//").unwrap_or(path);
            if path.is_empty() {
                return Err("a database file's address needs its path: phai-sql:data/site.phdb".into());
            }
            c.kind = Kind::Sqlite;
            c.host = unescape(path)?;
            return Ok(c);
        }
        let Some((scheme, rest)) = body.split_once("://") else {
            return Err(format!("{body:?}: a database's address is mysql://user:password@host/database or phai-sql:file.phdb"));
        };
        c.kind = match scheme.to_ascii_lowercase().as_str() {
            "mysql" | "mariadb" | "phai-sql-server" => Kind::MySql,
            "postgres" | "postgresql" => Kind::Postgres,
            "sqlserver" | "mssql" => Kind::SqlServer,
            "firebird" => Kind::Firebird,
            other => return Err(format!("{other}: not a kind of database phai-data speaks to (mysql, postgres, sqlserver, firebird, phai-sql)")),
        };
        // the password may hold '@' when escaped only; the last '@' ends who logs in
        let (login, place) = match rest.rsplit_once('@') {
            Some((l, p)) => (l, p),
            None => ("", rest),
        };
        let (user, password) = login.split_once(':').unwrap_or((login, ""));
        c.user = unescape(user)?;
        if !password.is_empty() {
            c.password = unescape(password)?;
        }
        let (hostport, database) = place.split_once('/').unwrap_or((place, ""));
        c.database = unescape(database)?;
        let (host, port) = if let Some(v6) = hostport.strip_prefix('[') {
            let (h, after) = v6.split_once(']').ok_or("an IPv6 host is written [::1]")?;
            (h, after.strip_prefix(':').unwrap_or(""))
        } else {
            match hostport.rsplit_once(':') {
                Some((h, p)) => (h, p),
                None => (hostport, ""),
            }
        };
        if host.is_empty() {
            return Err("a database server's address needs its host: mysql://user@127.0.0.1/database".into());
        }
        c.host = host.to_string();
        c.port = if port.is_empty() { c.kind.default_port() } else { port.parse().map_err(|_| format!("{port:?}: a port is a number"))? };
        Ok(c)
    }
}

/// `%40` → `@`; a `%` not followed by two hex digits is a mistake, not left as it is.
fn unescape(s: &str) -> Result<String, String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()).ok_or_else(|| format!("{s:?}: % is followed by two hex digits (%40 for @)"))?;
            out.push(hex);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| format!("{s:?}: not UTF-8 once unescaped"))
}

impl Session {
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Whether a transaction begun with [`Session::begin`] is under way.
    pub fn in_transaction(&self) -> bool {
        self.in_transaction
    }

    /// The open connection: opened again if it was let go, tried first if it sat idle.
    fn live(&mut self) -> Result<&mut Open, String> {
        if self.open.is_some() && !self.in_transaction && self.conn.kind != Kind::Sqlite && self.used.elapsed() >= IDLE {
            let alive = self.open.as_mut().is_some_and(|o| o.run("SELECT 1", &[], 1).is_ok());
            if !alive {
                self.open = None;
            }
        }
        if self.open.is_none() {
            if self.in_transaction {
                return Err("the connection broke in the middle of a transaction: it is undone; end it (rollback) and try again".into());
            }
            self.open = Some(self.conn.open_in("")?);
        }
        self.used = Instant::now();
        Ok(self.open.as_mut().expect("opened above"))
    }

    /// After a statement failed: is the connection still there? If not it is let go.
    fn check_after(&mut self) {
        if self.conn.kind == Kind::Sqlite {
            return;
        }
        let alive = self.open.as_mut().is_some_and(|o| o.run("SELECT 1", &[], 1).is_ok());
        if !alive {
            self.open = None;
        }
    }

    /// One statement, its value marks as this database takes them ([`Connection::mark`]: `?`,
    /// `$1` for PostgreSQL, `@P1` for SQL Server) and `params` in their places (`None`: NULL),
    /// kept apart from the SQL: its rows, every one.
    pub fn rows(&mut self, sql: &str, params: &[Option<&str>]) -> Result<Rows, String> {
        self.rows_max(sql, params, usize::MAX).map(|(r, _)| r)
    }

    /// As [`Session::rows`], at most `max` rows; `true` when more came and were left.
    pub fn rows_max(&mut self, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Rows, bool), String> {
        let r = self.live()?.run(sql, params, max);
        if r.is_err() {
            self.check_after();
        }
        r
    }

    /// One statement, its rows handed to `f` one at a time as they are read, none held here
    /// (MySQL, PostgreSQL and files; the other kinds after they came whole); `f` gives `false`
    /// to stop. Gives the columns' names (none found or many) and, for a statement without
    /// rows, how many it changed. For a page or an export that must not hold a whole table.
    pub fn each(&mut self, sql: &str, params: &[Option<&str>], f: &mut crate::Sink) -> Result<(Vec<String>, u64), String> {
        let r = self.live()?.each(sql, params, f);
        match r {
            Ok((affected, columns)) => Ok((columns, affected)),
            Err(e) => {
                self.check_after();
                Err(e)
            }
        }
    }

    /// One statement that changes rows: how many it changed.
    pub fn execute(&mut self, sql: &str, params: &[Option<&str>]) -> Result<u64, String> {
        self.rows_max(sql, params, 0).map(|(r, _)| r.affected)
    }

    /// One statement sent as it is written, with no value marks: what a server will not take as
    /// a prepared statement (MySQL refuses `START TRANSACTION WITH CONSISTENT SNAPSHOT`, `LOCK
    /// TABLES`, some `SHOW`s that way: error 1295). Its rows (the last result's, when it gives
    /// several). Never with a value from outside in the SQL: those go in [`Session::rows`]' marks.
    pub fn text(&mut self, sql: &str) -> Result<Rows, String> {
        let r = self.live()?.text(sql);
        if r.is_err() {
            self.check_after();
        }
        self.used = Instant::now();
        r
    }

    /// A transaction begun: what follows is kept by [`Session::commit`] or undone by
    /// [`Session::rollback`]. One at a time.
    pub fn begin(&mut self) -> Result<(), String> {
        if self.in_transaction {
            return Err("a transaction is already under way: commit or roll it back first".into());
        }
        let r = self.live()?.begin();
        match r {
            Ok(()) => {
                self.in_transaction = true;
                Ok(())
            }
            Err(e) => {
                self.check_after();
                Err(e)
            }
        }
    }

    pub fn commit(&mut self) -> Result<(), String> {
        self.end(true)
    }

    /// The transaction undone. With no connection left (it broke), there is nothing to undo:
    /// the database undid it when the line went.
    pub fn rollback(&mut self) -> Result<(), String> {
        self.end(false)
    }

    fn end(&mut self, commit: bool) -> Result<(), String> {
        if !self.in_transaction {
            return Err("no transaction is under way".into());
        }
        self.in_transaction = false;
        let Some(open) = self.open.as_mut() else {
            return if commit { Err("the connection broke in the middle of the transaction: nothing of it was kept".into()) } else { Ok(()) };
        };
        let r = open.end(commit);
        if r.is_err() {
            self.check_after();
        }
        self.used = Instant::now();
        r
    }

    /// The id the last INSERT gave its row (an `INTEGER PRIMARY KEY`, `AUTO_INCREMENT`).
    /// PostgreSQL has none to ask for: `INSERT ... RETURNING id` with [`Session::rows`].
    pub fn last_insert_id(&mut self) -> Result<i64, String> {
        let sql = match self.conn.kind {
            Kind::Sqlite => "SELECT last_insert_rowid()",
            Kind::MySql => "SELECT LAST_INSERT_ID()",
            // not SCOPE_IDENTITY(): each statement runs in sp_executesql, a scope of its own, so it
            // is NULL afterwards (phai-phs's session, on SQL Server Express 2025); a trigger that
            // inserts elsewhere changes @@IDENTITY: then INSERT ... OUTPUT INSERTED.id
            Kind::SqlServer => "SELECT CAST(@@IDENTITY AS BIGINT)",
            _ => return Err(format!("{} gives the new row's id with INSERT ... RETURNING id", self.conn.kind.name())),
        };
        let r = self.rows(sql, &[])?;
        r.rows.first().and_then(|row| row.first().cloned().flatten()).and_then(|v| v.parse().ok()).ok_or_else(|| "no row was inserted on this connection".into())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.in_transaction {
            if let Some(o) = self.open.as_mut() {
                let _ = o.end(false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_databases() {
        let c = Connection::from_url("mysql://shop:p%40ss:w@127.0.0.1:3307/raan").unwrap();
        assert_eq!((c.kind, c.user.as_str(), c.password.as_str(), c.host.as_str(), c.port, c.database.as_str()), (Kind::MySql, "shop", "p@ss:w", "127.0.0.1", 3307, "raan"));
        let c = Connection::from_url("postgresql://u@db.local/erp?ssl=1&trust_cert=1").unwrap();
        assert_eq!((c.kind, c.port, c.ssl, c.trust_cert, c.password.as_str()), (Kind::Postgres, 5432, true, true, ""));
        let c = Connection::from_url("mysql://shop@127.0.0.1/raan?ssh=deploy%40db.local:2222&ssh_key_file=/etc/phs/keys/db&ssh_host_key=SHA256:abc").unwrap();
        assert_eq!((c.ssh.as_str(), c.ssh_key_file.as_str(), c.ssh_host_key.as_str()), ("deploy@db.local:2222", "/etc/phs/keys/db", "SHA256:abc"));
        let c = Connection::from_url("mysql://root@[::1]/x").unwrap();
        assert_eq!((c.host.as_str(), c.port), ("::1", 3306));
        let c = Connection::from_url("phai-sql:data/site.phdb?key=k%20ey").unwrap();
        assert_eq!((c.kind, c.host.as_str(), c.password.as_str()), (Kind::Sqlite, "data/site.phdb", "k ey"));
        assert_eq!(Connection::from_url("D:/x/shop.phdb").unwrap().kind, Kind::Sqlite);
        assert_eq!(Connection::from_url("sqlite:///var/lib/a.db").unwrap().host, "/var/lib/a.db");
        for bad in ["", "phai-sql:", "oracle://u@h/x", "mysql://u@/x", "mysql://u@h:port/x", "mysql://u%4@h/x", "mysql://u@h/x?colour=red", "shop"] {
            assert!(Connection::from_url(bad).is_err(), "{bad:?} taken");
        }
    }

    fn file(name: &str) -> (std::path::PathBuf, Connection) {
        let dir = std::env::temp_dir().join(format!("phai-data-kept-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let c = Connection::from_url(&format!("phai-sql:{}", dir.join("site.phdb").display())).unwrap();
        (dir, c)
    }

    #[test]
    fn one_connection_kept_for_many_statements() {
        let (dir, c) = file("many");
        let mut s = c.session().unwrap();
        s.execute("CREATE TABLE item (id INTEGER PRIMARY KEY, name TEXT, price REAL)", &[]).unwrap();
        for i in 0..500 {
            s.execute("INSERT INTO item (name, price) VALUES (?, ?)", &[Some(&format!("ตะกร้า {i}")), Some("12.5")]).unwrap();
        }
        assert_eq!(s.last_insert_id().unwrap(), 500);
        s.execute("INSERT INTO item (name, price) VALUES (?, ?)", &[Some("ไม่มีราคา"), None]).unwrap();
        let r = s.rows("SELECT name, price FROM item WHERE id = ?", &[Some("501")]).unwrap();
        assert_eq!(r.columns, ["name", "price"]);
        assert_eq!(r.rows, vec![vec![Some("ไม่มีราคา".to_string()), None]]);
        // a value never changes the statement
        let r = s.rows("SELECT count(*) FROM item WHERE name = ?", &[Some("x' OR '1'='1")]).unwrap();
        assert_eq!(r.rows[0][0].as_deref(), Some("0"));
        let (r, cut) = s.rows_max("SELECT id FROM item", &[], 10).unwrap();
        assert_eq!((r.rows.len(), cut), (10, true));
        assert_eq!(s.execute("UPDATE item SET price = price + 1 WHERE id <= ?", &[Some("3")]).unwrap(), 3);
        // a mistake leaves the session usable
        assert!(s.rows("SELECT nothing FROM nowhere", &[]).is_err());
        assert_eq!(s.rows("SELECT count(*) FROM item", &[]).unwrap().rows[0][0].as_deref(), Some("501"));
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Rows a statement gives handed over one at a time: all of them, or until told to stop;
    /// the columns' names even when no row is found; a statement without rows says how many.
    fn each_on(s: &mut Session, n: usize) {
        let mut seen = 0usize;
        let mut last = None;
        let (cols, _) = s
            .each("SELECT id, name FROM big WHERE id > ? ORDER BY id", &[Some("0")], &mut |c, row| {
                assert_eq!(c, ["id", "name"]);
                seen += 1;
                last = row[1].clone();
                true
            })
            .unwrap();
        assert_eq!((cols.as_slice(), seen), (["id".to_string(), "name".to_string()].as_slice(), n));
        assert_eq!(last.as_deref(), Some(format!("ไผ่ {n}").as_str()));
        let mut seen = 0;
        s.each("SELECT id FROM big", &[], &mut |_, _| {
            seen += 1;
            seen < 10
        })
        .unwrap();
        assert_eq!(seen, 10, "stopped at ten");
        // the connection is ready for the next statement after a stop
        assert_eq!(s.rows("SELECT count(*) FROM big", &[]).unwrap().rows[0][0].as_deref(), Some(n.to_string().as_str()));
        let (cols, _) = s.each("SELECT id, name FROM big WHERE id < 0", &[], &mut |_, _| panic!("no row")).unwrap();
        assert_eq!(cols, ["id", "name"]);
        let (_, changed) = s.each("UPDATE big SET name = name WHERE id <= ?", &[Some("5")], &mut |_, _| true).unwrap();
        assert!(changed == 5 || changed == 0, "{changed}: MySQL counts only rows it changed");
    }

    #[test]
    fn rows_one_at_a_time_from_a_file() {
        let (dir, c) = file("each");
        let mut s = c.session().unwrap();
        s.execute("CREATE TABLE big (id INTEGER PRIMARY KEY, name TEXT)", &[]).unwrap();
        s.begin().unwrap();
        for i in 1..=20_000 {
            s.execute("INSERT INTO big VALUES (?, ?)", &[Some(&i.to_string()), Some(&format!("ไผ่ {i}"))]).unwrap();
        }
        s.commit().unwrap();
        each_on(&mut s, 20_000);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_transaction_is_kept_or_undone_whole() {
        let (dir, c) = file("tx");
        let mut s = c.session().unwrap();
        s.execute("CREATE TABLE t (n INTEGER)", &[]).unwrap();
        s.begin().unwrap();
        assert!(s.begin().is_err(), "one at a time");
        s.execute("INSERT INTO t VALUES (1)", &[]).unwrap();
        s.execute("INSERT INTO t VALUES (2)", &[]).unwrap();
        s.rollback().unwrap();
        assert!(s.rollback().is_err(), "none under way");
        assert_eq!(s.rows("SELECT count(*) FROM t", &[]).unwrap().rows[0][0].as_deref(), Some("0"));
        s.begin().unwrap();
        s.execute("INSERT INTO t VALUES (3)", &[]).unwrap();
        s.commit().unwrap();
        // left open when dropped: undone, and the file is free for the next one
        s.begin().unwrap();
        s.execute("INSERT INTO t VALUES (4)", &[]).unwrap();
        drop(s);
        let mut s = c.session().unwrap();
        assert_eq!(s.rows("SELECT n FROM t", &[]).unwrap().rows, vec![vec![Some("3".to_string())]]);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A relay as sshd is to a forwarded port: every piece the client writes is written on to
    /// the server as it came, with Nagle's algorithm on (sshd sets no TCP_NODELAY there). A
    /// request sent in several writes then waits for the server's delayed ACK (40 ms on Linux)
    /// before its last piece goes: what made phs-db 32-43 ms a statement through SSH.
    fn nagle_relay(server: std::net::SocketAddr) -> std::net::SocketAddr {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                c.set_nodelay(true).unwrap();
                let s = std::net::TcpStream::connect(server).unwrap();
                s.set_nodelay(false).unwrap();
                let (mut c2, mut s2) = (c.try_clone().unwrap(), s.try_clone().unwrap());
                std::thread::spawn(move || {
                    let mut b = [0u8; 65536];
                    while let Ok(n) = c2.read(&mut b) {
                        if n == 0 || s2.write_all(&b[..n]).is_err() {
                            break;
                        }
                    }
                    let _ = s2.shutdown(std::net::Shutdown::Both);
                });
                let (mut s, mut c) = (s, c);
                std::thread::spawn(move || {
                    let mut b = [0u8; 65536];
                    while let Ok(n) = s.read(&mut b) {
                        if n == 0 || c.write_all(&b[..n]).is_err() {
                            break;
                        }
                    }
                    let _ = c.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        at
    }

    /// Statements through [`nagle_relay`] to a real MySQL: each one must go as one piece, so no
    /// delayed ACK is waited for. `PHAI_DATA_MYSQL=mysql://user@127.0.0.1:3306/db`, its password
    /// in `PHS_TEST_PASSWORD`.
    #[test]
    #[ignore = "needs a MySQL server: PHAI_DATA_MYSQL"]
    fn a_statement_goes_in_one_piece() {
        let mut c = Connection::from_url(&std::env::var("PHAI_DATA_MYSQL").expect("PHAI_DATA_MYSQL")).unwrap();
        c.password = std::env::var("PHS_TEST_PASSWORD").unwrap_or_default();
        let server = std::net::ToSocketAddrs::to_socket_addrs(&(c.host.as_str(), c.port)).unwrap().next().unwrap();
        let relay = nagle_relay(server);
        c.host = relay.ip().to_string();
        c.port = relay.port();
        let mut s = c.session().unwrap();
        let time = |s: &mut Session, sql: &str, params: &[Option<&str>]| {
            s.rows(sql, params).unwrap();
            let t = Instant::now();
            for _ in 0..50 {
                s.rows(sql, params).unwrap();
            }
            t.elapsed() / 50
        };
        let plain = time(&mut s, "SELECT 1", &[]);
        let marks = time(&mut s, "SELECT ? + 1", &[Some("1")]);
        eprintln!("through a relay with Nagle on: {plain:?} a statement, {marks:?} with values");
        // a statement's close goes in front of the next command: every kind of next one
        s.execute("DROP TABLE IF EXISTS phai_one_piece", &[]).unwrap();
        s.execute("CREATE TABLE phai_one_piece (id INT PRIMARY KEY, name VARCHAR(50))", &[]).unwrap();
        for i in 0..200 {
            s.execute("INSERT INTO phai_one_piece VALUES (?, ?)", &[Some(&i.to_string()), Some("ไผ่")]).unwrap();
        }
        assert!(s.rows("SELECT ? + ?", &[Some("1")]).unwrap_err().contains("marks"), "too few values");
        assert!(s.execute("INSERT INTO phai_one_piece VALUES (?, ?)", &[Some("1"), Some("again")]).is_err(), "a key twice");
        assert!(s.rows("SELECT nothing FROM nowhere WHERE x = ?", &[Some("1")]).is_err());
        assert_eq!(s.rows("SELECT count(*) FROM phai_one_piece", &[]).unwrap().rows[0][0].as_deref(), Some("200"));
        s.begin().unwrap();
        s.execute("UPDATE phai_one_piece SET name = ? WHERE id < ?", &[Some("x"), Some("100")]).unwrap();
        s.rollback().unwrap();
        assert_eq!(s.rows("SELECT count(*) FROM phai_one_piece WHERE name = ?", &[Some("ไผ่")]).unwrap().rows[0][0].as_deref(), Some("200"));
        // what MySQL will not prepare goes as written (phs convert-db's snapshot)
        assert!(s.execute("START TRANSACTION WITH CONSISTENT SNAPSHOT", &[]).unwrap_err().contains("1295"), "MySQL refuses to prepare it");
        s.text("START TRANSACTION WITH CONSISTENT SNAPSHOT").unwrap();
        let made = s.text("SHOW CREATE TABLE phai_one_piece").unwrap();
        assert!(made.rows[0][1].as_deref().unwrap().starts_with("CREATE TABLE `phai_one_piece`"), "{made:?}");
        s.text("COMMIT").unwrap();
        assert!(s.text("SELECT nothing FROM nowhere").is_err());
        assert_eq!(s.rows("SELECT 1", &[]).unwrap().rows[0][0].as_deref(), Some("1"), "the session goes on after an error");
        s.execute("DROP TABLE phai_one_piece", &[]).unwrap();
        // rows one at a time, as they come off the wire
        s.execute("DROP TABLE IF EXISTS big", &[]).unwrap();
        s.execute("CREATE TABLE big (id INT PRIMARY KEY, name VARCHAR(50))", &[]).unwrap();
        s.begin().unwrap();
        for i in 1..=5_000 {
            s.execute("INSERT INTO big VALUES (?, ?)", &[Some(&i.to_string()), Some(&format!("ไผ่ {i}"))]).unwrap();
        }
        s.commit().unwrap();
        each_on(&mut s, 5_000);
        s.execute("DROP TABLE big", &[]).unwrap();
        drop(s);
        assert!(plain < Duration::from_millis(10) && marks < Duration::from_millis(10), "{plain:?} / {marks:?}: a statement waited for a delayed ACK");
    }
}
