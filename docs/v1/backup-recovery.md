# v1 备份与恢复（离线整目录拷贝）

- 核对基线：HEAD `761c31ac7c6f6fa2c1c2c4467704a4bad1f0f1b5`（分支 `task/b7af7937c8ec`，
  恢复子任务 5）。`git diff f16f7af076f6fd8cb161c31fd565177c23971332..HEAD -- src spec tests Cargo.toml`
  为空：内核/契约/测试与 f16f7af 基线逐字节一致，本轮只修订本文档与
  [isolation-and-limits.md](isolation-and-limits.md) 并**重新实跑**全部步骤。
- 子任务 7 复核（HEAD `d482681`，代码逐字节一致）：第 2/3/4/8 节备份恢复字面命令已逐条重跑
  （只拷 data.gdb 丢 id=300、整目录副本 201、重开 materialization md5 改变、空目录恢复、
  残尾截断 -100/-4140、WAL/缺段/meta/叶页损坏明确失败 exit 1 且 md5 不变、持锁 checkpoint 被拒、
  kill -9 autocommit 已提交前缀 278→279 可见可续写），均与本文一致；
  `v1_recovery --features failpoints` 3 passed / 40.86s、`v1_concurrency_acceptance` 16 passed 重跑确认。
  第 5.2 节 kill -9 **显式事务**探针在子任务 7 因事务 1s 内已提交、kill 落空（`No such process`），
  未提交不可见结论以确定性 `v1_recovery` failpoint 矩阵为准，不冒充手工 kill 实测。
  记录见 [progress.md](../progress.md) 第 1.11 节（转录 `07-bk-repro.log`）。
- 环境（实测）：Linux x86_64（内核 `6.14.0-37-generic`），rustc / cargo 1.100.1，
  28 逻辑 CPU，`MemTotal: 32539316 kB`。验证日期 2026-12-03。
  `cargo build --release` exit 0（5.35s，依赖已缓存）。
- 冻结契约：[spec/v1/api.md](../../spec/v1/api.md) §5（备份恢复口径）、
  [spec/v1/wal-checkpoint.md](../../spec/v1/wal-checkpoint.md) §2–§5（提交/检查点/恢复）、
  [spec/v1/storage-format.md](../../spec/v1/storage-format.md) §1（目录与单进程独占）。
  字节级格式与损坏拒绝的三方对照见 [format-and-migration.md](format-and-migration.md) §4–§5；
  本文不重复页/WAL 字节布局，只写**备份恢复流程与其完整性边界**。
- 实测手段：release CLI（`target/release/geekdb`）+ 仓库外探针
  `/tmp/opencode/iso5/probe`（只用 `geekdb::v1` 公开 API）+ `cp`/`truncate`/`md5sum`/`kill -9`。
  所有数字与错误文本都来自文中字面命令在本 HEAD 上的真实输出（临时根
  `/tmp/opencode/iso5/bk`、`/tmp/opencode/iso5/bk2`；第 8 节脚本可重建）。
  原始转录在仓库外，不进 Git；本文逐字保留关键输出，`exit=` 是真实退出码。
- **验证入口现状（照实说）**：派单字面命令 `cargo test --test v1_release` 实测 **exit 101**
  （`error: no test target named 'v1_release' in default-run packages`）——该冻结 QA 目标
  在本仓库**不存在**，与 [spec-matrix.md](spec-matrix.md) R16 行 / §18 登记的缺口一致。
  本文的备份/恢复行为全部改用字面 CLI/探针命令复现验证；该缺口不在本文档任务内闭合，
  也不以其它测试的通过冒充 `v1_release` 通过。R01–R16 的验收标记一律以
  [spec-matrix.md](spec-matrix.md) 与 `spec/v1/acceptance-map.md` 为准，本文不作任何“已验收”结论。

## 1. 数据目录构成与备份范围

一个 v1 数据目录只有三类文件（`spec/v1/storage-format.md` §1；实测 `ls -l`）：

```text
shop/
├── data.gdb            36864 字节（4 KiB 定长页；page 0 = meta）
├── geekdb.lock         0 字节，flock(LOCK_EX|LOCK_NB) 锚点
└── wal/
    └── wal-000001.log  53420 字节（检查点后仍保留：当前段永不回收）
```

