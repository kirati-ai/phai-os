//! Decoding as the input arrives, in pieces the caller pushes: an HTTP body read by an event loop
//! (Phai Browser's network stack, a page's `DecompressionStream`), where nothing may wait for the
//! next piece. [`PushDecoder`] takes the codings of a Content-Encoding header, then `push`es and
//! `pull`s: a pull gives what can be decoded from what has come, says when it needs more, and says
//! when the stream has ended.
//!
//! Under it are the same readers as everywhere ([`GzipReader`], [`ZlibReader`], [`BrotliReader`],
//! [`ZstdReader`]), over a source that says "nothing yet" (`WouldBlock`) when the pieces pushed are
//! used up: each reader then undoes the step it was in and takes it again once more has come, so a
//! piece may end at any byte (inside a header, a code, a checksum) and what comes out is what the
//! whole stream read at once gives, byte for byte, error for error. Nothing is held back that can
//! be decoded: a block ended by a flush comes out before the next piece arrives.
//!
//! [`PushDecoder::strict`] is the Compression Streams Standard's `DecompressionStream`: one stream
//! of one format ("deflate" is zlib only, "deflate-raw" raw DEFLATE only, "gzip" one member), an
//! empty input is a cut stream, and input after the stream's end (in the piece that ended it, or
//! pushed later) is told by [`PushDecoder::trailing`] once the output before it has come out.
//!
//! Memory is the readers' own (their windows and a 64 KiB input buffer, which a step may grow up to
//! 2 MiB while it waits for the rest of itself) and the pieces pushed and not yet taken: push one
//! piece after each `NeedInput`, and that is one piece.

use super::coding::Limited;
use super::{BrotliReader, Coding, Error, GzipReader, ZlibReader, ZstdReader, DEFAULT_MAX_WINDOW};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::{Arc, Mutex};

/// What a [`PushDecoder::pull`] gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pulled {
    /// This many decoded bytes were written to the front of the buffer.
    Data(usize),
    /// Nothing more can be decoded from what has come: push more, or `finish`.
    NeedInput,
    /// The stream has ended (all of it decoded and its checks passed). Input after its end
    /// (padding a server added) is ignored.
    End,
}

/// One format for [`PushDecoder::strict`]: the Compression Streams Standard's formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamFormat {
    /// One gzip member (RFC 1952).
    Gzip,
    /// zlib (RFC 1950), never raw DEFLATE.
    Zlib,
    /// Raw DEFLATE (RFC 1951).
    DeflateRaw,
    /// Brotli (RFC 7932).
    Brotli,
}

/// A reader under the decoder, and how much of its source it used (for the strict decoder).
trait Source: Read + Send {
    fn used(&self) -> Option<u64> {
        None
    }
}
impl<R: Read + Send> Source for Limited<R> {}
impl<R: Read + Send> Source for GzipReader<R> {
    fn used(&self) -> Option<u64> {
        Some(self.bytes_used())
    }
}
impl<R: Read + Send> Source for ZlibReader<R> {
    fn used(&self) -> Option<u64> {
        Some(self.bytes_used())
    }
}
impl<R: Read + Send> Source for BrotliReader<R> {
    fn used(&self) -> Option<u64> {
        Some(self.bytes_used())
    }
}
impl<R: Read + Send> Source for ZstdReader<R> {}
impl Source for FeedReader {}

/// The pieces pushed and not yet read.
#[derive(Default)]
struct Feed {
    pieces: VecDeque<Vec<u8>>,
    /// How much of the first piece has been read.
    front: usize,
    /// Bytes in `pieces` not read yet.
    waiting: usize,
    /// Bytes pushed in all.
    pushed: u64,
    ended: bool,
}

/// The readers' source: the pieces, then "nothing yet" until more is pushed or the input ends.
struct FeedReader(Arc<Mutex<Feed>>);

impl Read for FeedReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut f = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut n = 0;
        while n < buf.len() {
            let Some(p) = f.pieces.front() else { break };
            let k = (p.len() - f.front).min(buf.len() - n);
            buf[n..n + k].copy_from_slice(&p[f.front..f.front + k]);
            n += k;
            f.front += k;
            f.waiting -= k;
            if f.front == f.pieces[0].len() {
                f.pieces.pop_front();
                f.front = 0;
            }
        }
        if n > 0 || f.ended || buf.is_empty() {
            Ok(n)
        } else {
            Err(io::Error::new(io::ErrorKind::WouldBlock, "nothing pushed yet"))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Running,
    Ended,
    Failed(Error),
}

/// A body with its content codings undone, fed in pieces as they arrive (see the module's words).
pub struct PushDecoder {
    feed: Arc<Mutex<Feed>>,
    reader: Box<dyn Source>,
    state: State,
    /// Some input has been pushed (an empty body is an empty body, whatever its coding says).
    any: bool,
    /// One stream of one format (`strict`): empty is cut, input after the end is `trailing`.
    strict: bool,
    trailing: bool,
}

