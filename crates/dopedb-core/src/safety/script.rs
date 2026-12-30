//! Splits an editor's text into statements.
//!
//! The scanner only has to find where a statement ends. It skips quoted text,
//! dollar quotes and comments, and keeps the body of a `CREATE TRIGGER`,
//! `PROCEDURE`, `FUNCTION` or `EVENT` together, whose inner statements end with
//! semicolons of their own. MySQL runs what stands inside `/*! … */`, so there such a
//! comment is part of the SQL.

use super::classify::{Analysis, analyze};
use super::{Dialect, Effect};

/// One statement of a script, and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub sql: String,
    /// The word it starts with, in capitals.
    pub verb: String,
    /// Characters before this statement in the script it came from.
    pub offset: usize,
    pub analysis: Analysis,
    /// Several queries of DopeDB's own in one text, for one trip to the server.
    pub(crate) batch: bool,
}

impl Statement {
    pub fn effect(&self) -> &Effect {
        &self.analysis.effect
    }

    /// A query DopeDB wrote itself, such as a page of a table.
    pub(crate) fn own_query(sql: String) -> Self {
        Self {
            sql,
            verb: "SELECT".into(),
            offset: 0,
            analysis: Analysis {
                effect: Effect::Read,
                targets: Vec::new(),
                count_sql: None,
                is_query: true,
            },
            batch: false,
        }
    }

    pub(crate) fn own_batch(queries: &[String]) -> Self {
        Self {
            batch: true,
            ..Self::own_query(queries.join(";\n"))
        }
    }
}

/// Every executable statement of `script`, in order. Comments on their own are not
/// statements.
///
/// A script that is wrapped in a plain `BEGIN` and `COMMIT` loses the wrapping: DopeDB
/// runs every script in one transaction of its own anyway. `BEGIN READ ONLY` asks for
/// something else, so it stays, and the rules refuse it.
pub fn statements(script: &str, dialect: impl Into<Dialect>) -> Vec<Statement> {
    let dialect = dialect.into();
    let mut found: Vec<Statement> = split(script, dialect)
        .into_iter()
        .map(|(start, sql)| Statement {
            offset: script[..start].chars().count(),
            verb: first_word(sql, dialect).to_ascii_uppercase(),
            analysis: analyze(sql, dialect),
            sql: sql.to_owned(),
            batch: false,
        })
        .collect();
    let is_plain = |statement: &Statement, openings: &[&str]| {
        let is =
            |word: &str, known: &[&str]| known.iter().any(|known| word.eq_ignore_ascii_case(known));
        let mut words = words(&statement.sql, dialect);
        *statement.effect() == Effect::Transaction
            && words.next().is_some_and(|first| is(first, openings))
            && words.all(|word| is(word, &["transaction", "work"]))
    };
    if let [first, .., last] = found.as_slice()
        && is_plain(first, &["begin", "start"])
        && is_plain(last, &["commit", "end"])
    {
        found.pop();
        found.remove(0);
    }
    found
}

fn first_word(sql: &str, dialect: Dialect) -> &str {
    words(sql, dialect).next().unwrap_or_default()
}

/// The bare words of a statement, in order: nothing from quoted text or comments.
pub(super) fn words(sql: &str, dialect: Dialect) -> impl Iterator<Item = &str> {
    let bytes = sql.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < bytes.len() {
            if let Some(end) = hidden_sql(bytes, at, dialect)
                .or_else(|| comment_end(bytes, at, dialect))
                .or_else(|| quoted_end(bytes, at, dialect))
            {
                at = end;
            } else if is_word(bytes[at]) {
                let start = at;
                at = word_end(bytes, at);
                return Some(&sql[start..at]);
            } else {
                at += 1;
            }
        }
        None
    })
}

/// Whether a statement holds SQL that only some servers run, inside `/*! … */`.
pub(super) fn hides_sql(sql: &str, dialect: Dialect) -> bool {
    let bytes = sql.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if hidden_sql(bytes, at, dialect).is_some() {
            return true;
        }
        at = comment_end(bytes, at, dialect)
            .or_else(|| quoted_end(bytes, at, dialect))
            .unwrap_or(at + 1);
    }
    false
}

