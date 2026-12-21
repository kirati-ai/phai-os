//! ภาษาไผ่ · PHS: a site's database (docs/blueprint.md ล1, Phai Studio's docs/phs_blueprint.md พ2).
//!
//! One connection for each of the server's threads, kept from request to request (phs opens it
//! with the site's `open_db` the first time a thread needs it, again after it failed). Through
//! phai-data, the connector Phai Database Studio uses, so every database Studio reaches a site
//! reaches too, and one fix reaches both.
//!
//! In a site's `src/site.rs`:
//!
//! ```ignore
//! pub type Db = phs_db::Db;
//! pub fn open_db() -> Result<Db> { phs_db::open() }
//! ```
//!
//! and in a page's `.rs`:
//!
//! ```ignore
//! let rows = db.rows("SELECT id, name FROM product WHERE price < ?", &[&max])?;
//! for r in &rows { let id: i64 = r.get("id")?; }
//! ```
//!
//! Which database: `PHS_DB` (an address, `mysql://user:password@127.0.0.1/shop`; `phs serve` sets
//! it from the site's `db` in `/etc/phs/sites/*.toml`), else Phai SQL's file `site.phdb` in the
//! site's data folder (`PHS_DATA`, else `data/`), made when it is not there: nothing to set up.
//! `PHS_DB_KEY` is an encrypted file's key. Never in the code.
//!
//! Values go apart from the SQL (`?`), so a value never changes what a statement does; the `?`
//! become the marks the database takes (`$1` for PostgreSQL, `@P1` for SQL Server) here, so a
//! site's SQL is the same on every database.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;

use phai_data::{Connection, Kind, Session};
use phs::Result;

pub mod pdo;
mod ssh;

/// The site's database, for one thread: `db` in every page.
pub struct Db {
    s: RefCell<Session>,
    /// The connection's settings, read while rows are being handed over ([`Db::each`]).
    conn: Connection,
}

