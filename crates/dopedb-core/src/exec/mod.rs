//! Runs SQL and brings back the results.
//!
//! Everything a run needs lives inside one transaction that is opened and ended
//! here, so nothing stays behind on the server or in a connection that a pooler may
//! hand to somebody else:
//!
//! - Reads run in a read-only transaction that is always rolled back. The database
//!   enforces it for its data, whatever the SQL turns out to do.
//! - Writes run on a connection of their own, in one transaction that commits only
//!   when every statement worked. What a database makes permanent on its own, such as
//!   a schema change in MySQL, is said when a later statement fails.
//!
//! Cloudflare D1 has no transactions to hold open. There the safety rules decide
//! alone, and a write is always a single statement.

mod cell;
mod collect;
mod d1;
mod mysql;
mod postgres;
mod sqlite;

use std::path::Path;
use std::time::Duration;

use sqlx::pool::PoolConnection;
use tokio_util::sync::CancellationToken;

use crate::connect::{Backend, Live};
use crate::error::{Error, ErrorKind, Result};
use crate::safety::policy::Mode;
use crate::safety::{Effect, Statement};
use crate::text;
use crate::text::Text;

pub use cell::{Cell, Column};
use collect::{Collector, CsvFile};
pub use collect::{Limits, ResultSet};

/// How long the server gets to end a transaction or answer a cancel request.
const END_LIMIT: Duration = Duration::from_secs(10);
/// How long to wait for the answer to `COMMIT` before calling the result unknown.
const COMMIT_LIMIT: Duration = Duration::from_secs(60);

/// What came back from a run.
#[derive(Debug, Default)]
pub struct Outcome {
    /// One entry per finished statement. Empty when a write failed.
    pub results: Vec<ResultSet>,
    pub error: Option<Error>,
}

/// Run the statements of a script in order, stopping at the first that fails.
pub async fn run(
    live: &Live,
    script: &[Statement],
    mode: Mode,
    limits: Limits,
    stop: &CancellationToken,
) -> Outcome {
    let mut collector = Collector::new(limits);
    let job = Job {
        script,
        mode,
        rows: limits.rows,
        time: limits.time,
        stop,
    };
    let error = job.run_on(live, &mut collector).await.err();
    let results = if error.is_some() && mode == Mode::Write {
        Vec::new()
    } else {
        collector.into_results()
    };
    Outcome { results, error }
}

/// Read the rows of several queries of DopeDB's own, in one trip where the engine
/// allows it.
pub(crate) async fn read_all(live: &Live, queries: &[String]) -> Result<Vec<Vec<Vec<Cell>>>> {
    const LIMITS: Limits = Limits {
        rows: 1_000_000,
        bytes: 512 * 1024 * 1024,
        time: Some(Duration::from_secs(60)),
    };
    let script = match &live.backend {
        Backend::D1(d1) => return d1::batch(d1, &queries.join(";\n")).await,
        Backend::Sqlite { .. } => queries.iter().cloned().map(Statement::own_query).collect(),
        Backend::Postgres { .. } | Backend::Mysql(_) => vec![Statement::own_batch(queries)],
    };
    let stop = CancellationToken::new();
    let outcome = run(live, &script, Mode::Read, LIMITS, &stop).await;
    match outcome.error {
        Some(error) => Err(error),
        None => Ok(outcome
            .results
            .into_iter()
            .map(|result| result.rows)
            .collect()),
    }
}

/// Run one read-only statement and write all its rows to a CSV file. Returns how
/// many there were. A failed export leaves no file behind.
pub async fn export_csv(
    live: &Live,
    statement: &Statement,
    file: &Path,
    stop: &CancellationToken,
) -> Result<u64> {
    let mut csv = CsvFile::create(file)?;
    let job = Job {
        script: std::slice::from_ref(statement),
        mode: Mode::Read,
        rows: usize::MAX - 1,
        time: None,
        stop,
    };
    job.run_on(live, &mut csv).await?;
    csv.finish()
}

/// One run, as an engine sees it.
struct Job<'a> {
    script: &'a [Statement],
    mode: Mode,
    rows: usize,
    time: Option<Duration>,
    stop: &'a CancellationToken,
}

