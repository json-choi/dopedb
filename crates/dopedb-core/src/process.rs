//! Starting the command line tools DopeDB relies on: the system `ssh`, the person's
//! own Cloudflare Wrangler, and the AI tools they connect.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::Command;
use tokio::sync::OnceCell;

/// The folders a terminal would search for programs.
///
/// An app opened from the Dock or the Start menu does not see what a person's shell
/// profile adds, so ask their login shell once. Version managers and package
/// managers all work this way, without a list of every place they install to.
pub(crate) async fn search_path() -> &'static OsStr {
    static PATH: OnceCell<OsString> = OnceCell::const_new();
    PATH.get_or_init(|| async {
        let mut folders = Vec::new();
        #[cfg(unix)]
        if let Some(path) = login_shell_path().await {
            folders.extend(std::env::split_paths(&path));
        }
        if let Some(path) = std::env::var_os("PATH") {
            folders.extend(std::env::split_paths(&path));
        }
        #[cfg(unix)]
        folders.extend(
            [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/usr/bin",
                "/bin",
                "/usr/sbin",
                "/sbin",
            ]
            .map(PathBuf::from),
        );
        let mut seen = std::collections::HashSet::new();
        folders.retain(|folder| folder.is_absolute() && seen.insert(folder.clone()));
        std::env::join_paths(folders).unwrap_or_default()
    })
    .await
}

#[cfg(unix)]
async fn login_shell_path() -> Option<OsString> {
    const MARK: &str = "__dopedb_path__";
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let mut command = Command::new(shell);
    command
        // Interactive as well, because most profiles set the path there.
        .args(["-l", "-i", "-c"])
        .arg(format!("printf '%s' \"{MARK}$PATH{MARK}\""))
        .env("TERM", "dumb")
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: setsid only detaches the child from this process's terminal and is safe
    // to call between fork and exec. Without it, a shell started from a terminal would
    // stop and wait to be brought to the foreground.
    #[allow(unsafe_code)]
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let output = tokio::time::timeout(std::time::Duration::from_secs(5), command.output())
        .await
        .ok()?
        .ok()?;
    // A profile may print a greeting of its own around the answer.
    let text = String::from_utf8(output.stdout).ok()?;
    let path = text.split(MARK).nth(1)?;
    (!path.is_empty()).then(|| path.into())
}

/// Where `program` is, or `None` when it is not installed.
pub(crate) async fn find(program: &str) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::split_paths(search_path().await)
        .flat_map(|folder| {
            names
                .iter()
                .map(move |extension| folder.join(format!("{program}{extension}")))
        })
        .find(|file| is_program(file))
}

fn is_program(file: &Path) -> bool {
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    metadata.is_file()
}

/// A command that opens no window, cannot wait for a person to type, and ends when
/// DopeDB stops waiting for it.
pub(crate) async fn quiet(program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env("PATH", search_path().await)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    command
}

#[cfg(all(test, unix))]
mod tests {
    #[tokio::test]
    async fn programs_are_found_and_missing_ones_are_not() {
        assert!(super::find("sh").await.is_some());
        assert!(super::find("dopedb-no-such-program").await.is_none());
    }
}
