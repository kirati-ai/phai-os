//! One client's connection, as messages in and messages out (no socket here, so all of it is
//! tested on any machine): NEGOTIATE once, SESSION_SETUP with SPNEGO and NTLMv2 (MS-SMB2
//! 3.3.5.5), signed answers, LOGOFF and ECHO. A request in a session must come signed and right
//! (3.3.5.2.4). The shares and their files: `conn_files.rs` (docs/smb.md ส3).

use crate::der::{self, state, Token};
use crate::negotiate::{self, dialect, sign, Agreed, Offer, Preauth};
use crate::ntlm;
use crate::seal::Sealer;
use crate::sign::Signer;
use crate::wire::{self, cmd, flags, status, u16_at, u64_at, Header, HEADER};
use std::collections::HashMap;
use std::sync::Arc;

/// What the server is: its name, its GUID, and the people who may sign in.
pub struct Config {
    /// The machine's name (NetBIOS: 15 letters at most, put in capitals).
    pub name: String,
    pub guid: [u8; 16],
    /// Each person allowed to use the shares, by login (`phai_sys::login`): their NT hash.
    pub users: HashMap<String, [u8; 16]>,
    /// The shares.
    pub shares: Vec<crate::share::ShareDef>,
    /// What a person (small letters) may do in a share, by its name.
    pub access: Box<dyn Fn(&str, &str) -> crate::share::Access + Send + Sync>,
    /// A person's Linux ids (uid, gid, groups), to work as them; None: no account here.
    pub ids: Box<dyn Fn(&str) -> Option<(u32, u32, Vec<u32>)> + Send + Sync>,
    /// The byte-range locks of every connection.
    pub locks: Arc<crate::lock::Locks>,
    /// The wrong passwords of every connection.
    pub tries: Arc<crate::tries::Tries>,
    /// Every session must be encrypted (SMB 3 only; a 2.x client or one without a cipher in
    /// common is refused at sign-in, as RejectUnencryptedAccess says).
    pub encrypt: bool,
}

#[path = "conn_files.rs"]
mod files;

/// Where random bytes come from (the operating system's; a fixed one in tests).
pub type Rng = fn(&mut [u8]);

/// The most sessions on one connection: one per person is usual; thousands is an attack.
const MAX_SESSIONS: usize = 64;
/// The most credits granted at once.
const MAX_CREDITS: u16 = 128;

enum Session {
    /// Signing in: NTLM's messages so far, for the MIC and the next step.
    Pending { spnego: bool, mech_list: Vec<u8>, ntlm: Option<(u32, [u8; 8], Vec<u8>, Vec<u8>)>, preauth: Preauth },
    /// Signed in.
    Valid { user: String, signer: Signer, seal: Option<Sealer>, encrypt: bool },
}

/// What to do after a message.
#[derive(Debug, PartialEq, Eq)]
pub enum Out {
    Send(Vec<u8>),
    Close,
    /// Nothing to send (a CANCEL has no answer).
    Nothing,
}

pub struct Connection {
    cfg: Arc<Config>,
    rng: Rng,
    agreed: Option<Agreed>,
    /// An SMB1 negotiate was answered "2.???": SMB2's own NEGOTIATE comes next.
    wildcard: bool,
    preauth: Preauth,
    sessions: HashMap<u64, Session>,
    trees: HashMap<u32, files::Tree>,
    opens: HashMap<u64, files::Open>,
    /// The `srvsvc` pipes open on IPC$ (ส4), by file id (from the same numbers as `opens`).
    pipes: HashMap<u64, files::PipeOpen>,
    next_tree: u32,
    next_file: u64,
    /// Whose file identity this thread has now (None: root's).
    acting: Option<String>,
    /// In a compound of related messages: the file the last CREATE opened, and the status of a
    /// CREATE that failed (the related ones after it fail the same way, 3.3.5.2.7.2).
    last_file: Option<u64>,
    chain_failed: Option<u32>,
    /// The session whose sealed message is being answered (its answer is sealed too).
    sealed_in: Option<u64>,
    /// What happened that a log should say (a sign-in, a refusal), taken by the caller.
    pub events: Vec<String>,
    /// Where the client is (none in tests that need none: its tries are not counted), and the time in seconds.
    pub peer: Option<std::net::IpAddr>,
    pub clock: fn() -> u64,
    /// A password was wrong: the answer waits a second.
    pub slow: bool,
    /// CHANGE_NOTIFY: the folders watched, the requests waiting, the last async id given, the
    /// request just parked by `files`, and final answers to send (with the session to seal for).
    watcher: crate::watch::Watcher,
    pending: Vec<files::Pending>,
    next_async: u64,
    parked: Option<(u64, u32)>,
    outbox: Vec<(Vec<u8>, Option<u64>)>,
}

