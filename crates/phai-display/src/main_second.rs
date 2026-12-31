// A second screen on the same card, showing what the first one does (mirror.rs makes the picture its size) or a part of the
// desktop of its own (main_wide.rs), included into main.rs's `mod desk`. It goes at its own refresh and the first never waits for it: what changed while its last
// picture was still on its way is drawn with the next one.
//
// What if:
// - it is pulled out: let go of at the next look (the kernel's word where it gives one, else once a second);
// - another one is put in its place between two looks: its own size is not the one shown, so it is opened anew;
// - it cannot be lit (no CRTC left, more than the card can send): said once, and tried again only when it was away;
// - its flips are never told of: one buffer after a second, and the first screen goes on as before;
// - the first screen takes another size, sleeps, wakes, dims: the second does the same.

struct Second {
    screen: phai_drm::card::Screen,
    mirror: phai_display::mirror::Mirror,
    /// What changed of the picture it shows (the first one's pixels, or its own) and is not on it yet.
    wait: Rect,
    /// Its own picture, while the desktop goes on over it; else the first one's is shown.
    wide: Option<Wide>,
    /// The wallpaper of its size, being made.
    making: Option<std::sync::mpsc::Receiver<Walls>>,
    shown: Instant,
    /// Pictures shown and the time they took to draw, in ms, since the last line in the log.
    drawn: (u32, f64),
}

impl Second {
    /// How long until its next picture may be drawn: by its refresh. A flip that is done says the time itself, so there the clock
    /// only holds back a card whose flips are done at once.
    fn rest(&self) -> Duration {
        let every = shell::frame_interval(self.screen.mode.vrefresh);
        let least = if self.screen.flipping() { every * 3 / 4 } else { every.saturating_sub(Duration::from_micros(500)) };
        least.saturating_sub(self.shown.elapsed())
    }
}

#[derive(Default)]
struct SecondHub {
    on: Option<Second>,
    looked: Option<Instant>,
    /// One that could not be opened, not tried again while it stays.
    refused: Option<u32>,
}

impl Desk {
    /// Looks whether a second screen is there: when the kernel says one was plugged or pulled out (`told`), and once a second
    /// where it does not say. Opens it or lets go of it.
    fn second_look(&mut self, told: bool) {
        let first = self.twin.looked.is_none();
        let due = first || told || (self.hotplug.is_none() && self.twin.looked.is_some_and(|t| t.elapsed() >= Duration::from_secs(1)));
        if !due || self.screen.is_dark() {
            return;
        }
        self.twin.looked = Some(Instant::now());
        let Ok(there) = self.screen.others() else { return };
        self.external = !there.is_empty();
        if self.twin.refused.is_some_and(|c| !there.contains(&c)) {
            self.twin.refused = None;
        }
        if let Some(s) = &self.twin.on {
            let own = s.screen.modes().ok().and_then(|m| phai_drm::pick_mode(&m)).map(|m| s.screen.shown(m));
            let same = own.is_some_and(|m| (m.hdisplay as usize, m.vdisplay as usize) == (s.screen.width, s.screen.height));
            if there.contains(&s.screen.connector) && same {
                return self.wide_mode();
            }
            eprintln!("phai-display: the second screen is gone");
            // its windows come here first, while its size is known
            self.wide_off();
            if let Some(s) = self.twin.on.take() {
                s.screen.end();
            }
        }
        let Some(&connector) = there.iter().find(|&&c| Some(c) != self.twin.refused) else { return };
        let opened = self.screen.open_other(connector).and_then(|mut screen| {
            let made = phai_display::mirror::Mirror::new((self.canvas.w, self.canvas.h), (screen.width, screen.height));
            let Some(mirror) = made else {
                screen.end();
                return Err(std::io::Error::other("a screen of no size"));
            };
            if self.screen.flipping() {
                if let Err(e) = screen.flip_on() {
                    eprintln!("phai-display: the second screen: one buffer ({e})");
                }
            }
            Ok(Second { screen, mirror, wait: self.canvas.full(), wide: None, making: None, shown: Instant::now(), drawn: (0, 0.0) })
        });
        match opened {
            Ok(s) => {
                eprintln!("phai-display: a second screen, {}x{} at {} Hz on connector {}: the same picture, {}x{} of it", s.screen.width, s.screen.height, s.screen.mode.vrefresh, connector, s.mirror.place.w, s.mirror.place.h);
                self.twin.on = Some(s);
                self.wide_mode();
                // there from the start: nobody did anything to be told about
                if !first {
                    self.second_words();
                }
            }
            Err(e) => {
                eprintln!("phai-display: the second screen on connector {connector}: {e}");
                self.twin.refused = Some(connector);
                let t = if self.english() { "The second screen could not be turned on" } else { "เปิดจอที่สองไม่ได้" };
                self.toast(t.into());
            }
        }
    }

    /// This much of the picture (its pixels) changed.
    fn second_changed(&mut self, r: Rect) {
        if let Some(s) = self.twin.on.as_mut().filter(|s| s.wide.is_none()) {
            s.wait = s.wait.union(&r);
        }
    }

