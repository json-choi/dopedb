//! MySQL and MariaDB.
//!
//! Results arrive as the server's own text, as in its command line client.

use futures::TryStreamExt as _;
use sqlx::mysql::{MySqlConnection, MySqlDatabaseError, MySqlPool, MySqlRow};
use sqlx::{
    AssertSqlSafe, Column as _, ConnectOptions as _, Connection as _, Either, Executor as _, MySql,
    Row as _, SqlSafeStr as _, Statement as _, TypeInfo as _, ValueRef as _,
};

use super::{
    COMMIT_LIMIT, Cell, Column, END_LIMIT, Held, Job, Sink, affected, committed, missing_values,
};
use crate::error::{Error, ErrorKind, Result};
use crate::safety::policy::Mode;
use crate::safety::{Effect, Statement};
use crate::text;
use crate::text::Text;

pub(super) async fn run(pool: &MySqlPool, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    match job.mode {
        Mode::Read => read(pool, job, sink).await,
        Mode::Write => write(pool, job, sink).await,
    }
}

async fn read(pool: &MySqlPool, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    // A procedure can end this transaction and begin others. The setting makes those
    // read-only as well.
    const BEGIN: &str = "SET SESSION TRANSACTION READ ONLY; START TRANSACTION READ ONLY";
    let mut held = job.until(Held::acquire(pool)).await??;
    let id = begin(held.connection(), BEGIN, job).await?;
    let connection = held.connection();
    let work = async {
        let mut finished = true;
        for (index, statement) in job.script.iter().enumerate() {
            if !finished {
                cancel(pool, id).await;
                // The first answer is the stopped statement saying that it was stopped.
                let _ = connection.ping().await;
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
            tokio::spawn(end(held, pool, id, finished, reusable));
            result.map(|_| ())
        }
        Err(stopped) => {
            tokio::spawn(async move {
                cancel(&pool, id).await;
                drop(held);
            });
            Err(stopped)
        }
    }
}

async fn write(pool: &MySqlPool, job: &Job<'_>, sink: &mut dyn Sink) -> Result<()> {
    let options = pool.connect_options();
    let mut connection = job.until(options.connect()).await??;
    let id = begin(&mut connection, "START TRANSACTION", job).await?;
    // How many statements the server has already made permanent on its own.
    let mut permanent = 0;
    let work = async {
        for (index, statement) in job.script.iter().enumerate() {
            one(&mut connection, statement, Mode::Write, sink)
                .await
                .map_err(|error| job.locate(index, error))?;
            if !matches!(
                statement.effect(),
                Effect::Read | Effect::Change { .. } | Effect::Session
            ) {
                // Schema changes and most of what is no plain change commit by
                // themselves, so go on in a new transaction.
                permanent = index + 1;
                connection.execute("START TRANSACTION").await?;
            }
        }
        Ok(())
    };
    let result = match job.until(work).await {
        Err(stopped) => {
            cancel(pool, id).await;
            Err(stopped)
        }
        Ok(Err(error)) => Err(error),
        Ok(Ok(())) => {
            committed(tokio::time::timeout(COMMIT_LIMIT, connection.execute("COMMIT")).await)
        }
    };
    // Closing also rolls back whatever was not committed.
    let _ = tokio::time::timeout(END_LIMIT, connection.close()).await;
    result.map_err(|error| kept(error, permanent))
}

/// Say what a failed script left behind.
fn kept(mut error: Error, permanent: usize) -> Error {
    if permanent == 0 {
        return error;
    }
    if error.kind != ErrorKind::OutcomeUnknown {
        error.kind = ErrorKind::PartlyDone;
    }
    let first = if permanent == 1 {
        "first statement was".to_owned()
    } else {
        format!("first {permanent} statements were")
    };
    error.text = error.text.then(&text!(
        "앞의 문장 {permanent}개는 이미 적용됐고 되돌릴 수 없습니다.",
        "The {first} already applied and cannot be undone."
    ));
    error
}

async fn begin(connection: &mut MySqlConnection, begin: &str, job: &Job<'_>) -> Result<u64> {
    let sql = format!("{begin}; SELECT CAST(CONNECTION_ID() AS CHAR)");
    let row = job
        .until(connection.fetch_one(sqlx::raw_sql(AssertSqlSafe(sql))))
        .await??;
    let id: String = row.try_get(0)?;
    id.parse()
        .map_err(|_| Error::connect(Text::same(format!("unexpected connection ID: {id}"))))
}

/// Run one statement. `false` means its other rows are still on their way.
async fn one(
    connection: &mut MySqlConnection,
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
                if matches!(prepared.parameters(), Some(Either::Right(count)) if count > 0) {
                    return Err(missing_values());
                }
                sink.columns(columns(prepared.columns()))?;
                announced = true;
            }
            // One valid statement of a kind that cannot be prepared.
            Err(sqlx::Error::Database(error))
                if error
                    .try_downcast_ref::<MySqlDatabaseError>()
                    .is_some_and(|error| error.number() == 1295) => {}
            Err(error) => return Err(error.into()),
        }
    }
    let mut steps = sqlx::raw_sql(AssertSqlSafe(sql)).fetch_many(connection);
    while let Some(step) = steps.try_next().await? {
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

/// End a read and give its connection back, or close it when that does not work.
async fn end(mut held: Held<MySql>, pool: MySqlPool, id: u64, finished: bool, reusable: bool) {
    const END: &str = "ROLLBACK; SET SESSION TRANSACTION READ WRITE; DO RELEASE_ALL_LOCKS()";
    if !finished {
        cancel(&pool, id).await;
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

/// Ask the server to stop the statement one of our connections is running.
async fn cancel(pool: &MySqlPool, id: u64) {
    let _ = tokio::time::timeout(END_LIMIT, async {
        let stop = sqlx::raw_sql(AssertSqlSafe(format!("KILL QUERY {id}")));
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

fn columns(columns: &[sqlx::mysql::MySqlColumn]) -> Vec<Column> {
    columns
        .iter()
        .map(|column| Column::new(column.name(), column.type_info().name()))
        .collect()
}

fn cells(row: &MySqlRow) -> Vec<Cell> {
    (0..row.len()).map(|index| cell(row, index)).collect()
}

fn cell(row: &MySqlRow, index: usize) -> Cell {
    match row.try_get_raw(index) {
        Ok(raw) if !raw.is_null() => {}
        _ => return Cell::Null,
    }
    let bytes: &[u8] = row.try_get_unchecked(index).unwrap_or_default();
    let type_info = row.column(index).type_info();
    let name = type_info.name();
    if name == "BIT" {
        let value = bytes
            .iter()
            .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte));
        return Cell::int(&value.to_string());
    }
    if name.contains("BLOB") || name.contains("BINARY") || name == "GEOMETRY" {
        return Cell::Bytes(bytes.to_vec());
    }
    let text = String::from_utf8_lossy(bytes);
    match name {
        "FLOAT" | "DOUBLE" => Cell::number(&text),
        "JSON" => Cell::Json(text.into_owned()),
        "BOOLEAN" | "YEAR" => Cell::int(&text),
        integer if integer.contains("INT") => Cell::int(&text),
        _ => Cell::Text(text.into_owned()),
    }
}
