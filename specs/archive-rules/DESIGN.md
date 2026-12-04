# DESIGN · 规则归档与可撤销移动（P2-1）

> 上游：[`SPEC.md`](./SPEC.md)。本文件只写「怎么实现」；验收在 SPEC §7，接口在 CONTRACT。

| 项 | 值 |
|---|---|
| 对应规范 | P2-1 |
| 迁移编号 | 0010（独占） |
| 新增模块 | `src-tauri/src/archive.rs`、`src/components/ArchivePanel.vue` |
| 无新依赖 | std::fs + 既有 ulid/chrono/serde + `crate::hash::file_sha256` |

---

## 1. 模块划分

```
archive.rs
├── 规则 core：list_rules / save_rule / delete_rule（校验在 save 内）
├── resolve：rule → Vec<Target{file_id, photo_id, src_path, dst_path, taken_at, file_name}>
│            （preview 与 execute 共用，唯一匹配逻辑来源）
├── 路径：target_path_for(target_root, taken_at, file_name, by_month) -> PathBuf
├── 执行：execute_plan（逐文件 move_one + 落库 + UPDATE files.path）
├── 撤销：undo_action（逐 target 反向 move + UPDATE）
└── 单测模块 tests（O1–O9、O11）
```

命令层（`commands.rs`）只做：confirm 门槛 → 调 core → 三段锁编排 + `archive-progress` emit。
前端 `ArchivePanel.vue`：规则 CRUD 表单 + 预览 + ConfirmDialog + 历史撤销；纯计算抽 `src/archiveLogic.ts`（如规则表单校验、进度文案），可 node 单测。

## 2. 数据结构

### 2.1 迁移 SQL（`migrations/0010_archive_rules.sql`）

```sql
-- P2-1 规则归档（0010）：规则定义 + 执行记录 + 逐文件明细（ADR-006）
CREATE TABLE IF NOT EXISTS archive_rules (
  id           TEXT PRIMARY KEY,
  name         TEXT NOT NULL,
  taken_from   TEXT,                -- YYYY-MM-DD，NULL=不限
  taken_to     TEXT,                -- YYYY-MM-DD，NULL=不限
  min_rating   INTEGER NOT NULL DEFAULT 0,   -- 0=不限，1..=下限
  tag_ids      TEXT NOT NULL DEFAULT '[]',   -- JSON string[]，内部 OR
  target_root  TEXT NOT NULL,       -- 归档目标根目录（绝对路径）
  by_month     INTEGER NOT NULL DEFAULT 1,   -- 1=YYYY/MM 分层 0=平铺
  created_at   TEXT NOT NULL,
  updated_at   TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS archive_actions (
  id         TEXT PRIMARY KEY,
  rule_id    TEXT,                  -- 规则可删，仅参考
  rule_name  TEXT NOT NULL,         -- 冗余快照，删规则后历史仍可读
  created_at TEXT NOT NULL,
  undone_at  TEXT                   -- NULL=活跃；非 NULL=已整批撤销
);

CREATE TABLE IF NOT EXISTS archive_action_targets (
  action_id  TEXT NOT NULL,
  file_id    TEXT NOT NULL,
  photo_id   TEXT NOT NULL,
  src_path   TEXT NOT NULL,
  dst_path   TEXT NOT NULL,
  status     TEXT NOT NULL,         -- moved | skipped | failed
  error_msg  TEXT,
  PRIMARY KEY (action_id, file_id)
);

CREATE INDEX IF NOT EXISTS idx_archive_rules_target ON archive_rules(target_root);
CREATE INDEX IF NOT EXISTS idx_archive_action_targets_action ON archive_action_targets(action_id);
```

`db.rs` 固定五动作：`MIGRATION_0010` 常量 + `run_migrations` 分支（`if current < 10`，单事务内 DDL + `user_version=10`）+ `SCHEMA_VERSION=10` + 幂等单测 `migration_0010_upgrade_from_v9_keeps_data`。无既有表加列，不涉及 `table_has_column`。

### 2.2 Rust 类型

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRule {
    pub id: String, pub name: String,
    pub taken_from: Option<String>, pub taken_to: Option<String>,
    pub min_rating: i64, pub tag_ids: Vec<String>,
    pub target_root: String, pub by_month: bool,
    pub created_at: String, pub updated_at: String,
}
pub struct ArchivePreviewItem { file_id, photo_id, file_name, src_path, dst_path, taken_at }
pub struct ArchivePreview { items: Vec<..>, total: i64, target_root: String }
pub struct ArchiveExecResult { moved: i64, skipped: i64, failed: i64 }
pub struct ArchiveUndoResult { restored: i64, skipped: i64, failed: i64 }
pub struct ArchiveAction { id, rule_id: Option<String>, rule_name, created_at,
                           undone_at: Option<String>, moved, skipped, failed } // 计数聚合自 targets

