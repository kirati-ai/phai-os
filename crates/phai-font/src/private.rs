//! Fonts a program gives for itself, not installed on the machine (as Windows' private fonts,
//! `AddFontMemResourceEx`): the fonts a document carries inside it (a DOCX's embedded fonts) and the
//! fonts a program brings with it (ใบไผ่ brings Sarabun, so a new document is drawn in it on a
//! machine that has not installed it). Lifted for Phai Office (ใบไผ่, 2026-12-08).
//!
//! A face is given by the family a document names it by (not the font's own name: a document may
//! call a face anything) and its bytes; its weight and slant are read from the font. It is then
//! found as an installed face is ([`faces`] with [`crate::system::find_face`]), its bytes taken
//! from here ([`data`]) by its made-up path `private:N`.
//!
//! What-ifs: the same face given again (by every document opened that carries it, or a document
//! carrying another version of a font the program brought: the first given is kept, so what is drawn
//! does not change under a document already open; the faces are the program's, not one document's), thousands of documents opened in a long session (at most
//! [`MAX_FACES`] faces and [`MAX_BYTES`] kept: the oldest let go first), bytes that are no font
//! (refused), a collection (only its first font), several threads (one lock; readers get an `Arc`,
//! never a copy held under the lock). [`generation`] counts every change, so a cache of faces not
//! found can be let go when something new is given.

use crate::system::FaceName;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// At most this many private faces are kept, and this many bytes of them.
pub const MAX_FACES: usize = 512;
pub const MAX_BYTES: usize = 256 << 20;

struct Kept {
    face: FaceName,
    data: Arc<Vec<u8>>,
}

static FACES: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
static GENERATION: AtomicU64 = AtomicU64::new(0);

const PREFIX: &str = "private:";

/// Gives a face of family `family` (as documents name it) in `data`: kept for [`faces`] to list.
/// Its weight and slant are the font's own. `None` when `data` is no font or the family is empty.
pub fn add(family: &str, data: Vec<u8>) -> Option<FaceName> {
    let family = family.trim();
    if family.is_empty() || data.len() > MAX_BYTES {
        return None;
    }
    let font = crate::Font::parse(data).ok()?;
    let (weight, italic) = (font.weight(), font.italic());
    let legacy = font.name(1).filter(|n| !n.eq_ignore_ascii_case(family));
    let data = Arc::new(font.data().to_vec());
    let mut kept = FACES.lock().unwrap_or_else(|e| e.into_inner());
    // the same family, weight and slant given again: the first kept
    if let Some(k) = kept.iter().find(|k| k.face.family.eq_ignore_ascii_case(family) && k.face.weight == weight && k.face.italic == italic) {
        return Some(k.face.clone());
    }
    let path = PathBuf::from(format!("{PREFIX}{}", NEXT.fetch_add(1, Ordering::SeqCst)));
    let face = FaceName { family: family.to_string(), legacy, path, index: 0, weight, italic };
    kept.push(Kept { face: face.clone(), data });
    // the oldest let go while there are too many or too many bytes
    while kept.len() > MAX_FACES || kept.iter().map(|k| k.data.len()).sum::<usize>() > MAX_BYTES {
        kept.remove(0);
    }
    GENERATION.fetch_add(1, Ordering::SeqCst);
    Some(face)
}

/// Every private face, in the order given (for [`crate::system::find_face`]).
pub fn faces() -> Vec<FaceName> {
    FACES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|k| k.face.clone()).collect()
}

/// The bytes of the private face at this made-up path; `None` for any other path (a file).
pub fn data(path: &Path) -> Option<Arc<Vec<u8>>> {
    let p = path.to_str()?;
    if !p.starts_with(PREFIX) {
        return None;
    }
    FACES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|k| k.face.path == path).map(|k| k.data.clone())
}

/// True for a made-up path of a private face (whether or not it is still kept).
pub fn is_private(path: &Path) -> bool {
    path.to_str().is_some_and(|p| p.starts_with(PREFIX))
}

/// Counts every change to the private faces.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_face_is_found_by_the_name_it_was_given() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai/sarabun");
        let Ok(regular) = std::fs::read(dir.join("Sarabun-Regular.ttf")) else { return eprintln!("skipped: no Sarabun here") };
        let bold = std::fs::read(dir.join("Sarabun-Bold.ttf")).unwrap();
        let before = generation();
        let r = add("Phai Test Sarabun", regular.clone()).unwrap();
        let b = add("phai test sarabun", bold.clone()).unwrap();
        assert!(generation() > before);
        assert_eq!((r.weight, r.italic, b.weight), (400, false, 700));
        assert!(is_private(&r.path) && !is_private(Path::new("C:/Windows/Fonts/arial.ttf")));
        assert_eq!(r.legacy.as_deref(), Some("Sarabun"), "its own name kept beside the one given");
        let all = faces();
        let found = crate::system::find_face(&all, "Phai Test Sarabun", true, false).unwrap();
        assert_eq!(found.path, b.path);
        assert_eq!(*data(&found.path).unwrap(), bold);
        assert_eq!(*data(&r.path).unwrap(), regular);
        assert!(data(Path::new("private:999999999")).is_none() && data(Path::new("no-such.ttf")).is_none());
        // given again, or another font given as the same face: the first kept, nothing changed
        let g = generation();
        assert_eq!(add("Phai Test Sarabun", regular.clone()).unwrap().path, r.path);
        let other = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/NotoSansThai-Regular.ttf")).unwrap();
        assert_eq!(add("Phai Test Sarabun", other).unwrap().path, r.path);
        assert_eq!(*data(&r.path).unwrap(), regular);
        assert_eq!(generation(), g);
        assert_eq!(faces().iter().filter(|f| f.family.eq_ignore_ascii_case("phai test sarabun")).count(), 2);
        // no font, no name
        assert!(add("Phai Test Broken", b"not a font".to_vec()).is_none());
        assert!(add("  ", bold).is_none());
    }
}
