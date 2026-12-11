//! [`Core`] on the kernel's socket: what a settings page or the console holds. Reads go through
//! `Deref` (adapters, devices); actions write at once; [`Bluetooth::fd`] goes in the page's poll
//! with [`Bluetooth::timeout`] as its longest wait, and [`Bluetooth::events`] after each wake.

use crate::core::{Core, Error, Event, Options};
use crate::mgmt::{Discoverable, IoCapability, MAX_PACKET};
use crate::socket::Socket;
use crate::{Address, AddressType};
use std::ops::Deref;
use std::os::unix::io::RawFd;
use std::time::{Duration, Instant};

pub struct Bluetooth {
    core: Core,
    sock: Socket,
    start: Instant,
    buf: Vec<u8>,
}

impl Deref for Bluetooth {
    type Target = Core;
    fn deref(&self) -> &Core {
        &self.core
    }
}

macro_rules! actions {
    ($( $(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),*); )*) => {
        $(
            $(#[$m])*
            pub fn $name(&mut self, $($a: $t),*) -> Result<(), Error> {
                let now = self.now();
                self.core.$name($($a,)* now)?;
                self.flush()
            }
        )*
    };
}

impl Bluetooth {
    /// Bluetooth with Phai's store and rfkill, adapters read (up to 2 s).
    pub fn open() -> Result<Bluetooth, Error> {
        Bluetooth::open_with(Options::default())
    }

    pub fn open_with(opts: Options) -> Result<Bluetooth, Error> {
        let sock = Socket::open().map_err(|e| if Socket::no_bluetooth(&e) { Error::NoBluetooth } else { Error::Io(e) })?;
        let mut b = Bluetooth { core: Core::new(opts, 0), sock, start: Instant::now(), buf: vec![0; MAX_PACKET] };
        b.flush()?;
        let until = Instant::now() + Duration::from_secs(2);
        while b.core.busy() && Instant::now() < until {
            b.pump(until.saturating_duration_since(Instant::now()))?;
        }
        Ok(b)
    }

    fn now(&self) -> u64 {
        // the core's clock starts at 1: 0 means "never" in Device::last_seen
        self.start.elapsed().as_millis() as u64 + 1
    }

    /// The packets waiting written, as many as the socket takes.
    fn flush(&mut self) -> Result<(), Error> {
        while let Some(p) = self.core.pop_out() {
            if !self.sock.send(&p)? {
                self.core.unpop_out(p);
                break;
            }
        }
        Ok(())
    }

    /// Reads all that waits, runs the clock, writes what that asks.
    fn pump(&mut self, max: Duration) -> Result<(), Error> {
        let wait = self.timeout().map_or(max, |t| t.min(max));
        self.sock.wait(wait.as_millis().min(i32::MAX as u128) as i32)?;
        self.read_all()
    }

    fn read_all(&mut self) -> Result<(), Error> {
        while let Some(n) = self.sock.recv(&mut self.buf)? {
            let now = self.now();
            self.core.feed(&self.buf[..n], now);
            self.flush()?;
        }
        let now = self.now();
        self.core.tick(now);
        self.flush()
    }

    /// For the page's poll: readable when the kernel has news.
    pub fn fd(&self) -> RawFd {
        self.sock.fd()
    }

    /// How long the page may sleep before [`Bluetooth::events`] must run even with nothing to
    /// read (None: as long as it likes).
    pub fn timeout(&self) -> Option<Duration> {
        self.core.next_deadline().map(|d| Duration::from_millis(d.saturating_sub(self.now())))
    }

    /// What happened, without waiting.
    pub fn events(&mut self) -> Result<Vec<Event>, Error> {
        self.read_all()?;
        Ok(self.core.take_events())
    }

    /// What happened, waiting up to `max` for something to.
    pub fn wait(&mut self, max: Duration) -> Result<Vec<Event>, Error> {
        let until = Instant::now() + max;
        loop {
            self.pump(until.saturating_duration_since(Instant::now()))?;
            let e = self.core.take_events();
            if !e.is_empty() || Instant::now() >= until {
                return Ok(e);
            }
        }
    }

    /// The core itself, for what Deref does not give.
    pub fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    /// How this computer answers pairing, on every adapter.
    pub fn set_io_capability(&mut self, cap: IoCapability) -> Result<(), Error> {
        let now = self.now();
        self.core.set_io_capability(cap, now);
        self.flush()
    }

    actions! {
        /// Bluetooth on or off (rfkill's soft block undone for on).
        fn power(index: u16, on: bool);
        /// Visible to other devices ([`Core::set_discoverable`]).
        fn set_discoverable(index: u16, mode: Discoverable, seconds: u16);
        fn set_connectable(index: u16, on: bool);
        fn set_bondable(index: u16, on: bool);
        fn set_name(index: u16, name: &str);
        fn set_class(index: u16, major: u8, minor: u8);
        /// Look for devices, or stop.
        fn scan(index: u16, on: bool);
        fn pair(index: u16, a: Address);
        fn pair_as(index: u16, a: Address, t: AddressType);
        fn cancel_pair(index: u16, a: Address);
        fn forget(index: u16, a: Address);
        fn disconnect(index: u16, a: Address);
        fn confirm(index: u16, a: Address, yes: bool);
        fn passkey(index: u16, a: Address, key: Option<u32>);
        fn pin(index: u16, a: Address, pin: Option<&str>);
        /// Let a paired device reconnect ([`Core::add_device`]).
        fn add_device(index: u16, a: Address, t: AddressType, action: u8);
        fn remove_device(index: u16, a: Address, t: AddressType);
    }
}
