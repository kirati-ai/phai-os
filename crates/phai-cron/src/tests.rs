use crate::cal::{minute_of, wall, weekday};
use crate::plan::{catch_up, last, next, CatchUp, Due, Moved, Planner, JUMP};
use crate::tab::{parse, percent, run_parts, run_parts_name, schedule, When};
use crate::*;

fn sched(s: &str) -> tab::Schedule {
    let f: Vec<&str> = s.split(' ').collect();
    schedule([f[0], f[1], f[2], f[3], f[4]]).unwrap()
}

fn at(y: i64, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    minute_of(y, mo, d, h, mi)
}

#[test]
fn the_calendar() {
    assert_eq!(weekday(0), 4, "1970-01-01 was a Thursday");
    let w = wall(at(2000, 2, 29, 13, 5));
    assert_eq!((w.year, w.month, w.day, w.hour, w.minute, w.weekday), (2000, 2, 29, 13, 5, 2), "a Tuesday");
    assert_eq!(wall(at(2026, 12, 9, 0, 0)).weekday, 3, "2026-12-09 is a Wednesday");
    assert_eq!(wall(at(1969, 12, 31, 23, 59)).weekday, 3, "before 1970");
    assert_eq!(crate::cal::text(at(2026, 12, 9, 2, 0)), "2026-12-09 02:00");
    // every day of 400 years goes there and back
    let start = phai_sys::tz::days_from_civil(1900, 1, 1);
    for d in start..start + 146_097 {
        let (y, m, dd) = phai_sys::tz::civil_from_days(d);
        assert_eq!(phai_sys::tz::days_from_civil(y, i64::from(m), i64::from(dd)), d);
    }
}

#[test]
fn the_five_fields() {
    let s = sched("*/15 0-6/2 1,15 jan-mar,Dec mon-fri");
    assert_eq!(s.minute, 1 | 1 << 15 | 1 << 30 | 1 << 45);
    assert_eq!(s.hour, 1 | 1 << 2 | 1 << 4 | 1 << 6);
    assert_eq!(s.dom, 1 << 1 | 1 << 15);
    assert_eq!(s.month, 1 << 1 | 1 << 2 | 1 << 3 | 1 << 12);
    assert_eq!(s.dow, 0b011_1110);
    assert!(s.wildcard && !s.dom_star && !s.dow_star);
    assert_eq!(sched("5/20 * * * *").minute, 1 << 5 | 1 << 25 | 1 << 45, "a/n: from a to the end");
    assert_eq!(sched("0 0 * * 7").dow, 1, "7 is Sunday");
    assert_eq!(sched("0 0 * * 5-7").dow, 1 | 1 << 5 | 1 << 6);
    assert_eq!(sched("0 0 * * *").dow, 0x7f);
    assert!(!sched("0 2 * * *").wildcard && sched("* 2 * * *").wildcard && sched("0 * * * *").wildcard);
    for (bad, why) in [
        ("60 * * * *", "60 is not a minute (0-59)"),
        ("* 24 * * *", "24 is not a hour (0-23)"),
        ("* * 0 * *", "0 is not a day of the month (1-31)"),
        ("* * * 13 *", "13 is not a month (1-12)"),
        ("* * * * 8", "8 is not a day of the week (0-7)"),
        ("5-1 * * * *", "5-1 goes backwards in the minute"),
        ("*/0 * * * *", "\"0\" is not a step for the minute (1-59)"),
        ("1,,2 * * * *", "an empty item"),
        ("* * * foo *", "\"foo\" is not a month"),
        ("* * * * monday", "\"monday\" is not a day of the week"),
    ] {
        let f: Vec<&str> = bad.split(' ').collect();
        let e = schedule([f[0], f[1], f[2], f[3], f[4]]).unwrap_err();
        assert!(e.contains(why), "{bad}: {e}");
    }
}

