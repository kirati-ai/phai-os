//! What the kernel holds now, read back from nf_tables (`phai-fw status`): the table, its chains
//! and each rule's comment and print, set beside what firewall.conf says. A rule is known by its chain,
//! place, comment and print ([`nft::print`]): what phai-fw said it does when it put it there. The expressions the kernel
//! gives back are not read, so a rule changed by another program that kept its userdata is not noticed.

use crate::nft::{self, NFT_MSG_NEWCHAIN, NFT_MSG_NEWRULE, NFT_MSG_NEWTABLE, NF_DROP, NF_INET_FORWARD, NF_INET_LOCAL_IN};
use crate::Ruleset;
use std::io;

const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
/// The rules changed while they were being read out: what came is not one whole.
const NLM_F_DUMP_INTR: u16 = 0x10;

/// A rule as its userdata says it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Held {
    pub comment: String,
    /// None: put there by a phai-fw from before the prints, or by another program.
    pub print: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chain {
    pub name: String,
    pub hook: Option<u32>,
    pub policy: Option<u32>,
    pub rules: Vec<Held>,
}

/// One table as the kernel gave it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub there: bool,
    /// NFT_TABLE_F_DORMANT: there, and hooked to nothing.
    pub dormant: bool,
    pub chains: Vec<Chain>,
}

/// How the kernel's rules stand beside firewall.conf's.
#[derive(Debug, Clone, PartialEq)]
pub enum Standing {
    /// All there: how many rules.
    AsConf(usize),
    /// The firewall is there (what is not let in is dropped), its rules are not firewall.conf's.
    Differs(String),
    /// Nothing of Phai's keeps anyone out: why.
    NotThere(String),
}

/// The attributes (type, value) of a netlink message's body; what does not fit is left out.
fn attrs(b: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() {
        let len = u16::from_ne_bytes([b[i], b[i + 1]]) as usize;
        if len < 4 || i + len > b.len() {
            break;
        }
        // the two high bits are flags (nested, byte order)
        out.push((u16::from_ne_bytes([b[i + 2], b[i + 3]]) & 0x3fff, &b[i + 4..i + len]));
        i += (len + 3) & !3;
    }
    out
}

fn get<'a>(a: &[(u16, &'a [u8])], kind: u16) -> Option<&'a [u8]> {
    a.iter().find(|(k, _)| *k == kind).map(|(_, v)| *v)
}

