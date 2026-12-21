//! A pretend engine on the other end of two pipes: every command answered as the runtime does
//! (docs/webview.md), so the program's side is checked without Servo.

use super::*;
use std::time::Duration;

/// The pretend engine: a page is one colour from its address, as large as asked.
fn pretend_engine(host: Host) {
    let mut host = host;
    let (mut w, mut h) = (64u32, 48u32);
    let mut url = String::from("about:blank");
    let picture = |url: &str, w: u32, h: u32| {
        let c = url.bytes().fold(0u8, |a, b| a.wrapping_add(b));
        Event::Frame { width: w, height: h, bgra: [c, 255 - c, 0x40, 255].repeat((w * h) as usize) }
    };
    host.send(&Event::Ready { engine: "pretend 1.0".into() });
    while let Ok(c) = host.commands.recv() {
        let ok = match c {
            Command::Open(u) => {
                url = u;
                host.send(&Event::Loading(true));
                host.send(&Event::Url(url.clone()));
                host.send(&Event::Title(format!("หน้า {url}")));
                host.send(&picture(&url, w, h));
                host.send(&Event::Loading(false))
            }
            Command::Resize { width, height, .. } => {
                (w, h) = (width, height);
                host.send(&picture(&url, w, h))
            }
            Command::Mouse(Mouse::Down { x, y, .. }) => host.send(&Event::Cursor(if x < 10 && y < 10 { "pointer" } else { "default" }.into())),
            Command::Eval { id, script } => host.send(&Event::EvalDone { id, result: script.chars().rev().collect() }),
            Command::Post(s) => host.send(&Event::Message(format!("ได้รับ {s}"))),
            Command::Key(k) if k.key == "Enter" && k.ctrl => host.send(&Event::Dialog { id: 7, kind: DialogKind::Confirm, text: "ลบไหม".into(), value: String::new() }),
            Command::Answer { id, ok, .. } => host.send(&Event::Log(format!("{id} {ok}"))),
            Command::Quit => {
                host.send(&Event::Gone);
                return;
            }
            _ => true,
        };
        if !ok {
            return;
        }
    }
}

fn pair() -> WebView {
    let (cmd_r, cmd_w) = std::io::pipe().unwrap();
    let (ev_r, ev_w) = std::io::pipe().unwrap();
    let host = Host::over(cmd_r, ev_w, || {});
    std::thread::spawn(move || pretend_engine(host));
    WebView::over(ev_r, cmd_w, || {})
}

fn next(v: &mut WebView) -> Event {
    v.wait(Duration::from_secs(5)).expect("an event in time")
}

#[test]
fn every_command_and_event_goes_both_ways() {
    let cmds = [
        Command::Open("https://phai-erp.monrak.net/".into()),
        Command::Resize { width: 1280, height: 800, scale: 1.5 },
        Command::Mouse(Mouse::Move { x: -3, y: 4 }),
        Command::Mouse(Mouse::Down { x: 1, y: 2, button: Button::Right }),
        Command::Mouse(Mouse::Up { x: 1, y: 2, button: Button::Back }),
        Command::Mouse(Mouse::Leave),
        Command::Wheel { x: 5, y: 6, dx: 0.0, dy: -3.0 },
        Command::Key(Key { down: true, key: "ก".into(), ctrl: true, shift: false, alt: true, meta: false }),
        Command::Text("สวัสดี".into()),
        Command::Back,
        Command::Forward,
        Command::Reload,
        Command::Stop,
        Command::Eval { id: 9, script: "document.title".into() },
        Command::Post("{\"a\":1}".into()),
        Command::Focus(true),
        Command::Answer { id: 3, ok: false, text: "ไม่".into() },
        Command::TrustHost("192.168.1.10".into()),
        Command::Quit,
    ];
    for c in cmds {
        assert_eq!(Command::read(&mut c.encode().as_slice()).unwrap(), Some(c.clone()), "{c:?}");
    }
    let events = [
        Event::Ready { engine: "Phai Web Runtime 0.1 (Servo)".into() },
        Event::Frame { width: 2, height: 1, bgra: vec![1, 2, 3, 4, 5, 6, 7, 8] },
        Event::Url("https://th.wikipedia.org/".into()),
        Event::Title("วิกิพีเดีย".into()),
        Event::Loading(true),
        Event::Cursor("pointer".into()),
        Event::Message("ส่งมา".into()),
        Event::EvalDone { id: 4, result: "\"x\"".into() },
        Event::NewWindow("https://a/".into()),
        Event::Dialog { id: 2, kind: DialogKind::Prompt, text: "ชื่อ".into(), value: "ไผ่".into() },
        Event::Status("https://b/".into()),
        Event::Log("hello".into()),
        Event::Failed("no route".into()),
        Event::Gone,
    ];
    for e in events {
        assert_eq!(Event::read(&mut e.encode().as_slice()).unwrap(), Some(e.clone()), "{e:?}");
    }
    // a picture whose bytes do not fit its size is refused, as is a message too long
    let bad = Event::Frame { width: 3, height: 1, bgra: vec![0; 4] }.encode();
    assert!(Event::read(&mut bad.as_slice()).is_err());
    assert!(Event::read(&mut [255u8, 255, 255, 255, 1].as_slice()).is_err());
    assert_eq!(Event::read(&mut [].as_slice()).unwrap(), None, "the end of the stream");
}

