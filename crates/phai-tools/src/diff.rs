//! `diff` from POSIX (XCU diff): the default output and `-u`, whole folders with `-r`. The changes are found as E. Myers'
//! "An O(ND) Difference Algorithm and Its Variations" (1986) finds them, in linear space, with a limit on the work.

use super::read::open;
use super::walk::names;
use crate::util::*;
use phai_sys::at::Dir;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read};

/// So much is looked at for one split before the best found so far is taken: two files that have nothing in common are
/// told apart in the time of their length, not of its square.
const MOST: usize = 2000;

/// Marks in `da` and `db` what is not common to `a` and `b`.
struct Myers<'a> {
    a: &'a [u32],
    b: &'a [u32],
    da: &'a mut [bool],
    db: &'a mut [bool],
    fwd: Vec<i64>,
    back: Vec<i64>,
}

impl Myers<'_> {
    /// Parts still to be compared are kept in a list, not on the stack.
    fn run(&mut self) {
        let mut todo = vec![(0, self.a.len(), 0, self.b.len())];
        while let Some((mut a0, mut a1, mut b0, mut b1)) = todo.pop() {
            while a0 < a1 && b0 < b1 && self.a[a0] == self.b[b0] {
                a0 += 1;
                b0 += 1;
            }
            while a0 < a1 && b0 < b1 && self.a[a1 - 1] == self.b[b1 - 1] {
                a1 -= 1;
                b1 -= 1;
            }
            if a0 == a1 {
                self.db[b0..b1].fill(true);
            } else if b0 == b1 {
                self.da[a0..a1].fill(true);
            } else {
                let (x, y) = self.middle(a0, a1, b0, b1);
                // a split at a corner would be this part again
                if (x, y) == (a0, b0) || (x, y) == (a1, b1) {
                    self.da[a0..a1].fill(true);
                    self.db[b0..b1].fill(true);
                } else {
                    todo.push((x, a1, y, b1));
                    todo.push((a0, x, b0, y));
                }
            }
        }
    }

    /// A point on a shortest way through this part (or, past the limit, on the farthest found).
    fn middle(&mut self, a0: usize, a1: usize, b0: usize, b1: usize) -> (usize, usize) {
        let (n, m) = ((a1 - a0) as i64, (b1 - b0) as i64);
        let delta = n - m;
        let o = m + 1;
        self.fwd.clear();
        self.fwd.resize((n + m + 3) as usize, -1);
        self.back.clear();
        self.back.resize((n + m + 3) as usize, i64::MAX);
        let (f, r) = (&mut self.fwd, &mut self.back);
        // fwd[k + o]: how far x comes on x - y = k; back the same from the end
        f[(1 + o) as usize] = 0;
        r[(delta - 1 + o) as usize] = n;
        for d in 0.. {
            let (lo, hi) = ((-d).max(-m), d.min(n));
            let mut k = lo + ((lo + d) & 1);
            while k <= hi {
                let i = (k + o) as usize;
                let (down, over) = (if k < n { f[i + 1] } else { -1 }, if k > -m { f[i - 1] } else { -1 });
                let mut x = if k == -d || k != d && over < down { down } else { over + 1 };
                if x < 0 || x > n || x - k > m || x < k {
                    // outside of the part: nothing on this line yet
                    if x > n || x - k > m {
                        x = x.min(n).min(m + k);
                    }
                    if x < 0 || x < k {
                        k += 2;
                        continue;
                    }
                }
                while x < n && x - k < m && self.a[a0 + x as usize] == self.b[b0 + (x - k) as usize] {
                    x += 1;
                }
                f[i] = x;
                if delta & 1 != 0 && (k - delta).abs() < d && r[i] <= x {
                    return (a0 + x as usize, b0 + (x - k) as usize);
                }
                k += 2;
            }
            let (lo, hi) = ((delta - d).max(-m), (delta + d).min(n));
            let mut k = lo + ((lo - delta + d) & 1);
            while k <= hi {
                let i = (k + o) as usize;
                let (up, left) = (if k > -m { r[i - 1] } else { i64::MAX }, if k < n { r[i + 1] } else { i64::MAX });
                let mut x = if k == delta + d || k != delta - d && up < left { up } else if left == i64::MAX { left } else { left - 1 };
                if x == i64::MAX || x < 0 || x - k < 0 {
                    k += 2;
                    continue;
                }
                if x > n || x - k > m {
                    k += 2;
                    continue;
                }
                while x > 0 && x - k > 0 && self.a[a0 + x as usize - 1] == self.b[b0 + (x - k) as usize - 1] {
                    x -= 1;
                }
                r[i] = x;
                if delta & 1 == 0 && (k).abs() <= d && f[i] >= x {
                    return (a0 + x as usize, b0 + (x - k) as usize);
                }
                k += 2;
            }
            if d as usize >= MOST {
                // the farthest come from the front
                let best = (0..f.len()).filter(|i| f[*i] >= 0).map(|i| (f[i], i as i64 - o)).filter(|(x, k)| *x <= n && x - k <= m && x - k >= 0).max_by_key(|(x, k)| 2 * x - k);
                let (x, k) = best.unwrap_or((n, delta));
                return (a0 + x as usize, b0 + (x - k) as usize);
            }
        }
        (a0, b0)
    }
}

