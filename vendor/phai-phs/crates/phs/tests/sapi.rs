//! phs as PHP's server side (php/sapi.rs, php/serial.rs): `serialize`/`unserialize` and a session
//! file against what php 8.2 wrote (tests/sapi/cases.php -> cases.json), then requests one after
//! another as a site converted from PHP sees them: superglobals, header(), cookies, sessions.

use phs::php::prelude::*;
use phs::php::{rt, sapi, serial, text};

fn dec(x: &Value) -> Value {
    if let Value::Array(a) = x {
        if a.len() == 1 {
            if let Some(h) = a.get(&"__hex".into()) {
                return text::hex2bin(std::slice::from_ref(h));
            }
            if let Some(t) = a.get(&"__float".into()) {
                return Value::Float(t.string().parse().expect("a float"));
            }
        }
        let mut o = Array::new();
        for (k, y) in a.iter() {
            o.set(k.clone(), dec(y));
        }
        return Value::from(o);
    }
    x.clone()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn cases() -> Value {
    let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sapi/cases.json")).expect("cases.json (php82 tests/sapi/cases.php)");
    f::json_decode(&[v(t.as_str()), Value::Bool(true)])
}

#[test]
fn serialize_is_php_s() {
    let c = cases();
    let mut n = 0;
    for case in c.at("serialize").values() {
        let x = dec(&case.at("value"));
        let mine = serial::serialize(std::slice::from_ref(&x)).expect("serialize");
        assert_eq!(hex(&mine.bytes()), case.at("php").string(), "serialize({x:?})");
        // and read back the same
        let back = serial::unserialize(&[mine]);
        assert!(back.same(&x) || (matches!(x, Value::Float(f) if f == 0.0)), "unserialize of {x:?} gave {back:?}");
        n += 1;
    }
    assert_eq!(n, 20);
    for bad in c.at("bad").values() {
        let refused = serial::unserialize(&[bad.at(0)]).same(&Value::Bool(false));
        assert_eq!(refused, bad.at(1).truthy(), "unserialize({:?})", bad.at(0).string());
    }
    // a closure cannot be kept, as PHP says
    assert!(serial::serialize(&[func(|_| NULL)]).is_err());
    // nesting too deep is refused, not a stack overflow
    let deep = format!("{}i:1;{}", "a:1:{i:0;".repeat(100_000), "}".repeat(100_000));
    assert!(serial::unserialize(&[v(deep.as_str())]).same(&Value::Bool(false)));
}

#[test]
fn a_session_php_wrote_is_read_and_written_the_same() {
    let c = cases();
    let s = c.at("session");
    let file = text::hex2bin(&[s.at("file")]).bytes().into_owned();
    let read = serial::session_decode(&file).expect("PHP's session file");
    assert!(Value::from(read.clone()).same(&s.at("values")), "{read:?}");
    assert_eq!(hex(&serial::session_encode(&Value::from(read)).unwrap()), s.at("file").string());
}

fn request(method: &str, target: &str, headers: &[(&str, &str)], body: &[u8]) -> sapi::Incoming {
    let query = target.split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default();
    sapi::Incoming {
        method: method.into(),
        target: target.into(),
        query,
        form: Vec::new(),
        headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        body: body.to_vec(),
        remote: "192.0.2.7".into(),
        https: false,
        script: "/index.php".into(),
        root: "/srv/site/public".into(),
    }
}

fn set_cookie<'a>(o: &'a sapi::Outgoing, name: &str) -> Option<&'a str> {
    o.fields.iter().find(|(n, v)| n == "Set-Cookie" && v.starts_with(&format!("{name}="))).map(|(_, v)| v.as_str())
}

