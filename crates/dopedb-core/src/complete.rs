//! What a person may want to type next in a piece of SQL.
//!
//! It reads the tables a statement already names, so columns come first, and never
//! asks the server anything: the outline is in memory.

use std::ops::Range;

use crate::catalog::{Outline, Table};
use crate::safety::Dialect;
use crate::safety::script::{comment_end, is_word, quoted_end, word_end};
use crate::sql::identifier;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Column,
    Table,
    Schema,
    Keyword,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub kind: Kind,
    pub label: String,
    /// The text to put in place, with quotes where the name needs them.
    pub insert: String,
    /// A column's type and table, or a table's columns.
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggestions {
    /// The bytes of the SQL that a suggestion replaces.
    pub replace: Range<usize>,
    pub items: Vec<Suggestion>,
}

const LIMIT: usize = 60;

const KEYWORDS: [&str; 52] = [
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "NULL",
    "IS",
    "IN",
    "LIKE",
    "BETWEEN",
    "EXISTS",
    "JOIN",
    "LEFT JOIN",
    "INNER JOIN",
    "ON",
    "USING",
    "GROUP BY",
    "ORDER BY",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "DISTINCT",
    "AS",
    "ASC",
    "DESC",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "WITH",
    "UNION ALL",
    "UNION",
    "INSERT INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE FROM",
    "RETURNING",
    "COUNT(*)",
    "SUM(",
    "MIN(",
    "MAX(",
    "AVG(",
    "COALESCE(",
    "CAST(",
    "TRUE",
    "FALSE",
    "CREATE TABLE",
    "ALTER TABLE",
    "EXPLAIN",
];

/// Suggestions for the word that ends at byte `cursor` of `sql`.
pub fn suggest(sql: &str, cursor: usize, outline: &Outline, dialect: Dialect) -> Suggestions {
    let Some(before) = sql.get(..cursor) else {
        return Suggestions::default();
    };
    let Some(tokens) = tokens(before, dialect) else {
        // Inside a string or a comment.
        return Suggestions::default();
    };
    // The rest of the statement counts too: `SELECT | FROM users` knows its table.
    let after = self::tokens(&sql[cursor..], dialect).unwrap_or_default();
    let start = tokens
        .iter()
        .rposition(|token| token.text == ";")
        .map_or(0, |at| at + 1);
    let end = after
        .iter()
        .position(|token| token.text == ";")
        .unwrap_or(after.len());
    let mut statement: Vec<Token> = tokens[start..].to_vec();

    let word = statement
        .last()
        .filter(|last| last.is_name() && last.end == cursor)
        .cloned();
    let typed = word.as_ref().map(Token::name).unwrap_or_default();
    let replace = word.as_ref().map_or(cursor, |word| word.start)..cursor;
    if word.is_some() {
        statement.pop();
    }
    let sources = sources(&[&statement, &after[..end]].concat(), outline);
    let mut found = Found {
        typed: typed.to_lowercase(),
        items: Vec::new(),
    };

    if let [.., owner, dot] = &statement[..]
        && dot.text == "."
    {
        let owner = owner.name();
        let is_owner = |name: &str| name.eq_ignore_ascii_case(&owner);
        for source in &sources {
            if is_owner(&source.called) {
                found.columns(source.table, dialect);
            }
        }
        for table in &outline.tables {
            if table.name.schema.as_deref().is_some_and(is_owner) {
                found.table(table, false, outline, dialect);
            }
        }
        return found.finish(replace);
    }

    let last = statement.last().map(|token| token.text.to_uppercase());
    let wants_table = match last.as_deref() {
        Some("FROM" | "JOIN" | "UPDATE" | "INTO" | "TABLE" | "DESCRIBE" | "TRUNCATE") => true,
        Some(",") => last_clause(&statement).as_deref() == Some("FROM"),
        _ => false,
    };
    if wants_table {
        found.tables(outline, dialect);
        return found.finish(replace);
    }
    // Nothing typed yet: only speak up where a name has to follow.
    let names_follow = matches!(
        last.as_deref(),
        Some("SELECT" | "WHERE" | "AND" | "OR" | "ON" | "BY" | "SET" | "HAVING" | "," | "(")
    );
    if typed.is_empty() && (!names_follow || sources.is_empty()) {
        return Suggestions::default();
    }
    for source in &sources {
        found.columns(source.table, dialect);
        if !source.called.eq_ignore_ascii_case(&source.table.name.name) {
            found.add(
                Kind::Table,
                &source.called,
                source.called.clone(),
                source.table.name.to_string(),
            );
        }
    }
    if !typed.is_empty() {
        for keyword in KEYWORDS {
            // Follow the person's own capitals.
            let lower = typed.chars().all(|character| !character.is_uppercase());
            let insert = if lower {
                keyword.to_lowercase()
            } else {
                keyword.to_owned()
            };
            found.add(Kind::Keyword, &insert, insert.clone(), String::new());
        }
        found.tables(outline, dialect);
    }
    found.finish(replace)
}

