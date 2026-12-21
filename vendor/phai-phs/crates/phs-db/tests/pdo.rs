//! PHP's PDO on the site's database (src/pdo.rs), as a converted site calls it: on a Phai SQL
//! file, values typed as PHP's mysqlnd gives them, `?` and `:name`, transactions, MySQL's error
//! codes where a site looks for them (`errorInfo[1]`).

use phs::php::prelude::*;
use phs::php::rt;

fn call(o: &Value, m: &str, args: &[Value]) -> R {
    let mut a = args.to_vec();
    rt::call(o, m, &mut a)
}

fn assoc(pairs: &[(&str, Value)]) -> Value {
    let mut a = Array::new();
    for (k, x) in pairs {
        a.set(Key::of_str(k), x.clone());
    }
    Value::from(a)
}

fn list(xs: &[Value]) -> Value {
    Value::from(Array::from_values(xs.iter().cloned()))
}

#[test]
fn pdo_as_a_converted_site_uses_it() {
    let dir = std::env::temp_dir().join(format!("phs-db-pdo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("PHS_DB", format!("phai-sql:{}", dir.join("site.phdb").display()));
    phs_db::pdo::ready();
    rt::register(&[], &[], &[]);
    rt::begin_request();

    let opts = {
        let mut a = Array::new();
        a.set(Key::Int(3), Value::Int(2)); // ATTR_ERRMODE => ERRMODE_EXCEPTION
        a.set(Key::Int(19), Value::Int(2)); // ATTR_DEFAULT_FETCH_MODE => FETCH_ASSOC
        a.set(Key::Int(20), Value::Bool(false));
        a.set(Key::Int(17), Value::Bool(false));
        Value::from(a)
    };
    // the DSN, user and password a PHP site gives are not used: the site's database is phs's
    let pdo = rt::new("PDO", &mut [v("mysql:host=127.0.0.1;port=3306;dbname=erp;charset=utf8mb4"), v("root"), v("not-used"), opts]).unwrap();
    assert_eq!(call(&pdo, "exec", &[v("SET time_zone = '+07:00'")]).unwrap().int(), 0, "MySQL's connection words: nothing to do");
    // MySQL's SQL, as a PHP site's is: phai-sql answers it
    call(&pdo, "exec", &[v("CREATE TABLE uom (id INT AUTO_INCREMENT PRIMARY KEY, code VARCHAR(20) NOT NULL UNIQUE, name VARCHAR(50), factor DOUBLE, price DECIMAL(10,2), note TEXT) ENGINE=InnoDB")]).unwrap();
    call(&pdo, "exec", &[v("CREATE TABLE item (id INT AUTO_INCREMENT PRIMARY KEY, uom_id INT NOT NULL, CONSTRAINT item_uom FOREIGN KEY (uom_id) REFERENCES uom (id)) ENGINE=InnoDB")]).unwrap();

    // positional
    let st = call(&pdo, "prepare", &[v("INSERT INTO uom (code, name, factor, price, note) VALUES (?, ?, ?, ?, ?)")]).unwrap();
    call(&st, "execute", &[list(&[v("KG"), v("กิโลกรัม"), Value::Float(1000.0), v("12.50"), NULL])]).unwrap();
    assert_eq!(call(&st, "rowCount", &[]).unwrap().int(), 1);
    assert_eq!(call(&pdo, "lastInsertId", &[]).unwrap().string(), "1", "a string, as PDO's");
    call(&st, "execute", &[list(&[v("G"), v("กรัม"), Value::Float(1.0), v("0.05"), v("it's")])]).unwrap();
    // named, in any order, with or without the colon
    let st = call(&pdo, "prepare", &[v("SELECT id, code, factor, price, note, :x AS echo FROM uom WHERE code = :code OR name = :code ORDER BY id")]).unwrap();
    call(&st, "execute", &[assoc(&[(":code", v("KG")), ("x", Value::Int(5))])]).unwrap();
    let row = call(&st, "fetch", &[]).unwrap();
    assert!(row.at("id").same(&Value::Int(1)), "an int, as mysqlnd gives it: {row:?}");
    assert!(row.at("factor").same(&Value::Float(1000.0)), "{row:?}");
    assert!(row.at("code").same(&v("KG")) && row.at("note").is_null());
    // a DECIMAL with its digits, a string, as mysqlnd gives it; a DOUBLE a float
    assert_eq!(f::json_encode(&[row.clone()]).string(), r#"{"id":1,"code":"KG","factor":1000,"price":"12.50","note":null,"echo":"5"}"#);
    let st = call(&pdo, "query", &[v("SELECT u.code, u.price * 2 AS twice FROM uom u ORDER BY u.id LIMIT 0")]).unwrap();
    let meta = call(&st, "getColumnMeta", &[Value::Int(0)]).unwrap();
    assert_eq!((meta.at("name").string(), meta.at("table").string()), ("code".to_string(), "u".to_string()), "the table as the query names it");
    assert!(call(&st, "fetch", &[]).unwrap().same(&Value::Bool(false)), "past the last row: false");

    // fetchAll, fetchColumn, modes
    let st = call(&pdo, "query", &[v("SELECT code, name FROM uom ORDER BY id")]).unwrap();
    let all = call(&st, "fetchAll", &[]).unwrap();
    assert_eq!(f::json_encode(&[all, Value::Int(256)]).string(), r#"[{"code":"KG","name":"กิโลกรัม"},{"code":"G","name":"กรัม"}]"#);
    let st = call(&pdo, "query", &[v("SELECT code, name FROM uom ORDER BY id")]).unwrap();
    assert_eq!(f::json_encode(&[call(&st, "fetchAll", &[Value::Int(12)]).unwrap(), Value::Int(256)]).string(), r#"{"KG":"กิโลกรัม","G":"กรัม"}"#);
    let st = call(&pdo, "query", &[v("SELECT code FROM uom ORDER BY id")]).unwrap();
    assert_eq!(f::json_encode(&[call(&st, "fetchAll", &[Value::Int(7)]).unwrap()]).string(), r#"["KG","G"]"#);
    let st = call(&pdo, "query", &[v("SELECT count(*) FROM uom")]).unwrap();
    assert!(call(&st, "fetchColumn", &[]).unwrap().same(&Value::Int(2)));
    let st = call(&pdo, "query", &[v("SELECT code, name FROM uom ORDER BY id"), Value::Int(3)]).unwrap();
    assert_eq!(f::json_encode(&[call(&st, "fetch", &[]).unwrap(), Value::Int(256)]).string(), r#"["KG","กิโลกรัม"]"#);
    let st = call(&pdo, "query", &[v("SELECT id, code FROM uom ORDER BY id LIMIT 0")]).unwrap();
    assert_eq!(call(&st, "columnCount", &[]).unwrap().int(), 2, "the columns of LIMIT 0");
    assert_eq!(call(&st, "getColumnMeta", &[Value::Int(1)]).unwrap().at("name").string(), "code");
    // foreach over a statement
    let st = call(&pdo, "query", &[v("SELECT code FROM uom ORDER BY id")]).unwrap();
    let rows = rt::each(&st).unwrap();
    assert_eq!(rows.iter().map(|(_, r)| r.at("code").string()).collect::<Vec<_>>(), vec!["KG", "G"]);

    // a value not given; mixed marks
    let st = call(&pdo, "prepare", &[v("SELECT * FROM uom WHERE code = ? AND name = ?")]).unwrap();
    let e = call(&st, "execute", &[list(&[v("KG")])]).unwrap_err();
    assert_eq!(rt::prop(&e.0, "code").string(), "HY093");

    // transactions: undone, kept
    call(&pdo, "beginTransaction", &[]).unwrap();
    assert!(call(&pdo, "inTransaction", &[]).unwrap().truthy());
    call(&pdo, "exec", &[v("DELETE FROM uom")]).unwrap();
    call(&pdo, "rollBack", &[]).unwrap();
    let n = call(&call(&pdo, "query", &[v("SELECT count(*) FROM uom")]).unwrap(), "fetchColumn", &[]).unwrap();
    assert_eq!(n.int(), 2, "the rollback undid the delete");
    assert!(call(&pdo, "commit", &[]).is_err(), "no transaction to commit");

    // errors as MySQL's codes, where a site looks for them
    let st = call(&pdo, "prepare", &[v("INSERT INTO uom (code) VALUES (?)")]).unwrap();
    let e = call(&st, "execute", &[list(&[v("KG")])]).unwrap_err();
    assert!(rt::instance_of(&e.0, "PDOException"));
    assert_eq!((rt::prop(&e.0, "code").string(), rt::prop(&e.0, "errorInfo").at(1).int()), ("23000".to_string(), 1062));
    let e = call(&call(&pdo, "prepare", &[v("INSERT INTO item (uom_id) VALUES (?)")]).unwrap(), "execute", &[list(&[Value::Int(99)])]).unwrap_err();
    assert_eq!(rt::prop(&e.0, "errorInfo").at(1).int(), 1452, "{}", rt::prop(&e.0, "message").string());
    call(&pdo, "exec", &[v("INSERT INTO item (uom_id) VALUES (1)")]).unwrap();
    let e = call(&pdo, "exec", &[v("DELETE FROM uom WHERE id = 1")]).unwrap_err();
    // MySQL answers 1451 (Cannot delete or update a parent row); phai-sql answers 1452 for every
    // foreign key that fails (its session.rs): phai-sql's to fix, told to the owner 2026-12-13;
    // PDO passes on what the database says
    assert_eq!(rt::prop(&e.0, "errorInfo").at(1).int(), 1452, "{}", rt::prop(&e.0, "message").string());
    let e = call(&pdo, "query", &[v("SELECT * FROM nothing_here")]).unwrap_err();
    assert_eq!(rt::prop(&e.0, "errorInfo").at(1).int(), 1146);

    // a request that left a transaction open: the next PDO of the thread undoes it
    call(&pdo, "beginTransaction", &[]).unwrap();
    call(&pdo, "exec", &[v("DELETE FROM item")]).unwrap();
    rt::begin_request();
    let pdo2 = rt::new("PDO", &mut [v("mysql:"), v(""), v("")]).unwrap();
    assert!(!call(&pdo2, "inTransaction", &[]).unwrap().truthy());
    let n = call(&call(&pdo2, "query", &[v("SELECT count(*) FROM item")]).unwrap(), "fetchColumn", &[]).unwrap();
    assert_eq!(n.int(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
