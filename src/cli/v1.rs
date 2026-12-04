//! `geekdb v1 <data_dir> …` — debug entry point for the real v1 kernel
//! (`spec/v1/api.md` §3).
//!
//! The front end only uses the public embedded API (`geekdb::v1::{Database,
//! Config, Session, Rows, ExecOutcome}`, plus `geekdb::{Value, DbError}`), so
//! what the CLI can do is exactly what an application can do. Input sources are
//! `-c` single statements, `--file` scripts and stdin, executed in command line
//! order inside one session; `--stats` adds the per-statement execution
//! statistics and `--explain` prints a plan without running the query.
//!
//! R17: a missing `<data_dir>` is created directly, and with no input source
//! on an interactive terminal the front end opens a sqlite-style shell
//! (`-i`/`--shell` forces it on a pipe). The shell runs one statement per
//! entry (lines accumulate until a `;` outside string literals and `--`
//! comments ends it, as in sqlite3), stays alive across statement errors and
//! understands the dot commands `.help`, `.tables`,
//! `.stats`, `.checkpoint`, `.quit`/`.exit`.

use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use geekdb::v1::{Config, Database, ExecStats, OutcomeKind, Session};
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
  geekdb v1 <data_dir> -i            interactive shell (also the default with
                                     no input source on a terminal)
  geekdb v1 --help
  geekdb shell <data_dir> [--config k=v] [--stats]
                                     standalone sqlite-style shell (R17)

Arguments:
  <data_dir>        v1 database directory (data.gdb + wal/ + geekdb.lock).
                    Created when missing — a path that does not exist can be
                    opened directly (R17); a v0.1 directory is refused with
                    'legacy v0.1 format' (use `geekdb migrate`).

Options:
  -c, --command SQL Execute exactly one statement (optional trailing ';').
  -f, --file PATH   Execute a ';' separated SQL script from a file.
  -i, --shell       Open the interactive shell after running any -c/--file
                    inputs; works on a terminal and on a pipe. With no input
                    source at all on a terminal the shell starts automatically.
  --config k=v      Override a Config field for this run. Keys:
                      buffer_pool_bytes (bytes, >= 1 MiB, multiple of 4096)
                      lock_timeout (milliseconds)
                      wal_segment_bytes (bytes, >= 4096)
                      wal_checkpoint_threshold_bytes (bytes, 0 disables
                        automatic checkpoints)
  --stats           Print 'config: ...' once, then 'stats: pages_read=..
                    rows_visited=.. rows_returned=..' after every statement.
  --explain SQL     Print the plan of SQL (EXPLAIN) and exit without
                    executing it. Mutually exclusive with -c/--file/-i/stdin.
  -h, --help        Print this help and exit 0.

If no input source is given and stdin is a terminal, the sqlite-style
interactive shell starts (R17). If stdin is not a terminal, the whole of stdin
is read and executed as a script (empty stdin is a no-op). A script is parsed
as a batch: a syntax error rejects the whole script before anything runs, and
an execution error stops at the failing statement while earlier auto-committed
statements stay applied.

Interactive shell (R17):
  Prompt 'geekdb> '; a statement spanning several lines uses the continuation
  prompt '   ...> '. An entry executes at the ';' that ends the statement
  outside string literals and '--' comments (a ';' inside a TEXT value or a
  comment does not split it); errors are reported and the shell stays usable.
  Dot commands (first token of a fresh entry):
    .help                command summary
    .tables              print table names, sorted, one per line (uses
                         Database::table_names)
    .stats [on|off]      show or change per-statement execution statistics
    .checkpoint          explicit checkpoint, prints 'checkpoint complete'
    .quit / .exit        leave the shell (exit code 0; EOF/Ctrl-D the same)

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
happened to the state. Inside the shell, statement errors are reported the
same way and the shell continues.

Exit codes:
  0  success (shell session exits 0 even after reported statement errors)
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
    shell: bool,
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

    // R17: with no explicit input source, an interactive terminal opens the
    // sqlite-style shell; a non-terminal stdin keeps the historical batch
    // behaviour and is read and executed as a script.
    if opts.inputs.is_empty() && opts.explain.is_none() && !opts.shell {
        if io::stdin().is_terminal() {
            opts.shell = true;
        } else {
            opts.inputs
                .push(("stdin".to_string(), Input::Script(read_stdin()?)));
        }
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
                run_statement(&mut out, &mut session, label, sql, opts.stats)?;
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

    // R17: the sqlite-style shell. Explicit `-i`/`--shell`, or the automatic
    // terminal start decided above.
    if opts.shell {
        interactive(&db, &mut session, &mut out, opts.stats)?;
    }

    out.flush()
        .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")))
}

