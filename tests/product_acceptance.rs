//! Unified product acceptance harness for R01-R16.
//!
//! Each top-level `req_rNN` test maps to one frozen product requirement in
//! `spec/PRODUCT_REQUIREMENTS_V1.md` and re-runs the independent QA suite that
//! owns that requirement (`spec/v1/acceptance-map.md`). The suites are executed
//! as real release-mode child processes with the frozen `failpoints` feature,
//! their complete output is written to `target/product-acceptance-evidence/`,
//! and every expected test name must appear as `... ok`; a zero-test or filtered
//! run fails instead of silently passing.
//!
//! R16 additionally performs the release-flow checks that previously had no
//! frozen QA target: empty-source-tree build, v0.1 refusal, format/WAL version
//! rejection, migrate round-trip, backup with/without WAL, and static checks for
//! unimplemented production paths / third-party database kernels.
//!
//! Run:
//!   cargo test --release --test product_acceptance --features failpoints -- --test-threads=1

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use geekdb::{DbError, Value};
use geekdb::v1::{Config, Database};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const FAILING_WORDS: [&str; 3] = ["todo!(", "unimplemented!(", "panic!(\"not implemented"];

// ---------------------------------------------------------------------------
// Harness shared by R01-R15
// ---------------------------------------------------------------------------

fn evidence_dir() -> PathBuf {
    Path::new(ROOT)
        .join("target")
        .join("product-acceptance-evidence")
}

fn evidence_slug(command: &str) -> String {
    command
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' { ch } else { '_' })
        .take(96)
        .collect()
}

fn save_evidence(requirement: &str, command: &str, output: &Output) -> PathBuf {
    let dir = evidence_dir();
    fs::create_dir_all(&dir).expect("create product-acceptance evidence directory");
    let path = dir.join(format!("{requirement}-{}.log", evidence_slug(command)));
    let mut body = String::new();
    body.push_str(&format!("requirement: {requirement}\n"));
    body.push_str(&format!("command: {command}\n"));
    body.push_str(&format!("exit: {}\n", output.status));
    body.push_str("--- stdout ---\n");
    body.push_str(&String::from_utf8_lossy(&output.stdout));
    body.push_str("\n--- stderr ---\n");
    body.push_str(&String::from_utf8_lossy(&output.stderr));
    body.push('\n');
    fs::write(&path, body).expect("write product-acceptance evidence");
    path
}


/// With `--nocapture`, libtest prints `test NAME ... ` on one line and the final
/// `ok` after the test's own output, so a contiguous marker cannot be required.
/// Accept both `test NAME ... ok` and `test NAME ... <output>\nok`, and reject a
/// missing, filtered-out, or failed test.
fn test_passed(combined: &str, name: &str) -> bool {
    let prefix = format!("test {name} ... ");
    let lines: Vec<&str> = combined.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix(&prefix) else {
            continue;
        };
        let rest = rest.trim();
        if rest == "ok" {
            return true;
        }
        for following in &lines[index + 1..] {
            let following = following.trim();
            if following == "ok" {
                return true;
            }
            if following == "FAILED" || following.starts_with("test ") {
                break;
            }
        }
        return false;
    }
    false
}

fn run_frozen_suite(requirement: &str, target: &str, filter: &str, expected: &[&str]) {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(&cargo);
    command
        .current_dir(ROOT)
        .args([
            "test",
            "--release",
            "--test",
            target,
            "--features",
            "failpoints",
            "--",
            "--test-threads=1",
            "--nocapture",
            filter,
        ]);
    let rendered = format!(
        "cargo test --release --test {target} --features failpoints -- --test-threads=1 --nocapture {filter}"
    );
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{requirement}: cannot spawn `{rendered}`: {error}"));
    let evidence = save_evidence(requirement, &rendered, &output);
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    println!(
        "EVIDENCE {requirement} suite={target} filter={filter} status={} evidence={}",
        output.status,
        evidence.display()
    );

    assert!(
        output.status.success(),
        "{requirement}: `{rendered}` failed with {}\n{}",
        output.status,
        combined
    );

    let mut result_line = None;
    for line in combined.lines() {
        if line.starts_with("test result:") {
            result_line = Some(line.to_string());
        }
    }
    let result_line = result_line.unwrap_or_else(|| {
        panic!("{requirement}: no libtest `test result:` line in `{rendered}` output\n{combined}")
    });
    assert!(
        result_line.contains(" 0 failed"),
        "{requirement}: a test failed in `{rendered}`: {result_line}"
    );
    assert!(
        !result_line.contains(" 0 passed"),
        "{requirement}: no test actually ran for `{rendered}`: {result_line}"
    );

    for name in expected {
        assert!(
            test_passed(&combined, name),
            "{requirement}: expected test `{name}` did not pass in `{rendered}`\n{combined}"
        );
        println!("EVIDENCE {requirement} passed {name}");
    }
}

