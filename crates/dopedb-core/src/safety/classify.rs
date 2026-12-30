//! Decides what one statement does, without a connection.
//!
//! - More than one statement in the text is never classified as a read.
//! - `INSERT`/`UPDATE`/`DELETE`/`MERGE` anywhere in a query makes it a write.
//! - `EXPLAIN ANALYZE` executes its statement and counts as that statement.
//! - A function that acts on the server decides, whatever statement calls it.
//! - A few valid forms the parser lacks (`TABLE t`, `ROWS FROM`, XML name
//!   arguments, SQLite `INDEXED BY` and `IS [NOT] expr`) are parsed again after a
//!   rewrite of only those read-only shapes. The rewritten text is never executed.
//! - Everything unclear stays `Unknown` or `Unparsed`; the policy decides who may
//!   still run it.

use sqlparser::ast::Statement;
use sqlparser::dialect::{Dialect as SqlDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::parser::{Parser, ParserError};

use super::rewrite::parse_compatible_form;
use super::script::hides_sql;
use super::{Dialect, Effect, kinds, targets};

/// What one statement does and the objects it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    pub effect: Effect,
    /// Tables and other objects the statement writes to, for people to read.
    pub targets: Vec<String>,
    /// A read-only query that counts the rows an `UPDATE` or `DELETE` matches now. It
    /// runs before anybody agreed, so it never calls a function that acts by itself.
    pub count_sql: Option<String>,
    /// The statement is a plain query that can be wrapped as a subquery.
    pub is_query: bool,
}

impl Analysis {
    fn of(effect: Effect) -> Self {
        Self {
            effect,
            targets: Vec::new(),
            count_sql: None,
            is_query: false,
        }
    }
}

pub(super) fn sql_dialect(dialect: Dialect) -> &'static dyn SqlDialect {
    match dialect {
        Dialect::Postgres => &PostgreSqlDialect {},
        Dialect::Mysql => &MySqlDialect {},
        Dialect::Sqlite => &SQLiteDialect {},
    }
}

pub fn analyze(sql: &str, dialect: impl Into<Dialect>) -> Analysis {
    let dialect = dialect.into();
    let grammar = sql_dialect(dialect);
    let called = kinds::called_effect(sql, dialect, grammar);
    if called == Some(Effect::Server) {
        return Analysis::of(Effect::Server);
    }
    if let Some(effect) = kinds::worded_effect(sql, dialect, grammar) {
        return Analysis::of(effect);
    }
    // The version of the server decides whether it reads a `WHERE` in there.
    if hides_sql(sql, dialect) {
        return Analysis::of(Effect::Unknown);
    }
    let parsed = match Parser::parse_sql(grammar, sql) {
        Ok(parsed) => parsed,
        Err(error) => match parse_compatible_form(sql, dialect, grammar) {
            Some(parsed) => parsed,
            None => return Analysis::of(unparsed(sql, &error)),
        },
    };
    let statement = match parsed.as_slice() {
        [statement] => statement,
        [] => {
            return Analysis::of(Effect::Unparsed {
                message: "no SQL statement was found".into(),
                position: None,
            });
        }
        _ => {
            return Analysis::of(Effect::Unparsed {
                message: "more than one statement where one was expected".into(),
                position: None,
            });
        }
    };
    let effect = match (called, kinds::effect(statement)) {
        (None, effect) => effect,
        // A harmless looking query is only as harmless as the functions it calls.
        (Some(called), Effect::Read) => called,
        (Some(_), _) => Effect::Unknown,
    };
    Analysis {
        count_sql: match effect {
            Effect::Change { .. } => targets::count_sql(statement),
            _ => None,
        },
        effect,
        targets: targets::targets(statement),
        is_query: matches!(statement, Statement::Query(_)),
    }
}

// ---- Where parsing failed ---------------------------------------------------

/// Split the parser's ` at Line: L, Column: C` suffix into a character position,
/// so the editor can point at the exact token.
fn unparsed(sql: &str, error: &ParserError) -> Effect {
    let raw = match error {
        ParserError::TokenizerError(message) | ParserError::ParserError(message) => {
            message.as_str()
        }
        ParserError::RecursionLimitExceeded => "the statement is nested too deeply",
    };
    let (message, location) = match raw.rfind(" at Line: ") {
        Some(index) => (
            &raw[..index],
            parse_location(&raw[index + " at Line: ".len()..]),
        ),
        None => (raw, None),
    };
    // An unexpected end of input has no location; point just past the last
    // significant character, as PostgreSQL does.
    let position = match location {
        Some((line, column)) => {
            char_offset(sql, line, column).map(|offset| named_token_offset(sql, message, offset))
        }
        None if message.ends_with("found: EOF") => Some(sql.trim_end().chars().count() + 1),
        None => None,
    };
    Effect::Unparsed {
        message: message.trim().chars().take(500).collect(),
        position,
    }
}

