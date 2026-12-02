# v1 存储格式契约:pager / buffer_pool / 键编码(冻结)

依据:R01、R02、R03、R04、R06、R16。字节级定义以本文件为准;骨架见 `src/v1/pager.rs`、
`src/v1/buffer_pool.rs`、`src/v1/keycode.rs`。所有整数小端,除非注明 big-endian。

## 1. 目录布局与进程独占锁

```
<data_dir>/
  geekdb.lock      进程独占锁文件(flock)
  data.gdb         页式数据文件(4 KiB 定长页,page 0 为 meta)
  wal/
    wal-000001.log  WAL 段,6 位十进制序号,从 1 开始
    wal-000002.log
```

- `Database::open`:先 `create_dir_all`,再对 `geekdb.lock` 以读写方式打开(不存在则创建),
  直接 FFI 声明 `extern "C" { fn flock(fd: i32, op: i32) -> i32; }`,执行
  `flock(fd, LOCK_EX | LOCK_NB)`(LOCK_EX=2, LOCK_NB=4)。失败报 `DbError::DatabaseBusy`,
  不改动任何文件。锁句柄保存在内核中,进程退出/崩溃由内核释放;正常关闭 `LOCK_UN`(8)。
  仅支持 Unix(发布文档写明)。
- 格式判定(R16):`data.gdb` 存在 → 按 v1 打开并校验 meta;`data.gdb` 不存在而
  `geekdb.wal`(v0.1 日志)存在 → 报 `DbError::LegacyFormat`,不创建 v1 文件、不解读内容;
  两者都不存在 → 创建新库(写 meta 页并 sync,创建空 `wal/`)。
- 数据文件页偏移 = `page_id * 4096`。`PageId = u32`,0 恒为 meta 页。

## 2. 页公共头(16 字节,所有页类型相同)

| 偏移 | 字段 | 类型 | 说明 |
|---|---|---|---|
| 0 | page_type | u8 | 1=Meta 2=Free 3=BTreeInternal 4=BTreeLeaf 5=Overflow |
| 1 | flags | u8 | 恒 0 |
| 2 | reserved | u16 | 恒 0 |
| 4 | page_lsn | u64 | 最后修改该页的提交 LSN;新分配页为 0 |
| 12 | checksum | u32 | crc32fast(bytes[0..12] ++ bytes[16..4096]) |

- 校验和覆盖除 checksum 字段自身外的整页。标准向量 `crc32fast::hash(b"123456789") == 0xCBF43926`。
- `pager::read_page` 必须校验 checksum,失败报 `DbError::PageCorrupted`(含 page_id),
  不得静默返回数据。`write_page` 负责重算并写入 checksum 字段。
- 页类型/保留字段不符 → `PageCorrupted`。

## 3. 页类型载荷

### 3.1 Meta 页(type 1,仅 page 0)

| 偏移 | 字段 | 类型 | 说明 |
|---|---|---|---|
| 16 | magic | u32 | 0x3142_4447(字节序 "GDB1") |
| 20 | format_version | u16 | = 2 |
| 22 | reserved | u16 | 0 |
| 24 | page_size | u32 | = 4096 |
| 28 | catalog_root | u32 | catalog B+Tree 根页;0 = 空库 |
| 32 | freelist_head | u32 | 空闲页链表头;0 = 无 |
| 36 | freelist_count | u32 | 空闲页数 |
| 40 | next_table_id | u64 | 下一个表 ID,从 1 开始 |
| 48 | last_checkpoint_lsn | u64 | 最近检查点 LSN;新库 0 |
| 56 | total_pages | u64 | 已持久分配的页数(含 meta);恢复时据此截断文件尾 |
| 64..4096 | reserved | bytes | 全 0 |

magic/version/page_size 不符 → `PageCorrupted`;打开时 `total_pages` 与文件长度不一致时,
恢复流程截断到 `total_pages * 4096`(见 wal-checkpoint.md 第 5 节)。

### 3.2 Free 页(type 2)

偏移 16:next_free u32(0 = 链尾),其余全 0。freelist 为 LIFO 栈:分配弹出表头,
释放压入表头;头与计数保存在 meta。freelist 只能包含 `< total_pages` 的页;
恢复时遇到 `>= total_pages` 的表项直接丢弃并继续(来自未提交分配的合法崩溃残留),
但 `freelist_count` 与截断后实际链长不符报 `PageCorrupted`。

### 3.3 B+Tree 内部页(type 3)

| 偏移 | 字段 | 类型 |
|---|---|---|
| 16 | cell_count | u16 |
| 18 | reserved | u16 |
| 20 | rightmost_child | u32 |
| 24 | reserved | u32 |
| 28.. | cell 指针数组 | cell_count × u16(页内偏移,按键升序) |

