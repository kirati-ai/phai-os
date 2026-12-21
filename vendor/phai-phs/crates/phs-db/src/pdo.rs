//! PHP's PDO for a site converted from PHP (Phai Studio's docs/phs_blueprint.md พ4 ก4.3): `PDO`,
//! `PDOStatement`, on the site's database (this crate's [`crate::Db`], one for each thread, kept
//! from request to request). Written from PHP's manual, as far as a site uses it (Phai ERP's Db:
//! prepare/execute, fetch/fetchAll/fetchColumn, rowCount, lastInsertId, transactions,
//! columnCount/getColumnMeta).
//!
//! Which database: the site's, as every phs site's (`PHS_DB`, else `data/site.phdb`); the DSN the
//! PHP gives (`mysql:host=...;dbname=...`), its user and its password are not used: a converted
//! site's database is phs's to say (ก2 made its MySQL a Phai SQL file), and its password is never
//! in its code. A site that wants another gives `PHS_DB`. When `PHS_DB` names a MySQL server and no
//! database on it (`mysql://user:password@host:port`), the DSN's `dbname` says which, as in PHP (a
//! site that installs itself: `CREATE DATABASE`, then connects to it by name), one connection each. A Phai SQL file is reached through
//! phai-sql's own MySQL server, in this process ([`address`]): the site's SQL is MySQL's, and
//! phai-sql answers it as MySQL does (DECIMAL with its digits, SHOW COLUMNS, which table a
//! column came from, MySQL's error codes), once, there.
//!
//! Values as PHP's mysqlnd gives them with `ATTR_EMULATE_PREPARES => false`: a whole number an
//! int, a float a float, a decimal or a date a string (phai-data's kinds); every one a string
//! with `ATTR_STRINGIFY_FETCHES`. Errors as PDOException with MySQL's codes where a site looks for
//! them (`errorInfo[1]`: 1062 a duplicate, 1451 a row still used, 1452 a reference to nothing),
//! from a Phai SQL file's words.
//!
//! What if: `:name` and `?` (both are taken, never mixed in one statement, as PHP), a `:name`
//! inside quotes or a comment (left alone), a value not given (PDOException HY093, as PHP), a
//! transaction a request left open (undone when the next `new PDO` of the thread comes), MySQL's
//! `SET time_zone` and `SET NAMES` sent to a Phai SQL file (nothing to do: answered 0), a fetch
//! past the last row (false), a fetch mode not written here (PDOException that says which).

use std::cell::RefCell;
use std::rc::Rc;

use phai_data::wire::ColumnKind;
use phs::php::prelude::*;
use phs::php::rt::{self, ClassInfo, Ctx, MethodInfo};

use crate::Db;

const FETCH_LAZY: i64 = 1;
const FETCH_ASSOC: i64 = 2;
const FETCH_NUM: i64 = 3;
const FETCH_BOTH: i64 = 4;
const FETCH_OBJ: i64 = 5;
const FETCH_COLUMN: i64 = 7;
const FETCH_KEY_PAIR: i64 = 12;
const FETCH_GROUP: i64 = 65536;
const FETCH_UNIQUE: i64 = 196608;

const ATTR_ERRMODE: i64 = 3;
const ATTR_DEFAULT_FETCH_MODE: i64 = 19;
const ATTR_STRINGIFY_FETCHES: i64 = 17;
const ATTR_EMULATE_PREPARES: i64 = 20;
const ATTR_DRIVER_NAME: i64 = 16;
const ATTR_SERVER_VERSION: i64 = 4;
const ATTR_CLIENT_VERSION: i64 = 5;
const ATTR_AUTOCOMMIT: i64 = 0;

thread_local! {
    /// The thread's connections, opened by the first `new PDO`, closed when the request ends
    /// ([`close_all`]): one (key "") unless
    /// the DSN's database counts ([`dsn_database`]), then one for each database name.
    static DB: RefCell<std::collections::HashMap<String, Rc<Db>>> = RefCell::new(std::collections::HashMap::new());
}

/// Whether the DSN's `dbname` picks the database: `PHS_DB` names a MySQL server with no database.
fn dsn_counts() -> bool {
    let a = crate::address();
    let Some((_, rest)) = a.split_once("://") else { return false };
    let place = rest.rsplit_once('@').map_or(rest, |(_, p)| p);
    a.split_once("://").is_some_and(|(k, _)| matches!(k.to_ascii_lowercase().as_str(), "mysql" | "mariadb" | "phai-sql-server")) && place.split_once('/').is_none_or(|(_, d)| d.is_empty())
}

/// The DSN's `dbname=` (`mysql:host=...;port=...;dbname=x;charset=...`), "" without one.
fn dsn_database(dsn: &str) -> String {
    let body = dsn.split_once(':').map_or(dsn, |(_, b)| b);
    body.split(';').find_map(|kv| kv.split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case("dbname")).map(|(_, v)| v.trim().to_string())).unwrap_or_default()
}

/// The connection key an object holds (a PDO, or a statement made by one).
fn key_of(o: &Value) -> String {
    match rt::prop(o, "\0db") {
        Value::Null => String::new(),
        k => k.string().to_string(),
    }
}

