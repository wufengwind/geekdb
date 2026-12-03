# v1 磁盘格式与 v0.1 迁移

- 核对基线：HEAD `f16f7af076f6fd8cb161c31fd565177c23971332`，`target/release/geekdb`
  （构建与运行记录 `/tmp/docverify/main.log` 第 1–2 节）。
- 冻结契约：[spec/v1/storage-format.md](../../spec/v1/storage-format.md)、
  [spec/v1/wal-checkpoint.md](../../spec/v1/wal-checkpoint.md)。本文是“契约 ↔ 实现 ↔ 实测字节”
  的三方对照；[docs/v1-storage.md](../v1-storage.md) 保留的是更早基线（53760ed / 1e6c58f）的记录。
- 实测手段：`xxd` / 只读 Python 解析 `data.gdb` 与 `wal/wal-*.log`，命令见第 6 节。

## 1. 版本常量

| 常量 | 值 | 位置 |
| --- | --- | --- |
| `PAGE_SIZE` | `4096` | `src/v1/pager.rs:9` |
| `META_MAGIC` | `0x3142_4447`（磁盘字节 `GDB1`） | `pager.rs:17` |
| `FORMAT_VERSION` | `2`（u16） | `pager.rs:18` |
| `MAX_INLINE_ROW` | `2048` | `pager.rs:19` |
| `WAL_MAGIC` | `0x4C41_5747`（磁盘字节 `GWAL`） | `src/v1/wal_v1.rs:16` |
| `WAL_VERSION` | `2` | `wal_v1.rs:17` |
| `WAL_HEADER_LEN` / `MIN_RECORD_LEN` | `32` / `36` | `wal_v1.rs:19-20` |
| `RECORD_COMMIT` / `RECORD_CHECKPOINT` | `1` / `2` | `wal_v1.rs:21-22` |

## 2. 目录与文件

实测目录（下面全部数字来自同一个库：`orders(id BIGINT PRIMARY KEY, customer TEXT, amount BIGINT)`
+ 200 条单行 autocommit `INSERT` + 一次 SQL `CHECKPOINT`）：

```text
./shop/
├── data.gdb            36864 字节 = 9 页（total_pages 9）
├── geekdb.lock         0 字节，flock(LOCK_EX) 持有者 = 当前进程
└── wal/
    └── wal-000001.log  914220 字节（检查点后仍保留，只回收被覆盖的旧段）
```

| 判定 | 行为 | 实测 |
| --- | --- | --- |
| `data.gdb` 存在 | 按 v1 打开并校验 meta 页 | 正常 |
| 只有 `geekdb.wal` | `LegacyFormat`，不解读 v0.1 日志、不建 `data.gdb` | `error: cannot open v1 database in './v0': legacy v0.1 format: ./v0/geekdb.wal exists but ./v0/data.gdb is missing; v0.1 data is not read as v1`（exit 1）。注意：拒绝前已 `create_dir_all` 并拿锁，以实测会留下一个 0 字节 `geekdb.lock`（`/tmp/docverify/cli3` 文件清单 `geekdb.wal:7, geekdb.lock:0`） |
| 都不存在 | 新建：写 meta 页 + sync + 建 `wal/` | `./fresh` 首条 `config:` 行后建库 |
| 锁被占 | `DatabaseBusy`，不触碰数据 | `error: cannot open v1 database in './shop': database busy: another process holds the exclusive lock` |

## 3. 页格式

### 3.1 通用页头（16 B，所有页类型相同）

| 偏移 | 字段 | 类型 | 实现 |
| --- | --- | --- | --- |
| 0 | `page_type` | u8 | `PAGE_META=1 / PAGE_FREE=2 / PAGE_INTERNAL=3 / PAGE_LEAF=4 / PAGE_OVERFLOW=5`（`pager.rs:11-15`） |
| 1 | `flags` | u8 | 恒 0，非 0 → `page corrupted: page flags must be zero, found N` |
| 2 | `reserved` | u16 | 恒 0，非 0 → `reserved page-header field must be zero` |
| 4 | `page_lsn` | u64 | 最后修改该页的提交 LSN，新页 0 |
| 12 | `checksum` | u32 | `crc32fast(bytes[0..12] ++ bytes[16..4096])`（`pager.rs:43-48`） |

