//! Who may run a statement, and what they have to do first.
//!
//! These two functions are the only place that decides it. The screen and the AI
//! connection both ask here and cannot answer for themselves.

use crate::error::{Error, ErrorKind, Result};
use crate::model::{AiAccess, Database, Engine, Environment};
use crate::text;
use crate::text::Text;

use super::script::words;
use super::{Dialect, Effect, Statement};

/// How a person has to confirm before the statements run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confirm {
    /// Runs at once.
    None,
    /// The person sees what will happen and agrees.
    Button,
    /// The person also types the database's name.
    TypeName,
}

/// How the statements will run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// In a read-only transaction that is always rolled back.
    Read,
    /// In one transaction that commits when every statement worked.
    Write,
}

/// The rule for a person at this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanPlan {
    pub mode: Mode,
    pub confirm: Confirm,
}

/// Decide how a person's statements run.
///
/// `force_write` is set when the database already refused these statements in a
/// read-only transaction: they do write, even though the parser could not tell.
pub fn human(
    database: &Database,
    statements: &[Statement],
    force_write: bool,
) -> Result<HumanPlan> {
    let engine = database.engine();
    if statements.is_empty() {
        return Err(Error::invalid(text!(
            "실행할 SQL이 없습니다.",
            "There is no SQL to run."
        )));
    }
    for statement in statements {
        match statement.effect() {
            Effect::Transaction => return Err(refused_transaction(statement.offset)),
            Effect::Server if needs_a_client(statement) => return Err(refused_copy(statement)),
            Effect::Session if matches!(engine, Engine::Sqlite | Engine::D1) => {
                return Err(Error::refused(text!(
                    "PRAGMA 설정 변경은 지원하지 않습니다. 트랜잭션 안에서는 적용되지 않고, 다음 실행까지 남지도 않습니다.",
                    "Changing a PRAGMA is not supported. It has no effect inside a transaction and would not carry over to the next run."
                ))
                .at(Some(statement.offset + 1)));
            }
            _ => {}
        }
    }
    if statements
        .iter()
        .all(|statement| *statement.effect() == Effect::Session)
    {
        return Err(Error::refused(text!(
            "SET, USE 같은 세션 설정은 한 번 실행하는 동안만 적용됩니다. 그 설정이 필요한 SQL과 함께 실행하세요.",
            "Session settings such as SET and USE only last for one run. Run them together with the SQL that needs them."
        )));
    }
    let writes = force_write
        || statements.iter().any(|statement| {
            statement.effect().is_known_write()
                // D1 has no read-only transaction that could catch a mistake here.
                || (engine == Engine::D1 && !statement.effect().is_read())
        });
    if !writes {
        return Ok(HumanPlan {
            mode: Mode::Read,
            confirm: Confirm::None,
        });
    }
    if database.writes_locked {
        let text = text!(
            "이 DB는 쓰기가 잠겨 있습니다. 바꾸려면 먼저 쓰기 잠금을 푸세요.",
            "Writes to this database are locked. Unlock writes first to change it."
        );
        return Err(Error::new(ErrorKind::Locked, text));
    }
    if engine == Engine::D1 && statements.len() > 1 {
        return Err(Error::refused(text!(
            "Cloudflare D1은 여러 문장을 한 번에 되돌릴 수 없습니다. 바꾸는 문장은 하나씩 실행하세요.",
            "Cloudflare D1 cannot undo several statements together. Run each change on its own."
        )));
    }
    let careful = force_write
        || statements.iter().any(|statement| {
            !matches!(
                statement.effect(),
                Effect::Read | Effect::Session | Effect::Change { every_row: false }
            )
        });
    let confirm = match database.environment {
        Environment::Production => Confirm::TypeName,
        Environment::Staging => Confirm::Button,
        Environment::Development | Environment::Test if careful => Confirm::Button,
        Environment::Development | Environment::Test => Confirm::None,
    };
    Ok(HumanPlan {
        mode: Mode::Write,
        confirm,
    })
}

