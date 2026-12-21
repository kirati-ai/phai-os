//! Microsoft Word's number formats as counter styles: a list level's `numFmt` (ECMA-376 Part 1,
//! 17.18.59 ST_NumberFormat) and a field's `\*` number switch (17.16.4.3), each the name of a style
//! here, so a Word document's lists, page numbers and fields are written as Word writes them.
//! Every style was checked against Word value by value (phai-office's
//! tests/files/word/numfmt-word.tsv: 61 formats and 47 switches at 59 values each, Word's own
//! answers), Word's own ways kept: 4000 is MMMM, the 31st round of letters is one letter again,
//! `hex` stops at FFFF, a format that cannot write a number writes nothing (or a space, as Word's
//! Roman numerals and letters do for 0).
//!
//! ```
//! let s = phai_counter::Styles::new();
//! let f = phai_counter::word::list_style("thaiLetters").unwrap();
//! assert_eq!(s.text(f, 42), "กก");
//! let f = phai_counter::word::switch_style("CardText").unwrap();
//! assert_eq!(s.text(f, 21), "twenty-one");
//! ```

use crate::{Spelling, Style, System};

/// `count` symbols in a row of Unicode from `first`, for 1 to `count`; decimal past them.
fn fixed(name: &str, first: char, count: u32) -> Style {
    let mut s = Style::new(name, System::Fixed(1), &[]).suffix("");
    s.symbols = (0..count).map(|i| char::from_u32(first as u32 + i).unwrap().to_string()).collect();
    s
}

fn split(list: &str) -> Vec<&str> {
    list.split_whitespace().collect()
}

const LOWER: &str = "a b c d e f g h i j k l m n o p q r s t u v w x y z";
const UPPER: &str = "A B C D E F G H I J K L M N O P Q R S T U V W X Y Z";
/// Word's 41 Thai letters (as the Ready-made note's thai-alpha: without ฃ and ฅ).
const THAI: &str = "ก ข ค ง จ ฉ ช ซ ฌ ญ ฎ ฏ ฐ ฑ ฒ ณ ด ต ถ ท ธ น บ ป ผ ฝ พ ฟ ภ ม ย ร ล ว ศ ษ ส ห ฬ อ ฮ";

/// What Word shows in a field whose number its format cannot write (Word's English words; a
/// Word set to another language says it in that language).
pub const FIELD_ERROR: &str = "Error! Number cannot be represented in specified format.";

