//! A text box's undo and redo (Ctrl+Z, Ctrl+Y, the right-click menu's เลิกทำ / ทำซ้ำ), one
//! [`History`] a box in [`crate::Live::edit_history`]. What the person did is kept as the words and
//! the caret before it; letters typed one after another are one step (as Windows' and Chrome's
//! boxes keep them), until a space, a pause of a second, a caret moved, or another kind of change;
//! a paste, a cut, Enter are a step each. When the program changes the words itself (an address
//! box shown a new page's address) what was kept no longer fits them and is let go, so an undo
//! never brings back words over the program's. Bounded: 100 steps and 4 MB of words a box, the
//! oldest let go first.

use crate::edit::Edit;
use std::time::{Duration, Instant};

/// Steps kept a box at most.
pub const STEPS: usize = 100;
/// Bytes of words kept a box at most (a long text area's steps are let go sooner).
pub const BYTES: usize = 4 << 20;
/// A pause this long ends a run of letters typed.
pub const PAUSE: Duration = Duration::from_secs(1);

/// What a key did to the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// A letter typed (`true`: a space or a line's end, which ends the run of letters before it).
    Typing(bool),
    /// Backspace or Delete with nothing chosen: a run of them is one step, as typing.
    Deleting,
    /// Anything else (a paste, a cut, words chosen and replaced): a step of its own.
    Other,
    /// The caret moved or words were chosen, nothing changed: ends a run.
    Moved,
}

/// The words and where the caret was.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    text: String,
    caret: usize,
    anchor: Option<usize>,
}

impl Step {
    fn of(e: &Edit) -> Step {
        Step { text: e.text.clone(), caret: e.caret, anchor: e.anchor }
    }
}

/// One box's steps back and forward.
#[derive(Debug, Clone, Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The words as the last change it saw left them: other words mean the program changed them.
    after: Option<String>,
    /// The run going on (letters or deletes) and when it last grew.
    run: Option<(Change, Instant)>,
}

impl History {
    /// What a key did: `before` the box as it was, `after` as it is now.
    pub fn record(&mut self, before: &Edit, after: &Edit, change: Change, now: Instant) {
        self.forget_if_changed(&before.text);
        if before.text == after.text {
            self.run = None;
            return;
        }
        let joins = match (self.run, change) {
            (Some((Change::Typing(_), at)), Change::Typing(false)) | (Some((Change::Deleting, at)), Change::Deleting) => now.duration_since(at) < PAUSE && !self.undo.is_empty(),
            _ => false,
        };
        if !joins {
            self.undo.push(Step::of(before));
        }
        self.redo.clear();
        self.after = Some(after.text.clone());
        self.run = match change {
            Change::Typing(_) | Change::Deleting => Some((change, now)),
            _ => None,
        };
        self.trim();
    }

    /// Whether there is a step back for the box as it is now.
    pub fn can_undo(&self, e: &Edit) -> bool {
        self.fits(&e.text) && !self.undo.is_empty()
    }

    /// Whether there is a step forward for the box as it is now.
    pub fn can_redo(&self, e: &Edit) -> bool {
        self.fits(&e.text) && !self.redo.is_empty()
    }

    /// One step back: true when the box changed.
    pub fn undo(&mut self, e: &mut Edit) -> bool {
        self.forget_if_changed(&e.text);
        let Some(s) = self.undo.pop() else { return false };
        self.redo.push(Step::of(e));
        self.put(e, s);
        true
    }

    /// One step forward again: true when the box changed.
    pub fn redo(&mut self, e: &mut Edit) -> bool {
        self.forget_if_changed(&e.text);
        let Some(s) = self.redo.pop() else { return false };
        self.undo.push(Step::of(e));
        self.put(e, s);
        self.trim();
        true
    }

    fn put(&mut self, e: &mut Edit, s: Step) {
        // the caret and the choice as they were, kept on the words (a step's words are whole)
        let len = s.text.len();
        e.text = s.text;
        e.caret = s.caret.min(len);
        e.anchor = s.anchor.map(|a| a.min(len));
        e.marks.clear();
        e.scrolled = false;
        self.after = Some(e.text.clone());
        self.run = None;
    }

    fn fits(&self, text: &str) -> bool {
        self.after.as_deref().is_none_or(|a| a == text)
    }