/// Gives rt PDO's classes (a converted site's `ready()` calls it before `rt::register`).
pub fn ready() {
    rt::register_lib(CLASSES);
    rt::on_request_end(close_all);
}

/// The thread's connections closed, as PHP closes a request's at its end (a transaction left
/// open rolled back; the next request's `new PDO` connects again).
pub fn close_all() {
    let all = DB.with(|d| std::mem::take(&mut *d.borrow_mut()));
    drop(all);
}

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(NULL)
}

/// A PDOException as PHP's: its message `SQLSTATE[state]: ...`, its code the state (a string),
/// `errorInfo` [state, the driver's code, its message].
fn pdo_error(state: &str, code: i64, msg: &str) -> Throw {
    let full = format!("SQLSTATE[{state}]: {}", if code != 0 { format!("{code} {msg}") } else { msg.to_string() });
    let e = rt::error("PDOException", &full);
    let _ = rt::set_prop(&e.0, "code", v(state));
    let info = Value::from(Array::from_values([v(state), if code != 0 { Value::Int(code) } else { NULL }, v(msg)]));
    let _ = rt::set_prop(&e.0, "errorInfo", info);
    e
}

/// The database's words as MySQL's code and state: MySQL's own `(1062) ...`; a Phai SQL file's
/// as the MySQL error a site looks for. `sql`: the statement (a foreign key failing in a DELETE is
/// a row still used, elsewhere a reference to nothing).
fn db_error(e: &dyn std::fmt::Display, sql: &str) -> Throw {
    let msg = e.to_string();
    if let Some(rest) = msg.strip_prefix('(') {
        if let Some((n, text)) = rest.split_once(')') {
            if let Ok(code) = n.parse::<i64>() {
                let state = match code {
                    1062 | 1451 | 1452 | 1048 | 1216 | 1217 => "23000",
                    1146 => "42S02",
                    1054 => "42S22",
                    1064 | 1149 => "42000",
                    _ => "HY000",
                };
                return pdo_error(state, code, text.trim());
            }
        }
    }
    let lower = msg.to_ascii_lowercase();
    let first = sql.trim_start().split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("").to_ascii_uppercase();
    let (state, code) = if lower.contains("unique constraint failed") {
        ("23000", 1062)
    } else if lower.contains("foreign key constraint failed") {
        ("23000", if first == "DELETE" { 1451 } else { 1452 })
    } else if lower.contains("not null constraint failed") {
        ("23000", 1048)
    } else if lower.contains("no such table") {
        ("42S02", 1146)
    } else if lower.contains("no such column") {
        ("42S22", 1054)
    } else if lower.contains("syntax error") {
        ("42000", 1064)
    } else {
        ("HY000", 0)
    };
    // MySQL's own words for a duplicate, so a site that reads the key from them finds it
    let msg = if code == 1062 {
        let key = msg.rsplit(':').next().unwrap_or("").trim().to_string();
        format!("Duplicate entry for key '{key}' ({msg})")
    } else {
        msg
    };
    pdo_error(state, code, &msg)
}

/// Where PDO's connections go: `PHS_DB` when it names a server (MySQL...); a Phai SQL file (the
/// site's own `site.phdb`, or `PHS_DB=phai-sql:...`) through phai-sql's MySQL server, started in
/// this process the first time on 127.0.0.1 (a port the system gives), over the file's folder,
/// with a user `phs` and a password made at each start (never written anywhere but phai-sql's
/// users file there).
fn address() -> Result<String, Throw> {
    static ADDR: std::sync::OnceLock<Result<String, String>> = std::sync::OnceLock::new();
    ADDR.get_or_init(|| {
        let a = crate::address();
        let Some(file) = a.strip_prefix("phai-sql:") else { return Ok(a) };
        let file = std::path::PathBuf::from(file);
        let dir = file.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| d.to_path_buf()).unwrap_or_else(|| ".".into());
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "site".into());
        if std::env::var("PHS_DB_KEY").is_ok_and(|k| !k.is_empty()) {
            return Err("ไฟล์ที่เข้ารหัสผ่าน PDO ยังไม่ได้ทำ (phai-sql server ต้องได้กุญแจ) / an encrypted file through PDO is not done yet".into());
        }
        // a site's first run: its file made, in the zone the server works in (as one made through it)
        let zone = phai_sql::server::system_time_zone();
        if !file.exists() {
            let db = phai_sql::Database::create(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            phai_sql::server::set_database_time_zone(&db, zone).map_err(|e| e.to_string())?;
        }
        let mut raw = [0u8; 24];
        phs::php::hash::fill(&mut raw);
        let password: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        phai_sql::server::set_password(&dir, "phs", &password).map_err(|e| e.to_string())?;
        let mut cfg = phai_sql::server::Config::new(&dir);
        cfg.addr = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        cfg.time_zone = zone;
        // each statement on stderr, to see what the PHP asks (`PHS_DB_LOG=1`)
        cfg.log = std::env::var_os("PHS_DB_LOG").is_some();
        // the first login (no TLS: on 127.0.0.1) waits for the server's RSA key, made when it
        // starts: seconds in a build without optimisation, past MySQL's 10 s for a login (a
        // connection closed half way, seen 2026-12-13); only this process's clients come here
        cfg.login_timeout = std::time::Duration::from_secs(120);
        let server = phai_sql::server::Server::bind(cfg).map_err(|e| e.to_string())?;
        let port = server.local_addr().map_err(|e| e.to_string())?.port();
        std::thread::Builder::new().name("phs-db phai-sql".into()).spawn(move || server.run()).map_err(|e| e.to_string())?;
        Ok(format!("mysql://phs:{password}@127.0.0.1:{port}/{name}"))
    })
    .clone()
    .map_err(|e| pdo_error("HY000", 2002, &format!("phai-sql: {e}")))
}

