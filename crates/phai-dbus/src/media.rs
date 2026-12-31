//! What plays, and the keys for it (play, next, back, stop: a keyboard's own, a laptop's Fn+F4 to F6), by the MPRIS D-Bus Interface
//! Specification 2.2 (specifications.freedesktop.org/mpris-spec): a player asks the person's bus for a name that begins with
//! `org.mpris.MediaPlayer2.` and answers at `/org/mpris/MediaPlayer2`, as browsers and other players do too; who holds the keys
//! looks which of them plays and tells that one.
//!
//! [`answer`] is the player's whole side as bytes in, bytes out, for tests; [`Player`] runs it on a thread; [`press`] is the keys'.

use crate::message::{Message, ERROR, METHOD_CALL, METHOD_RETURN, NO_REPLY_EXPECTED, SIGNAL};
use crate::Value;

pub const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// What a key, or another program, asks of a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
}

impl Press {
    pub fn method(self) -> &'static str {
        match self {
            Press::PlayPause => "PlayPause",
            Press::Play => "Play",
            Press::Pause => "Pause",
            Press::Stop => "Stop",
            Press::Next => "Next",
            Press::Previous => "Previous",
        }
    }

    fn of(method: &str) -> Option<Press> {
        [Press::PlayPause, Press::Play, Press::Pause, Press::Stop, Press::Next, Press::Previous].into_iter().find(|p| p.method() == method)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl Status {
    fn word(self) -> &'static str {
        match self {
            Status::Playing => "Playing",
            Status::Paused => "Paused",
            Status::Stopped => "Stopped",
        }
    }
}

/// How a player stands, as it tells it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct State {
    pub status: Status,
    pub title: String,
    pub artist: String,
    /// There is a next one and one before.
    pub next: bool,
    pub previous: bool,
}

fn list(l: &[&str]) -> Value {
    Value::Array("s".into(), l.iter().map(|s| Value::str(s)).collect())
}

/// The properties of an interface, in the specification's own order; None: no interface of ours.
fn properties(interface: &str, called: &str, s: &State) -> Option<Vec<(&'static str, Value)>> {
    Some(match interface {
        ROOT => vec![
            ("CanQuit", Value::Bool(false)),
            ("CanRaise", Value::Bool(false)),
            ("HasTrackList", Value::Bool(false)),
            ("Identity", Value::str(called)),
            ("SupportedUriSchemes", list(&[])),
            ("SupportedMimeTypes", list(&[])),
        ],
        PLAYER => vec![
            ("PlaybackStatus", Value::str(s.status.word())),
            ("Rate", Value::F64(1.0)),
            ("Metadata", metadata(s)),
            ("Volume", Value::F64(1.0)),
            ("Position", Value::I64(0)),
            ("MinimumRate", Value::F64(1.0)),
            ("MaximumRate", Value::F64(1.0)),
            ("CanGoNext", Value::Bool(s.next)),
            ("CanGoPrevious", Value::Bool(s.previous)),
            ("CanPlay", Value::Bool(true)),
            ("CanPause", Value::Bool(true)),
            ("CanSeek", Value::Bool(false)),
            ("CanControl", Value::Bool(true)),
        ],
        _ => return None,
    })
}

/// What plays: with nothing, an empty list; else a track's path is a must.
fn metadata(s: &State) -> Value {
    if s.status == Status::Stopped {
        return Value::dict_sv(vec![]);
    }
    let mut l = vec![("mpris:trackid", Value::Path("/net/monrak/phai/track".into())), ("xesam:title", Value::str(&s.title))];
    if !s.artist.is_empty() {
        l.push(("xesam:artist", list(&[&s.artist])));
    }
    Value::dict_sv(l)
}

/// What is told of a change, when anything that is told changed.
pub fn changed(before: &State, now: &State) -> Option<Message> {
    let (old, new) = (properties(PLAYER, "", before)?, properties(PLAYER, "", now)?);
    let l: Vec<_> = old.into_iter().zip(new).filter(|(o, n)| o.1 != n.1).map(|(_, n)| n).collect();
    (!l.is_empty()).then(|| Message {
        kind: SIGNAL,
        path: Some(PATH.into()),
        interface: Some(PROPERTIES.into()),
        member: Some("PropertiesChanged".into()),
        body: vec![Value::str(PLAYER), Value::dict_sv(l), list(&[])],
        ..Message::default()
    })
}