fn body_of(status_: u32, body: &[u8]) -> Vec<u8> {
    if status_ == status::SUCCESS || status_ == status::MORE_PROCESSING_REQUIRED || body.len() > 9 {
        body.to_vec()
    } else {
        wire::error_body().to_vec()
    }
}

impl Connection {
    pub fn new(cfg: Arc<Config>, rng: Rng) -> Connection {
        Connection { cfg, rng, agreed: None, wildcard: false, preauth: Preauth::default(), sessions: HashMap::new(), trees: HashMap::new(), opens: HashMap::new(), pipes: HashMap::new(), next_tree: 1, next_file: 1, acting: None, last_file: None, chain_failed: None, sealed_in: None, events: Vec::new(), peer: None, clock: || 0, slow: false, watcher: Default::default(), pending: Vec::new(), next_async: 0, parked: None, outbox: Vec::new() }
    }

    /// The descriptor that becomes readable when a watched folder changes (None: none watched).
    pub fn watch_fd(&self) -> Option<i32> {
        self.watcher.fd()
    }

    /// The watched folders' changes read and given to the requests waiting on them; their
    /// answers wait in `outgoing`.
    pub fn changes(&mut self) {
        let r = self.watcher.read();
        self.take(r);
        self.fire();
    }

    /// Messages to send that answer no message just received (CHANGE_NOTIFY's final answers),
    /// sealed now with their session's keys when asked sealed (so nonces stay in order).
    pub fn outgoing(&mut self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for (m, seal) in std::mem::take(&mut self.outbox) {
            match seal {
                None => out.push(m),
                Some(sid) => {
                    if let Some(Session::Valid { seal: Some(s), .. }) = self.sessions.get_mut(&sid) {
                        out.push(s.seal(&m, sid));
                    }
                }
            }
        }
        out
    }

    fn random<const N: usize>(&self) -> [u8; N] {
        let mut b = [0u8; N];
        (self.rng)(&mut b);
        b
    }

    /// The signer of a signed-in session.
    fn signer(&self, session: u64) -> Option<Signer> {
        match self.sessions.get(&session) {
            Some(Session::Valid { signer, .. }) => Some(signer.clone()),
            _ => None,
        }
    }

