//! What every command shares: its options, its words on stderr, its output with every failed write told, sizes and counts.

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};

/// Asked wrongly: an option not known, an operand missing.
pub const USAGE: i32 = 2;

static THAI: AtomicBool = AtomicBool::new(false);

/// `--th` was given: people's words in Thai (the text console cannot draw it, so English without it).
pub fn thai() -> bool {
    THAI.load(Ordering::Relaxed)
}
pub fn set_thai() {
    THAI.store(true, Ordering::Relaxed);
}

/// A name's bytes: names are bytes, never text that must be UTF-8.
pub fn bytes(s: &OsStr) -> &[u8] {
    s.as_encoded_bytes()
}

pub fn os(b: &[u8]) -> OsString {
    #[cfg(unix)]
    {
        std::os::unix::ffi::OsStringExt::from_vec(b.to_vec())
    }
    #[cfg(not(unix))]
    {
        OsString::from(String::from_utf8_lossy(b).into_owned())
    }
}

/// A name in a message: what would move a terminal's caret is shown as `?`.
pub fn shown(b: &[u8]) -> String {
    String::from_utf8_lossy(b).chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// An error in the system's own words, without Rust's "(os error 2)".
pub fn why(e: &io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// One line on stderr, the command's name before it.
pub fn say(cmd: &str, words: &str) {
    let _ = io::stderr().write_all(format!("{cmd}: {words}\n").as_bytes());
}

/// `name: why`, the way every command tells of a file it could not do.
pub fn say_of(cmd: &str, name: &[u8], e: &io::Error) {
    say(cmd, &format!("{}: {}", shown(name), why(e)));
}

pub fn usage(cmd: &str, en: &str, th: &str) -> i32 {
    if thai() {
        say(cmd, &format!("{th} (ดูวิธีใช้: {cmd} --help --th)"));
    } else {
        say(cmd, &format!("{en} (try '{cmd} --help')"));
    }
    USAGE
}

pub fn missing(cmd: &str) -> i32 {
    usage(cmd, "an operand is missing", "ยังไม่ได้บอกว่าทำกับอะไร")
}

/// The options given, in their order, and what is left.
#[derive(Debug, Default)]
pub struct Parsed {
    pub opts: Vec<(char, Vec<u8>)>,
    pub rest: Vec<OsString>,
}

impl Parsed {
    pub fn has(&self, c: char) -> bool {
        self.opts.iter().any(|o| o.0 == c)
    }
    /// The last value given to `c`.
    pub fn value(&self, c: char) -> Option<&[u8]> {
        self.opts.iter().rev().find(|o| o.0 == c).map(|o| o.1.as_slice())
    }
    /// Which of these came last.
    pub fn last_of(&self, set: &str) -> Option<char> {
        self.opts.iter().rev().map(|o| o.0).find(|c| set.contains(*c))
    }
}

/// How a command's options are written: `short` as getopt(3) has it (`n:` takes a value, `i::` one only when it is
/// joined), `long` with the letter each stands for (`name=` takes a value,
/// `name?` one only after a `=`; for any other a `=` is an error).
pub struct Spec {
    pub short: &'static str,
    pub long: &'static [(&'static str, char)],
    /// Options end at the first operand (a command that runs another: its options are not ours).
    pub first: bool,
}