#[test]
fn a_page_opens_answers_and_closes() {
    let mut v = pair();
    assert_eq!(next(&mut v), Event::Ready { engine: "pretend 1.0".into() });
    v.send(&Command::Resize { width: 320, height: 200, scale: 1.0 });
    assert!(matches!(next(&mut v), Event::Frame { width: 320, height: 200, .. }));
    v.send(&Command::Open("https://example.test/".into()));
    assert_eq!(next(&mut v), Event::Loading(true));
    assert_eq!(next(&mut v), Event::Url("https://example.test/".into()));
    assert_eq!(next(&mut v), Event::Title("หน้า https://example.test/".into()));
    match next(&mut v) {
        Event::Frame { width, height, bgra } => assert_eq!((width, height, bgra.len()), (320, 200, 320 * 200 * 4)),
        e => panic!("{e:?}"),
    }
    assert_eq!(next(&mut v), Event::Loading(false));
    let id = v.eval("abc");
    assert_eq!(next(&mut v), Event::EvalDone { id, result: "cba".into() });
    assert_ne!(v.eval("x"), id, "each eval its own id");
    next(&mut v);
    v.send(&Command::Post("ปุ่ม".into()));
    assert_eq!(next(&mut v), Event::Message("ได้รับ ปุ่ม".into()));
    v.send(&Command::Mouse(Mouse::Down { x: 2, y: 2, button: Button::Left }));
    assert_eq!(next(&mut v), Event::Cursor("pointer".into()));
    v.send(&Command::Key(Key { down: true, key: "Enter".into(), ctrl: true, ..Key::default() }));
    assert!(matches!(next(&mut v), Event::Dialog { id: 7, kind: DialogKind::Confirm, .. }));
    v.send(&Command::Answer { id: 7, ok: true, text: String::new() });
    assert_eq!(next(&mut v), Event::Log("7 true".into()));
    v.send(&Command::Quit);
    assert_eq!(next(&mut v), Event::Gone);
    assert!(v.gone());
    v.send(&Command::Reload); // nothing happens once it is gone
}

/// Of several pictures waiting, a window draws only the newest.
#[test]
fn only_the_newest_picture_is_kept() {
    let mut v = pair();
    next(&mut v);
    for w in [10, 20, 30] {
        v.send(&Command::Resize { width: w, height: 10, scale: 1.0 });
    }
    std::thread::sleep(Duration::from_millis(200));
    let ev = v.events();
    let frames: Vec<u32> = ev.iter().filter_map(|e| if let Event::Frame { width, .. } = e { Some(*width) } else { None }).collect();
    assert_eq!(frames, vec![30]);
}

/// An engine that dies is heard as gone, and commands after it are not an error.
#[test]
fn an_engine_that_ends_is_gone() {
    let (_cmd_r, cmd_w) = std::io::pipe().unwrap();
    let (ev_r, ev_w) = std::io::pipe().unwrap();
    let mut v = WebView::over(ev_r, cmd_w, || {});
    drop(ev_w);
    assert_eq!(next(&mut v), Event::Gone);
    v.send(&Command::Open("x".into()));
}

