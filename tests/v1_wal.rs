use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::v1::pager::PAGE_SIZE;
use geekdb::v1::wal_v1::{
    decode_record, encode_record, record_checksum, CheckpointRecord, CommitRecord, Record,
    ScanOutcome, WalV1, MIN_RECORD_LEN, RECORD_CHECKPOINT, RECORD_COMMIT, WAL_HEADER_LEN,
    WAL_MAGIC, WAL_VERSION,
};
use geekdb::DbError;

fn page_image(seed: u8) -> Box<[u8; PAGE_SIZE]> {
    let mut page = Box::new([0u8; PAGE_SIZE]);
    for (i, byte) in page.iter_mut().enumerate() {
        *byte = seed.wrapping_add((i % 251) as u8);
    }
    page
}

fn commit_fixture() -> CommitRecord {
    CommitRecord {
        txn_id: 7,
        lsn: 42,
        pages: vec![(3, page_image(1)), (9, page_image(2)), (0, page_image(3))],
    }
}

fn checkpoint_fixture() -> CheckpointRecord {
    CheckpointRecord {
        checkpoint_lsn: 41,
        meta: page_image(9),
    }
}

fn assert_wal_corrupted(bytes: &[u8]) {
    match decode_record(bytes) {
        Err(DbError::WalCorrupted(_)) => {}
        other => panic!("expected WalCorrupted, got {other:?}"),
    }
}

fn get_u16(bytes: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(bytes[off..off + 2].try_into().unwrap())
}

fn get_u32(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

fn get_u64(bytes: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap())
}

fn put_u16(bytes: &mut [u8], off: usize, value: u16) {
    bytes[off..off + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], off: usize, value: u32) {
    bytes[off..off + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], off: usize, value: u64) {
    bytes[off..off + 8].copy_from_slice(&value.to_le_bytes());
}

fn resign(bytes: &mut [u8]) {
    let checksum = record_checksum(bytes);
    let last = bytes.len() - 4;
    put_u32(bytes, last, checksum);
}

#[test]
fn commit_encode_decode_roundtrip() {
    let commit = commit_fixture();
    let bytes = encode_record(&Record::Commit(commit.clone())).unwrap();
    let payload_len = 4 + commit.pages.len() * (4 + PAGE_SIZE);
    assert_eq!(bytes.len(), WAL_HEADER_LEN + payload_len + 4);
    assert_eq!(get_u32(&bytes, 0) as usize, bytes.len());
    assert_eq!(get_u32(&bytes, 4), WAL_MAGIC);
    assert_eq!(get_u16(&bytes, 8), WAL_VERSION);
    assert_eq!(bytes[10], RECORD_COMMIT);
    assert_eq!(bytes[11], 0);
    assert_eq!(get_u64(&bytes, 12), commit.txn_id);
    assert_eq!(get_u64(&bytes, 20), commit.lsn);
    assert_eq!(get_u32(&bytes, 28) as usize, payload_len);
    assert_eq!(get_u32(&bytes, 32) as usize, commit.pages.len());
    let mut off = 36;
    for (page_id, image) in &commit.pages {
        assert_eq!(get_u32(&bytes, off), *page_id);
        assert_eq!(&bytes[off + 4..off + 4 + PAGE_SIZE], image.as_slice());
        off += 4 + PAGE_SIZE;
    }
    assert_eq!(off, bytes.len() - 4);
    assert_eq!(decode_record(&bytes).unwrap(), Record::Commit(commit));
}

#[test]
fn checkpoint_encode_decode_roundtrip() {
    let checkpoint = checkpoint_fixture();
    let bytes = encode_record(&Record::Checkpoint(checkpoint.clone())).unwrap();
    assert_eq!(bytes.len(), WAL_HEADER_LEN + 8 + PAGE_SIZE + 4);
    assert_eq!(get_u32(&bytes, 0) as usize, bytes.len());
    assert_eq!(get_u32(&bytes, 4), WAL_MAGIC);
    assert_eq!(get_u16(&bytes, 8), WAL_VERSION);
    assert_eq!(bytes[10], RECORD_CHECKPOINT);
    assert_eq!(bytes[11], 0);
    assert_eq!(get_u64(&bytes, 12), 0);
    assert_eq!(get_u32(&bytes, 28) as usize, 8 + PAGE_SIZE);
    assert_eq!(get_u64(&bytes, 32), checkpoint.checkpoint_lsn);
    assert_eq!(
        &bytes[40..40 + PAGE_SIZE],
        checkpoint.meta.as_slice()
    );
    assert_eq!(decode_record(&bytes).unwrap(), Record::Checkpoint(checkpoint));
}

#[test]
fn empty_commit_roundtrip() {
    let commit = CommitRecord {
        txn_id: 1,
        lsn: 1,
        pages: Vec::new(),
    };
    let bytes = encode_record(&Record::Commit(commit.clone())).unwrap();
    assert_eq!(bytes.len(), MIN_RECORD_LEN + 4);
    assert_eq!(get_u32(&bytes, 28), 4);
    assert_eq!(get_u32(&bytes, 32), 0);
    assert_eq!(decode_record(&bytes).unwrap(), Record::Commit(commit));
}

#[test]
fn large_commit_roundtrip() {
    let commit = CommitRecord {
        txn_id: u64::MAX - 3,
        lsn: u64::MAX - 7,
        pages: (0..300u32)
            .map(|id| (id * 7 + 1, page_image((id % 256) as u8)))
            .collect(),
    };
    let bytes = encode_record(&Record::Commit(commit.clone())).unwrap();
    assert!(bytes.len() > 1024 * 1024);
    assert_eq!(get_u32(&bytes, 0) as usize, bytes.len());
    assert_eq!(decode_record(&bytes).unwrap(), Record::Commit(commit));
}

#[test]
fn encode_is_deterministic() {
    let commit = encode_record(&Record::Commit(commit_fixture())).unwrap();
    let checkpoint = encode_record(&Record::Checkpoint(checkpoint_fixture())).unwrap();
    assert_eq!(
        commit,
        encode_record(&Record::Commit(commit_fixture())).unwrap()
    );
    assert_eq!(
        checkpoint,
        encode_record(&Record::Checkpoint(checkpoint_fixture())).unwrap()
    );
}

#[test]
fn checksum_covers_bytes_4_to_len_minus_4() {
    for rec in [
        Record::Commit(commit_fixture()),
        Record::Checkpoint(checkpoint_fixture()),
    ] {
        let bytes = encode_record(&rec).unwrap();
        let stored = get_u32(&bytes, bytes.len() - 4);
        assert_eq!(stored, crc32fast::hash(&bytes[4..bytes.len() - 4]));
        assert_eq!(stored, record_checksum(&bytes));

        let mut outside = bytes.clone();
        put_u32(&mut outside, 0, 0);
        assert_eq!(record_checksum(&outside), stored);
        let last = outside.len() - 4;
        put_u32(&mut outside, last, stored ^ 0xFFFF_FFFF);
        assert_eq!(record_checksum(&outside), stored);

        for off in [4, 8, 10, 11, 12, 20, 28, 32, bytes.len() - 5] {
            let mut flipped = bytes.clone();
            flipped[off] ^= 0x01;
            assert_ne!(record_checksum(&flipped), stored, "offset {off}");
        }
    }
}

#[test]
fn checksum_mismatch_rejected() {
    let bytes = encode_record(&Record::Commit(commit_fixture())).unwrap();
    let mut payload_flip = bytes.clone();
    payload_flip[WAL_HEADER_LEN + 10] ^= 0x80;
    assert_wal_corrupted(&payload_flip);
    let mut header_flip = bytes.clone();
    header_flip[20] ^= 0x01;
    assert_wal_corrupted(&header_flip);

    let checkpoint = encode_record(&Record::Checkpoint(checkpoint_fixture())).unwrap();
    let mut meta_flip = checkpoint.clone();
    meta_flip[40 + PAGE_SIZE - 1] ^= 0x40;
    assert_wal_corrupted(&meta_flip);
}

#[test]
fn bad_magic_rejected() {
    for rec in [
        Record::Commit(commit_fixture()),
        Record::Checkpoint(checkpoint_fixture()),
    ] {
        let bytes = encode_record(&rec).unwrap();
        for bad in [0u32, WAL_MAGIC ^ 1, WAL_MAGIC.swap_bytes()] {
            let mut corrupted = bytes.clone();
            put_u32(&mut corrupted, 4, bad);
            assert_wal_corrupted(&corrupted);
        }
    }
}

#[test]
fn bad_version_rejected() {
    let bytes = encode_record(&Record::Commit(commit_fixture())).unwrap();
    for bad in [0u16, 1, 3, u16::MAX] {
        let mut corrupted = bytes.clone();
        put_u16(&mut corrupted, 8, bad);
        assert_wal_corrupted(&corrupted);
    }
}

#[test]
fn bad_record_len_rejected() {
    let bytes = encode_record(&Record::Commit(commit_fixture())).unwrap();
    let len = bytes.len() as u32;
    for bad in [0u32, 35, len - 1, len + 1, u32::MAX] {
        let mut corrupted = bytes.clone();
        put_u32(&mut corrupted, 0, bad);
        assert_wal_corrupted(&corrupted);
    }
    for cut in [0, 1, 31, 35, bytes.len() - 1] {
        assert_wal_corrupted(&bytes[..cut]);
    }
}

