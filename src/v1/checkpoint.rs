use std::path::Path;

use crate::error::Result;
use crate::v1::buffer_pool::BufferPool;
use crate::v1::Config;
use crate::v1::wal_v1::{Lsn, WalV1};
use crate::wal::TxnId;

pub struct Recovered {
    pub pool: BufferPool,
    pub next_txn_id: TxnId,
    pub next_lsn: Lsn,
}

pub fn recover(_data_dir: &Path, _config: &Config) -> Result<Recovered> {
    todo!("A6: 恢复算法步骤 1–6;PageCorrupted/WalCorrupted 明确失败,不改动损坏文件")
}

pub fn run_checkpoint(_pool: &mut BufferPool, _wal: &mut WalV1) -> Result<()> {
    todo!("A6: A 刷脏页 → B 发布记录 → C 落 meta → D 回收旧段;各阶段含注入点")
}