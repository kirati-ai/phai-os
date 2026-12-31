//! The volume by paths.

use crate::boot::{FLAGS_AT, VOLUME_DIRTY};
use crate::entry::{self, DIRECTORY, IN_USE, Set, SIZE, Stream, Time};
use crate::space::{Rows, Space, add};
use crate::upcase::Upcase;
use crate::{BlockDevice, Error, Geometry, NAMES_MOST, Result, u32_at, u64_at};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// A folder's most bytes (7.4.9.2).
const FOLDER_MOST: u64 = 256 << 20;
/// Files whose rows are remembered.
const ROWS_KEPT: usize = 64;

/// A name as the disk has it.
pub type Name = Vec<u16>;

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub read_only: bool,
    /// The clock of this machine, for times that say no offset, and for those written.
    pub minutes_east: i32,
}

/// What a path names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub folder: bool,
    pub size: u64,
    pub modified: Time,
    pub attributes: u16,
}

/// Clusters: their bytes, all and free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub cluster: u32,
    pub clusters: u32,
    pub free: u32,
}

#[derive(Clone)]
struct Item {
    name: Name,
    attributes: u16,
    stream: Stream,
    modified: Time,
    strange: bool,
    /// Bytes from its folder's start, and of its entries.
    at: u64,
    len: usize,
}

impl Item {
    fn new(s: Set, at: u64, len: usize) -> Item {
        Item { name: s.name, attributes: s.attributes, stream: s.stream, modified: s.modified, strange: s.strange, at, len }
    }
    fn folder(&self) -> bool {
        self.attributes & DIRECTORY != 0
    }
    fn found(&self) -> Found {
        Found { folder: self.folder(), size: if self.folder() { 0 } else { self.stream.size }, modified: self.modified, attributes: self.attributes }
    }
}

struct Folder {
    /// The folder it is in, by its first cluster, and its name there. None: the root.
    above: Option<(u32, Name)>,
    stream: Stream,
    rows: Rows,
    /// By their names in upper case.
    names: BTreeMap<Name, Item>,
    /// Bytes up to the end mark.
    end: u64,
    /// Entries not in use before it.
    holes: BTreeMap<u64, u64>,
}

pub struct Fs<D> {
    s: Space<D>,
    up: Upcase,
    options: Options,
    /// By the first cluster.
    folders: BTreeMap<u32, Folder>,
    names: usize,
    rows: BTreeMap<u32, Rows>,
    only_read: Option<&'static str>,
    /// The mark that it is being changed is on the disk.
    marked: bool,
    label: Name,
}

fn units(name: &str) -> Result<Name> {
    let n: Name = name.encode_utf16().collect();
    let bad = n.is_empty() || n.len() > 255 || name == "." || name == ".." || name.chars().any(|c| c < ' ' || "\"*/:<>?\\|".contains(c));
    if bad { Err(Error::BadName) } else { Ok(n) }
}

fn count(rows: &Rows) -> u64 {
    rows.iter().map(|r| u64::from(r.1)).sum()
}

