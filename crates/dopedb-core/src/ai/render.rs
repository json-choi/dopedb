//! What an AI reads: names, results and errors as plain text.
//!
//! Text keeps every digit, which JSON readers do not, and costs an AI the least to
//! read. Nothing DopeDB says here holds an address, a user name or a password. Rows are
//! passed on as the database sent them.

use std::fmt::Write as _;

use crate::catalog::{Kind, Outline, TableDetail};
use crate::error::{Error, ErrorKind};
use crate::exec::{Cell, Limits, ResultSet};
use crate::model::{AiAccess, Database, Project};

/// Longer values are cut. An AI that needs one whole can ask for a part of it.
const LONGEST_VALUE: usize = 2_000;
/// A longer list of tables is given without columns.
const LONGEST_OUTLINE: usize = 60_000;

/// `environment/name`, the way an AI calls a database.
pub(super) fn address(database: &Database) -> String {
    format!("{}/{}", database.environment.key(), database.name)
}

pub(super) fn databases(project: &Project, databases: &[Database]) -> String {
    let name = &project.name;
    if databases.is_empty() {
        return format!(
            "Project {name} has no database this folder may use. The person can add one, or allow another environment, in DopeDB."
        );
    }
    let mut text = format!("Databases of the project {name}:\n");
    for database in databases {
        let access = match database.ai_access {
            AiAccess::ReadAndRequestWrites if database.writes_locked => {
                "read; writes are locked by the person"
            }
            AiAccess::ReadAndRequestWrites => "read; writes with the person's approval",
            _ => "read only",
        };
        let engine = database.engine().name();
        let _ = writeln!(text, "- {} ({engine}): {access}", address(database));
    }
    text
}

pub(super) fn outline(address: &str, outline: &Outline) -> String {
    if outline.tables.is_empty() {
        return format!("{address} has no tables.");
    }
    let mut with_columns = String::new();
    let mut names = String::new();
    for table in &outline.tables {
        let name = if table.name.schema.is_some() && table.name.schema != outline.default_schema {
            table.name.to_string()
        } else {
            table.name.name.clone()
        };
        let mut line = name;
        if table.kind != Kind::Table {
            let _ = write!(line, " ({})", table.kind.sql().to_lowercase());
        }
        if let Some(rows) = table.rows {
            let _ = write!(line, " ~{rows} rows");
        }
        let _ = writeln!(names, "{line}");
        let columns = table.columns.iter().map(|column| {
            let key = if column.in_primary_key { " PK" } else { "" };
            format!("{} {}{key}", column.name, column.type_name)
        });
        let _ = writeln!(
            with_columns,
            "{line}: {}",
            columns.collect::<Vec<_>>().join(", ")
        );
    }
    let schema = outline
        .default_schema
        .as_ref()
        .map(|schema| format!(" Names without a schema are in {schema}."))
        .unwrap_or_default();
    if with_columns.len() <= LONGEST_OUTLINE {
        return format!(
            "Tables of {address}.{schema} Name a table to see its keys, indexes and full definition.\n\n{with_columns}"
        );
    }
    let count = outline.tables.len();
    names.truncate(names.floor_char_boundary(LONGEST_OUTLINE));
    format!(
        "{address} has {count} tables, too many to list with their columns.{schema} Name a table to see everything about it.\n\n{names}"
    )
}

pub(super) fn detail(detail: &TableDetail) -> String {
    let mut text = String::new();
    if let Some(rows) = detail.rows {
        let _ = writeln!(text, "-- about {rows} rows");
    }
    let _ = writeln!(text, "{}", without_accounts(detail.ddl.clone()));
    let enums: Vec<_> = detail
        .columns
        .iter()
        .filter(|column| !column.values.is_empty())
        .collect();
    if !enums.is_empty() {
        text.push_str("\n-- Allowed values\n");
        for column in enums {
            let values = column.values.iter().map(|value| format!("'{value}'"));
            let _ = writeln!(
                text,
                "-- {}: {}",
                column.name,
                values.collect::<Vec<_>>().join(", ")
            );
        }
    }
    if !detail.referenced_by.is_empty() {
        text.push_str("\n-- Referenced by\n");
        for key in &detail.referenced_by {
            let (from, to) = (key.columns.join(", "), key.other_columns.join(", "));
            let _ = writeln!(
                text,
                "-- {} ({from}) references ({to}) {}",
                key.table, key.actions
            );
        }
    }
    text
}