/// Word's styles, all named `word-...`; [`list_style`] and [`switch_style`] say which is which.
pub fn styles() -> Vec<Style> {
    let none = |name: &str, system: System, symbols: &[&str]| -> Style { Style::new(name, system, symbols).suffix("") };
    let mut v = vec![
        // what a format writes where it cannot write the number
        none("word-nothing", System::Cyclic, &[""]),
        none("word-space", System::Cyclic, &[" "]),
        none("word-decimal", System::Numeric, &split("0 1 2 3 4 5 6 7 8 9")),
        none("word-decimal-zero", System::Numeric, &split("0 1 2 3 4 5 6 7 8 9")).pad(2, "0"),
        none("word-upper-roman", System::WordRoman { upper: true }, &[]),
        none("word-lower-roman", System::WordRoman { upper: false }, &[]),
        none("word-upper-letter", System::WordRepeat, &split(UPPER)),
        none("word-lower-letter", System::WordRepeat, &split(LOWER)),
        none("word-thai-letter", System::WordRepeat, &split(THAI)),
        none("word-chicago", System::WordRepeat, &["*", "\u{2020}", "\u{2021}", "\u{a7}"]),
        none("word-ordinal", System::Spelled(Spelling::OrdinalSuffix), &[]),
        none("word-cardinal-text", System::Spelled(Spelling::English { first_cap: true }), &[]),
        none("word-ordinal-text", System::Spelled(Spelling::EnglishOrdinal { first_cap: true }), &[]),
        none("word-card-text", System::Spelled(Spelling::English { first_cap: false }), &[]),
        none("word-ord-text", System::Spelled(Spelling::EnglishOrdinal { first_cap: false }), &[]),
        none("word-dollar-text", System::Spelled(Spelling::Dollar), &[]),
        none("word-thai-counting", System::Spelled(Spelling::Thai), &[]),
        none("word-baht-text", System::Spelled(Spelling::Baht), &[]),
        none("word-hex", System::Numeric, &split("0 1 2 3 4 5 6 7 8 9 A B C D E F")).range(Some(0), Some(0xFFFF)),
        none("word-thai-numbers", System::WordNumeric, &split("๐ ๑ ๒ ๓ ๔ ๕ ๖ ๗ ๘ ๙")),
        // the scripts of East Asia, India and Russia
        none("word-decimal-full-width", System::Numeric, &split("０ １ ２ ３ ４ ５ ６ ７ ８ ９")),
        fixed("word-enclosed-circle", '\u{2460}', 20),
        fixed("word-enclosed-circle-chinese", '\u{2460}', 10),
        fixed("word-enclosed-fullstop", '\u{2488}', 20),
        fixed("word-enclosed-paren", '\u{2474}', 20),
        fixed("word-ideograph-enclosed-circle", '\u{3220}', 10),
        none("word-ideograph-traditional", System::Fixed(1), &split("甲 乙 丙 丁 戊 己 庚 辛 壬 癸")),
        // Word writes 11 with 戍 (U+620D), not 戌 (U+620C): kept, since Word's is what a reader sees
        none("word-ideograph-zodiac", System::Fixed(1), &split("子 丑 寅 卯 辰 巳 午 未 申 酉 戍 亥")),
        none("word-aiueo", System::Cyclic, &split("ｱ ｲ ｳ ｴ ｵ ｶ ｷ ｸ ｹ ｺ ｻ ｼ ｽ ｾ ｿ ﾀ ﾁ ﾂ ﾃ ﾄ ﾅ ﾆ ﾇ ﾈ ﾉ ﾊ ﾋ ﾌ ﾍ ﾎ ﾏ ﾐ ﾑ ﾒ ﾓ ﾔ ﾕ ﾖ ﾗ ﾘ ﾙ ﾚ ﾛ ﾜ ｦ ﾝ")).range(Some(1), None),
        none("word-aiueo-full-width", System::Cyclic, &split("ア イ ウ エ オ カ キ ク ケ コ サ シ ス セ ソ タ チ ツ テ ト ナ ニ ヌ ネ ノ ハ ヒ フ ヘ ホ マ ミ ム メ モ ヤ ユ ヨ ラ リ ル レ ロ ワ ヲ ン")).range(Some(1), None),
        none("word-iroha", System::Cyclic, &split("ｲ ﾛ ﾊ ﾆ ﾎ ﾍ ﾄ ﾁ ﾘ ﾇ ﾙ ｦ ﾜ ｶ ﾖ ﾀ ﾚ ｿ ﾂ ﾈ ﾅ ﾗ ﾑ ｳ ヰ ﾉ ｵ ｸ ﾔ ﾏ ｹ ﾌ ｺ ｴ ﾃ ｱ ｻ ｷ ﾕ ﾒ ﾐ ｼ ヱ ﾋ ﾓ ｾ ｽ ﾝ")).range(Some(1), None),
        none("word-iroha-full-width", System::Cyclic, &split("イ ロ ハ ニ ホ ヘ ト チ リ ヌ ル ヲ ワ カ ヨ タ レ ソ ツ ネ ナ ラ ム ウ ヰ ノ オ ク ヤ マ ケ フ コ エ テ ア サ キ ユ メ ミ シ ヱ ヒ モ セ ス ン")).range(Some(1), None),
        none("word-ganada", System::Cyclic, &split("가 나 다 라 마 바 사 아 자 차 카 타 파 하")).range(Some(1), None),
        none("word-chosung", System::Cyclic, &split("ㄱ ㄴ ㄷ ㄹ ㅁ ㅂ ㅅ ㅇ ㅈ ㅊ ㅋ ㅌ ㅍ ㅎ")).range(Some(1), None),
        none("word-russian-lower", System::WordRepeat, &split("а б в г д е ж з и к л м н о п р с т у ф х ц ч ш щ ы э ю я")),
        none("word-russian-upper", System::WordRepeat, &split("А Б В Г Д Е Ж З И К Л М Н О П Р С Т У Ф Х Ц Ч Ш Щ Ы Э Ю Я")),
        none("word-hindi-numbers", System::WordNumeric, &split("० १ २ ३ ४ ५ ६ ७ ८ ९")),
        none("word-ideograph-digital", System::Numeric, &split("〇 一 二 三 四 五 六 七 八 九")),
        none("word-taiwanese-digital", System::Numeric, &split("○ 一 二 三 四 五 六 七 八 九")),
        none("word-korean-digital", System::Numeric, &split("영 일 이 삼 사 오 육 칠 팔 구")),
        // 0 alone is the compatibility 零 (U+F9B2), a 0 inside a number the unified one (U+96F6)
        none("word-korean-digital2", System::Numeric, &split("零 一 二 三 四 五 六 七 八 九")).range(Some(1), Some(999_999)),
        none("word-korean-zero", System::Fixed(0), &["\u{F9B2}"]),
        none("word-japanese-digital-ten-thousand", System::Numeric, &split("〇 一 二 三 四 五 六 七 八 九")).range(Some(0), Some(9999)),
        none("word-field-japanese-digital-ten-thousand", System::Numeric, &split("〇 一 二 三 四 五 六 七 八 九")).range(Some(0), Some(9999)),
        // fields: the same numbers within Word's bounds for fields, its error past them
        none("word-error", System::Cyclic, &[FIELD_ERROR]),
        none("word-zero-space", System::Fixed(0), &[" "]),
        none("word-field-upper-letter", System::WordRepeat, &split(UPPER)).range(Some(1), Some(780)),
        none("word-field-lower-letter", System::WordRepeat, &split(LOWER)).range(Some(1), Some(780)),
        none("word-field-thai-letter", System::WordRepeat, &split(THAI)).range(Some(1), Some(1230)),
        none("word-field-upper-roman", System::WordRoman { upper: true }, &[]).range(Some(1), Some(32767)),
        none("word-field-lower-roman", System::WordRoman { upper: false }, &[]).range(Some(1), Some(32767)),
        none("word-field-card-text", System::Spelled(Spelling::English { first_cap: false }), &[]).range(Some(0), Some(999_999)),
        none("word-field-ord-text", System::Spelled(Spelling::EnglishOrdinal { first_cap: false }), &[]).range(Some(0), Some(999_999)),
        none("word-field-dollar-text", System::Spelled(Spelling::Dollar), &[]).range(Some(0), Some(999_999)),
        none("word-field-hex", System::Numeric, &split("0 1 2 3 4 5 6 7 8 9 A B C D E F")).range(Some(0), Some(0xFFFF)),
        none("word-field-thai-numbers", System::Numeric, &split("๐ ๑ ๒ ๓ ๔ ๕ ๖ ๗ ๘ ๙")).range(Some(1), Some(32767)),
        none("word-number-in-dash", System::Numeric, &split("0 1 2 3 4 5 6 7 8 9")).prefix("- "),
    ];
    // numberInDash: "- 1 -" (the suffix is the style's own, not a list's)
    if let Some(s) = v.iter_mut().find(|s| s.name == "word-number-in-dash") {
        s.suffix = " -".into();
    }
    // where each cannot: Roman numerals and letters write a space for 0, the words and hex nothing
    for s in &mut v {
        s.fallback = match s.name.as_str() {
            "word-korean-digital2" => "word-korean-zero",
            "word-korean-zero" | "word-japanese-digital-ten-thousand" => "word-nothing",
            "word-field-japanese-digital-ten-thousand" => "word-error",
            "word-upper-roman" | "word-lower-roman" | "word-upper-letter" | "word-lower-letter" | "word-thai-letter" | "word-russian-lower"
            | "word-russian-upper" => "word-space",
            "word-chicago" | "word-cardinal-text" | "word-ordinal-text" | "word-card-text" | "word-ord-text" | "word-dollar-text" | "word-hex" => {
                "word-nothing"
            }
            "word-field-upper-letter" | "word-field-lower-letter" | "word-field-upper-roman" | "word-field-lower-roman" => "word-zero-space",
            "word-field-thai-letter" => "word-space",
            "word-zero-space" | "word-field-card-text" | "word-field-ord-text" | "word-field-dollar-text" | "word-field-hex" | "word-field-thai-numbers" => {
                "word-error"
            }
            _ => "decimal",
        }
        .into();
    }
    v
}

