//! MySQL's and MariaDB's catalog, limited to the database the connection names.

use std::collections::BTreeMap;

use super::{
    ColumnBrief, Definition, ForeignKey, Index, Kind, Outline, Rows, Table, TableColumn,
    TableDetail, TableName, actions, read,
};
use crate::connect::Live;
use crate::error::{Error, Result};
use crate::safety::Dialect;
use crate::sql::literal;

pub(super) async fn outline(live: &Live) -> Result<Outline> {
    let queries = [
        "SELECT TABLE_NAME, TABLE_TYPE, TABLE_ROWS FROM information_schema.TABLES
          WHERE TABLE_SCHEMA = DATABASE() ORDER BY TABLE_NAME"
            .to_owned(),
        "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, COLUMN_KEY FROM information_schema.COLUMNS
          WHERE TABLE_SCHEMA = DATABASE() ORDER BY TABLE_NAME, ORDINAL_POSITION"
            .to_owned(),
    ];
    let results = read(live, &queries).await?;
    let mut columns: BTreeMap<String, Vec<ColumnBrief>> = BTreeMap::new();
    for row in &results[1].0 {
        columns.entry(row.text(0)).or_default().push(ColumnBrief {
            name: row.text(1),
            type_name: row.text(2),
            in_primary_key: row.text(3) == "PRI",
        });
    }
    let tables = results[0].0.iter().map(|row| Table {
        columns: columns.remove(&row.text(0)).unwrap_or_default(),
        name: TableName::plain(row.text(0)),
        kind: kind(&row.text(1)),
        rows: row.count(2),
    });
    Ok(Outline {
        tables: tables.collect(),
        default_schema: None,
    })
}

fn kind(table_type: &str) -> Kind {
    if table_type.contains("VIEW") {
        Kind::View
    } else {
        Kind::Table
    }
}

/// The queries for one table. `$table` stands for its name as text.
const DETAIL: [&str; 6] = [
    "SELECT TABLE_TYPE, TABLE_COMMENT, TABLE_ROWS, DATA_LENGTH + INDEX_LENGTH
       FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = $table",
    "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, EXTRA, COLUMN_COMMENT,
            GENERATION_EXPRESSION
       FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = $table
      ORDER BY ORDINAL_POSITION",
    "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME, SUB_PART, INDEX_TYPE
       FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = $table
      ORDER BY INDEX_NAME <> 'PRIMARY', INDEX_NAME, SEQ_IN_INDEX",
    "SELECT k.CONSTRAINT_NAME, k.TABLE_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_NAME,
            k.REFERENCED_COLUMN_NAME, r.UPDATE_RULE, r.DELETE_RULE
       FROM information_schema.KEY_COLUMN_USAGE AS k
       JOIN information_schema.REFERENTIAL_CONSTRAINTS AS r
         ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME
        AND r.TABLE_NAME = k.TABLE_NAME
      WHERE k.TABLE_SCHEMA = DATABASE() AND k.REFERENCED_TABLE_SCHEMA = DATABASE()
        AND $table IN (k.TABLE_NAME, k.REFERENCED_TABLE_NAME)
      ORDER BY k.TABLE_NAME, k.CONSTRAINT_NAME, k.ORDINAL_POSITION",
    "SELECT TRIGGER_NAME, ACTION_TIMING, EVENT_MANIPULATION, ACTION_STATEMENT
       FROM information_schema.TRIGGERS
      WHERE EVENT_OBJECT_SCHEMA = DATABASE() AND EVENT_OBJECT_TABLE = $table ORDER BY TRIGGER_NAME",
    "SHOW CREATE TABLE $name",
];

