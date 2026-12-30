//! Looking through the rows of a table without writing SQL.

use crate::catalog::{TableDetail, TableName};
use crate::safety::Dialect;
use crate::sql::{identifier, literal};

/// Rows on one page.
pub const PAGE: usize = 200;

/// What a person sees of a table: which rows, in what order, and which page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    /// Rows have to match all of them.
    pub filters: Vec<Filter>,
    pub sort: Option<Sort>,
    pub page: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sort {
    pub column: String,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub column: String,
    pub test: Test,
    /// Ignored by the two tests for `NULL`.
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Test {
    Is,
    IsNot,
    Contains,
    AtLeast,
    AtMost,
    IsNull,
    IsNotNull,
}

impl Test {
    pub const ALL: [Self; 7] = [
        Self::Is,
        Self::IsNot,
        Self::Contains,
        Self::AtLeast,
        Self::AtMost,
        Self::IsNull,
        Self::IsNotNull,
    ];

    pub fn needs_value(self) -> bool {
        !matches!(self, Self::IsNull | Self::IsNotNull)
    }
}

/// The query for the rows of `table`: `rows` of them from the view's page on, or all.
///
/// The primary key ends the order, so a row never shows up on two pages.
pub fn query(
    dialect: Dialect,
    table: &TableName,
    detail: &TableDetail,
    view: &View,
    rows: Option<usize>,
) -> String {
    let mut sql = format!("SELECT *\nFROM {}", table.sql(dialect));
    let conditions: Vec<String> = view
        .filters
        .iter()
        .map(|filter| condition(dialect, detail, filter))
        .collect();
    if !conditions.is_empty() {
        sql.push_str("\nWHERE ");
        sql.push_str(&conditions.join("\n  AND "));
    }
    let mut order = Vec::new();
    if let Some(sort) = &view.sort {
        let direction = if sort.descending { " DESC" } else { "" };
        order.push(format!("{}{direction}", identifier(dialect, &sort.column)));
    }
    for column in detail.primary_key() {
        if view.sort.as_ref().is_none_or(|sort| sort.column != column) {
            order.push(identifier(dialect, column));
        }
    }
    if !order.is_empty() {
        sql.push_str("\nORDER BY ");
        sql.push_str(&order.join(", "));
    }
    if let Some(rows) = rows {
        sql.push_str(&format!("\nLIMIT {rows}"));
        if view.page > 0 {
            sql.push_str(&format!(" OFFSET {}", view.page * PAGE));
        }
    }
    sql
}

fn condition(dialect: Dialect, detail: &TableDetail, filter: &Filter) -> String {
    let column = identifier(dialect, &filter.column);
    let as_text = match dialect {
        Dialect::Postgres => format!("{column}::text"),
        Dialect::Mysql => format!("CAST({column} AS CHAR)"),
        Dialect::Sqlite => format!("CAST({column} AS TEXT)"),
    };
    // SQLite compares a column without a type exactly, where the number 1 is not '1'.
    let untyped = dialect == Dialect::Sqlite
        && detail
            .columns
            .iter()
            .any(|column| column.name == filter.column && column.type_name.is_empty());
    let compared = if untyped { &as_text } else { &column };
    let value = literal(dialect, &filter.value);
    match filter.test {
        Test::Is => format!("{compared} = {value}"),
        // `<>` alone would hide the rows without a value.
        Test::IsNot => match dialect {
            Dialect::Postgres => format!("{compared} IS DISTINCT FROM {value}"),
            Dialect::Mysql => format!("NOT ({compared} <=> {value})"),
            Dialect::Sqlite => format!("{compared} IS NOT {value}"),
        },
        Test::Contains => {
            let like = if dialect == Dialect::Postgres {
                "ILIKE"
            } else {
                "LIKE"
            };
            let pattern = filter
                .value
                .replace('!', "!!")
                .replace('%', "!%")
                .replace('_', "!_");
            let pattern = literal(dialect, &format!("%{pattern}%"));
            format!("{as_text} {like} {pattern} ESCAPE '!'")
        }
        Test::AtLeast => format!("{column} >= {value}"),
        Test::AtMost => format!("{column} <= {value}"),
        Test::IsNull => format!("{column} IS NULL"),
        Test::IsNotNull => format!("{column} IS NOT NULL"),
    }
}
