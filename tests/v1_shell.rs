//! tests/v1_shell.rs — R17: `geekdb v1` on a missing directory creates it
//! directly and opens a sqlite-style interactive shell (`-i`/`--shell`; the
//! shell is also the automatic default when stdin is a terminal and no input
//! source was given). `tests/cli.rs` stays untouched as the frozen v0.1
//! regression; this file only drives the v1 subcommand.
//!
//! The terminal auto-start branch cannot be exercised without a pty, so the
//! forced `--shell` flag (same code path, `src/cli/v1.rs::interactive`) reads
//! scripted lines from a pipe; assertions cover prompts, statement execution,
//! multi-line entries, lexical entry completion (a ';' inside a TEXT literal or
//! a `--` comment never splits an entry), dot commands (`.help`/`.tables`/
//! `.stats`/`.checkpoint`/`.quit`), error survival, and that the historical
//! batch behaviour of a piped stdin without `--shell` is unchanged.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const BIN: &str = env!("CARGO_BIN_EXE_geekdb");

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-shell-{tag}-{}-{unique}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir under system temp");
        TempDir(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run the binary with scripted stdin; cwd is an isolated temp directory so a
/// stray default data dir can never land in the repository.
fn run_with_stdin(args: &[&str], stdin_text: &str) -> (i32, String, String) {
    let cwd = TempDir::new("cwd");
    let mut child = Command::new(BIN)
        .args(args)
        .current_dir(cwd.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn geekdb binary");
    {
        let mut pipe = child.stdin.take().expect("piped stdin");
        pipe.write_all(stdin_text.as_bytes())
            .expect("write shell input");
    }
    let output = child.wait_with_output().expect("wait for geekdb");
    assert_repo_clean();
    (
        output.status.code().expect("exit code, not a signal"),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Run without stdin content (equivalent to /dev/null piped in).
fn run_null_stdin(args: &[&str]) -> (i32, String, String) {
    let cwd = TempDir::new("cwd");
    let output = Command::new(BIN)
        .args(args)
        .current_dir(cwd.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn geekdb binary");
    assert_repo_clean();
    (
        output.status.code().expect("exit code, not a signal"),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn assert_repo_clean() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !root.join("geekdb-data").exists(),
        "CLI test left a runtime database in the repository"
    );
}

/// Documented v1 layout (`spec/v1/storage-format.md` §1) as literal names.
fn assert_v1_layout(dir: &Path) {
    assert!(dir.join("data.gdb").is_file(), "missing data.gdb in {dir:?}");
    assert!(dir.join("geekdb.lock").exists(), "missing geekdb.lock in {dir:?}");
    assert!(dir.join("wal").is_dir(), "missing wal/ in {dir:?}");
}

#[test]
fn missing_directory_is_created_and_the_shell_runs_statements() {
    let root = TempDir::new("create");
    // Deeply missing path: R17 says it opens directly, no mkdir ceremony.
    let db_dir = root.path().join("brand/new/nested");
    assert!(!db_dir.exists());
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap(), "--shell"],
        "CREATE TABLE probe (id BIGINT PRIMARY KEY, tag TEXT NOT NULL);\n\
         INSERT INTO probe VALUES (1, 'first');\n\
         SELECT id, tag FROM probe;\n\
         .quit\n",
    );
    assert_eq!(code, 0, "shell session must exit 0; stderr: {stderr}");
    assert_v1_layout(&db_dir);
    assert!(stdout.contains("geekdb> "), "prompt missing from stdout: {stdout}");
    assert!(stdout.contains("table created"), "DDL ack missing: {stdout}");
    assert!(stdout.contains("1 row(s) affected"), "INSERT ack missing: {stdout}");
    assert!(
        stdout.contains("(1 row)") && stdout.contains("first"),
        "SELECT grid missing: {stdout}"
    );

    // Empty stdin (immediate EOF) on another missing path: still creates and
    // exits 0 — no usage error anymore.
    let bare = root.path().join("bare");
    let (code, _, stderr) = run_null_stdin(&["v1", bare.to_str().unwrap(), "-i"]);
    assert_eq!(code, 0, "EOF shell must exit 0; stderr: {stderr}");
    assert_v1_layout(&bare);
}

/// Contiguous runs of lines that are exactly one of `known` — i.e. the
/// listings printed by `.tables` in order of appearance.
fn name_runs(stdout: &str, known: &[&str]) -> Vec<Vec<String>> {
    let mut runs: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for line in stdout.lines() {
        // The prompt is written without a newline, so the first printed line
        // of a result is merged behind it ("geekdb> alpha"). Strip prompts.
        let token = line.trim();
        let token = token
            .strip_prefix("geekdb> ")
            .or_else(|| token.strip_prefix("   ...> "))
            .unwrap_or(token)
            .trim();
        if known.contains(&token) {
            current.push(token.to_string());
        } else if !current.is_empty() {
            runs.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        runs.push(current);
    }
    runs
}

#[test]
fn dot_tables_lists_sorted_names_survives_drop_and_reopens() {
    let root = TempDir::new("tables");
    let db_dir = root.path().join("shop");
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap(), "--shell"],
        ".tables\n\
         CREATE TABLE zeta (id BIGINT PRIMARY KEY);\n\
         CREATE TABLE alpha (id BIGINT PRIMARY KEY);\n\
         CREATE TABLE beta (id BIGINT PRIMARY KEY);\n\
         CREATE UNIQUE INDEX alpha_id ON alpha(id);\n\
         .tables\n\
         DROP TABLE alpha;\n\
         .tables\n\
         .quit\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    // First `.tables` on the freshly created database lists nothing; the
    // second lists all three sorted (index excluded); the third reflects the
    // DROP.
    assert_eq!(
        name_runs(&stdout, &["alpha", "beta", "zeta", "alpha_id"]),
        vec![
            vec!["alpha".to_string(), "beta".to_string(), "zeta".to_string()],
            vec!["beta".to_string(), "zeta".to_string()],
        ],
        "unexpected .tables listings: {stdout}"
    );

    // A second shell process on the same directory sees the persisted catalog.
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap(), "--shell"],
        ".tables\n.quit\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        name_runs(&stdout, &["alpha", "beta", "zeta"]),
        vec![vec!["beta".to_string(), "zeta".to_string()]],
        "reopened catalog mismatch: {stdout}"
    );
}

#[test]
fn shell_survives_statement_and_dot_errors_and_toggles_stats() {
    let root = TempDir::new("errors");
    let db_dir = root.path().join("lib");
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap(), "-i"],
        "SELECT * FROM nope;\n\
         .frobnicate\n\
         CREATE TABLE keep (id BIGINT PRIMARY KEY);\n\
         BEGIN;\n\
         CREATE TABLE txn_t (id BIGINT PRIMARY KEY);\n\
         ROLLBACK;\n\
         .stats\n\
         .stats on\n\
         SELECT id FROM keep;\n\
         .stats off\n\
         SELECT id FROM keep;\n\
         .help\n\
         .checkpoint\n\
         .quit\n",
    );
    assert_eq!(code, 0, "errors must not abort the shell; stderr: {stderr}");
    assert!(
        stderr.contains("error: statement: unknown table: nope"),
        "statement error missing from stderr: {stderr}"
    );
    assert!(
        stderr.contains("unknown dot command: .frobnicate"),
        "dot error missing: {stderr}"
    );
    // The session stayed alive: DDL after the errors ran (both acks).
    assert_eq!(
        stdout.matches("table created").count(),
        2,
        "post-error DDL lost: {stdout}"
    );
    assert!(stdout.contains("rolled back"), "ROLLBACK ack missing: {stdout}");
    // `.stats` with no argument reports the current state: off by default
    // (the `.stats off` switch itself prints nothing).
    assert_eq!(
        stdout.matches("stats: off").count(),
        1,
        "bare .stats must report the default off state: {stdout}"
    );
    // Exactly one per-statement stats trailer — from the SELECT issued while
    // stats were on; the one after `.stats off` prints none.
    assert_eq!(
        stdout.matches("stats: pages_read=").count(),
        1,
        "stats toggle broken: {stdout}"
    );
    assert!(stdout.contains(".quit / .exit"), ".help text missing: {stdout}");
    assert!(
        stdout.contains("checkpoint complete"),
        ".checkpoint ack missing: {stdout}"
    );

    // ROLLBACK really dropped txn_t: a new process lists only `keep`.
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap(), "--shell"],
        ".tables\n.quit\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        name_runs(&stdout, &["keep", "txn_t"]),
        vec![vec!["keep".to_string()]],
        "committed/rolled-back catalog mismatch: {stdout}"
    );
}