/// Lines `a.0..a.1` of the first are `b.0..b.1` of the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    a: (usize, usize),
    b: (usize, usize),
}

/// `pa` and `pb`: lines that hold nothing together (blank ones with -B): they are the same only beside others that are.
fn changes(a: &[u32], b: &[u32], pa: impl Fn(usize) -> bool, pb: impl Fn(usize) -> bool) -> Vec<Change> {
    // what stands in one of them alone is changed whatever the rest is: left out, the search is short
    let mut in_a = HashMap::new();
    let mut in_b = HashMap::new();
    a.iter().for_each(|x| *in_a.entry(*x).or_insert(0u32) += 1);
    b.iter().for_each(|x| *in_b.entry(*x).or_insert(0u32) += 1);
    let keep = |l: &[u32], o: &HashMap<u32, u32>| -> Vec<usize> { (0..l.len()).filter(|i| o.contains_key(&l[*i])).collect() };
    let (mut ka, mut kb) = (keep(a, &in_b), keep(b, &in_a));
    ka.retain(|i| !pa(*i));
    kb.retain(|i| !pb(*i));
    let (sa, sb): (Vec<u32>, Vec<u32>) = (ka.iter().map(|i| a[*i]).collect(), kb.iter().map(|i| b[*i]).collect());
    let (mut ta, mut tb) = (vec![false; sa.len()], vec![false; sb.len()]);
    Myers { a: &sa, b: &sb, da: &mut ta, db: &mut tb, fwd: Vec::new(), back: Vec::new() }.run();
    let (mut da, mut db) = (vec![true; a.len()], vec![true; b.len()]);
    ka.iter().zip(&ta).for_each(|(i, d)| da[*i] = *d);
    kb.iter().zip(&tb).for_each(|(i, d)| db[*i] = *d);
    // a change that could stand further down does, and joins the next one there: "added after" reads better so
    slide(a, &mut da, &mut db);
    slide(b, &mut db, &mut da);
    let mut v = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let (i0, j0) = (i, j);
        while i < a.len() && da[i] {
            i += 1;
        }
        while j < b.len() && db[j] {
            j += 1;
        }
        if (i, j) != (i0, j0) {
            let (mut i0, mut j0, mut i1, mut j1) = (i0, j0, i, j);
            while i0 < i1 && j0 < j1 && a[i0] == b[j0] {
                i0 += 1;
                j0 += 1;
            }
            while i0 < i1 && j0 < j1 && a[i1 - 1] == b[j1 - 1] {
                i1 -= 1;
                j1 -= 1;
            }
            if (i0, j0) != (i1, j1) {
                v.push(Change { a: (i0, i1), b: (j0, j1) });
            }
        } else {
            i += 1;
            j += 1;
        }
    }
    v
}

