// Included into main.rs's `mod desk` (as main_share.rs is): เสียงตอนปิดเครื่อง (the owner, 2026-12-21).

impl Desk {
    /// The shutdown sound (the ranat's, phai-sound's `shutdown`), played as the person before the machine
    /// powers off or restarts, waited for at most 2 s (sound::GOODBYE_MAX): a stuck device or a missing
    /// PipeWire never holds the machine; then the sound is let go (the power off ends it). Nothing when
    /// nobody is signed in, the CD has no phai-sound, or the person's switches (system sounds, เสียงตอน
    /// ปิดเครื่อง) are off: phai-sound itself says so and ends at once.
    fn goodbye(&mut self) {
        const SOUND: &str = "/usr/local/bin/phai-sound";
        if self.person.is_none() || !std::path::Path::new(SOUND).exists() {
            return;
        }
        let mut c = self.command(SOUND);
        c.args(["play", "shutdown"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        match c.spawn() {
            Ok(mut child) => {
                if !phai_display::sound::wait_at_most(|| !matches!(child.try_wait(), Ok(None)), phai_display::sound::GOODBYE_MAX) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            Err(e) => eprintln!("phai-display: phai-sound play shutdown: {e}"),
        }
    }
}
