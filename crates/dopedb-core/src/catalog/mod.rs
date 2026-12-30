//! What is inside a database: its tables and views, and everything about one of them.
//!
//! The outline is read as a whole for the sidebar, completion and an AI's first look.
//! The details of a table are read when somebody opens it.

mod mysql;
mod postgres;
mod sqlite;

use crate::connect::Live;
use crate::error::{Error, Result};
use crate::exec::{Cell, read_all};
use crate::model::Engine;
use crate::safety::Dialect;
use crate::sql::identifier;
use crate::text;

/// A table or view. Only PostgreSQL has schemas here; a MySQL connection stays inside
/// the one database it names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TableName {
    pub schema: Option<String>,
    pub name: String,
}

impl TableName {
    pub(crate) fn plain(name: impl Into<String>) -> Self {
        Self {
            schema: None,
            name: name.into(),
        }
    }

    /// The quoted name, for SQL.
    pub fn sql(&self, dialect: Dialect) -> String {
        let name = identifier(dialect, &self.name);
        match &self.schema {
            Some(schema) => format!("{}.{name}", identifier(dialect, schema)),
            None => name,
        }
    }
}

impl std::fmt::Display for TableName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.schema {
            Some(schema) => write!(f, "{schema}.{}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Table,
    View,
    MaterializedView,
    ForeignTable,
}

impl Kind {
    pub fn sql(self) -> &'static str {
        match self {
            Self::Table => "TABLE",
            Self::View => "VIEW",
            Self::MaterializedView => "MATERIALIZED VIEW",
            Self::ForeignTable => "FOREIGN TABLE",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Outline {
    /// Ordered by schema and name.
    pub tables: Vec<Table>,
    /// The schema whose tables need no schema in front of their name.
    pub default_schema: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub name: TableName,
    pub kind: Kind,
    /// The database's own estimate.
    pub rows: Option<u64>,
    pub columns: Vec<ColumnBrief>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnBrief {
    pub name: String,
    pub type_name: String,
    pub in_primary_key: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TableDetail {
    pub name: Option<TableName>,
    pub kind: Kind,
    pub comment: Option<String>,
    pub rows: Option<u64>,
    /// Size on disk with indexes.
    pub bytes: Option<u64>,
    pub columns: Vec<TableColumn>,
    pub indexes: Vec<Index>,
    pub foreign_keys: Vec<ForeignKey>,
    /// Foreign keys of other tables that point here.
    pub referenced_by: Vec<ForeignKey>,
    /// Checks and other rules, in the database's own words.
    pub constraints: Vec<Definition>,
    pub triggers: Vec<Definition>,
    /// The statements that create it.
    pub ddl: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableColumn {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub default: Option<String>,
    /// How the database fills it by itself, such as `auto_increment`.
    pub generated: Option<String>,
    /// 1-based place in the primary key.
    pub key_position: Option<usize>,
    pub comment: Option<String>,
    /// The labels of an enum type.
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub name: String,
    /// The columns and conditions, such as `(email) WHERE deleted_at IS NULL`.
    pub on: String,
    pub unique: bool,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKey {
    pub name: String,
    pub table: TableName,
    pub columns: Vec<String>,
    pub other_table: TableName,
    pub other_columns: Vec<String>,
    /// What happens to these rows, such as `ON DELETE CASCADE`.
    pub actions: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    pub sql: String,
}

impl Outline {
    /// Find a table by what a person or an AI calls it: `name` or `schema.name`,
    /// with or without quotes.
    pub fn find(&self, name: &str) -> Option<&Table> {
        let name = name.trim().replace(['"', '`'], "");
        let is = |table: &&Table, same: fn(&str, &str) -> bool| {
            same(&table.name.to_string(), &name)
                || (same(&table.name.name, &name)
                    && (table.name.schema.is_none() || table.name.schema == self.default_schema))
        };
        self.tables
            .iter()
            .find(|table| is(table, |a, b| a == b))
            .or_else(|| {
                self.tables
                    .iter()
                    .find(|table| is(table, str::eq_ignore_ascii_case))
            })
            // A name only one schema has is clear enough.
            .or_else(|| {
                let mut same = self.tables.iter().filter(|table| table.name.name == name);
                same.next().filter(|_| same.next().is_none())
            })
    }
}

impl TableDetail {
    /// The primary key's columns in key order.
    pub fn primary_key(&self) -> Vec<&str> {
        let mut key: Vec<_> = self
            .columns
            .iter()
            .filter_map(|column| Some((column.key_position?, column.name.as_str())))
            .collect();
        key.sort_unstable();
        key.into_iter().map(|(_, name)| name).collect()
    }
}

/// Read the outline. SQLite and D1 describe all their tables just as quickly, so
/// their details come with it.
pub async fn outline(live: &Live) -> Result<(Outline, Vec<TableDetail>)> {
    match live.engine {
        Engine::Postgres => Ok((postgres::outline(live).await?, Vec::new())),
        Engine::Mysql => Ok((mysql::outline(live).await?, Vec::new())),
        Engine::Sqlite | Engine::D1 => sqlite::all(live).await,
    }
}

/// Everything about one table.
pub async fn detail(live: &Live, table: &TableName) -> Result<TableDetail> {
    let detail = match live.engine {
        Engine::Postgres => postgres::detail(live, table).await?,
        Engine::Mysql => mysql::detail(live, table).await?,
        Engine::Sqlite | Engine::D1 => sqlite::all(live)
            .await?
            .1
            .into_iter()
            .find(|detail| detail.name.as_ref() == Some(table)),
    };
    detail.ok_or_else(|| {
        Error::not_found(text!(
            "{table} 테이블이 없습니다. 이름이 바뀌었거나 삭제됐을 수 있습니다.",
            "There is no table {table}. It may have been renamed or dropped."
        ))
    })
}

/// The rows of each query.
async fn read(live: &Live, queries: &[String]) -> Result<Vec<Rows>> {
    let results = read_all(live, queries).await?;
    let mut rows: Vec<Rows> = results
        .into_iter()
        .map(|rows| Rows(rows.into_iter().map(Fields).collect()))
        .collect();
    rows.resize_with(queries.len(), Rows::default);
    Ok(rows)
}

#[derive(Default)]
struct Rows(Vec<Fields>);

/// One row of a catalog query.
struct Fields(Vec<Cell>);

impl Fields {
    fn maybe(&self, index: usize) -> Option<String> {
        match self.0.get(index)? {
            // MySQL marks some of its catalog's text as binary.
            Cell::Bytes(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
            cell => cell.text().map(std::borrow::Cow::into_owned),
        }
    }

    fn text(&self, index: usize) -> String {
        self.maybe(index).unwrap_or_default()
    }

    /// Text that is there and not empty.
    fn some(&self, index: usize) -> Option<String> {
        self.maybe(index).filter(|text| !text.is_empty())
    }

    fn yes(&self, index: usize) -> bool {
        matches!(self.0.get(index), Some(Cell::Bool(true)))
            || matches!(self.maybe(index).as_deref(), Some("1" | "YES"))
    }

    fn count(&self, index: usize) -> Option<u64> {
        self.maybe(index)?.parse().ok()
    }

    /// A list the database wrote as JSON.
    fn list<T: serde::de::DeserializeOwned>(&self, index: usize) -> Vec<T> {
        self.maybe(index)
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }
}

/// `ON UPDATE …` and `ON DELETE …`, without the default.
fn actions(on_update: &str, on_delete: &str) -> String {
    [("ON UPDATE", on_update), ("ON DELETE", on_delete)]
        .into_iter()
        .filter(|(_, action)| !matches!(*action, "" | "NO ACTION"))
        .map(|(when, action)| format!("{when} {action}"))
        .collect::<Vec<_>>()
        .join(" ")
}
