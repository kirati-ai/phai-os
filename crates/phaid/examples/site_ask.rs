//! A test tool, on no CD: asks phaid's socket for the admin pages' site (docs/ipc.md 5.1) one question, as the
//! site would: `site_ask CMD SESSION [SOCKET]`, the reply printed. Run as root or as the user phai-admin.

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (Some(cmd), Some(session)) = (a.first(), a.get(1)) else {
        eprintln!("site_ask CMD SESSION [SOCKET]");
        std::process::exit(2);
    };
    #[cfg(unix)]
    {
        let path = a.get(2).map(String::as_str).unwrap_or("/run/phai-admin.sock");
        let mut s = match std::os::unix::net::UnixStream::connect(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{path}: {e}");
                std::process::exit(1);
            }
        };
        let q = format!("{{\"id\":1,\"cmd\":{},\"session\":{}}}", phai_json::Value::from(cmd.as_str()).to_json(), phai_json::Value::from(session.as_str()).to_json());
        phai_ipc::write_frame(&mut s, &q).expect("write");
        match phai_ipc::read_frame(&mut s) {
            Ok(Some(Ok(body))) => println!("{body}"),
            other => {
                eprintln!("no reply: {other:?}");
                std::process::exit(1);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (cmd, session);
        eprintln!("Linux only");
    }
}
