//! Open connections to the databases a person added.
//!
//! A database keeps a small pool for reads. A write opens a connection of its own
//! and closes it afterwards (see `exec`). Whatever a run needs to set, it sets inside
//! its own transaction or puts back at the end: a pooler in front of the database may
//! hand the same session to somebody's application next.
//!
//! Opening a database never changes anything on the server: no users, roles,
//! passwords, permissions or owners.

pub mod address;
pub mod d1;
pub mod ssh;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sqlx::Connection as _;
use sqlx::mysql::{MySqlConnectOptions, MySqlPool, MySqlPoolOptions, MySqlSslMode};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions, PgSslMode};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use tokio::net::TcpStream;
use tokio::sync::OnceCell;

use crate::error::{Error, ErrorKind, Result};
use crate::model::{Database, DatabaseId, Engine, Server, Target, Tls};
use crate::secrets::Secrets;
use crate::text;
use crate::text::Text;

use d1::D1;
use ssh::Tunnel;

const REACH_LIMIT: Duration = Duration::from_secs(10);
/// Long enough for a serverless database that has to wake up first.
const LOGIN_LIMIT: Duration = Duration::from_secs(30);
const IDLE_LIMIT: Duration = Duration::from_secs(10 * 60);
/// A connection idle for longer is checked before it is used again, because a
/// server, a proxy or a sleeping laptop may have dropped it silently.
const CHECK_AFTER_IDLE: Duration = Duration::from_secs(15);
const CHECK_LIMIT: Duration = Duration::from_secs(3);
const QUIT_LIMIT: Duration = Duration::from_secs(1);
const MAX_CONNECTIONS: u32 = 4;

/// One open database.
pub struct Live {
    pub engine: Engine,
    /// What the server calls itself, such as `PostgreSQL 18.1`.
    pub version: String,
    pub(crate) backend: Backend,
    tunnel: Option<Tunnel>,
}

pub(crate) enum Backend {
    /// `zone` is the server's own time zone. The driver asks for UTC, which would
    /// make `CURRENT_DATE` differ from what the person's application sees.
    Postgres {
        pool: PgPool,
        zone: String,
    },
    Mysql(MySqlPool),
    Sqlite {
        pool: SqlitePool,
        path: PathBuf,
    },
    D1(D1),
}

