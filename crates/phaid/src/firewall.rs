//! What a role does to the firewall before it starts: its lines put in /etc/phai/firewall.conf by phai-fw's own writer (one
//! at a time, whole, on the disk first), and the rules put in place again.

/// The file changed by `lines` (None: nothing to change) and applied when it was. Err is for a person to read, the ports
/// then as they were; whether the role starts all the same is its own to say.
#[cfg(unix)]
pub fn with(lines: impl FnOnce(&str) -> Option<String>) -> Result<(), String> {
    if phai_fw::file::File::default().change(lines)? {
        apply()
    } else {
        Ok(())
    }
}

#[cfg(unix)]
pub fn apply() -> Result<(), String> {
    run(&["apply"])
}

/// After a role is off: the ports open only while `service` is turned on are closed (None: the whole file again, because
/// its lines changed). phai-fw does nothing when the firewall itself was turned off by its keeper.
#[cfg(unix)]
pub fn refresh(service: Option<&str>) -> Result<(), String> {
    let args: Vec<&str> = std::iter::once("refresh").chain(service).collect();
    run(&args)
}

#[cfg(unix)]
fn run(args: &[&str]) -> Result<(), String> {
    let said = format!("phai-fw {}", args.join(" "));
    match std::process::Command::new("phai-fw").args(args).output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("{said}: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => Err(format!("{said}: {e}")),
    }
}