#[test]
fn payload_len_inconsistent_rejected() {
    let bytes = encode_record(&Record::Commit(commit_fixture())).unwrap();
    let payload_len = get_u32(&bytes, 28);
    for bad in [payload_len - 1, payload_len + 1, 0] {
        let mut corrupted = bytes.clone();
        put_u32(&mut corrupted, 28, bad);
        resign(&mut corrupted);
        assert_wal_corrupted(&corrupted);
    }
}

#[test]
fn bad_record_type_rejected() {
    let bytes = encode_record(&Record::Commit(commit_fixture())).unwrap();
    for bad in [0u8, 3, 255] {
        let mut corrupted = bytes.clone();
        corrupted[10] = bad;
        resign(&mut corrupted);
        assert_wal_corrupted(&corrupted);
    }
}

#[test]
fn nonzero_reserved_rejected() {
    let bytes = encode_record(&Record::Commit(commit_fixture())).unwrap();
    let mut corrupted = bytes;
    corrupted[11] = 1;
    resign(&mut corrupted);
    assert_wal_corrupted(&corrupted);
}

#[test]
fn commit_payload_structure_rejected() {
    let bytes = encode_record(&Record::Commit(commit_fixture())).unwrap();

    let mut wrong_count = bytes.clone();
    put_u32(&mut wrong_count, 32, 2);
    resign(&mut wrong_count);
    assert_wal_corrupted(&wrong_count);

    let mut missing_page = bytes[..bytes.len() - (4 + PAGE_SIZE)].to_vec();
    let new_len = missing_page.len() as u32;
    put_u32(&mut missing_page, 0, new_len);
    put_u32(&mut missing_page, 28, new_len - 36);
    resign(&mut missing_page);
    assert_wal_corrupted(&missing_page);

    let mut short_payload = bytes.clone();
    put_u32(&mut short_payload, 28, 3);
    put_u32(&mut short_payload, 0, 39);
    short_payload.truncate(39);
    resign(&mut short_payload);
    assert_wal_corrupted(&short_payload);
}

#[test]
fn checkpoint_payload_structure_rejected() {
    let bytes = encode_record(&Record::Checkpoint(checkpoint_fixture())).unwrap();
    let mut short_payload = bytes[..bytes.len() - 1].to_vec();
    let new_len = short_payload.len() as u32;
    put_u32(&mut short_payload, 0, new_len);
    put_u32(&mut short_payload, 28, new_len - 36);
    resign(&mut short_payload);
    assert_wal_corrupted(&short_payload);
}

#[test]
fn checkpoint_nonzero_txn_id_rejected() {
    let bytes = encode_record(&Record::Checkpoint(checkpoint_fixture())).unwrap();
    let mut corrupted = bytes;
    put_u64(&mut corrupted, 12, 5);
    resign(&mut corrupted);
    assert_wal_corrupted(&corrupted);
}

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-wal-{}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed),
            name
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn wal_dir(&self) -> PathBuf {
        self.path.join("wal")
    }

    fn segment(&self, seq: u64) -> PathBuf {
        self.wal_dir().join(format!("wal-{seq:06}.log"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn segment_seqs(wal_dir: &Path) -> Vec<u64> {
    let mut seqs: Vec<u64> = fs::read_dir(wal_dir)
        .unwrap()
        .map(|entry| {
            let name = entry.unwrap().file_name();
            let name = name.to_str().unwrap();
            name.strip_prefix("wal-")
                .and_then(|rest| rest.strip_suffix(".log"))
                .and_then(|digits| digits.parse().ok())
                .unwrap_or_else(|| panic!("unexpected wal entry {name}"))
        })
        .collect();
    seqs.sort_unstable();
    seqs
}

fn segment_len(dir: &TempDir, seq: u64) -> u64 {
    fs::metadata(dir.segment(seq)).unwrap().len()
}

fn empty_commit(txn_id: u64, lsn: u64) -> CommitRecord {
    CommitRecord {
        txn_id,
        lsn,
        pages: Vec::new(),
    }
}

fn empty_commit_len() -> u64 {
    encode_record(&Record::Commit(empty_commit(1, 1)))
        .unwrap()
        .len() as u64
}

fn assert_open_wal_corrupted(dir: &Path, segment_bytes: u64) {
    match WalV1::open(dir, segment_bytes) {
        Err(DbError::WalCorrupted(_)) => {}
        Err(other) => panic!("expected WalCorrupted, got {other:?}"),
        Ok(_) => panic!("expected WalCorrupted, got Ok"),
    }
}

#[test]
fn open_empty_dir_creates_first_segment() {
    let dir = TempDir::new("open-empty");
    let wal = WalV1::open(dir.path(), 4096).unwrap();
    assert_eq!(wal.next_lsn(), 1);
    assert_eq!(wal.total_bytes(), 0);
    assert!(dir.segment(1).is_file());
    assert_eq!(segment_len(&dir, 1), 0);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1]);
    drop(wal);

    let reopened = WalV1::open(dir.path(), 4096).unwrap();
    assert_eq!(reopened.next_lsn(), 1);
    assert_eq!(reopened.total_bytes(), 0);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1]);
}

#[test]
fn open_missing_dir_creates_wal_tree() {
    let dir = TempDir::new("open-missing");
    fs::remove_dir_all(dir.path()).unwrap();
    let wal = WalV1::open(dir.path(), 4096).unwrap();
    assert!(dir.wal_dir().is_dir());
    assert!(dir.segment(1).is_file());
    assert_eq!(wal.next_lsn(), 1);
}

#[test]
fn open_rejects_zero_segment_bytes() {
    let dir = TempDir::new("open-zero");
    match WalV1::open(dir.path(), 0) {
        Err(DbError::InvalidConfig(_)) => {}
        Err(other) => panic!("expected InvalidConfig, got {other:?}"),
        Ok(_) => panic!("expected InvalidConfig, got Ok"),
    }
}

#[test]
fn append_commit_durable_and_advances_lsn() {
    let dir = TempDir::new("append-commit");
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    let rec = CommitRecord {
        txn_id: 5,
        lsn: 1,
        pages: vec![(2, page_image(1))],
    };
    wal.append_commit(&rec).unwrap();
    assert_eq!(wal.next_lsn(), 2);

    let bytes = encode_record(&Record::Commit(rec.clone())).unwrap();
    assert_eq!(wal.total_bytes(), bytes.len() as u64);
    let on_disk = fs::read(dir.segment(1)).unwrap();
    assert_eq!(on_disk, bytes);
    assert_eq!(decode_record(&on_disk).unwrap(), Record::Commit(rec));

    let checkpoint = CheckpointRecord {
        checkpoint_lsn: 1,
        meta: page_image(9),
    };
    wal.append_checkpoint(&checkpoint).unwrap();
    assert_eq!(wal.next_lsn(), 2);
    let checkpoint_bytes = encode_record(&Record::Checkpoint(checkpoint)).unwrap();
    assert_eq!(
        wal.total_bytes(),
        (bytes.len() + checkpoint_bytes.len()) as u64
    );
    let on_disk = fs::read(dir.segment(1)).unwrap();
    assert_eq!(&on_disk[..bytes.len()], &bytes[..]);
    assert_eq!(&on_disk[bytes.len()..], &checkpoint_bytes[..]);
}

#[test]
fn rotation_exact_fit_boundary() {
    let dir = TempDir::new("rotate-boundary");
    let rec_len = empty_commit_len();
    assert_eq!(rec_len, 40);
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    wal.append_commit(&empty_commit(2, 2)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1]);
    assert_eq!(segment_len(&dir, 1), 2 * rec_len);

    wal.append_commit(&empty_commit(3, 3)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2]);
    assert_eq!(segment_len(&dir, 1), 2 * rec_len);
    assert_eq!(segment_len(&dir, 2), rec_len);
    assert_eq!(wal.total_bytes(), 3 * rec_len);
    assert_eq!(wal.next_lsn(), 4);
}

#[test]
fn rotation_many_segments_contiguous() {
    let dir = TempDir::new("rotate-many");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=10u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3, 4, 5]);
    assert_eq!(wal.total_bytes(), 10 * rec_len);
    assert_eq!(wal.next_lsn(), 11);
    for seq in 1..=5u64 {
        assert_eq!(segment_len(&dir, seq), 2 * rec_len);
        let bytes = fs::read(dir.segment(seq)).unwrap();
        for (i, chunk) in bytes.chunks(rec_len as usize).enumerate() {
            let rec = decode_record(chunk).unwrap();
            let expected_lsn = (seq - 1) * 2 + i as u64 + 1;
            assert_eq!(
                rec,
                Record::Commit(empty_commit(expected_lsn, expected_lsn))
            );
        }
    }
}

#[test]
fn oversized_record_occupies_own_segment() {
    let dir = TempDir::new("oversized-fresh");
    let big = CommitRecord {
        txn_id: 1,
        lsn: 1,
        pages: vec![(0, page_image(1)), (1, page_image(2))],
    };
    let big_len = encode_record(&Record::Commit(big.clone())).unwrap().len() as u64;
    assert!(big_len > 4096);
    let mut wal = WalV1::open(dir.path(), 4096).unwrap();
    wal.append_commit(&big).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1]);
    assert_eq!(segment_len(&dir, 1), big_len);
    assert_eq!(
        decode_record(&fs::read(dir.segment(1)).unwrap()).unwrap(),
        Record::Commit(big)
    );

    wal.append_commit(&empty_commit(2, 2)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2]);
    assert_eq!(segment_len(&dir, 1), big_len);
    assert_eq!(segment_len(&dir, 2), empty_commit_len());
    assert_eq!(wal.total_bytes(), big_len + empty_commit_len());
}

