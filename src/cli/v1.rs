//! `geekdb v1 <data_dir> …` — debug entry point for the real v1 kernel
//! (`spec/v1/api.md` §3).
//!
//! The front end only uses the public embedded API (`geekdb::v1::{Database,
//! Config, Session, Rows, ExecOutcome}`, plus `geekdb::{Value, DbError}`), so
//! what the CLI can do is exactly what an application can do. Input sources are
//! `-c` single statements, `--file` scripts and stdin, executed in command line
//! order inside one session; `--stats` adds the per-statement execution
//! statistics and `--explain` prints a plan without running the query.

use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use geekdb::v1::{Config, Database, ExecStats, OutcomeKind};
use geekdb::{DbError, Value};

use super::{
    apply_config_override, print_grid, render_config, split_flag, take_value, CliError,
};

pub const V1_USAGE: &str = "\
Usage:
  geekdb v1 <data_dir> [OPTIONS]
  geekdb v1 <data_dir> -c SQL [-c SQL ...]
  geekdb v1 <data_dir> --file PATH [--file PATH ...]
  geekdb v1 <data_dir> < script.sql
  geekdb v1 <data_dir> --explain \"SELECT ...\"
  geekdb v1 --help

Arguments:
  <data_dir>        v1 database directory (data.gdb + wal/ + geekdb.lock).
                    Created when missing; a v0.1 directory is refused with
                    'legacy v0.1 format' (use `geekdb migrate`).

Options:
  -c, --command SQL Execute exactly one statement (optional trailing ';').
  -f, --file PATH   Execute a ';' separated SQL script from a file.
  --config k=v      Override a Config field for this run. Keys:
                      buffer_pool_bytes (bytes, >= 1 MiB, multiple of 4096)
                      lock_timeout (milliseconds)
                      wal_segment_bytes (bytes, >= 4096)
                      wal_checkpoint_threshold_bytes (bytes, 0 disables
                        automatic checkpoints)
  --stats           Print 'config: ...' once, then 'stats: pages_read=..
                    rows_visited=.. rows_returned=..' after every statement.
  --explain SQL     Print the plan of SQL (EXPLAIN) and exit without
                    executing it. Mutually exclusive with -c/--file/stdin.
  -h, --help        Print this help and exit 0.

If no input source is given and stdin is not a terminal, the whole of stdin is
read and executed as a script (empty stdin is a no-op). A script is parsed as a
batch: a syntax error rejects the whole script before anything runs, and an
execution error stops at the failing statement while earlier auto-committed
statements stay applied.

SQL surface (spec/v1/sql.md §1): BIGINT/BOOLEAN/TEXT/NULL, single-column
PRIMARY KEY, NOT NULL, UNIQUE, CHECK, REFERENCES (RESTRICT), CREATE/DROP TABLE,
CREATE [UNIQUE] INDEX / DROP INDEX, INSERT/UPDATE/DELETE, SELECT with
[INNER|LEFT] JOIN, WHERE, GROUP BY/HAVING, DISTINCT, multi-column ORDER BY,
LIMIT/OFFSET, non-correlated scalar/IN/EXISTS subqueries, '?' parameters,
BEGIN / BEGIN READ / COMMIT / ROLLBACK, EXPLAIN, CHECKPOINT.

Output:
  SELECT           column names, one grid line per row, NULL printed as
                   NULL, booleans as TRUE/FALSE, then '(N row)' / '(N rows)'.
  INSERT/UPDATE/   'N row(s) affected'.
  DELETE
  DDL              'table created', 'table dropped', 'index created',
                   'index dropped'.
  BEGIN/COMMIT/    'transaction started', 'read-only transaction started',
  ROLLBACK         'committed', 'rolled back'.
  CHECKPOINT       'checkpoint complete'.
  EXPLAIN          the operator tree, one operator per line.
Errors go to stderr prefixed with 'error:'; a 'note:' line explains what
happened to the state.

