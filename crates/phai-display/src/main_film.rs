// A film's picture on a plane of the card's own (phai-drm's `FilmPlane`), over the desktop: the card sizes and colours it, and the
// desktop under it is not drawn again for each picture. A program gives such pictures as NV12 buffers on a surface of its window.
//
// What if:
// - something lies over it (the pointer, a menu, a card, another window, the dock), it is not whole on the first screen, or the desktop
//   is seen elsewhere too (shared, a second screen) or warmed or dimmed: the desktop draws it as it draws a window, and the plane goes
//   off once that picture is on the screen, so nothing black is seen between;
// - it moves or changes its size: drawn by the desktop until it has stood still a quarter of a second, for a plane put up again for
//   each step would blink;
// - two films at once: both by the desktop;
// - a picture of the screen is wanted (a window flying to the dock): the film drawn into it first;
// - the card refuses it three times: the plane is not asked again.

const FILM_RESTS: Duration = Duration::from_millis(250);

type FilmPlace = ((u64, u32), Rect);

#[derive(Default)]
struct FilmHub {
    plane: Option<phai_drm::plane::FilmPlane>,
    /// The surface on the plane, and where, in units.
    on: Option<FilmPlace>,
    /// The one that could be, and since when.
    could: Option<(FilmPlace, Instant)>,
    /// The desktop draws it again: the plane goes off with the next picture shown.
    leaving: bool,
    refused: u8,
    /// Pictures shown by the plane, and those drawn by the desktop.
    count: (u64, u64),
}

impl FilmHub {
    fn for_screen(screen: &phai_drm::card::Screen) -> FilmHub {
        let plane = screen.film();
        if plane.is_some() {
            eprintln!("phai-display: films by the card's own plane");
        }
        FilmHub { plane, ..Default::default() }
    }

    fn off(&mut self) {
        if let Some(p) = &mut self.plane {
            p.off();
        }
        if self.on.take().is_some() {
            eprintln!("phai-display: a film left the card's plane ({} pictures by it so far, {} drawn)", self.count.0, self.count.1);
        }
        (self.leaving, self.could) = (false, None);
    }
}

impl Desk {
    /// The one film that may be on the plane as the desktop stands: its surface, and where, in units.
    fn film_free(&self) -> Option<FilmPlace> {
        if self.film.plane.is_none() || self.film.refused >= 3 || self.screen.is_dark() || self.night || (self.power.dimmed() && self.backlight_dim.is_none()) {
            return None;
        }
        // what is drawn over the windows, wherever it is
        let over = self.covered()
            || self.live
            || self.menu.is_some()
            || self.ctx.is_some()
            || self.quick_open
            || self.switcher.is_some()
            || self.power_ask.is_some()
            || self.phai_menu.is_some()
            || self.toast.is_some()
            || self.notice.is_some()
            || self.update_card().is_some()
            || self.fade_in.is_some()
            || self.snap_hint.is_some()
            || self.dock_held.is_some()
            || !self.ghosts.is_empty()
            || self.tip.now().is_some()
            || self.door_who.is_some();
        // and who sees the desktop but on this screen
        if over || self.twin.on.is_some() || self.share.share.busy() || self.record.on.is_some() {
            return None;
        }
        let shown = self.shown();
        let mut found: Option<(usize, FilmPlace)> = None;
        for (n, &i) in shown.iter().enumerate() {
            let w = &self.wins[i];
            let Some(c) = self.clients.get(&w.client) else { continue };
            let Some((window, _)) = self.content(w) else { continue };
            for (s, x, y, uw, uh, _) in self.layers(w) {
                let r = Rect::new(x, y, uw as i32, uh as i32);
                if c.pictures.get(&s).is_some_and(|p| p.film.is_some()) {
                    if found.is_some() || window.intersect(&r) != r {
                        return None;
                    }
                    found = Some((n, ((w.client, s), r)));
                } else if found.is_some_and(|f| f.0 == n && !f.1 .1.intersect(&r).is_empty()) {
                    return None;
                }
            }
        }
        let (n, at) = found?;
        let r = at.1;
        let (_, cursor) = self.cursor_now();
        let (px, py) = (self.ptr.0 as i32, self.ptr.1 as i32);
        let pointer = cursor.as_ref().map_or_else(|| shell::pointer_rect(px, py), |c| if c.w == 0 { Rect::default() } else { shell::cursor_rect(c, px, py) });
        let mut above = vec![pointer];
        if !self.full_front() {
            above.extend([phai_display::topbar::area(self.w()), phai_display::dock::area(self.w(), self.h())]);
        }
        above.extend(shown[n + 1..].iter().filter_map(|&i| self.content(&self.wins[i]).map(|(r, _)| shell::outline(r, self.framed(&self.wins[i])).grow(32))));
        let whole = self.canvas.logical();
        (r.w >= 16 && r.h >= 16 && whole.intersect(&r) == r && above.iter().all(|a| a.intersect(&r).is_empty())).then_some(at)
    }

