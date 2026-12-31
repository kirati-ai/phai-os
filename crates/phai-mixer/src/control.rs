//! The control way, in `wpctl`'s place: `$XDG_RUNTIME_DIR/phai-mixer`, one JSON object a line each way.
//!
//! ```text
//! {"do":"state"}                                    everything, as below
//! {"do":"volume","to":40}                           the output in use, in percent of the slider ("output":NAME, "stream":N)
//! {"do":"mute","on":true}                           the same
//! {"do":"output","name":"phai.card1.dev3"}          where sound goes from now on
//! {"do":"move","stream":7,"output":NAME}            one program's sound elsewhere (no "output": back with the rest)
//! {"do":"listen","id":9,"allow":true}               a program may hear the microphone, or not: root only
//! {"do":"watch"}                                    the state again after each change, one line each
//! ```
//!
//! The answer is `{"ok":true}`, `{"ok":false,"why":...}`, or the state. phai-display uses [`Want`], [`State`] and (on Linux) [`Client`].

use phai_json::Value;

/// A line longer than this is no request.
pub const LINE: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum Want {
    State,
    Watch,
    Volume { percent: u32, of: Of },
    Mute { on: bool, of: Of },
    Output(String),
    Move { stream: u32, output: Option<String> },
    Listen { id: u32, allow: bool },
}

/// Whose volume.
#[derive(Debug, Clone, PartialEq)]
pub enum Of {
    /// The output in use.
    InUse,
    Output(String),
    Stream(u32),
}

fn number(v: &Value, k: &str) -> Option<u32> {
    v.get(k)?.as_u64().and_then(|n| u32::try_from(n).ok())
}
fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k)?.as_str().map(String::from)
}

impl Of {
    fn read(v: &Value) -> Option<Of> {
        match (v.get("output"), v.get("stream")) {
            (None, None) => Some(Of::InUse),
            (Some(_), None) => text(v, "output").map(Of::Output),
            (None, Some(_)) => number(v, "stream").map(Of::Stream),
            _ => None,
        }
    }
    fn put(&self, m: &mut Vec<(&'static str, Value)>) {
        match self {
            Of::InUse => {}
            Of::Output(n) => m.push(("output", Value::String(n.clone()))),
            Of::Stream(n) => m.push(("stream", Value::Number(*n as f64))),
        }
    }
}

impl Want {
    pub fn parse(line: &str) -> Option<Want> {
        let v = phai_json::parse(line).ok()?;
        Some(match v.get("do")?.as_str()? {
            "state" => Want::State,
            "watch" => Want::Watch,
            "volume" => Want::Volume { percent: number(&v, "to")?, of: Of::read(&v)? },
            "mute" => Want::Mute { on: v.get("on")?.as_bool()?, of: Of::read(&v)? },
            "output" => Want::Output(text(&v, "name")?),
            "move" => Want::Move {
                stream: number(&v, "stream")?,
                output: match v.get("output") {
                    None | Some(Value::Null) => None,
                    Some(o) => Some(o.as_str()?.into()),
                },
            },
            "listen" => Want::Listen { id: number(&v, "id")?, allow: v.get("allow")?.as_bool()? },
            _ => return None,
        })
    }

