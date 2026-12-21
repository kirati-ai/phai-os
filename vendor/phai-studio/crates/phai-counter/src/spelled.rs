//! Numbers written out in words, which no CSS system makes: Word's `cardinalText`, `ordinalText`,
//! `ordinal`, `dollarText`, `thaiCounting` and `bahtText` (ECMA-376 Part 1, 17.18.59) and the field
//! switches that match them (17.16.4.3: `CardText`, `OrdText`, `Ordinal`, `DollarText`,
//! `ThaiCardText`). Lifted from phai-office's phai-docx (its fields and numbering), where they were
//! checked against Microsoft Word value by value (phai-office tests/files/word/numfmt-word.tsv).

/// How a [`crate::System::Spelled`] style writes a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spelling {
    /// "one hundred twenty-one" (`first_cap`: "One hundred twenty-one").
    English { first_cap: bool },
    /// "one hundred twenty-first".
    EnglishOrdinal { first_cap: bool },
    /// "121st".
    OrdinalSuffix,
    /// "one hundred twenty-one and 00/100".
    Dollar,
    /// "หนึ่งร้อยยี่สิบเอ็ด".
    Thai,
    /// "หนึ่งร้อยยี่สิบเอ็ดบาทถ้วน".
    Baht,
}

/// `v` written out, or none where Word writes no words for it (the style then falls back).
pub fn spell(v: i64, how: Spelling) -> Option<String> {
    match how {
        Spelling::English { first_cap } => english(v).map(|s| cap(s, first_cap)),
        Spelling::EnglishOrdinal { first_cap } => english_ordinal(v).map(|s| cap(s, first_cap)),
        Spelling::OrdinalSuffix => (v >= 0).then(|| format!("{v}{}", ordinal_suffix(v))),
        Spelling::Dollar => english(v).map(|s| format!("{s} and 00/100")),
        Spelling::Thai => (v >= 0).then(|| thai(v)),
        Spelling::Baht => (v >= 0).then(|| format!("{}บาทถ้วน", thai(v))),
    }
}

fn cap(s: String, first: bool) -> String {
    if !first {
        return s;
    }
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => s,
    }
}

fn ordinal_suffix(n: i64) -> &'static str {
    match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen",
    "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

fn below_thousand(n: i64) -> String {
    let mut parts = Vec::new();
    if n >= 100 {
        parts.push(format!("{} hundred", ONES[(n / 100) as usize]));
    }
    let r = n % 100;
    if r > 0 || n == 0 {
        parts.push(if r < 20 {
            ONES[r as usize].to_string()
        } else if r % 10 == 0 {
            TENS[(r / 10) as usize].to_string()
        } else {
            format!("{}-{}", TENS[(r / 10) as usize], ONES[(r % 10) as usize])
        });
    }
    parts.join(" ")
}

/// English words, 0 to 999,999 ("one hundred one", "twenty-one": no "and", as Word writes them).
fn english(n: i64) -> Option<String> {
    if !(0..1_000_000).contains(&n) {
        return None;
    }
    let (th, rest) = (n / 1000, n % 1000);
    Some(match (th, rest) {
        (0, r) => below_thousand(r),
        (t, 0) => format!("{} thousand", below_thousand(t)),
        (t, r) => format!("{} thousand {}", below_thousand(t), below_thousand(r)),
    })
}

/// "first", "twenty-first", "one hundredth".
fn english_ordinal(n: i64) -> Option<String> {
    let card = english(n)?;
    let cut = card.rfind([' ', '-']).map(|i| i + 1).unwrap_or(0);
    let (head, last) = card.split_at(cut);
    let ord = match last {
        "one" => "first".to_string(),
        "two" => "second".to_string(),
        "three" => "third".to_string(),
        "five" => "fifth".to_string(),
        "eight" => "eighth".to_string(),
        "nine" => "ninth".to_string(),
        "twelve" => "twelfth".to_string(),
        w if w.ends_with('y') => format!("{}ieth", &w[..w.len() - 1]),
        w => format!("{w}th"),
    };
    Some(format!("{head}{ord}"))
}

/// A number in Thai words: หนึ่ง, สิบเอ็ด, ยี่สิบ, หนึ่งร้อยเอ็ด, หนึ่งล้าน... (`n` not negative).
pub fn thai(n: i64) -> String {
    const DIGITS: [&str; 10] = ["ศูนย์", "หนึ่ง", "สอง", "สาม", "สี่", "ห้า", "หก", "เจ็ด", "แปด", "เก้า"];
    const PLACES: [&str; 6] = ["", "สิบ", "ร้อย", "พัน", "หมื่น", "แสน"];
    if n == 0 {
        return DIGITS[0].to_string();
    }
    let mut out = String::new();
    if n >= 1_000_000 {
        out.push_str(&thai(n / 1_000_000));
        out.push_str("ล้าน");
    }
    let rest = n % 1_000_000;
    let digits: Vec<i64> = rest.to_string().chars().map(|c| c as i64 - '0' as i64).collect();
    let len = digits.len();
    for (i, d) in digits.iter().enumerate() {
        let place = len - 1 - i;
        match (place, d) {
            (_, 0) => {}
            (0, 1) if n > 9 => out.push_str("เอ็ด"),
            (1, 1) => out.push_str("สิบ"),
            (1, 2) => out.push_str("ยี่สิบ"),
            (p, d) => {
                out.push_str(DIGITS[*d as usize]);
                out.push_str(PLACES[p]);
            }
        }
    }
    out
}
