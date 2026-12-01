//! QA-RECOVERY 定向验收 (spec/interfaces.md §2/§8, spec/semantics.md §7~§10).
//!
//! 命令：`cargo test --test acceptance_recovery --features failpoints`
//!
//! 本文件只做一件事：以**真实的 `geekdb` CLI 子进程**为被测对象，验证进程正常
//! 退出与进程异常中断之后的持久化/恢复语义。预期一律取自 spec/semantics.md：
//!
//! | 用例 | 语义依据 |
//! |---|---|
//! | `restart_after_clean_commit_restores_visible_state` | §7 自动提交/显式提交、§8 提交顺序、§9 完整帧恢复 |
//! | `uncommitted_transaction_is_not_recovered_after_process_exit` | §7 事务内不写 WAL、§9 只有 COMMIT 帧进入日志 |
//! | `wal_mid_write_crash_truncates_tail_and_append_continues` | §9 第 4 步物理截尾、截断后可续写 |
//! | `tail_shorter_than_header_is_truncated_on_open` | §9 第 2 步（残尾 < 22 字节） |
//! | `crash_after_wal_sync_restores_synced_transaction` | §7/§9 中断点 2：已同步未应用 → 事务必须存在 |
//! | `crash_before_commit_response_restores_committed_transaction` | §7/§9 中断点 3：已应用未响应 → 事务必须存在 |
//! | `wal_sync_error_fails_the_committing_cli_session` + `helper_wal_sync_error_child_session` | §6/§10 故障态：后续写入报 `DatabaseFaulted` |
//! | `checksum_corruption_in_last_complete_frame_fails_open` | §9 第 5 步：完整帧校验失败必须报错 |
//! | `middle_frame_corruption_fails_even_with_valid_later_frames` | §9 第 5 步：中间帧损坏不得跳过 |
//! | `corrupted_frame_len_is_not_reported_as_physical_truncation` | §9 第 3 步：头部一致性校验先于截尾判定 |
//!
//! 中断点全部通过 `failpoints` feature 的真实触发点 (`src/wal.rs` 的
//! `wal_mid_write` / `after_wal_sync` / `wal_sync_error`，`src/engine.rs` 的
//! `before_commit_response`) 由子进程 `GEEKDB_FAILPOINT` 环境变量激活，测试本身
//! 只观察文件与 CLI 输出，不伪造 WAL 帧（唯一手写的字节是 §9 第 2 步那条不足 22
//! 字节的残尾，真实触发点无法构造该长度，已在用例内注明）。
//!
//! 崩溃类用例带 `#[cfg(feature = "failpoints")]`（与 `src/engine.rs` 既有
//! failpoint 用例同一约定）：不带 feature 编译时这些用例不参与编译，因此规定的验
//! 收命令必须带 `--features failpoints`，否则中断点验收为空。
//!
//! 每个用例使用系统临时目录下自己的数据目录（进程 id + 计数 + 纳秒时间戳），用例
//! 结束递归删除；用例之间互不干扰，也不得把运行时数据写进仓库。
//!
//! 注意：进程中断验收只覆盖「进程被 kill / 写入失败」路径，不等同于真实断电
//! （DEVELOPMENT_PLAN.md 验收节：进程中断验证不等同于真实断电验证）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use geekdb::wal::{
    decode_payload, frame_checksum, FRAME_CHECKSUM_LEN, FRAME_HEADER_LEN, MIN_FRAME_LEN,
    WAL_VERSION,
};
use geekdb::CommitSnapshot;
#[allow(unused_imports)] // 仅 failpoint 辅助子进程用例使用
use geekdb::DbError;
use geekdb::Value;

const BIN: &str = env!("CARGO_BIN_EXE_geekdb");
const WAL_FILE: &str = "geekdb.wal";

/// 本用例集共用的表结构与已提交基线（自动提交，两条语句 = 两个提交帧）。
const SCHEMA: &str = "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)";
const BASE_ALICE: &str = "INSERT INTO users VALUES (1, 'alice', TRUE)";

// ---------------------------------------------------------------------------
// 隔离数据目录
// ---------------------------------------------------------------------------

struct DataDir {
    path: PathBuf,
}

impl DataDir {
    /// 在系统临时目录下新建本用例专有数据目录；已存在即报错，保证互不干扰。
    fn new(tag: &str) -> DataDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "geekdb-recovery-{tag}-{}-{unique}-{nanos}",
            std::process::id()
        ));
        assert!(!path.exists(), "recovery test data dir already exists: {}", path.display());
        fs::create_dir(&path).expect("create per-test data dir under the system temp dir");
        assert!(
            path.starts_with(std::env::temp_dir()),
            "data directory must live under the system temp directory"
        );
        let dir = DataDir { path };
        assert_repo_clean(&dir);
        dir
    }

    fn wal_path(&self) -> PathBuf {
        self.path.join(WAL_FILE)
    }

    fn wal_exists(&self) -> bool {
        self.wal_path().exists()
    }

    fn wal_bytes(&self) -> Vec<u8> {
        fs::read(self.wal_path()).unwrap_or_else(|e| {
            panic!("cannot read WAL {}: {e}", self.wal_path().display())
        })
    }

    /// 仅在 `failpoints` 崩溃类用例中读取（不编译该 feature 时无使用点）。
    #[cfg(feature = "failpoints")]
    fn wal_len(&self) -> u64 {
        fs::metadata(self.wal_path())
            .unwrap_or_else(|e| panic!("cannot stat WAL: {e}"))
            .len()
    }

    /// 按 `mask` 翻转 WAL 中第 `offset` 个字节（恢复用例中构造损坏）。
    fn flip_wal_byte(&self, offset: usize, mask: u8) {
        let mut bytes = self.wal_bytes();
        assert!(offset < bytes.len(), "corrupt offset {offset} is past EOF");
        bytes[offset] ^= mask;
        fs::write(self.wal_path(), &bytes).expect("write corrupted WAL");
    }

    fn append_wal_bytes(&self, bytes: &[u8]) {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(self.wal_path())
            .expect("open WAL to append crafted tail");
        file.write_all(bytes).expect("append crafted tail");
        file.sync_all().expect("sync crafted tail");
    }
}

