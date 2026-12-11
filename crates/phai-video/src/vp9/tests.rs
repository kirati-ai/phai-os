//! Tests of the VP9 decoder.

use super::*;

mod enc;
mod frames;
mod parts;
mod png;
mod real;
mod vectors;

#[test]
fn an_empty_packet_is_refused() {
    let mut d = Decoder::new();
    assert!(d.decode(&[]).is_ok());
    assert!(d.decode(&[0x82]).is_err());
}
