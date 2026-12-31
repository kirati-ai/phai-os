//! The programs of this person's: installed, opened, brought up to date, taken away.
//!
//! What if: it is stopped, the power goes, the disk fills half way (the box appears under its name only when whole; what is half made goes the next time; files brought are gone on
//! from); two at once (one waits its turn: `Busy`); the same program again (it is laid down anew beside the old, then takes its place; its own home stays); a name that is no
//! name (refused); a record broken by hand (the program is passed over, and can be installed again); a program with no entry for a desktop (a command: opened in the terminal).

use crate::catalogue::{plain, App};
use crate::entry::{self, Entry};
use crate::family::{fits, of, Family, ALL};
use crate::{disk, folder, fresh, lists, Home, Trouble, Work};
use phai_bundle::deb::About;
use phai_bundle::debian::{always, Index, Package, TONGUES};
use phai_bundle::place::{self, Limits, Place};
use phai_bundle::pgp::hex;
use phai_json::Value;
use phai_update::web::{Site, Wanted, Way};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// An installed program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Program {
    /// Its package's name, and its box's.
    pub name: String,
    pub family: String,
    pub version: String,
    /// Whether the person let it have the network.
    pub network: bool,
    /// From a file of the person's own, which no list vouches for.
    pub own: bool,
    pub size: u64,
    /// When, in Unix seconds.
    pub when: u64,
    pub entries: Vec<Entry>,
    /// Name, version, SHA-256 of each package in it.
    pub packages: Vec<(String, String, String)>,
}

fn good_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 100 && n.as_bytes()[0].is_ascii_alphanumeric() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
}

impl Program {
    fn json(&self) -> String {
        let s = |v: &str| Value::from(v);
        let list = |v: &[String]| Value::Array(v.iter().map(|x| s(x)).collect());
        let entry = |e: &Entry| {
            Value::object([
                ("id", s(&e.id)),
                ("name", s(&e.name)),
                ("thai", s(&e.thai)),
                ("argv", list(&e.argv)),
                ("icon", s(&e.icon)),
                ("terminal", Value::from(e.terminal)),
                ("windows", list(&e.windows)),
                ("kinds", s(&e.kinds)),
                ("files", s(&e.files)),
            ])
        };
        Value::object([
            ("name", s(&self.name)),
            ("family", s(&self.family)),
            ("version", s(&self.version)),
            ("network", Value::from(self.network)),
            ("own", Value::from(self.own)),
            ("size", Value::from(self.size)),
            ("when", Value::from(self.when)),
            ("entries", Value::Array(self.entries.iter().map(entry).collect())),
            ("packages", Value::Array(self.packages.iter().map(|(a, b, c)| list(&[a.clone(), b.clone(), c.clone()])).collect())),
        ])
        .to_json()
    }

    fn read(text: &str) -> Option<Program> {
        let v = phai_json::parse(text).ok()?;
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        let list = |v: &Value| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect::<Vec<_>>());
        let entry = |v: &Value| {
            Some(Entry {
                id: s(v, "id")?,
                name: s(v, "name")?,
                thai: s(v, "thai")?,
                argv: list(v.get("argv")?).filter(|a| !a.is_empty())?,
                icon: s(v, "icon")?,
                terminal: v.get("terminal")?.as_bool()?,
                windows: list(v.get("windows")?).filter(|a| !a.is_empty())?,
                kinds: s(v, "kinds")?,
                files: s(v, "files")?,
            })
        };
        Some(Program {
            name: s(&v, "name").filter(|n| good_name(n))?,
            family: s(&v, "family")?,
            version: s(&v, "version")?,
            network: v.get("network")?.as_bool()?,
            own: v.get("own")?.as_bool()?,
            size: v.get("size")?.as_u64()?,
            when: v.get("when")?.as_u64()?,
            entries: v.get("entries")?.as_array()?.iter().map(entry).collect::<Option<_>>()?,
            packages: v.get("packages")?.as_array()?.iter().map(|p| list(p).and_then(|l| <[String; 3]>::try_from(l).ok()).map(|[a, b, c]| (a, b, c))).collect::<Option<_>>()?,
        })
    }

    pub fn title(&self) -> &str {
        self.entries.first().map_or(&self.name, |e| if e.thai.is_empty() { &e.name } else { &e.thai })
    }
}

