// The desktop going on over a second screen (wide.rs has the arithmetic), included into main.rs's `mod desk`. The second screen
// has a canvas and a look of its own; windows are drawn on it by the same shell::draw, moved by where it begins (`span`), with no
// menu bar, dock or cards.
//
// What if:
// - the screen is locked, or a page stands over everything (login, Ctrl+Alt+Delete, the machine going off, the installer): the
//   second one shows the wallpaper alone, never a window or its name;
// - it is pulled out: its windows come to the first one, in the same place of it, full and maximized ones too;
// - the first one takes another size or scale: the second begins at its new edge, its windows with it;
// - a window stands over the edge: each screen draws its part, and the program is told at the first one's pace;
// - a film plays on the second: the first is not drawn for it, nor the second for the clock on the first.

/// The second screen's own picture while the desktop goes on over it.
struct Wide {
    canvas: Canvas,
    look: Look,
    painters: Vec<(Look, Canvas)>,
    /// All of it is to be drawn.
    full: bool,
    /// Something but the wallpaper was on it.
    busy: bool,
    large_at: Option<Instant>,
    /// When the programs whose windows are on it alone were last told to draw.
    told: Instant,
}

/// What Phai's own windows show.
struct Own<'a> {
    setup: &'a Setup,
    machine: &'a phai_display::about::Machine,
    control: &'a phai_surface::Live,
    sudo: &'a Sudo,
    server: &'a shell::ServerView,
}

type Layer = (u32, i32, i32, usize, usize, bool);

/// The windows `shown` as a screen draws them that begins at `dx`.
#[allow(clippy::too_many_arguments)]
fn win_views<'a>(dx: i32, shown: &[usize], geos: &[Option<(Rect, Rect)>], layers: &[Vec<Layer>], framed: &[bool], titles: &'a [String], focus: Option<Key>, wins: &[Win], clients: &'a HashMap<u64, Client>, own: Own<'a>) -> Vec<WinView<'a>> {
    let mut views = Vec::with_capacity(shown.len());
    for &i in shown {
        let w = &wins[i];
        let Some((rect, src)) = geos[i] else { continue };
        let of = |s: u32| clients.get(&w.client).and_then(|c| c.pictures.get(&s));
        let main = if w.client == ABOUT { None } else { of(w.surface) };
        let pic = main.map(|p| {
            // the window's part in the buffer's own pixels
            let (uw, uh) = p.units();
            let (kx, ky) = (p.w as f32 / uw.max(1) as f32, p.h as f32 / uh.max(1) as f32);
            let b = Rect::new((src.x as f32 * kx).round() as i32, (src.y as f32 * ky).round() as i32, (src.w as f32 * kx).round() as i32, (src.h as f32 * ky).round() as i32);
            (&p.px[..], p.w, src, b)
        });
        let extras = layers[i].iter().filter_map(|&(s, x, y, _, _, popup)| of(s).map(|p| (&p.px[..], p.w, p.h, x - dx, y, popup, p.units()))).collect();
        let mine = |t: u32| (w.client, w.toplevel) == (ABOUT, t);
        views.push(WinView {
            title: &titles[i],
            rect: Rect::new(rect.x - dx, rect.y, rect.w, rect.h),
            pic,
            active: focus == Some((w.client, w.toplevel)),
            lines: &[],
            setup: mine(SETUP_WIN).then_some(own.setup),
            framed: framed[i],
            showcase: mine(ABOUT_WIN),
            machine: mine(MACHINE_WIN).then_some(own.machine),
            control: mine(CONTROL_WIN).then_some(own.control),
            sudo: mine(SUDO_WIN).then_some(own.sudo),
            server: mine(SERVER_WIN).then_some(own.server),
            extras,
            clear: main.is_some_and(|p| p.see_through),
        });
    }
    views
}

impl Desk {
    /// Whether `x` is on the second screen.
    fn beyond(&self, x: i32) -> bool {
        self.span.is_some_and(|s| x >= s.x)
    }

    /// Whether window `i` is the second screen's: the one its middle is on (what fills a screen or a part of it, where it begins).
    fn there(&self, i: usize) -> bool {
        let Some(s) = self.span else { return false };
        let w = &self.wins[i];
        if w.saved.is_some() || w.full || w.snap.is_some() {
            return w.x >= s.x;
        }
        self.content(w).map_or(w.x >= s.x, |(r, _)| r.x + r.w / 2 >= s.x)
    }

