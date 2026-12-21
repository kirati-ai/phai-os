//! PDO when `PHS_DB` names a MySQL server and no database on it: the DSN's `dbname` says which, as
//! in PHP (a site that installs itself: connects with none, `CREATE DATABASE`, then by name). Its
//! own test binary: `PHS_DB` is the process's.

use phs::php::prelude::*;

fn call(o: &Value, m: &str, args: &[Value]) -> R {
    rt::call(o, m, &mut args.to_vec())
}

#[test]
fn the_dsn_names_the_database_when_phs_db_names_only_the_server() {
    let dir = std::env::temp_dir().join(format!("phs-db-dsn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let password = format!("pw{}", std::process::id());
    phai_sql::server::set_password(&dir, "phs", &password).unwrap();
    let mut cfg = phai_sql::server::Config::new(&dir);
    cfg.addr = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    cfg.login_timeout = std::time::Duration::from_secs(120);
    let server = phai_sql::server::Server::bind(cfg).unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || server.run());
    std::env::set_var("PHS_DB", format!("mysql://phs:{password}@127.0.0.1:{port}"));
    phs_db::pdo::ready();
    rt::register(&[], &[], &[]);
    rt::begin_request();

    // the installer's way: the server first, no database
    let server_only = rt::new("PDO", &mut [v(&format!("mysql:host=127.0.0.1;port={port};charset=utf8mb4")), v("phs"), v("")]).unwrap();
    call(&server_only, "exec", &[v("CREATE DATABASE IF NOT EXISTS shop")]).unwrap();
    call(&server_only, "exec", &[v("CREATE DATABASE IF NOT EXISTS other")]).unwrap();
    // then by name: each its own
    let shop = rt::new("PDO", &mut [v(&format!("mysql:host=127.0.0.1;port={port};dbname=shop;charset=utf8mb4")), v("phs"), v("")]).unwrap();
    call(&shop, "exec", &[v("CREATE TABLE t (id INT PRIMARY KEY, name VARCHAR(20))")]).unwrap();
    let st = call(&shop, "prepare", &[v("INSERT INTO t (id, name) VALUES (?, ?)")]).unwrap();
    call(&st, "execute", &[Value::from(Array::from_values(vec![Value::Int(1), v("ร้าน")]))]).unwrap();
    let other = rt::new("PDO", &mut [v("mysql:host=127.0.0.1;dbname=other"), v("phs"), v("")]).unwrap();
    assert!(call(&other, "query", &[v("SELECT * FROM t")]).is_err(), "another database does not see shop's table");
    let again = rt::new("PDO", &mut [v("mysql:dbname=shop"), v("phs"), v("")]).unwrap();
    let st = call(&again, "query", &[v("SELECT name FROM t WHERE id = 1")]).unwrap();
    assert_eq!(call(&st, "fetchColumn", &[]).unwrap().string(), "ร้าน", "the same database by its name, from another PDO");

    // the installer's way on: `USE` on the server's connection, its tables made by text, then
    // prepared statements on the same connection
    let st = call(&server_only, "prepare", &[v("SELECT COUNT(*) FROM information_schema.SCHEMATA WHERE SCHEMA_NAME = ?")]).unwrap();
    call(&st, "execute", &[Value::from(Array::from_values(vec![v("inst")]))]).unwrap();
    assert_eq!(call(&st, "fetchColumn", &[]).unwrap().int(), 0, "not made yet");
    call(&server_only, "exec", &[v("CREATE DATABASE IF NOT EXISTS inst")]).unwrap();
    call(&server_only, "exec", &[v("USE inst")]).unwrap();
    call(&server_only, "exec", &[v("CREATE TABLE co (co_id INT PRIMARY KEY, co_name VARCHAR(20))")]).unwrap();
    call(&server_only, "exec", &[v("INSERT INTO co VALUES (1, 'x')")]).unwrap();
    let st = call(&server_only, "prepare", &[v("UPDATE co SET co_name = ? WHERE co_id = 1")]).unwrap();
    call(&st, "execute", &[Value::from(Array::from_values(vec![v("บริษัท")]))]).expect("a prepared statement after USE");
    let byname = rt::new("PDO", &mut [v("mysql:dbname=inst"), v("phs"), v("")]).unwrap();
    let st = call(&byname, "query", &[v("SELECT co_name FROM co")]).unwrap();
    assert_eq!(call(&st, "fetchColumn", &[]).unwrap().string(), "บริษัท");
    // a request's connections are closed at its end, as PHP's: then the database can be dropped
    // (phai-sql refuses while a connection uses it), and no USE or SET reaches the next request
    let other = rt::new("PDO", &mut [v("mysql:host=x"), v("phs"), v("")]).unwrap();
    assert!(call(&other, "exec", &[v("DROP DATABASE inst")]).is_err(), "still in use by this request");
    phs::php::rt::end_request();
    let fresh = rt::new("PDO", &mut [v("mysql:host=x"), v("phs"), v("")]).unwrap();
    call(&fresh, "exec", &[v("DROP DATABASE inst")]).expect("dropped once the request's connections are closed");
    assert!(call(&fresh, "exec", &[v("CREATE TABLE t2 (x INT)")]).is_err(), "the new connection has no USE of the last request");
    let _ = std::fs::remove_dir_all(&dir);
}
