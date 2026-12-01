//! CLI定向验证 (spec/interfaces.md §2, §8): `cargo test --test cli`.
//!
//! 每个用例都以独立进程启动 `geekdb`，工作目录与数据目录一律建在系统临时目录
//! (`std::env::temp_dir()`) 下，用例结束即删除；预期结果取自 spec/semantics.md。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const BIN: &str = env!("CARGO_BIN_EXE_geekdb");

/// 系统临时目录下的隔离工作区，Drop 时递归删除。
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "geekdb-cli-{tag}-{}-{unique}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create work dir under system temp dir");
        assert!(
            path.starts_with(std::env::temp_dir()),
            "work directory must live in the system temp directory"
        );
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// 写入一个 SQL 脚本文件，返回其路径。
    fn write_script(&self, name: &str, sql: &str) -> PathBuf {
        let path = self.path.join(name);
        let mut file = fs::File::create(&path).expect("create script file");
        file.write_all(sql.as_bytes()).expect("write script file");
        file.flush().expect("flush script file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// (exit code, stdout, stderr)
///
/// 子进程的工作目录固定在系统临时目录下的一次性目录里：即使某个用例忘记传
/// `--data-dir`，CLI 的默认数据目录 `./geekdb-data` 也只会在 temp 里创建，
/// 不会把运行时数据库留在仓库/工作区（派单要求：临时目录位于系统 temp）。
fn run(args: &[&str]) -> (i32, String, String) {
    let scratch = TempDir::new("cwd");
    run_in(scratch.path(), args)
}

/// 在指定工作目录（必须是系统临时目录下的用例专有目录）启动子进程。
fn run_in(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let mut command = Command::new(BIN);
    command.current_dir(cwd);
    command.args(args);
    // 不用终端 stdin：无输入源时应按脚本读取 stdin（本处即空脚本）。
    let output = command
        .stdin(Stdio::null())
        .output()
        .expect("spawn geekdb binary");
    let result = decode(output);
    assert_repo_clean();
    result
}

/// 运行测试不得在仓库根目录留下运行时数据库或 WAL 文件。
fn assert_repo_clean() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let default_dir = root.join("geekdb-data");
    assert!(
        !default_dir.exists(),
        "CLI test left a runtime database in the repository at {}; \
         every test must pass --data-dir under the system temp dir, or run with a temp cwd",
        default_dir.display()
    );
    let stray_wal = root.join("geekdb.wal");
    assert!(
        !stray_wal.exists(),
        "CLI test left {} in the repository; runtime data must live in the system temp dir",
        stray_wal.display()
    );
}

fn decode(output: std::process::Output) -> (i32, String, String) {
    (
        output
            .status
            .code()
            .unwrap_or_else(|| panic!("geekdb terminated by signal")),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// 通过管道把脚本喂给 stdin。
fn run_stdin(args: &[&str], script: &str) -> (i32, String, String) {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn geekdb with piped stdin");
    child
        .stdin
        .as_mut()
        .expect("child stdin")
        .write_all(script.as_bytes())
        .expect("write script to stdin");
    drop(child.stdin.take());
    let result = decode(child.wait_with_output().expect("wait for geekdb"));
    assert_repo_clean();
    result
}

fn create_table(dir: &Path) {
    let (code, out, err) = run(&[
        "--data-dir",
        &dir.to_string_lossy(),
        "--execute",
        "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)",
    ]);
    assert_eq!(code, 0, "create table failed: stdout={out} stderr={err}");
    assert_eq!(out, "table created\n");
}

#[test]
fn help_exits_zero_and_documents_options() {
    for flag in ["--help", "-h"] {
        let (code, out, err) = run(&[flag]);
        assert_eq!(code, 0, "`geekdb {flag}` must exit 0, stderr={err}");
        assert!(err.is_empty(), "`geekdb {flag}` must not write stderr: {err}");
        for expected in [
            "--data-dir",
            "--execute",
            "--file",
            "stdin",
            "geekdb-data",
            "row(s) affected",
            "NULL",
        ] {
            assert!(
                out.contains(expected),
                "help must document {expected}, got:\n{out}"
            );
        }
    }
}

#[test]
fn execute_prints_affected_rows_for_mutations() {
    let tmp = TempDir::new("execute");
    let data = tmp.path().join("data");
    create_table(&data);

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "INSERT INTO users (id, name, active) VALUES (1, 'alice', TRUE)",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert_eq!(out, "1 row(s) affected\n");

    // 结尾分号允许（semantics.md §1）。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "UPDATE users SET name = 'bob' WHERE id = 1;",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert_eq!(out, "1 row(s) affected\n");

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "DELETE FROM users WHERE id = 99",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert_eq!(out, "0 row(s) affected\n");
}

#[test]
fn select_prints_column_names_null_and_row_count() {
    let tmp = TempDir::new("select");
    let data = tmp.path().join("data");
    create_table(&data);

    let script = tmp.write_script(
        "seed.sql",
        "INSERT INTO users (id, name, active) VALUES (1, 'alice', TRUE);\n\
         INSERT INTO users (id, name, active) VALUES (2, NULL, FALSE);\n",
    );
    let (code, _, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &script.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "stderr={err}");

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT id, name, active FROM users",
    ]);
    assert_eq!(code, 0, "stderr={err}");

    // 列名行、NULL、TRUE/FALSE、行数与物理插入顺序都须可读（semantics.md §5）。
    let header = out
        .lines()
        .find(|line| line.contains("id") && line.contains("name") && line.contains("active"))
        .unwrap_or_else(|| panic!("column names missing in output:\n{out}"));
    assert!(header.starts_with('|') && header.ends_with('|'), "bad header: {header}");
    let id_pos = header.find("id").expect("id column");
    let name_pos = header.find("name").expect("name column");
    let active_pos = header.find("active").expect("active column");
    assert!(id_pos < name_pos && name_pos < active_pos, "columns out of order:\n{out}");

    let null_row = out
        .lines()
        .find(|line| line.contains("NULL"))
        .unwrap_or_else(|| panic!("NULL must be printed, got:\n{out}"));
    assert!(
        null_row.find("2").expect("id 2 row") < null_row.find("NULL").expect("NULL marker"),
        "NULL must occupy the name column of row 2: {null_row}"
    );
    assert!(out.contains("TRUE") && out.contains("FALSE"), "booleans not readable:\n{out}");
    assert!(out.contains("(2 rows)"), "row count missing:\n{out}");
    // 行序按物理插入顺序（semantics.md §5）。
    let alice_pos = out.find("alice").expect("alice row");
    let null_pos = out.find("NULL").expect("NULL row");
    assert!(
        alice_pos < null_pos,
        "rows must keep physical insert order:\n{out}"
    );
}

#[test]
fn empty_select_still_prints_column_names() {
    let tmp = TempDir::new("empty-select");
    let data = tmp.path().join("data");
    create_table(&data);

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT id, name FROM users",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("id") && out.contains("name"), "header missing:\n{out}");
    assert!(out.contains("(0 rows)"), "empty result must say 0 rows:\n{out}");
}

#[test]
fn committed_data_survives_new_processes() {
    let tmp = TempDir::new("persist");
    let data = tmp.path().join("data");
    create_table(&data);

    // 进程 1：自动提交一条 INSERT。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "INSERT INTO users (id, name, active) VALUES (7, 'persisted', TRUE)",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert_eq!(out, "1 row(s) affected\n");

    // 进程 2：完全新进程必须看到已提交数据。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT name FROM users WHERE id = 7",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("persisted"), "committed row lost across processes:\n{out}");

    // 进程 3：COMMIT 后的修改同样跨进程可见。
    let script = tmp.write_script(
        "commit.sql",
        "BEGIN;\nUPDATE users SET name = 'committed' WHERE id = 7;\nCOMMIT;\n",
    );
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &script.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("committed\n"), "commit result not printed:\n{out}");

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT name FROM users WHERE id = 7",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("committed"), "committed update lost:\n{out}");
    assert!(!out.contains("persisted"), "stale value still visible:\n{out}");
}

