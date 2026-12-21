//! Data connections, as Visual Studio's Server Explorer has them: a MySQL / MariaDB or PostgreSQL
//! server by host, port, user and password, or a SQLite file; its databases, their tables and
//! views, their columns; the rows of a table, changed one at a time; any query, its result as
//! columns and rows. Each call opens a connection of its own and closes it - nothing held open
//! behind the person's back.
//!
//! A remembered password is kept sealed by the system's keeper of secrets, phai-secret (DPAPI on
//! Windows, the kernel keyring on Linux: only this person on this computer reads it back) - see
//! [`protect`] and [`unprotect`].

pub mod firebird;
pub mod mongo;
pub mod net;
pub mod pg;
pub mod resp;
pub mod server;
pub mod schema;
pub mod script;
pub mod sqlite;
pub mod sqltext;
pub mod tds;
pub mod tls;
pub mod tunnel;
pub mod wire;
pub mod kept;
pub use kept::{Rows, Session};

/// Rows handed over one at a time as they come ([`Session::each`]): the columns, then the row
/// (`None` for NULL); `false` stops (the rest are read and let go, none kept).
pub type Sink<'a> = dyn FnMut(&[String], Vec<Option<String>>) -> bool + 'a;

use wire::Result1;

/// What kind of database a connection is to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    MySql,
    Postgres,
    /// A file; `host` is its path.
    Sqlite,
    /// A Firebird server; `database` is the database's file or alias on it.
    Firebird,
    /// Microsoft SQL Server (TDS).
    SqlServer,
    /// Redis, or a server that speaks its protocol (Valkey, Garnet); `database` is its number.
    Redis,
    /// MongoDB, or a server that speaks its protocol.
    MongoDb,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::MySql => "MySQL",
            Kind::Postgres => "PostgreSQL",
            Kind::Sqlite => "SQLite",
            Kind::Firebird => "Firebird",
            Kind::SqlServer => "SQL Server",
            Kind::Redis => "Redis",
            Kind::MongoDb => "MongoDB",
        }
    }
    fn word(self) -> &'static str {
        match self {
            Kind::MySql => "mysql",
            Kind::Postgres => "postgres",
            Kind::Sqlite => "sqlite",
            Kind::Firebird => "firebird",
            Kind::SqlServer => "sqlserver",
            Kind::Redis => "redis",
            Kind::MongoDb => "mongodb",
        }
    }
    fn from_word(w: &str) -> Kind {
        match w {
            "postgres" => Kind::Postgres,
            "sqlite" => Kind::Sqlite,
            "firebird" => Kind::Firebird,
            "sqlserver" => Kind::SqlServer,
            "redis" => Kind::Redis,
            "mongodb" => Kind::MongoDb,
            _ => Kind::MySql,
        }
    }
    /// The port its servers listen on.
    pub fn default_port(self) -> u16 {
        match self {
            Kind::MySql => 3306,
            Kind::Postgres => 5432,
            Kind::Sqlite => 0,
            Kind::Firebird => 3050,
            Kind::SqlServer => 1433,
            Kind::Redis => 6379,
            Kind::MongoDb => 27017,
        }
    }

    /// Whether it is spoken to in SQL. Redis and MongoDB are not: their own commands are, and
    /// their tables are keys and collections.
    pub fn is_sql(self) -> bool {
        !matches!(self, Kind::Redis | Kind::MongoDb)
    }
}

/// A connection to a database.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Connection {
    /// The server - or, for SQLite, the file.
    pub host: String,
    pub port: u16,
    pub user: String,
    /// The user's password - or, for a SQLite file, its key when it is encrypted (phai-sql opens
    /// it as SQLCipher 4 does; see [`sqlite`]).
    pub password: String,
    /// The database to start in; empty for none (PostgreSQL then uses `postgres`).
    pub database: String,
    /// Talk to the server over TLS.
    pub ssl: bool,
    /// Accept the server's certificate though no authority vouches for it - a server's own,
    /// self-signed one, as SQL Server Management Studio's "Trust server certificate".
    pub trust_cert: bool,
    pub kind: Kind,
    /// A Phai Tunnel's address (`https://host/phai-tunnel.php`, see [`tunnel`]): the server is
    /// reached through that PHP file on a web host, `host` and `port` then being where the file
    /// finds it (often `localhost`). MySQL / MariaDB only. Empty: straight to `host`.
    pub tunnel: String,
    /// The tunnel file's key ([`tunnel::new_key`]), written into the file when it was made.
    pub tunnel_key: String,
    /// An SSH server to go through (`user@host` or `user@host:port`, see [`net`]): `host` and
    /// `port` are then where that server finds the database (often `127.0.0.1`). Every kind of
    /// server but a SQLite file. Empty: straight to `host`.
    pub ssh: String,
    /// The SSH user's password.
    pub ssh_password: String,
    /// An OpenSSH private key file (ssh-ed25519, no passphrase), tried instead of the password.
    pub ssh_key_file: String,
    /// The SSH server's key as remembered the first time (`SHA256:...`); a different one is
    /// refused. [`Connection::ssh_check`] gives it.
    pub ssh_host_key: String,
    /// The server as the person chose it, one of [`PRODUCTS`]' names (`Phai SQL`, `MariaDB`):
    /// `kind` is only the protocol it speaks. Empty (a connection kept before 2026-12-12): the
    /// kind's own server ([`Kind::name`]). [`Connection::is_what_was_chosen`] holds the server to it.
    pub product: String,
}

/// The servers a connection may be made to, as people know them: the name, the protocol it
/// speaks, and the port it listens on unless set otherwise. MariaDB, Phai SQL, Percona Server and
/// TiDB speak MySQL's protocol; CockroachDB, YugabyteDB and TimescaleDB PostgreSQL's; Valkey and
/// Garnet Redis's. Phai SQL's port is where its server says it listens (phai_sql::server::running)
/// when one runs on this computer.
pub const PRODUCTS: [(&str, Kind, u16); 13] = [
    ("MySQL", Kind::MySql, 3306),
    ("MariaDB", Kind::MySql, 3306),
    ("Phai SQL", Kind::MySql, 3306),
    ("Percona Server", Kind::MySql, 3306),
    ("TiDB", Kind::MySql, 4000),
    ("PostgreSQL", Kind::Postgres, 5432),
    ("CockroachDB", Kind::Postgres, 26257),
    ("YugabyteDB", Kind::Postgres, 5433),
    ("TimescaleDB", Kind::Postgres, 5432),
    ("SQL Server", Kind::SqlServer, 1433),
    ("Firebird", Kind::Firebird, 3050),
    ("Redis / Valkey / Garnet", Kind::Redis, 6379),
    ("MongoDB", Kind::MongoDb, 27017),
];

/// Which of [`PRODUCTS`] a MySQL-protocol server is, from its version (`8.0.27-PhaiSQL-0.1.0`,
/// `5.5.5-10.11.6-MariaDB`, `8.0.11-TiDB-v7.5.0`) and its `@@version_comment` (Percona Server's
/// says so).
pub fn mysql_product(version: &str, comment: &str) -> &'static str {
    let v = version.to_ascii_lowercase();
    if v.contains("phaisql") {
        "Phai SQL"
    } else if v.contains("mariadb") {
        "MariaDB"
    } else if v.contains("tidb") {
        "TiDB"
    } else if comment.to_ascii_lowercase().contains("percona") {
        "Percona Server"
    } else {
        "MySQL"
    }
}

/// Which of [`PRODUCTS`] a PostgreSQL-protocol server is, from `SELECT version()`
/// (`CockroachDB CCL v23.1...`, `PostgreSQL 11.2-YB-2.20...`). TimescaleDB is PostgreSQL with
/// an extension: this says PostgreSQL for it ([`Connection::is_what_was_chosen`] looks for the
/// extension).
pub fn postgres_product(version: &str) -> &'static str {
    let v = version.to_ascii_lowercase();
    if v.contains("cockroachdb") {
        "CockroachDB"
    } else if v.contains("-yb-") || v.contains("yugabytedb") {
        "YugabyteDB"
    } else {
        "PostgreSQL"
    }
}

/// A column of a table, as the server describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub ty: String,
    pub nullable: bool,
    /// `PRI` for the primary key's columns, `UNI`, `MUL` or empty.
    pub key: String,
}

/// A query's result: its columns and rows as text, or for a statement without rows how many it
/// changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub affected: u64,
    /// More rows came than are kept.
    pub cut: bool,
}

/// At most this many rows are kept of a result, unless the program says otherwise
/// ([`set_result_rows`]).
pub const MAX_ROWS: usize = 1000;

static RESULT_ROWS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(MAX_ROWS);

/// How many rows a query's result keeps (SQL run by a person: a script's sets, a statement with
/// values) - MAX_ROWS until the program sets it, as SSMS's SET ROWCOUNT option.
pub fn result_rows() -> usize {
    RESULT_ROWS.load(std::sync::atomic::Ordering::Relaxed)
}

/// A result keeps at most `n` rows from now on (1 at least).
pub fn set_result_rows(n: usize) {
    RESULT_ROWS.store(n.max(1), std::sync::atomic::Ordering::Relaxed);
}

/// A name quoted for MySQL: `back``tick` style.
pub fn quote(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// A name quoted the standard way, as PostgreSQL and SQLite take it: `"double""quoted"`.
pub fn quote_std(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A plan written as an indented tree (MySQL's FORMAT=TREE, PostgreSQL's EXPLAIN): a line with
/// the arrow `->` is a step, its depth `(indent + shift) / step`; a line without one is a detail
/// of the step before it, one deeper (the first line, PostgreSQL's top step, is depth 0).
fn tree_lines(lines: &[String], step: usize, shift: usize) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut last = 0;
    for l in lines.iter().filter(|l| !l.trim().is_empty()) {
        let indent = l.len() - l.trim_start().len();
        let t = l.trim_start();
        if let Some(rest) = t.strip_prefix("->") {
            last = (indent + shift) / step;
            out.push((last, rest.trim().to_string()));
        } else if out.is_empty() {
            last = 0;
            out.push((0, t.trim_end().to_string()));
        } else {
            out.push((last + 1, t.trim_end().to_string()));
        }
    }
    out
}

/// One statement's result as a grid.
fn grid_of(r: Result1, cut: bool) -> Grid {
    Grid {
        rows: r.rows.into_iter().map(|row| row.into_iter().map(|v| v.unwrap_or_else(|| "NULL".into())).collect()).collect(),
        columns: r.columns,
        affected: r.affected,
        cut,
    }
}

/// MySQL's classic EXPLAIN table as plan lines: `SIMPLE t: ref using k, rows 3 (Using where)`,
/// a row a line, the outer query's rows first and the others under them.
fn explain_rows(columns: &[String], rows: &[Vec<Option<String>>]) -> Vec<(usize, String)> {
    let at = |row: &[Option<String>], name: &str| columns.iter().position(|c| c.eq_ignore_ascii_case(name)).and_then(|i| row.get(i).cloned().flatten()).unwrap_or_default();
    rows.iter()
        .map(|r| {
            let mut line = format!("{} {}: {}", at(r, "select_type"), at(r, "table"), at(r, "type"));
            let key = at(r, "key");
            if !key.is_empty() {
                line.push_str(&format!(" using {key}"));
            }
            let n = at(r, "rows");
            if !n.is_empty() {
                line.push_str(&format!(", rows {n}"));
            }
            let extra = at(r, "Extra");
            if !extra.is_empty() {
                line.push_str(&format!(" ({extra})"));
            }
            (usize::from(at(r, "id") != "1"), line)
        })
        .collect()
}

/// What a script did, statement by statement - as SSMS shows it: a grid for each statement (with
/// rows, or how many it changed), and the error that stopped it, after what ran before it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batch {
    pub sets: Vec<Grid>,
    pub error: Option<String>,
}

fn to_grid(results: Vec<(Result1, bool)>) -> Grid {
    let mut grid = Grid::default();
    for (r, cut) in results {
        if r.columns.is_empty() {
            grid.affected += r.affected;
        } else {
            grid.columns = r.columns;
            grid.rows = r.rows.into_iter().map(|row| row.into_iter().map(|v| v.unwrap_or_else(|| "NULL".into())).collect()).collect();
            grid.cut = cut;
        }
    }
    grid
}

