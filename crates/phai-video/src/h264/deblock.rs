//! The deblocking filter (8.7). (to come)
use super::mb::MbInfo;
use super::params::Sps;
use super::pic::Picture;
use super::DbkSlice;

pub fn deblock_picture(_pic: &mut Picture, _mbs: &[MbInfo], _slices: &[DbkSlice], _sps: &Sps, _structure: u8, _mbaff: bool) {}