fn slide(l: &[u32], d: &mut [bool], other: &mut [bool]) {
    let (mut i, mut j) = (0, 0);
    while i < l.len() {
        // j is where the other stands beside i
        if !d[i] {
            while j < other.len() && other[j] {
                j += 1;
            }
            i += 1;
            j += 1;
            continue;
        }
        let mut from = i;
        while i < l.len() && d[i] {
            i += 1;
        }
        // only where nothing of the other is changed beside it
        while i < l.len() && l[from] == l[i] && !other.get(j).copied().unwrap_or(false) {
            d[from] = false;
            d[i] = true;
            from += 1;
            i += 1;
            j += 1;
            while i < l.len() && d[i] {
                i += 1;
            }
        }
    }
}

struct Diff {
    out: Out,
    code: i32,
    unified: Option<usize>,
    brief: bool,
    same_too: bool,
    deep: bool,
    text: bool,
    absent: bool,
    fold: bool,
    space: Space,
    blanks: bool,
    tabs: bool,
    lead: bool,
    follow: bool,
    labels: Vec<Vec<u8>>,
    begin: Option<Vec<u8>>,
    /// Whole folders are compared.
    within: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Space {
    As,
    /// -b: any amount of it is the same, at the end none.
    Some,
    /// -w
    None,
}

impl Diff {
    /// A line as it is compared.
    fn key(&self, l: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(l.len());
        let ws = |c: u8| matches!(c, b' ' | b'\t' | b'\r' | 11 | 12);
        for (i, c) in l.iter().enumerate() {
            match self.space {
                Space::As => v.push(*c),
                _ if !ws(*c) => v.push(*c),
                Space::Some if i == 0 || !ws(l[i - 1]) => v.push(b' '),
                _ => {}
            }
        }
        if self.space == Space::Some && v.last() == Some(&b' ') {
            v.pop();
        }
        if self.fold {
            v = String::from_utf8_lossy(&v).to_lowercase().into_bytes();
        }
        v
    }

    fn fail(&mut self, name: &[u8], e: &io::Error) {
        self.out.flush();
        say_of("diff", name, e);
        self.code = 2;
    }

    fn differ(&mut self) {
        self.code = self.code.max(1);
    }