/// A table the statement reads, by the name its columns can be reached with.
struct Source<'a> {
    called: String,
    table: &'a Table,
}

fn sources<'a>(tokens: &[Token], outline: &'a Outline) -> Vec<Source<'a>> {
    let mut sources = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let word = tokens[at].text.to_uppercase();
        at += 1;
        if !matches!(word.as_str(), "FROM" | "JOIN" | "UPDATE" | "INTO") {
            continue;
        }
        while let Some(first) = tokens.get(at).filter(|token| token.is_name()) {
            let mut name = first.name();
            at += 1;
            while let [dot, next, ..] = &tokens[at..]
                && dot.text == "."
                && next.is_name()
            {
                name = format!("{name}.{}", next.name());
                at += 2;
            }
            if tokens
                .get(at)
                .is_some_and(|token| token.text.eq_ignore_ascii_case("AS"))
            {
                at += 1;
            }
            let alias = tokens
                .get(at)
                .filter(|token| token.is_name() && !token.is_keyword());
            if let Some(table) = outline.find(&name) {
                sources.push(Source {
                    called: alias.map_or_else(|| table.name.name.clone(), Token::name),
                    table,
                });
            }
            at += usize::from(alias.is_some());
            if word != "FROM" || tokens.get(at).is_none_or(|token| token.text != ",") {
                break;
            }
            at += 1;
        }
    }
    sources
}

fn last_clause(tokens: &[Token]) -> Option<String> {
    tokens
        .iter()
        .rev()
        .map(|token| token.text.to_uppercase())
        .find(|word| {
            matches!(
                word.as_str(),
                "SELECT" | "FROM" | "WHERE" | "BY" | "SET" | "VALUES" | "ON" | "HAVING" | "("
            )
        })
}

struct Found {
    typed: String,
    items: Vec<(u8, Suggestion)>,
}

impl Found {
    fn tables(&mut self, outline: &Outline, dialect: Dialect) {
        let mut schemas: Vec<&String> = Vec::new();
        for table in &outline.tables {
            self.table(table, true, outline, dialect);
            schemas.extend(&table.name.schema);
        }
        schemas.dedup();
        for schema in schemas {
            self.add(Kind::Schema, schema, quoted(schema, dialect), String::new());
        }
    }

    fn table(&mut self, table: &Table, with_schema: bool, outline: &Outline, dialect: Dialect) {
        let name = quoted(&table.name.name, dialect);
        let columns = table
            .columns
            .iter()
            .take(8)
            .map(|column| column.name.as_str());
        let detail = columns.collect::<Vec<_>>().join(", ");
        match &table.name.schema {
            Some(schema) if with_schema && outline.default_schema.as_ref() != Some(schema) => {
                let insert = format!("{}.{name}", quoted(schema, dialect));
                self.add(Kind::Table, &table.name.name, insert, detail);
            }
            _ => self.add(Kind::Table, &table.name.name, name, detail),
        }
    }

    fn columns(&mut self, table: &Table, dialect: Dialect) {
        for column in &table.columns {
            let detail = format!("{} · {}", column.type_name, table.name.name);
            self.add(
                Kind::Column,
                &column.name,
                quoted(&column.name, dialect),
                detail,
            );
        }
    }

    fn add(&mut self, kind: Kind, label: &str, insert: String, detail: String) {
        let name = label.to_lowercase();
        let rank = if name == self.typed && kind == Kind::Keyword {
            // Already complete.
            return;
        } else if name.starts_with(&self.typed) {
            0
        } else if self.typed.len() > 1 && kind != Kind::Keyword && name.contains(&self.typed) {
            1
        } else {
            return;
        };
        let suggestion = Suggestion {
            kind,
            label: label.to_owned(),
            insert,
            detail,
        };
        if !self
            .items
            .iter()
            .any(|(_, item)| item.kind == kind && item.insert == suggestion.insert)
        {
            self.items.push((rank, suggestion));
        }
    }

    fn finish(mut self, replace: Range<usize>) -> Suggestions {
        self.items.sort_by_key(|(rank, _)| *rank);
        self.items.truncate(LIMIT);
        Suggestions {
            replace,
            items: self.items.into_iter().map(|(_, item)| item).collect(),
        }
    }
}

/// The name as it has to be written: plain where that works, quoted otherwise.
fn quoted(name: &str, dialect: Dialect) -> String {
    let plain = name.starts_with(|first: char| first.is_ascii_lowercase() || first == '_')
        && name.chars().all(|character| {
            character == '_'
                || character.is_ascii_digit()
                || character.is_ascii_lowercase()
                // Only PostgreSQL folds plain names to lower case.
                || (dialect != Dialect::Postgres && character.is_ascii_uppercase())
        })
        && !RESERVED.contains(&name.to_uppercase().as_str());
    if plain {
        name.to_owned()
    } else {
        identifier(dialect, name)
    }
}

