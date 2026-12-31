//! What is in range, scanning, joining, leaving, forgetting, and turning a device on or off: iwd asked
//! over the system bus, or Phai Kernel's own Wi-Fi where it is there (kernel.rs).

use crate::kernel::Door;
use crate::{order, profile_file, profile_text, read_objects, Net, Station, IWD, STORAGE};
use phai_dbus::{Bus, Error, Value};
use std::time::Duration;

pub struct Wifi {
    /// None: the kernel's own.
    bus: Option<Bus>,
}

impl Wifi {
    /// The kernel's own where there is one, else the system bus, to ask iwd.
    pub fn open() -> Result<Wifi, Error> {
        if Door::there() {
            return Ok(Wifi { bus: None });
        }
        Ok(Wifi { bus: Some(Bus::system()?) })
    }

    /// The devices and the networks in range, ordered (the joined one, then the strongest).
    pub fn look(&mut self) -> Result<(Vec<Station>, Vec<Net>), Error> {
        let Some(bus) = &mut self.bus else { return Door::look() };
        let objects = bus.managed_objects(IWD, "/")?;
        let (st, mut nets) = read_objects(&objects);
        for s in st.iter().filter(|s| s.state != "off") {
            if let Ok(r) = bus.call(IWD, &s.path, "net.connman.iwd.Station", "GetOrderedNetworks", vec![]) {
                if let Some(v) = r.first() {
                    order(&mut nets, v);
                }
            }
        }
        Ok((st, nets))
    }

    /// Look for networks again (a scan already going is fine).
    pub fn scan(&mut self, st: &Station) -> Result<(), Error> {
        let Some(bus) = &mut self.bus else { return Door::order(b"scan\n") };
        match bus.call(IWD, &st.path, "net.connman.iwd.Station", "Scan", vec![]) {
            Err(Error::Remote { name, .. }) if name.ends_with(".Busy") || name.ends_with(".InProgress") => Ok(()),
            r => r.map(|_| ()),
        }
    }

    /// The device on or off.
    pub fn power(&mut self, st: &Station, on: bool) -> Result<(), Error> {
        let Some(bus) = &mut self.bus else {
            Door::order(if on { b"on\n" } else { b"off\n" })?;
            Door::turned(on);
            return Ok(());
        };
        bus.set_property(IWD, &st.path, "net.connman.iwd.Device", "Powered", Value::Bool(on))
    }

    /// Join a network; with a password, its profile written first (iwd.network(5), readable by
    /// root only), and taken away again when joining fails (a wrong password is not kept).
    pub fn join(&mut self, net: &Net, pass: Option<&str>) -> Result<(), Error> {
        let Some(bus) = &mut self.bus else { return Door::join(&net.name, &net.kind, pass) };
        let mut wrote = None;
        if let (Some(p), "psk") = (pass, net.kind.as_str()) {
            let text = profile_text(p).map_err(|e| Error::Remote { name: "net.connman.iwd.InvalidFormat".into(), message: e.into() })?;
            let file = format!("{STORAGE}/{}", profile_file(&net.name, "psk"));
            write_private(&file, &text).map_err(|e| Error::Io(format!("{file}: {e}")))?;
            wrote = Some(file);
            // iwd reads its storage again when it changes (inotify): a moment for it
            std::thread::sleep(Duration::from_millis(300));
        }
        let r = bus.call_within(IWD, &net.path, "net.connman.iwd.Network", "Connect", vec![], Duration::from_secs(60));
        if r.is_err() {
            if let Some(f) = wrote {
                let _ = std::fs::remove_file(f);
            }
        }
        r.map(|_| ())
    }

    /// Leave the network the device is on.
    pub fn leave(&mut self, st: &Station) -> Result<(), Error> {
        let Some(bus) = &mut self.bus else { return Door::order(b"leave\n") };
        bus.call(IWD, &st.path, "net.connman.iwd.Station", "Disconnect", vec![]).map(|_| ())
    }

    /// Forget a network's profile (and leave it if joined).
    pub fn forget(&mut self, net: &Net) -> Result<(), Error> {
        let Some(k) = &net.known else { return Ok(()) };
        let Some(bus) = &mut self.bus else { return Door::forget(&net.name) };
        bus.call(IWD, k, "net.connman.iwd.KnownNetwork", "Forget", vec![]).map(|_| ())
    }
}

/// A file only root reads (0600), written whole.
pub(crate) fn write_private(path: &str, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(d) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.write_all(text.as_bytes())
}
