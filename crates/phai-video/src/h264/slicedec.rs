//! Decoding a slice's macroblocks (7.3.4, 8). (to come)
use super::dpb::RefPic;
use super::mb::MbInfo;
use super::params::{Pps, Sps};
use super::pic::Picture;
use super::slice::SliceHeader;
use super::Error;

pub struct SliceInput<'a> {
    pub sps: &'a Sps,
    pub pps: &'a Pps,
    pub h: &'a SliceHeader,
    pub rbsp: &'a [u8],
    pub pic: &'a mut Picture,
    pub mbs: &'a mut [MbInfo],
    pub slice_num: u32,
    pub structure: u8,
    pub lists: &'a [Vec<RefPic>; 2],
    pub cur_poc: [i32; 2],
    pub store_id: u32,
}

pub fn decode_slice(s: &mut SliceInput) -> Result<usize, Error> {
    let _ = s;
    Ok(0)
}

pub fn keep_motion(_pic: &mut Picture, _mbs: &[MbInfo], _structure: u8) {}