#[test]
fn oversized_record_rotates_nonempty_segment() {
    let dir = TempDir::new("oversized-nonempty");
    let big = CommitRecord {
        txn_id: 2,
        lsn: 2,
        pages: vec![(0, page_image(1)), (1, page_image(2))],
    };
    let big_len = encode_record(&Record::Commit(big.clone())).unwrap().len() as u64;
    let mut wal = WalV1::open(dir.path(), 4096).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    wal.append_commit(&big).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2]);
    assert_eq!(segment_len(&dir, 1), empty_commit_len());
    assert_eq!(segment_len(&dir, 2), big_len);
    assert_eq!(
        decode_record(&fs::read(dir.segment(2)).unwrap()).unwrap(),
        Record::Commit(big)
    );

    wal.append_commit(&empty_commit(3, 3)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);
    assert_eq!(segment_len(&dir, 2), big_len);
    assert_eq!(segment_len(&dir, 3), empty_commit_len());
}

#[test]
fn reopen_continues_current_segment_without_recovery() {
    let dir = TempDir::new("reopen-continue");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=5u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);
    assert_eq!(segment_len(&dir, 3), rec_len);
    assert_eq!(wal.total_bytes(), 5 * rec_len);
    drop(wal);

    let mut reopened = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    // wal-checkpoint.md 第 5 节第 6 步:重新打开非空日志时,写者必须接在
    // 已有记录之后取号,不能从 1 重新开始,否则会写出更小的 lsn。
    assert_eq!(reopened.next_lsn(), 6);
    assert_eq!(reopened.total_bytes(), 5 * rec_len);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);

    reopened.append_commit(&empty_commit(6, 6)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);
    assert_eq!(segment_len(&dir, 3), 2 * rec_len);
    reopened.append_commit(&empty_commit(7, 7)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3, 4]);
    assert_eq!(segment_len(&dir, 4), rec_len);
    assert_eq!(reopened.total_bytes(), 7 * rec_len);
}

#[test]
fn open_rejects_segment_gap() {
    let dir = TempDir::new("gap");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=5u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);
    fs::remove_file(dir.segment(2)).unwrap();
    assert_open_wal_corrupted(dir.path(), 2 * rec_len);
}

#[test]
fn open_allows_reclaimed_prefix() {
    let dir = TempDir::new("reclaimed-prefix");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=5u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    fs::remove_file(dir.segment(1)).unwrap();

    let mut reopened = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![2, 3]);
    assert_eq!(reopened.total_bytes(), 3 * rec_len);
    reopened.append_commit(&empty_commit(6, 6)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![2, 3]);
    assert_eq!(segment_len(&dir, 3), 2 * rec_len);
}

#[test]
fn open_rejects_unexpected_entries() {
    let stray = TempDir::new("stray");
    fs::create_dir_all(stray.wal_dir()).unwrap();
    fs::write(stray.wal_dir().join("notes.txt"), b"x").unwrap();
    assert_open_wal_corrupted(stray.path(), 4096);

    let zero = TempDir::new("seq-zero");
    fs::create_dir_all(zero.wal_dir()).unwrap();
    fs::write(zero.segment(0), b"").unwrap();
    assert_open_wal_corrupted(zero.path(), 4096);

    let bad_name = TempDir::new("bad-name");
    fs::create_dir_all(bad_name.wal_dir()).unwrap();
    fs::write(bad_name.wal_dir().join("wal-abc.log"), b"").unwrap();
    assert_open_wal_corrupted(bad_name.path(), 4096);

    let nested = TempDir::new("nested-dir");
    fs::create_dir_all(nested.wal_dir().join("wal-000001.log")).unwrap();
    assert_open_wal_corrupted(nested.path(), 4096);
}

// ---------------------------------------------------------------------------
// scan:恢复判定 a–f(截尾 / 损坏不伪装截断 / lsn 顺序 / 多段)
// ---------------------------------------------------------------------------

fn assert_scan_corrupted(dir: &Path) {
    match WalV1::scan(dir) {
        Err(DbError::WalCorrupted(_)) => {}
        Err(other) => panic!("expected WalCorrupted, got {other:?}"),
        Ok(out) => panic!("expected WalCorrupted, got Ok({out:?})"),
    }
}

#[test]
fn scan_empty_and_missing_wal() {
    let dir = TempDir::new("scan-empty");
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(
        out,
        ScanOutcome { records: Vec::new(), truncated_bytes: 0, max_txn_id: 0 }
    );
    drop(WalV1::open(dir.path(), 4096).unwrap());
    let out = WalV1::scan(dir.path()).unwrap();
    assert!(out.records.is_empty());
    assert_eq!(out.truncated_bytes, 0);
    assert_eq!(out.max_txn_id, 0);
    assert_eq!(segment_len(&dir, 1), 0);
}

#[test]
fn scan_complete_records_across_segments() {
    let dir = TempDir::new("scan-complete");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    wal.append_commit(&empty_commit(2, 2)).unwrap();
    let checkpoint = CheckpointRecord { checkpoint_lsn: 2, meta: page_image(9) };
    wal.append_checkpoint(&checkpoint).unwrap();
    wal.append_commit(&empty_commit(3, 3)).unwrap();
    drop(wal);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);

    let before: Vec<Vec<u8>> = (1..=3).map(|s| fs::read(dir.segment(s)).unwrap()).collect();
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.truncated_bytes, 0);
    assert_eq!(out.max_txn_id, 3);
    // Checkpoint 的 lsn = 最后提交 lsn(=2),允许与前一 Commit 相等。
    assert_eq!(
        out.records,
        vec![
            Record::Commit(empty_commit(1, 1)),
            Record::Commit(empty_commit(2, 2)),
            Record::Checkpoint(checkpoint),
            Record::Commit(empty_commit(3, 3)),
        ]
    );
    let after: Vec<Vec<u8>> = (1..=3).map(|s| fs::read(dir.segment(s)).unwrap()).collect();
    assert_eq!(before, after, "scan must not rewrite complete segments");
}

#[test]
fn scan_truncates_partial_header_tail() {
    let dir = TempDir::new("scan-partial-header");
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    drop(wal);
    let base = fs::read(dir.segment(1)).unwrap();
    let next = encode_record(&Record::Commit(empty_commit(2, 2))).unwrap();
    let mut file = base.clone();
    file.extend_from_slice(&next[..10]); // 剩余 < 32,头部不可读
    fs::write(dir.segment(1), &file).unwrap();

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records, vec![Record::Commit(empty_commit(1, 1))]);
    assert_eq!(out.truncated_bytes, 10);
    assert_eq!(out.max_txn_id, 1);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), base);

    // 截断后必须仍可写、可再次恢复。
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(2, 2)).unwrap();
    drop(wal);
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records.len(), 2);
    assert_eq!(out.truncated_bytes, 0);
}

#[test]
fn scan_truncates_partial_record_tail() {
    let dir = TempDir::new("scan-partial-record");
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    drop(wal);
    let base = fs::read(dir.segment(1)).unwrap();
    let big = CommitRecord { txn_id: 2, lsn: 2, pages: vec![(4, page_image(5))] };
    let next = encode_record(&Record::Commit(big)).unwrap();
    let prefix = 100; // >= 32 且头部一致,但不足整记录
    assert!(prefix >= WAL_HEADER_LEN && prefix < next.len());
    let mut file = base.clone();
    file.extend_from_slice(&next[..prefix]);
    fs::write(dir.segment(1), &file).unwrap();

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records, vec![Record::Commit(empty_commit(1, 1))]);
    assert_eq!(out.truncated_bytes, prefix as u64);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), base);
}

