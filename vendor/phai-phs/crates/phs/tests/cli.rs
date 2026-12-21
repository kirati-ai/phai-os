//! A site's command-line script run as `php bin/tool a b` runs it (php/sapi.rs `cli`): `$argv`,
//! `$argc`, `$_SERVER['argv']`, `PHP_SAPI` `cli`, the status `exit()` gives, 255 for an exception
//! nothing caught. The script here stands for what phs convert writes from a `#!/usr/bin/env php` file.

use phs::php::prelude::*;
use phs::php::{include, rt, sapi};

/// `bin/tool`: exits with argc * 10 + how many of its checks held.
fn tool(_: &Ctx, a: &mut [Value]) -> R {
    let scope = a[0].clone();
    let argv = scope.at(Key::from("argv"));
    let argc = scope.at(Key::from("argc")).int();
    let server = rt::cell("_SERVER");
    let mut held = 0;
    held += (argv.at(Key::Int(0)).string() == "bin/tool") as i64;
    held += (argv.at(Key::Int(1)).string() == "a" && argv.at(Key::Int(2)).string() == "ไผ่") as i64;
    held += (server.at(Key::from("argc")).int() == argc && server.at(Key::from("SCRIPT_NAME")).string() == "bin/tool") as i64;
    held += (rt::gconst("PHP_SAPI")?.string() == "cli") as i64;
    rt::exit(&Value::Int(argc * 10 + held))
}

/// `bin/boom`: throws.
fn boom(_: &Ctx, _: &mut [Value]) -> R {
    rt::echo(&Value::from("before\n"));
    Err(rt::error("RuntimeException", "no"))
}

/// `bin/quiet`: ends without exit.
fn quiet(_: &Ctx, _: &mut [Value]) -> R {
    Ok(NULL)
}

static FILES: &[(&str, rt::Method)] = &[("bin/tool", tool), ("bin/boom", boom), ("bin/quiet", quiet)];

#[test]
fn a_script_runs_as_php_cli_runs_it() {
    assert_eq!(sapi::sapi_name(), "fpm-fcgi", "the web's name until a script runs");
    include::register_files(FILES);
    assert_eq!(sapi::cli("bin/tool", &["a".into(), "ไผ่".into()]), 34, "argc 3, all four checks");
    assert_eq!(sapi::cli("bin/boom", &[]), 255);
    assert_eq!(sapi::cli("bin/quiet", &[]), 0);
    assert_eq!(sapi::cli("bin/tool", &[]), 13, "a status does not linger from the run before");
    assert_eq!(sapi::cli("bin/none", &[]), 255, "a script that is not there");
}
