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
    match std::process::Command::new("phai-fw").arg("apply").output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("phai-fw apply: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => Err(format!("phai-fw apply: {e}")),
    }
}