fn run_cargo(requirement: &str, label: &str, args: &[&str], cwd: &Path) -> Output {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.current_dir(cwd).args(args);
    let rendered = format!("cargo {}", args.join(" "));
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{requirement}: cannot spawn `{rendered}`: {error}"));
    let evidence = save_evidence(&format!("{requirement}-{label}"), &rendered, &output);
    println!(
        "EVIDENCE {requirement} {label} status={} evidence={}",
        output.status,
        evidence.display()
    );
    output
}

// ---------------------------------------------------------------------------
// R01 - bounded page storage and buffer pool
// ---------------------------------------------------------------------------

#[test]
fn req_r01_bounded_page_storage_and_buffer_pool() {
    // 256 MiB+ of user payload, 8 MiB pool, real child process with VmHWM <=128 MiB,
    // paged keyset scan and reopen durability are all asserted by the resource suite.
    run_frozen_suite(
        "R01",
        "v1_resource_acceptance",
        "r01_",
        &["r01_bounded_memory_256mib_peak_rss_under_128mib"],
    );
}

// ---------------------------------------------------------------------------
// R02 - persistent B+Tree primary key and secondary indexes
// ---------------------------------------------------------------------------

#[test]
fn req_r02_persistent_btree_and_secondary_indexes() {
    // Resource suite: 100k-row PK lookup pages_read < 5% of full scan.
    run_frozen_suite(
        "R02",
        "v1_resource_acceptance",
        "r02_",
        &["r02_primary_key_pages_below_five_percent_of_full_scan"],
    );
    // Storage suite: split/delete/reuse/range/restart/unique-index invariants.
    run_frozen_suite(
        "R02",
        "v1_storage_acceptance",
        "r02_",
        &[
            "r02_persistent_btree_indexes_and_reuse",
            "r02_sql_quote_single_quotes_roundtrip_and_restart",
        ],
    );
}

// ---------------------------------------------------------------------------
// R03 - incremental WAL, checkpoint and safe segment reclamation
// ---------------------------------------------------------------------------

#[test]
fn req_r03_incremental_wal_checkpoint_and_reclaim() {
    run_frozen_suite(
        "R03",
        "v1_resource_acceptance",
        "r03_",
        &["r03_one_row_update_wal_under_1mib_on_100mib_baseline"],
    );
    run_frozen_suite(
        "R03",
        "v1_storage_acceptance",
        "r03_",
        &[
            "r03_incremental_wal_checkpoint_and_reclaim",
            "r03_auto_checkpoint_keeps_wal_bounded",
        ],
    );
}

// ---------------------------------------------------------------------------
// R04 - crash and corruption recovery
// ---------------------------------------------------------------------------

#[test]
fn req_r04_crash_and_corruption_recovery() {
    // Six interruption boundaries x 20 fixed seeds plus explicit page/WAL corruption.
    run_frozen_suite(
        "R04",
        "v1_recovery",
        "r04_",
        &[
            "r04_crash_boundary_recovery_matrix",
            "r04_explicit_corruption_failures",
        ],
    );
}

// ---------------------------------------------------------------------------
// R05 - real concurrent sessions and declared isolation
// ---------------------------------------------------------------------------

#[test]
fn req_r05_concurrent_sessions_and_isolation() {
    run_frozen_suite(
        "R05",
        "v1_concurrency_acceptance",
        "r05_",
        &[
            "r05_eight_sessions_never_observe_uncommitted_data",
            "r05_active_readers_are_not_rejected_by_a_waiting_writer",
            "r05_no_lost_update_with_eight_writer_sessions",
            "r05_no_write_skew_between_two_deducting_sessions",
            "r05_serializable_history_over_eight_sessions",
        ],
    );
}

// ---------------------------------------------------------------------------
// R06 - conflicts and resource lifetime
// ---------------------------------------------------------------------------

