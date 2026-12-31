//! AV1: Phai Studio's phai-av1 (its own crate since 2026-12-17, so phai-image reads AVIF with the
//! same decoder; written here first, from AOMedia's specification, 242 of 242 conformance vectors
//! frame-exact, its tests there). This is the player's door to it: the same `Decoder` as VP9's
//! and H.264's, its frames as VP9's `Frame`, its errors as phai-video's.

use crate::vp9::Frame;
use crate::Error;

/// The most samples a frame may have, as VP9's.
pub const MAX_PIXELS: u64 = phai_av1::MAX_PIXELS;

/// An AV1 decoder (phai_av1::Decoder) giving phai-video's frames.
#[derive(Default)]
pub struct Decoder(phai_av1::Decoder);

impl Decoder {
    pub fn new() -> Decoder {
        Decoder(phai_av1::Decoder::new())
    }

    /// Decode on `n` threads (tile columns, filters); the frames are the same on any number.
    pub fn set_threads(&mut self, n: usize) {
        self.0.set_threads(n);
    }

    /// Packets in Annex B's length-delimited format rather than the low-overhead one.
    pub fn set_annex_b(&mut self, on: bool) {
        self.0.set_annex_b(on);
    }

    /// One temporal unit of OBUs in, the frames it shows out (in display order).
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<Frame>, Error> {
        let frames = self.0.decode(data).map_err(|phai_av1::Error::Bad(w)| Error::Bad(w))?;
        Ok(frames.into_iter().map(frame).collect())
    }
}

/// phai-av1's frame as VP9's (the planes moved, not copied; H.273's numbers, which the player
/// does not use, left behind).
fn frame(f: phai_av1::Frame) -> Frame {
    Frame {
        width: f.width,
        height: f.height,
        display_width: f.display_width,
        display_height: f.display_height,
        bit_depth: f.bit_depth,
        subsampling_x: f.subsampling_x,
        subsampling_y: f.subsampling_y,
        color_space: f.color_space,
        full_range: f.full_range,
        planes: f.planes.map(Into::into),
    }
}

#[cfg(test)]
mod tests {
    /// The door works on a conformance vector kept in phai-av1 (its frames counted as its .md5
    /// says), and a broken packet is phai-video's error, not a panic.
    #[test]
    fn decodes_through_phai_av1() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../phai-studio/crates/phai-av1/tests/av1");
        let bytes = std::fs::read(dir.join("av1-1-b8-01-size-16x16.ivf")).unwrap();
        let want = std::fs::read_to_string(dir.join("av1-1-b8-01-size-16x16.ivf.md5")).unwrap().lines().count();
        let c = crate::open(&bytes).unwrap();
        let mut d = super::Decoder::new();
        let mut n = 0;
        for p in c.packets.iter() {
            for f in d.decode(&bytes[p.offset..p.offset + p.size]).unwrap() {
                assert_eq!((f.width, f.height, f.bit_depth), (16, 16, 8));
                n += 1;
            }
        }
        assert_eq!(n, want);
        assert!(super::Decoder::new().decode(&[0x12, 0x00, 0x0A, 0xFF]).is_err());
    }
}