#[test]
fn scan_corrupt_header_is_not_truncation() {
    // 坏 magic:剩余 >= 32 且 < record_len,若头部合法本会判截尾,但必须先报损坏。
    let dir = TempDir::new("scan-bad-magic");
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    drop(wal);
    let base = fs::read(dir.segment(1)).unwrap();
    let mut next = encode_record(&Record::Commit(empty_commit(2, 2))).unwrap();
    put_u32(&mut next, 4, 0);
    let mut file = base.clone();
    file.extend_from_slice(&next[..36]);
    fs::write(dir.segment(1), &file).unwrap();
    let before = fs::read(dir.segment(1)).unwrap();
    assert_scan_corrupted(dir.path());
    assert_eq!(fs::read(dir.segment(1)).unwrap(), before, "corruption must not modify file");

    // record_len 篡改为巨值:整 40 字节都在,头部不一致 → 损坏而非截尾。
    let dir2 = TempDir::new("scan-bad-len");
    let mut wal = WalV1::open(dir2.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    drop(wal);
    let base2 = fs::read(dir2.segment(1)).unwrap();
    let mut next2 = encode_record(&Record::Commit(empty_commit(2, 2))).unwrap();
    put_u32(&mut next2, 0, u32::MAX);
    let mut file2 = base2.clone();
    file2.extend_from_slice(&next2);
    fs::write(dir2.segment(1), &file2).unwrap();
    let before2 = fs::read(dir2.segment(1)).unwrap();
    assert_scan_corrupted(dir2.path());
    assert_eq!(fs::read(dir2.segment(1)).unwrap(), before2);
}

#[test]
fn scan_full_record_checksum_corruption_rejected() {
    let dir = TempDir::new("scan-checksum");
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    drop(wal);
    let base = fs::read(dir.segment(1)).unwrap();
    let rec = CommitRecord { txn_id: 2, lsn: 2, pages: vec![(4, page_image(5))] };
    let mut next = encode_record(&Record::Commit(rec)).unwrap();
    next[WAL_HEADER_LEN + 4 + 10] ^= 0x01; // 页后像比特翻转,头部/结构完整
    let mut file = base.clone();
    file.extend_from_slice(&next);
    fs::write(dir.segment(1), &file).unwrap();
    let before = fs::read(dir.segment(1)).unwrap();
    assert_scan_corrupted(dir.path());
    assert_eq!(fs::read(dir.segment(1)).unwrap(), before);
}

#[test]
fn scan_lsn_ordering_enforced() {
    let dir = TempDir::new("scan-lsn-equal");
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 5)).unwrap();
    wal.append_commit(&empty_commit(2, 5)).unwrap(); // Commit lsn 相等 → 损坏
    drop(wal);
    assert_scan_corrupted(dir.path());

    let dir2 = TempDir::new("scan-lsn-decrease");
    let mut wal = WalV1::open(dir2.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 9)).unwrap();
    wal.append_commit(&empty_commit(2, 3)).unwrap(); // Commit lsn 回退 → 损坏
    drop(wal);
    assert_scan_corrupted(dir2.path());

    let dir3 = TempDir::new("scan-checkpoint-backwards");
    let mut wal = WalV1::open(dir3.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 5)).unwrap();
    wal.append_checkpoint(&CheckpointRecord { checkpoint_lsn: 3, meta: page_image(9) })
        .unwrap(); // Checkpoint lsn 回退 → 损坏
    drop(wal);
    assert_scan_corrupted(dir3.path());
}

#[test]
fn scan_non_last_segment_partial_tail_rejected() {
    let dir = TempDir::new("scan-nonlast-tail");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=3u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2]);
    let mut seg1 = fs::read(dir.segment(1)).unwrap();
    seg1.extend_from_slice(&[0u8; 10]); // 非最后一段出现残尾 → 损坏
    fs::write(dir.segment(1), &seg1).unwrap();
    let before = fs::read(dir.segment(1)).unwrap();
    assert_scan_corrupted(dir.path());
    assert_eq!(fs::read(dir.segment(1)).unwrap(), before);
}

#[test]
fn scan_segment_gap_rejected() {
    let dir = TempDir::new("scan-gap");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=5u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    fs::remove_file(dir.segment(2)).unwrap();
    assert_scan_corrupted(dir.path());
}

// ---------------------------------------------------------------------------
// scan 子任务4:完整判定矩阵(torn-tail 边界 / 各类损坏不改动文件 /
// lsn 回退跨段 / 缺号变体 / max_txn_id 口径),预期均由 wal-checkpoint.md 第5节推导。
// ---------------------------------------------------------------------------

fn setup_single_commit(dir: &TempDir) -> Vec<u8> {
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    drop(wal);
    fs::read(dir.segment(1)).unwrap()
}

fn snapshot_segments(dir: &TempDir, seqs: &[u64]) -> Vec<Vec<u8>> {
    seqs.iter()
        .map(|seq| fs::read(dir.segment(*seq)).unwrap())
        .collect()
}

fn assert_scan_corrupted_unchanged(dir: &TempDir, seqs: &[u64]) {
    let before = snapshot_segments(dir, seqs);
    assert_scan_corrupted(dir.path());
    assert_eq!(
        snapshot_segments(dir, seqs),
        before,
        "corruption must not modify any segment file"
    );
}

#[test]
fn scan_torn_tail_header_boundary_31_and_32() {
    // 剩余 31(<32)走 b 分支;剩余 32(头部可读且一致、不足整记录 40)走 d 分支。
    // 两者都截到最后完整记录边界,保留前面两条完整记录。
    let rec_len = empty_commit_len();
    assert_eq!(rec_len, 40);
    for tail in [31usize, 32] {
        let dir = TempDir::new("scan-tail-boundary");
        let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
        wal.append_commit(&empty_commit(1, 1)).unwrap();
        wal.append_commit(&empty_commit(2, 2)).unwrap();
        drop(wal);
        let base = fs::read(dir.segment(1)).unwrap();
        let next = encode_record(&Record::Commit(empty_commit(3, 3))).unwrap();
        let mut file = base.clone();
        file.extend_from_slice(&next[..tail]);
        fs::write(dir.segment(1), &file).unwrap();

        let out = WalV1::scan(dir.path()).unwrap();
        assert_eq!(
            out.records,
            vec![Record::Commit(empty_commit(1, 1)), Record::Commit(empty_commit(2, 2))]
        );
        assert_eq!(out.truncated_bytes, tail as u64);
        assert_eq!(out.max_txn_id, 2);
        assert_eq!(fs::read(dir.segment(1)).unwrap(), base);
    }
}

#[test]
fn scan_torn_tail_garbage_below_header_truncates() {
    // 剩余 <32 时头部不可读,内容(哪怕全 0xFF)不参与判定,直接物理截尾(b 先于 c)。
    let dir = TempDir::new("scan-tail-garbage");
    let base = setup_single_commit(&dir);
    let mut file = base.clone();
    file.extend_from_slice(&[0xFFu8; 20]);
    fs::write(dir.segment(1), &file).unwrap();

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records, vec![Record::Commit(empty_commit(1, 1))]);
    assert_eq!(out.truncated_bytes, 20);
    assert_eq!(out.max_txn_id, 1);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), base);
}

#[test]
fn scan_torn_tail_fresh_db_truncates_to_empty() {
    let dir = TempDir::new("scan-tail-fresh");
    fs::create_dir_all(dir.wal_dir()).unwrap();
    let next = encode_record(&Record::Commit(empty_commit(1, 1))).unwrap();
    fs::write(dir.segment(1), &next[..20]).unwrap();

    let out = WalV1::scan(dir.path()).unwrap();
    assert!(out.records.is_empty());
    assert_eq!(out.truncated_bytes, 20);
    assert_eq!(out.max_txn_id, 0);
    assert_eq!(segment_len(&dir, 1), 0);
}

#[test]
fn scan_torn_tail_whole_last_segment_dropped() {
    // 最后一段只含半条记录(轮转后写入中崩溃):整段截到 0,前段不动。
    let dir = TempDir::new("scan-tail-only");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    drop(wal);
    let seg1 = fs::read(dir.segment(1)).unwrap();
    let next = encode_record(&Record::Commit(empty_commit(2, 2))).unwrap();
    fs::write(dir.segment(2), &next[..15]).unwrap();

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records, vec![Record::Commit(empty_commit(1, 1))]);
    assert_eq!(out.truncated_bytes, 15);
    assert_eq!(out.max_txn_id, 1);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), seg1);
    assert_eq!(segment_len(&dir, 2), 0);
}

#[test]
fn scan_empty_last_segment_normal_end() {
    // 剩余 0 → 正常结束(a):轮转已建空段但尚未写入,不算截尾、不改文件。
    let dir = TempDir::new("scan-empty-last");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();
    drop(wal);
    fs::write(dir.segment(2), b"").unwrap();
    let seg1 = fs::read(dir.segment(1)).unwrap();

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records, vec![Record::Commit(empty_commit(1, 1))]);
    assert_eq!(out.truncated_bytes, 0);
    assert_eq!(out.max_txn_id, 1);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), seg1);
    assert_eq!(segment_len(&dir, 2), 0);
}

#[test]
fn scan_torn_tail_across_segments_only_last_truncated() {
    let dir = TempDir::new("scan-tail-multiseg");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=3u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2]);
    let seg1 = fs::read(dir.segment(1)).unwrap();
    let seg2_base = fs::read(dir.segment(2)).unwrap();
    let big = CommitRecord { txn_id: 4, lsn: 4, pages: vec![(7, page_image(4))] };
    let next = encode_record(&Record::Commit(big)).unwrap();
    let mut file = seg2_base.clone();
    file.extend_from_slice(&next[..100]); // >=32、头部一致、不足整记录
    fs::write(dir.segment(2), &file).unwrap();

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(
        out.records,
        vec![
            Record::Commit(empty_commit(1, 1)),
            Record::Commit(empty_commit(2, 2)),
            Record::Commit(empty_commit(3, 3)),
        ]
    );
    assert_eq!(out.truncated_bytes, 100);
    assert_eq!(out.max_txn_id, 3);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), seg1, "non-last segment untouched");
    assert_eq!(fs::read(dir.segment(2)).unwrap(), seg2_base);
}

#[test]
fn scan_corrupt_version_full_and_short_prefix_unchanged() {
    // 坏 version:整记录在 → e 损坏;仅剩 36 字节(>=32、本会判截尾)→ c 先报损坏。
    for prefix in [None, Some(36usize)] {
        let dir = TempDir::new("scan-bad-version");
        let base = setup_single_commit(&dir);
        let mut next = encode_record(&Record::Commit(empty_commit(2, 2))).unwrap();
        put_u16(&mut next, 8, 3);
        let tail = match prefix {
            Some(n) => &next[..n],
            None => &next[..],
        };
        let mut file = base.clone();
        file.extend_from_slice(tail);
        fs::write(dir.segment(1), &file).unwrap();
        assert_scan_corrupted_unchanged(&dir, &[1]);
    }
}