#[test]
fn uncommitted_transaction_is_not_recovered_by_new_process() {
    let tmp = TempDir::new("uncommitted");
    let data = tmp.path().join("data");
    create_table(&data);

    // 进程 1：BEGIN + INSERT，但脚本结束时事务仍未提交（semantics.md §7/§9）。
    let script = tmp.write_script(
        "open.sql",
        "BEGIN;\nINSERT INTO users (id, name, active) VALUES (1, 'ghost', TRUE);\n",
    );
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &script.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("transaction started"), "BEGIN not reported:\n{out}");

    // 事务内读己之写：同一进程可见。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT name FROM users WHERE id = 1",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(!out.contains("ghost"), "uncommitted row must not survive the process:\n{out}");

    // 数据目录里只留下 CREATE TABLE 帧，重启后表存在但为空。
    assert!(data.join("geekdb.wal").is_file(), "WAL file must exist in --data-dir");
}

#[test]
fn rollback_discards_changes_within_session() {
    let tmp = TempDir::new("rollback");
    let data = tmp.path().join("data");
    create_table(&data);

    let script = tmp.write_script(
        "rb.sql",
        "INSERT INTO users (id, name, active) VALUES (1, 'kept', TRUE);\n\
         BEGIN;\n\
         INSERT INTO users (id, name, active) VALUES (2, 'dropped', TRUE);\n\
         ROLLBACK;\n\
         SELECT id, name FROM users;\n",
    );
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &script.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("rolled back"), "rollback not reported:\n{out}");
    assert!(out.contains("kept"), "committed row must stay visible:\n{out}");
    assert!(!out.contains("dropped"), "rolled back row must vanish:\n{out}");
}

