//! เพิ่มบริการ (docs/smb.md ส6): the standard services จัดการเซิร์ฟเวอร์ turns on and off through
//! phaid, by a name of [`ROLES`] only (never any service a request names). On: the service's name
//! linked into the default runlevel (as phai-rc's `rc-update add` links one, docs/services.md 4.3)
//! and `phai-init reload` starts it; off: the link removed and the same reload stops it.

use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use std::path::Path;

/// (what จัดการเซิร์ฟเวอร์ asks for, the service's file in /etc/phai/services)
pub const ROLES: [(&str, &str); 1] = [("files", "phai-smb")];

/// The shared folders' service is turned on (phaid's mDNS announces `_smb._tcp` while it is).
#[cfg_attr(not(unix), allow(dead_code))]
pub const SMB_ON: &str = "/etc/runlevels/default/phai-smb";

/// Is the shared folders' service turned on? The link itself is looked at: it points where
/// rc-update points (/etc/init.d), which on Phai need not exist, so `exists()` would say no.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn smb_on() -> bool {
    std::fs::symlink_metadata(SMB_ON).is_ok()
}

const SERVICES: &str = "/etc/phai/services";
const RUNLEVEL: &str = "/etc/runlevels/default";

#[cfg_attr(not(unix), allow(dead_code))]
/// `services` (each role and whether it is on), `service-on` / `service-off` with `name`.
pub fn command(req: &Request) -> Result<Value, Fault> {
    if req.cmd == "services" {
        let list = ROLES.iter().map(|(role, svc)| {
            let on = std::fs::symlink_metadata(Path::new(RUNLEVEL).join(svc)).is_ok();
            let here = Path::new(SERVICES).join(svc).is_file();
            Value::object([("name", Value::from(*role)), ("service", Value::from(*svc)), ("on", Value::from(on)), ("here", Value::from(here))])
        });
        return Ok(Value::object([("services", Value::Array(list.collect()))]));
    }
    let on = req.cmd == "service-on";
    let name = crate::text_arg(req, "name").unwrap_or_default();
    let Some((role, svc)) = ROLES.iter().find(|(r, _)| *r == name) else {
        let known: Vec<&str> = ROLES.iter().map(|r| r.0).collect();
        return Err(Fault::new(Code::BadArgs, format!("no service {name:?} (services: {})", known.join(", "))));
    };
    switch(Path::new(SERVICES), Path::new(RUNLEVEL), svc, on).map_err(|e| Fault::new(Code::Failed, e))?;
    // phai-init (PID 1) reads the runlevel again: what came is started, what left is stopped
    let reload = std::process::Command::new("phai-init").arg("reload").output();
    let note = match reload {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Ok(o) => format!("phai-init reload: {}", String::from_utf8_lossy(&o.stderr).trim()),
        Err(e) => format!("phai-init reload: {e} (it starts at the next boot)"),
    };
    Ok(Value::object([("service", Value::from(*role)), ("on", Value::from(on)), ("note", Value::from(note.as_str()))]))
}

/// The runlevel's link for `svc` made or removed; Ok when it already is as asked.
pub fn switch(services: &Path, runlevel: &Path, svc: &str, on: bool) -> Result<(), String> {
    let file = services.join(svc);
    let link = runlevel.join(svc);
    let there = std::fs::symlink_metadata(&link).is_ok();
    if on {
        if !file.is_file() {
            return Err(format!("{}: not on this machine", file.display()));
        }
        if there {
            return Ok(());
        }
        std::fs::create_dir_all(runlevel).map_err(|e| format!("{}: {e}", runlevel.display()))?;
        // where phai-rc's rc-update points its links, so rc-status and OpenRC read it the same
        link_to(&Path::new("/etc/init.d").join(svc), &link).map_err(|e| format!("{}: {e}", link.display()))
    } else if there {
        std::fs::remove_file(&link).map_err(|e| format!("{}: {e}", link.display()))
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn link_to(file: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(file, link)
}

#[cfg(not(unix))]
fn link_to(_target: &Path, link: &Path) -> std::io::Result<()> {
    std::fs::write(link, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_switched_by_its_link() {
        let root = std::env::temp_dir().join(format!("phaid-services-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (services, runlevel) = (root.join("services"), root.join("runlevels/default"));
        std::fs::create_dir_all(&services).unwrap();
        // no service file on this machine: refused, nothing made
        assert!(switch(&services, &runlevel, "phai-smb", true).unwrap_err().contains("not on this machine"));
        assert!(!runlevel.join("phai-smb").exists());
        std::fs::write(services.join("phai-smb"), "run = /usr/local/bin/phai-smb\n").unwrap();
        // on, on again (nothing to do), off, off again
        switch(&services, &runlevel, "phai-smb", true).unwrap();
        assert!(std::fs::symlink_metadata(runlevel.join("phai-smb")).is_ok());
        switch(&services, &runlevel, "phai-smb", true).unwrap();
        switch(&services, &runlevel, "phai-smb", false).unwrap();
        assert!(std::fs::symlink_metadata(runlevel.join("phai-smb")).is_err());
        switch(&services, &runlevel, "phai-smb", false).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_roles_are_switched() {
        for name in ["sshd", "../../bin/sh", "", "phai-smb"] {
            let req = phai_ipc::parse_request(&phai_ipc::request_with(1, "service-on", vec![("name".into(), Value::from(name))])).unwrap();
            let e = command(&req).unwrap_err();
            assert_eq!(e.code, Code::BadArgs, "{name:?}");
        }
    }
}
