//! phai-os.monrak.net while it counts down (tools/deploy.sh --countdown): the comments people leave.
//!
//! Kept by Phai SQL in the site's data folder (`comments.phdb`): a comment is shown at once (state 1), held for the
//! owner to read first (0), or hidden since (2: tools/comments.sh, on the server). No address of anyone is written.

use phs::prelude::*;
use phai_sql::{Database, Value};
use std::collections::VecDeque;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many comments one answer gives.
pub const STEP: usize = 30;
/// Letters in a comment.
pub const SAY: usize = 500;
/// No more comments than this are kept: at the longest, some 160 MB.
const FULL: i64 = 100_000;
/// From one address, and from everyone, in ten minutes. An address can be a whole school or a phone company.
const ONE: usize = 8;
const EVERYONE: usize = 1500;
const WINDOW: Duration = Duration::from_secs(600);

pub fn site_name() -> &'static str {
    t("ระบบปฏิบัติการไผ่ · Phai OS")
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Clone)]
pub struct Said {
    pub id: i64,
    pub at: i64,
    /// Whom they cheer for: one of [`SIDES`], or nothing.
    pub side: String,
    pub say: String,
}
phs::impl_json!(Said { id, at, side, say });

/// The owner or the AI (the owner, 2026-12-22: who comments says whose side they cheer for).
pub const SIDES: [&str; 2] = ["boss", "ai"];

/// What the form sent, only if it is a side.
pub fn side(sent: &str) -> &'static str {
    SIDES.into_iter().find(|s| *s == sent).unwrap_or("")
}

#[derive(Clone)]
pub struct Some_ {
    pub count: i64,
    /// Comments shown that cheer for each side.
    pub boss: i64,
    pub ai: i64,
    pub items: Vec<Said>,
    pub more: bool,
}
phs::impl_json!(Some_ { count, boss, ai, items, more });

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Got {
    Shown,
    Held,
    Empty,
    Wait,
    Full,
}

/// One connection for each of the server's threads (phs opens it with [`open_db`]).
pub struct Db(Database);

/// What is counted in memory alone, for all threads: who sent in the last ten minutes, the last words sent.
#[derive(Default)]
pub struct Gate {
    last: VecDeque<String>,
    sent: VecDeque<(Instant, Option<IpAddr>)>,
}

impl Gate {
    /// Whether one more may come from here now. Counted when it may, before it is kept: many at once cannot pass together.
    fn pass(&mut self, now: Instant, from: Option<IpAddr>) -> bool {
        while self.sent.front().is_some_and(|(t, _)| now.duration_since(*t) > WINDOW) {
            self.sent.pop_front();
        }
        let ok = self.sent.len() < EVERYONE && self.sent.iter().filter(|(_, ip)| *ip == from).count() < ONE;
        if ok {
            self.sent.push_back((now, from));
        }
        ok
    }

    /// Whether these words were sent lately (a few letters are alike by nature), and they are remembered.
    fn again(&mut self, plain: String) -> bool {
        let was = plain.chars().count() > 12 && self.last.contains(&plain);
        self.last.push_back(plain);
        if self.last.len() > 500 {
            self.last.pop_front();
        }
        was
    }
}

// phs-audit: ok counts of the last ten minutes, for every request together, bounded by EVERYONE
static GATE: Mutex<Gate> = Mutex::new(Gate { last: VecDeque::new(), sent: VecDeque::new() });

