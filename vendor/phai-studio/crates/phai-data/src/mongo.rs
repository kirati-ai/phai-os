//! MongoDB, from its specifications (bsonspec.org; the wire protocol's OP_MSG; the drivers'
//! handshake, authentication, CRUD and cursor specifications): BSON (`mongo/bson.rs`), SCRAM-SHA-256
//! and SCRAM-SHA-1 (`mongo/scram.rs`), mongosh's words (`mongo/shell.rs`), and here the connection:
//! TLS when asked, the `hello` handshake, the login, commands with `$db`, cursors read with
//! `getMore` up to the rows wanted and killed when cut, documents shaped into a grid, the catalog
//! (databases, collections and views, fields from a sample), edits by `_id`, and plans from
//! `explain`. Hashes, HMAC, PBKDF2 and TLS come from crates and from Windows; none is written here.

mod bson;
mod scram;
mod shell;

use std::io::{Read, Write};
use crate::net::Socket;
use std::time::Duration;

use bson::{Doc, Value};
use scram::Mech;
use shell::Stmt;

use crate::wire::Result1;
use crate::Column;
pub use crate::pg::Login;

const OP_MSG: i32 = 2013;
/// MongoDB 3.6, the first with OP_MSG.
const MIN_WIRE: i64 = 6;
/// The largest reply read: the server's own limit is 48 MB.
const MAX_MESSAGE: usize = 64 << 20;
/// How many documents Columns looks at.
const SAMPLE: usize = 100;

enum Stream {
    Plain(Socket),
    Tls(Box<crate::tls::TlsStream<Socket>>),
}

impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(b),
            Stream::Tls(s) => s.read(b),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(b),
            Stream::Tls(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
        }
    }
}

/// One connection to the server, open until dropped.
pub struct Conn {
    s: Stream,
    /// The server's version, as it says it.
    pub server_version: String,
    /// The database statements run in (`use <db>` changes it).
    db: String,
    next_id: i32,
    /// A replica set or a mongos: sessions and transactions can be had.
    sessions: bool,
    lsid: Option<Doc>,
    txn_number: i64,
    /// A transaction begun: `Some(false)` until its first command starts it on the server.
    txn: Option<bool>,
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

/// The server's error as one line: `18 AuthenticationFailed: Authentication failed.`
fn error_text(d: &Doc) -> String {
    let msg = d.str("errmsg").unwrap_or("the server refused it");
    match (d.int("code"), d.str("codeName")) {
        (Some(c), Some(n)) => format!("{c} {n}: {msg}"),
        (Some(c), None) => format!("{c}: {msg}"),
        _ => msg.to_string(),
    }
}

/// A reply's `ok`, its write errors and write concern error, as an error.
fn check(reply: &Doc) -> Result<(), String> {
    let ok = match reply.get("ok") {
        Some(Value::Bool(b)) => *b,
        Some(v) => v.as_i64() == Some(1),
        None => false,
    };
    if !ok {
        return Err(error_text(reply));
    }
    if let Some(Value::Doc(e)) = reply.array("writeErrors").and_then(|a| a.first()) {
        return Err(error_text(e));
    }
    if let Some(e) = reply.doc("writeConcernError") {
        return Err(error_text(e));
    }
    Ok(())
}

fn client_metadata() -> Doc {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "Darwin",
        other => other,
    };
    Doc::new()
        .with("application", Doc::new().with("name", "Phai Studio"))
        .with("driver", Doc::new().with("name", "phai-data").with("version", env!("CARGO_PKG_VERSION")))
        .with("os", Doc::new().with("type", os).with("architecture", std::env::consts::ARCH))
}

fn docs_of(a: Option<&Vec<Value>>) -> Vec<Doc> {
    a.map(|a| a.iter().filter_map(|v| if let Value::Doc(d) = v { Some(d.clone()) } else { None }).collect()).unwrap_or_default()
}

/// Documents as a grid: a column a top-level field, in the order they first come, `_id` first;
/// a field a document lacks is `None`.
fn grid(docs: &[Doc]) -> Result1 {
    let mut columns: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if docs.iter().any(|d| d.get("_id").is_some()) {
        columns.push("_id".into());
        seen.insert("_id".to_string());
    }
    for d in docs {
        for (k, _) in &d.0 {
            if seen.insert(k.clone()) {
                columns.push(k.clone());
            }
        }
    }
    let rows = docs
        .iter()
        .map(|d| {
            let by: std::collections::HashMap<&str, &Value> = d.0.iter().rev().map(|(k, v)| (k.as_str(), v)).collect();
            columns.iter().map(|c| by.get(c.as_str()).and_then(|v| bson::cell(v))).collect()
        })
        .collect();
    Result1 { columns, rows, affected: 0, kinds: Vec::new(), tables: Vec::new() }
}

/// A command's reply as one row of its fields, the cluster's bookkeeping left out.
fn reply_row(mut r: Doc) -> Result1 {
    r.remove("$clusterTime");
    r.remove("operationTime");
    grid(&[r])
}

/// One column of values (`distinct`, collection names).
fn column(name: &str, values: impl IntoIterator<Item = Option<String>>) -> Result1 {
    Result1 { columns: vec![name.to_string()], rows: values.into_iter().map(|v| vec![v]).collect(), affected: 0, kinds: Vec::new(), tables: Vec::new() }
}

/// The first batch to ask for: `max` and one more, to know whether rows were cut.
fn batch_size(max: usize) -> Option<i32> {
    (max < 100_000).then_some(max as i32 + 1)
}

fn arg_doc(args: &[Value], i: usize, what: &str) -> Result<Doc, String> {
    match args.get(i) {
        None | Some(Value::Null) | Some(Value::Undefined) => Ok(Doc::new()),
        Some(Value::Doc(d)) => Ok(d.clone()),
        Some(_) => Err(format!("{what} must be a document {{...}}")),
    }
}

