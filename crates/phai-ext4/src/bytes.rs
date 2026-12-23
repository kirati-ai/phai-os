//! Little- and big-endian fields at offsets; a read past the end gives 0 and a write past it does nothing,
//! so a field of a short or hostile buffer can never panic (callers check lengths where it matters).

#[inline]
pub(crate) fn g8(b: &[u8], o: usize) -> u8 {
    b.get(o).copied().unwrap_or(0)
}
#[inline]
pub(crate) fn g16(b: &[u8], o: usize) -> u16 {
    match b.get(o..).and_then(|s| s.get(..2)) {
        Some(s) => u16::from_le_bytes([s[0], s[1]]),
        None => 0,
    }
}
#[inline]
pub(crate) fn g32(b: &[u8], o: usize) -> u32 {
    match b.get(o..).and_then(|s| s.get(..4)) {
        Some(s) => u32::from_le_bytes([s[0], s[1], s[2], s[3]]),
        None => 0,
    }
}
#[inline]
pub(crate) fn b32(b: &[u8], o: usize) -> u32 {
    match b.get(o..).and_then(|s| s.get(..4)) {
        Some(s) => u32::from_be_bytes([s[0], s[1], s[2], s[3]]),
        None => 0,
    }
}
#[inline]
pub(crate) fn b64(b: &[u8], o: usize) -> u64 {
    (b32(b, o) as u64) << 32 | b32(b, o + 4) as u64
}
#[inline]
pub(crate) fn p8(b: &mut [u8], o: usize, v: u8) {
    if let Some(x) = b.get_mut(o) {
        *x = v;
    }
}
#[inline]
pub(crate) fn p16(b: &mut [u8], o: usize, v: u16) {
    if let Some(s) = b.get_mut(o..).and_then(|s| s.get_mut(..2)) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
#[inline]
pub(crate) fn p32(b: &mut [u8], o: usize, v: u32) {
    if let Some(s) = b.get_mut(o..).and_then(|s| s.get_mut(..4)) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
#[inline]
pub(crate) fn pb32(b: &mut [u8], o: usize, v: u32) {
    if let Some(s) = b.get_mut(o..).and_then(|s| s.get_mut(..4)) {
        s.copy_from_slice(&v.to_be_bytes());
    }
}
#[inline]
pub(crate) fn pb64(b: &mut [u8], o: usize, v: u64) {
    pb32(b, o, (v >> 32) as u32);
    pb32(b, o + 4, v as u32);
}