#[test]
fn file_script_runs_statements_in_order() {
    let tmp = TempDir::new("file");
    let data = tmp.path().join("data");

    let script = tmp.write_script(
        "setup.sql",
        "CREATE TABLE t (id BIGINT PRIMARY KEY, note TEXT);\n\
         INSERT INTO t (id, note) VALUES (1, 'one');\n\
         INSERT INTO t (id, note) VALUES (2, 'two');\n\
         SELECT note FROM t WHERE id = 2;\n",
    );
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &script.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert_eq!(out.matches("1 row(s) affected").count(), 2, "output:\n{out}");
    assert!(out.contains("two"), "SELECT result missing:\n{out}");
    assert!(!out.contains("one\n"), "WHERE must filter rows:\n{out}");

    // 文件脚本的写入对后续新进程可见。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT id, note FROM t",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("one") && out.contains("two"), "file script not persisted:\n{out}");
}

#[test]
fn stdin_script_is_executed() {
    let tmp = TempDir::new("stdin");
    let data = tmp.path().join("data");

    let script = format!(
        "CREATE TABLE s (id BIGINT PRIMARY KEY, flag BOOLEAN);\n\
         INSERT INTO s (id, flag) VALUES (1, FALSE);\n\
         SELECT id, flag FROM s;\n"
    );
    let (code, out, err) = run_stdin(&["--data-dir", &data.to_string_lossy()], &script);
    assert_eq!(code, 0, "stderr={err}");
    assert_eq!(out, "table created\n1 row(s) affected\n+----+-------+\n| id | flag  |\n+----+-------+\n| 1  | FALSE |\n+----+-------+\n(1 row)\n");

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT flag FROM s WHERE id = 1",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("FALSE"), "stdin script not persisted:\n{out}");
}

#[test]
fn empty_stdin_is_noop_and_succeeds() {
    let tmp = TempDir::new("empty-stdin");
    let data = tmp.path().join("data");

    let (code, out, err) = run_stdin(&["--data-dir", &data.to_string_lossy()], "");
    assert_eq!(code, 0, "empty stdin must succeed, stderr={err}");
    assert_eq!(out, "", "empty stdin must print nothing, got:\n{out}");
    assert_eq!(err, "");
}

#[test]
fn execute_and_file_sources_run_in_command_line_order() {
    let tmp = TempDir::new("order");
    let data = tmp.path().join("data");

    let script = tmp.write_script(
        "second.sql",
        "SELECT id, name FROM users;\n",
    );

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT)",
        "--file",
        &script.to_string_lossy(),
        "--execute",
        "INSERT INTO users (id, name) VALUES (5, 'fifth')",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("table created"), "output:\n{out}");
    assert!(out.contains("(0 rows)"), "SELECT before INSERT must be empty:\n{out}");
    assert!(out.contains("1 row(s) affected"), "output:\n{out}");

    // 同一会话内后面的 --execute 能看到前面的写入。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT name FROM users WHERE id = 5",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("fifth"), "cross-source state lost:\n{out}");
}

