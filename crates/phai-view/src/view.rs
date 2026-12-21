//! View: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in view_ui.rs, which Phai Studio writes from view.phf.
//!
//! The pictures of one folder, one at a time, fitted to the window (never enlarged past their own
//! size); ก่อนหน้า / ถัดไป (or the arrow keys) go through the folder, หมุน turns a quarter.

use std::path::{Path, PathBuf};

use crate::view_ui::{clicked, ViewEvents, FORM};
use phai_ui::drawn::{Key, Program};
use phai_image::Image;
use phai_surface::{Control, Form, Live, Painter, Rect};

pub struct View {
    live: Live,
    pub files: Vec<PathBuf>,
    pub at: usize,
    /// The picture shown, as read (turned as asked), or why it could not be read.
    picture: Option<Result<Image, String>>,
    /// The picture fitted to the size it was last drawn at.
    fitted: Option<(i32, i32, Image)>,
}

/// The pictures in `dir`, by name.
pub fn pictures_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && p.file_name().is_some_and(|n| phai_image::is_picture(&n.to_string_lossy()))).collect();
    v.sort();
    v
}

/// The size `w` x `h` fits in `bw` x `bh` at, keeping its shape, never larger than itself.
pub fn fit(w: usize, h: usize, bw: i32, bh: i32) -> (i32, i32) {
    if w == 0 || h == 0 || bw <= 0 || bh <= 0 {
        return (0, 0);
    }
    let k = (bw as f32 / w as f32).min(bh as f32 / h as f32).min(1.0);
    (((w as f32 * k).round() as i32).max(1), ((h as f32 * k).round() as i32).max(1))
}

impl View {
    /// `path`: a picture (its folder's pictures, starting at it) or a folder.
    pub fn open(path: &Path) -> View {
        let (dir, file) = if path.is_dir() { (path.to_path_buf(), None) } else { (path.parent().map(Path::to_path_buf).unwrap_or_default(), Some(path.to_path_buf())) };
        let mut files = pictures_in(&dir);
        if let Some(f) = &file {
            if !files.contains(f) {
                files.insert(0, f.clone());
            }
        }
        let at = file.and_then(|f| files.iter().position(|p| *p == f)).unwrap_or(0);
        let mut v = View { live: Live { css: crate::view_ui::sheet(), ..Live::default() }, files, at, picture: None, fitted: None };
        v.load();
        v
    }

    fn load(&mut self) {
        self.fitted = None;
        self.picture = self.files.get(self.at).map(|f| std::fs::read(f).map_err(|e| e.to_string()).and_then(|b| phai_image::decode(&b).map_err(|e| e.to_string())));
        let status = match (self.files.get(self.at), &self.picture) {
            (Some(f), Some(Ok(img))) => format!("{} · {} x {} · {} จาก {}", f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), img.width, img.height, self.at + 1, self.files.len()),
            (Some(f), _) => format!("{} · เปิดไม่ได้", f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            (None, _) => String::new(),
        };
        self.live.set_text("status", status);
        let many = self.files.len() > 1;
        for id in ["previous", "next"] {
            if many {
                self.live.hidden.remove(id);
            } else {
                self.live.hidden.insert(id.to_string());
            }
        }
    }

    fn step(&mut self, by: isize) {
        if !self.files.is_empty() {
            self.at = (self.at as isize + by).rem_euclid(self.files.len() as isize) as usize;
            self.load();
        }
    }
}

impl ViewEvents for View {
    fn previous(&mut self, _sender: &Control) {
        self.step(-1);
    }

    fn next(&mut self, _sender: &Control) {
        self.step(1);
    }

    fn turn(&mut self, _sender: &Control) {
        if let Some(Ok(img)) = &self.picture {
            self.picture = Some(Ok(phai_image::rotate(img)));
            self.fitted = None;
        }
    }
}

impl Program for View {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }

    fn key(&mut self, k: Key) {
        match k {
            Key::Left | Key::Up => self.step(-1),
            Key::Right | Key::Down | Key::Char(' ') => self.step(1),
            Key::Char('r') | Key::Char('R') | Key::Char('พ') => {
                if let Some(c) = FORM.get("turn") {
                    self.turn(c);
                }
            }
            _ => {}
        }
    }

    /// The picture in the middle of its area, fitted; a word when there is none.
    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        let Some(box_) = FORM.rect(area, "picture") else { return };
        let inner = Rect::new(box_.x + 16, box_.y + 16, box_.w - 32, box_.h - 24);
        // the person's look: light or dark
        let dim = phai_surface::look::theme(self.live.theme).dim;
        match &self.picture {
            Some(Ok(img)) => {
                let (w, h) = fit(img.width, img.height, inner.w, inner.h);
                if self.fitted.as_ref().is_none_or(|f| (f.0, f.1) != (w, h)) {
                    self.fitted = Some((w, h, phai_image::resize(img, w as usize, h as usize)));
                }
                if let Some((w, h, small)) = &self.fitted {
                    let dest = Rect::new(inner.x + (inner.w - w) / 2, inner.y + (inner.h - h) / 2, *w, *h);
                    p.image(&small.rgba, small.width, small.height, dest);
                }
            }
            Some(Err(e)) => {
                p.text(&format!("เปิดรูปนี้ไม่ได้: {e}"), 15.0, inner.x + 8, inner.y + inner.h / 2, dim, false);
            }
            None => {
                p.text("ไม่มีรูปในโฟลเดอร์นี้", 15.0, inner.x + 8, inner.y + inner.h / 2, dim, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fit_and_go_round() {
        assert_eq!(fit(4000, 3000, 800, 500), (667, 500), "a photo fitted by its height");
        assert_eq!(fit(100, 50, 800, 500), (100, 50), "a small picture is not enlarged");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/phai-studio/crates/phai-image/tests/data");
        let mut v = View::open(&data.join("q90_420.jpg"));
        assert!(v.files.len() >= 8, "the folder's pictures");
        assert_eq!(v.files[v.at].file_name().unwrap(), "q90_420.jpg");
        assert!(v.live().text["status"].starts_with("q90_420.jpg · 37 x 29 · "), "{}", v.live().text["status"]);
        v.turn(FORM.get("turn").unwrap());
        assert!(matches!(&v.picture, Some(Ok(i)) if (i.width, i.height) == (29, 37)), "turned a quarter");
        let first = v.at;
        v.key(Key::Right);
        v.key(Key::Left);
        assert_eq!(v.at, first);
        v.at = 0;
        v.key(Key::Left);
        assert_eq!(v.at, v.files.len() - 1, "back from the first is the last");
    }
}