/// All installed, by name.
pub fn installed(h: &Home) -> Vec<Program> {
    let mut v: Vec<Program> = std::fs::read_dir(h.programs()).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| Program::read(&std::fs::read_to_string(e.path()).ok()?)).collect();
    v.sort_by(|a, b| a.title().to_lowercase().cmp(&b.title().to_lowercase()));
    v
}

pub fn one(h: &Home, name: &str) -> Result<Program, Trouble> {
    let no = || Trouble::Unknown(name.into());
    if !good_name(name) {
        return Err(no());
    }
    std::fs::read_to_string(h.programs().join(format!("{name}.json"))).ok().and_then(|t| Program::read(&t)).filter(|p| p.name == name).ok_or_else(no)
}

/// What to install.
#[derive(Debug, Clone)]
pub enum What {
    /// A package of the family's, by its name.
    Named(String),
    /// A .deb of the person's own.
    File(PathBuf),
}

/// All that an install will do, known before it begins.
#[derive(Debug, Clone)]
pub struct Plan {
    pub name: String,
    pub version: String,
    pub about: String,
    pub packages: Vec<Package>,
    /// The person's own file, what it says of itself, its SHA-256.
    pub own: Option<(PathBuf, About, String)>,
    /// Bytes to bring, to lay down, and in all.
    pub bring: u64,
    pub lay: u64,
    pub size: u64,
}

fn sum_of(p: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let (mut f, mut s, mut b) = (std::fs::File::open(p)?, phai_bundle::Sum::new(), vec![0; 1 << 16]);
    loop {
        match f.read(&mut b)? {
            0 => return Ok(hex(&s.finish())),
            n => s.update(&b[..n]),
        }
    }
}

/// The list a package was laid down from before, when the pool still has all of it.
fn kept(h: &Home, sha: &str) -> Option<Vec<place::Entry>> {
    let l = place::read_list(&std::fs::read_to_string(h.packages().join(sha)).ok()?)?;
    place::in_pool(&h.pool(), &l).then_some(l)
}

pub fn plan(h: &Home, i: &Index, what: &What) -> Result<Plan, Trouble> {
    let (name, version, about, own, needs) = match what {
        What::Named(n) => {
            let p = i.get(n).ok_or_else(|| Trouble::Unknown(n.clone()))?;
            (n.clone(), p.version.clone(), p.about.clone(), None, vec![])
        }
        What::File(f) => {
            let said = |e| Trouble::Package(f.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()), e);
            let a = open(f).and_then(|mut r| phai_bundle::look(&mut r)).map_err(said)?;
            if !fits(&a.arch) {
                return Err(Trouble::Machine(a.arch));
            }
            let sha = sum_of(f).map_err(disk(f))?;
            // the family's own file, only brought by hand: as any other of its packages
            match i.get(&a.name).filter(|p| hex(&p.sum) == sha) {
                Some(p) => (a.name.clone(), p.version.clone(), p.about.clone(), None, vec![]),
                None => (a.name.clone(), a.version.clone(), a.about.lines().next().unwrap_or("").to_owned(), Some((f.clone(), a.clone(), sha)), a.needs.clone()),
            }
        }
    };
    if !good_name(&name) {
        return Err(Trouble::Unknown(name));
    }
    let mut first = always(i.way).to_vec();
    if own.is_none() {
        first.push(&name);
    }
    first.extend(TONGUES.iter().filter(|t| i.get(t).is_some()));
    let (mut packages, lacks) = i.whole(&first, &needs, own.as_ref().map(|o| &o.1));
    if !lacks.is_empty() {
        return Err(Trouble::Lacks(lacks));
    }
    // its words in the person's language and what it draws with, when they are packages of their own and can be had
    let beside = phai_bundle::debian::beside(i, &packages, &h.lang);
    if !beside.is_empty() {
        first.extend(beside.iter().map(|w| &w[..]));
        let (more, lacks) = i.whole(&first, &needs, own.as_ref().map(|o| &o.1));
        if lacks.is_empty() {
            packages = more;
        }
    }
    // the program's own last: its files over the others'
    packages.sort_by_key(|p| p.name == name);
    let new: Vec<&Package> = packages.iter().copied().filter(|p| kept(h, &hex(&p.sum)).is_none()).collect();
    let mine = own.as_ref().map_or(0, |o| o.1.unpacked);
    Ok(Plan {
        bring: new.iter().map(|p| p.size).sum(),
        lay: new.iter().map(|p| p.unpacked).sum::<u64>() + mine,
        size: packages.iter().map(|p| p.unpacked).sum::<u64>() + mine,
        packages: packages.into_iter().cloned().collect(),
        name,
        version,
        about,
        own,
    })
}

