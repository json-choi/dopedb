//! Everything the screen and the AI tools can ask DopeDB to do.
//!
//! Both go through here, so the safety rules, the activity list and the caches cannot
//! be bypassed or forgotten by one of them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::browse::{self, PAGE, View};
use crate::catalog::{self, Outline, TableDetail, TableName};
use crate::connect::{Connections, Live};
use crate::error::{Error, ErrorKind, Result};
use crate::exec::{self, Limits, ResultSet};
use crate::model::{AiAccess, Database, DatabaseId, Project, ProjectId, Target};
use crate::paths::Paths;
use crate::safety::policy::{Confirm, HumanPlan, Mode, human};
use crate::safety::{Dialect, Effect, Statement, statements};
use crate::secrets::Secrets;
use crate::store::{NewActivity, Outcome, Store};
use crate::text;

/// Something changed that a screen may be showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Projects, databases or their settings.
    Library,
    /// The tables of a database.
    Catalog(DatabaseId),
    Activity,
    /// AI tools, the folders they may work in, or their requests.
    Ai,
}

#[derive(Clone)]
pub struct App {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    secrets: Secrets,
    connections: Connections,
    catalogs: Mutex<HashMap<DatabaseId, Arc<Catalog>>>,
    events: broadcast::Sender<Event>,
}

/// What is known about the inside of one database.
#[derive(Default)]
pub struct Catalog {
    pub outline: Outline,
    details: Mutex<HashMap<TableName, Arc<TableDetail>>>,
}

/// What to do with a database's password when saving it.
#[derive(Clone, PartialEq, Eq)]
pub enum Password {
    /// Leave the stored one as it is.
    Keep,
    Set(String),
    Forget,
}

/// SQL a person wants to run: checked, and not run yet.
#[derive(Debug, Clone)]
pub struct Draft {
    pub project: String,
    pub database: Database,
    pub statements: Vec<Statement>,
    pub plan: HumanPlan,
    sql: String,
    force_write: bool,
}

/// How a person agreed to a [`Draft`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Agreed {
    /// Nothing was asked.
    Unasked,
    Button,
    /// The name they typed.
    Typed(String),
}

impl Agreed {
    /// Whether this is enough for what the rules asked.
    pub(crate) fn settles(&self, confirm: Confirm, database: &Database) -> Result<()> {
        match (confirm, self) {
            (Confirm::None, _) | (Confirm::Button, Self::Button | Self::Typed(_)) => Ok(()),
            (Confirm::TypeName, Self::Typed(name)) if name.trim() == database.name => Ok(()),
            (Confirm::TypeName, _) => {
                let name = &database.name;
                Err(Error::refused(text!(
                    "확인을 위해 DB 이름 '{name}'을 그대로 입력하세요.",
                    "Type the database name '{name}' to confirm."
                )))
            }
            (Confirm::Button, Self::Unasked) => Err(Error::refused(text!(
                "먼저 확인해야 하는 SQL입니다.",
                "This SQL has to be confirmed first."
            ))),
        }
    }
}

/// Who runs something.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Who {
    /// An AI tool, or `None` for the person.
    pub(crate) client: Option<String>,
    pub(crate) folder: Option<String>,
}

impl App {
    pub async fn open(paths: &Paths) -> Result<Self> {
        let store = Store::open(&paths.store()).await?;
        Ok(Self::with(store, Secrets::open(paths)))
    }

