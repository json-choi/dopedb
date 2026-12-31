//! What the DopeDB app and its command line say to each other.
//!
//! The command line holds no connection details and opens no database. It only
//! sends these messages to the running app over a socket that nobody but the same
//! user of the same computer can open.
//!
//! Every message is one line of JSON. The command line starts with [`Hello`], gets a
//! [`Reply`] with id 0, and then sends as many [`Message`]s as it likes; the replies
//! may arrive in another order.

mod socket;

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufRead, AsyncBufReadExt as _, AsyncWrite, AsyncWriteExt as _};

pub use socket::{Listener, Stream, connect};

/// Raised when an older app or command line could misread the messages.
pub const PROTOCOL: u32 = 1;

/// Longer lines are refused, so a broken peer cannot fill the memory.
const LONGEST_LINE: usize = 16 * 1024 * 1024;

/// The first line of the command line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// What the AI tool calls itself, such as `claude-code`.
    pub client: String,
    pub client_version: String,
    /// The folder the AI tool works in.
    pub folder: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Any number but 0, used once per connection.
    pub id: u64,
    pub request: Request,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Request {
    /// Which databases this folder may use.
    Databases,
    /// The tables of a database, or everything about one of them.
    Schema {
        database: String,
        table: Option<String>,
    },
    /// Run one statement that only reads.
    Query { database: String, sql: String },
    /// Ask the person to approve SQL that writes, and run it when they do.
    Execute {
        database: String,
        sql: String,
        reason: Option<String>,
    },
    /// What became of an `Execute` that took too long to wait for.
    Status { request: String },
    /// Nobody waits for the message with this id any more.
    Cancel { id: u64 },
}

/// The answer, ready for the AI to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub id: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
}

/// The folder that holds DopeDB's data and its socket.
///
/// Development builds use a folder of their own. `DOPEDB_HOME` overrides both.
pub fn data_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("DOPEDB_HOME").filter(|home| !home.is_empty()) {
        return Some(PathBuf::from(home));
    }
    let name = if cfg!(debug_assertions) {
        "dopedb-dev"
    } else {
        "dopedb"
    };
    Some(dirs::data_dir()?.join(name))
}

/// Read one message, or `None` when the other side is gone.
pub async fn read<T: for<'a> Deserialize<'a>>(
    from: &mut (impl AsyncBufRead + Unpin),
) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    loop {
        let read = from.fill_buf().await?;
        if read.is_empty() {
            return Ok(None);
        }
        let end = read.iter().position(|byte| *byte == b'\n');
        let taken = end.map_or(read.len(), |at| at + 1);
        line.extend_from_slice(&read[..taken]);
        from.consume(taken);
        if line.len() > LONGEST_LINE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the message is too long",
            ));
        }
        if end.is_some() {
            return Ok(Some(serde_json::from_slice(&line)?));
        }
    }
}

pub async fn write(to: &mut (impl AsyncWrite + Unpin), message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line).await?;
    to.flush().await
}

#[cfg(test)]
mod tests {
    use tokio::io::BufReader;

    use super::*;

    /// The wire format is a contract between two programs that update separately.
    #[tokio::test]
    async fn messages_keep_their_shape_over_the_socket() {
        let folder = tempfile::tempdir().unwrap();
        let listener = Listener::bind(folder.path()).await.unwrap();
        // A second app must not take over the first one's socket.
        assert!(Listener::bind(folder.path()).await.is_err());
        let app = tokio::spawn(async move {
            // Like the app, pass over whoever leaves without a word. On Windows the second
            // app, which only looked whether somebody answers, arrives here as well.
            let (hello, lines, mut write_half) = loop {
                let (read_half, write_half) = tokio::io::split(listener.accept().await.unwrap());
                let mut lines = BufReader::new(read_half);
                if let Some(hello) = read::<Hello>(&mut lines).await.unwrap() {
                    break (hello, lines, write_half);
                }
            };
            let raw = lines.lines().next_line().await.unwrap().unwrap();
            let reply = Reply {
                id: 7,
                text: "두\n줄".into(),
                failed: false,
            };
            write(&mut write_half, &reply).await.unwrap();
            (hello, raw)
        });
        let (read_half, mut write_half) = tokio::io::split(connect(folder.path()).await.unwrap());
        let hello = Hello {
            protocol: PROTOCOL,
            client: "test".into(),
            client_version: "1".into(),
            folder: None,
        };
        write(&mut write_half, &hello).await.unwrap();
        let request = Request::Query {
            database: "development/main".into(),
            sql: "SELECT 1".into(),
        };
        write(&mut write_half, &Message { id: 7, request })
            .await
            .unwrap();
        let mut lines = BufReader::new(read_half);
        let reply: Reply = read(&mut lines).await.unwrap().unwrap();
        assert_eq!(
            (reply.id, reply.text.as_str(), reply.failed),
            (7, "두\n줄", false)
        );
        let (received, raw) = app.await.unwrap();
        assert_eq!(received, hello);
        assert_eq!(
            raw,
            r#"{"id":7,"request":{"do":"query","database":"development/main","sql":"SELECT 1"}}"#
        );
        assert!(read::<Reply>(&mut lines).await.unwrap().is_none());

        // The socket of an app that crashed is replaced.
        drop(Listener::bind(folder.path()).await.unwrap());
        assert!(connect(folder.path()).await.is_err());
        assert!(Listener::bind(folder.path()).await.is_ok());
    }
}
