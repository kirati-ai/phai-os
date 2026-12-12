//! subtitle.rs: each format and its broken forms, the encodings (Thai in TIS-620 above all),
//! Matroska's blocks, lookups among 10 000 cues, and files found beside a film.

use super::*;

const S: u64 = 1_000_000_000;
const MS: u64 = 1_000_000;

fn texts(cues: &[Cue]) -> Vec<String> {
    cues.iter().map(Cue::text).collect()
}

#[test]
fn times() {
    assert_eq!(parse_time("01:02:03,456"), Some(3723 * S + 456 * MS));
    assert_eq!(parse_time(" 01:02:03.456 "), Some(3723 * S + 456 * MS));
    assert_eq!(parse_time("02:03,5"), Some(123 * S + 500 * MS));
    assert_eq!(parse_time("0:00:01.50"), Some(S + 500 * MS));
    assert_eq!(parse_time("100:00:00,000"), Some(360_000 * S));
    assert_eq!(parse_time("00:00:01"), Some(S));
    assert_eq!(parse_time("00 : 00 : 01 , 000"), Some(S));
    assert_eq!(parse_time("00:00:01,123456789123"), Some(S + 123_456_789));
    for bad in ["", "1", "aa:00:01,000", "00:00:01,0x0", "-1:00:00,000", "1:2:3:4,000", "99999999999999:00:00,000", ":00:01", "00:00:01,"] {
        let r = parse_time(bad);
        assert!(r.is_none() || bad == "00:00:01,", "{bad}: {r:?}");
    }
}

#[test]
fn subrip_with_its_tags_and_line_ends() {
    for nl in ["\n", "\r\n", "\r"] {
        let srt = "1\n00:00:01,000 --> 00:00:02,500\n<i>Hello</i> <b>there</b>\nsecond <font color=\"#ff0000\">line</font>\n\n2\n00:00:03,000 --> 00:00:04,000 X1:100 X2:200 Y1:10 Y2:20\n{\\an8}<u>Top</u> <3\n\n".replace('\n', nl);
        let cues = parse_text(&format!("\u{FEFF}{srt}"));
        assert_eq!(cues.len(), 2, "{nl:?}");
        assert_eq!((cues[0].start_ns, cues[0].end_ns), (S, 2 * S + 500 * MS));
        assert_eq!(cues[0].lines, ["Hello there", "second line"]);
        assert_eq!(cues[0].marks, [Mark { italic: true, bold: false }, Mark::default()]);
        assert_eq!(cues[1].lines, ["Top <3"]);
        assert_eq!(cues[1].start_ns, 3 * S);
    }
}

#[test]
fn subrip_odd_forms() {
    // dots, no hours, spaces, no numbers, no blank line before the next cue, out of order
    let srt = "3\n00:10.000-->00:12.000\nthird\n1\n  00:00:01.000   -->   00:00:02.000  \nfirst\n\n\n\n00:00:05,000 --> 00:00:07,000\nno number\n2\n00:00:01,500 --> 00:00:03,000\noverlapping\n";
    let cues = parse_text(srt);
    assert_eq!(texts(&cues), ["first", "overlapping", "no number", "third"]);
    let subs = Subtitles::new(cues);
    assert_eq!(texts(&subs.at(S + 700 * MS).into_iter().cloned().collect::<Vec<_>>()), ["first", "overlapping"]);
    assert!(subs.at(4 * S).is_empty());
    assert!(subs.at(2 * S).iter().any(|c| c.text() == "overlapping") && subs.at(2 * S).len() == 1, "end is not shown");
    assert_eq!(subs.next_change(0), Some(S));
    assert_eq!(subs.next_change(S + 700 * MS), Some(2 * S));
    assert_eq!(subs.next_change(12 * S), None);
}