    fn files(&mut self, a: &[u8], b: &[u8]) {
        let empty = |n: &[u8], me: &Diff| me.absent && Dir::HERE.stat(&os(n), true).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
        // both there before either is opened: a pipe would be waited for
        for n in [a, b] {
            if n != b"-" && !empty(n, self) {
                if let Err(e) = Dir::HERE.stat(&os(n), true) {
                    return self.fail(n, &e);
                }
            }
        }
        let mut two = Vec::new();
        for n in [a, b] {
            let mut t = Vec::new();
            if n == b"/dev/null" || !empty(n, self) {
                if let Err(e) = open(&os(n)).and_then(|mut f| f.read_to_end(&mut t)) {
                    self.fail(n, &e);
                    return;
                }
            }
            two.push(t);
        }
        // one that is not there stands for /dev/null: patch makes the file, or takes it away
        let null = &b"/dev/null"[..];
        let (na, nb) = (if self.within && empty(a, self) { null } else { a }, if self.within && empty(b, self) { null } else { b });
        let (x, y) = (&two[0], &two[1]);
        let said = |me: &mut Diff, w: &str| {
            let l = [b"Files ", &a[..], b" and ", b, w.as_bytes()].concat();
            me.out.line(&l);
        };
        if x == y {
            if self.same_too {
                said(self, " are identical");
            }
            return;
        }
        let odd = |t: &[u8]| t[..t.len().min(32 * 1024)].contains(&0);
        if !self.text && (odd(x) || odd(y)) {
            self.differ();
            return said(self, " differ");
        }
        // the last line may have no end: it is another line than the same with one
        let lines = |t: &[u8]| -> Vec<std::ops::Range<usize>> {
            let mut v = Vec::new();
            let mut i = 0;
            while i < t.len() {
                let n = t[i..].iter().position(|c| *c == b'\n').map_or(t.len(), |n| i + n + 1);
                v.push(i..n);
                i = n;
            }
            v
        };
        let (lx, ly) = (lines(x), lines(y));
        let mut ids: HashMap<Vec<u8>, u32> = HashMap::new();
        let mut number = |t: &[u8], l: &[std::ops::Range<usize>]| -> Vec<u32> {
            l.iter()
                .map(|r| {
                    let w = &t[r.clone()];
                    let mut k = self.key(w.strip_suffix(b"\n").unwrap_or(w));
                    if !w.ends_with(b"\n") && self.space == Space::As {
                        k.push(b'\n');
                    }
                    let n = ids.len() as u32;
                    *ids.entry(k).or_insert(n)
                })
                .collect()
        };
        let (nx, ny) = (number(x, &lx), number(y, &ly));
        let blank = |t: &[u8], l: &std::ops::Range<usize>| self.key(&t[l.clone()]).iter().all(|c| *c == b'\n');
        let c = if self.blanks { changes(&nx, &ny, |i| blank(x, &lx[i]), |i| blank(y, &ly[i])) } else { changes(&nx, &ny, |_| false, |_| false) };
        // a change of blank lines alone is said only where it stands among others
        let quiet = |c: &Change| self.blanks && lx[c.a.0..c.a.1].iter().all(|l| blank(x, l)) && ly[c.b.0..c.b.1].iter().all(|l| blank(y, l));
        let quiet: Vec<bool> = c.iter().map(quiet).collect();
        if quiet.iter().all(|q| *q) {
            if self.same_too {
                said(self, " are identical");
            }
            return;
        }
        self.differ();
        if self.brief {
            return said(self, " differ");
        }
        let line = |me: &mut Diff, mark: &[u8], l: &[u8]| {
            let body = l.strip_suffix(b"\n").unwrap_or(l);
            let mut o = mark.to_vec();
            if me.lead {
                o.push(b'\t');
            }
            if me.tabs {
                let mut col = 0;
                for ch in String::from_utf8_lossy(body).chars() {
                    if ch == '\t' {
                        let n = 8 - col % 8;
                        o.resize(o.len() + n, b' ');
                        col += n;
                    } else {
                        o.extend(ch.encode_utf8(&mut [0; 4]).bytes());
                        col += char_width(ch);
                    }
                }
            } else {
                o.extend_from_slice(body);
            }
            me.out.line(&o);
            if !l.ends_with(b"\n") {
                me.out.line(b"\\ No newline at end of file");
            }
        };
        let Some(around) = self.unified else {
            if self.deep {
                self.out.line(&[b"diff -r ", a, b" ", b].concat());
            }
            let r = |f: usize, t: usize| if t - f <= 1 { format!("{}", if t == f { f } else { t }) } else { format!("{},{t}", f + 1) };
            for (c, q) in c.iter().zip(&quiet) {
                if *q {
                    continue;
                }
                let (del, add) = (c.a.1 > c.a.0, c.b.1 > c.b.0);
                let w = if del && add { 'c' } else if del { 'd' } else { 'a' };
                self.out.line(format!("{}{w}{}", r(c.a.0, c.a.1), r(c.b.0, c.b.1)).as_bytes());
                lx[c.a.0..c.a.1].iter().for_each(|l| line(self, b"< ", &x[l.clone()]));
                if del && add {
                    self.out.line(b"---");
                }
                ly[c.b.0..c.b.1].iter().for_each(|l| line(self, b"> ", &y[l.clone()]));
            }
            return;
        };
        let head = |i: usize, n: &[u8]| self.labels.get(i).map_or(n, |l| &l[..]).to_vec();
        let (ha, hb) = (head(0, na), head(1, nb));
        self.out.line(&[&b"--- "[..], &ha].concat());
        self.out.line(&[&b"+++ "[..], &hb].concat());
        let mut i = 0;
        while i < c.len() {
            // changes whose lines around them touch are one piece
            let mut n = i + 1;
            while n < c.len() && c[n].a.0 - c[n - 1].a.1 <= around.saturating_mul(2) {
                n += 1;
            }
            if quiet[i..n].iter().all(|q| *q) {
                i = n;
                continue;
            }
            let (first, last) = (c[i], c[n - 1]);
            let before = around.min(first.a.0).min(first.b.0);
            let after = around.min(lx.len() - last.a.1).min(ly.len() - last.b.1);
            let r = |f: usize, t: usize| match t - f {
                0 => format!("{f},0"),
                1 => format!("{t}"),
                n => format!("{},{n}", f + 1),
            };
            self.out.line(format!("@@ -{} +{} @@", r(first.a.0 - before, last.a.1 + after), r(first.b.0 - before, last.b.1 + after)).as_bytes());
            let mut at = first.a.0 - before;
            for c in &c[i..n] {
                lx[at..c.a.0].iter().for_each(|l| line(self, b" ", &x[l.clone()]));
                lx[c.a.0..c.a.1].iter().for_each(|l| line(self, b"-", &x[l.clone()]));
                ly[c.b.0..c.b.1].iter().for_each(|l| line(self, b"+", &y[l.clone()]));
                at = c.a.1;
            }
            lx[at..at + after].iter().for_each(|l| line(self, b" ", &x[l.clone()]));
            i = n;
        }
    }