fn open(f: &Path) -> Result<std::fs::File, phai_bundle::BundleError> {
    use std::io::{Read, Seek};
    let mut r = std::fs::File::open(f)?;
    let mut head = vec![];
    r.by_ref().take(16).read_to_end(&mut head)?;
    phai_bundle::known(&head)?;
    r.rewind()?;
    Ok(r)
}

/// One change at a time.
fn alone(h: &Home) -> Result<std::fs::File, Trouble> {
    folder(&h.data)?;
    let p = h.data.join("lock");
    let f = std::fs::File::options().read(true).write(true).create(true).truncate(false).open(&p).map_err(disk(&p))?;
    match f.try_lock() {
        Ok(()) => Ok(f),
        Err(std::fs::TryLockError::WouldBlock) => Err(Trouble::Busy),
        Err(std::fs::TryLockError::Error(e)) => Err(disk(&p)(e)),
    }
}

/// What an install that was cut short left.
fn sweep(h: &Home) {
    let hidden = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect::<Vec<_>>();
    for p in hidden(h.boxes()) {
        let _ = std::fs::remove_dir_all(p);
    }
    for p in hidden(h.pool()) {
        let _ = std::fs::remove_file(p);
    }
}

/// Room kept free beside what an install needs.
const SPARE: u64 = 128 << 20;