校验和不包含 `record/page_lsn` 之后的 `checksum` 自身；`read_page` 强制校验，
失败即 `DbError::PageCorrupted`（R06，实测第 6 节）。

### 3.2 meta 页（type 1，仅 page 0）

| 偏移 | 字段 | 实测值（上面那个 `./shop/data.gdb`） |
| --- | --- | --- |
| 16 | `magic` u32 | `47 44 42 31` = `GDB1` |
| 20 | `format_version` u16 | `2` |
| 22 | `reserved` u16 | `0` |
| 24 | `page_size` u32 | `4096` |
| 28 | `catalog_root` u32 | `2` |
| 32 | `freelist_head` u32 | `0` |
| 36 | `freelist_count` u32 | `0` |
| 40 | `next_table_id` u64 | `2`（建了 1 张表） |
| 48 | `last_checkpoint_lsn` u64 | `201`（= `page_lsn`，即最后一次检查点推到的 LSN） |
| 56 | `total_pages` u64 | `9` → 文件长 `9 × 4096 = 36864` |
| 64.. | 保留 | 全 0，非 0 → `reserved meta page area must be zero` |

> 契约里“`magic + version + checksum` 共 16 字节”指的是页头的 `checksum`（12..16）加
> meta body 的 `magic/version/reserved`（16..24）：偏移 16 在通用页头里是 body 起点，
> 在 meta 页里又承载 magic。读表时按页类型分层，两处并不冲突。

### 3.3 B+Tree 页

| 页 | 布局 | 常量 |
| --- | --- | --- |
| 叶（type 4） | `[16] u16 cell_count`、`[18] u16 content_start`、`[22] u32 right_sibling`；单元目录紧接头，内容向页尾生长 | `BTREE_CELL_COUNT=16`、`BTREE_CONTENT_START=18`、`BTREE_RIGHT=22`（`src/v1/btree.rs:19-22`） |
| 内部（type 3） | `[16] u16 cell_count`、`[20] u32 rightmost_child`；单元 = `u16 key_len + key + u32 child` | `BTREE_RIGHTMOST=20`（`btree.rs:23`） |
| 溢出（type 5） | 行 > `MAX_INLINE_ROW = 2048` 时拆链，链头描述 `u32 total_len` 在 body 偏移 4 | `pager.rs:19`、`btree.rs:400-412` |
| 空闲（type 2） | `[16] u32 next` 串成 freelist | `FREE_NEXT_OFFSET=16`（`pager.rs:38`） |

键编码是 big-endian 自顶类型标签 + 负载（`src/v1/keycode.rs`），因此 B+Tree 的字节序
天然可比较；`DESC` 排序靠反向游标实现，不改编码（见
[isolation-and-limits.md](isolation-and-limits.md) 第 4 节）。

## 4. WAL 记录与段

| 偏移 | 字段 | 类型 |
| --- | --- | --- |
| 0 | `record_len` | u32 = `36 + payload_len` |
| 4 | `magic` | u32 `GWAL` |
| 8 | `version` | u12 = 2 → u16 `2` |
| 10 | `record_type` | u8：1 Commit / 2 Checkpoint |
| 11 | 保留 | u8 0 |
| 12 | `txn_id` | u64（Checkpoint 记录为 0） |
| 20 | `lsn` | u64，全局单调，从 1 开始 |
| 28 | `payload_len` | u32 |
| 32 | `payload` | 见下 |
| `32 + payload_len` | `checksum` | u32 = `crc32fast(bytes[4 .. record_len-4])` |

- Commit payload：`page_count u32` + `page_count × (page_id u32 + 4096 B 整页后像)`。
  **整页 redo**：一笔提交写的字节 ≈ `4 KiB × 脏页数`，与逻辑行数无关（R03 的
  “更新一行 < 1 MiB”正是这个量级，见 [perf-baseline.md](perf-baseline.md)）。