fn text(v: Option<&[u8]>) -> String {
    let v = v.unwrap_or_default();
    String::from_utf8_lossy(v.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
}

fn be32(v: Option<&[u8]>) -> Option<u32> {
    v?.try_into().ok().map(u32::from_be_bytes)
}

/// A rule's userdata (libnftnl's TLVs: type 0 is the comment).
fn userdata(b: &[u8]) -> Held {
    let mut h = Held::default();
    let mut i = 0;
    while i + 2 <= b.len() {
        let end = i + 2 + b[i + 1] as usize;
        if end > b.len() {
            break;
        }
        match b[i] {
            0 => h.comment = text(Some(&b[i + 2..end])),
            nft::UDATA_PRINT => h.print = b[i + 2..end].try_into().ok().map(u64::from_be_bytes),
            _ => {}
        }
        i = end;
    }
    h
}

/// What one read of a dump holds, added to `out` as (NFT_MSG_*, attributes): whether more comes,
/// and whether it is still one whole.
pub fn dumped(b: &[u8], out: &mut Vec<(u16, Vec<u8>)>) -> io::Result<(bool, bool)> {
    let mut whole = true;
    let mut i = 0;
    while i + 16 <= b.len() {
        let len = u32::from_ne_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        let kind = u16::from_ne_bytes(b[i + 4..i + 6].try_into().unwrap());
        let flags = u16::from_ne_bytes(b[i + 6..i + 8].try_into().unwrap());
        if len < 16 || i + len > b.len() {
            return Err(io::Error::other("a netlink message cut short"));
        }
        whole &= flags & NLM_F_DUMP_INTR == 0;
        // DONE and ERROR both carry an errno, 0 when all is well
        if kind == NLMSG_DONE || kind == NLMSG_ERROR {
            let err = b.get(i + 16..i + 20).filter(|_| len >= 20).map(|e| -i32::from_ne_bytes(e.try_into().unwrap())).unwrap_or(0);
            return if err == 0 { Ok((false, whole)) } else { Err(io::Error::from_raw_os_error(err)) };
        }
        if len >= 20 {
            out.push((kind & 0xff, b[i + 20..i + len].to_vec()));
        }
        i += (len + 3) & !3;
    }
    Ok((true, whole))
}

/// Table `name` from the dumped messages: (NFT_MSG_*, the attributes after nfgenmsg).
pub fn table(name: &str, messages: &[(u16, Vec<u8>)]) -> Table {
    let mut t = Table::default();
    for (kind, body) in messages {
        let a = attrs(body);
        // every one of the three names its table in attribute 1
        if text(get(&a, 1)) != name {
            continue;
        }
        match *kind {
            NFT_MSG_NEWTABLE => {
                t.there = true;
                t.dormant = be32(get(&a, 2)).unwrap_or(0) & 1 != 0;
            }
            NFT_MSG_NEWCHAIN => {
                let hook = get(&a, 4).and_then(|h| be32(get(&attrs(h), 1)));
                t.chains.push(Chain { name: text(get(&a, 3)), hook, policy: be32(get(&a, 5)), rules: Vec::new() });
            }
            NFT_MSG_NEWRULE => {
                let chain = text(get(&a, 2));
                if let Some(c) = t.chains.iter_mut().find(|c| c.name == chain) {
                    c.rules.push(userdata(get(&a, 7).unwrap_or_default()));
                }
            }
            _ => {}
        }
    }
    t
}

/// Why nothing of Phai's keeps anyone out; None when the two chains that drop by default are there.
pub fn open(t: &Table) -> Option<String> {
    if !t.there {
        return Some("no table inet phai in the kernel".into());
    }
    if t.dormant {
        return Some("the table inet phai is dormant".into());
    }
    for (name, hook) in [("input", NF_INET_LOCAL_IN), ("forward", NF_INET_FORWARD)] {
        match t.chains.iter().find(|c| c.name == name) {
            Some(c) if c.hook == Some(hook) && c.policy == Some(NF_DROP) => {}
            Some(_) => return Some(format!("the chain {name} does not drop by default")),
            None => return Some(format!("no chain {name}")),
        }
    }
    None
}

pub fn standing(t: &Table, want: &Ruleset) -> Standing {
    if let Some(why) = open(t) {
        return Standing::NotThere(why);
    }
    for (name, rules) in [("input", &want.input), ("forward", &want.forward), ("postrouting", &want.nat)] {
        let has = t.chains.iter().find(|c| c.name == name).map(|c| c.rules.as_slice()).unwrap_or_default();
        for i in 0..has.len().max(rules.len()) {
            // as it was sent
            let w = rules.get(i).map(|r| Held { comment: String::from_utf8_lossy(nft::comment(&r.comment)).into_owned(), print: Some(nft::print(r)) });
            let h = has.get(i);
            if h == w.as_ref() {
                continue;
            }
            let say = |s: Option<&Held>| s.map(|s| format!("\"{}\"", s.comment)).unwrap_or("nothing".into());
            return Standing::Differs(match (h, &w) {
                (Some(h), Some(w)) if h.comment != w.comment => format!("{name} rule {}: the kernel has {}, firewall.conf says {}", i + 1, say(Some(h)), say(Some(w))),
                (Some(Held { print: None, .. }), Some(_)) => format!("{name} rule {}, {}: not put there by this phai-fw, so what it does is not known; phai-fw apply puts them in again", i + 1, say(h)),
                (Some(_), Some(_)) => format!("{name} rule {}, {}: the kernel's lets in something else than firewall.conf says", i + 1, say(h)),
                _ => format!("{name} rule {}: the kernel has {}, firewall.conf says {}", i + 1, say(h), say(w.as_ref())),
            });
        }
    }
    Standing::AsConf(want.len())
}

/// What `phai-fw renew` does, after an update brought another phai-fw.
#[derive(Debug, Clone, PartialEq)]
pub enum Renew {
    /// The file's rules go in again.
    PutIn,
    /// Nothing to do: why.
    AsItIs(String),
    /// The rules from before stay: what is wrong with the file.
    Kept(String),
}

/// `file` is what is wrong with firewall.conf, if anything. An update turns no firewall on that a keeper turned off, and
/// puts in no file that is not whole: what is open by the rules there now stays open until somebody has looked at it.
pub fn renew(now: &Standing, file: Result<(), String>) -> Renew {
    match (now, file) {
        (Standing::NotThere(_), _) => Renew::AsItIs("the firewall is off, and is left off".into()),
        (_, Err(why)) => Renew::Kept(why),
        (Standing::AsConf(n), Ok(())) => Renew::AsItIs(format!("in place already: {n} rules")),
        (Standing::Differs(_), Ok(())) => Renew::PutIn,
    }
}
