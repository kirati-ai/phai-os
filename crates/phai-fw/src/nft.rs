//! A [`Ruleset`] as one nf_tables batch over nfnetlink (the kernel's uapi headers
//! linux/netfilter/nfnetlink.h and linux/netfilter/nf_tables.h; netlink's frame of RFC 3549).
//! Numbers inside nf_tables attributes are big-endian (NLA_BE32), registers' contents are in the
//! packet's own byte order, and ct state is the host's.

use crate::{Match, Rule, Ruleset, Verdict};

pub const NETLINK_NETFILTER: i32 = 12;
const NFNL_SUBSYS_NFTABLES: u16 = 10;
pub const NFNL_MSG_BATCH_BEGIN: u16 = 0x10;
pub const NFNL_MSG_BATCH_END: u16 = 0x11;

pub const NFT_MSG_NEWTABLE: u16 = 0;
pub const NFT_MSG_GETTABLE: u16 = 1;
pub const NFT_MSG_DELTABLE: u16 = 2;
pub const NFT_MSG_NEWCHAIN: u16 = 3;
pub const NFT_MSG_GETCHAIN: u16 = 4;
pub const NFT_MSG_NEWRULE: u16 = 6;
pub const NFT_MSG_GETRULE: u16 = 7;

const NLM_F_REQUEST: u16 = 0x1;
const NLM_F_ACK: u16 = 0x4;
const NLM_F_CREATE: u16 = 0x400;
/// NLM_F_ROOT | NLM_F_MATCH: all there is
const NLM_F_DUMP: u16 = 0x300;
const NLM_F_APPEND: u16 = 0x800;
const NLA_F_NESTED: u16 = 0x8000;

const NFPROTO_INET: u8 = 1;

const NFTA_TABLE_NAME: u16 = 1;
const NFTA_CHAIN_TABLE: u16 = 1;
const NFTA_CHAIN_NAME: u16 = 3;
const NFTA_CHAIN_HOOK: u16 = 4;
const NFTA_CHAIN_POLICY: u16 = 5;
const NFTA_CHAIN_TYPE: u16 = 7;
const NFTA_HOOK_HOOKNUM: u16 = 1;
const NFTA_HOOK_PRIORITY: u16 = 2;
const NFTA_RULE_TABLE: u16 = 1;
const NFTA_RULE_CHAIN: u16 = 2;
const NFTA_RULE_EXPRESSIONS: u16 = 4;
const NFTA_RULE_USERDATA: u16 = 7;
const NFTA_LIST_ELEM: u16 = 1;
const NFTA_EXPR_NAME: u16 = 1;
const NFTA_EXPR_DATA: u16 = 2;
const NFTA_DATA_VALUE: u16 = 1;
const NFTA_DATA_VERDICT: u16 = 2;
const NFTA_VERDICT_CODE: u16 = 1;

const NFT_REG_VERDICT: u32 = 0;
const NFT_REG_1: u32 = 1;

const NFTA_META_DREG: u16 = 1;
const NFTA_META_KEY: u16 = 2;
const NFT_META_IIFNAME: u32 = 6;
const NFT_META_OIFNAME: u32 = 7;
const NFT_META_NFPROTO: u32 = 15;
const NFT_META_L4PROTO: u32 = 16;

const NFTA_CMP_SREG: u16 = 1;
const NFTA_CMP_OP: u16 = 2;
const NFTA_CMP_DATA: u16 = 3;
const NFT_CMP_EQ: u32 = 0;
const NFT_CMP_NEQ: u32 = 1;

const NFTA_PAYLOAD_DREG: u16 = 1;
const NFTA_PAYLOAD_BASE: u16 = 2;
const NFTA_PAYLOAD_OFFSET: u16 = 3;
const NFTA_PAYLOAD_LEN: u16 = 4;

const NFTA_BITWISE_SREG: u16 = 1;
const NFTA_BITWISE_DREG: u16 = 2;
const NFTA_BITWISE_LEN: u16 = 3;
const NFTA_BITWISE_MASK: u16 = 4;
const NFTA_BITWISE_XOR: u16 = 5;

const NFTA_CT_DREG: u16 = 1;
const NFTA_CT_KEY: u16 = 2;
const NFT_CT_STATE: u32 = 0;

