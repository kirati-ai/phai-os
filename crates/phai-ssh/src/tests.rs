use crate::auth::{self, RootLogin};
use crate::keys::{self, HostKey, UserKey};
use crate::transport::{self, Cipher, Direction, KexInit};
use crate::wire::{Reader, Writer};

#[test]
fn mpints_as_rfc_4251_writes_them() {
    // RFC 4251 5's examples: 0, 9a378f9b2e332a7, 80, -1234, -deadbeef (the non-negative ones here).
    let m = |b: &[u8]| {
        let mut w = Writer::default();
        w.mpint(b);
        w.0
    };
    assert_eq!(m(&[0]), vec![0, 0, 0, 0]);
    assert_eq!(m(&[0x09, 0xa3, 0x78, 0xf9, 0xb2, 0xe3, 0x32, 0xa7]), vec![0, 0, 0, 8, 0x09, 0xa3, 0x78, 0xf9, 0xb2, 0xe3, 0x32, 0xa7]);
    assert_eq!(m(&[0x80]), vec![0, 0, 0, 2, 0x00, 0x80]);
    assert_eq!(m(&[0, 0, 0x80]), vec![0, 0, 0, 2, 0x00, 0x80]);
}

#[test]
fn base64_round_trips() {
    for s in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
        let e = keys::base64_encode(s.as_bytes());
        assert_eq!(keys::base64_decode(&e).unwrap(), s.as_bytes());
    }
    // RFC 4648 10's vectors
    assert_eq!(keys::base64_encode(b"foobar"), "Zm9vYmFy");
    assert_eq!(keys::base64_encode(b"fooba"), "Zm9vYmE=");
}

#[test]
fn packets_round_trip_under_each_cipher() {
    let key = [7u8; 64];
    let iv = [9u8; 12];
    for name in ["none", "aes256-gcm@openssh.com", "aes128-gcm@openssh.com", "chacha20-poly1305@openssh.com"] {
        let cipher = if name == "none" { Cipher::None } else { Cipher::new(name, &key, &iv) };
        let mut a = Direction::with(cipher.clone(), 3);
        let mut b = Direction::with(cipher, 3);
        for payload in [&b"x"[..], &[1u8; 1000], &[]] {
            let p = a.seal(payload, &[0x55; 64]);
            let first: [u8; 4] = p[..4].try_into().unwrap();
            let n = b.rest_len(&first).unwrap();
            assert_eq!(4 + n, p.len(), "{name}");
            // the padded length is a multiple of the block the cipher wants
            let block = if name.contains("gcm") { 16 } else { 8 };
            let counted = if name == "none" { p.len() } else { p.len() - 4 - if name == "none" { 0 } else { 16 } };
            assert_eq!(counted % block, 0, "{name}");
            assert_eq!(b.open(&first, &p[4..]).unwrap(), payload, "{name}");
        }
        assert_eq!((a.seq, b.seq), (6, 6));
    }
}

#[test]
fn a_changed_byte_is_caught() {
    for name in ["aes256-gcm@openssh.com", "chacha20-poly1305@openssh.com"] {
        let mut a = Direction::with(Cipher::new(name, &[1; 64], &[2; 12]), 0);
        let mut b = Direction::with(Cipher::new(name, &[1; 64], &[2; 12]), 0);
        let mut p = a.seal(b"secret", &[0; 64]);
        let last = p.len() - 20;
        p[last] ^= 1;
        let first: [u8; 4] = p[..4].try_into().unwrap();
        assert_eq!(b.open(&first, &p[4..]), Err(transport::PacketError::BadMac), "{name}");
    }
}

#[test]
fn chacha_packets_differ_by_sequence_number() {
    let mut a = Direction::with(Cipher::new("chacha20-poly1305@openssh.com", &[1; 64], &[]), 0);
    let p1 = a.seal(b"same", &[0; 64]);
    let p2 = a.seal(b"same", &[0; 64]);
    assert_ne!(p1, p2);
}