fn db(key: &str) -> Result<Rc<Db>, Throw> {
    if let Some(d) = DB.with(|d| d.borrow().get(key).cloned()) {
        return Ok(d);
    }
    let at = if key.is_empty() || !dsn_counts() {
        address()?
    } else {
        // the server PHS_DB names, the DSN's database on it (escaped as an address part)
        let name: String = key.bytes().map(|b| if b.is_ascii_alphanumeric() || b"_-$".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        format!("{}/{name}", address()?.trim_end_matches('/'))
    };
    let d = Rc::new(crate::open_at(&at).map_err(|e| pdo_error("HY000", 2002, &e.to_string()))?);
    DB.with(|x| x.borrow_mut().insert(key.to_string(), d.clone()));
    Ok(d)
}

// ---- the statement's SQL: `:name` and `?` --------------------------------------------------

/// The SQL with each `:name` as `?`, and the names in order (empty when it has `?` or none).
fn positional(sql: &str) -> Result<(String, Vec<String>), Throw> {
    let b = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut names = Vec::new();
    let mut marks = 0;
    let mut i = 0;
    let mut last = 0;
    while i < b.len() {
        match b[i] {
            q @ (b'\'' | b'"' | b'`') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\\' && q != b'`' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            b'?' => {
                marks += 1;
                i += 1;
            }
            b':' if b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') && (i == 0 || b[i - 1] != b':') => {
                let s = i + 1;
                let mut e = s;
                while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') {
                    e += 1;
                }
                out.push_str(&sql[last..i]);
                out.push('?');
                names.push(sql[s..e].to_string());
                i = e;
                last = e;
            }
            _ => i += 1,
        }
    }
    out.push_str(&sql[last.min(sql.len())..]);
    if marks > 0 && !names.is_empty() {
        return Err(pdo_error("HY093", 0, "Invalid parameter number: mixed named and positional parameters"));
    }
    Ok((out, names))
}

/// A PHP value as the text the database is given (`None`: NULL).
fn param(x: &Value) -> Result<Option<String>, Throw> {
    Ok(match x {
        Value::Null => None,
        Value::Bool(b) => Some(if *b { "1" } else { "0" }.into()),
        Value::Array(_) => return Err(rt::error("Error", "Array to string conversion")),
        other => Some(other.string()),
    })
}

// ---- PDO -------------------------------------------------------------------------------------

fn pdo_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let key = if dsn_counts() { dsn_database(&arg(a, 0).string()) } else { String::new() };
    rt::set_prop(&ctx.this, "\0db", v(key.as_str()))?;
    let d = db(&key)?;
    // a transaction an earlier request of this thread left open: undone
    if d.in_transaction() {
        let _ = d.rollback();
    }
    rt::set_prop(&ctx.this, "\0driver", v(arg(a, 0).string().split(':').next().unwrap_or("mysql")))?;
    rt::set_prop(&ctx.this, "\0fetch", Value::Int(FETCH_BOTH))?;
    rt::set_prop(&ctx.this, "\0stringify", Value::Bool(false))?;
    if let Value::Array(o) = arg(a, 3) {
        for (k, x) in o.iter() {
            set_attr(&ctx.this, &Value::from(k.clone()), x)?;
        }
    }
    Ok(NULL)
}

fn set_attr(this: &Value, k: &Value, x: &Value) -> R {
    match k.int() {
        ATTR_DEFAULT_FETCH_MODE => rt::set_prop(this, "\0fetch", Value::Int(x.int()))?,
        ATTR_STRINGIFY_FETCHES => rt::set_prop(this, "\0stringify", Value::Bool(x.truthy()))?,
        // errors are always exceptions (PHP 8's default); prepares are the database's own
        _ => NULL,
    };
    Ok(Value::Bool(true))
}

fn pdo_set_attribute(ctx: &Ctx, a: &mut [Value]) -> R {
    set_attr(&ctx.this, &arg(a, 0), &arg(a, 1))
}

fn pdo_get_attribute(ctx: &Ctx, a: &mut [Value]) -> R {
    Ok(match arg(a, 0).int() {
        ATTR_DEFAULT_FETCH_MODE => rt::prop(&ctx.this, "\0fetch"),
        ATTR_STRINGIFY_FETCHES => rt::prop(&ctx.this, "\0stringify"),
        ATTR_ERRMODE => Value::Int(2),
        ATTR_EMULATE_PREPARES => Value::Bool(false),
        ATTR_AUTOCOMMIT => Value::Bool(true),
        ATTR_DRIVER_NAME => rt::prop(&ctx.this, "\0driver"),
        ATTR_SERVER_VERSION => v(format!("8.0.0 ({})", db(&key_of(&ctx.this))?.kind()).as_str()),
        ATTR_CLIENT_VERSION => v("phs-db"),
        _ => NULL,
    })
}

fn statement(pdo: &Value, sql: &str) -> R {
    let (text, names) = positional(sql)?;
    let st = rt::new_bare("PDOStatement")?;
    rt::set_prop(&st, "queryString", v(sql))?;
    rt::set_prop(&st, "\0sql", v(text.as_str()))?;
    rt::set_prop(&st, "\0names", Value::from(Array::from_values(names.iter().map(|n| v(n.as_str())))))?;
    rt::set_prop(&st, "\0bound", Value::from(Array::new()))?;
    rt::set_prop(&st, "\0fetch", rt::prop(pdo, "\0fetch"))?;
    rt::set_prop(&st, "\0stringify", rt::prop(pdo, "\0stringify"))?;
    rt::set_prop(&st, "\0at", Value::Int(0))?;
    rt::set_prop(&st, "\0db", rt::prop(pdo, "\0db"))?;
    Ok(st)
}

fn pdo_prepare(ctx: &Ctx, a: &mut [Value]) -> R {
    statement(&ctx.this, &arg(a, 0).string())
}

fn pdo_query(ctx: &Ctx, a: &mut [Value]) -> R {
    let st = statement(&ctx.this, &arg(a, 0).string())?;
    if a.len() > 1 {
        rt::set_prop(&st, "\0fetch", Value::Int(arg(a, 1).int()))?;
    }
    run(&st, &NULL)?;
    Ok(st)
}

/// MySQL's words about the connection, which a Phai SQL file has nothing to do with.
fn connection_only(sql: &str) -> bool {
    let t = sql.trim_start().to_ascii_uppercase();
    t.starts_with("SET NAMES") || t.starts_with("SET TIME_ZONE") || t.starts_with("SET SESSION") || t.starts_with("SET @@SESSION") || t.starts_with("SET CHARACTER SET") || t.starts_with("SET SQL_MODE")
}

fn pdo_exec(ctx: &Ctx, a: &mut [Value]) -> R {
    let sql = arg(a, 0).string();
    let d = db(&key_of(&ctx.this))?;
    if d.is_file() && connection_only(&sql) {
        return Ok(Value::Int(0));
    }
    let _ = ctx;
    // as PHP's: sent as written (MySQL's text protocol), so DDL goes too
    let n = d.text(&sql).map_err(|e| db_error(&e, &sql))?;
    Ok(Value::Int(n as i64))
}

fn pdo_last_id(ctx: &Ctx, _: &mut [Value]) -> R {
    let d = db(&key_of(&ctx.this))?;
    Ok(v(d.last_insert_id().map(|n| n.to_string()).unwrap_or_else(|_| "0".into()).as_str()))
}

fn pdo_begin(ctx: &Ctx, _: &mut [Value]) -> R {
    let d = db(&key_of(&ctx.this))?;
    if d.in_transaction() {
        return Err(pdo_error("HY000", 0, "There is already an active transaction"));
    }
    d.begin().map_err(|e| db_error(&e, "BEGIN"))?;
    Ok(Value::Bool(true))
}

fn pdo_commit(ctx: &Ctx, _: &mut [Value]) -> R {
    let d = db(&key_of(&ctx.this))?;
    if !d.in_transaction() {
        return Err(pdo_error("HY000", 0, "There is no active transaction"));
    }
    d.commit().map_err(|e| db_error(&e, "COMMIT"))?;
    Ok(Value::Bool(true))
}

fn pdo_rollback(ctx: &Ctx, _: &mut [Value]) -> R {
    let d = db(&key_of(&ctx.this))?;
    if !d.in_transaction() {
        return Err(pdo_error("HY000", 0, "There is no active transaction"));
    }
    d.rollback().map_err(|e| db_error(&e, "ROLLBACK"))?;
    Ok(Value::Bool(true))
}

fn pdo_in_transaction(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(db(&key_of(&ctx.this))?.in_transaction()))
}

/// `quote()`: in quotes, a quote doubled (what every database takes).
fn pdo_quote(_: &Ctx, a: &mut [Value]) -> R {
    Ok(v(format!("'{}'", arg(a, 0).string().replace('\'', "''")).as_str()))
}

fn pdo_error_code(_: &Ctx, _: &mut [Value]) -> R {
    Ok(v("00000"))
}

fn pdo_error_info(_: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::from(Array::from_values([v("00000"), NULL, NULL])))
}

// ---- PDOStatement ----------------------------------------------------------------------------

/// The statement run with these values (`given`: execute()'s array, or null for the bound ones).
fn run(st: &Value, given: &Value) -> R {
    let sql = rt::prop(st, "\0sql").string();
    let names: Vec<String> = rt::prop(st, "\0names").values().map(|n| n.string()).collect();
    let values = match given {
        Value::Array(_) => given.clone(),
        _ => rt::prop(st, "\0bound"),
    };
    let marks = sql_marks(&sql);
    let mut params: Vec<Option<String>> = Vec::with_capacity(marks);
    if names.is_empty() {
        let list: Vec<Option<Value>> = match &values {
            // bound by 1-based number
            Value::Array(a) if given.is_null() => (1..=marks).map(|i| a.get(&Key::Int(i as i64)).cloned()).collect(),
            Value::Array(a) => a.values().cloned().map(Some).collect(),
            _ => Vec::new(),
        };
        if list.len() != marks || list.iter().any(Option::is_none) {
            return Err(pdo_error("HY093", 0, "Invalid parameter number: number of bound variables does not match number of tokens"));
        }
        for x in list.iter().flatten() {
            params.push(param(x)?);
        }
    } else {
        let Value::Array(a) = &values else {
            return Err(pdo_error("HY093", 0, "Invalid parameter number: no parameters were bound"));
        };
        for n in &names {
            let x = a.get(&Key::of_str(n)).or_else(|| a.get(&Key::of_str(&format!(":{n}"))));
            match x {
                Some(x) => params.push(param(x)?),
                None => return Err(pdo_error("HY093", 0, "Invalid parameter number: parameter was not defined")),
            }
        }
    }
    let d = db(&key_of(st))?;
    let original = rt::prop(st, "queryString").string();
    if d.is_file() && connection_only(&sql) {
        set_result(st, Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0)?;
        return Ok(Value::Bool(true));
    }
    let t = match d.table(&sql, &params, usize::MAX) {
        // a statement the server will not prepare: sent as text with its values written in, as
        // pdo_mysql does on ER_UNSUPPORTED_PS
        Err(e) if e.to_string().starts_with("(1295)") => d.text_table(&inline(&sql, &params)),
        r => r,
    }
    .map_err(|e| db_error(&e, &original))?;
    set_result(st, t.columns, t.kinds, t.tables, t.rows, t.affected)?;
    Ok(Value::Bool(true))
}

/// How many `?` the SQL has (outside quotes and comments).
fn sql_marks(sql: &str) -> usize {
    marks(sql).len()
}

/// Where the SQL's `?` are (bytes), outside quotes and comments.
fn marks(sql: &str) -> Vec<usize> {
    let b = sql.as_bytes();
    let mut i = 0;
    let mut n = Vec::new();
    while i < b.len() {
        match b[i] {
            q @ (b'\'' | b'"' | b'`') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\\' && q != b'`' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 1;
            }
            b'?' => n.push(i),
            _ => {}
        }
        i += 1;
    }
    n
}

