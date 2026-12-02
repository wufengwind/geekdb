use std::time::Duration;

use crate::error::Result;

pub struct DbLatch {
    _private: (),
}

impl DbLatch {
    pub fn new() -> DbLatch {
        todo!("B4: Arc<Mutex<Inner>> + Condvar,写者优先")
    }

    pub fn shared(&self, _timeout: Duration) -> Result<SharedGuard> {
        todo!("B4: 超时 LockTimeout;写者等待时新读者排队")
    }

    pub fn exclusive(&self, _timeout: Duration) -> Result<ExclusiveGuard> {
        todo!("B4: 超时 LockTimeout;单闩无升级,构造上无死锁")
    }
}

impl Default for DbLatch {
    fn default() -> Self {
        DbLatch::new()
    }
}

pub struct SharedGuard {
    _private: (),
}

impl Drop for SharedGuard {
    fn drop(&mut self) {
        todo!("B4: 释放共享闩")
    }
}

pub struct ExclusiveGuard {
    _private: (),
}

impl Drop for ExclusiveGuard {
    fn drop(&mut self) {
        todo!("B4: 释放排他闩")
    }
}