#[test]
fn multi_line_entries_and_quoted_semicolons_execute_once() {
    let root = TempDir::new("multiline");
    let db_dir = root.path().join("ml");
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap(), "--shell"],
        "CREATE TABLE t (\n  id BIGINT PRIMARY KEY,\n  note TEXT\n);\n\
         INSERT INTO t VALUES (1, 'a;b');\n\
         SELECT note FROM t;\n\
         ;\n\
         .quit\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    // Continuation prompt shows while the statement is incomplete.
    assert!(
        stdout.contains("   ...>"),
        "continuation prompt missing: {stdout}"
    );
    // The TEXT value containing ';' survived as one statement, one row.
    let rows = stdout.matches("1 row(s) affected").count();
    assert_eq!(rows, 1, "quoted-semicolon INSERT must run exactly once: {stdout}");
    assert!(stdout.contains("a;b"), "grid cell missing: {stdout}");
    // A lone ';' entry is a no-op, not an error.
    assert!(
        !stderr.contains("error: statement:"),
        "bare ';' must not error: {stderr}"
    );
}

#[test]
fn semicolon_inside_literal_or_comment_does_not_split_the_entry() {
    let root = TempDir::new("lexical");
    let db_dir = root.path().join("lex");
    // Review regression: completion is lexical (sqlite3 rule), not the last
    // character of the line — the ';' ending the second line is inside the
    // TEXT literal and the ';' inside the '--' comments never terminates.
    let script = concat!(
        "CREATE TABLE t (id BIGINT PRIMARY KEY, note TEXT);\n",
        "INSERT INTO t VALUES (1, 'a;\n",
        "\n",
        "  b''');\n",
        "SELECT id, note FROM t; -- trailing; comment\n",
        "SELECT id, note -- pick;\n",
        "FROM t;\n",
        ".quit\n",
    );
    let (code, stdout, stderr) =
        run_with_stdin(&["v1", db_dir.to_str().unwrap(), "--shell"], script);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        !stderr.contains("error: statement:"),
        "lexical completion split a valid statement: {stderr}"
    );
    assert_eq!(
        stdout.matches("1 row(s) affected").count(),
        1,
        "the multi-line INSERT must run exactly once: {stdout}"
    );
    // The literal kept the line-ending ';', the blank line, the indentation
    // and the escaped quote; both SELECTs ran once.
    assert!(
        stdout.contains("| a;\n\n  b' |"),
        "multi-line TEXT value mangled: {stdout}"
    );
    assert_eq!(
        stdout.matches("(1 row)").count(),
        2,
        "commented SELECTs must each execute once: {stdout}"
    );

    // The shell-entered value is byte-identical to the batch path (`-c`).
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap(), "-c", "SELECT id, note FROM t"],
        "",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        stdout.contains("| a;\n\n  b' |"),
        "shell/batch value mismatch: {stdout}"
    );
}

