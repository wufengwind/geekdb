//! The v0.1 command line front end (spec/interfaces.md §2).
//!
//! This is the frozen historical regression: default invocation, options,
//! output shapes and exit codes are exactly what `tests/cli.rs` asserts, and
//! they drive the v0.1 in-memory engine through `geekdb::Database`. The v1
//! kernel has its own subcommand (`geekdb v1`, see `super::v1`); switching the
//! default engine over is a release decision owned by the controller
//! (`spec/v1/api.md` §3/§6), not something this file may silently change.

use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use geekdb::{Database, DbError, QueryResult, ResultKind};

use super::{print_grid, split_flag, take_value, CliError};

/// Used when `--data-dir` is omitted; documented in USAGE and docs/quickstart.md.
const DEFAULT_DATA_DIR: &str = "geekdb-data";

pub const USAGE: &str = "\
GeekDB - single-node embedded relational database

Usage:
  geekdb [OPTIONS]                                   v0.1 prototype engine
  geekdb [OPTIONS] --execute SQL [--execute SQL ...]
  geekdb [OPTIONS] --file PATH [--file PATH ...]
  geekdb [OPTIONS] < script.sql
  geekdb v1 <data_dir> [V1 OPTIONS]                   v1 kernel (product engine)
  geekdb shell <data_dir> [--config k=v] [--stats]   standalone v1 interactive shell (R17)
  geekdb migrate <v0_dir> <v1_dir>                   v0.1 catalog -> new v1 database
  geekdb checkpoint <data_dir>                       explicit v1 checkpoint
  geekdb v1 --help                                   v1 kernel options

Options (v0.1 engine):
  --data-dir PATH   Directory holding geekdb.wal. Created if missing.
                    Default: './geekdb-data' relative to the current
                    working directory.
  --execute SQL     Execute exactly one statement (optional trailing ';').
  --file PATH       Execute a ';' separated SQL script read from a file.
  -h, --help        Print this help and exit 0.

Values may be attached (`--file=script.sql`) or separate (`--file script.sql`).
Use the attached form when a value starts with '-', otherwise the next option
is taken as the value.

--execute and --file may be repeated and are executed in command line
order in one session. If neither is given and stdin is not a terminal,
the whole of stdin is read and executed as a script; empty stdin is a
no-op. A script stops at the first failing statement and only the error
is printed; statements that already succeeded stay applied (they are
committed unless an explicit transaction is still open).

Output:
  SELECT           column names, one grid line per row, NULL printed as
                   NULL, booleans as TRUE/FALSE, text printed as-is,
                   then '(N row)' / '(N rows)'.
  INSERT/UPDATE/   'N row(s) affected'.
  DELETE
  CREATE TABLE     'table created'.
  BEGIN/COMMIT/    'transaction started', 'committed', 'rolled back'.
  ROLLBACK

The v1 subcommands print the same grid and 'N row(s) affected' shapes; see
`geekdb v1 --help` for its options (-c/--command, --file, -i/--shell, --stats,
--explain, --config). With no input source on a terminal, `geekdb v1 <dir>`
creates the directory when missing and opens an sqlite-style interactive shell.

Exit codes:
  0  success
  1  SQL error, I/O error (unreadable script), or database open/recovery
     failure (for example a corrupted WAL)
  2  invalid command line usage (unknown option, missing value, no input)
";

/// Where a piece of SQL comes from.
enum Source {
    Execute { sql: String },
    File { path: PathBuf },
    Stdin,
}

impl Source {
    fn label(&self) -> String {
        match self {
            Source::Execute { .. } => "--execute".to_string(),
            Source::File { path } => format!("file {}", path.display()),
            Source::Stdin => "stdin".to_string(),
        }
    }
}

struct Options {
    data_dir: PathBuf,
    sources: Vec<Source>,
}

pub fn run(args: &[String]) -> Result<(), CliError> {
    let opts = match parse_args(args)? {
        Some(opts) => opts,
        None => {
            // --help: normal exit with usage on stdout.
            let stdout = io::stdout();
            let mut out = stdout.lock();
            out.write_all(USAGE.as_bytes())
                .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
            return out
                .flush()
                .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")));
        }
    };

    let mut sources = opts.sources;
    if sources.is_empty() {
        if io::stdin().is_terminal() {
            return Err(CliError::usage(
                "no SQL input: use --execute SQL, --file PATH, or pipe a script to stdin",
            ));
        }
        sources.push(Source::Stdin);
    }

    // Fail before touching the data directory if a script cannot be opened.
    for source in &sources {
        if let Source::File { path } = source {
            std::fs::File::open(path).map_err(|e| {
                CliError::io(format!("cannot read SQL file '{}': {e}", path.display()))
            })?;
        }
    }

    let mut db = Database::open(&opts.data_dir).map_err(|e| {
        CliError::io(format!(
            "cannot open database in '{}': {e}",
            opts.data_dir.display()
        ))
    })?;

    let stdout = io::stdout();
    let mut out = stdout.lock();
    for source in &sources {
        run_source(&mut db, &mut out, source)?;
    }
    out.flush()
        .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")))
}

