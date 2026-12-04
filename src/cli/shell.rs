//! `geekdb shell <data_dir>` — the standalone sqlite-style v1 shell (R17).
//!
//! The shell only uses the public embedded API (`geekdb::v1::{Database,
//! Config, Session}`): statements go through `Session::execute`/`query`,
//! `.read FILE` through `Session::execute_script`, `.tables` through
//! `Database::table_names`. A missing `<data_dir>` is created by
//! `Database::open_with_config`; an existing plain file is rejected before
//! opening so it is never overwritten, a v0.1 directory reports
//! `LegacyFormat`, and a directory held by another process reports
//! `DatabaseBusy` (all exit 1).
//!
//! Input is line oriented. An entry accumulates lines until a top-level `;`
//! outside single-quoted literals (`''` escapes a quote) and `--` comments;
//! only a terminal shows the banner and the `geekdb> `/`   ...> ` prompts, so
//! piped input behaves exactly the same without prompt noise. Statement errors
//! are printed as `error:` + `note:` to stderr and the shell continues; the
//! process exits 1 if any statement or dot command reported an error, 0 when
//! everything succeeded, and 2 on a usage error. EOF (`Ctrl-D`) and
//! `.quit`/`.exit` leave normally and roll back an uncommitted transaction.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use geekdb::v1::{Config, Database, Session};

use super::v1::{run_statement, script_note, write_outcome};
use super::{apply_config_override, render_config, split_flag, take_value, CliError};

pub const SHELL_USAGE: &str = "\
Usage:
  geekdb shell <data_dir> [--config k=v ...] [--stats]
  geekdb shell --help

Arguments:
  <data_dir>        v1 database directory (data.gdb + wal/ + geekdb.lock).
                    Created when missing — a path that does not exist can be
                    opened directly (R17). A path that exists but is not a
                    directory is refused without overwriting it; a v0.1
                    directory is refused with 'legacy v0.1 format' (use
                    `geekdb migrate`); a directory held by another process is
                    refused with 'database busy'.

Options:
  --config k=v      Override a Config field for this run. Keys:
                      buffer_pool_bytes (bytes, >= 1 MiB, multiple of 4096)
                      lock_timeout (milliseconds)
                      wal_segment_bytes (bytes, >= 4096)
                      wal_checkpoint_threshold_bytes (bytes, 0 disables
                        automatic checkpoints)
  --stats           Print 'config: ...' once, then 'stats: pages_read=..
                    rows_visited=.. rows_returned=..' after every statement.
  -h, --help        Print this help and exit 0.

Interactive shell (R17):
  On a terminal the banner and prompts are shown; piped input gets no banner
  and no prompts, with the same statements, dot commands and exit codes.
  Prompt 'geekdb> '; a statement spanning several lines uses the continuation
  prompt '   ...> '. An entry executes at the ';' that ends the statement
  outside single-quoted strings ('it''s' escapes a quote) and '--' comments;
  a ';' inside a string or comment does not split it.
  Dot commands (first token of a fresh entry):
    .help                this command summary
    .tables              print table names, sorted, one per line
    .read FILE           execute a ';' separated SQL script from FILE
    .quit / .exit        leave the shell (EOF/Ctrl-D does the same)

Output (same shapes as the batch front end):
  SELECT           column names, one grid line per row, NULL printed as
                   NULL, booleans as TRUE/FALSE, then '(N row)' / '(N rows)'.
  INSERT/UPDATE/   'N row(s) affected'.
  DELETE
  DDL              'table created', 'table dropped', 'index created',
                   'index dropped'.
  BEGIN/COMMIT/    'transaction started', 'read-only transaction started',
  ROLLBACK         'committed', 'rolled back'.
  Statement errors go to stderr as 'error:' plus an optional 'note:' line and
  the shell keeps running.

Exit codes:
  0  every statement and dot command succeeded (EOF/.quit/.exit; an
     uncommitted transaction is rolled back)
  1  at least one statement or dot command reported an error, or the database
     could not be opened (plain-file path, legacy v0.1 directory, busy lock,
     recovery failure)
  2  invalid command line usage
";

const SHELL_HELP: &str = "\
dot commands:
  .help                show this summary
  .tables              list table names, sorted, one per line
  .read FILE           execute a ';' separated SQL script from FILE
  .quit / .exit        leave the shell (EOF/Ctrl-D does the same)
SQL statements are accumulated line by line and execute at the ';' that ends
the statement outside single-quoted strings ('it''s' escapes a quote) and
'--' comments; an error is reported and the shell stays usable.
";

const BANNER: &str = "\
GeekDB v1 interactive shell (R17)
Type .help for dot commands; end SQL statements with ';', .quit to exit.
";

struct Options {
    data_dir: PathBuf,
    config: Config,
    stats: bool,
}