/// Installs what `plan` says, or lays it down anew in the place of the one there.
pub fn install(h: &Home, f: &Family, plan: &Plan, app: Option<&App>, network: bool, said: &dyn Fn(Work), stop: &AtomicBool) -> Result<Program, Trouble> {
    let _alone = alone(h)?;
    shut(h, &plan.name)?;
    sweep(h);
    for d in [h.programs(), h.boxes(), h.pool(), h.packages(), h.icons(), h.entries(), h.cache.join("deb")] {
        folder(&d)?;
    }
    let need = plan.bring + plan.lay + plan.lay / 20 + SPARE;
    if let Some((_, free)) = phai_sys::space(&h.data).filter(|s| s.1 < need) {
        return Err(Trouble::Room(need, free));
    }
    // Brought: only what has never been laid down here.
    let (debs, mut have) = (h.cache.join("deb"), 0);
    let mut ways: Vec<(Site, Way)> = vec![];
    for s in f.sources {
        ways.push((Site::parse(s.url).ok_or_else(|| Trouble::Unknown(s.url.into()))?, Way::sent_on()));
    }
    for p in &plan.packages {
        let sha = hex(&p.sum);
        if kept(h, &sha).is_some() {
            continue;
        }
        let (site, way) = ways.get_mut(p.from).ok_or_else(|| Trouble::Unknown(p.name.clone()))?;
        site.bring(way, &Wanted { file: &p.file, size: p.size, sum: &p.sum }, &debs.join(&sha), &|a, _| said(Work::Bringing(have + a, plan.bring, p.name.clone())), stop)?;
        have += p.size;
    }
    // Laid down beside the old one, then in its place.
    let next = h.boxes().join(".next");
    let bad = |n: &str| { let n = n.to_owned(); move |e| Trouble::Package(n, e) };
    let mut b = Place::new(&next, Limits::default()).map_err(bad(&plan.name))?;
    b.pool = Some(h.pool());
    let all = plan.packages.len() + usize::from(plan.own.is_some());
    let mut mine = vec![];
    for (n, p) in plan.packages.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            return Err(Trouble::Stopped);
        }
        said(Work::Placing(n, all, p.name.clone()));
        let sha = hex(&p.sum);
        b.log.clear();
        match kept(h, &sha) {
            Some(l) => b.again(&l).map_err(bad(&p.name))?,
            None => {
                open(&debs.join(&sha)).and_then(|mut r| phai_bundle::unpack(&mut r, &mut b)).map_err(bad(&p.name))?;
                if let Some(l) = place::write_list(&b.log) {
                    fresh(&h.packages().join(&sha), l.as_bytes())?;
                }
            }
        }
        if p.name == plan.name {
            mine = std::mem::take(&mut b.log);
        }
    }
    let mut packages: Vec<_> = plan.packages.iter().map(|p| (p.name.clone(), p.version.clone(), hex(&p.sum))).collect();
    if let Some((file, a, sha)) = &plan.own {
        said(Work::Placing(all - 1, all, a.name.clone()));
        b.log.clear();
        open(file).and_then(|mut r| phai_bundle::unpack(&mut r, &mut b)).map_err(bad(&a.name))?;
        mine = std::mem::take(&mut b.log);
        packages.push((a.name.clone(), a.version.clone(), sha.clone()));
    }
    b.choose().and_then(|_| b.done()).map_err(bad(&plan.name))?;
    said(Work::Finishing);
    let mut entries = ways_in(&next, &plan.name, &mine);
    if entries.is_empty() {
        let _ = std::fs::remove_dir_all(&next);
        return Err(Trouble::NoProgram(plan.name.clone()));
    }
    // an only entry with no name in Thai takes the family's
    if let ([e], Some(a)) = (&mut entries[..], app) {
        if e.thai.is_empty() {
            e.thai = a.thai.clone();
        }
    }
    let p = Program {
        name: plan.name.clone(),
        family: f.id.into(),
        version: plan.version.clone(),
        network,
        own: plan.own.is_some(),
        size: plan.size,
        when: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        entries,
        packages,
    };
    let (at, old) = (h.boxes().join(&p.name), h.boxes().join(".old"));
    // opened since this began
    shut(h, &p.name)?;
    if at.symlink_metadata().is_ok() {
        std::fs::rename(&at, &old).map_err(disk(&at))?;
    }
    std::fs::rename(&next, &at).map_err(disk(&at))?;
    show(h, f, &p, app)?;
    fresh(&h.programs().join(format!("{}.json", p.name)), p.json().as_bytes())?;
    let _ = std::fs::remove_dir_all(&old);
    for x in &p.packages {
        let _ = std::fs::remove_file(debs.join(&x.2));
    }
    tidy(h);
    // what its first opening would wait for; made again then, if it cannot be now
    #[cfg(target_os = "linux")]
    if let Err(e) = phai_bundle::run::lists(&at) {
        eprintln!("{}: {e}", p.name);
    }
    Ok(p)
}

