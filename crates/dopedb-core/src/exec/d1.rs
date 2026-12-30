//! Cloudflare D1. Each statement is one request; nothing holds them together.

use serde_json::{Map, Value};

use super::{Cell, Column, Job, Sink, affected, outcome_unknown};
use crate::connect::d1::{Answer, D1};
use crate::error::{ErrorKind, Result};
use crate::safety::policy::Mode;

pub(super) async fn run(d1: &D1, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    for (index, statement) in job.script.iter().enumerate() {
        // Wrapped, a query stops at the limit and names repeated columns apart;
        // D1 answers with objects, which cannot hold the same name twice.
        const OPEN: &str = "SELECT * FROM (\n";
        let wrapped = job.mode == Mode::Read && statement.analysis.is_query;
        let sql = if wrapped {
            format!(
                "{OPEN}{}\n) LIMIT {}",
                statement.sql,
                job.rows.saturating_add(1).min(i64::MAX as usize)
            )
        } else {
            statement.sql.clone()
        };
        let answer = match job.until(d1.run(&sql)).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(mut error)) => {
                // D1 counts bytes; everything else here counts characters.
                error.position = error.position.and_then(|at| {
                    let characters = sql.get(..at - 1)?.chars().count() + 1;
                    characters.checked_sub(if wrapped { OPEN.len() } else { 0 })
                });
                // Anything but the database's own answer leaves a write in doubt.
                if job.mode == Mode::Write && error.kind == ErrorKind::Connect {
                    let unknown = outcome_unknown();
                    error.kind = unknown.kind;
                    error.text = unknown.text.then(&error.text);
                }
                return Err(job.locate(index, error));
            }
            // The request may have arrived before Wrangler was stopped.
            Err(_) if job.mode == Mode::Write => return Err(outcome_unknown()),
            Err(stopped) => return Err(stopped),
        };
        sink.columns(columns(answer.results.first()))?;
        for row in answer.results {
            if !sink.row(row.into_iter().map(|(_, value)| cell(value)).collect())? {
                break;
            }
        }
        sink.done(affected(statement, answer.meta.changes.unwrap_or_default()))?;
    }
    Ok(())
}

/// The rows of several queries of DopeDB's own, in one request.
pub(super) async fn batch(d1: &D1, sql: &str) -> Result<Vec<Vec<Vec<Cell>>>> {
    let rows = |answer: Answer| {
        let cells = |row: Map<String, Value>| row.into_iter().map(|(_, value)| cell(value));
        answer
            .results
            .into_iter()
            .map(|row| cells(row).collect())
            .collect()
    };
    Ok(d1.run_all(sql).await?.into_iter().map(rows).collect())
}

/// D1 sends no column types, and no columns at all without a row.
fn columns(row: Option<&Map<String, Value>>) -> Vec<Column> {
    row.map(|row| row.keys().map(|name| Column::new(name, "")).collect())
        .unwrap_or_default()
}

fn cell(value: Value) -> Cell {
    match value {
        Value::Null => Cell::Null,
        Value::Bool(value) => Cell::Bool(value),
        Value::Number(number) => match number.as_i64() {
            Some(value) => Cell::Int(value),
            None => number.as_f64().map_or(Cell::Null, Cell::float),
        },
        Value::String(text) => Cell::Text(text),
        other => Cell::Json(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::connect::{Backend, Live};
    use crate::exec::collect::{Collector, Limits};
    use crate::model::Engine;
    use crate::safety::statements;

    /// Runs the real Wrangler against a database that only exists in a folder.
    #[tokio::test]
    #[ignore = "needs Node.js and Wrangler"]
    async fn wrangler_runs_the_sql_and_the_limit_holds() {
        let folder = tempfile::tempdir().unwrap();
        let d1 = D1::local(folder.path()).await.unwrap();
        let run = async |d1: &D1, sql: &str, mode, rows| {
            let limits = Limits {
                rows,
                bytes: 1 << 20,
                time: Some(Duration::from_secs(60)),
            };
            let mut collector = Collector::new(limits);
            let job = Job {
                script: &statements(sql, Engine::D1),
                mode,
                rows,
                time: limits.time,
                stop: &CancellationToken::new(),
            };
            super::run(d1, &job, &mut collector)
                .await
                .map(|()| collector.into_results().remove(0))
        };
        run(
            &d1,
            "CREATE TABLE a (id INTEGER PRIMARY KEY, name TEXT)",
            Mode::Write,
            10,
        )
        .await
        .unwrap();
        run(
            &d1,
            "INSERT INTO a (name) VALUES ('하나'), ('둘'), (NULL)",
            Mode::Write,
            10,
        )
        .await
        .unwrap();
        let found = run(
            &d1,
            "SELECT x.name, x.id, y.id FROM a AS x JOIN a AS y ON y.id = x.id -- all",
            Mode::Read,
            2,
        )
        .await
        .unwrap();
        assert!(found.truncated);
        assert_eq!(found.columns.len(), 3, "{:?}", found.columns);
        assert_eq!(found.columns[0].name, "name");
        assert_eq!(found.rows[0][0], Cell::Text("하나".into()));
        assert_eq!(found.rows[1][1], Cell::Int(2));

        // D1 describes its tables with the same queries as SQLite, in one request.
        run(
            &d1,
            "CREATE TABLE b (a_id INTEGER REFERENCES a (id))",
            Mode::Write,
            10,
        )
        .await
        .unwrap();
        let live = Live::d1_for_tests(d1);
        let (outline, details) = crate::catalog::outline(&live).await.unwrap();
        assert_eq!(outline.tables.len(), 2, "{outline:?}");
        assert_eq!(details[0].referenced_by.len(), 1);
        assert_eq!(details[1].columns[0].type_name, "INTEGER");
        let Backend::D1(d1) = &live.backend else {
            unreachable!()
        };

        let error = run(d1, "SELECT '한글', nope FROM a", Mode::Read, 2)
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Server);
        assert_eq!(error.position, Some(14), "{error}");
    }
}
