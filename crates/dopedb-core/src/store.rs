//! The app's own data: projects, databases, AI folder links, open SQL tabs,
//! activity and settings, in one SQLite file on this computer.
//!
//! No password is ever stored here. The activity list copies project, environment
//! and database names, so it still reads correctly after one of them is renamed or
//! removed.

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use jiff::Timestamp;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteRow,
};
use sqlx::{Row, Sqlite, Transaction};
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::model::{AiAccess, Database, DatabaseId, Environment, Project, ProjectId, clean_name};
use crate::text;
use crate::text::Text;

/// Each entry moves the file one version forward. Append only.
const MIGRATIONS: &[&str] = &["
CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL COLLATE NOCASE UNIQUE,
    position INTEGER NOT NULL
) STRICT;

CREATE TABLE databases (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    environment TEXT NOT NULL
        CHECK (environment IN ('development', 'test', 'staging', 'production')),
    name TEXT NOT NULL COLLATE NOCASE,
    target TEXT NOT NULL,
    writes_locked INTEGER NOT NULL,
    ai_access TEXT NOT NULL CHECK (ai_access IN ('none', 'read', 'read_and_request_writes')),
    position INTEGER NOT NULL,
    UNIQUE (project_id, environment, name)
) STRICT;

CREATE TABLE ai_links (
    client TEXT NOT NULL,
    folder TEXT NOT NULL,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    environments TEXT NOT NULL,
    PRIMARY KEY (client, folder)
) STRICT;

