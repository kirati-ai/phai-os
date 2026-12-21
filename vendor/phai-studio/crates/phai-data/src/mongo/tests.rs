//! The driver's tests: shaping, commands and plans always; against a server only when
//! `PHAI_TEST_MONGO=host:port:user:password:database` is set (skipped otherwise).

use super::*;

fn d(t: &str) -> Doc {
    match shell::parse_value(t).unwrap() {
        Value::Doc(d) => d,
        other => panic!("{other:?}"),
    }
}

#[test]
fn documents_shape_a_grid() {
    let docs = vec![d("{name: 'ไผ่', _id: 1, tags: ['a', 'b']}"), d("{_id: ObjectId('507f1f77bcf86cd799439011'), age: NumberLong(5), when: ISODate('2024-01-31T00:00:00Z'), name: null}"), d("{_id: 'x', sub: {a: 1.5, b: 'สอง'}}")];
    let g = grid(&docs);
    assert_eq!(g.columns, ["_id", "name", "tags", "age", "when", "sub"]);
    assert_eq!(g.rows[0], vec![Some("1".into()), Some("ไผ่".into()), Some("[\"a\",\"b\"]".into()), None, None, None]);
    assert_eq!(g.rows[1][0].as_deref(), Some("ObjectId(\"507f1f77bcf86cd799439011\")"));
    assert_eq!(g.rows[1][1], None);
    assert_eq!(g.rows[1][3].as_deref(), Some("5"));
    assert_eq!(g.rows[1][4].as_deref(), Some("ISODate(\"2024-01-31T00:00:00.000Z\")"));
    assert_eq!(g.rows[2][5].as_deref(), Some("{\"a\":1.5,\"b\":\"สอง\"}"));
    let none = grid(&[]);
    assert!(none.columns.is_empty() && none.rows.is_empty());
    // A reply as a row, the cluster's bookkeeping left out.
    let r = reply_row(d("{n: 1, ok: 1.0, operationTime: Timestamp(1, 1)}"));
    assert_eq!(r.columns, ["n", "ok"]);
}

#[test]
fn errors_read_as_the_server_says() {
    assert_eq!(check(&d("{ok: 0, errmsg: 'Authentication failed.', code: 18, codeName: 'AuthenticationFailed'}")).unwrap_err(), "18 AuthenticationFailed: Authentication failed.");
    assert_eq!(check(&d("{ok: 1, n: 0, writeErrors: [{index: 0, code: 11000, errmsg: 'E11000 duplicate key'}]}")).unwrap_err(), "11000: E11000 duplicate key");
    assert!(check(&d("{ok: 1}")).is_ok());
    assert!(check(&d("{ok: true}")).is_ok());
}

fn build_one(t: &str, max: usize) -> Result<Doc, String> {
    match shell::statements(t).unwrap().remove(0) {
        Stmt::Coll { coll, method, args, chain } => build(&coll, &method, &args, &chain, max).map(|(c, _)| c),
        other => panic!("{other:?}"),
    }
}