/// The style for a list level's `numFmt` (ST_NumberFormat), none for a format not matched to
/// Word yet (the caller writes decimal, as Word does for a format it does not know).
pub fn list_style(format: &str) -> Option<&'static str> {
    Some(match format {
        "decimal" | "decimalHalfWidth" => "word-decimal",
        "decimalZero" => "word-decimal-zero",
        "upperRoman" => "word-upper-roman",
        "lowerRoman" => "word-lower-roman",
        "upperLetter" => "word-upper-letter",
        "lowerLetter" => "word-lower-letter",
        "ordinal" => "word-ordinal",
        "cardinalText" => "word-cardinal-text",
        "ordinalText" => "word-ordinal-text",
        "hex" => "word-hex",
        "chicago" => "word-chicago",
        "thaiLetters" => "word-thai-letter",
        "decimalFullWidth" | "decimalFullWidth2" => "word-decimal-full-width",
        "decimalEnclosedCircle" => "word-enclosed-circle",
        "decimalEnclosedCircleChinese" => "word-enclosed-circle-chinese",
        "japaneseDigitalTenThousand" => "word-japanese-digital-ten-thousand",
        "decimalEnclosedFullstop" => "word-enclosed-fullstop",
        "decimalEnclosedParen" => "word-enclosed-paren",
        "ideographEnclosedCircle" => "word-ideograph-enclosed-circle",
        "ideographTraditional" => "word-ideograph-traditional",
        "ideographZodiac" => "word-ideograph-zodiac",
        "aiueo" => "word-aiueo",
        "aiueoFullWidth" => "word-aiueo-full-width",
        "iroha" => "word-iroha",
        "irohaFullWidth" => "word-iroha-full-width",
        "ganada" => "word-ganada",
        "chosung" => "word-chosung",
        "russianLower" => "word-russian-lower",
        "russianUpper" => "word-russian-upper",
        "hindiNumbers" => "word-hindi-numbers",
        "ideographDigital" => "word-ideograph-digital",
        "taiwaneseDigital" => "word-taiwanese-digital",
        "koreanDigital" => "word-korean-digital",
        "koreanDigital2" => "word-korean-digital2",
        "thaiNumbers" => "word-thai-numbers",
        "thaiCounting" => "word-thai-counting",
        // Word's lists write these two as decimal (only fields spell money out)
        "bahtText" | "dollarText" => "word-decimal",
        "numberInDash" => "word-number-in-dash",
        "none" => "none",
        _ => return None,
    })
}