    /// The words were changed by someone else (the program): what was kept is let go.
    fn forget_if_changed(&mut self, text: &str) {
        if !self.fits(text) {
            *self = History::default();
        }
    }

    fn trim(&mut self) {
        let size = |v: &[Step]| v.iter().map(|s| s.text.len()).sum::<usize>();
        while self.undo.len() > STEPS || (self.undo.len() > 1 && size(&self.undo) + size(&self.redo) > BYTES) {
            self.undo.remove(0);
        }
        while self.redo.len() > STEPS || (!self.redo.is_empty() && size(&self.undo) + size(&self.redo) > BYTES) {
            self.redo.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(h: &mut History, e: &mut Edit, s: &str, now: Instant) {
        for c in s.chars() {
            let before = e.clone();
            e.text.insert(e.caret, c);
            e.caret += c.len_utf8();
            h.record(&before, e, Change::Typing(c == ' '), now);
        }
    }

    #[test]
    fn letters_typed_are_one_step_until_a_space_or_a_pause() {
        let t = Instant::now();
        let (mut h, mut e) = (History::default(), Edit::default());
        typed(&mut h, &mut e, "ไผ่", t);
        typed(&mut h, &mut e, " browser", t);
        assert_eq!(e.text, "ไผ่ browser");
        assert!(h.undo(&mut e) && e.text == "ไผ่", "the word after the space: {:?}", e.text);
        assert!(h.undo(&mut e) && e.text.is_empty());
        assert!(!h.undo(&mut e) && !h.can_undo(&e));
        assert!(h.redo(&mut e) && e.text == "ไผ่" && e.caret == "ไผ่".len());
        assert!(h.redo(&mut e) && e.text == "ไผ่ browser");
        assert!(!h.can_redo(&e));
        // a pause of a second starts a new step
        let (mut h, mut e) = (History::default(), Edit::default());
        typed(&mut h, &mut e, "ab", t);
        typed(&mut h, &mut e, "cd", t + PAUSE);
        assert!(h.undo(&mut e) && e.text == "ab");
    }

    #[test]
    fn a_caret_moved_or_another_change_ends_the_run_and_a_new_change_ends_redo() {
        let t = Instant::now();
        let (mut h, mut e) = (History::default(), Edit::default());
        typed(&mut h, &mut e, "abc", t);
        let before = e.clone();
        e.caret = 1;
        h.record(&before, &e, Change::Moved, t);
        typed(&mut h, &mut e, "X", t);
        assert_eq!(e.text, "aXbc");
        // a paste of many letters: one step
        let before = e.clone();
        e.text.push_str(&"ก".repeat(5000));
        h.record(&before, &e, Change::Other, t);
        assert!(h.undo(&mut e) && e.text == "aXbc");
        assert!(h.undo(&mut e) && e.text == "abc" && e.caret == 1, "the caret as it was before X");
        typed(&mut h, &mut e, "Z", t);
        assert!(!h.can_redo(&e), "a new change lets the steps forward go");
    }

    #[test]
    fn words_changed_by_the_program_let_the_steps_go() {
        let t = Instant::now();
        let (mut h, mut e) = (History::default(), Edit::default());
        typed(&mut h, &mut e, "exa", t);
        e = Edit::new("https://example.com/");
        assert!(!h.can_undo(&e), "never back over the program's words");
        assert!(!h.undo(&mut e) && e.text == "https://example.com/");
        typed(&mut h, &mut e, "x", t);
        assert!(h.undo(&mut e) && e.text == "https://example.com/");
    }

    #[test]
    fn steps_and_bytes_are_bounded() {
        let t = Instant::now();
        let (mut h, mut e) = (History::default(), Edit::default());
        for i in 0..1000 {
            let before = e.clone();
            e.text.push_str(if i % 2 == 0 { "a " } else { "b " });
            h.record(&before, &e, Change::Other, t);
        }
        assert_eq!(h.undo.len(), STEPS);
        // a long text area: a megabyte a step, at most 4 MB kept
        let (mut h, mut e) = (History::default(), Edit::new("x".repeat(1 << 20)));
        for _ in 0..20 {
            let before = e.clone();
            e.text.push('y');
            h.record(&before, &e, Change::Other, t);
        }
        assert!(h.undo.iter().map(|s| s.text.len()).sum::<usize>() <= BYTES);
        assert!(h.undo(&mut e));
    }
}