Exit codes:
  0  success
  1  SQL error, I/O error, open/recovery failure (corrupt page or WAL,
     legacy v0.1 directory, database busy from a second process, invalid
     --config values)
  2  invalid command line usage
";

enum Input {
    Statement(String),
    Script(String),
}

struct Options {
    data_dir: PathBuf,
    config: Config,
    inputs: Vec<(String, Input)>,
    stats: bool,
    explain: Option<String>,
}

pub fn run(args: &[String]) -> Result<(), CliError> {
    let mut opts = match parse_args(args)? {
        Some(opts) => opts,
        None => {
            let stdout = io::stdout();
            let mut out = stdout.lock();
            out.write_all(V1_USAGE.as_bytes())
                .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
            return out
                .flush()
                .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")));
        }
    };

    // No explicit source: read stdin as a script, exactly like the v0.1 front
    // end. An interactive terminal with no input is a usage error.
    if opts.inputs.is_empty() && opts.explain.is_none() {
        if io::stdin().is_terminal() {
            return Err(CliError::usage(
                "no SQL input: use -c SQL, --file PATH, --explain SQL, or pipe a script to stdin",
            ));
        }
        opts.inputs
            .push(("stdin".to_string(), Input::Script(read_stdin()?)));
    }

    let db = Database::open_with_config(&opts.data_dir, opts.config.clone()).map_err(|e| {
        CliError::io(format!(
            "cannot open v1 database in '{}': {e}",
            opts.data_dir.display()
        ))
    })?;
    let mut session = db
        .session()
        .map_err(|e| CliError::io(format!("cannot create session: {e}")))?;

    let stdout = io::stdout();
    let mut out = stdout.lock();

    if opts.stats {
        writeln!(out, "config: {}", render_config(db.config()))
            .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    }

    if let Some(sql) = &opts.explain {
        let outcome = session
            .execute(&format!("EXPLAIN {sql}"))
            .map_err(|e| CliError::sql("--explain".to_string(), &e, None))?;
        let plan = outcome
            .explain
            .ok_or_else(|| CliError::io("EXPLAIN produced no plan".to_string()))?;
        out.write_all(plan.as_bytes())
            .map_err(|e| CliError::io(format!("cannot write plan to stdout: {e}")))?;
        // The plan text from the kernel is not newline-terminated.
        out.write_all(b"\n")
            .map_err(|e| CliError::io(format!("cannot write plan to stdout: {e}")))?;
        return out
            .flush()
            .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")));
    }

    for (label, input) in &opts.inputs {
        match input {
            Input::Statement(sql) => {
                // A SELECT goes through the streaming cursor so the CLI
                // exercises `Rows` (the grid still needs the rows buffered for
                // column widths; the API keeps them lazy for applications).
                if is_select(sql) {
                    let mut rows = session.query(sql).map_err(|e| {
                        CliError::sql(label.clone(), &e, statement_note(&e))
                    })?;
                    let names: Vec<String> =
                        rows.columns().iter().map(|c| c.label.clone()).collect();
                    let mut buffer: Vec<Vec<Value>> = Vec::new();
                    for row in &mut rows {
                        buffer.push(row.map_err(|e| {
                            CliError::sql(label.clone(), &e, statement_note(&e))
                        })?);
                    }
                    let stats = rows.stats();
                    write_outcome(
                        &mut out,
                        OutcomeKind::Select,
                        &names,
                        &buffer,
                        0,
                        opts.stats,
                        &stats,
                        None,
                    )?;
                } else {
                    let outcome = session.execute(sql).map_err(|e| {
                        CliError::sql(label.clone(), &e, statement_note(&e))
                    })?;
                    let names: Vec<String> =
                        outcome.columns.iter().map(|c| c.label.clone()).collect();
                    write_outcome(
                        &mut out,
                        outcome.kind,
                        &names,
                        &outcome.rows,
                        outcome.affected,
                        opts.stats,
                        &outcome.stats,
                        outcome.explain.as_deref(),
                    )?;
                }
            }
            Input::Script(text) => {
                let outcomes = session
                    .execute_script(text)
                    .map_err(|e| CliError::sql(label.clone(), &e, script_note(&e)))?;
                for outcome in &outcomes {
                    let names: Vec<String> =
                        outcome.columns.iter().map(|c| c.label.clone()).collect();
                    write_outcome(
                        &mut out,
                        outcome.kind,
                        &names,
                        &outcome.rows,
                        outcome.affected,
                        opts.stats,
                        &outcome.stats,
                        outcome.explain.as_deref(),
                    )?;
                }
            }
        }
    }

    out.flush()
        .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")))
}