/// Drop 时清理，并且在用例失败时也不把临时目录留给下一次运行。
impl Drop for DataDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 运行测试不得在仓库根目录留下运行时数据库/WAL（派单要求：数据只在临时目录）。
fn assert_repo_clean(dir: &DataDir) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !root.join("geekdb-data").exists(),
        "recovery test left a default data dir in the repository; always pass --data-dir"
    );
    assert!(
        !root.join(WAL_FILE).exists(),
        "recovery test left a stray {} in the repository",
        WAL_FILE
    );
    assert!(
        dir.path.exists(),
        "per-test data dir must exist while the test runs"
    );
}

// ---------------------------------------------------------------------------
// CLI 子进程
// ---------------------------------------------------------------------------

struct CliRun {
    statements: Vec<String>,
    failpoint: Option<String>,
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

impl CliRun {
    fn describe(&self) -> String {
        format!(
            "cli session (failpoint={:?}, statements={:#?})\nexit: {:?}\nstdout:\n{}\nstderr:\n{}",
            self.failpoint,
            self.statements,
            self.status.code(),
            self.stdout,
            self.stderr
        )
    }

    fn expect_success(&self) -> &CliRun {
        assert!(self.status.success(), "expected exit 0, got\n{}", self.describe());
        self
    }

    /// 会话必须因 failpoint 而异常终止：非零/信号退出，且 stderr 打印了确切的
    /// failpoint 名称（证明命中的是真实触发点，而不是别处的失败）。
    /// 仅在 `failpoints` 崩溃类用例中调用。
    #[cfg(feature = "failpoints")]
    fn expect_crashed_at(&self, failpoint: &str) -> &CliRun {
        assert!(
            !self.status.success(),
            "expected the session to die at failpoint {failpoint}, got\n{}",
            self.describe()
        );
        assert!(
            self.stderr
                .contains(&format!("GEEKDB_FAILPOINT:{failpoint}")),
            "expected stderr to report GEEKDB_FAILPOINT:{failpoint}, got\n{}",
            self.describe()
        );
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            // src/wal.rs / src/engine.rs 用 std::process::abort() 模拟进程被杀：
            // SIGABRT（信号 6），没有退出码。正常退出说明 failpoint 没生效。
            assert_eq!(
                self.status.signal(),
                Some(6),
                "expected SIGABRT (simulated process kill), got\n{}",
                self.describe()
            );
        }
        self
    }

    /// 会话必须以错误退出（非零退出码），且把错误原文报给用户。
    fn expect_failed_with(&self, needle: &str) -> &CliRun {
        assert_eq!(
            self.status.code(),
            Some(1),
            "expected a clean non-zero (1) failure, got\n{}",
            self.describe()
        );
        assert!(
            self.stderr.contains(needle),
            "expected stderr to contain {needle:?}, got\n{}",
            self.describe()
        );
        self
    }

    /// 解析最后一段 SELECT 网格输出为 (表头, 数据行)。
    fn grid(&self) -> (Vec<String>, Vec<Vec<String>>) {
        let mut header: Option<Vec<String>> = None;
        let mut rows: Vec<Vec<String>> = Vec::new();
        for line in self.stdout.lines() {
            let line = line.trim_end();
            if !line.starts_with('|') {
                continue;
            }
            let cells = line
                .trim_matches('|')
                .split('|')
                .map(|cell| cell.trim().to_string())
                .collect::<Vec<_>>();
            if header.is_none() {
                header = Some(cells);
            } else {
                rows.push(cells);
            }
        }
        let header = header.unwrap_or_else(|| {
            panic!("no SELECT grid in output:\n{}", self.describe())
        });
        (header, rows)
    }

    fn rows(&self) -> Vec<Vec<String>> {
        self.grid().1
    }
}

/// 以 `statements`（每条一个 `--execute`）在同一 CLI 会话中启动子进程。
///
/// `failpoint` Some(name) 时设置 `GEEKDB_FAILPOINT`，让子进程在真实触发点崩溃或
/// 注入 I/O 错误；None 时显式清除该环境变量，避免宿主机残留值污染用例。
fn cli(dir: &DataDir, failpoint: Option<&str>, statements: &[&str]) -> CliRun {
    let mut command = Command::new(BIN);
    command
        .current_dir(&dir.path)
        .arg("--data-dir")
        .arg(&dir.path);
    for stmt in statements {
        command.arg("--execute").arg(stmt);
    }
    match failpoint {
        Some(name) => {
            command.env("GEEKDB_FAILPOINT", name);
        }
        None => {
            command.env_remove("GEEKDB_FAILPOINT");
        }
    }
    let output = command
        .stdin(Stdio::null())
        .output()
        .expect("spawn geekdb CLI binary");
    let run = CliRun {
        statements: statements.iter().map(|s| (*s).to_string()).collect(),
        failpoint: failpoint.map(|s| s.to_string()),
        status: output.status,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    };
    assert_repo_clean(dir);
    run
}

/// 只跑一条语句并断言成功（基线写入、续写）。
fn cli_ok(dir: &DataDir, statements: &[&str]) -> CliRun {
    let run = cli(dir, None, statements);
    run.expect_success();
    run
}

/// 重启后通过 CLI 查询可见状态。
fn select(dir: &DataDir, sql: &str) -> Vec<Vec<String>> {
    cli_ok(dir, &[sql]).rows()
}

/// 建立基线：建表 + 提交 id=1 的 alice。
fn commit_baseline(dir: &DataDir) {
    cli_ok(dir, &[SCHEMA, BASE_ALICE]);
    assert!(
        dir.wal_exists(),
        "the CLI must create geekdb.wal inside --data-dir"
    );
    let frames = clean_frames(&dir.wal_bytes());
    assert_eq!(
        frames.iter().map(|f| f.txn_id).collect::<Vec<_>>(),
        vec![1, 2],
        "baseline must be exactly two commit frames (CREATE=1, INSERT=2)"
    );
}