/// The style for a field's `\*` number switch (17.16.4.3), none for one not matched to Word yet.
/// A capital first letter of `roman` and `alphabetic` asks for capitals (`\* ROMAN`, `\* Roman`:
/// XII); the switches are matched without case.
pub fn switch_style(name: &str) -> Option<&'static str> {
    let upper = name.chars().next().is_some_and(char::is_uppercase);
    Some(match name.to_ascii_lowercase().as_str() {
        "roman" if upper => "word-field-upper-roman",
        "roman" => "word-field-lower-roman",
        "alphabetic" if upper => "word-field-upper-letter",
        "alphabetic" => "word-field-lower-letter",
        "arabic" => "word-decimal",
        "arabicdash" => "word-number-in-dash",
        "cardtext" => "word-field-card-text",
        "ordtext" => "word-field-ord-text",
        "ordinal" => "word-ordinal",
        "hex" => "word-field-hex",
        "dollartext" => "word-field-dollar-text",
        "thaiarabic" => "word-field-thai-numbers",
        "thailetter" => "word-field-thai-letter",
        "thaicardtext" => "word-thai-counting",
        "sbchar" => "word-decimal",
        "dbchar" => "word-decimal-full-width",
        "circlenum" => "word-enclosed-circle",
        "gb3" => "word-enclosed-circle-chinese",
        "gb1" => "word-enclosed-fullstop",
        "gb2" => "word-enclosed-paren",
        "gb4" => "word-ideograph-enclosed-circle",
        "zodiac1" => "word-ideograph-traditional",
        "zodiac2" => "word-ideograph-zodiac",
        "aiueo" => "word-aiueo-full-width",
        "iroha" => "word-iroha-full-width",
        "ganada" => "word-ganada",
        "chosung" => "word-chosung",
        "dbnum1" | "kanjinum1" => "word-ideograph-digital",
        "dbnum4" => "word-field-japanese-digital-ten-thousand",
        _ => return None,
    })
}
