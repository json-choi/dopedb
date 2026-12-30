//! PostgreSQL's catalog.
//!
//! The server writes every definition itself (`pg_get_…`), so what a person and an AI
//! read is what the server holds, down to operators and types of extensions.

use std::fmt::Write as _;

use super::{
    ColumnBrief, Definition, Fields, ForeignKey, Index, Kind, Outline, Table, TableColumn,
    TableDetail, TableName, read,
};
use crate::connect::Live;
use crate::error::{Error, Result};
use crate::safety::Dialect;
use crate::sql::literal;

/// Partitions are left out: they hold the rows of a table that is listed already.
const TABLES: &str = "\
SELECT n.nspname, c.relname, c.relkind::text,
       CASE WHEN c.reltuples >= 0 AND c.relkind <> 'v' THEN c.reltuples::int8 END,
       (SELECT json_agg(json_build_array(a.attname, format_type(a.atttypid, a.atttypmod),
                                         coalesce(a.attnum = ANY (k.conkey), false)) ORDER BY a.attnum)
          FROM pg_attribute AS a
         WHERE a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped)::text
  FROM pg_class AS c
  JOIN pg_namespace AS n ON n.oid = c.relnamespace
  LEFT JOIN pg_constraint AS k ON k.conrelid = c.oid AND k.contype = 'p'
 WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND NOT c.relispartition
   AND n.nspname <> 'information_schema' AND n.nspname !~ '^pg_'
 ORDER BY n.nspname, c.relname";

pub(super) async fn outline(live: &Live) -> Result<Outline> {
    let queries = [TABLES.to_owned(), "SELECT current_schema()".to_owned()];
    let results = read(live, &queries).await?;
    let tables = results[0].0.iter().map(|row| Table {
        name: name(row, 0),
        kind: kind(&row.text(2)),
        rows: row.count(3),
        columns: row
            .list::<(String, String, bool)>(4)
            .into_iter()
            .map(|(name, type_name, in_primary_key)| ColumnBrief {
                name,
                type_name,
                in_primary_key,
            })
            .collect(),
    });
    Ok(Outline {
        tables: tables.collect(),
        default_schema: results[1].0.first().and_then(|row| row.maybe(0)),
    })
}

fn name(row: &Fields, index: usize) -> TableName {
    TableName {
        schema: row.maybe(index),
        name: row.text(index + 1),
    }
}

fn kind(relkind: &str) -> Kind {
    match relkind {
        "v" => Kind::View,
        "m" => Kind::MaterializedView,
        "f" => Kind::ForeignTable,
        _ => Kind::Table,
    }
}

