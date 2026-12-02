# GeekDB v1 独立验收设计(R01–R16)

> 岗位:SQL 测试工程师(QA,独立测试岗)
> 交付物:`spec/v1/independent-acceptance.md`
> 依据:`spec/PRODUCT_REQUIREMENTS_V1.md`、`DEVELOPMENT_PLAN.md`、
> `spec/v1/`(冻结架构契约)、`spec/v1/acceptance-map.md`;v0.1 继承语义仅引用
> `spec/semantics.md` 第 3 节等冻结条款。
> 状态:**本文只交付验收设计;R01–R16 均未验证**。任何“通过”结论必须由后文规定的
> 真实命令、退出码与实测输出支撑,不能由本文或实现声明代替。

## 0. 权威、边界与独立性声明

1. 本文不是产品规格,不新增、删除、改号或降级 R01–R16,也不改动任何冻结契约或
   `src/` 实现。产品要求与本文冲突时,以 `spec/PRODUCT_REQUIREMENTS_V1.md` 为准;
   测试入口、命令与门禁以 `spec/v1/acceptance-map.md` 为唯一名单。
2. 本文的预期从产品规格和冻结契约独立推导,不从实现代码、实现结果或既有测试通过记录
   反推。测试中的期望值、边界和失败条件必须由 QA 手写;禁止把实现输出抄成断言。
3. 本文覆盖 v0.1 之后新增的全部产品范围。v0.1 的“数据全驻内存、无 JOIN/索引/并发、
   无 ORDER BY/聚合/子查询”等历史范围限制**不再约束 R01–R16**,任何把这些能力降为
   TODO、跳过或标记不适用的行为均判验收失败。
4. v0.1 的代码、测试、验收记录与 Git 历史保留为历史回归。R01–R16 的独立验收不得
   删除、改写或削弱 v0.1 既有断言;M4 仍须运行既有全量回归。
5. 本文新增测试入口和实现建议时,必须保持公开 API 验收不依赖私有函数(R12);
   测试可以按冻结字节格式独立解析磁盘/WAL,但不得复用产品内部实现来生成期望值。

## 1. 通用验收规则

### 1.1 PASS 的证据口径

每个 R 项的 PASS 至少同时具备:

- 本文规定的定向命令真实执行,进程退出码为 0;
- 测试输出给出用例数、失败数、跳过期数,且没有与本项相关的 ignored/skipped;
- 固定种子、数据规模、阈值实测值和关键断言失败信息可复现;
- 记录执行时间、机器标识、git 提交 SHA、构建 profile、rustc/cargo 版本;
- 失败用例保留在测试代码与提交历史中,不得删除断言、缩减输入、降低阈值、忽略返回
  错误或把失败包装为通过。

单个测试文件通过不等于 R 项通过:必须覆盖本节列出的全部可证伪场景。未实际运行的
检查只能写“未验证”,不得写“通过”。

### 1.2 固定种子与可重放

- 所有随机数据、插入顺序、SQL 生成、故障注入与并发调度都由源码中的固定主种子派生;
  禁止使用系统时间、未播种随机数或依赖机器熵的断言。
- 默认运行必须完全固定;允许通过环境变量覆盖单个复现用例,但默认命令必须重放相同
  场景。失败消息必须打印“主种子 + 用例序号/子种子 + 最小 SQL 或操作序列”。
- 同一命令连续重放应产生相同逻辑结果。并发类测试允许线程交错不同,但判定必须基于
  事件历史/最终状态而不是某次固定交错;固定种子只固定调度倾向与操作序列。

### 1.3 数据规模与“用户载荷”口径

- `MiB = 1024 × 1024` 字节,`KiB = 1024` 字节。
- “用户载荷”按插入行中用户提供的 `payload` 文本的 UTF-8 字节总和计算,不把页头、
  B+Tree 键、JSON 包装、索引或 WAL 开销计入下限。这样可以防止用存储开销冒充用户数据。
- 规范数据表 `F_BULK(id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)`:
  - R01 使用 1500 字节 ASCII 确定性 payload,`id` 从 1 连续递增,至少 180000 行,
    用户载荷 ≥ 270000000 字节(>256 MiB);
  - R03 使用同一表,至少 70000 行,用户载荷 ≥ 105000000 字节(>100 MiB);
  - payload 由固定种子按确定性算法生成,测试父进程独立计算行数与逐行校验和。
- 大规模数据由测试父进程预生成到临时文件;被测子进程按批流式读取并执行 SQL,
  不得先在子进程内生成或收集完整数据集(R01)。

### 1.4 资源测量方式

- RSS 使用 Linux `/proc/<被测进程 pid>/status` 的 `VmHWM`(峰值 RSS),单位 KiB。
  测试父进程以固定间隔轮询,被测子进程在完成工作负载后、退出前再从
  `/proc/self/status` 自读一次并输出;两处都必须不超过阈值,取较大者作为判定值。
- 测量对象是执行数据库操作的子进程;父进程中生成数据、编译、比对结果的测试驱动
  不计入被测进程 RSS。子进程不得承担全量数据生成。
- 为避免进程过快退出导致采样缺失,子进程完成工作负载后在控制管道上阻塞,父进程
  读取最终 `VmHWM` 后再放行退出;未读取到有效样本判测试失败,不得以 0 或缺失值通过。
- R15 的延迟/吞吐由被测子进程用单调时钟测量公开 API 调用,输出原始样本;父进程按
  最近秩法计算 p50/p95:`index = ceil(p × N) - 1`(排序后,0 基)。不得写死测量结果。

### 1.5 测试环境与文件隔离

- 每个用例在系统临时目录创建唯一数据目录,目录名含测试名、进程号、计数器和随机
  nonce;用例结束递归删除。仓库工作树不得出现运行时数据库、WAL、`target/` 临时数据或
  测试日志。
- 测试不得读取凭据、用户主目录配置、原始 CSV 或仓库外数据;不访问网络。R13 仅调用
  本机 `python3` 标准库 `sqlite3` 作为外部对照。
- 需要第二进程的用例使用 `env!("CARGO_BIN_EXE_...")` 或显式构建出的测试子进程,
  不用线程伪装进程边界;进程锁、崩溃与 DatabaseBusy 场景必须真实跨进程。

### 1.6 反作弊与范围保护

- 产品内核不得包装 SQLite/DuckDB 等第三方数据库;`src/` 与依赖中不得出现以第三方
  数据库承担查询/存储的代码。SQLite 只能作为 R13 的独立 oracle,由 Python 在测试侧
  调用,不进入产品构建。
- 不得用文档声明代替可执行断言;不得只检查进程不崩溃而不检查数据、隔离与错误分类。
- 除 R15 明确 `#[ignore]`(由规定命令显式运行)外,验收测试不得 ignored/skipped。
  Python 缺失、平台不支持等环境问题必须让测试失败并记录原因,不能静默跳过。
- 不得降低本文阈值或缩小数据规模;若确需变更,只能由协调者按冻结契约变更流程处理,
  QA 不得自行放宽。

### 1.7 状态词