fn arg_int(args: &[Value], what: &str) -> Result<i64, String> {
    args.first().and_then(Value::as_i64).ok_or_else(|| format!("{what}(n) takes a number"))
}

/// A document with `_id` first: one made when it has none, as drivers do.
fn with_id(d: Doc) -> Doc {
    if d.get("_id").is_some() {
        return d;
    }
    let mut out = Doc(vec![("_id".to_string(), Value::ObjectId(bson::new_oid()))]);
    out.0.extend(d.0);
    out
}

/// What is done with a command's reply.
enum Then {
    /// Its cursor's documents.
    Rows,
    /// Its `n`, as a `count` column.
    Count,
    /// Its `values`, as a column of this name.
    Values(String),
    /// Its `n` as rows affected (inserts, deletes).
    Affected,
    /// `nModified` and the upserted, as rows affected.
    Modified,
    /// `findAndModify`'s `value`, as one row.
    Value,
    /// The reply as one row.
    Row,
}

/// The command for `db.<coll>.<method>(args).<chain>...`, and what to do with its reply.
fn build(coll: &str, method: &str, args: &[Value], chain: &[(String, Vec<Value>)], max: usize) -> Result<(Doc, Then), String> {
    let mut explain: Option<String> = None;
    let mut chain: Vec<(String, Vec<Value>)> = chain.to_vec();
    chain.retain(|(m, a)| match m.as_str() {
        "explain" => {
            explain = Some(match a.first() {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Bool(true)) => "allPlansExecution".into(),
                _ => "queryPlanner".into(),
            });
            false
        }
        "toArray" | "pretty" | "batchSize" | "noCursorTimeout" | "readPref" | "itcount" => false,
        _ => true,
    });
    let (mut cmd, then) = match method {
        "find" | "findOne" => {
            let mut cmd = Doc::new().with("find", coll).with("filter", arg_doc(args, 0, "find's filter")?);
            let projection = arg_doc(args, 1, "find's projection")?;
            if !projection.0.is_empty() {
                cmd.set("projection", projection);
            }
            let mut counted = false;
            for (m, a) in &chain {
                match m.as_str() {
                    "sort" => cmd.set("sort", arg_doc(a, 0, "sort")?),
                    "projection" => cmd.set("projection", arg_doc(a, 0, "projection")?),
                    "limit" => {
                        let n = arg_int(a, "limit")?;
                        if n < 0 {
                            cmd.set("singleBatch", true);
                        }
                        if n != 0 {
                            cmd.set("limit", Value::Int64(n.abs()));
                        }
                    }
                    "skip" => cmd.set("skip", Value::Int64(arg_int(a, "skip")?)),
                    "hint" => cmd.set("hint", a.first().cloned().unwrap_or(Value::Null)),
                    "collation" => cmd.set("collation", arg_doc(a, 0, "collation")?),
                    "maxTimeMS" => cmd.set("maxTimeMS", Value::Int64(arg_int(a, "maxTimeMS")?)),
                    "comment" => cmd.set("comment", a.first().cloned().unwrap_or(Value::Null)),
                    "allowDiskUse" => cmd.set("allowDiskUse", a.first().cloned().unwrap_or(Value::Bool(true))),
                    "min" => cmd.set("min", arg_doc(a, 0, "min")?),
                    "max" => cmd.set("max", arg_doc(a, 0, "max")?),
                    "count" | "size" => counted = true,
                    other => return Err(format!(".{other}(...) is not a cursor method Phai knows (sort, limit, skip, projection, hint, count, explain)")),
                }
            }
            if method == "findOne" {
                cmd.set("limit", Value::Int64(1));
                cmd.set("singleBatch", true);
            }
            if counted {
                // cursor.count(): the documents the filter finds, past skip, up to limit.
                let mut pipeline = vec![Value::Doc(Doc::new().with("$match", cmd.doc("filter").cloned().unwrap_or_default()))];
                if let Some(s) = cmd.get("skip") {
                    pipeline.push(Value::Doc(Doc::new().with("$skip", s.clone())));
                }
                if let Some(l) = cmd.get("limit") {
                    pipeline.push(Value::Doc(Doc::new().with("$limit", l.clone())));
                }
                pipeline.push(Value::Doc(Doc::new().with("$group", Doc::new().with("_id", 1).with("n", Doc::new().with("$sum", 1)))));
                (Doc::new().with("aggregate", coll).with("pipeline", pipeline).with("cursor", Doc::new()), Then::Count)
            } else {
                if let Some(b) = batch_size(max) {
                    cmd.set("batchSize", b);
                }
                (cmd, Then::Rows)
            }
        }
        "aggregate" => {
            let (pipeline, options) = match args.first() {
                Some(Value::Array(p)) => (p.clone(), arg_doc(args, 1, "aggregate's options")?),
                _ => (args.to_vec(), Doc::new()),
            };
            let mut cursor = Doc::new();
            if let Some(b) = batch_size(max) {
                cursor.set("batchSize", b);
            }
            let mut cmd = Doc::new().with("aggregate", coll).with("pipeline", pipeline).with("cursor", cursor);
            for (k, v) in options.0 {
                cmd.set(&k, v);
            }
            (cmd, Then::Rows)
        }
        "countDocuments" => {
            let options = arg_doc(args, 1, "countDocuments' options")?;
            let mut pipeline = vec![Value::Doc(Doc::new().with("$match", arg_doc(args, 0, "countDocuments' filter")?))];
            for k in ["skip", "limit"] {
                if let Some(v) = options.get(k) {
                    pipeline.push(Value::Doc(Doc::new().with(&format!("${k}"), v.clone())));
                }
            }
            pipeline.push(Value::Doc(Doc::new().with("$group", Doc::new().with("_id", 1).with("n", Doc::new().with("$sum", 1)))));
            (Doc::new().with("aggregate", coll).with("pipeline", pipeline).with("cursor", Doc::new()), Then::Count)
        }
        "estimatedDocumentCount" => (Doc::new().with("count", coll), Then::Count),
        "count" => (Doc::new().with("count", coll).with("query", arg_doc(args, 0, "count's filter")?), Then::Count),
        "distinct" => {
            let Some(Value::String(field)) = args.first() else { return Err("distinct(\"<field>\", {filter}) expected".into()) };
            (Doc::new().with("distinct", coll).with("key", field.as_str()).with("query", arg_doc(args, 1, "distinct's filter")?), Then::Values(field.clone()))
        }
        "insertOne" | "insertMany" | "insert" => {
            let docs: Vec<Value> = match (method, args.first()) {
                ("insertOne", Some(Value::Doc(d))) | ("insert", Some(Value::Doc(d))) => vec![Value::Doc(with_id(d.clone()))],
                ("insertMany", Some(Value::Array(a))) | ("insert", Some(Value::Array(a))) => a
                    .iter()
                    .map(|v| match v {
                        Value::Doc(d) => Ok(Value::Doc(with_id(d.clone()))),
                        _ => Err(format!("{method} takes documents {{...}}")),
                    })
                    .collect::<Result<_, _>>()?,
                ("insertMany", _) => return Err("insertMany([{...}, {...}]) expected".into()),
                _ => return Err(format!("{method}({{...}}) expected")),
            };
            let mut cmd = Doc::new().with("insert", coll).with("documents", docs);
            if let Some(o) = arg_doc(args, 1, "the options")?.get("ordered") {
                cmd.set("ordered", o.clone());
            }
            (cmd, Then::Affected)
        }
        "updateOne" | "updateMany" | "replaceOne" | "update" => {
            let filter = arg_doc(args, 0, "the filter")?;
            let update = match args.get(1) {
                Some(Value::Doc(d)) => {
                    let operators = d.0.first().is_some_and(|(k, _)| k.starts_with('$'));
                    if method == "replaceOne" && operators {
                        return Err("replaceOne takes a whole document, not $ operators: updateOne for those".into());
                    }
                    if (method == "updateOne" || method == "updateMany") && !operators {
                        return Err(format!("{method} takes $ operators ({{$set: {{...}}}}): replaceOne for a whole document"));
                    }
                    Value::Doc(d.clone())
                }
                Some(Value::Array(p)) if method != "replaceOne" => Value::Array(p.clone()),
                _ => return Err(format!("{method}({{filter}}, {{update}}) expected")),
            };
            let options = arg_doc(args, 2, "the options")?;
            let mut one = Doc::new().with("q", filter).with("u", update).with("multi", method == "updateMany" || (method == "update" && options.bool("multi") == Some(true)));
            for k in ["upsert", "arrayFilters", "collation", "hint"] {
                if let Some(v) = options.get(k) {
                    one.set(k, v.clone());
                }
            }
            (Doc::new().with("update", coll).with("updates", vec![Value::Doc(one)]), Then::Modified)
        }
        "deleteOne" | "deleteMany" | "remove" => {
            let filter = arg_doc(args, 0, "the filter")?;
            let just_one = method == "deleteOne" || (method == "remove" && matches!(args.get(1), Some(Value::Bool(true))));
            let mut one = Doc::new().with("q", filter).with("limit", if just_one { 1 } else { 0 });
            if let Some(c) = arg_doc(args, 1, "the options").ok().and_then(|o| o.get("collation").cloned()) {
                one.set("collation", c);
            }
            (Doc::new().with("delete", coll).with("deletes", vec![Value::Doc(one)]), Then::Affected)
        }
        "findOneAndUpdate" | "findOneAndReplace" | "findOneAndDelete" => {
            let mut cmd = Doc::new().with("findAndModify", coll).with("query", arg_doc(args, 0, "the filter")?);
            let options_at = if method == "findOneAndDelete" {
                cmd.set("remove", true);
                1
            } else {
                cmd.set("update", args.get(1).cloned().ok_or_else(|| format!("{method}({{filter}}, {{update}}) expected"))?);
                2
            };
            let options = arg_doc(args, options_at, "the options")?;
            let after = options.str("returnDocument") == Some("after") || options.bool("returnNewDocument") == Some(true);
            if after {
                cmd.set("new", true);
            }
            for (k, to) in [("sort", "sort"), ("projection", "fields"), ("upsert", "upsert"), ("arrayFilters", "arrayFilters"), ("collation", "collation")] {
                if let Some(v) = options.get(k) {
                    cmd.set(to, v.clone());
                }
            }
            (cmd, Then::Value)
        }
        "createIndex" | "ensureIndex" => {
            let keys = arg_doc(args, 0, "the index's keys")?;
            if keys.0.is_empty() {
                return Err("createIndex({field: 1}) expected".into());
            }
            let mut index = Doc::new().with("key", keys.clone());
            let options = arg_doc(args, 1, "the options")?;
            let name = options.str("name").map(str::to_string).unwrap_or_else(|| keys.0.iter().map(|(k, v)| format!("{k}_{}", bson::cell(v).unwrap_or_default())).collect::<Vec<_>>().join("_"));
            index.set("name", name);
            for (k, v) in options.0 {
                index.set(&k, v);
            }
            (Doc::new().with("createIndexes", coll).with("indexes", vec![Value::Doc(index)]), Then::Row)
        }
        "getIndexes" => (Doc::new().with("listIndexes", coll), Then::Rows),
        "dropIndex" => (Doc::new().with("dropIndexes", coll).with("index", args.first().cloned().ok_or("dropIndex(\"<name>\") expected")?), Then::Row),
        "dropIndexes" => (Doc::new().with("dropIndexes", coll).with("index", args.first().cloned().unwrap_or(Value::String("*".into()))), Then::Row),
        "drop" => (Doc::new().with("drop", coll), Then::Row),
        "stats" => (Doc::new().with("collStats", coll), Then::Row),
        other => return Err(format!("{other}(...) is not a collection method Phai knows (find, findOne, aggregate, countDocuments, distinct, insertOne, insertMany, updateOne, updateMany, replaceOne, deleteOne, deleteMany, createIndex, drop...)")),
    };
    if let Some(verbosity) = explain {
        cmd = Doc::new().with("explain", cmd).with("verbosity", verbosity);
        return Ok((cmd, Then::Row));
    }
    Ok((cmd, then))
}

