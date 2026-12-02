//! `geekdb migrate <v0_dir> <v1_dir>` and `geekdb checkpoint <data_dir>`
//! (`spec/v1/api.md` §3, §5–§6; R16 migration/backup flow).
//!
//! Both utilities are tooling around the public v1 API:
//!
//! * **migrate** exports the v0.1 catalog (schema + rows) as SQL and replays it
//!   into a *new* v1 database. The source directory is never written to: the v0
//!   WAL is copied into a private temporary directory first, because v0.1
//!   recovery truncates a torn tail. A target that already holds a v1 (or v0.1)
//!   database is refused before anything is created.
//! * **checkpoint** opens a v1 database, runs one explicit four-phase
//!   checkpoint and closes it, then reports the data/WAL sizes the documented
//!   backup procedure depends on.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use geekdb::v1::{Config, Database};
use geekdb::{Catalog, Value};

use super::{apply_config_override, split_flag, take_value, CliError};

/// Rows per generated `INSERT ... VALUES` statement.
const ROWS_PER_STATEMENT: usize = 200;
/// Rows per migration transaction: bounds the uncommitted page working set so
/// migration respects the documented buffer-pool limit (R01, storage README §2.6).
const ROWS_PER_TRANSACTION: usize = 2000;

/// v1 reserved words (spec/v1/sql.md §1, frozen list). A v0.1 identifier that
/// collides with one of these cannot be re-parsed by the v1 parser, so
/// migration aborts before touching the target instead of half-applying SQL.
const V1_RESERVED: &[&str] = &[
    "CREATE", "TABLE", "INSERT", "INTO", "VALUES", "SELECT", "FROM", "WHERE", "UPDATE", "SET",
    "DELETE", "BEGIN", "COMMIT", "ROLLBACK", "AND", "OR", "NOT", "IS", "NULL", "TRUE", "FALSE",
    "PRIMARY", "KEY", "BIGINT", "BOOLEAN", "TEXT", "DROP", "INDEX", "ON", "UNIQUE", "CHECK",
    "REFERENCES", "AS", "INNER", "LEFT", "OUTER", "JOIN", "GROUP", "BY", "HAVING", "ORDER", "ASC",
    "DESC", "LIMIT", "OFFSET", "DISTINCT", "COUNT", "SUM", "AVG", "MIN", "MAX", "EXPLAIN",
    "EXISTS", "IN", "READ", "CHECKPOINT",
];

pub const MIGRATE_USAGE: &str = "\
Usage:
  geekdb migrate <v0_dir> <v1_dir>

Exports the v0.1 database in <v0_dir> (its geekdb.wal snapshot log) as SQL and
replays it into a brand new v1 database in <v1_dir>.

  <v0_dir>  must contain geekdb.wal. Read-only: the log is copied to a private
            temporary directory before recovery, so the source directory is
            never modified (not even a torn-tail truncation).
  <v1_dir>  created if missing; must not already contain data.gdb (v1) or
            geekdb.wal (v0.1). A refused migration leaves it untouched.

v0.1 has no secondary indexes, UNIQUE/CHECK/foreign keys or DEFAULT values, so
only column names, types, NOT NULL and the single-column PRIMARY KEY carry
over; re-add indexes and constraints with `geekdb v1` after migrating. Inserts
are replayed in bounded batches (200 rows per statement, one transaction per
2000 rows).

Output: one 'table <name>: K rows' line per table in name order, then
'migrated N table(s), M row(s)'. A failure mid-replay is reported on stderr and
leaves the batches already committed in the target; re-run into a fresh
directory.

Exit codes: 0 success, 1 source/target/replay/I-O failure,
2 invalid command line usage.
";

pub const CHECKPOINT_USAGE: &str = "\
Usage:
  geekdb checkpoint <data_dir> [--config k=v ...]

Opens the v1 database in <data_dir>, runs one explicit four-phase checkpoint
(flush dirty pages, publish meta, drop WAL segments below the checkpoint LSN)
and closes it. This is the documented pre-backup step: once this command exits
0, data.gdb plus the remaining wal/ segments form a consistent set that can be
copied to another directory and opened there.

--config accepts the same keys as `geekdb v1 --config`.

Output: 'checkpoint complete', then the resulting data.gdb and wal/ sizes.
Exit codes: 0 success, 1 open/recovery/checkpoint/I-O failure,
2 invalid command line usage.
";