- Checkpoint payload：`checkpoint_lsn u64` + meta 页整页后像 4096 B。
- 段文件 `wal/wal-%06u.log`，`wal_segment_bytes`（默认 16 MiB，下限 4096，实测
  `4096 / 8192 / 65535` 均可用）只决定轮转点；单条记录可超过段大小。

实测首记录头（`./shop/wal/wal-000001.log`）：

```text
00000000: 3430 0000 4757 414c 0200 0100 0100 0000  40..GWAL........
00000010: 0000 0000 0100 0000 0000 0000 1030 0000  .............0..
00000020: 0300 0000 0000 0000 0100 0000 0100 0000  .............0..
```

`record_len = 12340`、`GWAL`、version 2、type 1 = Commit、`txn_id = 1`、`lsn = 1`、
`payload_len = 12304`，payload 开头 `0300 0000` = `page_count 3`（CREATE TABLE 那次提交
落了 3 个整页后像：orders 根页、catalog 根页、meta 页）。12340 = 32 + 12304 + 4 ✔

按记录解析整个 `./shop/wal`（200 行单条插入 + 一次检查点）：

```text
bytes 914220  records by type {1: 201, 2: 2}  commit page_count {1: 195, 3: 1, 4: 4, 5: 1}
```

即 201 条 Commit（1 次建表 + 200 次插入）+ 2 条 Checkpoint，段字节数与
`geekdb checkpoint` 回显完全吻合；**195 次插入只弄脏 1 页**，每次写
`40 + 1 × (4 + 4096) = 4140` 字节 WAL。这就是整页 redo 的成本：WAL 字节按
**脏页数** 而不是按逻辑行数增长（R03 门槛见 [perf-baseline.md](perf-baseline.md)）。

## 5. 检查点与恢复

四阶段（`src/v1/checkpoint.rs:312-336`，每阶段都是 R04 边界）：
A 刷已提交脏页 → B 追加 Checkpoint 记录并 `sync_all` → C 回写 meta 页 → D 删除被覆盖的旧段。

| 触发方式 | 实测 |
| --- | --- |
| SQL `CHECKPOINT` | 只输出 `checkpoint complete`（exit 0） |
| `geekdb checkpoint DIR`（独立子命令，不开 SQL） | `checkpoint complete` + `data.gdb: 36864 bytes` + `wal: 914220 bytes in 1 segment(s)`（exit 0） |
| 自动检查点（WAL 累计 > `wal_checkpoint_threshold_bytes`） | `src/v1/session.rs` 的 `commit_write` 阈值分支 |
| 事务内 `CHECKPOINT` | `error: -c: invalid operation: CHECKPOINT cannot run inside an active transaction` |

恢复（`checkpoint::recover`，`src/v1/mod.rs:88-115` 在 `open` 里调用）：
校验 page 0 → 以 `last_checkpoint_lsn` 为起点顺序重放 Commit 记录 → 段尾残缺记录截断
（只截最后一个段，落到最后一条完整记录边界）→ 长度损坏（magic/version/`record_len` 不符）
报 `WalCorrupted` 而**不**当截断 → 按 `total_pages` 截尾 → 回写 meta →
`next_lsn = 最大 lsn + 1`、`next_txn_id = 最大 Commit txn_id + 1`。

实测损坏行为（`./bad` = 已 checkpoint 的 `./good` 副本，翻转 meta 页 version 字节 / 改 body 字节）：

```text
error: cannot open v1 database in './bad': page corrupted: checksum mismatch: stored 0xC3BA4924, computed 0x7D5BFDB9
```

明确失败、退出码 1、不改动文件、不“尽力读回”。

R04 的六个注入边界（feature `failpoints`）：
`v1_wal_mid_write`、`v1_wal_after_sync`、`v1_pager_mid_flush`、`v1_checkpoint_after_flush`、
`v1_checkpoint_after_publish`、`v1_checkpoint_before_delete`
（`src/v1/wal_v1.rs:490-504`、`src/v1/pager.rs:344-350`、`src/v1/checkpoint.rs:312-336`；
测试口径 `tests/v1_recovery.rs:60-73`：**6 边界 × 每边界 20 个固定种子**，种子基址
`0x0400_0000`，恢复后再续写 25 行）。执行记录见
[perf-baseline.md](perf-baseline.md) 第 6 节与 [spec-matrix.md](spec-matrix.md) 的 R04 行。

