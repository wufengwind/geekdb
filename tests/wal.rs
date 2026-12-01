use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::catalog::{Catalog, Column, Schema, Table};
use geekdb::value::{DataType, Value};
use geekdb::wal::{
    decode_payload, encode_frame, encode_payload, frame_checksum, recover, CommitSnapshot,
    RecoveryOutcome, Wal, FRAME_CHECKSUM_LEN, FRAME_HEADER_LEN, FRAME_MAGIC, MIN_FRAME_LEN,
    WAL_VERSION,
};
use geekdb::DbError;

// ---------------------------------------------------------------------------
// Test fixtures
// ---------------------------------------------------------------------------

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let unique = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "geekdb-wal-{tag}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn wal_path(&self) -> PathBuf {
        self.path.join("geekdb.wal")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn column(name: &str, data_type: DataType, nullable: bool, primary_key: bool) -> Column {
    Column { name: name.into(), data_type, nullable, primary_key }
}

fn users_table() -> Table {
    Table {
        name: "users".into(),
        schema: Schema {
            columns: vec![
                column("id", DataType::BigInt, false, true),
                column("active", DataType::Boolean, false, false),
                column("name", DataType::Text, true, false),
            ],
        },
        rows: vec![
            vec![Value::BigInt(1), Value::Boolean(true), Value::Text("alice".into())],
            vec![Value::BigInt(2), Value::Boolean(false), Value::Text("O'Brien \"quoted\" 数据库".into())],
            vec![Value::BigInt(-9_223_372_036_854_775_808), Value::Boolean(true), Value::Null],
        ],
    }
}

fn accounts_table() -> Table {
    Table {
        name: "accounts".into(),
        schema: Schema {
            columns: vec![
                column("owner", DataType::Text, false, true),
                column("balance", DataType::BigInt, true, false),
            ],
        },
        rows: vec![
            vec![Value::Text("alice".into()), Value::BigInt(100)],
            vec![Value::Text("bob".into()), Value::Null],
        ],
    }
}

fn sample_catalog() -> Catalog {
    let mut catalog = Catalog::new();
    catalog.tables.insert("users".into(), users_table());
    catalog.tables.insert("accounts".into(), accounts_table());
    catalog
}

fn snapshot(txn_id: u64, catalog: Catalog) -> CommitSnapshot {
    CommitSnapshot { txn_id, catalog }
}

fn empty_snapshot(txn_id: u64) -> CommitSnapshot {
    CommitSnapshot { txn_id, catalog: Catalog::new() }
}

fn write_file(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
}

fn read_file(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap()
}