/// The ways to open a program just laid down in `at`, from the files `mine` of its own package.
fn ways_in(at: &Path, name: &str, mine: &[place::Entry]) -> Vec<Entry> {
    let files: Vec<&str> = mine
        .iter()
        .filter_map(|e| match e {
            place::Entry::File(n, ..) | place::Entry::Same(n, _) | place::Entry::Link(n, _) => Some(n.trim_start_matches("./").trim_start_matches('/')),
            place::Entry::Folder(_) => None,
        })
        .collect();
    let mut v: Vec<Entry> = files
        .iter()
        .filter_map(|n| {
            let id = n.strip_prefix("usr/share/applications/")?.strip_suffix(".desktop").filter(|i| !i.contains('/'))?;
            entry::read(id, &String::from_utf8_lossy(&std::fs::read(at.join(n)).ok()?))
        })
        .take(20)
        .collect();
    v.sort_by(|a, b| a.id.cmp(&b.id));
    if v.is_empty() {
        // a command: the one with the package's name, else its first
        let mut c: Vec<&str> = files.iter().filter_map(|n| ["usr/bin/", "bin/", "usr/games/"].iter().find_map(|d| n.strip_prefix(d))).filter(|n| !n.contains('/')).collect();
        c.sort_by_key(|n| (*n != name, *n));
        v.extend(c.first().map(|n| Entry { id: (*n).into(), name: name.into(), argv: vec![(*n).into(), entry::FILES.into()], terminal: true, windows: vec![(*n).into()], kinds: "Utility;".into(), ..Entry::default() }));
    }
    v
}

/// A picture for the desktop: a PNG large enough of the program's own, else the family's, else a drawing (SVG).
fn picture(at: &Path, name: &str) -> Option<PathBuf> {
    let own = Path::new(name).components().filter(|c| matches!(c, std::path::Component::Normal(_))).collect::<PathBuf>();
    if name.starts_with('/') && !name.contains("..") {
        return Some(at.join(own)).filter(|p| p.is_file());
    }
    let name = [".png", ".svg", ".xpm"].iter().find_map(|x| name.strip_suffix(x)).unwrap_or(name);
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let s = at.join("usr/share");
    ["128x128", "192x192", "256x256", "512x512", "96x96", "64x64", "48x48"].iter().map(|z| s.join(format!("icons/hicolor/{z}/apps/{name}.png"))).chain([s.join(format!("pixmaps/{name}.png"))]).find(|p| p.is_file())
}

fn drawing(at: &Path, name: &str) -> Option<PathBuf> {
    let name = name.strip_suffix(".svg").unwrap_or(name);
    (!name.is_empty() && !name.contains('/')).then(|| at.join(format!("usr/share/icons/hicolor/scalable/apps/{name}.svg"))).filter(|p| p.is_file())
}

/// Its way number `n` on the person's desktop, by name: what the desktop knows its windows by too (`PHAI_PROGRAM`).
pub fn entry_name(name: &str, n: usize) -> String {
    format!("phai-universal.{name}.{n}")
}

fn entry_file(h: &Home, name: &str, n: usize) -> PathBuf {
    h.entries().join(entry_name(name, n) + ".desktop")
}

/// Puts the program on the person's desktop: its pictures and entries, those of before gone.
fn show(h: &Home, f: &Family, p: &Program, app: Option<&App>) -> Result<(), Trouble> {
    hide(h, &p.name);
    let at = h.boxes().join(&p.name);
    for (n, e) in p.entries.iter().enumerate() {
        let from = picture(&at, &e.icon).or_else(|| app.and_then(|a| lists::icon(h, f, &a.icon))).or_else(|| drawing(&at, &e.icon));
        let icon = from.and_then(|x| {
            let to = h.icons().join(format!("{}.{n}.{}", p.name, if x.extension().is_some_and(|x| x == "svg") { "svg" } else { "png" }));
            std::fs::copy(&x, &to).ok()?;
            to.to_str().map(str::to_owned)
        });
        fresh(&entry_file(h, &p.name, n), entry::write(e, &p.name, n, icon.as_deref().unwrap_or(""), (&plain(&p.version, 100), if p.own { "" } else { f.name }, p.size)).as_bytes())?;
    }
    Ok(())
}