- `未验证`:设计已存在,规定命令尚未实际运行或证据不完整。
- `失败`:规定命令非 0、断言失败、数据不一致、超时或环境阻断;失败测试保留。
- `通过`:规定命令退出码 0,且本文全部场景有实测证据。
- 本文交付时全部 R 项为 `未验证`。

## 2. 独立核对总表

下表把 R01–R16 的可证伪场景、数据规模、故障点、隔离预期、方言差异与资源测量位置
集中列出;详细设计见第 3 节对应条目。“方言”仅 R13 需要与外部 oracle 对齐,其余 R 项
按冻结 v1 语义自行断言。

| R | 可证伪核心 | 数据规模 | 故障/边界点 | 隔离/事务预期 | 方言/对照 | 资源测量 |
|---|---|---|---|---|---|---|
| R01 | 256 MiB 载荷下插入+分页扫描全部行且峰值 RSS 有界 | ≥256 MiB 用户载荷,180000 行 | 8 MiB 池、分批提交、流式扫描 | 子进程独立;无完整数据集常驻 | 不涉及 | /proc VmHWM ≤128 MiB |
| R02 | 10 万行 B+Tree 索引结构、分裂/删除重用/范围/重启一致;主键查找页读 <全扫 5% | 100000 行 | 根分裂、空页回收、重启 | 持久化索引,重启后一致 | 不涉及 | ExecStats.pages_read 比值 |
| R03 | 100 MiB 基线更新一行新 WAL <1 MiB;检查点回收旧段不丢数据 | ≥100 MiB 用户载荷,70000 行;额外 ≥64 表 | 反复检查点、段删除、重启 | 已提交可见,未提交不可见 | 不涉及 | WAL 字节差、记录页数 |
| R04 | 6 个中断边界×≥20 种子;提交/未提交可见性;损坏明确失败 | 每种子确定性小库,至少数百行/多次更新 | WAL 写中/同步后、脏页刷盘、检查点 A/B/C/D | 已确认提交持久;未提交不可见;可续写 | 不涉及 | 记录子进程与文件证据 |
| R05 | ≥8 会话真多线程;serializable、串行写者;无脏读/丢失更新/write skew | ≥8 会话,固定线程数 | 读者与写者闩竞争、lock_timeout | 读者不因写者 BEGIN 被整体拒绝;读者快照一致 | 不涉及 | 线程/会话记录,不测 RSS |
| R06 | 有界 LockTimeout、Drop 回滚、第二进程 DatabaseBusy、错误后事务可用 | 8 线程压力 + 1 MiB 池 ResourceLimit | 锁等待、会话/事务丢弃、资源耗尽、第二进程 | 无死锁;错误不污染后续事务 | 不涉及 | 锁等待时长上界 |
| R07 | 四类型/约束/DDL;多行语句原子回滚 | 覆盖每个约束的固定小表 | 约束冲突中途失败 | 语句回滚、事务保持;DDL 随事务提交/回滚 | 不涉及 | 不涉及 |
| R08 | INNER/LEFT、别名、ON/WHERE、重复列消歧、三表独立预期 | 固定三表夹具 | 空表、NULL 连接键、ON 伪/NULL | 无并发要求;结果集独立手写 | 不涉及 | 不涉及 |
| R09 | 五聚合/GROUP/HAVING/DISTINCT/多列排序/LIMIT;空集/NULL/溢出/类型 | 固定小表含 NULL、负数、重复 | 空集、全 NULL、SUM 溢出、非法 LIMIT | 语句错误原子回滚 | 不涉及 | 不涉及 |
| R10 | 标量/IN/EXISTS 非相关子查询;三值逻辑;算术错误;参数;相关拒绝 | 固定小表 | 0/多行标量、NULL 集合、溢出/除零 | 相关子查询 Unsupported,无执行副作用 | 不涉及 | 不涉及 |
| R11 | EXPLAIN 算子与所选索引;谓词/投影下推;ExecStats 页/行数 | 100000 行索引表 | 索引/全扫对照、EXPLAIN 不改状态 | 只读计划,不执行 | 不涉及 | ExecStats.pages_read/rows |
| R12 | 公开 API 多会话/prepare/bind/流式/错误分类;样例真实运行 | 多会话 + 10 万行流式 | 参数错误、流提前丢弃、重启 | 多会话、跨重启;不得私有函数 | 不涉及 | R15 承接流式内存测量 |
| R13 | ≥1000 固定种子 SQL 与 Python sqlite3 结果/错误类别差分 | 1200 用例,固定主种子 | 失败最小种子、DDL/DML/约束错误 | 每用例隔离库 | D1–D10 冻结清单,不得扩大 | 不涉及 |
| R14 | ≥10000 步状态机对照模型;并发历史检验隔离语义 | 10000 步 + 8 会话固定种子历史 | 回滚/重启/事务错误、LockTimeout | serializable 串行写者;无脏读/丢失更新 | 不涉及 | 记录步数/历史事件 |
| R15 | release 5 类负载各≥3 轮,记录机器/延迟/吞吐/RSS/DB/WAL | 100000 行固定负载 | 每类负载实测;R01/R02/R03 硬门槛复断言 | 8 并发会话 | 不涉及 | p50/p95、吞吐、VmHWM、文件大小 |
| R16 | 空目录构建、样例/重开、v0.1 拒绝/迁移、备份、格式、文档、无 TODO | 空目录 + 迁移/备份数据集 | 旧格式、未知版本、损坏、只拷 data.gdb | 单进程独占;格式显式拒绝 | 不涉及 | 记录构建与流程证据 |

## 3. R01–R16 详细验收设计

### R01 有界内存页式存储与缓冲池

- 测试入口:`tests/v1_storage_acceptance.rs` + `src/bin/v1_load.rs`;
  命令:`cargo test --release --test v1_storage_acceptance`。
- 数据与驱动:父进程用固定数据种子生成 180000 行、每行 1500 字节 payload 的
  行式 SQL 批次文件(至少 270000000 字节用户载荷),文件每行是一批量参数化/多行
  INSERT,子进程逐行读取执行,禁止把整份文件读入内存。子进程配置
  `buffer_pool_bytes = 8 MiB`。
- 可证伪场景:
  1. 子进程分批自动提交插入全部行;每批提交成功后父进程记录批次号,最终行数必须等于
     父进程独立计算值。
  2. 子进程用 `WHERE id > ? ORDER BY id LIMIT ?` 的键集分页流式扫描全部行,逐页校验
     id 连续、payload 长度与校验和,分页大小固定且不得一次性收集所有行;父进程比对
     独立 manifest 的总行数与滚动校验和。
  3. 子进程结束后,父进程另起扫描/重开路径再次校验全部行,确认数据确已持久化。
  4. 父进程在插入与扫描期间每 10 ms 读 `/proc/<pid>/status` 的 `VmHWM`;子进程完成
     后阻塞在控制管道上,父进程读取最终 `VmHWM` 并与子进程自读值比较,取较大者。
- 独立预期/阈值:
  - 用户载荷总和 ≥ 268435456 字节(256 MiB),实际使用 ≥270000000 字节;
  - 被测子进程峰值 RSS ≤ 131072 KiB(128 MiB),超出即失败;
  - 扫描返回行数等于插入行数,校验和相等;
  - 子进程不得因完整数据集常驻而逼近载荷总量;RSS 阈值是硬门槛,不是参考值。