#[test]
fn scan_corrupt_record_len_below_minimum_unchanged() {
    for bad in [0u32, 35] {
        let dir = TempDir::new("scan-len-min");
        let base = setup_single_commit(&dir);
        let mut next = encode_record(&Record::Commit(empty_commit(2, 2))).unwrap();
        put_u32(&mut next, 0, bad);
        let mut file = base.clone();
        file.extend_from_slice(&next);
        fs::write(dir.segment(1), &file).unwrap();
        assert_scan_corrupted_unchanged(&dir, &[1]);
    }
}

#[test]
fn scan_corrupt_len_payload_mismatch_resigned_unchanged() {
    // checksum 重签合法,但 record_len != 36+payload_len → c 报损坏,不得伪装截尾。
    let dir = TempDir::new("scan-len-mismatch");
    let base = setup_single_commit(&dir);
    let original = encode_record(&Record::Commit(empty_commit(2, 2))).unwrap();
    let payload_len = get_u32(&original, 28);
    for bad in [payload_len + 1, payload_len - 1, 0] {
        let mut next = original.clone();
        put_u32(&mut next, 28, bad);
        resign(&mut next);
        let mut file = base.clone();
        file.extend_from_slice(&next);
        fs::write(dir.segment(1), &file).unwrap();
        assert_scan_corrupted_unchanged(&dir, &[1]);
    }
}

#[test]
fn scan_corrupt_payload_structure_resigned_unchanged() {
    // Commit page_count 与 payload 长度不一致(头部关系一致、checksum 合法)→ e 损坏。
    let dir = TempDir::new("scan-payload-count");
    let base = setup_single_commit(&dir);
    let rec = CommitRecord { txn_id: 2, lsn: 2, pages: vec![(4, page_image(5))] };
    let mut next = encode_record(&Record::Commit(rec)).unwrap();
    put_u32(&mut next, 32, 2); // 声称 2 页,实际 1 页
    resign(&mut next);
    let mut file = base.clone();
    file.extend_from_slice(&next);
    fs::write(dir.segment(1), &file).unwrap();
    assert_scan_corrupted_unchanged(&dir, &[1]);

    // Checkpoint payload 长度错误(头部关系一致、checksum 合法)→ e 损坏。
    let dir2 = TempDir::new("scan-checkpoint-payload");
    let base2 = setup_single_commit(&dir2);
    let cp = CheckpointRecord { checkpoint_lsn: 1, meta: page_image(9) };
    let bytes = encode_record(&Record::Checkpoint(cp)).unwrap();
    let mut short = bytes[..bytes.len() - 1].to_vec();
    let new_len = short.len() as u32;
    put_u32(&mut short, 0, new_len);
    put_u32(&mut short, 28, new_len - 36);
    resign(&mut short);
    let mut file2 = base2.clone();
    file2.extend_from_slice(&short);
    fs::write(dir2.segment(1), &file2).unwrap();
    assert_scan_corrupted_unchanged(&dir2, &[1]);
}

#[test]
fn scan_corrupt_type_reserved_checkpoint_txn_resigned_unchanged() {
    for kind in ["type", "reserved", "cp-txn"] {
        let dir = TempDir::new("scan-header-fields");
        let base = setup_single_commit(&dir);
        let mut next = if kind == "cp-txn" {
            let cp = CheckpointRecord { checkpoint_lsn: 1, meta: page_image(9) };
            encode_record(&Record::Checkpoint(cp)).unwrap()
        } else {
            encode_record(&Record::Commit(empty_commit(2, 2))).unwrap()
        };
        match kind {
            "type" => next[10] = 3,
            "reserved" => next[11] = 1,
            "cp-txn" => put_u64(&mut next, 12, 5),
            _ => unreachable!(),
        }
        resign(&mut next);
        let mut file = base.clone();
        file.extend_from_slice(&next);
        fs::write(dir.segment(1), &file).unwrap();
        assert_scan_corrupted_unchanged(&dir, &[1]);
    }
}

#[test]
fn scan_earlier_corruption_blocks_last_segment_truncation() {
    // 前段完整记录损坏 + 最后一段残尾:必须先报损坏,且不得截断任何文件(f 不掩盖 e)。
    let dir = TempDir::new("scan-corrupt-before-tail");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=3u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    let mut seg1 = fs::read(dir.segment(1)).unwrap();
    seg1[rec_len as usize + 20] ^= 0x01; // 第二条记录 lsn 字节翻转 → checksum 失败
    fs::write(dir.segment(1), &seg1).unwrap();
    let seg2_base = fs::read(dir.segment(2)).unwrap();
    let next = encode_record(&Record::Commit(empty_commit(4, 4))).unwrap();
    let mut seg2 = seg2_base.clone();
    seg2.extend_from_slice(&next[..10]);
    fs::write(dir.segment(2), &seg2).unwrap();

    assert_scan_corrupted_unchanged(&dir, &[1, 2]);
}

#[test]
fn scan_non_last_segment_corrupt_header_unchanged() {
    let dir = TempDir::new("scan-nonlast-bad-magic");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=3u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    let mut seg1 = fs::read(dir.segment(1)).unwrap();
    put_u32(&mut seg1, 4, 0); // 第一段首记录坏 magic
    fs::write(dir.segment(1), &seg1).unwrap();
    assert_scan_corrupted_unchanged(&dir, &[1, 2]);
}

#[test]
fn scan_lsn_regression_across_segments_unchanged() {
    let rec_len = empty_commit_len();

    // Commit lsn 跨段回退。
    let dir = TempDir::new("scan-lsn-cross-decrease");
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 5)).unwrap();
    wal.append_commit(&empty_commit(2, 3)).unwrap();
    drop(wal);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2]);
    assert_scan_corrupted_unchanged(&dir, &[1, 2]);

    // Commit lsn 跨段相等(严格递增被违反)。
    let dir2 = TempDir::new("scan-lsn-cross-equal");
    let mut wal = WalV1::open(dir2.path(), rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 5)).unwrap();
    wal.append_commit(&empty_commit(2, 5)).unwrap();
    drop(wal);
    assert_scan_corrupted_unchanged(&dir2, &[1, 2]);

    // Checkpoint lsn 跨段回退。
    let dir3 = TempDir::new("scan-cp-cross-back");
    let mut wal = WalV1::open(dir3.path(), rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 5)).unwrap();
    wal.append_checkpoint(&CheckpointRecord { checkpoint_lsn: 3, meta: page_image(9) })
        .unwrap();
    drop(wal);
    assert_scan_corrupted_unchanged(&dir3, &[1, 2]);
}

#[test]
fn scan_checkpoint_equal_lsn_across_segments_allowed() {
    // 第4节 B:checkpoint_lsn = 最后提交 lsn,允许与前一 Commit 相等(跨段亦然)。
    let dir = TempDir::new("scan-cp-cross-equal");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 5)).unwrap();
    let cp = CheckpointRecord { checkpoint_lsn: 5, meta: page_image(9) };
    wal.append_checkpoint(&cp).unwrap();
    wal.append_commit(&empty_commit(2, 6)).unwrap();
    drop(wal);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(
        out.records,
        vec![
            Record::Commit(empty_commit(1, 5)),
            Record::Checkpoint(cp),
            Record::Commit(empty_commit(2, 6)),
        ]
    );
    assert_eq!(out.truncated_bytes, 0);
    assert_eq!(out.max_txn_id, 2);
}

#[test]
fn scan_commit_equal_to_checkpoint_lsn_rejected() {
    // Checkpoint 之后的 Commit 仍须严格递增:lsn 相等 → 损坏。
    let dir = TempDir::new("scan-commit-after-cp-equal");
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(1, 5)).unwrap();
    wal.append_checkpoint(&CheckpointRecord { checkpoint_lsn: 5, meta: page_image(9) })
        .unwrap();
    wal.append_commit(&empty_commit(2, 5)).unwrap();
    drop(wal);
    assert_scan_corrupted_unchanged(&dir, &[1]);
}

#[test]
fn scan_reclaimed_prefix_contiguous_ok() {
    // 回收前缀后 [2,3] 仍连续:scan 正常,记录从 lsn3 起。
    let dir = TempDir::new("scan-reclaimed");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=5u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    fs::remove_file(dir.segment(1)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![2, 3]);

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(
        out.records,
        vec![
            Record::Commit(empty_commit(3, 3)),
            Record::Commit(empty_commit(4, 4)),
            Record::Commit(empty_commit(5, 5)),
        ]
    );
    assert_eq!(out.truncated_bytes, 0);
    assert_eq!(out.max_txn_id, 5);
}

#[test]
fn scan_gap_after_reclaimed_prefix_rejected() {
    let dir = TempDir::new("scan-gap-reclaimed");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=7u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3, 4]);
    fs::remove_file(dir.segment(1)).unwrap();
    fs::remove_file(dir.segment(3)).unwrap(); // [2,4] 缺号
    assert_scan_corrupted(dir.path());
}

#[test]
fn scan_rejects_unexpected_entries() {
    let stray = TempDir::new("scan-stray");
    fs::create_dir_all(stray.wal_dir()).unwrap();
    fs::write(stray.wal_dir().join("notes.txt"), b"x").unwrap();
    assert_scan_corrupted(stray.path());

    let zero = TempDir::new("scan-seq-zero");
    fs::create_dir_all(zero.wal_dir()).unwrap();
    fs::write(zero.segment(0), b"").unwrap();
    assert_scan_corrupted(zero.path());
}