#[test]
fn statements_build_commands() {
    let st = |t: &str| build_one(t, 50);
    let c = st("db.people.find({age: {$gt: 30}}, {name: 1}).sort({name: -1}).limit(5).skip(2)").unwrap();
    assert_eq!(bson::doc_text(&c), "{\"find\":\"people\",\"filter\":{\"age\":{\"$gt\":30}},\"projection\":{\"name\":1},\"sort\":{\"name\":-1},\"limit\":5,\"skip\":2,\"batchSize\":51}");
    let c = st("db.c.insertOne({a: 1})").unwrap();
    let docs = c.array("documents").unwrap();
    let Value::Doc(first) = &docs[0] else { panic!() };
    assert_eq!(first.0[0].0, "_id");
    assert!(st("db.c.updateOne({a: 1}, {b: 2})").is_err());
    assert!(st("db.c.replaceOne({a: 1}, {$set: {b: 2}})").is_err());
    let c = st("db.c.updateMany({}, {$set: {b: 2}}, {upsert: true})").unwrap();
    assert_eq!(bson::doc_text(&c), "{\"update\":\"c\",\"updates\":[{\"q\":{},\"u\":{\"$set\":{\"b\":2}},\"multi\":true,\"upsert\":true}]}");
    let c = st("db.c.deleteOne({_id: 3})").unwrap();
    assert_eq!(bson::doc_text(&c), "{\"delete\":\"c\",\"deletes\":[{\"q\":{\"_id\":3},\"limit\":1}]}");
    let c = st("db.c.createIndex({a: 1, b: -1})").unwrap();
    assert_eq!(bson::doc_text(&c), "{\"createIndexes\":\"c\",\"indexes\":[{\"key\":{\"a\":1,\"b\":-1},\"name\":\"a_1_b_-1\"}]}");
    let c = st("db.c.find({a: 1}).count()").unwrap();
    assert_eq!(c.str("aggregate"), Some("c"));
    let c = st("db.c.find({a: 1}).explain()").unwrap();
    assert_eq!(c.doc("explain").and_then(|e| e.str("find")), Some("c"));
    assert!(st("db.c.find().forEach(1)").is_err());
    assert!(st("db.c.frobnicate()").is_err());
}

/// Browse's page, as phai-data's Connection::page_sql writes it: the name as Rust's {:?} writes
/// a string (its quotes and backslashes escaped, Thai's marks as \u{...}).
#[test]
fn browse_pages_by_get_collection() {
    for name in ["people", "ไผ่สีสุก", "with \"quotes\" and \\ back", "a.b-c d"] {
        let text = format!("db.getCollection({name:?}).find({{}}).skip({}).limit({})", 200, 100);
        let c = build_one(&text, 100).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(c.str("find"), Some(name), "{text}");
        assert_eq!(c.doc("filter"), Some(&Doc::new()));
        assert_eq!(c.get("skip"), Some(&Value::Int64(200)));
        assert_eq!(c.get("limit"), Some(&Value::Int64(100)));
    }
    // The other methods after getCollection too.
    let c = build_one("db.getCollection(\"ไผ่\").countDocuments({a: 1})", 10).unwrap();
    assert_eq!(c.str("aggregate"), Some("ไผ่"));
    let c = build_one("db.getCollection('x').aggregate([{$match: {}}])", 10).unwrap();
    assert_eq!(c.str("aggregate"), Some("x"));
    let c = build_one("db.getCollection('x').insertOne({a: 1})", 10).unwrap();
    assert_eq!(c.str("insert"), Some("x"));
}

#[test]
fn grid_text_reads_back_for_edits() {
    assert_eq!(typed_value("42"), Value::Int32(42));
    assert_eq!(typed_value("-1.5"), Value::Double(-1.5));
    assert_eq!(typed_value("true"), Value::Bool(true));
    assert_eq!(typed_value("ObjectId(\"507f1f77bcf86cd799439011\")"), Value::ObjectId(bson::oid_parse("507f1f77bcf86cd799439011").unwrap()));
    assert_eq!(typed_value("{\"a\":1}"), Value::Doc(Doc::new().with("a", 1)));
    assert_eq!(typed_value("[1,2]"), Value::Array(vec![Value::Int32(1), Value::Int32(2)]));
    assert_eq!(typed_value("ISODate(\"2024-01-31T00:00:00.000Z\")"), Value::Date(1_706_659_200_000));
    assert_eq!(typed_value("UUID(\"00112233-4455-6677-8899-aabbccddeeff\")"), Value::Binary(4, bson::uuid_bytes("00112233445566778899aabbccddeeff").unwrap()));
    // What is not a value is the text as it is.
    for s in ["ไผ่สีสุก", "hello world", "01234", "'quoted'", "null", "NaN", " 5", "", "+5", "x: 1"] {
        assert_eq!(typed_value(s), Value::String(s.into()), "{s}");
    }
    let (id, alt) = shown_id(&[("_id".into(), "123".into())]).unwrap();
    assert_eq!((id, alt), (Value::Int32(123), Some(Value::String("123".into()))));
    let (id, alt) = shown_id(&[("_id".into(), "abc".into())]).unwrap();
    assert_eq!((id, alt), (Value::String("abc".into()), None));
    assert!(shown_id(&[]).is_err());
}

