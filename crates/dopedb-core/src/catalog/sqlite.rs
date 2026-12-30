//! The catalog of a SQLite file or a Cloudflare D1 database, which is SQLite too.

use std::collections::BTreeMap;

use super::{
    ColumnBrief, Definition, ForeignKey, Index, Kind, Outline, Table, TableColumn, TableDetail,
    TableName, actions, read,
};
use crate::connect::Live;
use crate::error::Result;

/// Every column has a name of its own, because D1 answers with objects.
const QUERIES: [&str; 4] = [
    r#"SELECT m.name AS t, m.type AS kind, m.sql AS ddl, p.name AS name, p.type AS type,
              p."notnull" AS required, p.dflt_value AS def, p.pk AS pk, p.hidden AS hidden
         FROM sqlite_master AS m JOIN pragma_table_xinfo(m.name) AS p
        WHERE m.type IN ('table', 'view') AND m.name NOT LIKE 'sqlite\_%' ESCAPE '\'
          AND m.name NOT LIKE '\_cf\_%' ESCAPE '\'
        ORDER BY m.name, p.cid"#,
    r#"SELECT m.name AS t, i.name AS name, i."unique" AS uniq, i.origin AS origin,
              x.name AS col, s.sql AS ddl
         FROM sqlite_master AS m JOIN pragma_index_list(m.name) AS i
         JOIN pragma_index_info(i.name) AS x
         LEFT JOIN sqlite_master AS s ON s.type = 'index' AND s.name = i.name
        WHERE m.type = 'table' AND m.name NOT LIKE '\_cf\_%' ESCAPE '\'
        ORDER BY m.name, i.origin <> 'pk', i.name, x.seqno"#,
    r#"SELECT m.name AS t, f.id AS id, f."table" AS other, f."from" AS col, f."to" AS other_col,
              f.on_update AS on_update, f.on_delete AS on_delete
         FROM sqlite_master AS m JOIN pragma_foreign_key_list(m.name) AS f
        WHERE m.type = 'table' AND m.name NOT LIKE '\_cf\_%' ESCAPE '\'
        ORDER BY m.name, f.id, f.seq"#,
    "SELECT tbl_name AS t, name AS name, sql AS ddl FROM sqlite_master WHERE type = 'trigger' ORDER BY name",
];

pub(super) async fn all(live: &Live) -> Result<(Outline, Vec<TableDetail>)> {
    let results = read(live, &QUERIES.map(str::to_owned)).await?;
    let [columns, indexes, foreign_keys, triggers] = &results[..] else {
        return Ok(Default::default());
    };
    let mut tables: BTreeMap<String, TableDetail> = BTreeMap::new();
    for row in &columns.0 {
        let table = tables.entry(row.text(0)).or_insert_with(|| TableDetail {
            name: Some(TableName::plain(row.text(0))),
            kind: if row.text(1) == "view" {
                Kind::View
            } else {
                Kind::Table
            },
            ddl: row.text(2) + ";",
            ..TableDetail::default()
        });
        let key = row.count(7).filter(|place| *place > 0);
        table.columns.push(TableColumn {
            name: row.text(3),
            type_name: row.text(4),
            nullable: !row.yes(5),
            default: row.maybe(6),
            generated: match row.count(8) {
                Some(2) => Some("GENERATED".to_owned()),
                Some(3) => Some("GENERATED STORED".to_owned()),
                _ => None,
            },
            key_position: key.and_then(|place| usize::try_from(place).ok()),
            ..TableColumn::default()
        });
    }
    for table in tables.values_mut() {
        // A single INTEGER key is the row's own number, which is never missing.
        let mut keys = table
            .columns
            .iter_mut()
            .filter(|column| column.key_position.is_some());
        if let (Some(key), None) = (keys.next(), keys.next())
            && key.type_name.eq_ignore_ascii_case("integer")
        {
            key.nullable = false;
        }
    }
    for row in &indexes.0 {
        let Some(table) = tables.get_mut(&row.text(0)) else {
            continue;
        };
        let name = row.text(1);
        let sql = row.maybe(5);
        let column = row.text(4);
        match table.indexes.last_mut() {
            Some(index) if index.name == name => {
                if sql.is_none() {
                    index.on.truncate(index.on.len() - 1);
                    index.on.push_str(&format!(", {column})"));
                }
            }
            _ => {
                table.indexes.push(Index {
                    // What was written after the table's name, or the columns of a key.
                    on: sql
                        .as_deref()
                        .and_then(|sql| sql.find('(').map(|at| sql[at..].to_owned()))
                        .unwrap_or_else(|| format!("({column})")),
                    unique: row.yes(2),
                    primary: row.text(3) == "pk",
                    name,
                });
                if let Some(sql) = sql {
                    table.ddl.push_str(&format!("\n\n{sql};"));
                }
            }
        }
    }
    for row in &triggers.0 {
        if let Some(table) = tables.get_mut(&row.text(0)) {
            table.ddl.push_str(&format!("\n\n{};", row.text(2)));
            table.triggers.push(Definition {
                name: row.text(1),
                sql: row.text(2),
            });
        }
    }
    let mut keys: Vec<(u64, ForeignKey)> = Vec::new();
    for row in &foreign_keys.0 {
        let own = TableName::plain(row.text(0));
        let number = row.count(1).unwrap_or_default();
        let column = row.text(3);
        match keys.last_mut() {
            Some((last, key)) if *last == number && key.table == own => {
                key.columns.push(column);
                key.other_columns.extend(row.maybe(4));
            }
            _ => keys.push((
                number,
                ForeignKey {
                    name: String::new(),
                    table: own,
                    columns: vec![column],
                    other_table: TableName::plain(row.text(2)),
                    other_columns: row.maybe(4).into_iter().collect(),
                    actions: actions(&row.text(5), &row.text(6)),
                },
            )),
        }
    }
    for (_, mut key) in keys {
        if let Some(other) = tables.get_mut(&key.other_table.name) {
            // Without column names, a key means the other table's primary key.
            if key.other_columns.is_empty() {
                let columns = other.primary_key().into_iter().map(str::to_owned);
                key.other_columns = columns.collect();
            }
            other.referenced_by.push(key.clone());
        }
        if let Some(table) = tables.get_mut(&key.table.name) {
            table.foreign_keys.push(key);
        }
    }
    let details: Vec<TableDetail> = tables.into_values().collect();
    let outline = Outline {
        tables: details
            .iter()
            .filter_map(|detail| {
                Some(Table {
                    name: detail.name.clone()?,
                    kind: detail.kind,
                    rows: None,
                    columns: detail
                        .columns
                        .iter()
                        .map(|column| ColumnBrief {
                            name: column.name.clone(),
                            type_name: column.type_name.clone(),
                            in_primary_key: column.key_position.is_some(),
                        })
                        .collect(),
                })
            })
            .collect(),
        default_schema: None,
    };
    Ok((outline, details))
}