#[test]
fn scan_max_txn_id_tracks_commits_only() {
    // max_txn_id 取所有 Commit 的最大事务号;Checkpoint(txn_id=0)不参与;
    // 后提交的事务号可以更小(事务号分配序 ≠ 提交序)。
    let dir = TempDir::new("scan-max-txn");
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    wal.append_commit(&empty_commit(9, 1)).unwrap();
    wal.append_commit(&empty_commit(2, 2)).unwrap();
    wal.append_checkpoint(&CheckpointRecord { checkpoint_lsn: 2, meta: page_image(9) })
        .unwrap();
    wal.append_commit(&empty_commit(4, 3)).unwrap();
    drop(wal);

    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records.len(), 4);
    assert_eq!(out.max_txn_id, 9);
    assert_eq!(out.truncated_bytes, 0);
}

// ---------------------------------------------------------------------------
// failpoints:两个 WAL 边界的独立子进程崩溃(R04;--features failpoints)
// ---------------------------------------------------------------------------

#[cfg(feature = "failpoints")]
const CRASH_SEGMENT_BYTES: u64 = 1024 * 1024;

#[cfg(feature = "failpoints")]
fn crash_baseline() -> CommitRecord {
    CommitRecord { txn_id: 1, lsn: 1, pages: vec![(1, page_image(1))] }
}

#[cfg(feature = "failpoints")]
fn crash_inflight() -> CommitRecord {
    CommitRecord { txn_id: 2, lsn: 2, pages: vec![(5, page_image(7)), (6, page_image(8))] }
}

#[cfg(feature = "failpoints")]
fn spawn_crash_child(dir: &Path, failpoint: &str, test_name: &str) -> std::process::Output {
    std::process::Command::new(std::env::current_exe().expect("path to the test binary"))
        .arg("--exact")
        .arg(test_name)
        .arg("--nocapture")
        .env("GEEKDB_FAILPOINT", failpoint)
        .env("GEEKDB_V1_WAL_CRASH_DIR", dir)
        .output()
        .expect("spawn WAL crash child process")
}

#[cfg(feature = "failpoints")]
fn expect_crashed_at(output: &std::process::Output, failpoint: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "expected crash at {failpoint}, got success; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("GEEKDB_FAILPOINT:{failpoint}")),
        "expected stderr to report GEEKDB_FAILPOINT:{failpoint}, got:\n{stderr}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        // failpoints::crash 用 std::process::abort() 模拟进程被杀:SIGABRT(信号 6)。
        assert_eq!(
            output.status.signal(),
            Some(6),
            "expected SIGABRT at {failpoint}, got {:?}; stderr:\n{stderr}",
            output.status
        );
    }
}

/// 崩溃子进程:仅在被父用例 spawn(带 GEEKDB_V1_WAL_CRASH_DIR)时执行。
/// 在父进程已写好的基线之上追加一条在途 Commit,于真实 failpoint 触发 abort。
#[cfg(feature = "failpoints")]
#[test]
fn crash_child_append_commit() {
    let Some(dir) = std::env::var_os("GEEKDB_V1_WAL_CRASH_DIR") else {
        // 常规测试运行里这只是个空用例;只有被父用例 spawn 时才执行。
        return;
    };
    let mut wal = WalV1::open(Path::new(&dir), CRASH_SEGMENT_BYTES).unwrap();
    let _ = wal.append_commit(&crash_inflight());
    panic!("failpoint child survived append_commit; injection point did not fire");
}

#[cfg(feature = "failpoints")]
#[test]
fn v1_wal_mid_write_crash_scan_truncates_tail() {
    let dir = TempDir::new("crash-mid-write");
    let mut wal = WalV1::open(dir.path(), CRASH_SEGMENT_BYTES).unwrap();
    wal.append_commit(&crash_baseline()).unwrap();
    drop(wal);
    let baseline_bytes = encode_record(&Record::Commit(crash_baseline())).unwrap();
    let inflight_bytes = encode_record(&Record::Commit(crash_inflight())).unwrap();
    let half = inflight_bytes.len() / 2;
    assert!(
        half >= WAL_HEADER_LEN,
        "in-flight record half must reach the header-consistent truncation branch"
    );

    let child = spawn_crash_child(dir.path(), "v1_wal_mid_write", "crash_child_append_commit");
    expect_crashed_at(&child, "v1_wal_mid_write");

    // 崩溃现场:基线 + 半个在途记录(头部一致的合法前缀)。
    let raw = fs::read(dir.segment(1)).unwrap();
    assert_eq!(raw.len(), baseline_bytes.len() + half);
    assert_eq!(&raw[..baseline_bytes.len()], &baseline_bytes[..]);
    assert_eq!(&raw[baseline_bytes.len()..], &inflight_bytes[..half]);

    // 重启后 scan:在途事务不可见,截尾到最后完整记录边界。
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records, vec![Record::Commit(crash_baseline())]);
    assert_eq!(out.truncated_bytes, half as u64);
    assert_eq!(out.max_txn_id, 1);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), baseline_bytes);

    // 截断后必须仍可写、可再次恢复。
    let mut wal = WalV1::open(dir.path(), CRASH_SEGMENT_BYTES).unwrap();
    let continued = CommitRecord { txn_id: 3, lsn: 2, pages: vec![(2, page_image(3))] };
    wal.append_commit(&continued).unwrap();
    drop(wal);
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(
        out.records,
        vec![Record::Commit(crash_baseline()), Record::Commit(continued)]
    );
    assert_eq!(out.truncated_bytes, 0);
    assert_eq!(out.max_txn_id, 3);
}

#[cfg(feature = "failpoints")]
#[test]
fn v1_wal_after_sync_crash_scan_sees_complete_record() {
    let dir = TempDir::new("crash-after-sync");
    let mut wal = WalV1::open(dir.path(), CRASH_SEGMENT_BYTES).unwrap();
    wal.append_commit(&crash_baseline()).unwrap();
    drop(wal);
    let baseline_bytes = encode_record(&Record::Commit(crash_baseline())).unwrap();
    let inflight_bytes = encode_record(&Record::Commit(crash_inflight())).unwrap();

    let child = spawn_crash_child(dir.path(), "v1_wal_after_sync", "crash_child_append_commit");
    expect_crashed_at(&child, "v1_wal_after_sync");

    // 崩溃现场:记录已完整 sync_all 落盘(发布/返回前被杀)。
    let raw = fs::read(dir.segment(1)).unwrap();
    assert_eq!(raw.len(), baseline_bytes.len() + inflight_bytes.len());
    assert_eq!(&raw[..baseline_bytes.len()], &baseline_bytes[..]);
    assert_eq!(&raw[baseline_bytes.len()..], &inflight_bytes[..]);

    // 重启后 scan:按契约「同步完成后、返回前崩溃 → 事务存在」,完整记录、无截尾。
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(
        out.records,
        vec![Record::Commit(crash_baseline()), Record::Commit(crash_inflight())]
    );
    assert_eq!(out.truncated_bytes, 0);
    assert_eq!(out.max_txn_id, 2);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), raw, "scan must not rewrite a complete log");

    // 之后必须仍可写、可再次恢复。
    let mut wal = WalV1::open(dir.path(), CRASH_SEGMENT_BYTES).unwrap();
    let continued = CommitRecord { txn_id: 3, lsn: 3, pages: vec![(2, page_image(3))] };
    wal.append_commit(&continued).unwrap();
    drop(wal);
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records.len(), 3);
    assert_eq!(out.truncated_bytes, 0);
    assert_eq!(out.max_txn_id, 3);
}
// ---------------------------------------------------------------------------
// delete_segments_below:回收判定(wal-checkpoint.md 第 3 节)
// 仅删全记录 ≤ checkpoint_lsn 且非当前段;含边界 checkpoint 记录的段保留;
// 升序逐个 unlink、中途崩溃可重入;损坏不删该段。预期由契约 + R03 推导。
// ---------------------------------------------------------------------------

fn checkpoint_at(lsn: u64) -> CheckpointRecord {
    CheckpointRecord { checkpoint_lsn: lsn, meta: page_image(9) }
}

fn checkpoint_len() -> u64 {
    encode_record(&Record::Checkpoint(checkpoint_at(1))).unwrap().len() as u64
}

#[test]
fn delete_removes_covered_non_current_segments() {
    let dir = TempDir::new("delete-covered");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=6u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);
    let seg3 = fs::read(dir.segment(3)).unwrap();

    // 边界 4:段1(lsn1,2)、段2(lsn3,4) 全覆盖且非当前 → 删;段3 当前保留。
    wal.delete_segments_below(4).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![3]);
    assert_eq!(fs::read(dir.segment(3)).unwrap(), seg3);
    assert_eq!(wal.total_bytes(), 2 * rec_len);
}

#[test]
fn delete_keeps_current_segment_even_when_covered() {
    let dir = TempDir::new("delete-current");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 1024 * 1024).unwrap();
    for lsn in 1..=3u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1]);
    let seg1 = fs::read(dir.segment(1)).unwrap();

    // 全部记录 ≤ 3,但段1 是当前段 → 永不回收。
    wal.delete_segments_below(3).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1]);
    assert_eq!(fs::read(dir.segment(1)).unwrap(), seg1);
    assert_eq!(wal.total_bytes(), 3 * rec_len);
}

