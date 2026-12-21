//! A text area drawn and driven by a library of its own (phai_surface's [`Own`]: phai-editor's code
//! editor) in place of the plain one a form's `textarea` is: the same control, the same `TextBox` calls
//! (`text`, `set_text`, `select`, `paste_text`: they reach the library), the same place in Tab's order.
//! The library's own calls (a language's colours, its words to offer) reach it through [`with`].

use phai_surface::own::{Own, Owned};

use crate::os::form::{ctl_of, with_live};
use crate::os::win::HWND;

/// Text area `h` drawn and driven by `o` from now (its words what `o` has): false when `h` is no text area.
pub fn attach(h: HWND, o: Box<dyn Own>) -> bool {
    attach_owned(h, Owned::new(o))
}

/// Whether text area `h` is drawn by a library of its own.
pub fn is_owned(h: HWND) -> bool {
    let Some((_, id)) = ctl_of(h) else { return false };
    with_live(|l| l.owned.contains_key(&id))
}

/// `f` with the library's control of text area `h` (None: it has none).
pub fn with<R>(h: HWND, f: impl FnOnce(&mut dyn Own) -> R) -> Option<R> {
    let (_, id) = ctl_of(h)?;
    let o = with_live(|l| l.owned.get(&id).cloned())?;
    let mut g = o.lock();
    Some(f(&mut **g))
}

/// The library's control of text area `h` as a handle to keep: an IDE's document shown again later in the same
/// text area takes it back by [`attach_owned`], its words, caret, scroll and undo as they were (None: `h` has none).
pub fn owned(h: HWND) -> Option<Owned> {
    let (_, id) = ctl_of(h)?;
    with_live(|l| l.owned.get(&id).cloned())
}

/// Text area `h` drawn and driven by `o`, a control kept from before ([`owned`]): the same control again, nothing
/// of it made anew. False when `h` is no text area.
pub fn attach_owned(h: HWND, o: Owned) -> bool {
    let Some((kind, id)) = ctl_of(h) else { return false };
    if !matches!(kind.as_str(), "textarea" | "edit" | "richtext") {
        return false;
    }
    with_live(|l| {
        l.edits.remove(&id);
        l.edit_history.remove(&id);
        l.owned.insert(id, o);
    });
    true
}