#[test]
fn a_crontab_its_lines_and_problems() {
    let text = "# Alpine's\n\
                \n\
                */15\t*\t*\t*\t*\trun-parts /etc/periodic/15min\n\
                0 2 * * * run-parts /etc/periodic/daily\n\
                MAILTO = \"\"\n\
                PATH=/usr/bin:/bin\n\
                @daily echo hi % there%friend\n\
                0 0 * * *\n\
                61 * * * * nope\n\
                @often x\n\
                1 2 3\n\
                LOGNAME=someone\n\
                just words\n\
                \x20  # an indented comment\n\
                @reboot /usr/local/bin/x\r\n";
    let (jobs, problems) = parse(text);
    let lines: Vec<usize> = problems.iter().map(|p| p.line).collect();
    assert_eq!(lines, vec![8, 9, 10, 11, 12, 13], "{problems:?}");
    assert_eq!(problems[0].to_string(), "line 8: no command after the time");
    assert!(problems[3].message.contains("only 3 of the five"));
    assert!(problems[4].message.contains("LOGNAME is the crontab's owner"));
    assert!(problems[5].message.contains("neither a job"));
    assert_eq!(jobs.len(), 4);
    assert_eq!((jobs[0].line, jobs[0].spec.as_str(), jobs[0].command.as_str()), (3, "*/15 * * * *", "run-parts /etc/periodic/15min"));
    assert!(jobs[0].env.is_empty() && jobs[1].env.is_empty());
    assert_eq!(jobs[2].spec, "@daily");
    assert_eq!(jobs[2].when, When::At(sched("0 0 * * *")));
    assert_eq!(jobs[2].command, "echo hi ");
    assert_eq!(jobs[2].stdin.as_deref(), Some(" there\nfriend\n"));
    assert_eq!(jobs[2].env, vec![("MAILTO".into(), "".into()), ("PATH".into(), "/usr/bin:/bin".into())]);
    assert_eq!((jobs[3].when.clone(), jobs[3].command.as_str()), (When::Reboot, "/usr/local/bin/x"));
    // the @ words
    for (w, five) in [("@yearly", "0 0 1 1 *"), ("@annually", "0 0 1 1 *"), ("@monthly", "0 0 1 * *"), ("@weekly", "0 0 * * 0"), ("@midnight", "0 0 * * *"), ("@HOURLY", "0 * * * *")] {
        let (j, p) = parse(&format!("{w} true\n"));
        assert!(p.is_empty());
        assert_eq!(j[0].when, When::At(sched(five)), "{w}");
    }
    // a line too long is refused, the next one still read
    let (j, p) = parse(&format!("* * * * * {}\n0 1 * * * ok\n", "x".repeat(tab::MAX_LINE)));
    assert_eq!((p[0].line, j.len(), j[0].line), (1, 1, 2));
}

#[test]
fn percent_signs() {
    assert_eq!(percent("date +\\%Y-\\%m"), ("date +%Y-%m".into(), None));
    assert_eq!(percent("mail -s x root%line 1%line 2"), ("mail -s x root".into(), Some("line 1\nline 2\n".into())));
    assert_eq!(percent("cat%"), ("cat".into(), Some("\n".into())));
    assert_eq!(percent("a \\b c"), ("a \\b c".into(), None), "other backslashes stay");
}

/// The day of the month and the day of the week: either when both are restricted, both otherwise.
#[test]
fn the_day_rule() {
    let fri13 = sched("0 0 13 * 5"); // the 13th OR a Friday
    let both = |s: &tab::Schedule, y, m, d| s.matches(&wall(at(y, m, d, 0, 0)));
    assert!(both(&fri13, 2026, 12, 13), "a Sunday the 13th");
    assert!(both(&fri13, 2026, 12, 11), "a Friday the 11th");
    assert!(!both(&fri13, 2026, 12, 10));
    let fridays = sched("0 0 * * 5");
    assert!(both(&fridays, 2026, 12, 11) && !both(&fridays, 2026, 12, 13));
    let thirteens = sched("0 0 13 * *");
    assert!(both(&thirteens, 2026, 12, 13) && !both(&thirteens, 2026, 12, 11));
    // `*/2` is not restricted (cronie): odd days AND Fridays
    let odd_fridays = sched("0 0 */2 * 5");
    assert!(both(&odd_fridays, 2026, 12, 11), "the 11th, a Friday");
    assert!(!both(&odd_fridays, 2026, 12, 18), "a Friday on an even day");
    assert!(!both(&odd_fridays, 2026, 12, 13), "an odd day, not a Friday");
}

