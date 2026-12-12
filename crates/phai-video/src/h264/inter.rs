//! Inter prediction (8.4). (to come)
use super::slicedec::{Ctx, MbParse};
use super::Error;

impl<'a, 'b> Ctx<'a, 'b> {
    pub fn skip_mb(&mut self) -> Result<(), Error> {
        Err(Error::Bad("h264: inter prediction not decoded yet"))
    }
    pub fn inter_mb(&mut self, _p: &MbParse) -> Result<(), Error> {
        Err(Error::Bad("h264: inter prediction not decoded yet"))
    }
}