// ---------------------------------------------------------------------------
// WAL 帧读取（只读，不参与判定；判定仍由 CLI 的恢复流程给出）
// ---------------------------------------------------------------------------

struct Frame {
    offset: usize,
    len: usize,
    txn_id: u64,
    payload: Vec<u8>,
}

impl Frame {
    /// 用契约里的 `decode_payload` 还原快照，检查帧内容而不是猜。
    fn snapshot(&self) -> CommitSnapshot {
        decode_payload(&self.payload).unwrap_or_else(|e| {
            panic!("frame at {} (txn {}) has an undecodable payload: {e}", self.offset, self.txn_id)
        })
    }

    fn user_rows(&self) -> Vec<Vec<Value>> {
        let snapshot = self.snapshot();
        let table = snapshot
            .catalog
            .get("users")
            .unwrap_or_else(|| panic!("txn {} snapshot has no users table", self.txn_id));
        table.rows.clone()
    }
}

/// 帧扫描在 §9 固定判定顺序下只会给出四种尾部结论。
#[derive(Debug)]
enum Tail {
    /// 恰好停在帧边界。
    Clean,
    /// §9 第 2 步：剩余字节 < FRAME_HEADER_LEN。
    ShortHeader { offset: usize, available: usize },
    /// §9 第 4 步：头部一致但帧未写全（文件是该帧的合法前缀）。
    /// 变体本身在不带 feature 的扫描里仍会构造，但字段只在 `failpoints`
    /// 崩溃类用例中被读出。
    #[allow(dead_code)]
    PartialFrame {
        offset: usize,
        txn_id: u64,
        declared: usize,
        available: usize,
    },
    /// §9 第 3/5 步：头部一致性或整帧校验失败，必须报 `WalCorrupted`。
    Broken { offset: usize, reason: String },
}

/// 顺序扫描 WAL，返回「完整且校验通过的帧前缀」以及尾部结论。
fn walk(wal: &[u8]) -> (Vec<Frame>, Tail) {
    let mut frames: Vec<Frame> = Vec::new();
    let mut offset = 0usize;
    loop {
        let available = wal.len() - offset;
        if available == 0 {
            return (frames, Tail::Clean);
        }
        if available < FRAME_HEADER_LEN {
            return (frames, Tail::ShortHeader { offset, available });
        }
        let declared = u32_at(wal, offset) as usize;
        let magic = u32_at(wal, offset + 4);
        let version = u16_at(wal, offset + 8) as u32;
        let txn_id = u64_at(wal, offset + 10);
        let payload_len = u32_at(wal, offset + 18) as usize;

        // §9 第 3 步：头部一致性校验必须先于截尾判定。
        if magic != geekdb::wal::FRAME_MAGIC {
            return (frames, Tail::Broken { offset, reason: format!("bad magic 0x{magic:08X}") });
        }
        if version != u32::from(WAL_VERSION) {
            return (frames, Tail::Broken { offset, reason: format!("bad version {version}") });
        }
        if declared < MIN_FRAME_LEN {
            return (
                frames,
                Tail::Broken { offset, reason: format!("frame_len {declared} < {MIN_FRAME_LEN}") },
            );
        }
        if declared != MIN_FRAME_LEN + payload_len {
            return (
                frames,
                Tail::Broken {
                    offset,
                    reason: format!("frame_len {declared} != {MIN_FRAME_LEN} + payload_len {payload_len}"),
                },
            );
        }
        // §9 第 4 步：头部一致但帧未写全 -> 物理截断。
        if available < declared {
            return (
                frames,
                Tail::PartialFrame { offset, txn_id, declared, available },
            );
        }

        // §9 第 5 步：整帧校验。
        let stored = u32_at(wal, offset + declared - FRAME_CHECKSUM_LEN);
        let computed = frame_checksum(&wal[offset + 4..offset + declared - FRAME_CHECKSUM_LEN]);
        if stored != computed {
            return (
                frames,
                Tail::Broken {
                    offset,
                    reason: format!(
                        "checksum mismatch: stored 0x{stored:08X}, computed 0x{computed:08X}"
                    ),
                },
            );
        }
        let payload =
            wal[offset + FRAME_HEADER_LEN..offset + declared - FRAME_CHECKSUM_LEN].to_vec();
        let snapshot = match decode_payload(&payload) {
            Ok(snapshot) => snapshot,
            Err(e) => {
                return (frames, Tail::Broken { offset, reason: format!("bad payload: {e}") })
            }
        };
        if snapshot.txn_id != txn_id {
            return (
                frames,
                Tail::Broken {
                    offset,
                    reason: format!("payload txn {} != header txn {txn_id}", snapshot.txn_id),
                },
            );
        }
        if let Some(last) = frames.last() {
            let last_id = last.txn_id;
            if txn_id <= last_id {
                return (
                    frames,
                    Tail::Broken {
                        offset,
                        reason: format!("txn {txn_id} is not strictly greater than {last_id}"),
                    },
                );
            }
        }
        frames.push(Frame { offset, len: declared, txn_id, payload });
        offset += declared;
    }
}

/// 断言整个文件就是「若干完整有效帧」，并返回它们。
fn clean_frames(wal: &[u8]) -> Vec<Frame> {
    let (frames, tail) = walk(wal);
    match tail {
        Tail::Clean => frames,
        other => panic!("expected a WAL of complete, valid frames, got tail {other:?}"),
    }
}