/// `next` and `last` against a plain minute-by-minute walk over a year (2028, a leap year).
#[test]
fn next_and_last_against_every_minute_of_a_year() {
    let specs = ["*/7 * * * *", "0 2 * * *", "30 3 * * 6", "0 0 1 * *", "15 14 1 * *", "0 22 * * 1-5", "23 0-20/2 * * *", "5 4 * * sun", "0 0 13 * 5", "0 0 */2 * 5", "59 23 31 dec *", "0 12 29 2 *", "0 0 * 2,3 7", "1-5,50 9 * * *"];
    let start = at(2028, 1, 1, 0, 0) - 1;
    let end = at(2029, 1, 1, 0, 0);
    for spec in specs {
        let s = sched(spec);
        let mut walked = Vec::new();
        for m in start + 1..end {
            if s.matches(&wall(m)) {
                walked.push(m);
            }
        }
        let mut got = Vec::new();
        let mut m = start;
        while let Some(n) = next(&s, m).filter(|n| *n < end) {
            got.push(n);
            m = n;
        }
        assert_eq!(got, walked, "{spec}");
        // last, backwards from the year's end, finds the same minutes
        let mut back = Vec::new();
        let mut m = end - 1;
        while let Some(l) = last(&s, m).filter(|l| *l > start) {
            back.push(l);
            m = l - 1;
        }
        back.reverse();
        assert_eq!(back, walked, "{spec} backwards");
    }
}

#[test]
fn days_that_come_rarely_or_never() {
    assert_eq!(next(&sched("0 0 30 2 *"), at(2026, 1, 1, 0, 0)), None, "no 30 February");
    assert_eq!(next(&sched("0 0 31 4,6,9,11 *"), at(2026, 1, 1, 0, 0)), None);
    // 29 February: 2028, then past 2100 (not a leap year) to 2104
    let leap = sched("0 12 29 2 *");
    assert_eq!(next(&leap, at(2026, 12, 9, 0, 0)), Some(at(2028, 2, 29, 12, 0)));
    assert_eq!(next(&leap, at(2096, 3, 1, 0, 0)), Some(at(2104, 2, 29, 12, 0)));
    assert_eq!(last(&leap, at(2104, 1, 1, 0, 0)), Some(at(2096, 2, 29, 12, 0)));
}

/// Jobs as the planner sees them.
fn whens(specs: &[&str]) -> Vec<When> {
    specs.iter().map(|s| if *s == "@reboot" { When::Reboot } else { When::At(sched(s)) }).collect()
}

/// Runs the planner over UTC minutes with a fixed offset, returning (job, wall minute) of each tick.
fn ticks(p: &mut Planner, jobs: &[When], times: &[i64], local: &dyn Fn(i64) -> i64) -> Vec<(Vec<Due>, Moved)> {
    let refs: Vec<&When> = jobs.iter().collect();
    times.iter().map(|t| p.tick(*t, local, &refs)).collect()
}

#[test]
fn minutes_going_on() {
    let jobs = whens(&["0 2 * * *", "* * * * *", "*/5 * * * *", "@reboot"]);
    let plus7 = |m: i64| m + 7 * 60;
    let t = at(2026, 12, 8, 19, 0); // 02:00 in Bangkok, 9 December
    let mut p = Planner::default();
    let r = ticks(&mut p, &jobs, &[t - 1, t, t, t + 1], &plus7);
    assert_eq!(r[0].1, Moved::Jumped, "the first tick");
    let ids = |v: &Vec<Due>| v.iter().map(|d| d.job).collect::<Vec<_>>();
    assert_eq!(ids(&r[1].0), vec![0, 1, 2], "02:00: the daily, every minute, every five");
    assert_eq!(r[1].0[0].at, at(2026, 12, 9, 2, 0));
    assert_eq!((r[2].0.len(), r[2].1), (0, Moved::Still), "woken twice in one minute: nothing twice");
    assert_eq!(ids(&r[3].0), vec![1]);
    // a sleep that overslept 4 minutes: each due job once
    let r = ticks(&mut p, &jobs, &[t + 5], &plus7);
    assert_eq!((ids(&r[0].0), r[0].1), (vec![1, 2], Moved::On));
}