    /// For tests: passwords stay in memory.
    pub fn with(store: Store, secrets: Secrets) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                connections: Connections::new(secrets.clone()),
                secrets,
                catalogs: Mutex::default(),
                events: broadcast::channel(256).0,
            }),
        }
    }

    pub(crate) fn secrets(&self) -> &Secrets {
        &self.inner.secrets
    }

    /// The app's own data. Changes to projects and databases go through the methods
    /// here, which also tell the screens.
    pub fn store(&self) -> &Store {
        &self.inner.store
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    pub(crate) fn announce(&self, event: Event) {
        // Nobody listening is fine.
        let _ = self.inner.events.send(event);
    }

    // ---- Projects and databases -------------------------------------------

    pub async fn add_project(&self, name: &str) -> Result<Project> {
        let project = self.store().add_project(name).await?;
        self.announce(Event::Library);
        Ok(project)
    }

    pub async fn rename_project(&self, id: ProjectId, name: &str) -> Result<()> {
        self.store().rename_project(id, name).await?;
        self.announce(Event::Library);
        Ok(())
    }

    /// Removes the project and forgets its databases. Nothing happens on any server.
    pub async fn remove_project(&self, id: ProjectId) -> Result<()> {
        let databases = self.store().databases().await?;
        self.store().remove_project(id).await?;
        let mut forgotten = Ok(());
        for database in databases
            .iter()
            .filter(|database| database.project_id == id)
        {
            // One password that cannot be removed must not keep the others.
            forgotten = forgotten.and(self.forget(database.id).await);
        }
        self.announce(Event::Library);
        forgotten
    }

    pub async fn save_database(&self, database: &Database, password: Password) -> Result<()> {
        database.target.validate()?;
        if password == Password::Keep {
            self.kept_password(database.id, &database.target).await?;
        } else {
            // The old password goes first. If anything fails after this, the person is
            // asked for one, and the old one never reaches a new server.
            self.inner.secrets.remove(database.id).await?;
        }
        self.store().save_database(database).await?;
        let stored = match password {
            Password::Set(password) => self.inner.secrets.set(database.id, password).await,
            Password::Keep | Password::Forget => Ok(()),
        };
        self.close(database.id);
        self.announce(Event::Library);
        stored
    }

    /// Store the password again after the database refused the old one.
    pub async fn set_password(&self, id: DatabaseId, password: String) -> Result<()> {
        self.inner.secrets.set(id, password).await?;
        self.close(id);
        Ok(())
    }

    pub async fn has_password(&self, id: DatabaseId) -> Result<bool> {
        Ok(self.inner.secrets.get(id).await?.is_some())
    }

    /// Forgets the database. Nothing happens on the server.
    pub async fn remove_database(&self, id: DatabaseId) -> Result<()> {
        self.store().remove_database(id).await?;
        let forgotten = self.forget(id).await;
        self.announce(Event::Library);
        forgotten
    }

    async fn forget(&self, id: DatabaseId) -> Result<()> {
        self.close(id);
        self.inner.secrets.remove(id).await
    }

    pub async fn set_writes_locked(&self, id: DatabaseId, locked: bool) -> Result<()> {
        self.store().set_writes_locked(id, locked).await?;
        self.announce(Event::Library);
        Ok(())
    }

    pub async fn set_ai_access(&self, id: DatabaseId, access: AiAccess) -> Result<()> {
        self.store().set_ai_access(id, access).await?;
        self.announce(Event::Library);
        Ok(())
    }

    /// The stored password, if `target` is still where it was typed for.
    async fn kept_password(&self, id: DatabaseId, target: &Target) -> Result<Option<String>> {
        let Some(password) = self.inner.secrets.get(id).await? else {
            return Ok(None);
        };
        if self.store().database(id).await?.target.same_login(target) {
            return Ok(Some(password));
        }
        Err(Error::invalid(text!(
            "주소나 사용자를 바꿨으니 비밀번호를 다시 입력하세요. 저장된 비밀번호는 원래 서버에만 보냅니다.",
            "The address or the user changed, so type the password again. The stored one is only sent to the server it was typed for."
        )))
    }

    /// Try a connection that may not be saved yet, and say what answered. With
    /// `Password::Keep`, the password stored for `id` is used.
    pub async fn check(
        &self,
        id: DatabaseId,
        target: &Target,
        password: &Password,
    ) -> Result<String> {
        let password = match password {
            Password::Keep => self.kept_password(id, target).await?,
            Password::Set(password) => Some(password.clone()),
            Password::Forget => None,
        };
        let live = Live::open(target, password.as_deref()).await?;
        live.close().await;
        Ok(live.version.clone())
    }

    /// Close the connection. The next use opens it again.
    pub fn close(&self, id: DatabaseId) {
        self.inner.connections.close(id);
        self.catalogs().remove(&id);
    }

    /// Close every connection before the app quits.
    pub async fn close_all(&self) {
        self.inner.connections.close_all().await;
    }

    pub async fn connect(&self, database: &Database) -> Result<Arc<Live>> {
        self.inner.connections.get(database).await
    }

    pub(crate) async fn project_name(&self, database: &Database) -> Result<String> {
        let projects = self.store().projects().await?;
        let project = projects
            .into_iter()
            .find(|project| project.id == database.project_id);
        Ok(project.map(|project| project.name).unwrap_or_default())
    }

    // ---- Tables -----------------------------------------------------------

    /// The tables of a database, if they were read before. Never asks the database.
    pub fn known_catalog(&self, id: DatabaseId) -> Option<Arc<Catalog>> {
        self.catalogs().get(&id).cloned()
    }

    fn catalogs(&self) -> std::sync::MutexGuard<'_, HashMap<DatabaseId, Arc<Catalog>>> {
        self.inner
            .catalogs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The tables of a database, read once and kept until something changes them.
    pub async fn catalog(&self, database: &Database, fresh: bool) -> Result<Arc<Catalog>> {
        if !fresh && let Some(known) = self.catalogs().get(&database.id) {
            return Ok(Arc::clone(known));
        }
        let live = self.connect(database).await?;
        let (outline, details) = catalog::outline(&live).await?;
        let details = details
            .into_iter()
            .filter_map(|detail| Some((detail.name.clone()?, Arc::new(detail))));
        let catalog = Arc::new(Catalog {
            outline,
            details: Mutex::new(details.collect()),
        });
        self.catalogs().insert(database.id, Arc::clone(&catalog));
        Ok(catalog)
    }

    pub async fn table(&self, database: &Database, table: &TableName) -> Result<Arc<TableDetail>> {
        let catalog = self.catalog(database, false).await?;
        let details = || {
            catalog
                .details
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        if let Some(known) = details().get(table) {
            return Ok(Arc::clone(known));
        }
        let live = self.connect(database).await?;
        let detail = Arc::new(catalog::detail(&live, table).await?);
        details().insert(table.clone(), Arc::clone(&detail));
        Ok(detail)
    }

    /// One page of a table. `truncated` means there are more.
    pub async fn page(
        &self,
        database: &Database,
        table: &TableName,
        view: &View,
        stop: &CancellationToken,
    ) -> Result<ResultSet> {
        const LIMITS: Limits = Limits {
            rows: PAGE,
            ..Limits::PERSON
        };
        let detail = self.table(database, table).await?;
        let dialect = Dialect::from(database.engine());
        let sql = browse::query(dialect, table, &detail, view, Some(PAGE + 1));
        let script = [Statement::own_query(sql)];
        let live = self.connect(database).await?;
        let outcome = exec::run(&live, &script, Mode::Read, LIMITS, stop).await;
        match outcome.error {
            Some(error) => Err(error),
            None => Ok(outcome.results.into_iter().next().unwrap_or_default()),
        }
    }

    // ---- Running a person's SQL --------------------------------------------

    /// Check SQL before it runs. `force_write` runs it as a write although nothing in
    /// it looks like one, after the database said that it is.
    pub async fn draft(&self, id: DatabaseId, sql: &str, force_write: bool) -> Result<Draft> {
        let database = self.store().database(id).await?;
        let statements = statements(sql, database.engine());
        let plan = human(&database, &statements, force_write)?;
        Ok(Draft {
            project: self.project_name(&database).await?,
            database,
            statements,
            plan,
            sql: sql.trim().to_owned(),
            force_write,
        })
    }

    /// Run a draft the person agreed to.
    pub async fn run(
        &self,
        draft: &Draft,
        agreed: &Agreed,
        stop: &CancellationToken,
    ) -> Result<exec::Outcome> {
        agreed.settles(draft.plan.confirm, &draft.database)?;
        // Somebody may have locked or moved the database while the question was open.
        let now = self
            .draft(draft.database.id, &draft.sql, draft.force_write)
            .await?;
        if now.database != draft.database {
            return Err(Error::refused(text!(
                "확인하는 동안 이 DB의 설정이 바뀌었습니다. 다시 실행하세요.",
                "The settings of this database changed in the meantime. Run it again."
            )));
        }
        let limits = Limits::PERSON;
        let who = Who::default();
        Ok(self
            .execute(
                &now.database,
                &now.statements,
                now.plan.mode,
                limits,
                stop,
                &who,
            )
            .await)
    }

    /// Run statements the rules allowed, and note it in the activity list.
    pub(crate) async fn execute(
        &self,
        database: &Database,
        statements: &[Statement],
        mode: Mode,
        limits: Limits,
        stop: &CancellationToken,
        who: &Who,
    ) -> exec::Outcome {
        let started = Instant::now();
        let outcome = match self.connect(database).await {
            Ok(live) => exec::run(&live, statements, mode, limits, stop).await,
            Err(error) => exec::Outcome {
                error: Some(error),
                ..Default::default()
            },
        };
        let rows = outcome
            .results
            .iter()
            .map(|result| result.affected.unwrap_or(result.rows.len() as u64));
        let sql = statements.iter().map(|statement| statement.sql.as_str());
        self.note(
            database,
            NewActivity {
                client: who.client.clone(),
                folder: who.folder.clone(),
                writes: mode == Mode::Write,
                outcome: outcome.error.as_ref().map_or(Outcome::Done, outcome_of),
                sql: sql.collect::<Vec<_>>().join(";\n"),
                rows: outcome.error.is_none().then(|| rows.sum()),
                duration: Some(started.elapsed()),
                message: outcome.error.as_ref().map(|error| error.text.clone()),
            },
        )
        .await;
        let changed_tables = mode == Mode::Write
            && statements.iter().any(|statement| {
                !matches!(
                    statement.effect(),
                    Effect::Read | Effect::Change { .. } | Effect::Session
                )
            });
        if changed_tables {
            self.catalogs().remove(&database.id);
            self.announce(Event::Catalog(database.id));
        }
        outcome
    }

    /// Losing an entry must not undo or hide what already ran.
    pub(crate) async fn note(&self, database: &Database, new: NewActivity) {
        let project = self.project_name(database).await.unwrap_or_default();
        if self
            .store()
            .add_activity(&project, database, &new)
            .await
            .is_ok()
        {
            self.announce(Event::Activity);
        }
    }

    /// How many rows each change would touch right now, where that can be told
    /// quickly.
    pub async fn count_matches(
        &self,
        database: &Database,
        statements: &[Statement],
    ) -> Vec<Option<u64>> {
        const LIMITS: Limits = Limits {
            time: Some(Duration::from_secs(5)),
            ..Limits::AI
        };
        let Ok(live) = self.connect(database).await else {
            return vec![None; statements.len()];
        };
        let mut counts = Vec::new();
        for statement in statements {
            let mut count = None;
            if let Some(sql) = &statement.analysis.count_sql {
                let script = [Statement::own_query(sql.clone())];
                let stop = CancellationToken::new();
                let outcome = exec::run(&live, &script, Mode::Read, LIMITS, &stop).await;
                count = outcome
                    .results
                    .first()
                    .and_then(|result| result.rows.first()?.first()?.text()?.parse().ok());
            }
            counts.push(count);
        }
        counts
    }

    /// Write everything one query returns to a CSV file, and say how many rows.
    pub async fn export(
        &self,
        id: DatabaseId,
        sql: &str,
        file: &Path,
        stop: &CancellationToken,
    ) -> Result<u64> {
        let draft = self.draft(id, sql, false).await?;
        let [statement] = &draft.statements[..] else {
            return Err(Error::invalid(text!(
                "CSV로 저장하려면 조회 문장을 하나만 선택하세요.",
                "Choose a single query to save as CSV."
            )));
        };
        if draft.plan.mode == Mode::Write || !statement.analysis.is_query {
            return Err(Error::invalid(text!(
                "조회 결과만 CSV로 저장할 수 있습니다.",
                "Only the result of a query can be saved as CSV."
            )));
        }
        let started = Instant::now();
        let live = self.connect(&draft.database).await?;
        let result = exec::export_csv(&live, statement, file, stop).await;
        let error = result.as_ref().err();
        self.note(
            &draft.database,
            NewActivity {
                client: None,
                folder: None,
                writes: false,
                outcome: error.map_or(Outcome::Done, outcome_of),
                sql: statement.sql.clone(),
                rows: result.as_ref().ok().copied(),
                duration: Some(started.elapsed()),
                message: error.map(|error| error.text.clone()),
            },
        )
        .await;
        result
    }

    /// The query behind a table view, for the editor and for exports.
    pub async fn view_query(
        &self,
        database: &Database,
        table: &TableName,
        view: &View,
        all: bool,
    ) -> Result<String> {
        let detail = self.table(database, table).await?;
        let dialect = Dialect::from(database.engine());
        Ok(browse::query(
            dialect,
            table,
            &detail,
            view,
            (!all).then_some(PAGE),
        ))
    }
}

pub(crate) fn outcome_of(error: &Error) -> Outcome {
    match error.kind {
        ErrorKind::Cancelled => Outcome::Cancelled,
        ErrorKind::OutcomeUnknown => Outcome::Unknown,
        ErrorKind::Refused | ErrorKind::Locked => Outcome::Refused,
        _ => Outcome::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use crate::model::{Environment, Server};

    #[tokio::test]
    async fn a_stored_password_never_goes_to_another_server_or_user() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("store")).await.unwrap();
        let app = App::with(store, Secrets::in_memory());
        let project = app.add_project("Shop").await.unwrap();
        let server = Server {
            // Nothing answers here, so a connection that is tried ends as `Connect`.
            host: "127.0.0.1".into(),
            port: 1,
            database: "shop".into(),
            username: "app".into(),
            ..Server::default()
        };
        let mut database = Database::new(
            project.id,
            Environment::Development,
            "orders",
            Target::Postgres(server.clone()),
        );
        let password = Password::Set("secret".into());
        app.save_database(&database, password).await.unwrap();
        database.name = "renamed".into();
        app.save_database(&database, Password::Keep).await.unwrap();
        let checked = app
            .check(database.id, &database.target, &Password::Keep)
            .await;
        assert_eq!(checked.unwrap_err().kind, ErrorKind::Connect);

        for moved in [
            Target::Postgres(Server {
                host: "localhost".into(),
                ..server.clone()
            }),
            Target::Postgres(Server {
                port: 2,
                ..server.clone()
            }),
            Target::Postgres(Server {
                username: "root".into(),
                ..server.clone()
            }),
            Target::Postgres(Server {
                ssh_alias: Some("bastion".into()),
                ..server.clone()
            }),
            Target::Mysql(server.clone()),
        ] {
            let checked = app.check(database.id, &moved, &Password::Keep).await;
            assert_eq!(checked.unwrap_err().kind, ErrorKind::Invalid);
            let changed = Database {
                target: moved,
                ..database.clone()
            };
            assert!(app.save_database(&changed, Password::Keep).await.is_err());
            let known = app.store().database(database.id).await.unwrap();
            assert_eq!(known, database);
        }
    }
}