#[test]
fn plans_read_from_explain() {
    let r = d("{queryPlanner: {winningPlan: {stage: 'FETCH', filter: {b: 1}, inputStage: {stage: 'IXSCAN', indexName: 'a_1', keyPattern: {a: 1}}}}, ok: 1}");
    assert_eq!(plan_lines(&r), vec![(0, "FETCH filter {\"b\":1}".to_string()), (1, "IXSCAN a_1 {\"a\":1}".to_string())]);
    let r = d("{queryPlanner: {winningPlan: {queryPlan: {stage: 'GROUP', inputStage: {stage: 'COLLSCAN'}}, slotBasedPlan: {}}}}");
    assert_eq!(plan_lines(&r), vec![(0, "GROUP".to_string()), (1, "COLLSCAN".to_string())]);
    let r = d("{stages: [{$cursor: {queryPlanner: {winningPlan: {stage: 'COLLSCAN'}}}}, {$group: {}}, {$sort: {}}]}");
    assert_eq!(plan_lines(&r), vec![(0, "$sort".to_string()), (1, "$group".to_string()), (2, "COLLSCAN".to_string())]);
}

// ---- Against a server: PHAI_TEST_MONGO=host:port:user:password:database ----

struct Live {
    host: String,
    port: u16,
    user: String,
    password: String,
    database: String,
}

impl Live {
    fn get() -> Option<Live> {
        let v = std::env::var("PHAI_TEST_MONGO").ok()?;
        let p: Vec<&str> = v.splitn(5, ':').collect();
        if p.len() < 5 {
            return None;
        }
        Some(Live { host: p[0].into(), port: p[1].parse().ok()?, user: p[2].into(), password: p[3].into(), database: p[4].into() })
    }

    fn as_user(&self, user: &str, password: &str, database: &str) -> Result<Conn, String> {
        Conn::connect(&Login { host: &self.host, port: self.port, user, password, database, ssl: false, trust_cert: false, ssh: None })
    }

    fn conn(&self) -> Conn {
        self.as_user(&self.user, &self.password, &self.database).expect("connect")
    }
}

fn one(c: &mut Conn, text: &str, max: usize) -> (Result1, bool) {
    let mut r = c.query(text, max).unwrap_or_else(|e| panic!("{text}: {e}"));
    assert_eq!(r.len(), 1, "{text}");
    r.remove(0)
}

fn cell<'a>(r: &'a Result1, row: usize, col: &str) -> Option<&'a str> {
    let i = r.columns.iter().position(|c| c == col)?;
    r.rows.get(row)?.get(i)?.as_deref()
}

#[test]
fn live_login_both_mechanisms() {
    let Some(l) = Live::get() else { return };
    let mut c = l.conn();
    assert!(!c.server_version.is_empty());
    eprintln!("MongoDB {}", c.server_version);
    // A wrong password: the server's own error.
    let e = l.as_user(&l.user, "not-the-password", &l.database).err().expect("a wrong password must fail");
    assert!(e.contains("AuthenticationFailed"), "{e}");
    // A user of each mechanism, one with a Thai password (SASLprep, SARA AM), one in the database itself.
    for (user, pw, mech, db) in [("phai_sha1", "pencil-1", "SCRAM-SHA-1", "admin"), ("phai_sha256", "ไผ่น้ำ", "SCRAM-SHA-256", "admin"), ("phai_local", "local-pw", "SCRAM-SHA-256", l.database.as_str())] {
        let _ = c.query(&format!("use {db}\ndb.runCommand({{dropUser: '{user}'}})"), 10);
        c.query(&format!("db.runCommand({{createUser: '{user}', pwd: '{pw}', roles: [{{role: 'read', db: '{}'}}], mechanisms: ['{mech}']}})", l.database), 10).unwrap();
        let mut u = l.as_user(user, pw, &l.database).unwrap_or_else(|e| panic!("{user}: {e}"));
        let (r, _) = one(&mut u, "{connectionStatus: 1}", 10);
        let info = cell(&r, 0, "authInfo").unwrap_or_default().to_string();
        assert!(info.contains(user), "{info}");
        let e = l.as_user(user, "wrong", &l.database).err().expect("a wrong password must fail");
        assert!(e.contains("AuthenticationFailed"), "{e}");
        c.query(&format!("db.runCommand({{dropUser: '{user}'}})"), 10).unwrap();
    }
}

