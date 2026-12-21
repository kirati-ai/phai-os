//! TLS for phai-data's connections, in one place: native-tls (Windows' SChannel, OpenSSL elsewhere), except in a
//! static Linux program (musl: a PHS site, Phai Server's programs), which can carry no OpenSSL. There a connection
//! that asks for TLS is refused with words saying why, and everything else works; phai-tls (Phai's own, from the
//! RFCs) takes native-tls's place everywhere in phai-phs's ล1ค. Found by phai-os's session (2026-12-16): `phs pack
//! --target x86_64-unknown-linux-musl` of a site made by `phs new` failed in openssl-sys's build.

use std::io::{Read, Write};

#[cfg(not(target_env = "musl"))]
pub use native_tls::TlsStream;

/// A TLS stream that cannot be: no value of it is ever made (musl, see the module).
#[cfg(target_env = "musl")]
pub struct TlsStream<S>(std::convert::Infallible, std::marker::PhantomData<S>);

#[cfg(target_env = "musl")]
impl<S> TlsStream<S> {
    pub fn get_mut(&mut self) -> &mut S {
        match self.0 {}
    }
}

#[cfg(target_env = "musl")]
impl<S> Read for TlsStream<S> {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        match self.0 {}
    }
}

#[cfg(target_env = "musl")]
impl<S> Write for TlsStream<S> {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        match self.0 {}
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self.0 {}
    }
}

/// What a connection asking for TLS is told where there is none.
pub const NONE_HERE: &str = "TLS is not in this build (a static Linux program: phai-tls comes in phai-phs's ล1ค) / โปรแกรมรุ่นนี้ยังเชื่อมต่อแบบ TLS ไม่ได้";

/// TLS over `s` to `host`: its certificate and name checked unless `trust` (the connection's "trust the server's
/// certificate"), TLS 1.2 at most when `tls12_most` (SQL Server's TDS 7 handshake inside PRELOGIN packets).
#[cfg(not(target_env = "musl"))]
pub fn connect<S: Read + Write + std::fmt::Debug + 'static>(host: &str, s: S, trust: bool, tls12_most: bool) -> Result<TlsStream<S>, String> {
    let mut b = native_tls::TlsConnector::builder();
    b.danger_accept_invalid_certs(trust).danger_accept_invalid_hostnames(trust);
    if tls12_most {
        b.max_protocol_version(Some(native_tls::Protocol::Tlsv12));
    }
    b.build().map_err(|e| e.to_string())?.connect(host, s).map_err(|e| e.to_string())
}

#[cfg(target_env = "musl")]
pub fn connect<S: Read + Write>(_host: &str, _s: S, _trust: bool, _tls12_most: bool) -> Result<TlsStream<S>, String> {
    Err(NONE_HERE.to_string())
}