    /// One message (or a compound of them) from the client.
    pub fn handle(&mut self, msg: &[u8]) -> Out {
        if msg.starts_with(&wire::PROTOCOL_TRANSFORM) {
            // a sealed message: opened with its session's keys, answered sealed (3.3.5.2.1.1);
            // one that does not open ends the connection
            let Some(sid) = crate::seal::session_of(msg) else { return Out::Close };
            let Some(Session::Valid { seal: Some(sealer), .. }) = self.sessions.get(&sid) else { return Out::Close };
            let mut sealer = sealer.clone();
            let Some(plain) = sealer.open(msg) else {
                self.events.push(format!("a sealed message of session {sid:#x} did not open"));
                return Out::Close;
            };
            if plain.starts_with(&wire::PROTOCOL_TRANSFORM) || plain.starts_with(&wire::PROTOCOL1) {
                return Out::Close;
            }
            self.sealed_in = Some(sid);
            let out = self.handle(&plain);
            self.sealed_in = None;
            return match out {
                Out::Send(m) => {
                    // the session may have ended in it (LOGOFF): its keys were kept for this answer
                    let sealed = sealer.seal(&m, sid);
                    if let Some(Session::Valid { seal: Some(s), .. }) = self.sessions.get_mut(&sid) {
                        *s = sealer;
                    }
                    Out::Send(sealed)
                }
                o => o,
            };
        }
        if msg.starts_with(&wire::PROTOCOL1) {
            if self.agreed.is_some() || self.wildcard {
                return Out::Close;
            }
            let offer = self.offer();
            return match negotiate::smb1(msg) {
                Some(dialect::WILDCARD) => {
                    self.wildcard = true;
                    Out::Send(negotiate::smb1_answer(dialect::WILDCARD, &offer))
                }
                Some(d) => {
                    self.agreed = Some(Agreed { dialect: d, signing: sign::HMAC_SHA256, cipher: 0, client_guid: [0; 16], client_security_mode: 0, client_capabilities: 0 });
                    Out::Send(negotiate::smb1_answer(d, &offer))
                }
                None => Out::Close,
            };
        }
        // each message of a compound (3.3.5.2.7), answered in one compound
        let mut parts: Vec<(Vec<u8>, Option<Signer>)> = Vec::new();
        let mut at = 0;
        let mut prev: Option<(u64, u32)> = None;
        self.last_file = None;
        self.chain_failed = None;
        loop {
            let Some(mut h) = Header::parse(&msg[at..]) else { return Out::Close };
            let end = if h.next_command == 0 { msg.len() } else { at + h.next_command as usize };
            // a part shorter than its own header (NextCommand 8 to 56) ends the connection: every
            // command reads its body from HEADER on (phai-fuzz found it, tests/fuzz/)
            if end <= at || end > msg.len() || end - at < HEADER || (h.next_command != 0 && h.next_command % 8 != 0) {
                return Out::Close;
            }
            // a related message takes the session and tree of the one before it (3.3.5.2.7.2)
            let related = h.flags & flags::RELATED_OPERATIONS != 0 && prev.is_some();
            if let (true, Some((s, t))) = (related, prev) {
                h.session_id = s;
                h.tree_id = t;
            } else {
                self.last_file = None;
                self.chain_failed = None;
            }
            // CANCEL has no answer of its own (2.2.30): the request it names answers CANCELLED
            if h.command == cmd::CANCEL {
                self.cancel(&h);
                prev = Some((h.session_id, h.tree_id));
            } else {
                match self.one(&h, &msg[at..end], related) {
                    Some(r) => {
                        // a TREE_CONNECT's new tree is the next related message's
                        let tid = if h.command == cmd::TREE_CONNECT { Header::parse(&r.0).map(|a| a.tree_id).unwrap_or(h.tree_id) } else { h.tree_id };
                        prev = Some((h.session_id, tid));
                        parts.push(r);
                    }
                    None => return Out::Close,
                }
            }
            if h.next_command == 0 {
                break;
            }
            at = end;
        }
        let n = parts.len();
        if n == 0 {
            return Out::Nothing;
        }
        let mut out = Vec::new();
        for (i, (mut m, signer)) in parts.into_iter().enumerate() {
            if i + 1 < n {
                while m.len() % 8 != 0 {
                    m.push(0);
                }
                let next = m.len() as u32;
                m[20..24].copy_from_slice(&next.to_le_bytes());
            }
            // a sealed answer is not signed as well (3.3.4.1.1)
            if let (Some(s), None) = (signer, self.sealed_in) {
                s.sign(&mut m);
            }
            out.extend_from_slice(&m);
        }
        Out::Send(out)
    }

    fn offer(&self) -> Offer {
        Offer { guid: self.cfg.guid, now: crate::filetime_now(), salt: self.random() }
    }

    /// An answer: the header for `h` with `status_`, the body, and who signs it.
    fn reply(&self, h: &Header, status_: u32, body: &[u8], signer: Option<Signer>) -> Option<(Vec<u8>, Option<Signer>)> {
        let a = h.answer(status_, h.credits.clamp(1, MAX_CREDITS));
        Some((wire::message(&a, &body_of(status_, body)), signer))
    }

