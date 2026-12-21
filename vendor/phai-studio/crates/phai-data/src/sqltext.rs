//! SQL written for a person: a statement laid out a clause a line ([`format`]), and the
//! statements a table's SQL box starts from ([`select_all`], [`select`], [`insert`], [`update`],
//! [`delete`]) - names quoted as the connection takes them, values left as `'[value-1]'` to type
//! over.
//!
//! [`format`] only moves spaces and line ends and writes keywords in capitals: what is quoted
//! (strings, names), comments and every other word stay as they are, so the statement means the
//! same.

/// A piece of a statement.
#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// A word: a keyword, a name, a number.
    Word(String),
    /// Something quoted - 'text', "name", `name`, [name] - as written.
    Quoted(String),
    /// `-- to the end of the line` (without its line end) or `/* ... */`.
    Comment(String),
    /// One character: ( ) , ; . = + and the rest.
    Punct(char),
}

fn tokens(sql: &str) -> Vec<Tok> {
    let c: Vec<char> = sql.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '-' && c.get(i + 1) == Some(&'-') {
            let start = i;
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            out.push(Tok::Comment(c[start..i].iter().collect::<String>().trim_end().to_string()));
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let start = i;
            i += 2;
            while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(c.len());
            out.push(Tok::Comment(c[start..i].iter().collect()));
        } else if matches!(ch, '\'' | '"' | '`' | '[') {
            let close = if ch == '[' { ']' } else { ch };
            let start = i;
            i += 1;
            while i < c.len() {
                if c[i] == '\\' && ch == '\'' && i + 1 < c.len() {
                    // MySQL's \' inside a string.
                    i += 2;
                    continue;
                }
                if c[i] == close {
                    // A doubled quote is one quote inside.
                    if close != ']' && c.get(i + 1) == Some(&close) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(Tok::Quoted(c[start..i.min(c.len())].iter().collect()));
        } else if ch.is_alphanumeric() || ch == '_' || ch == '$' || ch == '@' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$' || c[i] == '@') {
                i += 1;
            }
            out.push(Tok::Word(c[start..i].iter().collect()));
        } else {
            out.push(Tok::Punct(ch));
            i += 1;
        }
    }
    out
}

/// Words written in capitals.
const KEYWORDS: &[&str] = &[
    "ADD", "ALL", "ALTER", "AND", "AS", "ASC", "BETWEEN", "BY", "CASE", "CREATE", "CROSS", "DEFAULT", "DELETE", "DESC", "DISTINCT", "DROP", "ELSE", "END", "EXISTS", "FROM", "FULL", "GROUP", "HAVING", "IN", "INDEX", "INNER", "INSERT", "INTO", "IS", "JOIN", "KEY", "LEFT", "LIKE", "LIMIT", "NATURAL", "NOT", "NULL", "OFFSET", "ON", "OR", "ORDER", "OUTER", "PRIMARY", "REPLACE", "RIGHT", "SELECT", "SET", "TABLE", "THEN", "UNION", "UNIQUE", "UPDATE", "USING", "VALUES", "VIEW", "WHEN", "WHERE", "WITH",
];

fn keyword(w: &str) -> Option<String> {
    let up = w.to_ascii_uppercase();
    KEYWORDS.contains(&up.as_str()).then_some(up)
}

/// The clauses that start a line of their own, their words on the lines under them.
/// Longest first: `GROUP BY` before `GROUP`.
const CLAUSES: &[&[&str]] = &[
    &["INSERT", "INTO"],
    &["DELETE", "FROM"],
    &["GROUP", "BY"],
    &["ORDER", "BY"],
    &["UNION", "ALL"],
    &["SELECT", "DISTINCT"],
    &["SELECT"],
    &["FROM"],
    &["WHERE"],
    &["HAVING"],
    &["LIMIT"],
    &["OFFSET"],
    &["SET"],
    &["VALUES"],
    &["UPDATE"],
    &["UNION"],
];

/// Joins: a line of their own, the table and its ON on it.
const JOINS: &[&[&str]] = &[
    &["LEFT", "OUTER", "JOIN"],
    &["RIGHT", "OUTER", "JOIN"],
    &["FULL", "OUTER", "JOIN"],
    &["LEFT", "JOIN"],
    &["RIGHT", "JOIN"],
    &["FULL", "JOIN"],
    &["INNER", "JOIN"],
    &["CROSS", "JOIN"],
    &["NATURAL", "JOIN"],
    &["JOIN"],
];

/// How many words at `at` make `seq` (as keywords), if they do.
fn starts(t: &[Tok], at: usize, seq: &[&str]) -> bool {
    seq.iter().enumerate().all(|(k, w)| matches!(t.get(at + k), Some(Tok::Word(x)) if x.eq_ignore_ascii_case(w)))
}

