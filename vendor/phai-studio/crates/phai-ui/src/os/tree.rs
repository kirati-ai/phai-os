//! WinForms' TreeView on Linux: `phai_ui::ctl::TreeView`, the same type, `Node`s and methods as on Windows
//! and on a web page, drawn by phai-surface's list in its details view with no columns (no header): each
//! node a row indented by its depth, its ▸ or ▾ when it holds others (a click there, or a double-click on
//! it, opens or closes it), one chosen at a time (AfterSelect: the tree's `change`, its `on_select`).
//!
//! What if: nodes added one by one by the thousand make the rows once, when the window next takes what it
//! shows (never once a node); a tree hundreds deep is walked without recursion and drawn indented as far as
//! its words leave room; a node taken away takes every node under it, its handle never given to another
//! until the tree is emptied; the chosen node hidden by closing its parent leaves nothing chosen, as
//! Windows chooses the parent: here the parent is chosen too.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::os::ctl::TreeView;
use crate::os::form::{ctl_of, fire, with_ctl, with_live};
use crate::os::win::HWND;

/// An item of a tree (its handle, from 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Node(pub isize);

#[derive(Default)]
struct Item {
    text: String,
    /// The node it is under (its place, from 1); 0: a top node.
    parent: usize,
    children: Vec<usize>,
    open: bool,
    icon: Option<usize>,
    gone: bool,
}

#[derive(Default)]
struct State {
    /// Node `n` is `items[n - 1]`.
    items: Vec<Item>,
    roots: Vec<usize>,
    /// Its pictures ([`TreeView::set_icons`]): phai-surface's colour icons, as a ListView's.
    icons: Vec<&'static str>,
    /// The nodes shown, a row each, in order.
    shown: Vec<usize>,
    selected: Option<usize>,
}

thread_local! {
    static TREES: RefCell<HashMap<u32, State>> = RefCell::new(HashMap::new());
    /// The trees changed since the window last took what it shows: their rows made again then, once.
    static DIRTY: RefCell<HashSet<u32>> = RefCell::new(HashSet::new());
}

fn with<R>(h: HWND, f: impl FnOnce(&mut State) -> R) -> R {
    TREES.with(|t| f(t.borrow_mut().entry(h.0).or_default()))
}

fn id_of(h: HWND) -> String {
    ctl_of(h).map(|c| c.1).unwrap_or_default()
}

fn changed(h: HWND) {
    DIRTY.with(|d| d.borrow_mut().insert(h.0));
}

/// A tree made by the form: its list with no header.
pub(crate) fn made(h: HWND) {
    let id = id_of(h);
    with_live(|l| {
        let list = l.lists.entry(id).or_default();
        list.view = phai_surface::View::Details;
        list.columns.clear();
    });
}

/// Is `kind` a tree's.
pub(crate) fn is_tree(h: HWND) -> bool {
    ctl_of(h).is_some_and(|c| c.0 == "tree")
}

/// The nodes shown, in order: each open node's children under it (walked without recursion).
fn walk(s: &State) -> Vec<(usize, u16)> {
    let mut out = Vec::new();
    let mut stack: Vec<(usize, u16)> = s.roots.iter().rev().map(|n| (*n, 0)).collect();
    while let Some((n, depth)) = stack.pop() {
        let Some(it) = s.items.get(n - 1).filter(|it| !it.gone) else { continue };
        out.push((n, depth));
        if it.open {
            stack.extend(it.children.iter().rev().map(|c| (*c, depth.saturating_add(1))));
        }
    }
    out
}