#[test]
fn kexinit_negotiation_takes_the_clients_first_shared_choice() {
    let ours = KexInit::ours(&[0; 16], true);
    let k = KexInit::parse(&ours).unwrap();
    assert!(k.kex.contains(&"kex-strict-s-v00@openssh.com".to_string()));
    let mut client = k.clone();
    client.kex = vec!["sntrup761x25519-sha512".into(), "curve25519-sha256".into(), "ext-info-c".into(), "kex-strict-c-v00@openssh.com".into()];
    // the server lists ChaCha20-Poly1305 alone, so a client that would rather have AES-GCM
    // still lands on it, by RFC 4253 7.1's own rule (both sides work it out alike)
    assert_eq!(k.cipher_cs, vec!["chacha20-poly1305@openssh.com"]);
    assert_eq!(k.cipher_sc, k.cipher_cs);
    client.cipher_cs = vec!["aes256-gcm@openssh.com".into(), "chacha20-poly1305@openssh.com".into()];
    let a = transport::agree(&client).unwrap();
    assert_eq!(a.kex, "curve25519-sha256");
    assert_eq!(a.cipher_cs, "chacha20-poly1305@openssh.com");
    assert!(a.strict && a.ext_info);
    // with a list of several the client's first is taken
    let a = transport::agree_with(&client, &transport::CIPHERS).unwrap();
    assert_eq!(a.cipher_cs, "aes256-gcm@openssh.com");
    // no strict KEX: agreed, and marked so, for the server to refuse
    let mut old = client.clone();
    old.kex.retain(|k| k != "kex-strict-c-v00@openssh.com");
    assert!(!transport::agree(&old).unwrap().strict);
    // a client with AES-GCM only finds nothing in common
    old.cipher_cs = vec!["aes128-gcm@openssh.com".into()];
    assert!(transport::agree(&old).is_none());
    // a guess that was wrong is to be skipped
    client.first_follows = true;
    assert!(transport::agree(&client).unwrap().ignore_guess);
    // nothing in common: no agreement
    client.cipher_sc = vec!["3des-cbc".into()];
    assert!(transport::agree(&client).is_none());
}