#[test]
fn inputs_run_before_the_shell_and_explain_conflicts_exit_two() {
    let root = TempDir::new("mix");
    let db_dir = root.path().join("mixdb");
    let (code, stdout, stderr) = run_with_stdin(
        &[
            "v1",
            db_dir.to_str().unwrap(),
            "-c",
            "CREATE TABLE pre (id BIGINT PRIMARY KEY)",
            "--shell",
        ],
        ".tables\n.quit\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("table created"), "-c ran before shell: {stdout}");
    assert!(
        stdout.contains("pre\n"),
        ".tables must see the -c DDL: {stdout}"
    );

    // A failing -c keeps the historical fatal behaviour (exit 1 before shell).
    let (code, _, stderr) = run_with_stdin(
        &[
            "v1",
            db_dir.to_str().unwrap(),
            "-c",
            "SELECT * FROM definitely_not_here",
            "--shell",
        ],
        ".quit\n",
    );
    assert_eq!(code, 1, "fatal -c failure must still exit 1: {stderr}");

    // --explain conflicts with --shell: usage error, exit 2.
    let (code, _, stderr) = run_null_stdin(&[
        "v1",
        db_dir.to_str().unwrap(),
        "--explain",
        "SELECT 1",
        "--shell",
    ]);
    assert_eq!(code, 2, "conflict must exit 2: {stderr}");
    assert!(
        stderr.contains("--explain cannot be combined"),
        "conflict message missing: {stderr}"
    );
}

#[test]
fn piped_stdin_without_shell_keeps_the_batch_contract() {
    let root = TempDir::new("batch");
    let db_dir = root.path().join("batchdb");
    // Historical behaviour: piped stdin without --shell is a script, parsed as
    // a batch. No prompts may leak into the output.
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap()],
        "CREATE TABLE batch_t (id BIGINT PRIMARY KEY);\nINSERT INTO batch_t VALUES (1);\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(!stdout.contains("geekdb> "), "batch mode must not prompt: {stdout}");
    assert!(stdout.contains("table created") && stdout.contains("1 row(s) affected"));

    // Batch syntax error still rejects the whole script before execution
    // (unchanged contract), exiting 1 — not a shell.
    let (code, stdout, stderr) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap()],
        "CREATE TABLE good (id BIGINT PRIMARY KEY);\nTHIS IS NOT SQL;\n",
    );
    assert_eq!(code, 1, "script parse error must exit 1: {stderr}");
    assert!(!stdout.contains("geekdb> "), "batch mode must not prompt: {stdout}");
    assert!(
        stderr.contains("the whole script was rejected"),
        "batch note missing: {stderr}"
    );
    let (code, stdout, _) = run_with_stdin(
        &["v1", db_dir.to_str().unwrap(), "-c", "SELECT id FROM good"],
        "",
    );
    assert_eq!(code, 1, "rejected script must not have created `good`: {stdout}");
}