/// Where the SQL starts inside a comment such as `/*!80000 … */`, which MySQL runs, or
/// `/*M! … */`, which MariaDB runs. A number says from which version on.
fn hidden_sql(bytes: &[u8], at: usize, dialect: Dialect) -> Option<usize> {
    if dialect != Dialect::Mysql {
        return None;
    }
    let text = &bytes[at..];
    let opening = [&b"/*!"[..], b"/*M!"]
        .into_iter()
        .find(|opening| text.starts_with(opening))?
        .len();
    let version = text[opening..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    Some(at + opening + version)
}

/// Byte offset and text of each statement, without the closing semicolon.
fn split(script: &str, dialect: Dialect) -> Vec<(usize, &str)> {
    let bytes = script.as_bytes();
    let mut found = Vec::new();
    let mut start = 0;
    let mut at = 0;
    let mut body = Body::default();
    // Whether the current segment holds anything besides whitespace and comments.
    let mut executable = false;

    while at < bytes.len() {
        let byte = bytes[at];
        if let Some(end) = comment_end(bytes, at, dialect) {
            executable |= hidden_sql(bytes, at, dialect).is_some();
            at = end;
            continue;
        }
        if byte == b';' && !body.is_open() {
            push(&mut found, script, start, at, executable);
            at += 1;
            start = at;
            executable = false;
            body = Body::default();
            continue;
        }
        if !byte.is_ascii_whitespace() {
            executable = true;
        }
        if let Some(end) = quoted_end(bytes, at, dialect) {
            at = end;
        } else if is_word(byte) {
            let end = word_end(bytes, at);
            if dialect != Dialect::Postgres {
                body.word(&script[at..end]);
            }
            at = end;
        } else {
            at += 1;
        }
    }
    push(&mut found, script, start, bytes.len(), executable);
    found
}

fn push<'a>(
    found: &mut Vec<(usize, &'a str)>,
    script: &'a str,
    start: usize,
    end: usize,
    executable: bool,
) {
    if !executable {
        return;
    }
    let segment = &script[start..end];
    let leading = segment.len() - segment.trim_start().len();
    found.push((start + leading, segment.trim()));
}

pub(crate) fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// A name may hold a `$`, though not start with one.
fn is_name(byte: u8) -> bool {
    is_word(byte) || byte == b'$'
}

/// End of the word that starts at `at`.
pub(crate) fn word_end(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && is_name(bytes[at]) {
        at += 1;
    }
    at
}

pub(crate) fn comment_end(bytes: &[u8], at: usize, dialect: Dialect) -> Option<usize> {
    let line_end = |from: usize| {
        // Only PostgreSQL ends a line at a carriage return.
        let ends = |&byte: &u8| byte == b'\n' || (byte == b'\r' && dialect == Dialect::Postgres);
        bytes[from..]
            .iter()
            .position(ends)
            .map_or(bytes.len(), |length| from + length)
    };
    match &bytes[at..] {
        // MySQL only starts a comment when whitespace follows the dashes: `1--1`.
        [b'-', b'-', rest @ ..]
            if dialect != Dialect::Mysql
                || rest
                    .first()
                    .is_none_or(|&byte| byte == b' ' || byte.is_ascii_control()) =>
        {
            Some(line_end(at))
        }
        [b'#', ..] if dialect == Dialect::Mysql => Some(line_end(at)),
        [b'/', b'*', ..] => {
            let mut depth = 1;
            let mut at = at + 2;
            while at < bytes.len() && depth > 0 {
                if bytes[at..].starts_with(b"*/") {
                    depth -= 1;
                    at += 2;
                } else if dialect == Dialect::Postgres && bytes[at..].starts_with(b"/*") {
                    // Only PostgreSQL nests block comments.
                    depth += 1;
                    at += 2;
                } else {
                    at += 1;
                }
            }
            Some(at)
        }
        _ => None,
    }
}

/// End of the quoted text that starts at `at`, or `None` when none starts here.
pub(crate) fn quoted_end(bytes: &[u8], at: usize, dialect: Dialect) -> Option<usize> {
    let quote = bytes[at];
    match quote {
        b'\'' | b'"' => {
            let escapes = match dialect {
                Dialect::Mysql => true,
                // E'it\'s' is the only PostgreSQL literal with backslash escapes.
                Dialect::Postgres => {
                    quote == b'\''
                        && at > 0
                        && matches!(bytes[at - 1], b'e' | b'E')
                        && (at < 2 || !is_name(bytes[at - 2]))
                }
                Dialect::Sqlite => false,
            };
            Some(closing(bytes, at + 1, quote, escapes))
        }
        b'`' if dialect != Dialect::Postgres => Some(closing(bytes, at + 1, b'`', false)),
        b'[' if dialect == Dialect::Sqlite => Some(
            bytes[at..]
                .iter()
                .position(|&byte| byte == b']')
                .map_or(bytes.len(), |length| at + length + 1),
        ),
        b'$' if dialect == Dialect::Postgres && (at == 0 || !is_name(bytes[at - 1])) => {
            let mut end = at + 1;
            while end < bytes.len() && is_word(bytes[end]) {
                end += 1;
            }
            // `$1` is a parameter, not a tag.
            if bytes.get(end) != Some(&b'$') || bytes[at + 1].is_ascii_digit() {
                return None;
            }
            let tag = &bytes[at..=end];
            Some(
                bytes[end + 1..]
                    .windows(tag.len())
                    .position(|window| window == tag)
                    .map_or(bytes.len(), |length| end + 1 + length + tag.len()),
            )
        }
        _ => None,
    }
}

fn closing(bytes: &[u8], mut at: usize, quote: u8, escapes: bool) -> usize {
    while at < bytes.len() {
        if escapes && bytes[at] == b'\\' {
            at += 2;
        } else if bytes[at] == quote {
            if bytes.get(at + 1) == Some(&quote) {
                at += 2;
            } else {
                return at + 1;
            }
        } else {
            at += 1;
        }
    }
    bytes.len()
}

/// Follows `BEGIN … END` inside a stored program.
#[derive(Default)]
struct Body {
    words: usize,
    creates: bool,
    program: bool,
    depth: usize,
    /// The previous word was `END`, so this one may name what it closes.
    ended: bool,
}

impl Body {
    fn is_open(&self) -> bool {
        self.depth > 0
    }

    fn word(&mut self, word: &str) {
        let is = |keyword: &str| word.eq_ignore_ascii_case(keyword);
        self.words += 1;
        if self.words == 1 {
            self.creates = is("create");
        }
        if !self.creates {
            return;
        }
        if !self.program {
            self.program = ["trigger", "procedure", "function", "event"]
                .into_iter()
                .any(is);
            return;
        }
        if std::mem::take(&mut self.ended) {
            // `END IF`, `END LOOP` close blocks that were never counted.
            if ["if", "loop", "while", "repeat"].into_iter().any(is) {
                self.depth += 1;
                return;
            }
            if is("case") {
                return;
            }
        }
        if is("begin") || is("case") {
            self.depth += 1;
        } else if is("end") && self.depth > 0 {
            self.depth -= 1;
            self.ended = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(script: &str, dialect: Dialect) -> Vec<&str> {
        split(script, dialect)
            .into_iter()
            .map(|(_, sql)| sql)
            .collect()
    }

    #[test]
    fn semicolons_inside_text_and_comments_do_not_split() {
        assert_eq!(
            texts(
                "SELECT ';' ; -- a; b\nSELECT $$;$$, $tag$ ; $tag$, $1; /* ; /* ; */ ; */ SELECT E'\\';'",
                Dialect::Postgres
            ),
            [
                "SELECT ';'",
                "-- a; b\nSELECT $$;$$, $tag$ ; $tag$, $1",
                "/* ; /* ; */ ; */ SELECT E'\\';'",
            ]
        );
        assert_eq!(
            texts(
                "SELECT `a;b`, 'it\\';s', 1--1; # x;\nSELECT 2",
                Dialect::Mysql
            ),
            ["SELECT `a;b`, 'it\\';s', 1--1", "# x;\nSELECT 2"]
        );
        assert_eq!(
            texts("SELECT [a;b], 'x\\'; SELECT 2;; -- end", Dialect::Sqlite),
            ["SELECT [a;b], 'x\\'", "SELECT 2"]
        );
        assert!(texts(" ; -- nothing\n /* here */ ;", Dialect::Postgres).is_empty());
        // The end of a name may look like the start of quoted text.
        for sql in ["SELECT 1 a$$b$; SELECT '$b$'", "SELECT a$e'\\'; SELECT ''"] {
            assert_eq!(texts(sql, Dialect::Postgres).len(), 2, "{sql}");
        }
    }

    #[test]
    fn mysql_runs_what_a_marked_comment_holds() {
        assert_eq!(
            texts(
                "/*!40101 SET NAMES utf8 */; /* plain */; /*M! SELECT 1; */",
                Dialect::Mysql
            ),
            ["/*!40101 SET NAMES utf8 */", "/*M! SELECT 1; */"]
        );
        assert_eq!(
            first_word("/* a */ -- b\n /*!50003 KILL */ 5", Dialect::Mysql),
            "KILL"
        );
        assert!(hides_sql("SELECT 1 /*! + 1 */", Dialect::Mysql));
        assert!(!hides_sql("SELECT '/*! + 1 */' /* ! */", Dialect::Mysql));
        assert!(!hides_sql("SELECT 1 /*! + 1 */", Dialect::Postgres));
    }

    #[test]
    fn a_stored_program_stays_in_one_piece() {
        let trigger = "CREATE TRIGGER t AFTER INSERT ON a BEGIN UPDATE b SET n = CASE WHEN 1 THEN 2 END; DELETE FROM c; END";
        assert_eq!(
            texts(&format!("{trigger}; SELECT 1"), Dialect::Sqlite),
            [trigger, "SELECT 1"]
        );
        let procedure = "CREATE PROCEDURE p() BEGIN IF 1 THEN SELECT 1; END IF; WHILE 0 DO SELECT 2; END WHILE; END";
        assert_eq!(
            texts(&format!("{procedure};\nSELECT 1"), Dialect::Mysql),
            [procedure, "SELECT 1"]
        );
        // A plain transaction script is not a stored program.
        assert_eq!(texts("BEGIN; SELECT 1; END", Dialect::Sqlite).len(), 3);
    }

    #[test]
    fn a_script_loses_the_transaction_around_it_and_nothing_else() {
        let kept = |script| -> Vec<String> {
            statements(script, Dialect::Postgres)
                .into_iter()
                .map(|statement| statement.sql)
                .collect()
        };
        assert_eq!(
            kept("BEGIN; UPDATE a SET b = 1; COMMIT;"),
            ["UPDATE a SET b = 1"]
        );
        assert_eq!(kept("start transaction; SELECT 1; END"), ["SELECT 1"]);
        assert_eq!(
            kept("-- one\nBEGIN WORK; SELECT 1; COMMIT -- end"),
            ["SELECT 1"]
        );
        // A script that rolls back on purpose must not turn into one that commits, and
        // one that must not write not into one that does.
        for script in [
            "BEGIN; DELETE FROM a; ROLLBACK",
            "BEGIN READ ONLY; DELETE FROM a; COMMIT",
            "BEGIN; DELETE FROM a; COMMIT AND CHAIN",
        ] {
            assert_eq!(kept(script).len(), 3, "{script}");
        }
        assert_eq!(kept("BEGIN; DELETE FROM a").len(), 2);
    }

    #[test]
    fn offsets_count_characters_so_error_positions_line_up() {
        let found = statements("SELECT '한글';\n  SELECT 2", Dialect::Postgres);
        assert_eq!(found[1].offset, 15);
        assert_eq!(found[1].sql, "SELECT 2");
    }
}
