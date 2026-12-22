use crate::phs_site::prelude::*;

/// `/comments?before=N`: the next comments, older than number N; `/comments`: the newest, with the score.
pub fn get(req: &Request, db: &Db) -> Result<Reply> {
    people_only(req)?;
    // the newest, which every open page asks for now and then, are read once a second for everyone
    Ok(Reply::json(&match req.query("before").and_then(|n| n.parse().ok()) {
        None => newest(db)?,
        before => db.some(before)?,
    }))
}