    /// One message: its answer and its signer, or None to end the connection.
    fn one(&mut self, h: &Header, msg: &[u8], related: bool) -> Option<(Vec<u8>, Option<Signer>)> {
        if h.flags & flags::SERVER_TO_REDIR != 0 {
            return None;
        }
        if h.command == cmd::NEGOTIATE {
            if self.agreed.is_some() {
                return None; // a second NEGOTIATE: 3.3.5.3 says disconnect
            }
            let req = match negotiate::parse(msg) {
                Ok(r) => r,
                Err(s) => return self.reply(h, s, &[], None),
            };
            return match negotiate::answer(&req, &self.offer()) {
                Ok((agreed, body)) => {
                    let mut a = h.answer(status::SUCCESS, h.credits.clamp(1, MAX_CREDITS));
                    a.session_id = 0;
                    let resp = wire::message(&a, &body);
                    if agreed.dialect == dialect::SMB311 {
                        self.preauth.add(msg);
                        self.preauth.add(&resp);
                    }
                    self.events.push(format!("dialect {:#06x}, signing {}", agreed.dialect, agreed.signing));
                    self.agreed = Some(agreed);
                    Some((resp, None))
                }
                Err(s) => self.reply(h, s, &[], None),
            };
        }
        self.agreed.as_ref()?;
        if h.command == cmd::SESSION_SETUP {
            return self.session_setup(h, msg);
        }
        // everything else belongs to a signed-in session, and comes signed or sealed
        let Some(signer) = self.signer(h.session_id) else {
            return self.reply(h, status::USER_SESSION_DELETED, &[], None);
        };
        match self.sealed_in {
            // sealed for another session than the message names: 3.3.5.2.1.1 says disconnect
            Some(s) if s != h.session_id => return None,
            Some(_) => {}
            None if matches!(self.sessions.get(&h.session_id), Some(Session::Valid { encrypt: true, .. })) => {
                self.events.push(format!("a message of session {:#x} not sealed, and it must be", h.session_id));
                return self.reply(h, status::ACCESS_DENIED, &[], Some(signer));
            }
            None => {}
        }
        if self.sealed_in.is_none() && !signer.verify(msg) {
            self.events.push(format!("a message of session {:#x} with a wrong or no signature", h.session_id));
            return self.reply(h, status::ACCESS_DENIED, &[], None);
        }
        match h.command {
            cmd::ECHO => self.reply(h, status::SUCCESS, &[4, 0, 0, 0], Some(signer)),
            cmd::LOGOFF => {
                let r = self.reply(h, status::SUCCESS, &[4, 0, 0, 0], Some(signer));
                if let Some(Session::Valid { user, .. }) = self.sessions.remove(&h.session_id) {
                    self.events.push(format!("{user} signed out"));
                }
                self.forget_session(h.session_id);
                r
            }
            c => {
                if related && self.chain_failed.is_some() {
                    return self.reply(h, self.chain_failed.unwrap(), &[], Some(signer));
                }
                let (st, body, tid) = self.files(c, h.session_id, h.tree_id, msg, self.last_file)?;
                // CHANGE_NOTIFY waiting: the interim answer (3.3.4.2), async, never signed
                if st == status::PENDING {
                    let Some(id) = self.park(h.session_id, h.message_id) else { return self.reply(h, status::INVALID_PARAMETER, &[], Some(signer)) };
                    let mut a = h.answer(status::PENDING, h.credits.clamp(1, MAX_CREDITS));
                    a.flags |= flags::ASYNC_COMMAND;
                    a.async_id = id;
                    return Some((wire::message(&a, &wire::error_body()), None));
                }
                if c == cmd::CREATE {
                    if st == status::SUCCESS {
                        self.last_file = u64_at(&body, 64 + 8);
                    } else {
                        self.chain_failed = Some(st);
                    }
                }
                let mut a = h.answer(st, h.credits.clamp(1, MAX_CREDITS));
                if let Some(t) = tid {
                    a.tree_id = t;
                }
                Some((wire::message(&a, &body_of(st, &body)), Some(signer)))
            }
        }
    }