fn parse_args(args: &[String]) -> Result<Option<Options>, CliError> {
    let mut data_dir: Option<PathBuf> = None;
    let mut sources: Vec<Source> = Vec::new();
    let mut index = 0;

    while index < args.len() {
        let (flag, inline_value) = split_flag(&args[index]);
        match flag {
            "-h" | "--help" => return Ok(None),
            "--data-dir" => {
                let value = take_value(inline_value, args, &mut index, "--data-dir")?;
                if value.is_empty() {
                    return Err(CliError::usage("--data-dir requires a non-empty path"));
                }
                if data_dir.is_some() {
                    return Err(CliError::usage("--data-dir may only be given once"));
                }
                data_dir = Some(PathBuf::from(value));
            }
            "--execute" => {
                let value = take_value(inline_value, args, &mut index, "--execute")?;
                if value.trim().is_empty() {
                    return Err(CliError::usage("--execute requires non-empty SQL"));
                }
                sources.push(Source::Execute { sql: value });
            }
            "--file" => {
                let value = take_value(inline_value, args, &mut index, "--file")?;
                if value.is_empty() {
                    return Err(CliError::usage("--file requires a non-empty path"));
                }
                sources.push(Source::File {
                    path: PathBuf::from(value),
                });
            }
            other => return Err(CliError::usage(format!("unknown option: {other}"))),
        }
        index += 1;
    }

    Ok(Some(Options {
        data_dir: data_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_DATA_DIR)),
        sources,
    }))
}

fn run_source(db: &mut Database, out: &mut impl Write, source: &Source) -> Result<(), CliError> {
    match source {
        Source::Execute { sql } => {
            let label = source.label();
            let result = db
                .execute(sql)
                .map_err(|e| CliError::sql(label.clone(), &e, statement_note(&e)))?;
            write_result(out, &result)
        }
        Source::File { path } => {
            let text = read_script(path)?;
            run_script(db, out, source.label(), &text)
        }
        Source::Stdin => {
            let text = read_stdin()?;
            run_script(db, out, source.label(), &text)
        }
    }
}

/// `Database::execute_script` is all-or-nothing while parsing and stops at the
/// first failing statement while executing (interfaces.md §4.4). Report which of
/// the two happened so the caller knows whether state may have changed.
fn run_script(
    db: &mut Database,
    out: &mut impl Write,
    label: String,
    sql: &str,
) -> Result<(), CliError> {
    match db.execute_script(sql) {
        Ok(results) => {
            for result in &results {
                write_result(out, result)?;
            }
            Ok(())
        }
        Err(err) => Err(CliError::sql(label, &err, script_note(&err))),
    }
}

fn statement_note(err: &DbError) -> Option<String> {
    match err {
        // Parse errors never touch state (semantics.md §6).
        DbError::Syntax(_) => None,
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
    std::fs::read_to_string(path).map_err(|e| {
        CliError::io(format!("cannot read SQL file '{}': {e}", path.display()))
    })
}

fn read_stdin() -> Result<String, CliError> {
    let mut text = String::new();
    io::stdin()
        .read_to_string(&mut text)
        .map_err(|e| CliError::io(format!("cannot read SQL from stdin: {e}")))?;
    Ok(text)
}

fn write_result(out: &mut impl Write, result: &QueryResult) -> Result<(), CliError> {
    print_result(out, result).map_err(|e| {
        CliError::io(format!("cannot write query result to stdout: {e}"))
    })
}

fn print_result(out: &mut impl Write, result: &QueryResult) -> io::Result<()> {
    match result.kind {
        ResultKind::Select => print_grid(out, &result.columns, &result.rows),
        ResultKind::CreateTable => writeln!(out, "table created"),
        ResultKind::Insert | ResultKind::Update | ResultKind::Delete => {
            writeln!(out, "{} row(s) affected", result.affected)
        }
        ResultKind::Begin => writeln!(out, "transaction started"),
        ResultKind::Commit => writeln!(out, "committed"),
        ResultKind::Rollback => writeln!(out, "rolled back"),
    }
}
