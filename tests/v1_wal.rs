use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::v1::pager::PAGE_SIZE;
use geekdb::v1::wal_v1::{
    decode_record, encode_record, record_checksum, CheckpointRecord, CommitRecord, Record, WalV1,
    MIN_RECORD_LEN, RECORD_CHECKPOINT, RECORD_COMMIT, WAL_HEADER_LEN, WAL_MAGIC, WAL_VERSION,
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
    assert_eq!(reopened.next_lsn(), 1);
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