# v1 WAL 与检查点契约(冻结)

依据:R03、R04、R06。源码 `src/v1/wal_v1.rs`、`src/v1/checkpoint.rs`(核心岗位)。
本协议是**页级增量 redo WAL + no-steal/no-force 缓冲池 + 四阶段检查点**;
恢复为纯页重放,无逻辑重放、无 undo 日志。

## 1. 记录字节格式(小端;段文件 wal/wal-<06d>.log)

| 偏移 | 字段 | 类型 | 说明 |
|---|---|---|---|
| 0 | record_len | u32 | 整记录字节数 = 36 + payload_len |
| 4 | magic | u32 | 0x4C41_5747(字节序 "GWAL") |
| 8 | version | u16 | = 2 |
| 10 | record_type | u8 | 1 = Commit,2 = Checkpoint |
| 11 | reserved | u8 | 0 |
| 12 | txn_id | u64 | Commit:提交事务号;Checkpoint:0 |
| 20 | lsn | u64 | 全局单调递增,从 1 开始 |
| 28 | payload_len | u32 | payload 字节数 |
| 32 | payload | bytes | 见下 |
| 32+payload_len | checksum | u32 | crc32fast(bytes[4 .. record_len-4]) |

- `WAL_HEADER_LEN = 32`,`MIN_RECORD_LEN = 36`。校验和覆盖 magic..payload
  (不含 record_len 与 checksum 自身),与 v0.1 帧口径一致。
- Commit payload:`page_count u32` + page_count × (`page_id u32` + 整页后像 4096 字节)。
  后像含页头,page_lsn 已置为本记录 lsn。**只含本事务脏页**,不含全库快照(R03)。
- Checkpoint payload:`checkpoint_lsn u64` + meta 页整页后像 4096 字节
  (其中 last_checkpoint_lsn = checkpoint_lsn)。
- 单条记录允许超过段大小(大事务),该段只含此记录。

## 2. 提交协议(session 执行,顺序冻结)

```
COMMIT(持排他闩):
  1. lsn = wal.next_lsn();记录 = 编码(本事务全部脏页后像, page_lsn=lsn)
  2. wal.append(record):write_all → flush → sync_all     // 任一 Io 失败 → 故障态
  3. 对每个脏页帧 release_owner(commit_lsn);pager.set_durable_pages(max)
  4. 发布 catalog 缓存变更;清事务;释放排他闩;返回成功
```

- 步骤 2 同步完成前崩溃 → 恢复后该事务不存在;同步完成后、返回前崩溃 → 事务存在
  (与 v0.1 崩溃语义一致)。步骤 3/4 只是内存发布,崩溃无影响。
- 提交不序列化 Catalog:catalog 变更本身就是 catalog 树的脏页,随记录增量落盘(R03)。
- R03 口径:100 MiB 基线更新一行 → 记录 ≈ 1 个叶子页(4 KiB)+ 可能的 meta/内部页,
  新写 WAL 必须 < 1 MiB。
- 自动提交语句 = 隐式事务走同一协议。WAL 总字节超过
  `config.wal_checkpoint_threshold_bytes`(默认 64 MiB,0 = 关闭)时,在提交返回前
  于排他闩内执行检查点(第 4 节)。

## 3. 段管理

- 当前段追加后大小 + 下一记录 > `config.wal_segment_bytes`(默认 16 MiB)→ 轮转新段
  (序号 +1,创建后先写记录再 sync)。段序号严格连续,恢复时缺号报 `WalCorrupted`。
- 回收(仅检查点第 4 阶段):删除**所有记录 lsn ≤ checkpoint_lsn** 且非当前段的段。
  含 checkpoint 记录的段保留。删除按序号升序逐个 unlink;中途崩溃可重入。

## 4. 检查点四阶段(顺序冻结;每阶段都是 R04 中断边界)

前提:持排他闩、无活动写事务(提交边界或显式 `checkpoint()` API)。

```
A 刷脏页:pool.flush_committed() —— 全部已提交脏页 write_page → pager.sync()
B 发布:  wal.append(Checkpoint{checkpoint_lsn = 最后提交 lsn, meta 后像}) → sync_all
C 落 meta:把 meta 页(last_checkpoint_lsn 已更新)write_page 到 page 0 → pager.sync()
D 回收:  按第 3 节删除被覆盖的旧段
```

崩溃安全性论证(恢复算法见第 5 节):
- A 中崩溃:数据文件含部分新页,但 meta.last_checkpoint_lsn 未变,WAL 完整 →
  redo 从旧 checkpoint_lsn 重放,整页后像幂等,状态正确。
- A 后 B 前崩溃:同上,检查点未发布,等于没发生。
- B 后 C 前崩溃:meta 落后,但 WAL 中存在更新的 Checkpoint 记录 → 恢复采纳其 meta 后像。
- C 后 D 前/中崩溃:meta 已指向新 checkpoint_lsn,剩余段必然覆盖该 LSN 之后的全部
  记录(被删段全部 ≤ checkpoint_lsn)→ redo 正确;重入继续删段。
- 任何阶段都不丢已提交数据:发布(B)之前旧段永不删除;no-steal 保证数据文件中
  不存在未提交页,redo 无需 undo。

## 5. 恢复算法(checkpoint::recover,顺序冻结)

