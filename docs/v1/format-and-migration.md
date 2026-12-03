# v1 磁盘格式与 v0.1 迁移

- 核对基线：HEAD `1340fa446f0f44819e7c40e8ede7605ca179fe62`（分支 `task/97a24990b988`），
  `target/release/geekdb`（`cargo build --release`，exit 0）。
  `git diff f16f7af076f6fd8cb161c31fd565177c23971332..HEAD -- src spec` 为空：
  内核与契约代码和 f16f7af 基线完全一致，本轮只修订本文档并**重新实跑**全部实测。
- 子任务 7 复核（HEAD `d482681`，代码逐字节一致）：第 2/4/5/6/7/8 节字面命令已逐条重跑，
  字节数（data.gdb 36864 / wal 914220 / crc 0x36175bd8）、轮转回收、损坏拒绝、迁移
  3 表 2002 行与四条拒绝均一致；记录见 [progress.md](../progress.md) 第 1.11 节
  （转录 `/tmp/opencode/docverify-7df10e13fc73/06-fmt-repro.log`）。第 4 节检查点命令
  已补明 `--config wal_segment_bytes=4096` 以逐字复现 `wal-000008.log` 结果。
- 冻结契约：[spec/v1/storage-format.md](../../spec/v1/storage-format.md)、
  [spec/v1/wal-checkpoint.md](../../spec/v1/wal-checkpoint.md)。本文是“契约 ↔ 实现 ↔ 实测字节”
  的三方对照；[docs/v1-storage.md](../v1-storage.md) 保留的是更早基线（53760ed / 1e6c58f）的记录。
- 实测手段：release CLI + `xxd` + 只读 Python 解析 `data.gdb` 与 `wal/wal-*.log`。
  本文所有数字/错误文本都来自文中字面命令在本 HEAD 上的真实输出（临时目录
  `/tmp/opencode/fmt4`；第 6、8 节脚本可重建主要场景），不引用旧工作区的临时日志。
- 验证入口现状：派单命令 `cargo test --test v1_cli` 实测 **exit 101**
  （`error: no test target named 'v1_cli'`，仓库中不存在该冻结 QA 目标，与
  [spec-matrix.md](spec-matrix.md) R16 行记录的缺口一致）。本文的 CLI 行为全部
  改用字面命令复现验证；该缺口不在本文档任务内闭合。

## 1. 版本常量

| 常量 | 值 | 位置 |
| --- | --- | --- |
| `PAGE_SIZE` | `4096` | `src/v1/pager.rs:8` |
| `META_MAGIC` | `0x3142_4447`（磁盘字节 `GDB1`） | `pager.rs:17` |
| `FORMAT_VERSION` | `2`（u16） | `pager.rs:18` |
| `MAX_INLINE_ROW` | `2048` | `pager.rs:19` |
| `WAL_MAGIC` | `0x4C41_5747`（磁盘字节 `GWAL`） | `src/v1/wal_v1.rs:9` |
| `WAL_VERSION` | `2` | `wal_v1.rs:10` |
| `WAL_HEADER_LEN` / `MIN_RECORD_LEN` | `32` / `36` | `wal_v1.rs:11-12` |
| `RECORD_COMMIT` / `RECORD_CHECKPOINT` | `1` / `2` | `wal_v1.rs:13-14` |

magic 是 `GDB1` 而 `format_version = 2`，两者都是冻结口径（`spec/v1/README.md` 第 5 条）；
未知版本显式拒绝（第 5 节实测），不会静默误读。

## 2. 目录与文件

实测目录（下面全部数字来自同一个库，重建脚本见第 6 节：
`orders(id BIGINT PRIMARY KEY, customer TEXT, amount BIGINT)` + 200 条单行 autocommit
`INSERT`（`customer='c{i}'`、`amount=i*10`）+ 一次 SQL `CHECKPOINT` + 一次
`geekdb checkpoint` 子命令）：

```text
/tmp/opencode/fmt4/shop/
├── data.gdb            36864 字节 = 9 页（total_pages 9）
├── geekdb.lock         0 字节，flock(LOCK_EX) 持有者 = 当前进程
└── wal/
    └── wal-000001.log  914220 字节（检查点后仍保留：当前段永不回收）
```