#[test]
fn rfc_8731_key_exchange_values() {
    // X25519 from RFC 7748 6.1 as the two sides: the shared secret is the same, and an
    // all-zero value is refused.
    let alice: [u8; 32] = phai_crypto_hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let bob: [u8; 32] = phai_crypto_hex("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let q_bob = phai_crypto::x25519::public(&bob);
    let (q_s, shared) = transport::ecdh(&q_bob, &alice).unwrap();
    assert_eq!(phai_crypto::hex(&shared), "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    assert_eq!(q_s, phai_crypto::x25519::public(&alice));
    assert!(transport::ecdh(&[0u8; 32], &alice).is_none());
    assert!(transport::ecdh(&[1u8; 31], &alice).is_none());
    // K is the secret read as a number: its mpint gets a leading zero when the top bit is set.
    assert_eq!(&transport::k_mpint(&shared)[..5], &[0, 0, 0, 32, 0x4a]);
    let mut hi = shared;
    hi[0] = 0x80;
    assert_eq!(&transport::k_mpint(&hi)[..6], &[0, 0, 0, 33, 0, 0x80]);
}

fn phai_crypto_hex(s: &str) -> [u8; 32] {
    let v: Vec<u8> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect();
    v.try_into().unwrap()
}

#[test]
fn key_derivation_extends_past_one_hash() {
    let k = derive_len(64);
    assert_eq!(k.len(), 64);
    assert_eq!(&k[..32], &derive_len(32)[..]);
}

fn derive_len(n: usize) -> Vec<u8> {
    transport::derive(&[3; 32], &[4; 32], b'C', &[5; 32], n)
}

#[test]
fn the_host_key_file_round_trips_through_openssh_format() {
    let k = HostKey::from_seed([42; 32]);
    let text = k.to_openssh("test", 0x1234_5678);
    assert!(text.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----\n"));
    let back = HostKey::from_openssh(&text).unwrap();
    assert_eq!(back.seed, k.seed);
    assert!(k.fingerprint().starts_with("SHA256:"));
    // the signature checks with the public key in the blob
    let sig = k.sign(b"H");
    let mut r = Reader::new(&sig);
    assert_eq!(r.text().unwrap(), "ssh-ed25519");
    let s: [u8; 64] = r.string().unwrap().try_into().unwrap();
    assert!(phai_crypto::ed25519::verify(&k.public, b"H", &s));
}

#[test]
fn authorized_keys_and_publickey_signatures() {
    let user = HostKey::from_seed([9; 32]);
    let line = format!("ssh-ed25519 {} me@laptop\n# a comment\nfrom=\"10.0.0.1\" ssh-ed25519 {} skipped\n", keys::base64_encode(&user.blob()), keys::base64_encode(&user.blob()));
    let ks = keys::authorized_keys(&line);
    assert_eq!(ks, vec![UserKey::Ed25519(user.public)]);
    let msg = auth::signed_data(&[1; 32], "root", "ssh-connection", "ssh-ed25519", &user.blob());
    let sig = user.sign(&msg);
    assert!(ks[0].verify("ssh-ed25519", &msg, &sig));
    assert!(!ks[0].verify("ssh-ed25519", b"other", &sig));
    assert!(!ks[0].verify("rsa-sha2-256", &msg, &sig));
}

#[test]
fn who_may_log_in() {
    let passwd = "root:x:0:0:root:/root:/bin/sh\nkirati:x:1000:1000::/home/kirati:/bin/ash\n";
    let root = auth::find_user(passwd, "root").unwrap();
    let k = auth::find_user(passwd, "kirati").unwrap();
    assert_eq!((k.uid, k.home.as_str(), k.shell.as_str()), (1000, "/home/kirati", "/bin/ash"));
    assert!(auth::find_user(passwd, "nobody").is_none());
    // OpenSSH's defaults: root by key only.
    let p = auth::policy("");
    assert_eq!(p.methods(&root), vec!["publickey"]);
    assert_eq!(p.methods(&k), vec!["publickey", "password"]);
    let p = auth::policy("PermitRootLogin yes\nPermitRootLogin no\nPasswordAuthentication no\n");
    assert_eq!(p.root, RootLogin::Yes); // the first value wins, as in sshd
    assert_eq!(p.methods(&k), vec!["publickey"]);
    assert!(auth::policy("PermitRootLogin no").methods(&root).is_empty());
    assert!(auth::locked("!$6$abc") && !auth::locked("*"));
    assert_eq!(auth::shadow_hash("root:*:1::::::\nkirati:$6$s$h:1::::::\n", "kirati").as_deref(), Some("$6$s$h"));
}

#[test]
fn malformed_input_is_an_error_not_a_crash() {
    // Every prefix of a KEXINIT, and some noise, parse to None rather than panicking.
    let ours = KexInit::ours(&[0; 16], false);
    for n in 0..ours.len() {
        let _ = KexInit::parse(&ours[..n]);
    }
    let mut x: u32 = 12345;
    for _ in 0..2000 {
        let mut b = vec![0u8; (x % 300) as usize];
        for byte in b.iter_mut() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *byte = x as u8;
        }
        let _ = KexInit::parse(&b);
        let _ = UserKey::from_blob(&b);
        let _ = keys::authorized_keys(&String::from_utf8_lossy(&b));
        let mut d = Direction::new();
        if b.len() >= 4 {
            let first: [u8; 4] = b[..4].try_into().unwrap();
            if let Ok(n) = d.rest_len(&first) {
                if n <= b.len() - 4 {
                    let _ = d.open(&first, &b[4..4 + n]);
                }
            }
        }
    }
}

#[test]
fn a_packet_that_does_not_fill_whole_blocks_is_refused() {
    let d = Direction::with(Cipher::new("aes256-gcm@openssh.com", &[1; 64], &[2; 12]), 0);
    assert!(d.rest_len(&32u32.to_be_bytes()).is_ok());
    assert_eq!(d.rest_len(&33u32.to_be_bytes()), Err(transport::PacketError::BadPadding));
    let none = Direction::new();
    assert!(none.rest_len(&12u32.to_be_bytes()).is_ok());
    assert_eq!(none.rest_len(&13u32.to_be_bytes()), Err(transport::PacketError::BadPadding));
}

#[test]
fn new_keys_are_asked_for_in_time() {
    let mut d = Direction::with(Cipher::new("chacha20-poly1305@openssh.com", &[1; 64], &[]), 0);
    assert!(!d.needs_rekey() && !d.exhausted());
    d.seal(b"x", &[0; 64]);
    assert_eq!(d.packets, 1);
    assert!(d.bytes > 0);
    d.packets = transport::REKEY_PACKETS;
    assert!(d.needs_rekey() && !d.exhausted());
    d.packets = transport::LAST_PACKETS;
    assert!(d.exhausted());
    // new keys: the counts start again
    d.set_cipher(Cipher::new("chacha20-poly1305@openssh.com", &[3; 64], &[]));
    assert!(!d.needs_rekey() && !d.exhausted() && d.packets == 0 && d.bytes == 0);
    d.bytes = transport::REKEY_BYTES;
    assert!(d.needs_rekey());
    // before the first exchange there are no keys to renew
    let mut n = Direction::new();
    n.packets = transport::LAST_PACKETS;
    assert!(!n.needs_rekey() && !n.exhausted());
}

#[test]
fn rsa_keys_with_a_bad_exponent_or_too_few_bits_are_refused() {
    let blob = |e: &[u8], n: &[u8]| {
        let mut w = Writer::default();
        w.text("ssh-rsa").string(e).string(n);
        w.0
    };
    let mut n2048 = vec![0u8; 257];
    n2048[1] = 0x80; // 2048 bits, top bit set (an mpint with its zero byte)
    n2048[256] = 1;
    assert!(UserKey::from_blob(&blob(&[1, 0, 1], &n2048)).is_some(), "65537, 2048 bits");
    assert!(UserKey::from_blob(&blob(&[3], &n2048)).is_some(), "3");
    assert!(UserKey::from_blob(&blob(&[1], &n2048)).is_none(), "e = 1: the signature would be the message");
    assert!(UserKey::from_blob(&blob(&[2], &n2048)).is_none(), "even");
    assert!(UserKey::from_blob(&blob(&[1, 0, 0], &n2048)).is_none(), "even");
    assert!(UserKey::from_blob(&blob(&[], &n2048)).is_none(), "none");
    assert!(UserKey::from_blob(&blob(&[1; 9], &n2048)).is_none(), "over 64 bits");
    // 2041 bits in 256 bytes: counted to the top bit, refused
    let mut n2041 = vec![0u8; 256];
    n2041[0] = 0x01;
    n2041[255] = 1;
    assert!(UserKey::from_blob(&blob(&[1, 0, 1], &n2041)).is_none());
}

#[test]
fn sshd_config_allow_deny_match_and_root() {
    let u = |name: &str, uid: u32| auth::User { name: name.into(), uid, gid: 100, home: format!("/home/{name}"), shell: "/bin/sh".into() };
    let p = auth::policy("AllowUsers somchai boss@10.0.0.*\nDenyUsers bad*\nAllowGroups office\n");
    let office = vec!["office".to_string()];
    assert!(p.allowed(&u("somchai", 1000), &office, "192.168.1.5"));
    assert!(p.allowed(&u("boss", 1001), &office, "10.0.0.7"));
    assert!(!p.allowed(&u("boss", 1001), &office, "10.0.1.7"), "@host is matched");
    assert!(!p.allowed(&u("noi", 1002), &office, "10.0.0.7"), "not in AllowUsers");
    assert!(!p.allowed(&u("somchai", 1000), &[], "10.0.0.7"), "not in AllowGroups");
    let p = auth::policy("DenyUsers bad*\nDenyGroups guests");
    assert!(!p.allowed(&u("badguy", 1003), &[], ""));
    assert!(!p.allowed(&u("noi", 1002), &["guests".into()], ""));
    assert!(p.allowed(&u("noi", 1002), &["office".into()], ""));
    // Match blocks: what tightens is taken for everyone, what loosens is not
    let p = auth::policy("PasswordAuthentication yes\nPermitRootLogin prohibit-password\nMatch User guest\n  PasswordAuthentication no\n  PermitRootLogin yes\n  DenyUsers guest\n  MaxAuthTries 3\n");
    assert!(!p.password && p.root == RootLogin::ProhibitPassword && p.max_tries == 3);
    assert!(!p.allowed(&u("guest", 1004), &[], ""));
    // forced-commands-only: no root at all (no forced command is carried out); "Key=value" read
    assert_eq!(auth::policy("PermitRootLogin forced-commands-only").root, RootLogin::No);
    assert_eq!(auth::policy("PermitRootLogin=yes").root, RootLogin::Yes);
    assert_eq!(auth::policy("PermitRootLogin maybe").root, RootLogin::No, "not understood: no");
    // root with prohibit-password: keys only; MaxAuthTries never above 6
    assert_eq!(auth::policy("").methods(&u("root", 0)), vec!["publickey"]);
    assert_eq!(auth::policy("MaxAuthTries 50").max_tries, 6);
    assert!(auth::policy("").strict_modes && !auth::policy("StrictModes no").strict_modes);
}

#[test]
fn patterns_as_sshd_matches_them() {
    for (p, t, want) in [("*", "", true), ("a*", "abc", true), ("a?c", "abc", true), ("a?c", "ac", false), ("*b*", "abc", true), ("*.local", "x.local", true), ("10.0.0.*", "10.0.1.1", false), ("a*b*c", "aXbYbZc", true), ("abc", "abcd", false)] {
        assert_eq!(auth::pattern_matches(p, t), want, "{p} {t}");
    }
    // a long hostile pattern is still quick (no backtracking blow-up)
    let p = "*a".repeat(200);
    let t = "a".repeat(5000) + "b";
    let start = std::time::Instant::now();
    assert!(!auth::pattern_matches(&p, &t));
    assert!(start.elapsed().as_secs() < 2);
}

#[test]
fn shadow_expiry_groups_and_the_stand_in() {
    let e = auth::shadow_entry("noi:$6$s$h:19000:0:99999:7::20000:\nold:$6$s$h:1::::::x\n", "noi").unwrap();
    assert_eq!(e.expires, Some(20000));
    assert!(!e.expired(19999) && e.expired(20000));
    assert!(auth::shadow_entry("old:$6$s$h:1:::::x:\n", "old").unwrap().expired(1), "a field not a number: expired");
    assert!(auth::shadow_entry("x:y\n", "").is_none());
    let u = auth::User { name: "noi".into(), uid: 1002, gid: 100, home: "/home/noi".into(), shell: "/bin/sh".into() };
    assert_eq!(auth::groups_of("users:x:100:\noffice:x:1500:boss,noi\nwheel:x:10:root\n", &u), vec!["users", "office"]);
    // the ids a session takes, worked out before the fork (MEDIUM-08): its own first, each once
    let g = "users:x:100:noi\noffice:x:1500:boss,noi\nwheel:x:10:root\nnoisy:x:20:noiz\nbad:x:zz:noi\ntty:x:5:\n";
    assert_eq!(auth::group_ids(g, &u), vec![100, 1500]);
    assert_eq!(auth::tty_gid(g), Some(5));
    assert_eq!(auth::tty_gid("users:x:100:\n"), None);
    // the stand-in is a sha512-crypt hash: verify works it out, and no ordinary word matches it
    assert!(auth::STAND_IN_HASH.starts_with("$6$"));
    assert!(!phai_crypto::shacrypt::verify(b"", auth::STAND_IN_HASH) && !phai_crypto::shacrypt::verify(b"password", auth::STAND_IN_HASH));
    // a password longer than shacrypt takes is wrong at once
    let long = vec![b'a'; phai_crypto::shacrypt::MAX_PASSWORD + 1];
    let start = std::time::Instant::now();
    assert!(!phai_crypto::shacrypt::verify(&long, "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1"));
    assert!(start.elapsed().as_millis() < 50);
    // StrictModes
    assert!(auth::safe_owner_and_mode(1002, 0o100600, 1002) && auth::safe_owner_and_mode(0, 0o40755, 1002));
    assert!(!auth::safe_owner_and_mode(1003, 0o100600, 1002), "someone else's file");
    assert!(!auth::safe_owner_and_mode(1002, 0o100620, 1002) && !auth::safe_owner_and_mode(0, 0o41777, 1002), "writable by others");
    // the log: no line breaks from a client
    assert_eq!(auth::for_log("root\nfake line"), "root?fake line");
    assert!(auth::for_log(&"x".repeat(500)).chars().count() <= 65);
}

#[test]
fn the_guard_per_address() {
    use crate::guard::{self, Guard, Refused};
    use std::net::IpAddr;
    let g = Guard::new();
    let a: IpAddr = "192.168.1.9".parse().unwrap();
    let b: IpAddr = "192.168.1.10".parse().unwrap();
    // at most PER_SOURCE waiting from one address; another address is not held up
    let mut held: Vec<_> = (0..guard::PER_SOURCE).map(|_| g.admit(a, 1000).unwrap()).collect();
    assert_eq!(g.admit(a, 1000).err().unwrap(), Refused::TooMany);
    let tb = g.admit(b, 1000).unwrap();
    // one logs in: a place frees; a dropped ticket gives its place back too
    g.logged_in(&mut held[0]);
    let t = g.admit(a, 1000).unwrap();
    drop(t);
    let t = g.admit(a, 1000).unwrap();
    // failed logins: FAILS within the window shut the address out, doubling each time
    for i in 0..guard::FAILS {
        assert_eq!(g.failed(&t, 1000 + i as u64), i + 1 == guard::FAILS);
    }
    assert_eq!(g.admit(a, 1010).err().unwrap(), Refused::Penalised(guard::PENALTY - 1));
    assert!(g.admit(b, 1010).is_ok(), "only that address");
    let later = 1009 + guard::PENALTY + 1;
    drop(held);
    for i in 0..guard::FAILS {
        g.failed(&t, later + i as u64);
    }
    assert!(matches!(g.admit(a, later + 20), Err(Refused::Penalised(n)) if n > guard::PENALTY), "doubled");
    // failures spread wider than the window never add up
    let c: IpAddr = "10.1.1.1".parse().unwrap();
    let tc = g.admit(c, 0).unwrap();
    for i in 0..(guard::FAILS * 3) as u64 {
        assert!(!g.failed(&tc, i * (guard::WINDOW / 4)));
    }
    // IPv6: one /64 is one source; IPv4-mapped is IPv4
    let v6a: IpAddr = "2001:db8:1:2::5".parse().unwrap();
    let v6b: IpAddr = "2001:db8:1:2:ffff::9".parse().unwrap();
    assert_eq!(guard::Source::of(v6a), guard::Source::of(v6b));
    assert_eq!(guard::Source::of("::ffff:192.168.1.9".parse().unwrap()), guard::Source::of(a));
    drop((tb, t, tc));
}

#[test]
fn the_guard_under_a_flood_of_addresses() {
    use crate::guard::{self, Guard, Refused};
    use std::net::{IpAddr, Ipv4Addr};
    let g = Guard::new();
    // many addresses, one at a time, each gone at once: the table stays bounded
    for i in 0..(guard::MAX_SOURCES as u32 * 3) {
        let t = g.admit(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + i)), 5000).unwrap();
        drop(t);
    }
    assert!(g.remembered() <= guard::MAX_SOURCES);
    // many waiting at once: at most MAX_UNAUTH in all
    let held: Vec<_> = (0..guard::MAX_UNAUTH).map(|i| g.admit(IpAddr::V4(Ipv4Addr::from(0x0b00_0000 + i)), 5000).unwrap()).collect();
    assert_eq!(g.admit(IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)), 5000).err().unwrap(), Refused::Busy);
    drop(held);
    assert!(g.admit(IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)), 5000).is_ok());
}

