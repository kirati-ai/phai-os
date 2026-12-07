//! `phai office` and `phai join`: phai-link's office through `phaid` (docs/link.md).

use phai_json::Value;
use std::process::ExitCode;

fn text<'a>(v: &'a Value, name: &str) -> &'a str {
    v.get(name).and_then(Value::as_str).unwrap_or("")
}

fn num(v: &Value, name: &str) -> u64 {
    v.get(name).and_then(Value::as_u64).unwrap_or(0)
}

/// `YYYY-MM-DD` (UTC) of seconds since 1970 (the civil calendar from days, as in
/// Hinnant's days_from_civil, run backwards).
fn date(secs: u64) -> String {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The lines `phai` prints for a command's answer; English, or Thai with `--th`.
pub fn lines(cmd: &str, v: &Value, thai: bool) -> Vec<String> {
    match cmd {
        "office-pin" if v.get("pin") == Some(&Value::Null) => vec![if thai { "ปิด PIN แล้ว".into() } else { "PIN cancelled".into() }],
        "office-pin" => {
            let (m, s) = (num(v, "seconds") / 60, num(v, "seconds") % 60);
            let mut out = if thai {
                vec![format!("PIN เข้าร่วมออฟฟิศ: {}", text(v, "pin")), format!("ใช้ได้อีก {m} นาที {s} วินาที, เข้าร่วมที่ {} พอร์ต {}", text(v, "server"), num(v, "port"))]
            } else {
                vec![format!("Office PIN: {}", text(v, "pin")), format!("good for {m} min {s} s; join {} on port {}", text(v, "server"), num(v, "port"))]
            };
            let wrong = num(v, "wrong");
            if wrong > 0 {
                out.push(if thai { format!("ผิดไปแล้ว {wrong} ครั้ง (ครบ 3 ครั้ง PIN ใช้ไม่ได้)") } else { format!("{wrong} wrong tries (3 void it)") });
            }
            out
        }
        "office-machines" => {
            let list = v.get("machines").and_then(Value::as_array).unwrap_or(&[]);
            let key = text(v, "key");
            let mut out = vec![if thai {
                format!("ออฟฟิศ {} (กุญแจ {}…): {} เครื่อง", text(v, "server"), &key[..key.len().min(16)], list.len())
            } else {
                format!("Office {} (key {}...): {} machine(s)", text(v, "server"), &key[..key.len().min(16)], list.len())
            }];
            for m in list {
                let k = text(m, "key");
                out.push(format!("  {:<24} {}  {}", text(m, "name"), &k[..k.len().min(16)], date(num(m, "joined"))));
            }
            out
        }
        "office-remove" => vec![match (v.get("removed").and_then(Value::as_bool) == Some(true), thai) {
            (true, true) => "นำเครื่องออกแล้ว: ต้องเข้าร่วมด้วย PIN ใหม่".into(),
            (true, false) => "removed: it must join with a new PIN".into(),
            (false, true) => "ไม่มีเครื่องชื่อนี้".into(),
            (false, false) => "no machine of that name".into(),
        }],
        "office-join" => {
            let mut out = if thai {
                vec![format!("เข้าร่วมออฟฟิศ {} แล้ว ในชื่อ {}", text(v, "server"), text(v, "name"))]
            } else {
                vec![format!("joined the office {} as {}", text(v, "server"), text(v, "name"))]
            };
            if let Some(r) = v.get("replaced").and_then(Value::as_str) {
                out.push(if thai { format!("(แทนออฟฟิศเดิม {r})") } else { format!("(in place of the office {r})") });
            }
            out
        }
        _ => vec![v.to_json()],
    }
}

/// A refusal from phaid as the person reads it: `refused (CODE): ...` in Thai with `--th`.
pub fn refusal(message: &str, thai: bool) -> String {
    let code = message.split_once("refused (").and_then(|(_, r)| r.split_once(')')).map(|(c, _)| c);
    match code.and_then(phai_link::office::Refusal::from_code) {
        Some(r) if thai => format!("ไม่ได้: {}", r.thai()),
        _ => message.to_string(),
    }
}

/// Asks `phaid` and prints the answer.
#[cfg(unix)]
pub fn call(cmd: &str, args: Vec<(String, Value)>, thai: bool, json: bool) -> ExitCode {
    match phai_ipc::call_with(cmd, args, Some(std::time::Duration::from_secs(30))) {
        Ok(v) if json => {
            println!("{}", v.to_json());
            ExitCode::SUCCESS
        }
        Ok(v) => {
            for l in lines(cmd, &v, thai) {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("phai: {}", refusal(&e.to_string(), thai));
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
pub fn call(_cmd: &str, _args: Vec<(String, Value)>, _thai: bool, _json: bool) -> ExitCode {
    eprintln!("phai: phaid runs on Linux");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_as_lines() {
        let pin = phai_json::parse(r#"{"pin":"042913","seconds":545,"wrong":1,"server":"phai","port":7419}"#).unwrap();
        assert_eq!(lines("office-pin", &pin, false), ["Office PIN: 042913", "good for 9 min 5 s; join phai on port 7419", "1 wrong tries (3 void it)"]);
        assert_eq!(lines("office-pin", &pin, true)[0], "PIN เข้าร่วมออฟฟิศ: 042913");
        let m = phai_json::parse(r#"{"server":"phai","key":"00112233445566778899","machines":[{"name":"desk-1","key":"aabbccddeeff00112233","joined":0}]}"#).unwrap();
        let l = lines("office-machines", &m, false);
        assert_eq!(l[0], "Office phai (key 0011223344556677...): 1 machine(s)");
        assert!(l[1].contains("desk-1") && l[1].contains("aabbccddeeff0011") && l[1].contains("1970-01-01"), "{}", l[1]);
        let j = phai_json::parse(r#"{"server":"phai","name":"desk-2","replaced":"old"}"#).unwrap();
        assert_eq!(refusal("phaid: failed: refused (wrong-pin): the PIN is wrong", true), "ไม่ได้: PIN ไม่ถูกต้อง");
        assert_eq!(refusal("phaid: failed: refused (wrong-pin): the PIN is wrong", false), "phaid: failed: refused (wrong-pin): the PIN is wrong");
        assert_eq!(refusal("no socket", true), "no socket");
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_796_601_600), "2026-12-07");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(lines("office-join", &j, false), ["joined the office phai as desk-2", "(in place of the office old)"]);
    }
}