| 判定（`detect_format`，`pager.rs:228-242`） | 行为 | 实测 |
| --- | --- | --- |
| `data.gdb` 存在 | 按 v1 打开并校验 meta 页（即使目录里同时有 `geekdb.wal`） | 正常 |
| 只有 `geekdb.wal` | `LegacyFormat`，不解读 v0.1 日志、不建 `data.gdb`/`wal/` | 见下方错误文本与副作用 |
| 都不存在 | 新建：写 meta 页 + sync + 建 `wal/`（`WalV1::open` 同时创建空段文件） | `fresh` 库（`--stats`）首条 `config:` 行后建库，`wal/wal-000001.log` 初始 0 字节 |
| 锁被占 | `DatabaseBusy`，不触碰数据 | 见下方错误文本 |

LegacyFormat 实测（目录里预置 8 字节占位 `geekdb.wal`）：

```text
$ ./target/release/geekdb v1 /tmp/opencode/fmt4/v0 -c "SELECT id FROM t"
error: cannot open v1 database in '/tmp/opencode/fmt4/v0': legacy v0.1 format: /tmp/opencode/fmt4/v0/geekdb.wal exists but /tmp/opencode/fmt4/v0/data.gdb is missing; v0.1 data is not read as v1
exit=1
```

**锁文件副作用（照实说）**：冻结的打开顺序是 `create_dir_all` → 拿 flock → 格式判定
（`src/v1/mod.rs:95-97`）。`ProcessLock::acquire`（`pager.rs:484-496`）以
`create(true)` 打开锁文件，因此拒绝**之前**已经留下一个 0 字节 `geekdb.lock`；
目录不存在时也会被先创建。实测拒绝后的完整文件清单只有
`geekdb.wal:8, geekdb.lock:0`（没有 `data.gdb`、没有 `wal/`）。
这不是数据损坏，但“v0.1 目录被 v1 入口碰过”会留下这个空锁文件。

DatabaseBusy 实测（外部 `flock -x shop/geekdb.lock -c 'sleep 2'` 占锁期间）：

```text
error: cannot open v1 database in '/tmp/opencode/fmt4/shop': database busy: another process holds the exclusive lock
exit=1
```

**已知跨版本缺陷（未修，与 [spec-matrix.md](spec-matrix.md) R16 缺口 2 一致）**：
v0.1 入口**不**拒绝 v1 目录。实测在 v1 库副本上跑
`geekdb --data-dir <v1目录> --execute "CREATE TABLE legacy_probe (id BIGINT PRIMARY KEY)"`
返回 `table created`（exit 0），并在该目录另建了一个 `geekdb.wal`；此后 v1 入口仍按
`data.gdb` 正常打开（`SELECT COUNT(id) FROM orders` = 200），`legacy_probe` 只存在于
v0.1 日志里、v1 不可见。两个引擎各写各的日志，**一个数据目录只属于一个引擎版本**，
不要混用入口。

## 3. 页格式

### 3.1 通用页头（16 B，所有页类型相同）

| 偏移 | 字段 | 类型 | 实现 |
| --- | --- | --- | --- |
| 0 | `page_type` | u8 | `PAGE_META=1 / PAGE_FREE=2 / PAGE_INTERNAL=3 / PAGE_LEAF=4 / PAGE_OVERFLOW=5`（`pager.rs:11-15`） |
| 1 | `flags` | u8 | 恒 0，非 0 → `page corrupted: page flags must be zero, found N` |
| 2 | `reserved` | u16 | 恒 0，非 0 → `reserved page-header field must be zero` |
| 4 | `page_lsn` | u64 | 最后修改该页的提交 LSN，新页 0 |
| 12 | `checksum` | u32 | `crc32fast(bytes[0..12] ++ bytes[16..4096])`（`pager.rs:42-47`） |

校验和覆盖除 checksum 字段自身（12..16）外的整页；`read_page`（`pager.rs:307-336`）
强制校验，失败即 `DbError::PageCorrupted`（第 5 节实测）。

### 3.2 meta 页（type 1，仅 page 0）

| 偏移 | 字段 | 实测值（第 6 节那个 `shop/data.gdb`） |
| --- | --- | --- |
| 16 | `magic` u32 | `47 44 42 31` = `GDB1` |
| 20 | `format_version` u16 | `2` |
| 22 | `reserved` u16 | `0` |
| 24 | `page_size` u32 | `4096` |
| 28 | `catalog_root` u32 | `2` |
| 32 | `freelist_head` u32 | `0` |
| 36 | `freelist_count` u32 | `0` |
| 40 | `next_table_id` u64 | `2`（建了 1 张表） |
| 48 | `last_checkpoint_lsn` u64 | `201`（= `page_lsn`，最后一次检查点推到的 LSN） |
| 56 | `total_pages` u64 | `9` → 文件长 `9 × 4096 = 36864` |
| 64.. | 保留 | 全 0，非 0 → `reserved meta page area must be zero` |