#[test]
fn the_clock_moved() {
    let jobs = whens(&["0 2 * * *", "* * * * *"]);
    let plus7 = |m: i64| m + 7 * 60;
    let t = at(2026, 12, 8, 19, 0);
    let ids = |v: &Vec<Due>| v.iter().map(|d| d.job).collect::<Vec<_>>();
    // forward an hour within JUMP, over 02:00: the daily runs once
    let mut p = Planner::default();
    let r = ticks(&mut p, &jobs, &[t - 30, t + 30], &plus7);
    assert_eq!((ids(&r[1].0), r[1].1), (vec![1, 0], Moved::On));
    // forward more than JUMP (set at boot): nothing missed runs
    let mut p = Planner::default();
    let r = ticks(&mut p, &jobs, &[t - JUMP - 10, t + 1], &plus7);
    assert_eq!((ids(&r[1].0), r[1].1), (vec![1], Moved::Jumped));
    // back 10 minutes after 02:00 ran: every-minute jobs go on, 02:00 does not run again
    let mut p = Planner::default();
    let r = ticks(&mut p, &jobs, &[t - 1, t, t + 5, t - 5, t - 4, t - 3, t - 2, t - 1, t, t + 1, t + 6], &plus7);
    assert_eq!(ids(&r[1].0), vec![0, 1]);
    assert_eq!(r[3].1, Moved::BackALittle);
    for (i, x) in r.iter().enumerate().skip(3) {
        assert!(!ids(&x.0).contains(&0), "02:00 again at tick {i}");
        assert!(ids(&x.0).contains(&1), "every minute at tick {i}");
    }
    // back more than JUMP: started afresh, so 02:00 runs again when it comes (a new day as the clock says)
    let mut p = Planner::default();
    let r = ticks(&mut p, &jobs, &[t, t - 1440, t - 1440 + 1], &plus7);
    assert_eq!(r[1].1, Moved::Jumped);
    let r2 = ticks(&mut p, &jobs, &[t - 1440 + 1], &plus7);
    assert_eq!(r2[0].1, Moved::Still);
    assert_eq!(ids(&r[1].0), vec![0, 1], "02:00 a day before");
}

/// Summer time with a made-up zone: +1 h at 02:00 local in spring, back at 03:00 in autumn.
#[test]
fn summer_time() {
    let jobs = whens(&["30 2 * * *", "*/20 * * * *", "0 4 * * *"]);
    let ids = |v: &Vec<Due>| v.iter().map(|d| (d.job, crate::cal::text(d.at))).collect::<Vec<_>>();
    // spring: UTC 01:00 = local 02:00 jumps to 03:00 (the zone is UTC+1, then UTC+2)
    let change = at(2026, 3, 29, 1, 0);
    let spring = move |m: i64| if m < change { m + 60 } else { m + 120 };
    let mut p = Planner::default();
    let r = ticks(&mut p, &jobs, &[change - 1, change, change + 1], &spring);
    assert_eq!(ids(&r[1].0), vec![(0, "2026-03-29 02:30".to_string()), (1, "2026-03-29 03:00".to_string())], "02:30 never comes: it runs now, once");
    assert!(r[2].0.is_empty());
    // autumn: local 02:00-02:59 comes twice (UTC+2, then UTC+1 from UTC 01:00)
    let change = at(2026, 10, 25, 1, 0);
    let autumn = move |m: i64| if m < change { m + 120 } else { m + 60 };
    let mut p = Planner::default();
    let times: Vec<i64> = (change - 61..change + 120).collect(); // local 01:59 to 03:59
    let r = ticks(&mut p, &jobs, &times, &autumn);
    let all: Vec<(usize, String)> = r.iter().flat_map(|x| ids(&x.0)).collect();
    let n = |j: usize| all.iter().filter(|(i, _)| *i == j).count();
    assert_eq!(n(0), 1, "02:30 once, not twice: {all:?}");
    assert_eq!(n(1), 3 + 3 + 3, "every 20 minutes through both 02:00 hours and 03:00");
    assert_eq!(n(2), 0, "04:00 not reached");
}

#[test]
fn catching_up_after_the_machine_was_off() {
    let daily = sched("0 2 * * *");
    let now = at(2026, 12, 9, 8, 0);
    assert_eq!(catch_up(&daily, None, now), CatchUp::Stamp, "a new machine: no backlog");
    assert_eq!(catch_up(&daily, Some(at(2026, 12, 9, 2, 0)), now), CatchUp::Nothing, "ran at 02:00");
    assert_eq!(catch_up(&daily, Some(at(2026, 12, 8, 2, 0)), now), CatchUp::Run, "off at 02:00 today");
    assert_eq!(catch_up(&daily, Some(at(2026, 11, 1, 2, 0)), now), CatchUp::Run, "off for weeks: once");
    assert_eq!(catch_up(&daily, Some(at(2026, 12, 8, 2, 0)), at(2026, 12, 9, 1, 0)), CatchUp::Nothing, "started before 02:00");
    assert_eq!(catch_up(&daily, Some(at(2027, 6, 1, 0, 0)), now), CatchUp::Stamp, "a stamp from a clock far ahead");
    let monthly = sched("0 5 1 * *");
    assert_eq!(catch_up(&monthly, Some(at(2026, 11, 1, 5, 0)), now), CatchUp::Run, "1 December came while off");
    assert_eq!(catch_up(&monthly, Some(at(2026, 12, 1, 5, 0)), now), CatchUp::Nothing);
    assert!(tab::catch_up_dir("run-parts /etc/periodic/daily") && tab::catch_up_dir("run-parts  /etc/periodic/monthly/"));
    assert!(!tab::catch_up_dir("run-parts /etc/periodic/15min") && !tab::catch_up_dir("run-parts /etc/periodic/hourly") && !tab::catch_up_dir("/etc/periodic/daily"));
}

