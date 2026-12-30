//! Quoting names and values in the SQL DopeDB writes itself, and tidying a person's.

use crate::safety::Dialect;
use crate::safety::script::{comment_end, quoted_end};

/// A table, column or schema name.
pub fn identifier(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::Mysql => format!("`{}`", name.replace('`', "``")),
        Dialect::Postgres | Dialect::Sqlite => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// A text value. The database converts it to the type it is compared with.
pub fn literal(dialect: Dialect, value: &str) -> String {
    let quoted = value.replace('\'', "''");
    match dialect {
        // A doubled quote is safe whether or not the server reads backslashes.
        Dialect::Mysql => format!("'{}'", quoted.replace('\\', "\\\\")),
        // The E form means the same under every `standard_conforming_strings`.
        Dialect::Postgres if value.contains('\\') => {
            format!("E'{}'", quoted.replace('\\', "\\\\"))
        }
        Dialect::Postgres | Dialect::Sqlite => format!("'{quoted}'"),
    }
}

/// Lay the SQL out over lines. Only whitespace between words changes: when the
/// formatter does not understand something, the text stays as it is.
pub fn format(sql: &str, dialect: Dialect) -> String {
    let options = sqlformat::FormatOptions {
        dialect: match dialect {
            Dialect::Postgres => sqlformat::Dialect::PostgreSql,
            Dialect::Mysql | Dialect::Sqlite => sqlformat::Dialect::Generic,
        },
        lines_between_queries: 2,
        max_inline_arguments: Some(80),
        max_inline_top_level: Some(80),
        ..Default::default()
    };
    let tidy = sqlformat::format(sql, &sqlformat::QueryParams::None, &options);
    if essence(&tidy, dialect) == essence(sql, dialect) {
        tidy
    } else {
        sql.to_owned()
    }
}

/// Everything but the whitespace between words.
fn essence(sql: &str, dialect: Dialect) -> String {
    let bytes = sql.as_bytes();
    let mut kept = String::with_capacity(sql.len());
    let mut at = 0;
    while at < bytes.len() {
        let end = comment_end(bytes, at, dialect)
            .or_else(|| quoted_end(bytes, at, dialect))
            .unwrap_or_else(|| {
                let character = sql[at..].chars().next().map_or(1, char::len_utf8);
                at + character
            });
        kept.push_str(sql[at..end].trim());
        at = end;
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_or_value_cannot_break_out_of_its_quotes() {
        assert_eq!(identifier(Dialect::Postgres, r#"a"b"#), r#""a""b""#);
        assert_eq!(identifier(Dialect::Mysql, "a`b"), "`a``b`");
        assert_eq!(literal(Dialect::Postgres, r"it's"), "'it''s'");
        assert_eq!(literal(Dialect::Postgres, r"\' OR 1=1"), r"E'\\'' OR 1=1'");
        assert_eq!(literal(Dialect::Mysql, r"\' OR 1=1"), r"'\\'' OR 1=1'");
        assert_eq!(literal(Dialect::Sqlite, r"\'"), r"'\'''");
    }
    #[test]
    fn formatting_never_touches_text_inside_quotes() {
        let sql = "select a,  'two  spaces' from t where b = $$x   y$$ -- why  not\nand c=1";
        let tidy = format(sql, Dialect::Postgres);
        assert!(tidy.contains('\n'), "{tidy}");
        for kept in ["'two  spaces'", "$$x   y$$", "-- why  not"] {
            assert!(tidy.contains(kept), "{tidy}");
        }
    }
}
