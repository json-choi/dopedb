//! Connections saved by DopeDB 0.8 and earlier, which kept them in a file of their own.
//!
//! That file is only read. Nothing is taken over by itself: a person picks what comes
//! along, and in which project and environment it belongs.

use std::collections::HashMap;
use std::path::PathBuf;

use sqlx::Row as _;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqliteRow};
use sqlx::{ConnectOptions as _, Connection as _};

use crate::app::{App, Event};
use crate::connect::address;
use crate::error::{Error, Result};
use crate::model::{Database, Environment, Server, Target};
use crate::paths::Paths;
use crate::text;

/// A connection the old app knew.
#[derive(Debug, Clone)]
pub struct Old {
    pub name: String,
    /// The old app's word for the kind of database.
    pub engine: String,
    pub project: Option<String>,
    pub environment: Option<Environment>,
    /// `None` when this version cannot open that kind of database.
    pub target: Option<Target>,
    /// The entry in the system's credential store that holds its password.
    secret: Option<String>,
}

impl Old {
    pub fn needs_user(&self) -> bool {
        let server = self.target.as_ref().and_then(Target::server);
        server.is_some_and(|server| server.username.is_empty())
    }

    pub fn needs_password(&self) -> bool {
        let server = self.target.as_ref().and_then(Target::server);
        server.is_some() && self.secret.is_none()
    }
}

/// What the old app left on this computer, by project. Empty when it was never here.
pub async fn find(paths: &Paths) -> Result<Vec<Old>> {
    let file = paths.root().join("app.db");
    if !file.exists() {
        return Ok(Vec::new());
    }
    let unreadable = |error: sqlx::Error| {
        Error::local(text!(
            "이전 버전의 데이터를 읽지 못했습니다: {error}",
            "The data of the earlier version could not be read: {error}"
        ))
    };
    let mut old = SqliteConnectOptions::new()
        .filename(&file)
        .read_only(true)
        .connect()
        .await
        .map_err(unreadable)?;
    let found = read(&mut old).await.map_err(unreadable);
    let _ = old.close().await;
    found
}

async fn read(old: &mut SqliteConnection) -> sqlx::Result<Vec<Old>> {
    let places = if has_table(old, "knowledge_environment_connections").await? {
        sqlx::query(
            "SELECT c.connection_id, p.name, e.kind FROM knowledge_environment_connections c \
             JOIN knowledge_project_environments e ON e.id = c.project_environment_id \
             JOIN knowledge_projects p ON p.id = e.project_id WHERE c.revoked_at IS NULL",
        )
        .fetch_all(&mut *old)
        .await?
    } else {
        Vec::new()
    };
    let places: HashMap<String, (String, String)> = places
        .iter()
        .map(|row| (row.get(0), (row.get(1), row.get(2))))
        .collect();
    // What a member of a team filled in for a shared connection.
    let own = if has_table(old, "workspace_connection_bindings").await? {
        sqlx::query("SELECT * FROM workspace_connection_bindings ORDER BY updated_at")
            .fetch_all(&mut *old)
            .await?
    } else {
        Vec::new()
    };
    let own: HashMap<String, SqliteRow> = own
        .into_iter()
        .map(|row| (row.get("connection_id"), row))
        .collect();

    let connections = sqlx::query("SELECT * FROM connections")
        .fetch_all(&mut *old)
        .await?;
    let mut found: Vec<Old> = connections
        .iter()
        .filter(|row| text(row, "deleted_at").is_empty())
        .map(|row| {
            let id = text(row, "id");
            connection(row, own.get(&id), places.get(&id))
        })
        .collect();
    // Those that know their place come first, and those that cannot come along last.
    found.sort_by_key(|old| {
        (
            old.target.is_none(),
            old.project.is_none(),
            old.project.clone(),
            old.environment.is_none(),
            old.environment,
            old.name.clone(),
        )
    });
    Ok(found)
}

async fn has_table(old: &mut SqliteConnection, name: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?")
        .bind(name)
        .fetch_one(old)
        .await
}

/// A column that may be missing in some of the many versions of the old file.
fn text(row: &SqliteRow, column: &str) -> String {
    let value = row.try_get::<Option<String>, _>(column);
    value.ok().flatten().unwrap_or_default()
}