/// Reads the options, or answers the code to end with: `--help` shown (0), one not known told with a word of help (2).
pub fn options(cmd: &str, args: &[OsString], spec: &Spec) -> Result<Parsed, i32> {
    let takes = |c: char| -> Option<usize> {
        let mut it = spec.short.char_indices().filter(|(_, x)| *x != ':');
        it.find(|(_, x)| *x == c).map(|(i, x)| spec.short[i + x.len_utf8()..].chars().take_while(|c| *c == ':').count())
    };
    let mut p = Parsed::default();
    let mut help = false;
    let mut i = 0;
    while i < args.len() {
        let a = bytes(&args[i]);
        i += 1;
        if a == b"--" {
            p.rest.extend(args[i..].iter().cloned());
            break;
        }
        if let Some(l) = a.strip_prefix(b"--") {
            let (name, val) = match l.iter().position(|&b| b == b'=') {
                Some(e) => (&l[..e], Some(&l[e + 1..])),
                None => (l, None),
            };
            if name == b"th" && val.is_none() {
                set_thai();
                continue;
            }
            if name == b"help" && val.is_none() {
                help = true;
                continue;
            }
            let found = spec.long.iter().find(|(n, _)| n.trim_end_matches(['=', '?']).as_bytes() == name);
            let Some(&(n, c)) = found else {
                return Err(usage(cmd, &format!("unknown option '--{}'", shown(name)), &format!("ไม่รู้จักตัวเลือก '--{}'", shown(name))));
            };
            let v = match (n.ends_with('='), val) {
                (false, Some(_)) if !n.ends_with('?') => {
                    return Err(usage(cmd, &format!("'--{}' takes no value", shown(name)), &format!("'--{}' ไม่รับค่า", shown(name))));
                }
                (_, Some(v)) => v.to_vec(),
                (true, None) => {
                    let Some(v) = args.get(i) else { return Err(needs(cmd, &format!("--{}", shown(name)))) };
                    i += 1;
                    bytes(v).to_vec()
                }
                (false, None) => Vec::new(),
            };
            p.opts.push((c, v));
            continue;
        }
        if a.len() < 2 || a[0] != b'-' {
            p.rest.push(args[i - 1].clone());
            if spec.first {
                p.rest.extend(args[i..].iter().cloned());
                break;
            }
            continue;
        }
        let mut j = 1;
        while j < a.len() {
            let c = char::from(a[j]);
            j += 1;
            match takes(c).filter(|_| c.is_ascii() && c != ':') {
                None => {
                    let c = shown(&a[j - 1..j]);
                    return Err(usage(cmd, &format!("unknown option '-{c}'"), &format!("ไม่รู้จักตัวเลือก '-{c}'")));
                }
                Some(0) => p.opts.push((c, Vec::new())),
                Some(n) => {
                    let v = if j < a.len() || n == 2 {
                        a[j..].to_vec()
                    } else {
                        let Some(v) = args.get(i) else { return Err(needs(cmd, &format!("-{c}"))) };
                        i += 1;
                        bytes(v).to_vec()
                    };
                    p.opts.push((c, v));
                    break;
                }
            }
        }
    }
    if help {
        return Err(crate::help::show(cmd));
    }
    Ok(p)
}

fn needs(cmd: &str, opt: &str) -> i32 {
    usage(cmd, &format!("option '{opt}' needs a value"), &format!("ตัวเลือก '{opt}' ต้องมีค่าตามหลัง"))
}

/// What a command writes, held back in pieces. A write that fails (the disk is full) ends the program with 1 and says why:
/// never 0 with half of it written. A pipe whose reader has gone ends it quietly (SIGPIPE, main.rs).
pub struct Out {
    cmd: &'static str,
    to: Box<dyn Write>,
    held: Vec<u8>,
    /// What to take away when it cannot be written: a new file half made.
    undo: Option<Box<dyn Fn()>>,
}

impl Out {
    pub fn new(cmd: &'static str) -> Out {
        #[cfg(unix)]
        let to: Box<dyn Write> = {
            use std::os::fd::AsFd;
            match io::stdout().as_fd().try_clone_to_owned() {
                Ok(f) => Box::new(std::fs::File::from(f)),
                Err(_) => Box::new(io::stdout()),
            }
        };
        #[cfg(not(unix))]
        let to: Box<dyn Write> = Box::new(io::stdout());
        Out { cmd, to, held: Vec::with_capacity(64 * 1024), undo: None }
    }

    pub fn to_file(cmd: &'static str, f: std::fs::File) -> Out {
        Out { cmd, to: Box::new(f), held: Vec::with_capacity(64 * 1024), undo: None }
    }

    pub fn or(mut self, undo: impl Fn() + 'static) -> Out {
        self.undo = Some(Box::new(undo));
        self
    }

    pub fn put(&mut self, b: &[u8]) {
        if self.held.len() + b.len() > 64 * 1024 {
            self.flush();
        }
        if b.len() >= 64 * 1024 {
            let r = self.to.write_all(b);
            self.check(r);
        } else {
            self.held.extend_from_slice(b);
        }
    }

    pub fn line(&mut self, b: &[u8]) {
        self.put(b);
        self.put(b"\n");
    }