/// Rows as one JSON array per line, which tells `NULL` from `"NULL"`.
pub(super) fn results(results: &[ResultSet], limits: Limits) -> String {
    let mut text = String::new();
    for (index, result) in results.iter().enumerate() {
        if results.len() > 1 {
            let _ = writeln!(text, "Statement {}:", index + 1);
        }
        if !result.columns.is_empty() {
            let columns = result
                .columns
                .iter()
                .map(|column| match column.type_name.as_str() {
                    "" => column.name.clone(),
                    type_name => format!("{} {type_name}", column.name),
                });
            let _ = writeln!(text, "Columns: {}", columns.collect::<Vec<_>>().join(", "));
            for row in &result.rows {
                let values = row.iter().map(value).collect::<Vec<_>>();
                let _ = writeln!(text, "[{}]", values.join(", "));
            }
        }
        let count = result.rows.len();
        let _ = if result.truncated && limits.rows == count {
            writeln!(
                text,
                "Only the first {count} rows are shown. Narrow the query, aggregate, or page with LIMIT and OFFSET."
            )
        } else if result.truncated {
            writeln!(
                text,
                "Only the first {count} rows are shown, because they are large. Select fewer columns or rows."
            )
        } else if let Some(affected) = result.affected {
            writeln!(text, "{affected} {} changed.", rows(affected))
        } else if result.columns.is_empty() && count == 0 {
            writeln!(text, "Done.")
        } else {
            writeln!(text, "{count} {}.", rows(count as u64))
        };
    }
    text
}

fn rows(count: u64) -> &'static str {
    if count == 1 { "row" } else { "rows" }
}

fn value(cell: &Cell) -> String {
    match cell {
        Cell::Null => "null".into(),
        Cell::Bool(_) | Cell::Int(_) | Cell::Float(_) => {
            cell.text().unwrap_or_default().into_owned()
        }
        Cell::Text(_) | Cell::Json(_) | Cell::Bytes(_) => {
            let text = cell.text().unwrap_or_default();
            let length = text.chars().count();
            if length <= LONGEST_VALUE {
                return quoted(&text);
            }
            let start: String = text.chars().take(LONGEST_VALUE).collect();
            quoted(&format!("{start}… ({length} characters)"))
        }
    }
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

pub(super) fn error(error: &Error) -> String {
    // The reason a connection failed names the server, the user or a file. That is for
    // the person.
    if matches!(
        error.kind,
        ErrorKind::Connect | ErrorKind::Login | ErrorKind::Local
    ) {
        return "DopeDB could not open this database. Ask the person to open it in the DopeDB window, which shows the reason.".to_owned();
    }
    let mut text = without_accounts(error.text.en.clone());
    // PostgreSQL: `user mapping not found for user "app"`
    if let Some((before, name)) = text.split_once("user \"")
        && let Some((_, after)) = name.split_once('"')
    {
        text = format!("{before}user (hidden){after}");
    }
    let code = error.code.as_ref().map(|code| format!("code {code}"));
    let position = error
        .position
        .map(|position| format!("at character {position}"));
    let extra: Vec<_> = code.into_iter().chain(position).collect();
    if !extra.is_empty() {
        let _ = write!(text, " ({})", extra.join(", "));
    }
    text
}

/// MySQL names an account as `'user'@'host'` when it refuses something, and in the
/// definition of a view.
fn without_accounts(mut text: String) -> String {
    for (between, quote) in [("'@'", '\''), ("`@`", '`')] {
        while let Some(at) = text.find(between) {
            let host = at + between.len();
            let start = text[..at].rfind(quote).unwrap_or(at);
            let end = text[host..]
                .find(quote)
                .map_or(text.len(), |length| host + length + 1);
            text.replace_range(start..end, "(hidden)");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Text;

    #[test]
    fn a_refusal_of_the_database_loses_its_user_and_address() {
        for (said, told) in [
            (
                "SELECT command denied to user 'app'@'10.0.0.5' for table 'orders'",
                "SELECT command denied to user (hidden) for table 'orders'",
            ),
            (
                "user mapping not found for user \"app\", server \"far\"",
                "user mapping not found for user (hidden), server \"far\"",
            ),
            (
                "relation \"user\" does not exist",
                "relation \"user\" does not exist",
            ),
        ] {
            assert_eq!(
                error(&Error::new(ErrorKind::Server, Text::same(said))),
                told
            );
        }
        let view = TableDetail {
            ddl: "CREATE DEFINER=`app`@`%` SQL SECURITY DEFINER VIEW `v` AS select 1;".into(),
            ..TableDetail::default()
        };
        assert_eq!(
            detail(&view),
            "CREATE DEFINER=(hidden) SQL SECURITY DEFINER VIEW `v` AS select 1;\n"
        );
    }
}
