//! One error type for everything a person or an AI can be told.
//!
//! `kind` is what code decides on; `text` is what gets shown. A database's own
//! message is passed through untouched because it is the most useful thing we have.

use std::time::Duration;

use sqlx::error::DatabaseError;

use crate::text;
use crate::text::{Lang, Text};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The database answered with an error.
    Server,
    /// The database could not be reached.
    Connect,
    /// The database refused the login; a person has to enter a password.
    Login,
    /// The statement writes, but it ran in a read-only session.
    NeedsWrite,
    /// DopeDB refused before anything was sent.
    Refused,
    /// Refused only because writes are locked, which a person can change.
    Locked,
    Cancelled,
    TimedOut,
    /// A write was sent and its result never came back.
    OutcomeUnknown,
    /// A write failed, but a part of it stays or may have stayed. The text says so.
    PartlyDone,
    /// Something the person typed is not usable.
    Invalid,
    NotFound,
    /// This computer's own files or credential store failed.
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub text: Text,
    /// The database's own error code, such as `42P01`.
    pub code: Option<String>,
    /// 1-based character position of the mistake, counted from the start of the SQL that
    /// was run.
    pub position: Option<usize>,
}

impl Error {
    pub fn new(kind: ErrorKind, text: Text) -> Self {
        Self {
            kind,
            text,
            code: None,
            position: None,
        }
    }

    pub fn refused(text: Text) -> Self {
        Self::new(ErrorKind::Refused, text)
    }

    pub fn invalid(text: Text) -> Self {
        Self::new(ErrorKind::Invalid, text)
    }

    pub fn local(text: Text) -> Self {
        Self::new(ErrorKind::Local, text)
    }

    pub fn connect(text: Text) -> Self {
        Self::new(ErrorKind::Connect, text)
    }

    pub fn not_found(text: Text) -> Self {
        Self::new(ErrorKind::NotFound, text)
    }

    pub fn cancelled() -> Self {
        Self::new(
            ErrorKind::Cancelled,
            text!("실행을 중단했습니다.", "The query was stopped."),
        )
    }

    pub fn timed_out(limit: Duration) -> Self {
        let seconds = limit.as_secs();
        Self::new(
            ErrorKind::TimedOut,
            text!(
                "{seconds}초 안에 끝나지 않아 중단했습니다.",
                "The query did not finish within {seconds} seconds and was stopped."
            ),
        )
    }

    pub fn at(mut self, position: Option<usize>) -> Self {
        self.position = position;
        self
    }

    pub fn message(&self, lang: Lang) -> &str {
        self.text.get(lang)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.text.fmt(f)
    }
}

impl std::error::Error for Error {}

/// Codes with which each database says "this session may not write".
fn is_read_only_violation(error: &dyn DatabaseError) -> bool {
    match error.code().as_deref() {
        // PostgreSQL read_only_sql_transaction; MySQL reports 1792 under the same state.
        Some("25006") => true,
        // SQLite primary result code SQLITE_READONLY, including extended codes.
        Some(code) => {
            error
                .try_downcast_ref::<sqlx::sqlite::SqliteError>()
                .is_some()
                && code.parse::<i32>().is_ok_and(|code| code & 0xff == 8)
        }
        None => false,
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::Database(database) => Self::from_server(&*database),
            sqlx::Error::PoolTimedOut => Self::connect(text!(
                "DB가 제때 응답하지 않았습니다. 네트워크와 접속 주소를 확인하세요.",
                "The database did not respond in time. Check the network and the address."
            )),
            sqlx::Error::Io(io) => Self::connect(text!(
                "DB 연결이 끊겼습니다: {io}",
                "The database connection was lost: {io}"
            )),
            sqlx::Error::Tls(tls) => Self::connect(text!(
                "암호화 연결(TLS)을 맺지 못했습니다: {tls}",
                "The encrypted connection (TLS) failed: {tls}"
            )),
            other => Self::new(ErrorKind::Server, Text::same(other.to_string())),
        }
    }
}

impl Error {
    fn from_server(error: &dyn DatabaseError) -> Self {
        let mut message = error.message().to_owned();
        let mut position = None;
        if let Some(postgres) = error.try_downcast_ref::<sqlx::postgres::PgDatabaseError>() {
            if let Some(detail) = postgres.detail() {
                message.push('\n');
                message.push_str(detail);
            }
            if let Some(hint) = postgres.hint() {
                message.push('\n');
                message.push_str(hint);
            }
            if let Some(sqlx::postgres::PgErrorPosition::Original(at)) = postgres.position() {
                position = Some(at);
            }
        }
        let kind = if is_read_only_violation(error) {
            ErrorKind::NeedsWrite
        } else {
            ErrorKind::Server
        };
        Self {
            kind,
            text: Text::same(message),
            code: error.code().map(|code| code.into_owned()),
            position,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::local(text!(
            "파일을 읽거나 쓰지 못했습니다: {error}",
            "A file could not be read or written: {error}"
        ))
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::local(text!(
            "저장된 데이터를 해석하지 못했습니다: {error}",
            "Stored data could not be read: {error}"
        ))
    }
}
