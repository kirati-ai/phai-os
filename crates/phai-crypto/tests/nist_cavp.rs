//! phai-crypto against NIST CAVP's test vectors (the validation suites of FIPS 180-4, 198-1, 186-4 and
//! SP 800-38D): SHA-1/256/384/512 short, long and Monte Carlo messages; HMAC with SHA-1/256/384;
//! AES-128/256-GCM both ways; ECDSA P-256/P-384 and RSA PKCS #1 v1.5 / PSS signature checks. The
//! files are not in git: testdata/nist/get.sh downloads them (README.md there). Each test prints
//! one line: cases, right, skipped and why; docs/cert/phai-crypto.md quotes them.
//!
//! Run: `sh crates/phai-crypto/testdata/nist/get.sh` once, then
//! `cargo test -p phai-crypto --test nist_cavp -- --nocapture` (`PHAI_NIST=1`: missing files fail).

use phai_crypto::{aes, ecdsa, mac, md, rsa, sha512, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/nist").join(format!("{name}.rsp"))
}

/// The file's text, or None (said on stderr) when get.sh has not been run.
fn file(name: &str) -> Option<String> {
    match std::fs::read_to_string(path(name)) {
        Ok(t) => Some(t),
        Err(_) if std::env::var_os("PHAI_NIST").is_none() => {
            eprintln!("{name}: NIST's file is not here; run testdata/nist/get.sh (skipped)");
            None
        }
        Err(e) => panic!("{name}: {e} (PHAI_NIST is set: the files must be here)"),
    }
}

fn hex(s: &str) -> Vec<u8> {
    // NIST drops a leading zero nibble now and then (an RSA signature S): one is put back
    let s = s.trim();
    let s = if s.len() % 2 == 1 { format!("0{s}") } else { s.to_string() };
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex")).collect()
}

type Fields = BTreeMap<String, String>;

/// A .rsp file as its cases: each case's fields with the bracketed section's and the fields that
/// stand before the cases (`n = ` of RSA, `Seed = ` of Monte) underneath. A case is a run of lines
/// between blank lines that holds `trigger`; a run without it only sets fields for those after.
fn cases(text: &str, trigger: &[&str]) -> Vec<Fields> {
    let mut out = Vec::new();
    let mut context = Fields::new();
    let mut run = Fields::new();
    let mut flush = |run: &mut Fields, context: &mut Fields, out: &mut Vec<Fields>| {
        if run.is_empty() {
            return;
        }
        if trigger.iter().any(|t| run.contains_key(*t)) {
            let mut c = context.clone();
            c.extend(std::mem::take(run));
            out.push(c);
        } else {
            context.extend(std::mem::take(run));
        }
    };
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        if line.is_empty() {
            flush(&mut run, &mut context, &mut out);
        } else if let Some(sec) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            flush(&mut run, &mut context, &mut out);
            if let Some((k, v)) = sec.split_once('=') {
                context.insert(k.trim().to_string(), v.trim().to_string());
            } else {
                // [P-256,SHA-256]
                let (curve, hash) = sec.split_once(',').unwrap_or((sec, ""));
                context.insert("curve".into(), curve.into());
                context.insert("hash".into(), hash.into());
            }
        } else if let Some((k, v)) = line.split_once('=') {
            run.insert(k.trim().to_string(), v.trim().to_string());
        } else {
            run.insert(line.to_string(), String::new()); // FAIL
        }
    }
    flush(&mut run, &mut context, &mut out);
    out
}

/// Right and wrong, and what was skipped and why.
struct Tally {
    name: String,
    cases: usize,
    right: usize,
    wrong: Vec<String>,
    skipped: BTreeMap<&'static str, usize>,
}

impl Tally {
    fn new(name: &str) -> Tally {
        Tally { name: name.into(), cases: 0, right: 0, wrong: Vec::new(), skipped: BTreeMap::new() }
    }
    fn case(&mut self, ok: bool, what: impl FnOnce() -> String) {
        self.cases += 1;
        if ok {
            self.right += 1;
        } else if self.wrong.len() < 10 {
            self.wrong.push(what());
        } else {
            self.wrong.push(String::new());
        }
    }
    fn skip(&mut self, why: &'static str) {
        *self.skipped.entry(why).or_default() += 1;
    }
    fn check(self) {
        let skipped: Vec<String> = self.skipped.iter().map(|(w, n)| format!("{n} {w}")).collect();
        println!("NIST {}: {} cases, {} right, {} skipped{}", self.name, self.cases, self.right, self.skipped.values().sum::<usize>(), if skipped.is_empty() { String::new() } else { format!(" ({})", skipped.join("; ")) });
        assert!(self.wrong.is_empty(), "{}: {} wrong, first: {:?}", self.name, self.wrong.len(), &self.wrong[..self.wrong.len().min(3)]);
        assert!(self.cases > 0, "{}: no cases read", self.name);
    }
}

