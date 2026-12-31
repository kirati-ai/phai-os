//! Which kernel of the boot partition starts (docs/update-format.md 9).
//!
//! The firmware always starts the same file, `EFI/BOOT/BOOTX64.EFI`, which no update ever writes. Two more places stand beside it,
//! `EFI/PHAI/kernel-a.efi` and `kernel-b.efi`, and one small file, [`STATE`], says which of the three is good and which is to be tried.
//! That first kernel reads it before anything else and hands the machine over. A new kernel is tried **once**: the try is crossed off on
//! the disk before it starts, so one that dies, hangs or is turned off is not started again, and the good one is. The system says the
//! new one is good when it is up ([`State::confirmed`]).
//!
//! The state is one line of exactly [`LEN`] bytes, written over in its place: no file grows or moves while the firmware writes it.
//! Whatever is not that line, to the byte, means the kernel the firmware started.

#![no_std]
#![forbid(unsafe_code)]

/// The state's file, by the firmware's way of writing paths; and by ours, under the boot partition.
pub const STATE: &str = "\\EFI\\PHAI\\pick";
pub const STATE_FILE: &str = "EFI/PHAI/pick";
/// The state's length, a disk block at the most, so it is written whole or not at all.
pub const LEN: usize = 32;
/// The longest a kernel may be.
pub const KERNEL_MAX: u64 = 64 << 20;

/// Where a kernel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The one the firmware starts.
    First,
    A,
    B,
}

impl Place {
    pub fn letter(self) -> u8 {
        match self {
            Place::First => b'-',
            Place::A => b'a',
            Place::B => b'b',
        }
    }
    pub fn of(letter: u8) -> Option<Place> {
        [Place::First, Place::A, Place::B].into_iter().find(|p| p.letter() == letter)
    }
    /// The firmware's path of it; None for the one that is running when this is asked.
    pub fn path(self) -> Option<&'static str> {
        match self {
            Place::First => None,
            Place::A => Some("\\EFI\\PHAI\\kernel-a.efi"),
            Place::B => Some("\\EFI\\PHAI\\kernel-b.efi"),
        }
    }
    /// The same under the boot partition.
    pub fn file(self) -> Option<&'static str> {
        match self {
            Place::First => None,
            Place::A => Some("EFI/PHAI/kernel-a.efi"),
            Place::B => Some("EFI/PHAI/kernel-b.efi"),
        }
    }
}

/// What the state's file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub good: Place,
    /// The new one and whether its one try is still to come. None: nothing new.
    pub new: Option<(Place, bool)>,
}

impl State {
    /// A machine whose kernel never changed.
    pub const FIRST: State = State { good: Place::First, new: None };

    pub fn bytes(self) -> [u8; LEN] {
        let mut b = *b"phai-pick 1 good=- new=. try=0 \n";
        b[17] = self.good.letter();
        if let Some((p, left)) = self.new {
            b[23] = p.letter();
            b[29] = b'0' + u8::from(left);
        }
        b
    }

    /// The line read back; None for anything else.
    pub fn parse(b: &[u8]) -> Option<State> {
        if b.len() != LEN {
            return None;
        }
        let new = match b[23] {
            b'.' => None,
            c => Some((Place::of(c).filter(|p| *p != Place::First)?, b[29] == b'1')),
        };
        let s = State { good: Place::of(b[17])?, new };
        // A new one in the good one's place would leave nothing to go back to.
        (s.bytes() == *b && new.is_none_or(|n| n.0 != s.good)).then_some(s)
    }

    /// At a start: the kernel to try and the state to have on the disk **before** it runs. None: nothing to try, [`State::good`] starts.
    pub fn try_now(self) -> Option<(Place, State)> {
        match self.new {
            Some((p, true)) => Some((p, State { new: Some((p, false)), ..self })),
            _ => None,
        }
    }

    /// Where a new kernel is written: neither the good one's place nor the `running` one's.
    pub fn free(self, running: Place) -> Option<Place> {
        [Place::A, Place::B].into_iter().find(|p| *p != self.good && *p != running)
    }

    /// The new kernel is whole at `place` ([`State::free`]): the next start tries it.
    pub fn with_new(self, place: Place) -> State {
        State { new: Some((place, true)), ..self }
    }

    /// The system is up on `running`, the one tried: it is the good one from now on. None when that is not what was tried.
    pub fn confirmed(self, running: Place) -> Option<State> {
        (self.new == Some((running, false))).then_some(State { good: running, new: None })
    }

    /// The system is up on `running` though another was tried before it: that one did not come up. It, and the state without it.
    pub fn went_back(self, running: Place) -> Option<(Place, State)> {
        match self.new {
            Some((p, false)) if p != running => Some((p, State { new: None, ..self })),
            _ => None,
        }
    }
}

/// What the first kernel tells the one it starts (the image's load options): 13 bytes, its place and whether it is a try.
pub fn options(place: Place, a_try: bool) -> [u8; 13] {
    let mut b = *b"phai-pick - 0";
    b[10] = place.letter();
    b[12] = b'0' + u8::from(a_try);
    b
}

/// The same read by the one started; None for whatever a firmware gives of its own.
pub fn chosen(b: &[u8]) -> Option<(Place, bool)> {
    let p = Place::of(*b.get(10)?)?;
    let a_try = *b.get(12)? == b'1';
    (p != Place::First && *b == options(p, a_try)).then_some((p, a_try))
}