impl Connection {
    /// How the connection is named in the tree.
    pub fn label(&self) -> String {
        let db = if self.database.is_empty() { String::new() } else { format!("/{}", self.database) };
        match self.kind {
            Kind::Sqlite => format!("SQLite · {}", std::path::Path::new(&self.host).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| self.host.clone())),
            _ => format!("{} · {}@{}:{}{}{}", self.product_name(), self.user, self.host, self.port, db, self.via()),
        }
    }

    /// The server as chosen: [`Connection::product`], or the kind's own when none was kept.
    pub fn product_name(&self) -> &str {
        if self.product.trim().is_empty() {
            self.kind.name()
        } else {
            &self.product
        }
    }

    /// Which of [`PRODUCTS`] the server answering is (connecting to ask): for MySQL's and
    /// PostgreSQL's protocols, read from what it says of itself; for the others, the one there is.
    pub fn identify(&self) -> Result<String, String> {
        match self.kind {
            Kind::MySql => {
                let version = self.test()?;
                let comment = self.strings(None, "SELECT @@version_comment", &[]).ok().and_then(|r| r.into_iter().next()).and_then(|r| r.into_iter().next()).unwrap_or_default();
                Ok(mysql_product(&version, &comment).to_string())
            }
            Kind::Postgres => {
                let v = self.strings(None, "SELECT version()", &[])?.into_iter().next().and_then(|r| r.into_iter().next()).unwrap_or_default();
                Ok(postgres_product(&v).to_string())
            }
            _ => {
                self.test()?;
                Ok(self.product_name().to_string())
            }
        }
    }

    /// The server is the one chosen ([`Connection::product_name`]): Ok, or what it is instead.
    /// Nothing near is taken for it: MySQL is not MariaDB, Percona Server or Phai SQL, though they
    /// speak one protocol. TimescaleDB is a PostgreSQL server that has the extension.
    pub fn is_what_was_chosen(&self) -> Result<Result<(), String>, String> {
        let is = self.identify()?;
        let want = self.product_name();
        if is == want {
            return Ok(Ok(()));
        }
        if want == "TimescaleDB" && is == "PostgreSQL" {
            let has = !self.strings(None, "SELECT 1 FROM pg_available_extensions WHERE name = 'timescaledb'", &[])?.is_empty();
            return Ok(if has { Ok(()) } else { Err(is) });
        }
        Ok(Err(is))
    }

    /// ` via <the tunnel's host>` or ` via SSH <host>`, or nothing when the connection is direct.
    pub fn via(&self) -> String {
        if !self.ssh.trim().is_empty() {
            return match net::parse_server(&self.ssh) {
                Ok((_, host, _)) => format!(" via SSH {host}"),
                Err(_) => " via SSH".into(),
            };
        }
        if self.tunnel.trim().is_empty() {
            return String::new();
        }
        match tunnel::parse_url(&self.tunnel) {
            Ok(u) => format!(" via {}", u.host),
            Err(_) => " via a tunnel".into(),
        }
    }

    /// The SSH server the drivers go through, if any.
    fn route(&self) -> Option<net::Ssh<'_>> {
        (!self.ssh.trim().is_empty()).then(|| net::Ssh { server: &self.ssh, password: &self.ssh_password, key_file: &self.ssh_key_file, host_key: &self.ssh_host_key })
    }

    /// A SQLite file is opened on this computer: neither the PHP tunnel nor SSH reaches it.
    fn file(&self) -> Result<&str, String> {
        if !self.ssh.trim().is_empty() || !self.tunnel.trim().is_empty() {
            return Err("A SQLite file is opened on this computer; SSH and the PHP tunnel are for servers".into());
        }
        Ok(&self.host)
    }

    /// Logs in to the SSH server only: its key (`SHA256:...`) and the key's kind, to remember in
    /// `ssh_host_key` (a changed one is refused, as at every connection).
    pub fn ssh_check(&self) -> Result<(String, String), String> {
        let Some(s) = self.route() else { return Err("No SSH server is set".into()) };
        net::ssh_check(&s, std::time::Duration::from_secs(10))
    }

    /// Only MySQL and MariaDB go through the PHP tunnel.
    fn direct(&self) -> Result<(), String> {
        if self.tunnel.trim().is_empty() || self.kind == Kind::MySql {
            Ok(())
        } else {
            Err(format!("The PHP tunnel reaches MySQL and MariaDB only, not {}", self.kind.name()))
        }
    }

    /// A URL for a program's code - the password left out, to come from somewhere safer.
    pub fn url_without_password(&self) -> String {
        let db = if self.database.is_empty() { String::new() } else { format!("/{}", self.database) };
        match self.kind {
            Kind::Sqlite => format!("sqlite://{}", self.host),
            k => format!("{}://{}@{}:{}{}", k.word(), self.user, self.host, self.port, db),
        }
    }

    /// A name quoted as this kind of database takes it.
    pub fn q(&self, name: &str) -> String {
        if self.kind == Kind::MySql { quote(name) } else { quote_std(name) }
    }

    /// The `n`th value's mark in a statement, from 1: `?`, PostgreSQL's `$n`, SQL Server's `@Pn`.
    pub fn mark(&self, n: usize) -> String {
        match self.kind {
            Kind::Postgres => format!("${n}"),
            Kind::SqlServer => format!("@P{n}"),
            _ => "?".into(),
        }
    }

    /// The end of a SELECT that keeps `n` rows from row `offset` on, in this kind's words: LIMIT
    /// (and OFFSET), or the standard OFFSET ... FETCH that SQL Server and Firebird take - SQL
    /// Server's only after an ORDER BY.
    pub fn page_clause(&self, n: usize, offset: usize) -> String {
        match self.kind {
            Kind::SqlServer | Kind::Firebird => format!(" OFFSET {offset} ROWS FETCH NEXT {n} ROWS ONLY"),
            _ if offset == 0 => format!(" LIMIT {n}"),
            _ => format!(" LIMIT {n} OFFSET {offset}"),
        }
    }

    /// What Browse and Select Top Rows run for `n` rows of a table from `offset`: SQL in this
    /// kind's words, or mongosh's find for MongoDB. None for Redis, whose keys are read whole
    /// ([`Connection::table_rows_top`]).
    pub fn page_sql(&self, database: &str, table: &str, n: usize, offset: usize) -> Option<String> {
        let t = self.table_ref(database, table);
        match self.kind {
            Kind::Redis => None,
            Kind::MongoDb => Some(format!("db.getCollection({table:?}).find({{}}).skip({offset}).limit({n})")),
            Kind::SqlServer => Some(format!("SELECT * FROM {t} ORDER BY (SELECT NULL){}", self.page_clause(n, offset))),
            _ => Some(format!("SELECT * FROM {t}{}", self.page_clause(n, offset))),
        }
    }

    /// A table as a statement names it: `db`.`t`, "t", or PostgreSQL's "schema"."t".
    pub fn table_ref(&self, database: &str, table: &str) -> String {
        match self.kind {
            Kind::MySql => format!("{}.{}", quote(database), quote(table)),
            Kind::Sqlite | Kind::Firebird | Kind::Redis | Kind::MongoDb => quote_std(table),
            Kind::Postgres | Kind::SqlServer => match table.split_once('.') {
                Some((schema, name)) => format!("{}.{}", quote_std(schema), quote_std(name)),
                None => quote_std(table),
            },
        }
    }

    fn mysql(&self, database: Option<&str>) -> Result<My, String> {
        let db = database.filter(|d| !d.is_empty()).map(str::to_string).or_else(|| (!self.database.is_empty()).then(|| self.database.clone()));
        if !self.tunnel.trim().is_empty() {
            if !self.ssh.trim().is_empty() {
                return Err("A connection goes through the PHP tunnel or through SSH, not both".into());
            }
            let l = tunnel::Login { url: &self.tunnel, key: &self.tunnel_key, trust_cert: self.trust_cert, host: &self.host, port: self.port, user: &self.user, password: &self.password, database: db.as_deref() };
            return Ok(My::Tunnel(tunnel::Conn::new(&l)?));
        }
        Ok(My::Wire(wire::Conn::connect(&wire::Login { host: &self.host, port: self.port, user: &self.user, password: &self.password, database: db.as_deref(), ssl: self.ssl, trust_cert: self.trust_cert, ssh: self.route() })?))
    }

    fn postgres(&self, database: Option<&str>) -> Result<pg::Conn, String> {
        self.direct()?;
        let db = database.filter(|d| !d.is_empty()).unwrap_or(&self.database).to_string();
        pg::Conn::connect(&pg::Login { host: &self.host, port: self.port, user: &self.user, password: &self.password, database: &db, ssl: self.ssl, trust_cert: self.trust_cert, ssh: self.route() })
    }

    /// The login a driver of its own takes, in `database` or the connection's.
    fn login<'a>(&'a self, database: Option<&'a str>) -> pg::Login<'a> {
        let db = database.filter(|d| !d.is_empty()).unwrap_or(&self.database);
        pg::Login { host: &self.host, port: self.port, user: &self.user, password: &self.password, database: db, ssl: self.ssl, trust_cert: self.trust_cert, ssh: self.route() }
    }

    fn firebird(&self, database: Option<&str>) -> Result<firebird::Conn, String> {
        self.direct()?;
        firebird::Conn::connect(&self.login(database))
    }

    fn tds(&self, database: Option<&str>) -> Result<tds::Conn, String> {
        self.direct()?;
        tds::Conn::connect(&self.login(database))
    }

    fn resp(&self, database: Option<&str>) -> Result<resp::Conn, String> {
        self.direct()?;
        resp::Conn::connect(&self.login(database))
    }

    fn mongo(&self, database: Option<&str>) -> Result<mongo::Conn, String> {
        self.direct()?;
        mongo::Conn::connect(&self.login(database))
    }

    /// Every result of `sql` in `database`.
    fn run(&self, database: Option<&str>, sql: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        match self.kind {
            Kind::MySql => self.mysql(database)?.query(sql, max),
            Kind::Postgres => self.postgres(database)?.query(sql, max),
            Kind::Sqlite => sqlite::query(self.file()?, &self.password, sql, max),
            Kind::Firebird => self.firebird(database)?.query(sql, max),
            Kind::SqlServer => self.tds(database)?.query(sql, max),
            Kind::Redis => self.resp(database)?.query(sql, max),
            Kind::MongoDb => self.mongo(database)?.query(sql, max),
        }
    }

    fn run_params(&self, database: Option<&str>, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        match self.kind {
            Kind::MySql => self.mysql(database)?.execute(sql, params, max),
            Kind::Postgres => self.postgres(database)?.execute(sql, params, max),
            Kind::Sqlite => sqlite::execute(self.file()?, &self.password, sql, params, max),
            Kind::Firebird => self.firebird(database)?.execute(sql, params, max),
            Kind::SqlServer => self.tds(database)?.execute(sql, params, max),
            Kind::Redis => self.resp(database)?.execute(sql, params, max),
            Kind::MongoDb => self.mongo(database)?.execute(sql, params, max),
        }
    }

    pub(crate) fn strings(&self, database: Option<&str>, sql: &str, params: &[Option<&str>]) -> Result<Vec<Vec<String>>, String> {
        let r = if params.is_empty() { self.run(database, sql, usize::MAX)?.into_iter().next().map(|(r, _)| r).unwrap_or_default() } else { self.run_params(database, sql, params, usize::MAX)?.0 };
        Ok(r.rows.into_iter().map(|row| row.into_iter().map(|v| v.unwrap_or_default()).collect()).collect())
    }

    /// Connects and says which server it is: `8.0.36`, `16.2`, the SQLite library's version.
    pub fn test(&self) -> Result<String, String> {
        match self.kind {
            Kind::MySql => match self.mysql(None)? {
                My::Wire(c) => Ok(c.server_version.clone()),
                My::Tunnel(mut c) => c.hello(),
            },
            Kind::Postgres => Ok(self.postgres(None)?.server_version.clone()),
            Kind::Sqlite => sqlite::version(self.file()?, &self.password),
            Kind::Firebird => Ok(self.firebird(None)?.server_version.clone()),
            Kind::SqlServer => Ok(self.tds(None)?.server_version.clone()),
            Kind::Redis => Ok(self.resp(None)?.server_version.clone()),
            Kind::MongoDb => Ok(self.mongo(None)?.server_version.clone()),
        }
    }

    /// The databases the user may see, the server's own left out. A SQLite file is one: `main`.
    pub fn databases(&self) -> Result<Vec<String>, String> {
        match self.kind {
            Kind::MySql => {
                let all = self.strings(None, "SHOW DATABASES", &[])?;
                Ok(all.into_iter().filter_map(|r| r.into_iter().next()).filter(|d| !["information_schema", "performance_schema", "mysql", "sys"].contains(&d.as_str())).collect())
            }
            Kind::Postgres => Ok(self.strings(None, "SELECT datname FROM pg_database WHERE NOT datistemplate AND datallowconn ORDER BY 1", &[])?.into_iter().filter_map(|r| r.into_iter().next()).collect()),
            Kind::Sqlite => Ok(vec!["main".into()]),
            Kind::Firebird => self.firebird(None)?.databases(),
            // The server's list, from master: the connection's own database may not be there yet.
            Kind::SqlServer => self.tds(Some("master"))?.databases(),
            Kind::Redis => self.resp(None)?.databases(),
            Kind::MongoDb => self.mongo(None)?.databases(),
        }
    }

    /// The tables and views of a database: name, and whether it is a view. PostgreSQL's outside
    /// the `public` schema are named `schema.table`.
    pub fn tables(&self, database: &str) -> Result<Vec<(String, bool)>, String> {
        match self.kind {
            Kind::MySql => {
                let rows = self.strings(Some(database), &format!("SHOW FULL TABLES FROM {}", quote(database)), &[])?;
                Ok(rows.into_iter().map(|r| (r.first().cloned().unwrap_or_default(), r.get(1).is_some_and(|k| k.eq_ignore_ascii_case("VIEW")))).collect())
            }
            Kind::Postgres => {
                let rows = self.strings(Some(database), "SELECT table_schema, table_name, table_type FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog', 'information_schema') ORDER BY 1, 2", &[])?;
                Ok(rows
                    .into_iter()
                    .map(|r| {
                        let name = if r[0] == "public" { r[1].clone() } else { format!("{}.{}", r[0], r[1]) };
                        (name, r.get(2).is_some_and(|k| k == "VIEW"))
                    })
                    .collect())
            }
            Kind::Sqlite => {
                let rows = self.strings(None, "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name", &[])?;
                Ok(rows.into_iter().map(|r| (r[0].clone(), r.get(1).is_some_and(|k| k == "view"))).collect())
            }
            Kind::Firebird => self.firebird(Some(database))?.tables(database),
            Kind::SqlServer => self.tds(Some(database))?.tables(database),
            Kind::Redis => self.resp(Some(database))?.tables(database),
            Kind::MongoDb => self.mongo(Some(database))?.tables(database),
        }
    }

    /// A table's columns.
    pub fn columns(&self, database: &str, table: &str) -> Result<Vec<Column>, String> {
        match self.kind {
            Kind::MySql => {
                let rows = self.strings(Some(database), &format!("SHOW COLUMNS FROM {} FROM {}", quote(table), quote(database)), &[])?;
                Ok(rows
                    .into_iter()
                    .map(|r| {
                        let get = |i: usize| r.get(i).cloned().unwrap_or_default();
                        Column { name: get(0), ty: get(1), nullable: get(2) == "YES", key: get(3) }
                    })
                    .collect())
            }
            Kind::Postgres => {
                let (schema, name) = table.split_once('.').unwrap_or(("public", table));
                let sql = "SELECT c.column_name, CASE WHEN c.character_maximum_length IS NOT NULL THEN c.data_type || '(' || c.character_maximum_length || ')' ELSE c.data_type END, c.is_nullable, \
                           CASE WHEN EXISTS (SELECT 1 FROM information_schema.table_constraints tc JOIN information_schema.key_column_usage k ON tc.constraint_name = k.constraint_name AND tc.table_schema = k.table_schema \
                           WHERE tc.constraint_type = 'PRIMARY KEY' AND tc.table_schema = c.table_schema AND tc.table_name = c.table_name AND k.column_name = c.column_name) THEN 'PRI' ELSE '' END \
                           FROM information_schema.columns c WHERE c.table_schema = $1 AND c.table_name = $2 ORDER BY c.ordinal_position";
                let rows = self.strings(Some(database), sql, &[Some(schema), Some(name)])?;
                Ok(rows.into_iter().map(|r| Column { name: r[0].clone(), ty: r[1].clone(), nullable: r[2] == "YES", key: r[3].clone() }).collect())
            }
            Kind::Sqlite => {
                let rows = self.strings(None, &format!("PRAGMA table_info({})", quote_std(table)), &[])?;
                Ok(rows.into_iter().map(|r| Column { name: r[1].clone(), ty: r[2].clone(), nullable: r[3] == "0", key: if r[5] != "0" { "PRI".into() } else { String::new() } }).collect())
            }
            Kind::Firebird => self.firebird(Some(database))?.columns(database, table),
            Kind::SqlServer => self.tds(Some(database))?.columns(database, table),
            Kind::Redis => self.resp(Some(database))?.columns(database, table),
            Kind::MongoDb => self.mongo(Some(database))?.columns(database, table),
        }
    }

    /// The first rows of a table, as Show Table Data does.
    pub fn table_rows(&self, database: &str, table: &str) -> Result<Grid, String> {
        self.table_rows_top(database, table, MAX_ROWS)
    }

    /// The first `n` rows of a table, as SSMS's Edit Top <n> Rows.
    pub fn table_rows_top(&self, database: &str, table: &str, n: usize) -> Result<Grid, String> {
        let n = n.max(1);
        let own = match self.kind {
            Kind::Firebird => self.firebird(Some(database))?.rows(database, table, n)?,
            Kind::SqlServer => self.tds(Some(database))?.rows(database, table, n)?,
            Kind::Redis => self.resp(Some(database))?.rows(database, table, n)?,
            Kind::MongoDb => self.mongo(Some(database))?.rows(database, table, n)?,
            _ => return Ok(to_grid(self.run(Some(database), &format!("SELECT * FROM {} LIMIT {n}", self.table_ref(database, table)), n)?)),
        };
        Ok(to_grid(vec![own]))
    }

    /// The statement that makes a table as it is now - for Design Table.
    pub fn create_sql(&self, database: &str, table: &str) -> Result<String, String> {
        match self.kind {
            Kind::MySql => Ok(self.strings(Some(database), &format!("SHOW CREATE TABLE {}", self.table_ref(database, table)), &[])?.into_iter().next().and_then(|r| r.get(1).cloned()).unwrap_or_default() + ";"),
            Kind::Sqlite => Ok(self.strings(None, "SELECT sql FROM sqlite_master WHERE name = ?", &[Some(table)])?.into_iter().next().and_then(|r| r.into_iter().next()).unwrap_or_default() + ";"),
            Kind::Redis | Kind::MongoDb => Err(format!("{} has no CREATE TABLE: its {} are made as data is put in", self.kind.name(), if self.kind == Kind::Redis { "keys" } else { "collections" })),
            Kind::Postgres | Kind::Firebird | Kind::SqlServer => {
                let cols = self.columns(database, table)?;
                let mut lines: Vec<String> = cols.iter().map(|c| format!("    {} {}{}", quote_std(&c.name), c.ty, if c.nullable { "" } else { " NOT NULL" })).collect();
                let pk: Vec<String> = cols.iter().filter(|c| c.key == "PRI").map(|c| quote_std(&c.name)).collect();
                if !pk.is_empty() {
                    lines.push(format!("    PRIMARY KEY ({})", pk.join(", ")));
                }
                Ok(format!("CREATE TABLE {} (\n{}\n);", self.table_ref(database, table), lines.join(",\n")))
            }
        }
    }

    /// A new table's statement to start from, in this kind's own words.
    pub fn new_table_sql(&self) -> String {
        match self.kind {
            Kind::MySql => "CREATE TABLE new_table (\n    id INT AUTO_INCREMENT PRIMARY KEY,\n    name VARCHAR(100) NOT NULL,\n    created_at DATETIME DEFAULT CURRENT_TIMESTAMP\n);\n",
            Kind::Postgres => "CREATE TABLE new_table (\n    id INTEGER GENERATED ALWAYS AS IDENTITY PRIMARY KEY,\n    name TEXT NOT NULL,\n    created_at TIMESTAMP DEFAULT now()\n);\n",
            Kind::Sqlite => "CREATE TABLE new_table (\n    id INTEGER PRIMARY KEY AUTOINCREMENT,\n    name TEXT NOT NULL,\n    created_at TEXT DEFAULT CURRENT_TIMESTAMP\n);\n",
            Kind::Firebird => "CREATE TABLE new_table (\n    id INTEGER GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,\n    name VARCHAR(100) NOT NULL,\n    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP\n);\n",
            Kind::SqlServer => "CREATE TABLE new_table (\n    id INT IDENTITY(1,1) PRIMARY KEY,\n    name NVARCHAR(100) NOT NULL,\n    created_at DATETIME2 DEFAULT SYSDATETIME()\n);\n",
            Kind::Redis => "SET new_key \"a value\"\n",
            Kind::MongoDb => "db.createCollection(\"new_collection\")\n",
        }
        .into()
    }

    /// How to change a table, in this kind's own words - for Design Table.
    pub fn alter_examples(&self, database: &str, table: &str) -> String {
        let t = self.table_ref(database, table);
        match self.kind {
            Kind::MySql => format!("-- ALTER TABLE {t} ADD COLUMN note VARCHAR(200) NULL;\n-- ALTER TABLE {t} MODIFY COLUMN note TEXT;\n-- ALTER TABLE {t} RENAME COLUMN note TO remark;\n-- ALTER TABLE {t} DROP COLUMN remark;\n"),
            Kind::Postgres => format!("-- ALTER TABLE {t} ADD COLUMN note TEXT;\n-- ALTER TABLE {t} ALTER COLUMN note TYPE VARCHAR(200);\n-- ALTER TABLE {t} RENAME COLUMN note TO remark;\n-- ALTER TABLE {t} DROP COLUMN remark;\n"),
            Kind::Sqlite => format!("-- ALTER TABLE {t} ADD COLUMN note TEXT;\n-- ALTER TABLE {t} RENAME COLUMN note TO remark;\n-- ALTER TABLE {t} DROP COLUMN remark;\n"),
            Kind::Firebird => format!("-- ALTER TABLE {t} ADD note VARCHAR(200);\n-- ALTER TABLE {t} ALTER COLUMN note TYPE VARCHAR(400);\n-- ALTER TABLE {t} ALTER COLUMN note TO remark;\n-- ALTER TABLE {t} DROP remark;\n"),
            Kind::SqlServer => format!("-- ALTER TABLE {t} ADD note NVARCHAR(200) NULL;\n-- ALTER TABLE {t} ALTER COLUMN note NVARCHAR(400) NULL;\n-- EXEC sp_rename '{table}.note', 'remark', 'COLUMN';\n-- ALTER TABLE {t} DROP COLUMN remark;\n"),
            Kind::Redis | Kind::MongoDb => String::new(),
        }
    }

    /// Runs one statement with value marks (`?`, or `$1`... for PostgreSQL), `params` in their
    /// places (`None` for NULL) - kept apart from the SQL, so a value can never change what the
    /// statement does.
    pub fn execute(&self, database: Option<&str>, sql: &str, params: &[Option<String>]) -> Result<Grid, String> {
        let refs: Vec<Option<&str>> = params.iter().map(|p| p.as_deref()).collect();
        let (r, cut) = self.run_params(database, sql, &refs, result_rows())?;
        Ok(to_grid(vec![(r, cut)]))
    }

    /// `WHERE "k1" = ? AND "k2" = ?`, the marks numbered from `first`.
    fn key_where(&self, keys: &[(String, String)], first: usize) -> String {
        keys.iter().enumerate().map(|(i, (k, _))| format!("{} = {}", self.q(k), self.mark(first + i))).collect::<Vec<_>>().join(" AND ")
    }

    /// The UPDATE of [`Connection::update_cell`] and its values.
    fn update_sql(&self, database: &str, table: &str, column: &str, value: Option<&str>, keys: &[(String, String)]) -> (String, Vec<Option<String>>) {
        let limit = if self.kind == Kind::MySql { " LIMIT 1" } else { "" };
        let sql = format!("UPDATE {} SET {} = {} WHERE {}{limit}", self.table_ref(database, table), self.q(column), self.mark(1), self.key_where(keys, 2));
        let mut params: Vec<Option<String>> = vec![value.map(str::to_string)];
        params.extend(keys.iter().map(|(_, v)| Some(v.clone())));
        (sql, params)
    }

    fn delete_sql(&self, database: &str, table: &str, keys: &[(String, String)]) -> (String, Vec<Option<String>>) {
        let limit = if self.kind == Kind::MySql { " LIMIT 1" } else { "" };
        let sql = format!("DELETE FROM {} WHERE {}{limit}", self.table_ref(database, table), self.key_where(keys, 1));
        (sql, keys.iter().map(|(_, v)| Some(v.clone())).collect())
    }

    fn insert_sql(&self, database: &str, table: &str, values: &[(String, Option<String>)]) -> (String, Vec<Option<String>>) {
        let cols: Vec<String> = values.iter().map(|(c, _)| self.q(c)).collect();
        let marks: Vec<String> = (1..=values.len()).map(|i| self.mark(i)).collect();
        let sql = format!("INSERT INTO {} ({}) VALUES ({})", self.table_ref(database, table), cols.join(", "), marks.join(", "));
        (sql, values.iter().map(|(_, v)| v.clone()).collect())
    }

    /// Changes one value of a row, the row found by its primary key - `keys` its columns and
    /// their values now. How many rows changed: 1, or 0 when the row is no longer there.
    pub fn update_cell(&self, database: &str, table: &str, column: &str, value: Option<&str>, keys: &[(String, String)]) -> Result<u64, String> {
        match self.kind {
            Kind::Redis => return self.resp(Some(database))?.update_cell(database, table, column, value, keys),
            Kind::MongoDb => return self.mongo(Some(database))?.update_cell(database, table, column, value, keys),
            _ => {}
        }
        let (sql, params) = self.update_sql(database, table, column, value, keys);
        Ok(self.execute(Some(database), &sql, &params)?.affected)
    }

    /// Deletes the row with these primary key values.
    pub fn delete_row(&self, database: &str, table: &str, keys: &[(String, String)]) -> Result<u64, String> {
        match self.kind {
            Kind::Redis => return self.resp(Some(database))?.delete_row(database, table, keys),
            Kind::MongoDb => return self.mongo(Some(database))?.delete_row(database, table, keys),
            _ => {}
        }
        let (sql, params) = self.delete_sql(database, table, keys);
        Ok(self.execute(Some(database), &sql, &params)?.affected)
    }

    /// Adds a row: these columns, these values (`None` for NULL); the others take their defaults.
    pub fn insert_row(&self, database: &str, table: &str, values: &[(String, Option<String>)]) -> Result<u64, String> {
        match self.kind {
            Kind::Redis => return self.resp(Some(database))?.insert_row(database, table, values),
            Kind::MongoDb => return self.mongo(Some(database))?.insert_row(database, table, values),
            _ => {}
        }
        let (sql, params) = self.insert_sql(database, table, values);
        Ok(self.execute(Some(database), &sql, &params)?.affected)
    }

    /// `work` done in one transaction on one connection to `database`: all of it kept when it
    /// returns `Ok`, none of it when it fails (or a statement does) - the database as it was.
    /// MySQL's tables must be InnoDB's (its default) for that; MyISAM's keep what was done.
    pub fn transaction<T>(&self, database: &str, work: impl FnOnce(&mut Transaction) -> Result<T, String>) -> Result<T, String> {
        let open = self.open_in(database)?;
        let mut tx = Transaction { conn: self, database: database.to_string(), open };
        tx.begin()?;
        match work(&mut tx) {
            Ok(v) => {
                tx.end(true)?;
                Ok(v)
            }
            Err(e) => {
                let _ = tx.end(false);
                Err(e)
            }
        }
    }

    /// One connection to `database` (empty: the connection's own), open until it is dropped.
    fn open_in(&self, database: &str) -> Result<Open, String> {
        Ok(match self.kind {
            Kind::MySql => match self.mysql(Some(database))? {
                My::Wire(c) => Open::MySql(c),
                My::Tunnel(c) => Open::Tunnel(tunnel::Tx::new(c)),
            },
            Kind::Postgres => Open::Postgres(self.postgres(Some(database))?),
            Kind::Sqlite => Open::Sqlite(sqlite::open(self.file()?, &self.password)?),
            Kind::Firebird => Open::Firebird(self.firebird(Some(database))?),
            Kind::SqlServer => Open::SqlServer(self.tds(Some(database))?),
            Kind::Redis => Open::Redis(self.resp(Some(database))?),
            Kind::MongoDb => Open::MongoDb(self.mongo(Some(database))?),
        })
    }

    /// Runs `sql` - one statement or several - in `database`; the last result with rows is
    /// shown, or how many rows the statements changed.
    /// A new, empty database on the server: MySQL's in utf8mb4 (Thai and all), PostgreSQL's in
    /// UTF8. SQLite has none to make - its database is its file.
    pub fn create_database(&self, name: &str) -> Result<(), String> {
        let n = name.trim();
        if n.is_empty() || !n.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
            return Err(format!("{n:?}: a database's name is letters, digits, _ and -"));
        }
        match self.kind {
            Kind::MySql => self.query(None, &format!("CREATE DATABASE `{n}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci")).map(|_| ()),
            // Made from a database that is there: the one named, or postgres itself.
            Kind::Postgres => self.query(Some(if self.database.trim().is_empty() { "postgres" } else { self.database.trim() }), &format!("CREATE DATABASE \"{n}\" ENCODING 'UTF8'")).map(|_| ()),
            Kind::Sqlite => Err("A SQLite database is its file: add a connection to a new file".into()),
            Kind::Firebird => Err("A Firebird database is a file on the server: Firebird's own isql makes one (CREATE DATABASE '<file>')".into()),
            Kind::SqlServer => self.query(Some("master"), &format!("CREATE DATABASE {}", quote_std(n))).map(|_| ()),
            Kind::Redis => Err("Redis's databases are numbered, 0 to 15: there is none to make".into()),
            Kind::MongoDb => Err("MongoDB makes a database when its first collection is made: db.createCollection(\"name\") in a Query".into()),
        }
    }

    pub fn query(&self, database: Option<&str>, sql: &str) -> Result<Grid, String> {
        Ok(to_grid(self.run(database, sql, MAX_ROWS)?))
    }

    /// The plan the database chose for query `sql` (not run): a step a line, each with its depth
    /// in the plan's tree. A file: its engine's (SQLite's EXPLAIN QUERY PLAN, or phai-sql's
    /// own); MySQL: EXPLAIN FORMAT=TREE; PostgreSQL: EXPLAIN.
    pub fn plan(&self, database: Option<&str>, sql: &str) -> Result<Vec<(usize, String)>, String> {
        let sql = sql.trim().trim_end_matches(';').trim();
        match self.kind {
            Kind::Sqlite => sqlite::plan(self.file()?, &self.password, sql),
            Kind::MySql => match self.run(database, &format!("EXPLAIN FORMAT=TREE {sql}"), usize::MAX) {
                Ok(results) => {
                    let text = results.into_iter().next().and_then(|(r, _)| r.rows.into_iter().next()).and_then(|r| r.into_iter().next().flatten()).unwrap_or_default();
                    Ok(tree_lines(&text.lines().map(str::to_string).collect::<Vec<_>>(), 4, 0))
                }
                // MariaDB, and MySQL before 8.0.16, have no tree: EXPLAIN's table, a line a row.
                Err(e) if e.contains("1791") || e.contains("1064") => {
                    let r = self.run(database, &format!("EXPLAIN {sql}"), usize::MAX)?.into_iter().next().map(|(r, _)| r).unwrap_or_default();
                    Ok(explain_rows(&r.columns, &r.rows))
                }
                Err(e) => Err(e),
            },
            Kind::Postgres => {
                let lines: Vec<String> = self.run(database, &format!("EXPLAIN {sql}"), usize::MAX)?.into_iter().next().map(|(r, _)| r.rows).unwrap_or_default().into_iter().filter_map(|r| r.into_iter().next().flatten()).collect();
                Ok(tree_lines(&lines, 6, 4))
            }
            Kind::Firebird => self.firebird(database)?.plan(sql),
            Kind::SqlServer => self.tds(database)?.plan(sql),
            Kind::Redis => self.resp(database)?.plan(sql),
            Kind::MongoDb => self.mongo(database)?.plan(sql),
        }
    }

    /// Every statement of `sql` with its own result, in order; a statement that fails stops it,
    /// what ran before it kept (a file's; a server's is all or nothing).
    pub fn query_sets(&self, database: Option<&str>, sql: &str) -> Batch {
        let (results, error) = match self.kind {
            Kind::Sqlite => match self.file() {
                Ok(file) => sqlite::query_each(file, &self.password, sql, result_rows()),
                Err(e) => (Vec::new(), Some(e)),
            },
            _ => match self.run(database, sql, result_rows()) {
                Ok(v) => (v, None),
                Err(e) => (Vec::new(), Some(e)),
            },
        };
        Batch { sets: results.into_iter().map(|(r, cut)| grid_of(r, cut)).collect(), error }
    }

    /// As [`Connection::query`], every row kept however many there are - what a report prints.
    pub fn query_all(&self, database: Option<&str>, sql: &str) -> Result<Grid, String> {
        Ok(to_grid(self.run(database, sql, usize::MAX)?))
    }

    /// The SELECT a report reads its rows with: `columns` of `table` (every one when none),
    /// `filter` its WHERE when not empty, sorted by `order` - each a column, `desc` after it to
    /// sort from the largest.
    pub fn select_sql(&self, database: &str, table: &str, columns: &[&str], filter: &str, order: &[&str]) -> String {
        let cols = if columns.is_empty() { "*".to_string() } else { columns.iter().map(|c| self.q(c)).collect::<Vec<_>>().join(", ") };
        let mut sql = format!("SELECT {cols} FROM {}", self.table_ref(database, table));
        if !filter.trim().is_empty() {
            sql.push_str(&format!(" WHERE {}", filter.trim()));
        }
        let keys: Vec<String> = order
            .iter()
            .map(|o| o.trim())
            .filter(|o| !o.is_empty())
            .map(|o| match o.rsplit_once(' ') {
                Some((c, d)) if d.eq_ignore_ascii_case("desc") => format!("{} DESC", self.q(c.trim())),
                Some((c, d)) if d.eq_ignore_ascii_case("asc") => self.q(c.trim()),
                _ => self.q(o),
            })
            .collect();
        if !keys.is_empty() {
            sql.push_str(&format!(" ORDER BY {}", keys.join(", ")));
        }
        sql
    }
}

