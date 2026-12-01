//! GeekDB command line interface (CLI post in spec/interfaces.md §2).
//!
//! Inputs: `--execute SQL` (exactly one statement), `--file PATH` (script),
//! or a script read from stdin. All sources run in command line order inside a
//! single database session. Errors are reported on stderr and produce a
//! non-zero exit code; nothing is swallowed.

use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use geekdb::{Database, DbError, QueryResult, ResultKind, Row, Value};

/// Used when `--data-dir` is omitted; documented in USAGE and docs/quickstart.md.
const DEFAULT_DATA_DIR: &str = "geekdb-data";

const USAGE: &str = "\
GeekDB v0.1 - single-node relational database

Usage:
  geekdb [OPTIONS]
  geekdb [OPTIONS] --execute SQL [--execute SQL ...]
  geekdb [OPTIONS] --file PATH [--file PATH ...]
  geekdb [OPTIONS] < script.sql

Options:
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
Errors are written to stderr as 'error: ...'.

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

/// CLI failure: `code` is the process exit code, `note` is an optional extra
/// stderr line clarifying what happened to the state.
struct CliError {
    code: u8,
    message: String,
    note: Option<String>,
}

impl CliError {
    fn io(message: String) -> Self {
        CliError { code: 1, message, note: None }
    }

    fn sql(label: String, err: &DbError, note: Option<String>) -> Self {
        CliError { code: 1, message: format!("{label}: {err}"), note }
    }

    fn usage(message: impl Into<String>) -> Self {
        CliError { code: 2, message: message.into(), note: None }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {}", err.message);
            if let Some(note) = err.note {
                eprintln!("note: {note}");
            }
            if err.code == 2 {
                eprintln!("try `geekdb --help`");
            }
            ExitCode::from(err.code)
        }
    }
}

fn run() -> Result<(), CliError> {
    let argv: Vec<String> = std::env::args().collect();
    let opts = match parse_args(&argv[1..])? {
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

/// Split `--flag VALUE` and `--flag=VALUE` into (flag, value).
fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((flag, value)) => (flag, Some(value)),
        None => (arg, None),
    }
}

/// Resolve an option value: attached (`--file=x`) or separate (`--file x`).
fn take_value(
    inline: Option<&str>,
    args: &[String],
    index: &mut usize,
    flag: &str,
) -> Result<String, CliError> {
    if let Some(value) = inline {
        return Ok(value.to_string());
    }
    match args.get(*index + 1) {
        Some(next) => {
            *index += 1;
            Ok(next.clone())
        }
        None => Err(CliError::usage(format!("option {flag} requires a value"))),
    }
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
        ResultKind::Select => print_select(out, &result.columns, &result.rows),
        ResultKind::CreateTable => writeln!(out, "table created"),
        ResultKind::Insert | ResultKind::Update | ResultKind::Delete => {
            writeln!(out, "{} row(s) affected", result.affected)
        }
        ResultKind::Begin => writeln!(out, "transaction started"),
        ResultKind::Commit => writeln!(out, "committed"),
        ResultKind::Rollback => writeln!(out, "rolled back"),
    }
}

fn print_select(out: &mut impl Write, columns: &[String], rows: &[Row]) -> io::Result<()> {
    if columns.is_empty() {
        return writeln!(out, "({} row(s))", rows.len());
    }

    let grid: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            (0..columns.len())
                .map(|i| format_value(row.get(i)))
                .collect()
        })
        .collect();

    let widths: Vec<usize> = columns
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let mut width = char_len(name);
            for cell in &grid {
                width = width.max(char_len(&cell[i]));
            }
            width
        })
        .collect();

    write_border(out, &widths)?;
    write_cells(out, columns, &widths)?;
    write_border(out, &widths)?;
    for cell_row in &grid {
        write_cells(out, cell_row, &widths)?;
    }
    if !rows.is_empty() {
        write_border(out, &widths)?;
    }
    writeln!(
        out,
        "({} row{})",
        rows.len(),
        if rows.len() == 1 { "" } else { "s" }
    )
}

fn write_border(out: &mut impl Write, widths: &[usize]) -> io::Result<()> {
    write!(out, "+")?;
    for width in widths {
        write!(out, "{}+", "-".repeat(width + 2))?;
    }
    writeln!(out)
}

fn write_cells(out: &mut impl Write, cells: &[String], widths: &[usize]) -> io::Result<()> {
    write!(out, "|")?;
    for (i, width) in widths.iter().enumerate() {
        let text = cells.get(i).map(String::as_str).unwrap_or("");
        write!(out, " {:<width$} |", text, width = *width)?;
    }
    writeln!(out)
}

fn char_len(text: &str) -> usize {
    text.chars().count()
}

fn format_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "NULL".to_string(),
        Some(Value::BigInt(v)) => v.to_string(),
        Some(Value::Boolean(v)) => (if *v { "TRUE" } else { "FALSE" }).to_string(),
        Some(Value::Text(v)) => v.clone(),
    }
}
