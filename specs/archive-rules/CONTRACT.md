# CONTRACT · 规则归档与可撤销移动（P2-1）

> 前后端接口契约。通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P2-1 |
| 契约版本 | v1（2026-12-04） |
| 冻结日期 | 2026-12-04（实现前冻结；改需双方确认） |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §3–§4 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `archive_rule_list` | sync | — | `{rules: ArchiveRule[]}` | 是 |
| `archive_rule_save` | sync | `{rule: ArchiveRule}` | `{rule: ArchiveRule}` | 是（同 id 覆盖） |
| `archive_rule_delete` | sync | `{id, confirm}` | `{ok: true}` | 是 |
| `archive_preview` | async | `{ruleId}` | `ArchivePreview` | 是 |
| `archive_execute` | async | `{ruleId, confirm}` | `ArchiveExecResult` | 见 §5 |
| `archive_history` | sync | — | `{actions: ArchiveAction[]}` | 是 |
| `archive_undo` | async | `{actionId, confirm}` | `ArchiveUndoResult` | 是（见 §5） |

- `confirm` 对 `delete` / `execute` / `undo` 为必填硬门槛；`save` 不动文件、不设门槛。
- `ruleId` 为空/不存在 → Err（冻结文案见 §3）；预览与执行**必须**走同一 `ruleId`（同一 resolve）。
- `ArchiveRule.id` 为空字符串 = 新建（save 生成 ULID 回填）。

## 2. 类型定义

### Rust（`#[serde(rename_all = "camelCase")]`）

```rust
pub struct ArchiveRule {
    pub id: String, pub name: String,
    pub taken_from: Option<String>, pub taken_to: Option<String>,
    pub min_rating: i64, pub tag_ids: Vec<String>,
    pub target_root: String, pub by_month: bool,
    pub created_at: String, pub updated_at: String,
}
pub struct ArchivePreviewItem {
    pub file_id: String, pub photo_id: String, pub file_name: String,
    pub src_path: String, pub dst_path: String, pub taken_at: Option<String>,
}
pub struct ArchivePreview { pub items: Vec<ArchivePreviewItem>, pub total: i64, pub target_root: String }
pub struct ArchiveExecResult { pub moved: i64, pub skipped: i64, pub failed: i64 }
pub struct ArchiveUndoResult { pub restored: i64, pub skipped: i64, pub failed: i64 }
pub struct ArchiveAction {
    pub id: String, pub rule_id: Option<String>, pub rule_name: String,
    pub created_at: String, pub undone_at: Option<String>,
    pub moved: i64, pub skipped: i64, pub failed: i64,
}
```

### TypeScript（`src/components/ArchivePanel.vue`，键名由 `tests/contract.test.mjs` 钉死）

```ts
export interface ArchiveRule {
  id: string; name: string;
  takenFrom: string | null; takenTo: string | null;
  minRating: number; tagIds: string[];
  targetRoot: string; byMonth: boolean;
  createdAt: string; updatedAt: string;
}
export interface ArchivePreviewItem {
  fileId: string; photoId: string; fileName: string;
  srcPath: string; dstPath: string; takenAt: string | null;
}
export interface ArchivePreview { items: ArchivePreviewItem[]; total: number; targetRoot: string }
export interface ArchiveExecResult { moved: number; skipped: number; failed: number }
export interface ArchiveUndoResult { restored: number; skipped: number; failed: number }
export interface ArchiveAction {
  id: string; ruleId: string | null; ruleName: string;
  createdAt: string; undoneAt: string | null;
  moved: number; skipped: number; failed: number;
}
```

## 3. 错误返回（冻结文案）

| 场景 | `Err(String)` |
|---|---|
| execute 未确认 | `"归档需二次确认"` |
| undo 未确认 | `"撤销归档需二次确认"` |
| delete 未确认 | `"删除归档规则需二次确认"` |
| 规则不存在 | `"归档规则不存在"` |
| 归档记录不存在 | `"归档记录不存在"` |
| 重复撤销 | `"该归档已撤销"` |
| 目标目录无效（save/execute 时不存在或非目录） | `"归档目标目录无效"` |
| resolve 超限（> 5000） | `"单次最多归档 5000 张照片"` |
| 规则名为空 | `"规则名称不能为空"` |
| 日期格式错或 from > to | `"归档日期范围无效"` |
| 星级越界 | `"星级取值范围为 0-5"` |

- 单文件失败不返回命令 Err，计入 `skipped`/`failed`（历史 `error_msg` 保留原文）。
- 取消/Esc/遮罩 = 未确认，前端零调用（复用 `ConfirmDialog`）。

## 4. 事件

| 事件名 | payload | 说明 |
|---|---|---|
| `archive-progress` | `{ done: number, total: number }` | execute 过程进度；**≥20 条或 ≥100ms** 节流取先到者（CONVENTIONS §3） |

`emit` 失败 `let _ = app.emit(...)`；事件只用于展示，状态以 `archive_history` 命令为准。

## 5. 兼容性

- `archive_rules` / `archive_actions` / `archive_action_targets` 为新增表，旧版本忽略；`SCHEMA_VERSION` 9→10。
- 同名冲突语义稳定：**dst 存在即 skipped，永不覆盖、永不自动改名**。
- 撤销幂等：已撤销 action 再 undo → Err「该归档已撤销」；部分失败的 action 保持活跃，重试时已移回项计 skipped。
- `confirm` 不可改为可选；`archive-progress` payload 字段名不删不改。
- 执行重跑（同 rule 再次 execute）合法：已移动文件 src 不存在 → skipped，不产生重复移动。
