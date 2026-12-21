//! The predefined counter styles: CSS Counter Styles 3 section 6 (simple), section 7 (complex),
//! and `thai-alpha` from the W3C's Ready-made Counter Styles (section 44, "Thai").

use crate::{Style, System};

/// Ten digits from `zero` on (each script's digits are in order in Unicode).
fn digits(zero: char) -> Vec<String> {
    (0..10).map(|i| char::from_u32(zero as u32 + i).unwrap().to_string()).collect()
}

fn numeric(name: &str, zero: char) -> Style {
    let mut s = Style::new(name, System::Numeric, &[]);
    s.symbols = digits(zero);
    s
}

fn split(list: &str) -> Vec<&str> {
    list.split_whitespace().collect()
}

/// Additive tuples from "weight symbol" pairs.
fn tuples(list: &str) -> Vec<(u64, &str)> {
    let w = split(list);
    w.chunks(2).map(|p| (p[0].parse().unwrap(), p[1])).collect()
}

/// An East Asian additive style of section 7.1.2 / 7.1.3: its digits 1 to 9, its markers for 10,
/// 100, 1000, its zero; "1 followed by a marker" written as `one_marker` (the formal ones keep their
/// 1: 壱百; the informal ones drop it: 百).
fn east_asian(name: &str, digits: [&str; 9], markers: [&str; 3], zero: &str, keep_one: bool, negative: &str, suffix: &str) -> Style {
    let mut t: Vec<(u64, String)> = Vec::new();
    for (p, m) in [(1000u64, markers[2]), (100, markers[1]), (10, markers[0])] {
        for d in (1..=9u64).rev() {
            let digit = if d == 1 && !keep_one { "" } else { digits[d as usize - 1] };
            t.push((d * p, format!("{digit}{m}")));
        }
    }
    for d in (1..=9u64).rev() {
        t.push((d, digits[d as usize - 1].to_string()));
    }
    t.push((0, zero.to_string()));
    let mut s = Style::new(name, System::Additive, &[]).range(Some(-9999), Some(9999)).negative(negative, "").suffix(suffix);
    s.additive = t;
    s
}

