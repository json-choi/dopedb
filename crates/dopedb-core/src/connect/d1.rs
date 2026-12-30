//! Cloudflare D1, through the person's own Wrangler.
//!
//! DopeDB never holds a Cloudflare token. It runs the `wrangler` the person already
//! logged in with, and hands it the SQL through standard input so the text does not
//! show up in the computer's process list.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::Deserialize;
use serde_json::{Map, Value};
use tokio::io::AsyncWriteExt as _;

use crate::error::{Error, ErrorKind, Result};
use crate::process::{find, quiet};
use crate::text;
use crate::text::Text;

/// Reads its arguments from standard input, then becomes Wrangler.
const BRIDGE: &str = "const r=JSON.parse(require('fs').readFileSync(0,'utf8'));process.argv=[process.execPath,r.entry,...r.args];require('module').runMain();";

/// Where Wrangler's program is inside its package.
const ENTRY: &str = "wrangler-dist/cli.js";

pub(crate) struct D1 {
    wrangler: Wrangler,
    account_id: String,
    database: String,
    /// `--remote`, or `--local` in tests.
    place: &'static str,
}

/// What one statement returned.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Answer {
    #[serde(default)]
    pub(crate) results: Vec<Map<String, Value>>,
    #[serde(default)]
    pub(crate) meta: Meta,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Meta {
    pub(crate) changes: Option<u64>,
}

impl D1 {
    pub(super) async fn open(account_id: &str, database_id: &str) -> Result<Self> {
        let d1 = Self {
            wrangler: Wrangler::find(neutral_folder()?).await?,
            account_id: account_id.to_owned(),
            database: database_id.to_owned(),
            place: "--remote",
        };
        // Checks the login, the permission and the ID before the first real query.
        d1.run("SELECT 1").await?;
        Ok(d1)
    }

    /// Run one statement.
    pub(crate) async fn run(&self, sql: &str) -> Result<Answer> {
        let answers = self.run_all(sql).await?;
        Ok(answers.into_iter().next().unwrap_or_default())
    }

    /// Run statements separated by semicolons, with one answer for each.
    pub(crate) async fn run_all(&self, sql: &str) -> Result<Vec<Answer>> {
        let args = [
            "d1",
            "execute",
            &self.database,
            self.place,
            "--json",
            "--command",
            sql,
        ];
        self.wrangler.json(&args, Some(&self.account_id)).await
    }
}

/// A Cloudflare account the person's Wrangler can use.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Account {
    pub id: String,
    pub name: String,
}

/// A D1 database in one account.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RemoteDatabase {
    #[serde(rename = "uuid")]
    pub id: String,
    pub name: String,
}

/// The accounts to choose from when adding a D1 database.
pub async fn accounts() -> Result<Vec<Account>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Login {
        logged_in: bool,
        #[serde(default)]
        accounts: Vec<Account>,
    }
    let login: Login = Wrangler::find(neutral_folder()?)
        .await?
        .json(&["whoami", "--json"], None)
        .await?;
    if login.logged_in {
        Ok(login.accounts)
    } else {
        Err(not_logged_in())
    }
}

/// The D1 databases of one account.
pub async fn databases(account_id: &str) -> Result<Vec<RemoteDatabase>> {
    Wrangler::find(neutral_folder()?)
        .await?
        .json(&["d1", "list", "--json"], Some(account_id))
        .await
}

/// Wrangler reads a project file from the folder it starts in, so start it in one
/// that never has any.
fn neutral_folder() -> Result<PathBuf> {
    let folder = dopedb_ipc::data_dir().ok_or_else(|| {
        Error::local(text!(
            "사용자 폴더를 찾지 못했습니다.",
            "The user's folder was not found."
        ))
    })?;
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

struct Wrangler {
    node: PathBuf,
    entry: PathBuf,
    folder: PathBuf,
}

impl Wrangler {
    async fn find(folder: PathBuf) -> Result<Self> {
        let node = find("node").await;
        let entry = find("wrangler").await.as_deref().and_then(entry_point);
        match (node, entry) {
            (Some(node), Some(entry)) => Ok(Self {
                node,
                entry,
                folder,
            }),
            (None, _) => Err(Error::connect(text!(
                "Cloudflare D1에 연결하려면 Node.js와 Wrangler가 필요합니다. Node.js를 설치한 뒤 터미널에서 ‘npm install -g wrangler’를 실행하세요.",
                "Cloudflare D1 needs Node.js and Wrangler. Install Node.js, then run “npm install -g wrangler” in a terminal."
            ))),
            (_, None) => Err(Error::connect(text!(
                "Cloudflare D1에 연결하려면 Wrangler가 필요합니다. 터미널에서 ‘npm install -g wrangler’를 실행하세요.",
                "Cloudflare D1 needs Wrangler. Run “npm install -g wrangler” in a terminal."
            ))),
        }
    }

    async fn json<T: for<'a> Deserialize<'a>>(
        &self,
        args: &[&str],
        account_id: Option<&str>,
    ) -> Result<T> {
        let mut command = quiet(&self.node).await;
        command
            .args(["--eval", BRIDGE])
            .current_dir(&self.folder)
            .env("NO_COLOR", "1")
            .env("WRANGLER_SEND_METRICS", "false")
            .stdin(Stdio::piped());
        if let Some(account_id) = account_id {
            command.env("CLOUDFLARE_ACCOUNT_ID", account_id);
        }
        let mut child = command.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            let request = serde_json::json!({ "entry": self.entry, "args": args });
            stdin.write_all(request.to_string().as_bytes()).await?;
        }
        let output = child.wait_with_output().await?;
        let answer: Option<Value> = serde_json::from_slice(&output.stdout).ok();
        if let Some(answer) = answer {
            if let Some(error) = answer.get("error") {
                return Err(explain(&error_text(error)));
            }
            if let Ok(answer) = serde_json::from_value(answer) {
                return Ok(answer);
            }
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(explain(stderr.trim()))
    }
}

/// `{"text": …, "notes": [{"text": …}]}`, where the notes hold the database's own
/// message whenever there are any.
fn error_text(error: &Value) -> String {
    let text = |value: &Value| value.get("text").and_then(Value::as_str).map(str::to_owned);
    let notes: Vec<String> = error
        .get("notes")
        .and_then(Value::as_array)
        .map(|notes| notes.iter().filter_map(text).collect())
        .unwrap_or_default();
    if !notes.is_empty() {
        return notes.join("\n");
    }
    text(error)
        .or_else(|| error.as_str().map(str::to_owned))
        .unwrap_or_else(|| error.to_string())
}

fn explain(message: &str) -> Error {
    let lower = message.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));
    if has(&[
        "not logged in",
        "wrangler login",
        "cloudflare_api_token",
        "authentication error",
        "invalid access token",
    ]) {
        return not_logged_in();
    }
    let sqlite = lower.contains("sqlite_");
    // `no such column: nope at offset 7: SQLITE_ERROR` counts bytes from zero. Whoever
    // knows the SQL turns this into characters.
    let position = lower.split_once(" at offset ").and_then(|(_, rest)| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<usize>().ok().map(|offset| offset + 1)
    });
    let message = message
        .split(" at offset ")
        .next()
        .unwrap_or(message)
        .trim_end_matches(": SQLITE_ERROR")
        .trim();
    let message = if message.is_empty() {
        "Wrangler ended without an answer"
    } else {
        message
    };
    Error::new(
        if sqlite {
            ErrorKind::Server
        } else {
            ErrorKind::Connect
        },
        Text::same(message),
    )
    .at(position)
}

