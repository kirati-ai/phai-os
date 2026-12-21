//! SQLite: a database in a file, opened by phai-sql, Phai's own database engine (Rust, written
//! from SQLite's file format; D:\Project.Rust\phai-sql). Its files are SQLite's, both ways, and a
//! file with a password is encrypted as SQLCipher 4 does it. A file with key slots beside it
//! (`<file>-keys`, phai-sql's KeySlots) opens with any one person's password, or - the password
//! left empty - with the Windows user signed in when one of the slots is theirs.
//!
//! A program may hand files to an engine of its own instead ([`set_file_engine`]): Phai Database
//! Studio does, for its Options. Statements run one after another; each result kept as text, as
//! the grid shows it. The SQLite library itself is no longer built in: it is only the referee in
//! this crate's tests.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

use phai_sql::{Database, Key, KeySlots, Value};

use crate::wire::{ColumnKind, Result1};

/// What opens a database file (`Kind::Sqlite`).
pub trait FileEngine: Send + Sync {
    /// Which engine, the file opened (and made, when it is new) to be sure:
    /// `phai-sql, 3 table(s)`.
    fn version(&self, path: &str, password: &str) -> Result<String, String>;
    /// The file opened (made when it is new); `password` its key when it is not empty.
    fn open(&self, path: &str, password: &str) -> Result<Box<dyn FileSession>, String>;
}

/// A file held open - for one call, or for a transaction's statements.
pub trait FileSession {
    /// Every statement of `sql`, in order, and each one's result; `true` when more than `max`
    /// rows came and the rest were left.
    fn query(&mut self, sql: &str, max: usize) -> Result<Vec<(Result1, bool)>, String>;
    /// One statement with `?` marks and `params` in their places.
    fn execute(&mut self, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String>;
    /// As [`FileSession::execute`], each row handed to `sink` as it is read; by default after
    /// they came whole. How many rows it changed (for a statement without rows) and the columns.
    fn execute_each(&mut self, sql: &str, params: &[Option<&str>], sink: &mut crate::Sink) -> Result<(u64, Vec<String>), String> {
        let (r, _) = self.execute(sql, params, usize::MAX)?;
        for row in r.rows {
            if !sink(&r.columns, row) {
                break;
            }
        }
        Ok((r.affected, r.columns))
    }
    /// As [`FileSession::query`], but what ran before a statement that failed is kept: the
    /// results so far, and the error. By default all or nothing.
    fn query_each(&mut self, sql: &str, max: usize) -> (Vec<(Result1, bool)>, Option<String>) {
        match self.query(sql, max) {
            Ok(v) => (v, None),
            Err(e) => (Vec::new(), Some(e)),
        }
    }
    /// The plan chosen for `sql`: a step a line with its depth. By default SQLite's
    /// EXPLAIN QUERY PLAN, its rows' parents made depths.
    fn plan(&mut self, sql: &str) -> Result<Vec<(usize, String)>, String> {
        let rows = self.query(&format!("EXPLAIN QUERY PLAN {sql}"), usize::MAX)?.into_iter().next().map(|(r, _)| r.rows).unwrap_or_default();
        Ok(depths_of(&rows.into_iter().map(|r| r.into_iter().map(|v| v.unwrap_or_default()).collect()).collect::<Vec<Vec<String>>>()))
    }
}

/// EXPLAIN QUERY PLAN's rows (id, parent, notused, detail) as depths: a row's depth is one more
/// than its parent's.
pub fn depths_of(rows: &[Vec<String>]) -> Vec<(usize, String)> {
    let mut depth_of: Vec<(String, usize)> = Vec::new();
    let mut out = Vec::new();
    for r in rows {
        let (id, parent, detail) = (r.first().cloned().unwrap_or_default(), r.get(1).cloned().unwrap_or_default(), r.get(3).cloned().unwrap_or_default());
        let d = depth_of.iter().find(|(i, _)| *i == parent).map(|(_, d)| d + 1).unwrap_or(0);
        depth_of.push((id, d));
        out.push((d, detail));
    }
    out
}

static ENGINE: RwLock<Option<Arc<dyn FileEngine>>> = RwLock::new(None);

/// Files opened by `engine` from now on, in place of phai-sql as this crate uses it.
pub fn set_file_engine(engine: impl FileEngine + 'static) {
    *ENGINE.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(engine));
}

