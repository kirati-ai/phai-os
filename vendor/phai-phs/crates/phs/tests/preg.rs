//! phs's preg_* against PHP 8.2: tests/preg/cases.php holds the cases (Phai ERP's own patterns among
//! them), and cases.json what `php82 cases.php` answered; each must come out the same here.

use phs::php::preg;
use phs::php::prelude::*;

fn json(v: &Value) -> String {
    f::json_encode(&[v.clone(), Value::Int(256 | 1024)]).string()
}

#[test]
fn preg_answers_as_php_8_2() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/preg/cases.json")).expect("cases.json");
    let all = f::json_decode(&[v(text.as_str()), v(true)]);
    let mut wrong = Vec::new();
    let mut n = 0;
    for item in all.values() {
        n += 1;
        let case = item.at("case");
        let c: Vec<Value> = case.values().collect();
        let fname = c[0].string();
        let arg = |i: usize| c.get(i).cloned().unwrap_or_default();
        let mut m = NULL;
        let mut count = NULL;
        let r = match fname.as_str() {
            "match" | "all" => {
                let flags = if c.len() > 3 { arg(3) } else if fname == "all" { v(1) } else { v(0) };
                let mut a = [arg(1), arg(2), NULL, flags, if c.len() > 4 { arg(4) } else { v(0) }];
                let r = if fname == "match" { preg::preg_match(&mut a) } else { preg::preg_match_all(&mut a) }.unwrap();
                m = a[2].clone();
                r
            }
            "replace" => {
                let mut a = [arg(1), arg(2), arg(3), if c.len() > 4 { arg(4) } else { v(-1) }, NULL];
                let r = preg::preg_replace(&mut a).unwrap();
                count = a[4].clone();
                r
            }
            "callback" => {
                let cb = func(|x| f::cat(&[v("<"), f::json_encode(&[x[0].clone(), v(256)]), v(">")]));
                let mut a = [arg(1), cb, arg(2), v(-1), NULL];
                let r = preg::preg_replace_callback(&mut a).unwrap();
                count = a[4].clone();
                r
            }
            "split" => preg::preg_split(&mut [arg(1), arg(2), if c.len() > 3 { arg(3) } else { v(-1) }, if c.len() > 4 { arg(4) } else { v(0) }]).unwrap(),
            "quote" => preg::preg_quote(&mut [arg(1), arg(2)]).unwrap(),
            "grep" => preg::preg_grep(&mut [arg(1), arg(2)]).unwrap(),
            other => panic!("{other}"),
        };
        let want = (json(&item.at("r")), json(&item.at("m")), json(&item.at("n")));
        let got = (json(&r), json(&m), json(&count));
        if want != got {
            wrong.push(format!("{}\n  PHP:  {} {} {}\n  phs:  {} {} {}", json(&case), want.0, want.1, want.2, got.0, got.1, got.2));
        }
    }
    assert!(n > 100, "the cases were not read ({n})");
    assert!(wrong.is_empty(), "{} of {n} differ from PHP 8.2:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_pattern_that_would_run_forever_stops() {
    // (a+)+$ on 40 a's and a b: PHP gives false (backtrack limit); so must this, and soon
    let started = std::time::Instant::now();
    let s = format!("{}b", "a".repeat(40));
    let r = preg::preg_match(&mut [v("/^(a+)+$/"), v(s.as_str())]).unwrap();
    assert!(r.same(&v(false)), "{r:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
    // a long text does not use up the stack: a lazy .*? over 5 MB
    let big = format!("trailer <<{}>> end", "x".repeat(5_000_000));
    let r = preg::preg_match(&mut [v("/trailer\\s*<<(.*?)>>\\s*end$/s"), v(big.as_str())]).unwrap();
    assert!(r.same(&v(1)), "{r:?}");
}