fn not_logged_in() -> Error {
    Error::connect(text!(
        "Wrangler가 Cloudflare에 로그인돼 있지 않습니다. 터미널에서 `wrangler login`을 실행하세요.",
        "Wrangler is not logged in to Cloudflare. Run `wrangler login` in a terminal."
    ))
}

/// Find Wrangler's package from the program on the search path.
fn entry_point(program: &Path) -> Option<PathBuf> {
    let real = dunce::canonicalize(program).ok()?;
    // Most installers link the program straight into the package.
    if let Some(entry) = real
        .ancestors()
        .map(|folder| folder.join(ENTRY))
        .find(|entry| entry.is_file())
    {
        return Some(entry);
    }
    // The others put a small script there and keep the package nearby.
    let folder = program.parent()?;
    let mut packages = vec![
        // npm on Windows
        folder.join("node_modules/wrangler"),
        // Volta
        folder.join("../tools/image/packages/wrangler/lib/node_modules/wrangler"),
    ];
    // pnpm: global/<layout version>/node_modules
    if let Ok(layouts) = std::fs::read_dir(folder.join("global")) {
        packages.extend(
            layouts
                .flatten()
                .map(|layout| layout.path().join("node_modules/wrangler")),
        );
    }
    packages
        .into_iter()
        .map(|package| package.join(ENTRY))
        .find(|entry| entry.is_file())
}

#[cfg(test)]
impl D1 {
    /// A database that only exists in `folder`, for tests that run Wrangler.
    pub(crate) async fn local(folder: &Path) -> Result<Self> {
        std::fs::write(
            folder.join("wrangler.toml"),
            "name = \"check\"\ncompatibility_date = \"2026-01-01\"\n[[d1_databases]]\nbinding = \"DB\"\ndatabase_name = \"check\"\ndatabase_id = \"00000000-0000-4000-8000-000000000000\"\n",
        )?;
        Ok(Self {
            wrangler: Wrangler::find(folder.to_owned()).await?,
            account_id: "0".repeat(32),
            database: "check".to_owned(),
            place: "--local",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_keep_the_message_a_person_can_act_on() {
        let api: Value = serde_json::from_str(
            r#"{"text":"A request to the Cloudflare API (/accounts/x/d1/database/y/query) failed.","notes":[{"text":"no such column: nope at offset 7: SQLITE_ERROR [code: 7500]"}]}"#,
        )
        .unwrap();
        let error = explain(&error_text(&api));
        assert_eq!(error.text.en, "no such column: nope");
        assert_eq!(error.position, Some(8));
        assert_eq!(error.kind, ErrorKind::Server);

        let error = explain(
            "In a non-interactive environment, it's necessary to set a CLOUDFLARE_API_TOKEN environment variable for wrangler to work.",
        );
        assert!(error.text.en.contains("wrangler login"));
    }

    #[test]
    fn the_package_is_found_through_a_link_or_beside_a_script() {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("lib/node_modules/wrangler");
        std::fs::create_dir_all(package.join("wrangler-dist")).unwrap();
        std::fs::create_dir_all(package.join("bin")).unwrap();
        std::fs::write(package.join(ENTRY), "").unwrap();
        std::fs::write(package.join("bin/wrangler.js"), "").unwrap();
        let entry = dunce::canonicalize(package.join(ENTRY)).unwrap();
        assert_eq!(entry_point(&package.join("bin/wrangler.js")), Some(entry));

        // pnpm writes a script instead of a link.
        let home = root.path().join("pnpm");
        let package = home.join("global/5/node_modules/wrangler/wrangler-dist");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("cli.js"), "").unwrap();
        std::fs::write(home.join("wrangler"), "#!/bin/sh\n").unwrap();
        assert_eq!(
            entry_point(&home.join("wrangler")),
            Some(package.join("cli.js"))
        );
    }
}