impl Live {
    /// Open a database, with a password that may not be stored anywhere yet.
    pub async fn open(target: &Target, password: Option<&str>) -> Result<Self> {
        target.validate().map_err(|error| Error {
            kind: ErrorKind::Connect,
            text: Text::new(
                format!("연결 설정이 덜 채워졌습니다. {}", error.text.ko),
                format!(
                    "The connection settings are not complete. {}",
                    error.text.en
                ),
            ),
            ..error
        })?;
        match target {
            Target::Postgres(server) => {
                let tunnel = reach(server).await?;
                let options = postgres_options(server, password, tunnel.as_ref());
                let pool = pool(PgPoolOptions::new()).connect_lazy_with(options);
                let version: String = sqlx::query_scalar("SELECT version()")
                    .fetch_one(&pool)
                    .await
                    .map_err(|error| login_error(error, password))?;
                let zone = sqlx::query_scalar(SERVER_TIME_ZONE)
                    .fetch_one(&pool)
                    .await
                    .unwrap_or_else(|_| "UTC".to_owned());
                Ok(Self {
                    engine: Engine::Postgres,
                    version: short_version(&version),
                    backend: Backend::Postgres { pool, zone },
                    tunnel,
                })
            }
            Target::Mysql(server) => {
                let tunnel = reach(server).await?;
                let options = mysql_options(server, password, tunnel.as_ref());
                let pool = pool(MySqlPoolOptions::new()).connect_lazy_with(options);
                let version: String = sqlx::query_scalar("SELECT version()")
                    .fetch_one(&pool)
                    .await
                    .map_err(|error| login_error(error, password))?;
                let product = if version.to_ascii_lowercase().contains("mariadb") {
                    "MariaDB"
                } else {
                    "MySQL"
                };
                let number = version.split('-').next().unwrap_or(&version);
                Ok(Self {
                    engine: Engine::Mysql,
                    version: format!("{product} {number}"),
                    backend: Backend::Mysql(pool),
                    tunnel,
                })
            }
            Target::Sqlite { path } => {
                if !path.is_file() {
                    let path = path.display();
                    return Err(Error::connect(text!(
                        "파일이 없습니다: {path}",
                        "There is no file at {path}"
                    )));
                }
                let pool = pool(SqlitePoolOptions::new()).connect_lazy_with(
                    sqlite_options(path)
                        .read_only(true)
                        .pragma("query_only", "ON"),
                );
                // SQLite opens any file; only reading shows whether it is a database.
                let read = sqlx::query_scalar(
                    "SELECT sqlite_version() FROM (SELECT count(*) FROM sqlite_master)",
                )
                .fetch_one(&pool)
                .await;
                let version: String = match read {
                    Ok(version) => version,
                    Err(error) => {
                        // Windows lets nobody move or delete a file that is still open.
                        pool.close().await;
                        let why = Error::from(error).text;
                        return Err(Error::connect(Text::new(
                            format!("SQLite DB로 열 수 없는 파일입니다: {}", why.ko),
                            format!(
                                "This file could not be opened as a SQLite database: {}",
                                why.en
                            ),
                        )));
                    }
                };
                Ok(Self {
                    engine: Engine::Sqlite,
                    version: format!("SQLite {version}"),
                    backend: Backend::Sqlite {
                        pool,
                        path: path.clone(),
                    },
                    tunnel: None,
                })
            }
            Target::D1 {
                account_id,
                database_id,
            } => Ok(Self {
                engine: Engine::D1,
                version: "Cloudflare D1".to_owned(),
                backend: Backend::D1(D1::open(account_id, database_id).await?),
                tunnel: None,
            }),
        }
    }

    #[cfg(test)]
    pub(crate) fn d1_for_tests(d1: D1) -> Self {
        Self {
            engine: Engine::D1,
            version: String::new(),
            backend: Backend::D1(d1),
            tunnel: None,
        }
    }

    fn is_usable(&self) -> bool {
        self.tunnel.as_ref().is_none_or(Tunnel::is_running)
    }

    pub async fn close(&self) {
        match &self.backend {
            Backend::Postgres { pool, .. } => pool.close().await,
            Backend::Mysql(pool) => pool.close().await,
            Backend::Sqlite { pool, .. } => pool.close().await,
            Backend::D1(_) => {}
        }
    }
}

/// The zone a plain session would get: a setting on the database or the role, or the
/// server's configuration. PostgreSQL does not show the configured value once the
/// driver has asked for another, but its installer writes the same zone for the log.
const SERVER_TIME_ZONE: &str = "\
SELECT coalesce(
  (SELECT substr(setting, 10)
     FROM pg_db_role_setting AS s CROSS JOIN LATERAL unnest(s.setconfig) AS setting
    WHERE lower(setting) LIKE 'timezone=%'
      AND s.setdatabase IN (0, (SELECT oid FROM pg_database WHERE datname = current_database()))
      AND s.setrole IN (0, (SELECT oid FROM pg_roles WHERE rolname = session_user))
    ORDER BY s.setrole <> 0 DESC, s.setdatabase <> 0 DESC
    LIMIT 1),
  current_setting('log_timezone', true),
  'UTC')";

fn pool<DB: sqlx::Database>(options: sqlx::pool::PoolOptions<DB>) -> sqlx::pool::PoolOptions<DB> {
    options
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(LOGIN_LIMIT)
        .idle_timeout(IDLE_LIMIT)
        .test_before_acquire(false)
        .before_acquire(|connection, meta| {
            Box::pin(async move {
                if meta.idle_for < CHECK_AFTER_IDLE {
                    return Ok(true);
                }
                let answer = tokio::time::timeout(CHECK_LIMIT, connection.ping()).await;
                Ok(matches!(answer, Ok(Ok(()))))
            })
        })
}