/// The SQL with its values written in, as PHP's pdo_mysql writes them when it emulates a
/// prepare: a string quoted with MySQL's escapes, NULL as NULL. Only for a statement the server
/// will not prepare (1295: `SHOW COLUMNS`...), as pdo_mysql falls back then.
fn inline(sql: &str, params: &[Option<String>]) -> String {
    let mut out = String::with_capacity(sql.len() + params.iter().map(|p| p.as_ref().map_or(4, |t| t.len() + 2)).sum::<usize>());
    let mut last = 0;
    for (at, p) in marks(sql).into_iter().zip(params) {
        out.push_str(&sql[last..at]);
        match p {
            None => out.push_str("NULL"),
            Some(t) => {
                out.push('\'');
                for c in t.chars() {
                    match c {
                        '\0' => out.push_str("\\0"),
                        '\'' => out.push_str("\\'"),
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\x1a' => out.push_str("\\Z"),
                        c => out.push(c),
                    }
                }
                out.push('\'');
            }
        }
        last = at + 1;
    }
    out.push_str(&sql[last..]);
    out
}

/// A value as PHP's mysqlnd gives it.
fn typed(text: Option<String>, kind: ColumnKind, stringify: bool) -> Value {
    let Some(t) = text else { return NULL };
    if stringify {
        return v(t.as_str());
    }
    match kind {
        ColumnKind::Int => t.parse::<i64>().map(Value::Int).unwrap_or_else(|_| v(t.as_str())),
        ColumnKind::Float => t.parse::<f64>().map(Value::Float).unwrap_or_else(|_| v(t.as_str())),
        ColumnKind::Bytes => {
            let h = t.strip_prefix("0x").unwrap_or(&t);
            let bytes: Option<Vec<u8>> = (0..h.len() / 2).map(|i| u8::from_str_radix(h.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
            bytes.map(Value::from_bytes).unwrap_or_else(|| v(t.as_str()))
        }
        ColumnKind::Text => v(t.as_str()),
    }
}

fn set_result(st: &Value, columns: Vec<String>, kinds: Vec<ColumnKind>, tables: Vec<String>, rows: Vec<Vec<Option<String>>>, affected: u64) -> R {
    let stringify = rt::prop(st, "\0stringify").truthy();
    let n = rows.len();
    let mut list = Vec::with_capacity(n);
    for row in rows {
        let cells: Vec<Value> = row.into_iter().enumerate().map(|(i, x)| typed(x, kinds.get(i).copied().unwrap_or_default(), stringify)).collect();
        list.push(Value::from(Array::from_values(cells)));
    }
    let kinds_v: Vec<Value> = kinds.iter().map(|k| Value::Int(*k as i64)).collect();
    rt::set_prop(st, "\0cols", Value::from(Array::from_values(columns.iter().map(|c| v(c.as_str())))))?;
    rt::set_prop(st, "\0kinds", Value::from(Array::from_values(kinds_v)))?;
    rt::set_prop(st, "\0tables", Value::from(Array::from_values(tables.iter().map(|t| v(t.as_str())))))?;
    rt::set_prop(st, "\0rows", Value::from(Array::from_values(list)))?;
    rt::set_prop(st, "\0at", Value::Int(0))?;
    // a SELECT: its rows (mysqlnd buffers them); a change: the rows it changed
    rt::set_prop(st, "\0count", Value::Int(if columns.is_empty() { affected as i64 } else { n as i64 }))
}

fn st_execute(ctx: &Ctx, a: &mut [Value]) -> R {
    run(&ctx.this, &arg(a, 0))
}

fn st_bind_value(ctx: &Ctx, a: &mut [Value]) -> R {
    let k = arg(a, 0);
    let x = match arg(a, 2).int() {
        // PDO::PARAM_NULL, PARAM_INT, PARAM_BOOL
        0 => NULL,
        1 if !arg(a, 1).is_null() => Value::Int(arg(a, 1).int()),
        5 => Value::Bool(arg(a, 1).truthy()),
        _ => arg(a, 1),
    };
    let mut bound = rt::prop(&ctx.this, "\0bound").as_array().cloned().unwrap_or_default();
    let key = match &k {
        Value::Int(i) => Key::Int(*i),
        other => Key::of_str(other.string().trim_start_matches(':')),
    };
    bound.set(key, x);
    rt::set_prop(&ctx.this, "\0bound", Value::from(bound))?;
    Ok(Value::Bool(true))
}

/// The row a fetch mode makes of one row.
fn shape(st: &Value, row: &Value, mode: i64, col: i64) -> R {
    let cols: Vec<String> = rt::prop(st, "\0cols").values().map(|c| c.string()).collect();
    let cells: Vec<Value> = row.values().collect();
    Ok(match mode & 0xFFFF {
        FETCH_ASSOC => {
            let mut a = Array::new();
            for (c, x) in cols.iter().zip(&cells) {
                a.set(Key::of_str(c), x.clone());
            }
            Value::from(a)
        }
        FETCH_NUM => Value::from(Array::from_values(cells)),
        FETCH_BOTH | 0 => {
            let mut a = Array::new();
            for (i, (c, x)) in cols.iter().zip(&cells).enumerate() {
                a.set(Key::of_str(c), x.clone());
                a.set(Key::Int(i as i64), x.clone());
            }
            Value::from(a)
        }
        FETCH_OBJ | FETCH_LAZY => {
            let o = rt::new_bare("stdClass")?;
            for (c, x) in cols.iter().zip(&cells) {
                rt::set_prop(&o, c, x.clone())?;
            }
            o
        }
        FETCH_COLUMN => cells.get(col as usize).cloned().unwrap_or(Value::Bool(false)),
        m => return Err(pdo_error("HY000", 0, &format!("phs: PDO fetch mode {m} ยังไม่ได้เขียน / not written"))),
    })
}

fn next_row(st: &Value) -> Option<Value> {
    let at = rt::prop(st, "\0at").int();
    let row = rt::prop(st, "\0rows").as_array().and_then(|a| a.get(&Key::Int(at)).cloned())?;
    let _ = rt::set_prop(st, "\0at", Value::Int(at + 1));
    Some(row)
}

fn mode_of(st: &Value, given: &Value) -> i64 {
    match given {
        Value::Null => rt::prop(st, "\0fetch").int(),
        g => g.int(),
    }
}

fn st_fetch(ctx: &Ctx, a: &mut [Value]) -> R {
    let mode = mode_of(&ctx.this, &arg(a, 0));
    match next_row(&ctx.this) {
        Some(r) => shape(&ctx.this, &r, mode, 0),
        None => Ok(Value::Bool(false)),
    }
}

fn st_fetch_column(ctx: &Ctx, a: &mut [Value]) -> R {
    match next_row(&ctx.this) {
        Some(r) => Ok(r.at(arg(a, 0).int()).or(Value::Bool(false))),
        None => Ok(Value::Bool(false)),
    }
}

fn st_fetch_object(ctx: &Ctx, _: &mut [Value]) -> R {
    match next_row(&ctx.this) {
        Some(r) => shape(&ctx.this, &r, FETCH_OBJ, 0),
        None => Ok(Value::Bool(false)),
    }
}

fn st_fetch_all(ctx: &Ctx, a: &mut [Value]) -> R {
    let mode = mode_of(&ctx.this, &arg(a, 0));
    let col = arg(a, 1).int();
    let mut out = Array::new();
    let base = mode & 0xFFFF;
    let group = mode & FETCH_GROUP != 0;
    let unique = mode & FETCH_UNIQUE == FETCH_UNIQUE;
    while let Some(r) = next_row(&ctx.this) {
        if base == FETCH_KEY_PAIR {
            out.set(Key::of(&r.at(0)), r.at(1));
        } else if group || unique {
            // the first column the key, the rest the row
            let key = Key::of(&r.at(0));
            let rest = Value::from(Array::from_values(r.values().skip(1)));
            let cols = rt::prop(&ctx.this, "\0cols");
            let mut shifted = cols.as_array().cloned().unwrap_or_default();
            shifted.remove(&Key::Int(0));
            let trimmed = Value::from(Array::from_values(shifted.values().cloned()));
            let save = rt::prop(&ctx.this, "\0cols");
            rt::set_prop(&ctx.this, "\0cols", trimmed)?;
            let one = shape(&ctx.this, &rest, base, 0);
            rt::set_prop(&ctx.this, "\0cols", save)?;
            let one = one?;
            if unique {
                out.set(key, one);
            } else {
                let mut list = out.get(&key).and_then(|x| x.as_array().cloned()).unwrap_or_default();
                list.push(one);
                out.set(key, Value::from(list));
            }
        } else {
            out.push(shape(&ctx.this, &r, base, col)?);
        }
    }
    Ok(Value::from(out))
}

fn st_row_count(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Int(rt::prop(&ctx.this, "\0count").int()))
}

fn st_column_count(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Int(rt::prop(&ctx.this, "\0cols").as_array().map_or(0, |a| a.len() as i64)))
}