pub fn open_db() -> Result<Db> {
    let dir = std::env::var_os("PHS_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("data"));
    std::fs::create_dir_all(&dir)?;
    open_at(&dir.join("comments.phdb"))
}

fn open_at(path: &Path) -> Result<Db> {
    // phs-audit: ok one thread at a time makes the file; it holds no request's data
    static MAKING: Mutex<()> = Mutex::new(());
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    let db = if path.exists() { Database::open_writable(path)? } else { Database::create(path)? };
    // another connection writing (or the newer version of this program) is waited for, not an error
    db.set_busy_timeout(5000);
    db.execute(
        // `who`: whom they cheer for (SIDES), empty: neither
        "CREATE TABLE IF NOT EXISTS said (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, state INTEGER NOT NULL, who TEXT NOT NULL, say TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS said_state ON said (state, id);
         CREATE INDEX IF NOT EXISTS said_side ON said (state, who);",
        &[],
    )?;
    Ok(Db(db))
}

impl Db {
    fn number(&self, sql: &str) -> Result<i64> {
        let q = self.0.query(sql, &[])?;
        Ok(match q.rows.first().and_then(|r| r.first()) {
            Some(Value::Integer(n)) => *n,
            _ => 0,
        })
    }

    /// The newest first; `before`: those older than this number.
    pub fn some(&self, before: Option<i64>) -> Result<Some_> {
        // phs-audit: ok one constant text, every value a parameter
        let q = self.0.query(
            "SELECT id, at, who, say FROM said WHERE state = 1 AND id < ? ORDER BY id DESC LIMIT ?",
            &[before.unwrap_or(i64::MAX).into(), (STEP as i64 + 1).into()],
        )?;
        let mut items: Vec<Said> = Vec::new();
        for r in q.rows.iter() {
            let int = |i: usize| if let Value::Integer(n) = &r[i] { *n } else { 0 };
            let text = |i: usize| if let Value::Text(s) = &r[i] { s.to_string() } else { String::new() };
            items.push(Said { id: int(0), at: int(1), side: side(&text(2)).into(), say: text(3) });
        }
        let more = items.len() > STEP;
        items.truncate(STEP);
        Ok(Some_ {
            count: self.number("SELECT count(*) FROM said WHERE state = 1")?,
            boss: self.number("SELECT count(*) FROM said WHERE state = 1 AND who = 'boss'")?,
            ai: self.number("SELECT count(*) FROM said WHERE state = 1 AND who = 'ai'")?,
            items,
            more,
        })
    }

    pub fn add(&self, gate: &Mutex<Gate>, now: Instant, from: Option<IpAddr>, for_: &str, say: &str) -> Result<Got> {
        let say = clean(say, SAY);
        if say.is_empty() {
            return Ok(Got::Empty);
        }
        let again = {
            let mut g = gate.lock().unwrap_or_else(|e| e.into_inner());
            if !g.pass(now, from) {
                return Ok(Got::Wait);
            }
            g.again(bare(&say))
        };
        if self.number("SELECT count(*) FROM said")? >= FULL {
            return Ok(Got::Full);
        }
        let held = again || doubtful(&say);
        let state: i64 = if held { 0 } else { 1 };
        self.0.execute(
            "INSERT INTO said (at, state, who, say) VALUES (?, ?, ?, ?)",
            &[(now_ms() as i64).into(), state.into(), side(for_).into(), say.as_str().into()],
        )?;
        Ok(if held { Got::Held } else { Got::Shown })
    }
}

// phs-audit: ok the same public words for everyone
static KEPT: Mutex<Option<(Instant, Some_)>> = Mutex::new(None);

/// The first comments, read again once a second at most: thousands looking at the page are one question to the database.
pub fn newest(db: &Db) -> Result<Some_> {
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, s)) = &*k {
        if at.elapsed() < Duration::from_secs(1) {
            return Ok(s.clone());
        }
    }
    let s = db.some(None)?;
    *k = Some((Instant::now(), s.clone()));
    Ok(s)
}

pub fn leave(db: &Db, from: Option<IpAddr>, for_: &str, say: &str) -> Result<Got> {
    let got = db.add(&GATE, Instant::now(), from, for_, say)?;
    // the one who sent it sees it on the next page
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(got)
}

/// A mark that sits on the letter before it.
fn mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{483}'..='\u{489}' | '\u{610}'..='\u{61a}' | '\u{64b}'..='\u{65f}' | '\u{e31}' | '\u{e34}'..='\u{e3a}' | '\u{e47}'..='\u{e4e}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}')
}

