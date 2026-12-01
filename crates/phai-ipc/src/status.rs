//! The data of `status` (docs/ipc.md section 5): a [`Machine`] as JSON and back, so `phaid`
//! writes it and `phai` reads it in one shape.

use phai_json::Value;
use phai_sys::{Machine, Memory, OsRelease};

/// `phaid`'s own part of `status`: its version, process id and resident memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Daemon {
    pub version: String,
    pub pid: u32,
    pub rss_kib: u64,
}

/// A load average to two decimals, as `/proc/loadavg` gives it (an f32 written as is would
/// read 0.029999999329447746).
fn load(x: f32) -> Value {
    Value::Number((f64::from(x) * 100.0).round() / 100.0)
}

/// `status` data for `m`, with `phaid`'s part when it is `phaid` that answers.
pub fn to_value(m: &Machine, daemon: Option<&Daemon>) -> Value {
    let mut members = vec![
        ("hostname", Value::from(m.hostname.as_str())),
        ("os", Value::object([("name", Value::from(m.os.name.as_str())), ("id", Value::from(m.os.id.as_str())), ("version", Value::from(m.os.version.as_str()))])),
        ("uptime_seconds", Value::from(m.uptime_seconds)),
        (
            "memory",
            Value::object([
                ("total_kib", Value::from(m.memory.total_kib)),
                ("available_kib", Value::from(m.memory.available_kib)),
                ("used_kib", Value::from(m.memory.used_kib())),
                ("used_percent", Value::from(u64::from(m.memory.used_percent()))),
            ]),
        ),
        ("load", Value::Array(m.load.iter().map(|x| load(*x)).collect())),
    ];
    if let Some(d) = daemon {
        members.push(("phaid", Value::object([("version", Value::from(d.version.as_str())), ("pid", Value::from(u64::from(d.pid))), ("rss_kib", Value::from(d.rss_kib))])));
    }
    Value::object(members)
}

/// A [`Machine`] (and `phaid`'s part, if there is one) read back from `status` data; `None` when
/// a field is missing or of the wrong type.
pub fn from_value(v: &Value) -> Option<(Machine, Option<Daemon>)> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64);
    let os = v.get("os")?;
    let mem = v.get("memory")?;
    let loads = v.get("load")?.as_array()?;
    if loads.len() != 3 {
        return None;
    }
    let mut load = [0f32; 3];
    for (i, x) in loads.iter().enumerate() {
        load[i] = x.as_f64()? as f32;
    }
    let machine = Machine {
        os: OsRelease { name: s(os, "name")?, id: s(os, "id")?, version: s(os, "version")? },
        hostname: s(v, "hostname")?,
        memory: Memory { total_kib: n(mem, "total_kib")?, available_kib: n(mem, "available_kib")?, in_use_kib: n(mem, "used_kib")? },
        uptime_seconds: n(v, "uptime_seconds")?,
        load,
    };
    let daemon = match v.get("phaid") {
        None => None,
        Some(d) => Some(Daemon { version: s(d, "version")?, pid: u32::try_from(n(d, "pid")?).ok()?, rss_kib: n(d, "rss_kib")? }),
    };
    Some((machine, daemon))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> Machine {
        Machine {
            os: OsRelease { name: "Phai Server 0.1.0".into(), id: "phai".into(), version: "0.1.0".into() },
            hostname: "phai".into(),
            memory: Memory { total_kib: 2_030_000, available_kib: 1_950_000, in_use_kib: 80_000 },
            uptime_seconds: 754,
            load: [0.01, 0.03, 0.0],
        }
    }

    #[test]
    fn status_as_the_spec_shows_it() {
        let d = Daemon { version: "0.1.0".into(), pid: 1234, rss_kib: 1100 };
        let text = to_value(&machine(), Some(&d)).to_json();
        assert_eq!(
            text,
            r#"{"hostname":"phai","os":{"name":"Phai Server 0.1.0","id":"phai","version":"0.1.0"},"uptime_seconds":754,"memory":{"total_kib":2030000,"available_kib":1950000,"used_kib":80000,"used_percent":4},"load":[0.01,0.03,0],"phaid":{"version":"0.1.0","pid":1234,"rss_kib":1100}}"#
        );
        let back = from_value(&phai_json::parse(&text).unwrap()).unwrap();
        assert_eq!(back.0, machine());
        assert_eq!(back.1, Some(d));
    }

    #[test]
    fn without_phaid_and_when_broken() {
        let v = to_value(&machine(), None);
        assert!(v.get("phaid").is_none());
        assert_eq!(from_value(&v).unwrap().1, None);
        assert!(from_value(&phai_json::parse(r#"{"hostname":"x"}"#).unwrap()).is_none());
    }
}
