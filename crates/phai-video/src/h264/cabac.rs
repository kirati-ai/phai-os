//! CABAC (9.3). (to come)
use super::bits::BitReader;
use super::slicedec::Ctx;
use super::Error;

fn not_yet() -> Error {
    Error::Bad("h264: CABAC not decoded yet")
}

pub struct Cabac;

impl Cabac {
    pub fn new(_r: &mut BitReader, _slice_type: u32, _idc: u32, _qp: i32) -> Result<Cabac, Error> {
        Err(not_yet())
    }
    pub fn pcm(&mut self, _r: &mut BitReader, _s: &mut [u32], _dy: u32, _dc: u32) -> Result<(), Error> {
        Err(not_yet())
    }
}

impl<'a, 'b> Ctx<'a, 'b> {
    pub fn cabac_skip_flag(&mut self) -> Result<bool, Error> { Err(not_yet()) }
    pub fn cabac_field_flag(&mut self) -> Result<bool, Error> { Err(not_yet()) }
    pub fn cabac_end_of_slice(&mut self) -> Result<bool, Error> { Err(not_yet()) }
    pub fn cabac_mb_type(&mut self) -> Result<u32, Error> { Err(not_yet()) }
    pub fn cabac_sub_mb_type(&mut self) -> Result<u32, Error> { Err(not_yet()) }
    pub fn cabac_ref_idx(&mut self, _l: usize, _b: usize) -> Result<u32, Error> { Err(not_yet()) }
    pub fn cabac_mvd(&mut self, _l: usize, _b: usize, _c: usize) -> Result<i32, Error> { Err(not_yet()) }
    pub fn cabac_cbp(&mut self) -> Result<u8, Error> { Err(not_yet()) }
    pub fn cabac_t8x8(&mut self) -> Result<bool, Error> { Err(not_yet()) }
    pub fn cabac_qp_delta(&mut self) -> Result<i32, Error> { Err(not_yet()) }
    pub fn cabac_ipred(&mut self) -> Result<i8, Error> { Err(not_yet()) }
    pub fn cabac_chroma_pred(&mut self) -> Result<u32, Error> { Err(not_yet()) }
    pub fn cabac_residual(&mut self, _l: &mut [i32], _s: usize, _e: usize, _m: usize, _c: u8, _b: usize) -> Result<u8, Error> { Err(not_yet()) }
}
