//! An AI tool, the real `dopedb mcp` command, the app's socket, the rules, a person's
//! decision and a database, all together.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use dopedb_core::ai::{Ai, Reach, RequestState};
use dopedb_core::app::{Agreed, App, Event, Password};
use dopedb_core::model::{AiAccess, Database, Environment, Target};
use dopedb_core::secrets::Secrets;
use dopedb_core::store::{ActivityFilter, Outcome, Store};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// What an AI tool does with the command it was given.
struct Tool {
    _child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    last_id: u64,
}

impl Tool {
    async fn start(name: &str, home: &Path, folder: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dopedb"))
            .arg("mcp")
            .current_dir(folder)
            .env("DOPEDB_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut tool = Self {
            stdin: child.stdin.take().unwrap(),
            lines: BufReader::new(child.stdout.take().unwrap()).lines(),
            _child: child,
            last_id: 0,
        };
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": name, "version": "1.2.3" },
        });
        let answer = tool.request("initialize", hello).await;
        assert_eq!(answer["result"]["serverInfo"]["name"], "dopedb");
        tool.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await;
        tool
    }

    async fn send(&mut self, message: Value) {
        self.stdin
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.last_id += 1;
        let message =
            json!({ "jsonrpc": "2.0", "id": self.last_id, "method": method, "params": params });
        self.send(message).await;
        let line = tokio::time::timeout(Duration::from_secs(20), self.lines.next_line());
        serde_json::from_str(&line.await.expect("no answer").unwrap().unwrap()).unwrap()
    }

    /// Call a tool. `Err` holds the text of a failed call.
    async fn call(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        let answer = self
            .request(
                "tools/call",
                json!({ "name": tool, "arguments": arguments }),
            )
            .await;
        let text = answer["result"]["content"][0]["text"]
            .as_str()
            .or_else(|| answer["error"]["message"].as_str())
            .unwrap_or_else(|| panic!("{answer}"))
            .to_owned();
        if answer["result"]["isError"] == false {
            Ok(text)
        } else {
            Err(text)
        }
    }
}

struct Desk {
    _folder: tempfile::TempDir,
    home: PathBuf,
    code: PathBuf,
    app: App,
    ai: Ai,
}

impl Desk {
    /// A project with three databases, and an app that answers AI tools.
    async fn open() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("home");
        let code = folder.path().join("shop");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(code.join(".git")).unwrap();
        let store = Store::open(&home.join("store.db")).await.unwrap();
        let app = App::with(store, Secrets::in_memory());
        let project = app.add_project("shop").await.unwrap();
        for (environment, access) in [
            (Environment::Development, AiAccess::ReadAndRequestWrites),
            (Environment::Staging, AiAccess::None),
            (Environment::Production, AiAccess::Read),
        ] {
            let path = folder
                .path()
                .join(format!("secret-{}.db", environment.key()));
            std::fs::write(&path, "").unwrap();
            let mut database =
                Database::new(project.id, environment, "main", Target::Sqlite { path });
            database.writes_locked = false;
            app.save_database(&database, Password::Keep).await.unwrap();
            let sql = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
                       INSERT INTO users (name) VALUES ('가'), ('나'), (NULL)";
            let draft = app.draft(database.id, sql, false).await.unwrap();
            let outcome = app
                .run(&draft, &Agreed::Typed("main".into()), &Default::default())
                .await;
            assert!(outcome.unwrap().error.is_none());
            database.ai_access = access;
            app.save_database(&database, Password::Keep).await.unwrap();
        }
        let ai = Ai::new(app.clone());
        let listener = ai.listen(&home).await.unwrap();
        let serving = ai.clone();
        tokio::spawn(async move { serving.serve(listener).await });
        Self {
            _folder: folder,
            home,
            code,
            app,
            ai,
        }
    }

    async fn allow(&self, environments: &[Environment], always: bool) {
        let place = until(&self.app, || {
            self.ai.asks().first().map(|ask| ask.place.clone())
        })
        .await;
        let project_id = self.app.store().projects().await.unwrap()[0].id;
        let reach = Reach {
            project_id,
            environments: environments.to_vec(),
        };
        self.ai.allow(&place, reach, always).await.unwrap();
    }
}