/// The queries for one table, whose number stands for `$table`.
const DETAIL: [&str; 6] = [
    "SELECT c.relkind::text, obj_description(c.oid, 'pg_class'),
            CASE WHEN c.reltuples >= 0 AND c.relkind <> 'v' THEN c.reltuples::int8 END,
            CASE WHEN c.relkind IN ('r', 'm') THEN pg_total_relation_size(c.oid) END,
            CASE WHEN c.relkind IN ('v', 'm') THEN pg_get_viewdef(c.oid, true) END,
            CASE WHEN c.relkind = 'p' THEN pg_get_partkeydef(c.oid) END,
            pg_get_expr(c.relpartbound, c.oid),
            (SELECT i.inhparent::regclass::text FROM pg_inherits AS i WHERE i.inhrelid = c.oid LIMIT 1),
            format('%I.%I', n.nspname, c.relname)
       FROM pg_class AS c JOIN pg_namespace AS n ON n.oid = c.relnamespace
      WHERE c.oid = $table",
    "SELECT a.attname, quote_ident(a.attname), format_type(a.atttypid, a.atttypmod), a.attnotnull,
            pg_get_expr(d.adbin, d.adrelid), a.attidentity::text, a.attgenerated::text,
            col_description(a.attrelid, a.attnum),
            array_position((SELECT k.conkey FROM pg_constraint AS k
                             WHERE k.conrelid = a.attrelid AND k.contype = 'p')::int2[], a.attnum),
            (SELECT json_agg(e.enumlabel ORDER BY e.enumsortorder) FROM pg_enum AS e
              WHERE e.enumtypid IN (t.oid, t.typelem, t.typbasetype))::text,
            (SELECT quote_ident(l.collname) FROM pg_collation AS l
              WHERE l.oid = a.attcollation AND l.oid <> t.typcollation)
       FROM pg_attribute AS a
       JOIN pg_type AS t ON t.oid = a.atttypid
       LEFT JOIN pg_attrdef AS d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
      WHERE a.attrelid = $table AND a.attnum > 0 AND NOT a.attisdropped
      ORDER BY a.attnum",
    "SELECT k.conname, quote_ident(k.conname), k.contype::text, pg_get_constraintdef(k.oid, true)
       FROM pg_constraint AS k
      WHERE k.conrelid = $table AND k.contype IN ('p', 'u', 'f', 'c', 'x')
      ORDER BY array_position(ARRAY['p', 'u', 'x', 'c', 'f'], k.contype::text), k.conname",
    "SELECT k.conname, n.nspname, c.relname,
            (SELECT json_agg(a.attname ORDER BY u.place) FROM unnest(k.conkey) WITH ORDINALITY AS u(number, place)
               JOIN pg_attribute AS a ON a.attrelid = k.conrelid AND a.attnum = u.number)::text,
            m.nspname, o.relname,
            (SELECT json_agg(a.attname ORDER BY u.place) FROM unnest(k.confkey) WITH ORDINALITY AS u(number, place)
               JOIN pg_attribute AS a ON a.attrelid = k.confrelid AND a.attnum = u.number)::text,
            substring(pg_get_constraintdef(k.oid, true) FROM ' (ON (?:UPDATE|DELETE) .*)$'),
            k.conrelid = $table
       FROM pg_constraint AS k
       JOIN pg_class AS c ON c.oid = k.conrelid JOIN pg_namespace AS n ON n.oid = c.relnamespace
       JOIN pg_class AS o ON o.oid = k.confrelid JOIN pg_namespace AS m ON m.oid = o.relnamespace
      WHERE k.contype = 'f' AND $table IN (k.conrelid, k.confrelid)
        AND (k.conparentid = 0 OR k.conrelid = $table)
      ORDER BY n.nspname, c.relname, k.conname",
    "SELECT i.relname, pg_get_indexdef(x.indexrelid), x.indisunique, x.indisprimary, x.indisvalid,
            EXISTS (SELECT FROM pg_constraint AS k
                     WHERE k.conindid = x.indexrelid AND k.conrelid = x.indrelid AND k.contype IN ('p', 'u', 'x'))
       FROM pg_index AS x JOIN pg_class AS i ON i.oid = x.indexrelid
      WHERE x.indrelid = $table
      ORDER BY x.indisprimary DESC, i.relname",
    "SELECT tgname, pg_get_triggerdef(oid, true) FROM pg_trigger
      WHERE tgrelid = $table AND NOT tgisinternal ORDER BY tgname",
];