- 失败判定:插入失败、行数/校验和不一致、缺采样、任一 `VmHWM` >128 MiB、子进程
  未使用 8 MiB 配置或把数据生成放进子进程,均判 R01 失败。
- 资源测量:仅计子进程;父进程生成器与测试框架内存不计入。

### R02 持久化 B+Tree 主键与二级索引

- 测试入口:`tests/v1_btree.rs`、`tests/v1_storage_acceptance.rs`;
  命令:`cargo test --test v1_btree && cargo test --release --test v1_storage_acceptance`。
- 数据与夹具:`F_BTREE(id BIGINT PRIMARY KEY, uniq BIGINT UNIQUE, grp BIGINT,
  payload TEXT)`,至少 100000 行;按固定种子生成的随机排列插入,迫使叶子/内部页分裂
  并换根。另做一组升序插入作为对照。建非唯一二级索引 `grp` 与唯一索引 `uniq`。
- 可证伪场景:
  1. 分裂与结构:按冻结页格式独立解析 `data.gdb`(不经产品 BTree 内部函数),断言叶子
     键升序、内部页分隔键等于右子树最小键、`right_sibling` 链完整、树高/叶子数 >1。
  2. 唯一索引:重复非 NULL `uniq` 插入/更新报 `UniqueViolation` 且表内容不变;多个
     NULL 允许;重启后仍拒绝重复值。
  3. 删除与重用:删除一个足够大的连续主键区间,读 meta 断言 `freelist_count` 增加;
     再插入同规模数据,断言分配复用了至少一个 freed 页(文件页数增长小于插入页数),
     且删除后不存在悬挂索引条目。
  4. 范围扫描:覆盖空范围、单键、首/尾、闭/开边界、非唯一键重复值;结果按 key 升序,
     与独立预期集合相等。
  5. 重启一致:关闭并重开后,全表扫描行多重集、1000 个固定抽样主键查找、二级索引范围
     查询与重启前一致;EXPLAIN 仍显示相应索引扫描。
  6. 页读阈值:同一 100000 行表,测量一次全表扫描的 `ExecStats.pages_read`(口径见
     sql.md 第 7 节),再对 1000 个固定随机主键执行等值查找。每个查找必须走
     `IndexScan(PrimaryKey)`;断言 `max(查找 pages_read) × 20 < 全表扫描 pages_read`,
     即严格少于 5%,并记录 min/median/p95/max 与全扫页数。
- 失败判定:任一结构不变量不成立、索引结果与行扫描不一致、重启后不一致、任一查找
  比值不满足、或删除后未回收页,均判失败。阈值不得按实现调整。

### R03 增量 WAL、检查点与安全回收

- 测试入口:`tests/v1_wal.rs`、`tests/v1_checkpoint.rs`、
  `tests/v1_storage_acceptance.rs`;
  命令:`cargo test --test v1_wal --test v1_checkpoint && cargo test --release --test v1_storage_acceptance`。
- 数据与夹具:`F_BULK` 至少 70000 行、payload ≥100 MiB;另建至少 64 个含多列的小表,
  使 catalog 树跨多个页。测试配置 `wal_checkpoint_threshold_bytes = 0`(关闭自动检查点),
  基线后显式 `CHECKPOINT`,然后用同一事务协议更新 `F_BULK` 的一行非键列并提交。
- 可证伪场景:
  1. 基线提交后执行显式检查点,记录 `data.gdb` 与 `wal/` 的逐文件字节数;更新一行后,
     新 WAL 总字节差必须 <1048576 字节(1 MiB)。
  2. 用测试侧独立 WAL 解码器按冻结格式解析新增 Commit 记录:记录类型为 Commit、
     checksum 正确、只含本事务脏页;断言 `page_count` 远小于基线总页数,且
     `record_len <1 MiB`。同时遍历 catalog BTree 收集 catalog 页集合,断言该记录不含
     catalog 页(本次更新未做 DDL);这证明没有把整个 Catalog/全库当快照序列化。
  3. 反复执行“更新一行 + 提交 + 检查点”至少 5 轮;每轮后断言:
     - 非当前段中不存在所有记录 lsn ≤ checkpoint_lsn 的段(旧段已回收);
     - 剩余段号连续、无缺号,含 checkpoint 记录的段保留;
     - 当前段保留且可继续追加;
     - 重开后已提交更新全部可见,未提交修改不可见。
  4. 检查点后只保留 data.gdb 的对照实验交给 R16 验证备份警告;R03 只断言按协议同时
     保留 WAL 时重启完整。
- 独立预期/阈值:100 MiB 基线单行更新新增 WAL <1 MiB,记录页数只反映脏页;重复检查点
  后旧段被回收且重启数据完整、无已提交数据丢失。不得每次提交序列化全库或整个 Catalog。
- 失败判定:WAL 增量 ≥1 MiB、记录包含未脏页/catalog 页、旧段未回收、段号断裂、重启
  丢已提交数据、或检查点后退回旧状态,均判失败。

### R04 崩溃和损坏恢复

- 测试入口:`tests/v1_recovery.rs`;
  命令:`cargo test --test v1_recovery --features failpoints`。
- 通用驱动:每个“边界 × 种子”启动真实独立子进程。子进程先执行确定性的基线提交并
  写“已确认提交清单”到独立证据文件(每提交成功后才写),然后执行一个已知的在途事务,
  在指定 failpoint 触发 `abort()`(SIGABRT)。父进程校验 stderr 出现
  `GEEKDB_FAILPOINT:<name>` 且退出信号为 6;未命中 failpoint 判失败,不得算通过。
- 故障边界与种子:6 个边界,每个边界使用同一组固定种子
  `0x04000000 + i, i ∈ [0,20)`,共 120 次,不允许删减:
  - `v1_wal_mid_write`:Commit 记录写入一半;
  - `v1_wal_after_sync`:记录 sync 完成、发布/返回前;
  - `v1_pager_mid_flush`:检查点/淘汰写数据页一半;
  - `v1_checkpoint_after_flush`:检查点阶段 A 后;
  - `v1_checkpoint_after_publish`:阶段 B 发布后、落 meta 前;
  - `v1_checkpoint_before_delete`:阶段 C 后、阶段 D 删除旧段中。
- 每个边界的独立预期(冻结协议):
  - 写中崩溃:在途事务不可见;已确认提交全部可见;残缺尾部若为合法前缀则截断到上一
    完整记录边界,之后可继续写入并再次恢复。
  - 同步后崩溃:该事务按契约“同步完成后、返回前崩溃 → 事务存在”,必须可见;已确认
    提交同样可见;未同步的后续修改不可见。
  - 脏页刷盘/阶段 A 后:WAL 完整,重放后已确认提交全部可见;在途事务不可见。
  - 阶段 B 后/落 meta 前:恢复必须采纳 WAL 中更新的 Checkpoint meta;已确认提交可见。
  - 阶段 C 后/删段中:meta 已推进,剩余 WAL 必须足以恢复;删除可重入,重开后数据完整。
  - 每次重启后都必须能开启新事务、提交、关闭、再次重启并看到该新提交。