/// The words as they are kept: no control or direction characters, at most three marks on a letter, no more than one
/// empty line in a row and eight lines in all, `most` letters.
fn clean(s: &str, most: usize) -> String {
    let (mut out, mut marks, mut lines, mut turns) = (String::new(), 0, 0, 0);
    let mut n = 0;
    for c in s.trim().replace("\r\n", "\n").chars() {
        let c = if c == '\r' { '\n' } else if c == '\t' { ' ' } else { c };
        if c == '\n' {
            turns += 1;
            lines += 1;
            if turns > 2 || lines > 7 {
                continue;
            }
        } else if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}') {
            continue;
        } else {
            turns = 0;
        }
        marks = if mark(c) { marks + 1 } else { 0 };
        if marks > 3 {
            continue;
        }
        n += 1;
        if n > most {
            break;
        }
        out.push(c);
    }
    // letters that show nothing are no comment
    if out.chars().all(|c| c.is_whitespace() || mark(c) || matches!(c, '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{3164}' | '\u{ad}')) {
        return String::new();
    }
    out.trim().to_string()
}

/// Letters and digits alone, small, a letter repeated only once: what is looked through for words.
fn bare(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c { '๐'..='๙' => char::from(b'0' + (c as u32 - '๐' as u32) as u8), c => c };
        if (c.is_alphanumeric() || mark(c)) && !(out.ends_with(c) && !c.is_ascii_digit()) {
            out.push(c);
        }
    }
    out
}

/// Words that wait for the owner to read them: a link, an address or telephone number of someone, abuse, gambling.
fn doubtful(s: &str) -> bool {
    let low = s.to_lowercase();
    if low.contains("://") || low.contains("www.") || low.contains('@') {
        return true;
    }
    // name.xx: a dot with letters on both sides, the last part two to ten of a to z
    for w in low.split(|c: char| c.is_whitespace() || matches!(c, '/' | ',' | '(' | ')' | ':' | '?' | '!')) {
        if let Some((a, b)) = w.trim_matches('.').rsplit_once('.') {
            let ends_a = a.chars().last().is_some_and(char::is_alphanumeric);
            let file = matches!(b, "exe" | "iso" | "txt" | "md" | "rs" | "js" | "pdf" | "docx" | "xlsx" | "zip");
            if ends_a && !file && (2..=10).contains(&b.len()) && b.bytes().all(|c| c.is_ascii_lowercase()) {
                return true;
            }
        }
    }
    let b = bare(s);
    let mut run = 0;
    for c in b.chars() {
        run = if c.is_ascii_digit() { run + 1 } else { 0 };
        if run >= 9 {
            return true;
        }
    }
    const WORDS: &[&str] = &[
        "ควย", "เย็ด", "เหี้ย", "ไอ้สัตว์", "ไอสัตว์", "ไอ้สัส", "อีดอก", "อีสัส", "หน้าหี", "แตดแม่", "พ่อมึงตาย", "แม่มึงตาย", "เครดิตฟรี", "สล็อต", "บาคาร่า", "แทงบอล", "คาสิโน",
        "หวยออนไลน์", "เว็บพนัน", "เว็บตรง", "ฝากถอน", "ปล่อยกู้", "เงินกู้", "แอดไลน์", "รับงานเสียว", "fuck", "shit", "bitch", "cunt", "niger", "fagot", "casino", "porn", "viagra", "slotonline",
    ];
    WORDS.iter().any(|w| b.contains(&bare(w)))
}