#[test]
fn broken_cues_are_skipped_not_a_panic() {
    let srt = "1\n00:00:aa,000 --> 00:00:02,000\nbad start\n\n2\n00:00:05,000 --> 00:00:04,000\nends before it starts\n\n3\n00:00:06,000 --> \nno end\n\n4\n99999999999999:00:00,000 --> 99999999999999:00:01,000\ntoo far\n\n5\n00:00:07,000 --> 00:00:08,000\n\n6\n00:00:09,000 --> 00:00:10,000\ngood\n\n7\n-->\n\n";
    let cues = parse_text(srt);
    assert_eq!(texts(&cues), ["good"]);
    assert!(parse_file(b"").is_empty());
    assert!(parse_file(b"\xEF\xBB\xBF").is_empty());
    assert!(parse_file(b"WEBVTT").is_empty());
    assert!(parse_file(b"[Events]\nDialogue: 0,0:00:01.00").is_empty());
}

#[test]
fn a_huge_cue_is_cut() {
    let long = "ก".repeat(10_000);
    let many = "x\n".repeat(500);
    let srt = format!("1\n00:00:01,000 --> 00:00:02,000\n{long}\n\n2\n00:00:03,000 --> 00:00:04,000\n{many}\n");
    let cues = parse_text(&srt);
    assert_eq!(cues[0].lines[0].chars().count(), MAX_CHARS);
    assert_eq!(cues[1].lines.len(), MAX_LINES);
    assert_eq!(cues[1].lines.len(), cues[1].marks.len());
    let ass = format!("[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{}\n", "y\\N".repeat(1000));
    assert!(parse_text(&ass)[0].lines.len() <= MAX_LINES);
}

#[test]
fn webvtt() {
    let vtt = "WEBVTT - a film\nKind: captions\nLanguage: th\n\nNOTE this is\na note --> with an arrow-looking thing? no\n\nSTYLE\n::cue { color: yellow }\n\nREGION\nid:fred\n\nintro\n00:01.000 --> 00:04.000 position:10%,line-left align:left size:35%\n<v Roger Bingham>We are in New York City\n\n2\n00:00:05.000 --> 00:00:06.000\n<c.yellow>Tom &amp; Jerry</c> &lt;3 &nbsp;<i>now</i> <00:00:05.500>later\n\n00:00:07.000 --> 00:00:08.000\n<lang th>สวัสดี</lang> <ruby>漢<rt>kan</rt></ruby>\n";
    let cues = parse_text(vtt);
    assert_eq!(texts(&cues), ["We are in New York City", "Tom & Jerry <3 \u{A0}now later", "สวัสดี 漢kan"]);
    assert_eq!((cues[0].start_ns, cues[0].end_ns), (S, 4 * S));
    assert_eq!(detect(vtt), Format::WebVtt);
}

