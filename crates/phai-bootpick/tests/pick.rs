use phai_bootpick::{chosen, options, Place, State, LEN};

const ALL: [Place; 3] = [Place::First, Place::A, Place::B];

fn states() -> Vec<State> {
    let mut v = Vec::new();
    for good in ALL {
        v.push(State { good, new: None });
        for p in [Place::A, Place::B] {
            if p != good {
                v.extend([true, false].map(|left| State { good, new: Some((p, left)) }));
            }
        }
    }
    v
}

#[test]
fn the_line_reads_back_and_nothing_near_it_does() {
    for s in states() {
        let b = s.bytes();
        assert_eq!(State::parse(&b), Some(s));
        assert!(State::parse(&b[..LEN - 1]).is_none());
        for i in 0..LEN {
            for c in 0..=255u8 {
                let mut x = b;
                x[i] = c;
                // whatever is taken is a state of ours, written the same
                if let Some(t) = State::parse(&x) {
                    assert_eq!(t.bytes(), x);
                    assert!(t.new.is_none_or(|n| n.0 != t.good));
                }
            }
        }
    }
    assert!(State::parse(&[]).is_none());
    assert!(State::parse(&[0; LEN]).is_none());
}

/// One start of the machine: which kernel runs, as the first one decides.
fn start(disk: &mut State) -> Place {
    match disk.try_now() {
        Some((p, before)) => {
            *disk = before;
            p
        }
        None => disk.good,
    }
}

#[test]
fn a_kernel_that_dies_is_tried_once_and_the_good_one_comes_back() {
    for good in ALL {
        let mut disk = State { good, new: None };
        let place = disk.free(good).unwrap();
        disk = disk.with_new(place);
        assert_eq!(start(&mut disk), place);
        // it died: nothing was said
        for _ in 0..3 {
            assert_eq!(start(&mut disk), good);
        }
        let (dead, after) = disk.went_back(good).unwrap();
        assert_eq!((dead, after), (place, State { good, new: None }));
    }
}

#[test]
fn a_kernel_that_comes_up_stays_and_the_next_goes_elsewhere() {
    let mut disk = State::FIRST;
    for _ in 0..5 {
        let was = disk.good;
        let place = disk.free(was).unwrap();
        disk = disk.with_new(place);
        assert_ne!(place, was);
        assert_eq!(start(&mut disk), place);
        assert!(disk.went_back(place).is_none());
        disk = disk.confirmed(place).unwrap();
        assert_eq!(start(&mut disk), place);
        assert!(disk.confirmed(place).is_none(), "said once");
    }
}

#[test]
fn a_new_one_is_never_written_over_what_runs_or_what_is_good() {
    for s in states() {
        for running in ALL {
            if let Some(p) = s.free(running) {
                assert!(p != s.good && p != running && p != Place::First);
            }
        }
        assert!(s.free(s.good).is_some());
    }
}

#[test]
fn a_firmwares_own_options_are_not_ours() {
    for p in [Place::A, Place::B] {
        for t in [true, false] {
            assert_eq!(chosen(&options(p, t)), Some((p, t)));
        }
    }
    assert!(chosen(&options(Place::First, true)).is_none());
    assert!(chosen(b"").is_none());
    assert!(chosen(b"phai-pick a 1 ").is_none());
    assert!(chosen(b"phai-pick a 2").is_none());
}