const NFTA_IMMEDIATE_DREG: u16 = 1;
const NFTA_IMMEDIATE_DATA: u16 = 2;

const NFTA_REJECT_TYPE: u16 = 1;
const NFTA_REJECT_ICMP_CODE: u16 = 2;
const NFT_REJECT_ICMPX_UNREACH: u32 = 2;
const NFT_REJECT_ICMPX_PORT_UNREACH: u8 = 1;

/// Netfilter hooks (enum nf_inet_hooks) and verdicts (NF_DROP, NF_ACCEPT).
pub const NF_INET_LOCAL_IN: u32 = 1;
pub const NF_INET_FORWARD: u32 = 2;
pub const NF_INET_LOCAL_OUT: u32 = 3;
pub const NF_INET_POST_ROUTING: u32 = 4;
/// NF_IP_PRI_NAT_SRC: `priority srcnat`.
pub const PRIORITY_SRCNAT: u32 = 100;

// rt (nf_tables.h nft_rt_attributes, nft_rt_keys)
const NFTA_RT_DREG: u16 = 1;
const NFTA_RT_KEY: u16 = 2;
const NFT_RT_TCPMSS: u32 = 3;
// byteorder (nft_byteorder_attributes, nft_byteorder_ops)
const NFTA_BYTEORDER_SREG: u16 = 1;
const NFTA_BYTEORDER_DREG: u16 = 2;
const NFTA_BYTEORDER_OP: u16 = 3;
const NFTA_BYTEORDER_LEN: u16 = 4;
const NFTA_BYTEORDER_SIZE: u16 = 5;
const NFT_BYTEORDER_HTON: u32 = 1;
// exthdr (nft_exthdr_attributes, nft_exthdr_op)
const NFTA_EXTHDR_TYPE: u16 = 2;
const NFTA_EXTHDR_OFFSET: u16 = 3;
const NFTA_EXTHDR_LEN: u16 = 4;
const NFTA_EXTHDR_OP: u16 = 6;
const NFTA_EXTHDR_SREG: u16 = 7;
const NFT_EXTHDR_OP_TCPOPT: u32 = 1;
const TCPOPT_MAXSEG: u8 = 2;
pub const NF_DROP: u32 = 0;
pub const NF_ACCEPT: u32 = 1;

/// A netlink attribute list being built; nested lists are built the same way and put in whole.
#[derive(Default)]
pub struct Attrs(pub Vec<u8>);

impl Attrs {
    fn put(&mut self, kind: u16, data: &[u8]) -> &mut Self {
        self.0.extend_from_slice(&((4 + data.len()) as u16).to_ne_bytes());
        self.0.extend_from_slice(&kind.to_ne_bytes());
        self.0.extend_from_slice(data);
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
        self
    }
    fn str(&mut self, kind: u16, s: &str) -> &mut Self {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        self.put(kind, &b)
    }
    fn be32(&mut self, kind: u16, v: u32) -> &mut Self {
        self.put(kind, &v.to_be_bytes())
    }
    fn nest(&mut self, kind: u16, inner: Attrs) -> &mut Self {
        self.put(kind | NLA_F_NESTED, &inner.0)
    }
}

fn data_value(bytes: &[u8]) -> Attrs {
    let mut a = Attrs::default();
    a.put(NFTA_DATA_VALUE, bytes);
    a
}

fn expr(name: &str, data: Attrs) -> Attrs {
    let mut e = Attrs::default();
    e.str(NFTA_EXPR_NAME, name).nest(NFTA_EXPR_DATA, data);
    e
}

fn meta(key: u32) -> Attrs {
    let mut d = Attrs::default();
    d.be32(NFTA_META_KEY, key).be32(NFTA_META_DREG, NFT_REG_1);
    expr("meta", d)
}

fn cmp(op: u32, value: &[u8]) -> Attrs {
    let mut d = Attrs::default();
    d.be32(NFTA_CMP_SREG, NFT_REG_1).be32(NFTA_CMP_OP, op).nest(NFTA_CMP_DATA, data_value(value));
    expr("cmp", d)
}

