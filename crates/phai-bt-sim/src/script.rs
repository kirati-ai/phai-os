//! Scenarios: what a test does, one step a line. The words are split at spaces; "double quotes"
//! keep spaces in one word (`\"` and `\\` inside them). `$NAME` is replaced by a variable
//! (`$KB`, `$MOUSE`, `$SPEAKER`, `$TONE`, `$HCI`, `$SIM`, `$BT`) before the line is split. `#` starts a comment.
//!
//! ```text
//! verbose on|off                 every HCI command in the log, or only the unusual ones
//! keyboard just-works|passkey    how the keyboard pairs (before it pairs)
//! spawn NAME PROGRAM ARGS...     a program in the background, its lines printed as [NAME]
//! stop NAME                      a spawned program stopped (SIGKILL, as a power cut would)
//! exec PROGRAM ARGS...           a program run to its end; fails if it fails
//! sh COMMAND...                  a line of /bin/sh run to its end; fails if it fails
//! controller restart             /dev/vhci closed and opened again: the kernel loses the adapter
//!                                and everything it knew (as at a reboot); the pretend devices
//!                                keep their keys
//! ctl-connect PATH SECONDS       connect to phai-bluetooth's control socket
//! ctl REQUEST...                 one request; fails on "error"
//! ctl-may REQUEST...             one request; "error" is fine
//! ctl-until SECONDS TEXT REQUEST...  the request again every half second until a line of its
//!                                answer contains TEXT
//! wait-event TEXT SECONDS        an event line containing TEXT, since ctl-connect (each line is
//!                                used once; lines before it stay for later waits)
//! input keyboard|mouse SECONDS   the kernel's input device for the device; opened and grabbed
//! type TEXT                      the keyboard types TEXT
//! expect-keys TEXT SECONDS       the input device gave TEXT's keys, in order
//! move DX DY | click             the mouse moves / clicks its left button
//! expect-motion SECONDS          the input device gave relative motion
//! device keyboard|mouse|speaker off|on|forget|call    call: it connects to the host by itself
//! wait-ready keyboard|mouse|speaker SECONDS   the host has the device's channels open / reports on
//! expect-tone HZ SECONDS         the speaker hears a second of a clean tone of HZ, on both sides, nothing lost
//! expect-rest SECONDS            the host lets the speaker rest (AVDTP Suspend)
//! sleep SECONDS
//! echo TEXT...
//! ```