/// Open the tunnel, or check that somebody listens at the address. The drivers
/// retry a refused connection until they time out, which hides the plain reason.
async fn reach(server: &Server) -> Result<Option<Tunnel>> {
    let (host, port) = (server.host.trim(), server.port);
    if let Some(alias) = &server.ssh_alias {
        return Tunnel::open(alias, host, port).await.map(Some);
    }
    // A path is a Unix socket folder, not a network address.
    if host.starts_with('/') {
        return Ok(None);
    }
    match tokio::time::timeout(REACH_LIMIT, TcpStream::connect((host, port))).await {
        Ok(Ok(_)) => Ok(None),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
            Err(Error::connect(text!(
                "{host}:{port}에서 응답하는 DB가 없습니다. DB가 켜져 있는지, 포트가 맞는지 확인하세요.",
                "Nothing answered at {host}:{port}. Check that the database is running and the port is right."
            )))
        }
        Ok(Err(error)) => Err(Error::connect(text!(
            "{host} 주소에 연결하지 못했습니다: {error}",
            "Could not connect to {host}: {error}"
        ))),
        Err(_) => {
            let seconds = REACH_LIMIT.as_secs();
            Err(Error::connect(text!(
                "{seconds}초 동안 {host}:{port}에서 응답이 없습니다. 방화벽이나 VPN을 확인하세요.",
                "{host}:{port} did not answer within {seconds} seconds. Check the firewall or VPN."
            )))
        }
    }
}

fn postgres_options(
    server: &Server,
    password: Option<&str>,
    tunnel: Option<&Tunnel>,
) -> PgConnectOptions {
    let host = server.host.trim();
    let mut options = PgConnectOptions::new_without_pgpass()
        .host(host)
        .port(server.port)
        .database(server.database.trim())
        .username(server.username.trim())
        .application_name("DopeDB")
        // A pooler may run the next transaction in another session, where a statement
        // prepared earlier does not exist, and some refuse settings they do not know.
        .statement_cache_capacity(0)
        .extra_float_digits(None)
        .ssl_mode(match server.tls {
            Tls::Off => PgSslMode::Disable,
            Tls::Prefer => PgSslMode::Prefer,
            Tls::Require => PgSslMode::Require,
            Tls::Verify => PgSslMode::VerifyFull,
        });
    if let Some(password) = password {
        options = options.password(password);
    }
    if let (Tls::Verify, Some(ca)) = (server.tls, &server.ca_file) {
        options = options.ssl_root_cert(ca);
    }
    if let Some(tunnel) = tunnel {
        // The certificate is still checked against the real host name.
        options = options
            .hostaddr(std::net::Ipv4Addr::LOCALHOST)
            .port(tunnel.port);
    }
    options
}

fn mysql_options(
    server: &Server,
    password: Option<&str>,
    tunnel: Option<&Tunnel>,
) -> MySqlConnectOptions {
    let host = server.host.trim();
    let mut options = MySqlConnectOptions::new()
        .host(host)
        .port(server.port)
        .database(server.database.trim())
        .username(server.username.trim())
        // Keep the server's own settings: a person expects the same result here as
        // in their application.
        .pipes_as_concat(false)
        .no_engine_substitution(false)
        .timezone(None)
        .ssl_mode(match server.tls {
            Tls::Off => MySqlSslMode::Disabled,
            Tls::Prefer => MySqlSslMode::Preferred,
            Tls::Require => MySqlSslMode::Required,
            Tls::Verify => MySqlSslMode::VerifyIdentity,
        });
    if let Some(password) = password {
        options = options.password(password);
    }
    if let (Tls::Verify, Some(ca)) = (server.tls, &server.ca_file) {
        options = options.ssl_ca(ca);
    }
    if let Some(tunnel) = tunnel {
        options = options
            .host("127.0.0.1")
            .port(tunnel.port)
            .tls_sni_servername(host);
    }
    options
}