    pub fn line(&self) -> String {
        let word = |s: &str| Value::String(s.into());
        let n = |n: u32| Value::Number(n as f64);
        let mut m = Vec::new();
        match self {
            Want::State => m.push(("do", word("state"))),
            Want::Watch => m.push(("do", word("watch"))),
            Want::Volume { percent, of } => {
                m.extend([("do", word("volume")), ("to", n(*percent))]);
                of.put(&mut m);
            }
            Want::Mute { on, of } => {
                m.extend([("do", word("mute")), ("on", Value::Bool(*on))]);
                of.put(&mut m);
            }
            Want::Output(o) => m.extend([("do", word("output")), ("name", word(o))]),
            Want::Move { stream, output } => {
                m.extend([("do", word("move")), ("stream", n(*stream))]);
                if let Some(o) = output {
                    m.push(("output", word(o)));
                }
            }
            Want::Listen { id, allow } => m.extend([("do", word("listen")), ("id", n(*id)), ("allow", Value::Bool(*allow))]),
        }
        Value::object(m).to_json() + "\n"
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
    pub name: String,
    /// Its name for people.
    pub words: String,
    /// Percent of the slider.
    pub volume: u32,
    pub muted: bool,
    /// Sound goes here.
    pub in_use: bool,
    /// Something plays on it now.
    pub playing: bool,
    /// How often its sound was broken since it was opened.
    pub gaps: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stream {
    pub id: u32,
    pub program: String,
    pub words: String,
    pub output: String,
    pub volume: u32,
    pub muted: bool,
    pub held: bool,
}

/// A program that hears, or asks to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listener {
    pub id: u32,
    pub program: String,
    /// The program's file, as the kernel knows it: what an answer is about.
    pub file: String,
    pub input: String,
    /// `None`: nobody has answered yet, and it hears silence.
    pub allowed: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub outputs: Vec<Output>,
    pub streams: Vec<Stream>,
    pub listeners: Vec<Listener>,
}

impl State {
    /// The output in use: its volume in percent and whether it is muted, as the menu bar shows them.
    pub fn volume(&self) -> Option<(u8, bool)> {
        self.outputs.iter().find(|o| o.in_use).map(|o| (o.volume.min(255) as u8, o.muted))
    }

    pub fn line(&self) -> String {
        let s = |s: &str| Value::String(s.into());
        let n = |n: u32| Value::Number(n as f64);
        let b = Value::Bool;
        let outputs = self.outputs.iter().map(|o| Value::object([("name", s(&o.name)), ("words", s(&o.words)), ("volume", n(o.volume)), ("muted", b(o.muted)), ("in_use", b(o.in_use)), ("playing", b(o.playing)), ("gaps", n(o.gaps))]));
        let streams = self.streams.iter().map(|x| Value::object([("id", n(x.id)), ("program", s(&x.program)), ("words", s(&x.words)), ("output", s(&x.output)), ("volume", n(x.volume)), ("muted", b(x.muted)), ("held", b(x.held))]));
        let listeners = self.listeners.iter().map(|x| Value::object([("id", n(x.id)), ("program", s(&x.program)), ("file", s(&x.file)), ("input", s(&x.input)), ("allowed", x.allowed.map_or(Value::Null, b))]));
        Value::object([("ok", b(true)), ("outputs", Value::Array(outputs.collect())), ("streams", Value::Array(streams.collect())), ("listeners", Value::Array(listeners.collect()))]).to_json() + "\n"
    }

    pub fn parse(line: &str) -> Option<State> {
        let v = phai_json::parse(line.trim()).ok()?;
        let list = |k: &str| v.get(k).and_then(|l| l.as_array()).map(|l| l.to_vec());
        let yes = |v: &Value, k: &str| v.get(k)?.as_bool();
        Some(State {
            outputs: list("outputs")?.iter().map(|o| Some(Output { name: text(o, "name")?, words: text(o, "words")?, volume: number(o, "volume")?, muted: yes(o, "muted")?, in_use: yes(o, "in_use")?, playing: yes(o, "playing")?, gaps: number(o, "gaps")? })).collect::<Option<_>>()?,
            streams: list("streams")?.iter().map(|x| Some(Stream { id: number(x, "id")?, program: text(x, "program")?, words: text(x, "words")?, output: text(x, "output")?, volume: number(x, "volume")?, muted: yes(x, "muted")?, held: yes(x, "held")? })).collect::<Option<_>>()?,
            listeners: list("listeners")?.iter().map(|x| Some(Listener { id: number(x, "id")?, program: text(x, "program")?, file: text(x, "file")?, input: text(x, "input")?, allowed: yes(x, "allowed") })).collect::<Option<_>>()?,
        })
    }
}

/// `{"ok":true}`, or why not.
pub fn answer(r: Result<(), &str>) -> String {
    match r {
        Ok(()) => "{\"ok\":true}\n".into(),
        Err(w) => Value::object([("ok", Value::Bool(false)), ("why", Value::String(w.into()))]).to_json() + "\n",
    }
}

/// The asking side, for a program of the person's or phai-display.
#[cfg(target_os = "linux")]
pub struct Client {
    s: std::io::BufReader<std::os::unix::net::UnixStream>,
}

#[cfg(target_os = "linux")]
impl Client {
    /// The mixer of the session whose runtime folder is `run`; no answer is waited for longer than `at_most`.
    pub fn open(run: &std::path::Path, at_most: std::time::Duration) -> std::io::Result<Client> {
        let s = std::os::unix::net::UnixStream::connect(run.join("phai-mixer"))?;
        s.set_read_timeout(Some(at_most))?;
        s.set_write_timeout(Some(at_most))?;
        Ok(Client { s: std::io::BufReader::new(s) })
    }

