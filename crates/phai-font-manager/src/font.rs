//! Font: a font file looked at before it is installed, as Windows' font viewer (`phai-font-manager FILE`,
//! what ไฟล์ opens a `.ttf .otf .ttc .otc` in). Phai Studio made this file once; it is yours.
//! The form itself is in font_ui.rs, which Phai Studio writes from font.phf.
//!
//! The file is read once and checked by phai-font ([`phai_font::install::read_checked`]); its
//! name, whether it draws Thai and lines in its own face (given to the painter as a private face
//! under a name of its own, so an installed font of the same family is never drawn in its place);
//! ติดตั้งสำหรับฉัน puts it in the person's fonts folder at once, ติดตั้งให้ทุกคนในเครื่อง asks the
//! owner's password (phai-display, `font` on the session's phai-ask) and hears what became of it
//! (cancelled, installed, failed); with a phai-display that does not answer, it watches the
//! machine's folder until it is there (at most ten minutes, once a second).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::font_ui::{clicked, FontEvents, FORM};
use phai_font::install::{self, Checked, Refusal};
use phai_surface::{Control, Form, Live, Painter, Rect};
use phai_ui::drawn::{OwnerAnswer, OwnerAsked, Program};

/// How long ติดตั้งให้ทุกคน waits for the owner's password and the install, looking once a second.
pub(crate) const WAIT_ALL: Duration = Duration::from_secs(600);

pub struct Font {
    live: Live,
    pub path: PathBuf,
    /// The file's bytes and what it is, or why it is not installed.
    pub read: Result<(Vec<u8>, Checked), Refusal>,
    /// The name its face is drawn by (a private face of this program).
    face: String,
    /// Waiting for the owner's password (since when), and when the machine's folder was last looked at.
    waiting: Option<(Instant, Instant)>,
    /// The request to the owner, its answers read in each tick.
    asked: Option<OwnerAsked>,
    /// The person's fonts folder ([`install::person_folder`]; a test gives its own).
    pub person: Option<PathBuf>,
}

/// The lines shown in the font's own face: (size, words); Thai only when it draws Thai.
pub fn sample_lines(thai: bool) -> Vec<(f32, &'static str)> {
    let mut v = Vec::new();
    if thai {
        v.push((30.0, "สวัสดีครับ กขค ๑๒๓"));
        v.push((20.0, "ปู่ป้าน้ำใจ ฤๅษีเฒ่า ญาติผู้ใหญ่ ฎีกา ฐาน"));
    }
    v.push((if thai { 20.0 } else { 30.0 }, "The quick brown fox jumps over the lazy dog"));
    v.push((15.0, "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 0123456789"));
    v
}

