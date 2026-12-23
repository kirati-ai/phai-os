//! Item 192: netlink's `Writer::nest_end` refuses a nest longer than an attribute can say (65,535 bytes),
//! as `attr` refuses data that long (netlink(7): `rta_len` / `nla_len` is 16 bits), instead of writing a
//! false length; and it refuses a place that is not a nest in this message.

use phai_netlink::*;

#[test]
fn c192_30_nest_over_65535_refused_and_taken_out() {
    let mut w = Writer::new();
    w.begin(RTM_NEWLINK, NLM_F_REQUEST, 1, 0);
    w.push(&[0u8; 16]);
    assert!(w.attr(3, b"eth0\0"));
    let before = w.len();
    let n = w.nest_begin(26);
    // Two attributes of 40,000 bytes each: each fits alone, the nest does not.
    assert!(w.attr(1, &vec![0xAB; 40_000]));
    assert!(w.attr(2, &vec![0xCD; 40_000]));
    assert!(!w.nest_end(n));
    assert_eq!(w.len(), before, "the refused nest is taken out whole");
    let bytes = w.into_bytes();
    // What is left reads back whole, every length true.
    let msgs: Vec<_> = Messages::new(&bytes).collect();
    assert_eq!(msgs.len(), 1);
    let m = msgs[0].unwrap();
    assert_eq!(m.header.len as usize, bytes.len());
    let attrs = &m.payload[16..];
    assert_eq!(check_attrs(attrs), Ok(()));
    let all: Vec<_> = Attrs::new(attrs).map(|a| a.unwrap()).collect();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].data, b"eth0\0");
}

#[test]
fn c192_31_nest_at_the_limit_is_kept() {
    let mut w = Writer::new();
    w.begin(RTM_NEWLINK, NLM_F_REQUEST, 1, 0);
    let n = w.nest_begin(26);
    // An inner attribute of 65,524 data bytes is 65,528 long; the nest is 4 + 65,528 = 65,532 bytes.
    assert!(w.attr(1, &vec![7u8; 65_524]));
    assert!(w.nest_end(n));
    let bytes = w.into_bytes();
    let m = Messages::new(&bytes).next().unwrap().unwrap();
    let nest = Attrs::new(m.payload).next().unwrap().unwrap();
    assert!(nest.nested);
    assert_eq!(nest.data.len(), 4 + 65_524);
    assert_eq!(check_attrs(m.payload), Ok(()));
}

#[test]
fn c192_32_nest_end_at_a_wrong_place_refused() {
    let mut w = Writer::new();
    w.begin(RTM_NEWLINK, NLM_F_REQUEST, 1, 0);
    let len = w.len();
    assert!(!w.nest_end(usize::MAX));
    assert!(!w.nest_end(len));
    // Inside the message's own header: never overwrites its length.
    assert!(!w.nest_end(0));
    assert_eq!(w.len(), len);
}