/// The tests that set PHS_DATA run one at a time (it is one for the whole process).
static DATA: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn requests_one_after_another() {
    let _one = DATA.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("phs-sapi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("PHS_DATA", &dir);

    // 1. superglobals, header(), status, a cookie
    sapi::begin(&request("POST", "/erp/x?a=1&b[]=2&b[]=3&t=%E0%B9%84%E0%B8%9C%E0%B9%88", &[("host", "erp.test:8080"), ("content-type", "application/x-www-form-urlencoded"), ("cookie", "lang=th; x=a%20b; lang=en"), ("x-csrf-token", "abc")], b"name=%E0%B9%84%E0%B8%9C%E0%B9%88&list[k]=v"));
    assert_eq!(rt::cell("_GET").at("b").at(1).string(), "3");
    assert_eq!(rt::cell("_GET").at("t").string(), "ไผ่");
    assert_eq!(rt::cell("_POST").at("name").string(), "ไผ่");
    assert_eq!(rt::cell("_POST").at("list").at("k").string(), "v");
    assert_eq!(rt::cell("_REQUEST").at("a").string(), "1");
    assert_eq!(rt::cell("_COOKIE").at("lang").string(), "th", "the first of a name");
    assert_eq!(rt::cell("_COOKIE").at("x").string(), "a b");
    let server = rt::cell("_SERVER");
    for (k, want) in [("REQUEST_METHOD", "POST"), ("REQUEST_URI", "/erp/x?a=1&b[]=2&b[]=3&t=%E0%B9%84%E0%B8%9C%E0%B9%88"), ("SERVER_NAME", "erp.test"), ("SERVER_PORT", "8080"), ("HTTP_X_CSRF_TOKEN", "abc"), ("CONTENT_TYPE", "application/x-www-form-urlencoded"), ("SCRIPT_NAME", "/index.php"), ("REMOTE_ADDR", "192.0.2.7")] {
        assert_eq!(server.at(k).string(), want, "$_SERVER['{k}']");
    }
    assert!(!server.at("HTTPS").truthy());
    assert_eq!(phs::php::file::file_get_contents(&[v("php://input")]).string(), "name=%E0%B9%84%E0%B8%9C%E0%B9%88&list[k]=v");
    sapi::header(&[v("X-One: 1")]);
    sapi::header(&[v("X-One: 2")]);
    sapi::header(&[v("X-Two: a"), Value::Bool(false)]);
    sapi::header(&[v("X-Two: b"), Value::Bool(false)]);
    sapi::header(&[v("Bad: a\r\nInjected: b")]);
    assert_eq!(sapi::http_response_code(&[Value::Int(201)]).int(), 200);
    sapi::header(&[v("Location: /next")]);
    sapi::setcookie(&[v("phai_lang"), v("ไทย"), Value::Int(0), v("/")]);
    rt::echo(&Value::from_bytes(vec![0xff, 0x00, 0x89, b'P']));
    let out = sapi::finish(None);
    assert_eq!(out.status, 201, "a Location after 201 keeps 201, as PHP");
    let fields: Vec<String> = out.fields.iter().map(|(n, v)| format!("{n}: {v}")).collect();
    assert!(fields.contains(&"X-One: 2".into()) && !fields.contains(&"X-One: 1".into()), "{fields:?}");
    assert!(fields.contains(&"X-Two: a".into()) && fields.contains(&"X-Two: b".into()));
    assert!(!fields.iter().any(|f| f.contains("Injected")));
    assert!(fields.contains(&"Set-Cookie: phai_lang=%E0%B9%84%E0%B8%97%E0%B8%A2; path=/".into()), "{fields:?}");
    assert!(fields.contains(&"Content-Type: text/html; charset=UTF-8".into()));
    assert_eq!(out.body, vec![0xff, 0x00, 0x89, b'P'], "every byte echoed");

    // 2. a session: started, a cookie for it, written at the end
    sapi::begin(&request("GET", "/", &[("cookie", "erp=made-up-by-someone-0123456789")], b""));
    sapi::session_name(&[v("erp")]);
    sapi::session_set_cookie_params(&[{
        let mut o = Array::new();
        o.set("path".into(), v("/erp/"));
        o.set("httponly".into(), Value::Bool(true));
        o.set("samesite".into(), v("Lax"));
        Value::from(o)
    }]);
    assert_eq!(sapi::session_status(&[]).int(), 1);
    sapi::session_start(&[]);
    assert_eq!(sapi::session_status(&[]).int(), 2);
    let id = sapi::session_id(&[]).string();
    assert_ne!(id, "made-up-by-someone-0123456789", "an id nobody gave is never used");
    assert_eq!(id.len(), 40);
    rt::cell_path("_SESSION", &[rt::K::Key(v("user_id"))], v("admin")).unwrap();
    rt::cell_path("_SESSION", &[rt::K::Key(v("n"))], Value::Int(1)).unwrap();
    let out = sapi::finish(None);
    let c = set_cookie(&out, "erp").expect("the session's cookie");
    assert_eq!(c, format!("erp={id}; path=/erp/; HttpOnly; SameSite=Lax"));
    let file = dir.join("sessions").join(format!("sess_{id}"));
    assert_eq!(std::fs::read(&file).unwrap(), b"user_id|s:5:\"admin\";n|i:1;");

    // 3. the next request with that cookie reads it; no new cookie
    let cookie = format!("erp={id}");
    sapi::begin(&request("GET", "/", &[("cookie", cookie.as_str())], b""));
    sapi::session_name(&[v("erp")]);
    sapi::session_start(&[]);
    assert_eq!(sapi::session_id(&[]).string(), id);
    assert_eq!(rt::cell("_SESSION").at("user_id").string(), "admin");
    let out = sapi::finish(None);
    assert!(set_cookie(&out, "erp").is_none(), "{:?}", out.fields);

    // 4. signing in again: a new id, the old one gone, the values kept
    sapi::begin(&request("GET", "/", &[("cookie", cookie.as_str())], b""));
    sapi::session_name(&[v("erp")]);
    sapi::session_start(&[]);
    sapi::session_regenerate_id(&[Value::Bool(true)]);
    let new = sapi::session_id(&[]).string();
    assert_ne!(new, id);
    let out = sapi::finish(None);
    assert!(set_cookie(&out, "erp").is_some_and(|c| c.starts_with(&format!("erp={new};"))));
    assert!(!file.exists(), "the old session's file is gone");
    assert_eq!(std::fs::read(dir.join("sessions").join(format!("sess_{new}"))).unwrap(), b"user_id|s:5:\"admin\";n|i:1;");

    // 5. an exception nothing caught goes to the site's handler; with none, a 500
    sapi::begin(&request("GET", "/", &[], b""));
    rt::echo(&v("half a page"));
    let out = sapi::finish(Some(rt::error("RuntimeException", "boom")));
    assert_eq!((out.status, out.body.is_empty()), (500, true));
    sapi::begin(&request("GET", "/", &[], b""));
    sapi::set_exception_handler(&[func(|a| {
        sapi::http_response_code(&[Value::Int(404)]);
        rt::echo(&v(format!("handled: {}", rt::prop(&a[0], "message")).as_str()));
        NULL
    })]);
    let out = sapi::finish(Some(rt::error("RuntimeException", "gone")));
    assert_eq!((out.status, String::from_utf8_lossy(&out.body).into_owned()), (404, "handled: gone".to_string()));
    // exit() is not an error
    sapi::begin(&request("GET", "/", &[], b""));
    rt::echo(&v("bye"));
    let out = sapi::finish(rt::exit(&NULL).err());
    assert_eq!((out.status, out.body), (200, b"bye".to_vec()));

    // 6. a request does not see the last one's ini_set or handler
    sapi::begin(&request("GET", "/", &[], b""));
    text::ini_set(&[v("session.gc_maxlifetime"), v("60")]);
    sapi::begin(&request("GET", "/", &[], b""));
    assert_eq!(text::ini("session.gc_maxlifetime").as_deref(), Some("1440"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_session_is_held_by_one_request_at_a_time() {
    let _one = DATA.lock().unwrap_or_else(|e| e.into_inner());
    // two requests of one visitor at once (a page and its AJAX): the second waits for the first,
    // so neither loses what the other wrote, as PHP's lock on the file keeps it
    let dir = std::env::temp_dir().join(format!("phs-sapi-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sessions")).unwrap();
    let id = "a".repeat(40);
    std::fs::write(dir.join("sessions").join(format!("sess_{id}")), b"n|i:0;").unwrap();
    std::env::set_var("PHS_DATA", &dir);
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let id = id.clone();
            std::thread::spawn(move || {
                let cookie = format!("PHPSESSID={id}");
                sapi::begin(&request("GET", "/", &[("cookie", cookie.as_str())], b""));
                sapi::session_start(&[]);
                let n = rt::cell("_SESSION").at("n").int();
                std::thread::sleep(std::time::Duration::from_millis(20));
                rt::cell_path("_SESSION", &[rt::K::Key(v("n"))], Value::Int(n + 1)).unwrap();
                sapi::finish(None);
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(std::fs::read(dir.join("sessions").join(format!("sess_{id}"))).unwrap(), b"n|i:8;");
    let _ = std::fs::remove_dir_all(&dir);
}