- 损坏场景(独立于 20 种子,每个至少 1 个确定性用例):
  - 翻转一个由 catalog/树结构可达的数据页的 payload/头部比特、或篡改 meta
    magic/version/checksum → 打开/读取必须报 `PageCorrupted`,不得静默返回数据;
  - WAL 完整记录 payload/checksum/头部 `record_len` 篡改、中间记录损坏但后续记录
    完整 → `WalCorrupted`,不得跳过坏记录或伪装成截尾;
  - 合法前缀残缺 → 允许截尾恢复,但截断后必须仍可写、可再次恢复。
- 失败判定:任一分支种子未执行、failpoint 未真实触发、已确认提交丢失、未同步的在途
  事务可见(同步后边界按契约必须可见)、损坏被静默吞掉、或重启后不可写,均判失败。
- 限制声明:这些是**进程中断**验证,不是真实掉电验证;R16 文档必须如实写明。

### R05 真实并发会话与明确隔离

- 测试入口:`tests/v1_isolation.rs`、`tests/v1_concurrency.rs`;
  命令:`cargo test --test v1_isolation --test v1_concurrency`。
- 声明:对外语义为 **serializable,串行写者**;写事务持全局排他闩,读事务持共享闩,
  不存在 MVCC/write skew;不实现共享到排他升级。
- 数据与驱动:同一 `Database`(Arc)上至少创建 8 个 `Session`,每个会话由独立 OS 线程
  持有;用 `Barrier` 确保并发启动。所有线程共享测试侧事件日志(带全局单调序号),记录
  BEGIN/BEGIN READ/读值/写值/COMMIT/ROLLBACK/LockTimeout。
- 可证伪场景:
  1. 活动读者不被拒绝:读会话 `begin_read` 后连续 3 次查询;另一会话 `begin` 在读者
     活动期间等待(设置足够大 lock_timeout,如 5 s)。断言读者 3 次查询都成功且看到
     同一已提交快照;写者既不报错也不立即成功,而是在读者结束后获得闩并提交。随后新
     读会话看到写者提交值。
  2. 无脏读:写会话 `BEGIN` 后插入/更新一个可识别值但不提交;第二会话以
     `lock_timeout=0/短超时` 尝试 `begin_read` 或读,必须得到 `LockTimeout`,不能读到
     未提交值;写者提交后新读会话才能看到该值。
  3. 无丢失更新:8 个写线程各执行固定次数的“读-改-写”事务(先读当前值,再按读到的值
     写回 +1),对 LockTimeout 进行有上限重试并记录成功次数。固定串行化最终值必须等于
     初始值 + 成功提交次数;任一成功事务的增量不得丢失或重复。
  4. 无 write skew:两账户总额不变量 ≥0。两个事务各自读取总额,仅当总额 ≥150 时从不同
     账户各扣 150。串行写者下第二个事务必须等待并在第一个提交后看到新总额(50),因而
     不得扣款;最终总额必须 ≥0 且仅一笔扣款生效。若两个基于同一旧快照都扣款,则判失败。
  5. 历史检查:按事件序号验证任意时刻至多一个写事务活动;任何读区间不得与写事务区间
     重叠(共享闩与排他闩互斥);每次读值与“开始读之前最后一次已提交写”一致。最终库
     状态与独立串行模型一致。仅检查线程不崩溃或最终行数不够。
- 失败判定:任一不变量违反、脏读、丢失更新、write skew、活动读者被写者 BEGIN 整体
  拒绝、线程超时/挂起,均判失败。测试必须用带超时的 channel 等待线程,不能无限阻塞。

### R06 冲突与资源生命周期

- 测试入口:`tests/v1_session.rs`、`tests/v1_concurrency.rs`;
  命令:`cargo test --test v1_session --test v1_concurrency`。
- 可证伪场景:
  1. 有界锁等待:读者持共享闩,写者 `begin` 设置 `lock_timeout = 200 ms`。断言返回
     `LockTimeout`,耗时在 `[100 ms, 2200 ms]` 内(允许调度抖动,不允许立即返回或
     无限等待);读者仍可继续查询并提交。设置 `lock_timeout = 0` 时写者立即得到
     `LockTimeout`。超时后重试可在读者释放后成功。
  2. 不死锁:8 线程在固定种子下反复竞争 BEGIN/读/提交至少 1000 次操作,每次等待均有
     有界超时,父测试用 `recv_timeout` 看门狗;全部线程必须在时限内结束。任一挂起即失败。
  3. 事务/会话生命周期:`BEGIN` + 插入后直接 Drop Session(不 COMMIT),新会话不得看到
     该行;显式 `ROLLBACK` 同理。读事务 Drop 后,写者须能在超时内 `begin`;流式 `Rows`
     只读一行即 Drop 后,写者同样须能获得闩。
  4. 第二进程:父进程持有 `Database`,启动真实子进程打开同一目录,子进程必须报
     `DatabaseBusy` 并退出;父进程之后仍可正常提交。另测同一进程对同一目录的第二次独立
     `Database::open`(不同 fd)同样 `DatabaseBusy`,不得破坏第一实例。
  5. 错误后恢复:同一会话依次触发语法错误、未知表、类型错误、唯一/PK 约束、CHECK、
     外键、除零、数值溢出等错误;每个错误后新事务必须能 BEGIN、写入、COMMIT,且先前
     已提交数据不变、闩未泄漏。
  6. ResourceLimit:`buffer_pool_bytes = 1 MiB`(合法最小配置)下,单事务插入超过池容量
     的未提交工作集,必须返回 `ResourceLimit` 并回滚该事务;同会话后续小事务仍可成功。
     不允许进程崩溃、静默丢数据或无限占用内存。
- 失败判定:锁等待无界/提前成功/死锁、Drop 未回滚、闩泄漏、第二进程未被拒绝、错误后
  事务不可用、ResourceLimit 未回滚,均判失败。

### R07 表结构和约束

- 测试入口:`tests/v1_catalog.rs`、`tests/v1_constraints.rs`;
  命令:`cargo test --test v1_catalog --test v1_constraints`。
- 夹具:独立小表覆盖 BIGINT/BOOLEAN/TEXT/NULL、单列主键、UNIQUE、NOT NULL、CHECK、
  外键;父/子表、自引用表、带 NULL 的唯一列与 CHECK 表达式。