impl<D: BlockDevice> Fs<D> {
    pub fn mount(mut d: D, options: Options) -> Result<Fs<D>> {
        let (g, whole) = Geometry::read(&mut d)?;
        let mut only_read = options.read_only.then_some("it was asked for reading");
        if !whole {
            only_read = only_read.or(Some("its boot region is broken, and the backup is used"));
        }
        if g.fats == 2 {
            only_read = only_read.or(Some("it is TexFAT"));
        }
        let mut s = Space::new(d, g);
        // The root says where the bitmap and the letters are.
        let (rows, n) = s.chain(g.root, FOLDER_MOST / u64::from(g.cluster))?;
        let (mut bitmap, mut letters, mut label) = (None, None, Name::new());
        let mut e = [0u8; SIZE];
        for at in (0..n * u64::from(g.cluster)).step_by(SIZE) {
            s.folder(&rows, at, &mut e)?;
            let place = Stream { first: u32_at(&e, 20), row: false, size: u64_at(&e, 24), valid: u64_at(&e, 24) };
            match e[0] {
                0 => break,
                entry::BITMAP if u16::from(e[1] & 1) == if g.fats == 2 { g.flags & 1 } else { 0 } => bitmap = bitmap.or(Some(place)),
                entry::UPCASE => letters = letters.or(Some((place, u32_at(&e, 4)))),
                entry::LABEL => label = e[2..24].chunks_exact(2).take(usize::from(e[1].min(11))).map(|c| crate::u16_at(c, 0)).collect(),
                _ => {}
            }
        }
        s.bitmap(&bitmap.ok_or(Error::NotExfat("it has no bitmap"))?)?;
        let (place, sum) = letters.ok_or(Error::NotExfat("it has no table of letters"))?;
        if place.size > 2 * 0x1_0000 {
            return Err(Error::NotExfat("the length of its table of letters"));
        }
        let mut b = vec![0u8; place.size as usize];
        let at = s.rows(&place)?;
        s.bytes(&at, 0, &mut b)?;
        let up = Upcase::read(&b, sum)?;
        Ok(Fs { s, up, options, folders: BTreeMap::new(), names: 0, rows: BTreeMap::new(), only_read, marked: false, label })
    }