fn txn_ids(frames: &[Frame]) -> Vec<u64> {
    frames.iter().map(|f| f.txn_id).collect()
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn text(value: &str) -> Value {
    Value::Text(value.to_string())
}

/// 期望的行集（`Vec<Vec<Value>>` 形式的简写）。
fn rows(entries: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    entries
}

// ---------------------------------------------------------------------------
// 辅助子进程（failpoint 会话内状态）
// ---------------------------------------------------------------------------

#[cfg(feature = "failpoints")]
fn spawn_failpoint_child(dir: &Path, failpoint: &str, test_name: &str) -> std::process::Output {
    std::process::Command::new(std::env::current_exe().expect("path to the test binary"))
        .arg("--exact")
        .arg(test_name)
        .arg("--nocapture")
        .env("GEEKDB_FAILPOINT", failpoint)
        .env("GEEKDB_RECOVERY_DIR", dir)
        .output()
        .expect("spawn failpoint helper child process")
}

#[cfg(feature = "failpoints")]
fn child_dir() -> Option<PathBuf> {
    std::env::var_os("GEEKDB_RECOVERY_DIR").map(PathBuf::from)
}

fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|cell| (*cell).to_string()).collect())
        .collect()
}

// ---------------------------------------------------------------------------
// 1. 正常提交 -> 进程退出 -> 重启恢复
// ---------------------------------------------------------------------------

#[test]
fn restart_after_clean_commit_restores_visible_state() {
    let dir = DataDir::new("clean-restart");

    // 会话 1：两条自动提交 + 一个显式事务 + 一条含 NULL 的插入。
    cli_ok(
        &dir,
        &[
            SCHEMA,
            BASE_ALICE,
            "INSERT INTO users VALUES (2, 'bob', FALSE)",
            "BEGIN",
            "INSERT INTO users VALUES (3, 'carol', TRUE)",
            "COMMIT",
            "INSERT INTO users VALUES (4, NULL, TRUE)",
        ],
    );

    // BEGIN/COMMIT 各自不额外写日志：只有变更语句落帧（semantics.md §7/§8）。
    let frames = clean_frames(&dir.wal_bytes());
    assert_eq!(txn_ids(&frames), vec![1, 2, 3, 4, 5]);
    // 每帧是全量快照，最后一帧必须包含全部四行、保持物理插入顺序（§5/§8）。
    assert_eq!(
        frames.last().unwrap().user_rows(),
        rows(vec![
            vec![Value::BigInt(1), text("alice"), Value::Boolean(true)],
            vec![Value::BigInt(2), text("bob"), Value::Boolean(false)],
            vec![Value::BigInt(3), text("carol"), Value::Boolean(true)],
            vec![Value::BigInt(4), Value::Null, Value::Boolean(true)],
        ])
    );
    let after_session_one = dir.wal_bytes();

    // 会话 2：全新进程重启后必须看到同样的已提交状态（含 NULL/BOOLEAN 往返）。
    let run = cli_ok(&dir, &["SELECT id, name, active FROM users"]);
    assert_eq!(
        run.grid().0.iter().map(String::as_str).collect::<Vec<_>>(),
        vec!["id", "name", "active"]
    );
    assert_eq!(
        run.rows(),
        grid(&[
            &["1", "alice", "TRUE"],
            &["2", "bob", "FALSE"],
            &["3", "carol", "TRUE"],
            &["4", "NULL", "TRUE"],
        ])
    );
    // 主键等值过滤与三值逻辑在恢复后的内存状态上依旧成立。
    assert_eq!(select(&dir, "SELECT name FROM users WHERE id = 3"), grid(&[&["carol"]]));
    assert_eq!(
        select(&dir, "SELECT id FROM users WHERE active = TRUE"),
        grid(&[&["1"], &["3"], &["4"]])
    );
    assert_eq!(
        select(&dir, "SELECT id FROM users WHERE name IS NULL"),
        grid(&[&["4"]])
    );
    // 只读重启不得改写日志（恢复只在有残尾时截断）。
    assert_eq!(dir.wal_bytes(), after_session_one, "read-only restart rewrote the WAL");

    // 会话 3：恢复之后可继续写入，并且再次重启仍然完好（§9 截断/续写闭环的可复现版）。
    cli_ok(
        &dir,
        &["UPDATE users SET name = 'Alice' WHERE id = 1", "DELETE FROM users WHERE id = 2"],
    );
    assert_eq!(
        txn_ids(&clean_frames(&dir.wal_bytes())),
        vec![1, 2, 3, 4, 5, 6, 7],
        "next_txn_id after recovery must continue strictly past the last frame"
    );
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "Alice"], &["3", "carol"], &["4", "NULL"]])
    );
}

// ---------------------------------------------------------------------------
// 2. 未提交事务：进程正常退出后不恢复
// ---------------------------------------------------------------------------

#[test]
fn uncommitted_transaction_is_not_recovered_after_process_exit() {
    let dir = DataDir::new("uncommitted-exit");
    commit_baseline(&dir);
    let baseline = dir.wal_bytes();

    // 会话 2：显式事务里改数据，然后进程正常退出（既不 COMMIT 也不 ROLLBACK）。
    let run = cli(
        &dir,
        None,
        &[
            "BEGIN",
            "INSERT INTO users VALUES (2, 'bob', TRUE)",
            "DELETE FROM users WHERE id = 1",
            "SELECT id, name FROM users",
        ],
    );
    run.expect_success();
    // 会话内读己之写（§7）：未提交修改对本连接可见。
    assert_eq!(run.rows(), grid(&[&["2", "bob"]]));

    // 未提交事务不得留下任何 WAL 字节（§7：事务内变更只改 working）。
    assert_eq!(dir.wal_bytes(), baseline, "uncommitted statements appended to the WAL");

    // 会话 3：重启后该事务不存在，已提交状态完好。
    assert_eq!(select(&dir, "SELECT id, name FROM users"), grid(&[&["1", "alice"]]));

    // 会话 4：显式 ROLLBACK 同样零日志、零影响。
    cli_ok(
        &dir,
        &["BEGIN", "INSERT INTO users VALUES (9, 'ghost', TRUE)", "ROLLBACK"],
    );
    assert_eq!(dir.wal_bytes(), baseline, "ROLLBACK must not write any WAL record (§7)");
    assert_eq!(select(&dir, "SELECT id, name FROM users"), grid(&[&["1", "alice"]]));

    // 会话 5：被丢弃的事务不破坏编号单调性，后续提交照常并可再次重启。
    cli_ok(&dir, &["INSERT INTO users VALUES (3, 'carol', FALSE)"]);
    assert_eq!(txn_ids(&clean_frames(&dir.wal_bytes())), vec![1, 2, 3]);
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["3", "carol"]])
    );
}