/// Code for a program to read `table` (or to connect, with none) - with the `mysql` crate, the
/// password from an environment variable rather than written into the code.
pub fn code_for(c: &Connection, table: Option<(&str, &[Column])>) -> String {
    let mut s = String::new();
    s.push_str("// Cargo.toml: phai-data = { path = \"...\" } - the same client Phai Studio's Server Explorer uses.\n\n");
    s.push_str("fn connection() -> phai_data::Connection {\n");
    s.push_str("    phai_data::Connection {\n");
    s.push_str(&format!("        host: {:?}.into(),\n        port: {},\n        user: {:?}.into(),\n", c.host, c.port, c.user));
    s.push_str("        // The password from the environment (PHAI_DB_PASSWORD), not from the code.\n");
    s.push_str("        password: std::env::var(\"PHAI_DB_PASSWORD\").unwrap_or_default(),\n");
    s.push_str(&format!("        database: {:?}.into(),\n        ssl: {},\n        trust_cert: {},\n        kind: phai_data::Kind::{:?},\n        product: {:?}.into(),\n        ..Default::default()\n    }}\n}}\n", c.database, c.ssl, c.trust_cert, c.kind, c.product_name()));
    if let Some((t, cols)) = table {
        let names: Vec<String> = cols.iter().map(|col| c.q(&col.name)).collect();
        let fields: Vec<String> = cols.iter().map(|c| format!("    pub {}: {},", rust_field(&c.name), rust_type(&c.ty, c.nullable))).collect();
        let row_name = rust_struct(t);
        s.push_str(&format!("\n/// A row of `{t}`.\n#[derive(Debug, Clone, Default)]\npub struct {row_name} {{\n{}\n}}\n", fields.join("\n")));
        let reads: Vec<String> = cols
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let f = rust_field(&c.name);
                let ty = rust_type(&c.ty, c.nullable);
                if ty == "String" {
                    format!("            {f}: r[{i}].clone(),")
                } else if ty == "Option<String>" {
                    format!("            {f}: (r[{i}] != \"NULL\").then(|| r[{i}].clone()),")
                } else if ty.starts_with("Option<") {
                    format!("            {f}: r[{i}].parse().ok(),")
                } else if ty == "bool" {
                    format!("            {f}: r[{i}] == \"1\",")
                } else {
                    format!("            {f}: r[{i}].parse().unwrap_or_default(),")
                }
            })
            .collect();
        s.push_str(&format!(
            "\n/// Every row of `{t}`.\npub fn all_{}() -> Result<Vec<{row_name}>, String> {{\n    let grid = connection().query(None, \"SELECT {} FROM {}\")?;\n    Ok(grid\n        .rows\n        .iter()\n        .map(|r| {row_name} {{\n{}\n        }})\n        .collect())\n}}\n",
            rust_field(t),
            names.join(", ").replace('"', "\\\""),
            c.table_ref(&c.database, t).replace('"', "\\\""),
            reads.join("\n")
        ));
    }
    s
}

