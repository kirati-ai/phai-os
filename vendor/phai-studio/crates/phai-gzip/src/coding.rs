//! HTTP's Content-Encoding (RFC 9110 8.4.1): which reader undoes which coding.

use super::zlib::to_io;
use super::{BrotliReader, Error, GzipReader, ZlibReader, ZstdReader, DEFAULT_MAX_WINDOW};
use std::io::{self, Read};

/// A content coding a browser asks for and reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coding {
    Identity,
    /// "gzip" and "x-gzip" (RFC 9110 8.4.1.3)
    Gzip,
    /// "deflate": zlib (RFC 9110 8.4.1.2), or raw DEFLATE as some servers send it
    Deflate,
    /// "br" (RFC 7932)
    Brotli,
    /// "zstd" (RFC 8878, windows up to 8 MiB as RFC 9659 says)
    Zstd,
}

impl Coding {
    /// The coding a Content-Encoding token names, any case; `None` for one not known (the body
    /// cannot be read then: RFC 9110 says so, and it is never guessed).
    pub fn from_token(token: &str) -> Option<Coding> {
        let t = token.trim();
        [("identity", Coding::Identity), ("gzip", Coding::Gzip), ("x-gzip", Coding::Gzip), ("deflate", Coding::Deflate), ("br", Coding::Brotli), ("zstd", Coding::Zstd)]
            .into_iter()
            .find(|(name, _)| t.eq_ignore_ascii_case(name))
            .map(|(_, c)| c)
    }

    /// The token, as an Accept-Encoding header lists it.
    pub fn token(self) -> &'static str {
        match self {
            Coding::Identity => "identity",
            Coding::Gzip => "gzip",
            Coding::Deflate => "deflate",
            Coding::Brotli => "br",
            Coding::Zstd => "zstd",
        }
    }
}

/// A `Read` of the body `src` with `coding` undone, at most `limit` bytes. Several codings
/// (`Content-Encoding: gzip, br`) are undone last first, each through its own reader.
pub fn decoder<'a, R: Read + 'a>(coding: Coding, src: R, limit: u64) -> Box<dyn Read + 'a> {
    match coding {
        Coding::Identity => Box::new(Limited { src, left: limit }),
        Coding::Gzip => Box::new(GzipReader::with_limit(src, limit)),
        Coding::Deflate => Box::new(ZlibReader::http(src, limit)),
        Coding::Brotli => Box::new(BrotliReader::with_limit(src, limit)),
        Coding::Zstd => Box::new(ZstdReader::with_limit(src, limit).with_max_window(DEFAULT_MAX_WINDOW)),
    }
}

/// The body as it is, with more than the limit an error rather than cut short.
pub(crate) struct Limited<R> {
    src: R,
    left: u64,
}

impl<R> Limited<R> {
    pub(crate) fn new(src: R, limit: u64) -> Limited<R> {
        Limited { src, left: limit }
    }
}

impl<R: Read> Read for Limited<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let want = buf.len().min(self.left.saturating_add(1).min(usize::MAX as u64) as usize);
        let n = self.src.read(&mut buf[..want])?;
        if n as u64 > self.left {
            return Err(to_io(Error::TooBig));
        }
        self.left -= n as u64;
        Ok(n)
    }
}
