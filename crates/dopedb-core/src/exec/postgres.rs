//! PostgreSQL.
//!
//! Results arrive as the server's own text, so every type it knows, including the
//! ones an extension adds, shows exactly as the server would print it.

use futures::TryStreamExt as _;
use sqlx::postgres::{PgConnection, PgPool, PgRow};
use sqlx::{
    AssertSqlSafe, Column as _, ConnectOptions as _, Connection as _, Either, Executor as _,
    Postgres, Row as _, SqlSafeStr as _, Statement as _, TypeInfo as _, ValueRef as _,
};

use super::{
    COMMIT_LIMIT, Cell, Column, END_LIMIT, Held, Job, Sink, affected, committed, missing_values,
    outcome_unknown,
};
use crate::error::{Error, ErrorKind, Result};
use crate::safety::policy::Mode;
use crate::safety::{Dialect, Effect, Statement};
use crate::sql::literal;
use crate::text;

pub(super) async fn run(
    pool: &PgPool,
    zone: &str,
    job: &Job<'_>,
    sink: &mut dyn Sink,
) -> Result<()> {
    match job.mode {
        Mode::Read => read(pool, zone, job, sink).await,
        Mode::Write => write(pool, zone, job, sink).await,
    }
}

async fn read(pool: &PgPool, zone: &str, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    let mut held = job.until(Held::acquire(pool)).await??;
    let process = begin(held.connection(), "BEGIN READ ONLY", zone, job).await?;
    let connection = held.connection();
    let work = async {
        let mut finished = true;
        for (index, statement) in job.script.iter().enumerate() {
            if !finished {
                go_on(connection, pool, process).await?;
            }
            if job.script.len() > 1 {
                connection.execute("SAVEPOINT dopedb").await?;
            }
            finished = one(connection, statement, Mode::Read, sink)
                .await
                .map_err(|error| job.locate(index, error))?;
        }
        Ok(finished)
    };
    let worked = job.until(work).await;
    // The rows are here. Clean up without making anybody wait for it.
    let pool = pool.clone();
    let reusable = job.leaves_nothing();
    match worked {
        Ok(result) => {
            let finished = !matches!(result, Ok(false));
            tokio::spawn(end(held, pool, process, finished, reusable));
            result.map(|_| ())
        }
        Err(stopped) => {
            tokio::spawn(async move {
                cancel(&pool, process).await;
                drop(held);
            });
            Err(stopped)
        }
    }
}

async fn write(pool: &PgPool, zone: &str, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    let options = pool.connect_options();
    let mut connection = job.until(options.connect()).await??;
    let process = begin(&mut connection, "BEGIN", zone, job).await?;
    let work = async {
        for (index, statement) in job.script.iter().enumerate() {
            one(&mut connection, statement, Mode::Write, sink)
                .await
                .map_err(|error| job.locate(index, error))?;
        }
        Ok(())
    };
    let result = match job.until(work).await {
        Err(stopped) => {
            cancel(pool, process).await;
            Err(stopped)
        }
        Ok(Err(error)) if job.script.len() == 1 && needs_no_transaction(&error) => {
            connection.execute("ROLLBACK").await?;
            let statement = &job.script[0];
            let work = one(&mut connection, statement, Mode::Write, sink);
            match job.until(work).await {
                Ok(result) => result
                    .map(|_| ())
                    .map_err(|error| left_behind(statement, error)),
                Err(_) => {
                    cancel(pool, process).await;
                    Err(outcome_unknown())
                }
            }
        }
        Ok(Err(error)) => Err(error),
        Ok(Ok(())) => {
            committed(tokio::time::timeout(COMMIT_LIMIT, connection.execute("COMMIT")).await)
        }
    };
    // Closing also rolls back whatever was not committed.
    let _ = tokio::time::timeout(END_LIMIT, connection.close()).await;
    result
}

/// Open the transaction and say which server process runs it. The settings end with
/// the transaction, and all of it travels in one message. Old servers may read a
/// backslash in text differently than the rules in `safety` do, so that is set too.
async fn begin(
    connection: &mut PgConnection,
    begin: &str,
    zone: &str,
    job: &Job<'_>,
) -> Result<i32> {
    let zone = literal(Dialect::Postgres, zone);
    let timeout = job.time.map_or_else(String::new, |time| {
        format!("SET LOCAL statement_timeout = {}; ", time.as_millis())
    });
    let sql = format!(
        "{begin}; SET LOCAL standard_conforming_strings = on; SET LOCAL TimeZone = {zone}; SET LOCAL extra_float_digits = 3; {timeout}SELECT pg_backend_pid()"
    );
    let row = job
        .until(connection.fetch_one(sqlx::raw_sql(AssertSqlSafe(sql))))
        .await??;
    Ok(row.try_get(0)?)
}