#[test]
fn delete_keeps_non_current_boundary_checkpoint_segment() {
    let dir = TempDir::new("delete-boundary-cp");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();        // 段1
    wal.append_checkpoint(&checkpoint_at(1)).unwrap();      // 段2(边界 checkpoint)
    wal.append_commit(&empty_commit(2, 2)).unwrap();        // 段3(当前)
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);
    let seg2 = fs::read(dir.segment(2)).unwrap();
    let seg3 = fs::read(dir.segment(3)).unwrap();

    // 边界 1:段1 覆盖无 checkpoint → 删;段2 含 lsn==1 的 checkpoint → 保留
    // (即便非当前且全覆盖);段3 当前保留。
    wal.delete_segments_below(1).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![2, 3]);
    assert_eq!(fs::read(dir.segment(2)).unwrap(), seg2);
    assert_eq!(fs::read(dir.segment(3)).unwrap(), seg3);
    assert_eq!(wal.total_bytes(), checkpoint_len() + rec_len);
}

#[test]
fn delete_reclaims_older_checkpoint_segment() {
    let dir = TempDir::new("delete-old-cp");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    wal.append_commit(&empty_commit(1, 1)).unwrap();        // 段1
    wal.append_checkpoint(&checkpoint_at(1)).unwrap();      // 段2(旧 checkpoint)
    wal.append_commit(&empty_commit(2, 2)).unwrap();        // 段3
    wal.append_checkpoint(&checkpoint_at(2)).unwrap();      // 段4(边界 checkpoint)
    wal.append_commit(&empty_commit(3, 3)).unwrap();        // 段5(当前)
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3, 4, 5]);

    // 边界 2:段1/2/3 全覆盖且不含 lsn==2 的 checkpoint → 删(旧 checkpoint 段2
    // 必须回收,否则 R03「旧段已回收」不成立);段4 含边界 checkpoint 保留;段5 当前。
    wal.delete_segments_below(2).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![4, 5]);
    assert_eq!(wal.total_bytes(), checkpoint_len() + rec_len);
}

#[test]
fn delete_keeps_non_current_segment_with_record_above_boundary() {
    let dir = TempDir::new("delete-above");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=6u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);
    let seg2 = fs::read(dir.segment(2)).unwrap();

    // 边界 3:段1(lsn1,2) 覆盖 → 删;段2(lsn3,4) 含 4>3 非覆盖 → 保留(非当前);
    // 段3 当前保留。
    wal.delete_segments_below(3).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![2, 3]);
    assert_eq!(fs::read(dir.segment(2)).unwrap(), seg2);
    assert_eq!(wal.total_bytes(), 4 * rec_len);
}

#[test]
fn delete_reentrant_after_simulated_mid_delete_crash() {
    let dir = TempDir::new("delete-reentrant");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    for lsn in 1..=5u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    drop(wal);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3, 4, 5]);

    // 模拟 D 中途崩溃:升序已删段1、段2,剩余连续后缀 [3,4,5]。
    fs::remove_file(dir.segment(1)).unwrap();
    fs::remove_file(dir.segment(2)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![3, 4, 5]);

    // 重入:重新 open(重算 total_bytes)后继续删除剩余覆盖段。
    let mut reopened = WalV1::open(dir.path(), rec_len).unwrap();
    assert_eq!(reopened.total_bytes(), 3 * rec_len);
    reopened.delete_segments_below(5).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![5]);
    assert_eq!(reopened.total_bytes(), rec_len);

    // 再次重入幂等:已无覆盖非当前段,不再删除。
    reopened.delete_segments_below(5).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![5]);
    assert_eq!(reopened.total_bytes(), rec_len);
}

#[test]
fn delete_corrupt_first_segment_rejected_unchanged() {
    let dir = TempDir::new("delete-corrupt-first");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    for lsn in 1..=3u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    let mut seg1 = fs::read(dir.segment(1)).unwrap();
    seg1[20] ^= 0x01; // lsn 字节翻转 → checksum 失败
    fs::write(dir.segment(1), &seg1).unwrap();
    let before: Vec<Vec<u8>> = (1..=3).map(|s| fs::read(dir.segment(s)).unwrap()).collect();

    match wal.delete_segments_below(3) {
        Err(DbError::WalCorrupted(_)) => {}
        other => panic!("expected WalCorrupted, got {other:?}"),
    }
    // 首段即损坏:升序处理第一段就报错,任何段都未删除。
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2, 3]);
    let after: Vec<Vec<u8>> = (1..=3).map(|s| fs::read(dir.segment(s)).unwrap()).collect();
    assert_eq!(after, before);
}

#[test]
fn delete_corrupt_later_segment_stops_ascending_unchanged() {
    let dir = TempDir::new("delete-corrupt-later");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), rec_len).unwrap();
    for lsn in 1..=3u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    let mut seg2 = fs::read(dir.segment(2)).unwrap();
    seg2[20] ^= 0x01;
    fs::write(dir.segment(2), &seg2).unwrap();
    let seg2_before = fs::read(dir.segment(2)).unwrap();
    let seg3_before = fs::read(dir.segment(3)).unwrap();

    match wal.delete_segments_below(3) {
        Err(DbError::WalCorrupted(_)) => {}
        other => panic!("expected WalCorrupted, got {other:?}"),
    }
    // 段1 覆盖先被删;段2 损坏报 WalCorrupted 且不删;段3 当前未触及。
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![2, 3]);
    assert_eq!(fs::read(dir.segment(2)).unwrap(), seg2_before);
    assert_eq!(fs::read(dir.segment(3)).unwrap(), seg3_before);
}

#[test]
fn delete_non_current_partial_tail_rejected() {
    let dir = TempDir::new("delete-nonlast-tail");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=3u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2]);
    let mut seg1 = fs::read(dir.segment(1)).unwrap();
    seg1.extend_from_slice(&[0u8; 10]); // 非当前段残尾 → 损坏(仅当前段可截尾)
    fs::write(dir.segment(1), &seg1).unwrap();
    let before = fs::read(dir.segment(1)).unwrap();

    match wal.delete_segments_below(3) {
        Err(DbError::WalCorrupted(_)) => {}
        other => panic!("expected WalCorrupted, got {other:?}"),
    }
    assert_eq!(fs::read(dir.segment(1)).unwrap(), before);
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1, 2]);
}

#[test]
fn delete_then_open_scan_and_append_continue() {
    let dir = TempDir::new("delete-reopen");
    let rec_len = empty_commit_len();
    let mut wal = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    for lsn in 1..=6u64 {
        wal.append_commit(&empty_commit(lsn, lsn)).unwrap();
    }
    wal.delete_segments_below(4).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![3]);
    drop(wal);

    // 回收前缀后 [3] 连续:open/scan 正常,记录从 lsn5 起。
    let mut reopened = WalV1::open(dir.path(), 2 * rec_len).unwrap();
    assert_eq!(reopened.total_bytes(), 2 * rec_len);
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(
        out.records,
        vec![Record::Commit(empty_commit(5, 5)), Record::Commit(empty_commit(6, 6))]
    );
    assert_eq!(out.max_txn_id, 6);

    // 当前段已满,续写轮转新段,序号连续。
    reopened.append_commit(&empty_commit(7, 7)).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![3, 4]);
    let out = WalV1::scan(dir.path()).unwrap();
    assert_eq!(out.records.len(), 3);
    assert_eq!(out.max_txn_id, 7);
}

#[test]
fn delete_empty_wal_is_noop() {
    let dir = TempDir::new("delete-empty");
    let mut wal = WalV1::open(dir.path(), 4096).unwrap();
    wal.delete_segments_below(0).unwrap();
    assert_eq!(segment_seqs(&dir.wal_dir()), vec![1]);
    assert_eq!(wal.total_bytes(), 0);
    assert_eq!(segment_len(&dir, 1), 0);
}

// ---------------------------------------------------------------------------
// 与页管理集成:真实 pager + buffer_pool 驱动第 2 节提交序列。
// 大基线单行更新的新增 WAL 只含本事务脏页且 <1MiB(禁全库快照,R03);
// 按 scan 结果把页后像重放到数据文件对应偏移,重复重放验证幂等。
// ---------------------------------------------------------------------------

use geekdb::v1::btree::{insert, search};
use geekdb::v1::buffer_pool::BufferPool;
use geekdb::v1::keycode::encode_key;
use geekdb::v1::pager::{page_checksum, Meta, Pager};
use geekdb::v1::stats::ExecStats;
use geekdb::v1::undo::UndoLog;
use geekdb::Value;

/// 第 2 节提交协议(顺序冻结):
/// 1. lsn = next_lsn;后像 = 本事务脏页,page_lsn=lsn 并重算校验和;
/// 2. append_commit(write+flush+sync);
/// 3. 逐脏页 release_owner(commit_lsn);pager.set_durable_pages;
/// 4. 清事务。返回提交 lsn。
fn commit_dirty_pages(
    pool: &mut BufferPool,
    wal: &mut WalV1,
    undo: &mut UndoLog,
    owner: u64,
) -> u64 {
    let lsn = wal.next_lsn();
    let ids = pool.dirty_of(owner);
    let mut pages = Vec::with_capacity(ids.len());
    for id in &ids {
        pool.fetch(*id).unwrap();
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(pool.read(*id).unwrap());
        pool.unpin(*id);
        image[4..12].copy_from_slice(&lsn.to_le_bytes());
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        pages.push((*id, Box::new(image)));
    }
    wal.append_commit(&CommitRecord { txn_id: owner, lsn, pages }).unwrap();
    for id in &ids {
        pool.release_owner(*id, lsn).unwrap();
    }
    let durable = pool.pager().page_count();
    pool.pager().set_durable_pages(durable);
    undo.commit_clear();
    lsn
}