// ---------------------------------------------------------------- FIPS 180-4 (SHAVS)

fn sha(name: &str, f: fn(&[u8]) -> Vec<u8>) {
    for kind in ["ShortMsg", "LongMsg"] {
        let Some(text) = file(&format!("{name}{kind}")) else { return };
        let mut t = Tally::new(&format!("{name}{kind}"));
        for c in cases(&text, &["MD"]) {
            let bits: usize = c["Len"].parse().unwrap();
            let msg = hex(&c["Msg"]);
            let msg = &msg[..bits / 8];
            t.case(f(msg) == hex(&c["MD"]), || format!("Len {bits}"));
        }
        t.check();
    }
    // Monte Carlo (SHAVS 6.4): 100 checkpoints of 1000 hashes, each over the three before it
    let Some(text) = file(&format!("{name}Monte")) else { return };
    let mut t = Tally::new(&format!("{name}Monte"));
    let all = cases(&text, &["MD"]);
    let mut seed = hex(&all[0]["Seed"]);
    for c in &all {
        let mut md = [seed.clone(), seed.clone(), seed.clone()];
        for _ in 3..1003 {
            let m = [&md[0][..], &md[1][..], &md[2][..]].concat();
            md = [md[1].clone(), md[2].clone(), f(&m)];
        }
        seed = md[2].clone();
        t.case(seed == hex(&c["MD"]), || format!("COUNT {}", c["COUNT"]));
    }
    t.check();
}

#[test]
fn sha1_shavs() {
    sha("SHA1", |m| md::sha1(m).to_vec());
}

#[test]
fn sha256_shavs() {
    sha("SHA256", |m| Sha256::digest(m).to_vec());
}

#[test]
fn sha384_shavs() {
    sha("SHA384", |m| sha512::sha384(m).to_vec());
}

#[test]
fn sha512_shavs() {
    sha("SHA512", |m| sha512::Sha512::digest(m).to_vec());
}

// ---------------------------------------------------------------- FIPS 198-1 (HMACVS)

#[test]
fn hmac_hmacvs() {
    let Some(text) = file("HMAC") else { return };
    let mut t = Tally::new("HMAC");
    for c in cases(&text, &["Mac"]) {
        let (key, msg, want) = (hex(&c["Key"]), hex(&c["Msg"]), hex(&c["Mac"]));
        let full = match c["L"].as_str() {
            "20" => md::hmac_sha1(&key, &msg).to_vec(),
            "32" => mac::hmac(mac::Hash::Sha256, &key, &msg),
            "48" => mac::hmac(mac::Hash::Sha384, &key, &msg),
            _ => {
                t.skip("HMAC over SHA-224 or SHA-512: not in phai-crypto's HMAC (no TLS suite or Phai program uses them)");
                continue;
            }
        };
        // Tlen: the tag cut to its first bytes (FIPS 198-1 5)
        t.case(full[..want.len()] == want[..], || format!("L {} Count {}", c["L"], c["Count"]));
    }
    t.check();
}

// ---------------------------------------------------------------- SP 800-38D (GCMVS)

fn gcm(name: &str, encrypt: bool) {
    let Some(text) = file(name) else { return };
    let mut t = Tally::new(name);
    for c in cases(&text, &["Tag"]) {
        let iv = hex(&c["IV"]);
        let Ok(nonce) = <[u8; 12]>::try_from(&iv[..]) else {
            t.skip("an IV other than 96 bits: gcm_seal/gcm_open take 12 bytes, as TLS and SSH use");
            continue;
        };
        let (key, aad, tag) = (hex(&c["Key"]), hex(&c["AAD"]), hex(&c["Tag"]));
        if encrypt {
            let pt = hex(&c["PT"]);
            let sealed = aes::gcm_seal(&key, &nonce, &aad, &pt);
            let (ct, full) = sealed.split_at(pt.len());
            // Taglen: the tag cut to its first bytes (SP 800-38D 5.2.1.2)
            t.case(ct == hex(&c["CT"]) && full[..tag.len()] == tag[..], || format!("Keylen {} Count {}", c["Keylen"], c["Count"]));
        } else {
            if tag.len() != 16 {
                t.skip("a tag shorter than 128 bits: gcm_open checks the whole tag, as TLS sends it");
                continue;
            }
            let sealed = [hex(&c["CT"]), tag].concat();
            let got = aes::gcm_open(&key, &nonce, &aad, &sealed);
            let ok = if c.contains_key("FAIL") { got.is_none() } else { got == Some(hex(&c["PT"])) };
            t.case(ok, || format!("Keylen {} Count {}", c["Keylen"], c["Count"]));
        }
    }
    t.check();
}

#[test]
fn aes_128_gcm_encrypt_gcmvs() {
    gcm("gcmEncryptExtIV128", true);
}

#[test]
fn aes_256_gcm_encrypt_gcmvs() {
    gcm("gcmEncryptExtIV256", true);
}