/// Whether an AI may run this one statement at once.
pub fn ai_read(database: &Database, statements: &[Statement]) -> Result<()> {
    ai_reach(database)?;
    match statements {
        [] => Err(Error::invalid(text!(
            "SQL이 비어 있습니다.",
            "The SQL is empty."
        ))),
        [statement] => match statement.effect() {
            Effect::Read => Ok(()),
            Effect::Change { .. } | Effect::Schema => Err(Error::refused(text!(
                "읽기 도구로는 데이터를 바꿀 수 없습니다. 쓰기 요청 도구를 쓰세요.",
                "This statement changes data. Use the execute tool, which asks the person to approve it."
            ))),
            _ => Err(refused_for_ai(statement)),
        },
        _ => Err(Error::refused(text!(
            "읽기는 한 번에 한 문장만 실행할 수 있습니다.",
            "Run one statement at a time when reading."
        ))),
    }
}

/// Whether an AI may ask a person to approve these statements.
pub fn ai_write(database: &Database, statements: &[Statement]) -> Result<()> {
    ai_reach(database)?;
    if statements.is_empty() {
        return Err(Error::invalid(text!(
            "SQL이 비어 있습니다.",
            "The SQL is empty."
        )));
    }
    if database.ai_access != AiAccess::ReadAndRequestWrites {
        return Err(Error::refused(text!(
            "이 DB는 AI에게 읽기만 허용돼 있습니다.",
            "AI tools may only read this database. The person can change that on the AI page of DopeDB."
        )));
    }
    if database.writes_locked {
        let text = text!(
            "이 DB는 쓰기가 잠겨 있습니다.",
            "Writes to this database are locked. The person can unlock them in DopeDB."
        );
        return Err(Error::new(ErrorKind::Locked, text));
    }
    if database.engine() == Engine::D1 && statements.len() > 1 {
        return Err(Error::refused(text!(
            "Cloudflare D1은 바꾸는 문장을 하나씩만 실행할 수 있습니다.",
            "Cloudflare D1 cannot undo several statements together. Send each change on its own."
        )));
    }
    for statement in statements {
        match statement.effect() {
            Effect::Read | Effect::Change { .. } | Effect::Schema => {}
            _ => return Err(refused_for_ai(statement)),
        }
    }
    if statements
        .iter()
        .all(|statement| statement.effect().is_read())
    {
        return Err(Error::refused(text!(
            "읽기만 하는 SQL은 읽기 도구로 실행하세요.",
            "This SQL only reads. Use the query tool, which runs at once."
        )));
    }
    Ok(())
}

fn ai_reach(database: &Database) -> Result<()> {
    if database.ai_access == AiAccess::None {
        return Err(Error::refused(text!(
            "이 DB는 AI에게 막혀 있습니다.",
            "The person has blocked AI tools from this database."
        )));
    }
    Ok(())
}

/// What an AI is told about SQL that no approval can unlock.
fn refused_for_ai(statement: &Statement) -> Error {
    let offset = statement.offset;
    match statement.effect() {
        Effect::Privilege => Error::refused(text!(
            "사용자, 역할, 권한을 바꾸는 SQL은 AI가 요청할 수 없습니다.",
            "AI tools cannot change users, roles or permissions. Ask the person to run it in DopeDB."
        )),
        Effect::Server if needs_a_client(statement) => return refused_copy(statement),
        Effect::Server => Error::refused(text!(
            "서버 자체나 DB 밖에 영향을 주는 SQL은 AI가 실행할 수 없습니다.",
            "This acts on the server itself or outside the database, and nothing could undo it, so AI tools may not run it. Ask the person to run it in DopeDB."
        )),
        Effect::Transaction => return refused_transaction(offset),
        Effect::Session => Error::refused(text!(
            "SET, USE 같은 세션 설정은 AI가 실행할 수 없습니다.",
            "Session settings such as SET and USE are not available. Write the schema in front of the name instead."
        )),
        Effect::Unparsed { message, position } => {
            let message = Text::new(
                format!("SQL을 해석하지 못했습니다: {message}"),
                format!("The SQL could not be parsed: {message}"),
            );
            return Error::refused(message).at(position.map(|position| offset + position));
        }
        _ => Error::refused(text!(
            "어떤 영향을 주는지 확인할 수 없는 SQL입니다.",
            "DopeDB cannot tell what this statement does, so AI tools may not run it. Ask the person to run it in DopeDB."
        )),
    }
    .at(Some(offset + 1))
}