| 文件 | 作用 | 备份是否必须 |
| --- | --- | --- |
| `data.gdb` | 页式主文件：meta + catalog + B+Tree + 溢出页。**只保证含最后一次检查点（或上一次重开重放）刷入的已提交页** | 必须 |
| `wal/` 全部段 | 页级增量 redo WAL：检查点之后的提交只在这里 | **必须，整目录一起拷** |
| `geekdb.lock` | 进程独占锁文件（0 字节）。`ProcessLock::acquire` 以 `create(true)` 打开（`src/v1/pager.rs:485-496`），**打开时自动重建** | 可不拷（第 3 节实测：空目录只放 `data.gdb`+`wal/` 也能开） |

**冻结口径（`spec/v1/api.md` §5，逐字）**：

> 备份恢复流程:关闭进程(或显式 checkpoint 后关闭)→ 复制 data.gdb 与 wal/
> 整体 → 恢复到空目录打开;不支持在线热拷贝;只拷 data.gdb 会丢失最后检查点
> 之后的提交,文档必须警告。

即：**备份单位是整个数据目录（`data.gdb` + `wal/`），不是单个 `data.gdb` 文件**。
`geekdb.lock` 是 flock 锚点、不是数据，拷不拷都不影响恢复（第 3 节）。

## 2. 离线备份流程（实测）

前提：**没有别的进程正打开这个目录**。单进程独占锁（`flock`）意味着备份工具
`geekdb checkpoint` 与任何 `geekdb v1` 一样，要先拿到锁；拿不到就 `DatabaseBusy`（第 2.3 节）。
推荐流程：`geekdb checkpoint DIR`（显式四阶段检查点，收敛 WAL）→ 命令退出 0（进程已关闭）
→ `cp -a DIR DIR-backup`。

### 2.1 检查点 + 整目录拷贝，副本可开、可续写，原库不受影响

```text
$ geekdb checkpoint /tmp/opencode/iso5/bk/shop
checkpoint complete
data.gdb: 36864 bytes
wal: 53420 bytes in 1 segment(s)
exit=0
$ cp -a /tmp/opencode/iso5/bk/shop /tmp/opencode/iso5/bk/shop-backup
$ geekdb v1 /tmp/opencode/iso5/bk/shop-backup -c "SELECT COUNT(id) FROM orders"
| 200 |                      # 副本完整读到基线 200 行
exit=0
$ geekdb v1 /tmp/opencode/iso5/bk/shop-backup -c "INSERT INTO orders VALUES (300, 'zip', 7)"
1 row(s) affected            # 副本可续写
exit=0
$ geekdb v1 /tmp/opencode/iso5/bk/shop-backup -c "SELECT id FROM orders WHERE id = 300"
| 300 |
exit=0
$ geekdb v1 /tmp/opencode/iso5/bk/shop -c "SELECT COUNT(id) FROM orders"
| 200 |                      # 原库不受副本续写影响（各持各的目录与锁）
exit=0
$ geekdb v1 /tmp/opencode/iso5/bk/shop -c "SELECT id FROM orders WHERE id = 300"
(0 rows)
exit=0
```

`geekdb checkpoint`（实现 `src/cli/tools.rs:349-413`）打开库、跑一次
`run_checkpoint`（四阶段，`src/v1/checkpoint.rs:298-343`）、关闭，再打印
`data.gdb` 与 `wal/` 的真实字节数（`directory_sizes`，`tools.rs:416-454`）。
退出 0 即代表“进程已关闭、磁盘是一致集”，这时 `cp -a` 才是安全备份。
SQL `CHECKPOINT` 与 `geekdb checkpoint` 子命令等价（后者额外回显大小，备份更直观）。

### 2.2 检查点把 WAL 收敛进 data.gdb（备份体积可控）

检查点阶段 A 把全部已提交脏页刷进 `data.gdb`，阶段 D 回收**所有记录 lsn ≤
checkpoint_lsn 且非当前段**的旧段（`wal-checkpoint.md` §3–§4）。因此“检查点后整目录拷贝”
的 `wal/` 通常只剩当前段；反复检查点不会让备份无限膨胀。回收与重启完整性的字节级
实测见 [format-and-migration.md](format-and-migration.md) §4（`wal_segment_bytes=4096`
下 7 段检查点后只剩 1 段、重开数据不丢）。**当前段永不回收**，所以检查点后 `wal/`
不为空是正常现象，不是“没刷干净”。