/// Takes the program's entries and pictures off the desktop.
fn hide(h: &Home, name: &str) {
    for n in 0..20 {
        let _ = std::fs::remove_file(entry_file(h, name, n));
        for x in ["png", "svg"] {
            let _ = std::fs::remove_file(h.icons().join(format!("{name}.{n}.{x}")));
        }
    }
}

/// The pool without what no box has any more, and the lists of packages no program has.
fn tidy(h: &Home) {
    let used: std::collections::HashSet<String> = installed(h).into_iter().flat_map(|p| p.packages.into_iter().map(|x| x.2)).collect();
    for e in std::fs::read_dir(h.packages()).into_iter().flatten().flatten() {
        if e.file_name().to_str().is_none_or(|n| !used.contains(n)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        for e in std::fs::read_dir(h.pool()).into_iter().flatten().flatten() {
            if e.metadata().is_ok_and(|m| m.is_file() && m.nlink() == 1) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Whether a process of program `name` is running: by the entry its room was opened with (`PHAI_PROGRAM`), which its children have too. `proc`: `/proc`; a
/// process of another person's, or gone by now, cannot be read and is none.
pub fn is_open(proc: &Path, name: &str) -> bool {
    let its = format!("PHAI_PROGRAM=phai-universal.{name}.");
    let one = |environ: Vec<u8>| environ.split(|&b| b == 0).any(|v| v.strip_prefix(its.as_bytes()).is_some_and(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit)));
    let all = std::fs::read_dir(proc).into_iter().flatten().flatten().filter(|d| d.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())));
    all.filter_map(|d| std::fs::read(d.path().join("environ")).ok()).any(one)
}

/// It is not open, or why it is left as it is.
fn shut(h: &Home, name: &str) -> Result<(), Trouble> {
    match is_open(Path::new("/proc"), name) {
        true => Err(Trouble::Open(one(h, name).map_or_else(|_| name.to_owned(), |p| p.title().to_owned()))),
        false => Ok(()),
    }
}

/// Takes a program away: its box, its own home with its settings, its pictures and entries. What the person made with it, in their folders of work, stays.
/// Not while it is open. What they saved in the program's own home goes to their documents first: where to, when there was any.
pub fn remove(h: &Home, name: &str) -> Result<Option<PathBuf>, Trouble> {
    if !good_name(name) {
        return Err(Trouble::Unknown(name.into()));
    }
    let _alone = alone(h)?;
    let (at, record) = (h.boxes().join(name), h.programs().join(format!("{name}.json")));
    if at.symlink_metadata().is_err() && record.symlink_metadata().is_err() {
        return Err(Trouble::Unknown(name.into()));
    }
    shut(h, name)?;
    sweep(h);
    // what it saved and had not been written back yet is the person's
    let (own, notes) = (h.home.join(".local/share/phai-boxes").join(name), h.lent(name));
    crate::lend::finish(&own.join("home"), &notes, name);
    let title = one(h, name).map_or_else(|_| name.to_owned(), |p| p.title().to_owned());
    let moved = rescue(h, &own.join("home"), &title)?;
    hide(h, name);
    let gone = |p: &Path| match std::fs::remove_dir_all(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(disk(p)(e)),
        _ => Ok(()),
    };
    // Out of its name in one step; then it is no longer there, whenever this is cut short.
    let away = h.boxes().join(".gone");
    if at.symlink_metadata().is_ok() {
        std::fs::rename(&at, &away).map_err(disk(&at))?;
    }
    let _ = std::fs::remove_file(&record);
    gone(&away)?;
    gone(&own)?;
    gone(&notes)?;
    #[cfg(target_os = "linux")]
    phai_bundle::run::forget(name);
    tidy(h);
    Ok(moved)
}

/// What was saved in the program's own home, `own`, moved to a folder `title` of their documents. Nothing is taken off when it cannot be.
fn rescue(h: &Home, own: &Path, title: &str) -> Result<Option<PathBuf>, Trouble> {
    let (docs, works) = documents(h);
    let works: Vec<&str> = works.iter().map(|w| &w[..]).collect();
    crate::rescue::all(own, &docs, &works, title).map_err(disk(&docs))
}

/// The person's documents, and the names in a program's home where the folders of work are laid.
fn documents(h: &Home) -> (PathBuf, Vec<String>) {
    let home = h.home.to_string_lossy();
    let works = phai_box::room::work_folders(&home, &std::fs::read_to_string(h.home.join(".config/user-dirs.dirs")).unwrap_or_default());
    let firsts = works.iter().filter_map(|w| w[home.trim_end_matches('/').len()..].split('/').nth(1)).map(str::to_owned).collect();
    (works.first().map_or_else(|| h.home.join("Documents"), PathBuf::from), firsts)
}

/// Files saved in the home of a program that has been closed, moved to the person's documents, where they look: by their new names. None while it is open:
/// what is in its hands stays there.
pub fn gather(h: &Home, name: &str) -> Result<Vec<PathBuf>, Trouble> {
    if !good_name(name) {
        return Err(Trouble::Unknown(name.into()));
    }
    if is_open(Path::new("/proc"), name) {
        return Ok(Vec::new());
    }
    let docs = documents(h).0;
    crate::rescue::files(&h.home.join(".local/share/phai-boxes").join(name).join("home"), &docs).map_err(disk(&docs))
}

/// Lets a program have the network, or not; from the next time it is opened.
pub fn network(h: &Home, name: &str, on: bool) -> Result<(), Trouble> {
    let _alone = alone(h)?;
    let p = Program { network: on, ..one(h, name)? };
    fresh(&h.programs().join(format!("{name}.json")), p.json().as_bytes())
}

/// The family the person looked at last; the first when they chose none.
pub fn last(h: &Home) -> &'static Family {
    std::fs::read_to_string(h.data.join("family")).ok().and_then(|f| of(f.trim())).unwrap_or(ALL[0])
}

