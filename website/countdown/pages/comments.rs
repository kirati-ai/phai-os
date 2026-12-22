use crate::phs_site::prelude::*;

/// `/comments?before=N`: the next comments, older than number N.
pub fn get(req: &Request, db: &Db) -> Result<Reply> {
    Ok(Reply::json(&db.some(req.query("before").and_then(|n| n.parse().ok()))?))
}
