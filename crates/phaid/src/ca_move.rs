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

/// The revoked serials a revocation list still names (blueprint 10.3 "ออกใบหลายพันใบ"): those whose
/// certificate has not ended a day ago by the register (`issued`'s `SERIAL<TAB>UNTIL...` lines). One
/// not in the register stays (a list never forgets what it cannot judge). RFC 5280 3.3: an entry may
/// leave the list once its certificate has expired; the day is for clocks that are behind.
pub fn still_listed(revoked: Vec<(Vec<u8>, i64)>, issued: &str, now: i64) -> Vec<(Vec<u8>, i64)> {
    let until: std::collections::HashMap<String, i64> = issued.lines().filter_map(|l| {
        let mut f = l.split('\t');
        Some((f.next()?.to_ascii_lowercase(), f.next()?.parse().ok()?))
    }).collect();
    revoked.into_iter().filter(|(serial, _)| {
        let hex: String = serial.iter().map(|b| format!("{b:02x}")).collect();
        until.get(&hex).is_none_or(|u| *u + 86_400 > now)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ended_certificate_leaves_the_list() {
        let now = 1_797_000_000;
        let issued = format!("a1\t{}\tmachine\td1.local\nb2\t{}\tmachine\td2.local\nC3\t{}\tweb\tx\n", now + 30 * 86_400, now - 2 * 86_400, now - 3_600);
        let revoked = vec![(vec![0xa1], now - 10), (vec![0xb2], now - 10), (vec![0xc3], now - 10), (vec![0xd4], now - 10)];
        let kept: Vec<Vec<u8>> = still_listed(revoked, &issued, now).into_iter().map(|(s, _)| s).collect();
        // a1 still good; b2 ended two days ago; c3 an hour ago (kept a day); d4 not in the register
        assert_eq!(kept, [vec![0xa1], vec![0xc3], vec![0xd4]]);
        assert!(still_listed(vec![], "junk\n\t\n", now).is_empty());
    }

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