cell 自页尾向前生长:`key_len u16 + key bytes + child u32`。
语义:cell i 的子树覆盖 `key < k_i`;`rightmost_child` 覆盖 `>= 最后一个 key`。
分隔键 = 右子树最小键的拷贝。内部页不存值。

### 3.4 B+Tree 叶子页(type 4)

| 偏移 | 字段 | 类型 |
|---|---|---|
| 16 | cell_count | u16 |
| 18 | free_start | u16(指针数组之后的空闲区起点) |
| 20 | content_start | u16(最低 cell 内容偏移;空页 4096) |
| 22 | right_sibling | u32(同层右邻叶子;0 = 无) |
| 26 | reserved | u16 |
| 28.. | cell 指针数组 | cell_count × u16(按键升序) |

cell 自页尾向前生长:`key_len u16 + key + value_kind u8 + value_len u32 + value`。
- value_kind 0 = 内联值(row blob 或索引值);1 = 溢出描述符,
  value = `first_page u32 + total_len u32`(8 字节)。
- 行 blob 编码 = `serde_json::to_vec(&Row)`(`Row = Vec<Value>`,与 v0.1 JSON 表示一致)。
- 编码行 > `MAX_INLINE_ROW = 2048` 字节 → 整行写入 Overflow 链,cell 存描述符。
  读取时按描述符拼链。阈值内的行一律内联。
- 叶子按键升序,`right_sibling` 串成同层链表供范围/全表扫描。

### 3.5 Overflow 页(type 5)

偏移 16:next_page u32(0 = 链尾);20:data_len u16;22:reserved u16;24..:数据。
每页最多 `4096 - 24 = 4072` 字节。链尾 next_page = 0。释放行时整链归还 freelist。

### 3.6 容量常量(冻结)

- `PAGE_SIZE = 4096`;`MAX_KEY_LEN = 1024`(编码后键字节数,超限报 `ResourceLimit`);
  `MAX_INLINE_ROW = 2048`。
- 最大合法内联 cell = 2+1024+1+4+2048 = 3079 字节,加 2 字节指针仍小于页可用区
  (4096-28 = 4068),故任意单 cell 必可容纳;超阈值行改用 9 字节溢出描述符后
  cell ≤ 1039 字节。分裂/合并的占用规则见 btree.md。

## 4. pager 契约(src/v1/pager.rs,常规岗位)

```rust
pub const PAGE_SIZE: usize = 4096;
pub type PageId = u32;
pub const PAGE_META: u8 = 1; pub const PAGE_FREE: u8 = 2;
pub const PAGE_INTERNAL: u8 = 3; pub const PAGE_LEAF: u8 = 4; pub const PAGE_OVERFLOW: u8 = 5;
pub const META_MAGIC: u32 = 0x3142_4447;
pub const FORMAT_VERSION: u16 = 2;
pub fn page_checksum(page: &[u8]) -> u32;              // 纯函数,可实现
pub struct Pager { /* 私有:File、durable_pages 等 */ }
impl Pager {
    pub fn create(path: &Path) -> Result<Pager>;       // 新 data.gdb:写 meta + sync
    pub fn open(path: &Path) -> Result<Pager>;         // 读 meta 并校验
    pub fn read_page(&mut self, id: PageId, buf: &mut [u8; PAGE_SIZE]) -> Result<()>;
    pub fn write_page(&mut self, id: PageId, buf: &[u8; PAGE_SIZE]) -> Result<()>;
    pub fn allocate_page(&mut self) -> Result<PageId>; // 文件尾追加一个零页,返回 id
    pub fn truncate(&mut self, pages: u64) -> Result<()>; // 回滚/恢复截断,随后 sync
    pub fn sync(&mut self) -> Result<()>;              // fsync 数据文件
    pub fn page_count(&self) -> u64;                   // 当前文件页数
    pub fn durable_pages(&self) -> u64;                // meta.total_pages 的内存镜像
    pub fn set_durable_pages(&mut self, n: u64);       // 提交成功后由 session 调用
}
pub struct ProcessLock { /* 私有 */ }
impl ProcessLock {
    pub fn acquire(path: &Path) -> Result<ProcessLock>; // flock EX|NB,失败 DatabaseBusy
}
impl Drop for ProcessLock { /* LOCK_UN + close */ }
```

- `read_page` 越界(id ≥ page_count)报 `Internal`;checksum/类型校验失败报 `PageCorrupted`。
- `write_page` 不自动 sync;sync 时机由 WAL/检查点协议规定。
- 任何 `Io` 错误原样上抛,由 session 置故障态(transactions.md 第 6 节)。