    pub fn flush(&mut self) {
        if !self.held.is_empty() {
            let r = self.to.write_all(&self.held);
            self.held.clear();
            self.check(r);
        }
        let r = self.to.flush();
        self.check(r);
    }

    fn check(&self, r: io::Result<()>) {
        if let Err(e) = r {
            if e.kind() != io::ErrorKind::BrokenPipe {
                say(self.cmd, &format!("cannot write: {}", why(&e)));
            }
            if let Some(u) = &self.undo {
                u();
            }
            std::process::exit(1);
        }
    }

    /// All of it written, and the code to end with.
    pub fn done(mut self, code: i32) -> i32 {
        self.flush();
        code
    }
}

impl Write for Out {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.put(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Out::flush(self);
        Ok(())
    }
}

/// A count such as `20`, `4k`, `2M` (b 512, k 1,024, m, g; `kB`, `MB`, `GB` by thousands).
pub fn size(s: &[u8]) -> Option<u64> {
    let n = s.iter().take_while(|b| b.is_ascii_digit()).count();
    if n == 0 {
        return None;
    }
    let v: u64 = std::str::from_utf8(&s[..n]).ok()?.parse().ok()?;
    let by = match &s[n..] {
        b"" | b"c" => 1,
        b"w" => 2,
        b"b" => 512,
        b"k" | b"K" | b"kiB" | b"KiB" => 1 << 10,
        b"m" | b"M" | b"MiB" => 1 << 20,
        b"g" | b"G" | b"GiB" => 1 << 30,
        b"t" | b"T" | b"TiB" => 1u64 << 40,
        b"kB" | b"KB" => 1000,
        b"mB" | b"MB" => 1_000_000,
        b"gB" | b"GB" => 1_000_000_000,
        _ => return None,
    };
    v.checked_mul(by)
}

/// A size people read: `13.6K`, `243M`, `2.0G`; below 1,024 the number itself.
pub fn human(n: u64) -> String {
    if n < 1024 {
        return n.to_string();
    }
    let mut unit = 1u128 << 10;
    let mut name = 0;
    // one rounded up to 1024.0 is said in the next unit
    while (u128::from(n) * 10 + unit / 2) / unit >= 10240 && name < 5 {
        unit <<= 10;
        name += 1;
    }
    let tenths = (u128::from(n) * 10 + unit / 2) / unit;
    format!("{}.{}{}", tenths / 10, tenths % 10, ['K', 'M', 'G', 'T', 'P', 'E'][name])
}

/// How many columns a name takes on a terminal: Thai vowels and tone marks above and below take none, East Asian wide
/// letters two; a byte that is not UTF-8 one (shown as `?`).
pub fn width(b: &[u8]) -> usize {
    b.utf8_chunks().map(|c| c.valid().chars().map(char_width).sum::<usize>() + c.invalid().len()).sum()
}

