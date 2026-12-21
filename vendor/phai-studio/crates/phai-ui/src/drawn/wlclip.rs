//! The system's clipboard for a phai-ui program on Phai Desktop (wayland.xml: wl_data_device_manager,
//! wl_data_device, wl_data_source, wl_data_offer). Ctrl+C and Ctrl+X give the words to the
//! compositor as a source offered in every text type, so any program pastes them (X programs too,
//! through phai-display's bridge); Ctrl+V reads what the clipboard's owner writes into a pipe.
//!
//! What if:
//! - the owner is this program itself: its own words, never a pipe to itself (it would wait on its
//!   own answer);
//! - the owner never writes, or never closes its end: given up after [`WAIT`], the read left to end
//!   on its own thread (bounded, it holds nothing of the program);
//! - the owner writes too much: at most [`MOST`] bytes, more is refused (nothing pasted);
//! - a compositor that offers many offers, or an offer with many types: [`Offers`] keeps a few,
//!   each with at most [`MOST_TYPES`] types of at most 255 bytes; the ones no longer the clipboard
//!   destroyed as the protocol asks;
//! - nothing is text (a picture copied): nothing pasted, the paste row off;
//! - Latin-1 (`STRING`, an X program's) read as Latin-1; anything else as UTF-8, bad bytes as U+FFFD;
//! - a reader that reads slowly: our words written on a thread, so the window never waits for it;
//! - another program copies: the compositor cancels our source, and our words are forgotten.

/// How long a paste waits for the clipboard's owner to write it.
pub const WAIT: std::time::Duration = std::time::Duration::from_secs(2);
/// The most bytes a paste takes.
pub const MOST: usize = 16 << 20;
/// Offers kept at once, and types kept per offer.
pub const MOST_OFFERS: usize = 8;
pub const MOST_TYPES: usize = 64;

/// The types words are offered in: UTF-8 first, then what X programs ask for.
pub const TEXT_TYPES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];

/// The best of `mimes` to read words in (UTF-8 first); None when none is text.
pub fn text_mime(mimes: &[String]) -> Option<&str> {
    const WANT: [&str; 6] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING", "COMPOUND_TEXT"];
    WANT.iter().find_map(|w| mimes.iter().find(|m| m.eq_ignore_ascii_case(w)).map(|m| m.as_str()))
}