pub fn all() -> Vec<Style> {
    let mut v = vec![
        // 6.1 numeric
        Style::new("decimal", System::Numeric, &split("0 1 2 3 4 5 6 7 8 9")),
        Style::new("decimal-leading-zero", System::Numeric, &split("0 1 2 3 4 5 6 7 8 9")).pad(2, "0"),
        numeric("arabic-indic", '٠'),
        numeric("bengali", '০'),
        numeric("cambodian", '០'),
        numeric("khmer", '០'),
        numeric("devanagari", '०'),
        numeric("gujarati", '૦'),
        numeric("gurmukhi", '੦'),
        numeric("kannada", '೦'),
        numeric("lao", '໐'),
        numeric("malayalam", '൦'),
        numeric("mongolian", '᠐'),
        numeric("myanmar", '၀'),
        numeric("oriya", '୦'),
        numeric("persian", '۰'),
        numeric("tamil", '௦'),
        numeric("telugu", '౦'),
        numeric("thai", '๐'),
        numeric("tibetan", '༠'),
        Style::new("cjk-decimal", System::Numeric, &split("〇 一 二 三 四 五 六 七 八 九")).suffix("、"),
        // 6.2 alphabetic
        Style::new("lower-alpha", System::Alphabetic, &split("a b c d e f g h i j k l m n o p q r s t u v w x y z")),
        Style::new("lower-latin", System::Alphabetic, &split("a b c d e f g h i j k l m n o p q r s t u v w x y z")),
        Style::new("upper-alpha", System::Alphabetic, &split("A B C D E F G H I J K L M N O P Q R S T U V W X Y Z")),
        Style::new("upper-latin", System::Alphabetic, &split("A B C D E F G H I J K L M N O P Q R S T U V W X Y Z")),
        Style::new("lower-greek", System::Alphabetic, &split("α β γ δ ε ζ η θ ι κ λ μ ν ξ ο π ρ σ τ υ φ χ ψ ω")),
        Style::new("hiragana", System::Alphabetic, &split("あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の は ひ ふ へ ほ ま み む め も や ゆ よ ら り る れ ろ わ ゐ ゑ を ん")).suffix("、"),
        Style::new("hiragana-iroha", System::Alphabetic, &split("い ろ は に ほ へ と ち り ぬ る を わ か よ た れ そ つ ね な ら む う ゐ の お く や ま け ふ こ え て あ さ き ゆ め み し ゑ ひ も せ す")).suffix("、"),
        Style::new("katakana", System::Alphabetic, &split("ア イ ウ エ オ カ キ ク ケ コ サ シ ス セ ソ タ チ ツ テ ト ナ ニ ヌ ネ ノ ハ ヒ フ ヘ ホ マ ミ ム メ モ ヤ ユ ヨ ラ リ ル レ ロ ワ ヰ ヱ ヲ ン")).suffix("、"),
        Style::new("katakana-iroha", System::Alphabetic, &split("イ ロ ハ ニ ホ ヘ ト チ リ ヌ ル ヲ ワ カ ヨ タ レ ソ ツ ネ ナ ラ ム ウ ヰ ノ オ ク ヤ マ ケ フ コ エ テ ア サ キ ユ メ ミ シ ヱ ヒ モ セ ス")).suffix("、"),
        Style::new("cjk-earthly-branch", System::Alphabetic, &split("子 丑 寅 卯 辰 巳 午 未 申 酉 戌 亥")).suffix("、"),
        Style::new("cjk-heavenly-stem", System::Alphabetic, &split("甲 乙 丙 丁 戊 己 庚 辛 壬 癸")).suffix("、"),
        // Ready-made Counter Styles, section 44 (Thai)
        Style::new("thai-alpha", System::Alphabetic, &split("ก ข ค ง จ ฉ ช ซ ฌ ญ ฎ ฏ ฐ ฑ ฒ ณ ด ต ถ ท ธ น บ ป ผ ฝ พ ฟ ภ ม ย ร ล ว ศ ษ ส ห ฬ อ ฮ")),
        // 6.3 cyclic (6.4 the disclosure triangles)
        Style::new("disc", System::Cyclic, &["•"]).suffix(" "),
        Style::new("circle", System::Cyclic, &["◦"]).suffix(" "),
        Style::new("square", System::Cyclic, &["▪"]).suffix(" "),
        Style::new("disclosure-open", System::Cyclic, &["▾"]).suffix(" "),
        Style::new("disclosure-closed", System::Cyclic, &["▸"]).suffix(" "),
    ];
    // 6.5 additive
    let add = |name: &str, list: &str, hi: i64| Style::new(name, System::Additive, &[]).range(Some(1), Some(hi)).additive(&tuples(list));
    v.push(add("lower-roman", "1000 m 900 cm 500 d 400 cd 100 c 90 xc 50 l 40 xl 10 x 9 ix 5 v 4 iv 1 i", 3999));
    v.push(add("upper-roman", "1000 M 900 CM 500 D 400 CD 100 C 90 XC 50 L 40 XL 10 X 9 IX 5 V 4 IV 1 I", 3999));
    let armenian = "9000 Ք 8000 Փ 7000 Ւ 6000 Ց 5000 Ր 4000 Տ 3000 Վ 2000 Ս 1000 Ռ 900 Ջ 800 Պ 700 Չ 600 Ո 500 Շ 400 Ն 300 Յ 200 Մ 100 Ճ 90 Ղ 80 Ձ 70 Հ 60 Կ 50 Ծ 40 Խ 30 Լ 20 Ի 10 Ժ 9 Թ 8 Ը 7 Է 6 Զ 5 Ե 4 Դ 3 Գ 2 Բ 1 Ա";
    v.push(add("armenian", armenian, 9999));
    v.push(add("upper-armenian", armenian, 9999));
    v.push(add("lower-armenian", "9000 ք 8000 փ 7000 ւ 6000 ց 5000 ր 4000 տ 3000 վ 2000 ս 1000 ռ 900 ջ 800 պ 700 չ 600 ո 500 շ 400 ն 300 յ 200 մ 100 ճ 90 ղ 80 ձ 70 հ 60 կ 50 ծ 40 խ 30 լ 20 ի 10 ժ 9 թ 8 ը 7 է 6 զ 5 ե 4 դ 3 գ 2 բ 1 ա", 9999));
    v.push(add("georgian", "10000 ჵ 9000 ჰ 8000 ჯ 7000 ჴ 6000 ხ 5000 ჭ 4000 წ 3000 ძ 2000 ც 1000 ჩ 900 შ 800 ყ 700 ღ 600 ქ 500 ფ 400 ჳ 300 ტ 200 ს 100 რ 90 ჟ 80 პ 70 ო 60 ჲ 50 ნ 40 მ 30 ლ 20 კ 10 ი 9 თ 8 ჱ 7 ზ 6 ვ 5 ე 4 დ 3 გ 2 ბ 1 ა", 19999));
    v.push(add("hebrew", "10000 י׳ 9000 ט׳ 8000 ח׳ 7000 ז׳ 6000 ו׳ 5000 ה׳ 4000 ד׳ 3000 ג׳ 2000 ב׳ 1000 א׳ 400 ת 300 ש 200 ר 100 ק 90 צ 80 פ 70 ע 60 ס 50 נ 40 מ 30 ל 20 כ 19 יט 18 יח 17 יז 16 טז 15 טו 10 י 9 ט 8 ח 7 ז 6 ו 5 ה 4 ד 3 ג 2 ב 1 א", 10999));
    // 7.1 East Asian longhand
    let chinese = |name: &str, formal: bool, simplified: bool| Style::new(name, System::Chinese { formal, simplified }, &[]).negative(if simplified { "负" } else { "負" }, "").suffix("、");
    v.push(chinese("simp-chinese-informal", false, true));
    v.push(chinese("simp-chinese-formal", true, true));
    v.push(chinese("trad-chinese-informal", false, false));
    v.push(chinese("trad-chinese-formal", true, false));
    v.push(east_asian("japanese-informal", ["一", "二", "三", "四", "五", "六", "七", "八", "九"], ["十", "百", "千"], "〇", false, "マイナス", "、"));
    v.push(east_asian("japanese-formal", ["壱", "弐", "参", "四", "伍", "六", "七", "八", "九"], ["拾", "百", "阡"], "零", true, "マイナス", "、"));
    v.push(east_asian("korean-hangul-formal", ["일", "이", "삼", "사", "오", "육", "칠", "팔", "구"], ["십", "백", "천"], "영", true, "마이너스 ", ", "));
    v.push(east_asian("korean-hanja-informal", ["一", "二", "三", "四", "五", "六", "七", "八", "九"], ["十", "百", "千"], "零", false, "마이너스 ", ", "));
    v.push(east_asian("korean-hanja-formal", ["壹", "貳", "參", "四", "五", "六", "七", "八", "九"], ["拾", "百", "仟"], "零", true, "마이너스 ", ", "));
    // 7.2
    v.push(Style::new("ethiopic-numeric", System::Ethiopic, &[]).suffix("/ "));
    v
}