#[test]
fn ass_and_ssa() {
    let ass = "[Script Info]\nTitle: x\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize\nStyle: Default,Tahoma,20\n\n[Events]\nFormat: Layer, Start, End, Style, Actor, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:03.50,Default,,0,0,0,,{\\i1}Hello{\\i0}, world\\Nsecond, line\\nthird\\hword\nComment: 0,0:00:01.00,0:00:03.50,Default,,0,0,0,,not shown\nDialogue: 1,0:00:02.00,0:00:04.00,Sign,,0,0,0,,{\\an8\\pos(10,10)\\b1}Top{\\b0}\nDialogue: 0,0:00:02.00,0:00:04.00,Draw,,0,0,0,,{\\p1}m 0 0 l 100 0 100 100 0 100{\\p0}\nDialogue: 0,0:00:05.00,0:00:06.00,Draw,,0,0,0,,before{\\p2}m 0 0 l 1 1{\\p0} after\nDialogue: 0,0:00:07.00,0:00:06.00,Default,,0,0,0,,backwards\nDialogue: 0,0:00:xx.00,0:00:08.00,Default,,0,0,0,,bad\nDialogue: 0,0:00:09.00\n";
    let cues = parse_text(ass);
    assert_eq!(detect(ass), Format::Ass);
    assert_eq!(texts(&cues), ["Hello, world\nsecond, line\nthird\u{A0}word", "Top", "before after"]);
    assert_eq!(cues[0].marks[0], Mark { italic: true, bold: false });
    assert_eq!(cues[0].marks[1], Mark::default());
    assert_eq!(cues[1].marks[0], Mark { italic: false, bold: true });
    assert_eq!((cues[0].start_ns, cues[0].end_ns), (S, 3 * S + 500 * MS));
    // columns in another order (Text last, as the format requires)
    let ass = "[Events]\nFormat: Start, End, Layer, Text\nDialogue: 0:00:01.00,0:00:02.00,0,a, b, c\n";
    assert_eq!(texts(&parse_text(ass)), ["a, b, c"]);
    // SSA with Marked and no Format line
    let ssa = "[Script Info]\nScriptType: v4.00\n\n[Events]\nDialogue: Marked=0,0:00:01.00,0:00:02.00,*Default,,0000,0000,0000,,ssa text\n";
    assert_eq!(texts(&parse_text(ssa)), ["ssa text"]);
    // Dialogue lines outside [Events] are not cues
    let odd = "[Script Info]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,no\n[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,yes\n";
    assert_eq!(texts(&parse_text(odd)), ["yes"]);
}

#[test]
fn matroska_blocks() {
    let c = packet_cue("S_TEXT/UTF8", "<i>สวัสดี</i>\r\nครับ".as_bytes(), 5 * S, 2 * S).unwrap();
    assert_eq!((c.start_ns, c.end_ns, c.lines.clone()), (5 * S, 7 * S, vec!["สวัสดี".to_string(), "ครับ".into()]));
    assert!(c.marks[0].italic);
    let c = packet_cue("S_TEXT/ASS", b"12,0,Default,,0,0,0,,{\\i1}Hi, there\\Nyou", S, S).unwrap();
    assert_eq!(c.text(), "Hi, there\nyou");
    let c = packet_cue("S_TEXT/SSA", b"1,Marked=0,Default,,0,0,0,,old", S, S).unwrap();
    assert_eq!(c.text(), "old");
    let c = packet_cue("S_TEXT/WEBVTT", b"<v Bob>a &amp; b", S, S).unwrap();
    assert_eq!(c.text(), "a & b");
    assert!(packet_cue("S_HDMV/PGS", b"x", 0, 0).is_none());
    assert!(packet_cue("S_TEXT/ASS", b"1,0,Default", 0, 0).is_none());
    assert!(packet_cue("S_TEXT/UTF8", b"", 0, 0).is_none());
    assert!(packet_cue("S_TEXT/UTF8", b"\xFF\xFE broken", 0, S).is_some());
    // blocks with no duration end at the next one, 5 seconds at most
    let mut subs = Subtitles::default();
    subs.push(packet_cue("S_TEXT/UTF8", b"a", S, 0).unwrap());
    subs.push(packet_cue("S_TEXT/UTF8", b"b", 3 * S, 0).unwrap());
    assert_eq!(subs.cues()[0].end_ns, 3 * S);
    assert_eq!(subs.cues()[1].end_ns, 8 * S);
    assert_eq!(subs.at(2 * S)[0].text(), "a");
    assert_eq!(subs.at(7 * S)[0].text(), "b");
    assert!(subs.at(8 * S).is_empty());
}