/// Route a single statement to the streaming cursor when it starts with the
/// word `select`; anything else (including a script fragment such as
/// `-- comment\nSELECT 1`) uses `Session::execute`, which accepts every
/// statement kind.
fn is_select(sql: &str) -> bool {
    let first_word: String = sql
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    first_word.eq_ignore_ascii_case("select")
}

#[allow(clippy::too_many_arguments)]
fn write_outcome(
    out: &mut impl Write,
    kind: OutcomeKind,
    columns: &[String],
    rows: &[Vec<Value>],
    affected: u64,
    stats: bool,
    exec_stats: &ExecStats,
    explain: Option<&str>,
) -> Result<(), CliError> {
    let io_fail = |e: io::Error| CliError::io(format!("cannot write result to stdout: {e}"));
    match kind {
        OutcomeKind::Select => print_grid(out, columns, rows).map_err(io_fail)?,
        OutcomeKind::Insert | OutcomeKind::Update | OutcomeKind::Delete => {
            writeln!(out, "{affected} row(s) affected").map_err(io_fail)?
        }
        OutcomeKind::CreateTable => writeln!(out, "table created").map_err(io_fail)?,
        OutcomeKind::DropTable => writeln!(out, "table dropped").map_err(io_fail)?,
        OutcomeKind::CreateIndex => writeln!(out, "index created").map_err(io_fail)?,
        OutcomeKind::DropIndex => writeln!(out, "index dropped").map_err(io_fail)?,
        OutcomeKind::Begin => writeln!(out, "transaction started").map_err(io_fail)?,
        OutcomeKind::BeginRead => {
            writeln!(out, "read-only transaction started").map_err(io_fail)?
        }
        OutcomeKind::Commit => writeln!(out, "committed").map_err(io_fail)?,
        OutcomeKind::Rollback => writeln!(out, "rolled back").map_err(io_fail)?,
        OutcomeKind::Checkpoint => writeln!(out, "checkpoint complete").map_err(io_fail)?,
        OutcomeKind::Explain => {
            writeln!(out, "{}", explain.unwrap_or("plan unavailable")).map_err(io_fail)?
        }
    }
    if stats {
        writeln!(
            out,
            "stats: pages_read={} rows_visited={} rows_returned={}",
            exec_stats.pages_read, exec_stats.rows_visited, exec_stats.rows_returned
        )
        .map_err(io_fail)?;
    }
    Ok(())
}

fn statement_note(err: &DbError) -> Option<String> {
    match err {
        // Parse errors never touch state (spec/v1/sql.md §1).
        DbError::Syntax(_) => None,
        // Neither of these started a transaction (api.md §2).
        DbError::DatabaseBusy | DbError::LockTimeout => None,
        DbError::PageCorrupted(_) | DbError::WalCorrupted(_) => Some(
            "the kernel refused to read damaged storage; nothing was repaired and \
             the run aborted"
                .to_string(),
        ),
        DbError::DatabaseFaulted => Some(
            "the database is faulted after a write failure; reopen the directory to \
             recover from the WAL"
                .to_string(),
        ),
        _ => Some(
            "the failed statement was fully rolled back; \
             earlier statements in this session stay applied"
                .to_string(),
        ),
    }
}