fn expect_corrupted(result: geekdb::Result<RecoveryOutcome>) -> DbError {
    match result {
        Ok(outcome) => panic!("expected WalCorrupted, got Ok({outcome:?})"),
        Err(err @ DbError::WalCorrupted(_)) => err,
        Err(other) => panic!("expected WalCorrupted, got {other:?}"),
    }
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

/// Recompute the trailing checksum after a deliberate header/payload mutation.
fn reseal(frame: &mut [u8]) {
    let len = frame.len();
    let checksum = frame_checksum(&frame[4..len - FRAME_CHECKSUM_LEN]);
    frame[len - FRAME_CHECKSUM_LEN..].copy_from_slice(&checksum.to_le_bytes());
}

// ---------------------------------------------------------------------------
// Payload / frame encoding
// ---------------------------------------------------------------------------

#[test]
fn payload_roundtrip_preserves_real_data() {
    let snap = snapshot(7, sample_catalog());
    let bytes = encode_payload(&snap).unwrap();
    let decoded = decode_payload(&bytes).unwrap();
    assert_eq!(decoded, snap);
    // Real data must survive, not just an empty struct.
    assert_eq!(decoded.catalog.get("users").unwrap().rows.len(), 3);
    assert_eq!(
        decoded.catalog.get("users").unwrap().rows[1][2],
        Value::Text("O'Brien \"quoted\" 数据库".into())
    );
    assert_eq!(decoded.catalog.get("accounts").unwrap().rows[1][1], Value::Null);
    assert_eq!(
        decoded.catalog.get("users").unwrap().schema.columns[0].data_type,
        DataType::BigInt
    );
}

#[test]
fn btreemap_key_order_is_deterministic() {
    // Build the same logical catalog with different insertion orders; BTreeMap
    // ordering must make the serialized bytes identical.
    let mut a = Catalog::new();
    a.tables.insert("users".into(), users_table());
    a.tables.insert("accounts".into(), accounts_table());

    let mut b = Catalog::new();
    b.tables.insert("accounts".into(), accounts_table());
    b.tables.insert("users".into(), users_table());

    assert_eq!(encode_payload(&snapshot(1, a)).unwrap(), encode_payload(&snapshot(1, b)).unwrap());
}

#[test]
fn frame_layout_matches_contract() {
    let snap = snapshot(42, sample_catalog());
    let frame = encode_frame(&snap).unwrap();
    let payload = encode_payload(&snap).unwrap();

    assert_eq!(u32_at(&frame, 0) as usize, frame.len());
    assert_eq!(u32_at(&frame, 4), FRAME_MAGIC);
    assert_eq!(u16::from_le_bytes(frame[8..10].try_into().unwrap()), WAL_VERSION);
    assert_eq!(u64_at(&frame, 10), 42);
    assert_eq!(u32_at(&frame, 18) as usize, payload.len());
    assert_eq!(&frame[FRAME_HEADER_LEN..FRAME_HEADER_LEN + payload.len()], payload.as_slice());
    assert_eq!(frame.len(), MIN_FRAME_LEN + payload.len());

    let checksum = u32_at(&frame, frame.len() - FRAME_CHECKSUM_LEN);
    assert_eq!(checksum, frame_checksum(&frame[4..frame.len() - FRAME_CHECKSUM_LEN]));
    assert_eq!(frame_checksum(b"123456789"), 0xCBF4_3926);
}

// ---------------------------------------------------------------------------
// Append + clean recovery
// ---------------------------------------------------------------------------

#[test]
fn wal_open_creates_file_and_reports_path() {
    let dir = TempDir::new("open");
    let path = dir.wal_path();
    assert!(!path.exists());
    let wal = Wal::open(&path).unwrap();
    assert_eq!(wal.path(), path.as_path());
    assert!(path.exists());
}

#[test]
fn append_writes_exact_frame_sequence() {
    let dir = TempDir::new("append");
    let path = dir.wal_path();
    let first = snapshot(1, sample_catalog());
    let second = empty_snapshot(2);
    let expected: Vec<u8> = [encode_frame(&first).unwrap(), encode_frame(&second).unwrap()].concat();

    {
        let mut wal = Wal::open(&path).unwrap();
        wal.append_commit(&first).unwrap();
        wal.append_commit(&second).unwrap();
    }
    assert_eq!(read_file(&path), expected);
}

#[test]
fn clean_recovery_applies_last_snapshot() {
    let dir = TempDir::new("clean");
    let path = dir.wal_path();
    let snapshots = vec![
        snapshot(1, sample_catalog()),
        snapshot(2, {
            let mut c = sample_catalog();
            c.get_mut("users").unwrap().rows.pop();
            c
        }),
        snapshot(3, sample_catalog()),
    ];
    let mut wal = Wal::open(&path).unwrap();
    for snap in &snapshots {
        wal.append_commit(snap).unwrap();
    }

    let expected_len = snapshots.iter().map(|s| encode_frame(s).unwrap().len()).sum::<usize>();
    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, snapshots.last().unwrap().catalog);
    assert_eq!(outcome.next_txn_id, 4);
    assert_eq!(outcome.truncated_bytes, 0);
    assert_eq!(read_file(&path).len(), expected_len);
}

