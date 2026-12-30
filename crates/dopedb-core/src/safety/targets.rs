//! Which objects a statement writes to, and how many rows it would touch.
//!
//! This is information for the person who confirms a write, never a safety
//! decision: a missed name changes a sentence on a card, not what is allowed.

use sqlparser::ast::{
    FromTable, ObjectName, Query, SetExpr, Statement, TableFactor, TableObject, TableWithJoins,
};

pub(super) fn targets(statement: &Statement) -> Vec<String> {
    let mut names = Vec::new();
    collect(statement, &mut names);
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    names
}

fn collect(statement: &Statement, names: &mut Vec<String>) {
    let mut push = |name: &ObjectName| names.push(name.to_string());
    match statement {
        Statement::Query(query) => from_query(query, names),
        Statement::Explain { statement, .. } => collect(statement, names),
        Statement::Insert(insert) => {
            if let TableObject::TableName(name) = &insert.table {
                push(name);
            }
        }
        Statement::Update(update) => from_factor(&update.table.relation, names),
        Statement::Delete(delete) => {
            // MySQL's multi-table form lists the tables it deletes from first.
            if delete.tables.is_empty() {
                for table in delete_from(&delete.from) {
                    from_factor(&table.relation, names);
                }
            } else {
                delete.tables.iter().for_each(push);
            }
        }
        Statement::Merge(merge) => from_factor(&merge.table, names),
        Statement::CreateTable(table) => push(&table.name),
        Statement::CreateIndex(index) => push(&index.table_name),
        Statement::AlterTable(table) => push(&table.name),
        Statement::Truncate(truncate) => truncate
            .table_names
            .iter()
            .for_each(|target| push(&target.name)),
        Statement::Drop { names: dropped, .. } => dropped.iter().for_each(push),
        _ => {}
    }
}

fn delete_from(from: &FromTable) -> &[TableWithJoins] {
    match from {
        FromTable::WithFromKeyword(tables) | FromTable::WithoutKeyword(tables) => tables,
    }
}

/// Writes hidden in a query: a data-changing CTE or a branch of a set expression.
fn from_query(query: &Query, names: &mut Vec<String>) {
    if let Some(with) = &query.with {
        for cte in &with.cte_tables {
            from_query(&cte.query, names);
        }
    }
    from_set(&query.body, names);
}

fn from_set(set: &SetExpr, names: &mut Vec<String>) {
    match set {
        SetExpr::Query(query) => from_query(query, names),
        SetExpr::SetOperation { left, right, .. } => {
            from_set(left, names);
            from_set(right, names);
        }
        SetExpr::Insert(statement)
        | SetExpr::Update(statement)
        | SetExpr::Delete(statement)
        | SetExpr::Merge(statement) => collect(statement, names),
        SetExpr::Select(select) => {
            if let Some(into) = &select.into {
                names.extend(into.targets.iter().map(ToString::to_string));
            }
        }
        _ => {}
    }
}

fn from_factor(factor: &TableFactor, names: &mut Vec<String>) {
    if let TableFactor::Table { name, .. } = factor {
        names.push(name.to_string());
    }
}

/// `SELECT count(*)` over exactly the rows a simple `UPDATE` or `DELETE` matches.
/// Joined and CTE forms return `None` rather than a number that could be wrong.
pub(super) fn count_sql(statement: &Statement) -> Option<String> {
    let (table, selection) = match statement {
        Statement::Update(update)
            if update.from.is_none() && update.table.joins.is_empty() && update.limit.is_none() =>
        {
            (&update.table, &update.selection)
        }
        Statement::Delete(delete)
            if delete.tables.is_empty() && delete.using.is_none() && delete.limit.is_none() =>
        {
            match delete_from(&delete.from) {
                [table] if table.joins.is_empty() => (table, &delete.selection),
                _ => return None,
            }
        }
        _ => return None,
    };
    if !matches!(table.relation, TableFactor::Table { .. }) {
        return None;
    }
    let relation = &table.relation;
    Some(match selection {
        Some(condition) => format!("SELECT count(*) FROM {relation} WHERE {condition}"),
        None => format!("SELECT count(*) FROM {relation}"),
    })
}