#[test]
fn live_crud_and_thai() {
    let Some(l) = Live::get() else { return };
    let mut c = l.conn();
    let _ = c.query("db.phai_crud.drop()", 10);
    let (r, _) = one(&mut c, "db.phai_crud.insertMany([{_id: 1, name: 'ไผ่สีสุก', n: 3, tags: ['ไม้', 'เขียว']}, {_id: 2, name: 'bamboo', n: 5}, {_id: 3, name: 'ไผ่ตง', n: 8, when: ISODate('2026-12-02T10:00:00Z')}])", 10);
    assert_eq!(r.affected, 3);
    let (r, cut) = one(&mut c, "db.phai_crud.find({n: {$gte: 3}}, {name: 1, n: 1}).sort({n: -1}).limit(2)", 10);
    assert!(!cut);
    assert_eq!(r.columns, ["_id", "name", "n"]);
    assert_eq!(r.rows.len(), 2);
    assert_eq!(cell(&r, 0, "name"), Some("ไผ่ตง"));
    let (r, _) = one(&mut c, "db.phai_crud.findOne({name: /^ไผ่สี/}, {tags: 1})", 10);
    assert_eq!(cell(&r, 0, "tags"), Some("[\"ไม้\",\"เขียว\"]"));
    let (r, _) = one(&mut c, "db.phai_crud.updateMany({name: /^ไผ่/}, {$inc: {n: 1}, $set: {kind: 'ไทย'}})", 10);
    assert_eq!(r.affected, 2);
    let (r, _) = one(&mut c, "db.phai_crud.updateOne({_id: 2}, {$set: {n: 5}})", 10);
    assert_eq!(r.affected, 0, "the same value: nothing modified");
    let (r, _) = one(&mut c, "db.phai_crud.countDocuments({kind: 'ไทย'})", 10);
    assert_eq!(cell(&r, 0, "count"), Some("2"));
    let (r, _) = one(&mut c, "db.phai_crud.find().count()", 10);
    assert_eq!(cell(&r, 0, "count"), Some("3"));
    let (r, _) = one(&mut c, "db.getCollection(\"phai_crud\").find({}).skip(1).limit(1)", 10);
    assert_eq!((r.rows.len(), cell(&r, 0, "_id")), (1, Some("2")));
    let (r, _) = one(&mut c, "db.phai_crud.aggregate([{$group: {_id: '$kind', total: {$sum: '$n'}}}, {$sort: {total: -1}}])", 10);
    assert_eq!(cell(&r, 0, "_id"), Some("ไทย"));
    assert_eq!(cell(&r, 0, "total"), Some("13"));
    let (r, _) = one(&mut c, "db.phai_crud.distinct('name', {n: {$gt: 4}})", 10);
    assert_eq!(r.columns, ["name"]);
    assert_eq!(r.rows.len(), 2);
    let (r, _) = one(&mut c, "db.phai_crud.replaceOne({_id: 2}, {name: 'ไผ่หวาน', n: 1})", 10);
    assert_eq!(r.affected, 1);
    let (r, _) = one(&mut c, "db.phai_crud.findOneAndUpdate({_id: 2}, {$set: {n: 2}}, {returnDocument: 'after'})", 10);
    assert_eq!(cell(&r, 0, "n"), Some("2"));
    assert_eq!(cell(&r, 0, "name"), Some("ไผ่หวาน"));
    let (r, _) = one(&mut c, "db.phai_crud.deleteOne({_id: 2})", 10);
    assert_eq!(r.affected, 1);
    let (r, _) = one(&mut c, "db.phai_crud.deleteMany({})", 10);
    assert_eq!(r.affected, 2);
    // Several statements, each its result; an error is the server's, with its code.
    let all = c.query("db.phai_crud.insertOne({_id: 'k', v: 1}); db.phai_crud.find()\nshow collections", 10).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].0.affected, 1);
    assert_eq!(all[1].0.rows.len(), 1);
    assert!(all[2].0.rows.iter().any(|r| r[0].as_deref() == Some("phai_crud")));
    let e = c.query("db.phai_crud.insertOne({_id: 'k'})", 10).unwrap_err();
    assert!(e.starts_with("11000") && e.contains("duplicate key"), "{e}");
    let e = c.query("db.phai_crud.find({$bogus: 1})", 10).unwrap_err();
    assert!(e.contains("$bogus"), "{e}");
    let (r, _) = c.execute("db.phai_crud.find()", &[], 10).unwrap();
    assert_eq!(r.rows.len(), 1);
    assert!(c.execute("db.phai_crud.find()", &[Some("x")], 10).is_err());
    let (r, _) = one(&mut c, "db.runCommand({ping: 1})", 10);
    assert_eq!(cell(&r, 0, "ok"), Some("1"));
    one(&mut c, "db.phai_crud.drop()", 10);
}