/// What the list shows made again from tree `h`: its rows, the one chosen kept in view.
fn show(h: HWND) {
    let id = id_of(h);
    let fit = with_ctl(h, |c| (c.place.h / phai_surface::list::DETAIL_H).max(1) as usize).unwrap_or(1);
    let (rows, chosen) = with(h, |s| {
        let walked = walk(s);
        s.shown = walked.iter().map(|(n, _)| *n).collect();
        let rows: Vec<phai_surface::Row> = walked
            .iter()
            .map(|(n, depth)| {
                let it = &s.items[n - 1];
                let mut r = phai_surface::Row::new(n.to_string(), it.text.clone());
                r.depth = *depth;
                r.fold = (it.children.iter().any(|c| !s.items[c - 1].gone)).then_some(it.open);
                match it.icon.and_then(|i| s.icons.get(i)).filter(|n| !n.is_empty()) {
                    Some(icon) => r.colour_icon(*icon),
                    None => r,
                }
            })
            .collect();
        let chosen = s.selected.and_then(|n| s.shown.iter().position(|x| *x == n));
        (rows, chosen)
    });
    with_live(|l| {
        let list = l.lists.entry(id).or_default();
        list.view = phai_surface::View::Details;
        list.columns.clear();
        let n = rows.len();
        list.rows = rows;
        list.marked.clear();
        let moved = list.chosen != chosen;
        list.chosen = chosen;
        list.anchor = chosen;
        list.top = list.top.min(n.saturating_sub(1));
        if moved {
            list.keep_in_view(fit);
        }
    });
}

/// Every tree changed since the window last took what it shows: its rows made again (once each).
pub(crate) fn flush() {
    let dirty: Vec<u32> = DIRTY.with(|d| d.borrow_mut().drain().collect());
    for h in dirty {
        show(HWND(h));
    }
}

/// [`flush`] for the trees of window `window` alone (what it shows is here; another's may be with its window).
pub(crate) fn flush_in(window: u32) {
    let dirty: Vec<u32> = DIRTY.with(|d| {
        let mut d = d.borrow_mut();
        let mine: Vec<u32> = d.iter().copied().filter(|h| crate::os::form::window_of(HWND(*h)) == window).collect();
        for h in &mine {
            d.remove(h);
        }
        mine
    });
    for h in dirty {
        show(HWND(h));
    }
}

/// Tree `h`'s window has closed: its nodes let go (its handle is another control's next).
pub(crate) fn forget(h: HWND) {
    TREES.with(|t| t.borrow_mut().remove(&h.0));
    DIRTY.with(|d| d.borrow_mut().remove(&h.0));
}

/// The tree emptied and filled from the form's lines: two spaces before an item per level down.
pub fn set_lines(tree: HWND, lines: &[&str]) {
    TreeView(tree).nodes_clear();
    let mut parents: Vec<Node> = Vec::new();
    for line in lines {
        let raw = line.replace('\t', "  ");
        let depth = (raw.len() - raw.trim_start().len()) / 2;
        parents.truncate(depth);
        let n = add(tree, parents.last().copied(), raw.trim());
        parents.push(n);
    }
}

fn add(tree: HWND, parent: Option<Node>, text: &str) -> Node {
    let n = with(tree, |s| {
        let p = parent.map(|p| p.0 as usize).filter(|p| s.items.get(p.wrapping_sub(1)).is_some_and(|it| !it.gone)).unwrap_or(0);
        s.items.push(Item { text: text.to_string(), parent: p, ..Default::default() });
        let n = s.items.len();
        if p == 0 {
            s.roots.push(n);
        } else {
            s.items[p - 1].children.push(n);
        }
        n
    });
    changed(tree);
    Node(n as isize)
}

/// The node chosen by the person (a click, the keys) in the list: the tree's AfterSelect when it is
/// another.
pub(crate) fn chosen(h: HWND) {
    let id = id_of(h);
    let row = with_live(|l| l.lists.get(&id).and_then(|x| x.chosen));
    let now = with(h, |s| row.and_then(|i| s.shown.get(i).copied()));
    let was = with(h, |s| std::mem::replace(&mut s.selected, now));
    if was != now {
        fire(h, "change");
    }
}