#[test]
fn missing_file_recovers_empty_state() {
    let dir = TempDir::new("missing");
    let path = dir.wal_path();
    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, Catalog::new());
    assert_eq!(outcome.next_txn_id, 1);
    assert_eq!(outcome.truncated_bytes, 0);
    assert!(!path.exists(), "recover must not create a log file");
}

#[test]
fn empty_file_recovers_empty_state() {
    let dir = TempDir::new("empty");
    let path = dir.wal_path();
    write_file(&path, b"");
    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, Catalog::new());
    assert_eq!(outcome.next_txn_id, 1);
    assert_eq!(outcome.truncated_bytes, 0);
    assert_eq!(read_file(&path).len(), 0);
}

// ---------------------------------------------------------------------------
// Physical truncation of the tail
// ---------------------------------------------------------------------------

#[test]
fn truncated_tail_is_dropped_and_appends_continue() {
    let dir = TempDir::new("truncate");
    let path = dir.wal_path();
    let first = snapshot(1, sample_catalog());
    let second = empty_snapshot(2);
    let first_frame = encode_frame(&first).unwrap();
    let second_frame = encode_frame(&second).unwrap();

    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&first).unwrap();
    wal.append_commit(&second).unwrap();
    drop(wal);

    // Simulate a crash halfway through writing the second frame.
    let tail = second_frame.len() / 2;
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len((first_frame.len() + tail) as u64).unwrap();
    file.sync_all().unwrap();
    drop(file);

    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, first.catalog);
    assert_eq!(outcome.next_txn_id, 2);
    assert_eq!(outcome.truncated_bytes, tail as u64);
    assert_eq!(read_file(&path).len(), first_frame.len());

    // After tail truncation the log must accept a new frame and recover it.
    let third = snapshot(3, sample_catalog());
    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&third).unwrap();
    drop(wal);

    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, third.catalog);
    assert_eq!(outcome.next_txn_id, 4);
    assert_eq!(outcome.truncated_bytes, 0);
    assert_eq!(read_file(&path).len(), first_frame.len() + encode_frame(&third).unwrap().len());
}

#[test]
fn tail_shorter_than_header_is_dropped() {
    let dir = TempDir::new("short-tail");
    let path = dir.wal_path();
    let first = snapshot(1, sample_catalog());
    let second = empty_snapshot(2);
    let first_frame = encode_frame(&first).unwrap();
    let second_frame = encode_frame(&second).unwrap();

    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&first).unwrap();
    wal.append_commit(&second).unwrap();
    drop(wal);

    let partial = FRAME_HEADER_LEN - 5;
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len((first_frame.len() + partial) as u64).unwrap();
    file.sync_all().unwrap();
    drop(file);

    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, first.catalog);
    assert_eq!(outcome.next_txn_id, 2);
    assert_eq!(outcome.truncated_bytes, partial as u64);
    assert_eq!(read_file(&path).len(), first_frame.len());
    assert!(second_frame.len() > partial);
}

#[test]
fn truncated_header_between_22_and_26_bytes_is_dropped() {
    // A header is readable (>= 22 bytes) and consistent, but fewer bytes than
    // the declared frame length: still a physical truncation.
    let dir = TempDir::new("truncate-header");
    let path = dir.wal_path();
    let first = snapshot(1, sample_catalog());
    let second = empty_snapshot(2);
    let first_frame = encode_frame(&first).unwrap();
    let second_frame = encode_frame(&second).unwrap();
    assert!(second_frame.len() > FRAME_HEADER_LEN);

    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&first).unwrap();
    wal.append_commit(&second).unwrap();
    drop(wal);

    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len((first_frame.len() + FRAME_HEADER_LEN) as u64).unwrap();
    file.sync_all().unwrap();
    drop(file);

    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, first.catalog);
    assert_eq!(outcome.next_txn_id, 2);
    assert_eq!(outcome.truncated_bytes, FRAME_HEADER_LEN as u64);
    assert_eq!(read_file(&path).len(), first_frame.len());
}