impl PushDecoder {
    /// A decoder for a body whose codings are `codings`, in the order they were applied (as
    /// Content-Encoding lists them: "gzip, br" was gzipped, then brotli'd); they are undone last
    /// first. `identity` does nothing. At most `limit` bytes come out of each coding (more is
    /// [`Error::TooBig`]: a bomb stops there); Zstandard windows up to 8 MiB (RFC 9659).
    pub fn new(codings: &[Coding], limit: u64) -> PushDecoder {
        let feed = Arc::new(Mutex::new(Feed::default()));
        let mut reader: Box<dyn Source> = Box::new(FeedReader(feed.clone()));
        let mut any = false;
        for &c in codings.iter().rev() {
            reader = match c {
                Coding::Identity => continue,
                Coding::Gzip => Box::new(GzipReader::with_limit(reader, limit)),
                Coding::Deflate => Box::new(ZlibReader::http(reader, limit)),
                Coding::Brotli => Box::new(BrotliReader::with_limit(reader, limit)),
                Coding::Zstd => Box::new(ZstdReader::with_limit(reader, limit).with_max_window(DEFAULT_MAX_WINDOW)),
            };
            any = true;
        }
        if !any {
            reader = Box::new(Limited::new(reader, limit));
        }
        PushDecoder { feed, reader, state: State::Running, any: false, strict: false, trailing: false }
    }

    /// A decoder for one stream of `format`, as the Compression Streams Standard's
    /// `DecompressionStream` decodes: at most `limit` bytes out; no input at all is a stream cut
    /// short (an error at `finish`); input after the stream's end is not decoded and makes
    /// [`trailing`](PushDecoder::trailing) true.
    pub fn strict(format: StreamFormat, limit: u64) -> PushDecoder {
        let feed = Arc::new(Mutex::new(Feed::default()));
        let src = FeedReader(feed.clone());
        let reader: Box<dyn Source> = match format {
            StreamFormat::Gzip => Box::new(GzipReader::single(src, limit)),
            StreamFormat::Zlib => Box::new(ZlibReader::with_limit(src, limit)),
            StreamFormat::DeflateRaw => Box::new(ZlibReader::raw(src, limit)),
            StreamFormat::Brotli => Box::new(BrotliReader::with_limit(src, limit)),
        };
        PushDecoder { feed, reader, state: State::Running, any: false, strict: true, trailing: false }
    }

    /// True when input came after the stream's end (strict decoders only): the Compression Streams'
    /// "the end of the compressed input has been reached, and the context has not fully consumed
    /// chunk".
    pub fn trailing(&self) -> bool {
        self.trailing
    }

    fn feed(&self) -> std::sync::MutexGuard<'_, Feed> {
        self.feed.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next piece of the body (copied). Ignored after `finish` or once the stream has ended.
    pub fn push(&mut self, piece: &[u8]) {
        if !piece.is_empty() {
            self.push_vec(piece.to_vec());
        }
    }

    /// As `push`, taking the piece as it is.
    pub fn push_vec(&mut self, piece: Vec<u8>) {
        if piece.is_empty() {
            return;
        }
        if self.state == State::Ended && self.strict {
            self.trailing = true;
        }
        if self.state != State::Running {
            return;
        }
        let mut f = self.feed();
        if f.ended {
            return;
        }
        f.waiting += piece.len();
        f.pushed += piece.len() as u64;
        f.pieces.push_back(piece);
        drop(f);
        self.any = true;
    }

    /// No more input: the body has all come. What is short now is an error (the stream was cut).
    pub fn finish(&mut self) {
        self.feed().ended = true;
    }

    /// Bytes pushed that the decoder has not taken yet.
    pub fn waiting(&self) -> usize {
        self.feed().waiting
    }

    /// True once the stream has ended (`Pulled::End`).
    pub fn is_end(&self) -> bool {
        self.state == State::Ended
    }

    /// Decoded bytes into `buf`, or what stands in their way. An error is the stream's: given
    /// again by every later pull.
    pub fn pull(&mut self, buf: &mut [u8]) -> Result<Pulled, Error> {
        match &self.state {
            State::Ended => return Ok(Pulled::End),
            State::Failed(e) => return Err(e.clone()),
            State::Running => {}
        }
        if buf.is_empty() {
            return Ok(Pulled::Data(0));
        }
        if !self.any && !self.strict {
            // nothing has come: an empty body is empty, not a cut stream (HEAD, 204, 304)
            if self.feed().ended {
                self.end();
                return Ok(Pulled::End);
            }
            return Ok(Pulled::NeedInput);
        }
        match self.reader.read(buf) {
            Ok(0) => {
                if self.strict {
                    // what the stream did not use of what was pushed: input after its end
                    let f = self.feed();
                    let taken = f.pushed - f.waiting as u64;
                    let after = f.waiting > 0 || self.reader.used().is_some_and(|u| u < taken);
                    drop(f);
                    self.trailing |= after;
                }
                self.end();
                Ok(Pulled::End)
            }
            Ok(n) => Ok(Pulled::Data(n)),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(Pulled::NeedInput),
            Err(e) => {
                let err = match e.get_ref().and_then(|x| x.downcast_ref::<Error>()) {
                    Some(x) => x.clone(),
                    None => Error::Bad("the input could not be read"),
                };
                self.state = State::Failed(err.clone());
                Err(err)
            }
        }
    }

    /// The stream has ended: what is left of the input is let go.
    fn end(&mut self) {
        self.state = State::Ended;
        let mut f = self.feed();
        f.pieces.clear();
        f.front = 0;
        f.waiting = 0;
        f.ended = true;
    }
}

impl std::fmt::Debug for PushDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushDecoder").field("state", &self.state).finish_non_exhaustive()
    }
}