- 可证伪场景与独立预期:
  1. 类型:三类型往返正确;向 BIGINT 插入 TEXT、向 BOOLEAN 插入 BIGINT 等严格报
     `TypeMismatch`(不隐式转换);NULL 只能进入可空列。
  2. 主键:声明 PK 隐式 NOT NULL;重复 PK 报 `PrimaryKeyViolation`;更新 PK 到已占用值
     失败且整条语句回滚;更新为自身值允许。
  3. UNIQUE:非 NULL 重复报 `UniqueViolation{table,index,key}`;多个 NULL 允许;更新/插入
     都检查;重启后再次插入重复值仍失败。
  4. NOT NULL:插入/更新为 NULL 报 `NotNullViolation`,语句原子回滚。
  5. CHECK:求值为 `Boolean(false)` 才违反;NULL 通过。覆盖 INSERT 与 UPDATE;失败后
     行集不变。
  6. 外键:父列不是 PK/UNIQUE 时 DDL 报 `InvalidSchema`;子表插入/更新非 NULL 且无父行
     报 `ForeignKeyViolation`;删除/更新被引用父键且存在子行报 `ForeignKeyViolation`;
     NULL 外键通过;自引用允许;外键为 RESTRICT、立即检查(无级联/延迟)。
  7. DDL:CREATE/DROP TABLE、CREATE/DROP INDEX;未知索引 `UnknownIndex`;重名索引
     `IndexAlreadyExists`;在已有重复数据的列上建唯一索引报 `UniqueViolation` 且索引
     不残留;DROP TABLE 必须先释放行树/索引树/溢出页,被其他表引用时拒绝;DROP 后可
     重建同名表;DDL 在显式事务内可提交或回滚。上述在重启后仍成立。
  8. 多行语句原子性:构造多行 `INSERT`(后续行重复 PK)、多行 `UPDATE`(后续行违反
     UNIQUE/CHECK/FK)、`DELETE`(其中一行被 FK 引用)。每个失败语句执行前后对全表
     全列做逐行快照比较,必须完全相等;相关索引范围扫描也相等;显式事务保持活动且可继续。
- 失败判定:任一约束未执行、错误分类不符、失败语句部分生效、索引残留、FK 延迟生效、
  DDL 未随事务回滚,均判失败。

### R08 关系查询

- 测试入口:`tests/v1_join.rs`;命令:`cargo test --test v1_join`。
- 固定三表夹具(独立手写预期):
  - `dept(id,dname)`: `(1,'eng'),(2,'ops'),(3,'empty')`
  - `emp(id,ename,dept_id,mgr_id)`: `(10,'ann',1,NULL),(11,'bob',1,10),
    (12,'cat',2,10),(13,'dan',NULL,NULL),(14,'eve',3,10)`
  - `proj(id,pname,dept_id)`: `(100,'alpha',1),(101,'beta',2)`
- 可证伪场景:
  1. 三表混合连接:
     `SELECT e.id,e.ename,d.dname,p.pname FROM emp e
      INNER JOIN dept d ON e.dept_id=d.id
      LEFT JOIN proj p ON p.dept_id=d.id ORDER BY e.id,p.id`
     独立预期为 `(10,ann,eng,alpha),(11,bob,eng,alpha),(12,cat,ops,beta),
     (14,eve,empty,NULL)`;`dan(dept_id NULL)` 被 INNER 排除,`eve` 因无项目保留且右列为
     NULL。
  2. ON 与 WHERE 的区别:`LEFT JOIN proj p ON p.dept_id=d.id AND p.pname='beta'`
     保留所有通过 INNER JOIN dept 的左侧用户,仅 `cat` 匹配;把 `p.pname='beta'` 放到 WHERE 则过滤掉未匹配行
     (仅 `cat` 返回)。NULL 在 ON/WHERE 中按三值逻辑不等于 TRUE,不得匹配。
  3. 别名/重复列:两表同名列用 `e.id`/`d.id` 或 `AS` 消歧;未限定 `id` 报
     `AmbiguousColumn`;`SELECT *` 按 FROM/JOIN 顺序展开且允许重复 label;`d.*` 只展开
     该表。
  4. 空表、右表全空、连接键含 NULL、重复匹配行(一父多子产生多行)均按独立预期校验。
  5. 至少三个独立三表联结查询(不同 JOIN 类型/ON 条件/筛选位置)各有手写预期集合。
  6. 无 ORDER BY 时只比较多重集;有 ORDER BY 时按指定多列比较精确顺序。
- 失败判定:行集/多重集不符、NULL 外连接语义错误、别名/消歧错误、把不保证行序当断言,
  均判失败。

### R09 分组与结果整理

- 测试入口:`tests/v1_aggregate.rs`;命令:`cargo test --test v1_aggregate`。
- 固定夹具覆盖整数(含负数)、NULL、重复值、空表、全 NULL 列、BOOLEAN 排序列。
- 可证伪场景与独立预期:
  1. 聚合:对 `[1,2,NULL,-3,-2]`:`COUNT(*)=5`、`COUNT(v)=4`、`SUM=-2`、
     `AVG=trunc(-2/4)=0`(向零取整)、`MIN=-3`、`MAX=2`;`COUNT(DISTINCT v)=4`。
     全 NULL 列:`COUNT(*)=行数`、`COUNT(v)=0`、`SUM/AVG/MIN/MAX=NULL`。
  2. 空集:无 GROUP BY 的聚合返回一行(`COUNT(*)=0`,其余 NULL);有 GROUP BY 时空表
     返回零行。
  3. 分组:GROUP BY 中 NULL 与 NULL 同组;HAVING 逐组三值判定,仅 TRUE 保留;HAVING
     引用聚合与分组键均覆盖。
  4. 返回类型:COUNT/SUM/AVG 为 BIGINT;MIN/MAX 为参数类型;通过公开 API 的
     `OutputColumn.data_type` 与值同时断言。AVG 不得退化为浮点。
  5. DISTINCT:整行按值去重,NULL 视为相等;多列 DISTINCT;聚合内 DISTINCT 忽略 NULL。
  6. ORDER BY:多列 ASC/DESC 字典序;默认 ASC;NULL ASC 最先、DESC 最后;全序为
     Null < False < True < 数值 < Text;BOOLEAN 可排序(不是比较运算)。
  7. LIMIT/OFFSET:LIMIT 0 返回空;OFFSET 跳过;超出范围返回空;非负 BIGINT,负数/
     NULL/非整数报 `InvalidOperation`;OFFSET 无 LIMIT 是语法错误。
  8. 溢出:`SUM(i64::MAX,1)` 报 `NumericOverflow`,语句原子回滚;不返回截断值。
- 失败判定:AVG 类型/取整不符、空集/NULL 分组不符、溢出未报错、排序 NULL 位置错误、
  DISTINCT 把 NULL 去重错误,均判失败。

### R10 子查询与表达式

- 测试入口:`tests/v1_subquery.rs`、`tests/v1_binder.rs`;
  命令:`cargo test --test v1_subquery --test v1_binder`。
- 可证伪场景与独立预期:
  1. 标量非相关子查询:单行单列返回值;0 行返回 NULL;>1 行报 `InvalidOperation`;
     多列标量子查询报 `InvalidOperation`;子查询在语句开始时一次性物化(可在 SELECT/
     WHERE 表达式位置使用;`VALUES` 行内子查询按场景 6 与 sql.md 第 3 节第 6 条拒绝)。
  2. IN/EXISTS:`IN (SELECT ...)` 单列;空集为 false;操作数为 NULL 且集合非空按三值
     逻辑得 NULL(空集仍 false);集合含 NULL 且无匹配得 NULL;`NOT IN` 取三值否定;
     `EXISTS` 行数 ≥1 为 true,否则 false;`NOT EXISTS` 取反。
  3. 三值逻辑与比较:复用 semantics.md 第 3 节真值表;`= NULL` 为 NULL;`IS NULL`/
     `IS NOT NULL` 永不返回 NULL;BOOLEAN 的 `< <= > >=` 报 `InvalidOperation`。
  4. 算术:`+ - * / %` 仅 BIGINT;NULL 传播;溢出报 `NumericOverflow`;除零/模零报
     `DivisionByZero`;`Neg(i64::MIN)` 报 `NumericOverflow`;测试正确结果与错误分类。
  5. 参数化表达式:`?` 按出现顺序 1 起编号;在 WHERE、SELECT 表达式、VALUES、
     LIMIT/OFFSET 中使用;prepare 后每次 execute 使用当次绑定值;参数个数不符报
     `ParameterCount{expected,found}`;类型不符 `TypeMismatch`;参数可为 NULL。
  6. 明确拒绝相关子查询:子查询内引用外层列(标量、IN、EXISTS 三种形式)在 binder 期
     报 `Unsupported("correlated subquery")`,不执行、不改变数据;`VALUES` 行内子查询
     报 `Unsupported`。