/// Run one statement. `false` means its other rows are still on their way.
async fn one(
    connection: &mut PgConnection,
    statement: &Statement,
    mode: Mode,
    sink: &mut dyn Sink,
) -> Result<bool> {
    let sql = statement.sql.as_str();
    let mut announced = false;
    if mode == Mode::Read && !statement.batch {
        // Two statements in one text could end the read-only transaction and go on
        // writing. The server itself refuses to prepare more than one.
        match connection.prepare(AssertSqlSafe(sql).into_sql_str()).await {
            Ok(prepared) => {
                if matches!(prepared.parameters(), Some(Either::Left(types)) if !types.is_empty()) {
                    return Err(missing_values());
                }
                sink.columns(columns(prepared.columns()))?;
                announced = true;
            }
            Err(error @ (sqlx::Error::Database(_) | sqlx::Error::Io(_))) => {
                return Err(needs_write(statement, error.into()));
            }
            // The server accepted it; the driver only cannot name one of its types.
            Err(_) => {}
        }
    }
    let mut steps = sqlx::raw_sql(AssertSqlSafe(sql)).fetch_many(connection);
    while let Some(step) = steps
        .try_next()
        .await
        .map_err(|error| needs_write(statement, error.into()))?
    {
        match step {
            Either::Left(done) => {
                sink.done(affected(statement, done.rows_affected()))?;
                announced = false;
            }
            Either::Right(row) => {
                if !announced {
                    sink.columns(columns(row.columns()))?;
                    announced = true;
                }
                // Stopping a write here would undo it, so read a write to its end.
                if !sink.row(cells(&row))? && mode == Mode::Read {
                    sink.done(None)?;
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// Statements such as `VACUUM` cannot run inside a transaction at all.
fn needs_no_transaction(error: &Error) -> bool {
    // active_sql_transaction, and a procedure that commits by itself
    matches!(error.code.as_deref(), Some("25001" | "2D000"))
}

/// Without a transaction, what the statement did before it failed stays, such as an
/// index that is only half built.
fn left_behind(statement: &Statement, mut error: Error) -> Error {
    // Found before such a statement does anything: what is not supported, what others
    // depend on, a name that does not exist, a mistake, a database somebody uses. A
    // procedure may meet them half way.
    const FOUND_FIRST: [&str; 6] = ["0A", "2B", "3D", "3F", "42", "55006"];
    let code = error.code.as_deref().unwrap_or_default();
    if statement.effect().is_known_write()
        && FOUND_FIRST.iter().any(|start| code.starts_with(start))
    {
        return error;
    }
    error.kind = ErrorKind::PartlyDone;
    error.text = error.text.then(&text!(
        "트랜잭션 없이 실행되는 문장이라 일부가 남았을 수 있습니다. DB에서 확인하세요.",
        "This statement runs without a transaction, so a part of it may have stayed. Check the database."
    ));
    error
}

/// A statement of an unknown kind that wants no transaction is not a plain read.
fn needs_write(statement: &Statement, mut error: Error) -> Error {
    if needs_no_transaction(&error)
        && matches!(
            statement.effect(),
            Effect::Unknown | Effect::Unparsed { .. }
        )
    {
        error.kind = ErrorKind::NeedsWrite;
    }
    error
}

/// Stop the statement whose rows nobody reads any more, and keep the transaction for
/// the next one.
async fn go_on(connection: &mut PgConnection, pool: &PgPool, process: i32) -> Result<()> {
    cancel(pool, process).await;
    // The first answer is the stopped statement saying that it was stopped.
    if connection
        .execute("ROLLBACK TO SAVEPOINT dopedb")
        .await
        .is_err()
    {
        connection.execute("ROLLBACK TO SAVEPOINT dopedb").await?;
    }
    Ok(())
}

/// End a read and give its connection back, or close it when that does not work.
async fn end(mut held: Held<Postgres>, pool: PgPool, process: i32, finished: bool, reusable: bool) {
    // Both in one message, so a pooler runs them in the same session.
    const END: &str = "ROLLBACK; SELECT pg_advisory_unlock_all()";
    if !finished {
        cancel(&pool, process).await;
    }
    if !reusable {
        return;
    }
    let ended = tokio::time::timeout(END_LIMIT, async {
        let first = held.connection().execute(sqlx::raw_sql(END)).await;
        if first.is_ok() || finished {
            return first.is_ok();
        }
        held.connection().execute(sqlx::raw_sql(END)).await.is_ok()
    })
    .await;
    if ended == Ok(true) {
        held.give_back();
    }
}

/// Ask the server to stop what one of its processes is doing for us.
async fn cancel(pool: &PgPool, process: i32) {
    let _ = tokio::time::timeout(END_LIMIT, async {
        let stop = format!("SELECT pg_cancel_backend({process})");
        let stop = sqlx::raw_sql(AssertSqlSafe(stop));
        // The pool may be full of queries that run just as long.
        if let Some(mut connection) = pool.try_acquire() {
            return connection.execute(stop).await.map(|_| ());
        }
        let mut connection = pool.connect_options().connect().await?;
        connection.execute(stop).await?;
        connection.close().await
    })
    .await;
}

fn columns(columns: &[sqlx::postgres::PgColumn]) -> Vec<Column> {
    columns
        .iter()
        .map(|column| Column::new(column.name(), column.type_info().name()))
        .collect()
}

fn cells(row: &PgRow) -> Vec<Cell> {
    (0..row.len()).map(|index| cell(row, index)).collect()
}

fn cell(row: &PgRow, index: usize) -> Cell {
    let raw = match row.try_get_raw(index) {
        Ok(raw) if !raw.is_null() => raw,
        _ => return Cell::Null,
    };
    // Only a database without an encoding can send anything but UTF-8.
    let text = String::from_utf8_lossy(raw.as_bytes().unwrap_or_default());
    match row.column(index).type_info().name() {
        "BOOL" => Cell::Bool(text == "t"),
        "INT2" | "INT4" | "INT8" | "OID" => Cell::int(&text),
        "FLOAT4" | "FLOAT8" => Cell::number(&text),
        "JSON" | "JSONB" => Cell::Json(text.into_owned()),
        _ => Cell::Text(text.into_owned()),
    }
}
