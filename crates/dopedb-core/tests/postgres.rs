//! What DopeDB promises about a real PostgreSQL server.

mod support;

use std::time::{Duration, Instant};

use dopedb_core::ErrorKind;
use dopedb_core::browse::{Filter, Sort, Test, View, query};
use dopedb_core::catalog::{Kind, detail, outline};
use dopedb_core::connect::Live;
use dopedb_core::exec::{Cell, Limits, export_csv, run};
use dopedb_core::model::Target;
use dopedb_core::safety::policy::Mode;
use dopedb_core::safety::{Dialect, Effect, statements};
use support::{PASSWORD, Postgres, attempt, ok, rows, texts};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn values_look_as_the_server_prints_them() {
    let server = Postgres::start(" -c timezone=Asia/Seoul -c log_timezone=Asia/Seoul");
    let live = server.open().await;
    assert!(live.version.starts_with("PostgreSQL "), "{}", live.version);

    ok(
        &live,
        "CREATE TYPE mood AS ENUM ('calm', '설렘')",
        Mode::Write,
    )
    .await;
    let result = &ok(
        &live,
        "SELECT 9007199254740993::int8, 0.1::float4, 1e300::float8, 12345678901234567890.123456789012345678901234567890::numeric,
                true, NULL::int, '{\"b\": 1, \"a\": 12345678901234567890}'::json, '설렘'::mood, ARRAY['a', NULL, 'b c'],
                int4multirange('[1,3)', '[5,6)'), 'infinity'::timestamptz, timestamptz '2026-01-02 03:04:05.6+00',
                interval '1 year 2 days 03:04:05', '\\x00ff'::bytea, 'NaN'::float8, 'a=>1'::text, '10.0.0.1/8'::inet",
        Mode::Read,
    )
    .await[0];
    let expected = [
        "9007199254740993",
        "0.1",
        "1e+300",
        "12345678901234567890.123456789012345678901234567890",
        "true",
        "NULL",
        "{\"b\": 1, \"a\": 12345678901234567890}",
        "설렘",
        "{a,NULL,\"b c\"}",
        "{[1,3),[5,6)}",
        "infinity",
        // The server's own time zone, as every other client of it would see.
        "2026-01-02 12:04:05.6+09",
        "1 year 2 days 03:04:05",
        "\\x00ff",
        "NaN",
        "a=>1",
        "10.0.0.1/8",
    ];
    assert_eq!(texts(result)[0], expected);
    assert_eq!(result.rows[0][0], Cell::Int(9_007_199_254_740_993));
    assert_eq!(result.columns[4].type_name, "bool");

    // A setting on the database wins over the configuration, as in any session.
    ok(
        &live,
        "ALTER DATABASE postgres SET timezone TO 'America/New_York'",
        Mode::Write,
    )
    .await;
    let live = server.open().await;
    assert_eq!(rows(&live, "SHOW timezone").await, [["America/New_York"]]);
    // The one setting that would make the server read SQL differently than DopeDB does.
    ok(
        &live,
        "ALTER DATABASE postgres SET standard_conforming_strings TO off",
        Mode::Write,
    )
    .await;
    let live = server.open().await;
    assert_eq!(rows(&live, "SELECT '\\', 'a'").await, [["\\", "a"]]);

    // No rows still means columns.
    let empty = &ok(
        &live,
        "SELECT 1 AS one, 'calm'::mood AS feeling WHERE false",
        Mode::Read,
    )
    .await[0];
    assert_eq!(empty.columns.len(), 2);
    assert_eq!(empty.columns[1].type_name, "mood");
}