#[test]
fn req_r06_conflict_and_resource_lifecycle() {
    run_frozen_suite(
        "R06",
        "v1_concurrency_acceptance",
        "r06_",
        &[
            "r06_lock_contention_times_out_bounded_and_retry_after_release_succeeds",
            "r06_zero_lock_timeout_fails_immediately_and_recovers",
            "r06_second_process_gets_database_busy_and_reopen_succeeds",
            "r06_drop_and_rollback_release_latches_and_leave_no_effect",
            "r06_abandoned_cursor_and_dropped_reader_release_the_latch",
            "r06_every_error_class_leaves_later_transactions_usable",
            "r06_resource_limit_under_one_mib_pool_rolls_back_and_recovers",
            "r06_eight_session_stress_is_deadlock_free_and_exactly_consistent",
        ],
    );
}

// ---------------------------------------------------------------------------
// R07 - schema and constraints
// ---------------------------------------------------------------------------

#[test]
fn req_r07_schema_and_constraints() {
    run_frozen_suite(
        "R07",
        "v1_sql_acceptance",
        "r07_",
        &["r07_schema_constraints_and_atomic_rollback"],
    );
}

// ---------------------------------------------------------------------------
// R08 - relational queries
// ---------------------------------------------------------------------------

#[test]
fn req_r08_relational_queries() {
    run_frozen_suite(
        "R08",
        "v1_sql_acceptance",
        "r08_",
        &["r08_join_semantics_and_three_table_expected_rows"],
    );
}

// ---------------------------------------------------------------------------
// R09 - grouping and result shaping
// ---------------------------------------------------------------------------

#[test]
fn req_r09_grouping_and_result_shaping() {
    run_frozen_suite(
        "R09",
        "v1_sql_acceptance",
        "r09_",
        &["r09_grouping_aggregates_distinct_ordering_and_limits"],
    );
}

// ---------------------------------------------------------------------------
// R10 - subqueries and expressions
// ---------------------------------------------------------------------------

#[test]
fn req_r10_subqueries_and_expressions() {
    run_frozen_suite(
        "R10",
        "v1_sql_acceptance",
        "r10_",
        &["r10_subqueries_expressions_parameters_and_errors"],
    );
}

// ---------------------------------------------------------------------------
// R11 - observable optimizer
// ---------------------------------------------------------------------------

#[test]
fn req_r11_observable_optimizer() {
    run_frozen_suite(
        "R11",
        "v1_sql_acceptance",
        "r11_",
        &["r11_explain_access_paths_stats_and_pushdown"],
    );
}

// ---------------------------------------------------------------------------
// R12 - usable embedded API
// ---------------------------------------------------------------------------