/// `COPY … FROM STDIN` and `TO STDOUT` exchange rows with the program that sends them.
/// A file from `pg_dump` is full of the first.
fn needs_a_client(statement: &Statement) -> bool {
    statement.verb == "COPY"
        && words(&statement.sql, Dialect::Postgres)
            .any(|word| word.eq_ignore_ascii_case("stdin") || word.eq_ignore_ascii_case("stdout"))
}

fn refused_copy(statement: &Statement) -> Error {
    Error::refused(text!(
        "COPY … FROM STDIN과 TO STDOUT은 psql 같은 프로그램에서만 실행됩니다. 넣을 때는 INSERT를, 꺼낼 때는 SELECT를 쓰세요.",
        "COPY … FROM STDIN and TO STDOUT only work in programs such as psql. Use INSERT to put rows in and SELECT to get them out."
    ))
    .at(Some(statement.offset + 1))
}

fn refused_transaction(offset: usize) -> Error {
    Error::refused(text!(
        "DopeDB는 한 번에 실행하는 SQL 전체를 트랜잭션 하나로 묶습니다. BEGIN, COMMIT, ROLLBACK, SET TRANSACTION을 빼고 실행하세요.",
        "DopeDB runs everything you send together in one transaction of its own. Remove BEGIN, COMMIT, ROLLBACK and SET TRANSACTION."
    ))
    .at(Some(offset + 1))
}

#[cfg(test)]
mod tests {
    use super::super::statements;
    use super::*;
    use crate::model::{ProjectId, Server, Target};

    fn database(environment: Environment) -> Database {
        Database::new(
            ProjectId::new(),
            environment,
            "orders",
            Target::Postgres(Server::default()),
        )
    }

    fn human_confirm(environment: Environment, sql: &str) -> Confirm {
        let mut database = database(environment);
        database.writes_locked = false;
        human(&database, &statements(sql, Engine::Postgres), false)
            .unwrap()
            .confirm
    }

    #[test]
    fn a_person_confirms_more_the_closer_they_are_to_production() {
        use Environment::{Development, Production, Staging, Test};

        let one_row = "UPDATE a SET b = 1 WHERE id = 1";
        for (environment, sql, confirm) in [
            (Development, one_row, Confirm::None),
            (Test, "INSERT INTO a VALUES (1)", Confirm::None),
            (Development, "DELETE FROM a", Confirm::Button),
            (Test, "DROP TABLE a", Confirm::Button),
            (Development, "GRANT SELECT ON a TO b", Confirm::Button),
            (Development, "SELECT pg_reload_conf()", Confirm::Button),
            (Production, "SELECT pg_reload_conf()", Confirm::TypeName),
            (Staging, one_row, Confirm::Button),
            (Production, one_row, Confirm::TypeName),
            // One write decides for the whole script.
            (
                Production,
                "SELECT 1; UPDATE a SET b = 1 WHERE id = 1",
                Confirm::TypeName,
            ),
        ] {
            assert_eq!(
                human_confirm(environment, sql),
                confirm,
                "{environment:?} {sql}"
            );
        }
        for environment in Environment::ALL {
            let read = human(
                &database(environment),
                &statements("SELECT 1; SELECT 2", Engine::Postgres),
                false,
            )
            .unwrap();
            assert_eq!(read.mode, Mode::Read);
            assert_eq!(read.confirm, Confirm::None);
        }
    }

