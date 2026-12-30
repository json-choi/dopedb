//! Database passwords.
//!
//! An installed app keeps them only in the operating system's credential store
//! (macOS Keychain, Windows Credential Manager). They are never written to the
//! app's own database, a log, or an answer to an AI.
//!
//! A development build is unsigned, and macOS would ask for the login password
//! after every rebuild. It therefore keeps passwords in a private file next to its
//! own separate data, and never opens the installed app's entries.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::error::{Error, Result};
use crate::model::DatabaseId;
use crate::paths::Paths;
use crate::text;

const SERVICE: &str = "dev.dopedb.desktop";

#[derive(Clone)]
pub struct Secrets {
    inner: Arc<Inner>,
}

struct Inner {
    backend: Backend,
    /// Opening the credential store can show a system prompt, so a password read
    /// once stays in memory until the app closes.
    cache: Mutex<HashMap<DatabaseId, String>>,
}

enum Backend {
    System,
    File(std::path::PathBuf),
    Memory,
}

impl Secrets {
    pub fn open(paths: &Paths) -> Self {
        Self::with(if cfg!(debug_assertions) {
            Backend::File(paths.development_secrets())
        } else {
            Backend::System
        })
    }

    /// Passwords that disappear with this process, for tests.
    pub fn in_memory() -> Self {
        Self::with(Backend::Memory)
    }

    fn with(backend: Backend) -> Self {
        Self {
            inner: Arc::new(Inner {
                backend,
                cache: Mutex::default(),
            }),
        }
    }

    pub async fn get(&self, id: DatabaseId) -> Result<Option<String>> {
        if let Some(password) = self.inner.cache().get(&id) {
            return Ok(Some(password.clone()));
        }
        let password = self.blocking(move |inner| inner.read(id)).await?;
        if let Some(password) = &password {
            self.inner.cache().insert(id, password.clone());
        }
        Ok(password)
    }

    pub async fn set(&self, id: DatabaseId, password: String) -> Result<()> {
        let stored = password.clone();
        self.blocking(move |inner| inner.write(id, Some(&stored)))
            .await?;
        self.inner.cache().insert(id, password);
        Ok(())
    }

    pub async fn remove(&self, id: DatabaseId) -> Result<()> {
        self.inner.cache().remove(&id);
        self.blocking(move |inner| inner.write(id, None)).await
    }

    /// A password the earlier version kept under a name of its own. When the system does
    /// not hand it over, the person types it in again.
    pub(crate) async fn earlier(&self, account: &str) -> Option<String> {
        if !matches!(self.inner.backend, Backend::System) {
            return None;
        }
        let account = account.to_owned();
        self.blocking(move |_| {
            let entry = keyring::Entry::new(SERVICE, &account).map_err(store_failed)?;
            entry.get_password().map_err(store_failed)
        })
        .await
        .ok()
    }

    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Inner) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || work(&inner))
            .await
            .map_err(|_| store_failed("the credential store task stopped"))?
    }
}

impl Inner {
    fn cache(&self) -> std::sync::MutexGuard<'_, HashMap<DatabaseId, String>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read(&self, id: DatabaseId) -> Result<Option<String>> {
        match &self.backend {
            Backend::Memory => Ok(None),
            Backend::File(path) => Ok(read_file(path)?.remove(&id.to_string())),
            Backend::System => match entry(id)?.get_password() {
                Ok(password) => Ok(Some(password)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(error) => Err(store_failed(error)),
            },
        }
    }

    fn write(&self, id: DatabaseId, password: Option<&str>) -> Result<()> {
        match (&self.backend, password) {
            (Backend::Memory, _) => Ok(()),
            (Backend::File(path), password) => {
                let mut all = read_file(path)?;
                match password {
                    Some(password) => all.insert(id.to_string(), password.to_owned()),
                    None => all.remove(&id.to_string()),
                };
                write_file(path, &all)
            }
            (Backend::System, Some(password)) => {
                entry(id)?.set_password(password).map_err(store_failed)
            }
            (Backend::System, None) => match entry(id)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(store_failed(error)),
            },
        }
    }
}

fn entry(id: DatabaseId) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &id.to_string()).map_err(store_failed)
}

fn store_failed(error: impl std::fmt::Display) -> Error {
    Error::local(text!(
        "OS 자격 증명 저장소를 쓰지 못했습니다: {error}",
        "The system credential store could not be used: {error}"
    ))
}

fn read_file(path: &std::path::Path) -> Result<HashMap<String, String>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(error) => Err(error.into()),
    }
}

fn write_file(path: &std::path::Path, all: &HashMap<String, String>) -> Result<()> {
    use std::io::Write as _;

    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&serde_json::to_vec_pretty(all)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "writes to the credential store of the person who runs it, and cleans up"]
    async fn the_system_keeps_a_password_until_it_is_removed() {
        // Each with a memory of its own, as after a restart.
        let open = || Secrets::with(Backend::System);
        let id = DatabaseId::new();
        assert_eq!(open().get(id).await.unwrap(), None);
        for password in ["first", "p@ss/w:rd 한글"] {
            open().set(id, password.into()).await.unwrap();
            assert_eq!(open().get(id).await.unwrap().as_deref(), Some(password));
        }
        open().remove(id).await.unwrap();
        assert_eq!(open().get(id).await.unwrap(), None);
        open().remove(id).await.unwrap();
    }
}