偏移 16 既是通用页头的结束、也是 meta body 的起点（magic）；读表时按页类型分层。
magic/version/page_size/保留区不符 → `PageCorrupted`（`Meta::decode`，`pager.rs:128-186`）。

### 3.3 B+Tree 页

| 页 | 布局 | 实现 |
| --- | --- | --- |
| 叶（type 4） | `[16] u16 cell_count`、`[18] u16 free_start`（= 28 + 2×count，指针数组之后的空闲区起点）、`[20] u16 content_start`（最低 cell 内容偏移，空页 4096）、`[22] u32 right_sibling`、`[26] u16 reserved`、`[28..]` 单元指针数组（按键升序）；单元自页尾向前生长 | `BTREE_HEADER=28`（`src/v1/btree.rs:13`）；`decode_leaf`（`btree.rs:112-159`）、`encode_leaf`（`btree.rs:202-228`） |
| 内部（type 3） | `[16] u16 cell_count`、`[20] u32 rightmost_child`、`[28..]` 单元指针数组；单元 = `key_len u16 + key + child u32`，自页尾向前生长 | `decode_internal`（`btree.rs:161-195`）、`encode_internal`（`btree.rs:230-254`） |
| 溢出（type 5） | 页内 `[16] u32 next_page`（0 = 链尾）、`[20] u16 data_len`、`[24..]` 数据（每页 ≤ 4072 B）；编码行 > `MAX_INLINE_ROW = 2048` 时整行拆链，叶单元 `value_kind=1`、value = 8 B 描述符 `first_page u32 + total_len u32` | `OVERFLOW_HEADER=24` / `OVERFLOW_CAPACITY=4072`（`btree.rs:14-15`）、`encode_overflow`（`btree.rs:397-406`）、描述符 `write_overflow`（`btree.rs:443-446`）/ `read_cell_value`（`btree.rs:356-367`） |
| 空闲（type 2） | `[16] u32 next` 串成 freelist（LIFO） | `FREE_NEXT_OFFSET=16`（`pager.rs:36`） |

叶单元 = `key_len u16 + key + value_kind u8 + value_len u32 + value`；`value_kind=0`
内联（行 blob = `serde_json::to_vec(&Row)`），`value_kind=1` 溢出描述符。
实测 `shop/data.gdb` 的 9 页：page 0 meta；page 2 catalog 叶（1 单元）；
page 4 orders 内部根（5 单元，rightmost_child=8）；page 1/3/5/6/7/8 orders 叶链
（33+32+33+31+31+40 = 200 行，`right_sibling` 依次 3→5→6→7→8→0）。

键编码是 big-endian 自顶类型标签 + 负载（`src/v1/keycode.rs`），B+Tree 字节序天然可比较。
`DESC` **不改编码**：排序算子按键方向反转比较结果（`SortRow::cmp`，
`src/v1/executor.rs:1105-1119`）；`ORDER BY` 即使在主键上也走显式 Sort、不免排序
（见 [isolation-and-limits.md](isolation-and-limits.md) 第 7 节）。

## 4. WAL 记录与段

| 偏移 | 字段 | 类型 |
| --- | --- | --- |
| 0 | `record_len` | u32 = `36 + payload_len` |
| 4 | `magic` | u32 `GWAL` |
| 8 | `version` | u16 = `2` |
| 10 | `record_type` | u8：1 Commit / 2 Checkpoint |
| 11 | 保留 | u8 0 |
| 12 | `txn_id` | u64（Checkpoint 记录为 0） |
| 20 | `lsn` | u64，Commit 严格递增、从 1 开始；Checkpoint = 最后提交 lsn，允许与前一条相等 |
| 28 | `payload_len` | u32 |
| 32 | `payload` | 见下 |
| `32 + payload_len` | `checksum` | u32 = `crc32fast(bytes[4 .. record_len-4])`（`wal_v1.rs:37-39`） |

- Commit payload：`page_count u32` + `page_count × (page_id u32 + 4096 B 整页后像)`。
  **整页 redo**：一笔提交写的字节 ≈ `4 KiB × 脏页数`，与逻辑行数无关（R03 的
  “更新一行 < 1 MiB”正是这个量级，见 [perf-baseline.md](perf-baseline.md) 第 5 节）。