fn connection(row: &SqliteRow, own: Option<&SqliteRow>, place: Option<&(String, String)>) -> Old {
    // The member's own value wins over the shared one.
    let mine = |column: &str| {
        let mine = own.map(|own| text(own, column)).unwrap_or_default();
        if mine.is_empty() {
            text(row, column)
        } else {
            mine
        }
    };
    let extra: serde_json::Value = serde_json::from_str(&mine("extra_params")).unwrap_or_default();
    let extra = |key: &str| {
        let value = extra.get(key)?.as_str()?.trim();
        (!value.is_empty()).then(|| value.to_owned())
    };
    let server = || Server {
        host: text(row, "host"),
        port: row.try_get::<i64, _>("port").unwrap_or_default() as u16,
        database: text(row, "db_name"),
        username: mine("username"),
        tls: address::tls(&text(row, "sslmode")),
        ca_file: extra("sslrootcert").map(PathBuf::from),
        ssh_alias: extra("dopedb.sshAlias"),
    };
    let (engine, provider) = (text(row, "engine"), text(row, "provider"));
    let target = match (engine.as_str(), provider.as_str()) {
        ("postgres", _) => Some(Target::Postgres(server())),
        ("mysql" | "mariadb", _) => Some(Target::Mysql(server())),
        ("sqlite", "cloudflareD1") => Some(Target::D1 {
            account_id: text(row, "host"),
            database_id: text(row, "db_name"),
        }),
        ("sqlite", _) => Some(Target::Sqlite {
            path: text(row, "db_name").into(),
        }),
        _ => None,
    };
    let environment = place.map_or_else(|| text(row, "env"), |(_, kind)| kind.clone());
    let secret = mine("secret_ref");
    Old {
        name: text(row, "name"),
        engine,
        project: place.map(|(project, _)| project.clone()),
        environment: match environment.to_ascii_lowercase().as_str() {
            "production" | "prod" => Some(Environment::Production),
            "staging" | "stage" => Some(Environment::Staging),
            "test" => Some(Environment::Test),
            "development" | "dev" | "local" => Some(Environment::Development),
            _ => None,
        },
        target,
        secret: (!secret.is_empty()).then_some(secret),
    }
}