    /// Whether nothing of window `i` is on the first screen.
    fn there_alone(&self, i: usize) -> bool {
        self.span.is_some_and(|s| self.content(&self.wins[i]).is_some_and(|(r, _)| r.x >= s.x))
    }

    /// A screen whole, in units.
    fn whole_of(&self, there: bool) -> Rect {
        self.span.filter(|_| there).unwrap_or(Rect::new(0, 0, self.w(), self.h()))
    }

    /// A maximized window's content on a screen.
    fn max_of(&self, there: bool) -> Rect {
        match self.span.filter(|_| there) {
            Some(s) => phai_display::wide::maximized(s),
            None => shell::maximized(self.w(), self.h()),
        }
    }

    /// A zone's content on a screen.
    fn zone_of(&self, there: bool, z: shell::Zone) -> Rect {
        match self.span.filter(|_| there) {
            Some(s) => phai_display::wide::zone_rect(s, z),
            None => shell::zone_rect(self.w(), self.h(), z),
        }
    }

    /// The canvas most of `r` is on, and `r` there.
    fn canvas_of(&self, r: Rect) -> (&Canvas, Rect) {
        let wide = self.twin.on.as_ref().and_then(|t| t.wide.as_ref());
        match (self.span, wide) {
            (Some(s), Some(w)) if r.x + r.w / 2 >= s.x => (&w.canvas, Rect::new(r.x - s.x, r.y, r.w, r.h)),
            _ => (&self.canvas, r),
        }
    }

    /// The picture of `r` as its screen has it, its size, and where it stands.
    fn snap_of(&self, r: Rect, radius: f32) -> (Vec<u32>, usize, usize, Rect) {
        let (canvas, at) = self.canvas_of(r);
        let (pic, w, h) = canvas.snapshot(at, radius);
        // in the screen's own units, not the picture's pixels: at 125 % a window's picture stood 1.25 times too large
        let seen = canvas.shown(at);
        let from = Rect::new(seen.x + r.x - at.x, seen.y, seen.w, seen.h);
        (pic, w, h, from)
    }

    /// [`Self::snap_of`] a window's outline, its corners as they are drawn there.
    fn snap_round(&self, r: Rect) -> (Vec<u32>, usize, usize, Rect) {
        let (canvas, at) = self.canvas_of(r);
        self.snap_of(r, shell::corner(at, canvas.logical().w))
    }

    /// Where the right-click menu's screen begins, and its size.
    fn ctx_from(&self) -> (i32, i32, i32) {
        let s = self.whole_of(self.ctx.as_ref().is_some_and(|c| self.beyond(c.at.0)));
        (s.x, s.w, s.h)
    }

    /// The second screen shows no window: a page stands over everything, or the machine is going off.
    fn covered(&self) -> bool {
        self.login.is_some() || self.secure.is_some() || self.goodbye.is_some() || self.bare()
    }

    /// The pointer moved by so many of the screen's pixels. While a page stands over everything it keeps to the first screen,
    /// where the page is.
    fn point_by(&mut self, dx: f64, dy: f64) {
        let k = self.canvas.scale as f64;
        let second = self.span.filter(|_| !self.covered());
        self.ptr = phai_display::wide::pointer((self.ptr.0 + dx / k, self.ptr.1 + dy / k), (self.w(), self.h()), second);
    }

    /// Window `i` taken to a screen, as it stands: before it is put in a zone there.
    fn on_screen(&mut self, i: usize, there: bool) {
        if self.there(i) != there {
            let s = self.whole_of(there);
            self.wins[i].x = s.x + 8.min(s.w);
        }
    }