    #[test]
    fn staging_and_production_start_locked_and_the_lock_stops_everyone() {
        let write = statements("UPDATE a SET b = 1 WHERE id = 1", Engine::Postgres);
        for environment in Environment::ALL {
            let mut database = database(environment);
            assert_eq!(database.writes_locked, environment.is_guarded());
            database.writes_locked = true;
            database.ai_access = AiAccess::ReadAndRequestWrites;
            assert_eq!(
                human(&database, &write, false).unwrap_err().kind,
                ErrorKind::Locked
            );
            assert_eq!(
                ai_write(&database, &write).unwrap_err().kind,
                ErrorKind::Locked
            );
        }
        // A read-only transaction would not stop what acts on the server, so the lock does.
        let server = statements("SELECT pg_terminate_backend(1)", Engine::Postgres);
        assert_eq!(
            human(&database(Environment::Production), &server, false)
                .unwrap_err()
                .kind,
            ErrorKind::Locked
        );
        // SQL the parser cannot read runs read-only until the database says it writes.
        let unclear = statements("CALL close_month()", Engine::Postgres);
        let mut production = database(Environment::Production);
        assert_eq!(
            human(&production, &unclear, false).unwrap().mode,
            Mode::Read
        );
        assert!(human(&production, &unclear, true).is_err());
        production.writes_locked = false;
        assert_eq!(
            human(&production, &unclear, true).unwrap().confirm,
            Confirm::TypeName
        );
    }

    #[test]
    fn settings_only_run_with_the_sql_that_needs_them() {
        let postgres = database(Environment::Development);
        let run = |sql| human(&postgres, &statements(sql, Engine::Postgres), false);
        assert!(run("SET search_path = audit").is_err());
        assert_eq!(
            run("SET search_path = audit; SELECT * FROM logs")
                .unwrap()
                .mode,
            Mode::Read
        );
        assert!(run("UPDATE a SET b = 1; COMMIT; UPDATE c SET d = 1").is_err());
        // Nobody would send the rows that this waits for.
        assert!(run("COPY public.a (b) FROM stdin").is_err());
        assert!(run("COPY a FROM '/data/stdin.csv'").is_ok());

        let mut d1 = database(Environment::Development);
        d1.target = Target::D1 {
            account_id: "0".repeat(32),
            database_id: String::new(),
        };
        let run = |sql| human(&d1, &statements(sql, Engine::D1), false);
        assert!(run("PRAGMA foreign_keys = OFF; DELETE FROM a").is_err());
        // Nothing would stop unclear SQL from writing to D1, so it counts as a write.
        let unclear = run("ATTACH 'a.db' AS b").unwrap();
        assert_eq!(
            (unclear.mode, unclear.confirm),
            (Mode::Write, Confirm::Button)
        );
        assert!(run("DELETE FROM a WHERE b = 1; DELETE FROM c WHERE d = 1").is_err());
    }

    #[test]
    fn an_ai_never_gets_past_its_access_level() {
        let read = statements("SELECT 1", Engine::Postgres);
        let write = statements("DELETE FROM a WHERE id = 1", Engine::Postgres);
        let mut database = database(Environment::Development);

        database.ai_access = AiAccess::None;
        assert!(ai_read(&database, &read).is_err());
        assert!(ai_write(&database, &write).is_err());

        database.ai_access = AiAccess::Read;
        assert!(ai_read(&database, &read).is_ok());
        assert!(ai_read(&database, &write).is_err());
        assert!(ai_write(&database, &write).is_err());

        database.ai_access = AiAccess::ReadAndRequestWrites;
        assert!(ai_write(&database, &write).is_ok());
        assert!(ai_read(&database, &write).is_err());
        // No approval can unlock permissions, the server, session settings or unclear SQL.
        for sql in [
            "GRANT ALL ON a TO b",
            "ALTER TABLE a OWNER TO b",
            "UPDATE a SET b = 1 WHERE pg_terminate_backend(1)",
            "COPY a TO PROGRAM 'cat'",
            "SET ROLE admin",
            "SELECT set_config('role', 'admin', false)",
            "CALL close_month()",
            "DO $$ BEGIN DELETE FROM a; END $$",
            "DELETE FROM a WHERE id = 1; not sql",
        ] {
            let statements = statements(sql, Engine::Postgres);
            assert!(ai_write(&database, &statements).is_err(), "{sql}");
            assert!(ai_read(&database, &statements).is_err(), "{sql}");
        }
        assert!(
            ai_read(
                &database,
                &statements("SELECT 1; SELECT 2", Engine::Postgres)
            )
            .is_err()
        );
    }
}
