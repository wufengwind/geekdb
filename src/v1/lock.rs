use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::error::{DbError, Result};

/// One process-global reader/writer latch.
///
/// Frozen contract (`spec/v1/transactions.md`):
/// * a writer holds the latch exclusively from BEGIN / autocommit write until
///   COMMIT / ROLLBACK;
/// * a reader holds the latch shared for the duration of its snapshot;
/// * writer-priority fairness: a new shared request queues behind writers that
///   are already waiting;
/// * waiting is bounded by `lock_timeout`, after which `LockTimeout` is
///   returned;
/// * there is no upgrade and no nesting, so deadlock is impossible by
///   construction.
pub struct DbLatch {
    inner: Arc<(Mutex<Inner>, Condvar)>,
}

#[derive(Default)]
struct Inner {
    readers: u64,
    writer: bool,
    waiting_writers: u64,
    waiting_readers: u64,
}

impl DbLatch {
    pub fn new() -> DbLatch {
        DbLatch {
            inner: Arc::new((Mutex::new(Inner::default()), Condvar::new())),
        }
    }

    pub fn shared(&self, timeout: Duration) -> Result<SharedGuard> {
        let (mutex, condvar) = &*self.inner;
        let start = Instant::now();
        let mut guard = lock_unpoisoned(mutex);
        loop {
            // Writer-priority fairness: block behind writers that are already
            // waiting, even if no writer currently holds the latch.
            if !guard.writer && guard.waiting_writers == 0 {
                guard.readers = guard.readers.saturating_add(1);
                return Ok(SharedGuard { inner: self.inner.clone() });
            }
            guard.waiting_readers = guard.waiting_readers.saturating_add(1);
            let (next, timed_out) = condvar
                .wait_timeout(guard, remaining(start, timeout))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard = next;
            guard.waiting_readers = guard.waiting_readers.saturating_sub(1);
            if timed_out.timed_out() {
                // A timed-out waiter is no longer blocking; wake everyone so a
                // reader that queued behind this writer can re-check promptly.
                condvar.notify_all();
                return Err(DbError::LockTimeout);
            }
        }
    }

    pub fn exclusive(&self, timeout: Duration) -> Result<ExclusiveGuard> {
        let (mutex, condvar) = &*self.inner;
        let start = Instant::now();
        let mut guard = lock_unpoisoned(mutex);
        loop {
            if !guard.writer && guard.readers == 0 {
                guard.writer = true;
                return Ok(ExclusiveGuard { inner: self.inner.clone() });
            }
            guard.waiting_writers = guard.waiting_writers.saturating_add(1);
            let (next, timed_out) = condvar
                .wait_timeout(guard, remaining(start, timeout))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard = next;
            guard.waiting_writers = guard.waiting_writers.saturating_sub(1);
            if timed_out.timed_out() {
                condvar.notify_all();
                return Err(DbError::LockTimeout);
            }
        }
    }
}

impl Default for DbLatch {
    fn default() -> Self {
        DbLatch::new()
    }
}

fn lock_unpoisoned(mutex: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn remaining(start: Instant, timeout: Duration) -> Duration {
    match timeout.checked_sub(start.elapsed()) {
        Some(remaining) => remaining,
        None => Duration::ZERO,
    }
}

pub struct SharedGuard {
    inner: Arc<(Mutex<Inner>, Condvar)>,
}

impl Drop for SharedGuard {
    fn drop(&mut self) {
        let (mutex, condvar) = &*self.inner;
        let mut guard = lock_unpoisoned(mutex);
        guard.readers = guard.readers.saturating_sub(1);
        if guard.readers == 0 {
            condvar.notify_all();
        }
    }
}

pub struct ExclusiveGuard {
    inner: Arc<(Mutex<Inner>, Condvar)>,
}

impl Drop for ExclusiveGuard {
    fn drop(&mut self) {
        let (mutex, condvar) = &*self.inner;
        let mut guard = lock_unpoisoned(mutex);
        guard.writer = false;
        condvar.notify_all();
    }
}