/// Whether this program runs as root (the owner's install for everyone, phai-display ran it so).
pub fn is_root() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// The file's own name, for what people read.
pub fn file_words(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

impl Font {
    pub fn open(path: &Path) -> Font {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let read = install::read_checked(&path);
        let mut f = Font { live: Live { css: crate::font_ui::sheet(), ..Live::default() }, path, read, face: String::new(), waiting: None, asked: None, person: install::person_folder() };
        f.show();
        f
    }

    /// Its name, what it is and whether it is installed already, shown; its face given to the painter.
    fn show(&mut self) {
        let file = file_words(&self.path);
        match &self.read {
            Ok((data, c)) => {
                // a name of its own, so the file's face is drawn, not an installed one of the family
                self.face = format!("phai-font-manager {}", c.families[0]);
                phai_font::private::add(&self.face, data.clone());
                self.live.set_text("family", c.families.join(" · "));
                let mut about = vec![file, if c.thai { "มีภาษาไทย".into() } else { "ไม่มีภาษาไทย".into() }];
                if c.fonts > 1 {
                    about.push(format!("{} แบบในไฟล์เดียว", c.fonts));
                }
                self.live.set_text("about", about.join(" · "));
                let installed = phai_font::system::installed();
                if let Some(f) = c.families.iter().find(|f| phai_font::system::find(&installed, f).is_some()) {
                    self.live.set_text("status", format!("มีฟอนต์ {f} ในเครื่องแล้ว"));
                    self.done();
                } else {
                    self.live.set_text("status", "ยังไม่ได้ติดตั้ง");
                }
            }
            Err(r) => {
                self.live.set_text("family", "เปิดฟอนต์นี้ไม่ได้");
                self.live.set_text("about", file.clone());
                self.live.set_text("status", r.thai(&file));
                self.done();
            }
        }
    }

    /// What the owner's machine answered: cancelled (asked again if wanted), running, ended.
    pub fn heard(&mut self, a: OwnerAnswer) {
        match a {
            OwnerAnswer::No => {
                self.waiting = None;
                self.asked = None;
                self.live.set_text("status", "ยกเลิกแล้ว ยังไม่ได้ติดตั้งให้ทุกคน");
                self.live.off.remove("install_all");
            }
            OwnerAnswer::Yes => self.live.set_text("status", "กำลังติดตั้งให้ทุกคน…"),
            OwnerAnswer::Done(ok) => {
                self.waiting = None;
                self.asked = None;
                if ok && self.in_machine_folder() {
                    self.live.set_text("status", "ติดตั้งให้ทุกคนในเครื่องแล้ว ใช้ได้ทันที");
                    self.done();
                } else {
                    self.live.set_text("status", "ติดตั้งให้ทุกคนไม่สำเร็จ");
                    self.live.off.remove("install_all");
                }
            }
        }
    }

    /// Nothing more to install: both buttons greyed.
    fn done(&mut self) {
        for id in ["install_me", "install_all"] {
            self.live.off.insert(id.into());
        }
    }

    /// Whether a family of the file is in the machine's fonts folder now.
    fn in_machine_folder(&self) -> bool {
        let Ok((_, c)) = &self.read else { return false };
        install::files_in(Path::new(install::MACHINE)).iter().any(|(_, fam)| fam.iter().any(|f| c.families.iter().any(|g| g.eq_ignore_ascii_case(f))))
    }

    /// Installs into `dir` (the person's folder, or the machine's when running as root).
    fn install_into(&mut self, dir: &Path, words: &str) {
        let Ok((data, c)) = &self.read else { return };
        let file = file_words(&self.path);
        match install::install(data, c, dir, &phai_font::system::installed()) {
            Ok(_) => {
                self.live.set_text("status", words.to_string());
                self.done();
            }
            Err(r) => self.live.set_text("status", r.thai(&file)),
        }
    }
}

impl FontEvents for Font {
    fn install_me(&mut self, _sender: &Control) {
        if is_root() {
            return self.install_into(Path::new(install::MACHINE), "ติดตั้งให้ทุกคนในเครื่องแล้ว ใช้ได้ทันที");
        }
        match self.person.clone() {
            Some(dir) => self.install_into(&dir, "ติดตั้งแล้ว ใช้ได้ทันทีในโปรแกรมของคุณ"),
            None => self.live.set_text("status", "ไม่พบโฟลเดอร์ของคุณ (ไม่มี HOME)"),
        }
    }

    fn install_all(&mut self, _sender: &Control) {
        if is_root() {
            return self.install_into(Path::new(install::MACHINE), "ติดตั้งให้ทุกคนในเครื่องแล้ว ใช้ได้ทันที");
        }
        let path = self.path.to_string_lossy().into_owned();
        match phai_ui::drawn::ask_owner_answered(&["font", &path]) {
            Ok(a) => {
                self.live.set_text("status", "รอรหัสผ่านของเจ้าของเครื่อง…");
                let now = Instant::now();
                self.waiting = Some((now, now));
                self.asked = Some(a);
                // asked once: not again while the owner is asked
                self.live.off.insert("install_all".into());
            }
            Err(e) => self.live.set_text("status", format!("ขอสิทธิ์ไม่ได้: {e}")),
        }
    }
}

impl Program for Font {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::font_ui::OWN_SIZE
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

    /// While the owner's password is asked: the machine's folder looked at once a second.
    fn tick(&mut self) -> bool {
        let got = self.asked.as_mut().map(|a| a.answers()).unwrap_or_default();
        let heard = !got.is_empty();
        for a in got {
            self.heard(a);
        }
        if heard {
            return true;
        }
        let Some((since, looked)) = self.waiting else { return false };
        if looked.elapsed() < Duration::from_secs(1) {
            return false;
        }
        self.waiting = Some((since, Instant::now()));
        if self.in_machine_folder() {
            self.waiting = None;
            self.live.set_text("status", "ติดตั้งให้ทุกคนในเครื่องแล้ว ใช้ได้ทันที");
            self.done();
            return true;
        }
        if since.elapsed() > WAIT_ALL {
            self.waiting = None;
            self.asked = None;
            self.live.set_text("status", "ยังไม่ได้ติดตั้งให้ทุกคน (ไม่ได้ใส่รหัสผ่าน)");
            self.live.off.remove("install_all");
            return true;
        }
        false
    }

    /// The lines in the font's own face, in the card, each cut to fit.
    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        let Some(card) = FORM.rect(area, "sample") else { return };
        let Ok((_, c)) = &self.read else { return };
        // the words on the card in the person's look (the theme's own were white on a light one)
        let t = phai_surface::look::theme(self.live.theme);
        let (x, room) = (card.x + 20, (card.w - 40) as f32);
        let mut y = card.y + 16;
        for (size, words) in sample_lines(c.thai) {
            y += (size * 1.5) as i32;
            if y > card.bottom() - 8 {
                break;
            }
            let s = phai_surface::fit_face(p, &self.face, words, size, false, room);
            p.text_face(&self.face, &s, size, x, y, t.text, false);
        }
        // the same words at a few sizes, on one line
        y += 44;
        if y <= card.bottom() - 8 {
            let mut sx = x;
            for size in [12.0, 18.0, 24.0, 36.0] {
                let w = p.text_face(&self.face, if c.thai { "ไผ่ Aa" } else { "Aa" }, size, sx, y, t.dim, false);
                sx += w as i32 + 18;
                if sx > card.right() - 20 {
                    break;
                }
            }
        }
    }
}