// ---------------------------------------------------------------------------
// `geekdb shell <data_dir>` — standalone R17 entry point (`src/cli/shell.rs`).
// These cases pipe stdin, so the absence of prompts/banner is asserted too.
// ---------------------------------------------------------------------------

#[test]
fn standalone_shell_creates_missing_dir_and_persists_across_processes() {
    let root = TempDir::new("standalone-create");
    let db_dir = root.path().join("brand/new/nested");
    assert!(!db_dir.exists());
    let (code, stdout, stderr) = run_with_stdin(
        &["shell", db_dir.to_str().unwrap(), "--stats"],
        "CREATE TABLE probe (id BIGINT PRIMARY KEY, tag TEXT NOT NULL);\n\
         INSERT INTO probe VALUES (1, 'first');\n",
    );
    assert_eq!(code, 0, "all statements succeeded; stderr: {stderr}");
    assert_v1_layout(&db_dir);
    assert!(
        !stdout.contains("geekdb> ") && !stdout.contains("   ...> "),
        "piped shell must not print prompts: {stdout}"
    );
    assert!(stdout.contains("table created"), "DDL ack missing: {stdout}");
    assert!(stdout.contains("1 row(s) affected"), "INSERT ack missing: {stdout}");
    assert!(stdout.contains("config: buffer_pool_bytes="), "--stats config missing: {stdout}");
    assert!(stdout.contains("stats: pages_read="), "--stats trailer missing: {stdout}");

    // A second process reopens the directory and sees the committed row and
    // table; `.quit` exits 0.
    let (code, stdout, stderr) = run_with_stdin(
        &["shell", db_dir.to_str().unwrap()],
        "SELECT id, tag FROM probe;\n.tables\n.quit\n",
    );
    assert_eq!(code, 0, "reopen failed: {stderr}");
    assert!(
        stdout.contains("(1 row)") && stdout.contains("| 1  | first |"),
        "persisted row missing: {stdout}"
    );
    assert_eq!(
        name_runs(&stdout, &["probe"]),
        vec![vec!["probe".to_string()]],
        ".tables after reopen must list probe: {stdout}"
    );
}