- Checkpoint payload：`checkpoint_lsn u64` + meta 页整页后像 4096 B。
- 段文件 `wal/wal-{seq:06}.log`（`wal_v1.rs:234-236`），序号从 1 严格连续。
  轮转规则：当前段非空且 `current_size + 记录长 > wal_segment_bytes` → 先轮转再写
  （`append_bytes`，`wal_v1.rs:485-509`）；**单条记录可超过段大小**（该段只含此记录）。
  `wal_segment_bytes` 默认 16 MiB、下限 4096（`src/v1/mod.rs:70-74`），只决定轮转点。

实测首记录头（`shop/wal/wal-000001.log`，第 6 节脚本重建）：

```text
00000000: 3430 0000 4757 414c 0200 0100 0100 0000  40..GWAL........
00000010: 0000 0000 0100 0000 0000 0000 1030 0000  .............0..
00000020: 0300 0000 0000 0000 0100 0000 0100 0000  .............0..
```

`record_len = 12340`、`GWAL`、version 2、type 1 = Commit、`txn_id = 1`、`lsn = 1`、
`payload_len = 12304`，payload 开头 `0300 0000` = `page_count 3`（CREATE TABLE 那次提交
落了 3 个整页后像：orders 根页、catalog 根页、meta 页）。12340 = 32 + 12304 + 4 ✔

按记录解析整个 `shop/wal`（200 行单条插入 + SQL CHECKPOINT + CLI checkpoint 各一次）：

```text
bytes 914220  records by type {1: 201, 2: 2}  commit page_count {1: 195, 3: 1, 4: 4, 5: 1}
```

即 201 条 Commit（1 次建表 + 200 次插入）+ **2 条 Checkpoint**（SQL `CHECKPOINT` 与
`geekdb checkpoint` 子命令各产生一条，lsn 都是 201：检查点不消耗新 LSN），段字节数与
`geekdb checkpoint` 回显完全吻合；**195 次插入只弄脏 1 页**，每次写
`40 + 1 × (4 + 4096) = 4140` 字节 WAL。这就是整页 redo 的成本：WAL 字节按
**脏页数**而不是按逻辑行数增长（R03 门槛见 [perf-baseline.md](perf-baseline.md)）。

轮转与回收实测（建表 + 6 条单行插入均带 `--config wal_segment_bytes=4096`）：
每条记录（12340 / 4140 B）都超过 4096，各占一段 → `wal-000001.log … wal-000007.log`；
**`geekdb checkpoint <dir> --config wal_segment_bytes=4096`**（检查点也须带同一 `--config`，
子任务 7 复核确认）时旧段已满，Checkpoint 记录轮转进新段 `wal-000008.log`，随后
1–7 段全部被回收（所有记录 lsn ≤ checkpoint_lsn 且非当前段、不含边界检查点记录），
只剩 `wal-000008.log` 4140 B；重开后 `SELECT COUNT(id)` = 6，数据不丢。
若检查点不带 `--config`（默认 16 MiB 段），Checkpoint 记录并入当前段 `wal-000007.log`
（4140+4140=8280 B），1–6 段被回收、剩 `wal-000007.log` 8280 B，重开同样 COUNT=6——
两种调用都正确回收，差别只在检查点记录是否触发轮转（子任务 7 两种均实测）。

## 5. 检查点与恢复

四阶段（`run_checkpoint`，`src/v1/checkpoint.rs:298-343`，每阶段都是 R04 边界）：
A 刷已提交脏页 + sync（:311）→ B 追加 Checkpoint 记录并 `sync_all`（:318-322）→
C 回写 meta 页到 page 0 + sync + 刷新池内驻留帧（:328-334）→ D 删除被覆盖的旧段（:342）。
无任何提交时显式检查点是 no-op（:302-305；实测新库 `CHECKPOINT` 输出
`checkpoint complete`、WAL 保持 0 字节）。

| 触发方式 | 实测 |
| --- | --- |
| SQL `CHECKPOINT` | 只输出 `checkpoint complete`（exit 0） |
| `geekdb checkpoint DIR`（独立子命令，不开 SQL） | `checkpoint complete` + `data.gdb: 36864 bytes` + `wal: 914220 bytes in 1 segment(s)`（exit 0） |
| 自动检查点（WAL 累计 > `wal_checkpoint_threshold_bytes`，0 = 关闭） | `commit_write` 阈值分支（`src/v1/session.rs:495-505`）；实测 `--config wal_checkpoint_threshold_bytes=4096` 下建表 + 1 行插入（2 笔提交）后 WAL 记录为 `{Commit: 2, Checkpoint: 2}` |
| 事务内 `CHECKPOINT` | `error: -c: invalid operation: CHECKPOINT cannot run inside an active transaction`（exit 1，`session.rs:356`） |

