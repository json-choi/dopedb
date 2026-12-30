//! What each kind of statement does.
//!
//! The first words settle everything that is not about rows and tables: transactions,
//! settings, permissions, maintenance and the server itself. The parser does not know
//! all of those. It answers for the rest, where a write can hide anywhere in a query: a
//! data change in a CTE or set expression, row locks, `SELECT … INTO`, or the statement
//! `EXPLAIN ANALYZE` executes. The functions that act on their own are named one by one,
//! and any shape not listed here stays unknown.

use sqlparser::ast::{
    AlterFunctionOperation, AlterSchemaOperation, AlterTableOperation, AlterViewOperation, Expr,
    Query, SelectInto, SetExpr, Statement, Value,
};
use sqlparser::dialect::Dialect;
use sqlparser::tokenizer::{Token, TokenWithSpan, Tokenizer};

use super::script::words;
use super::{Dialect as Engine, Effect, pragma};

/// PostgreSQL's function form of `SET`: `set_config('role', 'admin', false)`.
const SESSION_FUNCTIONS: &[&str] = &["set_config"];

/// Functions that stop other sessions, change the server, write its files or reach
/// another machine. A read-only transaction allows them, and ending it undoes nothing.
/// A `*` stands for the rest of a name.
const SERVER_FUNCTIONS: &[&str] = &[
    "asynchronous_connection_failover_*",
    "audit_log_*",
    "autoprewarm_*",
    "dblink*",
    "group_replication_*",
    "heap_force_*",
    "http",
    "http_delete",
    "http_get",
    "http_head",
    "http_patch",
    "http_post",
    "http_put",
    "invoke*",
    "keyring_key_*",
    "lambda_*",
    "lo_export",
    "lo_import",
    "load_extension",
    "master_run_on_worker",
    "mysql_firewall_*",
    "pg_background_*",
    "pg_backup_*",
    "pg_buffercache_evict*",
    "pg_cancel_backend",
    "pg_copy_logical_replication_slot",
    "pg_copy_physical_replication_slot",
    "pg_create_logical_replication_slot",
    "pg_create_physical_replication_slot",
    "pg_create_restore_point",
    "pg_drop_replication_slot",
    "pg_file_*",
    "pg_log_*",
    "pg_logical_emit_message",
    "pg_logical_slot_get_*",
    "pg_notify",
    "pg_promote",
    "pg_reload_conf",
    "pg_replication_origin_*",
    "pg_replication_slot_advance",
    "pg_rotate_logfile*",
    "pg_start_backup",
    "pg_stat_reset*",
    "pg_stat_statements_reset",
    "pg_stop_backup",
    "pg_switch_*",
    "pg_sync_replication_slots",
    "pg_terminate_backend",
    "pg_truncate_visibility_map",
    "pg_wal_replay_*",
    "query_export_to_s3",
    "run_command_on_*",
    "set_firewall_*",
    "spider_*",
    "sys_eval",
    "sys_exec",
    "version_tokens_*",
];

/// Functions that read the server's files or run SQL given to them as text. They
/// change nothing in a read-only transaction, but the statement no longer shows what
/// happens.
const UNCLEAR_FUNCTIONS: &[&str] = &[
    "connectby",
    "crosstab*",
    "load_file",
    "pg_ls_*",
    "pg_read_*",
    "pg_stat_file",
    "query_to_xml*",
    "ts_rewrite",
    "ts_stat",
    "xpath_table",
];

