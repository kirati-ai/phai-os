//! phs's PHP functions (hash.rs, text.rs, file.rs) against PHP 8.2: tests/more/cases.php holds
//! the cases, cases.json what `php82 cases.php` answered; each must come out the same here.

use phs::php::prelude::*;
use phs::php::{hash, rt, text};

fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut a = Array::new();
    for (k, x) in pairs {
        a.set((*k).into(), x.clone());
    }
    Value::from(a)
}

/// As cases.php's enc(): bytes as {"__hex"}, a float as {"__float": var_export}.
fn enc(x: &Value) -> Value {
    match x {
        Value::Bytes(b) => obj(&[("__hex", v(phai_hex(&b.bytes()).as_str()))]),
        Value::Float(f) => obj(&[("__float", v(text::float_repr(*f).as_str()))]),
        Value::Array(a) => {
            let mut o = Array::new();
            for (k, y) in a.iter() {
                o.set(k.clone(), enc(y));
            }
            Value::from(o)
        }
        other => other.clone(),
    }
}

fn phai_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// As cases.php's dec(): {"__hex"} as bytes.
fn dec(x: &Value) -> Value {
    if let Value::Array(a) = x {
        if a.len() == 1 {
            if let Some(h) = a.get(&"__hex".into()) {
                return text::hex2bin(std::slice::from_ref(h));
            }
            if let Some(t) = a.get(&"__float".into()) {
                let t = t.string();
                return Value::Float(match t.as_str() {
                    "NAN" => f64::NAN,
                    "INF" => f64::INFINITY,
                    "-INF" => f64::NEG_INFINITY,
                    t => t.parse().expect("a float"),
                });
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

fn json(x: &Value) -> String {
    f::json_encode(&[x.clone(), v(256 | 1024)]).string()
}

fn cases() -> Value {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/more/cases.json")).expect("cases.json");
    f::json_decode(&[v(text.as_str()), v(true)])
}

#[test]
fn functions_answer_as_php_8_2() {
    let all = cases();
    let mut wrong = Vec::new();
    let mut n = 0;
    for item in all.at("cases").values() {
        n += 1;
        let name = item.at("f").string();
        let mut args: Vec<Value> = dec(&item.at("args")).values().collect();
        let r = match f::by_name(&name) {
            Some(fun) => fun.call(&args),
            None => match rt::own_function(&name) {
                Some(own) => own(&mut args),
                None => panic!("phs has no {name}"),
            },
        };
        let got = match r {
            Ok(x) => enc(&x),
            Err(rt::Throw(e)) => {
                let msg = rt::call(&e, "getMessage", &mut []).unwrap_or_default();
                obj(&[("__throw", v(rt::class_name_of(&e).as_str())), ("message", msg)])
            }
        };
        let want = item.at("r");
        if json(&want) != json(&got) {
            wrong.push(format!("{name}{}\n  PHP: {}\n  phs: {}", json(&item.at("args")), json(&want), json(&got)));
        }
    }
    assert!(n > 200, "the cases were not read ({n})");
    assert!(wrong.is_empty(), "{} of {n} differ from PHP 8.2:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn bcrypt_is_php_s() {
    let all = cases();
    for c in all.at("bcrypt").values() {
        let pw = c.at(0).string();
        let want = c.at(3).string();
        assert!(hash::password_verify(&[v(pw.as_str()), v(want.as_str())]).truthy(), "{pw:?} {want}");
        // bcrypt reads 72 bytes: past them a password is the same password (as PHP's)
        let longer = hash::password_verify(&[v(format!("{pw}x").as_str()), v(want.as_str())]).truthy();
        assert_eq!(longer, pw.len() >= 72, "{pw:?}");
    }
    // what PHP's password_hash made, password_verify here takes; and the other way round
    for c in all.at("made").values() {
        assert!(hash::password_verify(&[c.at(0), c.at(1)]).truthy(), "{:?}", c.at(1));
        assert!(!hash::password_verify(&[v("wrong"), c.at(1)]).truthy());
    }
    let mine = hash::password_hash(&[v("ภาษาไผ่"), NULL]).unwrap().string();
    assert!(mine.starts_with("$2y$10$") && mine.len() == 60, "{mine}");
    assert!(hash::password_verify(&[v("ภาษาไผ่"), v(mine.as_str())]).truthy());
    assert!(!hash::password_needs_rehash(&[v(mine.as_str()), NULL]).truthy());
    assert!(hash::password_needs_rehash(&[v(mine.as_str()), NULL, obj(&[("cost", v(12))])]).truthy());
}

#[test]
fn random_is_random() {
    let a = hash::random_bytes(&[v(32)]).unwrap();
    let b = hash::random_bytes(&[v(32)]).unwrap();
    assert_eq!(f::strlen(std::slice::from_ref(&a)).int(), 32);
    assert!(!a.same(&b));
    assert!(hash::random_bytes(&[v(0)]).is_err());
    for _ in 0..1000 {
        let n = hash::random_int(&[v(-3), v(3)]).unwrap().int();
        assert!((-3..=3).contains(&n));
    }
    assert_eq!(hash::random_int(&[v(i64::MIN), v(i64::MAX)]).map(|_| ()).ok(), Some(()));
    assert!(hash::random_int(&[v(2), v(1)]).is_err());
}

#[test]
fn strings_of_bytes_stay_bytes() {
    // binary through concatenation, substr, strlen, ord, bin2hex: no byte lost
    let r = hash::random_bytes(&[v(64)]).unwrap();
    let joined = f::cat(&[v("x"), r.clone(), v("y")]);
    assert_eq!(f::strlen(std::slice::from_ref(&joined)).int(), 66);
    let back = f::substr(&[joined.clone(), v(1), v(64)]);
    assert!(back.same(&r), "{back:?}");
    assert_eq!(text::bin2hex(&[back]).string(), text::bin2hex(std::slice::from_ref(&r)).string());
    let packed = text::pack(&[v("N"), v(0xFFFE_FDFCu32 as i64)]).unwrap();
    assert_eq!(text::ord(std::slice::from_ref(&packed)).int(), 0xFF);
    assert!(packed.concat(&v("!")).bytes().ends_with(b"\xfc!"));
}

#[test]
fn files_in_the_site_folder() {
    let dir = std::env::temp_dir().join(format!("phs-file-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let d = dir.to_string_lossy().replace('\\', "/");
    use phs::php::file as fl;
    assert!(fl::mkdir(&[v(format!("{d}/a/b").as_str()), v(0o775), v(true)]).truthy());
    assert!(!fl::mkdir(&[v(format!("{d}/a/b").as_str())]).truthy(), "made twice");
    assert!(fl::is_dir(&[v(format!("{d}/a/b").as_str())]).truthy());
    let bin = hash::random_bytes(&[v(1000)]).unwrap();
    let p = format!("{d}/a/b/x.bin");
    assert_eq!(fl::file_put_contents(&[v(p.as_str()), bin.clone(), v(2)]).int(), 1000);
    assert!(fl::file_get_contents(&[v(p.as_str())]).same(&bin));
    assert_eq!(fl::file_put_contents(&[v(p.as_str()), v("tail"), v(8)]).int(), 4);
    assert_eq!(fl::filesize(&[v(p.as_str())]).int(), 1004);
    assert_eq!(fl::file_get_contents(&[v(p.as_str()), v(false), NULL, v(-4)]).string(), "tail");
    std::fs::write(dir.join("a/logo.png"), b"p").unwrap();
    std::fs::write(dir.join("a/logo.svg"), b"s").unwrap();
    std::fs::write(dir.join("a/other.png"), b"o").unwrap();
    let g = fl::glob(&[v(format!("{d}/a/logo.*").as_str())]);
    assert_eq!(g.values().map(|x| x.string()).collect::<Vec<_>>(), vec![format!("{d}/a/logo.png"), format!("{d}/a/logo.svg")]);
    let g = fl::glob(&[v(format!("{d}/*/*.png").as_str())]);
    assert_eq!(g.values().count(), 2, "{g:?}");
    assert!(fl::is_file(&[v(p.as_str())]).truthy());
    assert!(fl::unlink(&[v(p.as_str())]).truthy());
    assert!(!fl::is_file(&[v(p.as_str())]).truthy());
    assert!(!fl::file_get_contents(&[v(p.as_str())]).truthy());
    let t = fl::tempnam(&[v(d.as_str()), v("etax")]).string();
    assert!(t.contains("etax") && std::path::Path::new(&t).is_file(), "{t}");
    assert_eq!(fl::basename(&[v("/a/b/c.txt"), v(".txt")]).string(), "c");
    assert_eq!(fl::dirname(&[v("/a/b/c.txt"), v(2)]).string(), "/a");
    assert_eq!(fl::dirname(&[v("c.txt")]).string(), ".");
    assert_eq!(fl::pathinfo(&[v("/x/logo.tar.gz"), v(4)]).string(), "gz");
    let _ = std::fs::remove_dir_all(&dir);
}