/// Where the database is, from `PHS_DB`, else the site's own Phai SQL file.
pub fn address() -> String {
    match std::env::var("PHS_DB") {
        Ok(a) if !a.trim().is_empty() => a,
        _ => {
            // the site's data folder (phs's server gives php::rt the site's folder, `--root`),
            // not where the program was started from
            let data = std::env::var_os("PHS_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| phs::php::rt::site_path("data").string().into());
            format!("phai-sql:{}", data.join("site.phdb").display())
        }
    }
}

/// Opens the database `PHS_DB` names (else `site.phdb` in the data folder, made when missing).
pub fn open() -> Result<Db> {
    open_at(&address())
}

/// Opens the database at this address (as [`address`] gives).
pub fn open_at(address: &str) -> Result<Db> {
    ssh::give();
    let mut c = Connection::from_url(address).map_err(|e| format!("PHS_DB: {e}"))?;
    if let Ok(k) = std::env::var("PHS_DB_KEY") {
        if c.kind == Kind::Sqlite && c.password.is_empty() {
            c.password = k;
        }
    }
    let s = if c.kind == Kind::Sqlite {
        // every thread opens it when it starts: one makes the file, the rest find it made
        // phs-audit: ok one thread at a time makes the database file; it holds no request's data
        static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = std::path::Path::new(&c.host).parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        c.session()?
    } else {
        c.session()?
    };
    Ok(Db { conn: s.connection().clone(), s: RefCell::new(s) })
}

/// A value put in a `?`.
pub trait Param {
    /// As text (how phai-data sends values), `None` for NULL.
    fn text(&self) -> Option<String>;
}

macro_rules! param_display {
    ($($t:ty),*) => { $(impl Param for $t { fn text(&self) -> Option<String> { Some(self.to_string()) } })* };
}
param_display!(i8, i16, i32, i64, u8, u16, u32, u64, usize, isize, str, String);

impl Param for f64 {
    fn text(&self) -> Option<String> {
        // a number the database reads back as the same number; NaN and the infinities are none
        self.is_finite().then(|| format!("{self:?}"))
    }
}
impl Param for f32 {
    fn text(&self) -> Option<String> {
        (*self as f64).text()
    }
}
impl Param for bool {
    fn text(&self) -> Option<String> {
        Some(if *self { "1" } else { "0" }.into())
    }
}
impl<T: Param + ?Sized> Param for &T {
    fn text(&self) -> Option<String> {
        (**self).text()
    }
}
impl<T: Param> Param for Option<T> {
    fn text(&self) -> Option<String> {
        self.as_ref().and_then(|v| v.text())
    }
}

/// A value taken out of a row.
pub trait FromValue: Sized {
    /// From the database's text, `None` for NULL; `Err` says what it is not.
    fn from_value(v: Option<&str>) -> std::result::Result<Self, String>;
}

macro_rules! from_parse {
    ($($t:ty: $what:literal),*) => { $(impl FromValue for $t {
        fn from_value(v: Option<&str>) -> std::result::Result<Self, String> {
            let v = v.ok_or("NULL")?;
            // a whole number the database wrote as 12.0 is still 12
            v.trim().parse().or_else(|_| v.trim().strip_suffix(".0").unwrap_or("x").parse()).map_err(|_| format!("{v:?} is not {}", $what))
        }
    })* };
}
from_parse!(i8: "a number", i16: "a number", i32: "a number", i64: "a number", u8: "a number", u16: "a number", u32: "a number", u64: "a number", usize: "a number", isize: "a number");

impl FromValue for f64 {
    fn from_value(v: Option<&str>) -> std::result::Result<Self, String> {
        let v = v.ok_or("NULL")?;
        v.trim().parse().map_err(|_| format!("{v:?} is not a number"))
    }
}
impl FromValue for f32 {
    fn from_value(v: Option<&str>) -> std::result::Result<Self, String> {
        f64::from_value(v).map(|x| x as f32)
    }
}
impl FromValue for String {
    fn from_value(v: Option<&str>) -> std::result::Result<Self, String> {
        v.map(str::to_string).ok_or_else(|| "NULL".into())
    }
}
impl FromValue for bool {
    fn from_value(v: Option<&str>) -> std::result::Result<Self, String> {
        match v.ok_or("NULL")?.trim() {
            "1" | "t" | "true" | "TRUE" | "y" => Ok(true),
            "0" | "f" | "false" | "FALSE" | "n" => Ok(false),
            o => Err(format!("{o:?} is not true or false")),
        }
    }
}
impl<T: FromValue> FromValue for Option<T> {
    fn from_value(v: Option<&str>) -> std::result::Result<Self, String> {
        v.map(|x| T::from_value(Some(x))).transpose()
    }
}

/// Which column of a row: its name, or its place from 0.
pub trait Column {
    fn find(&self, columns: &[String]) -> Option<usize>;
    fn say(&self) -> String;
}
impl Column for &str {
    fn find(&self, columns: &[String]) -> Option<usize> {
        columns.iter().position(|c| c == self).or_else(|| columns.iter().position(|c| c.eq_ignore_ascii_case(self)))
    }
    fn say(&self) -> String {
        format!("column {self:?}")
    }
}
impl Column for usize {
    fn find(&self, columns: &[String]) -> Option<usize> {
        (*self < columns.len()).then_some(*self)
    }
    fn say(&self) -> String {
        format!("column {self}")
    }
}

/// One row of a result.
#[derive(Debug, Clone)]
/// What [`Db::table`] gives.
pub struct Table {
    pub columns: Vec<String>,
    /// Each column's kind where the database said; shorter (or empty) where it did not: text.
    pub kinds: Vec<phai_data::wire::ColumnKind>,
    /// The table each column came from as the query names it, where the database said.
    pub tables: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub affected: u64,
}

pub struct Row {
    columns: Rc<[String]>,
    values: Vec<Option<String>>,
}

impl Row {
    /// A column's value as `T`: `r.get::<i64>("id")`, `r.get::<Option<String>>(2)`. NULL only
    /// into an `Option`.
    pub fn get<T: FromValue>(&self, column: impl Column) -> Result<T> {
        let i = column.find(&self.columns).ok_or_else(|| format!("no {} in this row ({})", column.say(), self.columns.join(", ")))?;
        T::from_value(self.values[i].as_deref()).map_err(|e| format!("{}: {e}", column.say()).into())
    }

    /// The text as the database gave it, `None` for NULL.
    pub fn text(&self, column: impl Column) -> Option<&str> {
        column.find(&self.columns).and_then(|i| self.values[i].as_deref())
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the address without its password
        write!(f, "Db({})", self.conn.url_without_password())
    }
}

impl Db {
    /// The session, or why not: `db` used again inside [`Db::each`]'s function, while its rows
    /// are still coming on the same connection.
    fn session(&self) -> Result<std::cell::RefMut<'_, Session>> {
        self.s.try_borrow_mut().map_err(|_| "db ใช้ซ้ำใน each ไม่ได้: แถวยังมาไม่หมด เก็บที่ต้องใช้ไว้ก่อนแล้วค่อยใช้ db / db cannot be used inside each while its rows are still coming: keep what you need, then use db after".into())
    }

    /// Each row of one statement handed to `f` as it comes off the connection, none held here:
    /// a page or an export over a whole table without the table in memory (MySQL, PostgreSQL
    /// and Phai SQL files; SQL Server and Firebird hand over after the rows came whole). An
    /// error from `f` stops it and is given back. `db` cannot be used inside `f`.
    pub fn each(&self, sql: &str, params: &[&dyn Param], mut f: impl FnMut(&Row) -> Result<()>) -> Result<()> {
        let texts = Self::texts(params);
        let refs: Vec<Option<&str>> = texts.iter().map(|t| t.as_deref()).collect();
        let sql = self.sql(sql);
        let mut columns: Option<Rc<[String]>> = None;
        let mut failed: Option<phs::Error> = None;
        self.session()?.each(&sql, &refs, &mut |c, values| {
            let cols = columns.get_or_insert_with(|| c.to_vec().into()).clone();
            match f(&Row { columns: cols, values }) {
                Ok(()) => true,
                Err(e) => {
                    failed = Some(e);
                    false
                }
            }
        })?;
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn texts(params: &[&dyn Param]) -> Vec<Option<String>> {
        params.iter().map(|p| p.text()).collect()
    }

    fn sql<'a>(&self, sql: &'a str) -> std::borrow::Cow<'a, str> {
        let c = &self.conn;
        if c.mark(1) == "?" {
            std::borrow::Cow::Borrowed(sql)
        } else {
            std::borrow::Cow::Owned(numbered(sql, |n| c.mark(n)))
        }
    }

    /// Every row of one statement, `params` in its `?`s.
    pub fn rows(&self, sql: &str, params: &[&dyn Param]) -> Result<Vec<Row>> {
        self.rows_max(sql, params, usize::MAX)
    }

    /// At most `max` rows: a page that shows 50 asks for 50, however big the table.
    pub fn rows_max(&self, sql: &str, params: &[&dyn Param], max: usize) -> Result<Vec<Row>> {
        let texts = Self::texts(params);
        let refs: Vec<Option<&str>> = texts.iter().map(|t| t.as_deref()).collect();
        let sql = self.sql(sql);
        let (r, _) = self.session()?.rows_max(&sql, &refs, max)?;
        let columns: Rc<[String]> = r.columns.into();
        Ok(r.rows.into_iter().map(|values| Row { columns: columns.clone(), values }).collect())
    }

    /// The first row, if there is one.
    pub fn row(&self, sql: &str, params: &[&dyn Param]) -> Result<Option<Row>> {
        Ok(self.rows_max(sql, params, 1)?.into_iter().next())
    }

    /// The first column of the first row (`SELECT count(*) ...`); `None` when there is no row.
    pub fn value<T: FromValue>(&self, sql: &str, params: &[&dyn Param]) -> Result<Option<T>> {
        match self.row(sql, params)? {
            Some(r) => r.get(0).map(Some),
            None => Ok(None),
        }
    }

    /// A statement that changes rows: how many it changed.
    pub fn execute(&self, sql: &str, params: &[&dyn Param]) -> Result<u64> {
        let texts = Self::texts(params);
        let refs: Vec<Option<&str>> = texts.iter().map(|t| t.as_deref()).collect();
        let sql = self.sql(sql);
        Ok(self.session()?.execute(&sql, &refs)?)
    }

    /// The id the last INSERT on this connection gave its row (PostgreSQL: `RETURNING id`).
    pub fn last_insert_id(&self) -> Result<i64> {
        Ok(self.session()?.last_insert_id()?)
    }

    /// `work` kept whole when it returns `Ok`, undone whole when it fails or a page panics in it
    /// (phs lets the connection go after a panic, and that undoes it). Not inside another.
    pub fn transaction<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        self.session()?.begin()?;
        match work() {
            Ok(v) => {
                self.session()?.commit()?;
                Ok(v)
            }
            Err(e) => {
                if let Ok(mut s) = self.session() {
                    let _ = s.rollback();
                }
                Err(e)
            }
        }
    }

    /// One statement with its values (`None`: NULL) and everything it gives: its columns, what
    /// each column's values are where the database says (phai-data's kinds), its rows (at most
    /// `max`) and how many rows it changed. For PHP's PDO (pdo.rs).
    pub fn table(&self, sql: &str, params: &[Option<String>], max: usize) -> Result<Table> {
        let refs: Vec<Option<&str>> = params.iter().map(|t| t.as_deref()).collect();
        let sql = self.sql(sql);
        let (r, _) = self.session()?.rows_max(&sql, &refs, max)?;
        Ok(Table { columns: r.columns, kinds: r.kinds, tables: r.tables, rows: r.rows, affected: r.affected })
    }

    /// One statement sent as it is written, no values apart (MySQL's text protocol: what PHP's
    /// `PDO::exec` sends; DDL a server will not take prepared): how many rows it changed. Never
    /// with a value from outside in the SQL.
    pub fn text(&self, sql: &str) -> Result<u64> {
        Ok(self.session()?.text(sql)?.affected)
    }

    /// [`Db::text`] with what it answers: the rows of a statement a server will not prepare
    /// (MySQL's `SHOW ...` on some servers). Never with a value from outside in the SQL that is
    /// not quoted.
    pub fn text_table(&self, sql: &str) -> Result<Table> {
        let sql = self.sql(sql);
        let r = self.session()?.text(&sql)?;
        Ok(Table { columns: r.columns, kinds: r.kinds, tables: r.tables, rows: r.rows, affected: r.affected })
    }

    /// A transaction begun, to be ended by [`Db::commit`] or [`Db::rollback`] (PDO's way; a
    /// page's own code takes [`Db::transaction`], which cannot be left open).
    pub fn begin(&self) -> Result<()> {
        Ok(self.session()?.begin()?)
    }

    pub fn commit(&self) -> Result<()> {
        Ok(self.session()?.commit()?)
    }

    pub fn rollback(&self) -> Result<()> {
        Ok(self.session()?.rollback()?)
    }

    pub fn in_transaction(&self) -> bool {
        self.s.try_borrow().is_ok_and(|s| s.in_transaction())
    }

    /// Whether it is a Phai SQL file (MySQL's words that are about the connection, `SET
    /// time_zone`, mean nothing to one).
    pub fn is_file(&self) -> bool {
        self.conn.kind == Kind::Sqlite
    }

    /// Which database it is: `Phai SQL file`, `MySQL`, `PostgreSQL`...
    pub fn kind(&self) -> &'static str {
        match self.conn.kind {
            Kind::Sqlite => "Phai SQL file",
            k => k.name(),
        }
    }
}

