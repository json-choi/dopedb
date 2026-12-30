//! What DopeDB promises about a SQLite file.

mod support;

use std::time::{Duration, Instant};

use dopedb_core::ErrorKind;
use dopedb_core::browse::{Filter, Test, View, query};
use dopedb_core::catalog::{Kind, outline};
use dopedb_core::connect::Live;
use dopedb_core::exec::{Cell, Limits, run};
use dopedb_core::model::Target;
use dopedb_core::safety::policy::Mode;
use dopedb_core::safety::{Dialect, statements};
use support::{attempt, ok, rows, texts};
use tokio_util::sync::CancellationToken;

async fn open(folder: &tempfile::TempDir) -> Live {
    let path = folder.path().join("test.db");
    if !path.exists() {
        std::fs::write(&path, "").unwrap();
    }
    Live::open(&Target::Sqlite { path }, None).await.unwrap()
}

#[tokio::test]
async fn reads_never_write_and_writes_are_all_or_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let live = open(&folder).await;
    let results = ok(
        &live,
        "CREATE TABLE t (id INTEGER PRIMARY KEY, v);
         INSERT INTO t (v) VALUES (1), (2.5), ('한글'), (x'00ff'), (NULL);
         CREATE TRIGGER keep AFTER DELETE ON t BEGIN INSERT INTO t VALUES (old.id, old.v); SELECT 1; END;",
        Mode::Write,
    )
    .await;
    assert_eq!(
        results.iter().map(|r| r.affected).collect::<Vec<_>>(),
        [None, Some(5), None]
    );
    let result = &ok(&live, "SELECT v FROM t ORDER BY id", Mode::Read).await[0];
    let values: Vec<_> = result.rows.iter().map(|row| row[0].clone()).collect();
    assert_eq!(
        values,
        [
            Cell::Int(1),
            Cell::Float(2.5),
            Cell::Text("한글".into()),
            Cell::Bytes(vec![0, 255]),
            Cell::Null
        ]
    );
    assert_eq!(texts(result)[3], ["0x00FF"]);
    ok(
        &live,
        "CREATE TABLE typed (t TEXT, i INTEGER, b BLOB); INSERT INTO typed DEFAULT VALUES",
        Mode::Write,
    )
    .await;
    assert_eq!(
        rows(&live, "SELECT * FROM typed").await,
        [["NULL", "NULL", "NULL"]]
    );

    let other = folder.path().join("other.db");
    for sql in [
        "INSERT INTO t (v) VALUES (9)".to_owned(),
        "PRAGMA user_version = 5".to_owned(),
        "COMMIT; PRAGMA query_only = OFF; INSERT INTO t (v) VALUES (9)".to_owned(),
        format!(
            "COMMIT; ATTACH '{}' AS o; CREATE TABLE o.x (a)",
            other.display()
        ),
    ] {
        let mut script = statements("SELECT 1", live.engine);
        script[0].sql = sql.clone();
        let limits = Limits::PERSON;
        let outcome = run(
            &live,
            &script,
            Mode::Read,
            limits,
            &CancellationToken::new(),
        )
        .await;
        assert_eq!(
            rows(&live, "SELECT count(*) FROM t").await,
            [["5"]],
            "{sql}"
        );
        assert_eq!(rows(&live, "PRAGMA user_version").await, [["0"]], "{sql}");
        assert!(outcome.error.is_some(), "{sql}");
    }

    let outcome = attempt(
        &live,
        "DELETE FROM t; INSERT INTO nowhere VALUES (1)",
        Mode::Write,
    )
    .await;
    assert!(outcome.error.unwrap().text.en.starts_with("Statement 2: "));
    assert_eq!(rows(&live, "SELECT count(*) FROM t").await, [["5"]]);

    // Refuses a transaction, so it runs on its own.
    ok(&live, "VACUUM", Mode::Write).await;
    // SQLite would read an unfilled value as NULL and find nothing.
    let outcome = attempt(&live, "SELECT * FROM t WHERE id = ?", Mode::Read).await;
    assert_eq!(outcome.error.unwrap().kind, ErrorKind::Invalid);
}

