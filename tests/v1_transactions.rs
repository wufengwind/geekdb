use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use geekdb::v1::{Config, Database, OutcomeKind};
use geekdb::DbError;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> TempDir {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock before epoch")
            .as_nanos();
        let mut path = std::env::temp_dir();
        path.push(format!(
            "geekdb_v1_txn_{}_{}_{}",
            label,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&path).expect("create temp dir");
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

fn short_lock_config(millis: u64) -> Config {
    Config { lock_timeout: Duration::from_millis(millis), ..Config::default() }
}

#[test]
fn open_holds_single_process_lock() {
    let dir = TempDir::new("process_lock");

    let db = Database::open(dir.path()).expect("first open");
    match Database::open(dir.path()) {
        Err(err) => assert_eq!(err, DbError::DatabaseBusy),
        Ok(_) => panic!("expected DatabaseBusy for a second concurrent open"),
    }

    drop(db);
    Database::open(dir.path()).expect("reopen after the first handle dropped");
}

#[test]
fn open_rejects_legacy_without_touching_source() {
    let dir = TempDir::new("legacy");
    let legacy = dir.path().join("geekdb.wal");
    fs::write(&legacy, b"legacy v0.1 wal bytes").expect("write legacy marker");

    let before = fs::read(&legacy).expect("read legacy marker");
    match Database::open(dir.path()) {
        Err(DbError::LegacyFormat(_)) => {}
        Err(err) => panic!("expected LegacyFormat, got {err:?}"),
        Ok(_) => panic!("expected LegacyFormat"),
    }

    assert_eq!(fs::read(&legacy).expect("read legacy marker after open"), before);
    assert!(
        !dir.path().join("data.gdb").exists(),
        "opening a legacy corpus must not create a v1 data file"
    );
    assert!(
        !dir.path().join("wal").exists(),
        "opening a legacy corpus must not create a v1 WAL directory"
    );
}

#[test]
fn session_allows_one_transaction_at_a_time() {
    let dir = TempDir::new("single_txn");
    let db = Database::open(dir.path()).expect("open");
    let mut session = db.session().expect("session");

    assert!(!session.in_transaction());
    session.begin().expect("begin write");
    assert!(session.in_transaction());
    assert_eq!(
        session.begin().unwrap_err(),
        DbError::TransactionAlreadyActive,
        "write BEGIN inside a transaction"
    );
    assert_eq!(
        session.begin_read().unwrap_err(),
        DbError::TransactionAlreadyActive,
        "read BEGIN inside a transaction"
    );

    session.commit().expect("commit write");
    assert!(!session.in_transaction());
    assert_eq!(session.commit().unwrap_err(), DbError::NoActiveTransaction);
    assert_eq!(session.rollback().unwrap_err(), DbError::NoActiveTransaction);

    session.begin_read().expect("begin read");
    assert!(session.in_transaction());
    assert_eq!(session.begin().unwrap_err(), DbError::TransactionAlreadyActive);
    session.rollback().expect("rollback read");
    assert!(!session.in_transaction());
}

#[test]
fn writer_is_exclusive_and_wait_is_bounded() {
    let dir = TempDir::new("bounded_wait");
    let db = Database::open_with_config(dir.path(), short_lock_config(200)).expect("open");

    let mut writer = db.session().expect("writer session");
    writer.begin().expect("writer holds exclusive latch");

    let mut blocked = db.session().expect("blocked session");
    let started = Instant::now();
    assert_eq!(blocked.begin().unwrap_err(), DbError::LockTimeout);
    assert_eq!(blocked.begin_read().unwrap_err(), DbError::LockTimeout);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "bounded wait must return promptly, took {:?}",
        started.elapsed()
    );

    writer.rollback().expect("release writer");

    let mut first = db.session().expect("first reader");
    first.begin_read().expect("first shared latch");
    let mut second = db.session().expect("second reader");
    second.begin_read().expect("readers share the shared latch");

    let mut waiting_writer = db.session().expect("writer waiting behind readers");
    assert_eq!(
        waiting_writer.begin().unwrap_err(),
        DbError::LockTimeout,
        "writer cannot acquire the exclusive latch while readers hold it"
    );

    second.commit().expect("second reader done");
    first.commit().expect("first reader done");
}

#[test]
fn dropping_a_write_session_releases_the_latch() {
    let dir = TempDir::new("drop_write");
    let db = Database::open_with_config(dir.path(), short_lock_config(300)).expect("open");

    let mut session = db.session().expect("session");
    session.begin().expect("begin write");
    drop(session);

    let mut next = db.session().expect("next session");
    next.begin().expect("dropping the session must roll back and release the latch");
    next.commit().expect("commit");
}

#[test]
fn eight_session_writers_are_serial() {
    let dir = TempDir::new("eight_writers");
    let db = Arc::new(Database::open_with_config(dir.path(), short_lock_config(5000)).expect("open"));

    let active = Arc::new(AtomicUsize::new(0));
    let overlapped = Arc::new(AtomicBool::new(false));

    let mut handles = Vec::new();
    for _ in 0..8 {
        let db = Arc::clone(&db);
        let active = Arc::clone(&active);
        let overlapped = Arc::clone(&overlapped);
        handles.push(thread::spawn(move || {
            let mut session = db.session().expect("session");
            session.begin().expect("begin write");
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            if now > 1 {
                overlapped.store(true, Ordering::SeqCst);
            }
            thread::sleep(Duration::from_millis(20));
            active.fetch_sub(1, Ordering::SeqCst);
            session.commit().expect("commit write");
        }));
    }

    for handle in handles {
        handle.join().expect("writer thread panicked");
    }

    assert!(
        !overlapped.load(Ordering::SeqCst),
        "two sessions held the exclusive write latch concurrently"
    );
}

#[test]
fn eight_session_readers_share_the_latch() {
    let dir = TempDir::new("eight_readers");
    let db = Arc::new(Database::open_with_config(dir.path(), short_lock_config(5000)).expect("open"));
    let barrier = Arc::new(Barrier::new(8));

    let mut handles = Vec::new();
    for _ in 0..8 {
        let db = Arc::clone(&db);
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let mut session = db.session().expect("session");
            session.begin_read().expect("begin read");
            barrier.wait();
            thread::sleep(Duration::from_millis(20));
            session.commit().expect("commit read");
        }));
    }

    for handle in handles {
        handle.join().expect("reader thread panicked");
    }
}