fn bitwise(mask: &[u8]) -> Attrs {
    let mut d = Attrs::default();
    d.be32(NFTA_BITWISE_SREG, NFT_REG_1)
        .be32(NFTA_BITWISE_DREG, NFT_REG_1)
        .be32(NFTA_BITWISE_LEN, mask.len() as u32)
        .nest(NFTA_BITWISE_MASK, data_value(mask))
        .nest(NFTA_BITWISE_XOR, data_value(&vec![0u8; mask.len()]));
    expr("bitwise", d)
}

/// The expressions one match becomes, in order.
pub fn match_exprs(m: &Match) -> Vec<Attrs> {
    match m {
        Match::IifName(name) => vec![meta(NFT_META_IIFNAME), cmp(NFT_CMP_EQ, &ifname(name))],
        Match::OifNameNot(name) => vec![meta(NFT_META_OIFNAME), cmp(NFT_CMP_NEQ, &ifname(name))],
        Match::CtAny(bits) => {
            let mut d = Attrs::default();
            d.be32(NFTA_CT_KEY, NFT_CT_STATE).be32(NFTA_CT_DREG, NFT_REG_1);
            vec![expr("ct", d), bitwise(&bits.to_ne_bytes()), cmp(NFT_CMP_NEQ, &0u32.to_ne_bytes())]
        }
        Match::Nfproto(p) => vec![meta(NFT_META_NFPROTO), cmp(NFT_CMP_EQ, &[*p])],
        Match::L4proto(p) => vec![meta(NFT_META_L4PROTO), cmp(NFT_CMP_EQ, &[*p])],
        Match::Payload { base, offset, value, mask } => {
            let mut d = Attrs::default();
            d.be32(NFTA_PAYLOAD_DREG, NFT_REG_1)
                .be32(NFTA_PAYLOAD_BASE, *base as u32)
                .be32(NFTA_PAYLOAD_OFFSET, *offset)
                .be32(NFTA_PAYLOAD_LEN, value.len() as u32);
            let mut out = vec![expr("payload", d)];
            if let Some(mask) = mask {
                out.push(bitwise(mask));
            }
            out.push(cmp(NFT_CMP_EQ, value));
            out
        }
    }
}

/// Interface names are compared as IFNAMSIZ (16) bytes, NUL-padded.
fn ifname(name: &str) -> [u8; 16] {
    let mut v = [0u8; 16];
    v[..name.len().min(15)].copy_from_slice(&name.as_bytes()[..name.len().min(15)]);
    v
}

/// What a verdict is as expressions: one, or for ClampMss the three nft makes of
/// `tcp option maxseg size set rt mtu` (rt load tcpmss, byteorder hton, exthdr write).
pub fn verdict_exprs(v: Verdict) -> Vec<Attrs> {
    match v {
        Verdict::ClampMss => {
            let mut rt = Attrs::default();
            rt.be32(NFTA_RT_KEY, NFT_RT_TCPMSS).be32(NFTA_RT_DREG, NFT_REG_1);
            let mut bo = Attrs::default();
            bo.be32(NFTA_BYTEORDER_SREG, NFT_REG_1)
                .be32(NFTA_BYTEORDER_DREG, NFT_REG_1)
                .be32(NFTA_BYTEORDER_OP, NFT_BYTEORDER_HTON)
                .be32(NFTA_BYTEORDER_LEN, 2)
                .be32(NFTA_BYTEORDER_SIZE, 2);
            let mut ex = Attrs::default();
            ex.be32(NFTA_EXTHDR_SREG, NFT_REG_1)
                .put(NFTA_EXTHDR_TYPE, &[TCPOPT_MAXSEG])
                .be32(NFTA_EXTHDR_OFFSET, 2)
                .be32(NFTA_EXTHDR_LEN, 2)
                .be32(NFTA_EXTHDR_OP, NFT_EXTHDR_OP_TCPOPT);
            vec![expr("rt", rt), expr("byteorder", bo), expr("exthdr", ex)]
        }
        Verdict::Masquerade => vec![expr("masq", Attrs::default())],
        other => vec![verdict_expr(other)],
    }
}

