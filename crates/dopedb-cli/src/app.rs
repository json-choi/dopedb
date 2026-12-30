//! The connection to the running DopeDB app.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use dopedb_ipc::{Hello, Message, PROTOCOL, Reply, Request, Stream};
use tokio::io::{BufReader, WriteHalf};
use tokio::sync::oneshot;

const NOT_RUNNING: &str =
    "The DopeDB app is not running. Ask the user to open DopeDB, then try again.";
const LOST: &str = "DopeDB closed before it answered. If this was a write, check the data before you send it again.";

/// What the app said, or why it said nothing.
pub type Answer = Result<String, String>;

/// Connects when the first call needs it, and again after the app was restarted.
#[derive(Default)]
pub struct App {
    connection: tokio::sync::Mutex<Option<Arc<Connection>>>,
}

struct Connection {
    writer: tokio::sync::Mutex<WriteHalf<Stream>>,
    waiting: Arc<Mutex<Waiting>>,
}

#[derive(Default)]
struct Waiting {
    last_id: u64,
    closed: bool,
    calls: HashMap<u64, oneshot::Sender<Reply>>,
}

impl App {
    /// Send one request and wait for its answer. Dropping the future tells the app that
    /// nobody waits any more.
    pub async fn ask(&self, client: (&str, &str), request: Request) -> Answer {
        let connection = self.connection(client).await?;
        let (id, answer) = {
            let mut waiting = connection.waiting();
            waiting.last_id += 1;
            let (sender, answer) = oneshot::channel();
            let id = waiting.last_id;
            waiting.calls.insert(id, sender);
            (id, answer)
        };
        let mut call = Call {
            connection: Arc::clone(&connection),
            id,
            answered: false,
        };
        connection
            .send(id, request)
            .await
            .map_err(|_| LOST.to_owned())?;
        let reply = answer.await;
        call.answered = true;
        match reply {
            Ok(Reply {
                text,
                failed: false,
                ..
            }) => Ok(text),
            Ok(Reply { text, .. }) => Err(text),
            Err(_) => Err(LOST.to_owned()),
        }
    }

    async fn connection(&self, client: (&str, &str)) -> Result<Arc<Connection>, String> {
        let mut known = self.connection.lock().await;
        if let Some(connection) = known.as_ref().filter(|known| !known.waiting().closed) {
            return Ok(Arc::clone(connection));
        }
        let connection = Arc::new(Connection::open(client).await?);
        *known = Some(Arc::clone(&connection));
        Ok(connection)
    }
}

impl Connection {
    async fn open((client, client_version): (&str, &str)) -> Result<Self, String> {
        let not_running = |_: io::Error| NOT_RUNNING.to_owned();
        let folder: PathBuf = dopedb_ipc::data_dir().ok_or(NOT_RUNNING)?;
        let stream = dopedb_ipc::connect(&folder).await.map_err(not_running)?;
        let (read_half, mut writer) = tokio::io::split(stream);
        let mut lines = BufReader::new(read_half);
        let hello = Hello {
            protocol: PROTOCOL,
            client: client.to_owned(),
            client_version: client_version.to_owned(),
            folder: std::env::current_dir().ok(),
        };
        dopedb_ipc::write(&mut writer, &hello)
            .await
            .map_err(not_running)?;
        let welcome: Option<Reply> = dopedb_ipc::read(&mut lines).await.map_err(not_running)?;
        match welcome {
            Some(Reply { failed: false, .. }) => {}
            Some(Reply { text, .. }) => return Err(text),
            None => return Err(NOT_RUNNING.to_owned()),
        }
        let waiting: Arc<Mutex<Waiting>> = Arc::default();
        let calls = Arc::clone(&waiting);
        tokio::spawn(async move {
            while let Ok(Some(reply)) = dopedb_ipc::read::<Reply>(&mut lines).await {
                let call = lock(&calls).calls.remove(&reply.id);
                if let Some(call) = call {
                    let _ = call.send(reply);
                }
            }
            let mut waiting = lock(&calls);
            waiting.closed = true;
            // Dropping the senders wakes everybody who still waits.
            waiting.calls.clear();
        });
        Ok(Self {
            writer: tokio::sync::Mutex::new(writer),
            waiting,
        })
    }

    fn waiting(&self) -> std::sync::MutexGuard<'_, Waiting> {
        lock(&self.waiting)
    }

    async fn send(&self, id: u64, request: Request) -> io::Result<()> {
        dopedb_ipc::write(&mut *self.writer.lock().await, &Message { id, request }).await
    }
}

fn lock(waiting: &Mutex<Waiting>) -> std::sync::MutexGuard<'_, Waiting> {
    waiting.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A call that somebody waits for.
struct Call {
    connection: Arc<Connection>,
    id: u64,
    answered: bool,
}

impl Drop for Call {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        let (connection, id) = (Arc::clone(&self.connection), self.id);
        connection.waiting().calls.remove(&id);
        tokio::spawn(async move {
            let _ = connection.send(0, Request::Cancel { id }).await;
        });
    }
}