    /// SESSION_SETUP (2.2.5, 3.3.5.5): two rounds of NTLM inside SPNEGO.
    fn session_setup(&mut self, h: &Header, msg: &[u8]) -> Option<(Vec<u8>, Option<Signer>)> {
        let b = &msg[HEADER..];
        let bad = |s: &Self| s.reply(h, status::INVALID_PARAMETER, &[], None);
        if u16_at(b, 0) != Some(25) {
            return bad(self);
        }
        if b.get(2).is_some_and(|f| f & 0x01 != 0) {
            return self.reply(h, status::REQUEST_NOT_ACCEPTED, &[], None); // binding a channel: no multichannel
        }
        let (Some(off), Some(len)) = (u16_at(b, 12), u16_at(b, 14)) else { return bad(self) };
        let Some(blob) = msg.get(off as usize..off as usize + len as usize) else { return bad(self) };
        let dialect = self.agreed.as_ref()?.dialect;
        let signing = self.agreed.as_ref()?.signing;

        // a new session, or the next step of one
        let sid = if h.session_id == 0 {
            if self.sessions.len() >= MAX_SESSIONS {
                return self.reply(h, status::INSUFFICIENT_RESOURCES, &[], None);
            }
            let mut sid;
            loop {
                sid = u64::from_le_bytes(self.random()) & 0x7fff_ffff_ffff_ffff;
                if sid != 0 && !self.sessions.contains_key(&sid) {
                    break;
                }
            }
            self.sessions.insert(sid, Session::Pending { spnego: true, mech_list: Vec::new(), ntlm: None, preauth: self.preauth.clone() });
            sid
        } else {
            match self.sessions.get(&h.session_id) {
                Some(Session::Pending { .. }) => h.session_id,
                // signing in again in a live session: not yet (3.3.5.5.2)
                Some(Session::Valid { .. }) => return self.reply(h, status::NOT_SUPPORTED, &[], self.signer(h.session_id)),
                None => return self.reply(h, status::USER_SESSION_DELETED, &[], None),
            }
        };
        let parsed = der::parse_client(blob);
        if let Some(Token::Init { mechs, .. }) = &parsed {
            if !mechs.contains(&der::OID_NTLMSSP) {
                return self.refuse(h, sid, "no NTLM among the client's mechanisms");
            }
        }
        // the session's record: this request in its hash, what SPNEGO said kept
        let (spnego, mech_list, state_, pre) = {
            let Some(Session::Pending { spnego, mech_list, ntlm, preauth }) = self.sessions.get_mut(&sid) else { return None };
            if dialect == dialect::SMB311 {
                preauth.add(msg);
            }
            match &parsed {
                Some(Token::Init { mech_list: ml, .. }) => *mech_list = ml.to_vec(),
                Some(Token::Raw(_)) => *spnego = false,
                _ => {}
            }
            (*spnego, mech_list.clone(), ntlm.clone(), preauth.0)
        };
        // the NTLM message inside, and the client's mechListMIC
        let (token, client_mic, first) = match &parsed {
            // the token is NTLM's only when NTLM is the client's first choice
            Some(Token::Init { mechs, token, .. }) => (if mechs[0] == der::OID_NTLMSSP { *token } else { None }, None, true),
            Some(Token::Resp { token, mic, .. }) => (*token, *mic, false),
            Some(Token::Raw(t)) => (Some(*t), None, false),
            None => (None, None, false),
        };
        let kind = token.and_then(|t| t.get(8..12)).map(|k| u32::from_le_bytes(k.try_into().unwrap()));
        match (kind, token) {
            // NTLM's NEGOTIATE: the CHALLENGE back
            (Some(1), Some(t)) => {
                let Some(client_flags) = ntlm::read_negotiate(t) else { return self.refuse(h, sid, "a broken NTLM NEGOTIATE") };
                let sc: [u8; 8] = self.random();
                let ch = ntlm::challenge(client_flags, sc, &self.cfg.name, crate::filetime_now());
                let sec = if spnego { der::server_resp(state::ACCEPT_INCOMPLETE, true, Some(&ch), None) } else { ch.clone() };
                let resp = setup_response(h, sid, status::MORE_PROCESSING_REQUIRED, &sec);
                let Some(Session::Pending { ntlm, preauth, .. }) = self.sessions.get_mut(&sid) else { return None };
                *ntlm = Some((client_flags, sc, t.to_vec(), ch));
                if dialect == dialect::SMB311 {
                    preauth.add(&resp);
                }
                Some((resp, None))
            }
            // NTLM's AUTHENTICATE: check it
            (Some(3), Some(t)) => {
                let Some((_, sc, neg, ch)) = state_ else { return self.refuse(h, sid, "AUTHENTICATE before CHALLENGE") };
                let Some(auth) = ntlm::read_authenticate(t) else { return self.refuse(h, sid, "a broken NTLM AUTHENTICATE") };
                let said = phai_sys::login::for_log(&auth.user);
                let login = phai_sys::login::typed(&auth.user).unwrap_or_default();
                // a sign-in without a name (Windows looks round with one) guesses at nobody's password
                if let Some(ip) = self.peer.filter(|_| !auth.user.is_empty()) {
                    if !self.cfg.tries.begin(ip, &login, (self.clock)()) {
                        self.slow = true;
                        self.sessions.remove(&sid);
                        self.events.push(format!("sign-in held: {said}: too many wrong passwords from this address"));
                        return self.reply(h, status::ACCOUNT_LOCKED_OUT, &[], None).map(|(m, s)| (with_sid(m, sid), s));
                    }
                    self.slow = true;
                }
                let Some(hash) = self.cfg.users.get(&login).copied() else {
                    return self.refuse(h, sid, &format!("{said}: not allowed to use the shares"));
                };
                let key = match ntlm::check(&auth, t, &hash, &sc, &neg, &ch) {
                    Ok(k) => k,
                    Err(e) => return self.refuse(h, sid, &format!("{said}: {e:?}")),
                };
                self.slow = false;
                if let Some(ip) = self.peer {
                    self.cfg.tries.right(ip, &login);
                }
                // SPNEGO's mechListMIC: the client's checked, the server's given (MS-SPNG 3.2.5.1)
                let server_mic = match client_mic {
                    Some(m) => {
                        if !mech_list.is_empty() && m != ntlm::gss_mic(&key, auth.flags, false, 0, &mech_list) {
                            return self.refuse(h, sid, &format!("{said}: a wrong mechListMIC"));
                        }
                        Some(ntlm::gss_mic(&key, auth.flags, true, 0, &mech_list))
                    }
                    None => None,
                };
                let sec = if spnego { der::server_resp(state::ACCEPT_COMPLETED, false, None, server_mic.as_ref().map(|m| &m[..])) } else { Vec::new() };
                let signer = Signer::new(dialect, signing, &key, &pre);
                // encryption's keys, when a cipher was agreed (3.3.5.5.3)
                let cipher_ = self.agreed.as_ref().map_or(0, |a| a.cipher);
                let seal = (cipher_ != 0 && dialect >= dialect::SMB30).then(|| Sealer::new(dialect, cipher_, &key, &pre, self.random()));
                if self.cfg.encrypt && seal.is_none() {
                    self.sessions.remove(&sid);
                    self.events.push(format!("sign-in refused: {login}: the server encrypts every session and this client cannot"));
                    return self.reply(h, status::ACCESS_DENIED, &[], None).map(|(m, s)| (with_sid(m, sid), s));
                }
                let encrypt = self.cfg.encrypt;
                self.events.push(format!("{login} signed in (session {sid:#x}{})", if encrypt { ", sealed" } else { "" }));
                self.sessions.insert(sid, Session::Valid { user: login, signer: signer.clone(), seal, encrypt });
                // SESSION_FLAG_ENCRYPT_DATA: the client seals everything from now on
                let mut r = setup_response(h, sid, status::SUCCESS, &sec);
                if encrypt {
                    r[HEADER + 2..HEADER + 4].copy_from_slice(&0x0004u16.to_le_bytes());
                }
                Some((r, Some(signer)))
            }
            // SPNEGO without NTLM's token yet (the client's first choice was another): ask for NTLM
            (None, _) if first => {
                let sec = der::server_resp(state::ACCEPT_INCOMPLETE, true, None, None);
                let resp = setup_response(h, sid, status::MORE_PROCESSING_REQUIRED, &sec);
                if let Some(Session::Pending { preauth, .. }) = self.sessions.get_mut(&sid) {
                    if dialect == dialect::SMB311 {
                        preauth.add(&resp);
                    }
                }
                Some((resp, None))
            }
            _ => self.refuse(h, sid, "no NTLM message"),
        }
    }

