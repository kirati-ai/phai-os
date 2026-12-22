use crate::phs_site::prelude::*;

/// `/comments?before=N`: the next comments, older than number N.
pub fn get(req: &Request, db: &Db) -> Result<Reply> {
    people_only(req)?;
    Ok(Reply::json(&db.some(req.query("before").and_then(|n| n.parse().ok()))?))
}