/// "สวัสดีครับ" in TIS-620 bytes, then the same as a Windows-874 SubRip file.
#[test]
fn thai_in_tis620_and_windows_874() {
    let tis: &[u8] = &[0xCA, 0xC7, 0xD1, 0xCA, 0xB4, 0xD5, 0xA4, 0xC3, 0xD1, 0xBA];
    assert_eq!(decode_text(tis), "สวัสดีครับ");
    let mut file = b"1\r\n00:00:01,000 --> 00:00:02,000\r\n".to_vec();
    file.extend_from_slice(tis);
    // Windows-874's ellipsis, quotes and dash
    file.extend_from_slice(b" \x85 \x93\xA1\x94 \x96 \x97 \x80\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\n");
    file.extend_from_slice(&[0xE0, 0xC3, 0xD7, 0xE8, 0xCD, 0xA7, 0xB7, 0xD5, 0xE8, 0x20, 0xF1, 0xF2]); // เรื่องที่ ๑๒
    let cues = parse_file(&file);
    assert_eq!(texts(&cues), ["สวัสดีครับ … “ก” – — €", "เรื่องที่ ๑๒"]);
    // every Thai byte maps into the Thai block
    for b in (0xA1..=0xDAu8).chain(0xDF..=0xFB) {
        let c = windows_874(b) as u32;
        assert!((0x0E01..=0x0E5B).contains(&c), "{b:#x}");
    }
    assert_eq!(windows_874(0xFC), '\u{FFFD}');
}

#[test]
fn other_encodings() {
    let text = "1\n00:00:01,000 --> 00:00:02,000\nไทย é\n";
    let le: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let be: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    for bytes in [[&[0xFF, 0xFE][..], &le].concat(), [&[0xFE, 0xFF][..], &be].concat(), le.clone()] {
        assert_eq!(texts(&parse_file(&bytes)), ["ไทย é"]);
    }
    let u32le: Vec<u8> = [0xFF, 0xFE, 0, 0].into_iter().chain(text.chars().flat_map(|c| (c as u32).to_le_bytes())).collect();
    assert_eq!(texts(&parse_file(&u32le)), ["ไทย é"]);
    // Latin-1 French is not taken for Thai; 1252's quotes
    let latin = b"1\n00:00:01,000 --> 00:00:02,000\nCaf\xE9 cr\xE8me \x93br\xFBl\xE9e\x94\n";
    assert_eq!(texts(&parse_file(latin)), ["Café crème “brûlée”"]);
    // UTF-8 with and without a BOM
    assert_eq!(texts(&parse_file(text.as_bytes())), ["ไทย é"]);
    assert_eq!(texts(&parse_file(&[b"\xEF\xBB\xBF", text.as_bytes()].concat())), ["ไทย é"]);
    // odd lengths and lone surrogates do not panic
    decode_text(&[0xFF, 0xFE, 0x00, 0xD8, 0x41]);
    decode_text(&[0xFE, 0xFF, 0xD8]);
    decode_text(&[0xFF, 0xFE, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 1]);
}

/// A line of a million `<`, `{\\` or `&#` is read in one pass, not one pass for each.
#[test]
fn long_lines_of_openers_are_quick() {
    for opener in ["<", "{\\", "&#1"] {
        let line = opener.repeat(300_000);
        let t = std::time::Instant::now();
        let srt = format!("WEBVTT\n\n00:01.000 --> 00:02.000\n{line}\n");
        let cues = parse_text(&srt);
        let ass = format!("[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,D,,0,0,0,,{line}\n");
        parse_text(&ass);
        let s = t.elapsed().as_secs_f64();
        assert!(s < 5.0, "{opener}: {s} s");
        assert!(cues[0].lines[0].chars().count() <= MAX_CHARS);
    }
}