    fn folders(&mut self, a: &[u8], b: &[u8]) {
        // both lists in the order of their bytes; folders in folders are kept in a list, not on the stack
        self.within = true;
        let mut todo = vec![(a.to_vec(), b.to_vec())];
        let mut on_the_way: Vec<(u64, u64)> = Vec::new();
        while let Some((a, b)) = todo.pop() {
            if a.is_empty() {
                on_the_way.pop();
                continue;
            }
            let id = Dir::HERE.stat(&os(&a), true).map(|s| s.id()).unwrap_or_default();
            if id != (0, 0) && on_the_way.contains(&id) {
                self.out.flush();
                say("diff", &format!("{}: leads back into itself", shown(&a)));
                self.code = 2;
                continue;
            }
            on_the_way.push(id);
            todo.push((Vec::new(), Vec::new()));
            let read = |me: &mut Diff, d: &[u8]| -> Vec<Vec<u8>> {
                let r = Dir::HERE.open_dir(&os(d), true).and_then(|d| names(&d));
                match r {
                    Ok(l) => {
                        let mut l: Vec<Vec<u8>> = l.iter().map(|e| bytes(&e.name).to_vec()).collect();
                        l.sort_unstable();
                        l
                    }
                    Err(e) => {
                        if !(me.absent && e.kind() == io::ErrorKind::NotFound) {
                            me.fail(d, &e);
                        }
                        Vec::new()
                    }
                }
            };
            let (la, lb) = (read(self, &a), read(self, &b));
            let first = self.begin.take();
            let (mut i, mut j) = (0, 0);
            let mut under = Vec::new();
            while i < la.len() || j < lb.len() {
                let o = match (la.get(i), lb.get(j)) {
                    (Some(x), Some(y)) => x.cmp(y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    _ => std::cmp::Ordering::Greater,
                };
                let n = if o.is_le() { &la[i] } else { &lb[j] };
                i += usize::from(o.is_le());
                j += usize::from(o.is_ge());
                if first.as_ref().is_some_and(|f| n < f) {
                    continue;
                }
                let (pa, pb) = (join(&a, n), join(&b, n));
                if !o.is_eq() && !self.absent {
                    self.differ();
                    self.out.line(&[&b"Only in "[..], if o.is_lt() { &a[..] } else { &b }, b": ", n].concat());
                    continue;
                }
                let kind = |p: &[u8]| Dir::HERE.stat(&os(p), self.follow);
                let (ka, kb) = (kind(&pa), kind(&pb));
                let (sa, sb) = match (&ka, &kb) {
                    (Ok(x), Ok(y)) => (Some(*x), Some(*y)),
                    (Ok(x), Err(e)) if self.absent && e.kind() == io::ErrorKind::NotFound => (Some(*x), None),
                    (Err(e), Ok(y)) if self.absent && e.kind() == io::ErrorKind::NotFound => (None, Some(*y)),
                    (Err(e), _) => {
                        self.fail(&pa, e);
                        continue;
                    }
                    (_, Err(e)) => {
                        self.fail(&pb, e);
                        continue;
                    }
                };
                let (Some(s), Some(t)) = (sa.or(sb), sb.or(sa)) else { continue };
                if s.is_dir() && t.is_dir() {
                    if self.deep {
                        // what comes before it is said before it: this folder goes on after
                        under.push((pa, pb));
                    } else {
                        self.out.line(&[&b"Common subdirectories: "[..], &pa, b" and ", &pb].concat());
                    }
                } else if s.is_file() && t.is_file() {
                    self.files(&pa, &pb);
                } else if s.is_link() && t.is_link() {
                    if Dir::HERE.read_link(&os(&pa)).ok() != Dir::HERE.read_link(&os(&pb)).ok() {
                        self.differ();
                        self.out.line(&[&b"Symbolic links "[..], &pa, b" and ", &pb, b" differ"].concat());
                    }
                } else if s.kind() != t.kind() || s.rdev != t.rdev {
                    // a pipe is never opened: that would wait for ever
                    self.differ();
                    self.out.line(&[b"File ", &pa[..], b" is a ", kind_word(&s), b" while file ", &pb, b" is a ", kind_word(&t)].concat());
                }
            }
            todo.extend(under.into_iter().rev());
        }
    }
}

fn kind_word(s: &phai_sys::at::Stat) -> &'static [u8] {
    match s.kind() {
        0o100_000 => b"regular file",
        0o040_000 => b"directory",
        0o120_000 => b"symbolic link",
        0o060_000 => b"block special file",
        0o020_000 => b"character special file",
        0o010_000 => b"fifo",
        0o140_000 => b"socket",
        _ => b"special file",
    }
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long = &[
        ("unified?", 'u'), ("brief", 'q'), ("recursive", 'r'), ("new-file", 'N'), ("text", 'a'), ("ignore-case", 'i'), ("ignore-space-change", 'b'), ("ignore-all-space", 'w'),
        ("ignore-blank-lines", 'B'), ("expand-tabs", 't'), ("initial-tab", 'T'), ("label=", 'L'), ("report-identical-files", 's'), ("starting-file=", 'S'), ("minimal", 'd'),
        ("no-dereference", 'P'), ("normal", 'n'),
    ];
    let p = options("diff", args, &Spec { short: "abBdiNqrTstwuL:S:U:", long, first: false }).map_err(|c| if c == 0 { 0 } else { 2 })?;
    let [a, b] = &p.rest[..] else { return Err(if p.rest.len() < 2 { missing("diff") } else { usage("diff", "two names, no more", "บอกได้สองชื่อ") }) };
    let mut unified = None;
    for (c, v) in &p.opts {
        match c {
            'u' | 'U' if !v.is_empty() || *c == 'U' => {
                unified = Some(std::str::from_utf8(v).ok().and_then(|v| v.parse::<usize>().ok()).ok_or_else(|| {
                    say("diff", &format!("not a number of lines: '{}'", shown(v)));
                    2
                })?);
            }
            'u' => unified = unified.or(Some(3)),
            'n' => unified = None,
            _ => {}
        }
    }
    let mut d = Diff {
        out: Out::new("diff"),
        code: 0,
        unified,
        brief: p.has('q'),
        same_too: p.has('s'),
        deep: p.has('r'),
        text: p.has('a'),
        absent: p.has('N'),
        fold: p.has('i'),
        space: if p.has('w') { Space::None } else if p.has('b') { Space::Some } else { Space::As },
        blanks: p.has('B'),
        tabs: p.has('t'),
        lead: p.has('T'),
        follow: !p.has('P'),
        labels: p.opts.iter().filter(|o| o.0 == 'L').map(|o| o.1.clone()).collect(),
        begin: p.value('S').map(<[u8]>::to_vec),
        within: false,
    };
    let dir = |n: &OsStr| n != "-" && Dir::HERE.stat(n, true).is_ok_and(|s| s.is_dir());
    let (x, y) = (bytes(a), bytes(b));
    match (dir(a), dir(b)) {
        (true, true) => d.folders(x, y),
        // a file and a folder: the file of its name there
        (true, false) if x != b"-" && y != b"-" => {
            d.deep = false;
            d.files(&join(x, last_name(y)), y);
        }
        (false, true) if x != b"-" => {
            d.deep = false;
            d.files(x, &join(y, last_name(x)));
        }
        _ => {
            d.deep = false;
            d.files(x, y);
        }
    }
    Ok(d.out.done(d.code))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The changes made on `a` give `b`; answers how many lines they touch.
    fn holds(a: &[u32], b: &[u32]) -> usize {
        let c = changes(a, b, |_| false, |_| false);
        let (mut v, mut at, mut n) = (Vec::new(), 0, 0);
        let mut to = 0;
        for c in &c {
            assert!(c.a.0 >= at && (c.a.1 > c.a.0 || c.b.1 > c.b.0), "{c:?}");
            v.extend_from_slice(&a[at..c.a.0]);
            assert_eq!(v.len(), c.b.0, "{c:?} {to}");
            v.extend_from_slice(&b[c.b.0..c.b.1]);
            (at, to) = (c.a.1, c.b.1);
            n += c.a.1 - c.a.0 + c.b.1 - c.b.0;
        }
        v.extend_from_slice(&a[at..]);
        assert_eq!(v, b);
        n
    }