fn rust_field(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    if out.starts_with(|c: char| c.is_ascii_digit()) || ["type", "match", "fn", "struct", "use", "mod", "ref", "loop", "move", "self"].contains(&out.as_str()) {
        out.insert_str(0, "r_");
    }
    out
}

fn rust_struct(name: &str) -> String {
    let mut out = String::new();
    let mut up = true;
    for c in name.chars() {
        if c.is_alphanumeric() {
            out.push(if up { c.to_ascii_uppercase() } else { c });
            up = false;
        } else {
            up = true;
        }
    }
    if out.is_empty() { "Row".into() } else { out }
}

/// The Rust type a column's values read into.
pub fn rust_type(ty: &str, nullable: bool) -> String {
    let t = ty.to_ascii_lowercase();
    let unsigned = t.contains("unsigned");
    let base = if t.starts_with("tinyint(1)") || t.starts_with("bool") {
        "bool"
    } else if t.starts_with("tinyint") {
        if unsigned { "u8" } else { "i8" }
    } else if t.starts_with("smallint") {
        if unsigned { "u16" } else { "i16" }
    } else if t.starts_with("mediumint") || t.starts_with("int") {
        if unsigned { "u32" } else { "i32" }
    } else if t.starts_with("bigint") {
        if unsigned { "u64" } else { "i64" }
    } else if t.starts_with("float") {
        "f32"
    } else if t.starts_with("double") || t.starts_with("real") {
        "f64"
    } else if t.starts_with("blob") || t.starts_with("binary") || t.starts_with("varbinary") || t.contains("blob") {
        "Vec<u8>"
    } else {
        "String"
    };
    if nullable { format!("Option<{base}>") } else { base.to_string() }
}

