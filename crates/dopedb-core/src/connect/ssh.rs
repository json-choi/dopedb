//! A tunnel through the system `ssh`.
//!
//! DopeDB owns only the forwarding process. Keys, passphrases, agents, jump hosts
//! and host-key checks stay in the person's OpenSSH configuration, so a database
//! stores nothing but the `Host` alias from `~/.ssh/config`.

use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Child;
use tokio::time::{Instant, sleep};

use crate::error::{Error, Result};
use crate::process::quiet;
use crate::text;

const START_LIMIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(40);

pub(super) struct Tunnel {
    pub(super) port: u16,
    child: Mutex<Child>,
}

impl Tunnel {
    pub(super) async fn open(alias: &str, host: &str, port: u16) -> Result<Self> {
        Self::open_with(Path::new("ssh"), alias, host, port).await
    }

    async fn open_with(program: &Path, alias: &str, host: &str, port: u16) -> Result<Self> {
        // Ask the system for a free port, then let ssh take it.
        let local_port = TcpListener::bind(("127.0.0.1", 0))
            .await?
            .local_addr()?
            .port();
        let remote = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        let mut child = quiet(program)
            .await
            .stdout(Stdio::null())
            .args(["-N", "-T"])
            // Without a terminal nobody could answer a prompt, so fail at once.
            .args(["-o", "BatchMode=yes"])
            .args(["-o", "ExitOnForwardFailure=yes"])
            .args(["-o", "ServerAliveInterval=15"])
            .args(["-o", "ServerAliveCountMax=3"])
            .arg("-L")
            .arg(format!("127.0.0.1:{local_port}:{remote}:{port}"))
            .arg("--")
            .arg(alias)
            .spawn()
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    Error::connect(text!(
                        "이 컴퓨터에서 ssh 명령을 찾지 못했습니다. OpenSSH를 설치하세요.",
                        "The ssh command was not found on this computer. Install OpenSSH."
                    ))
                } else {
                    Error::from(error)
                }
            })?;

        let deadline = Instant::now() + START_LIMIT;
        loop {
            if child.try_wait()?.is_some() {
                return Err(explain(alias, &read_stderr(&mut child).await));
            }
            if TcpStream::connect(("127.0.0.1", local_port)).await.is_ok() {
                return Ok(Self {
                    port: local_port,
                    child: Mutex::new(child),
                });
            }
            if Instant::now() >= deadline {
                let _ = child.start_kill();
                return Err(Error::connect(text!(
                    "SSH 서버({alias})가 제때 응답하지 않았습니다.",
                    "The SSH server '{alias}' did not respond in time."
                )));
            }
            sleep(POLL).await;
        }
    }

    pub(super) fn is_running(&self) -> bool {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_wait()
            .is_ok_and(|status| status.is_none())
    }

    pub(super) fn stop(&self) {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = child.start_kill();
    }
}

async fn read_stderr(child: &mut Child) -> String {
    let mut text = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let _ = tokio::time::timeout(
            Duration::from_millis(500),
            stderr.take(4096).read_to_end(&mut text),
        )
        .await;
    }
    String::from_utf8_lossy(&text).trim().to_owned()
}

/// OpenSSH has no structured errors. Match the ones people meet and show what to
/// do; anything else keeps the last line ssh printed.
fn explain(alias: &str, stderr: &str) -> Error {
    let lower = stderr.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));
    Error::connect(
        if has(&[
            "host key verification failed",
            "host identification has changed",
        ]) {
            text!(
                "SSH 서버({alias})의 호스트 키를 확인하지 못했습니다. 터미널에서 `ssh {alias}` 명령으로 한 번 접속해 확인하세요.",
                "The host key of '{alias}' could not be verified. Run `ssh {alias}` in a terminal once to check it."
            )
        } else if has(&["permission denied", "authentication failed"]) {
            text!(
                "SSH 서버({alias})에 로그인하지 못했습니다. 키에 암호가 있으면 터미널에서 `ssh-add`를 먼저 실행하세요.",
                "Could not log in to '{alias}'. If your key has a passphrase, run `ssh-add` in a terminal first."
            )
        } else if has(&["could not resolve hostname"]) {
            text!(
                "SSH 별칭 {alias}의 주소를 찾지 못했습니다. ~/.ssh/config에 있는 Host 이름인지 확인하세요.",
                "The address of the SSH alias {alias} was not found. Check that it is a Host in ~/.ssh/config."
            )
        } else {
            let last = stderr.lines().last().unwrap_or("ssh exited");
            text!(
                "SSH 터널을 열지 못했습니다: {last}",
                "The SSH tunnel could not be opened: {last}"
            )
        },
    )
}

/// `Host` aliases a person can choose from, in the order they wrote them.
pub fn aliases() -> Vec<String> {
    dirs::home_dir()
        .and_then(|home| std::fs::read_to_string(home.join(".ssh/config")).ok())
        .map(|config| parse_aliases(&config))
        .unwrap_or_default()
}

fn parse_aliases(config: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in config.lines() {
        let mut words = line.split_whitespace();
        if !words
            .next()
            .is_some_and(|keyword| keyword.eq_ignore_ascii_case("host"))
        {
            continue;
        }
        for alias in words {
            let pattern = alias.contains(['*', '?', '!']);
            if !pattern && !found.iter().any(|known| known == alias) {
                found.push(alias.to_owned());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_skip_patterns_and_repeats() {
        assert_eq!(
            parse_aliases(
                "Host bastion db-*\n  HostName 10.0.0.1\nhost *\nHOST bastion staging\n# Host old\n"
            ),
            ["bastion", "staging"]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_login_says_what_to_do() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("ssh");
        std::fs::write(
            &program,
            "#!/bin/sh\necho 'me@host: Permission denied (publickey).' >&2\nexit 255\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = Tunnel::open_with(&program, "bastion", "db.internal", 5432)
            .await
            .err()
            .unwrap();
        assert!(error.text.en.contains("ssh-add"), "{error}");
        assert!(error.text.ko.contains("ssh-add"));
    }
}