#[test]
fn live_cursor_batches_and_cuts() {
    let Some(l) = Live::get() else { return };
    let mut c = l.conn();
    let _ = c.query("db.phai_many.drop()", 10);
    let docs: Vec<String> = (0..250).map(|i| format!("{{_id: {i}, v: 'แถว {i}'}}")).collect();
    let (r, _) = one(&mut c, &format!("db.phai_many.insertMany([{}])", docs.join(",")), 10);
    assert_eq!(r.affected, 250);
    let cursors = |c: &mut Conn| -> i64 {
        let (r, _) = one(c, "db.serverStatus()", 10);
        let text = cell(&r, 0, "metrics").unwrap_or_default().to_string();
        let m = d(&text);
        m.doc("cursor").and_then(|c| c.doc("open")).and_then(|o| o.int("total")).unwrap_or(-1)
    };
    let open_before = cursors(&mut c);
    // Past the first batch (101 by default): getMore, all of them.
    let (r, cut) = one(&mut c, "db.phai_many.find().sort({_id: 1})", usize::MAX);
    assert_eq!((r.rows.len(), cut), (250, false));
    assert_eq!(cell(&r, 249, "v"), Some("แถว 249"));
    let (r, cut) = one(&mut c, "db.phai_many.find().sort({_id: 1})", 1000);
    assert_eq!((r.rows.len(), cut), (250, false));
    // Cut at max: the cursor killed.
    let (r, cut) = one(&mut c, "db.phai_many.find().sort({_id: 1})", 150);
    assert_eq!((r.rows.len(), cut), (150, true));
    assert_eq!(cell(&r, 149, "_id"), Some("149"));
    let (r, cut) = one(&mut c, "db.phai_many.aggregate([{$match: {}}])", 120);
    assert_eq!((r.rows.len(), cut), (120, true));
    let (r, cut) = one(&mut c, "db.phai_many.find().limit(10)", 150);
    assert_eq!((r.rows.len(), cut), (10, false));
    let (r, cut) = one(&mut c, "db.phai_many.find()", 250);
    assert_eq!((r.rows.len(), cut), (250, false));
    // Exactly max rows and no more: not cut.
    let (r, cut) = c.rows(&l.database, "phai_many", 250).unwrap();
    assert_eq!((r.rows.len(), cut), (250, false));
    let (r, cut) = c.rows(&l.database, "phai_many", 30).unwrap();
    assert_eq!((r.rows.len(), cut), (30, true));
    assert_eq!(r.columns, ["_id", "v"]);
    assert_eq!(cursors(&mut c), open_before, "every cut cursor killed");
    one(&mut c, "db.phai_many.drop()", 10);
}