/// How fast whole pictures pass through a pipe (written down in docs/webview.md): 1280 x 800, as a
/// page at 100 % on a laptop's screen. `cargo test -p phai-webview --release -- --ignored --nocapture`
#[test]
#[ignore]
fn pictures_per_second_through_a_pipe() {
    let (cmd_r, cmd_w) = std::io::pipe().unwrap();
    let (ev_r, ev_w) = std::io::pipe().unwrap();
    let host = Host::over(cmd_r, ev_w, || {});
    let n = 300;
    std::thread::spawn(move || {
        let mut host = host;
        let pic = Event::Frame { width: 1280, height: 800, bgra: vec![7; 1280 * 800 * 4] };
        for _ in 0..n {
            host.send(&pic);
        }
    });
    let mut v = WebView::over(ev_r, cmd_w, || {});
    let t = std::time::Instant::now();
    for _ in 0..n {
        assert!(matches!(next(&mut v), Event::Frame { .. }));
    }
    let s = t.elapsed().as_secs_f64();
    println!("{n} pictures of 1280x800 in {s:.3} s: {:.0} a second, {:.0} MB/s", n as f64 / s, n as f64 * 4.096 / s);
}

/// The real runtime (PHAI_WEB_RUNTIME, or one installed): it says it is up, opens a page, draws
/// it and hears what the page posts. `PHAI_WEB_RUNTIME=... cargo test -p phai-webview -- --ignored real`
#[test]
#[ignore]
fn the_real_runtime_opens_a_page() {
    let exe = runtime().expect("Phai Web Runtime: set PHAI_WEB_RUNTIME");
    let mut v = WebView::start(&exe, || {}).unwrap();
    let t = std::time::Instant::now();
    let ready = v.wait(Duration::from_secs(20));
    println!("first event after {:.2} s: {ready:?}", t.elapsed().as_secs_f64());
    assert!(matches!(ready, Some(Event::Ready { .. })));
    v.send(&Command::Resize { width: 400, height: 300, scale: 1.0 });
    v.send(&Command::Open("data:text/html;charset=utf-8,<title>ok</title><ol style='list-style:thai' start=5><li>a</ol><script>chrome.webview.postMessage('hi')</script>".into()));
    let (mut title, mut message, mut frame) = (String::new(), String::new(), false);
    while t.elapsed() < Duration::from_secs(20) && (title.is_empty() || message.is_empty() || !frame) {
        match v.wait(Duration::from_millis(200)) {
            Some(Event::Title(s)) => title = s,
            Some(Event::Message(s)) => message = s,
            Some(Event::Frame { width, height, .. }) => frame = (width, height) == (400, 300),
            Some(e) => println!("{e:?}"),
            None => {}
        }
    }
    println!("all heard after {:.2} s", t.elapsed().as_secs_f64());
    assert_eq!((title.as_str(), message.as_str(), frame), ("ok", "hi", true));
    // what the page is told it runs in: the one honest form (docs/webview.md "สิ่งที่เว็บเห็น")
    let id = v.eval("navigator.userAgent");
    let mut ua = None;
    while ua.is_none() && t.elapsed() < Duration::from_secs(30) {
        if let Some(Event::EvalDone { id: got, result }) = v.wait(Duration::from_millis(200)) {
            if got == id {
                ua = Some(result);
            }
        }
    }
    let ua = ua.expect("the page answered navigator.userAgent");
    println!("user agent: {ua}");
    assert!(ua.contains("Gecko/20100101 PhaiWebRuntime/") && !ua.contains("Servo"), "{ua}");
}

#[test]
fn a_picture_turns_into_rgba() {
    assert_eq!(rgba(&[1, 2, 3, 4, 5, 6, 7, 8]), vec![3, 2, 1, 4, 7, 6, 5, 8]);
}

/// The program's name and version, Gecko's tokens, no other browser's name, and only what an HTTP
/// header may carry (visible ASCII and spaces), whatever name a program passes.
#[test]
fn the_user_agent_is_honest() {
    for (product, version) in [("PhaiBrowser", "1.0.0"), ("PhaiWebRuntime", "1.0.0"), ("Bad\r\nX-Evil: 1", "1.0\u{e44}")] {
        let ua = user_agent(product, version);
        assert!(ua.starts_with("Mozilla/5.0 ("), "{ua}");
        assert!(ua.contains("; rv:153.0) Gecko/20100101 "), "{ua}");
        for other in ["Firefox", "Chrome", "Safari", "Edg", "OPR", "Servo"] {
            assert!(!ua.contains(other), "{ua} names {other}");
        }
        assert!(ua.bytes().all(|b| (0x20..0x7f).contains(&b)), "{ua}");
    }
    assert!(user_agent("PhaiBrowser", "1.0.0").ends_with(" PhaiBrowser/1.0.0"));
    assert!(user_agent("Bad\r\nX-Evil: 1", "1").ends_with(" BadX-Evil1/1"));
}
