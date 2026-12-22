// Included into main.rs's `mod desk` (as main_share.rs is): เสียงตอนปิดเครื่อง (the owner, 2026-12-21).

/// The shutdown sound playing, and what the machine does when it ends.
struct Goodbye {
    child: std::process::Child,
    since: Instant,
    /// `poweroff` or `reboot`, once the programs are closed; None while they still close.
    then: Option<&'static str>,
}

impl Desk {
    /// The shutdown sound started the moment ปิดเครื่อง or เริ่มใหม่ is pressed (the owner, 2026-12-22:
    /// "พอกดปิด ให้เสียงมาเลย"), before the programs are asked to close, once for each time the machine
    /// stops. As the person, whose switches (system sounds, เสียงตอนปิดเครื่อง) phai-sound reads itself;
    /// from the login page as phai-display, straight to the card. Nothing on a CD without phai-sound.
    fn goodbye(&mut self) {
        const SOUND: &str = "/usr/local/bin/phai-sound";
        if self.goodbye.is_some() || !std::path::Path::new(SOUND).exists() {
            return;
        }
        for l in phai_display::mixer::init_once() {
            eprintln!("phai-display: sound: {l}");
        }
        let mut c = self.command(SOUND);
        c.args(["play", "shutdown"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
        match c.spawn() {
            Ok(child) => self.goodbye = Some(Goodbye { child, since: Instant::now(), then: None }),
            Err(e) => eprintln!("phai-display: phai-sound play shutdown: {e}"),
        }
    }

    /// The machine stops (`poweroff`) or starts again (`reboot`) when the sound has been heard:
    /// [`Self::goodbye_tick`] sees to it, the screen alive meanwhile. Pressed again: still once.
    fn leave(&mut self, then: &'static str) {
        self.goodbye();
        match self.goodbye.as_mut() {
            Some(g) => {
                g.then.get_or_insert(then);
                self.toast(if then == "reboot" { "กำลังเริ่มเครื่องใหม่…" } else { "กำลังปิดเครื่อง…" }.into());
                self.goodbye_tick();
            }
            None => self.leave_now(then),
        }
    }

    fn leave_now(&mut self, then: &str) {
        if let Err(e) = std::process::Command::new(then).spawn() {
            eprintln!("phai-display: {then}: {e}");
        }
        self.quit = true;
    }

    /// Leaves once the sound ended, or at its limit (sound::GOODBYE_MAX from its start): a stuck device
    /// never holds the machine. A sound that ended while the programs still close is let go, and not
    /// played a second time.
    fn goodbye_tick(&mut self) {
        let Some(g) = self.goodbye.as_mut() else { return };
        let ended = !matches!(g.child.try_wait(), Ok(None));
        let late = g.since.elapsed() >= phai_display::sound::GOODBYE_MAX;
        if !ended && late {
            let _ = g.child.kill();
            let _ = g.child.wait();
        }
        if ended || late {
            if let Some(then) = g.then {
                self.goodbye = None;
                self.leave_now(then);
            }
        }
    }

    /// The machine does not stop after all (ยกเลิก while the programs close): the sound stops, and the
    /// next time has its own.
    fn goodbye_cancel(&mut self) {
        if let Some(mut g) = self.goodbye.take() {
            let _ = g.child.kill();
            let _ = g.child.wait();
        }
    }

    /// For a way out that starts the program itself (run_root's `reboot`): the sound, waited for here.
    fn goodbye_wait(&mut self) {
        self.goodbye();
        if let Some(mut g) = self.goodbye.take() {
            let left = phai_display::sound::GOODBYE_MAX.saturating_sub(g.since.elapsed());
            if !phai_display::sound::wait_at_most(|| !matches!(g.child.try_wait(), Ok(None)), left) {
                let _ = g.child.kill();
                let _ = g.child.wait();
            }
        }
    }
}
