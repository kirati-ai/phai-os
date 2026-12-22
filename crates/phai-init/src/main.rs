//! `phai-init`: as PID 1 (the kernel's `init=/usr/local/bin/phai-init`), Phai's init; as a
//! command, a way to ask it:
//!
//!   phai-init status [--json]         every service, its state, pid and restarts
//!   phai-init status NAME             one, and what its own `status =` command says
//!   phai-init reload                  the service files and runlevels read again
//!   phai-init start|stop|restart NAME a service
//!   phai-init reboot|poweroff|halt    the machine (BusyBox's reboot/poweroff work too)

use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if std::process::id() == 1 {
        phai_init::sys::main();
    }
    let r = match (a.first().map(String::as_str), a.get(1)) {
        (Some("status"), Some(j)) if j == "--json" => std::fs::read_to_string(format!("{}/status", phai_init::STATE)).map(|s| println!("{}", phai_init::status_json(&s))).map_err(|_| "phai-init is not PID 1 here".to_string()),
        (Some("status"), Some(name)) => {
            let text = std::fs::read_to_string(format!("{}/status", phai_init::STATE)).unwrap_or_default();
            let Some((state, _)) = phai_init::state_of(&text, name) else {
                eprintln!("phai-init: no service {name}, or phai-init is not PID 1 here");
                return ExitCode::from(4);
            };
            println!("{name}: {state}");
            let code = phai_init::sys::check(name, false).unwrap_or(0);
            return ExitCode::from(if code == 0 && !matches!(state, "running" | "done") { 3 } else { code.clamp(0, 255) as u8 });
        }
        (Some("status") | None, _) => std::fs::read_to_string(format!("{}/status", phai_init::STATE)).map(|s| print!("{s}")).map_err(|_| "phai-init is not PID 1 here".to_string()),
        (Some("reload"), None) => phai_init::sys::ask("reload"),
        (Some(v @ ("start" | "stop" | "restart")), Some(name)) => phai_init::sys::order_service(v, name),
        (Some(v @ ("reboot" | "poweroff" | "halt")), None) => phai_init::sys::ask(v),
        (Some("--version"), _) => {
            println!("phai-init {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err("usage: phai-init status [--json|NAME] | reload | start|stop|restart NAME | reboot|poweroff|halt".into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-init: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("phai-init runs on Linux");
    ExitCode::FAILURE
}
