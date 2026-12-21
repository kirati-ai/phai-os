//! Each system against the values the specification's algorithms give, and the worked examples it
//! shows (CSS Counter Styles 3; the Ready-made note for thai-alpha).

use super::*;

fn s() -> Styles {
    Styles::new()
}

#[test]
fn thai_numbers_and_letters() {
    let s = s();
    assert_eq!(s.text("thai", 0), "๐");
    assert_eq!(s.text("thai", 2569), "๒๕๖๙");
    assert_eq!(s.marker("thai", 1), "๑. ");
    assert_eq!(s.text("thai", -12), "-๑๒", "numeric takes a sign");
    assert_eq!(s.text("thai-alpha", 1), "ก");
    assert_eq!(s.text("thai-alpha", 41), "ฮ", "41 letters (Ready-made, ฃ and ฅ left out)");
    assert_eq!(s.text("thai-alpha", 42), "กก", "bijective: after ฮ comes กก");
    assert_eq!(s.text("thai-alpha", 43), "กข");
    assert_eq!(s.text("thai-alpha", 0), "0", "alphabetic starts at 1: decimal below");
    assert_eq!(s.text("lao", 7), "໗");
    assert_eq!(s.text("khmer", 10), "១០");
}

#[test]
fn the_simple_systems() {
    let s = s();
    assert_eq!(s.text("decimal", -5), "-5");
    assert_eq!(s.text("decimal-leading-zero", 7), "07");
    assert_eq!(s.text("decimal-leading-zero", -7), "-7", "the sign counts toward the pad");
    assert_eq!(s.text("decimal-leading-zero", 123), "123");
    assert_eq!(s.text("lower-alpha", 26), "z");
    assert_eq!(s.text("lower-alpha", 27), "aa");
    assert_eq!(s.text("upper-alpha", 702), "ZZ");
    assert_eq!(s.text("upper-alpha", 703), "AAA");
    assert_eq!(s.text("lower-greek", 24), "ω");
    assert_eq!(s.marker("disc", 5), "• ");
    assert_eq!(s.marker("disclosure-closed", 1), "▸ ");
    assert_eq!(s.marker("cjk-decimal", 2026), "二〇二六、");
    assert_eq!(s.marker("hiragana", 1), "あ、");
    assert_eq!(s.text("cjk-earthly-branch", 13), "子子");
    assert_eq!(s.text("none", 3), "");
    assert_eq!(s.text("no-such-style", 3), "3", "a name not known is decimal");
}

#[test]
fn additive_styles() {
    let s = s();
    assert_eq!(s.text("upper-roman", 1999), "MCMXCIX");
    assert_eq!(s.text("lower-roman", 3999), "mmmcmxcix");
    assert_eq!(s.text("lower-roman", 4000), "4000", "out of range: decimal");
    assert_eq!(s.text("lower-roman", 0), "0");
    assert_eq!(s.text("armenian", 1999), "ՌՋՂԹ");
    assert_eq!(s.text("lower-armenian", 19), "ժթ");
    assert_eq!(s.text("georgian", 10000), "ჵ");
    assert_eq!(s.text("georgian", 1918), "ჩშიჱ", "1000 900 10 8");
    assert_eq!(s.text("hebrew", 15), "טו", "15 is ט and ו, not י and ה");
    assert_eq!(s.text("hebrew", 16), "טז");
    assert_eq!(s.text("hebrew", 5786), "ה׳תשפו");
    assert_eq!(s.text("hebrew", 11000), "11000");
}

