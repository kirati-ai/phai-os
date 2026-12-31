//! The families programs come from, as plain data: another one of Debian's kind is another row here. What reads a family's lists and packages is phai-bundle's.

use phai_bundle::versions::Way;

/// One place of a family's: its site, the list there and whose signature the list must have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    /// What its files are kept under here.
    pub name: &'static str,
    pub url: &'static str,
    /// The folder of the signed list, under the site.
    pub suite: &'static str,
    /// What the signed list must call itself: a list of another suite, signed as well, is not this one.
    pub codename: &'static str,
    pub keys: &'static [&'static str],
    /// Whether the names, words and icons of its programs are there too (DEP-11).
    pub words: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Family {
    pub id: &'static str,
    pub name: &'static str,
    /// The form of its lists and packages.
    pub way: Way,
    /// Only what is free software is taken: Debian's `main`, Ubuntu's `main` and `universe`.
    pub parts: &'static [&'static str],
    pub sources: &'static [Source],
}

const ARCHIVE: &str = include_str!("../../phai-bundle/keys/archive-key-13.asc");
const SECURITY: &str = include_str!("../../phai-bundle/keys/archive-key-13-security.asc");
const RELEASE: &str = include_str!("../../phai-bundle/keys/release-13.asc");

pub static DEBIAN: Family = Family {
    id: "debian",
    name: "Debian 13",
    way: Way::Debian,
    parts: &["main"],
    sources: &[
        Source { name: "stable", url: "https://deb.debian.org/debian/", suite: "dists/trixie", codename: "trixie", keys: &[ARCHIVE, RELEASE], words: true },
        Source { name: "updates", url: "https://deb.debian.org/debian/", suite: "dists/trixie-updates", codename: "trixie-updates", keys: &[ARCHIVE], words: false },
        Source { name: "security", url: "https://deb.debian.org/debian-security/", suite: "dists/trixie-security", codename: "trixie-security", keys: &[SECURITY], words: false },
    ],
};

/// Its updates come into the same list (Leap 16). `oss` is its free part.
pub static OPENSUSE: Family = Family {
    id: "opensuse",
    name: "openSUSE Leap 16.0",
    way: Way::Rpm,
    parts: &["oss"],
    sources: &[Source {
        name: "oss",
        url: "https://download.opensuse.org/distribution/leap/16.0/repo/oss/",
        suite: if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" },
        codename: "cpe:/o:opensuse:leap:16.0",
        keys: &[include_str!("../../phai-bundle/keys/opensuse.asc")],
        words: true,
    }],
};

const CANONICAL: &str = include_str!("../../phai-bundle/keys/ubuntu.asc");
const UBUNTU_SITE: &str = if cfg!(target_arch = "aarch64") { "https://ports.ubuntu.com/ubuntu-ports/" } else { "https://archive.ubuntu.com/ubuntu/" };

/// The release kept for five years.
pub static UBUNTU: Family = Family {
    id: "ubuntu",
    name: "Ubuntu 26.04",
    way: Way::Debian,
    parts: &["main", "universe"],
    sources: &[
        Source { name: "release", url: UBUNTU_SITE, suite: "dists/resolute", codename: "resolute", keys: &[CANONICAL], words: true },
        Source { name: "updates", url: UBUNTU_SITE, suite: "dists/resolute-updates", codename: "resolute-updates", keys: &[CANONICAL], words: false },
        Source { name: "security", url: UBUNTU_SITE, suite: "dists/resolute-security", codename: "resolute-security", keys: &[CANONICAL], words: false },
    ],
};

/// The first is the one the window opens with.
pub static ALL: [&Family; 3] = [&DEBIAN, &UBUNTU, &OPENSUSE];

/// Whose lists a person's own file is installed by: an `.rpm` by openSUSE's, any other by those of Debian's kind, the one chosen when it is of them.
pub fn of_file(file: &std::path::Path, chosen: Option<&'static Family>) -> &'static Family {
    let way = match std::fs::File::open(file).and_then(|mut f| phai_bundle::form(&mut f)) {
        Ok(phai_bundle::Form::Rpm) => Way::Rpm,
        _ => Way::Debian,
    };
    chosen.filter(|f| f.way == way).unwrap_or(if way == Way::Rpm { &OPENSUSE } else { &DEBIAN })
}

/// Whether a name is a package file's.
pub fn is_file(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".deb", ".rpm", ".appimage"].iter().any(|e| n.ends_with(e))
}

pub fn of(id: &str) -> Option<&'static Family> {
    ALL.into_iter().find(|f| f.id == id)
}

/// This machine's processor in Debian's words.
pub const ARCH: &str = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" };
/// A package of these is for this machine.
pub fn fits(arch: &str) -> bool {
    arch == ARCH || arch == "all"
}