- 失败判定:相关子查询被执行、空集/NULL 的 IN/EXISTS 真值错误、算术错误未分类、参数
  复用旧值、错误后状态改变,均判失败。

### R11 可观察优化器

- 测试入口:`tests/v1_explain.rs`;命令:`cargo test --test v1_explain`。
- 数据:复用 R02 的 100000 行表与索引;另建维度小表用于 JOIN。
- 可证伪场景:
  1. EXPLAIN 文本解析:按缩进构造计划树,断言算子名只来自
     Scan/IndexScan/Filter/Project/Join/Sort/Aggregate/Distinct/Limit;每算子一行。
  2. 访问路径:PK 等值显示 `IndexScan` + PrimaryKey;二级索引等值显示索引名;无索引列
     显示 `Scan`;PK 范围显示 `IndexScan`;选择优先级 PK > 唯一二级 > 非唯一二级。
  3. 谓词下推:`SELECT p.id FROM p JOIN dim d ON p.grp=d.id WHERE d.name='x'`
     中单表谓词必须出现在对应输入的 Filter(或 IndexScan 范围)之下,而不是整个 Join
     之上;连接 ON 保持在 Join。EXPLAIN 需可观察到该结构。
  4. 投影下推:Scan/IndexScan 的列集合必须只含下游需要的列;对 `SELECT id FROM t
     WHERE grp=...` 断言计划中不请求未使用列。若 EXPLAIN 不暴露列集合,按 R11 要求
     “投影下推可观察”判失败,不用实现内部数据替代。
  5. 统计:用同一查询分别走索引与全扫,记录 `ExecStats.pages_read`、`rows_visited`、
     `rows_returned`。索引等值(高选择率)必须满足 `pages_read × 5 < 全扫 pages_read`
     (严格 <20%);PK 等值另按 R02 的 <5% 口径。`rows_returned` 等于实际输出行数,
     `rows_visited` 与过滤下推一致且不得虚报为全表行数。
  6. EXPLAIN 只计划不执行:执行前后表行数、索引结果、WAL 总字节完全不变;EXPLAIN 不
     返回数据行。
- 失败判定:计划缺算子/未显示索引、下推不可观察、统计页数/行数不实、EXPLAIN 修改状态、
  索引未减少扫描,均判失败。

### R12 可用嵌入式 API

- 测试入口:`tests/v1_api.rs`、`examples/orders_inventory.rs`;
  命令:`cargo test --test v1_api && cargo run --example orders_inventory`。
- 可证伪场景:
  1. 公开面:测试只 `use geekdb::v1::{...}`;静态检查 `tests/v1_api.rs` 与样例不出现
     `crate::v1` 或私有模块路径。样例必须只通过公开 API 完成。
  2. 多会话:同一 `Database` 上至少 8 个会话跨线程执行读/写/事务,结果正确且会话互不
     串扰;会话 Drop 释放资源。
  3. prepare/bind:prepare 后 `param_count`/`columns` 正确;绑定个数不符
     `ParameterCount`;同一 prepared statement 用不同参数执行多次,每次使用新值;
     `execute` 与流式 `query` 均可用。
  4. 流式结果:查询 100000 行,只消费前 N 行后 Drop `Rows`,立即释放共享闩,另一会话
     可写入;耗尽后 `stats()` 返回最终 `ExecStats`;迭代错误终止流且后续事务可用。
  5. 错误分类:逐一触发 DatabaseBusy、LockTimeout、LegacyFormat、InvalidConfig、
     ResourceLimit、UniqueViolation、CheckViolation、ForeignKeyViolation、
     NumericOverflow、DivisionByZero、AmbiguousColumn、GroupByViolation、Unsupported、
     ParameterCount、IndexAlreadyExists、UnknownIndex、ReadOnlyTransaction 等公开
     可达变体,断言变体类别与状态影响符合 api.md 第 2 节。
  6. 样例实际运行:在临时目录运行 `orders_inventory`,完成建表(PK/FK/CHECK/UNIQUE)、
     多会话下单扣库存事务、prepare/bind 参数化插入与索引查询(打印 ExecStats 证明页数
     减少)、流式 JOIN+GROUP BY+ORDER BY 报表、关闭重开并断言数据/索引一致;退出码 0。
  7. 跨重启:API 测试自己关闭并重开数据库,验证已提交数据、索引、约束仍有效。
- 失败判定:依赖私有函数、样例不能真实运行、流式提前 Drop 不释放闩、错误分类不符、
  参数复用旧值、跨重启不一致,均判失败。

### R13 独立 SQL 差分

- 测试入口:`tests/v1_diff_sql.rs`;命令:`cargo test --test v1_diff_sql`(需 python3)。
- 固定主种子:`0x5EED2026`;生成 1200 个相互独立的用例(>1000),类别配额至少覆盖:
  简单 SELECT/WHERE/NULL/算术 400、JOIN 200、聚合/分组/HAVING/ORDER/LIMIT 250、
  子查询/IN/EXISTS 150、DML 与约束错误 150、DDL/索引 50。每个用例由固定主种子 +
  序号完全确定,禁止时间/随机熵参与。
- 差分协议:
  1. 每个用例在 v1 新建临时库和 Python 内存 sqlite3 库中,从同一份仅使用方言公共子集
     的 fixture SQL 初始化;不跨用例共享会被 DDL/DML 改变的状态。
  2. v1 用公开 API 执行用例 SQL;Python 用标准库 `sqlite3` 执行同一 SQL。记录
     `Ok(rows/affected)` 或错误类别,而不是比较错误消息文本。
  3. 结果归一化:label 比较前统一小写;无 ORDER BY 时两侧行排序后再比较;NULL 映射为
     None;BIGINT 精确比较;BOOLEAN 以 TRUE/FALSE 与 SQLite 的 1/0 作 oracle 值映射;
     TEXT 按字节精确比较。该归一化只用于对照,不改变产品类型规则。
  4. DML 用例额外比较执行后全表排序快照;约束错误用例还要求两侧错误类别均为
     `Constraint` 且两边状态都未改变。