/// `?` → `mark(1)`, `mark(2)`... outside quotes and comments (`$1` PostgreSQL's, `@P1` SQL Server's).
fn numbered(sql: &str, mark: impl Fn(usize) -> String) -> String {
    let mut out = String::with_capacity(sql.len() + 8);
    let mut n = 0;
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                out.push(c);
                // to the closing quote; a doubled one ('it''s') opens again at once
                for d in chars.by_ref() {
                    out.push(d);
                    if d == c {
                        break;
                    }
                }
            }
            '-' if chars.peek() == Some(&'-') => {
                out.push(c);
                for d in chars.by_ref() {
                    out.push(d);
                    if d == '\n' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                out.push(c);
                let mut last = ' ';
                for d in chars.by_ref() {
                    out.push(d);
                    if last == '*' && d == '/' {
                        break;
                    }
                    last = d;
                }
            }
            '?' => {
                n += 1;
                out.push_str(&mark(n));
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(name: &str) -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("phs-db-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("data").join("site.phdb");
        (dir, format!("phai-sql:{}", file.display()))
    }

    #[test]
    fn marks_numbered_as_each_database_takes() {
        let pg = |n| format!("${n}");
        assert_eq!(numbered("SELECT * FROM t WHERE a = ? AND b = '?' AND c = ? -- ?\n AND d = ? /* ? */", pg), "SELECT * FROM t WHERE a = $1 AND b = '?' AND c = $2 -- ?\n AND d = $3 /* ? */");
        assert_eq!(numbered("SELECT 'it''s ?', ?", pg), "SELECT 'it''s ?', $1");
        let ms = Connection { kind: Kind::SqlServer, ..Default::default() };
        assert_eq!(numbered("INSERT INTO t VALUES (?, ?)", |n| ms.mark(n)), "INSERT INTO t VALUES (@P1, @P2)");
    }

    #[test]
    fn a_site_s_own_file_made_and_used() {
        let (dir, at) = site("file");
        let db = open_at(&at).unwrap();
        assert_eq!(db.kind(), "Phai SQL file");
        db.execute("CREATE TABLE product (id INTEGER PRIMARY KEY, name TEXT NOT NULL, price REAL, stock INTEGER, sale INTEGER)", &[]).unwrap();
        let none: Option<f64> = None;
        db.execute("INSERT INTO product (name, price, stock, sale) VALUES (?, ?, ?, ?)", &[&"ตะกร้าไผ่", &149.5, &12, &true]).unwrap();
        db.execute("INSERT INTO product (name, price, stock, sale) VALUES (?, ?, ?, ?)", &[&"หมวกงอบ", &none, &0i64, &false]).unwrap();
        assert_eq!(db.last_insert_id().unwrap(), 2);
        let rows = db.rows("SELECT id, name, price, stock, sale FROM product ORDER BY id", &[]).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].get::<String>("name").unwrap(), "ตะกร้าไผ่");
        assert_eq!(rows[0].get::<f64>("price").unwrap(), 149.5);
        assert!(rows[0].get::<bool>("sale").unwrap());
        assert_eq!(rows[1].get::<Option<f64>>("price").unwrap(), None);
        let e = rows[1].get::<f64>("price").unwrap_err().to_string();
        assert!(e.contains("price") && e.contains("NULL"), "{e}");
        assert!(rows[0].get::<i64>("nothing").is_err());
        assert_eq!(db.value::<i64>("SELECT count(*) FROM product WHERE stock > ?", &[&0]).unwrap(), Some(1));
        assert_eq!(db.value::<i64>("SELECT id FROM product WHERE name = ?", &[&"x' OR 1=1 --"]).unwrap(), None);
        assert!(db.row("SELECT * FROM product WHERE id = ?", &[&99]).unwrap().is_none());
        // kept whole, or undone whole
        let r: Result<()> = db.transaction(|| {
            db.execute("UPDATE product SET stock = stock - 1", &[])?;
            Err("out of stock".into())
        });
        assert!(r.is_err());
        assert_eq!(db.value::<i64>("SELECT stock FROM product WHERE id = 1", &[]).unwrap(), Some(12));
        db.transaction(|| db.execute("UPDATE product SET stock = stock - 1 WHERE id = ?", &[&1]).map(|_| ())).unwrap();
        assert_eq!(db.value::<i64>("SELECT stock FROM product WHERE id = 1", &[]).unwrap(), Some(11));
        assert!(db.transaction(|| db.transaction(|| Ok(()))).is_err(), "not one inside another");
        // rows one at a time; an error from the page's function stops it and comes back; db
        // used again inside is an error, never a panic
        let mut names = Vec::new();
        db.each("SELECT name FROM product ORDER BY id", &[], |r| {
            names.push(r.get::<String>("name")?);
            Ok(())
        })
        .unwrap();
        assert_eq!(names, ["ตะกร้าไผ่", "หมวกงอบ"]);
        let mut n = 0;
        let e = db.each("SELECT id FROM product", &[], |_| {
            n += 1;
            Err("enough".into())
        });
        assert_eq!((e.unwrap_err().to_string(), n), ("enough".to_string(), 1));
        let e = db.each("SELECT id FROM product", &[], |_| db.execute("DELETE FROM product", &[]).map(|_| ()));
        assert!(e.unwrap_err().to_string().contains("each"));
        assert_eq!(db.value::<i64>("SELECT count(*) FROM product", &[]).unwrap(), Some(2), "nothing was deleted");
        // the session goes on after a mistake
        assert!(db.rows("SELEC nonsense", &[]).is_err());
        assert_eq!(db.value::<i64>("SELECT count(*) FROM product", &[]).unwrap(), Some(2));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// As phs opens it: each of the server's threads opens its own when it starts, all at once.
    #[test]
    fn eight_threads_each_with_its_own() {
        let (dir, at) = site("threads");
        let first = open_at(&at).unwrap();
        first.execute("CREATE TABLE hit (n INTEGER)", &[]).unwrap();
        drop(first);
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let at = at.clone();
                std::thread::spawn(move || {
                    let db = open_at(&at).unwrap();
                    for i in 0..50 {
                        // the file is one writer at a time: a busy one waits and tries again
                        let mut tries = 0;
                        while let Err(e) = db.execute("INSERT INTO hit VALUES (?)", &[&(t * 1000 + i)]) {
                            tries += 1;
                            assert!(tries < 500, "thread {t}: {e}");
                            std::thread::sleep(std::time::Duration::from_millis(2));
                        }
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let db = open_at(&at).unwrap();
        assert_eq!(db.value::<i64>("SELECT count(*) FROM hit", &[]).unwrap(), Some(400));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn where_the_database_is() {
        // one test changes the environment, so the others read addresses they are given
        std::env::remove_var("PHS_DB");
        std::env::set_var("PHS_DATA", "/srv/shop/data");
        assert_eq!(address().replace('\\', "/"), "phai-sql:/srv/shop/data/site.phdb");
        std::env::set_var("PHS_DB", "mysql://shop@127.0.0.1/raan");
        assert_eq!(address(), "mysql://shop@127.0.0.1/raan");
        std::env::remove_var("PHS_DB");
        std::env::remove_var("PHS_DATA");
        assert!(open_at("oracle://x@y/z").unwrap_err().to_string().starts_with("PHS_DB:"));
    }

    /// Through a real SSH server to a database behind it (phai-phs's copy of phai-ssh, given to
    /// phai-data). `PHS_DB_SSH_TRY`: the database's address as the SSH server sees it, with
    /// `?ssh=user@host:port&ssh_key_file=...`, its password in `PHS_TEST_PASSWORD` (never in a
    /// file). A table made and dropped again, Thai and 300 KB there and back, a transaction undone,
    /// a different server key refused.
    #[test]
    #[ignore = "needs an SSH server that forwards, and a database behind it: PHS_DB_SSH_TRY"]
    fn through_a_real_ssh_server() {
        let at = std::env::var("PHS_DB_SSH_TRY").expect("PHS_DB_SSH_TRY");
        let pw: String = std::env::var("PHS_TEST_PASSWORD").unwrap_or_default().bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        let (scheme, rest) = at.split_once("://").unwrap();
        let (user, rest) = rest.split_once('@').unwrap();
        let at = format!("{scheme}://{user}:{pw}@{rest}");
        let t = std::time::Instant::now();
        let db = open_at(&at).unwrap();
        eprintln!("{} through SSH, opened in {:?}", db.kind(), t.elapsed());
        let _ = db.execute("DROP TABLE IF EXISTS phs_db_ssh_try", &[]);
        db.execute("CREATE TABLE phs_db_ssh_try (id INT PRIMARY KEY, name VARCHAR(100), body MEDIUMTEXT)", &[]).unwrap();
        let body = "ไผ่ไทย bamboo ".repeat(15_000);
        db.execute("INSERT INTO phs_db_ssh_try VALUES (?, ?, ?)", &[&1, &"ร้านไผ่", &body]).unwrap();
        let r = db.row("SELECT name, body FROM phs_db_ssh_try WHERE id = ?", &[&1]).unwrap().unwrap();
        assert_eq!(r.get::<String>("name").unwrap(), "ร้านไผ่");
        assert!(r.get::<String>("body").unwrap() == body, "the body came back different");
        let undone: Result<()> = db.transaction(|| {
            db.execute("INSERT INTO phs_db_ssh_try VALUES (?, ?, ?)", &[&2, &"x", &"y"])?;
            Err("undo".into())
        });
        assert!(undone.is_err());
        assert_eq!(db.value::<i64>("SELECT count(*) FROM phs_db_ssh_try", &[]).unwrap(), Some(1));
        let t = std::time::Instant::now();
        for _ in 0..100 {
            db.value::<i64>("SELECT count(*) FROM phs_db_ssh_try", &[]).unwrap();
        }
        eprintln!("100 statements on the kept connection: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        for _ in 0..100 {
            db.value::<i64>("SELECT 1", &[]).unwrap();
        }
        eprintln!("100 statements without values: {:?}", t.elapsed());
        db.execute("DROP TABLE phs_db_ssh_try", &[]).unwrap();
        let e = open_at(&format!("{at}&ssh_host_key=SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")).unwrap_err().to_string();
        eprintln!("a different server key: {e}");
        assert!(e.contains("SHA256:AAAA"), "{e}");
    }
}