#[test]
fn chinese_longhand() {
    let s = s();
    let c = |v| s.text("simp-chinese-informal", v);
    assert_eq!(c(0), "零");
    assert_eq!(c(10), "十", "10 to 19 drop their 一");
    assert_eq!(c(11), "十一");
    assert_eq!(c(20), "二十");
    assert_eq!(c(101), "一百零一", "a zero within, written once");
    assert_eq!(c(110), "一百一十", "beyond 19 the 一 stays");
    assert_eq!(c(1001), "一千零一", "two zeros within, one 零");
    assert_eq!(c(1010), "一千零一十");
    assert_eq!(c(9999), "九千九百九十九");
    assert_eq!(c(-35), "负三十五");
    assert_eq!(c(10000), "10000", "out of range: decimal");
    assert_eq!(s.text("simp-chinese-formal", 10), "壹拾", "formal keeps its 壹");
    assert_eq!(s.text("trad-chinese-formal", 3020), "參仟零貳拾");
    assert_eq!(s.text("trad-chinese-informal", -1), "負一");
    assert_eq!(s.marker("trad-chinese-informal", 2), "二、");
}

#[test]
fn japanese_and_korean() {
    let s = s();
    assert_eq!(s.text("japanese-informal", 1), "一");
    assert_eq!(s.text("japanese-informal", 10), "十");
    assert_eq!(s.text("japanese-informal", 1010), "千十", "no zeros written");
    assert_eq!(s.text("japanese-informal", 2345), "二千三百四十五");
    assert_eq!(s.text("japanese-informal", 0), "〇");
    assert_eq!(s.text("japanese-informal", -3), "マイナス三");
    assert_eq!(s.text("japanese-formal", 15), "壱拾伍");
    assert_eq!(s.text("japanese-formal", 1100), "壱阡壱百");
    assert_eq!(s.text("korean-hangul-formal", 12), "일십이");
    assert_eq!(s.marker("korean-hangul-formal", 0), "영, ");
    assert_eq!(s.text("korean-hangul-formal", -1), "마이너스 일");
    assert_eq!(s.text("korean-hanja-informal", 100), "百");
    assert_eq!(s.text("korean-hanja-formal", 2000), "貳仟");
}

/// The specification's own examples of ethiopic-numeric (section 7.2).
#[test]
fn ethiopic_numbers() {
    let s = s();
    let e = |v| s.text("ethiopic-numeric", v);
    assert_eq!(e(1), "፩");
    assert_eq!(e(100), "፻");
    assert_eq!(e(78010092), "፸፰፻፩፼፺፪");
    assert_eq!(e(780100000092), "፸፰፻፩፼፼፺፪");
    assert_eq!(e(10000), "፼", "the first group of 1 loses its digit");
    assert_eq!(e(0), "0", "from 1 up");
    assert_eq!(s.marker("ethiopic-numeric", 2), "፪/ ");
}

#[test]
fn counter_style_rules() {
    let mut s = s();
    let css = r#"
        /* Thai bullets with a closing bracket */
        @counter-style thai-paren { system: extends thai; suffix: ") "; }
        @counter-style circled { system: fixed; symbols: '\2460' '\2461' '\2462'; suffix: " "; }
        @counter-style dice { system: additive; range: 1 infinite; additive-symbols: 6 ⚅, 5 ⚄, 4 ⚃, 3 ⚂, 2 ⚁, 1 ⚀; suffix: " "; }
        @counter-style triangle { system: cyclic; symbols: ‣; suffix: " "; }
        @counter-style padded { system: numeric; symbols: "0" "1" "2" "3" "4" "5" "6" "7" "8" "9"; pad: 3 "0"; negative: "(" ")"; }
        @counter-style loop-a { system: extends loop-b; }
        @counter-style loop-b { system: extends loop-a; }
        @counter-style decimal { system: cyclic; symbols: x; }
        @counter-style few { system: symbolic; symbols: '*' '†'; range: 1 3; fallback: upper-roman; }
        @counter-style none { system: cyclic; symbols: x; }
        @media print { p { color: black } }
    "#;
    assert_eq!(s.parse(css).unwrap(), 9, "none is not a name a rule may take");
    assert_eq!(s.marker("thai-paren", 12), "๑๒) ", "extends: thai's digits, its own suffix");
    assert_eq!(s.text("circled", 2), "②", "CSS escapes in strings");
    assert_eq!(s.text("circled", 4), "4", "past its symbols: decimal");
    assert_eq!(s.text("dice", 9), "⚅⚂");
    assert_eq!(s.marker("triangle", 3), "‣ ");
    assert_eq!(s.text("padded", 7), "007");
    assert_eq!(s.text("padded", -7), "(7)", "the sign's two letters count toward the pad of 3");
    assert_eq!(s.text("padded", -1234), "(1234)");
    assert_eq!(s.text("loop-a", 5), "5", "a loop of extends is decimal");
    assert_eq!(s.text("decimal", 5), "5", "decimal cannot be redefined");
    assert_eq!(s.text("few", 3), "**", "symbolic: * † **");
    assert_eq!(s.text("few", 4), "IV", "out of range: its fallback");
}