/// Private copy of the source WAL, removed on drop.
struct TempCopy {
    dir: PathBuf,
}

impl TempCopy {
    fn new() -> Result<TempCopy, CliError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| CliError::io(format!("system clock before unix epoch: {e}")))?
            .as_nanos();
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "geekdb-migrate-{}-{nanos}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).map_err(|e| {
            CliError::io(format!("cannot create temp dir '{}': {e}", dir.display()))
        })?;
        Ok(TempCopy { dir })
    }

    fn wal_path(&self) -> PathBuf {
        self.dir.join("geekdb.wal")
    }
}

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Replay plan produced from the v0.1 catalog.
struct Plan {
    /// Transactions, each framed as `BEGIN; … COMMIT;` and replayable as-is.
    transactions: Vec<Vec<String>>,
    /// `(table, rows)` per migrated table, in name order.
    summary: Vec<(String, usize)>,
}

pub fn migrate(args: &[String]) -> Result<(), CliError> {
    let Some((from, to)) = parse_migrate_args(args)? else {
        // `--help` was printed; nothing to migrate.
        return Ok(());
    };

    let source_wal = from.join("geekdb.wal");
    if !source_wal.is_file() {
        return Err(CliError::io(format!(
            "no v0.1 database in '{}': {} is missing (a v1 directory is not a \
             migration source; use `geekdb v1` for that)",
            from.display(),
            source_wal.display()
        )));
    }

    // A v1 target must be brand new: never merge into an existing database.
    if to.join("data.gdb").exists() {
        return Err(CliError::io(format!(
            "refusing to overwrite: '{}' already contains a v1 database (data.gdb); \
             migrate into an empty directory",
            to.display()
        )));
    }
    if to.join("geekdb.wal").exists() {
        return Err(CliError::io(format!(
            "refusing to overwrite: '{}' contains a v0.1 database (geekdb.wal); \
             migrate into an empty directory",
            to.display()
        )));
    }

    // Copy first, then recover: v0.1 recovery truncates a torn tail, and a
    // migration must not modify the source directory (api.md §3).
    let copy = TempCopy::new()?;
    std::fs::copy(&source_wal, copy.wal_path()).map_err(|e| {
        CliError::io(format!(
            "cannot copy '{}' for migration: {e}",
            source_wal.display()
        ))
    })?;
    let outcome = geekdb::wal::recover(copy.wal_path())
        .map_err(|e| CliError::io(format!("cannot recover v0.1 database: {e}")))?;
    let plan = export_script(&outcome.catalog)?;

    let db = Database::open(&to)
        .map_err(|e| CliError::io(format!("cannot open v1 target '{}': {e}", to.display())))?;
    let mut session = db
        .session()
        .map_err(|e| CliError::io(format!("cannot create session: {e}")))?;

    for transaction in &plan.transactions {
        for statement in transaction {
            if let Err(e) = session.execute(statement) {
                // Drop the open migration transaction (if any) so the report
                // below describes a target in a committed state.
                let _ = session.rollback();
                return Err(CliError {
                    code: 1,
                    message: format!("migration failed while replaying `{statement}`: {e}"),
                    note: Some(format!(
                        "transactions committed before the failure stay in '{}'; \
                         re-run `geekdb migrate` into a fresh directory",
                        to.display()
                    )),
                });
            }
        }
    }

    let stdout = io::stdout();
    let mut out = stdout.lock();
    for (name, rows) in &plan.summary {
        writeln!(out, "table {name}: {rows} rows")
            .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    }
    writeln!(
        out,
        "migrated {} table(s), {} row(s)",
        plan.summary.len(),
        plan.summary.iter().map(|(_, rows)| rows).sum::<usize>()
    )
    .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    out.flush()
        .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")))?;
    Ok(())
}