fn engine() -> Arc<dyn FileEngine> {
    ENGINE.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| Arc::new(PhaiSql))
}

/// phai-sql, the engine files go to unless a program set its own.
pub struct PhaiSql;

/// The file keys key slots gave this run, by file and the password that unlocked it: unlocking
/// is slow on purpose (Argon2id), so it is done once, and kept in memory only.
static UNLOCKED: Mutex<Option<HashMap<(String, String), Key>>> = Mutex::new(None);

/// The key that opens `path` with `password`: a key slot's file key when the file has slots,
/// else the password itself; `None` for a file without either.
fn key_for(path: &str, password: &str) -> Result<Option<Key>, String> {
    if !KeySlots::path_for(Path::new(path)).is_file() {
        return Ok((!password.is_empty()).then(|| Key::Password(password.into())));
    }
    let id = (path.to_string(), password.to_string());
    if let Some(k) = UNLOCKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(&id) {
        return Ok(Some(k.clone()));
    }
    let slots = KeySlots::load(Path::new(path)).map_err(|e| e.to_string())?;
    let key = if password.is_empty() { slots.unlock_windows_user() } else { slots.unlock_password(password) }.map_err(|e| e.to_string())?;
    UNLOCKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, key.clone());
    Ok(Some(key))
}

fn open_db(path: &str, password: &str) -> Result<Database, String> {
    let exists = Path::new(path).exists();
    let db = match (key_for(path, password)?, exists) {
        (None, true) => Database::open_writable(path),
        (None, false) => Database::create(path),
        (Some(k), true) => Database::open_writable_encrypted(path, &k),
        (Some(k), false) => Database::create_encrypted(path, &k),
    };
    db.map_err(|e| e.to_string())
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::Integer(i) => Some(i.to_string()),
        Value::Real(f) => Some(phai_sql::real_to_text(*f)),
        Value::Text(s) => Some(s.clone()),
        Value::Blob(b) => Some(format!("0x{}", b.iter().map(|x| format!("{x:02X}")).collect::<String>())),
    }
}

struct Session(Database);

impl Session {
    fn run(&mut self, sql: &str, params: &[Value], max: usize) -> Result<(Result1, bool), String> {
        // Rows or a change, as phai-sql's parser says (`WITH ... INSERT` is a change); a
        // statement it can't parse goes to execute, which says why.
        if !phai_sql::gives_rows(sql).unwrap_or(false) {
            let affected = self.0.execute(sql, params).map_err(|e| e.to_string())? as u64;
            return Ok((Result1 { affected, ..Default::default() }, false));
        }
        let mut rows = Vec::new();
        let mut cut = false;
        let mut kinds: Vec<Option<ColumnKind>> = Vec::new();
        let columns = self
            .0
            .query_each(sql, params, &mut |row| {
                if rows.len() >= max {
                    cut = true;
                    return false;
                }
                // each column's kind: its first value that is not NULL's (a file's values carry their
                // own types: an INTEGER column's are whole numbers)
                for (i, v) in row.iter().enumerate() {
                    if kinds.len() <= i {
                        kinds.resize(i + 1, None);
                    }
                    if kinds[i].is_none() {
                        kinds[i] = match v {
                            Value::Null => None,
                            Value::Integer(_) => Some(ColumnKind::Int),
                            Value::Real(_) => Some(ColumnKind::Float),
                            Value::Text(_) => Some(ColumnKind::Text),
                            Value::Blob(_) => Some(ColumnKind::Bytes),
                        };
                    }
                }
                rows.push(row.iter().map(text).collect());
                true
            })
            .map_err(|e| e.to_string())?;
        let mut kinds: Vec<ColumnKind> = kinds.into_iter().map(|k| k.unwrap_or_default()).collect();
        kinds.resize(columns.len(), ColumnKind::Text);
        Ok((Result1 { columns, rows, affected: 0, kinds, tables: Vec::new() }, cut))
    }
}

impl FileSession for Session {
    fn query(&mut self, sql: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let statements: Vec<String> = phai_sql::split_statements(sql).map_err(|e| e.to_string())?.into_iter().map(str::to_string).collect();
        statements.iter().map(|s| self.run(s, &[], max)).collect()
    }