pub fn verdict_expr(v: Verdict) -> Attrs {
    match v {
        Verdict::ClampMss | Verdict::Masquerade => unreachable!("more than one expression: verdict_exprs"),
        Verdict::Accept | Verdict::Drop => {
            let mut code = Attrs::default();
            code.be32(NFTA_VERDICT_CODE, if v == Verdict::Accept { NF_ACCEPT } else { NF_DROP });
            let mut data = Attrs::default();
            data.nest(NFTA_DATA_VERDICT, code);
            let mut d = Attrs::default();
            d.be32(NFTA_IMMEDIATE_DREG, NFT_REG_VERDICT).nest(NFTA_IMMEDIATE_DATA, data);
            expr("immediate", d)
        }
        Verdict::RejectPortUnreachable => {
            let mut d = Attrs::default();
            d.be32(NFTA_REJECT_TYPE, NFT_REJECT_ICMPX_UNREACH).put(NFTA_REJECT_ICMP_CODE, &[NFT_REJECT_ICMPX_PORT_UNREACH]);
            expr("reject", d)
        }
    }
}

/// The type of phai-fw's own TLV in a rule's userdata, far from libnftnl's (0 the comment, 1 ebtables' policy): [`print`].
pub const UDATA_PRINT: u8 = 0x50;

/// The comment as the kernel is given it: the whole userdata has room for 256 bytes (NFT_USERDATA_MAXLEN).
pub fn comment(c: &str) -> &[u8] {
    &c.as_bytes()[..c.len().min(240)]
}

/// A number for what a rule does (FNV-1a, 64 bits, over its expressions as they are sent): `status` knows by it a rule
/// whose words are the file's and whose port is not. Against a mistake, not an attacker: only root writes rules at all.
pub fn print(r: &Rule) -> u64 {
    rule_exprs(r).0.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The comment as nft's userdata (libnftnl's TLV: type 0 = comment, length, the text with its NUL),
/// so `nft list ruleset` shows it too; then the rule's [`print`].
fn userdata(r: &Rule) -> Vec<u8> {
    let t = comment(&r.comment);
    let mut b = vec![0u8, t.len() as u8 + 1];
    b.extend_from_slice(t);
    b.extend_from_slice(&[0, UDATA_PRINT, 8]);
    b.extend_from_slice(&print(r).to_be_bytes());
    b
}

/// One message of the batch: nlmsghdr, nfgenmsg, attributes.
pub fn message(kind: u16, flags: u16, seq: u32, family: u8, res_id: u16, attrs: &Attrs) -> Vec<u8> {
    let len = 16 + 4 + attrs.0.len();
    let mut b = Vec::with_capacity(len);
    b.extend_from_slice(&(len as u32).to_ne_bytes());
    b.extend_from_slice(&kind.to_ne_bytes());
    b.extend_from_slice(&(flags | NLM_F_REQUEST).to_ne_bytes());
    b.extend_from_slice(&seq.to_ne_bytes());
    b.extend_from_slice(&0u32.to_ne_bytes());
    b.push(family);
    b.push(0); // NFNETLINK_V0
    b.extend_from_slice(&res_id.to_be_bytes());
    b.extend_from_slice(&attrs.0);
    b
}

fn nft_type(msg: u16) -> u16 {
    (NFNL_SUBSYS_NFTABLES << 8) | msg
}

fn rule_exprs(r: &Rule) -> Attrs {
    let mut list = Attrs::default();
    for m in &r.matches {
        for e in match_exprs(m) {
            list.nest(NFTA_LIST_ELEM, e);
        }
    }
    for e in verdict_exprs(r.verdict) {
        list.nest(NFTA_LIST_ELEM, e);
    }
    list
}

fn rule_message(seq: u32, table: &str, chain: &str, r: &Rule) -> Vec<u8> {
    let mut a = Attrs::default();
    a.str(NFTA_RULE_TABLE, table).str(NFTA_RULE_CHAIN, chain).nest(NFTA_RULE_EXPRESSIONS, rule_exprs(r)).put(NFTA_RULE_USERDATA, &userdata(r));
    message(nft_type(NFT_MSG_NEWRULE), NLM_F_CREATE | NLM_F_APPEND, seq, NFPROTO_INET, 0, &a)
}

fn chain_message(seq: u32, table: &str, name: &str, hook: u32, policy: u32) -> Vec<u8> {
    chain_message_of(seq, table, name, hook, policy, 0, "filter")
}