    /// Window `i` from a screen's room to another's, with the places it goes back to; its program told its size.
    fn carry(&mut self, i: usize, from: Rect, to: Rect, there: bool) {
        use phai_display::wide::over;
        let key = (self.wins[i].client, self.wins[i].toplevel);
        let now = self.content(&self.wins[i]).map(|(r, _)| r);
        let whole = self.whole_of(there);
        let zone = self.wins[i].snap.map(|(z, _)| self.zone_of(there, z));
        let w = &mut self.wins[i];
        w.saved = w.saved.map(|r| over(r, from, to));
        w.snap = w.snap.map(|(z, r)| (z, over(r, from, to)));
        w.zone = w.zone.map(|(z, r)| (z, over(r, from, to)));
        w.shot = None;
        let at = if w.full {
            whole
        } else if w.saved.is_some() {
            to
        } else if let Some(z) = zone {
            z
        } else {
            over(now.unwrap_or(Rect::new(w.x, w.y, 0, 0)), from, to)
        };
        (w.x, w.y) = (at.x, at.y);
        let mut states: Vec<u32> = match (w.full, w.saved.is_some()) {
            (true, _) if w.full_max => vec![1, 2],
            (true, _) => vec![2],
            (_, true) => vec![1],
            _ => vec![],
        };
        states.extend((self.focus == Some(key)).then_some(4));
        if now.is_some_and(|r| (r.w, r.h) != (at.w, at.h)) {
            if let Some(c) = self.clients.get_mut(&key.0) {
                let _ = c.configure(key.1, at.w, at.h, &states);
            }
        }
        self.full = true;
    }

    /// Win+Shift+an arrow: the window in front to the other screen.
    fn send_key(&mut self) {
        let Some(i) = self.focus.and_then(|f| self.index(f)).filter(|&i| !self.wins[i].minimized) else { return };
        let there = !self.there(i);
        self.carry(i, self.max_of(!there), self.max_of(there), there);
    }

    /// The desktop goes on over the second screen, or both show the same picture, as `second` in the settings says. The wallpaper
    /// of its size is made aside; the same picture stays until it is here.
    fn wide_mode(&mut self) {
        let want = self.settings.wide && !self.bare();
        if !want {
            return self.wide_off();
        }
        let Some(t) = &mut self.twin.on else { return };
        if t.wide.is_none() && t.making.is_none() {
            t.making = Some(walls(t.screen.width, t.screen.height));
        }
    }

    /// Looks whether the wallpaper asked for is made: then the second screen has its own picture.
    fn wide_made(&mut self) {
        let Some(t) = &mut self.twin.on else { return };
        let Some(Ok((wall, frost))) = t.making.as_ref().map(|m| m.try_recv()) else { return };
        t.making = None;
        if let Some(w) = &mut t.wide {
            (w.look.wallpaper, w.look.frosted) = (wall, frost);
            w.painters.clear();
            w.full = true;
            return;
        }
        let mut look = self.look.worker();
        (look.wallpaper, look.frosted) = (wall, frost);
        let canvas = Canvas::scaled(t.screen.width, t.screen.height, self.canvas.scale);
        eprintln!("phai-display: the desktop goes on over the second screen, {}x{} units", canvas.logical().w, canvas.logical().h);
        t.wide = Some(Wide { canvas, look, painters: vec![], full: true, busy: false, large_at: None, told: Instant::now() });
        self.wide_span();
    }

    /// Where the second screen begins, after either changed.
    fn wide_span(&mut self) {
        let size = self.twin.on.as_ref().and_then(|t| t.wide.as_ref()).map(|w| w.canvas.logical());
        self.span = size.map(|s| Rect::new(self.w(), 0, s.w, s.h));
        self.damage = phai_display::wide::Damage::none(self.span.map(|s| s.x));
        self.ghost_damage = self.damage;
        self.full = true;
        self.wide_full();
    }

    /// The first screen alone again: what was on the second comes to it.
    fn wide_off(&mut self) {
        if let Some(t) = &mut self.twin.on {
            t.making = None;
        }
        if self.span.is_none() {
            return;
        }
        let (from, to) = (self.max_of(true), self.max_of(false));
        self.drop_moves();
        for i in 0..self.wins.len() {
            if self.there(i) {
                self.carry(i, from, to, false);
            }
        }
        // held over there: let go
        self.drag = None;
        self.held = None;
        self.snap_hint = None;
        self.ctx = None;
        for w in &mut self.wins {
            w.hidden_until = None;
        }
        if let Some(t) = &mut self.twin.on {
            t.wide = None;
            t.wait = self.canvas.full();
        }
        self.wide_span();
        self.ptr = phai_display::wide::pointer(self.ptr, (self.w(), self.h()), None);
    }