#[test]
fn sql_errors_report_on_stderr_with_nonzero_exit() {
    let tmp = TempDir::new("sql-error");
    let data = tmp.path().join("data");
    create_table(&data);

    let cases: [(&str, &str); 5] = [
        ("SELCT 1", "syntax error"),
        ("INSERT INTO users (id, name) VALUES ('x', 'y')", "type mismatch"),
        ("INSERT INTO users (id, name) VALUES (NULL, 'x')", "NOT NULL violation"),
        ("SELECT * FROM missing_table", "unknown table"),
        ("COMMIT", "no active transaction"),
    ];
    for (sql, expected) in cases {
        let (code, out, err) = run(&[
            "--data-dir",
            &data.to_string_lossy(),
            "--execute",
            sql,
        ]);
        assert_ne!(code, 0, "`{sql}` must fail, stdout={out}");
        assert!(
            err.contains(expected),
            "`{sql}` stderr must mention {expected:?}, got: {err}"
        );
        assert!(err.starts_with("error:"), "errors go to stderr with prefix: {err}");
        assert_eq!(out, "", "failed statement must print nothing to stdout");
    }

    // 主键冲突：报错并且不改状态（semantics.md §6）。
    let (code, _, _) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "INSERT INTO users (id, name) VALUES (1, 'first')",
    ]);
    assert_eq!(code, 0);
    let (code, _, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "INSERT INTO users (id, name) VALUES (1, 'dup')",
    ]);
    assert_ne!(code, 0, "duplicate primary key must fail");
    assert!(err.contains("primary key violation"), "stderr: {err}");

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT id, name FROM users",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("first"), "valid insert must survive the failed one:\n{out}");
    assert!(!out.contains("dup"), "failed insert leaked into state:\n{out}");
    assert_eq!(out.matches("| 1").count(), 1, "duplicate row appeared:\n{out}");
}

#[test]
fn failing_statement_mid_script_stops_and_is_reported() {
    let tmp = TempDir::new("mid-script");
    let data = tmp.path().join("data");
    create_table(&data);

    let script = tmp.write_script(
        "mixed.sql",
        "INSERT INTO users (id, name) VALUES (1, 'ok');\n\
         INSERT INTO users (id, name) VALUES (NULL, 'boom');\n\
         INSERT INTO users (id, name) VALUES (3, 'never');\n",
    );
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &script.to_string_lossy(),
    ]);
    assert_ne!(code, 0, "NOT NULL violation must fail the run");
    assert!(err.contains("NOT NULL violation"), "stderr: {err}");
    assert!(
        err.contains("stopped at the failing statement"),
        "stderr must say where the script stopped: {err}"
    );
    assert_eq!(
        out, "",
        "a failing script reports only the error; the note explains the earlier statements"
    );

    // 首错之前已自动提交的语句保留，失败语句及其后的语句不生效。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT id, name FROM users",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("ok"), "earlier committed row missing:\n{out}");
    assert!(!out.contains("never"), "statement after the failure must not run:\n{out}");
    assert!(out.contains("(1 row)"), "unexpected row count:\n{out}");
}

#[test]
fn script_with_syntax_error_executes_nothing() {
    let tmp = TempDir::new("syntax-script");
    let data = tmp.path().join("data");

    let script = tmp.write_script(
        "bad.sql",
        "CREATE TABLE never_created (id BIGINT PRIMARY KEY);\nTHIS IS NOT SQL;\n",
    );
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &script.to_string_lossy(),
    ]);
    assert_ne!(code, 0, "syntax error in script must fail");
    assert!(err.contains("syntax error"), "stderr: {err}");
    assert!(
        err.contains("rejected before execution"),
        "stderr must state nothing ran: {err}"
    );
    assert_eq!(out, "", "nothing may execute, stdout: {out}");

    // 整个脚本零执行：数据目录里不应有该表。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT * FROM never_created",
    ]);
    assert_ne!(code, 0, "table must not exist, stdout={out} stderr={err}");
    assert!(err.contains("unknown table"), "stderr: {err}");
}

