//! The Phai Studio site's board (site-phs, `board.php` converted): its first statements on a
//! fresh Phai SQL file, in the order the board gives them, each answered within seconds (they
//! once never answered: 503 after 30 s on every /board request).

use std::sync::mpsc;
use std::time::Duration;

use phs::php::prelude::*;
use phs::php::rt;

#[test]
fn the_boards_first_statements_answer() {
    let dir = std::env::temp_dir().join(format!("phs-db-board-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("PHS_DB", format!("phai-sql:{}", dir.join("site.phdb").display()));
    let (tx, rx) = mpsc::channel();
    let d = dir.clone();
    std::thread::spawn(move || {
        phs_db::pdo::ready();
        rt::register(&[], &[], &[]);
        rt::begin_request();
        let mut opts = Array::new();
        opts.set(Key::Int(3), Value::Int(2)); // ATTR_ERRMODE => ERRMODE_EXCEPTION
        opts.set(Key::Int(19), Value::Int(2)); // ATTR_DEFAULT_FETCH_MODE => FETCH_ASSOC
        let dsn = format!("sqlite:{}/board.sqlite", d.display());
        let pdo = rt::new("PDO", &mut [v(dsn.as_str()), NULL, NULL, Value::from(opts)]).unwrap();
        for sql in [
            "PRAGMA journal_mode = WAL",
            "PRAGMA foreign_keys = ON",
            "CREATE TABLE IF NOT EXISTS topics (id INTEGER PRIMARY KEY, grp TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL, name TEXT NOT NULL, ip TEXT NOT NULL, at INTEGER NOT NULL, last_at INTEGER NOT NULL, replies INTEGER NOT NULL DEFAULT 0, views INTEGER NOT NULL DEFAULT 0)",
            "CREATE INDEX IF NOT EXISTS topics_grp ON topics (grp, last_at)",
            "CREATE TABLE IF NOT EXISTS replies (id INTEGER PRIMARY KEY, topic INTEGER NOT NULL REFERENCES topics(id) ON DELETE CASCADE, body TEXT NOT NULL, name TEXT NOT NULL, ip TEXT NOT NULL, at INTEGER NOT NULL)",
            "CREATE INDEX IF NOT EXISTS replies_topic ON replies (topic, id)",
            "CREATE TABLE IF NOT EXISTS posts (ip TEXT NOT NULL, at INTEGER NOT NULL)",
        ] {
            let r = rt::call(&pdo, "exec", &mut [v(sql)]).map(|_| ()).map_err(|e| rt::prop(&e.0, "message").string());
            tx.send((sql.to_string(), r)).unwrap();
        }
        tx.send(("done".into(), Ok(()))).unwrap();
    });
    loop {
        let (sql, r) = rx.recv_timeout(Duration::from_secs(8)).expect("a statement never answered");
        if sql == "done" {
            break;
        }
        eprintln!("{sql}: {r:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
