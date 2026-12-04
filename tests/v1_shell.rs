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
        "SELECT id -- pick;\n",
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