## 5. buffer_pool 契约(src/v1/buffer_pool.rs,常规岗位)

```rust
pub struct PoolStats { pub pages_read: u64, pub pages_written: u64, pub hits: u64, pub misses: u64 }
pub struct BufferPool { /* 私有:Pager、帧表、clock 指针 */ }
impl BufferPool {
    pub fn new(pager: Pager, capacity_pages: usize) -> Result<BufferPool>; // ≥ 256,否则 InvalidConfig
    pub fn capacity_pages(&self) -> usize;
    pub fn fetch(&mut self, id: PageId) -> Result<()>;        // pin+1;未命中则淘汰并读盘
    pub fn fetch_new(&mut self, id: PageId) -> Result<()>;    // 新分配页:零帧,不读盘,pin+1
    pub fn read(&self, id: PageId) -> Result<&[u8]>;          // 要求已 pin,否则 Internal
    pub fn write(&mut self, id: PageId) -> Result<&mut [u8]>; // 要求已 pin;不置脏
    pub fn mark_dirty(&mut self, id: PageId, owner: TxnId, lsn: u64) -> Result<()>;
    pub fn release_owner(&mut self, id: PageId, commit_lsn: u64) -> Result<()>; // 提交后清 owner
    pub fn unpin(&mut self, id: PageId);
    pub fn restore(&mut self, id: PageId, image: &[u8; PAGE_SIZE], dirty: bool, lsn: u64) -> Result<()>; // undo 恢复
    pub fn drop_frame(&mut self, id: PageId);                 // 丢弃未提交新页帧
    pub fn dirty_of(&self, owner: TxnId) -> Vec<PageId>;
    pub fn flush_committed(&mut self) -> Result<()>;          // 全部已提交脏页写盘 + pager.sync
    pub fn stats(&self) -> PoolStats;
    pub fn reset_stats(&mut self);
    pub fn pager(&mut self) -> &mut Pager;                    // 供 checkpoint 截断等
}
```

规则(冻结):
1. 容量按页数封顶,帧内存 = capacity × 4096,不得随数据量增长(R01)。
2. `mark_dirty` 置 `dirty_owner = Some(txn)`;owner 非 None 的帧视为钉住,**绝不淘汰、
   绝不写回数据文件**(no-steal)。未提交修改只存在于池内。
3. 淘汰用 clock 算法,仅在 pin=0 且 owner=None 的帧中选择;选中已提交脏帧先写回
   (其 WAL 已同步,写回安全)再复用。无可淘汰帧 → `DbError::ResourceLimit`,
   由 session 回滚当前事务(有界错误)。
4. `fetch` 未命中读盘计入 `pages_read`;命中计 hits。执行统计的 per-statement 页数
   由 executor/btree 通过 `ExecStats` 自行计数(sql.md 第 7 节),PoolStats 供基线测量。
5. 提交成功后 `release_owner` 清 owner、置 page_lsn;帧仍可被后续事务修改。
6. 回滚用 `restore`(带事务前像)或 `drop_frame`(新分配页),见 transactions.md 第 4 节;
   池本身不做磁盘 reload,避免丢失"已提交未刷盘"状态。

## 6. 键编码(src/v1/keycode.rs,常规岗位)

```rust
pub fn encode_key(values: &[Value]) -> Vec<u8>;   // 保序、前缀无关
pub fn decode_key(bytes: &[u8]) -> Result<Vec<Value>>;
pub const MAX_KEY_LEN: usize = 1024;
```

| Value | 编码 |
|---|---|
| Null | `[0x00]` |
| Boolean(false/true) | `[0x01]` / `[0x02]` |
| BigInt(v) | `[0x03]` + `(v as u64 ^ 0x8000_0000_0000_0000).to_be_bytes()` |
| Text(s) | `[0x04]` + UTF-8(字节 0x00 转义为 `0x00 0xFF`)+ 终止符 `0x00` |

- 复合键 = 各值编码顺序拼接;编码前缀无关且定长/自终止,拼接保持字典序 = 值序
  (Null < Boolean < BigInt < Text;BigInt 数值序;Text 字节序)。
- `encode_key` 结果 > MAX_KEY_LEN → 调用方报 `ResourceLimit`;`decode_key` 遇到非法
  标签/未终止文本报 `Internal`(数据损坏路径另报 PageCorrupted)。
- 行存储键:有主键表 = `encode_key([pk])`;无主键表 = `encode_key([BigInt(rowid)])`,
  rowid 由 TableDef.next_rowid 单调分配。二级索引键见 catalog_v1 契约(sql.md 第 5 节)。