恢复（`checkpoint::recover`，`src/v1/checkpoint.rs:169-285`，由 `Database::open_with_config`
在 `src/v1/mod.rs:97` 调用，锁已持有）：
校验 page 0 → `WalV1::scan` 顺序扫全部段（`wal_v1.rs:530-615`）：**只允许最后一段**有
物理残尾，截到最后一条完整记录边界并 sync；头部 magic/version/`record_len` 不符先报
`WalCorrupted`、**不**当截断（`validate_record_header`，`wal_v1.rs:287-310`）→
重放 `lsn > start_lsn` 的 Commit（逐页校验后像 checksum 再写盘）→ 采纳最新
Checkpoint / 含 page 0 的 Commit 的 meta 后像 → sync + 按 `total_pages` 截尾 →
freelist 校验/修复（越界表项丢弃、链长与 `freelist_count` 不符报 `PageCorrupted`，
`checkpoint.rs:89-167`）→ 回写 meta → `next_lsn = 最大 lsn + 1`、
`next_txn_id = 最大 Commit txn_id + 1`。

实测损坏行为（`bad` / `badver` = 已 checkpoint 的 `shop` 副本）：

```text
# 翻转 meta body 字节（b[28] ^= 0x01，checksum 未重算）
error: cannot open v1 database in '/tmp/opencode/fmt4/bad': page corrupted: checksum mismatch: stored 0x36175BD8, computed 0xDBEB4D01
exit=1

# format_version 2→3 并重算 checksum（让版本校验真正被走到）
error: cannot open v1 database in '/tmp/opencode/fmt4/badver': page corrupted: unsupported format version 3, expected 2
exit=1
```

两种损坏都明确失败、退出码 1；拒绝前后 `data.gdb` 与 WAL 的 md5 逐字节一致
（`md5sum -c` OK），不改动文件、不“尽力读回”。

R04 的六个注入边界（feature `failpoints`）：
`v1_wal_mid_write`、`v1_wal_after_sync`（`wal_v1.rs:490-505`）、
`v1_pager_mid_flush`（`pager.rs:344-351`）、
`v1_checkpoint_after_flush`、`v1_checkpoint_after_publish`、`v1_checkpoint_before_delete`
（`checkpoint.rs:312-337`）。测试口径 `tests/v1_recovery.rs:60-77`：
**6 边界 × 每边界 20 个固定种子**，种子基址 `0x0400_0000`，恢复后再续写 25 行。
执行记录见 [spec-matrix.md](spec-matrix.md) 第 4 节（R04：E1 第 6.2 节 / E3 多轮
`cargo test --test v1_recovery --features failpoints` exit 0）。
**进程中断（failpoint abort）不等同真实掉电验证**，该声明随验收记录保留。

## 6. 怎么自己复核这些字节

