//! SQLite files.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::TryStreamExt as _;
use sqlx::sqlite::{SqliteConnection, SqlitePool, SqliteRow};
use sqlx::{
    AssertSqlSafe, Column as _, ConnectOptions as _, Connection as _, Either, Executor as _,
    Row as _, SqlSafeStr as _, Statement as _, TypeInfo as _, ValueRef as _,
};

use super::{COMMIT_LIMIT, Cell, Column, Held, Job, Sink, affected, committed, missing_values};
use crate::connect::sqlite_options;
use crate::error::{Error, Result};
use crate::safety::Statement;
use crate::safety::policy::Mode;

pub(super) async fn run(
    pool: &SqlitePool,
    path: &Path,
    job: &Job<'_>,
    sink: &mut dyn Sink,
) -> Result<()> {
    match job.mode {
        Mode::Read => read(pool, job, sink).await,
        Mode::Write => write(path, job, sink).await,
    }
}

async fn read(pool: &SqlitePool, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    let mut held = job.until(Held::acquire(pool)).await??;
    let halt = Halt::watch(held.connection()).await?;
    held.connection().execute("BEGIN").await?;
    match job.until(all(held.connection(), job, sink)).await {
        Err(stopped) => {
            halt.now();
            Err(stopped)
        }
        Ok(result) => {
            if job.leaves_nothing() && held.connection().execute("ROLLBACK").await.is_ok() {
                held.give_back();
            }
            result
        }
    }
}

async fn write(path: &Path, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    let mut connection = sqlite_options(path).connect().await?;
    let halt = Halt::watch(&mut connection).await?;
    connection.execute("BEGIN IMMEDIATE").await?;
    let result = match job.until(all(&mut connection, job, sink)).await {
        Err(stopped) => {
            halt.now();
            Err(stopped)
        }
        Ok(Err(error)) if job.script.len() == 1 && needs_no_transaction(&error) => {
            connection.execute("ROLLBACK").await?;
            // `VACUUM` works on a copy, so stopping it changes nothing either.
            match job.until(all(&mut connection, job, sink)).await {
                Ok(result) => result,
                Err(stopped) => {
                    halt.now();
                    Err(stopped)
                }
            }
        }
        Ok(Err(error)) => Err(error),
        Ok(Ok(())) => {
            committed(tokio::time::timeout(COMMIT_LIMIT, connection.execute("COMMIT")).await)
        }
    };
    // Closing also rolls back whatever was not committed.
    let _ = connection.close().await;
    result
}

fn needs_no_transaction(error: &Error) -> bool {
    error.text.en.contains("within a transaction")
}

/// SQLite runs in this process, on a thread that does not notice when nobody waits
/// for it any more. It asks here every few thousand steps.
struct Halt(Arc<AtomicBool>);

impl Halt {
    async fn watch(connection: &mut SqliteConnection) -> Result<Self> {
        let halted = Arc::new(AtomicBool::new(false));
        let watched = Arc::clone(&halted);
        connection
            .lock_handle()
            .await?
            .set_progress_handler(5_000, move || !watched.load(Ordering::Relaxed));
        Ok(Self(halted))
    }

    fn now(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

async fn all(connection: &mut SqliteConnection, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    for (index, statement) in job.script.iter().enumerate() {
        one(connection, statement, job.mode, sink)
            .await
            .map_err(|error| job.locate(index, error))?;
    }
    Ok(())
}

async fn one(
    connection: &mut SqliteConnection,
    statement: &Statement,
    mode: Mode,
    sink: &mut dyn Sink,
) -> Result<()> {
    let sql = statement.sql.as_str();
    let prepared = connection
        .prepare(AssertSqlSafe(sql).into_sql_str())
        .await?;
    // SQLite would silently read an unfilled `?` as NULL.
    if matches!(prepared.parameters(), Some(Either::Right(count)) if count > 0) {
        return Err(missing_values());
    }
    sink.columns(
        prepared
            .columns()
            .iter()
            .map(|column| Column::new(column.name(), column.type_info().name()))
            .collect(),
    )?;
    let mut count = 0;
    let mut steps = sqlx::raw_sql(AssertSqlSafe(sql)).fetch_many(connection);
    while let Some(step) = steps.try_next().await? {
        match step {
            Either::Left(done) => count = done.rows_affected(),
            Either::Right(row) => {
                if !sink.row(cells(&row))? && mode == Mode::Read {
                    break;
                }
            }
        }
    }
    sink.done(affected(statement, count))
}

fn cells(row: &SqliteRow) -> Vec<Cell> {
    (0..row.len()).map(|index| cell(row, index)).collect()
}

/// SQLite stores a type with every value; what the column declares is only a hint.
fn cell(row: &SqliteRow, index: usize) -> Cell {
    // For a NULL, the driver names the type of the column instead.
    let raw = match row.try_get_raw(index) {
        Ok(raw) if !raw.is_null() => raw,
        _ => return Cell::Null,
    };
    let stored = raw.type_info();
    match stored.name() {
        "INTEGER" => row.try_get_unchecked(index).map_or(Cell::Null, Cell::Int),
        "REAL" => row.try_get_unchecked(index).map_or(Cell::Null, Cell::float),
        "BLOB" => row.try_get_unchecked(index).map_or(Cell::Null, Cell::Bytes),
        _ => row
            .try_get_unchecked::<Vec<u8>, _>(index)
            .map_or(Cell::Null, |bytes| {
                Cell::Text(String::from_utf8_lossy(&bytes).into_owned())
            }),
    }
}
