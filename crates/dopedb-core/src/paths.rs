//! Where DopeDB keeps its files on this computer.
//!
//! A development build uses its own folder, so it can never open or change the
//! projects of an installed app. `DOPEDB_HOME` moves everything, which is how the
//! automated screen checks run against a throwaway profile.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::text;

#[derive(Debug, Clone)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    pub fn system() -> Result<Self> {
        let root = dopedb_ipc::data_dir().ok_or_else(|| {
            Error::local(text!(
                "앱 데이터 폴더를 찾지 못했습니다.",
                "The application data folder could not be found."
            ))
        })?;
        Self::at(root)
    }

    pub fn at(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        create_private_dir(&root)?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn store(&self) -> PathBuf {
        self.root.join("dopedb.sqlite3")
    }

    /// Only read by development builds; see `secrets`.
    pub fn development_secrets(&self) -> PathBuf {
        self.root.join("development-secrets.json")
    }
}

/// Create a folder only this user can open.
fn create_private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
