use crate::phs_site::prelude::*;

pub struct Page {}

/// The lab runs WebAssembly (crate::phs_site::site::allow_wasm).
pub fn load(req: &Request, _db: &Db) -> Result<Page> {
    crate::phs_site::site::allow_wasm(req);
    Ok(Page {})
}