```bash
cargo build --release
BIN=./target/release/geekdb
D=/tmp/opencode/fmt4
rm -rf $D && mkdir -p $D
$BIN v1 $D/shop -c "CREATE TABLE orders (id BIGINT PRIMARY KEY, customer TEXT, amount BIGINT)"
python3 - <<'PY'
lines=[f"INSERT INTO orders VALUES ({i}, 'c{i}', {i*10});" for i in range(1,201)]
open('/tmp/opencode/fmt4/inserts.sql','w').write('\n'.join(lines)+'\n')
PY
$BIN v1 $D/shop --file $D/inserts.sql >/dev/null   # 200 条单行 autocommit INSERT
$BIN v1 $D/shop -c "CHECKPOINT"
$BIN checkpoint $D/shop
ls -l $D/shop $D/shop/wal
xxd -l 64 $D/shop/data.gdb            # 页头 + meta body：GDB1 / version 2 / 4096 / catalog root
xxd -l 48 $D/shop/wal/wal-000001.log   # GWAL / version / type / txn / lsn / payload_len
python3 - <<'PY'
import struct, zlib, collections
b=open('/tmp/opencode/fmt4/shop/data.gdb','rb').read()
p0=b[0:4096]
print('page_type',p0[0],'flags',p0[1],'page_lsn',struct.unpack_from('<Q',p0,4)[0],
      'crc',hex(struct.unpack_from('<I',p0,12)[0]))
print('magic',p0[16:20],'version',struct.unpack_from('<H',p0,20)[0],
      'page_size',struct.unpack_from('<I',p0,24)[0],
      'catalog_root',struct.unpack_from('<I',p0,28)[0],
      'last_checkpoint_lsn',struct.unpack_from('<Q',p0,48)[0],
      'total_pages',struct.unpack_from('<Q',p0,56)[0])
print('crc ok', struct.unpack_from('<I',p0,12)[0] == zlib.crc32(p0[0:12]+p0[16:4096]))
w=open('/tmp/opencode/fmt4/shop/wal/wal-000001.log','rb').read()
off=0; types=collections.Counter(); pc=collections.Counter()
while off < len(w):
    (rl,)=struct.unpack_from('<I',w,off)
    assert w[off+4:off+8]==b'GWAL' and rl==32+struct.unpack_from('<I',w,off+28)[0]+4
    assert zlib.crc32(w[off+4:off+rl-4])==struct.unpack_from('<I',w,off+rl-4)[0]
    types[w[off+10]]+=1
    if w[off+10]==1: pc[struct.unpack_from('<I',w,off+32)[0]]+=1
    off+=rl
print('bytes',len(w),'records by type',dict(types),'commit page_count',dict(pc))
PY
```

本 HEAD 实测输出（节选）：

```text
checkpoint complete
data.gdb: 36864 bytes
wal: 914220 bytes in 1 segment(s)
page_type 1 flags 0 page_lsn 201 crc 0x36175bd8
magic b'GDB1' version 2 page_size 4096 catalog_root 2 last_checkpoint_lsn 201 total_pages 9
crc ok True
bytes 914220 records by type {1: 201, 2: 2} commit page_count {3: 1, 1: 195, 5: 1, 4: 4}
```

`crc32fast` 与 `zlib.crc32` 同参数，所以 Python 能独立验签（`crc ok True`）。
第 2 节的 LegacyFormat / DatabaseBusy / 损坏拒绝、第 4 节的轮转回收、第 5 节的
自动检查点都在同一临时根下用字面命令复现（命令与输出见各节）。

## 7. v0.1 → v1 迁移

`geekdb migrate <v0目录> <v1目录>`（实现 `src/cli/tools.rs:130-216`，导出
`export_script` `tools.rs:219-317`）：把 v0.1 的 `geekdb.wal` **先拷到私有临时目录**
（`tools.rs:164-170`，`TempCopy` Drop 时删除；v0.1 恢复会截断 torn tail，拷贝保证源目录
零改动），用 v0.1 引擎恢复出 catalog，再按表名顺序（`BTreeMap`）导出 SQL，
**通过公开 v1 API**（`Database::open` + 逐条 `Session::execute`，`tools.rs:181-198`）
在新目录重放。没有中间 `migration.sql` 文件，也不使用 `execute_script`。
这是“重放语义”，不是直接改页；迁移结果与原生 v1 库走同一套约束与 WAL 协议。

重放分批：**每条 INSERT 200 行、每 2000 行一个事务**（`ROWS_PER_STATEMENT` /
`ROWS_PER_TRANSACTION`，`tools.rs:26-29`），约束迁移时的未提交页工作集（R01 池上限）；
`CREATE TABLE` 与第一批行**共享同一事务**（`tools.rs:256-261`），失败的表不会留下
已提交的空壳。v0.1 没有二级索引 / UNIQUE / CHECK / 外键 / DEFAULT，只有列名、类型、
NOT NULL 与单列 PRIMARY KEY 被带走（`MIGRATE_USAGE`，`tools.rs:56-60`）。

### 7.1 前置条件与拒绝（全部实测）

```text
# 源不是 v0.1（目录不存在，或拿 v1 目录当源）
error: no v0.1 database in '/tmp/opencode/fmt4/nosuchdir': /tmp/opencode/fmt4/nosuchdir/geekdb.wal is missing (a v1 directory is not a migration source; use `geekdb v1` for that)

# 目标已是 v1
error: refusing to overwrite: '/tmp/opencode/fmt4/v1dst' already contains a v1 database (data.gdb); migrate into an empty directory

# 目标已是 v0.1
error: refusing to overwrite: '/tmp/opencode/fmt4/target0' contains a v0.1 database (geekdb.wal); migrate into an empty directory

# 表/列名撞 v1 保留字（v0.1 允许、v1 不允许；预检在创建目标之前）
error: v0.1 table name `checkpoint` collides with a v1 reserved word; rename it in the v0.1 database before migrating
```