#[test]
fn standalone_shell_multiline_and_quoted_or_commented_semicolons() {
    let root = TempDir::new("standalone-lexical");
    let db_dir = root.path().join("lex");
    // Multi-line DDL; a TEXT literal spanning lines with a ';' at the end of
    // its first line, a blank line and an escaped quote; and a ';' inside a
    // `--` comment in the middle of a SELECT.
    let script = concat!(
        "CREATE TABLE t (\n",
        "  id BIGINT PRIMARY KEY,\n",
        "  note TEXT\n",
        ");\n",
        "INSERT INTO t VALUES (1, 'a;\n",
        "\n",
        "  b''');\n",
        "SELECT id, note -- pick;\n",
        "FROM t;\n",
        ".quit\n",
    );
    let (code, stdout, stderr) =
        run_with_stdin(&["shell", db_dir.to_str().unwrap()], script);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        !stderr.contains("error:"),
        "lexical completion split a valid statement: {stderr}"
    );
    assert_eq!(
        stdout.matches("1 row(s) affected").count(),
        1,
        "the multi-line INSERT must run exactly once: {stdout}"
    );
    assert!(
        stdout.contains("| a;\n\n  b' |"),
        "multi-line TEXT value mangled: {stdout}"
    );
    assert_eq!(
        stdout.matches("(1 row)").count(),
        1,
        "commented SELECT must execute once: {stdout}"
    );
    assert!(
        !stdout.contains("geekdb> ") && !stdout.contains("   ...> "),
        "piped shell must not print prompts: {stdout}"
    );
}

#[test]
fn standalone_shell_dot_commands_help_tables_read_and_exit() {
    let root = TempDir::new("standalone-dots");
    let db_dir = root.path().join("dots");
    let script_path = root.path().join("load.sql");
    fs::write(
        &script_path,
        "CREATE TABLE loaded (id BIGINT PRIMARY KEY);\n\
         INSERT INTO loaded VALUES (7);\n\
         SELECT id FROM loaded;\n",
    )
    .expect("write .read script");
    let read_command = format!(".read {}\n", script_path.display());
    let input = format!(
        ".help\n\
         .tables\n\
         {read_command}\
         .tables\n\
         .exit\n"
    );
    let (code, stdout, stderr) =
        run_with_stdin(&["shell", db_dir.to_str().unwrap()], &input);
    assert_eq!(code, 0, "dot commands succeeded; stderr: {stderr}");
    assert!(
        stdout.contains(".read FILE") && stdout.contains(".quit / .exit"),
        ".help text missing commands: {stdout}"
    );
    // `.read` goes through execute_script and renders every outcome.
    assert!(stdout.contains("table created"), ".read DDL output missing: {stdout}");
    assert!(stdout.contains("1 row(s) affected"), ".read INSERT output missing: {stdout}");
    assert!(
        stdout.contains("(1 row)") && stdout.contains("| 7  |"),
        ".read SELECT output missing: {stdout}"
    );
    // The first `.tables` is empty, the second lists the table created by
    // `.read`; `.exit` left the shell normally.
    assert_eq!(
        name_runs(&stdout, &["loaded"]),
        vec![vec!["loaded".to_string()]],
        ".tables mismatch: {stdout}"
    );
    // A missing .read file is reported but does not abort the shell; the run
    // still exits 1 because a dot command failed.
    let missing = root.path().join("missing.sql");
    let input = format!(".read {}\n.tables\n.quit\n", missing.display());
    let (code, stdout, stderr) =
        run_with_stdin(&["shell", db_dir.to_str().unwrap()], &input);
    assert_eq!(code, 1, "failed .read must exit 1; stderr: {stderr}");
    assert!(
        stderr.contains("error: .read: cannot read"),
        "missing .read error absent: {stderr}"
    );
    assert!(
        stdout.contains("loaded"),
        "shell must continue after a failed .read: {stdout}"
    );
}

