//! The AI tools on this computer, and what each of them may do.
//!
//! An AI tool starts `dopedb mcp`, which connects to the running app. The app knows
//! it by its name and the folder it works in, and a person decides which project and
//! environments that folder may use. The tool then sees names and results, never an
//! address, a user name or a password. Whatever changes data waits for a person.

mod place;
mod render;
mod requests;
mod serve;
pub mod tools;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::app::{App, Event, Who, outcome_of};
use crate::error::{Error, ErrorKind, Result};
use crate::exec::Limits;
use crate::model::{AiAccess, Database, Environment, Project, ProjectId};
use crate::safety::policy::{Mode, ai_read};
use crate::safety::statements;
use crate::store::{AiLink, NewActivity};
use crate::text::Text;

pub use place::Place;
pub use requests::{RequestState, WriteRequest};

/// How long a call waits for a person before it tells the AI to ask again. Some AI
/// tools give up on a call after a minute.
const PATIENCE: Duration = Duration::from_secs(45);

#[derive(Clone)]
pub struct Ai {
    app: App,
    state: Arc<Mutex<State>>,
    /// Wakes the calls that wait for a person.
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct State {
    last_id: u64,
    sessions: Vec<Session>,
    asks: Vec<Ask>,
    /// Answers that hold until the app closes. `None` means declined.
    answers: HashMap<Place, Option<Reach>>,
    requests: Vec<WriteRequest>,
}

/// One running AI tool.
#[derive(Debug, Clone)]
pub struct Session {
    pub id: u64,
    pub place: Place,
    pub client_version: String,
    pub since: Timestamp,
    /// Calls it is waiting for right now.
    pub running: usize,
    stop: CancellationToken,
}

/// What a folder may use: one project, and some of its environments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    pub project_id: ProjectId,
    pub environments: Vec<Environment>,
}

/// An AI tool works in a folder nobody decided about yet.
#[derive(Debug, Clone)]
pub struct Ask {
    pub id: u64,
    pub place: Place,
    pub since: Timestamp,
}

/// A folder somebody decided about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub place: Place,
    /// `None` means declined.
    pub reach: Option<Reach>,
    /// Holds after the app closes.
    pub always: bool,
}

/// What one call may use.
struct Access {
    project: Project,
    databases: Vec<Database>,
}