#[test]
fn explicit_checkpoint_is_idempotent_and_exposed() {
    let dir = TempDir::new("explicit_checkpoint");
    let db = Database::open(dir.path()).expect("open");

    // No commits yet: the checkpointer is a no-op but still succeeds.
    db.checkpoint().expect("checkpoint on an empty database");

    let mut session = db.session().expect("session");
    session.begin().expect("begin");
    session.commit().expect("commit");

    db.checkpoint().expect("checkpoint after a commit");
    assert_eq!(
        session.execute("CHECKPOINT").expect("CHECKPOINT via session").kind,
        OutcomeKind::Checkpoint
    );
}

#[test]
fn transaction_control_statements_run_through_execute() {
    let dir = TempDir::new("execute_txn_control");
    let db = Database::open(dir.path()).expect("open");
    let mut session = db.session().expect("session");

    assert_eq!(
        session.execute("BEGIN").expect("BEGIN").kind,
        OutcomeKind::Begin
    );
    assert!(session.in_transaction());
    assert_eq!(
        session.execute("ROLLBACK").expect("ROLLBACK").kind,
        OutcomeKind::Rollback
    );
    assert!(!session.in_transaction());

    assert_eq!(
        session.execute("BEGIN READ").expect("BEGIN READ").kind,
        OutcomeKind::BeginRead
    );
    assert_eq!(
        session.execute("COMMIT").expect("COMMIT").kind,
        OutcomeKind::Commit
    );
    assert!(!session.in_transaction());
}

#[test]
fn writer_waiting_has_priority_over_new_readers() {
    let dir = TempDir::new("writer_priority");
    let db = Arc::new(Database::open_with_config(dir.path(), short_lock_config(5000)).expect("open"));

    let (writer_started_tx, writer_started_rx) = mpsc::channel();
    let (writer_acquired_tx, writer_acquired_rx) = mpsc::channel();
    let (writer_done_tx, writer_done_rx) = mpsc::channel();
    let (reader_started_tx, reader_started_rx) = mpsc::channel();
    let (reader_acquired_tx, reader_acquired_rx) = mpsc::channel();

    // A reader takes the shared latch first.
    let mut r1 = db.session().expect("original reader");
    r1.begin_read().expect("original reader acquires shared latch");

    // A writer arrives and starts waiting behind the reader.
    let writer_db = Arc::clone(&db);
    let writer = thread::spawn(move || {
        let mut session = writer_db.session().expect("writer session");
        writer_started_tx.send(()).expect("signal writer started");
        session.begin().expect("writer acquires exclusive latch");
        writer_acquired_tx.send(()).expect("signal writer acquired");
        thread::sleep(Duration::from_millis(40));
        session.commit().expect("writer commits");
        writer_done_tx.send(()).expect("signal writer done");
    });

    writer_started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("writer started");
    // Give the writer time to reach the waiting queue before the new reader.
    thread::sleep(Duration::from_millis(150));

    // A second reader arrives after the writer is already waiting.
    let reader_db = Arc::clone(&db);
    let reader = thread::spawn(move || {
        let mut session = reader_db.session().expect("reader session");
        reader_started_tx.send(()).expect("signal reader started");
        session.begin_read().expect("reader acquires shared latch");
        reader_acquired_tx.send(()).expect("signal reader acquired");
        session.commit().expect("reader commits");
    });

    reader_started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("reader started");

    // Release the original reader. The already-waiting writer must win the
    // latch ahead of the reader that started later.
    r1.commit().expect("release original reader");

    writer_acquired_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("waiting writer acquires after the original reader releases");
    assert!(
        reader_acquired_rx.try_recv().is_err(),
        "new reader must queue behind the waiting writer"
    );

    writer_done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("writer done");
    reader_acquired_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("reader acquires after the writer commits");

    writer.join().expect("writer thread panicked");
    reader.join().expect("reader thread panicked");
}