    /// Why nothing is written to it.
    pub fn only_read(&self) -> Option<&'static str> {
        self.only_read
    }

    /// It was not put away the last time, or a repair is due.
    pub fn was_dirty(&self) -> bool {
        self.s.g.flags & VOLUME_DIRTY != 0
    }

    pub fn label(&self) -> String {
        String::from_utf16_lossy(&self.label)
    }

    pub fn usage(&self) -> Usage {
        Usage { cluster: self.s.g.cluster, clusters: self.s.g.clusters, free: self.s.free }
    }

    /// For tests: folders, names and rows remembered.
    pub fn kept(&self) -> (usize, usize, usize) {
        (self.folders.len(), self.names, self.rows.len())
    }

    fn stop(&mut self, why: &'static str) {
        self.only_read = self.only_read.or(Some(why));
    }

    /// One call: what is broken ends the writing.
    fn call<T>(&mut self, f: impl FnOnce(&mut Fs<D>) -> Result<T>) -> Result<T> {
        if self.names > NAMES_MOST {
            self.folders.clear();
            self.names = 0;
        }
        let r = f(self);
        if let Err(Error::Corrupt(why)) = r {
            self.stop(why);
        }
        r
    }

    /// Before the first change after a sync: the disk says that it is being changed.
    fn changing<T>(&mut self, f: impl FnOnce(&mut Fs<D>) -> Result<T>) -> Result<T> {
        if self.only_read.is_some() {
            return Err(Error::ReadOnly);
        }
        self.call(|fs| {
            if !fs.marked {
                fs.mark(true)?;
                fs.s.d.flush()?;
                fs.marked = true;
            }
            f(fs)
        })
    }

    fn mark(&mut self, dirty: bool) -> Result<()> {
        let mut b = vec![0u8; self.s.g.sector as usize];
        self.s.d.read(0, &mut b)?;
        let flags = if dirty { self.s.g.flags | VOLUME_DIRTY } else { self.s.g.flags };
        b[FLAGS_AT..FLAGS_AT + 2].copy_from_slice(&flags.to_le_bytes());
        self.s.d.write(0, &b)?;
        Ok(())
    }

    // ---- folders ------------------------------------------------------------------------------------------------------

    fn load(&mut self, first: u32, stream: Stream, above: Option<(u32, Name)>) -> Result<()> {
        if let Some(f) = self.folders.get(&first) {
            // The same clusters met by another way: a folder in two places, or in itself.
            return if f.above == above { Ok(()) } else { Err(Error::Corrupt("a folder that is in two places")) };
        }
        if stream.size > FOLDER_MOST {
            return Err(Error::Corrupt("a folder larger than one can be"));
        }
        let mut stream = stream;
        let rows = if above.is_none() {
            let (rows, n) = self.s.chain(first, FOLDER_MOST / u64::from(self.s.g.cluster))?;
            stream.size = n * u64::from(self.s.g.cluster);
            rows
        } else {
            self.s.rows(&stream)?
        };
        let mut f = Folder { above, stream, rows, names: BTreeMap::new(), end: 0, holes: BTreeMap::new() };
        let (mut at, mut e) = (0u64, [0u8; SIZE]);
        let mut broken = None;
        let mut set = Vec::new();
        while at + SIZE as u64 <= f.stream.size {
            self.s.folder(&f.rows, at, &mut e)?;
            let mut len = SIZE;
            match e[0] {
                0 => break,
                t if t & IN_USE == 0 => hole(&mut f.holes, at, SIZE as u64),
                entry::FILE => {
                    set.clear();
                    set.resize((usize::from(e[1]) + 1) * SIZE, 0);
                    let good = if at + set.len() as u64 <= f.stream.size {
                        self.s.folder(&f.rows, at, &mut set)?;
                        entry::parse(&set, self.options.minutes_east)
                    } else {
                        None
                    };
                    match good {
                        Some(s) => {
                            len = set.len();
                            let key = self.up.up(&s.name);
                            if f.names.insert(key, Item::new(s, at, len)).is_some() {
                                broken = Some("two files of one name");
                            }
                            if f.names.len() > NAMES_MOST {
                                return Err(Error::TooLarge);
                            }
                        }
                        None => broken = Some("the entries of a file are broken"),
                    }
                }
                // What is of the volume, and what a program may pass over (6.2.1.2); a second entry whose first is broken was told of.
                entry::BITMAP | entry::UPCASE | entry::LABEL => {}
                t if t & 0x60 == 0 => broken = Some("it holds what this program does not know"),
                _ => {}
            }
            at += len as u64;
        }
        f.end = at;
        if let Some(why) = broken {
            self.stop(why);
        }
        self.names += f.names.len();
        self.folders.insert(first, f);
        Ok(())
    }

    /// The folder a path names, read, by its first cluster.
    fn folder<'p>(&mut self, names: impl Iterator<Item = &'p str>) -> Result<u32> {
        let mut at = self.s.g.root;
        self.load(at, Stream { first: at, ..Stream::default() }, None)?;
        for n in names {
            let key = self.up.up(&units(n).map_err(|_| Error::NotFound)?);
            let item = self.folders[&at].names.get(&key).ok_or(Error::NotFound)?;
            if !item.folder() {
                return Err(Error::NotADirectory);
            }
            let s = item.stream;
            if s.first == 0 {
                return Err(Error::Corrupt("a folder without a place"));
            }
            self.load(s.first, s, Some((at, key)))?;
            at = s.first;
        }
        Ok(at)
    }

    /// The folder `path` is in, its name as written and as compared. The root has no name.
    fn above(&mut self, path: &str) -> Result<(u32, Name, Name)> {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let (last, up) = parts.split_last().ok_or(Error::Invalid)?;
        let f = self.folder(up.iter().copied())?;
        let name = units(last)?;
        let key = self.up.up(&name);
        Ok((f, name, key))
    }

    fn item(&mut self, path: &str) -> Result<(u32, Name, Item)> {
        let (f, _, key) = self.above(path).map_err(|e| if e == Error::BadName { Error::NotFound } else { e })?;
        let i = self.folders[&f].names.get(&key).ok_or(Error::NotFound)?.clone();
        Ok((f, key, i))
    }

    fn file(&mut self, path: &str) -> Result<(u32, Name, Item)> {
        if is_root(path) {
            return Err(Error::IsADirectory);
        }
        let r = self.item(path)?;
        if r.2.folder() { Err(Error::IsADirectory) } else { Ok(r) }
    }

    /// A folder it is certain to have read.
    fn at(&mut self, f: u32) -> Result<&mut Folder> {
        self.folders.get_mut(&f).ok_or(Error::Corrupt("a folder that is not there"))
    }

    /// Room for `len` bytes of entries in a folder; it grows when there is none.
    fn room(&mut self, f: u32, len: u64) -> Result<u64> {
        let one = u64::from(self.s.g.cluster);
        let fo = self.at(f)?;
        if fo.end + len <= fo.stream.size {
            return Ok(fo.end);
        }
        if let Some((&at, _)) = fo.holes.iter().find(|(_, n)| **n >= len) {
            return Ok(at);
        }
        let (mut stream, mut rows, end, above) = (fo.stream, fo.rows.clone(), fo.end, fo.above.clone());
        let to = self.s.g.span(end + len);
        if to * one > FOLDER_MOST {
            return Err(Error::NoSpace);
        }
        let was = count(&rows);
        self.grow(&mut stream, &mut rows, to, above.is_none())?;
        let new = tail(&rows, was);
        self.s.empty(&new);
        stream.size = to * one;
        stream.valid = stream.size;
        if let Some((up, key)) = above {
            self.change(up, &key, stream, None)?;
        }
        let fo = self.at(f)?;
        (fo.stream, fo.rows) = (stream, rows);
        Ok(end)
    }

    /// Entries written at a place [`Fs::room`] gave.
    fn put(&mut self, f: u32, at: u64, set: &[u8], key: Name) -> Result<()> {
        let east = self.options.minutes_east;
        let fo = self.folders.get_mut(&f).ok_or(Error::Corrupt("a folder that is not there"))?;
        let after = at + set.len() as u64;
        if at == fo.end && after < fo.stream.size {
            // Whoever wrote the folder may have left something after its end mark: the end stays one.
            self.s.write_folder(&fo.rows, after, &[0; SIZE])?;
        }
        self.s.write_folder(&fo.rows, at, set)?;
        if at == fo.end {
            fo.end = after;
        } else if let Some(n) = fo.holes.remove(&at)
            && n > set.len() as u64
        {
            fo.holes.insert(after, n - set.len() as u64);
        }
        let s = entry::parse(set, east).ok_or(Error::BadName)?;
        fo.names.insert(key, Item::new(s, at, set.len()));
        self.names += 1;
        Ok(())
    }

    fn set(&mut self, f: u32, key: &Name) -> Result<(u64, Vec<u8>)> {
        let fo = self.folders.get(&f).ok_or(Error::Corrupt("a folder that is not there"))?;
        let i = fo.names.get(key).ok_or(Error::NotFound)?;
        if i.strange {
            return Err(Error::ReadOnly);
        }
        let (at, mut b) = (i.at, vec![0u8; i.len]);
        self.s.folder(&fo.rows, at, &mut b)?;
        Ok((at, b))
    }

    /// The entries of one name say where its bytes are now.
    fn change(&mut self, f: u32, key: &Name, stream: Stream, t: Option<Time>) -> Result<()> {
        let (at, mut b) = self.set(f, key)?;
        entry::change(&mut b, &stream, t, self.options.minutes_east);
        let fo = self.folders.get_mut(&f).ok_or(Error::Corrupt("a folder that is not there"))?;
        self.s.write_folder(&fo.rows, at, &b)?;
        if let Some(i) = fo.names.get_mut(key) {
            i.stream = stream;
            i.modified = t.unwrap_or(i.modified);
        }
        Ok(())
    }

    fn take_out(&mut self, f: u32, key: &Name) -> Result<()> {
        let (at, mut b) = self.set(f, key)?;
        b.iter_mut().step_by(SIZE).for_each(|t| *t &= !IN_USE);
        let fo = self.folders.get_mut(&f).ok_or(Error::Corrupt("a folder that is not there"))?;
        self.s.write_folder(&fo.rows, at, &b)?;
        hole(&mut fo.holes, at, b.len() as u64);
        fo.names.remove(key);
        self.names -= 1;
        Ok(())
    }

    // ---- clusters -----------------------------------------------------------------------------------------------------

    /// More clusters for a file or folder, `to` in all. The root has no size to tell its end: its chain grows only once they are empty.
    fn grow(&mut self, st: &mut Stream, rows: &mut Rows, to: u64, root: bool) -> Result<()> {
        let need = to.saturating_sub(count(rows));
        if need == 0 {
            return Ok(());
        }
        let last = rows.last().map(|r| r.0 + r.1 - 1);
        if !st.row && last.is_some_and(|l| self.s.is_late(l)) {
            // The entry on the disk still counts on the longer chain.
            self.s.sync()?;
        }
        let new = match self.s.take(need, last) {
            // What was deleted since the last sync is free after one.
            Err(Error::NoSpace) if self.s.leaves() => {
                self.s.sync()?;
                self.s.take(need, last)?
            }
            r => r?,
        };
        let mut all = rows.clone();
        new.iter().for_each(|&(c, n)| add(&mut all, c, n));
        let one_row = all.len() == 1;
        let linked = match last {
            None if one_row => Ok(()),
            _ if st.row && one_row => Ok(()),
            // From here the FAT tells its clusters, all of them.
            None => self.s.link_rows(&all),
            Some(_) if st.row => self.s.link_rows(&all),
            Some(l) if root => {
                self.s.link_late(l, new[0].0);
                self.s.link_rows(&new)
            }
            Some(l) => {
                let mut from = vec![(l, 1)];
                new.iter().for_each(|&(c, n)| add(&mut from, c, n));
                self.s.link_rows(&from)
            }
        };
        if let Err(e) = linked {
            self.s.undo(&new);
            return Err(e);
        }
        st.row = if last.is_none() { one_row } else { st.row && one_row };
        st.first = all[0].0;
        *rows = all;
        Ok(())
    }

    fn rows_of(&mut self, s: &Stream) -> Result<Rows> {
        if s.row {
            return self.s.rows(s);
        }
        if let Some(r) = self.rows.get(&s.first)
            && count(r) == self.s.g.span(s.size)
        {
            return Ok(r.clone());
        }
        let r = self.s.rows(s)?;
        self.keep(s, &r);
        Ok(r)
    }

    fn keep(&mut self, s: &Stream, r: &Rows) {
        if s.row || s.first == 0 {
            self.rows.remove(&s.first);
            return;
        }
        if self.rows.len() >= ROWS_KEPT {
            self.rows.clear();
        }
        self.rows.insert(s.first, r.clone());
    }

    // ---- the calls ----------------------------------------------------------------------------------------------------

    pub fn stat(&mut self, path: &str) -> Result<Found> {
        if is_root(path) {
            return Ok(Found { folder: true, size: 0, modified: Time(0), attributes: DIRECTORY });
        }
        self.call(|fs| fs.item(path).map(|i| i.2.found()))
    }

    /// `most` names of a folder after the first `from`, and whether there are more. A name that is not Unicode is left out.
    pub fn list(&mut self, path: &str, from: usize, most: usize) -> Result<(Vec<(String, Found)>, bool)> {
        self.call(|fs| {
            let f = fs.folder(path.split('/').filter(|p| !p.is_empty()))?;
            let all = &fs.folders[&f].names;
            let mut some: Vec<(String, Found)> =
                all.values().filter_map(|i| String::from_utf16(&i.name).ok().map(|n| (n, i.found()))).skip(from).take(most + 1).collect();
            let more = some.len() > most;
            some.truncate(most);
            Ok((some, more))
        })
    }

    pub fn read(&mut self, path: &str, at: u64, out: &mut [u8]) -> Result<usize> {
        self.call(|fs| {
            let s = fs.file(path)?.2.stream;
            let n = s.size.saturating_sub(at).min(out.len() as u64) as usize;
            let written = s.valid.saturating_sub(at).min(n as u64) as usize;
            if written > 0 {
                let rows = fs.rows_of(&s)?;
                fs.s.bytes(&rows, at, &mut out[..written])?;
            }
            out[written..n].fill(0);
            Ok(n)
        })
    }

    pub fn write(&mut self, path: &str, at: u64, data: &[u8], t: Time) -> Result<()> {
        let end = at.checked_add(data.len() as u64).ok_or(Error::NoSpace)?;
        self.changing(|fs| {
            let (f, key, i) = fs.file(path)?;
            if i.strange {
                return Err(Error::ReadOnly);
            }
            if data.is_empty() {
                return Ok(());
            }
            let mut s = i.stream;
            let mut rows = fs.rows_of(&s)?;
            if end > s.size {
                fs.grow(&mut s, &mut rows, fs.s.g.span(end), false)?;
                s.size = end;
                fs.keep(&s, &rows);
            }
            let r = (|| {
                if at > s.valid {
                    fs.s.write_bytes(&rows, s.valid, None, at - s.valid)?;
                }
                fs.s.write_bytes(&rows, at, Some(data), data.len() as u64)
            })();
            if r.is_ok() {
                s.valid = s.valid.max(end);
            }
            // Also when it failed: the clusters taken are the file's.
            fs.change(f, &key, s, Some(t))?;
            r
        })
    }

    pub fn truncate(&mut self, path: &str, size: u64, t: Time) -> Result<()> {
        self.changing(|fs| {
            let (f, key, i) = fs.file(path)?;
            if i.strange {
                return Err(Error::ReadOnly);
            }
            let mut s = i.stream;
            let rows = fs.rows_of(&s)?;
            let to = fs.s.g.span(size);
            if to > count(&rows) {
                let mut rows = rows;
                fs.grow(&mut s, &mut rows, to, false)?;
                (s.size, s.valid) = (size, s.valid.min(size));
                fs.keep(&s, &rows);
                return fs.change(f, &key, s, Some(t));
            }
            let gone = tail(&rows, to);
            fs.s.give(&gone, false)?;
            if !gone.is_empty() {
                fs.rows.remove(&s.first);
                let kept = head(&rows, to);
                match kept.last() {
                    None => (s.first, s.row) = (0, false),
                    Some(&(c, n)) if !s.row => fs.s.link_late(c + n - 1, crate::space::END),
                    _ => {}
                }
            }
            (s.size, s.valid) = (size, s.valid.min(size));
            fs.change(f, &key, s, Some(t))
        })
    }

    pub fn touch(&mut self, path: &str, t: Time) -> Result<()> {
        if is_root(path) {
            return Ok(());
        }
        self.changing(|fs| {
            let (f, key, i) = fs.item(path)?;
            fs.change(f, &key, i.stream, Some(t))
        })
    }

    pub fn create(&mut self, path: &str, folder: bool, t: Time) -> Result<()> {
        if is_root(path) {
            return Err(Error::Exists);
        }
        self.changing(|fs| {
            let (f, name, key) = fs.above(path)?;
            if fs.at(f)?.names.contains_key(&key) {
                return Err(Error::Exists);
            }
            let len = (2 + name.len().div_ceil(15)) * SIZE;
            let at = fs.room(f, len as u64)?;
            let (mut s, mut rows) = (Stream::default(), Rows::new());
            if folder {
                fs.grow(&mut s, &mut rows, 1, false)?;
                fs.s.empty(&rows);
                s.size = u64::from(fs.s.g.cluster);
                s.valid = s.size;
            }
            let b = entry::build(&name, &key, if folder { DIRECTORY } else { entry::ARCHIVE }, &s, t, fs.options.minutes_east);
            fs.put(f, at, &b, key)
        })
    }

    pub fn unlink(&mut self, path: &str) -> Result<()> {
        self.changing(|fs| {
            let (f, key, i) = fs.file(path)?;
            fs.remove(f, &key, &i)
        })
    }

    pub fn rmdir(&mut self, path: &str) -> Result<()> {
        if is_root(path) {
            return Err(Error::Invalid);
        }
        self.changing(|fs| {
            let (f, key, i) = fs.item(path)?;
            fs.is_empty(f, &key, &i)?;
            fs.remove(f, &key, &i)
        })
    }

    fn is_empty(&mut self, f: u32, key: &Name, i: &Item) -> Result<()> {
        if !i.folder() {
            return Err(Error::NotADirectory);
        }
        if i.stream.first == 0 {
            return Ok(());
        }
        self.load(i.stream.first, i.stream, Some((f, key.clone())))?;
        // One that could not be read whole is not empty for certain.
        if self.only_read.is_some() {
            return Err(Error::ReadOnly);
        }
        if self.at(i.stream.first)?.names.is_empty() { Ok(()) } else { Err(Error::NotEmpty) }
    }

    fn remove(&mut self, f: u32, key: &Name, i: &Item) -> Result<()> {
        if i.strange {
            return Err(Error::ReadOnly);
        }
        let rows = self.s.rows(&i.stream)?;
        self.s.give(&rows, i.folder())?;
        self.rows.remove(&i.stream.first);
        if i.folder() {
            self.folders.remove(&i.stream.first);
        }
        self.take_out(f, key)
    }

    /// `to`, when there is one, is replaced, as rename(2) has it.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        if is_root(from) || is_root(to) {
            return Err(Error::Invalid);
        }
        self.changing(|fs| {
            let (a, akey, i) = fs.item(from)?;
            let (b, name, bkey) = fs.above(to)?;
            let same = a == b && akey == bkey;
            if same && name == i.name {
                return Ok(());
            }
            if i.folder() {
                let mut up = Some(b);
                while let Some(f) = up {
                    if f == i.stream.first {
                        return Err(Error::Invalid);
                    }
                    up = fs.at(f)?.above.as_ref().map(|x| x.0);
                }
            }
            let there = if same { None } else { fs.at(b)?.names.get(&bkey).cloned() };
            if let Some(t) = &there {
                match (i.folder(), t.folder()) {
                    (true, _) => fs.is_empty(b, &bkey, t)?,
                    (false, true) => return Err(Error::IsADirectory),
                    _ => {}
                }
            }
            let (_, old) = fs.set(a, &akey)?;
            let new = entry::rename(&old, &name, &bkey);
            let at = fs.room(b, new.len() as u64)?;
            if let Some(t) = there {
                fs.remove(b, &bkey, &t)?;
            }
            if same {
                fs.take_out(a, &akey)?;
                // Its own old place may have become part of the room that was found.
                let at = fs.room(b, new.len() as u64)?;
                return fs.put(b, at, &new, bkey);
            }
            // A place of `remove`'s may have grown into the one found.
            let at = if fs.at(b)?.end == at || fs.at(b)?.holes.contains_key(&at) { at } else { fs.room(b, new.len() as u64)? };
            fs.put(b, at, &new, bkey.clone())?;
            fs.take_out(a, &akey)?;
            if i.folder()
                && let Some(f) = fs.folders.get_mut(&i.stream.first)
            {
                f.above = Some((b, bkey));
            }
            Ok(())
        })
    }

    /// All that was written is on the stick when it answers Ok, and the stick says that it is whole.
    pub fn sync(&mut self) -> Result<()> {
        if !self.marked {
            // Nothing of ours waits; whether the stick is still there is told all the same.
            return Ok(self.s.d.flush()?);
        }
        self.s.sync()?;
        if self.only_read.is_none() {
            self.mark(false)?;
            self.s.d.flush()?;
            self.marked = false;
        }
        Ok(())
    }

    /// For tests: the device.
    pub fn end(mut self) -> (D, Result<()>) {
        let r = self.sync();
        (self.s.d, r)
    }
}

fn is_root(path: &str) -> bool {
    path.bytes().all(|b| b == b'/')
}

/// Entries not in use, as one with those beside them.
fn hole(holes: &mut BTreeMap<u64, u64>, at: u64, len: u64) {
    let (mut at, mut len) = (at, len);
    if let Some((&a, &n)) = holes.range(..at).next_back()
        && a + n == at
    {
        (at, len) = (a, len + n);
    }
    if let Some(n) = holes.remove(&(at + len)) {
        len += n;
    }
    holes.insert(at, len);
}

/// The first `n` clusters of rows, and those after them.
fn head(rows: &Rows, n: u64) -> Rows {
    split(rows, n).0
}
fn tail(rows: &Rows, n: u64) -> Rows {
    split(rows, n).1
}
fn split(rows: &Rows, mut n: u64) -> (Rows, Rows) {
    let (mut a, mut b) = (Rows::new(), Rows::new());
    for &(c, k) in rows {
        let here = n.min(u64::from(k)) as u32;
        if here > 0 {
            a.push((c, here));
        }
        if k > here {
            b.push((c + here, k - here));
        }
        n -= u64::from(here);
    }
    (a, b)
}