### 2.3 别的进程持锁时，备份工具同样被拒（实测）

```text
# 探针 hold 打开 lockshop 并睡 4s（持 flock），期间跑 checkpoint 子命令
$ geekdb checkpoint /tmp/opencode/iso5/bk/lockshop
error: cannot open v1 database in '/tmp/opencode/iso5/bk/lockshop': database busy: another process holds the exclusive lock
exit=1
# hold 释放后
$ geekdb checkpoint /tmp/opencode/iso5/bk/lockshop
checkpoint complete
data.gdb: 16384 bytes
wal: 32960 bytes in 1 segment(s)
exit=0
```

`geekdb v1` 去开一个正被占用的目录 likewise `DatabaseBusy`（exit 1），三种触发方式
（探针持锁 / 外部 `flock -x` 持锁 / 后台 CLI 正在灌数）的实测见
[isolation-and-limits.md](isolation-and-limits.md) §4。**结论：备份前必须确认目录无人打开**；
`DatabaseBusy` 不会损坏数据，原进程不受影响。

## 3. 恢复到空目录（实测）

把备份的 `data.gdb` 与 `wal/` 放进一个**空目录**即可打开；`geekdb.lock` 会被自动重建。

```text
$ mkdir -p /tmp/opencode/iso5/bk/restore
$ cp /tmp/opencode/iso5/bk/shop/data.gdb /tmp/opencode/iso5/bk/restore/data.gdb
$ cp -a /tmp/opencode/iso5/bk/shop/wal   /tmp/opencode/iso5/bk/restore/wal
$ ls -a /tmp/opencode/iso5/bk/restore
.  ..  data.gdb  wal                 # 没有 geekdb.lock
$ geekdb v1 /tmp/opencode/iso5/bk/restore -c "SELECT COUNT(id) FROM orders"
| 200 |
exit=0
$ geekdb v1 /tmp/opencode/iso5/bk/restore -c "INSERT INTO orders VALUES (400, 'new', 9)"
1 row(s) affected
exit=0
$ geekdb v1 /tmp/opencode/iso5/bk/restore -c "SELECT id FROM orders WHERE id = 400"
| 400 |
exit=0
$ ls -a /tmp/opencode/iso5/bk/restore
.  ..  data.gdb  geekdb.lock  wal    # 打开时自动重建了 0 字节锁文件
exit=0
```

恢复入口就是 `Database::open`（`src/v1/mod.rs:88-114`）：拿 flock → `checkpoint::recover`
（`src/v1/checkpoint.rs:169-285`）读 page 0、扫 `wal/` 重放、截尾、修 freelist、回写 meta →
内核就绪。**恢复是幂等的纯页重放**（整页后像按 lsn 升序覆盖写），同一副本反复打开结果一致。
恢复算法逐步口径见 [format-and-migration.md](format-and-migration.md) §5。

## 4. WAL 对恢复完整性的影响（核心警告）

v1 是 **no-steal / no-force** 缓冲池 + 页级增量 redo WAL（`wal-checkpoint.md` 抬头）：

- **no-force**：提交只把整页后像写进 WAL 并 `sync_all`（`session.rs:510-538`），
  **不立即刷 data.gdb**。脏页留在池里，等检查点（阶段 A）或**下一次打开时的重放**才落主文件。
- **no-steal**：未提交页绝不写进 data.gdb，所以恢复只需 redo、无需 undo。

后果：**`data.gdb` 单独一份不等于最新已提交状态**。检查点之后、尚未被重放/再检查点的提交
只存在于 `wal/`。只拷 `data.gdb` 会丢这些提交。

### 4.1 只拷 data.gdb 丢提交（干净副本实测，提交后不再重开）

