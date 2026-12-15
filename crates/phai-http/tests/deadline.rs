//! phai-http's certificate, part 3: the time limit. A request sent a byte at a time, each byte well
//! inside any per-read timeout, must still end at the whole message's deadline.

use phai_http::{read_request_within, Limits};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn limits_a_request_sent_a_byte_at_a_time_ends_at_its_deadline() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let slow = thread::spawn(move || {
        let mut c = TcpStream::connect(addr).unwrap();
        for b in b"GET / HTTP/1.1\r\nHost: x\r\nX-Long: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n\r\n" {
            if c.write_all(&[*b]).is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
    let (s, _) = l.accept().unwrap();
    let started = Instant::now();
    let r = read_request_within(&s, &Limits::default(), Duration::from_millis(600));
    let took = started.elapsed();
    assert!(matches!(r, Err(phai_http::Error::Io(ref e)) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)), "{r:?}");
    assert!(took < Duration::from_millis(1500), "took {took:?}");
    drop(s);
    let _ = slow.join();
}

#[test]
fn limits_a_request_in_time_is_read_whole() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let t = thread::spawn(move || {
        let mut c = TcpStream::connect(addr).unwrap();
        c.write_all(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\nok").unwrap();
        thread::sleep(Duration::from_millis(200));
    });
    let (s, _) = l.accept().unwrap();
    let r = read_request_within(&s, &Limits::default(), Duration::from_secs(2)).unwrap().unwrap();
    assert_eq!(r.body, b"ok");
    t.join().unwrap();
}

#[test]
fn limits_within_cuts_a_slow_sender_on_any_reader() {
    use phai_http::{read_request, Within};
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let slow = thread::spawn(move || {
        let mut c = TcpStream::connect(addr).unwrap();
        for b in b"GET / HTTP/1.1\r\nHost: x\r\nX-Long: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n\r\n" {
            if c.write_all(&[*b]).is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
    let (s, _) = l.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let started = Instant::now();
    let mut r = std::io::BufReader::new(Within::new(&s, Duration::from_millis(600)));
    assert!(read_request(&mut r, &Limits::default()).is_err());
    assert!(started.elapsed() < Duration::from_millis(1200), "{:?}", started.elapsed());
    drop(r);
    drop(s);
    let _ = slow.join();
}