/// Parse `<data_dir> [--config k=v] [--stats]`. `None` means `--help` was
/// requested and the caller should print [`SHELL_USAGE`].
fn parse_args(args: &[String]) -> Result<Option<Options>, CliError> {
    let mut data_dir: Option<PathBuf> = None;
    let mut config = Config::default();
    let mut stats = false;
    let mut index = 0;

    while index < args.len() {
        let (flag, inline_value) = split_flag(&args[index]);
        match flag {
            "-h" | "--help" => return Ok(None),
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
                        "geekdb shell takes exactly one <data_dir> argument",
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
            "geekdb shell requires a <data_dir> argument (see `geekdb shell --help`)",
        ));
    };
    Ok(Some(Options { data_dir, config, stats }))
}

/// Refuse a path that exists and is not a directory *before* the kernel calls
/// `create_dir_all`: `Database::open` would fail anyway, but this message says
/// explicitly that the existing file was not touched. Symlinks are followed
/// (`metadata`), matching what `create_dir_all` would do.
fn reject_plain_file(path: &Path) -> Result<(), CliError> {
    match std::fs::metadata(path) {
        Ok(meta) if !meta.is_dir() => Err(CliError::io(format!(
            "cannot open v1 database in '{}': path exists but is not a directory; \
             refusing to overwrite it",
            path.display()
        ))),
        _ => Ok(()),
    }
}

pub fn run(args: &[String]) -> Result<(), CliError> {
    let opts = match parse_args(args)? {
        Some(opts) => opts,
        None => {
            let stdout = io::stdout();
            let mut out = stdout.lock();
            out.write_all(SHELL_USAGE.as_bytes())
                .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
            return out
                .flush()
                .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")));
        }
    };

    reject_plain_file(&opts.data_dir)?;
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
    let interactive = io::stdin().is_terminal();
    if interactive {
        out.write_all(BANNER.as_bytes())
            .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    }
    if opts.stats {
        writeln!(out, "config: {}", render_config(db.config()))
            .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    }

    let failed = read_eval_loop(&db, &mut session, &mut out, opts.stats, interactive)?;
    out.flush()
        .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")))?;

    if failed {
        // Every error was already printed at the point of failure; only the
        // exit code remains.
        Err(CliError::reported(1))
    } else {
        Ok(())
    }
}

/// Read entries until EOF or `.quit`/`.exit`. Returns `true` if any statement
/// or dot command reported an error. An uncommitted transaction is rolled
/// back on every exit path from this loop (requirement R17).
fn read_eval_loop(
    db: &Database,
    session: &mut Session,
    out: &mut impl Write,
    stats: bool,
    interactive: bool,
) -> Result<bool, CliError> {
    let io_fail = |e: io::Error| CliError::io(format!("shell I/O failure: {e}"));
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut buffer = String::new();
    let mut failed = false;

    loop {
        if interactive {
            let prompt = if buffer.trim().is_empty() {
                "geekdb> "
            } else {
                "   ...> "
            };
            write!(out, "{prompt}").map_err(io_fail)?;
            out.flush().map_err(io_fail)?;
        }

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
            let (command, argument) = split_dot_command(trimmed);
            match command {
                ".quit" | ".exit" => break,
                ".help" => write!(out, "{SHELL_HELP}").map_err(io_fail)?,
                ".tables" => match db.table_names() {
                    Ok(names) => {
                        for name in names {
                            writeln!(out, "{name}").map_err(io_fail)?;
                        }
                    }
                    Err(err) => {
                        eprintln!("error: .tables: {err}");
                        failed = true;
                    }
                },
                ".read" => {
                    if argument.is_empty() {
                        eprintln!("error: .read requires a file path (try .help)");
                        failed = true;
                    } else if !run_read(out, session, argument, stats)? {
                        failed = true;
                    }
                }
                other => {
                    eprintln!("error: unknown dot command: {other} (try .help)");
                    failed = true;
                }
            }
            continue;
        }

        // A fresh entry is taken verbatim except for surrounding blanks; a
        // continuation line keeps its indentation and blank lines because it
        // may be inside a multi-line TEXT literal.
        buffer.push_str(if continuing { raw } else { trimmed });
        buffer.push('\n');
        // Execute every statement completed on this line. Anything after the
        // last top-level ';' stays in the buffer as a continuation, exactly as
        // if it had been typed on the next line.
        loop {
            let Some(terminator) = next_statement_terminator(&buffer) else {
                break;
            };
            let sql: String = buffer.chars().take(terminator).collect();
            let rest: String = buffer.chars().skip(terminator + 1).collect();
            buffer = rest;
            let sql = sql.trim().to_string();
            if sql.is_empty() {
                continue;
            }
            if let Err(err) = run_statement(out, session, "statement", &sql, stats) {
                eprintln!("error: {}", err.message);
                if let Some(note) = &err.note {
                    eprintln!("note: {note}");
                }
                failed = true;
            }
        }
        if is_blank_or_comments(&buffer) {
            buffer.clear();
        }
    }

    if session.in_transaction() {
        if let Err(err) = session.rollback() {
            eprintln!("error: rollback at exit: {err}");
            failed = true;
        }
    }
    Ok(failed)
}

/// True when `text` holds only whitespace and `--` line comments, i.e. no SQL
/// that still needs a terminator. Used so `SELECT 1; -- done` leaves a fresh
/// prompt and a following dot command is recognised, and so a trailing comment
/// does not pin a dot-command line into an SQL buffer.
fn is_blank_or_comments(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    while i < n {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '-' && i + 1 < n && chars[i + 1] == '-' {
            i += 2;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
        } else {
            return false;
        }
    }
    true
}

