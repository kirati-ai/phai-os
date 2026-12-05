//! Asking about services, whichever init runs the machine (docs/services.md 7, ร3 step 2): when
//! phai-init is PID 1 its status file says (`/run/phai-init/status`) and its FIFO takes orders
//! (`/run/phai-init/ctl`); under OpenRC (the way back for one release) `rc-service` does. phaid
//! and จัดการเซิร์ฟเวอร์ ask here, so they are right under both.

/// phai-init's status file and its FIFO (phai_init::STATE).
pub const STATUS: &str = "/run/phai-init/status";
pub const CTL: &str = "/run/phai-init/ctl";

/// Each service's state from phai-init's status text: (name, state).
pub fn parse_status(text: &str) -> Vec<(String, String)> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w.len() >= 7 && w[3] == "pid").then(|| (w[0].to_string(), w[1].to_string()))
        })
        .collect()
}

/// Whether a state means "up": running, or a step or task that was done.
pub fn up(state: &str) -> bool {
    matches!(state, "running" | "done")
}

/// Whether phai-init runs this machine.
pub fn phai_init() -> bool {
    std::path::Path::new(STATUS).exists()
}

/// Whether service `name` is up now; None when the machine has no such service.
pub fn service_up(name: &str) -> Option<bool> {
    if phai_init() {
        let text = std::fs::read_to_string(STATUS).ok()?;
        return parse_status(&text).into_iter().find(|(n, _)| n == name).map(|(_, s)| up(&s));
    }
    if !std::path::Path::new(&format!("/etc/init.d/{name}")).exists() {
        return None;
    }
    Some(std::process::Command::new("rc-service").args([name, "status"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()))
}

/// A shell command that restarts `name` with the init that runs the machine (for a program that
/// restarts itself: it runs after the program has ended).
pub fn restart_command(name: &str) -> String {
    if phai_init() {
        format!("echo 'restart {name}' > {CTL}")
    } else {
        format!("rc-service {name} restart")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phai_init_s_status() {
        let text = "phai-init 0.1.0 up 31.5 s\nphaid          running  phai     pid 1203   restarts 0\nnetworking     done     builtin  pid -      restarts 0\nsshd           broken   phai     pid -      restarts 9\n";
        let s = parse_status(text);
        assert_eq!(s.len(), 3);
        assert!(up(&s[0].1) && up(&s[1].1) && !up(&s[2].1));
        assert_eq!(s[1].0, "networking");
    }
}