#[test]
fn req_r12_embedded_api_and_order_sample() {
    run_frozen_suite(
        "R12",
        "v1_sql_acceptance",
        "r12_",
        &["r12_public_api_prepare_streaming_errors_and_restart"],
    );
    run_frozen_suite(
        "R12",
        "v1_public_api",
        "error_classification_matrix_via_public_api",
        &["error_classification_matrix_via_public_api"],
    );
    run_frozen_suite(
        "R12",
        "v1_public_api",
        "prepared_statement_round_trip",
        &["prepared_statement_round_trip"],
    );
    run_frozen_suite(
        "R12",
        "v1_public_api",
        "streaming_query_is_lazy_and_reports_final_stats",
        &["streaming_query_is_lazy_and_reports_final_stats"],
    );
    run_frozen_suite(
        "R12",
        "v1_public_api",
        "data_and_indexes_survive_reopen_and_checkpoint",
        &["data_and_indexes_survive_reopen_and_checkpoint"],
    );

    // The documented sample must run for real through the public API only.
    let output = run_cargo(
        "R12",
        "orders-inventory-example",
        &["run", "--release", "--example", "orders_inventory"],
        Path::new(ROOT),
    );
    assert!(
        output.status.success(),
        "R12: the public-API order/inventory sample failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// ---------------------------------------------------------------------------
// R13 - independent SQL differential against Python sqlite3
// ---------------------------------------------------------------------------

#[test]
fn req_r13_sql_differential_against_sqlite3() {
    run_frozen_suite(
        "R13",
        "v1_sql_acceptance",
        "r13_",
        &["r13_fixed_seed_differential_against_python_sqlite3"],
    );
}

// ---------------------------------------------------------------------------
// R14 - state machine and concurrency history validation
// ---------------------------------------------------------------------------

#[test]
fn req_r14_state_machine_and_concurrency_history() {
    run_frozen_suite(
        "R14",
        "v1_concurrency_acceptance",
        "r14_",
        &[
            "r14_long_deterministic_state_machine_with_restarts",
            "r14_fixed_seeds_revalidate_three_concurrency_histories",
        ],
    );
}

// ---------------------------------------------------------------------------
// R15 - release performance and resource baseline
// ---------------------------------------------------------------------------

#[test]
fn req_r15_release_performance_and_resource_baseline() {
    run_frozen_suite(
        "R15",
        "v1_resource_acceptance",
        "r15_",
        &["r15_release_100k_three_round_workload_and_hard_thresholds"],
    );
}

// ---------------------------------------------------------------------------
// R16 - release, migration, backup and documented format boundary
// ---------------------------------------------------------------------------

struct TempTree {
    path: PathBuf,
}

impl TempTree {
    fn new(tag: &str) -> TempTree {
        let path = std::env::temp_dir().join(format!(
            "geekdb-product-acceptance-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp tree");
        TempTree { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn recursively_sorted_files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
            .map(|entry| entry.expect("directory entry").path())
            .collect();
        entries.sort();
        for entry in entries {
            if entry.is_dir() {
                walk(&entry, out);
            } else {
                out.push(entry);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

fn tree_fingerprint(root: &Path) -> Vec<(String, Vec<u8>)> {
    recursively_sorted_files(root)
        .into_iter()
        .filter(|path| path.file_name().and_then(|name| name.to_str()) != Some("geekdb.lock"))
        .map(|path| {
            let rel = path
                .strip_prefix(root)
                .expect("file below root")
                .display()
                .to_string();
            (rel, fs::read(&path).expect("read file for fingerprint"))
        })
        .collect()
}

fn copy_tree_file(src: &Path, dst: &Path) {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).expect("create copy parent");
    }
    fs::copy(src, dst).unwrap_or_else(|error| {
        panic!("copy {} -> {}: {error}", src.display(), dst.display())
    });
}

fn copy_database_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create backup directory");
    copy_tree_file(&src.join("data.gdb"), &dst.join("data.gdb"));
    let wal = src.join("wal");
    if wal.is_dir() {
        for entry in fs::read_dir(&wal).expect("read wal directory") {
            let entry = entry.expect("wal entry");
            if entry.path().is_file() {
                copy_tree_file(&entry.path(), &dst.join("wal").join(entry.file_name()));
            }
        }
    }
}

fn reseal_meta_page(page: &mut [u8]) {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&page[0..12]);
    hasher.update(&page[16..4096]);
    page[12..16].copy_from_slice(&hasher.finalize().to_le_bytes());
}

fn cli_output(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_geekdb"))
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("cannot run geekdb {args:?}: {error}"))
}

fn assert_clean_source_tree() {
    for file in recursively_sorted_files(&Path::new(ROOT).join("src")) {
        if file.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let text = fs::read_to_string(&file).expect("read source file");
        for word in FAILING_WORDS {
            assert!(
                !text.contains(word),
                "R16: production source {} contains the placeholder `{word}`",
                file.display()
            );
        }
    }
    for manifest in ["Cargo.toml", "Cargo.lock"] {
        let text = fs::read_to_string(Path::new(ROOT).join(manifest))
            .unwrap_or_else(|error| panic!("read {manifest}: {error}"));
        let lower = text.to_ascii_lowercase();
        for kernel in ["sqlite", "duckdb", "rusqlite", "libsql", "sled"] {
            assert!(
                !lower.contains(kernel),
                "R16: {manifest} depends on a third-party database kernel `{kernel}`"
            );
        }
    }
}

fn empty_source_build() {
    let tree = TempTree::new("empty-build");
    let files = Command::new("git")
        .current_dir(ROOT)
        .args(["ls-files", "-z"])
        .output()
        .expect("run git ls-files");
    assert!(
        files.status.success(),
        "R16: git ls-files failed: {}",
        String::from_utf8_lossy(&files.stderr)
    );
    assert!(
        !tree.path().join("target").exists(),
        "R16: exported source tree must start without target/"
    );
    for raw in files.stdout.split(|byte| *byte == 0).filter(|chunk| !chunk.is_empty()) {
        let rel = std::str::from_utf8(raw).expect("tracked path is UTF-8");
        let src = Path::new(ROOT).join(rel);
        if src.is_file() {
            copy_tree_file(&src, &tree.path().join(rel));
        }
    }
    assert!(
        tree.path().join("Cargo.toml").is_file(),
        "R16: exported source tree is missing Cargo.toml"
    );

    let build = run_cargo(
        "R16",
        "empty-build",
        &["build", "--release"],
        tree.path(),
    );
    assert!(
        build.status.success(),
        "R16: `cargo build --release` in a fresh source tree failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let binary = tree.path().join("target").join("release").join("geekdb");
    assert!(binary.is_file(), "R16: the fresh release build produced no geekdb binary");
    let help = Command::new(&binary)
        .arg("--help")
        .output()
        .expect("run the freshly built geekdb --help");
    assert!(
        help.status.success(),
        "R16: the freshly built binary failed `--help`"
    );
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("Usage:"),
        "R16: the freshly built binary did not print usage"
    );
}

fn legacy_and_migration() {
    let legacy = TempTree::new("legacy-source");
    {
        let mut old = geekdb::Database::open(legacy.path()).expect("create v0.1 database");
        old.execute("CREATE TABLE items (id BIGINT PRIMARY KEY, name TEXT)")
            .expect("v0.1 create table");
        old.execute("INSERT INTO items VALUES (1, 'alpha')")
            .expect("v0.1 insert 1");
        old.execute("INSERT INTO items VALUES (2, 'beta')")
            .expect("v0.1 insert 2");
    }
    let before = tree_fingerprint(legacy.path());

    // A v1 open of a v0.1 directory must be refused and must not create v1 files.
    match Database::open(legacy.path()) {
        Err(DbError::LegacyFormat(_)) => {}
        Err(other) => panic!("R16: expected LegacyFormat for a v0.1 directory, got {other:?}"),
        Ok(_) => panic!("R16: a v0.1 directory opened silently as v1"),
    }
    assert!(
        !legacy.path().join("data.gdb").exists(),
        "R16: refusing a v0.1 directory created data.gdb"
    );
    assert_eq!(
        tree_fingerprint(legacy.path()),
        before,
        "R16: refusing a v0.1 directory modified the source files"
    );

    let target = TempTree::new("migrated");
    let migrate = cli_output(
        &[
            "migrate",
            legacy.path().to_str().expect("legacy path"),
            target.path().to_str().expect("target path"),
        ],
        Path::new(ROOT),
    );
    assert!(
        migrate.status.success(),
        "R16: migrate failed: {}",
        String::from_utf8_lossy(&migrate.stderr)
    );
    let out = String::from_utf8_lossy(&migrate.stdout);
    assert!(
        out.contains("migrated 1 table(s), 2 row(s)"),
        "R16: unexpected migrate summary: {out}"
    );
    assert_eq!(
        tree_fingerprint(legacy.path()),
        before,
        "R16: migrate modified the read-only v0.1 source"
    );

    {
        let db = Database::open(target.path()).expect("open migrated v1 database");
        let mut session = db.session().expect("migrated session");
        let rows = session
            .execute("SELECT id, name FROM items ORDER BY id")
            .expect("query migrated rows")
            .rows;
        assert_eq!(
            rows,
            vec![
                vec![Value::BigInt(1), Value::Text("alpha".into())],
                vec![Value::BigInt(2), Value::Text("beta".into())],
            ],
            "R16: migrate did not preserve schema and rows"
        );
    }

    let again = cli_output(
        &[
            "migrate",
            legacy.path().to_str().expect("legacy path"),
            target.path().to_str().expect("target path"),
        ],
        Path::new(ROOT),
    );
    assert!(
        !again.status.success(),
        "R16: migrate into a directory that already holds a v1 database must fail"
    );
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("refusing to overwrite"),
        "R16: re-migrate failed without the documented refusal: {}",
        String::from_utf8_lossy(&again.stderr)
    );
}

fn backup_and_restore() {
    let source = TempTree::new("backup-source");
    {
        let db = Database::open_with_config(source.path(), Config::default())
            .expect("open backup source");
        let mut session = db.session().expect("backup session");
        session
            .execute("CREATE TABLE items (id BIGINT PRIMARY KEY, v BIGINT)")
            .expect("create backup table");
        session
            .execute("INSERT INTO items VALUES (1, 10)")
            .expect("insert before checkpoint");
        db.checkpoint().expect("explicit checkpoint before backup");
        session
            .execute("INSERT INTO items VALUES (2, 20)")
            .expect("insert after checkpoint");
    }

    let full = TempTree::new("backup-full");
    copy_database_dir(source.path(), full.path());
    {
        let db = Database::open(full.path()).expect("open full backup");
        let mut session = db.session().expect("full backup session");
        let rows = session
            .execute("SELECT id, v FROM items ORDER BY id")
            .expect("query full backup")
            .rows;
        assert_eq!(
            rows,
            vec![
                vec![Value::BigInt(1), Value::BigInt(10)],
                vec![Value::BigInt(2), Value::BigInt(20)],
            ],
            "R16: copying data.gdb plus wal/ must restore every committed row"
        );
    }

    let partial = TempTree::new("backup-partial");
    fs::create_dir_all(partial.path()).expect("create partial backup directory");
    copy_tree_file(&source.path().join("data.gdb"), &partial.path().join("data.gdb"));
    {
        let db = Database::open(partial.path()).expect("open data.gdb-only backup");
        let mut session = db.session().expect("partial backup session");
        let rows = session
            .execute("SELECT id FROM items ORDER BY id")
            .expect("query partial backup")
            .rows;
        assert_eq!(
            rows,
            vec![vec![Value::BigInt(1)]],
            "R16: data.gdb alone must lose the commit made after the last checkpoint"
        );
    }
}

fn format_and_wal_version_rejection() {
    let tree = TempTree::new("format");
    {
        let db = Database::open_with_config(tree.path(), Config::default())
            .expect("open format fixture");
        let mut session = db.session().expect("format session");
        session
            .execute("CREATE TABLE t (id BIGINT PRIMARY KEY, v BIGINT)")
            .expect("create format table");
        session.execute("INSERT INTO t VALUES (1, 1)").expect("baseline row");
        db.checkpoint().expect("checkpoint format fixture");
        session.execute("INSERT INTO t VALUES (2, 2)").expect("post-checkpoint row");
    }

    let data_path = tree.path().join("data.gdb");
    let original_data = fs::read(&data_path).expect("read data.gdb");
    assert!(original_data.len() >= 4096, "R16: data.gdb has no meta page");

    for (label, offset, replacement) in [
        ("magic", 16usize, 0xDEAD_BEEFu32.to_le_bytes().to_vec()),
        ("format_version", 20usize, 0xFFFFu16.to_le_bytes().to_vec()),
    ] {
        let mut damaged = original_data.clone();
        damaged[offset..offset + replacement.len()].copy_from_slice(&replacement);
        reseal_meta_page(&mut damaged[0..4096]);
        fs::write(&data_path, &damaged).expect("write damaged meta page");
        match Database::open(tree.path()) {
            Err(DbError::PageCorrupted(_)) => {}
            Err(other) => panic!("R16: tampered meta {label} gave {other:?}, expected PageCorrupted"),
            Ok(_) => panic!("R16: tampered meta {label} was accepted"),
        }
    }
    fs::write(&data_path, &original_data).expect("restore data.gdb");

    let wal_dir = tree.path().join("wal");
    let mut segments: Vec<PathBuf> = fs::read_dir(&wal_dir)
        .expect("read wal directory")
        .map(|entry| entry.expect("wal entry").path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("log"))
        .collect();
    segments.sort();
    let segment = segments
        .iter()
        .find(|path| fs::metadata(path).map(|m| m.len() >= 32).unwrap_or(false))
        .cloned()
        .expect("R16: no WAL record to test version rejection");
    let mut wal_bytes = fs::read(&segment).expect("read WAL segment");
    wal_bytes[8..10].copy_from_slice(&0xFFFFu16.to_le_bytes());
    fs::write(&segment, &wal_bytes).expect("write tampered WAL segment");
    match Database::open(tree.path()) {
        Err(DbError::WalCorrupted(_)) => {}
        Err(other) => panic!("R16: tampered WAL version gave {other:?}, expected WalCorrupted"),
        Ok(_) => panic!("R16: tampered WAL version was accepted"),
    }
}

fn cli_round_trip() {
    let tree = TempTree::new("cli");
    let create = cli_output(
        &[
            "v1",
            tree.path().to_str().expect("cli path"),
            "-c",
            "CREATE TABLE cli_items (id BIGINT PRIMARY KEY, name TEXT)",
            "-c",
            "INSERT INTO cli_items VALUES (1, 'one'), (2, 'two')",
        ],
        Path::new(ROOT),
    );
    assert!(
        create.status.success(),
        "R16: `geekdb v1` create/insert failed: {}",
        String::from_utf8_lossy(&create.stderr)
    );

    let checkpoint = cli_output(
        &["checkpoint", tree.path().to_str().expect("cli path")],
        Path::new(ROOT),
    );
    assert!(
        checkpoint.status.success(),
        "R16: `geekdb checkpoint` failed: {}",
        String::from_utf8_lossy(&checkpoint.stderr)
    );
    assert!(
        String::from_utf8_lossy(&checkpoint.stdout).contains("checkpoint complete"),
        "R16: `geekdb checkpoint` printed no completion line"
    );

    let query = cli_output(
        &[
            "v1",
            tree.path().to_str().expect("cli path"),
            "-c",
            "SELECT id, name FROM cli_items ORDER BY id",
        ],
        Path::new(ROOT),
    );
    assert!(
        query.status.success(),
        "R16: `geekdb v1` query after restart failed: {}",
        String::from_utf8_lossy(&query.stderr)
    );
    let stdout = String::from_utf8_lossy(&query.stdout);
    assert!(
        stdout.contains("one") && stdout.contains("two") && stdout.contains("(2 rows)"),
        "R16: `geekdb v1` did not return both rows after checkpoint: {stdout}"
    );
}

#[test]
fn req_r16_release_migration_backup_and_format() {
    assert_clean_source_tree();
    empty_source_build();
    legacy_and_migration();
    backup_and_restore();
    format_and_wal_version_rejection();
    cli_round_trip();
}

// ---------------------------------------------------------------------------
// R17 - a missing path is created directly and opens a sqlite-style shell
// ---------------------------------------------------------------------------

fn run_cli_with_stdin(args: &[&str], stdin_text: &str, cwd: &Path) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_geekdb"))
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("R17: cannot spawn geekdb {args:?}: {error}"));
    {
        let mut pipe = child.stdin.take().expect("R17: piped stdin");
        pipe.write_all(stdin_text.as_bytes())
            .expect("R17: write scripted shell input");
    }
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("R17: cannot wait for geekdb {args:?}: {error}"))
}