/// Char index of the first `;` that completes a statement, or `None` while no
/// statement is complete. Mirrors the kernel tokenizer: a `;` inside a
/// single-quoted literal (`''` is an escaped quote and literals may span
/// lines) or a `--` line comment does not terminate. Returning the *first*
/// top-level `;` lets one line hold several statements, like sqlite3.
fn next_statement_terminator(buffer: &str) -> Option<usize> {
    let chars: Vec<char> = buffer.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    while i < n {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            while i < n {
                if chars[i] == '\'' {
                    if i + 1 < n && chars[i + 1] == '\'' {
                        i += 2; // escaped quote, still inside the literal
                    } else {
                        i += 1;
                        break; // closing quote
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if c == '-' && i + 1 < n && chars[i + 1] == '-' {
            i += 2;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == ';' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Split a dot command line into the command token and the rest (which may be
/// an unquoted path with spaces for `.read`).
fn split_dot_command(line: &str) -> (&str, &str) {
    match line.split_once(char::is_whitespace) {
        Some((command, rest)) => (command, rest.trim()),
        None => (line, ""),
    }
}

/// Execute `.read FILE` through `Session::execute_script` and render every
/// outcome with the shared batch printer. A read/parse/execution error is
/// reported and returns `Ok(false)` so the shell continues; only a stdout I/O
/// failure is fatal.
fn run_read(
    out: &mut impl Write,
    session: &mut Session,
    path: &str,
    stats: bool,
) -> Result<bool, CliError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("error: .read: cannot read '{path}': {err}");
            return Ok(false);
        }
    };
    match session.execute_script(&text) {
        Ok(outcomes) => {
            for outcome in &outcomes {
                let names: Vec<String> =
                    outcome.columns.iter().map(|c| c.label.clone()).collect();
                write_outcome(
                    out,
                    outcome.kind,
                    &names,
                    &outcome.rows,
                    outcome.affected,
                    stats,
                    &outcome.stats,
                    outcome.explain.as_deref(),
                )?;
            }
            Ok(true)
        }
        Err(err) => {
            eprintln!("error: .read: {err}");
            if let Some(note) = script_note(&err) {
                eprintln!("note: {note}");
            }
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_blank_or_comments, next_statement_terminator, split_dot_command};

    fn entry(buffer: &str) -> Option<String> {
        next_statement_terminator(buffer).map(|end| buffer.chars().take(end).collect())
    }

    #[test]
    fn dot_commands_split_on_the_first_whitespace() {
        assert_eq!(split_dot_command(".help"), (".help", ""));
        assert_eq!(split_dot_command(".read notes.sql"), (".read", "notes.sql"));
        assert_eq!(
            split_dot_command(".read /tmp/a b.sql"),
            (".read", "/tmp/a b.sql")
        );
    }

    #[test]
    fn semicolons_inside_strings_and_comments_do_not_end_an_entry() {
        assert_eq!(entry("SELECT 'a;b';\n").as_deref(), Some("SELECT 'a;b'"));
        // The literal is still open, so the ';' at the end of the first line
        // does not complete the entry.
        assert_eq!(entry("INSERT INTO t VALUES (1, 'a;\n").as_deref(), None);
        assert_eq!(
            entry("INSERT INTO t VALUES (1, 'a;\nb');\n").as_deref(),
            Some("INSERT INTO t VALUES (1, 'a;\nb')")
        );
        assert_eq!(
            entry("SELECT id -- pick;\nFROM t;\n").as_deref(),
            Some("SELECT id -- pick;\nFROM t")
        );
        assert_eq!(
            entry("INSERT INTO t VALUES (2, 'c''d;');\n").as_deref(),
            Some("INSERT INTO t VALUES (2, 'c''d;')")
        );
    }

    #[test]
    fn trailing_comments_do_not_hold_a_new_entry_open() {
        assert!(is_blank_or_comments("  \n -- done;\n\t"));
        assert!(!is_blank_or_comments("SELECT 1"));
        assert!(!is_blank_or_comments("-- comment\n.tables\n"));
        assert!(!is_blank_or_comments("'literal'"));
    }

    #[test]
    fn several_statements_on_one_line_complete_one_by_one() {
        let mut rest = "SELECT 1; SELECT 2;\n".to_string();
        let mut seen = Vec::new();
        while let Some(end) = next_statement_terminator(&rest) {
            let sql: String = rest.chars().take(end).collect();
            seen.push(sql.trim().to_string());
            rest = rest.chars().skip(end + 1).collect();
        }
        assert_eq!(seen, vec!["SELECT 1".to_string(), "SELECT 2".to_string()]);
        assert!(rest.trim().is_empty());
    }

    #[test]
    fn reported_errors_carry_only_an_exit_code() {
        let err = crate::cli::CliError::reported(1);
        assert_eq!(err.code, 1);
        assert!(err.message.is_empty());
        assert!(err.note.is_none());
    }
}