```text
# 基线：建表 + 200 行 + checkpoint
$ geekdb checkpoint .../bk2/shop
checkpoint complete
data.gdb: 36864 bytes
wal: 53420 bytes in 1 segment(s)
$ md5sum .../bk2/shop/data.gdb
f4bd615a583ccf7d580933f10cdb7ebb  .../bk2/shop/data.gdb
# 提交 id=300（此后不再重开 shop）
$ geekdb v1 .../bk2/shop -c "INSERT INTO orders VALUES (300, 'zip', 7)"
1 row(s) affected
$ md5sum .../bk2/shop/data.gdb
f4bd615a583ccf7d580933f10cdb7ebb  .../bk2/shop/data.gdb   # 主文件 md5 不变（no-force）
$ ls -l .../bk2/shop/wal
-rw------- 1 root root 57560 ... wal-000001.log          # WAL 53420 → 57560（+4140）
# 只拷 data.gdb
$ cp .../bk2/shop/data.gdb .../bk2/data-only/data.gdb
$ geekdb v1 .../bk2/data-only -c "SELECT id FROM orders WHERE id = 300"
(0 rows)                                                  # id=300 丢了
exit=0
$ geekdb v1 .../bk2/data-only -c "SELECT COUNT(id) FROM orders"
| 200 |
exit=0
# 整目录副本（含 wal/）
$ cp -a .../bk2/shop .../bk2/full
$ geekdb v1 .../bk2/full -c "SELECT COUNT(id) FROM orders"
| 201 |                                                   # id=300 完整
exit=0
```

**警告（冻结口径要求写明）：只拷 `data.gdb` 会丢失最后一次检查点之后、尚未落主文件的提交。
备份必须整目录（`data.gdb` + `wal/`）一起拷。**

### 4.2 重开会把 WAL 待提交重放进 data.gdb（materialization，实测）

`checkpoint::recover` 步骤 3e 对 `lsn > start_lsn` 的 Commit **逐页写回 data.gdb 并 sync**
（`checkpoint.rs:205-228`、:259）。所以**任何一次打开都会把 WAL 里待落的提交固化进主文件**，
即使没做检查点：

```text
# full 副本在 4.1 中已被打开过一次（重放 id=300）
$ md5sum .../bk2/shop/data.gdb .../bk2/full/data.gdb
f4bd615a583ccf7d580933f10cdb7ebb  .../bk2/shop/data.gdb   # 从未重开 → 旧
66d9fcc1269ee38ad27a6a56195895be  .../bk2/full/data.gdb   # 重开过 → 已含 id=300
$ cp .../bk2/full/data.gdb .../bk2/full-data-only/data.gdb
$ geekdb v1 .../bk2/full-data-only -c "SELECT COUNT(id) FROM orders"
| 201 |                                                   # 重开过的副本，单拷 data.gdb 也含 id=300
exit=0
```

这解释了为什么“单拷 data.gdb 是否丢数据”**取决于拷贝前有没有重开/检查点把它固化**。
**不要依赖这个副作用做备份**：正确流程仍是 §2 的“检查点（或关闭）后整目录拷贝”。
（[quickstart.md](quickstart.md) §7 的 `(0 rows)` 转录正是“提交后未重开就单拷”的情形，与本节一致。）

### 4.3 WAL 残尾截断：最后一笔不完整提交被丢弃（实测）

恢复只允许**最后一段**有物理残尾，截到最后一条完整记录边界（`wal-checkpoint.md` §5f；
`WalV1::scan`）。在干净副本上人为截断 WAL 尾部：

```text
# 干净副本（id=300 只在 WAL，未重开）：wal 57560 B / 4 记录 / 末记录 4140 B
$ truncate -s -100 .../bk2/torn/wal/wal-000001.log     # 截成 57460，末记录残缺
$ geekdb v1 .../bk2/torn -c "SELECT COUNT(id) FROM orders"
| 200 |                                                # 残缺的 id=300 提交被丢弃
exit=0
$ geekdb v1 .../bk2/torn -c "SELECT id FROM orders WHERE id = 300"
(0 rows)
$ ls -l .../bk2/torn/wal
-rw------- 1 root root 53420 ... wal-000001.log        # 恢复后截回完整边界 53420
$ geekdb v1 .../bk2/torn -c "INSERT INTO orders VALUES (301, 'after', 8)"
1 row(s) affected                                      # 可续写
exit=0
# 按完整记录边界截断（-4140）：同样丢最后一笔，且无损坏错误
$ truncate -s -4140 .../bk2/torn2/wal/wal-000001.log
$ geekdb v1 .../bk2/torn2 -c "SELECT COUNT(id) FROM orders"
| 200 |
exit=0
```

