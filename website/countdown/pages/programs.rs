use crate::phs_site::prelude::*;

/// Closed until the grove opens: the countdown.
pub fn get(_req: &Request, _db: &Db) -> Result<Reply> {
    Ok(Reply::redirect("/"))
}