#[test]
fn live_catalog() {
    let Some(l) = Live::get() else { return };
    let mut c = l.conn();
    let _ = c.query("db.phai_cat_view.drop(); db.phai_cat.drop()", 10);
    one(&mut c, "db.createCollection('phai_cat')", 10);
    one(&mut c, "db.phai_cat.insertMany([{_id: ObjectId(), name: 'ก', n: 1, extra: true}, {_id: ObjectId(), name: 'ข', n: 'two'}, {_id: ObjectId(), name: null, n: 3.5}])", 10);
    one(&mut c, "db.createView('phai_cat_view', 'phai_cat', [{$match: {n: 1}}])", 10);
    let dbs = c.databases().unwrap();
    assert!(dbs.contains(&l.database), "{dbs:?}");
    assert!(!dbs.iter().any(|d| d == "admin" || d == "local" || d == "config"));
    let t = c.tables(&l.database).unwrap();
    assert!(t.contains(&("phai_cat".to_string(), false)), "{t:?}");
    assert!(t.contains(&("phai_cat_view".to_string(), true)), "{t:?}");
    let cols = c.columns(&l.database, "phai_cat").unwrap();
    let names: Vec<&str> = cols.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["_id", "name", "n", "extra"]);
    assert_eq!((cols[0].ty.as_str(), cols[0].key.as_str(), cols[0].nullable), ("objectId", "PRI", false));
    assert_eq!((cols[1].ty.as_str(), cols[1].nullable), ("string", true));
    assert_eq!((cols[2].ty.as_str(), cols[2].nullable), ("mixed", false));
    assert_eq!((cols[3].ty.as_str(), cols[3].nullable), ("bool", true));
    let (r, _) = one(&mut c, "db.getCollectionNames()", 100);
    assert!(r.rows.iter().any(|r| r[0].as_deref() == Some("phai_cat_view")));
    let (r, _) = one(&mut c, "show dbs", 100);
    assert!(r.columns.contains(&"sizeOnDisk".to_string()));
    let (r, _) = one(&mut c, "db.phai_cat_view.find()", 100);
    assert_eq!(r.rows.len(), 1);
    c.query("db.phai_cat_view.drop(); db.phai_cat.drop()", 10).unwrap();
    let _ = c.query("db.phai_cat_empty.drop()", 10);
    one(&mut c, "db.createCollection('phai_cat_empty')", 10);
    assert_eq!(c.columns(&l.database, "phai_cat_empty").unwrap()[0].name, "_id");
    let (r, cut) = c.rows(&l.database, "phai_cat_empty", 10).unwrap();
    assert_eq!((r.columns.len(), r.rows.len(), cut), (1, 0, false));
    one(&mut c, "db.phai_cat_empty.drop()", 10);
}

