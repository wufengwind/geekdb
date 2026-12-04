//! Shared command line plumbing for the `geekdb` binary.
//!
//! The binary exposes five entry points (`spec/v1/api.md` §3):
//!
//! * no subcommand (default) — the v0.1 teaching prototype engine; this is the
//!   frozen historical regression and its behaviour/exit codes are unchanged.
//! * `geekdb v1 <data_dir> …` — debug entry point for the real v1 kernel.
//! * `geekdb shell <data_dir> …` — standalone sqlite-style v1 shell (R17).
//! * `geekdb migrate <v0_dir> <v1_dir>` — replay a v0.1 catalog into a new v1
//!   database without touching the source directory.
//! * `geekdb checkpoint <data_dir>` — open, run an explicit checkpoint, close
//!   (the documented backup step).
//!
//! `legacy.rs` holds the v0.1 front end, `v1.rs` the v1 front end, `shell.rs`
//! the standalone interactive shell and `tools.rs` the migrate/checkpoint
//! utilities. Output formatting (grid rendering, value rendering) and the
//! error type are shared and live here.

pub mod legacy;
pub mod shell;
pub mod tools;
pub mod v1;

use std::io::{self, Write};
use std::time::Duration;

use geekdb::value::Value;
use geekdb::v1::Config;

/// CLI failure: `code` is the process exit code, `note` is an optional extra
/// stderr line clarifying what happened to the state.
pub struct CliError {
    /// Process exit code (0 success, 1 runtime/SQL failure, 2 usage failure).
    pub code: u8,
    pub message: String,
    pub note: Option<String>,
}

impl CliError {
    pub fn io(message: String) -> Self {
        CliError { code: 1, message, note: None }
    }

    pub fn sql(
        label: String,
        err: &geekdb::DbError,
        note: Option<String>,
    ) -> Self {
        CliError { code: 1, message: format!("{label}: {err}"), note }
    }

    pub fn usage(message: impl Into<String>) -> Self {
        CliError { code: 2, message: message.into(), note: None }
    }

    /// Exit with `code` without an extra stderr line. The failure has already
    /// been reported where it happened (the shell prints each statement error
    /// and then returns exit code 1).
    pub fn reported(code: u8) -> Self {
        CliError { code, message: String::new(), note: None }
    }
}

/// Split `--flag VALUE` and `--flag=VALUE` into (flag, value).
pub fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((flag, value)) => (flag, Some(value)),
        None => (arg, None),
    }
}

/// Resolve an option value: attached (`--file=x`) or separate (`--file x`).
pub fn take_value(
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

/// Apply `--config k=v` overrides to a v1 `Config`.
///
/// Recognised keys are exactly the public `Config` fields; `lock_timeout` is
/// expressed in milliseconds, the byte settings in bytes. Anything else is a
/// usage error (exit 2) so a typo cannot silently leave the kernel on defaults.
pub fn apply_config_override(config: &mut Config, spec: &str) -> Result<(), CliError> {
    let (key, value) = spec.split_once('=').ok_or_else(|| {
        CliError::usage(format!("--config expects key=value, got `{spec}`"))
    })?;
    fn number(key: &str, value: &str) -> Result<u64, CliError> {
        value.trim().parse::<u64>().map_err(|err| {
            CliError::usage(format!("--config {key} needs a non-negative integer, got `{value}` ({err})"))
        })
    }
    match key {
        "buffer_pool_bytes" => config.buffer_pool_bytes = number(key, value)? as usize,
        "lock_timeout" => config.lock_timeout = Duration::from_millis(number(key, value)?),
        "wal_segment_bytes" => config.wal_segment_bytes = number(key, value)?,
        "wal_checkpoint_threshold_bytes" => {
            config.wal_checkpoint_threshold_bytes = number(key, value)?
        }
        other => {
            return Err(CliError::usage(format!(
                "unknown --config key {other} (expected buffer_pool_bytes, lock_timeout, \
                 wal_segment_bytes or wal_checkpoint_threshold_bytes)"
            )));
        }
    }
    Ok(())
}

/// Render a `Config` the way `--stats`/open failures report it.
pub fn render_config(config: &Config) -> String {
    format!(
        "buffer_pool_bytes={} lock_timeout_ms={} wal_segment_bytes={} wal_checkpoint_threshold_bytes={}",
        config.buffer_pool_bytes,
        config.lock_timeout.as_millis(),
        config.wal_segment_bytes,
        config.wal_checkpoint_threshold_bytes
    )
}

pub fn char_len(text: &str) -> usize {
    text.chars().count()
}

/// Render a single value for the grid. `None` is a missing cell and prints
/// like NULL (both v0.1 and v1 render only real columns).
pub fn format_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "NULL".to_string(),
        Some(Value::BigInt(v)) => v.to_string(),
        Some(Value::Boolean(v)) => (if *v { "TRUE" } else { "FALSE" }).to_string(),
        Some(Value::Text(v)) => v.clone(),
    }
}

/// Fixed-width ASCII grid used by both engines: header, one line per row,
/// then `(N row)` / `(N rows)`.
pub fn print_grid(
    out: &mut impl Write,
    columns: &[String],
    rows: &[Vec<Value>],
) -> io::Result<()> {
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