impl Ai {
    pub fn new(app: App) -> Self {
        Self {
            app,
            state: Arc::default(),
            changed: watch::Sender::new(()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn announce(&self) {
        self.changed.send_replace(());
        self.app.announce(Event::Ai);
    }

    /// Wait until `found` returns something, or until nobody has the patience.
    async fn wait_for<T>(
        &self,
        stop: &CancellationToken,
        found: impl Fn(&State) -> Option<T>,
    ) -> Result<Option<T>> {
        let mut changed = self.changed.subscribe();
        let patience = tokio::time::sleep(PATIENCE);
        tokio::pin!(patience);
        loop {
            if let Some(found) = found(&self.state()) {
                return Ok(Some(found));
            }
            tokio::select! {
                _ = changed.changed() => {}
                () = &mut patience => return Ok(None),
                () = stop.cancelled() => return Err(Error::cancelled()),
            }
        }
    }

    // ---- What the screen shows and decides ---------------------------------

    pub fn sessions(&self) -> Vec<Session> {
        self.state().sessions.clone()
    }

    /// Folders that wait for a decision, oldest first.
    pub fn asks(&self) -> Vec<Ask> {
        self.state().asks.clone()
    }

    /// Every folder somebody decided about.
    pub async fn decisions(&self) -> Result<Vec<Decision>> {
        let links = self.app.store().ai_links().await?;
        let mut decisions: Vec<Decision> = links
            .into_iter()
            .map(|link| Decision {
                place: Place {
                    client: link.client,
                    folder: link.folder,
                },
                reach: Some(Reach {
                    project_id: link.project_id,
                    environments: link.environments,
                }),
                always: true,
            })
            .collect();
        decisions.extend(self.state().answers.iter().map(|(place, reach)| Decision {
            place: place.clone(),
            reach: reach.clone(),
            always: false,
        }));
        decisions.sort_by(|a, b| {
            (&a.place.folder, &a.place.client).cmp(&(&b.place.folder, &b.place.client))
        });
        Ok(decisions)
    }

    /// Let an AI tool use one project from this folder.
    pub async fn allow(&self, place: &Place, reach: Reach, always: bool) -> Result<()> {
        self.app
            .store()
            .remove_ai_link(&place.client, &place.folder)
            .await?;
        // Without a folder there is nothing to recognize it by next time.
        let always = always && !place.folder.is_empty();
        if always {
            let link = AiLink {
                client: place.client.clone(),
                folder: place.folder.clone(),
                project_id: reach.project_id,
                environments: reach.environments.clone(),
            };
            self.app.store().save_ai_link(&link).await?;
        }
        {
            let mut state = self.state();
            state.answers.remove(place);
            if !always {
                state.answers.insert(place.clone(), Some(reach));
            }
            state.asks.retain(|ask| ask.place != *place);
        }
        self.announce();
        Ok(())
    }

    /// Keep an AI tool out of this folder's databases until the app closes or somebody
    /// changes their mind.
    pub async fn decline_place(&self, place: &Place) -> Result<()> {
        self.app
            .store()
            .remove_ai_link(&place.client, &place.folder)
            .await?;
        {
            let mut state = self.state();
            state.answers.insert(place.clone(), None);
            state.asks.retain(|ask| ask.place != *place);
        }
        self.announce();
        Ok(())
    }

    /// Forget the decision. The next call from there asks again.
    pub async fn forget(&self, place: &Place) -> Result<()> {
        self.app
            .store()
            .remove_ai_link(&place.client, &place.folder)
            .await?;
        self.state().answers.remove(place);
        self.announce();
        Ok(())
    }

    /// Stop what an AI tool is running, take back what it asked for, and close its
    /// connection. It may connect again.
    pub fn disconnect(&self, session: u64) {
        {
            let mut state = self.state();
            for known in state.sessions.iter().filter(|known| known.id == session) {
                known.stop.cancel();
            }
            state.requests.retain(|request| {
                request.session != session || request.state != RequestState::Waiting
            });
        }
        self.announce();
    }

    // ---- What an AI tool may use -------------------------------------------

    /// The decision that covers `place`: its own, or that of the nearest folder above.
    async fn reach(&self, place: &Place) -> Result<Option<Option<Reach>>> {
        let covers = |other: &Place| other.covers(place).then_some(other.folder.len());
        let decisions = self.decisions().await?;
        Ok(decisions
            .into_iter()
            .filter_map(|decision| Some((covers(&decision.place)?, decision.reach)))
            .max_by_key(|(length, _)| *length)
            .map(|(_, reach)| reach))
    }

    /// Which databases this AI tool may use, asking a person when nobody has said.
    async fn access(&self, place: &Place, stop: &CancellationToken) -> Result<Access> {
        if self.reach(place).await?.is_none() {
            let asked = {
                let mut state = self.state();
                let new = !state.asks.iter().any(|ask| ask.place == *place);
                if new {
                    let id = state.new_id();
                    state.asks.push(Ask {
                        id,
                        place: place.clone(),
                        since: Timestamp::now(),
                    });
                }
                new
            };
            if asked {
                self.announce();
            }
            let answered =
                |state: &State| (!state.asks.iter().any(|ask| ask.place == *place)).then_some(());
            if self.wait_for(stop, answered).await?.is_none() {
                return Err(told(
                    "DopeDB is asking the person which project this folder may use. Ask them to answer in the DopeDB window, then call this tool again.",
                ));
            }
        }
        let Some(Some(reach)) = self.reach(place).await? else {
            return Err(told(
                "The person declined access to databases from this folder. They can change that on the AI page of DopeDB.",
            ));
        };
        let projects = self.app.store().projects().await?;
        let project = projects
            .into_iter()
            .find(|project| project.id == reach.project_id)
            .ok_or_else(|| told("The project of this folder was removed from DopeDB. Ask the person to choose another on the AI page."))?;
        let databases = self.app.store().databases().await?;
        Ok(Access {
            databases: databases
                .into_iter()
                .filter(|database| {
                    database.project_id == project.id
                        && reach.environments.contains(&database.environment)
                        && database.ai_access != AiAccess::None
                })
                .collect(),
            project,
        })
    }

    /// Run a query for an AI tool.
    async fn query(
        &self,
        place: &Place,
        address: &str,
        sql: &str,
        stop: &CancellationToken,
    ) -> Result<String> {
        let access = self.access(place, stop).await?;
        let database = access.find(address)?;
        let script = statements(sql, database.engine());
        let who = who(place);
        if let Err(refused) = ai_read(database, &script) {
            self.note_refusal(database, sql, &who, &refused).await;
            return Err(refused);
        }
        let outcome = self
            .app
            .execute(database, &script, Mode::Read, Limits::AI, stop, &who)
            .await;
        match outcome.error {
            // There is no approval that turns a read into a write behind its back.
            Some(error) if error.kind == ErrorKind::NeedsWrite => Err(told(
                "This statement writes, although it looks like a read, and the read-only transaction refused it. Ask the person to run it in DopeDB.",
            )),
            Some(error) => Err(error),
            None => Ok(render::results(&outcome.results, Limits::AI)),
        }
    }

    async fn note_refusal(&self, database: &Database, sql: &str, who: &Who, error: &Error) {
        let note = NewActivity {
            client: who.client.clone(),
            folder: who.folder.clone(),
            writes: false,
            outcome: outcome_of(error),
            sql: sql.to_owned(),
            rows: None,
            duration: None,
            message: Some(error.text.clone()),
        };
        self.app.note(database, note).await;
    }

    async fn schema(
        &self,
        place: &Place,
        address: &str,
        table: Option<&str>,
        stop: &CancellationToken,
    ) -> Result<String> {
        let access = self.access(place, stop).await?;
        let database = access.find(address)?;
        let mut catalog = self.app.catalog(database, false).await?;
        let Some(name) = table.map(str::trim).filter(|name| !name.is_empty()) else {
            return Ok(render::outline(address, &catalog.outline));
        };
        if catalog.outline.find(name).is_none() {
            // It may be newer than what is remembered.
            catalog = self.app.catalog(database, true).await?;
        }
        let table = catalog.outline.find(name).ok_or_else(|| {
            told(format!(
                "There is no table {name} in {address}. Call this tool without a table to list them."
            ))
        })?;
        let detail = self.app.table(database, &table.name).await?;
        Ok(render::detail(&detail))
    }
}

impl State {
    fn new_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }
}

impl Access {
    /// The database an AI calls `environment/name`. The name alone is enough when only
    /// one database has it.
    fn find(&self, address: &str) -> Result<&Database> {
        let address = address.trim();
        let found = match address.split_once('/') {
            Some((environment, name)) if Environment::parse(environment).is_some() => {
                let environment = Environment::parse(environment);
                self.databases.iter().find(|database| {
                    Some(database.environment) == environment
                        && database.name.eq_ignore_ascii_case(name.trim())
                })
            }
            _ => {
                let mut same = self
                    .databases
                    .iter()
                    .filter(|database| database.name.eq_ignore_ascii_case(address));
                same.next().filter(|_| same.next().is_none())
            }
        };
        found.ok_or_else(|| {
            told(format!(
                "There is no database {address} for this folder.\n{}",
                render::databases(&self.project, &self.databases)
            ))
        })
    }
}

fn who(place: &Place) -> Who {
    Who {
        client: Some(place.client.clone()),
        folder: Some(place.folder.clone()),
    }
}

/// Something only an AI reads, so there is no Korean.
fn told(text: impl Into<String>) -> Error {
    Error::refused(Text::same(text))
}