const INDENT: &str = "    ";

/// `sql` laid out a clause a line, as phpMyAdmin's Format does it: the clause's keyword alone on
/// its line, what it takes indented under it, a list's items a line each, `AND` / `OR` starting
/// their lines, a blank line between statements. Keywords in capitals; nothing else changed.
pub fn format(sql: &str) -> String {
    let t = tokens(sql);
    let mut out = String::new();
    let mut depth = 0usize;
    // Whether a top-level comma breaks the line: in SELECT, SET, GROUP BY, ORDER BY.
    let mut list = false;
    // Tokens since INSERT INTO: its table's columns take a space before their parenthesis.
    let mut after_insert: Option<usize> = None;
    let mut i = 0;
    // What was written last, for the space before the next.
    let mut prev: Option<Tok> = None;
    let newline = |out: &mut String, indent: bool| {
        while out.ends_with(' ') {
            out.pop();
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if indent {
            out.push_str(INDENT);
        }
    };
    while i < t.len() {
        if depth == 0 {
            if let Some(seq) = CLAUSES.iter().find(|s| starts(&t, i, s)) {
                newline(&mut out, false);
                out.push_str(&seq.join(" "));
                list = matches!(seq[0], "SELECT" | "SET" | "GROUP" | "ORDER");
                after_insert = (seq[0] == "INSERT").then_some(0);
                i += seq.len();
                // INSERT INTO t (a, b): the table and its columns on the line under it.
                newline(&mut out, true);
                prev = None;
                continue;
            }
            if let Some(seq) = JOINS.iter().find(|s| starts(&t, i, s)) {
                newline(&mut out, false);
                out.push_str(&seq.join(" "));
                list = false;
                i += seq.len();
                prev = Some(Tok::Word("JOIN".into()));
                continue;
            }
            if let Some(Tok::Word(w)) = t.get(i) {
                if w.eq_ignore_ascii_case("AND") || w.eq_ignore_ascii_case("OR") {
                    // Not the AND of BETWEEN x AND y.
                    let between = t[..i].iter().rev().take(4).any(|x| matches!(x, Tok::Word(b) if b.eq_ignore_ascii_case("BETWEEN")));
                    if !between {
                        newline(&mut out, true);
                        out.push_str(&w.to_ascii_uppercase());
                        prev = Some(Tok::Word("AND".into()));
                        i += 1;
                        continue;
                    }
                }
            }
        }
        let tok = t[i].clone();
        match &tok {
            Tok::Punct(';') => {
                while out.ends_with(' ') || out.ends_with('\n') {
                    out.pop();
                }
                out.push_str(";\n\n");
                depth = 0;
                list = false;
                prev = None;
                i += 1;
                continue;
            }
            Tok::Punct(',') if depth == 0 && list => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push(',');
                newline(&mut out, true);
                prev = None;
                i += 1;
                continue;
            }
            Tok::Comment(text) => {
                if !out.is_empty() && !out.ends_with('\n') && !out.ends_with(INDENT) {
                    out.push(' ');
                }
                out.push_str(text);
                if text.starts_with("--") {
                    out.push('\n');
                    if depth == 0 && !out.ends_with("\n\n") {
                        out.push_str(INDENT);
                    }
                }
                prev = None;
                i += 1;
                continue;
            }
            _ => {}
        }
        // A space before it, or none.
        let table_columns = after_insert == Some(1) && tok == Tok::Punct('(');
        after_insert = after_insert.map(|n| n + 1);
        let tight = match (&prev, &tok) {
            (None, _) => true,
            _ if table_columns => false,
            (_, Tok::Punct(',' | ')' | '.' | ';')) => true,
            (Some(Tok::Punct('(' | '.')), _) => true,
            // count(*), a function's parenthesis on its name - not a keyword's: IN (, VALUES (.
            (Some(Tok::Word(w)), Tok::Punct('(')) => keyword(w).is_none(),
            (Some(Tok::Quoted(q)), Tok::Punct('(')) => !q.starts_with('\''),
            _ => false,
        };
        if !tight && !out.ends_with(' ') && !out.ends_with('\n') {
            out.push(' ');
        }
        match &tok {
            Tok::Word(w) => out.push_str(&keyword(w).unwrap_or_else(|| w.clone())),
            Tok::Quoted(q) => out.push_str(q),
            Tok::Punct(p) => {
                if *p == '(' {
                    depth += 1;
                } else if *p == ')' {
                    depth = depth.saturating_sub(1);
                }
                out.push(*p);
            }
            Tok::Comment(_) => {}
        }
        prev = Some(tok);
        i += 1;
    }
    while out.ends_with(' ') || out.ends_with('\n') {
        out.pop();
    }
    out
}