/// A message come to a player called `called`: its reply, if one is wanted, and what the player is to do.
pub fn answer(m: &Message, called: &str, s: &State) -> (Option<Message>, Option<Press>) {
    if m.kind != METHOD_CALL {
        return (None, None);
    }
    let (interface, member) = (m.interface.as_deref().unwrap_or(""), m.member.as_deref().unwrap_or(""));
    let word = |i: usize| m.body.get(i).and_then(Value::as_str).unwrap_or("");
    let no = |name: &str, why: &str| Err((format!("org.freedesktop.DBus.Error.{name}"), why.to_string()));
    let mut todo = None;
    let r: Result<Vec<Value>, (String, String)> = if interface == "org.freedesktop.DBus.Peer" && member == "Ping" {
        Ok(vec![])
    } else if m.path.as_deref() != Some(PATH) {
        no("UnknownObject", "there is no such object here")
    } else {
        match (interface, member) {
            (PROPERTIES, "Get") => match properties(word(0), called, s) {
                Some(l) => match l.into_iter().find(|p| p.0 == word(1)) {
                    Some((_, v)) => Ok(vec![Value::Variant(Box::new(v))]),
                    None => no("UnknownProperty", "no such property"),
                },
                None => no("UnknownInterface", "no such interface"),
            },
            (PROPERTIES, "GetAll") => match properties(word(0), called, s) {
                Some(l) => Ok(vec![Value::dict_sv(l)]),
                None => no("UnknownInterface", "no such interface"),
            },
            (PROPERTIES, "Set") => no("PropertyReadOnly", "it is set in the player"),
            // It says that it can do neither: "calling this method should have no effect".
            (ROOT | "", "Raise" | "Quit") | (PLAYER | "", "Seek" | "SetPosition") => Ok(vec![]),
            (PLAYER, "OpenUri") => no("NotSupported", "it opens no address"),
            (PLAYER | "", what) if Press::of(what).is_some() => {
                let p = Press::of(what);
                todo = p.filter(|p| match p {
                    // "If CanGoNext is false, attempting to call this method should have no effect."
                    Press::Next => s.next,
                    Press::Previous => s.previous,
                    Press::Play => s.status != Status::Playing,
                    Press::Pause => s.status == Status::Playing,
                    Press::Stop => s.status != Status::Stopped,
                    Press::PlayPause => true,
                });
                Ok(vec![])
            }
            _ => no("UnknownMethod", "no such method"),
        }
    };
    let reply = (m.flags & NO_REPLY_EXPECTED == 0).then(|| {
        let base = Message { reply_serial: Some(m.serial), destination: m.sender.clone(), ..Message::default() };
        match r {
            Ok(body) => Message { kind: METHOD_RETURN, body, ..base },
            Err((name, why)) => Message { kind: ERROR, error_name: Some(name), body: vec![Value::Str(why)], ..base },
        }
    });
    (reply, todo)
}

/// Which player a key is for: one that plays; else the one told last; else one that is paused; else any. `all`: the names on the
/// bus and how each stands.
pub fn choose<'a>(all: &'a [(String, Status)], last: Option<&str>) -> Option<&'a str> {
    let is = |s: Status| all.iter().find(move |p| p.1 == s);
    all.iter()
        .find(|p| p.1 == Status::Playing && Some(p.0.as_str()) == last)
        .or_else(|| is(Status::Playing))
        .or_else(|| all.iter().find(|p| Some(p.0.as_str()) == last))
        .or_else(|| is(Status::Paused))
        .or_else(|| all.first())
        .map(|p| p.0.as_str())
}

