# DESIGN · 失败可见与可重试

> 上游：[`SPEC.md`](./SPEC.md)（P0-2）。本文件只写"怎么实现"，验收标准在 SPEC §7。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，错误分类表见 §4.2（**不在此重复定义**）。

| 项 | 值 |
|---|---|
| 对应规范 | P0-2 |
| 设计版本 | v1（2026-12-02） |
| 新增文件 | `src-tauri/src/job_errors.rs`、`src/components/JobFailures.vue` |
| 修改文件 | `src-tauri/src/jobs.rs`、`commands.rs`、`lib.rs`、`src/App.vue` |
| 新增依赖 | **无** |
| 数据库变更 | **无**（纯读写现有 `jobs` 表） |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `src-tauri/src/job_errors.rs` | `classify(msg) -> ErrorKind` 纯函数 + 中文提示映射 | `pub` |
| `src-tauri/src/jobs.rs` | `list_failures` / `retry_one` / `retry_failed` / `dismiss_failed` / `counts_by_kind` | `pub` |
| `commands.rs` | 4 个命令，把 `ErrorKind` 转成 camelCase 字符串 | `#[tauri::command]` |
| `src/components/JobFailures.vue` | 失败面板（抽屉） | 组件 |

**为什么单独一个 `job_errors.rs`**：分类逻辑是纯字符串匹配，零依赖，可以单测覆盖 6 类 + 兜底。放在 `jobs.rs` 里会和 SQL 混在一起，测试要开内存库，慢且没必要。

---

## 2. 数据结构

### 2.1 无表结构变更

失败项 = `jobs` 表 `status='failed'` 的行。`error_kind` **不入库**，查询时由 `classify(error_msg)` 现算。理由：

- 入库要加列（`ALTER TABLE ADD COLUMN` 允许，但没必要）；
- 分类规则会随错误消息演进，历史行的 `error_kind` 会过时；现算永远用最新规则；
- 现算成本 = 一次小写转换 + 5 次 `contains`，一页 50 条可忽略。

### 2.2 `ErrorKind`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind { Decode, Missing, Permission, Unsupported, Busy, Unknown }

impl ErrorKind {
    pub fn as_str(self) -> &'static str { /* "decode" | "missing" | ... */ }
    pub fn hint_zh(self) -> &'static str { /* 中文提示，见 CONVENTIONS §4.2 */ }
}
```

`as_str()` 的返回值必须与 `CONVENTIONS.md` §4.2 表格第一列**逐字一致**。

### 2.3 `FailureRow`（返回给前端）

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureRow {
    pub job_id: String,
    pub kind: String,
    pub photo_id: Option<String>,
    pub file_name: String,     // 无照片时为空串
    pub file_path: String,     // 无照片时为空串
    pub error_kind: String,
    pub error_msg: String,     // 原始错误，未翻译
    pub attempts: i64,
    pub finished_at: String,
}
```

---

## 3. 关键流程

### 3.1 分类（纯函数）

```
classify(msg):
  m = msg.to_lowercase()
  if 含 "decode" | "format error" | "illegal start bytes" | "invalid png signature" → Decode
  if 含 "no such file" | "os error 2"                                             → Missing
  if 含 "permission denied" | "os error 5"                                        → Permission
  if 含 "unsupported"                                                             → Unsupported
  if 含 "database is locked" | "sqlite_busy"                                      → Busy
  else                                                                            → Unknown
```

**顺序有意义**：`decode` 排第一，因为 "Format error decoding Jpeg: Illegal start bytes:8950" 同时含 `format error` 与 `decode`，结果一样，但把最具体的放前面便于以后插入新规则时判断优先级。

`Busy` 分类存在的意义不是给用户看，而是**当断言用**：`SQLITE_BUSY` 本该被 P0-3 的 `with_retry` 吸收，一旦出现在失败清单里就说明重试封装漏了某条写路径。这是可观测性，不是功能。

### 3.2 查询失败清单