    /// The first screen's size or scale changed ([`Desk::relayout`]): the second one's canvas at the same scale, its windows from
    /// the new edge on. They are given back, so they are not placed again.
    fn wide_relayout(&mut self) -> Vec<usize> {
        if self.span.is_none() {
            return vec![];
        }
        let there: Vec<usize> = (0..self.wins.len()).filter(|&i| self.there(i)).collect();
        let from = self.max_of(true);
        let scale = self.canvas.scale;
        let look = self.look.worker();
        if let Some(w) = self.twin.on.as_mut().and_then(|t| t.wide.as_mut()) {
            if w.canvas.scale != scale {
                w.canvas = Canvas::scaled(w.canvas.w, w.canvas.h, scale);
                let old = std::mem::replace(&mut w.look, look);
                (w.look.wallpaper, w.look.frosted) = (old.wallpaper, old.frosted);
                w.painters.clear();
            }
        }
        self.wide_span();
        let to = self.max_of(true);
        for &i in &there {
            self.carry(i, from, to, true);
        }
        there
    }

    /// The person's wallpaper changed: the second one's again.
    fn wide_wall(&mut self) {
        if let Some(t) = self.twin.on.as_mut().filter(|t| t.wide.is_some()) {
            t.making = Some(walls(t.screen.width, t.screen.height));
        }
    }

    /// Everything is drawn again: the second screen too, when there is or was more than the wallpaper on it.
    fn wide_full(&mut self) {
        let busy = self.wide_busy();
        if let Some(w) = self.twin.on.as_mut().and_then(|t| t.wide.as_mut()) {
            w.full |= busy || w.busy;
        }
    }

    /// Whether anything but the wallpaper is on the second screen now.
    fn wide_busy(&self) -> bool {
        let Some(s) = self.span else { return false };
        !self.covered()
            && (self.shown().iter().any(|&i| self.content(&self.wins[i]).is_some_and(|(r, _)| shell::outline(r, self.framed(&self.wins[i])).grow(40).right() > s.x))
                || self.ghosts.iter().any(|g| g.area().right() > s.x)
                || self.ctx.as_ref().is_some_and(|c| self.beyond(c.at.0))
                || self.snap_hint.is_some() && self.snap_there)
    }

    /// Whether the second screen has something to draw.
    fn wide_wants(&self) -> bool {
        let Some(w) = self.twin.on.as_ref().and_then(|t| t.wide.as_ref()) else { return false };
        let waits = self.twin.on.as_ref().is_some_and(|t| !t.wait.is_empty());
        waits || w.full || !self.damage.there.is_empty() || !self.ghost_damage.there.is_empty()
    }

    /// The loop's wait, no longer than the second screen's next picture, or its programs' next word.
    fn wide_timeout(&self, timeout: i32) -> i32 {
        let Some(t) = self.twin.on.as_ref().filter(|t| (t.wide.is_some() || t.making.is_some()) && !self.screen.is_dark()) else { return timeout };
        let ms = |d: Duration| d.as_micros().div_ceil(1000) as i32;
        let mut wait = if t.making.is_some() { 50 } else { timeout };
        if self.wide_wants() {
            // on its way: its event ends the wait
            let left = if t.screen.flip_pending() { Duration::from_millis(100) } else { t.rest() };
            wait = wait.min(ms(left));
        } else if let Some(d) = self.wide_due() {
            wait = wait.min(ms(d));
        }
        timeout.min(wait)
    }

    /// How long until the programs seen on the second screen alone may draw again though nothing there is drawn.
    fn wide_due(&self) -> Option<Duration> {
        let t = self.twin.on.as_ref()?;
        let w = t.wide.as_ref()?;
        let first = self.unseen(true);
        let waits = self.clients.iter().any(|(k, c)| c.wants_frame_except(&of(&first, *k)));
        shell::frames_due_in(waits, w.told.elapsed(), t.screen.mode.vrefresh, self.power.screen_off())
    }

    /// The surfaces a screen's pictures do not show: minimized, or on the other one alone.
    fn unseen(&self, there: bool) -> Vec<(u64, u32)> {
        let mut out = if there { vec![] } else { self.hidden() };
        if self.span.is_none() {
            return out;
        }
        let mut alone: Vec<(u64, u32)> = vec![];
        for (i, w) in self.wins.iter().enumerate() {
            if w.client != ABOUT && !w.minimized && self.there_alone(i) {
                alone.push((w.client, w.surface));
                alone.extend(self.layers(w).iter().map(|l| (w.client, l.0)));
            }
        }
        if there {
            // what belongs to no window seen there (a cursor, one not placed yet) is the first screen's to tell
            out = self.clients.iter().flat_map(|(k, c)| c.frames_waiting().map(|s| (*k, s))).filter(|f| !alone.contains(f)).collect();
        } else {
            out.extend(alone);
        }
        out
    }