```
1. ProcessLock 已持有。读 data.gdb page 0:校验 checksum/magic/version/page_size,
   失败 → PageCorrupted,不改动文件。
2. start_lsn = meta.last_checkpoint_lsn;adopted_meta = 磁盘 meta。
3. 按序号扫描 wal/ 全部段,逐记录判定(与 v0.1 判定顺序同构):
   a. 剩余 0 → 正常结束;
   b. 剩余 < 32(头部不可读)→ 物理截断,截去残缺尾部;
   c. 头部可读:先校验 magic/version/record_len ≥ 36/record_len == 36+payload_len,
      任一不符 → WalCorrupted,不改动文件(不得把长度损坏伪装成截断);
   d. 头部一致但剩余 < record_len → 物理截断;
   e. 整记录:校验 checksum、payload 结构、lsn 严格递增,任一失败 → WalCorrupted;
      Commit 且 lsn > start_lsn → 将页后像写入数据文件对应偏移(重放);
      若该 Commit 含 page_id 0,同步把 adopted_meta 更新为该 meta 后像
      (提交可能推进 total_pages/freelist,必须保留最新 meta);
      Checkpoint 且 lsn > adopted_meta.last_checkpoint_lsn → 采纳其 meta 后像,
      start_lsn = 该 checkpoint_lsn(后续 Commit 按新 start 过滤);
   f. 仅最后一段允许截尾;截断后文件落在最后完整记录边界。
4. 数据文件 sync;按 adopted_meta.total_pages 截断文件尾(未提交分配),再 sync;
   校验 freelist(越界表项丢弃,计数不符 → PageCorrupted)。
5. 把 adopted_meta 写回 page 0 + sync(幂等;此时它已是磁盘 meta、最新 Checkpoint
   与最新 Commit 三者中最新的 meta 后像)。
6. wal.next_lsn = 最大记录 lsn + 1;next_txn_id = 最大 Commit txn_id + 1;
   重建 BufferPool 与 catalog 缓存。空库(无记录)→ next_lsn=1, next_txn_id=1。
```

- 重放幂等:整页后像按 lsn 升序覆盖写,重复重放结果相同。
- 完整数据页损坏(任一被引用页 checksum 失败)→ `PageCorrupted` 明确失败;
  完整 WAL 记录损坏 → `WalCorrupted` 明确失败;都不得静默跳过(R04)。
- 恢复不区分"进程中断"与"真实掉电":本契约只承诺进程中断边界;文档必须写明
  未做真实掉电验证(R04/R16)。

## 6. 故障注入点(feature = failpoints,沿用 GEEKDB_FAILPOINT 机制)

| 名称 | 位置 | 边界 |
|---|---|---|
| v1_wal_mid_write | append 写入记录一半时 abort | WAL 写入中 |
| v1_wal_after_sync | 记录 sync_all 后、发布前 abort | 同步后 |
| v1_pager_mid_flush | 检查点/淘汰写页一半时 abort | 脏页刷盘 |
| v1_checkpoint_after_flush | 阶段 A 完成后 abort | 刷盘后、发布前 |
| v1_checkpoint_after_publish | 阶段 B 完成后 abort | 发布后、落 meta 前 |
| v1_checkpoint_before_delete | 阶段 C 完成后、D 中途 abort | 旧日志删除边界 |

每个边界独立 QA 用 ≥ 20 个固定种子(种子决定数据/更新序列)驱动独立子进程触发,
重启后断言:已确认提交全部可见、未提交不可见、库可继续写入并再次恢复。

## 7. 签名

```rust
// wal_v1.rs
pub const WAL_MAGIC: u32 = 0x4C41_5747; pub const WAL_VERSION: u16 = 2;
pub const WAL_HEADER_LEN: usize = 32; pub const MIN_RECORD_LEN: usize = 36;
pub const RECORD_COMMIT: u8 = 1; pub const RECORD_CHECKPOINT: u8 = 2;
pub type Lsn = u64;
pub struct CommitRecord { pub txn_id: TxnId, pub lsn: Lsn, pub pages: Vec<(PageId, Box<[u8; PAGE_SIZE]>)> }
pub struct CheckpointRecord { pub checkpoint_lsn: Lsn, pub meta: Box<[u8; PAGE_SIZE]> }
pub enum Record { Commit(CommitRecord), Checkpoint(CheckpointRecord) }
pub fn encode_record(rec: &Record) -> Result<Vec<u8>>;
pub fn record_checksum(bytes: &[u8]) -> u32;
pub struct WalV1 { /* 私有:目录、当前段、next_lsn */ }
impl WalV1 {
    pub fn open(dir: &Path, segment_bytes: u64) -> Result<WalV1>; // 定位/创建当前段,不做恢复
    pub fn next_lsn(&self) -> Lsn;
    pub fn append_commit(&mut self, rec: &CommitRecord) -> Result<()>;   // write+flush+sync
    pub fn append_checkpoint(&mut self, rec: &CheckpointRecord) -> Result<()>;
    pub fn scan(dir: &Path) -> Result<ScanOutcome>;   // 恢复原语:记录序列+截尾信息+损坏判定
    pub fn delete_segments_below(&mut self, checkpoint_lsn: Lsn) -> Result<()>;
    pub fn total_bytes(&self) -> u64;
}
pub struct ScanOutcome { pub records: Vec<Record>, pub truncated_bytes: u64, pub max_txn_id: TxnId }
// checkpoint.rs
pub fn recover(data_dir: &Path, config: &Config) -> Result<Recovered>;
pub struct Recovered { pub pool: BufferPool, pub next_txn_id: TxnId, pub next_lsn: Lsn }
pub fn run_checkpoint(pool: &mut BufferPool, wal: &mut WalV1) -> Result<()>; // 四阶段
```

定向测试:`cargo test --test v1_wal --test v1_checkpoint`;
崩溃矩阵:`cargo test --test v1_recovery --features failpoints`。