impl App {
    /// Take one of the old connections into a project, which is created if there is none
    /// of that name. What the old app did not know has to be filled in before it opens.
    pub async fn bring(
        &self,
        old: &Old,
        project: &str,
        environment: Environment,
    ) -> Result<Database> {
        let target = old.target.clone().ok_or_else(|| {
            let engine = &old.engine;
            Error::invalid(text!(
                "이 버전은 {engine}에 연결하지 못합니다.",
                "This version cannot connect to {engine}."
            ))
        })?;
        let same = |name: &str| name.trim().to_lowercase() == project.trim().to_lowercase();
        let projects = self.store().projects().await?;
        let project_id = match projects.iter().find(|known| same(&known.name)) {
            Some(known) => known.id,
            None => self.store().add_project(project).await?.id,
        };
        let taken: Vec<String> = self
            .store()
            .databases()
            .await?
            .into_iter()
            .filter(|known| known.project_id == project_id && known.environment == environment)
            .map(|known| known.name.to_lowercase())
            .collect();
        let name = std::iter::once(old.name.clone())
            .chain((2..).map(|number| format!("{} {number}", old.name)))
            .find(|name| !taken.contains(&name.to_lowercase()))
            .unwrap_or_default();
        let database = Database::new(project_id, environment, name, target);
        // Saved as it is: a missing user name is asked for when it is opened.
        self.store().save_database(&database).await?;
        if let Some(account) = &old.secret
            && let Some(password) = self.secrets().earlier(account).await
        {
            self.secrets().set(database.id, password).await?;
        }
        self.announce(Event::Library);
        Ok(database)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Engine;
    use crate::secrets::Secrets;
    use crate::store::Store;

    #[tokio::test]
    async fn earlier_connections_keep_their_place_and_their_file_is_not_touched() {
        let folder = tempfile::tempdir().unwrap();
        let paths = Paths::at(folder.path()).unwrap();
        assert!(find(&paths).await.unwrap().is_empty());

        let file = folder.path().join("app.db");
        let mut old = SqliteConnectOptions::new()
            .filename(&file)
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(
            "CREATE TABLE connections (id TEXT, name TEXT, engine TEXT, provider TEXT, host TEXT, \
                port INTEGER, db_name TEXT, username TEXT, sslmode TEXT, extra_params TEXT, \
                secret_ref TEXT, env TEXT, deleted_at TEXT); \
             CREATE TABLE workspace_connection_bindings (connection_id TEXT, username TEXT, \
                extra_params TEXT, secret_ref TEXT, updated_at TEXT); \
             CREATE TABLE knowledge_projects (id TEXT, name TEXT); \
             CREATE TABLE knowledge_project_environments (id TEXT, project_id TEXT, kind TEXT); \
             CREATE TABLE knowledge_environment_connections (connection_id TEXT, \
                project_environment_id TEXT, revoked_at TEXT); \
             INSERT INTO knowledge_projects VALUES ('p', 'Shop'); \
             INSERT INTO knowledge_project_environments VALUES ('e', 'p', 'staging'); \
             INSERT INTO knowledge_environment_connections VALUES ('a', 'e', NULL); \
             INSERT INTO workspace_connection_bindings VALUES ('a', 'app', \
                '{\"dopedb.sshAlias\":\"bastion\"}', NULL, '1'); \
             INSERT INTO connections VALUES \
                ('a', 'orders', 'postgres', 'auto', 'db.example.test', 5433, 'shop', '', \
                 'verify-full', '{}', NULL, 'production', NULL), \
                ('b', 'edge', 'sqlite', 'cloudflareD1', '0123456789abcdef0123456789abcdef', 0, \
                 '6f3c1d6e-58d1-4a55-9d3a-6f0d4f6f1c11', '', 'disable', '{}', NULL, 'dev', NULL), \
                ('c', 'stats', 'bigquery', 'generic', 'x', 443, 'x', '', 'require', '{}', NULL, \
                 NULL, NULL), \
                ('d', 'gone', 'mysql', 'auto', 'x', 3306, 'x', 'x', 'prefer', '{}', NULL, NULL, \
                 '2026-01-01');",
        )
        .execute(&mut old)
        .await
        .unwrap();
        old.close().await.unwrap();
        let before = std::fs::read(&file).unwrap();

        let found = find(&paths).await.unwrap();
        let names: Vec<_> = found.iter().map(|old| old.name.as_str()).collect();
        assert_eq!(names, ["orders", "edge", "stats"]);
        let [orders, edge, stats] = found.as_slice() else {
            panic!("three connections");
        };
        assert!(stats.target.is_none() && stats.environment.is_none());
        assert_eq!(edge.environment, Some(Environment::Development));
        // Where the project had it wins over the label on the connection.
        assert_eq!(orders.project.as_deref(), Some("Shop"));
        assert_eq!(orders.environment, Some(Environment::Staging));
        assert!(orders.needs_password() && !orders.needs_user() && !edge.needs_password());

        let store = Store::open(&paths.store()).await.unwrap();
        let app = App::with(store, Secrets::in_memory());
        app.add_project("shop").await.unwrap();
        for _ in 0..2 {
            let brought = app.bring(orders, "Shop", Environment::Staging).await;
            let server = brought.unwrap().target.server().cloned().unwrap();
            assert_eq!(server.username, "app");
            assert_eq!(server.ssh_alias.as_deref(), Some("bastion"));
        }
        let brought = app.bring(edge, "Edge", Environment::Test).await.unwrap();
        assert_eq!(brought.engine(), Engine::D1);
        assert!(app.bring(stats, "Edge", Environment::Test).await.is_err());
        assert_eq!(app.store().projects().await.unwrap().len(), 2);
        let databases = app.store().databases().await.unwrap();
        let names: Vec<_> = databases.iter().map(|known| known.name.as_str()).collect();
        assert_eq!(names, ["orders", "orders 2", "edge"]);
        assert!(databases[0].writes_locked, "staging starts locked");
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }
}