/// The AI crawlers and the programs' own browsers that say who they are (public/robots.txt asks them too). One that
/// calls itself a person's browser is not known by this: what it can send is held down by the Gate.
/// What makes the card of a shared link (facebookexternalhit, Line) is let in.
const AI: &[&str] = &[
    "gptbot",
    "chatgpt-user",
    "oai-searchbot",
    "claudebot",
    "claude-user",
    "claude-searchbot",
    "claude-web",
    "anthropic-ai",
    "ccbot",
    "perplexitybot",
    "perplexity-user",
    "bytespider",
    "amazonbot",
    "meta-externalagent",
    "meta-externalfetcher",
    "facebookbot",
    "cohere-ai",
    "cohere-training-data-crawler",
    "diffbot",
    "duckassistbot",
    "mistralai-user",
    "youbot",
    "ai2bot",
    "imagesiftbot",
    "omgilibot",
    "omgili",
    "timpibot",
    "petalbot",
    "deepseekbot",
    "grokbot",
    "xai-bot",
    "google-cloudvertexbot",
    "googleother",
    "gemini-deep-research",
    "iaskspider",
    "pangubot",
    "kangaroo",
    "webzio-extended",
    "icc-crawler",
    "scrapy",
    "python-requests",
    "python-httpx",
    "aiohttp",
    "headlesschrome",
    "phantomjs",
];

pub fn is_ai(agent: Option<&str>) -> bool {
    let a = agent.unwrap_or("").to_ascii_lowercase();
    a.trim().is_empty() || AI.iter().any(|n| a.contains(n))
}