四条都 exit 1；拒绝覆盖时目标目录文件清单前后 `diff` 为空（实测），保留字预检失败时
目标目录根本不被创建（实测 `ls` 报 No such file or directory）。保留字清单
`V1_RESERVED`（`tools.rs:34-41`）、校验 `validate_identifier`（`tools.rs:319-337`）。
另有纯用法错误：源 = 目标 → `error: source and target directories must differ`（exit 2）。
迁移**永不覆盖**已有库，必须指向空目录。

### 7.2 实测成功路径

v0.1 侧（脚本见第 8 节）：表 `a(id BIGINT PRIMARY KEY, name TEXT)` 灌入 2000 行
（`BEGIN` + 每行一条 `INSERT` + `COMMIT`，`--file` 方式）+ 1 行 `NULL`（id=9999）
+ `UPDATE` id=1 → 'changed' + `DELETE` id=2000；表 `b(v TEXT NOT NULL)` 1 行；
空表 `empty_t`；另有“跨进程 BEGIN/INSERT/ROLLBACK”（id=5000，见 7.3）。

```text
$ ./target/release/geekdb migrate /tmp/opencode/fmt4/v0src /tmp/opencode/fmt4/v1dst
table a: 2001 rows
table b: 1 rows
table empty_t: 0 rows
migrated 3 table(s), 2002 row(s)
exit=0

$ ./target/release/geekdb v1 /tmp/opencode/fmt4/v1dst -c "SELECT COUNT(id) FROM a" --stats
| 2001 |            # stats: pages_read=50 rows_visited=2001 rows_returned=1

$ ... -c "SELECT id, name FROM a WHERE id = 1"
| 1 | changed |     # UPDATE 结果被带走
$ ... -c "SELECT id, name FROM a WHERE id = 9999"
| 9999 | NULL |     # NULL 保留（v1 侧类型化正确）
$ ... -c "SELECT COUNT(id) FROM a WHERE id = 2000"
| 0 |               # DELETE 被带走
$ ... -c "SELECT COUNT(id) FROM a WHERE id = 5000"
| 1 |               # 跨进程 autocommit 行被迁移（7.3）
$ ... -c "INSERT INTO a VALUES (1,'dup')"
error: -c: primary key violation on a: duplicate key BigInt(1)   # PK 约束照常生效
$ ... -c "INSERT INTO b VALUES (NULL)"
error: -c: NOT NULL violation: b.v                               # NOT NULL 保留
```

源目录**不被改动**（`md5sum v0src/geekdb.wal` 迁移前后一致，`md5sum -c` OK）。
产物是标准 v1 目录：`data.gdb` 221184 字节 + `wal/wal-000001.log` 242060 字节 +
0 字节 `geekdb.lock`；大小随数据量变化，不是固定值。空表也过
（`table empty_t: 0 rows`；单空表迁移即 `migrated 1 table(s), 0 row(s)`）。

### 7.3 迁移边界（必须照实说）