```
命令 list_job_failures(kind?, limit, offset)
  → 拿 state.conn 短锁
  → 一条 SQL 拿行（JOIN photos/files 取文件名与路径）
  → 释放锁
  → 逐行 classify(error_msg) 填 errorKind
  → 返回
```

**不持有锁做分类**：分类是纯计算，放在锁内会无谓延长持锁时间。

### 3.3 重试

```
retry_one(job_id):
  UPDATE jobs SET status='pending', attempts=0, priority=5,
                  error_msg=NULL, started_at=NULL, finished_at=NULL
  WHERE id=?1 AND status='failed'
  → 影响 0 行 → 返回 Err("该任务不在失败状态")
  → 影响 1 行 → 若该 kind 的 runner 未在跑，顺带 run_jobs(kind)
```

**重试后自动起 runner**：用户点重试的期望是"它开始重新处理"，而不是"它变回排队状态但没人管"。这是 SPEC 用户故事明确要求的。

### 3.4 忽略

```
dismiss_failed(kind?):
  UPDATE jobs SET status='cancelled', finished_at=?2 WHERE status='failed' AND (kind 过滤)
```

用 `cancelled` 而非新状态，因为 `status` 是 TEXT 无约束，但引入新状态会让 P0-1 的状态机与 `stats` 的 `SUM(布尔)` 全部要改。`cancelled` 语义上是"不再处理"，完全够用。

**可逆性**：忽略只改 job 状态，不改照片。重新 `enqueue_jobs` 会重新入队（`face` 除外，见 P0-1 DESIGN §4.1 的"已完成"判定——这也是为什么忽略人脸失败项要提示"需走重建入口"）。

---

## 4. 完整 SQL

### 4.1 失败清单（含分页）

```sql
SELECT j.id, j.kind, j.photo_id, j.error_msg, j.attempts, j.finished_at,
       COALESCE(p.display_name, '') AS file_name,
       COALESCE(f.path, '')         AS file_path
FROM jobs j
LEFT JOIN photos p ON p.id = j.photo_id
LEFT JOIN files  f ON f.photo_id = j.photo_id AND f.role = 'primary'
WHERE j.status = 'failed'
  AND (?1 IS NULL OR j.kind = ?1)      -- kind 为 None 时不过滤
ORDER BY j.finished_at DESC
LIMIT ?2 OFFSET ?3;
```

- `LEFT JOIN` 必须：`jobs.photo_id` 可为 NULL，且照片可能已被删（CASCADE 会删任务，但历史脏数据可能存在）。
- `COALESCE(..., '')`：避免前端处理 `null` 文件名。这是**展示层兜底**，与 `CONVENTIONS.md` §2.3 禁止用空串冒充 NULL 不冲突——那里说的是数据语义，这里说的是展示字符串。

### 4.2 按 kind 计数（状态栏用）

```sql
SELECT kind, COUNT(*) AS n FROM jobs WHERE status='failed' GROUP BY kind;
```

比逐 kind 查 3 次少 2 次扫描。

### 4.3 单条重试

```sql
UPDATE jobs
SET status='pending', attempts=0, priority=5,
    error_msg=NULL, started_at=NULL, finished_at=NULL
WHERE id=?1 AND status='failed';
```

`AND status='failed'` 保证幂等：重复点重试，第二次影响 0 行。

### 4.4 批量重试 / 忽略

```sql
-- 批量重试
UPDATE jobs SET status='pending', attempts=0, priority=5,
                error_msg=NULL, started_at=NULL, finished_at=NULL
WHERE status='failed' AND (?1 IS NULL OR kind=?1);

-- 忽略
UPDATE jobs SET status='cancelled', finished_at=?2
WHERE status='failed' AND (?1 IS NULL OR kind=?1);
```

---

## 5. 前端结构

### 5.1 状态栏（`App.vue`）

现有状态栏已显示「已启用 · 72 张人脸 · 1 个人物簇」。失败数追加在其后：

```
语义索引中… 120/3200 · 失败 2        ← 失败 2 可点击，红色（#dc2626）
```