CREATE TABLE sql_tabs (
    id TEXT PRIMARY KEY,
    database_id TEXT NOT NULL REFERENCES databases (id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    sql TEXT NOT NULL,
    position INTEGER NOT NULL
) STRICT;

CREATE TABLE activity (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    client TEXT,
    folder TEXT,
    project_id TEXT NOT NULL,
    project TEXT NOT NULL,
    environment TEXT NOT NULL,
    database_id TEXT NOT NULL,
    database TEXT NOT NULL,
    writes INTEGER NOT NULL,
    outcome TEXT NOT NULL,
    sql TEXT NOT NULL,
    rows INTEGER,
    duration_ms INTEGER,
    message_ko TEXT,
    message_en TEXT
) STRICT;
CREATE INDEX activity_database ON activity (database_id, id);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;
"];

/// Older activity is dropped, so the file cannot grow without limit.
const ACTIVITY_LIMIT: i64 = 20_000;

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

/// A folder on this computer that one AI tool may work from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiLink {
    /// The tool's own name, such as `claude-code`.
    pub client: String,
    pub folder: String,
    pub project_id: ProjectId,
    pub environments: Vec<Environment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlTab {
    pub id: Uuid,
    pub database_id: DatabaseId,
    pub title: String,
    pub sql: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
    /// A person declined it, or a rule refused it.
    Refused,
    Cancelled,
    /// A write was sent and its result never came back.
    Unknown,
}

impl Outcome {
    const ALL: [Self; 5] = [
        Self::Done,
        Self::Failed,
        Self::Refused,
        Self::Cancelled,
        Self::Unknown,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Refused => "refused",
            Self::Cancelled => "cancelled",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub id: i64,
    pub at: Timestamp,
    /// The AI tool that ran it, or `None` for the person at this computer.
    pub client: Option<String>,
    pub folder: Option<String>,
    pub project: String,
    pub environment: Environment,
    pub database_id: DatabaseId,
    pub database: String,
    pub writes: bool,
    pub outcome: Outcome,
    pub sql: String,
    pub rows: Option<u64>,
    pub duration: Option<Duration>,
    pub message: Option<Text>,
}

/// What just happened, before it has a place in the list.
#[derive(Debug, Clone)]
pub struct NewActivity {
    pub client: Option<String>,
    pub folder: Option<String>,
    pub writes: bool,
    pub outcome: Outcome,
    pub sql: String,
    pub rows: Option<u64>,
    pub duration: Option<Duration>,
    pub message: Option<Text>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActivityFilter {
    pub database: Option<DatabaseId>,
    /// `Some(true)` keeps only AI tools, `Some(false)` only the person.
    pub by_ai: Option<bool>,
}

impl Store {
    pub async fn open(path: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .map_err(store_error)?;
        let store = Self { pool };
        store.migrate().await?;
        Ok(store)
    }

    async fn migrate(&self) -> Result<()> {
        let mut transaction = self.begin().await?;
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut *transaction)
            .await
            .map_err(store_error)?;
        let version = usize::try_from(version).unwrap_or(usize::MAX);
        if version > MIGRATIONS.len() {
            return Err(Error::local(text!(
                "더 새로운 DopeDB가 만든 데이터입니다. 앱을 업데이트하세요.",
                "This data was written by a newer DopeDB. Update the app."
            )));
        }
        for migration in &MIGRATIONS[version..] {
            sqlx::raw_sql(*migration)
                .execute(&mut *transaction)
                .await
                .map_err(store_error)?;
        }
        let version = MIGRATIONS.len();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "PRAGMA user_version = {version}"
        )))
        .execute(&mut *transaction)
        .await
        .map_err(store_error)?;
        transaction.commit().await.map_err(store_error)
    }

    async fn begin(&self) -> Result<Transaction<'static, Sqlite>> {
        self.pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(store_error)
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }

    // ---- Projects ---------------------------------------------------------

    pub async fn projects(&self) -> Result<Vec<Project>> {
        sqlx::query("SELECT id, name FROM projects ORDER BY position, name")
            .fetch_all(&self.pool)
            .await
            .map_err(store_error)?
            .iter()
            .map(|row| {
                Ok(Project {
                    id: ProjectId(uuid(row, "id")?),
                    name: row.get("name"),
                })
            })
            .collect()
    }

    pub async fn add_project(&self, name: &str) -> Result<Project> {
        let project = Project {
            id: ProjectId::new(),
            name: clean_name(name)?,
        };
        sqlx::query(
            "INSERT INTO projects (id, name, position) \
             VALUES (?, ?, (SELECT coalesce(max(position), 0) + 1 FROM projects))",
        )
        .bind(project.id.to_string())
        .bind(&project.name)
        .execute(&self.pool)
        .await
        .map_err(|error| name_taken(error, project_name_taken(&project.name)))?;
        Ok(project)
    }

    pub async fn rename_project(&self, id: ProjectId, name: &str) -> Result<()> {
        let name = clean_name(name)?;
        sqlx::query("UPDATE projects SET name = ? WHERE id = ?")
            .bind(&name)
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(|error| name_taken(error, project_name_taken(&name)))?;
        Ok(())
    }

    /// Removes the project with its databases, folder links and SQL tabs.
    pub async fn remove_project(&self, id: ProjectId) -> Result<()> {
        sqlx::query("DELETE FROM projects WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    // ---- Databases --------------------------------------------------------

    pub async fn databases(&self) -> Result<Vec<Database>> {
        sqlx::query("SELECT * FROM databases ORDER BY position, name")
            .fetch_all(&self.pool)
            .await
            .map_err(store_error)?
            .iter()
            .map(database_from)
            .collect()
    }

    pub async fn database(&self, id: DatabaseId) -> Result<Database> {
        let row = sqlx::query("SELECT * FROM databases WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(store_error)?
            .ok_or_else(|| {
                Error::not_found(text!(
                    "이 DB는 DopeDB에서 삭제됐습니다.",
                    "This database was removed from DopeDB."
                ))
            })?;
        database_from(&row)
    }

    /// Adds the database, or replaces the one with the same id.
    pub async fn save_database(&self, database: &Database) -> Result<()> {
        let name = clean_name(&database.name)?;
        sqlx::query(
            "INSERT INTO databases \
             (id, project_id, environment, name, target, writes_locked, ai_access, position) \
             VALUES (?, ?, ?, ?, ?, ?, ?, (SELECT coalesce(max(position), 0) + 1 FROM databases)) \
             ON CONFLICT (id) DO UPDATE SET \
             project_id = excluded.project_id, environment = excluded.environment, \
             name = excluded.name, target = excluded.target, \
             writes_locked = excluded.writes_locked, ai_access = excluded.ai_access",
        )
        .bind(database.id.to_string())
        .bind(database.project_id.to_string())
        .bind(database.environment.key())
        .bind(&name)
        .bind(serde_json::to_string(&database.target)?)
        .bind(database.writes_locked)
        .bind(database.ai_access.key())
        .execute(&self.pool)
        .await
        .map_err(|error| {
            name_taken(
                error,
                text!(
                    "이 환경에 '{name}' DB가 이미 있습니다. 다른 이름을 쓰세요.",
                    "This environment already has a database named '{name}'. Use another name."
                ),
            )
        })?;
        Ok(())
    }

    pub async fn set_writes_locked(&self, id: DatabaseId, locked: bool) -> Result<()> {
        sqlx::query("UPDATE databases SET writes_locked = ? WHERE id = ?")
            .bind(locked)
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    pub async fn set_ai_access(&self, id: DatabaseId, access: AiAccess) -> Result<()> {
        sqlx::query("UPDATE databases SET ai_access = ? WHERE id = ?")
            .bind(access.key())
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    pub async fn remove_database(&self, id: DatabaseId) -> Result<()> {
        sqlx::query("DELETE FROM databases WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    // ---- AI folder links --------------------------------------------------

    pub async fn ai_links(&self) -> Result<Vec<AiLink>> {
        sqlx::query("SELECT * FROM ai_links ORDER BY folder, client")
            .fetch_all(&self.pool)
            .await
            .map_err(store_error)?
            .iter()
            .map(|row| {
                Ok(AiLink {
                    client: row.get("client"),
                    folder: row.get("folder"),
                    project_id: ProjectId(uuid(row, "project_id")?),
                    environments: row
                        .get::<String, _>("environments")
                        .split(',')
                        .filter_map(Environment::parse)
                        .collect(),
                })
            })
            .collect()
    }

    pub async fn save_ai_link(&self, link: &AiLink) -> Result<()> {
        let environments = link
            .environments
            .iter()
            .map(|environment| environment.key())
            .collect::<Vec<_>>()
            .join(",");
        sqlx::query(
            "INSERT INTO ai_links (client, folder, project_id, environments) VALUES (?, ?, ?, ?) \
             ON CONFLICT (client, folder) DO UPDATE SET \
             project_id = excluded.project_id, environments = excluded.environments",
        )
        .bind(&link.client)
        .bind(&link.folder)
        .bind(link.project_id.to_string())
        .bind(environments)
        .execute(&self.pool)
        .await
        .map_err(store_error)?;
        Ok(())
    }

    pub async fn remove_ai_link(&self, client: &str, folder: &str) -> Result<()> {
        sqlx::query("DELETE FROM ai_links WHERE client = ? AND folder = ?")
            .bind(client)
            .bind(folder)
            .execute(&self.pool)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    // ---- SQL tabs ---------------------------------------------------------

    pub async fn sql_tabs(&self) -> Result<Vec<SqlTab>> {
        sqlx::query("SELECT * FROM sql_tabs ORDER BY position")
            .fetch_all(&self.pool)
            .await
            .map_err(store_error)?
            .iter()
            .map(|row| {
                Ok(SqlTab {
                    id: uuid(row, "id")?,
                    database_id: DatabaseId(uuid(row, "database_id")?),
                    title: row.get("title"),
                    sql: row.get("sql"),
                })
            })
            .collect()
    }

    pub async fn save_sql_tab(&self, tab: &SqlTab) -> Result<()> {
        sqlx::query(
            "INSERT INTO sql_tabs (id, database_id, title, sql, position) \
             VALUES (?, ?, ?, ?, (SELECT coalesce(max(position), 0) + 1 FROM sql_tabs)) \
             ON CONFLICT (id) DO UPDATE SET title = excluded.title, sql = excluded.sql",
        )
        .bind(tab.id.to_string())
        .bind(tab.database_id.to_string())
        .bind(&tab.title)
        .bind(&tab.sql)
        .execute(&self.pool)
        .await
        .map_err(store_error)?;
        Ok(())
    }

    pub async fn remove_sql_tab(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM sql_tabs WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    // ---- Activity ---------------------------------------------------------

    pub async fn add_activity(
        &self,
        project: &str,
        database: &Database,
        new: &NewActivity,
    ) -> Result<()> {
        let mut transaction = self.begin().await?;
        sqlx::query(
            "INSERT INTO activity (at, client, folder, project_id, project, environment, \
             database_id, database, writes, outcome, sql, rows, duration_ms, message_ko, \
             message_en) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(Timestamp::now().as_millisecond())
        .bind(&new.client)
        .bind(&new.folder)
        .bind(database.project_id.to_string())
        .bind(project)
        .bind(database.environment.key())
        .bind(database.id.to_string())
        .bind(&database.name)
        .bind(new.writes)
        .bind(new.outcome.key())
        .bind(&new.sql)
        .bind(new.rows.map(|rows| i64::try_from(rows).unwrap_or(i64::MAX)))
        .bind(
            new.duration
                .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)),
        )
        .bind(new.message.as_ref().map(|message| &message.ko))
        .bind(new.message.as_ref().map(|message| &message.en))
        .execute(&mut *transaction)
        .await
        .map_err(store_error)?;
        sqlx::query("DELETE FROM activity WHERE id <= (SELECT max(id) FROM activity) - ?")
            .bind(ACTIVITY_LIMIT)
            .execute(&mut *transaction)
            .await
            .map_err(store_error)?;
        transaction.commit().await.map_err(store_error)
    }

    /// Newest first.
    pub async fn activity(&self, filter: ActivityFilter, limit: u32) -> Result<Vec<Activity>> {
        sqlx::query(
            "SELECT * FROM activity \
             WHERE (?1 IS NULL OR database_id = ?1) AND (?2 IS NULL OR (client IS NOT NULL) = ?2) \
             ORDER BY id DESC LIMIT ?3",
        )
        .bind(filter.database.map(|id| id.to_string()))
        .bind(filter.by_ai)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(store_error)?
        .iter()
        .map(activity_from)
        .collect()
    }

    // ---- Settings ---------------------------------------------------------

    pub async fn setting(&self, key: &str) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(store_error)
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?, ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await
        .map_err(store_error)?;
        Ok(())
    }
}

fn database_from(row: &SqliteRow) -> Result<Database> {
    let environment = environment(row)?;
    Ok(Database {
        id: DatabaseId(uuid(row, "id")?),
        project_id: ProjectId(uuid(row, "project_id")?),
        environment,
        name: row.get("name"),
        target: serde_json::from_str(row.get("target"))?,
        writes_locked: row.get("writes_locked"),
        ai_access: AiAccess::parse(row.get("ai_access")).unwrap_or(AiAccess::None),
    })
}

fn activity_from(row: &SqliteRow) -> Result<Activity> {
    let unsigned = |column: &str| {
        row.get::<Option<i64>, _>(column)
            .and_then(|value| u64::try_from(value).ok())
    };
    let outcome = row.get::<String, _>("outcome");
    Ok(Activity {
        id: row.get("id"),
        at: Timestamp::from_millisecond(row.get("at")).unwrap_or_default(),
        client: row.get("client"),
        folder: row.get("folder"),
        project: row.get("project"),
        environment: environment(row)?,
        database_id: DatabaseId(uuid(row, "database_id")?),
        database: row.get("database"),
        writes: row.get("writes"),
        outcome: Outcome::ALL
            .into_iter()
            .find(|candidate| candidate.key() == outcome)
            .unwrap_or(Outcome::Unknown),
        sql: row.get("sql"),
        rows: unsigned("rows"),
        duration: unsigned("duration_ms").map(Duration::from_millis),
        message: row
            .get::<Option<String>, _>("message_en")
            .map(|en| Text::new(row.get::<String, _>("message_ko"), en)),
    })
}

fn uuid(row: &SqliteRow, column: &str) -> Result<Uuid> {
    Uuid::from_str(row.get(column)).map_err(|error| store_error(sqlx::Error::Decode(error.into())))
}

fn environment(row: &SqliteRow) -> Result<Environment> {
    let key = row.get::<String, _>("environment");
    Environment::parse(&key)
        .ok_or_else(|| store_error(sqlx::Error::Decode(format!("environment {key}").into())))
}

fn store_error(error: sqlx::Error) -> Error {
    Error::local(text!(
        "앱 데이터를 읽거나 저장하지 못했습니다: {error}",
        "The app's data could not be read or saved: {error}"
    ))
}

fn name_taken(error: sqlx::Error, taken: Text) -> Error {
    match &error {
        sqlx::Error::Database(database) if database.is_unique_violation() => Error::invalid(taken),
        _ => store_error(error),
    }
}

fn project_name_taken(name: &str) -> Text {
    text!(
        "'{name}' 프로젝트가 이미 있습니다. 다른 이름을 쓰세요.",
        "There is already a project named '{name}'. Use another name."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use crate::model::Target;

    #[tokio::test]
    async fn names_are_told_apart_per_environment_and_removal_leaves_only_the_record() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("store");
        let store = Store::open(&path).await.unwrap();
        let shop = store.add_project("Shop").await.unwrap();
        let taken = store.add_project(" shop ").await.unwrap_err();
        assert_eq!(taken.kind, ErrorKind::Invalid);

        let database = |environment, name: &str| {
            let target = Target::Sqlite { path: "x".into() };
            Database::new(shop.id, environment, name, target)
        };
        let test = database(Environment::Test, "orders");
        let production = database(Environment::Production, "orders");
        store.save_database(&test).await.unwrap();
        store.save_database(&production).await.unwrap();
        let same = database(Environment::Production, "Orders");
        assert!(store.save_database(&same).await.is_err());
        store.set_writes_locked(production.id, false).await.unwrap();

        let tab = SqlTab {
            id: Uuid::new_v4(),
            database_id: test.id,
            title: "SQL 1".into(),
            sql: "SELECT 1".into(),
        };
        store.save_sql_tab(&tab).await.unwrap();
        let link = AiLink {
            client: "claude-code".into(),
            folder: "/work/shop".into(),
            project_id: shop.id,
            environments: vec![Environment::Development, Environment::Test],
        };
        store.save_ai_link(&link).await.unwrap();
        let mut note = NewActivity {
            client: None,
            folder: None,
            writes: false,
            outcome: Outcome::Done,
            sql: "SELECT 1".into(),
            rows: Some(1),
            duration: Some(Duration::from_millis(3)),
            message: None,
        };
        store.add_activity("Shop", &test, &note).await.unwrap();
        note.client = Some("claude-code".into());
        note.outcome = Outcome::Refused;
        note.message = Some(Text::new("안 됩니다", "No"));
        store
            .add_activity("Shop", &production, &note)
            .await
            .unwrap();

        // Everything is still there the next time the app starts.
        store.close().await;
        let store = Store::open(&path).await.unwrap();
        let known = store.database(production.id).await.unwrap();
        assert!(!known.writes_locked && known.target == production.target);
        assert_eq!(store.sql_tabs().await.unwrap(), [tab]);
        assert_eq!(store.ai_links().await.unwrap(), [link]);

        store.remove_project(shop.id).await.unwrap();
        assert!(store.databases().await.unwrap().is_empty());
        assert!(store.sql_tabs().await.unwrap().is_empty());
        assert!(store.ai_links().await.unwrap().is_empty());
        let all = store.activity(ActivityFilter::default(), 10).await.unwrap();
        assert_eq!(all.len(), 2, "what ran stays on record");
        let by_ai = ActivityFilter {
            by_ai: Some(true),
            ..ActivityFilter::default()
        };
        let [refused] = &store.activity(by_ai, 10).await.unwrap()[..] else {
            panic!("one record of an AI tool");
        };
        assert_eq!(refused.environment, Environment::Production);
        assert_eq!(refused.message, note.message);
    }
}