    /// Surface `s` of program `k` has a new picture. True: it is a film's, and all is done for it (it is on the plane, or its place waits
    /// to be drawn).
    fn film_came(&mut self, k: u64, s: u32) -> bool {
        if !self.clients.get(&k).and_then(|c| c.pictures.get(&s)).is_some_and(|p| p.film.is_some()) || self.screen.is_dark() {
            return false;
        }
        let free = self.film_free().filter(|f| f.0 == (k, s));
        if self.film.on.is_some_and(|on| on.0 == (k, s)) {
            if !self.film.leaving && free == self.film.on && self.film_show() {
                return true;
            }
            self.film.leaving = true;
        } else if self.film.on.is_none() {
            match (free, self.film.could) {
                (None, _) => self.film.could = None,
                (Some(f), Some((was, since))) if was == f => {
                    if since.elapsed() >= FILM_RESTS {
                        self.film.on = free;
                        if self.film_show() {
                            eprintln!("phai-display: a film on the card's plane, {}x{} at {},{}", f.1.w, f.1.h, f.1.x, f.1.y);
                            return true;
                        }
                        self.film.on = None;
                    }
                }
                (Some(f), _) => self.film.could = Some((f, Instant::now())),
            }
        }
        self.film_redrawn((k, s))
    }

    /// The film's place drawn again. False: where it stands was not known.
    fn film_redrawn(&mut self, key: (u64, u32)) -> bool {
        let Some(&(win, r, _)) = self.laid.get(&key) else { return false };
        if self.places().get(&key).is_none_or(|p| (p.0, p.1) != (win, r)) {
            return false;
        }
        self.damage = self.damage.union(&r);
        self.inner.push((win, r, true));
        true
    }

    /// The picture of the film in `on` to the plane.
    fn film_show(&mut self) -> bool {
        let Some(((k, s), r)) = self.film.on else { return false };
        let at = self.canvas.phys(r);
        let Some(f) = self.clients.get(&k).and_then(|c| c.pictures.get(&s)).and_then(|p| p.film.as_ref()) else { return false };
        let Some(plane) = &mut self.film.plane else { return false };
        let (light, colours) = f.bytes.split_at(f.w * f.h);
        let film = phai_drm::plane::Film { width: f.w as u32, height: f.h as u32, hd: phai_video::picture::hd(f.w, f.h), light: (f.w, light), colours: (f.w, colours) };
        match plane.show(&film, (at.x, at.y, at.w, at.h)) {
            Ok(()) => {
                self.film.count.0 += 1;
                true
            }
            Err(e) => {
                self.film.refused += 1;
                eprintln!("phai-display: the card does not show a film of {}x{} at {at:?}: {e}", f.w, f.h);
                false
            }
        }
    }

    /// Before the desktop is drawn: whether the film still may be on the plane, and the pixels of those that are not. `all`: a picture
    /// of the desktop with everything in it is wanted.
    fn film_before(&mut self, all: bool) {
        if let Some(on) = self.film.on {
            if all || self.film.leaving || self.film_free() != Some(on) {
                self.film.leaving = true;
                self.damage = self.damage.union(&on.1);
            }
        }
        let on = self.film.on.filter(|_| !self.film.leaving).map(|o| o.0);
        let scale = self.canvas.scale;
        for (&k, c) in self.clients.iter_mut() {
            for (&s, p) in c.pictures.iter_mut() {
                let Some(f) = p.film.as_ref().filter(|_| p.px.len() == 1 && on != Some((k, s))) else { continue };
                let (uw, uh) = p.units();
                let (w, h) = (((uw as f32 * scale).round() as usize).max(1), ((uh as f32 * scale).round() as usize).max(1));
                if !phai_wayland::picture_fits(w, h) {
                    continue;
                }
                let mut px = vec![0xFF00_0000; w * h];
                if phai_video::picture::draw_nv12(&f.bytes, (f.w, f.h), &mut px, w, h, 2) {
                    // 0x00RRGGBB from there; a window's pixels say they are opaque
                    px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
                    (p.w, p.h, p.px) = (w, h, px);
                    self.film.count.1 += 1;
                }
            }
        }
    }

    /// After a picture of the desktop went to the screen: it has the film in it, so the plane may go.
    fn film_after(&mut self) {
        if self.film.leaving {
            if self.screen.flipping() {
                self.screen.wait_flip(100);
            }
            self.film.off();
        }
    }

    /// The canvas with the film in it, for a picture of the screen.
    fn film_to_canvas(&mut self) {
        if self.film.on.is_some() {
            self.film_before(true);
            self.draw(false);
            self.full = true;
        }
    }
}