use crate::controller::Kind;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Verbose(bool),
    KeyboardPairing(bool),
    Spawn { name: String, argv: Vec<String> },
    Exec(Vec<String>),
    Stop(String),
    Restart,
    CtlConnect { path: String, secs: f64 },
    Ctl { request: String, may_fail: bool },
    CtlUntil { secs: f64, text: String, request: String },
    WaitEvent { text: String, secs: f64 },
    Input { mouse: bool, secs: f64 },
    Type(String),
    ExpectKeys { text: String, secs: f64 },
    Move { dx: i8, dy: i8 },
    Click,
    ExpectMotion { secs: f64 },
    Device { which: Kind, what: DeviceAction },
    WaitReady { which: Kind, secs: f64 },
    ExpectTone { hz: f64, secs: f64 },
    ExpectRest { secs: f64 },
    Sleep(f64),
    Echo(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAction {
    Off,
    On,
    Forget,
    Call,
}

/// The words of a line: split at spaces, quotes keep spaces.
pub fn words(line: &str) -> Result<Vec<String>, String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    let mut it = line.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if quoted => match it.next() {
                Some(n) => cur.push(n),
                None => return Err("a line ends in \\".into()),
            },
            c if c.is_whitespace() && !quoted => {
                if any {
                    v.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if quoted {
        return Err("a quote is not closed".into());
    }
    if any {
        v.push(cur);
    }
    Ok(v)
}

/// `$NAME` replaced (longest names first, so `$KB` does not eat `$KBX`'s start).
pub fn substitute(line: &str, vars: &HashMap<String, String>) -> String {
    let mut names: Vec<&String> = vars.keys().collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mut out = line.to_string();
    for n in names {
        out = out.replace(&format!("${n}"), &vars[n]);
    }
    out
}

fn secs(w: Option<&String>) -> Result<f64, String> {
    let w = w.ok_or("seconds missing")?;
    let s: f64 = w.parse().map_err(|_| format!("{w}: not a number of seconds"))?;
    if !(0.0..=3600.0).contains(&s) {
        return Err(format!("{w}: seconds out of range"));
    }
    Ok(s)
}

fn which(w: Option<&String>) -> Result<bool, String> {
    match w.map(String::as_str) {
        Some("keyboard") => Ok(false),
        Some("mouse") => Ok(true),
        _ => Err("keyboard or mouse".into()),
    }
}

fn whose(w: Option<&String>) -> Result<Kind, String> {
    match w.map(String::as_str) {
        Some("keyboard") => Ok(Kind::Keyboard),
        Some("mouse") => Ok(Kind::Mouse),
        Some("speaker") => Ok(Kind::Speaker),
        _ => Err("keyboard, mouse or speaker".into()),
    }
}

/// One line (variables already replaced). Ok(None): a blank line or a comment.
pub fn parse_line(line: &str) -> Result<Option<Step>, String> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') {
        return Ok(None);
    }
    let w = words(t)?;
    let rest = |n: usize| w[n..].join(" ");
    let arg = |n: usize| w.get(n);
    let step = match w[0].as_str() {
        "verbose" => Step::Verbose(arg(1).map(String::as_str) == Some("on")),
        "keyboard" => match arg(1).map(String::as_str) {
            Some("passkey") => Step::KeyboardPairing(true),
            Some("just-works") => Step::KeyboardPairing(false),
            _ => return Err("keyboard just-works|passkey".into()),
        },
        "spawn" if w.len() >= 3 => Step::Spawn { name: w[1].clone(), argv: w[2..].to_vec() },
        "exec" if w.len() >= 2 => Step::Exec(w[1..].to_vec()),
        "sh" if w.len() >= 2 => Step::Exec(vec!["/bin/sh".into(), "-c".into(), rest(1)]),
        "stop" if w.len() == 2 => Step::Stop(w[1].clone()),
        "controller" if arg(1).map(String::as_str) == Some("restart") => Step::Restart,
        "ctl-connect" if w.len() == 3 => Step::CtlConnect { path: w[1].clone(), secs: secs(arg(2))? },
        "ctl" if w.len() >= 2 => Step::Ctl { request: rest(1), may_fail: false },
        "ctl-may" if w.len() >= 2 => Step::Ctl { request: rest(1), may_fail: true },
        "ctl-until" if w.len() >= 4 => Step::CtlUntil { secs: secs(arg(1))?, text: w[2].clone(), request: rest(3) },
        "wait-event" if w.len() == 3 => Step::WaitEvent { text: w[1].clone(), secs: secs(arg(2))? },
        "input" if w.len() == 3 => Step::Input { mouse: which(arg(1))?, secs: secs(arg(2))? },
        "type" if w.len() == 2 => Step::Type(w[1].clone()),
        "expect-keys" if w.len() == 3 => Step::ExpectKeys { text: w[1].clone(), secs: secs(arg(2))? },
        "move" if w.len() == 3 => {
            let n = |s: &String| s.parse::<i8>().map_err(|_| format!("{s}: not -128..127"));
            Step::Move { dx: n(&w[1])?, dy: n(&w[2])? }
        }
        "click" => Step::Click,
        "expect-motion" if w.len() == 2 => Step::ExpectMotion { secs: secs(arg(1))? },
        "device" if w.len() == 3 => {
            let what = match w[2].as_str() {
                "off" => DeviceAction::Off,
                "on" => DeviceAction::On,
                "forget" => DeviceAction::Forget,
                "call" => DeviceAction::Call,
                _ => return Err("device keyboard|mouse|speaker off|on|forget|call".into()),
            };
            Step::Device { which: whose(arg(1))?, what }
        }
        "wait-ready" if w.len() == 3 => Step::WaitReady { which: whose(arg(1))?, secs: secs(arg(2))? },
        "expect-tone" if w.len() == 3 => Step::ExpectTone { hz: w[1].parse().map_err(|_| format!("{}: not a number", w[1]))?, secs: secs(arg(2))? },
        "expect-rest" if w.len() == 2 => Step::ExpectRest { secs: secs(arg(1))? },
        "sleep" if w.len() == 2 => Step::Sleep(secs(arg(1))?),
        "echo" => Step::Echo(rest(1)),
        other => return Err(format!("{other}: not a step, or the wrong number of words")),
    };
    Ok(Some(step))
}

/// A whole scenario: its steps with their line numbers, or the first line that is wrong.
pub fn parse(text: &str, vars: &HashMap<String, String>) -> Result<Vec<(usize, Step)>, String> {
    let mut v = Vec::new();
    for (n, line) in text.lines().enumerate() {
        match parse_line(&substitute(line, vars)) {
            Ok(Some(s)) => v.push((n + 1, s)),
            Ok(None) => {}
            Err(e) => return Err(format!("line {}: {e}", n + 1)),
        }
    }
    Ok(v)
}

/// The scenarios built in (`phai-bt-sim run NAME`).
pub const BUILT_IN: &[(&str, &str)] = &[
    ("keyboard", include_str!("../scenarios/keyboard.sim")),
    ("keyboard-passkey", include_str!("../scenarios/keyboard-passkey.sim")),
    ("mouse", include_str!("../scenarios/mouse.sim")),
    ("reboot", include_str!("../scenarios/reboot.sim")),
    ("forgot", include_str!("../scenarios/forgot.sim")),
    ("unplug", include_str!("../scenarios/unplug.sim")),
    ("speaker", include_str!("../scenarios/speaker.sim")),
    ("console", include_str!("../scenarios/console.sim")),
];