#[test]
fn aes_128_gcm_decrypt_gcmvs() {
    gcm("gcmDecrypt128", false);
}

#[test]
fn aes_256_gcm_decrypt_gcmvs() {
    gcm("gcmDecrypt256", false);
}

// ---------------------------------------------------------------- FIPS 186-4 ECDSA SigVer

#[test]
fn ecdsa_sigver() {
    let Some(text) = file("SigVer") else { return };
    let mut t = Tally::new("ECDSA SigVer");
    for c in cases(&text, &["Result"]) {
        let (curve, size) = match c["curve"].as_str() {
            "P-256" => (ecdsa::Curve::p256(), 32),
            "P-384" => (ecdsa::Curve::p384(), 48),
            _ => {
                t.skip("a curve other than P-256 and P-384 (P-192, P-224, P-521, K-, B-: not in TLS's groups phai-tls takes)");
                continue;
            }
        };
        let msg = hex(&c["Msg"]);
        let digest = match c["hash"].as_str() {
            "SHA-256" => Sha256::digest(&msg).to_vec(),
            "SHA-384" => sha512::sha384(&msg).to_vec(),
            "SHA-512" => sha512::Sha512::digest(&msg).to_vec(),
            _ => {
                t.skip("SHA-1 or SHA-224 (no TLS 1.2/1.3 signature scheme phai-tls takes)");
                continue;
            }
        };
        let pad = |s: &str| {
            let b = hex(s);
            let mut v = vec![0u8; size.max(b.len()) - b.len()];
            v.extend_from_slice(&b);
            v
        };
        let mut public = vec![4u8];
        public.extend_from_slice(&pad(&c["Qx"]));
        public.extend_from_slice(&pad(&c["Qy"]));
        let ok = curve.verify(&public, &digest, &pad(&c["R"]), &pad(&c["S"]));
        let want = c["Result"].starts_with('P');
        t.case(ok == want, || format!("{} {} Result {}", c["curve"], c["hash"], c["Result"]));
    }
    t.check();
}

// ---------------------------------------------------------------- FIPS 186-3 RSA SigVer

fn rsa_sigver(name: &str, pss: bool) {
    let Some(text) = file(name) else { return };
    let mut t = Tally::new(name);
    for c in cases(&text, &["Result"]) {
        let h = match c["SHAAlg"].as_str() {
            "SHA256" => rsa::Hash::Sha256,
            "SHA384" => rsa::Hash::Sha384,
            "SHA512" => rsa::Hash::Sha512,
            _ => {
                t.skip("SHA-1 or SHA-224 (no TLS signature scheme phai-tls takes)");
                continue;
            }
        };
        let e: Vec<u8> = hex(&c["e"]).into_iter().skip_while(|&b| b == 0).collect();
        let key = rsa::PublicKey { n: hex(&c["n"]), e };
        let msg = hex(&c["Msg"]);
        // a signature is as long as the modulus (RFC 8017 8.2.2): NIST's S may lose leading zeros
        let s = hex(&c["S"]);
        let mut sig = vec![0u8; key.n.len().saturating_sub(s.len())];
        sig.extend_from_slice(&s);
        // NIST writes an empty salt as 00
        let salt = if c.get("SaltVal").is_some_and(|v| v != "00") { hex(&c["SaltVal"]).len() } else { 0 };
        if pss && salt != h.digest(&[]).len() {
            t.skip("PSS with a salt not as long as the hash: verify_pss takes what TLS 1.3 requires (RFC 8446 4.2.3)");
            continue;
        }
        let ok = if pss { key.verify_pss(h, &msg, &sig) } else { key.verify_pkcs1(h, &msg, &sig) };
        let want = c["Result"].starts_with('P');
        t.case(ok == want, || format!("mod {} {} Result {}", c["mod"], c["SHAAlg"], c["Result"]));
    }
    t.check();
}

#[test]
fn rsa_pkcs1_sigver() {
    rsa_sigver("SigVer15_186-3", false);
}

#[test]
fn rsa_pss_sigver() {
    rsa_sigver("SigVerPSS_186-3", true);
}

/// The .rsp reader itself: sections, the fields before the cases, FAIL.
#[test]
fn the_rsp_reader() {
    let text = "# c\n[mod = 1024]\n\nn = 0a\n\nSHAAlg = SHA256\ne = 03\nResult = P\n\nSHAAlg = SHA1\nResult = F (2)\n\n[L=20]\n\nCount = 0\nTag = 01\nFAIL\n";
    let r = cases(text, &["Result"]);
    assert_eq!(r.len(), 2);
    assert_eq!((r[0]["mod"].as_str(), r[0]["n"].as_str(), r[0]["e"].as_str()), ("1024", "0a", "03"));
    let g = cases(text, &["Tag"]);
    assert!(g[0].contains_key("FAIL") && g[0]["L"] == "20");
}
