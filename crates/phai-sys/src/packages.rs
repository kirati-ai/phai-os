//! What apk's database (/lib/apk/db/installed) says of each installed package, for แผงควบคุม's
//! programs page (as Windows' Installed apps: name, version, maker, date, size).
//!
//! The database is text: a blank line between packages, one field per line as `X:value`
//! (apk-tools' "installed database" format, the same letters as APKINDEX): `P` the name, `V` the
//! version, `U` the project's home page, `I` the installed size in bytes, `t` the build time
//! (Unix seconds), `F` a directory, then `R` each file in it.

/// One installed package.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub url: String,
    /// Installed size in bytes.
    pub size: u64,
    /// Build time, Unix seconds.
    pub built: i64,
    /// Its files, as paths without the leading slash (`usr/bin/foot`).
    pub files: Vec<String>,
}

impl Package {
    /// Who makes it, from its home page's host: `https://www.mozilla.org/firefox` gives `mozilla.org`.
    pub fn maker(&self) -> String {
        let rest = self.url.split_once("://").map(|(_, r)| r).unwrap_or(&self.url);
        let host = rest.split(['/', ':', '?', '#']).next().unwrap_or("");
        host.strip_prefix("www.").unwrap_or(host).to_string()
    }

    /// The version without Alpine's own release (`-r0`).
    pub fn upstream_version(&self) -> &str {
        match self.version.rsplit_once("-r") {
            Some((v, r)) if !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()) => v,
            _ => &self.version,
        }
    }
}

/// Every package in the database text.
pub fn parse_installed(text: &str) -> Vec<Package> {
    let mut out = Vec::new();
    let mut cur = Package::default();
    let mut dir = String::new();
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if !cur.name.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur = Package::default();
            dir.clear();
            continue;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        match k {
            "P" => cur.name = v.into(),
            "V" => cur.version = v.into(),
            "U" => cur.url = v.into(),
            "I" => cur.size = v.parse().unwrap_or(0),
            "t" => cur.built = v.parse().unwrap_or(0),
            "F" => dir = v.into(),
            "R" if dir.is_empty() => cur.files.push(v.into()),
            "R" => cur.files.push(format!("{dir}/{v}")),
            _ => {}
        }
    }
    out
}

/// The package that owns `path` (`/usr/bin/foot` or `usr/bin/foot`).
pub fn owner<'a>(packages: &'a [Package], path: &str) -> Option<&'a Package> {
    let p = path.trim_start_matches('/');
    packages.iter().find(|k| k.files.iter().any(|f| f == p))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two packages as apk-tools writes them (the fields of foot 1.21 and musl on Alpine 3.24,
    /// shortened; checksums and other fields left in to be skipped).
    const DB: &str = "C:Q1abc=\nP:musl\nV:1.2.5-r10\nA:x86_64\nS:412345\nI:654321\nT:the musl c library\nU:https://musl.libc.org/\nL:MIT\no:musl\nm:Someone <a@b>\nt:1730000000\nc:abc\nF:lib\nR:ld-musl-x86_64.so.1\nZ:Q1x=\nR:libc.musl-x86_64.so.1\n\nC:Q1def=\nP:foot\nV:1.21.0-r0\nA:x86_64\nI:1234567\nT:Fast, lightweight Wayland terminal\nU:https://codeberg.org/dnkl/foot\nL:MIT\nt:1745000000\nF:usr\nF:usr/bin\nR:foot\nR:footclient\nF:usr/share/applications\nR:foot.desktop\n";

    #[test]
    fn reads_the_fields_and_files() {
        let p = parse_installed(DB);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].name.as_str(), p[0].size, p[0].built), ("musl", 654321, 1730000000));
        assert_eq!(p[0].files, ["lib/ld-musl-x86_64.so.1", "lib/libc.musl-x86_64.so.1"]);
        assert_eq!(p[1].files, ["usr/bin/foot", "usr/bin/footclient", "usr/share/applications/foot.desktop"]);
        assert_eq!(p[1].upstream_version(), "1.21.0");
        assert_eq!(p[0].upstream_version(), "1.2.5");
        assert_eq!(p[1].maker(), "codeberg.org");
        assert_eq!(Package { url: "https://www.mozilla.org/firefox/".into(), ..Package::default() }.maker(), "mozilla.org");
        assert_eq!(owner(&p, "/usr/bin/foot").map(|k| k.name.as_str()), Some("foot"));
        assert_eq!(owner(&p, "usr/bin/nothing"), None);
    }

    #[test]
    fn odd_text_does_not_panic() {
        for t in ["", "\n\n", "P:", "R:x\n", "P:a\nI:many\nt:-\nV:1-r\n", ":::\nF\nP:b"] {
            let p = parse_installed(t);
            assert!(p.iter().all(|k| !k.name.is_empty()));
        }
        assert_eq!(parse_installed("P:a\nV:1-r").pop().unwrap().upstream_version(), "1-r");
    }
}