pub fn remember(h: &Home, f: &Family) -> Result<(), Trouble> {
    folder(&h.data)?;
    fresh(&h.data.join("family"), f.id.as_bytes())
}

/// The families whose programs are installed.
pub fn families(h: &Home) -> Vec<&'static Family> {
    let here = installed(h);
    ALL.into_iter().filter(|f| here.iter().any(|p| p.family == f.id && !p.own)).collect()
}

/// Those of the family's installed programs that would not be laid down as they are now: a newer version of it, or of what it needs.
pub fn newer(h: &Home, f: &Family, i: &Index) -> Vec<(Program, Plan)> {
    installed(h)
        .into_iter()
        .filter(|p| p.family == f.id && !p.own)
        .filter_map(|p| {
            let new = plan(h, i, &What::Named(p.name.clone())).ok()?;
            let mut a: Vec<&str> = p.packages.iter().map(|x| &x.2[..]).collect();
            let b: Vec<String> = new.packages.iter().map(|x| hex(&x.sum)).collect();
            let mut b: Vec<&str> = b.iter().map(|x| &x[..]).collect();
            a.sort_unstable();
            b.sort_unstable();
            (a != b).then_some((p, new))
        })
        .collect()
}

/// What to start for way `n` of a program with `files`: its box, whether it has the network, the command line.
pub fn start(h: &Home, name: &str, n: usize, files: &[String]) -> Result<(PathBuf, bool, Vec<String>), Trouble> {
    let p = one(h, name)?;
    let e = p.entries.get(n).ok_or_else(|| Trouble::NoProgram(name.into()))?;
    Ok((h.boxes().join(name), p.network, entry::line(&e.argv, files)))
}
