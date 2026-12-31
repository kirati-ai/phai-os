//! What may be done beneath which paths, as plain data (lifted from phai-win's `wall.rs`, where
//! it began for สะพานไผ่'s boxes): tested anywhere, handed to the kernel by `landlock`.

/// What may be done beneath a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Read files and list folders.
    Read,
    /// Read, and run programs and libraries.
    ReadRun,
    /// Read, write, make, remove and rename; run nothing, make no device.
    Write,
    /// Everything: read, write, make, remove, rename, run.
    All,
}

/// One rule: a path and what may be done beneath it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub path: String,
    pub access: Access,
}

impl Rule {
    pub fn new(path: impl Into<String>, access: Access) -> Rule {
        Rule { path: path.into(), access }
    }
}

/// Whether `path` lies beneath (or is) one of the rules' paths, and with what: the strongest
/// access of those that hold it. What the kernel will decide, said in plain code for the tests.
pub fn allowed(rules: &[Rule], path: &str) -> Option<Access> {
    let rank = |a: Access| match a {
        Access::Read => 0,
        Access::ReadRun => 1,
        Access::Write => 2,
        Access::All => 3,
    };
    rules
        .iter()
        .filter(|r| path == r.path || r.path == "/" || path.strip_prefix(r.path.as_str()).is_some_and(|rest| rest.starts_with('/')))
        .map(|r| r.access)
        .max_by_key(|a| rank(*a))
}