fn shell_quote(argument: &str) -> String {
    format!("'{}'", argument.replace('\'', "'\\''"))
}

/// Run the binary under a real pseudo-terminal via `script(1)`. This is the
/// only way to exercise the automatic shell start (stdin is a TTY and no
/// `-c`/`--file` input source was given); a pipe would take the frozen batch
/// path instead.
fn run_cli_under_pty(args: &[&str], stdin_text: &str, cwd: &Path) -> Output {
    let mut command_line = shell_quote(env!("CARGO_BIN_EXE_geekdb"));
    for argument in args {
        command_line.push(' ');
        command_line.push_str(&shell_quote(argument));
    }
    let mut child = Command::new("script")
        .current_dir(cwd)
        .args(["-qec", &command_line, "/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| {
            panic!(
                "R17: `script` is required to test the interactive TTY shell \
                 (util-linux script): {error}"
            )
        });
    {
        let mut pipe = child.stdin.take().expect("R17: piped pty stdin");
        pipe.write_all(stdin_text.as_bytes())
            .expect("R17: write scripted pty input");
    }
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("R17: cannot wait for script: {error}"))
}

fn assert_r17_layout(dir: &Path) {
    assert!(
        dir.is_dir(),
        "R17: the missing database path was not created as a directory: {}",
        dir.display()
    );
    assert!(
        dir.join("data.gdb").is_file(),
        "R17: missing data.gdb in {}",
        dir.display()
    );
    assert!(
        dir.join("wal").is_dir(),
        "R17: missing wal/ in {}",
        dir.display()
    );
}

