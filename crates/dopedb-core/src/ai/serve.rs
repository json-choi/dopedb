//! Answers the AI tools that connect to the app.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dopedb_ipc::{Hello, Listener, Message, PROTOCOL, Reply, Request, Stream};
use jiff::Timestamp;
use tokio::io::{AsyncWrite, BufReader};
use tokio_util::sync::CancellationToken;

use super::{Ai, Place, Session, render};
use crate::error::{Error, Result};
use crate::text;

/// AI tools connected at the same time. Far more than anybody runs.
const MOST_SESSIONS: usize = 64;

impl Ai {
    /// Open the socket. Fails while another DopeDB of the same user is running.
    pub async fn listen(&self, folder: &Path) -> Result<Listener> {
        Listener::bind(folder).await.map_err(|error| {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                Error::local(text!(
                    "DopeDB가 이미 실행 중입니다. 그 창에서 AI 요청을 받습니다.",
                    "DopeDB is already running. That window answers the AI tools."
                ))
            } else {
                Error::local(text!(
                    "AI 도구의 연결을 받을 수 없습니다: {error}",
                    "AI tools cannot connect: {error}"
                ))
            }
        })
    }

    /// Answer every AI tool until the app closes.
    pub async fn serve(&self, listener: Listener) {
        loop {
            match listener.accept().await {
                Ok(stream) => {
                    let ai = self.clone();
                    tokio::spawn(async move { ai.talk(stream).await });
                }
                // Out of file handles, for example. Try again when some are free.
                Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    }

    async fn talk(&self, stream: Stream) {
        let (read_half, write_half) = tokio::io::split(stream);
        let mut lines = BufReader::new(read_half);
        let writer = Arc::new(tokio::sync::Mutex::new(write_half));
        let hello = tokio::time::timeout(Duration::from_secs(10), dopedb_ipc::read(&mut lines));
        let Ok(Ok(Some(hello))) = hello.await else {
            return;
        };
        let hello: Hello = hello;
        let welcome = if hello.protocol == PROTOCOL {
            self.join(&hello)
        } else {
            Err(
                "The DopeDB app and its command line have different versions. Ask the user to restart DopeDB, and restart this AI tool.",
            )
        };
        let session = match welcome {
            Ok(session) => {
                reply(&writer, 0, Ok(String::new())).await;
                session
            }
            Err(text) => {
                reply(&writer, 0, Err(text.to_owned())).await;
                return;
            }
        };
        let mut calls: HashMap<u64, CancellationToken> = HashMap::new();
        loop {
            let message: Message = tokio::select! {
                () = session.stop.cancelled() => break,
                message = dopedb_ipc::read(&mut lines) => match message {
                    Ok(Some(message)) => message,
                    Ok(None) | Err(_) => break,
                },
            };
            calls.retain(|_, stop| !stop.is_cancelled());
            if let Request::Cancel { id } = message.request {
                if let Some(stop) = calls.remove(&id) {
                    stop.cancel();
                }
                continue;
            }
            let stop = session.stop.child_token();
            calls.insert(message.id, stop.clone());
            let (ai, session, writer) = (self.clone(), session.clone(), Arc::clone(&writer));
            tokio::spawn(async move {
                ai.count(session.id, 1);
                let answer = ai.call(&session, message.request, &stop).await;
                ai.count(session.id, -1);
                let answer = answer.map_err(|error| render::error(&error));
                reply(&writer, message.id, answer).await;
                stop.cancel();
            });
        }
        // Leave first, then stop: a write request outlives an AI tool that only closed.
        self.leave(session.id);
        session.stop.cancel();
    }

    async fn call(
        &self,
        session: &Session,
        request: Request,
        stop: &CancellationToken,
    ) -> Result<String> {
        let place = &session.place;
        match request {
            Request::Databases => {
                let access = self.access(place, stop).await?;
                Ok(render::databases(&access.project, &access.databases))
            }
            Request::Schema { database, table } => {
                self.schema(place, &database, table.as_deref(), stop).await
            }
            Request::Query { database, sql } => self.query(place, &database, &sql, stop).await,
            Request::Execute {
                database,
                sql,
                reason,
            } => self.execute(session, &database, &sql, reason, stop).await,
            Request::Status { request } => self.status(session, &request, stop).await,
            // Handled where the calls are known.
            Request::Cancel { .. } => Ok(String::new()),
        }
    }

    fn join(&self, hello: &Hello) -> std::result::Result<Session, &'static str> {
        let session = {
            let mut state = self.state();
            if state.sessions.len() >= MOST_SESSIONS {
                return Err("Too many AI tools are connected to DopeDB. Close some of them.");
            }
            let session = Session {
                id: state.new_id(),
                place: Place::new(&hello.client, hello.folder.as_deref()),
                client_version: hello.client_version.chars().take(40).collect(),
                since: Timestamp::now(),
                running: 0,
                stop: CancellationToken::new(),
            };
            state.sessions.push(session.clone());
            session
        };
        self.announce();
        Ok(session)
    }

    fn leave(&self, id: u64) {
        {
            let mut state = self.state();
            state.sessions.retain(|session| session.id != id);
            // Nobody waits for these answers any more.
            let state = &mut *state;
            let sessions = &state.sessions;
            state
                .asks
                .retain(|ask| sessions.iter().any(|session| session.place == ask.place));
        }
        self.announce();
    }

    fn count(&self, id: u64, change: isize) {
        for session in &mut self.state().sessions {
            if session.id == id {
                session.running = session.running.saturating_add_signed(change);
            }
        }
        self.app.announce(crate::app::Event::Ai);
    }
}

async fn reply(
    writer: &tokio::sync::Mutex<impl AsyncWrite + Unpin>,
    id: u64,
    answer: std::result::Result<String, String>,
) {
    let failed = answer.is_err();
    let text = answer.unwrap_or_else(|text| text);
    // A tool that is gone does not need the answer.
    let _ = dopedb_ipc::write(&mut *writer.lock().await, &Reply { id, text, failed }).await;
}
