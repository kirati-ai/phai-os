use crate::phs_site::prelude::*;

pub struct Page {
    pub now: u64,
    pub said: Some_,
    /// What became of the comment just sent, for a browser with no script.
    pub told: Option<&'static str>,
}

pub fn load(req: &Request, db: &Db) -> Result<Page> {
    people_only(req)?;
    let told = match req.query("sent") {
        Some("shown") => Some(Got::Shown),
        Some("held") => Some(Got::Held),
        Some("wait") => Some(Got::Wait),
        Some("full") => Some(Got::Full),
        Some("empty") => Some(Got::Empty),
        _ => None,
    };
    Ok(Page { now: now_ms(), said: newest(db)?, told: told.map(|g| words(req, g)) })
}

pub fn words(req: &Request, g: Got) -> &'static str {
    match g {
        Got::Shown => req.tr("ขอบคุณครับ ความเห็นขึ้นแล้ว", "Thank you. Your comment is up."),
        Got::Held => req.tr("ได้รับแล้วครับ ขอเราอ่านก่อน แล้วจะขึ้นหน้านี้", "Received. It will appear once we have read it."),
        Got::Empty => req.tr("เขียนอะไรสักหน่อยก่อนส่งนะครับ", "Please write something first."),
        Got::Wait => req.tr("ตอนนี้ส่งกันเยอะมาก อีกสัก 10 นาทีลองใหม่นะครับ", "Many comments right now. Please try again in 10 minutes."),
        Got::Full => req.tr("สมุดเต็มแล้วครับ ขอบคุณทุกคนมาก", "The book is full. Thank you, everyone."),
    }
}

form! {
    pub struct Say { side: Option<String>, say: Option<String>, site: Option<String> }
}

pub struct Told {
    pub ok: bool,
    pub words: String,
    pub said: Some_,
}
phs::impl_json!(Told { ok, words, said });

pub fn post_say(req: &Request, db: &Db, f: Say) -> Result<Reply> {
    people_only(req)?;
    // `site` is a field no person sees: what fills it is a program, told that all is well
    let got = if f.site.is_some_and(|s| !s.is_empty()) {
        Got::Held
    } else {
        let from = req.ip().map(phs::guard::bucket);
        leave(db, from, f.side.as_deref().unwrap_or(""), f.say.as_deref().unwrap_or(""))?
    };
    if req.header("x-say").is_some() {
        return Ok(Reply::json(&Told { ok: matches!(got, Got::Shown | Got::Held), words: words(req, got).into(), said: db.some(None)? }));
    }
    let to = match got { Got::Shown => "shown", Got::Held => "held", Got::Empty => "empty", Got::Wait => "wait", Got::Full => "full" };
    Ok(Reply::redirect(&format!("/?sent={to}#say-card")))
}