    /// The plan phai-sql chose for a SELECT, in SQLite's EXPLAIN QUERY PLAN words.
    fn plan(&mut self, sql: &str) -> Result<Vec<(usize, String)>, String> {
        Ok(self.0.query_plan(sql).map_err(|e| e.to_string())?.into_iter().map(|s| (s.depth, s.detail)).collect())
    }

    /// Statement by statement: what ran before one that failed is kept, with its error.
    fn query_each(&mut self, sql: &str, max: usize) -> (Vec<(Result1, bool)>, Option<String>) {
        let statements: Vec<String> = match phai_sql::split_statements(sql) {
            Ok(v) => v.into_iter().map(str::to_string).collect(),
            Err(e) => return (Vec::new(), Some(e.to_string())),
        };
        let mut out = Vec::new();
        for s in &statements {
            match self.run(s, &[], max) {
                Ok(r) => out.push(r),
                Err(e) => return (out, Some(e)),
            }
        }
        (out, None)
    }

    fn execute(&mut self, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        let values: Vec<Value> = params.iter().map(|p| p.map(|s| Value::Text(s.to_string())).unwrap_or(Value::Null)).collect();
        self.run(sql, &values, max)
    }

    /// phai-sql's query_each: a row at a time from the file, never the whole result in memory.
    fn execute_each(&mut self, sql: &str, params: &[Option<&str>], sink: &mut crate::Sink) -> Result<(u64, Vec<String>), String> {
        let values: Vec<Value> = params.iter().map(|p| p.map(|s| Value::Text(s.to_string())).unwrap_or(Value::Null)).collect();
        if !phai_sql::gives_rows(sql).unwrap_or(false) {
            return Ok((self.0.execute(sql, &values).map_err(|e| e.to_string())? as u64, Vec::new()));
        }
        // phai-sql names the columns only when the query ends, and a row needs them as it
        // comes: a first look that stops at the first row gives them (cheap, unless the query
        // must sort everything before its first row: then it is done twice). Asked of phai-sql:
        // query_each naming the columns first, and this look goes.
        let names = self.0.query_each(sql, &values, &mut |_| false).map_err(|e| e.to_string())?;
        self.0.query_each(sql, &values, &mut |row| sink(&names, row.iter().map(text).collect())).map_err(|e| e.to_string())?;
        Ok((0, names))
    }
}

impl FileEngine for PhaiSql {
    fn version(&self, path: &str, password: &str) -> Result<String, String> {
        let db = open_db(path, password)?;
        let n = db.tables().iter().filter(|t| !t.name.starts_with("sqlite_")).count();
        Ok(format!("phai-sql, {n} table(s)"))
    }

    fn open(&self, path: &str, password: &str) -> Result<Box<dyn FileSession>, String> {
        Ok(Box::new(Session(open_db(path, password)?)))
    }
}

/// The file opened by the engine in use.
pub(crate) fn open(path: &str, password: &str) -> Result<Box<dyn FileSession>, String> {
    engine().open(path, password)
}

/// The engine's version, the file opened (and made, when it is new) to be sure.
pub fn version(path: &str, password: &str) -> Result<String, String> {
    engine().version(path, password)
}

/// Every statement of `sql`, in order, and each one's result.
pub fn query(path: &str, password: &str, sql: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
    open(path, password)?.query(sql, max)
}

/// The plan the file's engine chose for `sql`.
pub fn plan(path: &str, password: &str, sql: &str) -> Result<Vec<(usize, String)>, String> {
    open(path, password)?.plan(sql)
}

/// As [`query`], what ran before an error kept with it.
pub fn query_each(path: &str, password: &str, sql: &str, max: usize) -> (Vec<(Result1, bool)>, Option<String>) {
    match open(path, password) {
        Ok(mut s) => s.query_each(sql, max),
        Err(e) => (Vec::new(), Some(e)),
    }
}

/// One statement with `?` marks and `params` in their places.
pub fn execute(path: &str, password: &str, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
    open(path, password)?.execute(sql, params, max)
}

