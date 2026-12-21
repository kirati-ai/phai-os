//! Which build of a site this is: `phs build` writes it into `src/phs_site.rs` as `BUILD`, from
//! what the site is made of, so a page can show it (`<?= BUILD.thai() ?>`) and whoever looks can
//! tell a new version from the old (the owner, 2026-12-13: "เราไม่สามารถรู้เลยว่า ... ได้เวอร์ชั่นใหม่หรือยัง").

/// A build of the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Build {
    /// The first 12 hex of SHA-256 over what the site is made of (its pages, parts, layouts, src,
    /// public, Cargo.toml and Cargo.lock) and phs's own version: the same files give the same id
    /// on any machine, any change gives another. Empty when it was not written by `phs build`.
    pub id: &'static str,
    /// When this id was first built, seconds since 1970 (UTC); 0 when not known.
    pub at: i64,
}

impl Build {
    /// A file of `public/` with this version in its address (`/site.css?v=1a2b3c4d5e6f`): a browser
    /// keeps it a year without asking, and a new version is a new address (files.rs, cache_control).
    pub fn asset(&self, path: &str) -> String {
        if self.id.is_empty() {
            return path.to_string();
        }
        format!("{path}{}v={}", if path.contains('?') { '&' } else { '?' }, self.id)
    }

    /// `13 ธ.ค. 69 16:05` in Thailand's time (UTC+7); empty when not known.
    pub fn thai(&self) -> String {
        if self.at == 0 {
            return String::new();
        }
        let local = self.at + 7 * 3600;
        let (y, m, d) = phai_http::date::civil_from_days(local.div_euclid(86_400));
        let s = local.rem_euclid(86_400);
        format!("{} {:02}:{:02}", crate::thai_date_short(y, m, d), s / 3600, s % 3600 / 60)
    }

    /// `2026-12-13 09:05 UTC`; empty when not known.
    pub fn utc(&self) -> String {
        if self.at == 0 {
            return String::new();
        }
        let (y, m, d) = phai_http::date::civil_from_days(self.at.div_euclid(86_400));
        let s = self.at.rem_euclid(86_400);
        format!("{y}-{m:02}-{d:02} {:02}:{:02} UTC", s / 3600, s % 3600 / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::Build;

    #[test]
    fn files_carry_the_version() {
        let b = Build { id: "1a2b3c4d5e6f", at: 0 };
        assert_eq!(b.asset("/site.css"), "/site.css?v=1a2b3c4d5e6f");
        assert_eq!(b.asset("/a.js?x=1"), "/a.js?x=1&v=1a2b3c4d5e6f");
        assert_eq!(Build { id: "", at: 0 }.asset("/site.css"), "/site.css");
    }

    #[test]
    fn a_build_said_in_thai_and_in_utc() {
        // 2026-12-13 09:05:00 UTC
        let b = Build { id: "a1b2c3d4e5f6", at: 1_797_152_700 };
        assert_eq!(b.utc(), "2026-12-13 09:05 UTC");
        assert_eq!(b.thai(), "13 ธ.ค. 69 16:05");
        // past midnight in Thailand while still the day before in UTC
        let late = Build { id: "x", at: 1_797_152_700 + 9 * 3600 };
        assert_eq!(late.utc(), "2026-12-13 18:05 UTC");
        assert_eq!(late.thai(), "14 ธ.ค. 69 01:05");
        let none = Build { id: "", at: 0 };
        assert_eq!((none.thai(), none.utc()), (String::new(), String::new()));
    }
}
