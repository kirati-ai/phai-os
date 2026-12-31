//! Names of the network, asked through Rust's std and by getaddrinfo itself; linked with musl and with Phai's libr, the two say the same
//! but where docs/results says otherwise.
//!   names serve           answers DNS at 127.0.0.1 (all well), .2 (silent), .3 (all well), .5 (SERVFAIL), .6 (lies first); nobody at .4
//!   names ask NAME...     what std's lookup says, and how long it took in whole seconds
//!   names raw             getaddrinfo's own cases
//!   names many N          N threads asking at once, 20 times each
use std::ffi::{c_char, c_int, CStr, CString};
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, ToSocketAddrs, UdpSocket};
use std::time::Instant;

fn name_of(q: &[u8]) -> (String, usize) {
    let (mut s, mut p) = (String::new(), 12);
    while p < q.len() && q[p] != 0 {
        let l = q[p] as usize;
        s += &String::from_utf8_lossy(&q[p + 1..p + 1 + l]).to_lowercase();
        s.push('.');
        p += 1 + l;
    }
    s.pop();
    (s, p + 5)
}
fn reply(q: &[u8], tcp: bool, me: u8) -> Vec<Vec<u8>> {
    let (n, end) = name_of(q);
    let v6 = q[end - 3] == 28;
    let (mut code, mut cut, mut recs): (u8, bool, Vec<(Option<&str>, u16, Vec<u8>)>) = (0, false, vec![]);
    let a = |b: u8| if v6 { let mut x = vec![0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]; x.push(b); (None, 28, x) } else { (None, 1, vec![192, 0, 2, b]) };
    let wire = |n: &str| { let mut w = vec![]; for l in n.split('.') { w.push(l.len() as u8); w.extend(l.bytes()); } w.push(0); w };
    if me == 5 {
        code = 2;
    }
    match n.as_str() {
        _ if code != 0 => {}
        "ok.test" | "ok.lan.test" | "two.words.lan.test" => recs.push(a(1)),
        "four.test" => if !v6 { recs.push(a(4)) },
        "six.test" => if v6 { recs.push(a(6)) },
        "empty.test" => {}
        "alias.test" => { recs.push((None, 5, wire("b.test"))); let (_, k, d) = a(9); recs.push((Some("b.test"), k, d)) }
        "round.test" => recs.push((None, 5, wire("round.test"))),
        "evil.test" => { let (_, k, d) = a(66); recs.push((Some("other.test"), k, d)) }
        "many.test" => if tcp { (1..=40).for_each(|i| recs.push(a(i))) } else { cut = true },
        "half.test" => if v6 { return vec![] } else { recs.push(a(5)) },
        "silent.test" => return vec![],
        _ => code = 3,
    }
    let mut m = q[..end].to_vec();
    (m[2], m[3]) = (0x81 | (cut as u8) << 1, 0x80 | code);
    (m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11]) = (0, 1, 0, recs.len() as u8, 0, 0, 0, 0);
    for (o, k, d) in &recs {
        match o { Some(o) => m.extend(wire(o)), None => m.extend([0xc0, 12]) }
        m.extend([(k >> 8) as u8, *k as u8, 0, 1, 0, 0, 0, 60, 0, d.len() as u8]);
        m.extend(d);
    }
    if me != 6 {
        return vec![m];
    }
    // a liar's before the true one: another number, another name, a question, rubbish
    let mut bad = m.clone();
    if let Some(x) = bad.last_mut() { *x = 66 }
    let mut id = bad.clone(); id[0] ^= 0x55;
    let mut other = bad.clone(); other[13] = b'z';
    let mut quest = bad; quest[2] &= 0x7f;
    vec![id, other, quest, vec![1, 2, 3], vec![], m]
}
fn serve() {
    for me in [1u8, 2, 3, 5, 6] {
        let u = UdpSocket::bind((IpAddr::from([127, 0, 0, me]), 53)).unwrap();
        std::thread::spawn(move || {
            let mut b = [0; 1500];
            while let Ok((n, who)) = u.recv_from(&mut b) {
                if name_of(&b[..n]).0 == "flood.test" {
                    // never the answer, without end (while a second goes by for each question)
                    let end = Instant::now();
                    while end.elapsed().as_secs() < 6 { let _ = u.send_to(&[7; 40], who); }
                    continue;
                }
                if me != 2 && n > 16 { for m in reply(&b[..n], false, me) { let _ = u.send_to(&m, who); } }
            }
        });
        let t = TcpListener::bind((IpAddr::from([127, 0, 0, me]), 53)).unwrap();
        std::thread::spawn(move || {
            for c in t.incoming().flatten() {
                let mut c = c;
                let mut l = [0; 2];
                if c.read_exact(&mut l).is_err() { continue }
                let mut q = vec![0; u16::from_be_bytes(l) as usize];
                if c.read_exact(&mut q).is_err() { continue }
                for m in reply(&q, true, 1) {
                    // in two pieces, as the network may
                    let mut w = (m.len() as u16).to_be_bytes().to_vec();
                    w.extend(m);
                    let (a, b) = w.split_at(w.len() / 2);
                    let _ = c.write_all(a); let _ = c.flush();
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    let _ = c.write_all(b);
                }
            }
        });
    }
    println!("answering");
    loop { std::thread::park() }
}
fn ask(n: &str) -> String {
    match (n, 80).to_socket_addrs() {
        Ok(l) => l.map(|a| a.ip().to_string()).collect::<Vec<_>>().join(" "),
        Err(e) => e.to_string(),
    }
}