pub(super) async fn detail(live: &Live, table: &TableName) -> Result<Option<TableDetail>> {
    let id = literal(Dialect::Postgres, &table.sql(Dialect::Postgres)) + "::regclass";
    let queries = DETAIL.map(|query| query.replace("$table", &id));
    let results = match read(live, &queries).await {
        // undefined_table, invalid_schema_name
        Err(Error {
            code: Some(code), ..
        }) if matches!(code.as_str(), "42P01" | "3F000") => {
            return Ok(None);
        }
        results => results?,
    };
    let [about, columns, constraints, foreign_keys, indexes, triggers] = &results[..] else {
        return Ok(None);
    };
    let Some(about) = about.0.first() else {
        return Ok(None);
    };
    let mut detail = TableDetail {
        name: Some(table.clone()),
        kind: kind(&about.text(0)),
        comment: about.some(1),
        rows: about.count(2),
        bytes: about.count(3),
        ..TableDetail::default()
    };
    let mut lines = Vec::new();
    for row in &columns.0 {
        let expression = row.maybe(4);
        let identity = match row.text(5).as_str() {
            "a" => Some("GENERATED ALWAYS AS IDENTITY"),
            "d" => Some("GENERATED BY DEFAULT AS IDENTITY"),
            _ => None,
        };
        let computed = match row.text(6).as_str() {
            "" => None,
            kind => expression.as_ref().map(|expression| {
                let kind = if kind == "s" { " STORED" } else { "" };
                format!("GENERATED ALWAYS AS ({expression}){kind}")
            }),
        };
        let column = TableColumn {
            name: row.text(0),
            type_name: row.text(2),
            nullable: !row.yes(3),
            default: expression.filter(|_| computed.is_none()),
            generated: computed.or(identity.map(str::to_owned)),
            key_position: row.count(8).and_then(|place| usize::try_from(place).ok()),
            comment: row.some(7),
            values: row.list(9),
        };
        let mut line = format!("{} {}", row.text(1), column.type_name);
        if let Some(collation) = row.maybe(10) {
            let _ = write!(line, " COLLATE {collation}");
        }
        if let Some(generated) = &column.generated {
            let _ = write!(line, " {generated}");
        }
        if let Some(default) = &column.default {
            let _ = write!(line, " DEFAULT {default}");
        }
        if !column.nullable {
            line.push_str(" NOT NULL");
        }
        lines.push(line);
        detail.columns.push(column);
    }
    for row in &constraints.0 {
        let (name, sql) = (row.text(0), row.text(3));
        lines.push(format!("CONSTRAINT {} {sql}", row.text(1)));
        // Keys are listed with the columns, the indexes and the foreign keys.
        if matches!(row.text(2).as_str(), "c" | "x") {
            detail.constraints.push(Definition { name, sql });
        }
    }
    for row in &foreign_keys.0 {
        let key = ForeignKey {
            name: row.text(0),
            table: name(row, 1),
            columns: row.list(3),
            other_table: name(row, 4),
            other_columns: row.list(6),
            actions: row.text(7),
        };
        // A table that refers to itself has the key on both sides.
        if key.other_table == *table {
            detail.referenced_by.push(key.clone());
        }
        if row.yes(8) {
            detail.foreign_keys.push(key);
        }
    }
    let mut comments = Vec::new();
    if let Some(comment) = &detail.comment {
        let what = format!("{} {}", detail.kind.sql(), about.text(8));
        comments.push(comment_on(&what, comment));
    }
    let mut after = Vec::new();
    for row in &indexes.0 {
        let sql = row.text(1);
        let mut on = sql
            .split_once(" USING ")
            .map_or(sql.as_str(), |(_, on)| on)
            .to_owned();
        if !row.yes(4) {
            on.push_str(" (INVALID)");
        }
        detail.indexes.push(Index {
            name: row.text(0),
            on,
            unique: row.yes(2),
            primary: row.yes(3),
        });
        if !row.yes(5) {
            after.push(sql);
        }
    }
    for row in &triggers.0 {
        after.push(row.text(1));
        detail.triggers.push(Definition {
            name: row.text(0),
            sql: row.text(1),
        });
    }
    for row in &columns.0 {
        if let Some(comment) = row.some(7) {
            let column = format!("COLUMN {}.{}", about.text(8), row.text(1));
            comments.push(comment_on(&column, &comment));
        }
    }
    after.append(&mut comments);
    detail.ddl = ddl(about, detail.kind, &lines, after);
    Ok(Some(detail))
}

fn comment_on(what: &str, comment: &str) -> String {
    format!(
        "COMMENT ON {what} IS {}",
        literal(Dialect::Postgres, comment)
    )
}

fn ddl(about: &Fields, kind: Kind, lines: &[String], after: Vec<String>) -> String {
    let name = about.text(8);
    let mut create = format!("CREATE {} {name}", kind.sql());
    if let Some(view) = about.maybe(4) {
        let view = view.trim_end().trim_end_matches(';');
        let _ = write!(create, " AS\n{view}");
    } else {
        let _ = write!(create, " (\n    {}\n)", lines.join(",\n    "));
    }
    if let Some(key) = about.maybe(5) {
        let _ = write!(create, " PARTITION BY {key}");
    }
    let mut statements = vec![create];
    if let (Some(bound), Some(parent)) = (about.maybe(6), about.maybe(7)) {
        statements.push(format!(
            "ALTER TABLE {parent} ATTACH PARTITION {name} {bound}"
        ));
    }
    statements.extend(after);
    statements.join(";\n\n") + ";"
}