#[tokio::test]
async fn a_read_cannot_change_anything_whatever_the_sql_claims() {
    let server = Postgres::start("");
    let live = server.open().await;
    ok(
        &live,
        "CREATE TABLE t (id int PRIMARY KEY); INSERT INTO t VALUES (1), (2);
         CREATE FUNCTION wipe() RETURNS int LANGUAGE sql AS 'DELETE FROM t RETURNING id'",
        Mode::Write,
    )
    .await;

    // The parser sees a harmless query; the server knows better.
    let outcome = attempt(&live, "SELECT wipe()", Mode::Read).await;
    assert_eq!(outcome.error.unwrap().kind, ErrorKind::NeedsWrite);

    // Even if the safety rules were fooled into calling these a read.
    for sql in [
        "DELETE FROM t",
        "DROP TABLE t",
        "COMMIT; DELETE FROM t",
        "SELECT 1; COMMIT; BEGIN READ WRITE; DELETE FROM t; COMMIT",
        "ROLLBACK; DELETE FROM t",
        "SET TRANSACTION READ WRITE",
    ] {
        let mut script = statements("SELECT 1", live.engine);
        script[0].sql = sql.into();
        assert_eq!(script[0].analysis.effect, Effect::Read);
        let limits = Limits::PERSON;
        let outcome = run(
            &live,
            &script,
            Mode::Read,
            limits,
            &CancellationToken::new(),
        )
        .await;
        assert!(outcome.error.is_some(), "{sql}");
    }
    // Settings of one run reach neither the next run nor its transaction.
    ok(
        &live,
        "SET default_transaction_read_only = off; SET search_path = nowhere; SELECT 1",
        Mode::Read,
    )
    .await;
    for _ in 0..6 {
        assert_eq!(rows(&live, "SELECT count(*) FROM t").await, [["2"]]);
        assert_eq!(rows(&live, "SHOW transaction_read_only").await, [["on"]]);
    }
    // `VACUUM` says "not in a transaction" instead of "read-only".
    let mut script = statements("VACUUM t", live.engine);
    script[0].analysis.effect = Effect::Unknown;
    let outcome = run(
        &live,
        &script,
        Mode::Read,
        Limits::PERSON,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(outcome.error.unwrap().kind, ErrorKind::NeedsWrite);
}

#[tokio::test]
async fn a_write_happens_completely_or_not_at_all() {
    let server = Postgres::start("");
    let live = server.open().await;
    let results = ok(
        &live,
        "CREATE TABLE t (id int PRIMARY KEY, name text);
         INSERT INTO t VALUES (1, 'a'), (2, 'b');
         UPDATE t SET name = 'c' WHERE id = 2 RETURNING id, name",
        Mode::Write,
    )
    .await;
    assert_eq!(results[1].affected, Some(2));
    assert_eq!(texts(&results[2]), [["2", "c"]]);

    let sql = "DELETE FROM t;\nINSERT INTO t VALUES (1, 'x');\nINSERT INTO t VALUES (3, nope)";
    let outcome = attempt(&live, sql, Mode::Write).await;
    let error = outcome.error.unwrap();
    assert!(outcome.results.is_empty());
    assert_eq!(error.code.as_deref(), Some("42703"));
    assert_eq!(error.position, Some(sql.find("nope").unwrap() + 1));
    assert!(error.text.en.starts_with("Statement 3: "), "{error}");
    assert_eq!(rows(&live, "SELECT count(*) FROM t").await, [["2"]]);

    // A constraint that is only checked at the end also undoes everything.
    ok(
        &live,
        "CREATE TABLE child (t_id int REFERENCES t DEFERRABLE INITIALLY DEFERRED)",
        Mode::Write,
    )
    .await;
    let outcome = attempt(&live, "INSERT INTO child VALUES (99)", Mode::Write).await;
    assert_eq!(outcome.error.unwrap().code.as_deref(), Some("23503"));
    assert_eq!(rows(&live, "SELECT count(*) FROM child").await, [["0"]]);

    // Statements that refuse a transaction still work on their own.
    ok(&live, "VACUUM t", Mode::Write).await;
    ok(
        &live,
        "CREATE INDEX CONCURRENTLY t_name ON t (name)",
        Mode::Write,
    )
    .await;
    let outcome = attempt(
        &live,
        "INSERT INTO t VALUES (5, 'e'); VACUUM t",
        Mode::Write,
    )
    .await;
    assert_eq!(outcome.error.unwrap().code.as_deref(), Some("25001"));
    assert_eq!(rows(&live, "SELECT count(*) FROM t").await, [["2"]]);

    // Nothing holds those together, so what they leave behind is said.
    ok(
        &live,
        "CREATE PROCEDURE half() LANGUAGE plpgsql AS
         'BEGIN INSERT INTO t VALUES (7, null); COMMIT; INSERT INTO t VALUES (7, null); END'",
        Mode::Write,
    )
    .await;
    for (sql, kind) in [
        ("CALL half()", ErrorKind::PartlyDone),
        (
            "CREATE UNIQUE INDEX CONCURRENTLY once ON t ((id > 0))",
            ErrorKind::PartlyDone,
        ),
        ("VACUUM nowhere", ErrorKind::Server),
        ("DROP DATABASE nowhere", ErrorKind::Server),
    ] {
        let outcome = attempt(&live, sql, Mode::Write).await;
        assert_eq!(outcome.error.unwrap().kind, kind, "{sql}");
    }
    assert_eq!(rows(&live, "SELECT count(*) FROM t").await, [["3"]]);
}

#[tokio::test]
async fn stopping_a_run_also_stops_the_server() {
    let server = Postgres::start("");
    let live = server.open().await;
    ok(&live, "CREATE TABLE t (id int)", Mode::Write).await;
    let running = "SELECT count(*) FROM pg_stat_activity
                   WHERE state <> 'idle' AND pid <> pg_backend_pid() AND application_name = 'DopeDB'";

    for (sql, mode) in [
        ("SELECT pg_sleep(60)", Mode::Read),
        ("INSERT INTO t SELECT 1 FROM pg_sleep(60)", Mode::Write),
    ] {
        let stop = CancellationToken::new();
        let stopper = stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stopper.cancel();
        });
        let started = Instant::now();
        let script = statements(sql, live.engine);
        let outcome = run(&live, &script, mode, Limits::PERSON, &stop).await;
        assert_eq!(outcome.error.unwrap().kind, ErrorKind::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(5));
        settle(&live, running).await;
    }
    assert_eq!(rows(&live, "SELECT count(*) FROM t").await, [["0"]]);

    let limits = Limits {
        time: Some(Duration::from_millis(300)),
        ..Limits::AI
    };
    let script = statements("SELECT pg_sleep(60)", live.engine);
    let outcome = run(
        &live,
        &script,
        Mode::Read,
        limits,
        &CancellationToken::new(),
    )
    .await;
    let kind = outcome.error.unwrap().kind;
    assert!(
        matches!(kind, ErrorKind::TimedOut | ErrorKind::Server),
        "{kind:?}"
    );

    // A huge result stops at the limit, for the server as well, and the script goes on.
    let started = Instant::now();
    let results = ok(
        &live,
        "SELECT n, repeat('x', 200) FROM generate_series(1, 50000000) AS n; SELECT 'next'",
        Mode::Read,
    )
    .await;
    assert!(results[0].truncated);
    assert_eq!(results[0].rows.len(), Limits::PERSON.rows);
    assert_eq!(texts(&results[1]), [["next"]]);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    settle(&live, running).await;
}