#[test]
fn a_way_through_only_where_the_config_opens_it() {
    use crate::auth::policy;
    let g = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // Alpine's file: nothing for anyone; OpenSSH's default "any" is not taken
    assert!(!policy("AllowTcpForwarding no\n").may_open("root", &g(&["root"]), "127.0.0.1", 3306));
    assert!(!policy("").may_open("root", &[], "127.0.0.1", 22));
    assert!(!policy("AllowTcpForwarding yes\nPermitOpen any\n").may_open("root", &[], "127.0.0.1", 3306));
    assert!(!policy("AllowTcpForwarding yes\n").may_open("root", &[], "127.0.0.1", 3306));
    // ฐานข้อมูลไผ่'s block, as phaid writes it after the file's own lines
    let f = policy(
        "PermitRootLogin prohibit-password\nAllowTcpForwarding no\nX11Forwarding no\n\n# ฐานข้อมูลไผ่ through SSH\nMatch Group phai-sql-ssh\n\tAllowTcpForwarding local\n\tPermitOpen 127.0.0.1:3306 LocalHost:3306\n",
    );
    assert!(f.may_open("somchai", &g(&["users", "phai-sql-ssh"]), "127.0.0.1", 3306));
    assert!(f.may_open("somchai", &g(&["phai-sql-ssh"]), "localhost", 3306));
    assert!(!f.may_open("somchai", &g(&["phai-sql-ssh"]), "127.0.0.1", 22), "only the database");
    assert!(!f.may_open("somchai", &g(&["phai-sql-ssh"]), "10.0.0.5", 3306), "nowhere else");
    assert!(!f.may_open("noi", &g(&["users"]), "127.0.0.1", 3306), "not in the group");
    assert!(f.root == crate::auth::RootLogin::ProhibitPassword, "the rest read as before");
    // a block Phai cannot match loosens nothing; a later block does not undo the first's value
    assert!(!policy("Match Address 10.0.0.0/8\nAllowTcpForwarding yes\nPermitOpen 127.0.0.1:3306\n").may_open("a", &[], "127.0.0.1", 3306));
    assert!(!policy("Match Group !x\nAllowTcpForwarding yes\nPermitOpen 127.0.0.1:3306\n").may_open("a", &[], "127.0.0.1", 3306));
    let two = policy("Match User a\nAllowTcpForwarding no\nMatch Group g\nAllowTcpForwarding yes\nPermitOpen 127.0.0.1:3306\n");
    assert!(!two.may_open("a", &g(&["g"]), "127.0.0.1", 3306));
    assert!(two.may_open("b", &g(&["g"]), "127.0.0.1", 3306));
    // Match User and Group together: both must hold
    let both = policy("Match User a Group g\nAllowTcpForwarding local\nPermitOpen [::1]:3306 127.0.0.1:*\n");
    assert!(both.may_open("a", &g(&["g"]), "::1", 3306) && !both.may_open("a", &[], "::1", 3306) && !both.may_open("a", &g(&["g"]), "127.0.0.1", 3306));
}

/// The one rule of names (docs/name-rules.md); an account made by hand keeps its very name.
#[test]
fn a_name_is_read_by_the_one_rule() {
    let passwd = "kirati:x:1000:1000::/home/kirati:/bin/sh\njohn.doe:x:1001:1001::/home/j:/bin/sh\nBackup:x:1002:1002::/b:/bin/sh\n";
    for (given, is) in phai_sys::login::TRICKS {
        assert_eq!(crate::auth::login_of(passwd, given).as_deref(), *is, "{given:?}");
    }
    assert_eq!(crate::auth::login_of(passwd, "john.doe").as_deref(), Some("john.doe"));
    assert_eq!(crate::auth::login_of(passwd, "Backup").as_deref(), Some("Backup"));
}