/// An explain reply's winning plan: a stage a line, its inputs below it.
fn plan_lines(r: &Doc) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    if let Some(stages) = r.array("stages") {
        // An aggregation's later stages over the earlier; the query it starts with at the bottom.
        for (depth, st) in stages.iter().rev().enumerate() {
            let Value::Doc(d) = st else { continue };
            let Some((name, body)) = d.0.first() else { continue };
            match (name.as_str(), body) {
                ("$cursor", Value::Doc(b)) => {
                    if let Some(qp) = b.doc("queryPlanner") {
                        winning(qp, depth, &mut out);
                    }
                }
                _ => out.push((depth, name.clone())),
            }
        }
        return out;
    }
    if let Some(qp) = r.doc("queryPlanner") {
        winning(qp, 0, &mut out);
    }
    out
}

fn winning(qp: &Doc, depth: usize, out: &mut Vec<(usize, String)>) {
    let Some(w) = qp.doc("winningPlan") else { return };
    // The slot-based engine's plan keeps the query's own under queryPlan.
    let w = w.doc("queryPlan").unwrap_or(w);
    if let Some(shards) = w.array("shards") {
        out.push((depth, w.str("stage").unwrap_or("SHARDS").to_string()));
        for s in shards {
            if let Value::Doc(s) = s {
                out.push((depth + 1, format!("shard {}", s.str("shardName").unwrap_or("?"))));
                winning(s, depth + 2, out);
            }
        }
        return;
    }
    stage(w, depth, out);
}