- 方言差异:严格保留 sql.md 第 8 节冻结清单 D1–D10,不得扩大规避范围:
  - D1 AVG:对 sqlite 的 REAL 结果同样向零截断后比较;
  - D2 除零:生成器排除除零或映射为同一错误类别;
  - D3 BOOLEAN 序比较:生成器排除 `< <= > >=` 用于 BOOLEAN;
  - D4 GROUP BY 裸列:生成器排除;
  - D5 类型亲和:只生成类型正确 SQL;
  - D6 整数溢出:限制操作数范围,不把 SQLite REAL 提升当预期;
  - D7 label 大小写:比较前小写归一;
  - D8 无 ORDER BY 行序:两侧排序后比较;
  - D9 LIKE/`||`/字符串函数:生成器排除;
  - D10 CHECK NULL:一致,不需规避。
  测试源中保存 `DIALECT_EXCLUSIONS = ["D1",...,"D10"]` 常量,并断言没有未知新增项;
  清单随测试提交。
- 失败处理:任一不一致立即记录主种子、用例序号、完整 SQL、两侧结果/类别并令测试失败;
  同时写出 `target/v1-diff-failure-<seed>-<case>.sql` 最小复现文件(不提交运行时数据)。
  允许先收集前 20 个失败再统一失败,禁止跳过或忽略。Python 缺失/版本不可用判失败,
  不得 skip。
- 失败判定:少于 1000 用例、生成器超出受支持语法、违反 D1–D10、存在未解释不一致、
  失败未保留最小种子,均判失败。

### R14 状态机与并发验证

- 测试入口:`tests/v1_state_machine.rs`、`tests/v1_isolation_history.rs`;
  命令:`cargo test --test v1_state_machine --test v1_isolation_history`。
- 状态机模型(独立实现,不用产品执行器):
  - 单表 `kv(id BIGINT PRIMARY KEY, v BIGINT)`,模型保存 committed 与 working 快照、
    `in_transaction`、事务内操作;
  - 操作集:BEGIN、BEGIN READ、INSERT、UPDATE、DELETE、COMMIT、ROLLBACK、RESTART、
    SELECT;生成器按固定种子 `0x140E000E` 产生恰好 10000 步,并强制至少 2000 次写、
    1000 次读、500 次回滚、20 次重启;
  - 每步预期由模型计算:自动提交立即生效;显式事务内写只改 working;BEGIN READ 事务内
    写入必须报 `ReadOnlyTransaction` 且不改变工作集;语句错误只回滚该语句;ROLLBACK
    丢弃 working;COMMIT 发布 working;RESTART 只保留 committed,活动事务丢失;
    重复/缺失键按产品约束报错。
- 可证伪场景:
  1. 每步后比较 `in_transaction` 与模型;每 100 步及最终比较全表有序快照、约束与行数;
  2. RESTART 后库必须等于模型 committed,且未提交事务不可见,重启后继续操作;
  3. 固定种子重放:同一命令两次运行的“步骤轨迹哈希 + 最终快照哈希”相同;失败打印
     步号、种子与最小操作序列;
  4. 并发历史:至少 3 个固定种子历史(`0x140E1001` 起),每个使用 8 会话与固定操作
     序列,记录每次读/写值与 BEGIN/COMMIT/ROLLBACK/LockTimeout 事件;
  5. 历史检查器按提交顺序构造串行化顺序,验证:任意时刻至多一个写事务;读者不与写者
     重叠;每个读值等于其开始前最后一次已提交写;最终状态等于逐事务串行应用模型;
     成功增量之和等于最终变化(无丢失更新);超时事务不产生效果。
- 失败判定:任一状态不一致、重启保留未提交、轨迹不可重放、并发历史不可串行化、只检
  查“不崩溃”而没有数据/隔离断言,均判失败。

### R15 性能与资源基线

- 测试入口:`tests/v1_perf.rs`(`#[ignore]`,显式运行);
  命令:`cargo test --release --test v1_perf -- --ignored --nocapture`。
- 环境记录:机器型号/CPU 型号/核数/内存、`uname -a`、rustc/cargo 版本、git 提交 SHA、
  `--release` profile、运行时间、磁盘/文件系统、数据种子;不得读取凭据。
- 固定 100000 行工作负载表 `perf_kv(id BIGINT PRIMARY KEY, grp BIGINT, val BIGINT,
  payload TEXT(64B))` 与维度表;每轮从固定种子重建,所有正确性由实测结果校验。
- 每类负载至少 3 轮,每轮记录原始样本与汇总:
  1. 批量写:每批 500 行自动提交插入 100000 行;记录每批 p50/p95 延迟、行/秒;
  2. 随机主键读:固定种子选 10000 个 id,prepared 等值查询;记录 p50/p95、ops/s;
  3. 范围扫描:100 个固定范围,流式消费全部结果;记录 p50/p95、行/秒;
  4. JOIN/聚合:100000 行表与维度表执行 JOIN+GROUP BY+ORDER BY;记录 p50/p95;
  5. 并发会话:8 线程各执行固定读写混合,Barrier 同时启动;记录 p50/p95、吞吐、最终
     一致性。
- 测量口径:
  - 延迟用被测子进程的单调时钟包住公开 API 调用;批量写包含提交/WAL sync;不把 fixture
    初始化混入被测延迟(单独记录初始化时间);
  - p50/p95 用最近秩法由父进程从原始样本计算;报告样本数、min/max 与每轮/总汇总;
  - RSS 用 `/proc/<pid>/status VmHWM`,同 R01 的父进程轮询 + 子进程自读双证据;
  - DB/WAL 大小用关闭/检查点后的 `std::fs::metadata`;用户载荷单独按 1.3 节口径记录。
- 硬门槛复断言(必须在 release 下真实执行,不能引用旧结果):
  - R01:≥256 MiB 用户载荷、8 MiB 池、峰值 RSS ≤128 MiB;
  - R02:100000 行主键查找页读 <全扫 5%;
  - R03:100 MiB 基线更新一行新增 WAL <1 MiB。
- 通过/失败:所有 5 类负载完成 3 轮且结果正确、测量字段非零、p50≤p95、样本数正确、
  三项硬门槛通过,则 R15 的结构性验收通过;除硬门槛外不引入写死延迟阈值,实测数值由
  D1 记录到 `docs/v1/perf-baseline.md`,不得用写死结果替代测量。任一负载错误、超时、
  缺轮次或伪造/缺失测量值判失败。
- 交付记录至少包含:机器、提交 SHA、数据量(行数与用户字节)、构建 profile、每类
  p50/p95、吞吐、峰值 RSS、DB/WAL 大小、运行日期、命令与退出码。

### R16 发布与使用文档

- 测试入口:`tests/v1_release.rs`、`tests/v1_cli.rs`;命令:
  `cargo test --test v1_release --test v1_cli`。