impl Job<'_> {
    async fn run_on(&self, live: &Live, sink: &mut dyn Sink) -> Result<()> {
        match &live.backend {
            Backend::Postgres { pool, zone } => postgres::run(pool, zone, self, sink).await,
            Backend::Mysql(pool) => mysql::run(pool, self, sink).await,
            Backend::Sqlite { pool, path } => sqlite::run(pool, path, self, sink).await,
            Backend::D1(d1) => d1::run(d1, self, sink).await,
        }
    }

    /// Wait for `work` unless a person stops it or it takes too long. `Err` means it
    /// was dropped half way.
    async fn until<T>(&self, work: impl Future<Output = T>) -> Result<T> {
        let limit = async {
            match self.time {
                Some(time) => {
                    tokio::time::sleep(time).await;
                    time
                }
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            () = self.stop.cancelled() => Err(Error::cancelled()),
            result = work => Ok(result),
            time = limit => Err(Error::timed_out(time)),
        }
    }

    /// Whether a connection that ran this script may be used again. Settings and
    /// SQL of an unknown kind can leave something behind that a rollback keeps.
    fn leaves_nothing(&self) -> bool {
        self.script
            .iter()
            .all(|statement| statement.effect().is_read())
    }

    /// Turn an error inside one statement into an error inside the whole script.
    fn locate(&self, index: usize, mut error: Error) -> Error {
        let statement = &self.script[index];
        error.position = error.position.map(|at| at + statement.offset);
        if self.script.len() > 1 {
            let number = index + 1;
            error.text = Text::new(
                format!("{number}번째 문장: {}", error.text.ko),
                format!("Statement {number}: {}", error.text.en),
            );
            error.position = error.position.or(Some(statement.offset + 1));
        }
        error
    }
}

/// Where the rows of a run go.
trait Sink: Send {
    /// Rows with these columns follow. Empty for a statement that returns none.
    fn columns(&mut self, columns: Vec<Column>) -> Result<()>;
    /// Take one row. `false` means enough were read.
    fn row(&mut self, row: Vec<Cell>) -> Result<bool>;
    /// The statement finished. `affected` counts the rows it changed.
    fn done(&mut self, affected: Option<u64>) -> Result<()>;
}

/// The count to show after a statement. Databases also report one after statements
/// that change no rows, where it means nothing.
fn affected(statement: &Statement, count: u64) -> Option<u64> {
    matches!(statement.effect(), Effect::Change { .. }).then_some(count)
}

/// A pooled connection that is closed instead of reused unless it is given back.
/// A run that is dropped half way must never return its connection to the pool.
struct Held<DB: sqlx::Database>(Option<PoolConnection<DB>>);

impl<DB: sqlx::Database> Held<DB> {
    async fn acquire(pool: &sqlx::Pool<DB>) -> Result<Self> {
        Ok(Self(Some(pool.acquire().await?)))
    }

    fn give_back(mut self) {
        drop(self.0.take());
    }

    fn connection(&mut self) -> &mut DB::Connection {
        self.0.as_deref_mut().expect("held until it is given back")
    }
}

impl<DB: sqlx::Database> Drop for Held<DB> {
    fn drop(&mut self) {
        if let Some(connection) = &mut self.0 {
            connection.close_on_drop();
        }
    }
}

/// What the answer to `COMMIT` means.
fn committed<T>(
    answer: std::result::Result<std::result::Result<T, sqlx::Error>, tokio::time::error::Elapsed>,
) -> Result<()> {
    match answer {
        Ok(Ok(_)) => Ok(()),
        // The server refused, so it rolled everything back. A server that is shutting
        // down (57P…) may have committed before it said so.
        Ok(Err(sqlx::Error::Database(error)))
            if !error.code().is_some_and(|code| code.starts_with("57P")) =>
        {
            Err(sqlx::Error::Database(error).into())
        }
        _ => Err(outcome_unknown()),
    }
}

fn outcome_unknown() -> Error {
    Error::new(
        ErrorKind::OutcomeUnknown,
        text!(
            "실행은 보냈지만 결과를 받지 못했습니다. 적용됐을 수도 있으니 다시 실행하기 전에 DB에서 확인하세요.",
            "The change was sent, but no answer came back. It may have been applied, so check the database before you run it again."
        ),
    )
}

/// `$1` and `?` stand for values an application fills in. Here nobody does.
fn missing_values() -> Error {
    Error::invalid(text!(
        "값이 비어 있는 자리(`?`, `$1`)가 있습니다. 실제 값을 넣어 실행하세요.",
        "The SQL has placeholders (`?`, `$1`) without values. Write the values in and run it again."
    ))
}