#[tokio::test]
async fn an_endless_query_stops_when_asked() {
    let folder = tempfile::tempdir().unwrap();
    let live = open(&folder).await;
    let endless = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT ";
    let stop = CancellationToken::new();
    let stopper = stop.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        stopper.cancel();
    });
    let started = Instant::now();
    let script = statements(&format!("{endless}count(*) FROM n"), live.engine);
    let outcome = run(&live, &script, Mode::Read, Limits::PERSON, &stop).await;
    assert_eq!(outcome.error.unwrap().kind, ErrorKind::Cancelled);

    // The limit ends a query that never would.
    let result = &ok(&live, &format!("{endless}i FROM n"), Mode::Read).await[0];
    assert!(result.truncated);
    assert_eq!(result.rows.len(), Limits::PERSON.rows);
    // Closing waits for the thread behind each connection, so it proves they stopped.
    live.close().await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn a_file_that_is_no_database_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("notes.txt");
    std::fs::write(&path, "just some notes that are not a database at all").unwrap();
    let error = Live::open(&Target::Sqlite { path: path.clone() }, None)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind, ErrorKind::Connect);
    std::fs::remove_file(&path).unwrap();
    let error = Live::open(&Target::Sqlite { path: path.clone() }, None)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind, ErrorKind::Connect);
    assert!(!path.exists());
}

#[tokio::test]
async fn the_catalog_lists_keys_indexes_and_relations() {
    let folder = tempfile::tempdir().unwrap();
    let live = open(&folder).await;
    let (empty, _) = outline(&live).await.unwrap();
    assert!(empty.tables.is_empty());
    ok(
        &live,
        "CREATE TABLE parent (a, b TEXT, PRIMARY KEY (b, a)) WITHOUT ROWID;
         CREATE TABLE child (id INTEGER PRIMARY KEY, x, y TEXT NOT NULL DEFAULT 'q', up INTEGER REFERENCES child (id),
                             twice AS (id * 2), UNIQUE (y, x), FOREIGN KEY (y, x) REFERENCES parent ON DELETE CASCADE);
         CREATE INDEX some ON child (lower(y)) WHERE x > 1;
         CREATE VIEW both AS SELECT * FROM child;
         CREATE TRIGGER t AFTER INSERT ON child BEGIN SELECT 1; END;
         INSERT INTO parent VALUES (1, 'b'), ('1', 'c'), (2, 'd')",
        Mode::Write,
    )
    .await;
    // The outline of an open connection follows a change made on another one.
    let (found, details) = outline(&live).await.unwrap();
    let names: Vec<_> = found
        .tables
        .iter()
        .map(|table| (table.name.name.as_str(), table.kind))
        .collect();
    assert_eq!(
        names,
        [
            ("both", Kind::View),
            ("child", Kind::Table),
            ("parent", Kind::Table)
        ]
    );
    let [_, child, parent] = &details[..] else {
        panic!()
    };
    assert_eq!(parent.primary_key(), ["b", "a"]);
    assert_eq!(parent.referenced_by.len(), 1);
    assert_eq!(child.foreign_keys.len(), 2);
    assert_eq!(child.referenced_by.len(), 1);
    let to_parent = &parent.referenced_by[0];
    assert_eq!(
        (
            to_parent.columns.join(","),
            to_parent.other_columns.join(",")
        ),
        ("y,x".into(), "b,a".into())
    );
    assert_eq!(to_parent.actions, "ON DELETE CASCADE");
    let indexes: Vec<_> = child
        .indexes
        .iter()
        .map(|index| (index.on.as_str(), index.unique))
        .collect();
    assert_eq!(
        indexes,
        [("(lower(y)) WHERE x > 1", false), ("(y, x)", true)]
    );
    assert_eq!(child.columns[4].generated.as_deref(), Some("GENERATED"));
    assert_eq!(child.triggers.len(), 1);

    // A column without a type holds numbers and text side by side.
    let view = View {
        filters: vec![Filter {
            column: "a".into(),
            test: Test::Is,
            value: "1".into(),
        }],
        ..View::default()
    };
    let sql = query(
        Dialect::Sqlite,
        parent.name.as_ref().unwrap(),
        parent,
        &view,
        Some(200),
    );
    assert_eq!(rows(&live, &sql).await, [["1", "b"], ["1", "c"]]);
}