#[test]
fn standalone_shell_reports_statement_errors_and_exit_codes() {
    let root = TempDir::new("standalone-errors");
    let db_dir = root.path().join("errors");
    let (code, stdout, stderr) = run_with_stdin(
        &["shell", db_dir.to_str().unwrap()],
        "CREATE TABLE keep (id BIGINT PRIMARY KEY);\n\
         SELECT * FROM nope;\n\
         INSERT INTO keep VALUES (1);\n\
         .frobnicate\n",
    );
    assert_eq!(code, 1, "any failed statement/dot command means exit 1: {stderr}");
    assert!(
        stderr.contains("error: statement: unknown table: nope"),
        "statement error missing: {stderr}"
    );
    assert!(
        stderr.contains("note:"),
        "statement error note missing: {stderr}"
    );
    assert!(
        stderr.contains("unknown dot command: .frobnicate"),
        "dot command error missing: {stderr}"
    );
    assert!(stdout.contains("table created"), "DDL before the error missing: {stdout}");
    assert!(
        stdout.contains("1 row(s) affected"),
        "shell did not continue after the error: {stdout}"
    );

    // An all-success session exits 0 and sees the row inserted after the error.
    let (code, stdout, stderr) = run_with_stdin(
        &["shell", db_dir.to_str().unwrap()],
        "SELECT id FROM keep;\n",
    );
    assert_eq!(code, 0, "successful session must exit 0: {stderr}");
    assert!(
        stdout.contains("(1 row)") && stdout.contains("| 1  |"),
        "row inserted after the reported error is missing: {stdout}"
    );

    // Usage errors exit 2.
    let (code, _, stderr) = run_null_stdin(&["shell"]);
    assert_eq!(code, 2, "missing data_dir must be a usage error: {stderr}");
    assert!(
        stderr.contains("requires a <data_dir>"),
        "missing data_dir message absent: {stderr}"
    );
    let (code, _, stderr) =
        run_null_stdin(&["shell", db_dir.to_str().unwrap(), "--bogus"]);
    assert_eq!(code, 2, "unknown option must be a usage error: {stderr}");
    assert!(stderr.contains("unknown option"), "unknown option message absent: {stderr}");
}

#[test]
fn standalone_shell_eof_rolls_back_an_uncommitted_transaction() {
    let root = TempDir::new("standalone-eof");
    let db_dir = root.path().join("eof");
    // All three statements succeed, then EOF arrives before COMMIT.
    let (code, stdout, stderr) = run_with_stdin(
        &["shell", db_dir.to_str().unwrap()],
        "CREATE TABLE t (id BIGINT PRIMARY KEY, tag TEXT);\n\
         BEGIN;\n\
         INSERT INTO t VALUES (1, 'uncommitted');\n",
    );
    assert_eq!(code, 0, "EOF itself is a normal exit: {stderr}");
    assert!(stdout.contains("transaction started"), "BEGIN ack missing: {stdout}");
    assert!(stdout.contains("1 row(s) affected"), "INSERT ack missing: {stdout}");

    // Reopen: the table is committed, the uncommitted row is gone.
    let (code, stdout, stderr) = run_with_stdin(
        &["shell", db_dir.to_str().unwrap()],
        "SELECT id, tag FROM t;\n.tables\n.quit\n",
    );
    assert_eq!(code, 0, "reopen failed: {stderr}");
    assert!(
        stdout.contains("(0 rows)") && !stdout.contains("uncommitted"),
        "uncommitted transaction was not rolled back: {stdout}"
    );
    assert_eq!(
        name_runs(&stdout, &["t"]),
        vec![vec!["t".to_string()]],
        "committed DDL must survive the rollback: {stdout}"
    );
}