/// Before anything is read or kept: no AI here (the owner, 2026-12-22), answered as if there were no page.
pub fn people_only(req: &Request) -> Result<()> {
    if is_ai(req.header("user-agent")) { Err(not_found()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_db(name: &str) -> (PathBuf, Db) {
        let p = std::env::temp_dir().join(format!("phai-comments-{}-{name}.phdb", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let db = open_at(&p).unwrap();
        (p, db)
    }
    fn ip(n: u32) -> Option<IpAddr> {
        Some(IpAddr::V4(n.into()))
    }

    #[test]
    fn ai_is_turned_away_and_people_are_not() {
        for a in ["Mozilla/5.0 (compatible; GPTBot/1.2; +https://openai.com/gptbot)", "CLAUDEBOT/1.0", "python-requests/2.31", "", " "] {
            assert!(is_ai(Some(a)), "{a}");
        }
        assert!(is_ai(None));
        for a in [
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36",
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148 Safari/604.1 Line/14.0",
            "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0",
            "facebookexternalhit/1.1", "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
        ] {
            assert!(!is_ai(Some(a)), "{a}");
        }
    }

    #[test]
    fn ordinary_words_show_at_once_and_doubtful_ones_wait() {
        for s in ["สวยมากครับ รอโหลดอยู่", "ใช้กับ RAM 2 GB ได้ไหม", "Looking forward to it!", "Phai OS 1.0.0 มาแล้ว", "จะเอาไปลง PC ปี 2012", "ดีมากกกกกก 555555", "ไฟล์ .iso โหลดที่ไหน", "phai.iso ใหญ่แค่ไหน", "สัตว์เลี้ยงของผมชอบไผ่", "Merry Christmas...", "ดี.ชอบ", "<b>x</b><script>alert(1)</script>"] {
            assert!(!doubtful(s), "{s}");
        }
        for s in ["ดูที่ https://x.example", "www.x.example", "มาที่ slot88.com เลย", "line.me/ti/p", "me@x.example", "โทร 081-234-5678", "โทร ๐๘๑๒๓๔๕๖๗๘", "เ ค ร ดิ ต ฟ รี", "สล็อตตต", "FUUUCK", "เหี้\u{200b}ย"] {
            assert!(doubtful(s), "{s}");
        }
    }

    #[test]
    fn words_are_cleaned() {
        assert_eq!(clean("  ก\u{202e}ข\u{0}\tค  ", 40), "กข ค");
        assert_eq!(clean("\u{200b}\u{200b} \n ", 40), "");
        assert_eq!(clean("a\r\n\r\n\r\n\r\nb", 40), "a\n\nb");
        assert_eq!(clean(&"\nx".repeat(50), 500).lines().count(), 8);
        assert_eq!(clean(&format!("ก{}", "\u{e48}".repeat(90)), 500).chars().count(), 4);
        assert_eq!(clean(&"ก".repeat(9000), SAY).chars().count(), SAY);
        assert_eq!(clean("ที่นี่ผู้ใหญ่", 40), "ที่นี่ผู้ใหญ่");
    }

    #[test]
    fn kept_shown_hidden_and_paged() {
        let (p, b) = a_db("kept");
        let g = Mutex::new(Gate::default());
        let t = Instant::now();
        let odd = "'); DROP TABLE said; --\n<b>\\สอง";
        assert_eq!(b.add(&g, t, ip(1), "ai", odd).unwrap(), Got::Shown);
        assert_eq!(b.add(&g, t, ip(1), "boss", "ดู https://x.example").unwrap(), Got::Held);
        assert_eq!(b.add(&g, t, ip(1), "", " \n ").unwrap(), Got::Empty);
        let c = open_at(&p).unwrap();
        let s = c.some(None).unwrap();
        assert_eq!((s.count, s.boss, s.ai, s.items[0].side.as_str(), s.items[0].say.as_str(), s.more), (1, 0, 1, "ai", odd, false));
        c.0.execute("UPDATE said SET state = 1 WHERE id = 2; UPDATE said SET state = 2 WHERE id = 1;", &[]).unwrap();
        assert_eq!(b.some(None).unwrap().items.iter().map(|x| x.id).collect::<Vec<_>>(), [2]);
        c.0.execute("UPDATE said SET state = 2", &[]).unwrap();
        for i in 0..70 {
            assert_eq!(b.add(&g, t, ip(100 + i), ["boss", "ai", "<b>", ""][i as usize % 4], &format!("ความเห็น {i}")).unwrap(), Got::Shown);
        }
        let (mut seen, mut before) = (0, None);
        loop {
            let s = b.some(before).unwrap();
            assert_eq!((s.count, s.boss, s.ai), (70, 18, 18));
            seen += s.items.len();
            before = s.items.last().map(|x| x.id);
            if !s.more {
                break;
            }
        }
        assert_eq!(seen, 70);
        drop((b, c));
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn a_flood_is_stopped_and_ends() {
        let mut g = Gate::default();
        let t = Instant::now();
        for _ in 0..ONE {
            assert!(g.pass(t, ip(1)));
        }
        assert!(!g.pass(t, ip(1)) && g.pass(t, ip(2)));
        assert!(g.pass(t + WINDOW + Duration::from_secs(1), ip(1)));
        assert!(!g.again(bare("ข้อความเดียวกันส่งซ้ำไปเรื่อยๆ")) && g.again(bare("ข้อความเดียวกัน ส่งซ้ำไปเรื่อยๆ!!")));
        assert!(!g.again(bare("สวยมาก")) && !g.again(bare("สวยมาก")));
        for i in 0..EVERYONE as u32 + 5 {
            g.pass(t, ip(1000 + i));
            g.again(format!("{i}"));
        }
        assert!(!g.pass(t, ip(9)));
        assert!(g.sent.len() <= EVERYONE && g.last.len() <= 500);
    }

    /// Eight connections write while others read, as the server's threads (and its newer version) do: none is lost.
    #[test]
    fn many_at_once_lose_nothing() {
        let (p, b) = a_db("many");
        let t = Instant::now();
        std::thread::scope(|s| {
            for w in 0..8u32 {
                let p = &p;
                s.spawn(move || {
                    let g = Mutex::new(Gate::default());
                    let db = open_at(p).unwrap();
                    for i in 0..50 {
                        assert_eq!(db.add(&g, t, ip(i), "boss", &format!("{w} {i}")).unwrap(), Got::Shown);
                        db.some(None).unwrap();
                    }
                });
            }
        });
        assert_eq!(b.some(None).unwrap().count, 400);
        drop(b);
        std::fs::remove_file(&p).unwrap();
    }
}
