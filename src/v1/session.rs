use std::sync::{Arc, Mutex};

use crate::error::Result;
use crate::v1::buffer_pool::SharedPool;
use crate::v1::catalog_v1::CatalogCache;
use crate::v1::executor::{ExecOutcome, Rows};
use crate::v1::lock::{DbLatch, ExclusiveGuard, SharedGuard};
use crate::v1::pager::ProcessLock;
use crate::v1::undo::UndoLog;
use crate::v1::wal_v1::WalV1;
use crate::v1::Config;
use crate::value::Value;
use crate::wal::TxnId;

pub struct KernelState {
    pub faulted: bool,
    pub next_txn_id: TxnId,
}

pub struct Shared {
    pub latch: DbLatch,
    pub pool: SharedPool,
    pub wal: Mutex<WalV1>,
    pub catalog: Mutex<CatalogCache>,
    pub state: Mutex<KernelState>,
    pub config: Config,
    _lock: ProcessLock,
}

#[allow(dead_code)]
enum TxnState {
    Read { guard: SharedGuard },
    Write { guard: ExclusiveGuard, owner: TxnId, undo: UndoLog },
}

pub struct Session {
    _shared: Arc<Shared>,
    _txn: Option<TxnState>,
}

impl Session {
    pub fn begin(&mut self) -> Result<()> {
        todo!("B4: 排他写事务;已有事务 TransactionAlreadyActive;故障态 DatabaseFaulted")
    }

    pub fn begin_read(&mut self) -> Result<()> {
        todo!("B4: 共享读事务;内部写 ReadOnlyTransaction")
    }

    pub fn commit(&mut self) -> Result<()> {
        todo!("B4: WAL 同步协议(transactions.md 第 5 节);阈值触发检查点")
    }

    pub fn rollback(&mut self) -> Result<()> {
        todo!("B4: undo.rollback_txn;无事务 NoActiveTransaction")
    }

    pub fn in_transaction(&self) -> bool {
        todo!("B4")
    }

    pub fn execute(&mut self, _sql: &str) -> Result<ExecOutcome> {
        todo!("B4: parse→bind→plan→execute;自动提交/事务内语义")
    }

    pub fn execute_script(&mut self, _sql: &str) -> Result<Vec<ExecOutcome>> {
        todo!("B4: 批式解析零执行;执行期首错即停")
    }

    pub fn query(&mut self, _sql: &str) -> Result<Rows<'_>> {
        todo!("B4: 流式 SELECT;Rows 存活期间持共享闩")
    }

    pub fn prepare(&mut self, _sql: &str) -> Result<PreparedStatement> {
        todo!("B4: parse+bind,不缓存参数值")
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        todo!("B4: 活动事务回滚并释放闩(R06)")
    }
}

pub struct PreparedStatement {
    _private: (),
}

impl PreparedStatement {
    pub fn param_count(&self) -> usize {
        todo!("B4")
    }

    pub fn columns(&self) -> &[crate::v1::binder::OutputColumn] {
        todo!("B4")
    }

    pub fn bind(&mut self, _params: &[Value]) -> Result<()> {
        todo!("B4: 个数不符 ParameterCount;类型执行期检查")
    }

    pub fn execute(&mut self, _session: &mut Session) -> Result<ExecOutcome> {
        todo!("B4")
    }

    pub fn query<'s>(&mut self, _session: &'s mut Session) -> Result<Rows<'s>> {
        todo!("B4")
    }
}