fn stage(s: &Doc, depth: usize, out: &mut Vec<(usize, String)>) {
    let mut line = s.str("stage").unwrap_or("?").to_string();
    if let Some(ix) = s.str("indexName") {
        line.push(' ');
        line.push_str(ix);
    }
    if let Some(k) = s.doc("keyPattern") {
        line.push(' ');
        line.push_str(&bson::doc_text(k));
    }
    if let Some(n) = s.get("limitAmount").and_then(bson::cell) {
        line.push_str(&format!(" {n}"));
    }
    if let Some(p) = s.doc("sortPattern") {
        line.push(' ');
        line.push_str(&bson::doc_text(p));
    }
    if let Some(f) = s.doc("filter").filter(|f| !f.0.is_empty()) {
        line.push_str(" filter ");
        line.push_str(&bson::doc_text(f));
    }
    out.push((depth, line));
    for k in ["inputStage", "outerStage", "innerStage"] {
        if let Some(c) = s.doc(k) {
            stage(c, depth + 1, out);
        }
    }
    for c in s.array("inputStages").into_iter().flatten() {
        if let Value::Doc(c) = c {
            stage(c, depth + 1, out);
        }
    }
}

/// A value from the grid's text, for an edit: a number, true/false, a document, an array, an
/// ObjectId, a date, a UUID, a decimal... when it reads as one; otherwise the text as a string.
fn typed_value(text: &str) -> Value {
    let json_number = |t: &str| {
        let t = t.strip_prefix('-').unwrap_or(t);
        let int = t.split(['.', 'e', 'E']).next().unwrap_or("");
        !int.is_empty() && int.bytes().all(|c| c.is_ascii_digit()) && (int == "0" || !int.starts_with('0'))
    };
    if text.trim() != text || text.is_empty() {
        return Value::String(text.to_string());
    }
    match shell::parse_value(text) {
        Ok(v @ (Value::Int32(_) | Value::Int64(_))) if json_number(text) => v,
        Ok(Value::Double(f)) if f.is_finite() && json_number(text) => Value::Double(f),
        Ok(v @ (Value::Bool(_) | Value::Doc(_) | Value::Array(_) | Value::ObjectId(_) | Value::Date(_) | Value::Decimal128(_) | Value::Timestamp(..) | Value::Regex(..) | Value::MinKey | Value::MaxKey)) => v,
        Ok(v @ Value::Binary(..)) => v,
        _ => Value::String(text.to_string()),
    }
}

/// The `_id` a grid shows, as the value it was: and, when it could also be a string (`123`),
/// the string to try when the value finds nothing.
fn shown_id(keys: &[(String, String)]) -> Result<(Value, Option<Value>), String> {
    let Some((_, text)) = keys.iter().find(|(k, _)| k == "_id") else { return Err("a document is found by its _id: the grid has no _id column".into()) };
    let v = typed_value(text);
    let alt = (!matches!(v, Value::String(_))).then(|| Value::String(text.clone()));
    Ok((v, alt))
}