口径：**残缺尾记录 = 该提交从未完整 `sync_all`**，恢复后“该事务不存在”
（`wal-checkpoint.md` §2）；已完整落盘的提交不受影响。截断是恢复的正常动作，不是损坏。

### 4.4 完整记录/段损坏 → 明确失败，绝不静默（实测）

与残尾截断不同，**完整 WAL 记录损坏、段序号缺失、数据页损坏都明确报错、退出 1、不改动文件**
（R04；`wal-checkpoint.md` §5、`api.md` §2）：

```text
# 完整 WAL 记录 payload 比特翻转（副本，末记录内偏移 len-2000）
$ geekdb v1 .../bk/badwal -c "SELECT COUNT(id) FROM orders"
error: cannot open v1 database in '.../bk/badwal': WAL corrupted: checksum mismatch: stored 0x1f7788e9, computed 0x428de318
exit=1
$ md5sum -c .../bk/badwal.md5
.../bk/badwal/wal/wal-000001.log: OK                    # 拒绝前后文件逐字节一致

# 段序号缺失（wal_segment_bytes=4096 造出 7 段，删 wal-000003.log）
$ geekdb v1 .../bk/segs -c "SELECT COUNT(id) FROM s"
error: cannot open v1 database in '.../bk/segs': WAL corrupted: wal segment sequence gap: 2 -> 4
exit=1

# meta 页（page 0）比特翻转 → 打开即失败
$ geekdb v1 .../bk/badmeta -c "SELECT COUNT(id) FROM orders"
error: cannot open v1 database in '.../bk/badmeta': page corrupted: checksum mismatch: stored 0x6D5DCD68, computed 0x80A1DBB1
exit=1
$ md5sum -c .../bk/badmeta.md5
.../bk/badmeta/data.gdb: OK

# 叶子页（page 1）比特翻转 → 打开成功（恢复不读该页），读到该页时失败
$ geekdb v1 .../bk/badleaf -c "SELECT COUNT(id) FROM orders"
error: -c: page corrupted: page 1: checksum mismatch: stored 0x13567189, computed 0x4718C0CE
note: the kernel refused to read damaged storage; nothing was repaired and the run aborted
exit=1
```

要点：**meta/被重放页损坏在打开时暴露；普通数据页损坏在首次读到该页时暴露**
（`read_page` 强制校验，`pager.rs:307-336`）。两者都 `PageCorrupted`/`WalCorrupted`
明确失败，不“尽力读回”、不静默跳过。字节级损坏对照另见
[format-and-migration.md](format-and-migration.md) §5。

## 5. 崩溃边界：进程中断 ≠ 真实掉电

**诚实声明（冻结口径，必须随验收记录保留）**：v1 的崩溃恢复验证全部是**进程中断**
（failpoint `std::process::abort()` / `kill -9`），**不等价于真实掉电 / 内核崩溃**。
进程中断时用户态代码在指定指令处消失，但已 `write()` 的字节仍留在 page cache、内核不会丢；
真实掉电涉及 write 重排、掉盘、`fsync` 语义被违反，需要 dm-flakecow / QEMU 电源故障 /
坏线注入才能验证，**不在本轮证据内**。该声明写在 `tests/v1_recovery.rs` 文件头 :9–15、
`spec/v1/wal-checkpoint.md` §5（“恢复不区分进程中断与真实掉电……文档必须写明未做真实掉电验证”）、
`spec/PRODUCT_REQUIREMENTS_V1.md` R04 与 `DEVELOPMENT_PLAN.md` 验收节。

### 5.1 六个中断边界 × 每边界 20 固定种子（R04，本轮实跑）

`tests/v1_recovery.rs`：`r04_crash_boundary_recovery_matrix`（6 边界
`v1_wal_mid_write` / `v1_wal_after_sync` / `v1_pager_mid_flush` /
`v1_checkpoint_after_flush` / `v1_checkpoint_after_publish` / `v1_checkpoint_before_delete`，
种子基址 `0x0400_0000`，每边界 20 个，共 120 次独立子进程 SIGABRT）+
`r04_explicit_corruption_failures`（完整页/记录比特翻转 → 明确失败）。本轮实跑：