async fn settle(live: &Live, running: &str) {
    for _ in 0..50 {
        if rows(live, running).await == [["0"]] {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the server is still running a stopped query");
}

#[tokio::test]
async fn connecting_leaves_the_server_as_it_was() {
    let server = Postgres::start("");
    let before = server.open().await;
    ok(
        &before,
        "CREATE ROLE app LOGIN; CREATE TABLE t (id int); GRANT SELECT ON t TO app;
         ALTER DEFAULT PRIVILEGES GRANT SELECT ON TABLES TO app",
        Mode::Write,
    )
    .await;
    let state = "SELECT (SELECT string_agg(r::text, ',' ORDER BY oid) FROM pg_authid r),
                        (SELECT string_agg(m::text, ',' ORDER BY oid) FROM pg_auth_members m),
                        (SELECT string_agg(d::text, ',' ORDER BY oid) FROM pg_default_acl d),
                        (SELECT string_agg(n::text, ',' ORDER BY oid) FROM pg_namespace n),
                        (SELECT string_agg(c.relname || c.relowner || coalesce(c.relacl::text, ''), ',' ORDER BY oid) FROM pg_class c),
                        (SELECT string_agg(s::text, ',') FROM pg_db_role_setting s)";
    let first = rows(&before, state).await;
    let again = server.open().await;
    ok(&again, "SELECT * FROM t", Mode::Read).await;
    ok(&again, "INSERT INTO t VALUES (1)", Mode::Write).await;
    again.close().await;
    assert_eq!(rows(&before, state).await, first);
}

#[tokio::test]
async fn a_failed_connection_says_which_part_failed() {
    let server = Postgres::start("");
    let open = async |target: &Target, password| Live::open(target, password).await.err().unwrap();
    let mut target = server.target();

    assert_eq!(open(&target, Some("wrong")).await.kind, ErrorKind::Login);
    assert_eq!(open(&target, None).await.kind, ErrorKind::Login);

    let Target::Postgres(address) = &mut target else {
        unreachable!()
    };
    address.database = "nowhere".into();
    let error = open(&target, Some(PASSWORD)).await;
    assert_eq!(error.kind, ErrorKind::Connect);
    assert!(error.text.en.contains("nowhere"), "{error}");

    let Target::Postgres(address) = &mut target else {
        unreachable!()
    };
    address.port = 1;
    let started = Instant::now();
    let error = open(&target, Some(PASSWORD)).await;
    assert!(error.text.en.contains("127.0.0.1:1"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn an_export_has_every_row_and_a_stopped_one_leaves_no_file() {
    let server = Postgres::start("");
    let live = server.open().await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("rows.csv");
    let script = statements(
        "SELECT n AS \"번호\", CASE WHEN n = 2 THEN NULL ELSE 'a,\"b\"' END AS t FROM generate_series(1, 5000) AS n",
        live.engine,
    );
    let count = export_csv(&live, &script[0], &file, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(count, 5000);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("\u{feff}번호,t\n1,\"a,\"\"b\"\"\"\n2,\n"),
        "{}",
        &text[..60]
    );
    assert_eq!(text.lines().count(), 5001);

    let stopped = CancellationToken::new();
    stopped.cancel();
    let other = folder.path().join("other.csv");
    assert!(
        export_csv(&live, &script[0], &other, &stopped)
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn the_catalog_describes_tables_well_enough_to_recreate_them() {
    let server = Postgres::start("");
    let live = server.open().await;
    ok(
        &live,
        r#"CREATE TYPE mood AS ENUM ('calm', 'it''s ok');
        CREATE TABLE parent (a int, b int, label text COLLATE "C" DEFAULT 'x;y', PRIMARY KEY (b, a));
        CREATE TABLE "Child 표" (
            id bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
            "userId" int NOT NULL, b int NOT NULL, feeling mood NOT NULL DEFAULT 'calm', moods mood[],
            price numeric(12, 2) CHECK (price > 0), total numeric GENERATED ALWAYS AS (price * 2) STORED,
            boss bigint REFERENCES "Child 표", during tstzrange,
            CONSTRAINT to_parent FOREIGN KEY ("userId", b) REFERENCES parent (a, b) ON DELETE CASCADE DEFERRABLE,
            CONSTRAINT apart EXCLUDE USING gist (during WITH &&)
        );
        COMMENT ON TABLE "Child 표" IS '아이''들';
        COMMENT ON COLUMN "Child 표"."userId" IS 'who';
        CREATE UNIQUE INDEX child_price ON "Child 표" (price DESC, lower("userId"::text)) WHERE price > 10;
        CREATE FUNCTION nothing() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN new; END';
        CREATE TRIGGER t BEFORE INSERT ON "Child 표" FOR EACH ROW EXECUTE FUNCTION nothing();
        CREATE VIEW cheap AS SELECT id, price FROM "Child 표" WHERE price < 5;
        CREATE MATERIALIZED VIEW totals AS SELECT count(*) AS n FROM parent;
        CREATE TABLE logs (at timestamptz NOT NULL, line text) PARTITION BY RANGE (at);
        CREATE TABLE logs_2026 PARTITION OF logs FOR VALUES FROM ('2026-01-01') TO ('2027-01-01');
        INSERT INTO parent SELECT n, n % 7, 'row ' || n FROM generate_series(1, 450) AS n;
        CREATE DATABASE copy_of"#
            .rsplit_once(';')
            .unwrap()
            .0,
        Mode::Write,
    )
    .await;
    ok(&live, "CREATE DATABASE copy_of", Mode::Write).await;

    let (found, _) = outline(&live).await.unwrap();
    let names: Vec<_> = found
        .tables
        .iter()
        .map(|table| table.name.to_string())
        .collect();
    assert_eq!(
        names,
        [
            "public.Child 표",
            "public.cheap",
            "public.logs",
            "public.parent",
            "public.totals"
        ]
    );
    assert_eq!(found.default_schema.as_deref(), Some("public"));
    assert_eq!(found.find("CHEAP").unwrap().kind, Kind::View);

    let child = detail(&live, &found.find("\"Child 표\"").unwrap().name)
        .await
        .unwrap();
    assert_eq!(child.primary_key(), ["id"]);
    assert_eq!(child.comment.as_deref(), Some("아이'들"));
    assert_eq!(child.columns[3].values, ["calm", "it's ok"]);
    assert_eq!(child.columns[4].values, ["calm", "it's ok"]);
    assert_eq!(child.foreign_keys.len(), 2);
    let to_parent = child
        .foreign_keys
        .iter()
        .find(|key| key.name == "to_parent")
        .unwrap();
    assert_eq!(to_parent.columns, ["userId", "b"]);
    assert_eq!(to_parent.other_columns, ["a", "b"]);
    assert_eq!(to_parent.actions, "ON DELETE CASCADE DEFERRABLE");
    let parent = detail(&live, &found.find("parent").unwrap().name)
        .await
        .unwrap();
    assert_eq!(parent.primary_key(), ["b", "a"]);
    assert_eq!(parent.referenced_by.len(), 1);

    // Run the DDL in an empty database and read it back.
    let mut target = server.target();
    if let Target::Postgres(server) = &mut target {
        server.database = "copy_of".into();
    }
    let copy = Live::open(&target, Some(PASSWORD)).await.unwrap();
    ok(
        &copy,
        "CREATE TYPE mood AS ENUM ('calm', 'it''s ok');
         CREATE FUNCTION nothing() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN new; END'",
        Mode::Write,
    )
    .await;
    for name in ["parent", "Child 표", "cheap", "totals", "logs", "logs_2026"] {
        let table = dopedb_core::catalog::TableName {
            schema: Some("public".into()),
            name: name.into(),
        };
        let original = detail(&live, &table).await.unwrap().ddl;
        ok(&copy, &original, Mode::Write).await;
        assert_eq!(detail(&copy, &table).await.unwrap().ddl, original, "{name}");
    }

    // Every page together holds every row once, whatever the order.
    let mut view = View {
        filters: vec![
            Filter {
                column: "label".into(),
                test: Test::Contains,
                value: "ROW ".into(),
            },
            Filter {
                column: "b".into(),
                test: Test::IsNot,
                value: "3".into(),
            },
        ],
        sort: Some(Sort {
            column: "b".into(),
            descending: true,
        }),
        page: 0,
    };
    let mut seen = std::collections::HashSet::new();
    for page in 0..3 {
        view.page = page;
        let sql = query(
            Dialect::Postgres,
            parent.name.as_ref().unwrap(),
            &parent,
            &view,
            Some(200),
        );
        seen.extend(rows(&live, &sql).await);
    }
    assert_eq!(seen.len(), 450 - 64);
    let gone = dopedb_core::catalog::TableName {
        schema: Some("public".into()),
        name: "gone".into(),
    };
    assert_eq!(
        detail(&live, &gone).await.unwrap_err().kind,
        ErrorKind::NotFound
    );
}
