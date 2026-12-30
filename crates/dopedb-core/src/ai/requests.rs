//! SQL an AI wants to write with, which waits for a person.

use jiff::Timestamp;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Ai, Place, Session, State, render, told, who};
use crate::app::Agreed;
use crate::error::{Error, ErrorKind, Result};
use crate::exec::{self, Limits};
use crate::model::Database;
use crate::safety::policy::{Confirm, Mode, ai_write, human};
use crate::safety::{Statement, statements};

/// Answers kept for an AI that asks later.
const ANSWERS_KEPT: usize = 50;

/// Requests one folder may have waiting. More would only bury the person.
const MOST_WAITING: usize = 10;

#[derive(Debug, Clone)]
pub struct WriteRequest {
    /// Short enough for a person to compare with what the AI says.
    pub id: String,
    pub place: Place,
    pub project: String,
    pub database: Database,
    pub statements: Vec<Statement>,
    /// Why, in the AI's words.
    pub reason: Option<String>,
    /// How the person has to agree.
    pub confirm: Confirm,
    /// Rows each statement matched when it was asked, where that could be told.
    pub matches: Vec<Option<u64>>,
    pub since: Timestamp,
    pub state: RequestState,
    pub(super) session: u64,
    stop: CancellationToken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestState {
    Waiting,
    Running,
    /// What the AI was told.
    Answered {
        text: String,
        failed: bool,
    },
}

impl Ai {
    /// Requests that wait for the person or are running, oldest first.
    pub fn requests(&self) -> Vec<WriteRequest> {
        let open = |request: &&WriteRequest| {
            matches!(request.state, RequestState::Waiting | RequestState::Running)
        };
        self.state().requests.iter().filter(open).cloned().collect()
    }

    /// Ask the person, and wait a while for what comes of it.
    pub(super) async fn execute(
        &self,
        session: &Session,
        address: &str,
        sql: &str,
        reason: Option<String>,
        stop: &CancellationToken,
    ) -> Result<String> {
        let place = &session.place;
        let access = self.access(place, stop).await?;
        let database = access.find(address)?.clone();
        let script = statements(sql, database.engine());
        if let Err(refused) = ai_write(&database, &script) {
            self.note_refusal(&database, sql, &who(place), &refused)
                .await;
            return Err(refused);
        }
        let matches = self.app.count_matches(&database, &script).await;
        let id = {
            let mut state = self.state();
            let waiting = state.requests.iter().filter(|request| {
                request.place == *place && request.state == RequestState::Waiting
            });
            if waiting.count() >= MOST_WAITING {
                return Err(told(format!(
                    "{MOST_WAITING} requests from this folder already wait for the person, so DopeDB did not take this one. Wait until they answered some of them."
                )));
            }
            let id = Uuid::new_v4().simple().to_string()[..6].to_owned();
            state.requests.push(WriteRequest {
                id: id.clone(),
                place: place.clone(),
                project: access.project.name.clone(),
                confirm: human(&database, &script, false)?
                    .confirm
                    .max(Confirm::Button),
                database,
                statements: script,
                reason: reason
                    .map(|reason| reason.trim().to_owned())
                    .filter(|reason| !reason.is_empty()),
                matches,
                since: Timestamp::now(),
                state: RequestState::Waiting,
                session: session.id,
                stop: CancellationToken::new(),
            });
            id
        };
        self.announce();
        let answer = self.answer(&id, stop).await;
        // The AI took it back. When it only closed, the request stays: the person may be
        // reading it right now.
        if answer.is_err() && self.sessions().iter().any(|known| known.id == session.id) {
            self.state()
                .requests
                .retain(|request| request.id != id || request.state != RequestState::Waiting);
            self.announce();
        }
        answer
    }

    /// What became of a request this folder made.
    pub(super) async fn status(
        &self,
        session: &Session,
        id: &str,
        stop: &CancellationToken,
    ) -> Result<String> {
        let known = self
            .state()
            .requests
            .iter()
            .any(|request| request.id == id && request.place == session.place);
        if !known {
            return Err(told(format!(
                "There is no request {id} from this folder. It may have been answered long ago, or DopeDB was restarted. Check the data before sending it again."
            )));
        }
        self.answer(id, stop).await
    }

    async fn answer(&self, id: &str, stop: &CancellationToken) -> Result<String> {
        let answered = |state: &State| {
            state
                .requests
                .iter()
                .find(|request| request.id == id)
                .and_then(|request| match &request.state {
                    RequestState::Answered { text, failed } => Some((text.clone(), *failed)),
                    _ => None,
                })
        };
        match self.wait_for(stop, answered).await? {
            Some((text, false)) => Ok(text),
            Some((text, true)) => Err(told(text)),
            None => Ok(format!(
                "Request {id} is waiting for the person to approve it in the DopeDB window. Nothing has run yet, unless they just approved it. Call check_request with this id to wait for the answer; do not send the SQL again."
            )),
        }
    }