```sh
cargo test --test v1_recovery --features failpoints
# exit 0，3 passed / 0 failed / 0 ignored，finished in 40.60s
```

每次崩溃后用新进程断言：已确认提交全可见、未提交不可见、可续写再恢复
（`wal-checkpoint.md` §6）。这是**进程中断**矩阵，不是掉电矩阵。

### 5.2 手工 kill -9 实测（进程中断的另一面）

```text
# autocommit 批量写进行到一半 kill -9（20000 行脚本，1s 后杀）
$ kill -9 <pid>; wait <pid>
kill9_wait_exit=137
$ geekdb v1 .../bk/killdb -c "SELECT COUNT(id) FROM race_t"
| 285 |                       # 已完整提交的 285 行可见；在途/残缺尾被截断（前缀行数随杀进程时机浮动）
exit=0
$ geekdb v1 .../bk/killdb -c "INSERT INTO race_t VALUES (99999, 'after-kill')"
1 row(s) affected             # 可续写
$ geekdb checkpoint .../bk/killdb
checkpoint complete
$ geekdb v1 .../bk/killdb -c "SELECT COUNT(id) FROM race_t"
| 286 |                       # 续写 + 检查点后再恢复一致
exit=0

# 显式事务进行到一半 kill -9（id=1 已 autocommit，id=2 在未提交事务里）
$ kill -9 <pid>; wait <pid>
kill9_wait_exit=137
$ geekdb v1 .../bk/killtxn -c "SELECT id, tag FROM k ORDER BY id"
| 1 | committed |             # 只有已提交的 id=1；未提交的 id=2 不可见
exit=0
$ geekdb v1 .../bk/killtxn -c "INSERT INTO k VALUES (3, 'after-kill')"
1 row(s) affected             # 故障不破坏后续事务
exit=0
```

口径与契约一致（`wal-checkpoint.md` §2）：提交记录 `sync_all` 完成前崩溃 → 恢复后该事务不存在；
同步完成后崩溃 → 事务存在。`kill -9` 与 failpoint abort 同属**进程中断**，page cache 存活，
**不能据此宣称通过真实掉电验证**。

## 6. 故障态（faulted）与重开

真实 IO / 提交 / 检查点失败会把内核打入 **faulted**（进程内标志，`session.rs:69-73`）：
此后 `begin` / `commit` / 写语句统一 `DatabaseFaulted`，读路径仍可见最后已提交状态；
**不自动解除，需重新 `Database::open`**（重开跑恢复并按 WAL 裁定）。触发点与 Display 文本
（`database faulted: writes rejected after WAL sync failure`，`src/error.rs:64-66`）的代码级
清单见 [api-examples.md](api-examples.md) §7。faulted 是进程内状态，**不影响磁盘备份**：
重开（或把目录拷到别处打开）会重新恢复。仅靠公开 API 无法稳定触发真实 IO 失败，
故该节状态影响是代码级结论，本文不伪造 faulted 实测。

## 7. 不支持 / 已知限制（照实说）

| 限制 | 说明与依据 |
| --- | --- |
| **不支持在线热拷贝** | 冻结口径 `api.md` §5。`data.gdb` 与 `wal/` 不是一个原子快照：写者活动期拷贝可能配到“写一半的 WAL / 正在回收的段”。`flock` 是**按 inode** 的进程锁，`cp` 出的副本是新 inode，引擎无法阻止你打开一个在线副本——一致性责任在操作者，必须走 §2 离线流程 |
| 不支持跨进程多写者 | 单进程独占，第二进程 `DatabaseBusy`（`storage-format.md` §1；isolation-and-limits §4）。多进程访问建议各持一份目录拷贝 |
| 无时间点恢复（PITR）/ 增量备份工具 | 只有“整目录离线拷贝 + 打开时 redo”。没有 `BACKUP`/`RESTORE` SQL、没有按 LSN 恢复到任意时刻的能力 |
| v0.1 引擎不拒绝 v1 目录 | **已知跨版本缺陷（未修）**：legacy 入口可在 v1 目录另建 `geekdb.wal` 各写各的（[spec-matrix.md](spec-matrix.md) R16 缺口 2、[format-and-migration.md](format-and-migration.md) §2 实测）。**一个数据目录只属于一个引擎版本**，备份/恢复不要混用入口 |
| 备份不校验副本一致性 | `cp` 本身不做页/WAL 校验；副本是否可用以“能否打开 + 恢复是否报损坏”为准（§4.4）。建议备份后在副本上跑一次 `SELECT COUNT` 与显式 `CHECKPOINT` 复核 |
| 真实掉电未验证 | 见 §5。R04 只覆盖进程中断边界 |