#[cfg(unix)]
mod live {
    use super::*;
    use crate::{Bus, Error};
    use std::sync::mpsc::{Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// The most players that are asked how they stand, and how long each may take: a key is not to wait on one that hangs.
    const MOST: usize = 16;
    const EACH: Duration = Duration::from_millis(300);
    const DBUS: &str = "org.freedesktop.DBus";

    /// The person's own bus.
    pub fn session() -> Option<String> {
        std::env::var("DBUS_SESSION_BUS_ADDRESS")
            .ok()
            .and_then(|a| crate::address_path(&a))
            .or_else(|| std::env::var("XDG_RUNTIME_DIR").ok().map(|d| format!("{d}/bus")))
    }

    /// A player on the person's bus, answered for by a thread that ends with the bus. With no bus nobody asks, and that is all.
    pub struct Player {
        told: Sender<State>,
        last: State,
        presses: Receiver<Press>,
    }

    impl Player {
        /// `name`: after [`PREFIX`], letters and digits only; `called`: what people call it. A second one running of the same program
        /// has its own name, as the specification wants.
        pub fn start(name: &str, called: &str) -> Player {
            let (told, states) = std::sync::mpsc::channel();
            let (tx, presses) = std::sync::mpsc::channel();
            let (name, called) = (name.to_string(), called.to_string());
            let _ = std::thread::Builder::new().name("media-keys".into()).spawn(move || {
                if let Some(path) = session() {
                    let _ = serve(&path, &name, &called, states, tx);
                }
            });
            Player { told, last: State::default(), presses }
        }

        /// How it stands now; told on only when it changed, so it may be said at every tick.
        pub fn tell(&mut self, now: State) {
            if now != self.last {
                let _ = self.told.send(now.clone());
                self.last = now;
            }
        }

        /// What was asked of it since.
        pub fn asked(&mut self) -> Option<Press> {
            self.presses.try_recv().ok()
        }
    }

    fn serve(path: &str, name: &str, called: &str, states: Receiver<State>, presses: Sender<Press>) -> Result<(), Error> {
        let mut bus = Bus::connect(path)?;
        let own = |bus: &mut Bus, name: String| {
            // DBUS_NAME_FLAG_DO_NOT_QUEUE; 1: we are its owner.
            let r = bus.call(DBUS, "/org/freedesktop/DBus", DBUS, "RequestName", vec![Value::Str(name), Value::U32(4)])?;
            Ok::<bool, Error>(r.first().and_then(Value::as_i64) == Some(1))
        };
        if !own(&mut bus, format!("{PREFIX}{name}"))? {
            own(&mut bus, format!("{PREFIX}{name}.instance{}", std::process::id()))?;
        }
        let state = Arc::new(Mutex::new(State::default()));
        // What changes is told by its own thread, on the same line: a whole message at a time, under the lock.
        let out = Arc::new(Mutex::new(bus.writer()?));
        {
            let (state, out) = (state.clone(), out.clone());
            let _ = std::thread::Builder::new().name("media-told".into()).spawn(move || {
                while let Ok(now) = states.recv() {
                    let news = {
                        let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                        let news = changed(&s, &now);
                        *s = now;
                        news
                    };
                    if news.is_some_and(|m| out.lock().unwrap_or_else(|e| e.into_inner()).send(m).is_err()) {
                        break;
                    }
                }
            });
        }
        loop {
            // Nothing for an hour is no fault: only the bus going ends this.
            let raw = match bus.next_raw(Instant::now() + Duration::from_secs(3600)) {
                Err(Error::Io(why)) if why == crate::bus::LATE => continue,
                r => r?,
            };
            let Ok(m) = Message::decode(&raw) else { continue };
            let s = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let (reply, todo) = answer(&m, called, &s);
            if let Some(r) = reply {
                out.lock().unwrap_or_else(|e| e.into_inner()).send(r)?;
            }
            if todo.is_some_and(|p| presses.send(p).is_err()) {
                return Ok(());
            }
        }
    }

    /// A key given to the player it is for, on the bus at `path`; that player's name. None: nothing there plays.
    pub fn press(path: &str, what: Press, last: Option<&str>) -> Result<Option<String>, Error> {
        let mut bus = Bus::connect(path)?;
        let names = bus.call_within(DBUS, "/org/freedesktop/DBus", DBUS, "ListNames", vec![], EACH)?;
        let names: Vec<String> = names.first().map(Value::items).unwrap_or(&[]).iter().filter_map(Value::as_str).filter(|n| n.starts_with(PREFIX)).take(MOST).map(String::from).collect();
        let mut all = Vec::new();
        for n in names {
            let r = bus.call_within(&n, PATH, PROPERTIES, "Get", vec![Value::str(PLAYER), Value::str("PlaybackStatus")], EACH);
            let status = match r.as_ref().ok().and_then(|v| v.first()).and_then(Value::as_str) {
                Some("Playing") => Status::Playing,
                Some("Paused") => Status::Paused,
                Some(_) => Status::Stopped,
                None => continue,
            };
            all.push((n, status));
        }
        let Some(to) = choose(&all, last) else { return Ok(None) };
        bus.call_within(to, PATH, PLAYER, what.method(), vec![], 2 * EACH)?;
        Ok(Some(to.to_string()))
    }
}
#[cfg(unix)]
pub use live::{press, session, Player};

/// Where there is no bus (a program drawn or tried on Windows), nothing is told and nothing asked.
#[cfg(not(unix))]
pub struct Player;
#[cfg(not(unix))]
impl Player {
    pub fn start(_: &str, _: &str) -> Player {
        Player
    }
    pub fn tell(&mut self, _: State) {}
    pub fn asked(&mut self) -> Option<Press> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(interface: &str, member: &str, body: Vec<Value>) -> Message {
        Message { serial: 7, sender: Some(":1.9".into()), ..Message::call("org.mpris.MediaPlayer2.x", PATH, interface, member, body) }
    }
    fn playing() -> State {
        State { status: Status::Playing, title: "เพลง".into(), artist: "ผู้ร้อง".into(), next: true, previous: false }
    }
    /// Through the bytes, as the bus carries it.
    fn over(m: Message) -> Message {
        Message::decode(&Message { serial: 1, ..m }.encode()).unwrap()
    }