/// Execute exactly one statement against the session and render its result.
/// SELECT goes through the streaming cursor so the CLI exercises `Rows` (the
/// grid still needs the rows buffered for column widths; the API keeps them
/// lazy for applications). The batch caller treats an error as fatal; the
/// shell reports it and keeps the session.
pub(crate) fn run_statement(
    out: &mut impl Write,
    session: &mut Session,
    label: &str,
    sql: &str,
    stats: bool,
) -> Result<(), CliError> {
    if is_select(sql) {
        let mut rows = session.query(sql).map_err(|e| {
            CliError::sql(label.to_string(), &e, statement_note(&e))
        })?;
        let names: Vec<String> = rows.columns().iter().map(|c| c.label.clone()).collect();
        let mut buffer: Vec<Vec<Value>> = Vec::new();
        for row in &mut rows {
            buffer.push(row.map_err(|e| {
                CliError::sql(label.to_string(), &e, statement_note(&e))
            })?);
        }
        let exec_stats = rows.stats();
        write_outcome(
            out,
            OutcomeKind::Select,
            &names,
            &buffer,
            0,
            stats,
            &exec_stats,
            None,
        )
    } else {
        let outcome = session
            .execute(sql)
            .map_err(|e| CliError::sql(label.to_string(), &e, statement_note(&e)))?;
        let names: Vec<String> = outcome.columns.iter().map(|c| c.label.clone()).collect();
        write_outcome(
            out,
            outcome.kind,
            &names,
            &outcome.rows,
            outcome.affected,
            stats,
            &outcome.stats,
            outcome.explain.as_deref(),
        )
    }
}

const SHELL_HELP: &str = "\
dot commands:
  .help                show this summary
  .tables              list table names, sorted, one per line
  .stats [on|off]      show or change per-statement execution statistics
  .checkpoint          run an explicit checkpoint ('checkpoint complete')
  .quit / .exit        leave the shell (exit code 0, same as EOF)
SQL statements are accumulated line by line and execute at the ';' that ends
the statement outside string literals and '--' comments; an error is reported
and the shell stays usable. One statement per entry (a line with several
';'-separated statements is rejected, use --file).
";

/// The sqlite-style interactive shell (R17). Uses the same public API surface
/// as the batch paths: `Session::execute`/`query` for SQL, `Database::
/// table_names` for `.tables`, `Database::checkpoint` for `.checkpoint`.
/// Statement errors are reported to stderr and never end the session; EOF or
/// `.quit`/`.exit` returns cleanly with exit code 0.
fn interactive(
    db: &Database,
    session: &mut Session,
    out: &mut impl Write,
    stats: bool,
) -> Result<(), CliError> {
    let io_fail = |e: io::Error| CliError::io(format!("shell I/O failure: {e}"));
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut stats_on = stats;
    let mut buffer = String::new();
    loop {
        let prompt = if buffer.trim().is_empty() {
            "geekdb> "
        } else {
            "   ...> "
        };
        write!(out, "{prompt}").map_err(io_fail)?;
        out.flush().map_err(io_fail)?;
        let mut line = String::new();
        if input.read_line(&mut line).map_err(io_fail)? == 0 {
            break; // EOF / Ctrl-D
        }
        let raw = line.strip_suffix('\n').unwrap_or(&line);
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let trimmed = raw.trim();
        let continuing = !buffer.trim().is_empty();
        if trimmed.is_empty() && !continuing {
            continue;
        }
        if !continuing && trimmed.starts_with('.') {
            let mut tokens = trimmed.split_whitespace();
            let command = tokens.next().unwrap_or("");
            let argument = tokens.next();
            match command {
                ".quit" | ".exit" => break,
                ".help" => write!(out, "{SHELL_HELP}").map_err(io_fail)?,
                ".tables" => {
                    let names = db
                        .table_names()
                        .map_err(|e| CliError::io(format!(".tables: {e}")))?;
                    for name in names {
                        writeln!(out, "{name}").map_err(io_fail)?;
                    }
                }
                ".stats" => match argument {
                    Some("on") => stats_on = true,
                    Some("off") => stats_on = false,
                    Some(other) => {
                        eprintln!("error: .stats expects 'on' or 'off', got `{other}` (try .help)")
                    }
                    None => writeln!(out, "stats: {}", if stats_on { "on" } else { "off" })
                        .map_err(io_fail)?,
                },
                ".checkpoint" => match db.checkpoint() {
                    Ok(()) => writeln!(out, "checkpoint complete").map_err(io_fail)?,
                    Err(e) => {
                        eprintln!("error: .checkpoint: {e}");
                        if matches!(e, DbError::DatabaseFaulted) {
                            eprintln!(
                                "note: the database is faulted after a write failure; \
                                 reopen the directory to recover from the WAL"
                            );
                        }
                    }
                },
                other => eprintln!("error: unknown dot command: {other} (try .help)"),
            }
            continue;
        }
        // A fresh entry is taken verbatim except for surrounding blanks; a
        // continuation line keeps its indentation and blank lines because it
        // may be inside a multi-line TEXT literal.
        buffer.push_str(if continuing { raw } else { trimmed });
        buffer.push('\n');
        let Some(terminator) = statement_terminator(&buffer) else {
            continue;
        };
        let sql: String = buffer.chars().take(terminator).collect();
        buffer.clear();
        let sql = sql.trim().to_string();
        if sql.is_empty() {
            continue;
        }
        if let Err(err) = run_statement(out, session, "statement", &sql, stats_on) {
            eprintln!("error: {}", err.message);
            if let Some(note) = &err.note {
                eprintln!("note: {note}");
            }
        }
    }
    Ok(())
}