/// Export the v0.1 catalog as replayable v1 SQL, tables in name order.
fn export_script(catalog: &Catalog) -> Result<Plan, CliError> {
    let mut transactions: Vec<Vec<String>> = Vec::new();
    let mut summary: Vec<(String, usize)> = Vec::new();

    for (name, table) in &catalog.tables {
        validate_identifier(&table.name, "table")?;
        let column_names: Vec<String> = table
            .schema
            .columns
            .iter()
            .map(|c| c.name.clone())
            .collect();
        for column in &table.schema.columns {
            validate_identifier(&column.name, "column")?;
        }
        if table.schema.columns.is_empty() {
            return Err(CliError::io(format!(
                "table `{name}` has no columns; a v1 table requires at least one"
            )));
        }

        let mut defs = Vec::new();
        for column in &table.schema.columns {
            let mut def = format!("{} {}", column.name, column.data_type.name());
            if column.primary_key {
                def.push_str(" PRIMARY KEY");
            } else if !column.nullable {
                def.push_str(" NOT NULL");
            }
            defs.push(def);
        }

        let mut rows_in_txn = 0usize;
        let mut values_sql = String::new();
        let mut rows_in_statement = 0usize;
        let mut table_rows = 0usize;

        // The DDL shares its transaction with the first rows, so a failure can
        // never leave a committed table whose rows were partially applied.
        let mut current: Vec<String> = vec![
            "BEGIN;".to_string(),
            format!("CREATE TABLE {} ({});", table.name, defs.join(", ")),
        ];

        for row in &table.rows {
            if row.len() != table.schema.columns.len() {
                return Err(CliError::io(format!(
                    "table `{name}` has a row with {} values for {} columns; \
                     the v0.1 log is inconsistent",
                    row.len(),
                    table.schema.columns.len()
                )));
            }
            let mut cells = Vec::with_capacity(row.len());
            for value in row {
                cells.push(render_sql_value(value)?);
            }
            if rows_in_statement == 0 {
                values_sql = format!("INSERT INTO {} ({column_names}) VALUES", table.name,
                    column_names = column_names.join(", "));
            } else {
                values_sql.push_str(", ");
            }
            values_sql.push_str(&format!("({})", cells.join(", ")));
            rows_in_statement += 1;
            rows_in_txn += 1;
            table_rows += 1;

            if rows_in_statement == ROWS_PER_STATEMENT {
                values_sql.push(';');
                current.push(std::mem::take(&mut values_sql));
                rows_in_statement = 0;
            }
            if rows_in_txn == ROWS_PER_TRANSACTION {
                if rows_in_statement > 0 {
                    values_sql.push(';');
                    current.push(std::mem::take(&mut values_sql));
                    rows_in_statement = 0;
                }
                current.push("COMMIT;".to_string());
                transactions.push(std::mem::take(&mut current));
                // Continuation transactions only insert rows: the table (and
                // therefore its DDL) is already committed.
                current.push("BEGIN;".to_string());
                rows_in_txn = 0;
            }
        }

        if rows_in_statement > 0 {
            values_sql.push(';');
            current.push(std::mem::take(&mut values_sql));
        }
        current.push("COMMIT;".to_string());
        transactions.push(current);
        summary.push((name.clone(), table_rows));
    }

    Ok(Plan { transactions, summary })
}

fn validate_identifier(name: &str, kind: &str) -> Result<(), CliError> {
    let bytes = name.as_bytes();
    let shape_ok = !bytes.is_empty()
        && bytes[0].is_ascii_alphabetic()
        && bytes.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_');
    if !shape_ok {
        return Err(CliError::io(format!(
            "v0.1 {kind} name `{name}` is not a valid v1 identifier \
             (expected a letter followed by letters, digits or '_')"
        )));
    }
    if V1_RESERVED.contains(&name.to_ascii_uppercase().as_str()) {
        return Err(CliError::io(format!(
            "v0.1 {kind} name `{name}` collides with a v1 reserved word; \
             rename it in the v0.1 database before migrating"
        )));
    }
    Ok(())
}

fn render_sql_value(value: &Value) -> Result<String, CliError> {
    Ok(match value {
        Value::Null => "NULL".to_string(),
        Value::BigInt(v) => v.to_string(),
        Value::Boolean(true) => "TRUE".to_string(),
        Value::Boolean(false) => "FALSE".to_string(),
        Value::Text(text) => format!("'{}'", text.replace('\'', "''")),
    })
}