fn has_exact_line(text: &str, wanted: &str) -> bool {
    text.lines().any(|line| line.trim() == wanted)
}

#[test]
fn req_r17_missing_database_created_and_shell_session_persists() {
    // Drive both real shell entries through a pipe (their sqlite-style loop is
    // the same one a terminal uses): `geekdb shell DIR` and `geekdb v1 DIR -i`.
    // The path below does not exist before the first command, and the first
    // entry spans multiple lines and contains `;` inside a TEXT literal, so a
    // naive line splitter would fail the INSERT.
    let tree = TempTree::new("r17-missing");
    let db_dir = tree.path().join("nested/brand/newdb");
    let db_arg = db_dir.to_str().expect("R17 db path");
    assert!(!db_dir.exists(), "R17 fixture path must not exist yet");

    let create = run_cli_with_stdin(
        &["shell", db_arg],
        "CREATE TABLE items (\n\
           id BIGINT PRIMARY KEY,\n\
           name TEXT NOT NULL\n\
         );\n\
         INSERT INTO items VALUES (1, 'alpha;one'), (2, 'beta');\n\
         SELECT id, name FROM items ORDER BY id;\n\
         .tables\n\
         .quit\n",
        tree.path(),
    );
    let stdout = String::from_utf8_lossy(&create.stdout);
    let stderr = String::from_utf8_lossy(&create.stderr);
    assert!(
        create.status.success(),
        "R17: `geekdb shell` on a missing path failed: {stderr}"
    );
    assert_r17_layout(&db_dir);
    assert!(
        stdout.contains("table created") && stdout.contains("2 row(s) affected"),
        "R17: shell did not execute the multi-line CREATE/INSERT: {stdout}"
    );
    assert!(
        stdout.contains("(2 rows)")
            && stdout.contains("alpha;one")
            && stdout.contains("beta"),
        "R17: shell did not execute the quoted-semicolon SELECT correctly: {stdout}"
    );
    assert!(
        has_exact_line(&stdout, "items"),
        "R17: .tables did not list the new table: {stdout}"
    );

    // A second process reopens the same path and sees the committed data: the
    // missing path was created as a durable database, not a transient shell.
    let reopen = run_cli_with_stdin(
        &["shell", db_arg],
        "SELECT id, name FROM items ORDER BY id;\n.tables\n.quit\n",
        tree.path(),
    );
    let stdout = String::from_utf8_lossy(&reopen.stdout);
    let stderr = String::from_utf8_lossy(&reopen.stderr);
    assert!(
        reopen.status.success(),
        "R17: reopening the created database failed: {stderr}"
    );
    assert!(
        stdout.contains("(2 rows)")
            && stdout.contains("alpha;one")
            && stdout.contains("beta")
            && has_exact_line(&stdout, "items"),
        "R17: committed rows/table did not survive the shell restart: {stdout}"
    );

    // The v1 subcommand's shell mode is the second documented R17 entry point.
    let v1_shell = run_cli_with_stdin(
        &["v1", db_arg, "-i"],
        "SELECT name FROM items WHERE id = 1;\n.quit\n",
        tree.path(),
    );
    let stdout = String::from_utf8_lossy(&v1_shell.stdout);
    let stderr = String::from_utf8_lossy(&v1_shell.stderr);
    assert!(
        v1_shell.status.success(),
        "R17: `geekdb v1 ... -i` failed on the created database: {stderr}"
    );
    assert!(
        stdout.contains("geekdb> ") && stdout.contains("alpha;one"),
        "R17: the v1 interactive entry did not run the statement: {stdout}"
    );
}