fn baseline_value(i: u64) -> Vec<u8> {
    vec![(i % 251) as u8; 1400]
}

fn updated_value(i: u64) -> Vec<u8> {
    vec![((i % 251) as u8) ^ 0xFF; 1400]
}

/// 检查点四阶段(第 4 节)由测试侧驱动:A 刷脏页 → B 发布 → C 落 meta → D 回收。
fn drive_checkpoint(pool: &mut BufferPool, wal: &mut WalV1, checkpoint_lsn: u64) {
    pool.flush_committed().unwrap(); // A
    pool.fetch(0).unwrap();
    let mut meta_image = [0u8; PAGE_SIZE];
    meta_image.copy_from_slice(pool.read(0).unwrap());
    pool.unpin(0);
    let ck = page_checksum(&meta_image);
    meta_image[12..16].copy_from_slice(&ck.to_le_bytes());
    let mut meta = Meta::decode(&meta_image).unwrap();
    meta.last_checkpoint_lsn = checkpoint_lsn;
    let mut cp_meta = [0u8; PAGE_SIZE];
    meta.encode(&mut cp_meta);
    cp_meta[4..12].copy_from_slice(&checkpoint_lsn.to_le_bytes());
    let ck = page_checksum(&cp_meta);
    cp_meta[12..16].copy_from_slice(&ck.to_le_bytes());
    wal.append_checkpoint(&CheckpointRecord { checkpoint_lsn, meta: Box::new(cp_meta) })
        .unwrap(); // B
    pool.pager().write_meta(&meta).unwrap(); // C
    pool.pager().sync().unwrap();
    wal.delete_segments_below(checkpoint_lsn).unwrap(); // D
}

#[test]
fn pager_pool_incremental_commit_and_idempotent_replay() {
    let dir = TempDir::new("integration");
    let data_path = dir.path().join("data.gdb");
    let pager = Pager::create(&data_path).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    // 小段以便基线 WAL 跨多段,回收可观察。
    let mut wal = WalV1::open(dir.path(), 256 * 1024).unwrap();
    let mut undo = UndoLog::new();
    let mut stats = ExecStats::default();
    let mut root: u32 = 0;
    let mut txn_id = 0u64;

    // 大基线:3000 行 × 1400 字节内联载荷(≈4.2 MiB 用户数据,远超 1 MiB),
    // 分批提交(每批走第 2 节协议),no-steal 下避免池被未提交页占满。
    const ROWS: u64 = 3000;
    const BATCH: u64 = 64;
    let mut start = 0u64;
    while start < ROWS {
        let end = (start + BATCH).min(ROWS);
        txn_id += 1;
        undo.begin_statement(&pool);
        for i in start..end {
            let key = encode_key(&[Value::BigInt(i as i64)]);
            insert(&mut pool, &mut root, &key, &baseline_value(i), txn_id, &mut undo, &mut stats)
                .unwrap();
        }
        commit_dirty_pages(&mut pool, &mut wal, &mut undo, txn_id);
        pool.flush_committed().unwrap();
        start = end;
    }
    assert!(root != 0);
    let baseline_pages = pool.pager().page_count();
    assert!(baseline_pages > 256, "baseline must span far more than one page");
    let data_len = fs::metadata(&data_path).unwrap().len();
    assert!(data_len > 1024 * 1024, "baseline data file must exceed 1 MiB");

    // 基线后显式检查点 + 回收:旧段(全记录 ≤ checkpoint_lsn)删除,当前段保留。
    let baseline_checkpoint_lsn = wal.next_lsn() - 1;
    let wal_bytes_before = wal.total_bytes();
    let segments_before = segment_seqs(&dir.wal_dir());
    assert!(segments_before.len() > 1, "baseline WAL must span multiple segments");
    drive_checkpoint(&mut pool, &mut wal, baseline_checkpoint_lsn);
    let segments_after = segment_seqs(&dir.wal_dir());
    assert_eq!(segments_after.len(), 1, "covered non-current segments reclaimed");
    assert!(segments_after[0] >= *segments_before.last().unwrap());
    assert!(wal.total_bytes() < wal_bytes_before);
    // 剩余段号连续、当前段可继续追加。
    assert!(segments_after.windows(2).all(|p| p[1] == p[0] + 1));

    // 单行更新(中间一行,等长内联值 → 不分裂、不分配),走同一提交协议,
    // 但不刷盘:更新只存在于 WAL 与池内存,数据文件仍是旧值。
    let target = ROWS / 2;
    let key = encode_key(&[Value::BigInt(target as i64)]);
    txn_id += 1;
    undo.begin_statement(&pool);
    insert(&mut pool, &mut root, &key, &updated_value(target), txn_id, &mut undo, &mut stats)
        .unwrap();
    let dirty = pool.dirty_of(txn_id);
    assert_eq!(dirty.len(), 1, "single-row upsert dirties exactly one leaf page");
    let update_lsn = commit_dirty_pages(&mut pool, &mut wal, &mut undo, txn_id);
    assert!(update_lsn > baseline_checkpoint_lsn);

    // 按 scan 结果取新增 Commit,独立断言增量口径(R03)。
    let outcome = WalV1::scan(dir.path()).unwrap();
    let update_rec = outcome
        .records
        .iter()
        .rev()
        .find_map(|r| match r {
            Record::Commit(c) if c.lsn == update_lsn => Some(c),
            _ => None,
        })
        .expect("update commit must be present in scan outcome");
    let mut rec_ids: Vec<u32> = update_rec.pages.iter().map(|(id, _)| *id).collect();
    rec_ids.sort_unstable();
    let mut dirty_sorted = dirty.clone();
    dirty_sorted.sort_unstable();
    assert_eq!(rec_ids, dirty_sorted, "record contains exactly this txn's dirty pages");
    assert_eq!(update_rec.pages.len(), dirty.len());
    assert!(
        (update_rec.pages.len() as u64) < baseline_pages / 10,
        "page_count must be far smaller than baseline total pages"
    );
    let rec_bytes = encode_record(&Record::Commit(update_rec.clone())).unwrap();
    assert!(rec_bytes.len() < 1024 * 1024, "new WAL record must be < 1 MiB");
    assert!(
        (rec_bytes.len() as u64) < data_len,
        "a full-database snapshot would exceed the record budget"
    );
    for (_, image) in &update_rec.pages {
        let plsn = u64::from_le_bytes(image[4..12].try_into().unwrap());
        assert_eq!(plsn, update_lsn, "post-image page_lsn must equal record lsn");
        let stored = u32::from_le_bytes(image[12..16].try_into().unwrap());
        assert_eq!(stored, page_checksum(&image[..]), "post-image checksum must be valid");
    }

    // 重放前:数据文件仍是旧值(更新未刷盘)。
    let disk_before = fs::read(&data_path).unwrap();
    {
        let p = Pager::open(&data_path).unwrap();
        let mut verify = BufferPool::new(p, 256).unwrap();
        let mut st = ExecStats::default();
        assert_eq!(
            search(&mut verify, root, &key, &mut st).unwrap(),
            Some(baseline_value(target)),
            "before replay the data file must still hold the old row"
        );
    }

    // 按 scan 结果把页后像重放到数据文件对应偏移(page_id * 4096),再 sync。
    {
        let mut rp = Pager::open(&data_path).unwrap();
        for (id, image) in &update_rec.pages {
            rp.write_page(*id, image).unwrap();
        }
        rp.sync().unwrap();
    }
    let disk_after = fs::read(&data_path).unwrap();
    assert_ne!(disk_before, disk_after, "replay must change the data file");
    {
        let p = Pager::open(&data_path).unwrap();
        let mut verify = BufferPool::new(p, 256).unwrap();
        let mut st = ExecStats::default();
        assert_eq!(
            search(&mut verify, root, &key, &mut st).unwrap(),
            Some(updated_value(target)),
            "after replay the updated row must be visible"
        );
    }

    // 重复重放:整页后像按偏移覆盖写,结果字节级幂等。
    {
        let mut rp = Pager::open(&data_path).unwrap();
        for (id, image) in &update_rec.pages {
            rp.write_page(*id, image).unwrap();
        }
        rp.sync().unwrap();
    }
    let disk_after2 = fs::read(&data_path).unwrap();
    assert_eq!(disk_after, disk_after2, "repeated replay must be idempotent");

    // 重放后库可继续:再次检查点 + 回收,重开仍见已提交更新。
    let cp2 = wal.next_lsn() - 1;
    drive_checkpoint(&mut pool, &mut wal, cp2);
    drop(pool);
    drop(wal);
    let reopened = Pager::open(&data_path).unwrap();
    let mut verify = BufferPool::new(reopened, 256).unwrap();
    let mut st = ExecStats::default();
    assert_eq!(
        search(&mut verify, root, &key, &mut st).unwrap(),
        Some(updated_value(target)),
        "committed update must survive checkpoint + reopen"
    );
    let out = WalV1::scan(dir.path()).unwrap();
    assert!(out.records.iter().any(|r| matches!(r, Record::Checkpoint(c) if c.checkpoint_lsn == cp2)));
}