#[test]
fn random_bytes_never_panic() {
    let mut x = 0x1234_5678_9abc_def0u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let seeds: [&[u8]; 3] = [b"1\n00:00:01,000 --> 00:00:02,000\n<i>a</i>\n\n", b"WEBVTT\n\n00:01.000 --> 00:02.000\n&amp;<c>x</c>\n", b"[Events]\nFormat: Layer, Start, End, Text\nDialogue: 0,0:00:01.00,0:00:02.00,{\\p1}x{\\i1\\b700}\\N\\h\n"];
    for i in 0..3000 {
        let mut b = seeds[i % 3].to_vec();
        for _ in 0..1 + next() % 8 {
            let at = (next() as usize) % (b.len() + 1);
            match next() % 3 {
                0 if at < b.len() => b[at] = next() as u8,
                1 => b.insert(at, [b'<', b'>', b'{', b'}', b'\\', b'&', b';', b':', b',', b'\n', 0xE0, 0x0D][next() as usize % 12]),
                _ => b.truncate(at),
            }
        }
        let cues = parse_file(&b);
        for c in &cues {
            assert_eq!(c.lines.len(), c.marks.len());
            assert!(c.end_ns > c.start_ns);
        }
        let subs = Subtitles::new(cues);
        subs.at(1_500_000_000);
        subs.next_change(0);
        for codec in ["S_TEXT/UTF8", "S_TEXT/ASS", "S_TEXT/WEBVTT"] {
            packet_cue(codec, &b, 0, 0);
        }
    }
}

/// 10 000 cues and some that last the whole film: lookups give what a plain scan gives, and are
/// quick.
#[test]
fn ten_thousand_cues() {
    let mut cues = Vec::new();
    let mut x = 77u64;
    for i in 0..10_000u64 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let start = i * 700 * MS + (x >> 40) % (300 * MS);
        cues.push(Cue { start_ns: start, end_ns: start + 500 * MS + (x >> 20) % (3 * S), lines: vec![i.to_string()], marks: vec![Mark::default()] });
    }
    // a sign shown all film long, and one for an hour
    cues.push(Cue { start_ns: 0, end_ns: 7200 * S, lines: vec!["sign".into()], marks: vec![Mark::default()] });
    cues.push(Cue { start_ns: 100 * S, end_ns: 3700 * S, lines: vec!["hour".into()], marks: vec![Mark::default()] });
    cues.reverse();
    let subs = Subtitles::new(cues.clone());
    assert_eq!(subs.len(), 10_002);
    for k in 0..2000u64 {
        let t = k * 3_517 * MS + 123;
        let got: Vec<&Cue> = subs.at(t);
        let mut want: Vec<&Cue> = subs.cues().iter().filter(|c| c.start_ns <= t && t < c.end_ns).collect();
        want.sort_by_key(|c| c.start_ns);
        assert_eq!(got, want, "{t}");
    }
    let t0 = std::time::Instant::now();
    let mut n = 0;
    for k in 0..100_000u64 {
        n += subs.at(k * 70 * MS).len();
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    eprintln!("100 000 lookups among 10 002 cues: {ms:.1} ms ({n} cues found)");
    // a scan would be about 10 000 x 100 000 steps; the tree is a few hundred thousand
    assert!(ms < 3000.0, "{ms}");
}