#[test]
fn live_edits_by_id() {
    let Some(l) = Live::get() else { return };
    let mut c = l.conn();
    let db = l.database.clone();
    let _ = c.query("db.phai_edit.drop()", 10);
    one(&mut c, "db.phai_edit.insertMany([{_id: 7, a: 1}, {_id: '7', a: 2}, {_id: 'ไผ่', a: 3}, {_id: UUID('00112233-4455-6677-8899-aabbccddeeff'), a: 4}])", 10);
    assert_eq!(c.insert_row(&db, "phai_edit", &[("_id".into(), Some(String::new())), ("a".into(), Some("5".into())), ("b".into(), Some("น้ำ".into())), ("c".into(), None), ("d".into(), Some("{x: [1, 2]}".into()))]).unwrap(), 1);
    let (g, _) = c.rows(&db, "phai_edit", 100).unwrap();
    assert_eq!(g.rows.len(), 5);
    let new_id = g.rows[4][0].clone().unwrap();
    assert!(new_id.starts_with("ObjectId(\""), "{new_id}");
    assert_eq!(cell(&g, 4, "b"), Some("น้ำ"));
    assert_eq!(cell(&g, 4, "c"), None);
    assert_eq!(cell(&g, 4, "d"), Some("{\"x\":[1,2]}"));
    // By every kind of _id the grid shows.
    let key = |s: &str| vec![("_id".to_string(), s.to_string())];
    assert_eq!(c.update_cell(&db, "phai_edit", "a", Some("70"), &key("7")).unwrap(), 1);
    assert_eq!(c.update_cell(&db, "phai_edit", "a", Some("ไผ่ตง"), &key("ไผ่")).unwrap(), 1);
    assert_eq!(c.update_cell(&db, "phai_edit", "a", Some("ISODate(\"2026-12-02T00:00:00.000Z\")"), &key("UUID(\"00112233-4455-6677-8899-aabbccddeeff\")")).unwrap(), 1);
    assert_eq!(c.update_cell(&db, "phai_edit", "a", None, &key(&new_id)).unwrap(), 1);
    // The same value again still finds its document.
    assert_eq!(c.update_cell(&db, "phai_edit", "a", Some("70"), &key("7")).unwrap(), 1);
    let (g, _) = one(&mut c, "db.phai_edit.find()", 100);
    let by_id = |id: &str| g.rows.iter().find(|r| r[0].as_deref() == Some(id)).and_then(|r| r[1].clone());
    assert_eq!(by_id("ไผ่").as_deref(), Some("ไผ่ตง"));
    assert_eq!(by_id("UUID(\"00112233-4455-6677-8899-aabbccddeeff\")").as_deref(), Some("ISODate(\"2026-12-02T00:00:00.000Z\")"));
    assert_eq!(by_id(&new_id), None);
    let (r, _) = one(&mut c, "db.phai_edit.find({_id: 7})", 10);
    assert_eq!(cell(&r, 0, "a"), Some("70"));
    let (r, _) = one(&mut c, "db.phai_edit.find({_id: '7'})", 10);
    assert_eq!(cell(&r, 0, "a"), Some("2"), "the string _id '7' untouched");
    assert_eq!(c.delete_row(&db, "phai_edit", &key("7")).unwrap(), 1);
    assert_eq!(c.delete_row(&db, "phai_edit", &key("7")).unwrap(), 1, "then the string '7'");
    assert_eq!(c.delete_row(&db, "phai_edit", &key("7")).unwrap(), 0);
    assert_eq!(c.delete_row(&db, "phai_edit", &key(&new_id)).unwrap(), 1);
    // A standalone server has no transactions: begin, commit and rollback do nothing.
    c.begin().unwrap();
    c.update_cell(&db, "phai_edit", "a", Some("1"), &key("ไผ่")).unwrap();
    c.commit().unwrap();
    c.begin().unwrap();
    c.rollback().unwrap();
    one(&mut c, "db.phai_edit.drop()", 10);
}

#[test]
fn live_explain() {
    let Some(l) = Live::get() else { return };
    let mut c = l.conn();
    let _ = c.query("db.phai_plan.drop()", 10);
    one(&mut c, "db.phai_plan.insertMany([{a: 1, b: 'x'}, {a: 2, b: 'y'}])", 10);
    let p = c.plan("db.phai_plan.find({a: 1})").unwrap();
    assert!(p.iter().any(|(_, s)| s.starts_with("COLLSCAN")), "{p:?}");
    one(&mut c, "db.phai_plan.createIndex({a: 1})", 10);
    let p = c.plan("db.phai_plan.find({a: 1, b: 'x'})").unwrap();
    eprintln!("find: {p:?}");
    assert!(p.iter().any(|(d, s)| *d >= 1 && s.starts_with("IXSCAN a_1")), "{p:?}");
    let p = c.plan("db.phai_plan.aggregate([{$match: {a: {$gt: 0}}}, {$group: {_id: '$b', n: {$sum: 1}}}])").unwrap();
    eprintln!("aggregate: {p:?}");
    assert!(p.len() >= 2, "{p:?}");
    assert!(c.plan("show dbs").is_err());
    let (r, _) = one(&mut c, "db.phai_plan.find({a: 1}).explain()", 10);
    assert!(r.columns.contains(&"queryPlanner".to_string()));
    one(&mut c, "db.phai_plan.drop()", 10);
}