/// What the first words of a statement say, whether or not the parser knows the rest.
pub(super) fn worded_effect(sql: &str, engine: Engine, dialect: &dyn Dialect) -> Option<Effect> {
    use Engine::{Mysql, Postgres, Sqlite};

    let word = |index| {
        let word = words(sql, engine).nth(index);
        word.unwrap_or_default().to_ascii_lowercase()
    };
    let is =
        |word: &str, known: &[&str]| known.iter().any(|known| word.eq_ignore_ascii_case(known));
    let names = |known: &[&str]| words(sql, engine).any(|word| is(word, known));
    let (first, second) = (word(0), word(1));
    Some(match (engine, first.as_str(), second.as_str()) {
        (Sqlite, "pragma", _) => return pragma::effect(sql, dialect),

        // `SELECT … INTO OUTFILE` writes a file on the server.
        (Mysql, ..)
            if words(sql, engine)
                .zip(words(sql, engine).skip(1))
                .any(|(word, next)| is(word, &["into"]) && is(next, &["dumpfile", "outfile"])) =>
        {
            Effect::Server
        }

        // A transaction that was prepared earlier has nothing to do with this one.
        (Postgres, "commit" | "rollback", "prepared") => Effect::Server,
        (_, "abort" | "begin" | "commit" | "end" | "release" | "rollback" | "savepoint", _)
        | (_, "start", "transaction")
        | (Postgres, "prepare", "transaction") => Effect::Transaction,

        (Postgres | Mysql, "grant" | "revoke", _)
        | (
            Postgres | Mysql,
            "alter" | "create" | "drop" | "rename",
            "group" | "policy" | "role" | "user",
        )
        | (Postgres, "alter", "default")
        | (Postgres, "drop", "owned")
        | (Postgres, "reassign", _)
        | (Mysql, "set", "default" | "password") => Effect::Privilege,

        (Mysql, "set", _) if names(&["global", "persist", "persist_only"]) => Effect::Server,
        // A transaction could end itself with these, or begin to write.
        (Postgres | Mysql, "set", _)
            if names(&[
                "autocommit",
                "default_transaction_read_only",
                "transaction",
                "transaction_read_only",
                "tx_read_only",
            ]) =>
        {
            Effect::Transaction
        }
        (Postgres, "discard" | "listen" | "load" | "reset" | "set" | "unlisten", _)
        | (Mysql, "set" | "use", _) => Effect::Session,

        (Postgres, "checkpoint" | "copy" | "lock" | "notify", _)
        | (Postgres, "alter", "system")
        | (Mysql, "alter", "instance")
        | (
            Mysql,
            "backup" | "binlog" | "cache" | "change" | "clone" | "flush" | "import" | "install"
            | "kill" | "load" | "lock" | "purge" | "reset" | "restart" | "shutdown" | "start"
            | "stop" | "uninstall" | "unlock" | "xa",
            _,
        ) => Effect::Server,
        (Sqlite, "vacuum", _) if names(&["into"]) => Effect::Server,

        // The parser does not know `DROP INDEX CONCURRENTLY`.
        (Postgres, "drop", "index")
        | (Postgres, "analyze" | "cluster" | "refresh" | "reindex" | "repack" | "vacuum", _)
        | (Mysql, "analyze", "local" | "no_write_to_binlog" | "table")
        | (Mysql, "optimize" | "repair", _)
        | (Sqlite, "analyze" | "reindex" | "vacuum", _) => Effect::Schema,

        _ => return None,
    })
}

/// What a call inside a statement does, whatever the statement looks like.
///
/// It works on tokens, so text or a comment that mentions a function never counts,
/// while a quoted, schema-qualified (`pg_catalog.set_config`) or Unicode-escaped
/// (`U&"set\005fconfig"`) name still does.
pub(super) fn called_effect(sql: &str, engine: Engine, dialect: &dyn Dialect) -> Option<Effect> {
    // Most statements name none of them; skip the tokenizer pass for those.
    let lower = sql.to_ascii_lowercase();
    let escaped = engine == Engine::Postgres && lower.contains("&\"");
    let mentions = [SERVER_FUNCTIONS, SESSION_FUNCTIONS, UNCLEAR_FUNCTIONS]
        .into_iter()
        .flatten()
        .any(|function| lower.contains(function.trim_end_matches('*')));
    if !escaped && !mentions {
        return None;
    }
    let tokens = Tokenizer::new(dialect, sql).tokenize_with_location().ok()?;
    let mut found = None;
    for (index, token) in tokens.iter().enumerate() {
        let Token::Word(word) = &token.token else {
            continue;
        };
        let called = tokens[index + 1..]
            .iter()
            .find(|next| !matches!(next.token, Token::Whitespace(_)))
            .is_some_and(|next| next.token == Token::LParen);
        if !called {
            continue;
        }
        let name = if engine == Engine::Postgres && unicode_escaped(&tokens, index) {
            match unicode_identifier(&word.value) {
                Some(name) => name,
                None => return Some(Effect::Unknown),
            }
        } else {
            word.value.clone()
        }
        .to_ascii_lowercase();
        let is_in = |functions: &[&str]| {
            functions
                .iter()
                .any(|function| match function.strip_suffix('*') {
                    Some(start) => name.starts_with(start),
                    None => name == *function,
                })
        };
        if is_in(SERVER_FUNCTIONS) {
            return Some(Effect::Server);
        }
        if is_in(SESSION_FUNCTIONS) {
            found = Some(Effect::Session);
        } else if is_in(UNCLEAR_FUNCTIONS) {
            found = found.or(Some(Effect::Unknown));
        }
    }
    found
}