fn script_note(err: &DbError) -> Option<String> {
    match err {
        DbError::Syntax(msg) => Some(format!(
            "the whole script was rejected before execution (no statement ran): {msg}"
        )),
        _ => Some(
            "the script stopped at the failing statement; earlier statements stay applied"
                .to_string(),
        ),
    }
}

fn read_script(path: &Path) -> Result<String, CliError> {
    std::fs::read_to_string(path)
        .map_err(|e| CliError::io(format!("cannot read SQL file '{}': {e}", path.display())))
}

fn read_stdin() -> Result<String, CliError> {
    let mut text = String::new();
    io::stdin()
        .read_to_string(&mut text)
        .map_err(|e| CliError::io(format!("cannot read SQL from stdin: {e}")))?;
    Ok(text)
}

fn parse_args(args: &[String]) -> Result<Option<Options>, CliError> {
    let mut data_dir: Option<PathBuf> = None;
    let mut config = Config::default();
    let mut inputs: Vec<(String, Input)> = Vec::new();
    let mut stats = false;
    let mut explain: Option<String> = None;
    let mut index = 0;

    // Read scripts eagerly, in command line order, so an unreadable path is
    // reported before the database is created or opened.
    while index < args.len() {
        let (flag, inline_value) = split_flag(&args[index]);
        match flag {
            "-h" | "--help" => return Ok(None),
            "-c" | "--command" | "--execute" => {
                let value = take_value(inline_value, args, &mut index, flag)?;
                if value.trim().is_empty() {
                    return Err(CliError::usage(format!("{flag} requires non-empty SQL")));
                }
                inputs.push((flag.to_string(), Input::Statement(value)));
            }
            "-f" | "--file" => {
                let value = take_value(inline_value, args, &mut index, flag)?;
                if value.is_empty() {
                    return Err(CliError::usage(format!("{flag} requires a non-empty path")));
                }
                let path = PathBuf::from(&value);
                std::fs::File::open(&path).map_err(|e| {
                    CliError::io(format!("cannot read SQL file '{}': {e}", path.display()))
                })?;
                let text = read_script(&path)?;
                inputs.push((format!("file {}", path.display()), Input::Script(text)));
            }
            "--config" => {
                let value = take_value(inline_value, args, &mut index, "--config")?;
                apply_config_override(&mut config, &value)?;
            }
            "--stats" => {
                if inline_value.is_some() {
                    return Err(CliError::usage("--stats takes no value"));
                }
                stats = true;
            }
            "--explain" => {
                let value = take_value(inline_value, args, &mut index, "--explain")?;
                if value.trim().is_empty() {
                    return Err(CliError::usage("--explain requires non-empty SQL"));
                }
                if explain.is_some() {
                    return Err(CliError::usage("--explain may only be given once"));
                }
                explain = Some(value);
            }
            other if other.starts_with('-') => {
                return Err(CliError::usage(format!("unknown option: {other}")));
            }
            positional => {
                if inline_value.is_some() {
                    return Err(CliError::usage(format!(
                        "unexpected `=` in data directory argument: {positional}"
                    )));
                }
                if data_dir.is_some() {
                    return Err(CliError::usage(
                        "geekdb v1 takes exactly one <data_dir> argument",
                    ));
                }
                if positional.is_empty() {
                    return Err(CliError::usage("<data_dir> must not be empty"));
                }
                data_dir = Some(PathBuf::from(positional));
            }
        }
        index += 1;
    }

    let Some(data_dir) = data_dir else {
        return Err(CliError::usage(
            "geekdb v1 requires a <data_dir> argument (see `geekdb v1 --help`)",
        ));
    };
    if explain.is_some() && !inputs.is_empty() {
        return Err(CliError::usage(
            "--explain cannot be combined with -c/--file; it prints the plan and exits",
        ));
    }
    Ok(Some(Options {
        data_dir,
        config,
        inputs,
        stats,
        explain,
    }))
}