/// The parser can report the location of the token after the one its message names
/// ("found: FROM" located at the following identifier). When the named token sits
/// immediately before the reported offset, point at the named token instead.
fn named_token_offset(sql: &str, message: &str, reported: usize) -> usize {
    let Some((_, found)) = message.rsplit_once("found: ") else {
        return reported;
    };
    let needle: Vec<char> = found.trim().chars().collect();
    if needle.is_empty() || found.trim() == "EOF" {
        return reported;
    }
    let chars: Vec<char> = sql.chars().collect();
    let at = reported.saturating_sub(1).min(chars.len());
    let matches_at = |start: usize| {
        chars
            .get(start..start + needle.len())
            .is_some_and(|window| {
                window
                    .iter()
                    .zip(&needle)
                    .all(|(left, right)| left.eq_ignore_ascii_case(right))
            })
    };
    if matches_at(at) {
        return reported;
    }
    let mut end = at;
    while end > 0 && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    match end.checked_sub(needle.len()) {
        Some(start) if matches_at(start) => start + 1,
        _ => reported,
    }
}

fn parse_location(text: &str) -> Option<(usize, usize)> {
    let (line, rest) = text.split_once(", Column: ")?;
    let column = rest
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>();
    Some((line.trim().parse().ok()?, column.parse().ok()?))
}

/// Convert a 1-based line and column (columns count characters) into a 1-based
/// character position. A location just past the end maps to `len + 1`.
fn char_offset(sql: &str, line: usize, column: usize) -> Option<usize> {
    if line == 0 || column == 0 {
        return None;
    }
    let (mut current_line, mut current_column) = (1_usize, 1_usize);
    let mut count = 0_usize;
    for character in sql.chars() {
        if current_line == line && current_column == column {
            return Some(count + 1);
        }
        count += 1;
        if character == '\n' {
            current_line += 1;
            current_column = 1;
        } else {
            current_column += 1;
        }
    }
    (current_line == line && current_column <= column).then_some(count + 1)
}

#[cfg(test)]
mod tests {
    use super::Dialect::{Mysql, Postgres, Sqlite};
    use super::*;

    fn effect(sql: &str, dialect: Dialect) -> Effect {
        analyze(sql, dialect).effect
    }

    fn position(sql: &str) -> Option<usize> {
        match effect(sql, Postgres) {
            Effect::Unparsed { position, .. } => position,
            other => panic!("{sql} was {other:?}"),
        }
    }