/// SQLite sets nothing on its own, but the driver turns foreign keys on. Applications
/// do that per connection as well, so keep it.
pub(crate) fn sqlite_options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .busy_timeout(Duration::from_secs(5))
}

/// A refused login asks for a password again instead of showing a bare error.
fn login_error(error: sqlx::Error, password: Option<&str>) -> Error {
    let refused = match &error {
        sqlx::Error::Database(database) => match database.code().as_deref() {
            Some("28P01" | "28000") => true,
            _ => database
                .try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>()
                .is_some_and(|mysql| mysql.number() == 1045),
        },
        _ => false,
    };
    if !refused {
        let mut error = Error::from(error);
        error.kind = ErrorKind::Connect;
        return error;
    }
    let server = Error::from(error);
    let mut asked = Error::new(
        ErrorKind::Login,
        if password.is_some() {
            text!(
                "로그인이 거절됐습니다. 비밀번호를 다시 입력하세요.\n{server}",
                "The login was refused. Enter the password again.\n{server}"
            )
        } else {
            text!(
                "이 컴퓨터에 저장된 비밀번호가 없습니다. 비밀번호를 입력하세요.",
                "No password is stored on this computer. Enter the password."
            )
        },
    );
    asked.code = server.code;
    asked
}

/// `PostgreSQL 18.1 (Homebrew) on aarch64-apple-…` is only useful up to the number.
fn short_version(version: &str) -> String {
    version
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The databases that are open right now.
#[derive(Clone)]
pub struct Connections {
    secrets: Secrets,
    open: Arc<Mutex<HashMap<DatabaseId, Slot>>>,
}

#[derive(Clone)]
struct Slot {
    target: Target,
    live: Arc<OnceCell<Arc<Live>>>,
}

impl Connections {
    pub fn new(secrets: Secrets) -> Self {
        Self {
            secrets,
            open: Arc::default(),
        }
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<DatabaseId, Slot>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The open connection, opening it first when needed. Callers that arrive at
    /// the same time share one attempt.
    pub async fn get(&self, database: &Database) -> Result<Arc<Live>> {
        let (slot, stale) = {
            let mut slots = self.slots();
            let usable = slots.get(&database.id).is_some_and(|slot| {
                slot.target == database.target
                    && slot.live.get().is_none_or(|live| live.is_usable())
            });
            let stale = if usable {
                None
            } else {
                slots.remove(&database.id)
            };
            let slot = slots.entry(database.id).or_insert_with(|| Slot {
                target: database.target.clone(),
                live: Arc::default(),
            });
            (slot.clone(), stale)
        };
        close_in_background(stale);
        slot.live
            .get_or_try_init(|| async {
                let password = match database.target.server() {
                    Some(_) => self.secrets.get(database.id).await?,
                    None => None,
                };
                Live::open(&database.target, password.as_deref())
                    .await
                    .map(Arc::new)
            })
            .await
            .cloned()
    }

    pub fn is_open(&self, id: DatabaseId) -> bool {
        self.slots()
            .get(&id)
            .is_some_and(|slot| slot.live.initialized())
    }

    pub fn close(&self, id: DatabaseId) {
        let slot = self.slots().remove(&id);
        close_in_background(slot);
    }

    /// Close everything and wait for it, so no SSH tunnel outlives the app.
    pub async fn close_all(&self) {
        let slots: Vec<Slot> = self.slots().drain().map(|(_, slot)| slot).collect();
        let closing = slots.iter().filter_map(|slot| slot.live.get());
        futures::future::join_all(closing.map(|live| async {
            // A query that is still running must not keep the app from quitting.
            let _ = tokio::time::timeout(QUIT_LIMIT, live.close()).await;
            if let Some(tunnel) = &live.tunnel {
                tunnel.stop();
            }
        }))
        .await;
    }
}

fn close_in_background(slot: Option<Slot>) {
    if let Some(live) = slot.and_then(|slot| slot.live.get().cloned()) {
        tokio::spawn(async move { live.close().await });
    }
}