fn st_column_meta(ctx: &Ctx, a: &mut [Value]) -> R {
    let i = arg(a, 0).int();
    let cols = rt::prop(&ctx.this, "\0cols");
    let Some(name) = cols.as_array().and_then(|c| c.get(&Key::Int(i)).cloned()) else { return Ok(Value::Bool(false)) };
    let kind = rt::prop(&ctx.this, "\0kinds").at(i).int();
    let (native, pdo_type) = match kind {
        k if k == ColumnKind::Int as i64 => ("LONGLONG", 1),
        k if k == ColumnKind::Float as i64 => ("DOUBLE", 2),
        k if k == ColumnKind::Bytes as i64 => ("BLOB", 3),
        _ => ("VAR_STRING", 2),
    };
    let mut m = Array::new();
    m.set(Key::of_str("native_type"), v(native));
    m.set(Key::of_str("pdo_type"), Value::Int(pdo_type));
    m.set(Key::of_str("flags"), Value::from(Array::new()));
    // the table as the query names it (`u` of `FROM uom u`); an expression has none
    let table = rt::prop(&ctx.this, "\0tables").at(i);
    if !table.string().is_empty() {
        m.set(Key::of_str("table"), table);
    }
    m.set(Key::of_str("name"), name);
    m.set(Key::of_str("len"), Value::Int(-1));
    m.set(Key::of_str("precision"), Value::Int(0));
    Ok(Value::from(m))
}

