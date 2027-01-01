use crate::phs_site::prelude::*;

/// Where the home page stood while / counted down: links kept from that day go to it.
pub fn get(_req: &Request, _db: &Db) -> Result<Reply> {
    Ok(Reply::redirect("/"))
}
