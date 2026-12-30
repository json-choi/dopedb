//! A private PostgreSQL server for one test, and short ways to run SQL.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dopedb_core::connect::Live;
use dopedb_core::exec::{Limits, Outcome, ResultSet, run};
use dopedb_core::model::{Server, Target, Tls};
use dopedb_core::safety::policy::Mode;
use dopedb_core::safety::statements;
use tokio_util::sync::CancellationToken;

pub const PASSWORD: &str = "p@ss/w:rd 한글";

pub struct Postgres {
    folder: tempfile::TempDir,
    bin: PathBuf,
    port: u16,
}

impl Postgres {
    pub fn start(settings: &str) -> Self {
        let bin = bin();
        let folder = tempfile::tempdir().unwrap();
        let password = folder.path().join("password");
        std::fs::write(&password, PASSWORD).unwrap();
        let data = folder.path().join("data");
        call(
            Command::new(bin.join("initdb"))
                .arg("--pgdata")
                .arg(&data)
                .arg("--pwfile")
                .arg(&password)
                .args([
                    "--username=owner",
                    "--auth=scram-sha-256",
                    "--encoding=UTF8",
                ])
                .args(["--locale=C", "--no-sync", "--no-instructions"]),
        );
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .unwrap()
            .port();
        let mut options =
            format!("-p {port} -h 127.0.0.1 -c fsync=off -c unix_socket_directories=''");
        options.push_str(settings);
        call(
            Command::new(bin.join("pg_ctl"))
                .arg("--pgdata")
                .arg(&data)
                .arg("--log")
                .arg(folder.path().join("log"))
                .args(["--wait", "--options", &options, "start"]),
        );
        Self { folder, bin, port }
    }

    pub fn target(&self) -> Target {
        Target::Postgres(Server {
            host: "127.0.0.1".into(),
            port: self.port,
            database: "postgres".into(),
            username: "owner".into(),
            tls: Tls::Prefer,
            ..Server::default()
        })
    }

    pub async fn open(&self) -> Live {
        Live::open(&self.target(), Some(PASSWORD)).await.unwrap()
    }
}

impl Drop for Postgres {
    fn drop(&mut self) {
        let _ = Command::new(self.bin.join("pg_ctl"))
            .arg("--pgdata")
            .arg(self.folder.path().join("data"))
            .args(["--mode=immediate", "stop"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn call(command: &mut Command) {
    // The server inherits the output, so a pipe would never close. On macOS it does not
    // start at all without a locale.
    let status = command
        .env("LC_ALL", "C")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "{command:?} failed");
}

/// The newest PostgreSQL that can create a server, from `PG_BIN` or a usual place.
fn bin() -> PathBuf {
    if let Some(bin) = std::env::var_os("PG_BIN") {
        return bin.into();
    }
    let mut found: Vec<PathBuf> = std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .collect();
    for root in ["/opt/homebrew/opt", "/usr/local/opt", "/usr/lib/postgresql"] {
        let mut installed: Vec<PathBuf> = std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join("bin"))
            .collect();
        installed.sort();
        found.extend(installed.into_iter().rev());
    }
    found
        .into_iter()
        // A client-only package also has `initdb`, but no server to go with it.
        .find(|bin| {
            ["initdb", "pg_ctl", "postgres"]
                .iter()
                .all(|name| is_file(bin, name))
        })
        .expect("these tests need PostgreSQL 14 or later with initdb; set PG_BIN to its bin folder")
}

fn is_file(folder: &Path, name: &str) -> bool {
    folder.join(name).is_file() || folder.join(format!("{name}.exe")).is_file()
}

pub async fn attempt(live: &Live, sql: &str, mode: Mode) -> Outcome {
    let script = statements(sql, live.engine);
    run(
        live,
        &script,
        mode,
        Limits::PERSON,
        &CancellationToken::new(),
    )
    .await
}

/// Run a script that has to work.
pub async fn ok(live: &Live, sql: &str, mode: Mode) -> Vec<ResultSet> {
    let outcome = attempt(live, sql, mode).await;
    assert!(outcome.error.is_none(), "{sql}: {:?}", outcome.error);
    outcome.results
}

/// The rows of the last result as text.
pub async fn rows(live: &Live, sql: &str) -> Vec<Vec<String>> {
    texts(ok(live, sql, Mode::Read).await.last().unwrap())
}

pub fn texts(result: &ResultSet) -> Vec<Vec<String>> {
    result
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| {
                    cell.text()
                        .map_or_else(|| "NULL".into(), |text| text.into_owned())
                })
                .collect()
        })
        .collect()
}