#[test]
fn run_parts_lines_and_names() {
    assert_eq!(run_parts("run-parts /etc/periodic/daily"), Some("/etc/periodic/daily"));
    assert_eq!(run_parts("run-parts --report /etc/x"), None, "options: given to sh as written");
    assert_eq!(run_parts("run-parts etc/x"), None);
    assert_eq!(run_parts("run-parts /"), None);
    for ok in ["phai-backup", "50_logs", "A1"] {
        assert!(run_parts_name(ok), "{ok}");
    }
    for no in ["x.sh", "phai-backup~", ".hidden", "x.apk-new", "", "a b"] {
        assert!(!run_parts_name(no), "{no}");
    }
}

#[test]
fn files_processes_and_names() {
    assert_eq!(file_refused(0o600, 0, 0), None);
    assert_eq!(file_refused(0o644, 1000, 1000), None, "the person's own");
    assert_eq!(file_refused(0o600, 0, 1000), None, "root's hand on someone's");
    assert!(file_refused(0o620, 0, 0).is_some() && file_refused(0o602, 0, 0).is_some());
    assert!(file_refused(0o600, 1001, 1000).is_some(), "someone else's");
    assert!(file_refused(0o600, 1000, 0).is_some(), "a person's file named root");
    let stat = "1234 (a (b) c) S 1 1234 1234 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 98765 1000 100 18446744073709551615";
    assert_eq!(proc_start(stat), Some(98765));
    assert_eq!(proc_start("garbage"), None);
    assert_eq!(parse_mark("1234 98765\n"), Some((1234, 98765)));
    assert_eq!(parse_mark("x"), None);
    assert_eq!(key("root", "0 2 * * *", "run-parts /etc/periodic/daily"), key("root", "0 2 * * *", "run-parts /etc/periodic/daily"));
    assert_ne!(key("root", "0 2 * * *", "a"), key("somchai", "0 2 * * *", "a"));
    assert_ne!(key("root", "0 2 * * *", "a"), key("root", "0 3 * * *", "a"));
    assert_eq!(key("a", "b", "c").len(), 16);
    for ok in ["root", "somchai", "_x", "a-1"] {
        assert!(person_name(ok), "{ok}");
    }
    for no in ["cron.update", "root~", ".root.swp", "Root", ""] {
        assert!(!person_name(no), "{no}");
    }
    let big = "ก".repeat(MAX_OUTPUT); // 3 bytes each
    let (kept, cut) = kept_output(big.as_bytes());
    assert!(cut && kept.len() <= MAX_OUTPUT && kept.chars().all(|c| c == 'ก'), "cut at a character's start");
    assert_eq!(kept_output(b"ok\n"), ("ok\n".into(), false));
}

/// Thousands of jobs and a whole day of ticks stay quick (the work is jobs x minutes, no more).
#[test]
fn thousands_of_jobs() {
    let specs: Vec<String> = (0..3000).map(|i| format!("{} {} * * *", i % 60, (i / 60) % 24)).collect();
    let jobs: Vec<When> = specs.iter().map(|s| When::At(sched(s))).collect();
    let refs: Vec<&When> = jobs.iter().collect();
    let mut p = Planner::default();
    let t = at(2026, 12, 9, 0, 0);
    let t0 = std::time::Instant::now();
    let mut n = 0;
    for m in t..t + 1440 {
        n += p.tick(m, &|x| x, &refs).0.len();
    }
    assert_eq!(n, 3000, "each once a day (the first tick's minute runs too: 00:00's job)");
    assert!(t0.elapsed().as_secs() < 20, "{:?}", t0.elapsed());
}