// ---------------------------------------------------------------------------
// Corruption must fail loudly and leave the file untouched
// ---------------------------------------------------------------------------

#[test]
fn corrupted_frame_len_is_not_treated_as_truncation() {
    let dir = TempDir::new("bad-frame-len");
    let path = dir.wal_path();
    let first = snapshot(1, sample_catalog());
    let second = empty_snapshot(2);
    let first_len = encode_frame(&first).unwrap().len();

    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&first).unwrap();
    wal.append_commit(&second).unwrap();
    drop(wal);

    let mut bytes = read_file(&path);
    let original = bytes.clone();
    // frame_len is not checksum-covered, so a single bit flip makes it claim
    // more bytes than remain. Header consistency must fail before truncation.
    let claimed = u32_at(&bytes, first_len) + 64;
    bytes[first_len..first_len + 4].copy_from_slice(&claimed.to_le_bytes());
    write_file(&path, &bytes);

    expect_corrupted(recover(&path));
    assert_eq!(read_file(&path), bytes, "corrupt WAL must not be truncated");
    assert_eq!(read_file(&path).len(), original.len());
}

#[test]
fn frame_len_smaller_than_minimum_is_corruption() {
    let dir = TempDir::new("small-frame-len");
    let path = dir.wal_path();
    let snap = snapshot(1, sample_catalog());
    let mut frame = encode_frame(&snap).unwrap();
    frame[0..4].copy_from_slice(&(MIN_FRAME_LEN as u32 - 6).to_le_bytes());
    write_file(&path, &frame);

    expect_corrupted(recover(&path));
    assert_eq!(read_file(&path), frame);
}

#[test]
fn frame_len_payload_len_mismatch_is_corruption() {
    let dir = TempDir::new("len-mismatch");
    let path = dir.wal_path();
    let snap = snapshot(1, sample_catalog());
    let mut frame = encode_frame(&snap).unwrap();
    let payload_len = u32_at(&frame, 18);
    frame[18..22].copy_from_slice(&(payload_len + 1).to_le_bytes());
    write_file(&path, &frame);

    expect_corrupted(recover(&path));
    assert_eq!(read_file(&path), frame);
}

#[test]
fn checksum_corruption_in_complete_frame_fails() {
    let dir = TempDir::new("bad-checksum");
    let path = dir.wal_path();
    let first = snapshot(1, sample_catalog());
    let second = empty_snapshot(2);
    let first_len = encode_frame(&first).unwrap().len();

    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&first).unwrap();
    wal.append_commit(&second).unwrap();
    drop(wal);

    let mut bytes = read_file(&path);
    // Flip one bit inside the second frame's payload.
    bytes[first_len + FRAME_HEADER_LEN + 2] ^= 0b0000_1000;
    let corrupted = bytes.clone();
    write_file(&path, &bytes);

    expect_corrupted(recover(&path));
    assert_eq!(read_file(&path), corrupted, "corrupt WAL must not be modified");
}

#[test]
fn bad_magic_fails() {
    let dir = TempDir::new("bad-magic");
    let path = dir.wal_path();
    let snap = snapshot(1, sample_catalog());
    let mut frame = encode_frame(&snap).unwrap();
    frame[4..8].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    write_file(&path, &frame);

    expect_corrupted(recover(&path));
    assert_eq!(read_file(&path), frame);
}

#[test]
fn bad_version_fails() {
    let dir = TempDir::new("bad-version");
    let path = dir.wal_path();
    let snap = snapshot(1, sample_catalog());
    let mut frame = encode_frame(&snap).unwrap();
    frame[8..10].copy_from_slice(&(WAL_VERSION + 1).to_le_bytes());
    write_file(&path, &frame);

    expect_corrupted(recover(&path));
    assert_eq!(read_file(&path), frame);
}