pub(crate) struct Target { file_id: String, photo_id: String, src_path: PathBuf,
                           dst_path: PathBuf, file_name: String, taken_at: Option<String> }
enum ItemErr { Skipped(&'static str), Failed(String) }   // 与 xmp.rs 同构
```

`ArchivePreviewItem` 等对外类型一律 `camelCase`；`Target`/`ItemErr` 内部不导出。

## 3. 关键流程

### 3.1 规则校验（save_rule，O1）

顺序：`name.trim()` 非空 → `tag_ids` 去重去空（≤500）→ `min_rating` clamp 0..=5 越界 Err → 日期 `YYYY-MM-DD` 真日历校验（复用 P1-4 `filter` 的 normalize 口径）且 `from ≤ to` → `target_root` 必须 `is_dir()`（Err「归档目标目录无效」）→ `by_month` 布尔。校验失败 Err，零写入。

### 3.2 resolve（preview = execute 的唯一匹配源，O2/O3）

```sql
-- 复用 P1-6 可见性（photo_visible_where("p") + visible_file_path_select("p")）
SELECT f.id, f.path, p.id, p.taken_at, f.display_name
FROM files f JOIN photos p ON p.id = f.photo_id
WHERE <可见性> AND f.is_missing = 0
  [AND substr(p.taken_at,1,10) >= :from]
  [AND substr(p.taken_at,1,10) <= :to]
  [AND p.rating >= :min_rating]
  [AND EXISTS (SELECT 1 FROM photo_tags pt WHERE pt.photo_id = p.id AND pt.tag_id IN (...))]
ORDER BY p.id, f.id
```

- 标签子句：`tag_ids` 非空才拼，内部 `IN`（OR 语义）；一条 SQL，占位符全绑定（P1-4 口径）。
- 目标路径：`target_path_for`（§3.3）；**结果 > 5000 → Err「单次最多归档 5000 张照片」**（resolve 内校验，preview 同样受限——预览本身也别拉爆内存）。
- `IN` 分批：`tag_ids` ≤500 但 SQLite 参数上限 999，`IN` 列表直接 ≤500 安全，无需分批。

### 3.3 目标路径（O3）

```rust
fn target_path_for(root: &Path, taken_at: Option<&str>, name: &str, by_month: bool) -> PathBuf {
    let mut p = root.to_path_buf();
    if by_month {
        let ym = taken_at.and_then(|t| {
            let s = &t[..t.len().min(10)];           // YYYY-MM-DD
            if s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
                Some(&s[..7])                        // YYYY-MM
            } else { None }
        });
        p.push(ym.unwrap_or("undated"));            // taken_at 无效 → undated/
    }
    p.push(name);                                    // 完整文件名（含扩展名）
    p
}
```

- `taken_at` 空/脏 → `undated/`，不丢弃（O3 断言）。
- `dst.exists()` → `ItemErr::Skipped("目标已存在同名文件")`，**不 rename 不覆盖**。

### 3.4 执行（execute_plan，O5/O6/O8）

```
execute_plan(plan, emit):
  for t in plan.targets:
    if !t.src.exists()          -> push skipped(源文件不存在); continue
    create_dir_all(t.dst.parent)
    if t.dst.exists()           -> push skipped(目标已存在同名文件); continue
    match move_one(&t.src, &t.dst):
      Ok(())  -> UPDATE files SET path=dst, is_missing=0 WHERE id=file_id
                 -> record(moved)
      Err(e)  -> 清理半成品 dst（copy 失败残余）-> record(failed, e)
    每 20 条或 100ms emit archive-progress {done, total}
  INSERT action + targets（逐条同事务批次，见 §5 失败模式）
  return ArchiveExecResult

move_one(src, dst):
  fs::rename(src, dst) 成功 -> Ok
  Err(e) 且跨盘（kind=Other/InvalidInput 或 os error 87/17 且 Windows 提示不同盘）:
      copy(src, dst) -> 读 src/dst 各算 file_sha256 -> 一致才 remove_file(src)
      校验不一致 -> 删 dst -> Err("跨盘校验不一致")
  其他 Err -> Err(e)
```

跨盘判定不靠猜：`rename` 失败后**直接尝试 copy 回退**（copy 对同盘也合法），copy 路径天然覆盖两种情况；唯一差别是成功后删源。为让 O6 可注入，`move_one` 收一个 `move_impl` 函数参数（测试注入「rename 必失败」强制走 copy 分支；同 P1-8 `fail_before_replace` 手法）。

### 3.5 撤销（undo_action，O7）

```
undo_action(action_id, confirm):
  action = SELECT ... ; 不存在 -> Err("归档记录不存在")
  undone_at != NULL       -> Err("该归档已撤销")
  for t in targets WHERE status='moved':
      if !t.dst.exists()  -> skipped（已被外部移走/重复撤销首轮）；continue
      if t.src.exists()   -> failed("原位置已存在同名文件")；continue
      move_one(t.dst, t.src) -> Ok: UPDATE files SET path=src, is_missing=0
                               -> Err: failed
  failed == 0 -> UPDATE archive_actions SET undone_at = now   // 有失败保持活跃可重试
  return {restored, skipped, failed}
```

### 3.6 可见性 SQL

直接 `use` P1-6 导出的 `photo_visible_where` / `visible_file_path_select`（`scanner.rs` 或 `dedupe.rs` 现有导出位置以实现时为准），**不另写一套**（CONVENTIONS §5.4-3）。

## 4. 核心伪代码（命令层三段锁）

```rust
#[tauri::command(async)]
fn archive_execute(state, app, rule_id: String, confirm: bool) -> Result<ArchiveExecResult, String> {
    // 第一段：短锁读规则 + resolve（DB 读，快）
    let plan = { let c = state.conn.lock()?; archive::prepare_execute(&c, &rule_id, confirm)? };
    // 第二段：无锁文件 IO + 进度事件（分钟级，绝不持锁）
    let (res, records) = archive::execute_plan(&plan, Some(&progress_emitter(&app)));
    // 第三段：短锁落库（action + targets + files.path 批量 UPDATE）
    { let c = state.conn.lock()?; archive::persist_execution(&c, &plan, records)?; }
    Ok(res)
}
```

⚠️ 与 P1-8 的差异：**先执行后落库**会在崩溃时丢「已移动」记录 → 违反 §6「先记录后移动」红线。修正为**逐文件小事务**：每文件「移动成功 → 单事务 UPDATE files.path + INSERT target(moved)」；失败同事务 INSERT target(failed)。持久化并入 `execute_plan` 循环（每条一个短事务，busy 时走 `db::with_retry`），不再有独立第三段。`archive-actions` 行在循环前 INSERT（空 action 兜底，保证部分执行也可查）。

## 5. 完整 SQL 片段

```sql
-- 持久化单文件结果（循环内，with_retry 包裹）
BEGIN;
UPDATE files SET path = :dst, is_missing = 0 WHERE id = :fid;
INSERT INTO archive_action_targets(action_id, file_id, photo_id, src_path, dst_path, status, error_msg)
VALUES(:aid, :fid, :pid, :src, :dst, 'moved', NULL);
COMMIT;

-- 历史聚合（archive_history）
SELECT a.id, a.rule_id, a.rule_name, a.created_at, a.undone_at,
       SUM(CASE WHEN t.status='moved'   THEN 1 ELSE 0 END) AS moved,
       SUM(CASE WHEN t.status='skipped' THEN 1 ELSE 0 END) AS skipped,
       SUM(CASE WHEN t.status='failed'  THEN 1 ELSE 0 END) AS failed
FROM archive_actions a LEFT JOIN archive_action_targets t ON t.action_id = a.id
GROUP BY a.id ORDER BY a.created_at DESC;
```

## 6. 性能预算

| 项 | 预算 | 依据 |
|---|---|---|
| preview（1 万可见照片） | ≤ 500ms | 单条带索引 JOIN 查询 + 路径拼接，无 IO |
| execute 吞吐 | 纯 SSD 同盘 ≥ 200 文件/s；跨盘受拷贝限制 | rename O(1)；每文件 1 个小事务 |
| 单次上限 | 5000 文件（冻结文案） | 5000/200 ≈ 25s，与进度事件匹配 |
| 持锁时长 | 两段各 ≤ 50ms | resolve 短锁、单文件事务短锁，绝不整段持锁（CONVENTIONS §6） |

## 7. 失败模式与处置

| 失败 | 处置 | 用户所见 |
|---|---|---|
| 源文件已被外部移动 | skipped，不记错误 | 计数 skipped |
| dst 同名已存在 | skipped，绝不覆盖 | 计数 skipped |
| copy 中途断电/校验不一致 | 删 dst 残余、保源、failed 落库 | failed 计数 + error_msg |
| 撤销时原位已有同名 | failed 不覆盖 | failed 计数，可重试 |
| DB BUSY | `db::with_retry` 退避 3 次 | 自动重试 |
| 执行中崩溃 | targets 逐条已落库；重跑规则时已移动文件 src 不存在 → skipped | 历史可见半批，可撤销已移动部分 |
| watcher 事件竞争 | §5.5 三点处置；O11 用例钉死 | 索引始终一致 |

## 8. 实现顺序建议

1. 迁移 0010 + 幂等单测（先钉 schema）。
2. `archive.rs` 规则 core + 校验 + `target_path_for` + `resolve`（O1/O2/O3 单测）。
3. `move_one`（含注入）+ `execute_plan` + `undo_action` + 逐条落库（O5–O9 单测）。
4. watcher 时序验证用例（O11）→ 7 命令 + 事件 + 注册。
5. `archiveLogic.ts` + `ArchivePanel.vue` + App.vue 接入 → 契约双向（O10）→ 全量回归 → 文档收口。