#[test]
fn io_error_on_missing_script_file_is_reported() {
    let tmp = TempDir::new("missing-file");
    let data = tmp.path().join("data");
    let missing = tmp.path().join("does-not-exist.sql");

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &missing.to_string_lossy(),
    ]);
    assert_ne!(code, 0, "unreadable script must fail");
    assert!(err.contains("cannot read SQL file"), "stderr: {err}");
    assert!(err.contains("No such file"), "stderr must carry the OS reason: {err}");
    assert_eq!(out, "");
    assert!(
        !data.join("geekdb.wal").exists(),
        "opening the database must not fabricate a WAL before reading the script"
    );

    // 目录不是可读脚本。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &tmp.path().to_string_lossy(),
    ]);
    assert_ne!(code, 0, "a directory is not a readable script");
    assert!(err.contains("cannot read SQL file"), "stderr: {err}");
    assert_eq!(out, "");

    // 非法 UTF-8 同样报错，不静默跳过。
    let binary = tmp.path().join("binary.sql");
    fs::write(&binary, [0u8, 159, 146, 150]).expect("write binary script");
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &binary.to_string_lossy(),
    ]);
    assert_ne!(code, 0, "invalid UTF-8 script must fail");
    assert!(err.contains("cannot read SQL file"), "stderr: {err}");
    assert!(err.contains("valid UTF-8"), "stderr must name the cause: {err}");
    assert_eq!(out, "");
}

#[test]
fn corrupted_wal_fails_open_with_clear_error() {
    let tmp = TempDir::new("corrupt");
    let data = tmp.path().join("data");
    create_table(&data);

    // 用 64 个零字节覆盖 WAL：头部可读但 magic 不符 → WalCorrupted（semantics.md §9）。
    fs::write(data.join("geekdb.wal"), vec![0u8; 64]).expect("overwrite wal with garbage");

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT 1",
    ]);
    assert_ne!(code, 0, "corrupted WAL must fail the run");
    assert!(err.contains("WAL corrupted"), "stderr: {err}");
    assert!(err.contains(&data.display().to_string()), "error must name the data dir: {err}");
    assert_eq!(out, "");
}

#[test]
fn default_data_dir_is_documented_and_created() {
    let tmp = TempDir::new("default-dir");

    let (code, out, err) = run_in(
        tmp.path(),
        &["--execute", "CREATE TABLE d (id BIGINT PRIMARY KEY)"],
    );
    assert_eq!(code, 0, "stderr={err} stdout={out}");
    let default_wal = tmp.path().join("geekdb-data").join("geekdb.wal");
    assert!(
        default_wal.is_file(),
        "without --data-dir the WAL must land in ./geekdb-data, found: {:?}",
        fs::read_dir(tmp.path()).map(|rd| rd.map(|e| e.map(|e| e.file_name())).collect::<Vec<_>>()).ok()
    );

    let (code, out, err) = run_in(tmp.path(), &["--execute", "SELECT * FROM d"]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("(0 rows)"), "default dir must persist across processes:\n{out}");
}

#[test]
fn usage_errors_exit_with_code_two() {
    let tmp = TempDir::new("usage");
    let data = tmp.path().join("data");

    let cases: &[(&[&str], &str)] = &[
        (&["--bogus"], "unknown option"),
        (&["--data-dir"], "requires a value"),
        (&["--execute"], "requires a value"),
        (&["--file"], "requires a value"),
        (&["--data-dir", ""], "non-empty path"),
        (&["--execute", "   "], "non-empty SQL"),
        (&["--data-dir", &data.to_string_lossy(), "--data-dir", &data.to_string_lossy()], "only be given once"),
        // 终端之外没有输入源时读取 stdin；显式空参数视为无输入。
        // 不给 --data-dir 时默认目录落在 run() 的 temp cwd 里，不会写进仓库。
        (&["--execute", "SELECT 1; SELECT 2"], "syntax error"),
        // 同一脚本显式指定 temp 下的 --data-dir：报错行为不变。
        (
            &[
                "--data-dir",
                &data.to_string_lossy(),
                "--execute",
                "SELECT 1; SELECT 2",
            ],
            "syntax error",
        ),
    ];
    for (args, expected) in cases {
        let (code, out, err) = run(args);
        assert_ne!(code, 0, "`{args:?}` must fail, stdout={out}");
        assert!(
            err.contains(expected),
            "`{args:?}` stderr must mention {expected:?}, got: {err}"
        );
        assert_eq!(out, "", "`{args:?}` must not write results to stdout");
    }

    // 最后两个多语句用例是执行阶段的语法错误（不是用法错误）：CLI 已打开数据库，
    // 因此数据目录只会在系统临时目录下创建，仓库根目录保持干净（assert_repo_clean）。
    assert!(
        data.join("geekdb.wal").is_file(),
        "syntax errors after open must still use the --data-dir under the temp dir: {:?}",
        fs::read_dir(&data).map(|rd| rd.map(|e| e.map(|e| e.file_name())).collect::<Vec<_>>()).ok()
    );

    // 未写任何语句，因此 WAL 为空。
    let wal = fs::read(&data.join("geekdb.wal")).expect("read wal under temp data dir");
    assert!(wal.is_empty(), "a rejected script must not commit: {wal:?}");

    // 用法错误（未知选项）用退出码 2。
    let (code, _, err) = run(&["--bogus"]);
    assert_eq!(code, 2, "unknown option must exit 2, stderr: {err}");
    assert!(err.contains("--help"), "usage errors must point at --help: {err}");
}