#[test]
fn payload_txn_id_must_match_header() {
    let dir = TempDir::new("txn-mismatch");
    let path = dir.wal_path();
    let snap = snapshot(5, sample_catalog());
    let mut frame = encode_frame(&snap).unwrap();
    // Header txn_id is checksum-covered, so reseal to isolate the cross-check.
    frame[10..18].copy_from_slice(&6u64.to_le_bytes());
    reseal(&mut frame);
    write_file(&path, &frame);

    let err = expect_corrupted(recover(&path));
    assert!(err.to_string().contains("txn_id"), "unexpected error: {err}");
    assert_eq!(read_file(&path), frame);
}

#[test]
fn duplicate_and_decreasing_txn_ids_fail() {
    let dir = TempDir::new("txn-order");
    let path = dir.wal_path();
    let first = snapshot(2, sample_catalog());
    let second = snapshot(2, Catalog::new());

    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&first).unwrap();
    wal.append_commit(&second).unwrap();
    drop(wal);
    expect_corrupted(recover(&path));

    let dir = TempDir::new("txn-decrease");
    let path = dir.wal_path();
    let first = snapshot(5, sample_catalog());
    let second = snapshot(3, Catalog::new());
    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&first).unwrap();
    wal.append_commit(&second).unwrap();
    drop(wal);
    expect_corrupted(recover(&path));
}

#[test]
fn middle_frame_corruption_fails_even_with_valid_later_frame() {
    let dir = TempDir::new("middle");
    let path = dir.wal_path();
    let snaps = [
        snapshot(1, sample_catalog()),
        snapshot(2, Catalog::new()),
        snapshot(3, sample_catalog()),
    ];
    let mut wal = Wal::open(&path).unwrap();
    for snap in &snaps {
        wal.append_commit(snap).unwrap();
    }
    drop(wal);

    let first_len = encode_frame(&snaps[0]).unwrap().len();
    let mut bytes = read_file(&path);
    // Corrupt the middle frame's payload; the third frame stays intact.
    bytes[first_len + FRAME_HEADER_LEN] ^= 0b0000_0001;
    let corrupted = bytes.clone();
    write_file(&path, &bytes);

    expect_corrupted(recover(&path));
    assert_eq!(read_file(&path), corrupted);
}

#[test]
fn corrupt_payload_json_fails() {
    let dir = TempDir::new("bad-json");
    let path = dir.wal_path();
    let snap = snapshot(1, sample_catalog());
    let mut frame = encode_frame(&snap).unwrap();
    let payload_start = FRAME_HEADER_LEN;
    // Break the JSON body but keep the frame length and reseal the checksum so
    // the failure comes from payload decoding, not checksum verification.
    frame[payload_start] = b'X';
    reseal(&mut frame);
    write_file(&path, &frame);

    expect_corrupted(recover(&path));
    assert_eq!(read_file(&path), frame);
}
#[test]
fn truncated_only_frame_leaves_empty_log() {
    let dir = TempDir::new("truncate-first");
    let path = dir.wal_path();
    let snap = snapshot(1, sample_catalog());
    let frame = encode_frame(&snap).unwrap();
    let written = frame.len() - 7;
    write_file(&path, &frame[..written]);

    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, Catalog::new());
    assert_eq!(outcome.next_txn_id, 1);
    assert_eq!(outcome.truncated_bytes, written as u64);
    assert_eq!(read_file(&path).len(), 0);

    // The truncated-only log must accept the retried commit and recover it.
    let mut wal = Wal::open(&path).unwrap();
    wal.append_commit(&snap).unwrap();
    drop(wal);

    let outcome = recover(&path).unwrap();
    assert_eq!(outcome.catalog, snap.catalog);
    assert_eq!(outcome.next_txn_id, 2);
    assert_eq!(outcome.truncated_bytes, 0);
}