impl Conn {
    fn round_trip(&mut self, body: &Doc) -> Result<Doc, String> {
        let b = body.encode();
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let len = 16 + 4 + 1 + b.len();
        let mut m = Vec::with_capacity(len);
        m.extend_from_slice(&(len as i32).to_le_bytes());
        m.extend_from_slice(&id.to_le_bytes());
        m.extend_from_slice(&0i32.to_le_bytes());
        m.extend_from_slice(&OP_MSG.to_le_bytes());
        m.extend_from_slice(&0u32.to_le_bytes());
        m.push(0);
        m.extend_from_slice(&b);
        self.s.write_all(&m).map_err(io)?;
        self.s.flush().map_err(io)?;
        loop {
            let mut head = [0u8; 16];
            self.s.read_exact(&mut head).map_err(io)?;
            let le = |i: usize| i32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
            let (len, response_to, op) = (le(0) as usize, le(8), le(12));
            if !(21..=MAX_MESSAGE).contains(&len) {
                return Err(format!("the server's message has a length Phai does not take ({len})"));
            }
            let mut body = vec![0u8; len - 16];
            self.s.read_exact(&mut body).map_err(io)?;
            if op != OP_MSG {
                return Err(format!("the server answered in a message Phai does not read (opcode {op})"));
            }
            if response_to != id {
                continue;
            }
            let flags = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
            let end = if flags & 1 != 0 { body.len().saturating_sub(4) } else { body.len() };
            let mut at = 4;
            let mut reply = None;
            while at < end {
                let kind = body[at];
                at += 1;
                let size = body.get(at..at + 4).map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize).ok_or("the server's message is cut short")?;
                if size < 5 || at + size > end {
                    return Err("the server's message is cut short".into());
                }
                match kind {
                    0 => reply = Some(Doc::decode(&body[at..at + size])?),
                    1 => {}
                    k => return Err(format!("the server's message has a section Phai does not read ({k})")),
                }
                at += size;
            }
            return reply.ok_or_else(|| "the server's message has no document".to_string());
        }
    }

    /// Runs a command in `db` (inside the transaction begun, for the commands one takes); an
    /// error when the server says it failed.
    fn run_cmd(&mut self, db: &str, mut cmd: Doc) -> Result<Doc, String> {
        cmd.set("$db", db);
        if let (Some(started), Some(lsid)) = (self.txn, self.lsid.clone()) {
            let name = cmd.0.first().map(|(k, _)| k.as_str()).unwrap_or("");
            if matches!(name, "find" | "getMore" | "killCursors" | "insert" | "update" | "delete" | "aggregate" | "distinct" | "findAndModify") {
                cmd.set("lsid", lsid);
                cmd.set("txnNumber", Value::Int64(self.txn_number));
                if !started {
                    cmd.set("startTransaction", true);
                    self.txn = Some(true);
                }
                cmd.set("autocommit", false);
            }
        }
        let reply = self.round_trip(&cmd)?;
        check(&reply)?;
        Ok(reply)
    }

    /// Connects and logs in. `l.database`: the database to start in (`admin` when empty), and
    /// the one the user is looked for in first (then `admin`).
    pub fn connect(l: &Login) -> Result<Conn, String> {
        let tcp = crate::net::dial(l.host, l.port, Duration::from_secs(6), l.ssh.as_ref()).map_err(io)?;
        tcp.set_read_timeout(Some(Duration::from_secs(120))).map_err(io)?;
        let _ = tcp.set_nodelay(true);
        let s = if l.ssl {
            Stream::Tls(Box::new(crate::tls::connect(l.host, tcp, l.trust_cert, false)?))
        } else {
            Stream::Plain(tcp)
        };
        let db = if l.database.trim().is_empty() { "admin" } else { l.database.trim() };
        let mut c = Conn { s, server_version: String::new(), db: db.to_string(), next_id: 1, sessions: false, lsid: None, txn_number: 0, txn: None };
        let mut hello = Doc::new().with("hello", 1).with("client", client_metadata());
        if !l.user.is_empty() {
            hello.set("saslSupportedMechs", format!("{db}.{}", l.user));
        }
        let reply = match c.run_cmd("admin", hello.clone()) {
            Ok(r) => r,
            Err(_) => {
                // Servers before 4.4.2 know the handshake as isMaster.
                hello.0[0] = ("isMaster".to_string(), Value::Int32(1));
                c.run_cmd("admin", hello)?
            }
        };
        let wire = reply.int("maxWireVersion").unwrap_or(0);
        if wire < MIN_WIRE {
            return Err(format!("this MongoDB is too old for Phai (wire version {wire}): 3.6 or newer is needed"));
        }
        c.sessions = reply.get("logicalSessionTimeoutMinutes").is_some() && (reply.get("setName").is_some() || reply.str("msg") == Some("isdbgrid"));
        if !l.user.is_empty() {
            let mechs = reply.array("saslSupportedMechs").map(|a| a.iter().filter_map(bson::cell).collect::<Vec<_>>());
            c.login(l, db, mechs)?;
        }
        let info = c.run_cmd("admin", Doc::new().with("buildInfo", 1))?;
        c.server_version = info.str("version").unwrap_or_default().to_string();
        Ok(c)
    }

    fn login(&mut self, l: &Login, db: &str, mechs: Option<Vec<String>>) -> Result<(), String> {
        match self.auth_in(l, db, mechs) {
            Ok(()) => Ok(()),
            Err(e) if db != "admin" => {
                // The user may be admin's, as most are.
                let r = self.run_cmd("admin", Doc::new().with("hello", 1).with("saslSupportedMechs", format!("admin.{}", l.user)))?;
                let mechs = r.array("saslSupportedMechs").map(|a| a.iter().filter_map(bson::cell).collect::<Vec<_>>());
                self.auth_in(l, "admin", mechs).map_err(|_| e)
            }
            Err(e) => Err(e),
        }
    }

    fn auth_in(&mut self, l: &Login, db: &str, mechs: Option<Vec<String>>) -> Result<(), String> {
        let mech = match mechs {
            Some(m) if m.iter().any(|x| x == "SCRAM-SHA-256") => Mech::Sha256,
            Some(m) if m.iter().any(|x| x == "SCRAM-SHA-1") => Mech::Sha1,
            Some(m) if !m.is_empty() => return Err(format!("{} logs in by {}: Phai knows SCRAM-SHA-256 and SCRAM-SHA-1", l.user, m.join(", "))),
            _ => Mech::Sha256,
        };
        self.scram(mech, l.user, l.password, db)
    }

    fn scram(&mut self, m: Mech, user: &str, password: &str, db: &str) -> Result<(), String> {
        let payload = |r: &Doc| -> Result<String, String> {
            match r.get("payload") {
                Some(Value::Binary(_, b)) => Ok(String::from_utf8_lossy(b).to_string()),
                Some(Value::String(s)) => Ok(s.clone()),
                _ => Err("the server's SASL answer has no payload".into()),
            }
        };
        let prepared = scram::prepared_password(m, user, password)?;
        let nonce = scram::new_nonce();
        let bare = scram::client_first_bare(user, &nonce);
        let start = Doc::new()
            .with("saslStart", 1)
            .with("mechanism", m.name())
            .with("payload", Value::Binary(0, format!("n,,{bare}").into_bytes()))
            .with("autoAuthorize", 1)
            .with("options", Doc::new().with("skipEmptyExchange", true));
        let r = self.run_cmd(db, start)?;
        let conversation = r.get("conversationId").cloned().unwrap_or(Value::Int32(1));
        let (fin, sig) = scram::client_final(m, &prepared, &bare, &payload(&r)?, &nonce)?;
        let mut r = self.run_cmd(db, Doc::new().with("saslContinue", 1).with("conversationId", conversation.clone()).with("payload", Value::Binary(0, fin.into_bytes())))?;
        scram::check_server_final(&payload(&r)?, &sig)?;
        let mut rounds = 0;
        while r.bool("done") != Some(true) {
            rounds += 1;
            if rounds > 3 {
                return Err("the server's SASL conversation does not end".into());
            }
            r = self.run_cmd(db, Doc::new().with("saslContinue", 1).with("conversationId", conversation.clone()).with("payload", Value::Binary(0, Vec::new())))?;
        }
        Ok(())
    }

    /// A cursor's documents from the reply that opened it: batches read with getMore until
    /// there are more than `max` or none are left; then the cursor killed when cut.
    fn cursor(&mut self, db: &str, reply: &Doc, max: usize) -> Result<(Vec<Doc>, bool), String> {
        let c = reply.doc("cursor").ok_or("the server's answer has no cursor")?;
        let mut id = c.int("id").unwrap_or(0);
        let ns = c.str("ns").unwrap_or_default().to_string();
        let (db, coll) = match ns.split_once('.') {
            Some((d, c)) => (d.to_string(), c.to_string()),
            None => (db.to_string(), ns),
        };
        let mut docs = docs_of(c.array("firstBatch"));
        while id != 0 && docs.len() <= max {
            let mut more = Doc::new().with("getMore", Value::Int64(id)).with("collection", coll.as_str());
            if let Some(b) = batch_size(max) {
                more.set("batchSize", (b as usize).saturating_sub(docs.len()).max(1) as i32);
            }
            let r = self.run_cmd(&db, more)?;
            let c = r.doc("cursor").ok_or("the server's answer has no cursor")?;
            id = c.int("id").unwrap_or(0);
            docs.extend(docs_of(c.array("nextBatch")));
        }
        let cut = docs.len() > max;
        if cut {
            docs.truncate(max);
            if id != 0 {
                self.run_cmd(&db, Doc::new().with("killCursors", coll.as_str()).with("cursors", vec![Value::Int64(id)]))?;
            }
        }
        Ok((docs, cut))
    }

    /// A command's result: its cursor's documents when it opened one, else its reply as a row.
    fn command_result(&mut self, db: &str, cmd: Doc, max: usize) -> Result<(Result1, bool), String> {
        let r = self.run_cmd(db, cmd)?;
        if r.doc("cursor").is_some_and(|c| c.get("firstBatch").is_some()) {
            let (docs, cut) = self.cursor(db, &r, max)?;
            return Ok((grid(&docs), cut));
        }
        Ok((reply_row(r), false))
    }

    fn collection_names(&mut self, db: &str) -> Result<Vec<(String, bool)>, String> {
        let r = self.run_cmd(db, Doc::new().with("listCollections", 1).with("nameOnly", true).with("authorizedCollections", true))?;
        let (docs, _) = self.cursor(db, &r, usize::MAX)?;
        let mut out: Vec<(String, bool)> = docs.iter().filter_map(|d| Some((d.str("name")?.to_string(), d.str("type") == Some("view")))).collect();
        out.sort();
        Ok(out)
    }

    fn statement(&mut self, st: Stmt, max: usize) -> Result<(Result1, bool), String> {
        let db = self.db.clone();
        match st {
            Stmt::ShowDbs => {
                let r = self.run_cmd("admin", Doc::new().with("listDatabases", 1))?;
                let mut dbs = docs_of(r.array("databases"));
                dbs.sort_by(|a, b| a.str("name").cmp(&b.str("name")));
                Ok((grid(&dbs), false))
            }
            Stmt::ShowCollections => Ok((column("name", self.collection_names(&db)?.into_iter().map(|(n, _)| Some(n))), false)),
            Stmt::Use(d) => {
                self.db = d.clone();
                Ok((column("db", [Some(d)]), false))
            }
            Stmt::Command(cmd) => self.command_result(&db, cmd, max),
            Stmt::Admin(cmd) => self.command_result("admin", cmd, max),
            Stmt::Db { method, args } => match method.as_str() {
                "createCollection" => {
                    let Some(Value::String(name)) = args.first() else { return Err("db.createCollection(\"<name>\") expected".into()) };
                    let mut cmd = Doc::new().with("create", name.as_str());
                    for (k, v) in arg_doc(&args, 1, "the options")?.0 {
                        cmd.set(&k, v);
                    }
                    self.command_result(&db, cmd, max)
                }
                "createView" => {
                    let (Some(Value::String(name)), Some(Value::String(on))) = (args.first(), args.get(1)) else { return Err("db.createView(\"<name>\", \"<collection>\", [pipeline]) expected".into()) };
                    let pipeline = args.get(2).cloned().unwrap_or(Value::Array(Vec::new()));
                    self.command_result(&db, Doc::new().with("create", name.as_str()).with("viewOn", on.as_str()).with("pipeline", pipeline), max)
                }
                "getCollectionNames" => Ok((column("name", self.collection_names(&db)?.into_iter().map(|(n, _)| Some(n))), false)),
                "getCollectionInfos" => {
                    let filter = arg_doc(&args, 0, "the filter")?;
                    self.command_result(&db, Doc::new().with("listCollections", 1).with("filter", filter), max)
                }
                "dropDatabase" => self.command_result(&db, Doc::new().with("dropDatabase", 1), max),
                "stats" => self.command_result(&db, Doc::new().with("dbStats", 1), max),
                "serverStatus" => self.command_result("admin", Doc::new().with("serverStatus", 1), max),
                "getName" => Ok((column("db", [Some(db)]), false)),
                "version" => Ok((column("version", [Some(self.server_version.clone())]), false)),
                other => Err(format!("db.{other}(...) is not a method Phai knows (createCollection, getCollectionNames, runCommand, adminCommand, dropDatabase...)")),
            },
            Stmt::Coll { coll, method, args, chain } => {
                let (cmd, then) = build(&coll, &method, &args, &chain, max)?;
                let r = self.run_cmd(&db, cmd)?;
                Ok(match then {
                    Then::Rows => {
                        let (docs, cut) = self.cursor(&db, &r, max)?;
                        (grid(&docs), cut)
                    }
                    Then::Count => {
                        let n = match r.doc("cursor") {
                            Some(_) => self.cursor(&db, &r, 1)?.0.first().and_then(|d| d.int("n")).unwrap_or(0),
                            None => r.int("n").unwrap_or(0),
                        };
                        (column("count", [Some(n.to_string())]), false)
                    }
                    Then::Values(field) => {
                        let values: Vec<Option<String>> = r.array("values").map(|a| a.iter().map(bson::cell).collect()).unwrap_or_default();
                        let cut = values.len() > max;
                        (column(&field, values.into_iter().take(max)), cut)
                    }
                    Then::Affected => (Result1 { affected: r.int("n").unwrap_or(0) as u64, ..Default::default() }, false),
                    Then::Modified => {
                        let upserted = r.array("upserted").map(Vec::len).unwrap_or(0) as u64;
                        (Result1 { affected: r.int("nModified").unwrap_or(0) as u64 + upserted, ..Default::default() }, false)
                    }
                    Then::Value => match r.get("value") {
                        Some(Value::Doc(d)) => (grid(std::slice::from_ref(d)), false),
                        _ => (Result1::default(), false),
                    },
                    Then::Row => (reply_row(r), false),
                })
            }
        }
    }

    /// Runs `text` (mongosh's words: db.<collection>.find({...}), insertOne, updateMany, deleteMany, aggregate, countDocuments, or a command document {...}); every result in order, each with whether rows past `max` were cut.
    pub fn query(&mut self, text: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let mut out = Vec::new();
        for st in shell::statements(text)? {
            out.push(self.statement(st, max)?);
        }
        Ok(out)
    }

    /// One statement with value marks (none), `params` kept apart from it (`None` is NULL).
    pub fn execute(&mut self, text: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        if !params.is_empty() {
            return Err("MongoDB's statements take no values kept apart: write the values in the statement".into());
        }
        Ok(self.query(text, max)?.pop().unwrap_or_default())
    }

    /// The databases the user may see, the server's own left out.
    pub fn databases(&mut self) -> Result<Vec<String>, String> {
        let r = self.run_cmd("admin", Doc::new().with("listDatabases", 1).with("nameOnly", true).with("authorizedDatabases", true))?;
        let mut names: Vec<String> = docs_of(r.array("databases")).iter().filter_map(|d| d.str("name").map(str::to_string)).filter(|n| !matches!(n.as_str(), "admin" | "local" | "config")).collect();
        names.sort();
        Ok(names)
    }

    /// The collections and views of a database: name, and whether it is a view.
    pub fn tables(&mut self, database: &str) -> Result<Vec<(String, bool)>, String> {
        self.collection_names(database)
    }

    /// A collection's fields, as a sample of its documents has them; `_id` is `PRI`. A field's
    /// type is the BSON type seen (`string`, `int`, `objectId`...), `mixed` when it varies; it is
    /// nullable when some documents lack it or hold null there.
    pub fn columns(&mut self, database: &str, table: &str) -> Result<Vec<Column>, String> {
        let r = self.run_cmd(database, Doc::new().with("find", table).with("filter", Doc::new()).with("limit", SAMPLE as i32).with("batchSize", SAMPLE as i32).with("singleBatch", true))?;
        let (docs, _) = self.cursor(database, &r, SAMPLE)?;
        let shape = grid(&docs);
        if shape.columns.is_empty() {
            return Ok(vec![Column { name: "_id".into(), ty: "objectId".into(), nullable: false, key: "PRI".into() }]);
        }
        Ok(shape
            .columns
            .iter()
            .map(|name| {
                let mut types: Vec<&'static str> = Vec::new();
                let mut nullable = false;
                for d in &docs {
                    match d.get(name) {
                        None | Some(Value::Null) | Some(Value::Undefined) => nullable = true,
                        Some(v) => {
                            if !types.contains(&v.type_name()) {
                                types.push(v.type_name());
                            }
                        }
                    }
                }
                let ty = match types.as_slice() {
                    [] => "null",
                    [one] => one,
                    _ => "mixed",
                };
                Column { name: name.clone(), ty: ty.into(), nullable, key: if name == "_id" { "PRI".into() } else { String::new() } }
            })
            .collect())
    }

    /// The first `n` documents of a collection, a field a column, and whether there were more.
    pub fn rows(&mut self, database: &str, table: &str, n: usize) -> Result<(Result1, bool), String> {
        let mut cmd = Doc::new().with("find", table).with("filter", Doc::new()).with("limit", Value::Int64(n as i64 + 1));
        if let Some(b) = batch_size(n) {
            cmd.set("batchSize", b);
        }
        let r = self.run_cmd(database, cmd)?;
        let (docs, cut) = self.cursor(database, &r, n)?;
        let mut g = grid(&docs);
        if g.columns.is_empty() {
            g.columns.push("_id".into());
        }
        Ok((g, cut))
    }

    /// The plan the server chose for `text` (not run): a step a line, with its depth. `text` is
    /// one statement that reads or writes a collection (find, aggregate, countDocuments,
    /// distinct, updateOne..., deleteOne...), explained at `queryPlanner`.
    pub fn plan(&mut self, text: &str) -> Result<Vec<(usize, String)>, String> {
        let mut found = None;
        for st in shell::statements(text)? {
            match st {
                Stmt::Use(d) => self.db = d,
                Stmt::Coll { coll, method, args, chain } => {
                    if found.is_some() {
                        return Err("a plan is of one statement".into());
                    }
                    found = Some(build(&coll, &method, &args, &chain, usize::MAX)?.0);
                }
                _ => return Err("a plan is of a statement on a collection: db.<collection>.find(...), aggregate([...])...".into()),
            }
        }
        let Some(mut cmd) = found else { return Err("no statement to explain".into()) };
        if let Some(Value::Doc(inner)) = cmd.get("explain").cloned() {
            cmd = inner;
        }
        let db = self.db.clone();
        let r = self.run_cmd(&db, Doc::new().with("explain", cmd).with("verbosity", "queryPlanner"))?;
        let lines = plan_lines(&r);
        if lines.is_empty() {
            return Err("the server's explain has no winning plan Phai reads".into());
        }
        Ok(lines)
    }

    /// Starts a transaction on this connection. On a replica set or through mongos it is a
    /// session's transaction: the reads and writes after it go in it, kept by `commit`, undone
    /// by `rollback`. A standalone server has no transactions: there begin, commit and rollback
    /// do nothing, and every write stands as it is made.
    pub fn begin(&mut self) -> Result<(), String> {
        if !self.sessions {
            return Ok(());
        }
        if self.lsid.is_none() {
            let mut id: [u8; 16] = rand::random();
            id[6] = (id[6] & 0x0F) | 0x40;
            id[8] = (id[8] & 0x3F) | 0x80;
            self.lsid = Some(Doc::new().with("id", Value::Binary(4, id.to_vec())));
        }
        self.txn_number += 1;
        self.txn = Some(false);
        Ok(())
    }

    fn end(&mut self, command: &str) -> Result<(), String> {
        let started = self.txn.take() == Some(true);
        let Some(lsid) = self.lsid.clone().filter(|_| started) else { return Ok(()) };
        let cmd = Doc::new().with(command, 1).with("lsid", lsid).with("txnNumber", Value::Int64(self.txn_number)).with("autocommit", false);
        self.run_cmd("admin", cmd).map(|_| ())
    }

    pub fn commit(&mut self) -> Result<(), String> {
        self.end("commitTransaction")
    }

    pub fn rollback(&mut self) -> Result<(), String> {
        match self.end("abortTransaction") {
            // The server ended it already (a write in it failed).
            Err(e) if e.starts_with("251 ") => Ok(()),
            other => other,
        }
    }

    /// Runs `cmd` against the document found by `keys`' `_id`; when nothing is found and the
    /// shown `_id` could also have been a string, against that string.
    fn by_id(&mut self, database: &str, keys: &[(String, String)], cmd: impl Fn(Value) -> Doc) -> Result<u64, String> {
        let (id, alt) = shown_id(keys)?;
        let r = self.run_cmd(database, cmd(id))?;
        let n = r.int("n").unwrap_or(0) as u64;
        if n == 0 {
            if let Some(alt) = alt {
                let r = self.run_cmd(database, cmd(alt))?;
                return Ok(r.int("n").unwrap_or(0) as u64);
            }
        }
        Ok(n)
    }

    /// Changes one value: `column` of the document found by `keys` (its key columns and values).
    /// The value is read as [`typed_value`] does (`None` is null); how many documents matched.
    pub fn update_cell(&mut self, database: &str, table: &str, column: &str, value: Option<&str>, keys: &[(String, String)]) -> Result<u64, String> {
        let v = value.map(typed_value).unwrap_or(Value::Null);
        self.by_id(database, keys, |id| {
            let one = Doc::new().with("q", Doc::new().with("_id", id)).with("u", Doc::new().with("$set", Doc::new().with(column, v.clone()))).with("multi", false);
            Doc::new().with("update", table).with("updates", vec![Value::Doc(one)])
        })
    }

    /// Deletes the document found by `keys`.
    pub fn delete_row(&mut self, database: &str, table: &str, keys: &[(String, String)]) -> Result<u64, String> {
        self.by_id(database, keys, |id| {
            let one = Doc::new().with("q", Doc::new().with("_id", id)).with("limit", 1);
            Doc::new().with("delete", table).with("deletes", vec![Value::Doc(one)])
        })
    }

    /// Adds a document: these columns, these values, read as [`typed_value`] does. A field
    /// without a value (`None`) is left out, as is an empty `_id` (one is made).
    pub fn insert_row(&mut self, database: &str, table: &str, values: &[(String, Option<String>)]) -> Result<u64, String> {
        let mut d = Doc::new();
        for (k, v) in values {
            match v {
                None => {}
                Some(t) if k == "_id" && t.trim().is_empty() => {}
                Some(t) => d.set(k, typed_value(t)),
            }
        }
        let r = self.run_cmd(database, Doc::new().with("insert", table).with("documents", vec![Value::Doc(with_id(d))]))?;
        Ok(r.int("n").unwrap_or(0) as u64)
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        if let Some(lsid) = self.lsid.take() {
            let _ = self.round_trip(&Doc::new().with("endSessions", vec![Value::Doc(lsid)]).with("$db", "admin"));
        }
    }
}

#[cfg(test)]
mod tests;