#[cfg(test)]
mod tests {
    use crate::{Connection, Kind};

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("phai-data-sqlite-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn conn(path: &std::path::Path, password: &str) -> Connection {
        Connection { kind: Kind::Sqlite, host: path.to_string_lossy().to_string(), password: password.into(), ..Default::default() }
    }

    /// With no engine set, files are phai-sql's; what it writes, SQLite itself (the referee)
    /// reads back the same and finds whole (`PRAGMA integrity_check`); and what SQLite writes,
    /// phai-data reads through phai-sql.
    #[test]
    fn files_are_phai_sqls_and_sqlite_agrees() {
        let dir = scratch("both");
        let ours = dir.join("ours.db");
        let c = conn(&ours, "");
        assert!(c.test().unwrap().starts_with("phai-sql"), "{:?}", c.test());
        c.execute(None, "CREATE TABLE fruit (id INTEGER PRIMARY KEY, name TEXT, kg REAL)", &[]).unwrap();
        c.execute(None, "INSERT INTO fruit (name, kg) VALUES (?, 2.5), ('ทุเรียน', 1)", &[Some("มะม่วง".into())]).unwrap();
        c.execute(None, "CREATE INDEX fruit_name ON fruit (name)", &[]).unwrap();
        let sqlite = rusqlite::Connection::open(&ours).unwrap();
        let ok: String = sqlite.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, "ok");
        let names: Vec<(String, f64)> = sqlite.prepare("SELECT name, kg FROM fruit ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        assert_eq!(names, vec![("มะม่วง".to_string(), 2.5), ("ทุเรียน".to_string(), 1.0)]);
        drop(sqlite);

        let theirs = dir.join("theirs.db");
        let sqlite = rusqlite::Connection::open(&theirs).unwrap();
        sqlite.execute_batch("CREATE TABLE t (a INTEGER, b TEXT, c BLOB); INSERT INTO t VALUES (1, 'ไผ่', x'00FF'), (2, NULL, NULL);").unwrap();
        drop(sqlite);
        let r = super::query(&theirs.to_string_lossy(), "", "SELECT a, b, c FROM t ORDER BY a", usize::MAX).unwrap().remove(0).0;
        assert_eq!(r.rows, vec![vec![Some("1".to_string()), Some("ไผ่".to_string()), Some("0x00FF".to_string())], vec![Some("2".to_string()), None, None]]);
        // each column's kind, as the values carry it (PHP's PDO gives 1 as an int, "ไผ่" as a string)
        use crate::wire::ColumnKind::*;
        assert_eq!(r.kinds, vec![Int, Text, Bytes]);
        let mut s = conn(&ours, "").session().unwrap();
        let (r, _) = s.rows_max("SELECT id, name, kg, NULL AS nothing, kg * 2 AS twice, count(*) OVER () AS n FROM fruit ORDER BY id", &[], 10).unwrap();
        assert_eq!(r.kinds, vec![Int, Text, Float, Text, Float, Int]);
        let (r, _) = s.rows_max("SELECT id FROM fruit WHERE id < 0", &[], 10).unwrap();
        assert_eq!((r.rows.len(), r.kinds), (0, vec![Text]), "no row: nothing to say, text");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file with a password is encrypted as SQLCipher 4 does it: nothing of it in the clear,
    /// SQLite without the key finds no database, and the password opens it again.
    #[test]
    fn a_password_encrypts_the_file() {
        let dir = scratch("locked");
        let path = dir.join("locked.db");
        let c = conn(&path, "ไผ่ 2026");
        c.execute(None, "CREATE TABLE secret_table (word TEXT)", &[]).unwrap();
        c.execute(None, "INSERT INTO secret_table VALUES ('bamboo-secret')", &[]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.starts_with(b"SQLite format 3"));
        for needle in [&b"secret_table"[..], b"bamboo-secret"] {
            assert!(!bytes.windows(needle.len()).any(|w| w == needle), "in the clear on disk");
        }
        let sqlite = rusqlite::Connection::open(&path).unwrap();
        assert!(sqlite.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_err());
        drop(sqlite);
        assert!(conn(&path, "wrong").query(None, "SELECT word FROM secret_table").is_err());
        let r = conn(&path, "ไผ่ 2026").query(None, "SELECT word FROM secret_table").unwrap();
        assert_eq!(r.rows, vec![vec!["bamboo-secret".to_string()]]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
