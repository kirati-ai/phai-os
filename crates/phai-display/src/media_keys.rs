//! The keyboard's keys for what plays (F4 to F6 under Fn on many laptops): given to the player it is for, whatever window is in
//! front, over the person's own bus (phai-dbus `media`, MPRIS). One thread asks, so presses are done in their order and the screen
//! never waits on a player that hangs.
//!
//! The person's bus lets only the person in, root not either (dbus-daemon's session bus), so who asks is a small process of theirs:
//! this same program started as them with [`SIDE`], a key a byte on its standard input, ended when that closes.

use phai_dbus::media::Press;

pub const KEY_NEXTSONG: u16 = 163;
pub const KEY_PLAYPAUSE: u16 = 164;
pub const KEY_PREVIOUSSONG: u16 = 165;
pub const KEY_STOPCD: u16 = 166;

/// The option that makes this program the person's side of the keys.
pub const SIDE: &str = "--media-keys";

/// The person's side: keys from `keys`, one a byte (the key's number), given to the players on the bus at `path`, until it closes.
#[cfg(unix)]
pub fn side(mut keys: impl std::io::Read, path: &str) {
    let mut one = [0u8; 1];
    loop {
        match keys.read(&mut one) {
            Ok(1) => {
                if let Some(what) = of(one[0].into()) {
                    press(path.to_string(), what);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            _ => return,
        }
    }
}

/// What the key asks; None: not one of them.
pub fn of(code: u16) -> Option<Press> {
    Some(match code {
        KEY_PLAYPAUSE => Press::PlayPause,
        KEY_NEXTSONG => Press::Next,
        KEY_PREVIOUSSONG => Press::Previous,
        KEY_STOPCD => Press::Stop,
        _ => return None,
    })
}

/// Presses waiting at most: more of them, on a bus that does not answer, are let go.
#[cfg(unix)]
const WAITING: usize = 4;

/// A press for the players on the bus at `path`.
#[cfg(unix)]
fn press(path: String, what: Press) {
    use std::sync::mpsc::{sync_channel, SyncSender};
    use std::sync::OnceLock;
    static LINE: OnceLock<SyncSender<(String, Press)>> = OnceLock::new();
    let line = LINE.get_or_init(|| {
        let (tx, rx) = sync_channel::<(String, Press)>(WAITING);
        let _ = std::thread::Builder::new().name("media-keys".into()).spawn(move || {
            let mut last: Option<String> = None;
            while let Ok((path, what)) = rx.recv() {
                match phai_dbus::media::press(&path, what, last.as_deref()) {
                    Ok(to) => last = to.or(last),
                    Err(e) => eprintln!("phai-display: a key for what plays: {e}"),
                }
            }
        });
        tx
    });
    let _ = line.try_send((path, what));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_their_own_keys() {
        assert_eq!((0..=255).filter(|&c| of(c).is_some()).collect::<Vec<_>>(), [163, 164, 165, 166]);
        assert_eq!((of(163), of(165)), (Some(Press::Next), Some(Press::Previous)));
    }
}