#[repr(C)]
struct Info { flags: c_int, family: c_int, kind: c_int, proto: c_int, len: u32, addr: *const u8, canon: *const c_char, next: *mut Info }
extern "C" {
    fn getaddrinfo(n: *const c_char, s: *const c_char, h: *const Info, o: *mut *mut Info) -> c_int;
    fn freeaddrinfo(p: *mut Info);
    fn gai_strerror(n: c_int) -> *const c_char;
}
fn raw(n: Option<&str>, s: Option<&str>, h: Option<(c_int, c_int, c_int, c_int)>) {
    let (cn, cs) = (n.map(|n| CString::new(n).unwrap()), s.map(|s| CString::new(s).unwrap()));
    let p = |c: &Option<CString>| c.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
    let hint = h.map(|(flags, family, kind, proto)| Info { flags, family, kind, proto, len: 0, addr: std::ptr::null(), canon: std::ptr::null(), next: std::ptr::null_mut() });
    print!("{:?} {:?} {:?}:", n, s, h);
    unsafe {
        let mut o = std::ptr::null_mut();
        let r = getaddrinfo(p(&cn), p(&cs), hint.as_ref().map_or(std::ptr::null(), |h| h), &mut o);
        if r != 0 { println!(" {}", CStr::from_ptr(gai_strerror(r)).to_str().unwrap()); return }
        let mut i = o;
        while let Some(x) = i.as_ref() {
            print!(" [{} {} {} {:02x?}", x.family, x.kind, x.proto, std::slice::from_raw_parts(x.addr, x.len as usize));
            if !x.canon.is_null() { print!(" {:?}", CStr::from_ptr(x.canon)) }
            print!("]");
            i = x.next;
        }
        println!();
        freeaddrinfo(o);
    }
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a[0].as_str() {
        "serve" => serve(),
        "ask" => for n in &a[1..] {
            let t = Instant::now();
            let r = ask(n);
            println!("{:.20}: {} ({} s)", n, r, t.elapsed().as_secs());
        },
        "many" => {
            let n: usize = a[1].parse().unwrap();
            // each asks a name twice and wants the same answer, and one whose answer is known; what went wrong is said, a few of them
            let one = |i: usize| {
                let n = ["ok.test", "alias.test", "many.test", "none.test"][i % 4];
                let (a, b, c) = (ask(n), ask(n), ask("four.test"));
                (a != b || c != "192.0.2.4").then(|| format!("{n}: {a:.60} | {b:.60} | four.test: {c}"))
            };
            let threads: Vec<_> = (0..n).map(|_| std::thread::spawn(move || (0..20).filter_map(one).collect::<Vec<_>>())).collect();
            let wrong: Vec<String> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
            let bad = wrong.len();
            wrong.iter().take(5).for_each(|w| println!("{w}"));
            println!("{n} threads, {bad} answers wrong, files open {}", std::fs::read_dir("/proc/self/fd").unwrap().count());
        }
        _ => {
            for n in ["1.2.3.4", "127.1", "0x7f.1", "::1", "fe80::1%lo", "fe80::1%9", "fe80::1%nocard", "1.2.3.256"] { raw(Some(n), None, Some((4, 0, 1, 0))) }
            for f in [0, 2, 10, 1] { raw(Some("ok.test"), Some("80"), Some((0, f, 1, 0))) }
            raw(Some("1.2.3.4"), None, Some((0, 10, 1, 0)));
            raw(Some("1.2.3.4"), None, Some((8, 10, 1, 0)));
            raw(Some("four.test"), None, Some((8, 10, 1, 0)));
            raw(Some("four.test"), Some("443"), None);
            for (k, p) in [(0, 6), (0, 17), (1, 6), (2, 0), (2, 17), (3, 1), (1, 17), (9, 0)] { raw(Some("1.2.3.4"), Some("5"), Some((0, 0, k, p))) }
            for f in [0, 1] { raw(None, Some("8080"), Some((f, 0, 1, 0))); raw(None, Some("8080"), Some((f, 10, 1, 0))) }
            raw(None, None, None);
            raw(Some("ok.test"), None, Some((2, 2, 1, 0)));
            for s in ["", "65535", "65536", "-1", "80x", "99999999999", "nothing-of-the-kind"] { raw(Some("1.2.3.4"), Some(s), Some((0, 0, 1, 0))) }
            for n in 1..14 { println!("{n}: {}", unsafe { CStr::from_ptr(gai_strerror(-n)) }.to_str().unwrap()) }
        }
    }
}