/// PostgreSQL reads `U&"…"` with no space before the quote as one identifier
/// with Unicode escapes; the tokenizer splits it into `U`, `&`, and the word.
fn unicode_escaped(tokens: &[TokenWithSpan], index: usize) -> bool {
    let Token::Word(word) = &tokens[index].token else {
        return false;
    };
    index >= 2
        && word.quote_style == Some('"')
        && tokens[index - 1].token == Token::Ampersand
        && matches!(
            &tokens[index - 2].token,
            Token::Word(prefix) if prefix.quote_style.is_none() && prefix.value.eq_ignore_ascii_case("u")
        )
}

/// Decode PostgreSQL identifier escapes: `\XXXX`, `\+XXXXXX`, and `\\`.
/// `UESCAPE` forms do not parse, so they never reach this point.
fn unicode_identifier(raw: &str) -> Option<String> {
    let mut decoded = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            decoded.push(character);
            continue;
        }
        let digits = match chars.clone().next()? {
            '\\' => {
                chars.next();
                decoded.push('\\');
                continue;
            }
            '+' => {
                chars.next();
                6
            }
            _ => 4,
        };
        let hex = chars.by_ref().take(digits).collect::<String>();
        if hex.len() != digits || !hex.chars().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        decoded.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
    }
    Some(decoded)
}

/// What a parsed statement does. Recurses for `EXPLAIN ANALYZE`, which executes
/// its inner statement and therefore does whatever that statement does.
pub(super) fn effect(statement: &Statement) -> Effect {
    match statement {
        Statement::Query(query) => match (changes(query), &*query.body) {
            (Some(every_row), _) => Effect::Change { every_row },
            (None, SetExpr::Select(select)) => select.into.as_ref().map_or(Effect::Read, stores),
            (None, _) => Effect::Read,
        },
        // PostgreSQL also spells it as an option list: EXPLAIN (ANALYZE[, ...]) ...
        Statement::Explain {
            analyze,
            statement,
            options,
            ..
        } => {
            let analyze_option = options.as_ref().is_some_and(|options| {
                options.iter().any(|option| {
                    option.name.value.eq_ignore_ascii_case("analyze")
                        && !option_disables(option.arg.as_ref())
                })
            });
            if *analyze || analyze_option {
                effect(statement)
            } else {
                Effect::Read
            }
        }
        // These only read the catalog or session state.
        Statement::ExplainTable { .. }
        | Statement::ShowVariable { .. }
        | Statement::ShowVariables { .. }
        | Statement::ShowStatus { .. }
        | Statement::ShowCreate { .. }
        | Statement::ShowColumns { .. }
        | Statement::ShowTables { .. }
        | Statement::ShowViews { .. }
        | Statement::ShowDatabases { .. }
        | Statement::ShowSchemas { .. }
        | Statement::ShowCatalogs { .. }
        | Statement::ShowFunctions { .. }
        | Statement::ShowCollation { .. }
        | Statement::ShowCharset(_)
        | Statement::ShowObjects(_) => Effect::Read,

        Statement::Insert(_) | Statement::Merge(_) => Effect::Change { every_row: false },
        Statement::Update(update) => Effect::Change {
            every_row: update.selection.is_none(),
        },
        Statement::Delete(delete) => Effect::Change {
            every_row: delete.selection.is_none(),
        },

        statement if loosens_permissions(statement) => Effect::Privilege,

        Statement::CreateTable(_)
        | Statement::CreateIndex(_)
        | Statement::CreateView { .. }
        | Statement::CreateVirtualTable { .. }
        | Statement::CreateSchema { .. }
        | Statement::CreateDatabase { .. }
        | Statement::CreateFunction(_)
        | Statement::CreateTrigger(_)
        | Statement::CreateProcedure { .. }
        | Statement::CreateSequence { .. }
        | Statement::CreateDomain(_)
        | Statement::CreateType { .. }
        | Statement::CreateExtension(_)
        | Statement::CreateCollation(_)
        | Statement::CreateOperator(_)
        | Statement::CreateOperatorFamily(_)
        | Statement::CreateOperatorClass(_)
        | Statement::AlterTable { .. }
        | Statement::AlterSchema(_)
        | Statement::AlterIndex { .. }
        | Statement::AlterView { .. }
        | Statement::AlterFunction(_)
        | Statement::AlterType(_)
        | Statement::AlterCollation(_)
        | Statement::AlterOperator(_)
        | Statement::AlterOperatorFamily(_)
        | Statement::AlterOperatorClass(_)
        | Statement::Drop { .. }
        | Statement::DropFunction(_)
        | Statement::DropDomain(_)
        | Statement::DropProcedure { .. }
        | Statement::DropTrigger(_)
        | Statement::DropExtension(_)
        | Statement::DropOperator(_)
        | Statement::DropOperatorFamily(_)
        | Statement::DropOperatorClass(_)
        | Statement::RenameTable(_)
        | Statement::Comment { .. }
        | Statement::Truncate { .. } => Effect::Schema,

        // A new parser variant must never pass as something harmless.
        _ => Effect::Unknown,
    }
}

