//! บร5ข, moving the office to a new authority: what can be said without the machine's files (the
//! phase from what is in a folder, the next authority's name), tested anywhere. The steps are
//! `https::ca_step`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    One,
    Prepared,
    Moved,
}

/// Where the move between authorities stands, from the files in `dir`.
pub fn phase_in(dir: &std::path::Path) -> Phase {
    if dir.join("ca-next.der").exists() {
        Phase::Prepared
    } else if dir.join("ca-old.der").exists() {
        Phase::Moved
    } else {
        Phase::One
    }
}

/// The next authority's name: a number after the host's name, so the two are never mistaken for
/// each other (an issuer is found by its name first).
pub fn next_cn(cn: &str) -> String {
    match cn.rsplit_once(' ') {
        Some((head, n)) if !n.is_empty() && n.len() < 6 && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok_and(|n| n >= 2) => format!("{head} {}", n.parse::<u32>().unwrap_or(1) + 1),
        _ => format!("{cn} 2"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_authority_s_name() {
        assert_eq!(next_cn("Phai Server CA phai-server"), "Phai Server CA phai-server 2");
        assert_eq!(next_cn("Phai Server CA phai-server 2"), "Phai Server CA phai-server 3");
        assert_eq!(next_cn("Phai Server CA srv 41"), "Phai Server CA srv 42");
        // a host's name that ends in a number is not a generation
        assert_eq!(next_cn("Phai Server CA server2"), "Phai Server CA server2 2");
        assert_eq!(next_cn("Phai Server CA srv 1"), "Phai Server CA srv 1 2", "1 is never a generation");
        assert_eq!(next_cn("Phai Server CA srv 9999999"), "Phai Server CA srv 9999999 2", "too long to be one");
        assert_eq!(next_cn(""), " 2");
    }

    #[test]
    fn the_phase_is_what_files_are_there() {
        let d = std::env::temp_dir().join(format!("phaid-ca-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(phase_in(&d), Phase::One);
        std::fs::write(d.join("ca-next.der"), b"x").unwrap();
        assert_eq!(phase_in(&d), Phase::Prepared);
        std::fs::write(d.join("ca-old.der"), b"x").unwrap();
        assert_eq!(phase_in(&d), Phase::Prepared, "a next one made again before the old one was retired");
        std::fs::remove_file(d.join("ca-next.der")).unwrap();
        assert_eq!(phase_in(&d), Phase::Moved);
        std::fs::remove_file(d.join("ca-old.der")).unwrap();
        assert_eq!(phase_in(&d), Phase::One);
        let _ = std::fs::remove_dir_all(&d);
    }
}