`failed === 0` 时整段不渲染（不显示"失败 0"，避免噪声）。

### 5.2 失败面板（`JobFailures.vue`）

```
┌─ 处理失败 (2) ───────────────────────── ✕ ┐
│ [全部] [语义索引 1] [文字识别 1] [人脸 0]  │  ← kind 分组 Tab
├───────────────────────────────────────────┤
│ 金价下跌原因及市场分析.jpeg                │
│ 图片格式损坏或扩展名不符                   │  ← hint_zh
│ D:\Photos\...\金价下跌....jpeg  3 次  12-01│
│                              [重试]        │
├───────────────────────────────────────────┤
│ 4.png  图片格式损坏或扩展名不符   [重试]   │
├───────────────────────────────────────────┤
│                    [全部重试]  [忽略全部]  │
└───────────────────────────────────────────┘
```

交互约定：

| 元素 | 行为 |
|---|---|
| 打开面板 | 只在用户点击时加载（`list_job_failures`），**不在启动时预加载** |
| 分页 | `limit=50`，滚动到底加载下一页（`offset += 50`） |
| 重试成功 | 从列表移除该行，计数 -1；不刷新整页 |
| 全部重试 | 二次确认？**不需要**——重试无害且可重复 |
| 忽略全部 | **需要**二次确认（`confirm()` 即可，说明"只是不再提示，不影响照片"） |
| 原始错误 | 折叠展示（点「详情」展开），默认只显示中文提示 |
| 空态 | 「没有失败项」+ 一行灰字「处理失败的照片会出现在这里」 |

### 5.3 首屏提示条

启动时 `counts_by_kind` 有非 0 → 搜索框下方显示一条浅黄条：

```
⚠ 2 张照片处理失败，可能导致搜不到  [查看] [知道了]
```

「知道了」只隐藏本次会话（前端 `ref`，不持久化）——用户下次启动仍应看到，因为问题还在。

**不用模态弹窗**：索引期间反复弹窗是最烦人的交互；提示条不打断操作。

---

## 6. 性能预算

| 操作 | 目标 | 说明 |
|---|---|---|
| `list_job_failures(50)` | < 10ms | 走 `idx_jobs_status_priority` 的 `status` 前缀 |
| `counts_by_kind` | < 2ms | `GROUP BY kind` 同上 |
| 打开面板到渲染完成 | < 150ms | 含一次 invoke |
| 失败项 1000 条时面板内存 | < 5MB | 分页 50，不一次全拉 |

---

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 照片已被删除，`file_name` 空 | JOIN 结果为空 | 显示 `(照片已删除)` + job_id 前 8 位 | 是 |
| `error_msg` 为 NULL（老数据） | 读出来是 `Option<String>` | `classify("")` → `Unknown`，提示「处理失败（无详细信息）」 | 是 |
| 重试时 runner 已在跑 | `run_jobs` 返回 `started:false` | 静默接受，任务仍会被处理 | 否 |
| 重试的 job 已被 CASCADE 删除 | `UPDATE` 影响 0 行 | 返回 `Err("该任务已不存在")`，前端移除该行 | 是（轻提示） |
| 面板打开期间队列又产生新失败 | 计数过期 | 面板顶部显示「有新的失败项，点击刷新」，不自动插入（避免列表跳动） | 是 |

---

## 8. 实现顺序建议

1. **`job_errors.rs` 纯函数 + 单测** —— 零依赖，可以先把 6 类 + 兜底测透，不需要 DB。
2. **`jobs.rs` 的 4 个 SQL 函数 + 单测** —— 内存库造 failed 行即可。
3. **命令层 4 个命令** —— 此时后端可独立用控制台验证。
4. **前端状态栏计数 + 面板** —— 最后接 UI。
5. **首屏提示条** —— 依赖 3 的 `counts_by_kind`。

理由：第 1 步是整个功能最容易出错也最容易测的部分（分类规则漏一个关键字就会把 decode 归到 unknown），先做完能把后面的调试成本压到最低。前端放最后，因为它依赖的接口此时已稳定。