| 事项 | 实测结论 |
| --- | --- |
| 提交边界 | v0.1 WAL 的 torn tail 会被丢弃：`z` 表 4 行一个事务 + 第 5 行单独提交，把副本的 `geekdb.wal` 截掉 1 / 10 / 40 / 200 字节后迁移，四种截法都得到 `migrated 1 table(s), 4 row(s)`，**最后一笔未完整落盘的事务不会半路搬进来** |
| 完全损坏的源 | 内容是 `garbage-not-a-wal` 的 `geekdb.wal` → `migrated 0 table(s), 0 row(s)`，**exit 0**（v0.1 恢复把无法识别的尾部当作空日志；不是“报错”），目标目录仍被创建为空 v1 库 |
| 同进程事务 | `--file` 脚本里 `BEGIN; INSERT; ROLLBACK;` 的行**不迁移**（实测 `r` 表 2 行提交 + 1 行回滚 → v1 侧 2 行，id=3 不存在） |
| 跨进程事务 | v0.1 CLI 每条 `--execute` 是独立进程，`BEGIN` 不会跨进程存活：分别 `--execute "BEGIN"` / `"INSERT …(5000)"` / `"ROLLBACK"` 时，`ROLLBACK` 报 `error: --execute: no active transaction`（exit 1），而 id=5000 已 autocommit 并**被迁移**（v1 查到 1 行）——这是 v0.1 原型的语义，不是迁移 bug |
| v0.1 没有的东西 | 二级索引、`CHECK`、`BETWEEN`、聚合、`ORDER BY`、多行 `VALUES` 在 v0.1 都不存在，迁移不产生它们；迁移后的表只有主键 B+Tree。错误文本**区分入口**（实测）：多行 `VALUES` 与 `ORDER BY` 在 `--file` 里报 `syntax error: statements must be separated by ';'`，在 `--execute` 里报 `syntax error: expected exactly one statement: found trailing input or additional statements`；`SELECT COUNT(id) FROM a` 两种入口都报 `syntax error: expected keyword FROM` |
| 保留字预检 | 见 7.1 第四条：v0.1 可建名为 `checkpoint` 的表（v0.1 无此关键字），迁移在**创建目标前**拒绝 |
| 中途失败 | 实测触发器：v0.1 允许 2000 字符 TEXT 主键，v1 键编码上限 1024 B（`btree.rs:633-636`）。重放到该 INSERT 时失败（exit 1）：``error: migration failed while replaying `INSERT INTO z_long_pk (id) VALUES('kkk…');`: resource limit: table z_long_pk: encoded row key is 2002 bytes; maximum is 1024``（引号内是**失败的 SQL 语句本身**，2000 字符主键在此省略，实测 stderr 全文 2291 字节）+ ``note: transactions committed before the failure stay in '/tmp/opencode/fmt4/longdst'; re-run `geekdb migrate` into a fresh directory``。按表名顺序已提交的前缀（`a_ok` 1 行）留在目标目录，失败表 `z_long_pk` 整体不存在（DDL 与首批行同事务回滚） |
| 迁移后一致性 | 迁移完成后建议立刻 `CHECKPOINT`，再按 [quickstart.md](quickstart.md) 第 7 节备份；`data.gdb` 单拷会丢掉迁移时只存在于 WAL 的内容 |

## 8. 复核脚本

```bash
BIN=./target/release/geekdb
D=/tmp/opencode/fmt4
rm -rf $D/v0src $D/v1dst
$BIN --data-dir $D/v0src --execute "CREATE TABLE a (id BIGINT PRIMARY KEY, name TEXT)"
$BIN --data-dir $D/v0src --execute "CREATE TABLE b (v TEXT NOT NULL)"
$BIN --data-dir $D/v0src --execute "CREATE TABLE empty_t (id BIGINT PRIMARY KEY)"
python3 - <<'PY'
lines=["BEGIN;"]
for i in range(1,2001): lines.append(f"INSERT INTO a (id, name) VALUES ({i}, 'n{i}');")
lines.append("COMMIT;")
open('/tmp/opencode/fmt4/v0load.sql','w').write('\n'.join(lines)+'\n')
PY
$BIN --data-dir $D/v0src --file $D/v0load.sql | tail -1          # committed
$BIN --data-dir $D/v0src --execute "INSERT INTO a (id, name) VALUES (9999, NULL)"
$BIN --data-dir $D/v0src --execute "UPDATE a SET name = 'changed' WHERE id = 1"
$BIN --data-dir $D/v0src --execute "DELETE FROM a WHERE id = 2000"
$BIN --data-dir $D/v0src --execute "INSERT INTO b (v) VALUES ('x')"
$BIN --data-dir $D/v0src --execute "BEGIN"
$BIN --data-dir $D/v0src --execute "INSERT INTO a (id, name) VALUES (5000, 'rolled_back_row_present')"
$BIN --data-dir $D/v0src --execute "ROLLBACK"                    # error: --execute: no active transaction（跨进程）
md5sum $D/v0src/geekdb.wal
$BIN migrate $D/v0src $D/v1dst
md5sum $D/v0src/geekdb.wal                 # 与上一行相同 → 源未被改动
$BIN v1 $D/v1dst -c "SELECT COUNT(id) FROM a" --stats
```

本 HEAD 实测输出（节选）：`committed` /
`table a: 2001 rows` / `table b: 1 rows` / `table empty_t: 0 rows` /
`migrated 3 table(s), 2002 row(s)` / 两次 md5 相同 /
`stats: pages_read=50 rows_visited=2001 rows_returned=1`。
7.1 的拒绝、7.3 的 torn tail / 损坏源 / 回滚 / 中途失败也都在同一临时根下
用字面命令复现过（`cp -a` 副本 + `truncate -s -N`，不改动原始源目录）。
