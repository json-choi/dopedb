//! What the app knows: projects, the four fixed environments, and the databases
//! that sit in exactly one project and one environment.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::text;
use crate::text::{Lang, Text};

macro_rules! id {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id!(ProjectId);
id!(DatabaseId);

/// The four environments every project has. They are fixed on purpose: a project
/// cannot rename or add one, so "production" always means the same thing in a tab,
/// a confirmation, an AI request and the activity list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    Development,
    Test,
    Staging,
    Production,
}

impl Environment {
    pub const ALL: [Self; 4] = [
        Self::Development,
        Self::Test,
        Self::Staging,
        Self::Production,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::Test => "test",
            Self::Staging => "staging",
            Self::Production => "production",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "development" | "dev" => Some(Self::Development),
            "test" => Some(Self::Test),
            "staging" => Some(Self::Staging),
            "production" | "prod" => Some(Self::Production),
            _ => None,
        }
    }

    pub fn name(self, lang: Lang) -> &'static str {
        match self {
            Self::Development => lang.pick("개발", "Development"),
            Self::Test => lang.pick("테스트", "Test"),
            Self::Staging => lang.pick("스테이징", "Staging"),
            Self::Production => lang.pick("운영", "Production"),
        }
    }

    /// For places where all four stand next to each other.
    pub fn short_name(self, lang: Lang) -> &'static str {
        match self {
            Self::Development => lang.pick("개발", "Dev"),
            Self::Production => lang.pick("운영", "Prod"),
            Self::Test | Self::Staging => self.name(lang),
        }
    }

    /// Staging and production start locked for writes and read-only for AI.
    pub fn is_guarded(self) -> bool {
        matches!(self, Self::Staging | Self::Production)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Postgres,
    Mysql,
    Sqlite,
    D1,
}

impl Engine {
    pub const ALL: [Self; 4] = [Self::Postgres, Self::Mysql, Self::Sqlite, Self::D1];

    pub fn name(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::Mysql => "MySQL",
            Self::Sqlite => "SQLite",
            Self::D1 => "Cloudflare D1",
        }
    }

    pub fn default_port(self) -> Option<u16> {
        match self {
            Self::Postgres => Some(5432),
            Self::Mysql => Some(3306),
            Self::Sqlite | Self::D1 => None,
        }
    }
}

/// How strictly the connection is encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tls {
    Off,
    /// Encrypt when the server offers it, without checking its certificate.
    #[default]
    Prefer,
    /// Always encrypt, without checking the certificate.
    Require,
    /// Always encrypt and check that the certificate belongs to this host.
    Verify,
}

impl Tls {
    pub const ALL: [Self; 4] = [Self::Off, Self::Prefer, Self::Require, Self::Verify];
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    #[serde(default)]
    pub tls: Tls,
    /// A private certificate authority, only read when `tls` is `Verify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_file: Option<PathBuf>,
    /// A `Host` alias from `~/.ssh/config`. Keys and passphrases stay with ssh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_alias: Option<String>,
}

/// Where a database is. Passwords are never part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "engine", rename_all = "snake_case")]
pub enum Target {
    Postgres(Server),
    Mysql(Server),
    Sqlite {
        path: PathBuf,
    },
    D1 {
        account_id: String,
        database_id: String,
    },
}

impl Target {
    pub fn engine(&self) -> Engine {
        match self {
            Self::Postgres(_) => Engine::Postgres,
            Self::Mysql(_) => Engine::Mysql,
            Self::Sqlite { .. } => Engine::Sqlite,
            Self::D1 { .. } => Engine::D1,
        }
    }

    pub fn server(&self) -> Option<&Server> {
        match self {
            Self::Postgres(server) | Self::Mysql(server) => Some(server),
            Self::Sqlite { .. } | Self::D1 { .. } => None,
        }
    }