/// Char index of the `;` that completes a shell entry, or `None` while the
/// entry is still open — the sqlite3 rule, decided lexically and not by the
/// last character of the line. A `;` only terminates when it sits outside a
/// single-quoted string literal (`'…'`, with `''` as an escaped quote that may
/// span lines) and outside a `--` line comment, mirroring the kernel tokenizer
/// in `src/v1/parser.rs`; the entry is complete once everything after that
/// `;` is whitespace or whole comments (so `SELECT 1; -- note` executes while
/// `INSERT INTO t VALUES (1, 'a;` stays open until the literal closes and a
/// top-level `;` follows).
pub(crate) fn statement_terminator(buffer: &str) -> Option<usize> {
    let chars: Vec<char> = buffer.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    let mut terminator: Option<usize> = None;
    while i < n {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            let mut closed = false;
            while i < n {
                if chars[i] == '\'' {
                    if i + 1 < n && chars[i + 1] == '\'' {
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            if !closed {
                return None; // still inside a string literal
            }
            terminator = None; // a literal is statement content
            continue;
        }
        if c == '-' && i + 1 < n && chars[i + 1] == '-' {
            i += 2;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            continue; // comments never cancel a pending terminator
        }
        if c == ';' {
            terminator = Some(i);
        } else if !c.is_whitespace() {
            terminator = None;
        }
        i += 1;
    }
    terminator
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
pub(crate) fn write_outcome(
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

pub(crate) fn statement_note(err: &DbError) -> Option<String> {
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

pub(crate) fn script_note(err: &DbError) -> Option<String> {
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
    let mut shell = false;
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
            "-i" | "--shell" | "--interactive" => {
                if inline_value.is_some() {
                    return Err(CliError::usage(format!("{flag} takes no value")));
                }
                shell = true;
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
    if explain.is_some() && (!inputs.is_empty() || shell) {
        return Err(CliError::usage(
            "--explain cannot be combined with -c/--file/--shell; it prints the plan and exits",
        ));
    }
    Ok(Some(Options {
        data_dir,
        config,
        inputs,
        stats,
        explain,
        shell,
    }))
}

#[cfg(test)]
mod shell_completion_tests {
    use super::statement_terminator;

    /// The statement text the shell would execute for a buffered entry.
    fn entry(buffer: &str) -> Option<String> {
        statement_terminator(buffer).map(|end| buffer.chars().take(end).collect())
    }

    #[test]
    fn a_plain_semicolon_ends_the_entry() {
        assert_eq!(entry("SELECT 1;\n").as_deref(), Some("SELECT 1"));
        assert_eq!(entry("SELECT 1 ;  \n").as_deref(), Some("SELECT 1 "));
        assert_eq!(entry("SELECT 1\n").as_deref(), None);
        // A lone ';' is an empty entry (the shell treats it as a no-op).
        assert_eq!(entry(";\n").as_deref(), Some(""));
    }

    #[test]
    fn semicolons_inside_string_literals_do_not_end_the_entry() {
        assert_eq!(entry("SELECT 'a;b';\n").as_deref(), Some("SELECT 'a;b'"));
        // The line ends with ';' but the literal is still open (review case).
        assert_eq!(entry("INSERT INTO t VALUES (1, 'a;\n").as_deref(), None);
        assert_eq!(
            entry("INSERT INTO t VALUES (1, 'a;\nb');\n").as_deref(),
            Some("INSERT INTO t VALUES (1, 'a;\nb')")
        );
        // '' is an escaped quote, not the end of the literal.
        assert_eq!(
            entry("INSERT INTO t VALUES (2, 'c''d;');\n").as_deref(),
            Some("INSERT INTO t VALUES (2, 'c''d;')")
        );
        assert_eq!(entry("INSERT INTO t VALUES (2, 'c''d;\n").as_deref(), None);
    }

    #[test]
    fn semicolons_inside_line_comments_do_not_end_the_entry() {
        // Mid-statement comment (review case): the entry waits for the next line.
        assert_eq!(entry("SELECT id -- pick;\n").as_deref(), None);
        assert_eq!(
            entry("SELECT id -- pick;\nFROM t;\n").as_deref(),
            Some("SELECT id -- pick;\nFROM t")
        );
        // A comment after the terminating ';' does not hold the entry open.
        assert_eq!(entry("SELECT 1; -- done;\n").as_deref(), Some("SELECT 1"));
        // Significant text after the ';' is not a comment, so the entry waits.
        assert_eq!(entry("SELECT 1; 'unterminated\n").as_deref(), None);
    }
}
