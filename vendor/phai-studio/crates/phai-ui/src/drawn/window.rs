//! A window on Phai Desktop that a program drives itself: it opens it, draws into its canvas, shows
//! it, and asks what happened, in its own loop. [`super::run`] drives a Studio form the other way
//! (its loop calls the program); a program with a loop of its own cannot use that. สะพานไผ่'s user32
//! is one: a Windows program's GetMessageW is its loop (phai-saphan ว4.1, 2026-12-14).
//!
//! Lifted from `run_unix` (the registry, the globals bound, the xdg toplevel with Phai's frame, the
//! two wl_shm buffers, configure and its ack, the seat's pointer and keyboard); what a form needs
//! and this does not (the springs, the scale, the clipboard, the look followed) is left there.
//!
//! What if:
//! - the compositor is gone: [`Window::wait`] says [`Happen::Gone`] once, after that nothing;
//! - the window is resized before it is shown, or to 0 × 0 (the compositor lets the program choose):
//!   the size asked at [`Window::open`] is kept, never less than 1 × 1;
//! - both buffers are still the compositor's when the program shows again: drawn when one is let
//!   go (the frame is owed, never dropped, never drawn into a buffer being read);
//! - a resize while a buffer is held: the old buffers are destroyed and new ones made at the new size.

use super::wl::{Event, Wl};
use phai_display::canvas::Canvas;
use phai_wayland::Arg;
use std::io;
use std::os::unix::fs::FileExt;
use std::os::unix::io::AsRawFd;
use std::time::Duration;

/// What happened to the window since the program last asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Happen {
    /// Its size now (units = pixels here; the canvas is made again at it).
    Size(i32, i32),
    /// The frame's close button.
    Close,
    /// The pointer is at (x, y) in the window.
    Pointer(i32, i32),
    /// The pointer left the window.
    Leave,
    /// A mouse button (Linux's evdev code: 0x110 left, 0x111 right, 0x112 middle) went down or up.
    Button(u32, bool),
    /// A key (evdev code) went down (or repeats) or up.
    Key(u32, bool),
    /// The window has the keyboard (true) or lost it.
    Focus(bool),
    /// The keyboard's layout group, as the compositor says it (wl_keyboard.modifiers): on Phai
    /// Desktop 0 English, 1 Thai (Grave switches).
    Group(u32),
    /// The compositor is gone.
    Gone,
}

struct Buffers {
    file: std::fs::File,
    pool: u32,
    size: usize,
    ids: [u32; 2],
    busy: [bool; 2],
}

/// The window. `canvas` is what [`Window::show`] shows.
pub struct Window {
    wl: Wl,
    shm: u32,
    wm: u32,
    surface: u32,
    xdg: u32,
    top: u32,
    bufs: Option<Buffers>,
    configured: bool,
    owed: bool,
    gone: bool,
    pointer: u32,
    keyboard: u32,
    group: Option<u32>,
    pub w: i32,
    pub h: i32,
    pub canvas: Canvas,
}