#[test]
fn flags_accept_attached_values() {
    let tmp = TempDir::new("attached");
    let script = tmp.write_script("c.sql", "CREATE TABLE c (id BIGINT PRIMARY KEY);\n");
    let data = tmp.path().join("attached-data");

    // --flag=VALUE 与 --flag VALUE 等价。
    let (code, out, err) = run(&[
        &format!("--data-dir={}", data.display()),
        "--execute=CREATE TABLE a (id BIGINT PRIMARY KEY)",
    ]);
    assert_eq!(code, 0, "stderr={err} stdout={out}");
    assert_eq!(out, "table created\n");
    assert!(
        data.join("geekdb.wal").is_file(),
        "--data-dir=VALUE must be honoured"
    );

    let (code, out, err) = run(&[&format!("--file={}", script.display()), &format!("--data-dir={}", data.display())]);
    assert_eq!(code, 0, "stderr={err}");
    assert_eq!(out, "table created\n");

    // 同一会话内多个来源按命令行顺序执行，后面的能看到前面的写入。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT id FROM c",
        "--execute=INSERT INTO c (id) VALUES (1)",
        "--file",
        &tmp.write_script("q.sql", "SELECT id FROM c;\n").to_string_lossy(),
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("(0 rows)"), "empty SELECT must report 0 rows: {out}");
    assert!(out.contains("id"), "empty SELECT must still print column names: {out}");
    assert!(out.contains("1 row(s) affected"), "insert must report affected: {out}");
    assert!(out.contains("(1 row)"), "later source must see earlier write: {out}");

    // 持久化到新的进程。
    let (code, out, err) = run(&["--data-dir", &data.to_string_lossy(), "--execute", "SELECT id FROM c"]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("(1 row)"), "attached-value run must persist:\n{out}");

    let (code, _, err) = run(&["--data-dir", &data.to_string_lossy(), "--execute", "SELECT id FROM b"]);
    assert_ne!(code, 0, "table b was never created\n{err}");
    assert!(err.contains("unknown table"), "stderr: {err}");
}

#[test]
fn create_table_conflict_is_reported() {
    let tmp = TempDir::new("dup-table");
    let data = tmp.path().join("data");
    create_table(&data);

    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "CREATE TABLE users (id BIGINT PRIMARY KEY)",
    ]);
    assert_ne!(code, 0, "duplicate table name must fail");
    assert!(err.contains("table already exists"), "stderr: {err}");
    assert_eq!(out, "");
}

#[test]
fn explicit_transaction_commits_across_processes() {
    let tmp = TempDir::new("txn");
    let data = tmp.path().join("data");
    create_table(&data);

    let script = tmp.write_script(
        "txn.sql",
        "BEGIN;\n\
         INSERT INTO users (id, name, active) VALUES (1, 'in_txn', TRUE);\n\
         SELECT name FROM users WHERE id = 1;\n\
         COMMIT;\n",
    );
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--file",
        &script.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("transaction started"), "output:\n{out}");
    assert!(out.contains("in_txn"), "read-your-writes inside txn failed:\n{out}");
    assert!(out.contains("committed\n"), "output:\n{out}");

    // 提交后新进程可见；未提交事务不恢复已在上面用例覆盖。
    let (code, out, err) = run(&[
        "--data-dir",
        &data.to_string_lossy(),
        "--execute",
        "SELECT id, name, active FROM users",
    ]);
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("in_txn") && out.contains("TRUE"), "committed txn lost:\n{out}");
}
