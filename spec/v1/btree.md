# v1 B+Tree 契约(冻结)

依据:R02、R01、R03。源码 `src/v1/btree.rs`(核心岗位),依赖 buffer_pool/keycode/undo/stats。
页格式见 storage-format.md;本文件固定算法边界、签名与不变量。

## 1. 签名

```rust
pub fn create_root(pool: &mut BufferPool, owner: TxnId, undo: &mut UndoLog,
                   stats: &mut ExecStats) -> Result<PageId>;          // 空叶子根
pub fn search(pool: &mut BufferPool, root: PageId, key: &[u8],
              stats: &mut ExecStats) -> Result<Option<Vec<u8>>>;      // root=0 → Ok(None)
pub fn insert(pool: &mut BufferPool, root: &mut PageId, key: &[u8], value: &[u8],
              owner: TxnId, undo: &mut UndoLog, stats: &mut ExecStats) -> Result<()>;
pub fn delete(pool: &mut BufferPool, root: &mut PageId, key: &[u8],
              owner: TxnId, undo: &mut UndoLog, stats: &mut ExecStats) -> Result<bool>;
pub fn free_tree(pool: &mut BufferPool, root: PageId, owner: TxnId,
                 undo: &mut UndoLog, stats: &mut ExecStats) -> Result<()>; // DROP:整树归还 freelist
pub fn range(pool: &SharedPool, root: PageId, start: Bound<Vec<u8>>, end: Bound<Vec<u8>>,
             stats: &mut ExecStats) -> Result<Cursor>;
pub struct Cursor { /* 私有:池句柄、当前叶子页拷贝、cell 下标、边界 */ }
impl Cursor {
    pub fn next(&mut self, stats: &mut ExecStats) -> Result<Option<(Vec<u8>, Vec<u8>)>>;
}
```

- `root: &mut PageId`:分裂可能换根;调用方(catalog_v1/executor)必须在**同一事务内**
  把新根写回 TableDef/meta 并 mark_dirty,否则重启后树丢失。
- 值字节:行树为 row blob(内联)或溢出链(btree 负责写/读/释放 Overflow 链,
  阈值 MAX_INLINE_ROW);索引树值为索引载荷(见 sql.md 第 5 节),恒内联。
- `Cursor` 持有当前叶子的**页拷贝**与 right_sibling 链位置,每次推进短暂锁池取下一叶;
  读者在共享闩下运行,页内容不可能被并发修改,拷贝一致。`next` 返回键值对,升序。
  全表扫描 = `range(Unbounded, Unbounded)`。
- 所有修改路径在首次写某页前必须经 `undo.capture`(transactions.md 第 4 节),
  分配页必须经 `undo.allocate`;btree 不得绕过 undo 直接改页。

## 2. 查找与下降

- 内部页二分 cell 指针数组:`key < k_i` 走 child_i,否则继续;`>= 最后键` 走 rightmost_child。
- 下降采用 pin 耦合:先 `fetch(child)` 再 `unpin(parent)`;任何时刻钉住页 ≤ 树高+1。
- 每次 `fetch/fetch_new` 计 `stats.pages_read += 1`(逻辑页访问口径,R02/R11 用同一口径)。

## 3. 插入与分裂(冻结规则)

1. btree 的 insert 对重复键执行**原位替换值**(upsert 语义),供索引维护复用;
   唯一性由上层约束检查负责,主键/唯一冲突必须在调用 btree 之前由约束层报错(R07)。
2. 叶子有空间容纳新 cell(指针区+内容区不重叠)→ 有序插入,保持指针数组按键升序。
3. 放不下 → 叶子分裂为两页:按 cell 累计字节数尽量均分(每页 ≥ 1 cell),
   右半最小键作为分隔键上插父页;维护 right_sibling 链;父页满则递归分裂;
   根分裂 → `create_root` 新内部根,更新 `*root`。
4. 新页经 `undo.allocate` 分配(freelist 优先,见第 5 节),`fetch_new` 零帧初始化。
5. 行值 > MAX_INLINE_ROW:写 Overflow 链,cell 存描述符(kind=1);
   替换/删除时释放旧链。

## 4. 删除与页重用(冻结规则)

1. 叶子删除 cell;值为溢出描述符时释放整条 Overflow 链。
2. 叶子变空:根叶子保留(空树根);非根叶子从 right_sibling 链摘除、页归还 freelist、
   父页删除对应分隔键;父页 cell_count 归零且只剩 rightmost_child → 用该 child 替代
   父页位置(根收缩:root 内部页空 → `*root = rightmost_child`,旧根归还 freelist)。
3. **不做部分下溢的借位/再平衡**:非根页允许占用 ≥ 1 cell(冻结的简化,文档写明;
   正确性、范围扫描与重启一致不受影响;空间回收由空页合并保证)。
4. 删除不存在的键 → `Ok(false)`,不修改任何页。

## 5. freelist 与磁盘分配

- 分配顺序:freelist 非空 → 弹出表头页(meta.freelist_head/count 更新,同事务 mark_dirty);
  否则 `pager.allocate_page()` 扩展文件。释放:压栈。全部经 undo 记录,回滚自动复原。
- meta.total_pages 只在事务内随分配更新;提交后 session 调 `pager.set_durable_pages`。
  崩溃后恢复按 meta.total_pages 截断未提交的文件尾(wal-checkpoint.md 第 5 节)。

## 6. 不变量与验收口径

- 任意时刻:叶子键升序、分隔键 = 右子树最小键、同层叶子链完整、每页 ≥ 1 cell(根可空叶)。
- 重启一致:树完全由页构成,提交走页级 WAL,恢复后逐键查找/范围扫描与崩溃前一致(R02)。
- R02 页读取口径:10 万行表,主键等值查找 `stats.pages_read`(≈树高 3~4)必须
  < 全表扫描 `pages_read`(≈叶子数)的 5%;由独立 QA 用同一 ExecStats 口径测量。
- 定向测试:`cargo test --test v1_btree`(分裂/删除/重用/范围/换根/重启一致/统计口径)。