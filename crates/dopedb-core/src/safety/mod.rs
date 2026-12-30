//! What a piece of SQL would do, and who may run it.
//!
//! Reading the SQL is only the first look. A parser cannot see through a function
//! or a dialect quirk, so every read also runs in a session the database itself
//! keeps read-only (see `exec`). Two things stay outside that second look. Such a
//! session lets statements and functions through that act on the server itself, so
//! these rules know those by name. And Cloudflare D1 has no such session at all:
//! there these rules are the boundary, and anything unclear is refused.

mod classify;
mod kinds;
pub mod policy;
mod pragma;
mod rewrite;
pub(crate) mod script;
mod targets;

pub use classify::{Analysis, analyze};
pub use script::{Statement, statements};

use crate::model::Engine;

/// The SQL grammar a database speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
    Mysql,
    Sqlite,
}

impl From<Engine> for Dialect {
    fn from(engine: Engine) -> Self {
        match engine {
            Engine::Postgres => Self::Postgres,
            Engine::Mysql => Self::Mysql,
            Engine::Sqlite | Engine::D1 => Self::Sqlite,
        }
    }
}

/// What one statement would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Read,
    /// Changes rows. `every_row` marks an `UPDATE` or `DELETE` without `WHERE`.
    Change {
        every_row: bool,
    },
    /// Creates, alters, empties or drops tables and other objects, or reorganizes how
    /// they are stored.
    Schema,
    /// Changes users, roles, owners or permissions.
    Privilege,
    /// Acts on the server itself or outside the database. A read-only transaction would
    /// let it through, and ending the transaction undoes nothing.
    Server,
    /// Changes the session, such as `SET` or `USE`.
    Session,
    /// Opens or ends a transaction. DopeDB does that itself for every run.
    Transaction,
    /// Valid SQL whose effect these rules cannot tell.
    Unknown,
    /// Not SQL the parser understands.
    Unparsed {
        message: String,
        /// 1-based character position inside the statement.
        position: Option<usize>,
    },
}

impl Effect {
    pub fn is_read(&self) -> bool {
        matches!(self, Self::Read)
    }

    /// A write these rules understand completely.
    pub fn is_known_write(&self) -> bool {
        matches!(
            self,
            Self::Change { .. } | Self::Schema | Self::Privilege | Self::Server
        )
    }
}