// ---------------------------------------------------------------------------
// 3. wal_mid_write：写帧中途被杀 -> 截尾恢复 -> 继续追加
// ---------------------------------------------------------------------------

#[cfg(feature = "failpoints")]
#[test]
fn wal_mid_write_crash_truncates_tail_and_append_continues() {
    let dir = DataDir::new("wal-mid-write");
    commit_baseline(&dir);
    let baseline = dir.wal_bytes();

    // 会话 2：自动提交 INSERT 在帧写到一半时被杀（真实触发点写半帧后 abort）。
    let run = cli(&dir, Some("wal_mid_write"), &["INSERT INTO users VALUES (2, 'bob', TRUE)"]);
    run.expect_crashed_at("wal_mid_write");

    // 崩溃现场：文件多出半个帧，且这半帧是「头部一致的合法前缀」（§9 第 4 步）。
    let crashed = dir.wal_bytes();
    assert!(
        crashed.len() > baseline.len(),
        "the interrupted write must have left partial bytes on disk"
    );
    assert_eq!(&crashed[..baseline.len()], &baseline[..], "earlier frames must be untouched");
    let (frames, tail) = walk(&crashed);
    assert_eq!(txn_ids(&frames), vec![1, 2]);
    match tail {
        Tail::PartialFrame { offset, txn_id, declared, available } => {
            assert_eq!(offset, baseline.len());
            assert_eq!(txn_id, 3, "the interrupted frame is the pending transaction 3");
            assert!(
                available >= FRAME_HEADER_LEN && available < declared,
                "tail must be a readable-header, incomplete frame: {available} of {declared}"
            );
        }
        other => panic!("expected a partial frame tail after wal_mid_write, got {other:?}"),
    }

    // 会话 3：重启 -> 忽略并截去残缺尾部，先前提交完整可见，未提交的 bob 不存在。
    assert_eq!(select(&dir, "SELECT id, name FROM users"), grid(&[&["1", "alice"]]));
    assert_eq!(
        dir.wal_bytes(),
        baseline,
        "recovery must truncate exactly to the last complete frame boundary (§9)"
    );

    // 会话 4：截断后文件落在帧边界，可继续追加；再次重启内容完好。
    cli_ok(&dir, &["INSERT INTO users VALUES (3, 'carol', TRUE)"]);
    assert_eq!(txn_ids(&clean_frames(&dir.wal_bytes())), vec![1, 2, 3]);
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["3", "carol"]])
    );

    // 可重复用例（DEVELOPMENT_PLAN.md 验收）：换一条语句再来一次中途崩溃。
    let stable = dir.wal_bytes();
    let run = cli(&dir, Some("wal_mid_write"), &["UPDATE users SET name = 'Carol!' WHERE id = 3"]);
    run.expect_crashed_at("wal_mid_write");
    assert!(dir.wal_bytes().len() > stable.len());
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["3", "carol"]]),
        "the interrupted UPDATE must not be visible after recovery"
    );
    assert_eq!(dir.wal_bytes(), stable, "second crash must truncate back to the same boundary");
    cli_ok(&dir, &["DELETE FROM users WHERE id = 1"]);
    assert_eq!(select(&dir, "SELECT id, name FROM users"), grid(&[&["3", "carol"]]));
    assert_eq!(txn_ids(&clean_frames(&dir.wal_bytes())), vec![1, 2, 3, 4]);
}

/// §9 第 2 步：残尾不足一个帧头（< 22 字节）同样是物理截断，不是损坏。
///
/// 真实 failpoint 触发点写的是「半个帧」（长度必然 ≥ 帧头），构造不出这个长度，
/// 因此这里只手写 7 个字节作为尾部；帧本体仍由 CLI 真实提交产生。
#[test]
fn tail_shorter_than_header_is_truncated_on_open() {
    let dir = DataDir::new("short-tail");
    commit_baseline(&dir);
    let baseline = dir.wal_bytes();

    dir.append_wal_bytes(&[0x47, 0x45, 0x45, 0x4B, 0x00, 0x01, 0x02]);
    let (frames, tail) = walk(&dir.wal_bytes());
    assert_eq!(txn_ids(&frames), vec![1, 2]);
    assert!(
        matches!(tail, Tail::ShortHeader { offset, available }
            if offset == baseline.len() && available == 7),
        "expected a sub-header tail, got {tail:?}"
    );

    // CLI 必须成功打开、截去残尾，并给出已提交状态。
    assert_eq!(select(&dir, "SELECT id, name FROM users"), grid(&[&["1", "alice"]]));
    assert_eq!(dir.wal_bytes(), baseline, "sub-header tail must be truncated away");

    // 截断后可继续追加并再次恢复。
    cli_ok(&dir, &["INSERT INTO users VALUES (5, 'erin', FALSE)"]);
    assert_eq!(txn_ids(&clean_frames(&dir.wal_bytes())), vec![1, 2, 3]);
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["5", "erin"]])
    );
}

// ---------------------------------------------------------------------------
// 4. after_wal_sync / before_commit_response：已同步事务必须存在
// ---------------------------------------------------------------------------