#[test]
fn standalone_shell_refuses_plain_files_legacy_dirs_and_busy_locks() {
    let root = TempDir::new("standalone-refuse");

    // 1. A plain file is rejected without being overwritten.
    let plain = root.path().join("plain.db");
    fs::write(&plain, b"do not overwrite me").expect("write plain file");
    let (code, _, stderr) = run_null_stdin(&["shell", plain.to_str().unwrap()]);
    assert_eq!(code, 1, "plain file must be refused: {stderr}");
    assert!(
        stderr.contains("not a directory") && stderr.contains("refusing to overwrite"),
        "plain-file message missing: {stderr}"
    );
    assert_eq!(
        fs::read(&plain).expect("plain file still readable"),
        b"do not overwrite me",
        "plain file was modified"
    );

    // 2. A v0.1 directory (geekdb.wal, no data.gdb) is refused as legacy.
    let legacy = root.path().join("legacy");
    fs::create_dir_all(&legacy).expect("create legacy dir");
    fs::write(legacy.join("geekdb.wal"), b"").expect("write legacy WAL");
    let (code, _, stderr) = run_null_stdin(&["shell", legacy.to_str().unwrap()]);
    assert_eq!(code, 1, "v0.1 directory must be refused: {stderr}");
    assert!(
        stderr.contains("legacy v0.1 format"),
        "LegacyFormat message missing: {stderr}"
    );
    assert!(!legacy.join("data.gdb").exists(), "legacy dir must not become v1");

    // 3. A second process is refused with DatabaseBusy while the test process
    // holds the exclusive lock.
    let busy = root.path().join("busy");
    let held = geekdb::v1::Database::open(&busy).expect("hold v1 lock");
    let (code, _, stderr) = run_null_stdin(&["shell", busy.to_str().unwrap()]);
    assert_eq!(code, 1, "busy database must be refused: {stderr}");
    assert!(
        stderr.contains("database busy"),
        "DatabaseBusy message missing: {stderr}"
    );
    drop(held);
    let (code, _, stderr) = run_with_stdin(
        &["shell", busy.to_str().unwrap()],
        ".tables\n.quit\n",
    );
    assert_eq!(code, 0, "lock must be available after the holder closes: {stderr}");
}

#[test]
fn standalone_shell_help_is_documented_in_both_usage_texts() {
    // The shared `geekdb --help` and the v1 help append the shell entry.
    for args in [&["--help"][..], &["v1", "--help"][..]] {
        let (code, stdout, stderr) = run_null_stdin(args);
        assert_eq!(code, 0, "help must exit 0 for {args:?}: {stderr}");
        assert!(
            stdout.contains("geekdb shell <data_dir>"),
            "shell entry missing from {args:?} help: {stdout}"
        );
    }
    // The shell's own help documents its options and dot commands.
    let (code, stdout, stderr) = run_null_stdin(&["shell", "--help"]);
    assert_eq!(code, 0, "shell --help must exit 0: {stderr}");
    for expected in ["Usage:", "--config", "--stats", ".read FILE", ".tables", "Exit codes:"] {
        assert!(
            stdout.contains(expected),
            "shell --help must document {expected:?}: {stdout}"
        );
    }
    // Unknown subcommands point at the new entry.
    let (code, _, stderr) = run_null_stdin(&["nonesuch"]);
    assert_eq!(code, 2, "unknown subcommand must exit 2: {stderr}");
    assert!(
        stderr.contains("expected v1, shell"),
        "unknown subcommand hint missing shell: {stderr}"
    );
}

#[test]
fn standalone_shell_executes_several_statements_on_one_line() {
    let root = TempDir::new("standalone-one-line");
    let db_dir = root.path().join("one-line");
    // sqlite3 executes each top-level ';' as it is seen; the standalone shell
    // does the same instead of rejecting the rest of the line.
    let (code, stdout, stderr) = run_with_stdin(
        &["shell", db_dir.to_str().unwrap()],
        "CREATE TABLE one (id BIGINT PRIMARY KEY); \
         INSERT INTO one VALUES (1); \
         SELECT id FROM one;\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("table created"), "first statement missing: {stdout}");
    assert!(
        stdout.contains("1 row(s) affected"),
        "second statement missing: {stdout}"
    );
    assert!(
        stdout.contains("(1 row)") && stdout.contains("| 1  |"),
        "third statement missing: {stdout}"
    );
    assert!(!stderr.contains("error:"), "unexpected error: {stderr}");
}