/// Words that cannot be a plain name in at least one of the databases, among those
/// that people do use as names.
const RESERVED: [&str; 40] = [
    "ALL",
    "ANALYZE",
    "AND",
    "AS",
    "ASC",
    "BY",
    "CASE",
    "CHECK",
    "COLUMN",
    "CREATE",
    "DEFAULT",
    "DELETE",
    "DESC",
    "END",
    "FROM",
    "GRANT",
    "GROUP",
    "GROUPS",
    "IN",
    "INDEX",
    "INTO",
    "KEY",
    "KEYS",
    "LIKE",
    "LIMIT",
    "NOT",
    "NULL",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "RANGE",
    "RANK",
    "REFERENCES",
    "SELECT",
    "TABLE",
    "TO",
    "USER",
    "VALUES",
    "WHERE",
];

#[derive(Debug, Clone)]
struct Token {
    text: String,
    start: usize,
    end: usize,
}

impl Token {
    fn is_name(&self) -> bool {
        let first = self.text.as_bytes()[0];
        (is_word(first) && !first.is_ascii_digit()) || matches!(first, b'"' | b'`')
    }

    fn is_keyword(&self) -> bool {
        let word = self.text.to_uppercase();
        RESERVED.contains(&word.as_str())
            || KEYWORDS
                .iter()
                .any(|keyword| keyword.split(' ').any(|part| part == word))
            || matches!(
                word.as_str(),
                "RIGHT" | "FULL" | "CROSS" | "NATURAL" | "OUTER" | "FOR" | "WINDOW"
            )
    }

    fn name(&self) -> String {
        self.text.trim_matches(['"', '`']).to_owned()
    }
}

/// The words and marks of a piece of SQL, or `None` when it ends inside a string or a
/// comment.
fn tokens(sql: &str, dialect: Dialect) -> Option<Vec<Token>> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if let Some(end) = comment_end(bytes, at, dialect) {
            if end == bytes.len() && !sql.ends_with('\n') {
                return None;
            }
            at = end;
            continue;
        }
        let start = at;
        if let Some(end) = quoted_end(bytes, at, dialect) {
            let closed = end - at > 1 && bytes[end - 1] == bytes[at];
            let is_name = matches!(bytes[at], b'"' | b'`');
            if !closed && !is_name {
                return None;
            }
            at = end;
        } else if is_word(bytes[at]) {
            at = word_end(bytes, at);
        } else {
            at += 1;
            if bytes[start].is_ascii_whitespace() {
                continue;
            }
        }
        tokens.push(Token {
            text: sql[start..at].to_owned(),
            start,
            end: at,
        });
    }
    Some(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{ColumnBrief, Kind as TableKind, TableName};

    fn outline() -> Outline {
        let table = |schema: &str, name: &str, columns: &[&str]| Table {
            name: TableName {
                schema: Some(schema.into()),
                name: name.into(),
            },
            kind: TableKind::Table,
            rows: None,
            columns: columns
                .iter()
                .map(|name| ColumnBrief {
                    name: (*name).into(),
                    type_name: "text".into(),
                    in_primary_key: false,
                })
                .collect(),
        };
        Outline {
            tables: vec![
                table("audit", "events", &["at"]),
                table("public", "order", &["id", "userId"]),
                table("public", "users", &["id", "email"]),
            ],
            default_schema: Some("public".into()),
        }
    }

    /// Suggestions at the `|` in `sql`.
    fn inserts(sql: &str) -> Vec<String> {
        let cursor = sql.find('|').unwrap();
        let found = suggest(&sql.replace('|', ""), cursor, &outline(), Dialect::Postgres);
        found.items.into_iter().map(|item| item.insert).collect()
    }

    #[test]
    fn names_come_from_where_the_cursor_is() {
        assert_eq!(
            inserts("SELECT * FROM |"),
            ["audit.events", "\"order\"", "users", "audit", "public"]
        );
        assert_eq!(inserts("SELECT * FROM us|"), ["users"]);
        assert_eq!(inserts("SELECT u.| FROM users AS u"), ["id", "email"]);
        assert_eq!(
            inserts("SELECT * FROM \"order\" o JOIN users u ON o.|"),
            ["id", "\"userId\""]
        );
        assert_eq!(inserts("SELECT * FROM audit.|"), ["events"]);
        assert_eq!(
            inserts("SELECT 1; SELECT em| FROM users; SELECT 2"),
            ["email"]
        );
        assert_eq!(inserts("sel|"), ["select"]);
        assert!(inserts("SELECT 'us|'").is_empty());
        assert!(inserts("SELECT 1 -- us|").is_empty());
        assert!(inserts("SELECT 1 |").is_empty());
    }
}