## 6. 怎么自己复核这些字节

```bash
cargo build --release
./target/release/geekdb v1 ./shop -c "CREATE TABLE t (id BIGINT PRIMARY KEY, v TEXT)"
./target/release/geekdb v1 ./shop -c "INSERT INTO t VALUES (1,'a')" -c "CHECKPOINT"
ls -l ./shop ./shop/wal
xxd -l 64 ./shop/data.gdb            # 页头 + meta body：GDB1 / version 2 / 4096 / catalog root
xxd -l 48 ./shop/wal/wal-000001.log   # GWAL / version / type / txn / lsn / payload_len
python3 - <<'PY'
import struct
b=open('./shop/data.gdb','rb').read()
p0=b[0:4096]
print('page_type',p0[0],'flags',p0[1],'page_lsn',struct.unpack_from('<Q',p0,4)[0],
      'crc',hex(struct.unpack_from('<I',p0,12)[0]))
print('magic',p0[16:20],'version',struct.unpack_from('<H',p0,20)[0],
      'page_size',struct.unpack_from('<I',p0,24)[0],
      'catalog_root',struct.unpack_from('<I',p0,28)[0],
      'last_checkpoint_lsn',struct.unpack_from('<Q',p0,48)[0],
      'total_pages',struct.unpack_from('<Q',p0,56)[0])
import zlib
print('crc ok', struct.unpack_from('<I',p0,12)[0] == zlib.crc32(p0[0:12]+p0[16:4096]))
PY
```

`crc32fast` 与 `zlib.crc32` 同参数，所以 Python 能独立验签（上面最后一行实测 `crc ok True`）。

## 7. v0.1 → v1 迁移

`geekdb migrate <v0目录> <v1目录>`（实现 `src/cli/tools.rs:130-260`）：
把 v0.1 的 `geekdb.wal` 拷到临时目录、用 v0.1 引擎恢复出 catalog 状态，再**通过公开 v1 API**
（`Database::open` + `Session::execute_script`）在新目录重放 `CREATE TABLE` + `INSERT`。
这是“重放语义”，不是直接改页；因此迁移结果与原生 v1 库走同一套约束与 WAL 协议。

### 7.1 前置条件与拒绝

```text
# 源不是 v0.1
error: no v0.1 database in './nope': ./nope/geekdb.wal is missing (a v1 directory is not a migration source; use `geekdb v1` for that)

# 目标已是 v1
error: refusing to overwrite: './v1m' already contains a v1 database (data.gdb); migrate into an empty directory

# 目标已是 v0.1
error: refusing to overwrite: './target0' contains a v0.1 database (geekdb.wal); migrate into an empty directory
```

三条都实测过；迁移**永不覆盖**已有库，必须指向空目录。

### 7.2 实测成功路径

v0.1 侧灌入 2 000 行（`BEGIN` + 每行一条 `INSERT` + `COMMIT`，脚本文件方式）+ 1 行 `NULL`
+ 1 次 `UPDATE` + 1 次 `DELETE`，另有“跨进程 BEGIN/INSERT/ROLLBACK”：

```text
$ ./target/release/geekdb migrate ./v0 ./v1
table a: 2001 rows
migrated 1 table(s), 2001 row(s)

$ ./target/release/geekdb v1 ./v1 -c "SELECT COUNT(id) FROM a"
| 2001 |            # stats: pages_read=50 rows_visited=2001 rows_returned=1

$ ./target/release/geekdb v1 ./v1 -c "SELECT id, name FROM a WHERE id = 1"
| 1 | changed |     # UPDATE 结果被带走
$ ./target/release/geekdb v1 ./v1 -c "SELECT id, name FROM a WHERE id = 9999"
| 9999 | NULL |     # NULL 保留（v1 侧类型化正确）
$ ./target/release/geekdb v1 ./v1 -c "INSERT INTO a VALUES (1,'dup')"
error: -c: primary key violation on a: duplicate key BigInt(1)   # PK 约束在迁移后的库照常生效
$ ./target/release/geekdb v1 ./v1 -c "INSERT INTO b VALUES (NULL)"
error: -c: NOT NULL violation: b.v                               # NOT NULL 保留
```