#[test]
fn letters_count_a_thai_letter_with_its_marks_as_one() {
    assert_eq!(letters("กี้"), 1);
    assert_eq!(letters("๑๒"), 2);
}

/// Word's number formats: values Microsoft Word gave (phai-office's tests/files/word/numfmt-word.tsv,
/// where all 3,816 of the formats matched are checked; these are the ones that show Word's ways).
#[test]
fn word_writes_numbers_its_own_way() {
    let s = s();
    let list = |f: &str, v: i64| s.marker(crate::word::list_style(f).unwrap(), v);
    let field = |f: &str, v: i64| s.marker(crate::word::switch_style(f).unwrap(), v);
    // letters: each round once more, the count round 30; Thai's 41 letters the same way
    assert_eq!(list("lowerLetter", 27), "aa");
    assert_eq!(list("upperLetter", 121), "QQQQQ");
    assert_eq!(list("upperLetter", 32767), "G", "1261 rounds: one letter");
    assert_eq!(list("thaiLetters", 42), "กก");
    assert_eq!(list("thaiLetters", 1000), "ณ".repeat(25));
    assert_eq!(list("lowerLetter", 0), " ", "a space where it cannot");
    assert_eq!(list("chicago", 5), "**");
    // Roman numerals: MMMM, and round 32767 past it
    assert_eq!(list("upperRoman", 4000), "MMMM");
    assert_eq!(list("upperRoman", 99999), "MDCXCVIII");
    // digits: Thai and Hindi round 32767 in a list, decimal not
    assert_eq!(list("thaiNumbers", 99999), "๑๖๙๘");
    assert_eq!(list("decimal", 99999), "99999");
    // words
    assert_eq!(list("cardinalText", 121), "One hundred twenty-one");
    assert_eq!(list("ordinalText", 1000), "One thousandth");
    assert_eq!(list("cardinalText", 1_000_000), "");
    assert_eq!(list("thaiCounting", 121), "หนึ่งร้อยยี่สิบเอ็ด");
    assert_eq!(list("thaiCounting", 1_000_000), "หนึ่งล้าน");
    assert_eq!(list("bahtText", 5), "5", "lists write money as decimal");
    assert_eq!(list("numberInDash", 7), "- 7 -");
    assert_eq!(list("hex", 99999), "");
    // fields: the same within Word's bounds for fields, its error past them
    assert_eq!(field("CardText", 21), "twenty-one");
    assert_eq!(field("DollarText", 1), "one and 00/100");
    assert_eq!(field("ROMAN", 4), "IV");
    assert_eq!(field("roman", 0), " ");
    assert_eq!(field("roman", 99999), crate::word::FIELD_ERROR);
    assert_eq!(field("ThaiArabic", 0), crate::word::FIELD_ERROR);
    assert_eq!(field("ThaiLetter", 27), "พ");
    assert_eq!(field("Ordinal", 22), "22nd");
    // East Asia: Word's own symbols, its 戍 for 11 among them
    assert_eq!(list("ideographZodiac", 11), "戍");
    assert_eq!(list("decimalEnclosedCircle", 21), "21");
    assert_eq!(list("koreanDigital2", 0), "\u{F9B2}");
    assert_eq!(list("koreanDigital2", 10), "一零");
    assert_eq!(list("iroha", 121), "ヰ");
    // a format not matched to Word yet has no style: its caller writes decimal
    assert_eq!(crate::word::list_style("hebrew1"), None);
}