    #[test]
    fn plain_reads_are_reads() {
        for (sql, dialect) in [
            ("SELECT id FROM users WHERE id = 1", Postgres),
            ("SELECT 'set_config(' AS s", Postgres),
            ("SELECT 1 -- set_config(\n", Postgres),
            (
                "SELECT current_setting('default_transaction_read_only')",
                Postgres,
            ),
            // An escaped backslash spells a different name, not set_config.
            (r#"SELECT U&"set\\config"('role')"#, Postgres),
            ("SHOW search_path", Postgres),
            ("TABLE users", Postgres),
            (
                "SELECT * FROM ROWS FROM (generate_series(1, 2), generate_series(1, 3)) AS x(a, b)",
                Postgres,
            ),
            ("SELECT xmlelement(name item, 'body')", Postgres),
            ("SELECT id FROM a UNION TABLE b", Postgres),
            (
                "SELECT * FROM ROWS FROM (generate_series(1, 2)) AS x(a) UNION ALL TABLE b",
                Postgres,
            ),
            (r#"SELECT "名前" FROM "ユーザー" WHERE "ä" = 'ü'"#, Postgres),
            ("EXPLAIN SELECT * FROM users", Postgres),
            ("SHOW TABLES", Mysql),
            ("SHOW CREATE TABLE users", Mysql),
            ("DESCRIBE users", Mysql),
            ("TABLE users ORDER BY id LIMIT 5", Mysql),
            ("PRAGMA table_info(users)", Sqlite),
            ("PRAGMA main.table_info('users');", Sqlite),
            ("PRAGMA user_version", Sqlite),
            (
                "SELECT * FROM users INDEXED BY users_name WHERE name IS NOT nickname",
                Sqlite,
            ),
            ("SELECT * FROM users NOT INDEXED WHERE id = 1", Sqlite),
            ("SELECT name FROM pragma_table_info('users')", Sqlite),
        ] {
            assert_eq!(effect(sql, dialect), Effect::Read, "{sql}");
        }
    }

    /// Cloudflare D1 has no read-only session, so a write that looked like a read
    /// here would really run there.
    #[test]
    fn a_write_never_passes_as_a_read() {
        for (sql, dialect) in [
            ("UPDATE users SET name = 'x' WHERE id = 1", Postgres),
            (
                "WITH d AS (INSERT INTO log VALUES (1) RETURNING id) SELECT * FROM d",
                Postgres,
            ),
            (
                "WITH stale AS (SELECT 1) DELETE FROM orders WHERE true",
                Postgres,
            ),
            (
                "WITH s AS (SELECT 1 AS id) MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE",
                Postgres,
            ),
            (
                "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE",
                Postgres,
            ),
            ("DELETE FROM t WHERE id IN (TABLE ids)", Postgres),
            // Row locks fail in a read-only session anyway.
            ("SELECT id FROM users WHERE id = 1 FOR UPDATE", Postgres),
            (
                "WITH l AS (SELECT id FROM t FOR UPDATE) SELECT * FROM l",
                Postgres,
            ),
            ("SELECT 1 UNION (SELECT id FROM t FOR SHARE)", Postgres),
            (
                "EXPLAIN (ANALYZE true, BUFFERS) DELETE FROM orders WHERE id = 1",
                Postgres,
            ),
            (
                "EXPLAIN (FORMAT JSON, ANALYZE on) UPDATE orders SET paid = true WHERE id = 1",
                Postgres,
            ),
            ("DELETE FROM t INDEXED BY t_id WHERE a IS b", Sqlite),
            (
                "WITH old AS (SELECT id FROM t) DELETE FROM t WHERE id IN (SELECT id FROM old)",
                Sqlite,
            ),
        ] {
            assert_eq!(
                effect(sql, dialect),
                Effect::Change { every_row: false },
                "{sql}"
            );
        }
        for sql in [
            "DELETE FROM orders",
            "UPDATE orders SET paid = true",
            "WITH stale AS (SELECT 1) DELETE FROM orders",
            "WITH d AS (DELETE FROM orders RETURNING *) SELECT * FROM d",
            "SELECT id FROM a UNION ALL (WITH d AS (DELETE FROM t RETURNING id) SELECT id FROM d)",
            "(WITH d AS (UPDATE t SET a = 1 RETURNING id) SELECT id FROM d) EXCEPT SELECT id FROM a",
            // EXPLAIN ANALYZE really runs the statement; an unclear option counts as on.
            "EXPLAIN ANALYZE DELETE FROM orders",
            "EXPLAIN (ANALYZE) DELETE FROM orders",
            "EXPLAIN (ANALYZE 1) DELETE FROM orders",
            "EXPLAIN (ANALYZE 'yes') DELETE FROM orders",
            "EXPLAIN (ANALYZE maybe) DELETE FROM orders",
        ] {
            assert_eq!(
                effect(sql, Postgres),
                Effect::Change { every_row: true },
                "{sql}"
            );
        }
        for sql in [
            "EXPLAIN (ANALYZE false) DELETE FROM orders",
            "EXPLAIN (ANALYZE 'off') DELETE FROM orders",
            "EXPLAIN (COSTS off) DELETE FROM orders",
            "EXPLAIN (ANALYZE) SELECT * FROM orders",
        ] {
            assert_eq!(effect(sql, Postgres), Effect::Read, "{sql}");
        }
        for sql in [
            "DROP TABLE users",
            "TRUNCATE users",
            "SELECT * INTO backup FROM users",
            "CREATE FUNCTION answer() RETURNS integer LANGUAGE SQL AS 'SELECT 42'",
            "ALTER TYPE mood ADD VALUE 'calm'",
            "ALTER TABLE users ENABLE ROW LEVEL SECURITY",
            "COMMENT ON TABLE users IS 'accounts'",
            // Without a write transaction these would only seem to work.
            "VACUUM (ANALYZE) users",
            "REINDEX TABLE users",
            "DROP INDEX CONCURRENTLY users_name",
            "REFRESH MATERIALIZED VIEW totals",
        ] {
            assert_eq!(effect(sql, Postgres), Effect::Schema, "{sql}");
        }
    }

    #[test]
    fn permissions_sessions_and_unclear_sql_are_told_apart() {
        for (sql, dialect) in [
            ("GRANT SELECT ON t TO r", Postgres),
            ("DROP ROLE admin", Postgres),
            ("CREATE ROLE app LOGIN", Postgres),
            ("REASSIGN OWNED BY app TO admin", Postgres),
            ("ALTER TABLE t OWNER TO app", Postgres),
            ("ALTER TABLE t DISABLE ROW LEVEL SECURITY", Postgres),
            ("DROP USER app", Mysql),
            ("SET PASSWORD FOR 'app'@'%' = 'x'", Mysql),
        ] {
            assert_eq!(effect(sql, dialect), Effect::Privilege, "{sql}");
        }
        for (sql, dialect) in [
            ("SET search_path = transactions", Postgres),
            ("SET CONSTRAINTS ALL DEFERRED", Postgres),
            ("USE analytics", Mysql),
            ("SET NAMES utf8mb4", Mysql),
            ("SET @a := 1, @b = 2", Mysql),
            ("SELECT a INTO @a FROM t", Mysql),
            ("PRAGMA foreign_keys = OFF", Sqlite),
            ("PRAGMA user_version(5)", Sqlite),
            ("PRAGMA wal_checkpoint", Sqlite),
            ("PRAGMA table_info(t); DELETE FROM t", Sqlite),
            // set_config is SET wherever it appears and however it is spelled.
            (
                "SELECT set_config('default_transaction_read_only', 'off', false)",
                Postgres,
            ),
            (
                r#"SELECT "pg_catalog"."set_config" ('role', 'admin', false)"#,
                Postgres,
            ),
            (
                r#"SELECT U&"set\005fconfig"('role', 'admin', false)"#,
                Postgres,
            ),
            (
                "SELECT id FROM t WHERE x = (SELECT set_config('search_path', 'x', false))",
                Postgres,
            ),
        ] {
            assert_eq!(effect(sql, dialect), Effect::Session, "{sql}");
        }
        for (sql, dialect) in [
            ("BEGIN", Postgres),
            ("START TRANSACTION", Postgres),
            ("COMMIT", Postgres),
            ("ROLLBACK TO a", Postgres),
            ("SAVEPOINT a", Postgres),
            ("PREPARE TRANSACTION 'a'", Postgres),
            ("START TRANSACTION WITH CONSISTENT SNAPSHOT", Mysql),
            // The read-only transaction could end or lose its limits here.
            ("SET TRANSACTION READ WRITE", Postgres),
            ("SET LOCAL transaction_read_only = off", Postgres),
            ("SET @@session.transaction_read_only = 0", Mysql),
            ("SET autocommit = 1", Mysql),
        ] {
            assert_eq!(effect(sql, dialect), Effect::Transaction, "{sql}");
        }
    }

    /// The server allows these in a read-only transaction, and a rollback undoes nothing
    /// of them.
    #[test]
    fn what_acts_on_the_server_is_no_read_wherever_it_stands() {
        for (sql, dialect) in [
            (
                "SELECT pg_terminate_backend(pid) FROM pg_stat_activity",
                Postgres,
            ),
            ("SELECT pg_catalog.\"pg_reload_conf\" /**/ ()", Postgres),
            (
                "WITH x AS (SELECT dblink_exec('host=a', 'DROP TABLE t')) SELECT * FROM x",
                Postgres,
            ),
            ("UPDATE t SET a = 1 WHERE pg_cancel_backend(b)", Postgres),
            ("SELECT pg_stat_reset_shared('bgwriter')", Postgres),
            ("COPY t TO '/tmp/t'", Postgres),
            ("-- now\nLOCK TABLE t", Postgres),
            ("NOTIFY a, 'b'", Postgres),
            ("ALTER SYSTEM SET work_mem = '1MB'", Postgres),
            ("COMMIT PREPARED 'a'", Postgres),
            ("KILL 5", Mysql),
            ("/*!50003 KILL */ 5", Mysql),
            ("FLUSH TABLES", Mysql),
            ("SET @a = 1, GLOBAL max_connections = 1", Mysql),
            ("SET @@persist.max_connections = 1", Mysql),
            ("STOP REPLICA", Mysql),
            ("(SELECT * FROM t) INTO OUTFILE '/tmp/t'", Mysql),
            ("VACUUM INTO '/tmp/t'", Sqlite),
            ("SELECT load_extension('x')", Sqlite),
        ] {
            assert_eq!(effect(sql, dialect), Effect::Server, "{sql}");
        }
        // These only hide what they do.
        for (sql, dialect) in [
            ("SELECT pg_catalog.\"pg_read_file\"('/etc/hosts')", Postgres),
            (
                "SELECT query_to_xml('SELECT pg_reload_conf()', true, true, '')",
                Postgres,
            ),
            ("UPDATE t SET a = LOAD_FILE('/etc/hosts')", Mysql),
            // Which rows this changes depends on the version of the server.
            ("UPDATE t SET a = 1 /*!99999 WHERE id = 1 */", Mysql),
            ("UPDATE t SET a = 1 /*M! WHERE id = 1 */", Mysql),
        ] {
            let found = analyze(sql, dialect);
            assert_eq!(found.effect, Effect::Unknown, "{sql}");
            assert_eq!(found.count_sql, None, "{sql}");
        }
        for sql in [
            "SELECT 'pg_terminate_backend(1)' AS note",
            "SELECT url FROM t WHERE url LIKE 'http%' -- http(",
        ] {
            assert_eq!(effect(sql, Postgres), Effect::Read, "{sql}");
        }
    }

    #[test]
    fn nothing_unclear_is_ever_a_read() {
        let nested = format!("SELECT {}1{}", "(".repeat(200), ")".repeat(200));
        for (sql, dialect) in [
            ("this is not sql", Postgres),
            ("SELECT 1; DROP TABLE users", Postgres),
            ("SELECT 1; SELECT 2", Sqlite),
            ("", Postgres),
            ("-- only a comment", Postgres),
            (nested.as_str(), Postgres),
            ("SHOW PROCESSLIST", Mysql),
            ("ATTACH DATABASE 'other.db' AS other", Sqlite),
            ("PRAGMA (1)", Sqlite),
        ] {
            let found = effect(sql, dialect);
            assert!(!found.is_read(), "{sql}: {found:?}");
        }
    }

    #[test]
    fn a_parse_error_points_at_the_right_character() {
        assert_eq!(position("SELECT '한글'\nFROM t WHERE a = = 1"), Some(30));
        assert_eq!(position("UPDATE t SET  "), Some(13));
        // The token the message names, not the one after it.
        assert_eq!(position("SELECT id, FROM sales.orders WHERE"), Some(12));
    }

    #[test]
    fn a_write_names_what_it_changes_and_how_much() {
        let targets = |sql| analyze(sql, Postgres).targets;
        assert_eq!(
            targets("INSERT INTO app.logs SELECT * FROM source"),
            ["app.logs"]
        );
        assert_eq!(
            targets("WITH d AS (DELETE FROM orders RETURNING *) SELECT * FROM d"),
            ["orders"]
        );
        assert_eq!(targets("DROP TABLE a, b"), ["a", "b"]);
        assert_eq!(targets("TRUNCATE a, a"), ["a"]);

        let count = |sql, dialect| analyze(sql, dialect).count_sql;
        assert_eq!(
            count("UPDATE users u SET name = 'x' WHERE u.id > 3", Postgres).as_deref(),
            Some("SELECT count(*) FROM users u WHERE u.id > 3")
        );
        assert_eq!(
            count("DELETE FROM `logs`", Mysql).as_deref(),
            Some("SELECT count(*) FROM `logs`")
        );
        // A joined write has no simple count, so none is claimed.
        for (sql, dialect) in [
            ("UPDATE a SET x = b.x FROM b WHERE a.id = b.id", Postgres),
            ("DELETE FROM a USING b WHERE a.id = b.id", Postgres),
            ("DELETE a FROM a JOIN b ON a.id = b.id", Mysql),
            ("INSERT INTO a VALUES (1)", Postgres),
        ] {
            assert_eq!(count(sql, dialect), None, "{sql}");
        }
    }
}