    /// A sign-in refused: the session forgotten, STATUS_LOGON_FAILURE (the client learns
    /// nothing more), and the reason in the log.
    fn refuse(&mut self, h: &Header, sid: u64, why: &str) -> Option<(Vec<u8>, Option<Signer>)> {
        self.sessions.remove(&sid);
        self.events.push(format!("sign-in refused: {why}"));
        self.reply(h, status::LOGON_FAILURE, &[], None).map(|(m, s)| (with_sid(m, sid), s))
    }
}

/// A message with its session id set.
fn with_sid(mut m: Vec<u8>, sid: u64) -> Vec<u8> {
    m[40..48].copy_from_slice(&sid.to_le_bytes());
    m
}

/// SESSION_SETUP's response (2.2.6): no flags (never a guest), the security buffer after it.
fn setup_response(h: &Header, sid: u64, status_: u32, sec: &[u8]) -> Vec<u8> {
    let mut a = h.answer(status_, h.credits.clamp(1, MAX_CREDITS));
    a.session_id = sid;
    let mut b = 9u16.to_le_bytes().to_vec();
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&((HEADER + 8) as u16).to_le_bytes());
    b.extend_from_slice(&(sec.len() as u16).to_le_bytes());
    b.extend_from_slice(sec);
    wire::message(&a, &b)
}

#[cfg(test)]
#[path = "conn_tests.rs"]
mod tests;
