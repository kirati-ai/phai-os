//! Servers that speak MySQL's or PostgreSQL's protocol (MariaDB, PhaiSQL Server, Percona, TiDB;
//! CockroachDB, YugabyteDB, TimescaleDB), and SQL Server, reached by the same calls Phai Database
//! Studio makes:
//! the catalog, rows, Thai text, edits by key, a transaction undone, a plan.
//!
//! Runs only when `PHAI_TEST_SERVERS` names servers - `kind:host:port:user:password:database`,
//! several split by `;`, kind `mysql`, `postgres` or `sqlserver` - and passes quietly otherwise.
//! The database is made when it is not there; the test makes and drops its own table,
//! `phai_compat_test`.

use phai_data::{Connection, Kind};

fn servers() -> Vec<Connection> {
    let Ok(list) = std::env::var("PHAI_TEST_SERVERS") else { return Vec::new() };
    list.split(';')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let f: Vec<&str> = s.trim().splitn(6, ':').collect();
            assert_eq!(f.len(), 6, "kind:host:port:user:password:database, not {s:?}");
            Connection {
                kind: match f[0] {
                    "postgres" => Kind::Postgres,
                    "sqlserver" => Kind::SqlServer,
                    _ => Kind::MySql,
                },
                host: f[1].into(),
                port: f[2].parse().expect("a port"),
                user: f[3].into(),
                password: f[4].into(),
                database: f[5].into(),
                ..Default::default()
            }
        })
        .collect()
}

const THAI: &str = "ข้าวผัดกะเพรา ไข่ดาว";

#[test]
fn compatible_servers_answer_the_same_calls() {
    for c in servers() {
        let db = c.database.clone();
        let t = "phai_compat_test";
        let tr = c.table_ref(&db, t);
        // Made first when it is not there: Test connection logs into it.
        if !c.databases().unwrap_or_else(|e| panic!("{}: {e}", c.label())).contains(&db) {
            c.create_database(&db).unwrap();
        }
        let version = c.test().unwrap_or_else(|e| panic!("{}: {e}", c.label()));
        println!("{}: {version}", c.label());
        assert!(c.databases().unwrap().contains(&db), "{db} among the databases");

        let _ = c.query(Some(&db), &format!("DROP TABLE {tr}"));
        let text = match c.kind {
            Kind::MySql => "VARCHAR(100) CHARACTER SET utf8mb4",
            Kind::SqlServer => "NVARCHAR(100)",
            _ => "VARCHAR(100)",
        };
        c.query(Some(&db), &format!("CREATE TABLE {tr} (id INTEGER PRIMARY KEY, name {text}, price NUMERIC(10,2), note {text})")).unwrap();
        assert!(c.tables(&db).unwrap().iter().any(|(n, view)| n == t && !view), "the table is listed");
        let cols = c.columns(&db, t).unwrap();
        assert_eq!(cols.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["id", "name", "price", "note"]);
        assert_eq!(cols[0].key, "PRI");
        assert!(c.create_sql(&db, t).unwrap().to_uppercase().contains("CREATE TABLE"));

        // Rows added and changed by key, Thai and NULL kept as they were.
        c.insert_row(&db, t, &[("id".into(), Some("1".into())), ("name".into(), Some(THAI.into())), ("price".into(), Some("45.50".into())), ("note".into(), None)]).unwrap();
        c.insert_row(&db, t, &[("id".into(), Some("2".into())), ("name".into(), Some("tea".into())), ("price".into(), Some("20".into())), ("note".into(), Some("x".into()))]).unwrap();
        assert_eq!(c.update_cell(&db, t, "note", Some(THAI), &[("id".into(), "2".into())]).unwrap(), 1);
        let g = c.query(Some(&db), &format!("SELECT id, name, price, note FROM {tr} ORDER BY id")).unwrap();
        assert_eq!(g.rows, vec![vec!["1".to_string(), THAI.into(), "45.50".into(), "NULL".into()], vec!["2".into(), "tea".into(), "20.00".into(), THAI.into()]]);
        assert_eq!(c.table_rows_top(&db, t, 1).unwrap().rows.len(), 1);
        // Browse's second page of one row, in this kind's words.
        let page = c.query(Some(&db), &c.page_sql(&db, t, 1, 1).unwrap()).unwrap();
        assert_eq!(page.rows.len(), 1);

        // A transaction that fails leaves the table as it was.
        let undone: Result<(), String> = c.transaction(&db, |tx| {
            tx.delete_row(t, &[("id".into(), "1".into())])?;
            Err("stop".into())
        });
        assert!(undone.is_err());
        assert_eq!(c.query(Some(&db), &format!("SELECT COUNT(*) FROM {tr}")).unwrap().rows[0][0], "2");
        assert_eq!(c.delete_row(&db, t, &[("id".into(), "1".into())]).unwrap(), 1);

        let plan = c.plan(Some(&db), &format!("SELECT * FROM {tr} WHERE id = 2")).unwrap();
        assert!(!plan.is_empty(), "a plan");
        c.query(Some(&db), &format!("DROP TABLE {tr}")).unwrap();
    }
}
