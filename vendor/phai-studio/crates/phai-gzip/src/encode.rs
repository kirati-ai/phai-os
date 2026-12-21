//! Compressing as the input arrives, in pieces the caller pushes: a page's `CompressionStream`
//! (Compression Streams Standard), whose chunks come one by one and whose output is handed on as it
//! is ready. [`PushEncoder`] wraps the streaming [`Deflater`] in the format asked for: gzip
//! (RFC 1952, one member), zlib (RFC 1950) or raw DEFLATE (RFC 1951); or the [`BrotliEncoder`]
//! (RFC 7932). Memory is the Deflater's (at most about 512 KiB of input, growing with it, and 256
//! KiB of tables), or the Brotli encoder's (its 4 MiB window twice, a 256 KiB meta-block and at
//! most 2 MiB of tables), whatever the length.

use super::{BrotliEncoder, Crc32, Deflater, Error, StreamFormat};
use super::zlib::{zlib_header, Adler32};

/// One stream of one format, compressed in pieces.
pub struct PushEncoder {
    format: StreamFormat,
    level: u32,
    deflater: Deflater,
    brotli: Option<Box<BrotliEncoder>>,
    crc: Crc32,
    adler: Adler32,
    /// Input bytes taken (gzip's ISIZE is this modulo 2^32).
    size: u64,
    /// The header has been written.
    started: bool,
}

impl PushEncoder {
    /// An encoder for `format` at `level`: for DEFLATE's formats 0 stored ... 9 smallest (6 is
    /// the default); for Brotli its quality, 0 ... 11 (5 as streams usually take).
    pub fn new(format: StreamFormat, level: u32) -> Result<PushEncoder, Error> {
        let (level, deflater, brotli) = if format == StreamFormat::Brotli {
            (level.min(11), Deflater::new(0), Some(Box::new(BrotliEncoder::new(level))))
        } else {
            (level.min(9), Deflater::new(level.min(9)), None)
        };
        Ok(PushEncoder { format, level, deflater, brotli, crc: Crc32::new(), adler: Adler32::new(), size: 0, started: false })
    }

    fn start(&mut self, out: &mut Vec<u8>) {
        if self.started {
            return;
        }
        self.started = true;
        match self.format {
            // no name, no time (the same data gives the same bytes), XFL 0, OS 255 "unknown"
            StreamFormat::Gzip => out.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255]),
            StreamFormat::Zlib => out.extend_from_slice(&zlib_header(self.level)),
            StreamFormat::DeflateRaw | StreamFormat::Brotli => {}
        }
    }

    /// Takes the next piece; appends to `out` what is ready (often nothing: the Deflater gathers
    /// a block before it writes).
    pub fn push(&mut self, data: &[u8], out: &mut Vec<u8>) {
        self.start(out);
        if data.is_empty() {
            return;
        }
        match self.format {
            StreamFormat::Gzip => self.crc.update(data),
            StreamFormat::Zlib => self.adler.update(data),
            _ => {}
        }
        self.size += data.len() as u64;
        match &mut self.brotli {
            Some(b) => b.write(data, out),
            None => self.deflater.write(data, out),
        }
    }

    /// Input bytes taken so far.
    pub fn total_in(&self) -> u64 {
        self.size
    }

    /// The end of the input: the rest of the stream and its trailer appended to `out`.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        self.start(out);
        match self.brotli.take() {
            Some(b) => b.finish(out),
            None => self.deflater.finish(out),
        }
        match self.format {
            StreamFormat::Gzip => {
                out.extend_from_slice(&self.crc.value().to_le_bytes());
                out.extend_from_slice(&(self.size as u32).to_le_bytes());
            }
            StreamFormat::Zlib => out.extend_from_slice(&self.adler.value().to_be_bytes()),
            _ => {}
        }
    }
}

impl std::fmt::Debug for PushEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushEncoder").field("format", &self.format).field("level", &self.level).field("size", &self.size).finish_non_exhaustive()
    }
}