/// Transactions, on a replica set: PHAI_TEST_MONGO_RS in PHAI_TEST_MONGO's form (an empty user
/// for a server without --auth).
#[test]
fn live_transactions_on_a_replica_set() {
    let Ok(v) = std::env::var("PHAI_TEST_MONGO_RS") else { return };
    let p: Vec<&str> = v.splitn(5, ':').collect();
    let l = Live { host: p[0].into(), port: p[1].parse().unwrap(), user: p[2].into(), password: p[3].into(), database: p[4].into() };
    let mut c = l.conn();
    // A new replica set of one: started, and waited for until it is primary.
    if !c.sessions {
        let _ = c.query("db.adminCommand({replSetInitiate: {}})", 10);
    }
    for _ in 0..60 {
        let (r, _) = one(&mut c, "{hello: 1}", 10);
        if cell(&r, 0, "isWritablePrimary") == Some("true") {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let mut c = l.conn();
    assert!(c.sessions, "a replica set has sessions");
    let db = l.database.clone();
    let _ = c.query("db.phai_txn.drop()", 10);
    one(&mut c, "db.createCollection('phai_txn')", 10);
    one(&mut c, "db.phai_txn.insertOne({_id: 1, a: 'ก่อน'})", 10);
    let key = vec![("_id".to_string(), "1".to_string())];
    // Rolled back: as it was. Seen inside the transaction, not outside it.
    c.begin().unwrap();
    assert_eq!(c.update_cell(&db, "phai_txn", "a", Some("ระหว่าง"), &key).unwrap(), 1);
    assert_eq!(c.insert_row(&db, "phai_txn", &[("_id".into(), Some("2".into()))]).unwrap(), 1);
    let (r, _) = one(&mut c, "db.phai_txn.find().sort({_id: 1})", 10);
    assert_eq!((r.rows.len(), cell(&r, 0, "a")), (2, Some("ระหว่าง")));
    let mut other = l.conn();
    let (r, _) = one(&mut other, "db.phai_txn.find().sort({_id: 1})", 10);
    assert_eq!((r.rows.len(), cell(&r, 0, "a")), (1, Some("ก่อน")));
    c.rollback().unwrap();
    let (r, _) = one(&mut c, "db.phai_txn.find()", 10);
    assert_eq!((r.rows.len(), cell(&r, 0, "a")), (1, Some("ก่อน")));
    // Committed: kept.
    c.begin().unwrap();
    assert_eq!(c.update_cell(&db, "phai_txn", "a", Some("หลัง"), &key).unwrap(), 1);
    assert_eq!(c.delete_row(&db, "phai_txn", &key).unwrap(), 1);
    assert_eq!(c.insert_row(&db, "phai_txn", &[("_id".into(), Some("3".into()))]).unwrap(), 1);
    c.commit().unwrap();
    let (r, _) = one(&mut other, "db.phai_txn.find()", 10);
    assert_eq!((r.rows.len(), cell(&r, 0, "_id")), (1, Some("3")));
    // A transaction with nothing in it, and one whose write failed.
    c.begin().unwrap();
    c.commit().unwrap();
    c.begin().unwrap();
    assert!(c.insert_row(&db, "phai_txn", &[("_id".into(), Some("3".into()))]).is_err());
    c.rollback().unwrap();
    one(&mut c, "db.phai_txn.drop()", 10);
}