/// Wait for something on the app's side.
async fn until<T>(app: &App, found: impl Fn() -> Option<T>) -> T {
    let mut events = app.events();
    let waiting = async {
        loop {
            if let Some(found) = found() {
                return found;
            }
            let _: Result<Event, _> = events.recv().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .expect("nothing happened")
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_reads_at_once_and_writes_only_after_a_person_agrees() {
    let desk = Desk::open().await;
    let mut tool = Tool::start("claude-code", &desk.home, &desk.code).await;

    // The first call waits until a person has decided about the folder.
    let (list, ()) = tokio::join!(
        tool.call("list_databases", json!({})),
        desk.allow(&[Environment::Development, Environment::Staging], true),
    );
    let list = list.unwrap();
    assert!(
        list.contains("development/main (SQLite): read; writes with the person's approval"),
        "{list}"
    );
    // Staging is closed to AI tools, and production was not opened for this folder.
    assert!(
        !list.contains("staging") && !list.contains("production"),
        "{list}"
    );
    assert!(!list.contains("secret-"), "an address leaked: {list}");
    assert_eq!(desk.ai.sessions()[0].place.client_name(), "Claude Code");

    let schema = tool
        .call("describe_schema", json!({ "database": "development/main" }))
        .await
        .unwrap();
    assert!(
        schema.contains("users: id INTEGER PK, name TEXT"),
        "{schema}"
    );
    let rows = tool
        .call(
            "query",
            json!({ "database": "main", "sql": "SELECT * FROM users" }),
        )
        .await;
    assert_eq!(
        rows.unwrap(),
        "Columns: id integer, name text\n[1, \"가\"]\n[2, \"나\"]\n[3, null]\n3 rows.\n"
    );

    for (database, sql) in [
        ("production/main", "SELECT * FROM users"),
        ("staging/main", "SELECT * FROM users"),
        ("development/main", "DELETE FROM users"),
        ("development/main", "SELECT 1; DELETE FROM users"),
        ("development/main", "PRAGMA query_only = OFF"),
    ] {
        let refused = tool
            .call("query", json!({ "database": database, "sql": sql }))
            .await;
        assert!(refused.is_err(), "{database}: {sql}");
    }
    // A wrong argument says which one.
    let wrong = tool
        .call("query", json!({ "database": "main", "query": "SELECT 1" }))
        .await
        .unwrap_err();
    assert!(wrong.contains("sql"), "{wrong}");

    // Approved: runs, and the answer comes back to the same call.
    let sql = "UPDATE users SET name = 'x' WHERE id < 3; DELETE FROM users WHERE id = 3";
    let write = json!({ "database": "development/main", "sql": sql, "reason": "정리" });
    let (answer, ()) = tokio::join!(tool.call("execute", write.clone()), async {
        let request = until(&desk.app, || desk.ai.requests().pop()).await;
        assert_eq!(request.reason.as_deref(), Some("정리"));
        assert_eq!(request.matches, [Some(2), Some(1)]);
        assert_eq!(request.statements.len(), 2);
        desk.ai.approve(&request.id, &Agreed::Button).await.unwrap();
        assert!(
            desk.ai.approve(&request.id, &Agreed::Button).await.is_err(),
            "ran twice"
        );
    });
    let answer = answer.unwrap();
    assert!(
        answer.contains("Statement 1:\n2 rows changed.") && answer.contains("1 row changed."),
        "{answer}"
    );

    // Declined: nothing changes, and the AI hears why.
    let (answer, ()) = tokio::join!(tool.call("execute", write), async {
        let request = until(&desk.app, || desk.ai.requests().pop()).await;
        desk.ai.decline(&request.id, "나중에").await.unwrap();
    });
    assert!(answer.unwrap_err().contains("They said: 나중에"));
    let left = tool
        .call(
            "query",
            json!({ "database": "main", "sql": "SELECT count(*) FROM users" }),
        )
        .await;
    assert!(left.unwrap().contains("[2]"));

    // SQL no approval can unlock never reaches the person.
    let refused = tool
        .call(
            "execute",
            json!({ "database": "main", "sql": "DELETE FROM users; COMMIT" }),
        )
        .await;
    assert!(refused.is_err() && desk.ai.requests().is_empty());

    let filter = ActivityFilter {
        by_ai: Some(true),
        ..Default::default()
    };
    let activity = desk.app.store().activity(filter, 100).await.unwrap();
    assert!(
        activity
            .iter()
            .all(|entry| entry.client.as_deref() == Some("claude-code"))
    );
    let count = |outcome| {
        activity
            .iter()
            .filter(|entry| entry.outcome == outcome)
            .count()
    };
    assert_eq!((count(Outcome::Done), count(Outcome::Refused)), (3, 5));

    // A database that cannot be opened: the reason has its address, so the AI hears less.
    let databases = desk.app.store().databases().await.unwrap();
    let mut gone = databases
        .into_iter()
        .find(|database| database.environment == Environment::Development)
        .unwrap();
    gone.target = Target::Sqlite {
        path: desk.home.join("secret-gone.db"),
    };
    desk.app.save_database(&gone, Password::Keep).await.unwrap();
    let error = tool
        .call(
            "query",
            json!({ "database": "development/main", "sql": "SELECT 1" }),
        )
        .await
        .unwrap_err();
    assert!(
        error.contains("could not open") && !error.contains("secret-"),
        "{error}"
    );

    // The same tool in a folder inside is known; another tool has to be allowed first.
    let inside = desk.code.join("src");
    std::fs::create_dir_all(&inside).unwrap();
    let mut again = Tool::start("claude-code", &desk.home, &inside).await;
    again.call("list_databases", json!({})).await.unwrap();
    let mut other = Tool::start("codex-mcp-client", &desk.home, &desk.code).await;
    let (refused, ()) = tokio::join!(other.call("list_databases", json!({})), async {
        let ask = until(&desk.app, || desk.ai.asks().pop()).await;
        desk.ai.decline_place(&ask.place).await.unwrap();
    });
    assert!(refused.unwrap_err().contains("declined"));
    // It does not get to ask again and again.
    assert!(
        other
            .call("list_databases", json!({}))
            .await
            .unwrap_err()
            .contains("declined")
    );
    assert!(desk.ai.asks().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_follows_the_rules_of_the_moment_it_runs() {
    let desk = Desk::open().await;
    let databases = desk.app.store().databases().await.unwrap();
    let production = databases
        .iter()
        .find(|database| database.environment == Environment::Production);
    let mut production = production.unwrap().clone();
    production.ai_access = AiAccess::ReadAndRequestWrites;
    desk.app
        .save_database(&production, Password::Keep)
        .await
        .unwrap();
    let mut tool = Tool::start("claude-code", &desk.home, &desk.code).await;
    let (_, ()) = tokio::join!(
        tool.call("list_databases", json!({})),
        desk.allow(&[Environment::Production], false)
    );
    let write = json!({ "database": "production/main", "sql": "DELETE FROM users WHERE id = 1" });

    let (answer, ()) = tokio::join!(tool.call("execute", write.clone()), async {
        let request = until(&desk.app, || desk.ai.requests().pop()).await;
        // Production needs the name, from an AI's request as much as from the person's own.
        assert!(desk.ai.approve(&request.id, &Agreed::Button).await.is_err());
        assert!(
            desk.ai
                .approve(&request.id, &Agreed::Typed("mani".into()))
                .await
                .is_err()
        );
        assert_eq!(desk.ai.requests()[0].state, RequestState::Waiting);
        // Locked while it waited: the approval comes too late.
        desk.app
            .set_writes_locked(production.id, true)
            .await
            .unwrap();
        assert!(
            desk.ai
                .approve(&request.id, &Agreed::Typed("main".into()))
                .await
                .is_err()
        );
    });
    assert!(answer.unwrap_err().contains("changed after the request"));
    let refused = tool.call("execute", write.clone()).await.unwrap_err();
    assert!(refused.contains("locked"), "{refused}");
    desk.app
        .set_writes_locked(production.id, false)
        .await
        .unwrap();

    // The tool gives up on the call: the request disappears.
    tool.last_id += 1;
    let id = tool.last_id;
    let call = json!({ "name": "execute", "arguments": write });
    tool.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": call }))
        .await;
    until(&desk.app, || desk.ai.requests().pop()).await;
    tool.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id } })).await;
    until(&desk.app, || desk.ai.requests().is_empty().then_some(())).await;

    // The whole tool closes: the person may still be reading, so the request stays.
    let mut tool = Tool::start("claude-code", &desk.home, &desk.code).await;
    tool.send(json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": call }))
        .await;
    let request = until(&desk.app, || desk.ai.requests().pop()).await;
    drop(tool);
    until(&desk.app, || (desk.ai.sessions().len() < 2).then_some(())).await;
    desk.ai
        .approve(&request.id, &Agreed::Typed("main".into()))
        .await
        .unwrap();
    // Another session of the same tool in the same folder can ask what became of it.
    let mut tool = Tool::start("claude-code", &desk.home, &desk.code).await;
    let answer = tool
        .call("check_request", json!({ "request": request.id }))
        .await
        .unwrap();
    assert!(answer.contains("1 row changed."), "{answer}");

    // An AI that does not wait for its answers cannot bury the person.
    for id in 101..=110 {
        tool.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": call }))
            .await;
    }
    until(&desk.app, || (desk.ai.requests().len() == 10).then_some(())).await;
    let refused = tool.call("execute", write).await.unwrap_err();
    assert!(refused.contains("already wait"), "{refused}");
    assert_eq!(desk.ai.requests().len(), 10);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_app_an_ai_hears_what_to_do() {
    let folder = tempfile::tempdir().unwrap();
    let mut tool = Tool::start("claude-code", folder.path(), folder.path()).await;
    let answer = tool.call("list_databases", json!({})).await.unwrap_err();
    assert!(answer.contains("Ask the user to open DopeDB"), "{answer}");
}