// --- remembered passwords, sealed by the system's keeper (phai-secret) ------------------------

/// The label a saved connection's secrets are sealed under (phai-secret's: on Windows DPAPI's
/// entropy, on Linux the associated data), so a blob of another program's does not open here.
const SECRET_LABEL: &str = "Phai Studio data connection";

/// A field of the settings' lines written by phai-secret begins with this; a field of hex alone is
/// an older one (DPAPI without entropy, before 2026-12-18), still read and written over at the
/// next save ([`lines_need_rewrite`]).
const SEALED: &str = "s1";

/// `data` sealed for this person on this computer (phai-secret). None where the system has no
/// keeper: the secret is then not remembered (never written as it is).
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    phai_secret::seal(SECRET_LABEL, data)
}

/// What [`protect`] sealed. None for anything else (another person, computer or label; on Linux,
/// sealed before a reboot).
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    phai_secret::unseal(SECRET_LABEL, data)
}

/// A field as the settings' lines keep it: `s1` and the sealed bytes as hex; empty for nothing, or
/// when it cannot be sealed.
fn seal_field(secret: &str) -> String {
    if secret.is_empty() {
        return String::new();
    }
    protect(secret.as_bytes()).map(|b| format!("{SEALED}{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())).unwrap_or_default()
}

/// A field back: the secret, and whether it was in the older form (to be written over).
fn open_field(field: &str) -> Option<(String, bool)> {
    let (hex, old) = match field.strip_prefix(SEALED) {
        Some(hex) => (hex, false),
        None => (field, true),
    };
    if hex.is_empty() || hex.len() % 2 != 0 || hex.len() > 2 * (phai_secret::MAX_SECRET + 1024) {
        return None;
    }
    let bytes: Vec<u8> = (0..hex.len() / 2).map(|i| hex.get(i * 2..i * 2 + 2).and_then(|x| u8::from_str_radix(x, 16).ok())).collect::<Option<_>>()?;
    let mut plain = if old { unprotect_before_phai_secret(&bytes)? } else { unprotect(&bytes)? };
    let text = String::from_utf8(plain.clone()).ok();
    phai_secret::wipe(&mut plain);
    Some((text?, old))
}

/// Whether `text` (the settings' lines) holds a secret in the older form: the program writes the
/// lines again (`to_lines(&from_lines(text))`), which seals them with phai-secret.
pub fn lines_need_rewrite(text: &str) -> bool {
    text.lines().any(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        [5, 9, 11].iter().any(|&at| f.get(at).is_some_and(|h| !h.is_empty() && !h.starts_with(SEALED)))
    })
}

#[cfg(windows)]
/// A secret as phai-data sealed it before phai-secret (DPAPI, no entropy): still read, once.
fn unprotect_before_phai_secret(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptUnprotectData(&input, None, None, None, None, 0, &mut out) }.ok()?;
    let plain = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
    let v = plain.to_vec();
    // the plain text is not left in memory Windows gave
    phai_secret::wipe(plain);
    unsafe {
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(out.pbData as _)));
    }
    Some(v)
}

/// Elsewhere than Windows nothing was sealed before phai-secret (a password was not remembered).
#[cfg(not(windows))]
fn unprotect_before_phai_secret(_data: &[u8]) -> Option<Vec<u8>> {
    None
}

