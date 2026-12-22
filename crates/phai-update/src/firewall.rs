//! After an update the kernel still holds the rules the phai-fw from before put there. The new one puts them in again
//! (`phai-fw renew`): its `status` knows them then, and what it does better holds at once, not from the next start.

use phai_crypto::{hex, Sha256};
use std::path::Path;

/// The firewall's program; on Phai Server alone.
pub const PROGRAM: &str = "/usr/local/bin/phai-fw";
/// In the updater's folder: the hash of the phai-fw that renewed the rules last.
const RENEWED: &str = "phai-fw.renewed";

/// Runs `renew` when `program` is another than the last time, and says what came of it; None: nothing to do. Asked after
/// an install, and as the updater starts: the install may have been an older updater's, or stopped by a power cut.
/// Once for each program that did it. One that could not (it did not run, the kernel did not answer, the file is not good)
/// is asked again at the updater's next start or install; until then the rules from before stay.
pub fn follow(program: &Path, state: &Path, renew: &dyn Fn(&Path) -> Result<String, String>) -> Option<Result<String, String>> {
    let print = hex(&Sha256::digest(&std::fs::read(program).ok()?));
    let kept = state.join(RENEWED);
    if std::fs::read_to_string(&kept).is_ok_and(|k| k.trim() == print) {
        return None;
    }
    let said = renew(program);
    if said.is_ok() {
        let _ = std::fs::create_dir_all(state).and_then(|()| std::fs::write(&kept, format!("{print}\n")));
    }
    Some(said)
}

/// [`follow`] on this machine, said on the caller's log.
pub fn renew(state: &Path) {
    match follow(Path::new(PROGRAM), state, &run) {
        None => {}
        Some(Ok(said)) => eprintln!("phai-update: the firewall after the update: {said}"),
        Some(Err(why)) => eprintln!("phai-update: the firewall's rules were NOT renewed: {why}"),
    }
}

fn run(program: &Path) -> Result<String, String> {
    let o = std::process::Command::new(program).arg("renew").output().map_err(|e| format!("{}: {e}", program.display()))?;
    let last = |b: &[u8]| String::from_utf8_lossy(b).trim().lines().last().unwrap_or_default().trim_start_matches("phai-fw: ").to_string();
    if o.status.success() { Ok(last(&o.stdout)) } else { Err(last(&o.stderr)) }
}