#[cfg(feature = "failpoints")]
#[test]
fn crash_after_wal_sync_restores_synced_transaction() {
    let dir = DataDir::new("after-wal-sync");
    commit_baseline(&dir);
    let baseline_len = usize::try_from(dir.wal_len()).unwrap();

    // 会话 2：COMMIT 的 append 已经 write_all + flush + sync_all，随后进程被杀，
    // 引擎尚未把快照应用到 committed，也尚未回应客户端。
    let run = cli(
        &dir,
        Some("after_wal_sync"),
        &["BEGIN", "INSERT INTO users VALUES (2, 'bob', TRUE)", "COMMIT"],
    );
    run.expect_crashed_at("after_wal_sync");
    assert!(
        !run.stdout.contains("committed"),
        "the client must never be told the commit succeeded: {}",
        run.describe()
    );

    // 中断点之后日志里已经是一个完整有效帧（不是残尾），且内容包含 bob。
    let crashed = dir.wal_bytes();
    let frames = clean_frames(&crashed);
    assert_eq!(txn_ids(&frames), vec![1, 2, 3]);
    assert_eq!(
        frames.last().unwrap().user_rows(),
        rows(vec![
            vec![Value::BigInt(1), text("alice"), Value::Boolean(true)],
            vec![Value::BigInt(2), text("bob"), Value::Boolean(true)],
        ])
    );
    assert!(crashed.len() > baseline_len);

    // 会话 3：重启后该已同步事务必须存在（§7 崩溃语义 / §9 中断点 2）。
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["2", "bob"]])
    );
    assert_eq!(dir.wal_bytes(), crashed, "a clean WAL must not be rewritten by recovery");

    // 会话 4：恢复后继续追加并可再次重启。
    cli_ok(&dir, &["INSERT INTO users VALUES (3, 'carol', TRUE)"]);
    assert_eq!(txn_ids(&clean_frames(&dir.wal_bytes())), vec![1, 2, 3, 4]);
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["2", "bob"], &["3", "carol"]])
    );
}

#[cfg(feature = "failpoints")]
#[test]
fn crash_before_commit_response_restores_committed_transaction() {
    let dir = DataDir::new("before-commit-response");
    commit_baseline(&dir);

    // 会话 2（自动提交路径）：WAL 已同步、committed 已更新，回应客户端之前被杀。
    let run = cli(
        &dir,
        Some("before_commit_response"),
        &["INSERT INTO users VALUES (2, 'bob', TRUE)"],
    );
    run.expect_crashed_at("before_commit_response");
    assert!(
        !run.stdout.contains("row(s) affected"),
        "no acknowledgement may reach the client: {}",
        run.describe()
    );

    let crashed = dir.wal_bytes();
    assert_eq!(txn_ids(&clean_frames(&crashed)), vec![1, 2, 3]);

    // 会话 3：重启后事务存在（§9 中断点 3：允许「已提交但客户端未确认」）。
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["2", "bob"]])
    );

    // 显式事务的 COMMIT 回应点同样如此（engine.rs 的第二个 commit_response_failpoint）。
    let run = cli(
        &dir,
        Some("before_commit_response"),
        &["BEGIN", "UPDATE users SET active = FALSE WHERE id = 2", "COMMIT"],
    );
    run.expect_crashed_at("before_commit_response");
    assert!(!run.stdout.contains("committed"));
    assert_eq!(txn_ids(&clean_frames(&dir.wal_bytes())), vec![1, 2, 3, 4]);
    assert_eq!(
        select(&dir, "SELECT id, name, active FROM users WHERE id = 2"),
        grid(&[&["2", "bob", "FALSE"]])
    );
}

// ---------------------------------------------------------------------------
// 5. wal_sync_error：故障态禁止后续写入
// ---------------------------------------------------------------------------

#[cfg(feature = "failpoints")]
#[test]
fn wal_sync_error_fails_the_committing_cli_session() {
    let dir = DataDir::new("wal-sync-error");
    commit_baseline(&dir);

    // 真实 CLI 会话：write+flush 完成但 sync_all 注入失败 -> COMMIT 报错，
    // 会话以退出码 1 结束，绝不回报 committed。
    let run = cli(
        &dir,
        Some("wal_sync_error"),
        &["BEGIN", "INSERT INTO users VALUES (2, 'bob', TRUE)", "COMMIT"],
    );
    run.expect_failed_with("GEEKDB_FAILPOINT:wal_sync_error");
    assert!(
        run.stderr.contains("I/O error"),
        "the injected sync failure must be reported as an I/O error: {}",
        run.describe()
    );
    assert!(
        !run.stdout.contains("committed"),
        "a failed commit may never be acknowledged: {}",
        run.describe()
    );

    // §10：故障态是进程内的，重新打开后数据库可再次使用。这里注入的是 sync 失败而
    // 非进程被杀，帧字节已经写入并 flush，因此按 §9「完整且校验通过的帧必须恢复」，
    // 重开后的状态等于日志内容（见 docs/recovery-acceptance.md 的说明与限制）。
    let reopened = dir.wal_bytes();
    let frames = clean_frames(&reopened);
    assert_eq!(txn_ids(&frames), vec![1, 2, 3]);
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["2", "bob"]]),
        "a reopened database must reflect the frames that are actually in the log"
    );
    cli_ok(&dir, &["INSERT INTO users VALUES (4, 'dave', TRUE)"]);
    assert_eq!(txn_ids(&clean_frames(&dir.wal_bytes())), vec![1, 2, 3, 4]);
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["2", "bob"], &["4", "dave"]])
    );

    // 会话内故障态验收（§10）：在另一个独立数据目录里把本测试二进制作为真实子进程
    // 启动，在同一个真实触发点上断言后续写入一律被 DatabaseFaulted 拒绝。
    let fault_dir = DataDir::new("wal-sync-error-session");
    commit_baseline(&fault_dir);
    let child = spawn_failpoint_child(
        &fault_dir.path,
        "wal_sync_error",
        "helper_wal_sync_error_child_session",
    );
    let child_stderr = String::from_utf8_lossy(&child.stderr).into_owned();
    let child_stdout = String::from_utf8_lossy(&child.stdout).into_owned();
    assert!(
        child.status.success(),
        "failpoint helper child session failed: {child_stderr}"
    );
    assert!(
        child_stderr.contains("GEEKDB_FAILPOINT:wal_sync_error"),
        "the helper child must reach the real injection point: {child_stderr}"
    );
    assert!(
        child_stdout.contains("test result: ok. 1 passed"),
        "the helper child session must actually run its assertions: {child_stdout}"
    );
}