/// The connections as lines of the settings file - the password apart, encrypted, as hex.
pub fn to_lines(list: &[Connection]) -> String {
    list.iter()
        .map(|c| {
            let pw = seal_field(&c.password);
            let key = seal_field(&c.tunnel_key);
            let ssh_pw = seal_field(&c.ssh_password);
            // a tab or a line break in a field would split the line: kept out
            let f = |t: &str| t.replace(['\t', '\n', '\r'], " ");
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                c.host, c.port, c.user, c.database, c.ssl as u8, pw, c.trust_cert as u8, c.kind.word(), c.tunnel, key,
                f(&c.ssh), ssh_pw, f(&c.ssh_key_file), f(&c.ssh_host_key), f(&c.product)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The connections back from [`to_lines`].
pub fn from_lines(text: &str) -> Vec<Connection> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 5 {
                return None;
            }
            let secret = |at: usize| f.get(at).filter(|h| !h.is_empty()).and_then(|h| open_field(h)).map(|(s, _)| s);
            Some(Connection {
                host: f[0].into(),
                port: f[1].parse().ok()?,
                user: f[2].into(),
                database: f[3].into(),
                ssl: f[4] == "1",
                password: secret(5).unwrap_or_default(),
                trust_cert: f.get(6) == Some(&"1"),
                kind: Kind::from_word(f.get(7).copied().unwrap_or("mysql")),
                tunnel: f.get(8).map(|t| t.to_string()).unwrap_or_default(),
                tunnel_key: secret(9).unwrap_or_default(),
                ssh: f.get(10).map(|t| t.to_string()).unwrap_or_default(),
                ssh_password: secret(11).unwrap_or_default(),
                ssh_key_file: f.get(12).map(|t| t.to_string()).unwrap_or_default(),
                ssh_host_key: f.get(13).map(|t| t.to_string()).unwrap_or_default(),
                product: f.get(14).map(|t| t.to_string()).unwrap_or_default(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What servers say of themselves (MySQL 8.0.27, Phai SQL, MariaDB, TiDB, Percona Server,
    /// PostgreSQL, CockroachDB, YugabyteDB), each named as chosen; and the product kept in the
    /// settings' lines, an older line (no product) read as the kind's own.
    #[test]
    fn products_named_and_kept() {
        assert_eq!(mysql_product("8.0.27", "MySQL Community Server - GPL"), "MySQL");
        assert_eq!(mysql_product("8.0.27-PhaiSQL-0.1.0", "Phai SQL"), "Phai SQL");
        assert_eq!(mysql_product("5.5.5-10.11.6-MariaDB-0+deb12u1", "Debian 12"), "MariaDB");
        assert_eq!(mysql_product("8.0.11-TiDB-v7.5.0", "TiDB Server"), "TiDB");
        assert_eq!(mysql_product("8.0.35-27", "Percona Server (GPL), Release 27"), "Percona Server");
        assert_eq!(postgres_product("PostgreSQL 16.2 on x86_64-pc-linux-gnu"), "PostgreSQL");
        assert_eq!(postgres_product("CockroachDB CCL v23.1.11 (x86_64-pc-linux-gnu)"), "CockroachDB");
        assert_eq!(postgres_product("PostgreSQL 11.2-YB-2.20.1.0-b0 on x86_64-pc-linux-gnu"), "YugabyteDB");
        let c = Connection { host: "127.0.0.1".into(), port: 3307, user: "admin".into(), kind: Kind::MySql, product: "Phai SQL".into(), ..Default::default() };
        assert_eq!(c.label(), "Phai SQL · admin@127.0.0.1:3307");
        let back = from_lines(&to_lines(std::slice::from_ref(&c)));
        assert_eq!(back[0].product, "Phai SQL");
        let old = from_lines("127.0.0.1\t3306\troot\t\t0\t\t0\tmysql");
        assert_eq!(old[0].product_name(), "MySQL");
        assert_eq!(old[0].label(), "MySQL · root@127.0.0.1:3306");
    }

    #[test]
    fn names_values_and_code() {
        assert_eq!(quote("we`ird"), "`we``ird`");
        assert_eq!(rust_type("int(10) unsigned", false), "u32");
        assert_eq!(rust_type("varchar(64)", true), "Option<String>");
        assert_eq!(rust_type("tinyint(1)", false), "bool");
        let c = Connection { host: "localhost".into(), port: 3306, user: "app".into(), password: "secret".into(), database: "shop".into(), ssl: false, trust_cert: false, kind: Kind::MySql, ..Default::default() };
        assert_eq!(c.url_without_password(), "mysql://app@localhost:3306/shop");
        let cols = vec![Column { name: "id".into(), ty: "int(11)".into(), nullable: false, key: "PRI".into() }, Column { name: "type".into(), ty: "varchar(10)".into(), nullable: true, key: String::new() }];
        let code = code_for(&c, Some(("order_items", &cols)));
        assert!(code.contains("pub struct OrderItems"), "{code}");
        assert!(code.contains("pub r_type: Option<String>,"), "{code}");
        assert!(!code.contains("secret"), "the password never goes into code");
    }

    #[test]
    fn remembered_passwords_are_encrypted_and_come_back() {
        let list = vec![Connection { host: "db.local".into(), port: 3307, user: "u".into(), password: "ไผ่-pw".into(), database: String::new(), ssl: true, trust_cert: true, kind: Kind::Postgres, ..Default::default() }, Connection { host: "localhost".into(), port: 3306, user: "shop".into(), password: "pw".into(), tunnel: "https://shop.example.com/phai-tunnel.php".into(), tunnel_key: "ab".repeat(32), ..Default::default() }, Connection { host: "127.0.0.1".into(), port: 5432, user: "app".into(), kind: Kind::Postgres, ssh: "deploy@db.example.com:2222".into(), ssh_password: "ssh-ไผ่".into(), ssh_key_file: r"C:\Users\u\.ssh\id_ed25519".into(), ssh_host_key: "SHA256:WYQvhNopz3nxJdv1rk/Z1MN2me9agbcRt595AHx5Wjk".into(), ..Default::default() }];
        let lines = to_lines(&list);
        assert!(!lines.contains("pw") && !lines.contains("ssh-ไผ่"), "{lines}");
        assert!(!lines.contains(&"ab".repeat(32)), "the tunnel's key kept encrypted: {lines}");
        assert_eq!(from_lines(&lines), list);
        assert!(!lines_need_rewrite(&lines), "sealed by phai-secret: {lines}");
        // a sealed field changed, or another program's blob: no password, never a wrong one
        let mut f: Vec<String> = lines.lines().next().unwrap().split('\t').map(String::from).collect();
        let last = f[5].pop().unwrap();
        f[5].push(if last == '0' { '1' } else { '0' });
        assert_eq!(from_lines(&f.join("\t"))[0].password, "");
        let other = phai_secret::seal("another program", b"pw").unwrap();
        f[5] = format!("s1{}", other.iter().map(|x| format!("{x:02x}")).collect::<String>());
        assert_eq!(from_lines(&f.join("\t"))[0].password, "");
        for odd in ["s1", "s1abc", "zz", "s1zz", "0"] {
            f[5] = odd.into();
            assert_eq!(from_lines(&f.join("\t"))[0].password, "", "{odd:?}");
        }
    }

    /// A password saved before phai-secret (DPAPI without entropy, as hex) still opens, and the
    /// lines say they are to be written again; written again, they are phai-secret's.
    #[cfg(windows)]
    #[test]
    fn a_password_saved_before_phai_secret_opens_and_is_sealed_again() {
        use windows::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};
        let old = |s: &str| {
            let input = CRYPT_INTEGER_BLOB { cbData: s.len() as u32, pbData: s.as_ptr() as *mut u8 };
            let mut out = CRYPT_INTEGER_BLOB::default();
            unsafe { CryptProtectData(&input, windows::core::PCWSTR::null(), None, None, None, 0, &mut out) }.unwrap();
            let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
            unsafe {
                let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(out.pbData as _)));
            }
            v.iter().map(|x| format!("{x:02x}")).collect::<String>()
        };
        let text = format!("db.local\t3306\troot\t\t0\t{}\t0\tmysql\t\t\t\t{}", old("เก่า-pw"), old("ssh-old"));
        assert!(lines_need_rewrite(&text));
        let list = from_lines(&text);
        assert_eq!(list[0].password, "เก่า-pw");
        assert_eq!(list[0].ssh_password, "ssh-old");
        let again = to_lines(&list);
        assert!(!lines_need_rewrite(&again) && again.contains("\ts1"), "{again}");
        assert_eq!(from_lines(&again), list);
        // an older blob is no phai-secret one, nor the other way round
        assert!(unprotect(&old("x").as_bytes().chunks(2).map(|h| u8::from_str_radix(std::str::from_utf8(h).unwrap(), 16).unwrap()).collect::<Vec<_>>()).is_none());
    }

    /// The protocol against the MySQL running here, if one is: a user that does not exist is
    /// turned away by the server - so the handshake, password exchange and error all worked.
    #[test]
    fn a_wrong_user_is_turned_away_by_the_server() {
        let ssl = std::env::var_os("PHAI_TEST_SSL").is_some();
        let c = Connection { host: "127.0.0.1".into(), port: 3306, user: "phai_studio_no_such_user".into(), password: "x".into(), database: String::new(), ssl, trust_cert: ssl, kind: Kind::MySql, ..Default::default() };
        match c.test() {
            Ok(v) => panic!("let in as nobody, server {v}"),
            Err(e) if e.contains("Access denied") || e.contains("1045") => eprintln!("server said: {e}"),
            Err(e) if e.contains("onnect") || e.contains("refused") || e.contains("timed out") => eprintln!("no MySQL here: {e}"),
            Err(e) => panic!("unexpected: {e}"),
        }
    }

    /// A database's name is checked before any server is asked: nothing that could end the
    /// statement or quote out of it. SQLite has no database to make.
    #[test]
    fn a_database_s_name_is_checked_first() {
        let c = Connection { host: "127.0.0.1".into(), port: 1, user: "nobody".into(), kind: Kind::MySql, ..Default::default() };
        for bad in ["", "  ", "a;drop", "x`y", "q\"z", "it's"] {
            assert!(c.create_database(bad).unwrap_err().contains("letters, digits"), "{bad:?}");
        }
        let lite = Connection { host: "x.db".into(), kind: Kind::Sqlite, ..Default::default() };
        assert!(lite.create_database("shop").unwrap_err().contains("SQLite"));
    }

    /// PostgreSQL here, if one is: a role that does not exist is turned away - after the server's
    /// SCRAM challenge, so startup, SCRAM and the error all worked.
    #[test]
    fn postgres_turns_away_a_wrong_role() {
        let c = Connection { host: "127.0.0.1".into(), port: 5432, user: "phai_studio_no_such_role".into(), password: "x".into(), kind: Kind::Postgres, ..Default::default() };
        match c.test() {
            Ok(v) => panic!("let in as nobody, server {v}"),
            Err(e) if e.starts_with("28P01") || e.starts_with("28000") => eprintln!("server said: {e}"),
            Err(e) if e.contains("onnect") || e.contains("refused") => eprintln!("no PostgreSQL here: {e}"),
            Err(e) => panic!("unexpected: {e}"),
        }
    }

    /// SQLite end to end in a file of its own: a table made, rows added, changed and deleted by
    /// their primary key, as Server Explorer does it.
    #[test]
    fn sqlite_tables_rows_and_edits() {
        let path = std::env::temp_dir().join(format!("phai-data-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = Connection { host: path.to_string_lossy().to_string(), kind: Kind::Sqlite, ..Default::default() };
        assert!(c.test().unwrap().starts_with("phai-sql"));
        c.query(None, &c.new_table_sql()).unwrap();
        assert_eq!(c.insert_row("main", "new_table", &[("name".into(), Some("ไผ่".into()))]).unwrap(), 1);
        assert_eq!(c.insert_row("main", "new_table", &[("name".into(), Some("bamboo".into()))]).unwrap(), 1);
        assert_eq!(c.tables("main").unwrap(), vec![("new_table".to_string(), false)]);
        let cols = c.columns("main", "new_table").unwrap();
        assert_eq!(cols[0].name, "id");
        assert_eq!(cols[0].key, "PRI");
        let g = c.table_rows("main", "new_table").unwrap();
        assert_eq!(g.rows.len(), 2);
        assert_eq!(g.rows[0][1], "ไผ่");
        assert_eq!(c.update_cell("main", "new_table", "name", Some("ไผ่สีสุก"), &[("id".into(), "1".into())]).unwrap(), 1);
        assert_eq!(c.delete_row("main", "new_table", &[("id".into(), "2".into())]).unwrap(), 1);
        let g = c.query(None, "SELECT name FROM new_table; ").unwrap();
        assert_eq!(g.rows, vec![vec!["ไผ่สีสุก".to_string()]]);
        assert!(c.create_sql("main", "new_table").unwrap().starts_with("CREATE TABLE new_table"));
        let _ = std::fs::remove_file(&path);
    }
}

/// A table bound to a grid on a form, as a WinForms BindingSource with its TableAdapter: the rows
/// are read with [`Binding::load`], and [`Binding::save`] writes back what the grid now holds -
/// changed cells updated by the primary key, new rows inserted, rows taken out deleted.
/// Every row the grid shows from the table carries its place in what was loaded (1, 2, ...);
/// a row the person added carries 0.
#[derive(Debug)]
pub struct Binding {
    pub conn: Connection,
    pub database: String,
    pub table: String,
    pub columns: Vec<String>,
    pub keys: Vec<String>,
    loaded: std::sync::Mutex<Vec<Vec<String>>>,
}

impl Binding {
    pub fn new(conn: Connection, database: &str, table: &str, columns: &[&str], keys: &[&str]) -> Binding {
        Binding { conn, database: database.into(), table: table.into(), columns: columns.iter().map(|c| c.to_string()).collect(), keys: keys.iter().map(|c| c.to_string()).collect(), loaded: Default::default() }
    }

    fn db(&self) -> Option<&str> {
        (!self.database.is_empty()).then_some(self.database.as_str())
    }

    /// The SELECT the rows are read with.
    fn select(&self) -> String {
        let cols: Vec<String> = self.columns.iter().map(|c| self.conn.q(c)).collect();
        format!("SELECT {} FROM {}", cols.join(", "), self.conn.table_ref(&self.database, &self.table))
    }

    /// The table's rows, its columns in the binding's order - and kept, to know later what changed.
    pub fn load(&self) -> Result<Vec<Vec<String>>, String> {
        self.load_top(MAX_ROWS)
    }

    /// [`Binding::load`], the first `n` rows only - SSMS's Edit Top <n> Rows.
    pub fn load_top(&self, n: usize) -> Result<Vec<Vec<String>>, String> {
        let n = n.max(1);
        let grid = to_grid(self.conn.run(self.db(), &format!("{} LIMIT {n}", self.select()), n)?);
        *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) = grid.rows.clone();
        Ok(grid.rows)
    }

    /// Writes back the grid's rows - each with its place in what was loaded (0 for a new row) -
    /// and says how many changes were made. `NULL` in a cell is SQL's NULL; a new row's empty cells
    /// are left to the table's defaults (an id that numbers itself).
    pub fn save(&self, rows: &[(usize, Vec<String>)]) -> Result<usize, String> {
        let loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner()).clone();
        self.save_against(&loaded, rows)
    }

    /// [`Binding::save`] against `loaded`, the rows as they were read - a web page's, which the
    /// data server keeps nothing of between requests.
    pub fn save_against(&self, loaded: &[Vec<String>], rows: &[(usize, Vec<String>)]) -> Result<usize, String> {
        let at = |name: &str| self.columns.iter().position(|c| c == name);
        let key_of = |row: &[String]| -> Result<Vec<(String, String)>, String> {
            if self.keys.is_empty() {
                return Err(format!("{} has no primary key, so its rows cannot be changed or deleted - only added", self.table));
            }
            self.keys.iter().map(|k| at(k).and_then(|i| row.get(i)).map(|v| (k.clone(), v.clone())).ok_or_else(|| format!("the key {k} is not among the bound columns"))).collect()
        };
        let value = |v: &str| (v != "NULL").then(|| v.to_string());
        // What to do, worked out first: a row the grid cannot have changed (no key) stops it
        // before anything is written.
        // Each changed or deleted row's place in `loaded`, to be checked against the table.
        enum Change {
            Update(usize, usize, Option<String>, Vec<(String, String)>),
            Insert(Vec<(String, Option<String>)>),
            Delete(usize, Vec<(String, String)>),
        }
        let mut seen = vec![false; loaded.len()];
        let mut todo = Vec::new();
        for (place, row) in rows {
            match place.checked_sub(1).filter(|&k| k < loaded.len()) {
                Some(k) => {
                    seen[k] = true;
                    let before = &loaded[k];
                    for i in 0..self.columns.len() {
                        let (now, was) = (row.get(i).map(String::as_str).unwrap_or(""), before.get(i).map(String::as_str).unwrap_or(""));
                        if now != was {
                            todo.push(Change::Update(k, i, value(now), key_of(before)?));
                        }
                    }
                }
                None => {
                    let values: Vec<(String, Option<String>)> = self.columns.iter().zip(row).filter(|(_, v)| !v.is_empty()).map(|(c, v)| (c.clone(), value(v))).collect();
                    if !values.is_empty() {
                        todo.push(Change::Insert(values));
                    }
                }
            }
        }
        for (k, before) in loaded.iter().enumerate() {
            if !seen[k] {
                todo.push(Change::Delete(k, key_of(before)?));
            }
        }
        if todo.is_empty() {
            return Ok(0);
        }
        // All of it, or - when one fails - none of it.
        self.conn.transaction(&self.database, |tx| {
            // Two people at the same rows: the rows changed or deleted here read again inside
            // the transaction (MySQL and PostgreSQL lock them; SQLite's whole file is) - each
            // must still be there, and what this person changed or deleted must still be as they
            // read it, or nothing is saved. Another person's change to another cell of the row
            // is kept; the same new value as theirs is no conflict.
            if todo.iter().any(|c| !matches!(c, Change::Insert(_))) {
                let lock = if self.conn.kind == Kind::Sqlite { "" } else { " FOR UPDATE" };
                let now: std::collections::HashMap<Vec<String>, Vec<String>> = tx
                    .query(&format!("{}{lock}", self.select()))?
                    .into_iter()
                    .filter_map(|r| key_of(&r).ok().map(|k| (k.into_iter().map(|(_, v)| v).collect(), r)))
                    .collect();
                let current = |k: usize| key_of(&loaded[k]).ok().and_then(|key| now.get(&key.into_iter().map(|(_, v)| v).collect::<Vec<_>>()));
                let mut clashes: Vec<usize> = Vec::new();
                for c in &todo {
                    let clash = match c {
                        Change::Update(k, i, v, _) => match current(*k) {
                            None => Some(*k),
                            Some(row) => {
                                let (there, was) = (row.get(*i).map(String::as_str).unwrap_or(""), loaded[*k].get(*i).map(String::as_str).unwrap_or(""));
                                let mine = v.as_deref().unwrap_or("NULL");
                                (there != was && there != mine).then_some(*k)
                            }
                        },
                        Change::Delete(k, _) => match current(*k) {
                            None => None, // deleted already: as this person wanted
                            Some(row) => (row != &loaded[*k]).then_some(*k),
                        },
                        Change::Insert(_) => None,
                    };
                    if let Some(k) = clash.filter(|k| !clashes.contains(k)) {
                        clashes.push(k);
                    }
                }
                if !clashes.is_empty() {
                    let rows: Vec<String> = clashes.iter().filter_map(|&k| key_of(&loaded[k]).ok()).map(|key| key.iter().map(|(c, v)| format!("{c} = {v}")).collect::<Vec<_>>().join(", ")).collect();
                    return Err(format!("{SAVE_CONFLICT}\n{}: {}", self.table, rows.join("; ")));
                }
            }
            for c in &todo {
                match c {
                    Change::Update(_, i, v, keys) => tx.update_cell(&self.table, &self.columns[*i], v.as_deref(), keys)?,
                    Change::Insert(values) => tx.insert_row(&self.table, values)?,
                    Change::Delete(_, keys) => tx.delete_row(&self.table, keys)?,
                };
            }
            Ok(todo.len())
        })
    }
}

/// The first line of the error [`Binding::save`] gives when someone else changed or deleted a row
/// since it was read; the rows' keys follow on the next line. A program shows it in its own
/// language by this line (phai-ui's text tables have it).
pub const SAVE_CONFLICT: &str = "Someone else changed or deleted these rows since they were read, so nothing was saved. Reload, then make the changes again.";

/// A MySQL / MariaDB connection: straight to the server, or through a PHP tunnel.
enum My {
    Wire(wire::Conn),
    Tunnel(tunnel::Conn),
}

impl My {
    fn query(&mut self, sql: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        match self {
            My::Wire(c) => c.query(sql, max),
            My::Tunnel(c) => c.query(sql, max),
        }
    }

    fn execute(&mut self, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        match self {
            My::Wire(c) => c.execute(sql, params, max),
            My::Tunnel(c) => c.execute(sql, params, max),
        }
    }
}

/// One connection, kept open while its statements run.
enum Open {
    MySql(wire::Conn),
    /// Through a PHP tunnel: the writes kept and sent when the transaction ends.
    Tunnel(tunnel::Tx),
    Postgres(pg::Conn),
    Sqlite(Box<dyn sqlite::FileSession>),
    Firebird(firebird::Conn),
    SqlServer(tds::Conn),
    Redis(resp::Conn),
    MongoDb(mongo::Conn),
}

/// A transaction under way ([`Connection::transaction`]): the same changes as a connection's,
/// kept or undone together.
pub struct Transaction<'a> {
    conn: &'a Connection,
    database: String,
    open: Open,
}

impl Transaction<'_> {
    /// One statement, its values in their places: how many rows it changed.
    pub fn execute(&mut self, sql: &str, params: &[Option<String>]) -> Result<u64, String> {
        let refs: Vec<Option<&str>> = params.iter().map(|p| p.as_deref()).collect();
        Ok(self.open.run(sql, &refs, MAX_ROWS)?.0.affected)
    }

    /// Every row of `sql`, as [`Connection::query`] gives them (`NULL` for NULL) - however many.
    pub fn query(&mut self, sql: &str) -> Result<Vec<Vec<String>>, String> {
        let results = match &mut self.open {
            Open::MySql(c) => c.query(sql, usize::MAX)?,
            Open::Tunnel(c) => c.query(sql)?,
            Open::Postgres(c) => c.query(sql, usize::MAX)?,
            Open::Sqlite(c) => c.query(sql, usize::MAX)?,
            Open::Firebird(c) => c.query(sql, usize::MAX)?,
            Open::SqlServer(c) => c.query(sql, usize::MAX)?,
            Open::Redis(c) => c.query(sql, usize::MAX)?,
            Open::MongoDb(c) => c.query(sql, usize::MAX)?,
        };
        Ok(to_grid(results).rows)
    }

    fn begin(&mut self) -> Result<(), String> {
        self.open.begin()
    }

    fn end(&mut self, commit: bool) -> Result<(), String> {
        self.open.end(commit)
    }
}

impl Open {
    /// One statement, its rows handed to `sink` one at a time: MySQL's, PostgreSQL's and a
    /// file's as they are read, never all held; the other kinds' after they came whole. How
    /// many rows it changed (for a statement without rows) and the columns' names.
    fn each(&mut self, sql: &str, refs: &[Option<&str>], sink: &mut Sink) -> Result<(u64, Vec<String>), String> {
        match self {
            Open::MySql(c) => c.execute_each(sql, refs, sink),
            Open::Postgres(c) => c.execute_each(sql, refs, sink),
            Open::Sqlite(c) => c.execute_each(sql, refs, sink),
            other => {
                let (r, _) = other.run(sql, refs, usize::MAX)?;
                for row in r.rows {
                    if !sink(&r.columns, row) {
                        break;
                    }
                }
                Ok((r.affected, r.columns))
            }
        }
    }

    /// One statement on this open connection, its values in their places: its rows (at most
    /// `max`, and whether more came) or how many it changed.
    fn run(&mut self, sql: &str, refs: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        match self {
            Open::MySql(c) => c.execute(sql, refs, max),
            Open::Tunnel(c) => c.execute(sql, refs),
            Open::Postgres(c) => c.execute(sql, refs, max),
            Open::Sqlite(c) => c.execute(sql, refs, max),
            Open::Firebird(c) => c.execute(sql, refs, max),
            Open::SqlServer(c) => c.execute(sql, refs, max),
            Open::Redis(c) => c.execute(sql, refs, max),
            Open::MongoDb(c) => c.execute(sql, refs, max),
        }
    }

    /// One statement sent as written, no value marks (MySQL's text protocol, not prepared): its
    /// last result's rows.
    fn text(&mut self, sql: &str) -> Result<Result1, String> {
        let all = match self {
            Open::MySql(c) => c.query(sql, usize::MAX),
            Open::Tunnel(c) => c.execute(sql, &[]).map(|r| vec![r]),
            Open::Postgres(c) => c.query(sql, usize::MAX),
            Open::Sqlite(c) => c.query(sql, usize::MAX),
            Open::Firebird(c) => c.query(sql, usize::MAX),
            Open::SqlServer(c) => c.query(sql, usize::MAX),
            Open::Redis(c) => c.query(sql, usize::MAX),
            Open::MongoDb(c) => c.query(sql, usize::MAX),
        }?;
        Ok(all.into_iter().last().map(|(r, _)| r).unwrap_or_default())
    }

    fn statement(&mut self, sql: &str) -> Result<(), String> {
        match self {
            Open::MySql(c) => c.query(sql, 0).map(|_| ()),
            Open::Tunnel(c) => c.execute(sql, &[]).map(|_| ()),
            Open::Postgres(c) => c.query(sql, 0).map(|_| ()),
            Open::Sqlite(c) => c.query(sql, 0).map(|_| ()),
            Open::Firebird(c) => c.query(sql, 0).map(|_| ()),
            Open::SqlServer(c) => c.query(sql, 0).map(|_| ()),
            Open::Redis(c) => c.query(sql, 0).map(|_| ()),
            Open::MongoDb(c) => c.query(sql, 0).map(|_| ()),
        }
    }

    /// The transaction begun: in SQL where the database takes it so (SQLite's IMMEDIATE: the
    /// file's write lock taken now, not halfway through), else by the driver's own way.
    fn begin(&mut self) -> Result<(), String> {
        let sql = match self {
            Open::MySql(_) => "START TRANSACTION",
            Open::Postgres(_) => "BEGIN",
            Open::Sqlite(_) => "BEGIN IMMEDIATE",
            Open::Firebird(_) | Open::SqlServer(_) | Open::Redis(_) | Open::MongoDb(_) | Open::Tunnel(_) => "",
        };
        if !sql.is_empty() {
            return self.statement(sql);
        }
        match self {
            Open::Firebird(c) => c.begin(),
            Open::SqlServer(c) => c.begin(),
            Open::Redis(c) => c.begin(),
            Open::MongoDb(c) => c.begin(),
            _ => Ok(()),
        }
    }

    /// The transaction kept (`commit`) or undone.
    fn end(&mut self, commit: bool) -> Result<(), String> {
        match self {
            Open::Firebird(c) => if commit { c.commit() } else { c.rollback() },
            Open::SqlServer(c) => if commit { c.commit() } else { c.rollback() },
            Open::Redis(c) => if commit { c.commit() } else { c.rollback() },
            Open::MongoDb(c) => if commit { c.commit() } else { c.rollback() },
            Open::Tunnel(c) => {
                if commit {
                    c.commit()
                } else {
                    c.rollback();
                    Ok(())
                }
            }
            _ => self.statement(if commit { "COMMIT" } else { "ROLLBACK" }),
        }
    }
}

impl Transaction<'_> {

    /// As [`Connection::update_cell`].
    pub fn update_cell(&mut self, table: &str, column: &str, value: Option<&str>, keys: &[(String, String)]) -> Result<u64, String> {
        match &mut self.open {
            Open::Redis(c) => return c.update_cell(&self.database, table, column, value, keys),
            Open::MongoDb(c) => return c.update_cell(&self.database, table, column, value, keys),
            _ => {}
        }
        let (sql, params) = self.conn.update_sql(&self.database, table, column, value, keys);
        self.execute(&sql, &params)
    }

    /// As [`Connection::delete_row`].
    pub fn delete_row(&mut self, table: &str, keys: &[(String, String)]) -> Result<u64, String> {
        match &mut self.open {
            Open::Redis(c) => return c.delete_row(&self.database, table, keys),
            Open::MongoDb(c) => return c.delete_row(&self.database, table, keys),
            _ => {}
        }
        let (sql, params) = self.conn.delete_sql(&self.database, table, keys);
        self.execute(&sql, &params)
    }

    /// As [`Connection::insert_row`].
    pub fn insert_row(&mut self, table: &str, values: &[(String, Option<String>)]) -> Result<u64, String> {
        match &mut self.open {
            Open::Redis(c) => return c.insert_row(&self.database, table, values),
            Open::MongoDb(c) => return c.insert_row(&self.database, table, values),
            _ => {}
        }
        let (sql, params) = self.conn.insert_sql(&self.database, table, values);
        self.execute(&sql, &params)
    }
}