impl Window {
    /// Opens a window `w` × `h` with Phai's frame (its title, its three buttons) around it.
    pub fn open(title: &str, app_id: &str, w: i32, h: i32) -> io::Result<Window> {
        let mut wl = Wl::connect()?;
        let reg = wl.new_id("wl_registry");
        wl.call(1, "get_registry", vec![Arg::NewId(reg)], &[])?;
        let done = wl.new_id("wl_callback");
        wl.call(1, "sync", vec![Arg::NewId(done)], &[])?;
        let mut globals: Vec<(u32, String, u32)> = Vec::new();
        wl.stream.set_read_timeout(Some(Duration::from_millis(200)))?;
        let mut tries = 0;
        'wait: loop {
            let Some(evs) = wl.read()? else { return Err(io::Error::other("the compositor closed the connection")) };
            for e in evs {
                match (e.interface, e.name) {
                    ("wl_registry", "global") => globals.push((e.uint(0), e.string(1).to_string(), e.uint(2))),
                    ("wl_callback", "done") if e.object == done => break 'wait,
                    _ => {}
                }
            }
            tries += 1;
            if tries > 50 {
                return Err(io::Error::other("the compositor did not answer"));
            }
        }
        let bind = |wl: &mut Wl, name: &str, want: u32| -> io::Result<u32> {
            let (n, _, v) = globals.iter().find(|g| g.1 == name).cloned().ok_or_else(|| io::Error::other(format!("the compositor has no {name}")))?;
            let id = wl.new_id(name);
            wl.call(reg, "bind", vec![Arg::Uint(n), Arg::String(Some(name.into())), Arg::Uint(v.min(want)), Arg::NewId(id)], &[])?;
            Ok(id)
        };
        let compositor = bind(&mut wl, "wl_compositor", 4)?;
        let shm = bind(&mut wl, "wl_shm", 1)?;
        let wm = bind(&mut wl, "xdg_wm_base", 2)?;
        let _seat = bind(&mut wl, "wl_seat", 5).ok();
        let surface = wl.new_id("wl_surface");
        wl.call(compositor, "create_surface", vec![Arg::NewId(surface)], &[])?;
        let xdg = wl.new_id("xdg_surface");
        wl.call(wm, "get_xdg_surface", vec![Arg::NewId(xdg), Arg::Object(surface)], &[])?;
        let top = wl.new_id("xdg_toplevel");
        wl.call(xdg, "get_toplevel", vec![Arg::NewId(top)], &[])?;
        wl.call(top, "set_title", vec![Arg::String(Some(title.into()))], &[])?;
        wl.call(top, "set_app_id", vec![Arg::String(Some(app_id.into()))], &[])?;
        // Phai Desktop draws the frame (title, minimize, maximize, close), as for every window
        if let Ok(deco) = bind(&mut wl, "zxdg_decoration_manager_v1", 1) {
            let td = wl.new_id("zxdg_toplevel_decoration_v1");
            wl.call(deco, "get_toplevel_decoration", vec![Arg::NewId(td), Arg::Object(top)], &[])?;
            wl.call(td, "set_mode", vec![Arg::Uint(2)], &[])?;
        }
        wl.call(surface, "commit", vec![], &[])?;
        let (w, h) = (w.max(1), h.max(1));
        Ok(Window { wl, shm, wm, surface, xdg, top, bufs: None, configured: false, owed: false, gone: false, pointer: 0, keyboard: 0, group: None, w, h, canvas: Canvas::new(w as usize, h as usize) })
    }

    pub fn set_title(&mut self, title: &str) -> io::Result<()> {
        self.wl.call(self.top, "set_title", vec![Arg::String(Some(title.into()))], &[])
    }

    /// Waits at most `wait` for the compositor, then says what happened (nothing: the time ran out).
    /// A frame owed by [`Window::show`] is drawn here as soon as it can be.
    pub fn wait(&mut self, wait: Duration) -> io::Result<Vec<Happen>> {
        if self.gone {
            return Ok(vec![]);
        }
        self.wl.stream.set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
        let mut out = Vec::new();
        let Some(evs) = self.wl.read()? else {
            self.gone = true;
            return Ok(vec![Happen::Gone]);
        };
        for e in &evs {
            self.event(e, &mut out)?;
        }
        if self.owed {
            self.draw()?;
        }
        Ok(out)
    }

    fn event(&mut self, e: &Event, out: &mut Vec<Happen>) -> io::Result<()> {
        match (e.interface, e.name) {
            ("xdg_wm_base", "ping") => self.wl.call(self.wm, "pong", vec![Arg::Uint(e.uint(0))], &[])?,
            ("xdg_toplevel", "close") => out.push(Happen::Close),
            ("xdg_toplevel", "configure") => {
                let (cw, ch) = (e.int(0), e.int(1));
                if cw > 0 && ch > 0 && (cw, ch) != (self.w, self.h) {
                    (self.w, self.h) = (cw, ch);
                    self.canvas = Canvas::new(cw as usize, ch as usize);
                    self.drop_buffers()?;
                    out.push(Happen::Size(cw, ch));
                }
            }
            ("xdg_surface", "configure") => {
                self.wl.call(self.xdg, "ack_configure", vec![Arg::Uint(e.uint(0))], &[])?;
                self.configured = true;
            }
            ("wl_buffer", "release") => {
                if let Some(b) = self.bufs.as_mut() {
                    if let Some(k) = b.ids.iter().position(|id| *id == e.object) {
                        b.busy[k] = false;
                    }
                }
            }
            ("wl_seat", "capabilities") => {
                let caps = e.uint(0);
                if caps & 1 != 0 && self.pointer == 0 {
                    self.pointer = self.wl.new_id("wl_pointer");
                    self.wl.call(e.object, "get_pointer", vec![Arg::NewId(self.pointer)], &[])?;
                }
                if caps & 2 != 0 && self.keyboard == 0 {
                    self.keyboard = self.wl.new_id("wl_keyboard");
                    self.wl.call(e.object, "get_keyboard", vec![Arg::NewId(self.keyboard)], &[])?;
                }
            }
            ("wl_pointer", "enter") => out.push(Happen::Pointer(e.fixed(2) as i32, e.fixed(3) as i32)),
            ("wl_pointer", "motion") => out.push(Happen::Pointer(e.fixed(1) as i32, e.fixed(2) as i32)),
            ("wl_pointer", "leave") => out.push(Happen::Leave),
            ("wl_pointer", "button") => out.push(Happen::Button(e.uint(2), e.uint(3) == 1)),
            ("wl_keyboard", "key") => out.push(Happen::Key(e.uint(2), e.uint(3) != 0)),
            ("wl_keyboard", "enter") => out.push(Happen::Focus(true)),
            ("wl_keyboard", "leave") => out.push(Happen::Focus(false)),
            ("wl_keyboard", "modifiers") => {
                let g = e.uint(4);
                if Some(g) != self.group {
                    self.group = Some(g);
                    out.push(Happen::Group(g));
                }
            }
            ("wl_keyboard", "keymap") => {
                // the keymap's descriptor is not kept: keys are given as evdev codes
            }
            ("wl_display", "delete_id") => self.wl.forget(e.uint(0)),
            _ => {}
        }
        Ok(())
    }

    fn drop_buffers(&mut self) -> io::Result<()> {
        if let Some(b) = self.bufs.take() {
            for id in b.ids {
                self.wl.call(id, "destroy", vec![], &[])?;
            }
            self.wl.call(b.pool, "destroy", vec![], &[])?;
        }
        Ok(())
    }

    fn buffers(&mut self) -> io::Result<()> {
        if self.bufs.is_some() {
            return Ok(());
        }
        let (w, h) = (self.canvas.w as i32, self.canvas.h as i32);
        let size = (w * h * 4) as usize * 2;
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let path = dir.join(format!("phai-window-{}-{}x{}", std::process::id(), w, h));
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
        file.set_len(size as u64)?;
        let _ = std::fs::remove_file(&path);
        let pool = self.wl.new_id("wl_shm_pool");
        self.wl.call(self.shm, "create_pool", vec![Arg::NewId(pool), Arg::Fd, Arg::Int(size as i32)], &[file.as_raw_fd()])?;
        let mut ids = [0; 2];
        for (k, id) in ids.iter_mut().enumerate() {
            *id = self.wl.new_id("wl_buffer");
            // ARGB8888, as phai-display's canvas keeps its pixels
            self.wl.call(pool, "create_buffer", vec![Arg::NewId(*id), Arg::Int((k * size / 2) as i32), Arg::Int(w), Arg::Int(h), Arg::Int(w * 4), Arg::Uint(0)], &[])?;
        }
        self.bufs = Some(Buffers { file, pool, size, ids, busy: [false; 2] });
        Ok(())
    }

    /// Shows the canvas: now if the window is configured and a buffer is free, else as soon as
    /// [`Window::wait`] sees it can be.
    pub fn show(&mut self) -> io::Result<()> {
        self.owed = true;
        self.draw()
    }

    fn draw(&mut self) -> io::Result<()> {
        if !self.configured || self.gone {
            return Ok(());
        }
        self.buffers()?;
        let Some(b) = self.bufs.as_mut() else { return Ok(()) };
        let Some(k) = (0..2).find(|k| !b.busy[*k]) else { return Ok(()) };
        // every pixel opaque: a Windows window paints its whole client area
        let bytes: Vec<u8> = self.canvas.px.iter().flat_map(|p| (p | 0xFF00_0000).to_le_bytes()).collect();
        b.file.write_all_at(&bytes, (k * b.size / 2) as u64)?;
        b.busy[k] = true;
        let id = b.ids[k];
        self.wl.call(self.surface, "attach", vec![Arg::Object(id), Arg::Int(0), Arg::Int(0)], &[])?;
        self.wl.call(self.surface, "damage_buffer", vec![Arg::Int(0), Arg::Int(0), Arg::Int(self.canvas.w as i32), Arg::Int(self.canvas.h as i32)], &[])?;
        self.wl.call(self.surface, "commit", vec![], &[])?;
        self.owed = false;
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.drop_buffers();
        let _ = self.wl.call(self.top, "destroy", vec![], &[]);
        let _ = self.wl.call(self.xdg, "destroy", vec![], &[]);
        let _ = self.wl.call(self.surface, "destroy", vec![], &[]);
    }
}
