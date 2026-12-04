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
        let mut a = Direction { cipher: cipher.clone(), seq: 3 };
        let mut b = Direction { cipher, seq: 3 };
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
        let mut a = Direction { cipher: Cipher::new(name, &[1; 64], &[2; 12]), seq: 0 };
        let mut b = Direction { cipher: Cipher::new(name, &[1; 64], &[2; 12]), seq: 0 };
        let mut p = a.seal(b"secret", &[0; 64]);
        let last = p.len() - 20;
        p[last] ^= 1;
        let first: [u8; 4] = p[..4].try_into().unwrap();
        assert_eq!(b.open(&first, &p[4..]), Err(transport::PacketError::BadMac), "{name}");
    }
}

#[test]
fn chacha_packets_differ_by_sequence_number() {
    let mut a = Direction { cipher: Cipher::new("chacha20-poly1305@openssh.com", &[1; 64], &[]), seq: 0 };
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
    client.cipher_cs = vec!["aes256-gcm@openssh.com".into(), "chacha20-poly1305@openssh.com".into()];
    let a = transport::agree(&client).unwrap();
    assert_eq!(a.kex, "curve25519-sha256");
    assert_eq!(a.cipher_cs, "aes256-gcm@openssh.com");
    assert!(a.strict && a.ext_info);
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