#[cfg(test)]
mod binding_tests {
    use super::*;

    #[test]
    fn two_people_saving_the_same_row_do_not_overwrite_each_other() {
        let path = std::env::temp_dir().join(format!("phai-two-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = Connection { host: path.to_string_lossy().to_string(), kind: Kind::Sqlite, ..Default::default() };
        c.query(None, "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, phone TEXT); INSERT INTO t (name, phone) VALUES ('A', '1'), ('B', '2'), ('C', '3');").unwrap();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<String>>();
        let (me, other) = (Binding::new(c.clone(), "main", "t", &["id", "name", "phone"], &["id"]), Binding::new(c.clone(), "main", "t", &["id", "name", "phone"], &["id"]));
        let read = me.load().unwrap();
        other.load().unwrap();
        // The other person changes A's phone and B's name, and deletes C.
        other.save(&[(1, s(&["1", "A", "111"])), (2, s(&["2", "BB", "2"]))]).unwrap();
        // Another cell of A: kept with theirs.
        assert_eq!(me.save_against(&read, &[(1, s(&["1", "AA", "1"])), (2, s(&["2", "B", "2"])), (3, s(&["3", "C", "3"]))]).unwrap(), 1);
        assert_eq!(c.query(None, "SELECT name, phone FROM t WHERE id = 1").unwrap().rows, vec![s(&["AA", "111"])]);
        // The cell they changed: nothing saved, the rows named.
        let read = me.load().unwrap();
        other.load().unwrap();
        other.save(&[(1, s(&["1", "AA", "111"])), (2, s(&["2", "Bob", "2"]))]).unwrap();
        let e = me.save_against(&read, &[(1, s(&["1", "AAA", "111"])), (2, s(&["2", "Ben", "2"]))]).unwrap_err();
        assert!(e.starts_with(SAVE_CONFLICT) && e.ends_with("t: id = 2"), "{e}");
        assert_eq!(c.query(None, "SELECT name FROM t WHERE id = 1").unwrap().rows, vec![s(&["AA"])], "not A's change either");
        // The same new value as theirs: no conflict. A row they changed, deleted here: a conflict.
        let read = me.load().unwrap();
        other.load().unwrap();
        other.save(&[(1, s(&["1", "Al", "111"]))]).unwrap();
        assert!(me.save_against(&read, &[(1, s(&["1", "Al", "111"])), (2, s(&["2", "Bob", "2"]))]).is_ok());
        let read = me.load().unwrap();
        other.load().unwrap();
        other.save(&[(1, s(&["1", "Al", "999"])), (2, s(&["2", "Bob", "2"]))]).unwrap();
        assert!(me.save_against(&read, &[(2, s(&["2", "Bob", "2"]))]).unwrap_err().ends_with("t: id = 1"));
        // A row they deleted: changing it is a conflict, deleting it is not.
        let read = me.load().unwrap();
        other.load().unwrap();
        other.save(&[(1, s(&["1", "Al", "999"]))]).unwrap();
        assert!(me.save_against(&read, &[(1, s(&["1", "Al", "999"])), (2, s(&["2", "Bo", "2"]))]).unwrap_err().ends_with("t: id = 2"));
        assert_eq!(me.save_against(&read, &[(1, s(&["1", "Al", "999"]))]).unwrap(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_save_that_fails_halfway_changes_nothing() {
        let path = std::env::temp_dir().join(format!("phai-tx-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = Connection { host: path.to_string_lossy().to_string(), kind: Kind::Sqlite, ..Default::default() };
        c.query(None, "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL); INSERT INTO t (name) VALUES ('A'), ('B');").unwrap();
        let b = Binding::new(c.clone(), "main", "t", &["id", "name"], &["id"]);
        let loaded = b.load().unwrap();
        // A changed, then a new row the table refuses (its name NULL), B deleted.
        let rows = vec![(1, vec!["1".to_string(), "AA".to_string()]), (0, vec!["".to_string(), "NULL".to_string()])];
        assert!(b.save_against(&loaded, &rows).is_err());
        assert_eq!(b.load().unwrap(), loaded, "nothing kept: not A's change, not B's deletion");
        // The same without the bad row: all of it.
        assert_eq!(b.save_against(&loaded, &rows[..1]).unwrap(), 2);
        assert_eq!(b.load().unwrap(), vec![vec!["1".to_string(), "AA".to_string()]]);
        // A transaction of one's own.
        let r: Result<(), String> = c.transaction("main", |tx| {
            tx.insert_row("t", &[("name".into(), Some("C".into()))])?;
            Err("changed my mind".into())
        });
        assert_eq!(r.unwrap_err(), "changed my mind");
        assert_eq!(b.load().unwrap().len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_report_selects_its_rows_sorted() {
        let c = Connection { kind: Kind::Sqlite, ..Default::default() };
        assert_eq!(c.select_sql("main", "orders", &["region", "amount"], "amount > 0", &["region", "amount desc"]), "SELECT \"region\", \"amount\" FROM \"orders\" WHERE amount > 0 ORDER BY \"region\", \"amount\" DESC");
        let m = Connection { kind: Kind::MySql, ..Default::default() };
        assert_eq!(m.select_sql("shop", "orders", &[], "", &[]), "SELECT * FROM `shop`.`orders`");
        let path = std::env::temp_dir().join(format!("phai-all-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let s = Connection { host: path.to_string_lossy().to_string(), kind: Kind::Sqlite, ..Default::default() };
        s.query(None, "CREATE TABLE n (v INTEGER); WITH RECURSIVE r(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM r WHERE x < 1500) INSERT INTO n SELECT x FROM r;").unwrap();
        assert_eq!(s.query(None, "SELECT v FROM n").unwrap().rows.len(), MAX_ROWS);
        assert_eq!(s.query_all(None, "SELECT v FROM n").unwrap().rows.len(), 1500, "a report has every row");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_bound_table_saves_what_the_grid_holds() {
        let path = std::env::temp_dir().join(format!("phai-bind-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = Connection { host: path.to_string_lossy().to_string(), kind: Kind::Sqlite, ..Default::default() };
        c.query(None, "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, phone TEXT); INSERT INTO customers (name, phone) VALUES ('Somchai', '081'), ('Monrak', '02'), ('Gone', NULL);").unwrap();
        let b = Binding::new(c.clone(), "main", "customers", &["id", "name", "phone"], &["id"]);
        let rows = b.load().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2][2], "NULL");
        // The grid now: the first changed, the second as it was, the third taken out, one added.
        let mut first = rows[0].clone();
        first[1] = "สมชาย".into();
        let grid = vec![(1, first), (2, rows[1].clone()), (0, vec![String::new(), "ใหม่".into(), "099".into()])];
        assert_eq!(b.save(&grid).unwrap(), 3, "one cell, one new row, one deleted");
        let after = b.load().unwrap();
        let names: Vec<&str> = after.iter().map(|r| r[1].as_str()).collect();
        assert_eq!(names, ["สมชาย", "Monrak", "ใหม่"]);
        assert_eq!(after[2][0], "4", "the new row numbered by the table");
        // Nothing changed: nothing written.
        let same: Vec<(usize, Vec<String>)> = after.iter().enumerate().map(|(i, r)| (i + 1, r.clone())).collect();
        assert_eq!(b.save(&same).unwrap(), 0);
        let _ = std::fs::remove_file(&path);
    }

    /// A script's statements each with its own result; one that fails stops it, what ran
    /// before it kept with the error - as SSMS shows a batch.
    #[test]
    fn a_scripts_results_statement_by_statement() {
        let path = std::env::temp_dir().join(format!("phai-data-sets-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = Connection { kind: Kind::Sqlite, host: path.to_string_lossy().to_string(), ..Default::default() };
        let b = c.query_sets(None, "CREATE TABLE t (a INTEGER); INSERT INTO t VALUES (1), (2); SELECT a FROM t ORDER BY a; SELECT * FROM nowhere; SELECT 9");
        assert_eq!(b.sets.len(), 3, "{b:?}");
        assert_eq!(b.sets[1].affected, 2);
        assert_eq!(b.sets[2].columns, vec!["a".to_string()]);
        assert_eq!(b.sets[2].rows, vec![vec!["1".to_string()], vec!["2".to_string()]]);
        assert!(b.error.as_deref().is_some_and(|e| e.contains("nowhere")), "{b:?}");
        let ok = c.query_sets(None, "SELECT 1 AS one; SELECT 2 AS two");
        assert_eq!((ok.sets.len(), ok.error.clone()), (2, None));
        assert_eq!(ok.sets[1].columns, vec!["two".to_string()]);
        let _ = std::fs::remove_file(&path);
    }

    /// SSMS's Edit Top <n> Rows: a table's first n rows, read plainly and through a binding.
    #[test]
    fn a_tables_first_rows_as_many_as_asked() {
        let path = std::env::temp_dir().join(format!("phai-data-top-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = Connection { kind: Kind::Sqlite, host: path.to_string_lossy().to_string(), ..Default::default() };
        c.query_sets(None, "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO t (name) VALUES ('a'), ('b'), ('c')");
        let g = c.table_rows_top("main", "t", 2).unwrap();
        assert_eq!((g.rows.len(), g.rows[1][1].as_str()), (2, "b"));
        assert_eq!(c.table_rows("main", "t").unwrap().rows.len(), 3);
        let b = Binding::new(c.clone(), "main", "t", &["id", "name"], &["id"]);
        assert_eq!(b.load_top(1).unwrap(), vec![vec!["1".to_string(), "a".to_string()]]);
        assert_eq!(b.load().unwrap().len(), 3);
        let _ = std::fs::remove_file(&path);
    }

    /// A plan as an indented tree becomes steps with depths: MySQL's FORMAT=TREE, PostgreSQL's
    /// EXPLAIN (its details under a step one deeper), SQLite's rows by their parents.
    #[test]
    fn plans_become_steps_with_depths() {
        let mysql: Vec<String> = ["-> Nested loop inner join  (cost=1.1 rows=1)", "    -> Table scan on t  (cost=0.35 rows=1)", "    -> Index lookup on u using ut (t_id=t.id)  (cost=0.35 rows=1)"].iter().map(|s| s.to_string()).collect();
        assert_eq!(tree_lines(&mysql, 4, 0), vec![(0, "Nested loop inner join  (cost=1.1 rows=1)".to_string()), (1, "Table scan on t  (cost=0.35 rows=1)".to_string()), (1, "Index lookup on u using ut (t_id=t.id)  (cost=0.35 rows=1)".to_string())]);
        let pg: Vec<String> = ["Hash Join  (cost=1.09..2.20 rows=3 width=64)", "  Hash Cond: (u.t_id = t.id)", "  ->  Seq Scan on u  (cost=0.00..1.03 rows=3 width=36)", "  ->  Hash  (cost=1.04..1.04 rows=4 width=36)", "        ->  Seq Scan on t  (cost=0.00..1.04 rows=4 width=36)", "              Filter: (a > 1)"].iter().map(|s| s.to_string()).collect();
        let steps = tree_lines(&pg, 6, 4);
        assert_eq!(steps.iter().map(|(d, _)| *d).collect::<Vec<_>>(), vec![0, 1, 1, 1, 2, 3]);
        assert_eq!(steps[4].1, "Seq Scan on t  (cost=0.00..1.04 rows=4 width=36)");
        let rows: Vec<Vec<String>> = [["2", "0", "0", "SCAN t"], ["5", "0", "0", "SEARCH u USING INDEX ut (t_id=?)"], ["9", "5", "0", "detail"]].iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
        assert_eq!(sqlite::depths_of(&rows), vec![(0, "SCAN t".to_string()), (0, "SEARCH u USING INDEX ut (t_id=?)".to_string()), (1, "detail".to_string())]);
        // The built-in SQLite's own plan, through Connection::plan.
        let path = std::env::temp_dir().join(format!("phai-data-plan-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = Connection { kind: Kind::Sqlite, host: path.to_string_lossy().to_string(), ..Default::default() };
        c.query(None, "CREATE TABLE t (id INTEGER PRIMARY KEY, a INTEGER); CREATE INDEX ta ON t (a)").unwrap();
        let plan = c.plan(None, "SELECT id FROM t WHERE a = 1;").unwrap();
        assert_eq!(plan.len(), 1, "{plan:?}");
        assert!(plan[0].1.starts_with("SEARCH t USING COVERING INDEX ta"), "{plan:?}");
        let _ = std::fs::remove_file(&path);
    }

    /// CREATE / DROP DATABASE through `execute`, which prepares every statement, against
    /// phai-sql-server in this process: once refused there as prepared (1235), now as MySQL 8
    /// takes them. Run twice, each answers as MySQL does the second time (1007, 1008).
    #[test]
    fn databases_made_and_dropped_through_execute() {
        let dir = std::env::temp_dir().join(format!("phai-data-prepdb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        phai_sql::server::set_password(&dir, "admin", "ไผ่-pass-1").unwrap();
        let mut cfg = phai_sql::server::Config::new(&dir);
        cfg.addr = "127.0.0.1:0".parse().unwrap();
        // the first login waits for the server's RSA key, made as it starts: past 10 s in a debug build
        // under load (this test failed so, 2026-12-13)
        cfg.login_timeout = std::time::Duration::from_secs(120);
        let server = phai_sql::server::Server::bind(cfg).unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || server.run());
        let c = Connection { kind: Kind::MySql, host: "127.0.0.1".into(), port, user: "admin".into(), password: "ไผ่-pass-1".into(), ..Default::default() };
        assert_eq!(c.execute(None, "CREATE DATABASE `ร้าน`", &[]).unwrap().affected, 1);
        assert!(dir.join("ร้าน.phdb").exists());
        assert!(c.execute(None, "CREATE DATABASE `ร้าน`", &[]).unwrap_err().starts_with("(1007)"));
        c.execute(Some("ร้าน"), "CREATE TABLE t (id INT PRIMARY KEY)", &[]).unwrap();
        assert_eq!(c.execute(None, "DROP DATABASE `ร้าน`", &[]).unwrap().affected, 1);
        assert!(!dir.join("ร้าน.phdb").exists());
        assert!(c.execute(None, "DROP DATABASE `ร้าน`", &[]).unwrap_err().starts_with("(1008)"));
        assert_eq!(c.execute(None, "DROP DATABASE IF EXISTS `ร้าน`", &[]).unwrap().affected, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