pub fn char_width(c: char) -> usize {
    match c as u32 {
        0x0300..=0x036F | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x200B..=0x200F | 0xFE00..=0xFE0F | 0xFEFF => 0,
        0x1100..=0x115F
        | 0x2E80..=0x303E
        | 0x3041..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// A name for a terminal: control characters and bytes that are not UTF-8 as `?`.
pub fn plain(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    for c in b.utf8_chunks() {
        out.extend(c.valid().chars().map(|c| if c.is_control() { '?' } else { c }).collect::<String>().into_bytes());
        out.resize(out.len() + c.invalid().len(), b'?');
    }
    out
}

/// A path's last name, as basename(3) has it: `/` for the root, slashes at the end left out.
pub fn last_name(p: &[u8]) -> &[u8] {
    let end = p.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    if end == 0 {
        return if p.is_empty() { b"" } else { b"/" };
    }
    let from = p[..end].iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
    &p[from..end]
}

/// The folder a path's last name is in, as dirname(3) has it.
pub fn folder_of(p: &[u8]) -> &[u8] {
    let end = p.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    if end == 0 {
        return if p.is_empty() { b"." } else { b"/" };
    }
    match p[..end].iter().rposition(|&b| b == b'/') {
        None => b".",
        Some(i) => match p[..i].iter().rposition(|&b| b != b'/') {
            None => b"/",
            Some(e) => &p[..=e],
        },
    }
}

/// `dir/name`, with one slash between.
pub fn join(dir: &[u8], name: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(dir.len() + name.len() + 1);
    v.extend_from_slice(dir);
    if !dir.is_empty() && !dir.ends_with(b"/") {
        v.push(b'/');
    }
    v.extend_from_slice(name);
    v
}

/// A question on stderr, its answer a line of stdin: yes only when it begins with y or Y. Read byte by byte, so what
/// comes after the line is left for whoever reads next.
pub fn ask(cmd: &str, words: &str) -> bool {
    let _ = io::stderr().write_all(format!("{cmd}: {words}? ").as_bytes());
    let mut first = None;
    let mut b = [0u8; 1];
    loop {
        match io::Read::read(&mut stdin_raw(), &mut b) {
            Ok(1) if b[0] != b'\n' => {
                first.get_or_insert(b[0]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            _ => break,
        }
    }
    matches!(first, Some(b'y' | b'Y'))
}

/// stdin with nothing held back between two reads.
#[cfg(unix)]
pub fn stdin_raw() -> std::fs::File {
    use std::os::fd::AsFd;
    match io::stdin().as_fd().try_clone_to_owned() {
        Ok(f) => std::fs::File::from(f),
        Err(e) => {
            say("phai-tools", &format!("stdin: {}", why(&e)));
            std::process::exit(1)
        }
    }
}
#[cfg(not(unix))]
pub fn stdin_raw() -> io::Stdin {
    io::stdin()
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Spec = Spec { short: "abn:i::", long: &[("all", 'a'), ("number=", 'n')], first: false };

    fn args(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    #[test]
    fn options_as_getopt_has_them() {
        let p = options("t", &args(&["-ab", "x", "-n5", "-n", "6", "-i", "y", "-iz", "--all", "--number=7", "-", "--", "-a"]), &S).unwrap();
        let o: Vec<(char, &str)> = p.opts.iter().map(|(c, v)| (*c, std::str::from_utf8(v).unwrap())).collect();
        assert_eq!(o, [('a', ""), ('b', ""), ('n', "5"), ('n', "6"), ('i', ""), ('i', "z"), ('a', ""), ('n', "7")]);
        assert_eq!(p.rest, args(&["x", "y", "-", "-a"]));
        let first = Spec { first: true, ..S };
        assert_eq!(options("t", &args(&["-a", "x", "-b"]), &first).unwrap().rest, args(&["x", "-b"]));
        for bad in [&["-z"][..], &["-:"], &["--al"], &["-n"], &["--number"], &["-aé"]] {
            assert_eq!(options("t", &args(bad), &S).unwrap_err(), USAGE, "{bad:?}");
        }
    }

    #[test]
    fn paths_taken_apart() {
        for (p, l, f) in [("/a/b", "b", "/a"), ("a", "a", "."), ("a/", "a", "."), ("/", "/", "/"), ("//", "/", "/"), ("a//b//", "b", "a"), ("/a", "a", "/"), ("", "", ".")] {
            assert_eq!(last_name(p.as_bytes()), l.as_bytes(), "{p}");
            assert_eq!(folder_of(p.as_bytes()), f.as_bytes(), "{p}");
        }
        assert_eq!(join(b"/", b"a"), b"/a");
        assert_eq!(join(b"", b"a"), b"a");
    }

    #[test]
    fn sizes() {
        assert_eq!((size(b"4k"), size(b"2b"), size(b"3MB"), size(b"x"), size(b"4q")), (Some(4096), Some(1024), Some(3_000_000), None, None));
        assert_eq!(size(b"99999999999999999999"), None);
        assert_eq!(size(b"99999999999999G"), None);
        assert_eq!((human(1023), human(13893), human(1 << 20), human((1 << 20) - 1)), ("1023".into(), "13.6K".into(), "1.0M".into(), "1.0M".into()));
        assert_eq!(human(u64::MAX), "16.0E");
    }

    #[test]
    fn thai_stands_in_its_columns() {
        assert_eq!(width("ที่นี่".as_bytes()), 2);
        assert_eq!(width("ไผ่".as_bytes()), 2);
        assert_eq!(width(b"a\xffb"), 3);
        assert_eq!(plain(b"a\nb\xff"), b"a?b?");
        assert_eq!(plain("ไผ่".as_bytes()), "ไผ่".as_bytes());
    }
}