fn st_set_fetch_mode(ctx: &Ctx, a: &mut [Value]) -> R {
    rt::set_prop(&ctx.this, "\0fetch", Value::Int(arg(a, 0).int()))?;
    Ok(Value::Bool(true))
}

fn st_close(ctx: &Ctx, _: &mut [Value]) -> R {
    rt::set_prop(&ctx.this, "\0rows", Value::from(Array::new()))?;
    Ok(Value::Bool(true))
}

/// `foreach ($stmt as $row)`: the rows left, in its fetch mode.
fn st_iterator(ctx: &Ctx, _: &mut [Value]) -> R {
    let mode = rt::prop(&ctx.this, "\0fetch").int();
    let mut out = Vec::new();
    while let Some(r) = next_row(&ctx.this) {
        out.push(shape(&ctx.this, &r, mode, 0)?);
    }
    Ok(Value::from(Array::from_values(out)))
}

fn pdo_consts(n: &str) -> Option<R> {
    Some(Ok(Value::Int(match n {
        "PARAM_NULL" => 0,
        "PARAM_INT" => 1,
        "PARAM_STR" => 2,
        "PARAM_LOB" => 3,
        "PARAM_BOOL" => 5,
        "FETCH_LAZY" => FETCH_LAZY,
        "FETCH_ASSOC" => FETCH_ASSOC,
        "FETCH_NUM" => FETCH_NUM,
        "FETCH_BOTH" => FETCH_BOTH,
        "FETCH_OBJ" => FETCH_OBJ,
        "FETCH_COLUMN" => FETCH_COLUMN,
        "FETCH_KEY_PAIR" => FETCH_KEY_PAIR,
        "FETCH_GROUP" => FETCH_GROUP,
        "FETCH_UNIQUE" => FETCH_UNIQUE,
        "FETCH_CLASS" => 8,
        "ATTR_AUTOCOMMIT" => ATTR_AUTOCOMMIT,
        "ATTR_ERRMODE" => ATTR_ERRMODE,
        "ATTR_SERVER_VERSION" => ATTR_SERVER_VERSION,
        "ATTR_CLIENT_VERSION" => ATTR_CLIENT_VERSION,
        "ATTR_DRIVER_NAME" => ATTR_DRIVER_NAME,
        "ATTR_STRINGIFY_FETCHES" => ATTR_STRINGIFY_FETCHES,
        "ATTR_DEFAULT_FETCH_MODE" => ATTR_DEFAULT_FETCH_MODE,
        "ATTR_EMULATE_PREPARES" => ATTR_EMULATE_PREPARES,
        "ATTR_TIMEOUT" => 2,
        "ATTR_PERSISTENT" => 12,
        "ATTR_CASE" => 8,
        "CASE_NATURAL" => 0,
        "ERRMODE_SILENT" => 0,
        "ERRMODE_WARNING" => 1,
        "ERRMODE_EXCEPTION" => 2,
        "MYSQL_ATTR_INIT_COMMAND" => 1002,
        "MYSQL_ATTR_USE_BUFFERED_QUERY" => 1000,
        "MYSQL_ATTR_FOUND_ROWS" => 1005,
        "MYSQL_ATTR_MULTI_STATEMENTS" => 1013,
        _ => return None,
    })))
}