/// 同一 failpoint 的**会话内**故障态验收。
///
/// CLI 一旦语句报错就结束会话（src/main.rs 的首错即停），所以「故障态之后仍然拒绝
/// 写入」无法在同一个 CLI 进程里再发第二条语句来观察。这里按 `src/engine.rs` 既有
/// failpoint 用例的做法，把测试二进制自身作为真实子进程启动（`--exact` +
/// `GEEKDB_FAILPOINT` + `GEEKDB_RECOVERY_DIR`），在子进程内用公共 `Database` API 走
/// 完整会话并断言 §10。failpoint 触发点仍是 `src/wal.rs` 的真实注入点。
#[cfg(feature = "failpoints")]
#[test]
fn helper_wal_sync_error_child_session() {
    let Some(dir) = child_dir() else {
        // 常规测试运行里这只是个空用例；只有被父用例 spawn 时才执行。
        return;
    };
    let dir = PathBuf::from(dir);
    let wal_path = dir.join(WAL_FILE);

    let mut db = geekdb::Database::open(&dir).expect("open base state in the failpoint child");
    assert_eq!(
        db.execute("SELECT id, name FROM users").unwrap().rows,
        vec![vec![Value::BigInt(1), text("alice")]],
        "the child must start from the parent's committed state"
    );

    db.execute("BEGIN").unwrap();
    db.execute("INSERT INTO users VALUES (2, 'bob', TRUE)").unwrap();
    let err = db
        .execute("COMMIT")
        .expect_err("an injected sync failure must surface as an error");
    assert!(
        matches!(err, DbError::Io(_)),
        "COMMIT must report the real I/O failure, got {err:?}"
    );

    // 失败 COMMIT 之后的日志现场（注入的是 sync 错误，不是进程被杀，字节已经落盘）。
    let wal_after_failure = fs::read(&wal_path).expect("WAL after the failed commit");

    // §10：进入故障态；§7：失败的 COMMIT 把 working 回退到 committed 并清除事务。
    assert!(db.is_faulted(), "a WAL sync failure must fault the database");
    assert!(!db.in_transaction(), "the failed COMMIT must drop the transaction");
    assert_eq!(
        db.execute("SELECT id, name FROM users").unwrap().rows,
        vec![vec![Value::BigInt(1), text("alice")]],
        "a faulted session must never expose unpersisted changes (§10)"
    );

    // §10：此后所有变更语句与 BEGIN/COMMIT 一律 DatabaseFaulted。
    for stmt in [
        "INSERT INTO users VALUES (3, 'carol', TRUE)",
        "UPDATE users SET name = 'Ann' WHERE id = 1",
        "DELETE FROM users WHERE id = 1",
        "CREATE TABLE other (id BIGINT PRIMARY KEY)",
        "BEGIN",
        "COMMIT",
    ] {
        assert_eq!(
            db.execute(stmt).expect_err(&format!("{stmt} must be rejected while faulted")),
            DbError::DatabaseFaulted,
            "faulted session must reject {stmt}"
        );
    }
    // 活动事务已被失败的 COMMIT 清除，所以 ROLLBACK 报的是「无活动事务」（§6）。
    assert_eq!(db.execute("ROLLBACK").unwrap_err(), DbError::NoActiveTransaction);
    // 被拒绝的写入一个字节都没有追加。
    assert_eq!(
        fs::read(&wal_path).expect("re-read WAL after rejected writes"),
        wal_after_failure,
        "writes rejected in the faulted state must not grow the log"
    );
}

// ---------------------------------------------------------------------------
// 6. 完整帧损坏：必须明确报错，不得静默丢数据、不得改写文件
// ---------------------------------------------------------------------------

fn find_subslice(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
        .unwrap_or_else(|| panic!("cannot find {:?} in payload", String::from_utf8_lossy(needle)))
}

/// §9 第 5 步 / 中断点 4：最后一个完整帧被翻转一个比特（帧头仍然一致，只有校验和
/// 能发现），CLI 必须打开失败并明确报 `WAL corrupted`，且不改动文件。
#[test]
fn checksum_corruption_in_last_complete_frame_fails_open() {
    let dir = DataDir::new("checksum-last-frame");
    cli_ok(
        &dir,
        &[SCHEMA, BASE_ALICE, "INSERT INTO users VALUES (2, 'bob', TRUE)"],
    );
    let intact = dir.wal_bytes();
    let frames = clean_frames(&intact);
    assert_eq!(txn_ids(&frames), vec![1, 2, 3]);
    assert_eq!(
        frames.iter().map(|f| f.len).sum::<usize>(),
        intact.len(),
        "a healthy log is exactly a sequence of complete frames"
    );
    // 对照：健康状态下这条已提交记录是可见的。
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["2", "bob"]])
    );
    assert_eq!(dir.wal_bytes(), intact, "a healthy restart must not touch the log");

    // 只改 payload 里 'bob' 的首字母：帧头、frame_len、payload_len 全都仍然一致，
    // 因此这个损坏只可能被 CRC-32 检出（'b' -> 'c'，JSON 依然合法）。
    let last = frames.last().unwrap();
    let index = find_subslice(&last.payload, b"bob");
    dir.flip_wal_byte(last.offset + FRAME_HEADER_LEN + index, 0x01);
    let corrupted = dir.wal_bytes();
    assert_eq!(corrupted.len(), intact.len());
    let (kept, tail) = walk(&corrupted);
    assert_eq!(txn_ids(&kept), vec![1, 2]);
    assert!(
        matches!(&tail, Tail::Broken { offset, reason }
            if *offset == last.offset && reason.contains("checksum mismatch")),
        "expected a checksum failure at the last frame, got {tail:?}"
    );

    let run = cli(&dir, None, &["SELECT id, name FROM users"]);
    run.expect_failed_with("WAL corrupted");
    assert!(
        run.stderr.contains("cannot open database"),
        "the failure must be reported as an open/recovery failure: {}",
        run.describe()
    );
    assert!(
        run.stderr.contains("checksum mismatch"),
        "the message must name the checksum failure: {}",
        run.describe()
    );
    assert!(
        run.stdout.is_empty(),
        "a failed recovery may not serve any rows: {}",
        run.describe()
    );
    assert_eq!(
        dir.wal_bytes(),
        corrupted,
        "reporting corruption must leave the file untouched (§9)"
    );
}