/// `SELECT … INTO` creates and fills a table, or sets variables where the name has an `@`.
fn stores(into: &SelectInto) -> Effect {
    let is_variable = |target: &Expr| target.to_string().starts_with('@');
    if into.targets.iter().all(is_variable) {
        Effect::Session
    } else {
        Effect::Schema
    }
}

/// `ALTER` can also give an object to somebody else or switch off its row policies.
fn loosens_permissions(statement: &Statement) -> bool {
    match statement {
        Statement::AlterTable(table) => table.operations.iter().any(|operation| {
            matches!(
                operation,
                AlterTableOperation::OwnerTo { .. }
                    | AlterTableOperation::DisableRowLevelSecurity
                    | AlterTableOperation::NoForceRowLevelSecurity
            )
        }),
        Statement::AlterView(view) => matches!(view.operation, AlterViewOperation::OwnerTo(_)),
        Statement::AlterFunction(function) => {
            matches!(function.operation, AlterFunctionOperation::OwnerTo(_))
        }
        Statement::AlterSchema(schema) => schema
            .operations
            .iter()
            .any(|operation| matches!(operation, AlterSchemaOperation::OwnerTo { .. })),
        _ => false,
    }
}

/// `EXPLAIN (ANALYZE false|off|0)` explicitly disables execution; any other
/// argument (or none) enables it, so unknown spellings fail closed as ANALYZE.
fn option_disables(argument: Option<&Expr>) -> bool {
    match argument {
        Some(Expr::Value(value)) => match &value.value {
            Value::Boolean(enabled) => !enabled,
            Value::Number(number, _) => number == "0",
            Value::SingleQuotedString(text) => {
                matches!(
                    text.to_ascii_lowercase().as_str(),
                    "false" | "off" | "0" | "no"
                )
            }
            _ => false,
        },
        Some(Expr::Identifier(ident)) => {
            matches!(
                ident.value.to_ascii_lowercase().as_str(),
                "false" | "off" | "no"
            )
        }
        _ => false,
    }
}

/// Whether a query changes or locks rows anywhere in its tree, and whether one of the
/// statements in it does so without a condition.
fn changes(query: &Query) -> Option<bool> {
    let locks = (!query.locks.is_empty()).then_some(false);
    let ctes = query.with.iter().flat_map(|with| &with.cte_tables);
    ctes.map(|cte| changes(&cte.query))
        .chain([locks, set_changes(&query.body)])
        .max()
        .flatten()
}

fn set_changes(set: &SetExpr) -> Option<bool> {
    match set {
        // The parser wraps the body of `WITH … DELETE`, or of a CTE that is a
        // `DELETE … RETURNING`, as one of these.
        SetExpr::Insert(statement)
        | SetExpr::Update(statement)
        | SetExpr::Delete(statement)
        | SetExpr::Merge(statement) => {
            Some(effect(statement) == Effect::Change { every_row: true })
        }
        SetExpr::Query(query) => changes(query),
        SetExpr::SetOperation { left, right, .. } => set_changes(left).max(set_changes(right)),
        SetExpr::Select(_) | SetExpr::Values(_) | SetExpr::Table(_) => None,
    }
}