fn chain_message_of(seq: u32, table: &str, name: &str, hook: u32, policy: u32, priority: u32, kind: &str) -> Vec<u8> {
    let mut h = Attrs::default();
    h.be32(NFTA_HOOK_HOOKNUM, hook).be32(NFTA_HOOK_PRIORITY, priority);
    let mut a = Attrs::default();
    a.str(NFTA_CHAIN_TABLE, table).str(NFTA_CHAIN_NAME, name).nest(NFTA_CHAIN_HOOK, h).be32(NFTA_CHAIN_POLICY, policy).str(NFTA_CHAIN_TYPE, kind);
    message(nft_type(NFT_MSG_NEWCHAIN), NLM_F_CREATE, seq, NFPROTO_INET, 0, &a)
}

fn table_message(seq: u32, kind: u16, table: &str) -> Vec<u8> {
    let mut a = Attrs::default();
    a.str(NFTA_TABLE_NAME, table);
    let flags = if kind == NFT_MSG_NEWTABLE { NLM_F_CREATE } else { 0 };
    message(nft_type(kind), flags, seq, NFPROTO_INET, 0, &a)
}

/// The messages as one batch. Only the last is to be acknowledged: an error comes unasked, and an answer to each of
/// thousands of rules would not fit the socket. The kernel answers when the whole batch is in or none of it.
fn batch(first_seq: u32, mut body: Vec<Vec<u8>>) -> (Vec<u8>, u32) {
    if let Some(m) = body.last_mut() {
        let flags = u16::from_ne_bytes([m[6], m[7]]) | NLM_F_ACK;
        m[6..8].copy_from_slice(&flags.to_ne_bytes());
    }
    let end_seq = first_seq + body.len() as u32 + 1;
    let mut out = message(NFNL_MSG_BATCH_BEGIN, 0, first_seq, 0, NFNL_SUBSYS_NFTABLES, &Attrs::default());
    for m in body {
        out.extend_from_slice(&m);
    }
    out.extend_from_slice(&message(NFNL_MSG_BATCH_END, 0, end_seq, 0, NFNL_SUBSYS_NFTABLES, &Attrs::default()));
    (out, end_seq - 1)
}

/// The batch that puts `rs` in place in one step: the table made if missing and then deleted
/// (so whatever was in it goes), made again, its three chains, its rules. Returns the bytes and
/// the sequence number of the one message the kernel will acknowledge.
pub fn apply(rs: &Ruleset, first_seq: u32) -> (Vec<u8>, u32) {
    let mut s = first_seq;
    let mut next = || {
        s += 1;
        s
    };
    let t = &rs.table;
    let mut body = vec![
        table_message(next(), NFT_MSG_NEWTABLE, t),
        table_message(next(), NFT_MSG_DELTABLE, t),
        table_message(next(), NFT_MSG_NEWTABLE, t),
        chain_message(next(), t, "input", NF_INET_LOCAL_IN, NF_DROP),
        chain_message(next(), t, "forward", NF_INET_FORWARD, NF_DROP),
        chain_message(next(), t, "output", NF_INET_LOCAL_OUT, NF_ACCEPT),
    ];
    for r in &rs.input {
        body.push(rule_message(next(), t, "input", r));
    }
    for r in &rs.forward {
        body.push(rule_message(next(), t, "forward", r));
    }
    if !rs.nat.is_empty() {
        body.push(chain_message_of(next(), t, "postrouting", NF_INET_POST_ROUTING, NF_ACCEPT, PRIORITY_SRCNAT, "nat"));
        for r in &rs.nat {
            body.push(rule_message(next(), t, "postrouting", r));
        }
    }
    batch(first_seq, body)
}

/// The batch that takes the table away (the firewall off): made if missing, then deleted.
pub fn remove(table: &str, first_seq: u32) -> (Vec<u8>, u32) {
    batch(first_seq, vec![table_message(first_seq + 1, NFT_MSG_NEWTABLE, table), table_message(first_seq + 2, NFT_MSG_DELTABLE, table)])
}

/// Asks for all the tables, chains or rules (`NFT_MSG_GET*`) of the inet family.
pub fn ask_all(kind: u16, seq: u32) -> Vec<u8> {
    message(nft_type(kind), NLM_F_DUMP, seq, NFPROTO_INET, 0, &Attrs::default())
}