fn no_consts(_: &str) -> Option<R> {
    None
}

fn no_props(_: &Value) -> R {
    Ok(NULL)
}

macro_rules! m {
    ($lower:expr, $name:expr, $code:expr) => {
        MethodInfo { lower: $lower, name: $name, code: $code, flags: 0, by_ref: &[], params: &[], attrs: &[] }
    };
}

const HIDDEN: &[&str] = &["\0driver", "\0fetch", "\0stringify", "\0sql", "\0names", "\0bound", "\0at", "\0cols", "\0kinds", "\0tables", "\0rows", "\0count"];

/// PHP's PDO classes (`ready()` gives them to rt).
pub static CLASSES: &[ClassInfo] = &[
    ClassInfo {
        name: "PDO",
        parent: None,
        interfaces: &[],
        interface: false,
        methods: &[
            m!("__construct", "__construct", pdo_construct),
            m!("prepare", "prepare", pdo_prepare),
            m!("query", "query", pdo_query),
            m!("exec", "exec", pdo_exec),
            m!("lastinsertid", "lastInsertId", pdo_last_id),
            m!("begintransaction", "beginTransaction", pdo_begin),
            m!("commit", "commit", pdo_commit),
            m!("rollback", "rollBack", pdo_rollback),
            m!("intransaction", "inTransaction", pdo_in_transaction),
            m!("quote", "quote", pdo_quote),
            m!("setattribute", "setAttribute", pdo_set_attribute),
            m!("getattribute", "getAttribute", pdo_get_attribute),
            m!("errorcode", "errorCode", pdo_error_code),
            m!("errorinfo", "errorInfo", pdo_error_info),
        ],
        consts: pdo_consts,
        props: no_props,
        statics: |_| None,
        attrs: &[],
        hidden: HIDDEN,
    },
    ClassInfo {
        name: "PDOStatement",
        parent: None,
        interfaces: &["IteratorAggregate"],
        interface: false,
        methods: &[
            m!("execute", "execute", st_execute),
            m!("bindvalue", "bindValue", st_bind_value),
            m!("bindparam", "bindParam", st_bind_value),
            m!("fetch", "fetch", st_fetch),
            m!("fetchall", "fetchAll", st_fetch_all),
            m!("fetchcolumn", "fetchColumn", st_fetch_column),
            m!("fetchobject", "fetchObject", st_fetch_object),
            m!("rowcount", "rowCount", st_row_count),
            m!("columncount", "columnCount", st_column_count),
            m!("getcolumnmeta", "getColumnMeta", st_column_meta),
            m!("setfetchmode", "setFetchMode", st_set_fetch_mode),
            m!("closecursor", "closeCursor", st_close),
            m!("getiterator", "getIterator", st_iterator),
            m!("errorcode", "errorCode", pdo_error_code),
            m!("errorinfo", "errorInfo", pdo_error_info),
        ],
        consts: no_consts,
        props: no_props,
        statics: |_| None,
        attrs: &[],
        hidden: HIDDEN,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_written_in_as_pdo_mysql_emulates() {
        let p = |x: &str| Some(x.to_string());
        assert_eq!(inline("SHOW COLUMNS FROM t LIKE ? -- ?\n AND '?' = ?", &[p("a'b\\c\n"), None]), "SHOW COLUMNS FROM t LIKE 'a\\'b\\\\c\\n' -- ?\n AND '?' = NULL");
        assert_eq!(inline("SELECT 1", &[]), "SELECT 1");
    }

    #[test]
    fn names_become_marks_outside_quotes() {
        let (s, n) = positional("SELECT * FROM t WHERE a = :a AND b = ':not' AND c = :c_2 -- :no\n AND d::text = :a").unwrap();
        assert_eq!(s, "SELECT * FROM t WHERE a = ? AND b = ':not' AND c = ? -- :no\n AND d::text = ?");
        assert_eq!(n, vec!["a", "c_2", "a"]);
        assert!(positional("SELECT ? , :a").is_err());
        assert_eq!(sql_marks("SELECT '?', \"?\", `?`, ? /* ? */ -- ?\n, ?"), 2);
    }
}