    /// What waits is shown on the second screen, if its last picture is out: called each time round, and after each picture.
    fn second_tick(&mut self) {
        self.wide_made();
        let (night, dim) = (self.night, self.power.dimmed() && self.backlight_dim.is_none());
        let Some(s) = &mut self.twin.on else { return };
        // its word is read though nothing waits: left there, it would wake the loop over and over
        let mut out = s.screen.wait_flip(0);
        if !out && s.shown.elapsed() >= Duration::from_secs(1) {
            eprintln!("phai-display: the second screen did not say its flip was done; one buffer from now on");
            s.screen.flip_off();
            s.wait = s.wide.as_ref().map_or(self.canvas.full(), |w| w.canvas.full());
            out = true;
        }
        if !out || s.screen.is_dark() {
            return;
        }
        let t = Instant::now();
        if s.wide.is_some() {
            if !s.rest().is_zero() {
                return;
            }
            if self.wide_wants() {
                self.wide_draw(true);
            }
        }
        let Some(s) = self.twin.on.as_mut().filter(|s| !s.wait.is_empty()) else { return };
        let canvas = s.wide.as_ref().map_or(&self.canvas, |w| &w.canvas);
        let from = (canvas.w, canvas.h);
        let size = (s.screen.width, s.screen.height);
        if !s.mirror.is(from, size) {
            let Some(m) = phai_display::mirror::Mirror::new(from, size) else { return };
            s.mirror = m;
            s.wait = Rect::new(0, 0, i32::MAX, i32::MAX);
        }
        let whole = Rect::new(0, 0, size.0 as i32, size.1 as i32);
        // all of it: the black beside the picture too
        let part = if s.wait.intersect(&canvas.full()) == canvas.full() { whole } else { s.mirror.part(s.wait) };
        s.wait = Rect::default();
        let (x, y, w, h) = s.screen.copy_region((part.x, part.y, part.w, part.h));
        let pitch = s.screen.pitch;
        let copy = Rect::new(x, y, w, h);
        let px = &canvas.px;
        if night || dim {
            let tone = |p| {
                let p = if night { phai_display::quick::warm(p) } else { p };
                if dim { phai_display::power::dim(p) } else { p }
            };
            s.mirror.draw(px, s.screen.draw_pixels(), pitch, copy, tone);
        } else {
            s.mirror.draw(px, s.screen.draw_pixels(), pitch, copy, |p| p);
        }
        if let Err(e) = s.screen.present((part.x, part.y, part.w, part.h)) {
            eprintln!("phai-display: no flipping on the second screen ({e}); one buffer");
        }
        s.shown = t;
        s.drawn.0 += 1;
        s.drawn.1 += t.elapsed().as_secs_f64() * 1000.0;
    }

    /// The second screen off or on again with the first.
    fn second_dark(&mut self, off: bool) {
        if let Some(s) = &mut self.twin.on {
            if let Err(e) = s.screen.dark(off) {
                eprintln!("phai-display: the second screen {}: {e}", if off { "off" } else { "on" });
            }
            s.wait = s.wide.as_ref().map_or(self.canvas.full(), |w| w.canvas.full());
        }
        // on again: it may have been pulled out, or put in, meanwhile
        self.second_look(!off);
    }

    /// Awake after a sleep: its mode and buffers made again, as the first one's.
    fn second_again(&mut self) {
        if let Some(s) = &mut self.twin.on {
            if let Err(e) = s.screen.set_again() {
                eprintln!("phai-display: the second screen's mode again after the wake: {e}");
            }
            s.wait = s.wide.as_ref().map_or(self.canvas.full(), |w| w.canvas.full());
        }
        self.second_look(true);
    }

    /// For the log's line now and then: what the second screen costs.
    fn second_said(&mut self) -> String {
        let Some(s) = &mut self.twin.on else { return String::new() };
        let (n, ms) = std::mem::take(&mut s.drawn);
        format!(", {n} on the second screen, {:.1} ms each", ms / n.max(1) as f64)
    }

    /// The key for a second screen: the same picture and the desktop going on over it, in turn; or that there is none to be seen.
    fn second_key(&mut self) {
        self.second_look(true);
        // not while a page stands over everything: what is behind it stays as it was
        if self.twin.on.is_some() && !self.covered() {
            self.settings.wide = !self.settings.wide;
            self.save_settings();
            self.wide_mode();
        }
        self.second_words();
    }

    /// What the second screen shows, said.
    fn second_words(&mut self) {
        let t = match (self.twin.on.is_some(), self.settings.wide, self.english()) {
            (true, true, false) => "ขยายจอ: ลากหน้าต่างไปทางขวาถึงจอที่สองได้",
            (true, true, true) => "Extended: drag windows right to the second screen",
            (true, false, false) => "จอที่สองแสดงภาพเดียวกับจอนี้",
            (true, false, true) => "The second screen shows the same picture",
            (false, _, false) => "ยังไม่เห็นจอที่สอง",
            (false, _, true) => "No second screen is seen",
        };
        self.toast(t.into());
    }
}