pub(super) async fn detail(live: &Live, table: &TableName) -> Result<Option<TableDetail>> {
    let quoted = literal(Dialect::Mysql, &table.name);
    let name = table.sql(Dialect::Mysql);
    let queries = DETAIL.map(|query| query.replace("$table", &quoted).replace("$name", &name));
    let results = match read(live, &queries).await {
        // ER_NO_SUCH_TABLE
        Err(Error {
            code: Some(code), ..
        }) if code == "42S02" => return Ok(None),
        results => results?,
    };
    let [about, columns, indexes, foreign_keys, triggers, ddl] = &results[..] else {
        return Ok(None);
    };
    let Some(about) = about.0.first() else {
        return Ok(None);
    };
    let kind = kind(&about.text(0));
    let mut detail = TableDetail {
        name: Some(table.clone()),
        kind,
        // Every view has the comment "VIEW".
        comment: about.some(1).filter(|_| kind == Kind::Table),
        rows: about.count(2),
        bytes: about.count(3),
        ddl: ddl
            .0
            .first()
            .map(|row| row.text(1) + ";")
            .unwrap_or_default(),
        indexes: index_list(indexes),
        ..TableDetail::default()
    };
    let key: Vec<String> = indexes
        .0
        .iter()
        .filter(|row| row.text(0) == "PRIMARY")
        .map(|row| row.text(2))
        .collect();
    for row in &columns.0 {
        let name = row.text(0);
        let type_name = row.text(1);
        // `DEFAULT_GENERATED` only repeats that the default is an expression.
        let extra = row.text(4).replace("DEFAULT_GENERATED", "");
        detail.columns.push(TableColumn {
            key_position: key
                .iter()
                .position(|column| *column == name)
                .map(|at| at + 1),
            nullable: row.yes(2),
            default: row.maybe(3),
            generated: match row.some(6) {
                Some(expression) => Some(format!("AS ({expression}) {}", extra.trim())),
                None => Some(extra.trim().to_owned()).filter(|extra| !extra.is_empty()),
            },
            comment: row.some(5),
            values: enum_values(&type_name),
            name,
            type_name,
        });
    }
    let mut keys: Vec<ForeignKey> = Vec::new();
    for row in &foreign_keys.0 {
        let (name, own) = (row.text(0), TableName::plain(row.text(1)));
        let columns = (row.text(2), row.text(4));
        match keys.last_mut() {
            Some(key) if key.name == name && key.table == own => {
                key.columns.push(columns.0);
                key.other_columns.push(columns.1);
            }
            _ => keys.push(ForeignKey {
                name,
                table: own,
                columns: vec![columns.0],
                other_table: TableName::plain(row.text(3)),
                other_columns: vec![columns.1],
                actions: actions(&row.text(5), &row.text(6)),
            }),
        }
    }
    detail.foreign_keys = keys
        .iter()
        .filter(|key| key.table == *table)
        .cloned()
        .collect();
    detail.referenced_by = keys
        .into_iter()
        .filter(|key| key.other_table == *table)
        .collect();
    detail.triggers = triggers
        .0
        .iter()
        .map(|row| Definition {
            name: row.text(0),
            sql: format!("{} {} {}", row.text(1), row.text(2), row.text(3)),
        })
        .collect();
    Ok(Some(detail))
}

fn index_list(rows: &Rows) -> Vec<Index> {
    let mut indexes: Vec<(Index, Vec<String>)> = Vec::new();
    for row in &rows.0 {
        let name = row.text(0);
        // An index on an expression has no column name.
        let mut column = row.some(2).unwrap_or_else(|| "(…)".to_owned());
        if let Some(length) = row.count(3) {
            column = format!("{column}({length})");
        }
        if indexes.last().is_none_or(|(index, _)| index.name != name) {
            let kind = row.text(4);
            let index = Index {
                primary: name == "PRIMARY",
                unique: row.text(1) == "0",
                on: if kind == "BTREE" {
                    String::new()
                } else {
                    format!("{kind} ")
                },
                name,
            };
            indexes.push((index, Vec::new()));
        }
        if let Some((_, columns)) = indexes.last_mut() {
            columns.push(column);
        }
    }
    indexes
        .into_iter()
        .map(|(mut index, columns)| {
            index.on = format!("{}({})", index.on, columns.join(", "));
            index
        })
        .collect()
}

/// The labels in `enum('a','b')` or `set('a','b')`.
fn enum_values(type_name: &str) -> Vec<String> {
    let Some(list) = type_name
        .strip_prefix("enum(")
        .or_else(|| type_name.strip_prefix("set("))
        .and_then(|list| list.strip_suffix(')'))
    else {
        return Vec::new();
    };
    let mut values = Vec::new();
    let mut characters = list.chars().peekable();
    while characters.by_ref().any(|character| character == '\'') {
        let mut value = String::new();
        while let Some(character) = characters.next() {
            if character == '\'' && characters.next_if_eq(&'\'').is_none() {
                break;
            }
            value.push(character);
        }
        values.push(value);
    }
    values
}

#[cfg(test)]
mod tests {
    #[test]
    fn enum_labels_may_hold_quotes_and_commas() {
        assert_eq!(
            super::enum_values("enum('a','it''s, ok','')"),
            ["a", "it's, ok", ""]
        );
        assert!(super::enum_values("varchar(10)").is_empty());
    }
}