/// §9 中断点 5：中间帧损坏时必须报错，即使后面的帧完整可用，也不得跳过坏帧继续。
#[test]
fn middle_frame_corruption_fails_even_with_valid_later_frames() {
    let dir = DataDir::new("middle-frame");
    cli_ok(
        &dir,
        &[
            SCHEMA,
            BASE_ALICE,
            "INSERT INTO users VALUES (2, 'bob', TRUE)",
            "INSERT INTO users VALUES (3, 'carol', TRUE)",
        ],
    );
    let intact = dir.wal_bytes();
    let frames = clean_frames(&intact);
    assert_eq!(txn_ids(&frames), vec![1, 2, 3, 4]);

    // 损坏第 2 帧（中间帧）payload 里的 'alice'，其后两帧保持完好。
    let middle = &frames[1];
    let index = find_subslice(&middle.payload, b"alice");
    dir.flip_wal_byte(middle.offset + FRAME_HEADER_LEN + index, 0x01);
    let corrupted = dir.wal_bytes();
    let (kept, tail) = walk(&corrupted);
    assert_eq!(txn_ids(&kept), vec![1]);
    assert!(
        matches!(&tail, Tail::Broken { offset, reason }
            if *offset == middle.offset && reason.contains("checksum mismatch")),
        "expected a checksum failure at the middle frame, got {tail:?}"
    );
    // 后续帧本身仍然完好：说明「跳过坏帧继续扫」在实现上是可能的，但契约禁止。
    let (later, later_tail) = walk(&intact[middle.offset + middle.len..]);
    assert!(matches!(later_tail, Tail::Clean));
    assert_eq!(txn_ids(&later), vec![3, 4]);

    let run = cli(&dir, None, &["SELECT id, name FROM users"]);
    run.expect_failed_with("WAL corrupted");
    assert!(run.stdout.is_empty(), "no rows may be served: {}", run.describe());
    assert_eq!(dir.wal_bytes(), corrupted, "corrupted logs must not be rewritten");
}

/// §9 第 3 步 / 中断点 4：frame_len 不在校验和覆盖区内。把它改大之后，文件末尾看起
/// 来「像是写一半的残帧」；如果实现先判截尾，这条已同步提交就会被静默丢弃。契约要求
/// 头部一致性校验优先，因此必须报 `WAL corrupted`，而不是成功打开、也不是截尾。
#[test]
fn corrupted_frame_len_is_not_reported_as_physical_truncation() {
    let dir = DataDir::new("frame-len-grow");
    cli_ok(
        &dir,
        &[SCHEMA, BASE_ALICE, "INSERT INTO users VALUES (2, 'bob', TRUE)"],
    );
    let intact = dir.wal_bytes();
    let frames = clean_frames(&intact);
    let last = frames.last().unwrap();
    // 对照：健康状态下 bob 已提交可见。
    assert_eq!(
        select(&dir, "SELECT id, name FROM users"),
        grid(&[&["1", "alice"], &["2", "bob"]])
    );
    assert_eq!(dir.wal_bytes(), intact);

    // 抬高 frame_len（挑一个 0 比特置 1），使声明长度超过文件剩余字节，但 payload_len
    // 不变 -> frame_len != 26 + payload_len，交叉校验必然失败。
    let first_len_byte = intact[last.offset];
    let grow_mask = (0..8u32)
        .map(|bit| 1u8 << bit)
        .find(|mask| first_len_byte & mask == 0)
        .expect("a 0 bit exists in the low frame_len byte");
    dir.flip_wal_byte(last.offset, grow_mask);
    let grown = dir.wal_bytes();
    let declared = u32_at(&grown, last.offset) as usize;
    let available = grown.len() - last.offset;
    assert!(
        declared > available && declared != MIN_FRAME_LEN + u32_at(&grown, last.offset + 18) as usize,
        "the crafted corruption must inflate frame_len past EOF: declared {declared}, available {available}"
    );
    let (kept, tail) = walk(&grown);
    assert_eq!(txn_ids(&kept), vec![1, 2]);
    assert!(
        matches!(&tail, Tail::Broken { offset, reason }
            if *offset == last.offset && reason.contains("frame_len")),
        "expected a frame_len/payload_len consistency failure, got {tail:?}"
    );

    let run = cli(&dir, None, &["SELECT id, name FROM users"]);
    run.expect_failed_with("WAL corrupted");
    assert!(
        run.stderr.contains("frame_len"),
        "the message must point at the inconsistent header: {}",
        run.describe()
    );
    assert!(
        run.stdout.is_empty(),
        "an inflated frame_len may not be turned into a silent truncation: {}",
        run.describe()
    );
    assert_eq!(dir.wal_bytes(), grown, "the file must not be truncated or rewritten");

    // 反向：把 frame_len 改小（错位的帧边界同样必须报错，而不是被当成有效帧继续）。
    dir.flip_wal_byte(last.offset, grow_mask); // 还原
    assert_eq!(dir.wal_bytes(), intact, "reverting the bit flip must restore the log");
    let shrink_mask = (0..8u32)
        .map(|bit| 1u8 << bit)
        .find(|mask| intact[last.offset] & mask != 0)
        .expect("a 1 bit exists in the low frame_len byte");
    dir.flip_wal_byte(last.offset, shrink_mask);
    let shrunk = dir.wal_bytes();
    let declared = u32_at(&shrunk, last.offset) as usize;
    assert!(
        declared < available_of(&shrunk, last.offset),
        "the crafted corruption must shrink frame_len inside the frame ({declared})"
    );
    assert!(
        matches!(walk(&shrunk).1, Tail::Broken { offset, .. } if offset == last.offset),
        "a shrunk frame_len must be reported as corruption"
    );
    let run = cli(&dir, None, &["SELECT id, name FROM users"]);
    run.expect_failed_with("WAL corrupted");
    assert_eq!(dir.wal_bytes(), shrunk);
}

fn available_of(wal: &[u8], offset: usize) -> usize {
    wal.len() - offset
}