/// `SELECT * FROM t WHERE 1` - what a table's SQL box starts with.
pub fn select_all(table: &str) -> String {
    format!("SELECT * FROM {table} WHERE 1")
}

/// `SELECT a, b FROM t WHERE 1`, `columns` quoted already.
pub fn select(table: &str, columns: &[String]) -> String {
    if columns.is_empty() {
        return select_all(table);
    }
    format!("SELECT {} FROM {table} WHERE 1", columns.join(", "))
}

/// `INSERT INTO t (a, b) VALUES ('[value-1]', '[value-2]')`.
pub fn insert(table: &str, columns: &[String]) -> String {
    let values: Vec<String> = (1..=columns.len()).map(|n| format!("'[value-{n}]'")).collect();
    format!("INSERT INTO {table} ({}) VALUES ({})", columns.join(", "), values.join(", "))
}

/// `UPDATE t SET a = '[value-1]', b = '[value-2]' WHERE 1`.
pub fn update(table: &str, columns: &[String]) -> String {
    let set: Vec<String> = columns.iter().enumerate().map(|(k, c)| format!("{c} = '[value-{}]'", k + 1)).collect();
    format!("UPDATE {table} SET {} WHERE 1", set.join(", "))
}

/// `DELETE FROM t WHERE 0` - nothing deleted until the person writes which rows.
pub fn delete(table: &str) -> String {
    format!("DELETE FROM {table} WHERE 0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_statement_a_clause_a_line() {
        assert_eq!(format("select * from `book` where 1"), "SELECT\n    *\nFROM\n    `book`\nWHERE\n    1");
        assert_eq!(
            format("SELECT id, name, count(*) AS n FROM t LEFT JOIN u ON u.id = t.uid WHERE a = 1 and b in (1, 2) group by id, name order by n desc limit 10"),
            "SELECT\n    id,\n    name,\n    count(*) AS n\nFROM\n    t\nLEFT JOIN u ON u.id = t.uid\nWHERE\n    a = 1\n    AND b IN (1, 2)\nGROUP BY\n    id,\n    name\nORDER BY\n    n DESC\nLIMIT\n    10"
        );
        assert_eq!(format("update t set a = 1, b = 'x' where id = 3"), "UPDATE\n    t\nSET\n    a = 1,\n    b = 'x'\nWHERE\n    id = 3");
        assert_eq!(format("insert into t (a, b) values (1, 'two')"), "INSERT INTO\n    t (a, b)\nVALUES\n    (1, 'two')");
        assert_eq!(format("delete from t where x between 1 and 5"), "DELETE FROM\n    t\nWHERE\n    x BETWEEN 1 AND 5");
    }

    #[test]
    fn what_is_quoted_stays_as_it_is() {
        // Keywords inside strings and names, a doubled quote, MySQL's \', commas in a string.
        let sql = "select 'from where, and' as \"select\", `order` from t where s = 'it''s' or s = 'a\\'b'";
        let f = format(sql);
        assert!(f.contains("'from where, and' AS \"select\","), "{f}");
        assert!(f.contains("`order`"), "{f}");
        assert!(f.contains("s = 'it''s'\n    OR s = 'a\\'b'"), "{f}");
        // Every token there, in order: only the spaces moved.
        let squash = |s: &str| s.split_whitespace().collect::<String>().to_ascii_uppercase();
        assert_eq!(squash(&f), squash(sql));
    }

    #[test]
    fn statements_and_comments() {
        let f = format("select 1; -- the next\nselect 2 /* two */ from t;");
        assert_eq!(f, "SELECT\n    1;\n\n-- the next\nSELECT\n    2 /* two */\nFROM\n    t;");
    }

    #[test]
    fn formatted_twice_is_formatted_once() {
        for sql in ["select a, b from t where a = 1 and b = 2", "insert into t (a) values (1); update t set a = 2 where 1", "select x from t join u on t.a = u.a where x like 'a%' order by x"] {
            let once = format(sql);
            assert_eq!(format(&once), once, "{sql}");
        }
    }

    #[test]
    fn the_statements_a_sql_box_starts_from() {
        let cols = vec!["`id`".to_string(), "`name`".to_string()];
        assert_eq!(select_all("`book`"), "SELECT * FROM `book` WHERE 1");
        assert_eq!(select("`book`", &cols), "SELECT `id`, `name` FROM `book` WHERE 1");
        assert_eq!(insert("`book`", &cols), "INSERT INTO `book` (`id`, `name`) VALUES ('[value-1]', '[value-2]')");
        assert_eq!(update("`book`", &cols), "UPDATE `book` SET `id` = '[value-1]', `name` = '[value-2]' WHERE 1");
        assert_eq!(delete("`book`"), "DELETE FROM `book` WHERE 0");
        assert_eq!(select("t", &[]), "SELECT * FROM t WHERE 1");
    }
}