#[test]
fn req_r17_terminal_autostart_opens_interactive_shell() {
    // R17's "pops up" behaviour is the automatic shell when stdin is a real
    // terminal and no input source was given. A PTY is mandatory here: piping
    // stdin intentionally keeps the historical batch-script contract.
    let tree = TempTree::new("r17-tty");

    let v1_dir = tree.path().join("tty/v1db");
    let v1_arg = v1_dir.to_str().expect("R17 v1 tty path");
    assert!(!v1_dir.exists(), "R17 v1 tty fixture path must not exist");
    let auto = run_cli_under_pty(
        &["v1", v1_arg],
        "CREATE TABLE tty_probe (id BIGINT PRIMARY KEY);\n.tables\n.quit\n",
        tree.path(),
    );
    let stdout = String::from_utf8_lossy(&auto.stdout);
    let stderr = String::from_utf8_lossy(&auto.stderr);
    assert!(
        auto.status.success(),
        "R17: the terminal `geekdb v1` shell failed: {stderr}"
    );
    assert_r17_layout(&v1_dir);
    assert!(
        stdout.contains("geekdb> ") && stdout.contains("table created"),
        "R17: terminal auto-start printed no prompt or did not execute SQL: {stdout}"
    );
    assert!(
        stdout.contains("geekdb> tty_probe"),
        "R17: terminal .tables did not list the created table: {stdout}"
    );

    let standalone_dir = tree.path().join("tty/standalone");
    let standalone_arg = standalone_dir.to_str().expect("R17 standalone tty path");
    assert!(
        !standalone_dir.exists(),
        "R17 standalone tty fixture path must not exist"
    );
    let standalone = run_cli_under_pty(
        &["shell", standalone_arg],
        ".tables\n.quit\n",
        tree.path(),
    );
    let stdout = String::from_utf8_lossy(&standalone.stdout);
    let stderr = String::from_utf8_lossy(&standalone.stderr);
    assert!(
        standalone.status.success(),
        "R17: the terminal `geekdb shell` failed: {stderr}"
    );
    assert_r17_layout(&standalone_dir);
    assert!(
        stdout.contains("GeekDB v1 interactive shell (R17)")
            && stdout.contains("geekdb> "),
        "R17: the standalone terminal shell printed no banner/prompt: {stdout}"
    );
}