- 可证伪场景:
  1. 空目录构建:用 `git ls-files` 导出受版本控制文件到全新临时目录(无 `target/`),
     执行 `cargo build --release`,退出码 0;记录依赖缓存/网络状态;构建产物可运行。
  2. 全新使用:在空临时数据目录用 CLI 创建/写入/查询,再用样例 `cargo run --example
     orders_inventory` 真实执行;关闭后用新进程重开同一目录,数据与索引一致。
  3. 格式版本:v1 数据文件 magic `GDB1`、format_version 2、WAL version 2。对副本篡改
     时按载体区分错误类别,不得混用:
     - 将 `data.gdb` meta 页的 magic 或 format_version 篡改为未知值 → 打开报
       `PageCorrupted`(storage-format.md 第 3.1 节);
     - 将 WAL 记录头 version 字段(偏移 8,u16)篡改为未知值 → `WalCorrupted`
       (wal-checkpoint.md 第 5 节步骤 3c)。
     两类都必须明确失败,不得静默按 v2 解读或自动迁移。
  4. v0.1 拒绝:用遗留默认 CLI 创建仅含 `geekdb.wal` 的目录,记录文件哈希;v1 打开
     必须报 `LegacyFormat`,不创建 v1 数据文件、不修改源文件。`geekdb migrate <v0> <v1>`
     必须只读源目录,把 schema+数据迁移到新目录;迁移后逐表/逐行/索引一致;目标已存在
     v1 数据时拒绝;源目录前后哈希相同。
  5. 备份恢复:基线提交+显式检查点后再提交一笔;关闭进程,整体复制 `data.gdb` 与
     `wal/` 到新目录,重开可见全部提交;仅复制 `data.gdb` 时检查点后提交丢失,必须与
     文档警告一致。不得测试“在线热拷贝可用”。
  6. 文档内容:检查文档明确包含隔离声明(serializable、串行写者、lock_timeout)、
     单进程独占/DatabaseBusy、崩溃边界仅为进程中断且未做真实掉电验证、格式版本、
     `LegacyFormat` 与 migrate 政策、备份流程及只拷 data.gdb 的警告、已知限制。
     验收记录必须引用真实命令/退出码;缺证据内容标未验证,不得声称通过。
  7. 无未实现生产路径:`src/` 不得存在 `todo!()`、`unimplemented!()`、
     `panic!("not implemented` 等占位;测试不得除 R15 外使用 `#[ignore]`;用公开 API
     冒烟覆盖打开、会话、DDL、DML、查询、事务、检查点、关闭/重开与 CLI 子命令。
  8. 非内核包装:静态检查 `Cargo.toml`/`Cargo.lock`/`src/` 不以 SQLite/DuckDB 等作为
     内核;R13 的 Python sqlite3 只在测试侧出现。
- 失败判定:空目录构建失败、样例/重开失败、旧格式被静默误读、迁移/备份丢数据、文档
  缺少必需声明、存在生产路径占位、或产品依赖第三方数据库内核,均判失败。

## 4. 固定种子与夹具登记

QA 实现必须在源码中写死以下主种子;任何变更需在本文与测试中同步记录,不得运行时生成。
子种子由主种子 + 边界/用例序号确定性派生。

| 范围 | 主种子/派生 | 说明 |
|---|---|---|
| R01 数据 | `0x01010001` | F_BULK payload 与 id 顺序 |
| R02 数据/抽样 | `0x02020002` | 100000 行插入排列、1000 个查找键 |
| R03 数据 | `0x03030003` | 100 MiB 基线、更新目标行 |
| R04 故障 | `0x04000000 + i, i∈[0,20)` | 每个边界同一组 20 个种子 |
| R05 并发 | `0x05050005` | 8 会话调度倾向 |
| R06 压力 | `0x06060006` | 8 线程锁竞争操作序列 |
| R07/R08/R09/R10 | `0x07070007` / `0x08080008` / `0x09090009` / `0x0A0A000A` | 固定小夹具与边界顺序 |
| R11 计划/统计 | `0x0B0B000B` | 索引场景与抽样 |
| R12 API/样例 | `0x0C0C000C` | 多场景数据 |
| R13 差分 | `0x5EED2026` | 1200 用例主种子 |
| R14 状态机 | `0x140E000E` | 10000 步 |
| R14 并发历史 | `0x140E1001` 起 | 至少 3 个固定历史 |
| R15 性能 | `0x0F0F000F` | 每轮固定数据与随机读集合 |
| R16 发布 | `0x10100010` | 迁移/备份数据集 |

夹具生命周期:运行期生成,临时目录隔离,用例结束删除;禁止把原始 CSV、运行时数据库、
WAL、测试日志或大体积生成数据提交到 Git。

## 5. 命令、门禁与报告

### 5.1 R01–R16 定向命令(与 acceptance-map 一致)

| R | 命令 |
|---|---|
| R01 | `cargo test --release --test v1_storage_acceptance` |
| R02 | `cargo test --test v1_btree && cargo test --release --test v1_storage_acceptance` |
| R03 | `cargo test --test v1_wal --test v1_checkpoint && cargo test --release --test v1_storage_acceptance` |
| R04 | `cargo test --test v1_recovery --features failpoints` |
| R05 | `cargo test --test v1_isolation --test v1_concurrency` |
| R06 | `cargo test --test v1_session --test v1_concurrency` |
| R07 | `cargo test --test v1_catalog --test v1_constraints` |
| R08 | `cargo test --test v1_join` |
| R09 | `cargo test --test v1_aggregate` |
| R10 | `cargo test --test v1_subquery --test v1_binder` |
| R11 | `cargo test --test v1_explain` |
| R12 | `cargo test --test v1_api && cargo run --example orders_inventory` |
| R13 | `cargo test --test v1_diff_sql`(需 `python3`) |
| R14 | `cargo test --test v1_state_machine --test v1_isolation_history` |
| R15 | `cargo test --release --test v1_perf -- --ignored --nocapture` |
| R16 | `cargo test --test v1_release --test v1_cli` |

### 5.2 门禁

- M1 存储门禁:R01、R02、R03、R04 通过,且 R04 六个边界各 20 种子无遗漏。
- M2 语义门禁:R05–R14 通过;R13 不少于 1000 用例且无未解释不一致;R14 不少于
  10000 步且并发历史通过。
- M3 产品接入门禁:R12、R16(样例/迁移/备份部分)通过,公开 API 不依赖私有函数。
- M4 产品验收门禁:上表全部通过 + R15 全部轮次与三项硬门槛 + 既有 v0.1 全量回归 +
  `cargo build --release`;控制器核对名单、退出码、提交 SHA 后才可标记产品验收通过。
- 任一失败保留测试与最小复现,交编排器派核心开发返修;不得删断言、缩输入、降阈值、
  忽略错误或改产品规格。

### 5.3 报告格式

每个 R 项的实际执行记录至少包含:提交 SHA、命令、退出码、用例统计、种子、数据集规模、
阈值实测值、耗时、机器、失败最小复现(如有)、状态。本文不预填任何“通过”或性能数字;
在真实命令执行前,所有 R 项保持 `未验证`。

## 6. 剩余风险与未验证事项

- 本文为设计交付,未实现测试、未运行 R01–R16,不能据此宣称任何能力通过。
- R04/故障注入验证的是进程中断边界,不等同真实掉电;R16 文档必须保留该限制。
- R13 的 Python sqlite3 仅作对照;对照版本差异需在结果中记录,不得借版本差异放宽断言。
- R15 的具体延迟数值依赖机器,本文只规定测量口径、轮次与硬门槛;基线数值必须在
  release 实测后由 D1 记录,不能写死或引用未复现数据。
- 若实现与冻结契约冲突,QA 报告“最小复现 + 期望行为 + 实际行为”;不得修改本产品规格
  或降低验收要求来迁就实现。