    /// Whether both ask the same server for the same user, by the same way. Only then
    /// may a password typed for one be sent to the other.
    pub fn same_login(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Postgres(a), Self::Postgres(b)) | (Self::Mysql(a), Self::Mysql(b)) => {
                let login = |server: &Server| {
                    let host = server.host.to_ascii_lowercase();
                    (
                        host,
                        server.port,
                        server.username.clone(),
                        server.ssh_alias.clone(),
                    )
                };
                login(a) == login(b)
            }
            _ => false,
        }
    }

    /// One line that tells two databases apart on screen. Never sent to an AI.
    pub fn address(&self) -> String {
        match self {
            Self::Postgres(server) | Self::Mysql(server) => {
                format!("{}:{}/{}", server.host, server.port, server.database)
            }
            Self::Sqlite { path } => path.display().to_string(),
            Self::D1 { database_id, .. } => database_id.clone(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        let missing = |ko: &str, en: &str| Err(Error::invalid(Text::new(ko, en)));
        match self {
            Self::Postgres(server) | Self::Mysql(server) => {
                if server.host.trim().is_empty() {
                    return missing("호스트를 입력하세요.", "Enter the host.");
                }
                if server.port == 0 {
                    return missing("포트를 입력하세요.", "Enter the port.");
                }
                if server.username.trim().is_empty() {
                    return missing("사용자 이름을 입력하세요.", "Enter the user name.");
                }
                if server.database.trim().is_empty() {
                    return missing("DB 이름을 입력하세요.", "Enter the database name.");
                }
                if let Some(alias) = &server.ssh_alias {
                    validate_ssh_alias(alias)?;
                }
            }
            Self::Sqlite { path } => {
                if path.as_os_str().is_empty() {
                    return missing("파일을 고르세요.", "Choose a file.");
                }
            }
            Self::D1 {
                account_id,
                database_id,
            } => {
                if account_id.len() != 32 || !account_id.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(Error::invalid(text!(
                        "계정 ID는 32자리 16진수입니다.",
                        "The account ID is 32 hexadecimal characters."
                    )));
                }
                if Uuid::parse_str(database_id).is_err() {
                    return Err(Error::invalid(text!(
                        "D1 DB ID는 UUID 형식입니다.",
                        "The D1 database ID is a UUID."
                    )));
                }
            }
        }
        Ok(())
    }
}

/// The alias is passed to the system `ssh`, so only plain names are accepted.
fn validate_ssh_alias(alias: &str) -> Result<()> {
    let plain = !alias.is_empty()
        && alias.len() <= 255
        && !alias.starts_with('-')
        && alias
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
    if plain {
        return Ok(());
    }
    Err(Error::invalid(text!(
        "SSH 별칭에는 영문, 숫자, 점, 밑줄, 하이픈만 쓸 수 있습니다.",
        "An SSH alias can only use letters, digits, dots, underscores and hyphens."
    )))
}

/// What an AI may do with one database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAccess {
    None,
    Read,
    /// Reads run at once. Every write waits for a person to approve it.
    ReadAndRequestWrites,
}

impl AiAccess {
    pub const ALL: [Self; 3] = [Self::None, Self::Read, Self::ReadAndRequestWrites];

    pub fn default_for(environment: Environment) -> Self {
        if environment.is_guarded() {
            Self::Read
        } else {
            Self::ReadAndRequestWrites
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Read => "read",
            Self::ReadAndRequestWrites => "read_and_request_writes",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|access| access.key() == value)
    }

    pub fn name(self, lang: Lang) -> &'static str {
        match self {
            Self::None => lang.pick("막음", "Blocked"),
            Self::Read => lang.pick("읽기", "Read"),
            Self::ReadAndRequestWrites => {
                lang.pick("읽기 + 승인 후 쓰기", "Read, write with approval")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    pub id: DatabaseId,
    pub project_id: ProjectId,
    pub environment: Environment,
    pub name: String,
    pub target: Target,
    /// While locked, nobody can write to this database from DopeDB.
    pub writes_locked: bool,
    pub ai_access: AiAccess,
}

impl Database {
    pub fn new(
        project_id: ProjectId,
        environment: Environment,
        name: impl Into<String>,
        target: Target,
    ) -> Self {
        Self {
            id: DatabaseId::new(),
            project_id,
            environment,
            name: name.into(),
            target,
            writes_locked: environment.is_guarded(),
            ai_access: AiAccess::default_for(environment),
        }
    }

    pub fn engine(&self) -> Engine {
        self.target.engine()
    }
}

/// A name shown in lists. Trimmed, one line, and short enough to stay readable.
pub fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::invalid(text!("이름을 입력하세요.", "Enter a name.")));
    }
    if name.chars().count() > 60 {
        return Err(Error::invalid(text!(
            "이름은 60자까지 쓸 수 있습니다.",
            "A name can be up to 60 characters."
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(Error::invalid(text!(
            "이름에 줄바꿈이나 제어 문자를 쓸 수 없습니다.",
            "A name cannot contain line breaks or control characters."
        )));
    }
    Ok(name.to_owned())
}