    #[test]
    fn the_keys_reach_the_player() {
        let s = playing();
        for (member, want) in [("PlayPause", Some(Press::PlayPause)), ("Next", Some(Press::Next)), ("Previous", None), ("Pause", Some(Press::Pause)), ("Play", None), ("Stop", Some(Press::Stop))] {
            let (r, todo) = answer(&over(ask(PLAYER, member, vec![])), "x", &s);
            // the sender is the bus's to say; decode keeps ours
            let r = r.unwrap();
            assert_eq!((r.kind, r.reply_serial, todo), (METHOD_RETURN, Some(1), want), "{member}");
        }
        assert_eq!(answer(&ask(PLAYER, "Seek", vec![Value::I64(5)]), "x", &s).1, None);
        let quiet = Message { flags: NO_REPLY_EXPECTED, ..ask(PLAYER, "PlayPause", vec![]) };
        assert_eq!(answer(&quiet, "x", &s), (None, Some(Press::PlayPause)));
    }

    #[test]
    fn what_it_says_of_itself() {
        let s = playing();
        let get = |i: &str, p: &str, s: &State| over(answer(&ask(PROPERTIES, "Get", vec![Value::str(i), Value::str(p)]), "เพลงไผ่", s).0.unwrap());
        assert_eq!(get(PLAYER, "PlaybackStatus", &s).body[0].as_str(), Some("Playing"));
        assert_eq!(get(ROOT, "Identity", &s).body[0].as_str(), Some("เพลงไผ่"));
        assert_eq!(get(PLAYER, "Nothing", &s).error_name.as_deref(), Some("org.freedesktop.DBus.Error.UnknownProperty"));
        let all = over(answer(&ask(PROPERTIES, "GetAll", vec![Value::str(PLAYER)]), "x", &s).0.unwrap());
        assert_eq!(all.body[0].entries().len(), 13);
        assert_eq!(all.body[0].get("Metadata").unwrap().get("xesam:title").unwrap().as_str(), Some("เพลง"));
        assert_eq!(all.body[0].get("CanGoPrevious").unwrap().as_bool(), Some(false));
        let none = over(answer(&ask(PROPERTIES, "GetAll", vec![Value::str(PLAYER)]), "x", &State::default()).0.unwrap());
        assert_eq!(none.body[0].get("Metadata").unwrap().items(), &[]);
    }

    #[test]
    fn what_is_not_there_is_refused() {
        let s = State::default();
        let err = |m: Message| answer(&m, "x", &s).0.unwrap().error_name.unwrap();
        assert!(err(ask(PLAYER, "Dance", vec![])).ends_with("UnknownMethod"));
        assert!(err(Message { path: Some("/else".into()), ..ask(PLAYER, "Next", vec![]) }).ends_with("UnknownObject"));
        assert!(err(ask(PROPERTIES, "Get", vec![])).ends_with("UnknownInterface"));
        assert!(err(ask(PROPERTIES, "Set", vec![Value::str(PLAYER), Value::str("Volume"), Value::F64(9.0)])).ends_with("PropertyReadOnly"));
        assert_eq!(answer(&Message { kind: SIGNAL, ..ask(PLAYER, "Next", vec![]) }, "x", &s), (None, None));
    }

    #[test]
    fn a_change_is_told_once() {
        let (a, b) = (State::default(), playing());
        let m = over(changed(&a, &b).unwrap());
        let names: Vec<_> = m.body[1].entries().iter().map(|e| e.0.to_string()).collect();
        assert_eq!((m.member.as_deref(), names), (Some("PropertiesChanged"), vec!["PlaybackStatus".to_string(), "Metadata".into(), "CanGoNext".into()]));
        assert_eq!(changed(&b, &b), None);
    }

    #[test]
    fn whose_key_it_is() {
        use Status::*;
        let l = |v: &[(&str, Status)]| v.iter().map(|(n, s)| (n.to_string(), *s)).collect::<Vec<_>>();
        let c = |v: &[(&str, Status)], last| choose(&l(v), last).map(String::from);
        assert_eq!(c(&[], Some("a")), None);
        assert_eq!(c(&[("a", Paused), ("b", Playing)], Some("a")).as_deref(), Some("b"), "what is heard comes first");
        assert_eq!(c(&[("a", Playing), ("b", Playing)], Some("b")).as_deref(), Some("b"));
        assert_eq!(c(&[("a", Stopped), ("b", Paused), ("c", Paused)], Some("c")).as_deref(), Some("c"), "paused by this key, played again by it");
        assert_eq!(c(&[("a", Stopped), ("b", Paused)], None).as_deref(), Some("b"));
        assert_eq!(c(&[("a", Stopped)], Some("gone")).as_deref(), Some("a"));
    }
}