    /// The next line (after [`Want::Watch`]: the state after a change).
    pub fn next(&mut self) -> std::io::Result<String> {
        use std::io::{BufRead, Read};
        let mut l = String::new();
        if (&mut self.s).take(1 << 20).read_line(&mut l)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        Ok(l)
    }

    pub fn ask(&mut self, w: &Want) -> Result<String, String> {
        use std::io::Write;
        self.s.get_mut().write_all(w.line().as_bytes()).map_err(|e| e.to_string())?;
        let l = self.next().map_err(|e| e.to_string())?;
        let v = phai_json::parse(l.trim()).map_err(|e| e.to_string())?;
        match v.get("ok").and_then(Value::as_bool) {
            Some(true) => Ok(l),
            _ => Err(text(&v, "why").unwrap_or_else(|| "no answer".into())),
        }
    }

    pub fn state(&mut self) -> Result<State, String> {
        State::parse(&self.ask(&Want::State)?).ok_or_else(|| "no state in the answer".into())
    }

    /// Every later change comes as a line: wait for this to be readable, then [`Client::next`].
    pub fn fd(&self) -> std::os::fd::RawFd {
        use std::os::fd::AsRawFd;
        self.s.get_ref().as_raw_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wants_written_and_read() {
        for w in [
            Want::State,
            Want::Watch,
            Want::Volume { percent: 40, of: Of::InUse },
            Want::Volume { percent: 40, of: Of::Output("ลำโพง \"1\"".into()) },
            Want::Mute { on: true, of: Of::Stream(7) },
            Want::Output("a".into()),
            Want::Move { stream: 1, output: None },
            Want::Move { stream: 1, output: Some("b".into()) },
            Want::Listen { id: 3, allow: false },
        ] {
            assert_eq!(Want::parse(&w.line()), Some(w));
        }
        for bad in ["", "{}", "[]", r#"{"do":"volume"}"#, r#"{"do":"volume","to":-1}"#, r#"{"do":"volume","to":4294967296}"#, r#"{"do":"mute","on":1}"#, r#"{"do":"mute","on":true,"output":"a","stream":1}"#, r#"{"do":"exit"}"#, r#"{"do":"move","stream":1,"output":5}"#] {
            assert_eq!(Want::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_state_written_and_read() {
        let s = State {
            outputs: vec![Output { name: "phai.card0.dev0".into(), words: "ลำโพง (HDA)".into(), volume: 40, muted: true, in_use: true, playing: false, gaps: 2 }],
            streams: vec![Stream { id: 7, program: "mpv".into(), words: "x\ny".into(), output: "phai.card0.dev0".into(), volume: 100, muted: false, held: true }],
            listeners: vec![Listener { id: 9, program: "a".into(), file: "/usr/bin/a".into(), input: "mic".into(), allowed: None }, Listener { allowed: Some(false), ..Default::default() }],
        };
        assert_eq!(s.line().matches('\n').count(), 1);
        assert_eq!(State::parse(&s.line()), Some(s.clone()));
        assert_eq!((s.volume(), State::default().volume()), (Some((40, true)), None));
        assert_eq!(answer(Err("no \"x\"")), "{\"ok\":false,\"why\":\"no \\\"x\\\"\"}\n");
    }
}