    /// Run a request the person agreed to. The AI gets the result too.
    pub async fn approve(&self, id: &str, agreed: &Agreed) -> Result<exec::Outcome> {
        let request = self
            .update(id, |request| {
                (request.state == RequestState::Waiting).then(|| request.clone())
            })
            .ok_or_else(gone)?;
        agreed.settles(request.confirm, &request.database)?;
        // The database may have been changed since the AI asked.
        let database = self.app.store().database(request.database.id).await?;
        if database != request.database {
            let text = "The settings of this database changed after the request was made, so DopeDB cancelled it. Call list_databases and send it again if it is still allowed.";
            self.finish(id, text.to_owned(), true);
            return Err(Error::refused(crate::text!(
                "요청을 받은 뒤 이 DB의 설정이 바뀌어 요청을 취소했습니다.",
                "The settings of this database changed after the AI asked, so the request was cancelled."
            )));
        }
        ai_write(&database, &request.statements)?;
        // Only one click may start it.
        self.update(id, |request| {
            (request.state == RequestState::Waiting).then(|| request.state = RequestState::Running)
        })
        .ok_or_else(gone)?;
        self.announce();
        let limits = Limits::PERSON;
        let outcome = self
            .app
            .execute(
                &database,
                &request.statements,
                Mode::Write,
                limits,
                &request.stop,
                &who(&request.place),
            )
            .await;
        match &outcome.error {
            Some(error) => {
                let nothing = match error.kind {
                    ErrorKind::OutcomeUnknown | ErrorKind::PartlyDone => "",
                    _ => "\nNothing was changed.",
                };
                self.finish(id, format!("{}{nothing}", render::error(error)), true);
            }
            None => {
                let shown: Vec<_> = outcome.results.iter().map(short).collect();
                self.finish(
                    id,
                    format!(
                        "The person approved it.\n{}",
                        render::results(&shown, Limits::AI)
                    ),
                    false,
                );
            }
        }
        Ok(outcome)
    }

    /// Say no, with a word for the AI if the person likes.
    pub async fn decline(&self, id: &str, note: &str) -> Result<()> {
        let request = self
            .update(id, |request| {
                (request.state == RequestState::Waiting).then(|| request.clone())
            })
            .ok_or_else(gone)?;
        let note = note.trim();
        let text = if note.is_empty() {
            "The person declined this request. Nothing was changed. Ask them what they would rather do.".to_owned()
        } else {
            format!("The person declined this request. Nothing was changed. They said: {note}")
        };
        self.finish(id, text.clone(), true);
        let sql: Vec<_> = request
            .statements
            .iter()
            .map(|statement| statement.sql.as_str())
            .collect();
        self.note_refusal(
            &request.database,
            &sql.join(";\n"),
            &who(&request.place),
            &told(text),
        )
        .await;
        Ok(())
    }

    /// Stop a request that is running. What it leaves behind, if anything, is in the
    /// answer.
    pub fn stop(&self, id: &str) {
        self.update(id, |request| {
            request.stop.cancel();
            Some(())
        });
    }

    fn update<T>(
        &self,
        id: &str,
        change: impl FnOnce(&mut WriteRequest) -> Option<T>,
    ) -> Option<T> {
        self.state()
            .requests
            .iter_mut()
            .find(|request| request.id == id)
            .and_then(change)
    }

    fn finish(&self, id: &str, text: String, failed: bool) {
        self.update(id, |request| {
            request.state = RequestState::Answered { text, failed };
            Some(())
        });
        {
            let requests = &mut self.state().requests;
            let is_answered =
                |request: &WriteRequest| matches!(request.state, RequestState::Answered { .. });
            let mut extra = requests
                .iter()
                .filter(|request| is_answered(request))
                .count()
                .saturating_sub(ANSWERS_KEPT);
            requests.retain(|request| {
                let drop = extra > 0 && is_answered(request);
                extra -= usize::from(drop);
                !drop
            });
        }
        self.announce();
    }
}

/// A write returns all its rows; an AI reads the first of them.
fn short(result: &exec::ResultSet) -> exec::ResultSet {
    let mut result = result.clone();
    if result.rows.len() > Limits::AI.rows {
        result.rows.truncate(Limits::AI.rows);
        result.truncated = true;
    }
    result
}

fn gone() -> Error {
    Error::not_found(crate::text!(
        "이미 처리됐거나 취소된 요청입니다.",
        "This request was already answered or withdrawn."
    ))
}
