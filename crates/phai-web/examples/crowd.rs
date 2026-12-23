//! phai-web filled up (docs/web.md): who still gets an answer. A development tool: it is on no CD.
//!
//!   crowd WEB HOST NET    ask phai-web at WEB (10.9.0.1:80) for the site HOST; NET (10.9.0) has this
//!                         machine's own addresses NET.10 to NET.19, given to it first:
//!                         for i in $(seq 1 19); do ip addr add 10.9.0.$i/32 dev lo; done
//!                         and HOST's program answers a WebSocket (pass-check serve ADDR).
//!
//! The connections that hold places are WebSockets left open, which phai-web keeps 10 minutes.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    linux::main()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{Read, Write};
    use std::net::{IpAddr, SocketAddr, TcpStream};
    use std::os::fd::FromRawFd;
    use std::time::{Duration, Instant};

    extern "C" {
        fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
        fn bind(fd: i32, addr: *const [u8; 16], len: u32) -> i32;
        fn connect(fd: i32, addr: *const [u8; 16], len: u32) -> i32;
    }

    /// sockaddr_in: the family in this machine's order, port and address in the network's.
    fn sockaddr(ip: IpAddr, port: u16) -> [u8; 16] {
        let IpAddr::V4(v4) = ip else { panic!("IPv4 only") };
        let mut a = [0u8; 16];
        a[..2].copy_from_slice(&2u16.to_ne_bytes());
        a[2..4].copy_from_slice(&port.to_be_bytes());
        a[4..8].copy_from_slice(&v4.octets());
        a
    }

    fn from(src: IpAddr, to: SocketAddr) -> TcpStream {
        // SAFETY: plain socket calls on addresses that live through them; the descriptor is ours alone.
        let s = unsafe {
            let fd = socket(2, 1, 0);
            assert!(fd >= 0 && bind(fd, &sockaddr(src, 0), 16) == 0, "{src} is not this machine's");
            assert!(connect(fd, &sockaddr(to.ip(), to.port()), 16) == 0, "connect: {}", std::io::Error::last_os_error());
            TcpStream::from_raw_fd(fd)
        };
        s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        s
    }

    /// The answer's status (0: none came) and how long it took.
    fn ask(src: IpAddr, to: SocketAddr, req: &str) -> (u16, Duration, TcpStream) {
        let t = Instant::now();
        let mut s = from(src, to);
        let _ = s.write_all(req.as_bytes());
        let mut buf = [0u8; 512];
        let n = s.read(&mut buf).unwrap_or(0);
        let st = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
        (st, t.elapsed(), s)
    }

    pub fn main() {
        let a: Vec<String> = std::env::args().skip(1).collect();
        let [web, host, net] = a.as_slice() else { panic!("usage: crowd WEB HOST NET") };
        let to: SocketAddr = web.parse().unwrap();
        let me = |n: usize| -> IpAddr { format!("{net}.{n}").parse().unwrap() };
        let ws = format!("GET /chat HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n");
        let page = format!("GET /echo HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let phai = format!("GET /phai/ HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let mut failed = 0;
        let mut say = |good: bool, what: String| {
            println!("{} {what}", if good { "PASS" } else { "FAIL" });
            failed += !good as i32;
        };
        // as many WebSockets as an address is let hold, up to `most`; it stops at the first refused
        let fill = |n: usize, most: usize| -> Vec<TcpStream> {
            let mut held = Vec::new();
            while held.len() < most {
                let (st, _, s) = ask(me(n), to, &ws);
                if st != 101 {
                    break;
                }
                held.push(s);
            }
            held
        };

        // 1. one machine takes all it can
        let mut one = fill(10, 300);
        say(one.len() < 256, format!("one machine alone holds {} WebSockets", one.len()));
        let (st, t, _) = ask(me(11), to, &page);
        say(st == 200, format!("another machine's page meanwhile: {st} in {} ms", t.as_millis()));
        let (st, t, _) = ask(me(11), to, &phai);
        say((200..400).contains(&st), format!("another machine's /phai/: {st} in {} ms", t.as_millis()));

        // 2. several machines fill every place
        let more: Vec<Vec<TcpStream>> = (12..16).map(|n| fill(n, 64)).collect();
        let all = one.len() + more.iter().map(Vec::len).sum::<usize>();
        say(all >= 256, format!("five machines hold {all}"));
        let (st, t, _) = ask(me(17), to, &phai);
        say((200..400).contains(&st), format!("/phai/ with every place held: {st} in {} ms", t.as_millis()));
        let burst: Vec<_> = (0..12)
            .map(|_| {
                let (src, phai) = (me(18), phai.clone());
                std::thread::spawn(move || ask(src, to, &phai).0)
            })
            .collect();
        let good = burst.into_iter().map(|t| t.join().unwrap()).filter(|s| (200..400).contains(s)).count();
        say(good == 12, format!("12 requests for /phai/ at once from one machine: {good} answered"));

        // 3. a page asked for when full waits, and comes when a place is given back
        let src = me(19);
        let p = page.clone();
        let waiting = std::thread::spawn(move || ask(src, to, &p));
        std::thread::sleep(Duration::from_secs(1));
        one.truncate(one.len().saturating_sub(20));
        let (st, t, _) = waiting.join().unwrap();
        say(st == 200 && t >= Duration::from_millis(900), format!("a page that waited for a place: {st} in {} ms", t.as_millis()));

        // 4. everything let go: as before
        drop((one, more));
        std::thread::sleep(Duration::from_secs(2));
        let (st, t, _) = ask(me(10), to, &page);
        say(st == 200, format!("after they left: {st} in {} ms", t.as_millis()));
        println!("{failed} failed");
        std::process::exit(failed)
    }
}