/// Row `i`'s node opened or closed (its ▸ or ▾ clicked, or a double-click on it).
pub(crate) fn toggle_row(h: HWND, i: usize) {
    let Some(n) = with(h, |s| s.shown.get(i).copied()) else { return };
    let (open, was) = with(h, |s| (s.items[n - 1].open, s.selected));
    if open {
        TreeView(h).collapse(Node(n as isize));
    } else {
        TreeView(h).expand(Node(n as isize));
    }
    // the node clicked is chosen too (the list chose its row): AfterSelect when it is another
    with(h, |s| s.selected = Some(n));
    changed(h);
    if was != Some(n) {
        fire(h, "change");
    }
}

/// Whether node `n` is under `top` (or is it).
fn within(s: &State, mut n: usize, top: usize) -> bool {
    for _ in 0..s.items.len() + 1 {
        if n == top {
            return true;
        }
        match s.items.get(n.wrapping_sub(1)) {
            Some(it) if it.parent != 0 => n = it.parent,
            _ => return false,
        }
    }
    false
}

impl TreeView {
    /// A top item; to add under it, [`TreeView::nodes_add_under`].
    pub fn nodes_add(self, text: &str) -> Node {
        add(self.0, None, text)
    }
    /// Adds a node under `parent`; the new node, to add under in turn. A parent not in the tree: a top node.
    /// ไทย: เพิ่มกิ่งใต้ parent ได้กิ่งใหม่ไว้เพิ่มใต้มันต่อได้
    pub fn nodes_add_under(self, parent: Node, text: &str) -> Node {
        add(self.0, Some(parent), text)
    }
    /// Takes out every node.
    /// ไทย: ลบทุกกิ่ง
    pub fn nodes_clear(self) {
        with(self.0, |s| *s = State { icons: std::mem::take(&mut s.icons), ..State::default() });
        changed(self.0);
    }
    /// The lines as the form's Items write them: two spaces before an item per level down.
    pub fn set_nodes(self, lines: &[&str]) {
        set_lines(self.0, lines)
    }
    /// Opens every node, so all are seen.
    pub fn expand_all(self) {
        with(self.0, |s| s.items.iter_mut().for_each(|it| it.open = true));
        changed(self.0);
    }
    /// Closes every node (the chosen one, if under another, gives the choice to its top node).
    pub fn collapse_all(self) {
        with(self.0, |s| {
            s.items.iter_mut().for_each(|it| it.open = false);
            if let Some(mut n) = s.selected {
                while s.items[n - 1].parent != 0 {
                    n = s.items[n - 1].parent;
                }
                s.selected = Some(n);
            }
        });
        changed(self.0);
    }
    /// Its pictures: glyph names, each with a colour - `FOLDER #c08a00, DOCUMENT`; a node shows one by
    /// its place. Here Phai's own icon of that meaning, in its own colours ([`crate::os::menu::icon_of`]).
    pub fn set_icons(self, icons: &str) {
        let names = icons.split(',').map(|i| i.split_whitespace().next().and_then(crate::glyph::by_name).and_then(crate::os::menu::icon_of).unwrap_or("")).collect();
        with(self.0, |s| s.icons = names);
        changed(self.0);
    }
    /// A top node with picture `icon` (its place in the icons).
    pub fn nodes_add_with_icon(self, text: &str, icon: usize) -> Node {
        let n = self.nodes_add(text);
        self.set_node_icon(n, icon);
        n
    }
    /// A node under `parent` with picture `icon`.
    pub fn nodes_add_under_with_icon(self, parent: Node, text: &str, icon: usize) -> Node {
        let n = self.nodes_add_under(parent, text);
        self.set_node_icon(n, icon);
        n
    }
    /// The picture node `n` shows.
    pub fn set_node_icon(self, n: Node, icon: usize) {
        with(self.0, |s| {
            if let Some(it) = s.items.get_mut((n.0 as usize).wrapping_sub(1)) {
                it.icon = Some(icon);
            }
        });
        changed(self.0);
    }
    /// The node at point (`x`, `y`) of the window chosen, as a right-click chooses it before its menu
    /// shows; `None` (and nothing chosen) when there is none there.
    pub fn select_at(self, x: i32, y: i32) -> Option<Node> {
        flush();
        let id = id_of(self.0);
        let p = with_ctl(self.0, |c| c.place)?;
        let r = phai_surface::Rect::new(p.x, p.y, p.w, p.h);
        let i = with_live(|l| l.lists.get(&id).and_then(|list| phai_surface::list::hit(r, list, x, y)))?;
        let n = with(self.0, |s| s.shown.get(i).copied())?;
        self.select(Node(n as isize));
        Some(Node(n as isize))
    }
    /// The item chosen.
    pub fn selected_node(self) -> Option<Node> {
        with(self.0, |s| s.selected.map(|n| Node(n as isize)))
    }
    /// Chooses a node (the nodes over it opened, so it is seen); AfterSelect as on Windows.
    pub fn select(self, n: Node) {
        let n = n.0 as usize;
        let ok = with(self.0, |s| {
            if s.items.get(n.wrapping_sub(1)).is_none_or(|it| it.gone) {
                return None;
            }
            let mut p = s.items[n - 1].parent;
            while p != 0 {
                s.items[p - 1].open = true;
                p = s.items[p - 1].parent;
            }
            Some(s.selected.replace(n) != Some(n))
        });
        if let Some(moved) = ok {
            changed(self.0);
            if moved {
                fire(self.0, "change");
            }
        }
    }
    /// An item's words.
    pub fn node_text(self, n: Node) -> String {
        with(self.0, |s| s.items.get((n.0 as usize).wrapping_sub(1)).filter(|it| !it.gone).map(|it| it.text.clone()).unwrap_or_default())
    }
    /// The chosen item's words.
    pub fn selected_text(self) -> Option<String> {
        self.selected_node().map(|n| self.node_text(n))
    }
    /// Opens a node, showing the nodes under it.
    pub fn expand(self, n: Node) {
        with(self.0, |s| {
            if let Some(it) = s.items.get_mut((n.0 as usize).wrapping_sub(1)) {
                it.open = true;
            }
        });
        changed(self.0);
    }
    /// Closes a node, hiding the nodes under it (the chosen one among them: the choice comes to it).
    pub fn collapse(self, n: Node) {
        let n = n.0 as usize;
        with(self.0, |s| {
            if let Some(it) = s.items.get_mut(n.wrapping_sub(1)) {
                it.open = false;
            }
            if s.selected.is_some_and(|c| c != n && within(s, c, n)) {
                s.selected = Some(n);
            }
        });
        changed(self.0);
    }
    /// Takes a node away, and every node under it - WinForms' `node.Remove()`.
    pub fn remove(self, n: Node) {
        let n = n.0 as usize;
        with(self.0, |s| {
            if s.items.get(n.wrapping_sub(1)).is_none_or(|it| it.gone) {
                return;
            }
            let p = s.items[n - 1].parent;
            if p == 0 {
                s.roots.retain(|r| *r != n);
            } else {
                s.items[p - 1].children.retain(|c| *c != n);
            }
            if s.selected.is_some_and(|c| within(s, c, n)) {
                s.selected = None;
            }
            let mut stack = vec![n];
            while let Some(x) = stack.pop() {
                let it = &mut s.items[x - 1];
                it.gone = true;
                stack.append(&mut it.children);
            }
        });
        changed(self.0);
    }
    /// The nodes right under a node, in order - WinForms' `node.Nodes`.
    pub fn children(self, n: Node) -> Vec<Node> {
        with(self.0, |s| s.items.get((n.0 as usize).wrapping_sub(1)).map(|it| it.children.iter().map(|c| Node(*c as isize)).collect()).unwrap_or_default())
    }
}