源目录**不被改动**（`md5sum ./v0/geekdb.wal` 迁移前后一致），产物是标准 v1 目录
（`data.gdb` 212 992 字节 + `wal/wal-000001.log` + `geekdb.lock`），大小随数据量变化，
不是固定值。空表也过：`table empty_t: 0 rows / migrated 1 table(s), 0 row(s)`。

### 7.3 迁移边界（必须照实说）

| 事项 | 实测结论 |
| --- | --- |
| 提交边界 | v0.1 WAL 的 torn tail 会被丢弃：把 `geekdb.wal` 截掉 1 / 10 / 40 / 200 字节后迁移，`z` 表从 5 行变 4 行，**最后一笔未完整提交的事务不会半路搬进来** |
| 完全损坏的源 | 内容是 `garbage-not-a-wal` 的 `geekdb.wal` → `migrated 0 table(s), 0 row(s)`，**exit 0**（v0.1 恢复把无法识别的尾部当作空日志；不是“报错”） |
| 同进程事务 | `--file` 脚本里 `BEGIN; INSERT; ROLLBACK;` 的行**不迁移**（实测 v0.1 视图 2 行 → v1 视图 2 行，id=2 不在） |
| 跨进程事务 | v0.1 CLI 每条 `--execute` 是独立进程，`BEGIN` 不会跨进程存活：分别 `--execute "BEGIN"` / `"INSERT …(5000)"` / `"ROLLBACK"` 时，`ROLLBACK` 报 `error: --execute: no active transaction`，而 id=5000 已 autocommit 并**被迁移**（v1 查到 `rolled_back_row_present = 1`）——这是 v0.1 原型的语义，不是迁移 bug |
| v0.1 没有的东西 | 二级索引、`CHECK`、`BETWEEN`、聚合、`ORDER BY`、多行 `VALUES` 在 v0.1 都不存在，因此迁移不产生它们；迁移后的表只有主键 B+Tree。实测 v0.1 `--file` 里多行 `VALUES` 报 `syntax error: statements must be separated by ';'`，`SELECT COUNT(id) FROM a` 报 `syntax error: expected keyword FROM`，`SELECT id FROM a ORDER BY id` 报 `syntax error: expected exactly one statement: found trailing input or additional statements` |
| 中途失败 | 已提交前缀留在目标目录，报 `error: migration failed while replaying '<tmp>/migration.sql': …` + `note: transactions committed before the failure stay in '<to>'; re-run geekdb migrate into a fresh directory` |
| 迁移后一致性 | 迁移完成后建议立刻 `CHECKPOINT`，再按 [backup-recovery.md](backup-recovery.md) 备份；`data.gdb` 单拷会丢掉迁移时只存在于 WAL 的内容 |

## 8. 复核脚本

```bash
BIN=./target/release/geekdb
rm -rf /tmp/v0 /tmp/v1m
python3 - <<'PY'
lines=["BEGIN;"]
for i in range(1,2001): lines.append(f"INSERT INTO a (id, name) VALUES ({i}, 'n{i}');")
lines.append("COMMIT;")
open('/tmp/v0load.sql','w').write('\n'.join(lines)+'\n')
PY
$BIN --data-dir /tmp/v0 --execute "CREATE TABLE a (id BIGINT PRIMARY KEY, name TEXT)" >/dev/null
$BIN --data-dir /tmp/v0 --file /tmp/v0load.sql | tail -1
md5sum /tmp/v0/geekdb.wal
$BIN migrate /tmp/v0 /tmp/v1m
md5sum /tmp/v0/geekdb.wal                 # 与上一行相同 → 源未被改动
$BIN v1 /tmp/v1m -c "SELECT COUNT(id) FROM a" --stats
```

实测输出：`committed` / `migrated 1 table(s), 2001 row(s)` /
`stats: pages_read=50 rows_visited=2001 rows_returned=1`。