/// A Matroska track's blocks as they come while playing: in order, read again after seeking
/// back, one out of order; 20 000 pushes stay quick (no rebuild for each).
#[test]
fn blocks_pushed_as_they_come() {
    let cue = |t: u64, d: u64, s: &str| packet_cue("S_TEXT/UTF8", s.as_bytes(), t * S, d * S).unwrap();
    let mut subs = Subtitles::default();
    for (t, d, s) in [(1, 2, "a"), (4, 0, "b"), (4, 1, "b2"), (6, 0, "c"), (20, 0, "d")] {
        subs.push(cue(t, d, s));
    }
    // seeking back reads them again
    for (t, d, s) in [(1, 2, "a"), (4, 0, "b"), (6, 0, "c")] {
        subs.push(cue(t, d, s));
    }
    assert_eq!(texts(subs.cues()), ["a", "b", "b2", "c", "d"]);
    assert_eq!(subs.cues().iter().map(|c| c.end_ns / S).collect::<Vec<_>>(), [3, 6, 5, 11, 25]);
    // one out of order: the open cue before it now ends at it
    subs.push(cue(5, 0, "late"));
    assert_eq!(texts(subs.cues()), ["a", "b", "b2", "late", "c", "d"]);
    assert_eq!(subs.cues()[1].end_ns, 5 * S);
    assert_eq!(subs.cues()[3].end_ns, 6 * S);
    assert_eq!(texts(&subs.at(4 * S + 1).into_iter().cloned().collect::<Vec<_>>()), ["b", "b2"]);
    let t0 = std::time::Instant::now();
    let mut big = Subtitles::default();
    for i in 0..20_000u64 {
        big.push(Cue { start_ns: i * S, end_ns: i * S, lines: vec![i.to_string()], marks: vec![Mark::default()] });
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    eprintln!("20 000 blocks pushed: {ms:.1} ms");
    assert_eq!(big.at(10_000 * S + 1)[0].text(), "10000");
    assert_eq!(big.cues()[19_998].end_ns, 19_999 * S);
    assert!(ms < 2000.0, "{ms}");
}

#[test]
fn languages_by_name() {
    assert_eq!(language_of("th"), Some("th"));
    assert_eq!(language_of("Thai"), Some("th"));
    assert_eq!(language_of("2_Thai"), Some("th"));
    assert_eq!(language_of("tha.forced"), Some("th"));
    assert_eq!(language_of("ไทย"), Some("th"));
    assert_eq!(language_of("en"), Some("en"));
    assert_eq!(language_of("3_English.SDH"), Some("en"));
    assert_eq!(language_of("fr"), None);
    assert_eq!(language_of("the"), None);
    assert_eq!(language_of(""), None);
}

#[test]
fn files_beside_a_film() {
    let dir = std::env::temp_dir().join(format!("phai-video-subs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Subs").join("My Film.2020")).unwrap();
    std::fs::create_dir_all(dir.join("My Film.2020.thai.srt.d")).unwrap();
    for name in [
        "My Film.2020.mkv",
        "My Film.2020.srt",
        "My Film.2020.en.srt",
        "my film.2020.TH.SRT",
        "My Film.2020.thai.ass",
        "My Film.2020.fr.vtt",
        "My Film.2020.ssa",
        "My Film.2020.txt",
        "My Film.2020.nfo",
        "Other Film.srt",
        "My Film.2020 2.srt",
        "My Film.2020_th.srt",
        "My Film.2020 extra.idx",
        "Subs/My Film.2020.tha.srt",
        "Subs/Unrelated.srt",
        "Subs/My Film.2020/2_Thai.srt",
        "Subs/My Film.2020/3_English.srt",
        "Subs/My Film.2020/notes.txt",
    ] {
        std::fs::write(dir.join(name), b"").unwrap();
    }
    let found: Vec<String> = find_beside(&dir.join("My Film.2020.mkv")).iter().map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/")).collect();
    let _ = std::fs::remove_dir_all(&dir);
    let thai: Vec<&String> = found.iter().take(5).collect();
    assert_eq!(found.len(), 10, "{found:?}");
    for t in ["my film.2020.TH.SRT", "My Film.2020_th.srt", "My Film.2020.thai.ass", "Subs/My Film.2020.tha.srt", "Subs/My Film.2020/2_Thai.srt"] {
        assert!(thai.iter().any(|f| f.as_str() == t), "{t} not among the first: {found:?}");
    }
    // Thai SubRip before Thai ASS
    assert!(found.iter().position(|f| f == "My Film.2020.thai.ass").unwrap() > found.iter().position(|f| f == "my film.2020.TH.SRT").unwrap());
    assert_eq!(&found[5..7], ["My Film.2020.srt", "My Film.2020.ssa"]);
    assert!(found[7..9].contains(&"My Film.2020.en.srt".to_string()) && found[7..9].contains(&"Subs/My Film.2020/3_English.srt".to_string()), "{found:?}");
    assert_eq!(found[9..], ["My Film.2020.fr.vtt"]);
    assert!(find_beside(Path::new("")).is_empty());
    assert!(find_beside(Path::new("/no/such/place/film.mkv")).is_empty());
}