    /// The least there can be, by the table of longest common parts.
    fn least(a: &[u32], b: &[u32]) -> usize {
        let mut t = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in 0..a.len() {
            for j in 0..b.len() {
                t[i + 1][j + 1] = if a[i] == b[j] { t[i][j] + 1 } else { t[i][j + 1].max(t[i + 1][j]) };
            }
        }
        a.len() + b.len() - 2 * t[a.len()][b.len()]
    }

    #[test]
    fn always_true_and_as_short_as_can_be() {
        let mut s = 7u32;
        let mut r = move |n: u32| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) % n
        };
        for _ in 0..20_000 {
            let (n, m, k) = (r(14) as usize, r(14) as usize, r(5) + 1);
            let a: Vec<u32> = (0..n).map(|_| r(k)).collect();
            let b: Vec<u32> = (0..m).map(|_| r(k)).collect();
            assert_eq!(holds(&a, &b), least(&a, &b), "{a:?} {b:?}");
        }
        assert_eq!(holds(&[], &[]), 0);
    }

    #[test]
    fn never_the_square_of_the_lines() {
        let mut s = 7u32;
        let mut r = move |n: u32| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) % n
        };
        let from = std::time::Instant::now();
        let a: Vec<u32> = (0..60_000).map(|_| r(50)).collect();
        let b: Vec<u32> = (0..60_000).map(|_| r(50)).collect();
        holds(&a, &b);
        let b: Vec<u32> = a.iter().rev().copied().collect();
        holds(&a, &b);
        let (a, b): (Vec<u32>, Vec<u32>) = ((0..200_000).collect(), (300_000..600_000).collect());
        assert_eq!(holds(&a, &b), 500_000);
        println!("{:?}", from.elapsed());
        assert!(from.elapsed().as_secs() < 60);
    }
}