## 8. 复核脚本与验证记录

### 8.1 重建主要场景（仓库外临时目录）

```bash
cargo build --release
BIN=./target/release/geekdb
D=/tmp/opencode/iso5/bk2; rm -rf $D; mkdir -p $D
# 基线：建表 + 200 行（qs-load.sql 见 quickstart.md §2）+ 检查点
$BIN v1 $D/shop -c "CREATE TABLE orders (id BIGINT PRIMARY KEY, customer TEXT NOT NULL, amount BIGINT NOT NULL CHECK (amount > 0))"
$BIN v1 $D/shop --file qs-load.sql
$BIN checkpoint $D/shop
md5sum $D/shop/data.gdb
$BIN v1 $D/shop -c "INSERT INTO orders VALUES (300, 'zip', 7)"   # 提交后不再重开
md5sum $D/shop/data.gdb                                          # 与上一行相同（no-force）
mkdir -p $D/data-only && cp $D/shop/data.gdb $D/data-only/data.gdb
$BIN v1 $D/data-only -c "SELECT id FROM orders WHERE id = 300"   # (0 rows)
cp -a $D/shop $D/full
$BIN v1 $D/full -c "SELECT COUNT(id) FROM orders"                # 201
# 残尾截断 / 损坏 / 缺段 / kill -9 见第 4–5 节字面命令
```

### 8.2 本轮验证记录（2026-12-03，本工作区实测）

| 命令 / 步骤 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo build --release` | 0 | Finished，5.35s |
| `cargo test --test v1_release`（派单字面命令） | **101** | **失败**：`no test target named 'v1_release'`。冻结 QA 目标不存在（spec-matrix R16/§18），如实记录，不以其它测试冒充 |
| `cargo test --test v1_recovery --features failpoints`（R04 冻结命令） | 0 | 3 passed / 0 failed，40.60s（6 边界 × 20 种子 + 损坏拒绝） |
| `cargo test --test v1_concurrency_acceptance`（R05/R06/R14 实际 QA） | 0 | 16 passed / 0 failed，86.63s（隔离/锁/资源生命周期，详见 isolation-and-limits §2/§9） |
| §2 检查点 + 整目录拷贝 + 副本续写 + 原库复核 | 逐条 0 | 副本基线 200、续写 id=300 可见；原库 200 不受影响 |
| §2.3 / §4.4 持锁拒绝、WAL/页损坏、缺段 | 逐条 1 | `DatabaseBusy` / `WalCorrupted` / `PageCorrupted`，文件 md5 不变 |
| §3 空目录恢复（只带 data.gdb+wal/）+ 续写 | 逐条 0 | 200 → 续写 400 可见，锁文件自动重建 |
| §4.1 只拷 data.gdb（干净副本） | 0 | id=300 `(0 rows)`、COUNT 200（丢提交警告成立） |
| §4.2 重开 materialization | 0 | 重开过的副本 data.gdb md5 改变、单拷也含 201 |
| §4.3 残尾截断（-100 / -4140）+ 续写 | 0 | 末笔不完整提交丢弃、COUNT 200、可续写 301 |
| §5.2 kill -9 autocommit / 显式事务 | 137（被杀）/ 重开 0 | 已提交前缀 285→286 可见；未提交 id=2 不可见；可续写 |

原始转录与探针都在仓库外 `/tmp/opencode/iso5/`（`backup-experiments.log`、
`backup-clean.log`、`probe/`），不进 Git。本文只证明所列命令在当前 HEAD 可复现；
R01–R16 的最终验收状态以 [spec-matrix.md](spec-matrix.md) 与
`spec/v1/acceptance-map.md` 为准。