/// Bytes read in type `mime` as words.
pub fn words(mime: &str, bytes: &[u8]) -> String {
    if mime.eq_ignore_ascii_case("STRING") {
        bytes.iter().map(|&b| b as char).collect()
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// The offers the compositor announced, and which of them is the clipboard now.
#[derive(Debug, Default)]
pub struct Offers {
    known: Vec<(u32, Vec<String>)>,
    current: Option<u32>,
}

impl Offers {
    /// A new offer (wl_data_device.data_offer): the ids to destroy when too many are kept (the
    /// oldest that are not the clipboard).
    pub fn announced(&mut self, id: u32) -> Vec<u32> {
        self.known.retain(|o| o.0 != id);
        self.known.push((id, vec![]));
        let mut gone = vec![];
        while self.known.len() > MOST_OFFERS {
            let Some(i) = self.known.iter().position(|o| Some(o.0) != self.current) else { break };
            gone.push(self.known.remove(i).0);
        }
        gone
    }

    /// A type of offer `id` (wl_data_offer.offer).
    pub fn mime(&mut self, id: u32, mime: &str) {
        if let Some(o) = self.known.iter_mut().find(|o| o.0 == id) {
            if o.1.len() < MOST_TYPES && mime.len() <= 255 && !o.1.iter().any(|m| m == mime) {
                o.1.push(mime.to_string());
            }
        }
    }

    /// The clipboard is now offer `id` (0: nothing): the ids to destroy (every other offer).
    pub fn selection(&mut self, id: u32) -> Vec<u32> {
        let id = (id != 0 && self.known.iter().any(|o| o.0 == id)).then_some(id);
        self.current = id;
        let gone = self.known.iter().filter(|o| Some(o.0) != id).map(|o| o.0).collect();
        self.known.retain(|o| Some(o.0) == id);
        gone
    }

    /// The clipboard's offer and its types.
    pub fn current(&self) -> Option<(u32, &[String])> {
        let id = self.current?;
        self.known.iter().find(|o| o.0 == id).map(|o| (o.0, o.1.as_slice()))
    }
}

#[cfg(unix)]
pub use imp::WlClip;

#[cfg(unix)]
mod imp {
    use super::*;
    use crate::drawn::wl::{Event, Wl};
    use phai_wayland::Arg;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd};

    /// The clipboard of one program's connection.
    pub struct WlClip {
        manager: u32,
        device: u32,
        offers: Offers,
        /// our own source and its words, while the clipboard is ours
        source: Option<(u32, String)>,
        /// the last input's serial (wl_data_device.set_selection asks for one)
        serial: u32,
        /// the clipboard is another since the program was told how to read it ([`WlClip::reader_if_changed`])
        changed: bool,
    }

    impl WlClip {
        /// The clipboard through `manager` (wl_data_device_manager) for `seat`.
        pub fn new(wl: &mut Wl, manager: u32, seat: u32) -> io::Result<WlClip> {
            let device = wl.new_id("wl_data_device");
            wl.call(manager, "get_data_device", vec![Arg::NewId(device), Arg::Object(seat)], &[])?;
            Ok(WlClip { manager, device, offers: Offers::default(), source: None, serial: 0, changed: true })
        }

        /// The serial of a key or a button that came (the last one is used to copy).
        pub fn input(&mut self, serial: u32) {
            self.serial = serial;
        }

        /// Whether there are words to paste.
        pub fn has_words(&self) -> bool {
            self.source.is_some() || self.offers.current().is_some_and(|(_, m)| text_mime(m).is_some())
        }

        /// An event, if it is the clipboard's: true when it was (its descriptor is then taken).
        pub fn event(&mut self, wl: &mut Wl, e: &Event) -> bool {
            match (e.interface, e.name) {
                ("wl_data_device", "data_offer") => {
                    for id in self.offers.announced(e.uint(0)) {
                        let _ = wl.call(id, "destroy", vec![], &[]);
                    }
                }
                ("wl_data_offer", "offer") => self.offers.mime(e.object, e.string(0)),
                ("wl_data_device", "selection") => {
                    self.changed = true;
                    for id in self.offers.selection(e.uint(0)) {
                        let _ = wl.call(id, "destroy", vec![], &[]);
                    }
                }
                // dragging between programs is not here yet: an offer that came with it is let go
                ("wl_data_device", "enter") => {
                    let id = e.uint(4);
                    if id != 0 && self.offers.current().is_none_or(|c| c.0 != id) {
                        self.offers.known.retain(|o| o.0 != id);
                        let _ = wl.call(id, "destroy", vec![], &[]);
                    }
                }
                ("wl_data_device", _) | ("wl_data_offer", _) => {}
                ("wl_data_source", "send") => {
                    let Some(&fd) = e.fds.first() else { return true };
                    // SAFETY: the descriptor came with this event and nothing else owns it (the
                    // loop closes the others; this one is ours to close, by the File)
                    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
                    let bytes = match &self.source {
                        Some((id, w)) if *id == e.object => {
                            if e.string(0).eq_ignore_ascii_case("STRING") {
                                w.chars().map(|c| if (c as u32) < 256 { c as u32 as u8 } else { b'?' }).collect()
                            } else {
                                w.clone().into_bytes()
                            }
                        }
                        _ => vec![],
                    };
                    std::thread::spawn(move || {
                        let _ = f.write_all(&bytes);
                    });
                }
                ("wl_data_source", "cancelled") => {
                    if self.source.as_ref().is_some_and(|s| s.0 == e.object) {
                        self.source = None;
                        self.changed = true;
                    }
                    let _ = wl.call(e.object, "destroy", vec![], &[]);
                }
                ("wl_data_source", _) => {}
                _ => return false,
            }
            true
        }

        /// The clipboard is now `words` (Ctrl+C, Ctrl+X).
        pub fn copy(&mut self, wl: &mut Wl, words: &str) -> io::Result<()> {
            let src = wl.new_id("wl_data_source");
            wl.call(self.manager, "create_data_source", vec![Arg::NewId(src)], &[])?;
            for t in TEXT_TYPES {
                wl.call(src, "offer", vec![Arg::String(Some(t.into()))], &[])?;
            }
            wl.call(self.device, "set_selection", vec![Arg::Object(src), Arg::Uint(self.serial)], &[])?;
            self.changed = true;
            // the source replaced is the compositor's to cancel; ours is forgotten at once
            if let Some((old, _)) = self.source.replace((src, words.to_string())) {
                let _ = wl.call(old, "destroy", vec![], &[]);
            }
            Ok(())
        }

        /// The words on the clipboard (Ctrl+V), or None.
        pub fn paste(&mut self, wl: &mut Wl) -> Option<String> {
            if let Some((_, w)) = &self.source {
                return Some(w.clone());
            }
            let (offer, mimes) = self.offers.current()?;
            read_offer(&wl.stream, offer, text_mime(mimes)?)
        }

        /// How the program's own code reads the clipboard as it is now, when it changed since this was last
        /// asked. Used on the window's thread, as this is: the offer it names is let go only there, and the
        /// program is told the next before its code runs again.
        pub fn reader_if_changed(&mut self, wl: &Wl) -> Option<crate::drawn::ClipRead> {
            if !std::mem::take(&mut self.changed) {
                return None;
            }
            if let Some((_, w)) = &self.source {
                let w = w.clone();
                return Some(std::sync::Arc::new(move || Some(w.clone())));
            }
            let current = self.offers.current().and_then(|(id, m)| Some((id, text_mime(m)?.to_string())));
            let stream = wl.stream.try_clone().ok()?;
            Some(std::sync::Arc::new(move || {
                let (id, mime) = current.as_ref()?;
                read_offer(&stream, *id, mime)
            }))
        }
    }

    /// The words of clipboard offer `offer` in type `mime`: its owner asked to write them into a pipe, waited for
    /// at most [`WAIT`].
    fn read_offer(stream: &std::os::unix::net::UnixStream, offer: u32, mime: &str) -> Option<String> {
        let (reader, writer) = std::io::pipe().ok()?;
        let iface = phai_wayland::protocol::interface("wl_data_offer")?;
        crate::drawn::wl::send_request(stream, iface, offer, "receive", vec![Arg::String(Some(mime.to_string())), Arg::Fd], &[writer.as_raw_fd()]).ok()?;
        drop(writer);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut got = Vec::new();
            let ok = reader.take(MOST as u64 + 1).read_to_end(&mut got).is_ok() && got.len() <= MOST;
            let _ = tx.send(ok.then_some(got));
        });
        let got = rx.recv_timeout(WAIT).ok().flatten()?;
        Some(words(mime, &got))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn words_are_read_in_the_best_text_type() {
        assert_eq!(text_mime(&s(&["image/png", "STRING", "UTF8_STRING"])), Some("UTF8_STRING"));
        assert_eq!(text_mime(&s(&["TEXT/PLAIN;CHARSET=UTF-8", "text/plain"])), Some("TEXT/PLAIN;CHARSET=UTF-8"));
        assert_eq!(text_mime(&s(&["image/png", "text/html"])), None, "a picture is not words");
        assert_eq!(text_mime(&[]), None);
        assert_eq!(words("STRING", &[0x63, 0x61, 0x66, 0xE9]), "café", "an X program's Latin-1");
        assert_eq!(words("UTF8_STRING", "ไผ่".as_bytes()), "ไผ่");
        assert_eq!(words("text/plain;charset=utf-8", &[0xFF, b'a']), "\u{FFFD}a", "bad bytes are not a panic");
    }

    #[test]
    fn offers_are_kept_few_and_the_old_ones_let_go() {
        let mut o = Offers::default();
        assert!(o.announced(10).is_empty());
        o.mime(10, "text/plain");
        o.mime(10, "text/plain");
        o.mime(99, "a type of an offer never announced");
        assert_eq!(o.selection(10), Vec::<u32>::new());
        assert_eq!(o.current(), Some((10, &s(&["text/plain"])[..])), "one type, kept once");
        // a new clipboard: the old offer destroyed
        o.announced(11);
        o.mime(11, "UTF8_STRING");
        assert_eq!(o.selection(11), vec![10]);
        // nothing on the clipboard
        assert_eq!(o.selection(0), vec![11]);
        assert!(o.current().is_none());
        // a selection naming an offer never announced is nothing
        assert!(o.selection(1234).is_empty());
        assert!(o.current().is_none());
        // a compositor that announces without end: a few kept, the clipboard's own never dropped
        o.announced(1);
        o.selection(1);
        let mut gone = 0;
        for id in 100..1100 {
            gone += o.announced(id).len();
            for k in 0..200 {
                o.mime(id, &format!("type/{k}"));
            }
            o.mime(id, &"x".repeat(300));
        }
        assert_eq!(gone, 1000 + 1 - MOST_OFFERS);
        assert_eq!(o.known.len(), MOST_OFFERS);
        assert_eq!(o.current().map(|c| c.0), Some(1));
        assert!(o.known.iter().all(|k| k.1.len() <= MOST_TYPES && k.1.iter().all(|m| m.len() <= 255)));
    }
}