    /// The programs seen on the second screen alone may draw their next frame.
    fn wide_tell(&mut self) {
        let first = self.unseen(true);
        for (k, c) in self.clients.iter_mut() {
            let _ = c.frame_done_except(&of(&first, *k));
        }
        if let Some(w) = self.twin.on.as_mut().and_then(|t| t.wide.as_mut()) {
            w.told = Instant::now();
        }
    }

    /// Nothing drawn there, but programs wait: they are answered at its refresh.
    fn wide_frames(&mut self) {
        if !self.wide_wants() && self.wide_due().is_some_and(|d| d.is_zero()) {
            self.wide_tell();
        }
        if let Some(w) = self.twin.on.as_mut().and_then(|t| t.wide.as_mut()) {
            if w.large_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(1)) {
                w.large_at = None;
                shell::rest(&mut w.painters);
            }
        }
    }

    /// Draws what changed on the second screen, into its own canvas; what is to be shown is left in `wait`. Not `show`: for a
    /// picture of a window, without the pointer; all of it is drawn again after.
    fn wide_draw(&mut self, show: bool) {
        let Some(s) = self.span.filter(|_| show || self.wide_busy()) else { return };
        let Some(mut w) = self.twin.on.as_mut().and_then(|t| t.wide.take()) else { return };
        let area = w.canvas.logical();
        let near = |r: Rect| Rect::new(r.x - s.x, r.y, r.w, r.h);
        let whole = w.full || !show;
        let clip = if whole { area } else { near(self.damage.there.union(&self.ghost_damage.there)).intersect(&area) };
        let (inner, here): (Vec<_>, Vec<_>) = std::mem::take(&mut self.inner).into_iter().partition(|p| p.1.x >= s.x);
        self.inner = here;
        let mixed = std::mem::take(&mut self.mixed[1]);
        let mut drawn = false;
        if show {
            w.full = false;
            self.damage.there = Rect::default();
            self.ghost_damage.there = Rect::default();
        }
        if !clip.is_empty() {
            let covered = self.covered();
            let (px, py) = (self.ptr.0 as i32, self.ptr.1 as i32);
            let (ckey, cur) = self.cursor_now();
            if show && self.beyond(px) {
                self.drawn_cursor_rect = cur.as_ref().map_or_else(|| shell::pointer_rect(px, py), |c| shell::cursor_rect(c, px, py));
                self.drawn_cursor = ckey;
                self.drawn_ptr = (px, py);
            }
            let shown = if covered { vec![] } else { self.shown() };
            let hover = match self.hit(px, py) {
                Hit::Win(i, p @ (Part::Close | Part::Maximize | Part::Minimize)) => shown.iter().position(|&s| s == i).map(|k| (k, p)),
                _ => None,
            };
            let titles: Vec<String> = (0..self.wins.len()).map(|i| self.title_of(i)).collect();
            let geos: Vec<Option<(Rect, Rect)>> = self.wins.iter().map(|w| self.content(w)).collect();
            let layers: Vec<Vec<Layer>> = self.wins.iter().map(|w| self.layers(w)).collect();
            let framed: Vec<bool> = self.wins.iter().map(|w| self.framed(w)).collect();
            let ctx: Option<(Vec<(String, &'static str, bool)>, (i32, i32))> = self.ctx.as_ref().filter(|c| !covered && self.beyond(c.at.0)).map(|c| (c.rows.iter().map(|(t, i, on, _)| (t.clone(), *i, *on)).collect(), (c.at.0 - s.x, c.at.1)));
            let own = Own { setup: &self.setup, machine: &self.machine, control: &self.cp, sudo: &self.sudo, server: &self.server };
            let scene = Scene {
                full_screen: true,
                cursor: cur.as_ref(),
                windows: win_views(s.x, &shown, &geos, &layers, &framed, &titles, self.focus, &self.wins, &self.clients, own),
                tasks: vec![],
                dock_held: None,
                app: "",
                live: false,
                icon_px: self.settings.icon_px,
                springs: Some(&self.springs),
                programs: None,
                ctx: ctx.as_ref().map(|(r, at)| (&r[..], *at)),
                person: "",
                thai: false,
                caps: false,
                when: shell::when(now_unix()),
                pointer: (px - s.x, py),
                hover,
                toast: None,
                notice: None,
                update: None,
                power_ask: None,
                secure: None,
                ghosts: if covered { vec![] } else { self.ghosts.iter().map(|g| { let v = g.view(); (v.0, v.1, v.2, near(v.3), v.4.map(near), v.5, v.6) }).collect() },
                volume: None,
                battery: None,
                drives: 0,
                login: None,
                quick: None, bell: None, unread: false,
                switcher: None,
                snap_target: self.snap_hint.filter(|_| self.snap_there && !covered).map(|z| {
                    let r = near(self.zone_of(true, z));
                    Rect::new(r.x, r.y - title_h(), r.w, r.h + title_h())
                }),
                phai_menu: None,
            };
            // one program's picture changed, solid where it did, and nothing else did (a film)
            let one = inner.first().map(|f| f.0).filter(|k| !mixed && !whole && inner.iter().all(|p| p.0 == *k && p.2) && near(inner.iter().fold(Rect::default(), |a, p| a.union(&p.1))).intersect(&area) == clip);
            let one = one.and_then(|k| shown.iter().position(|&i| (self.wins[i].client, self.wins[i].toplevel) == k)).filter(|&n| shell::inside(&scene, n, clip, area, w.canvas.scale));
            let clip = match one {
                Some(n) => {
                    w.canvas.clip = clip;
                    shell::draw_inside(&mut w.canvas, &mut w.look, &scene, n);
                    clip
                }
                None => {
                    let glass = shell::glass_over(&scene, area, w.canvas.scale);
                    w.look.behind.wake(glass.is_empty(), Instant::now());
                    let clip = w.look.behind.reach(&w.look.behind.wanted(glass), clip, area, w.canvas.scale);
                    w.canvas.clip = clip;
                    let began = Instant::now();
                    if clip.w as i64 * clip.h as i64 * 3 >= area.w as i64 * area.h as i64 {
                        if w.painters.is_empty() {
                            let n = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
                            w.painters = (1..n).map(|_| (w.look.worker(), Canvas::scaled(0, 0, w.canvas.scale))).collect();
                        }
                        shell::draw_bands(&mut w.canvas, &mut w.look, &mut w.painters, &scene);
                        w.large_at = Some(Instant::now());
                    } else {
                        shell::draw(&mut w.canvas, &mut w.look, &scene);
                    }
                    w.full |= w.look.behind.judge(began.elapsed(), Instant::now()).is_some();
                    clip
                }
            };
            drop(scene);
            if let Some((words, at)) = self.tip.now().filter(|t| show && !covered && t.1.x >= s.x) {
                w.canvas.clip = clip;
                shell::draw_tip(&mut w.canvas, &mut w.look, words, near(at), area);
            }
            if show {
                w.busy = self.wide_busy();
                let r = w.canvas.phys(clip).intersect(&w.canvas.full());
                if let Some(t) = &mut self.twin.on {
                    t.wait = t.wait.union(&r);
                }
                // where each window of it was drawn, for the next picture's changed rows
                for (k, v) in self.places() {
                    if v.1.x >= s.x {
                        self.laid.insert(k, v);
                    }
                }
                for i in shown {
                    if self.there_alone(i) {
                        self.wins[i].last = self.content(&self.wins[i]).map(|(r, _)| shell::outline(r, self.framed(&self.wins[i])).grow(32)).unwrap_or_default();
                    }
                }
                drawn = true;
            } else {
                w.full = true;
            }
        }
        if let Some(t) = &mut self.twin.on {
            t.wide = Some(w);
        }
        // (nothing of it to be seen: told by the clock, or a program drawing off the screen would never rest)
        if drawn {
            self.wide_tell();
        }
    }
}

/// The surfaces of program `k` among `all`.
fn of(all: &[(u64, u32)], k: u64) -> Vec<u32> {
    all.iter().filter(|h| h.0 == k).map(|h| h.1).collect()
}

type Walls = (std::sync::Arc<Vec<u32>>, std::sync::Arc<Vec<u32>>);

/// The person's wallpaper for a screen of `w` x `h`, made aside: a large one takes a while.
fn walls(w: usize, h: usize) -> std::sync::mpsc::Receiver<Walls> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (wall, frost) = phai_display::wallpaper(w, h);
        let _ = tx.send((wall, frost.into()));
    });
    rx
}