pub fn checkpoint(args: &[String]) -> Result<(), CliError> {
    let mut data_dir: Option<PathBuf> = None;
    let mut config = Config::default();
    let mut index = 0;
    while index < args.len() {
        let (flag, inline_value) = split_flag(&args[index]);
        match flag {
            "-h" | "--help" => return usage(CHECKPOINT_USAGE),
            "--config" => {
                let value = take_value(inline_value, args, &mut index, "--config")?;
                apply_config_override(&mut config, &value)?;
            }
            other if other.starts_with('-') => {
                return Err(CliError::usage(format!("unknown option: {other}")));
            }
            positional => {
                if data_dir.is_some() {
                    return Err(CliError::usage(
                        "geekdb checkpoint takes exactly one <data_dir> argument",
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
    let data_dir = data_dir.ok_or_else(|| {
        CliError::usage(
            "geekdb checkpoint requires a <data_dir> argument \
             (see `geekdb checkpoint --help`)",
        )
    })?;

    let db = Database::open_with_config(&data_dir, config).map_err(|e| {
        CliError::io(format!(
            "cannot open v1 database in '{}': {e}",
            data_dir.display()
        ))
    })?;
    db.checkpoint().map_err(|e| {
        CliError::io(format!("checkpoint of '{}' failed: {e}", data_dir.display()))
    })?;
    // Report the sizes after the kernel is closed so the numbers are the final
    // on-disk state a backup would copy.
    drop(db);

    let (data_bytes, wal_bytes, wal_segments) = directory_sizes(&data_dir)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    writeln!(out, "checkpoint complete")
        .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    writeln!(out, "data.gdb: {data_bytes} bytes")
        .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    writeln!(
        out,
        "wal: {wal_bytes} bytes in {wal_segments} segment(s)"
    )
    .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    out.flush()
        .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")))?;
    Ok(())
}

/// Sizes of the pieces a backup must copy (`spec/v1/api.md` §5).
fn directory_sizes(data_dir: &Path) -> Result<(u64, u64, usize), CliError> {
    let data_path = data_dir.join("data.gdb");
    let data_bytes = std::fs::metadata(&data_path)
        .map_err(|e| CliError::io(format!("cannot stat '{}': {e}", data_path.display())))?
        .len();

    let wal_dir = data_dir.join("wal");
    let mut segments: Vec<(String, u64)> = Vec::new();
    match std::fs::read_dir(&wal_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(|e| {
                    CliError::io(format!("cannot read '{}': {e}", wal_dir.display()))
                })?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("wal-") && name.ends_with(".log") {
                    let len = entry
                        .metadata()
                        .map_err(|e| {
                            CliError::io(format!("cannot stat '{}': {e}", entry.path().display()))
                        })?
                        .len();
                    segments.push((name, len));
                }
            }
        }
        // A database that was checkpointed down to no WAL at all is legal.
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(CliError::io(format!(
                "cannot list '{}': {e}",
                wal_dir.display()
            )))
        }
    }
    segments.sort_by(|a, b| a.0.cmp(&b.0));
    let wal_bytes = segments.iter().map(|(_, len)| len).sum();
    Ok((data_bytes, wal_bytes, segments.len()))
}

fn usage(text: &str) -> Result<(), CliError> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    out.write_all(text.as_bytes())
        .map_err(|e| CliError::io(format!("cannot write to stdout: {e}")))?;
    out.flush()
        .map_err(|e| CliError::io(format!("cannot flush stdout: {e}")))
}

fn parse_migrate_args(args: &[String]) -> Result<Option<(PathBuf, PathBuf)>, CliError> {
    let mut positional: Vec<String> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let (flag, inline_value) = split_flag(&args[index]);
        match flag {
            "-h" | "--help" => {
                usage(MIGRATE_USAGE)?;
                return Ok(None);
            }
            other if other.starts_with('-') => {
                return Err(CliError::usage(format!("unknown option: {other}")));
            }
            value => {
                if inline_value.is_some() {
                    return Err(CliError::usage(format!(
                        "unexpected `=` in argument: {value}"
                    )));
                }
                if value.is_empty() {
                    return Err(CliError::usage("paths must not be empty"));
                }
                positional.push(value.to_string());
            }
        }
        index += 1;
    }
    match positional.as_slice() {
        [from, to] => {
            let (from, to) = (PathBuf::from(from), PathBuf::from(to));
            if from == to {
                return Err(CliError::usage(
                    "source and target directories must differ",
                ));
            }
            Ok(Some((from, to)))
        }
        [] => Err(CliError::usage(
            "geekdb migrate requires <v0_dir> <v1_dir> (see `geekdb migrate --help`)",
        )),
        _ => Err(CliError::usage(
            "geekdb migrate takes exactly two arguments: <v0_dir> <v1_dir>",
        )),
    }
}

