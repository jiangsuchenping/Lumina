# DESIGN · 任务队列与断点续跑

> 上游：[`SPEC.md`](./SPEC.md)（P0-1）。本文件只写"怎么实现"，验收标准在 SPEC §7。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P0-1 |
| 设计版本 | v1（2026-12-02） |
| 新增文件 | `src-tauri/src/jobs.rs`、`migrations/0004_jobs_active_index.sql` |
| 修改文件 | `src-tauri/src/lib.rs`（注册模块）、`commands.rs`（薄封装 + 5 个新命令）、`db.rs`（迁移常量）、`src/App.vue` |
| 新增依赖 | **无**（`std::thread` + `rusqlite` 已够） |

---

## 0. 对 SPEC 的一处修订（实现前必须先改 SPEC）

SPEC §5.1 写「`claim_next` 按 `priority DESC, created_at ASC` 取任务」，同时 §5.1/§5.5 写「失败重试时 `priority += 1`（延后重试，避免一张坏图卡住队头）」。

**这两句互相矛盾**：`DESC` 下数值越大越靠前，`+1` 等于把刚失败的坏图**提到队头**，正好是要避免的结果。

本设计定稿为：**保留 `priority DESC`（大 = 更急，符合直觉），重试改为 `priority - 1`**。

- 默认 `priority = 5`；重试一次变 4，两次变 3（`attempts` 上限 3，最多降 2 次）。
- 不设下限：负数只是排序更靠后，无副作用。
- SPEC §5.1 状态机与 §5.5 错误处理两处同步改为 `priority - 1`。

> 为什么不改成 `ORDER BY priority ASC`：那样 `priority` 的语义变成"小 = 更急"，与字段名和索引注释（`idx_jobs_status_priority`）都相反，后来者极易踩坑。改运算符比改语义安全。

---

## 1. 模块划分

| 文件 | 职责 | 对外可见性 |
|---|---|---|
| `src-tauri/src/jobs.rs` | 队列表的全部 SQL 与状态机；不持有任何模型、不做推理 | `pub` 函数，`JobKind` 公开 |
| `src-tauri/src/commands.rs` 的 runner 段 | 后台线程：取任务 → 调处理器 → 结算 → 发事件 | `pub(crate)` `start_runner` / `cancel_runner` |
| `commands.rs` | 命令层：参数校验、错误转中文、把 `state` 里的模型传给处理器 | `#[tauri::command]` |
| `commands.rs` 的 `process_one` | 单张照片的实际处理（CLIP / OCR / 人脸），从现有三个命令体抽出 | `pub(crate)` |
| `commands.rs::init_state` | 启动时 `jobs::reset_stale_running`（实际落点，不是 `lib.rs`） | — |
| `lib.rs` | 注册 `jobs` 模块与 5 个新命令 | — |

> **实现偏差（已核）**：设计初稿把 runner 放在 `jobs.rs` 的 `runner` 子模块，落地时改到 `commands.rs`——模型类型只出现在命令层，`jobs.rs` 保持"只认 SQL、不认模型"的边界更干净；runner 与 `process_one` 同模块也避免循环依赖。

**边界红线**：`jobs.rs` 里**不允许**出现 `ClipModel` / `OcrEngine` / `FaceEngine` 类型。它只管"谁该做、做到哪了"，不知道"怎么做"。这条边界让队列可以单测（用 mock 处理器），不必加载任何模型。

---

## 2. 数据结构

### 2.1 表（已存在，不改）

```sql
-- migrations/0001_init.sql:187，已存在，本次不动
CREATE TABLE jobs (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    photo_id        TEXT REFERENCES photos(id) ON DELETE CASCADE,
    payload_json    TEXT,
    priority        INTEGER NOT NULL DEFAULT 5,
    status          TEXT NOT NULL DEFAULT 'pending',
    attempts        INTEGER DEFAULT 0,
    error_msg       TEXT,
    created_at      TEXT NOT NULL,
    started_at      TEXT,
    finished_at     TEXT
);
CREATE INDEX idx_jobs_status_priority ON jobs(status, priority, created_at);
```

`photo_id` 带 `ON DELETE CASCADE`——删照片时它的任务自动消失，队列不会积累孤儿任务。这是现有设计，直接受益。

### 2.2 迁移 0004（唯一新增 DDL）

```sql
-- migrations/0004_jobs_active_index.sql
-- 目的：同一 (kind, photo_id) 同时只能有一个活跃任务，防止重复入队导致重复推理。
-- 为什么用部分索引：已完成/失败/取消的历史行必须允许共存（一张照片可能失败多次），
-- 只有 pending/running 需要唯一。
CREATE UNIQUE INDEX IF NOT EXISTS idx_jobs_active
  ON jobs(kind, photo_id)
  WHERE status IN ('pending', 'running');
```

⚠️ **上线前必须清理历史重复行**，否则建索引直接失败。现有库 `jobs` 是 0 行，所以本次无风险；但迁移脚本仍要写成幂等且能处理脏数据：

```sql
-- 若存在重复活跃行，保留最新一条（created_at 最大），其余置 cancelled
UPDATE jobs SET status='cancelled', finished_at=strftime('%Y-%m-%dT%H:%M:%SZ','now')
WHERE status IN ('pending','running')
  AND rowid NOT IN (
    SELECT MAX(rowid) FROM jobs
    WHERE status IN ('pending','running')
    GROUP BY kind, photo_id
  );
```

顺序：**先清理，再建索引**。

### 2.3 状态机（定稿）

```
                    ┌──────────────────────────────────────┐
                    │                                      │
  [enqueue] ──> pending ──claim──> running ──ok──> done    │
                    ↑                  │                   │
                    │                  ├─ err, attempts<3 ─┘
                    │                  │    (attempts+1, priority-1)
                    │                  └─ err, attempts>=3 ──> failed
                    │                                          │
                    ├──────────── retry_failed ────────────────┘
                    │            (attempts=0, priority=5)
                    │
              cancel_pending
                    │
                    └──> cancelled
```

`done` / `failed` / `cancelled` 是终态，只由 `retry_failed` / `retry_job` 拉回 `pending`。

---

## 3. 关键流程

### 3.1 入队（分批，不读进内存）

```
命令 enqueue_jobs(kind)
  → 拿 state.conn 短锁
  → 循环: INSERT ... SELECT ... LIMIT 200，直到 inserted < 200 或达总上限 2000/次调用
  → 释放锁，返回新增条数
```

**为什么单次最多 2000**：入队本身是 DB 写，10 万行一次性插入会产生长事务 + 大 WAL，期间其它写操作全部排队。分批后每批独立提交，UI 的其它操作可以插进来。

### 3.2 runner 线程

```
run_jobs(kind):
  先检查模型/人脸开关（调用方顺序错误直接返回 Err，不消耗任务重试额度）
  若已有该 kind 的 runner 在跑 → 直接返回 { started: false }
  否则 spawn 线程，立即返回 { started: true }

线程主体（循环，直到 取消 或 队列空）:
  loop:
    if cancel_flag.load() { break }
    job = claim_next(conn, kind)?          // 短锁
    if job.is_none() {
        if refill(conn, kind)? == 0 { break }   // 低水位补队，补不到就是真没了
        continue
    }
    path = primary_path_for_photo(conn, photo_id)  // 短锁；找不到按单条失败结算
    result = catch_unwind(process_one(state, kind, photo_id, path))
    settle(conn, job.id, result)           // 短锁；单条失败不中断整队
    if 累计 20 条 || 距上次 ≥100ms { emit job-progress }
  结束时: 必发一次 finished:true 终态事件；wal_checkpoint 由 P0-3 负责，这里不碰
```

**线程模型**：`std::thread`，不用 tokio。理由：三个模型都在 `Mutex<Option<...>>` 里，并发推理只会互相抢锁，串行反而更稳；且 tokio 的 worker 被同步推理阻塞会拖慢整个运行时的定时器。

**锁范围**：`claim_next` 与 `settle` 各自独立短锁，**处理一张照片的全程不持锁**。这是避免"索引时界面卡住"的关键（前一轮启动卡顿的教训）。

### 3.3 处理器（`process_one`）

从现有三个命令体抽出，签名统一（实现比初稿多一个 `path` 参数：队列只拿得到 `photo_id`，路径在 runner/旧命令侧查一次后传入，避免在处理器内重复查库）：

```rust
pub(crate) fn process_one(
    state: &AppState,
    kind: JobKind,
    photo_id: &str,
    path: &str,
) -> Result<(), String>
```

内部按 `kind` 分派，各自从 `state` 拿模型锁。抽出的好处：现有 `embed_photos` 等命令改为薄封装后，逻辑只有一份，不会出现"命令里能处理、队列里不能"的分叉。旧命令的薄封装共用 `run_old_command` + `drain_jobs_sync`，与 runner 调用同一组 `claim_next` / `settle`。

### 3.4 取消

```rust
struct CancelToken(Arc<AtomicBool>);
```

- `cancel_jobs(kind)`：置 flag + 把该 kind 的 `pending` 全部 `UPDATE ... SET status='cancelled'`。
- runner 在**每条处理前**检查 flag。正在推理的那一张不中断（CLIP 单张约 100–300ms，等它做完比强杀安全）。
- 最坏延迟 = 单张推理时间，远小于 SPEC 要求的 2 秒。

---

## 4. 完整 SQL

参数用 `?1` 递增编号，按顺序绑定。

### 4.1 入队（三种 kind）

```sql
-- embed：缺当前模型版本的向量
INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
SELECT lower(hex(randomblob(16))), 'embed', p.id, 5, 'pending', 0, ?1
FROM photos p
LEFT JOIN embeddings e ON e.photo_id = p.id AND e.model_version = ?2
WHERE e.photo_id IS NULL
  AND NOT EXISTS (SELECT 1 FROM jobs j
                  WHERE j.kind='embed' AND j.photo_id=p.id
                    AND j.status IN ('pending','running'))
LIMIT 200;
```

```sql
-- ocr：缺当前引擎版本的 OCR 文档
INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
SELECT lower(hex(randomblob(16))), 'ocr', p.id, 5, 'pending', 0, ?1
FROM photos p
LEFT JOIN ocr_docs d ON d.photo_id = p.id AND d.engine_version = ?2
WHERE d.photo_id IS NULL
  AND NOT EXISTS (SELECT 1 FROM jobs j
                  WHERE j.kind='ocr' AND j.photo_id=p.id
                    AND j.status IN ('pending','running'))
LIMIT 200;
```

```sql
-- face：人脸表没有 model_version 维度的"已完成"标记，改为"没有任何人脸行"
-- 注意：检测为 0 张脸的照片也是"已完成"，但它没有 faces 行 → 会被反复入队。
-- 解决：用 jobs 自己的 done 记录判断（见下方"已完成的判定"）。
INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
SELECT lower(hex(randomblob(16))), 'face', p.id, 5, 'pending', 0, ?1
FROM photos p
WHERE NOT EXISTS (SELECT 1 FROM jobs j
                  WHERE j.kind='face' AND j.photo_id=p.id)
LIMIT 200;
```

**`face` 的"已完成"判定**：不能用"有没有 faces 行"——0 张脸的照片永远没有行，会无限重复入队。改用 `jobs` 表自身：该照片只要存在过 `face` 任务（任何状态），就不再自动入队。代价是"想重跑人脸"必须走 P0-5 的显式重建入口，这正好符合"人脸重建要谨慎"的红线。

> `photo_id` 对 `face` 必须非空。`jobs.photo_id` 允许 NULL（为将来的全局任务预留），但 `face` 不允许——入队 SQL 已用 `FROM photos p` 保证。

### 4.2 取任务（原子 claim）

```sql
UPDATE jobs
SET status='running', started_at=?2
WHERE id = (
    SELECT id FROM jobs
    WHERE kind=?1 AND status='pending'
    ORDER BY priority DESC, created_at ASC
    LIMIT 1
)
AND status='pending'
RETURNING id, photo_id, attempts, payload_json;
```

- `RETURNING` 需要 SQLite ≥ 3.35；`src-tauri/Cargo.lock` 中 `libsqlite3-sys 0.34.0` / `rusqlite 0.36.0` 满足该下限。**不写死具体 SQLite 版本号**（锁文件里读不出来），实现时用 `SELECT sqlite_version()` 实测确认。
- 外层 `AND status='pending'` 是双保险：即使将来多进程，`UPDATE` 的原子性也保证同一条不会被两个 runner 同时 claim（第二个会更新 0 行）。

### 4.3 结算

```sql
-- 成功
UPDATE jobs SET status='done', finished_at=?2, error_msg=NULL WHERE id=?1;

-- 失败（一次搞定三种分支）
UPDATE jobs SET
    attempts = attempts + 1,
    status = CASE WHEN attempts + 1 >= 3 THEN 'failed' ELSE 'pending' END,
    priority = CASE WHEN attempts + 1 >= 3 THEN priority ELSE priority - 1 END,
    error_msg = ?2,
    started_at = CASE WHEN attempts + 1 >= 3 THEN started_at ELSE NULL END,
    finished_at = CASE WHEN attempts + 1 >= 3 THEN ?3 ELSE NULL END
WHERE id = ?1;
```

`error_msg` 入库前在 Rust 侧截断 500 字符（`CONVENTIONS.md` §4.3）。

### 4.4 统计

```sql
SELECT
  COALESCE(SUM(status='pending'),0)   AS pending,
  COALESCE(SUM(status='running'),0)   AS running,
  COALESCE(SUM(status='done'),0)      AS done,
  COALESCE(SUM(status='failed'),0)    AS failed,
  COALESCE(SUM(status='cancelled'),0) AS cancelled,
  COUNT(*)                            AS total
FROM jobs WHERE kind=?1;
```

`SUM(布尔)` 在 SQLite 里是 0/1 求和，比 5 次 `COUNT(*)` 少 4 次全表扫。

### 4.5 其它

```sql
-- 取消 pending
UPDATE jobs SET status='cancelled', finished_at=?2
WHERE kind=?1 AND status='pending';

-- 批量重试失败项（重置 attempts 与 priority）
UPDATE jobs SET status='pending', attempts=0, priority=5, error_msg=NULL, started_at=NULL, finished_at=NULL
WHERE kind=?1 AND status='failed';

-- 启动复位：单进程模型下启动时不可能有活跃 worker
UPDATE jobs SET status='pending', started_at=NULL WHERE status='running' AND attempts < 3;
UPDATE jobs SET status='failed',  finished_at=?1 WHERE status='running' AND attempts >= 3;

-- 低水位补队判断
SELECT COUNT(*) FROM jobs WHERE kind=?1 AND status IN ('pending','running');
```

---

## 5. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| `enqueue_missing` 单批 200 条 | < 10ms | 单测里 `Instant::now()` |
| `claim_next` | < 1ms | 同上 |
| `stats` | < 1ms | 同上 |
| runner 空闲轮询占用 | 0%（队列空即退出，不 sleep 轮询） | 观察 CPU |
| 1 万条待办时进程内存峰值 | < 300MB（对比现状全量 `Vec`） | 真机任务管理器 |
| 索引期间 UI 操作延迟 | < 100ms | CDP 计时 |

**关键**：队列空时 runner **退出线程**，不做定时轮询。新任务来了由 `run_jobs` 重新拉起。这样空闲时零 CPU。

---

## 6. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 模型未加载 | runner 取模型时 `None` | 该 kind 全部 pending 退回，`settle` 记 `"模型未加载"`，线程退出 | 是（失败清单） |
| 单张解码失败 | `process_one` 返回 `Err` | `attempts+1`，未达 3 次回 pending 并降优先级 | 是（达 3 次后进失败清单） |
| `SQLITE_BUSY` | `claim/settle` | 走 P0-3 `with_retry` | 否（内部吸收） |
| runner panic | 线程返回非正常 | `catch_unwind` 包住单条处理；panic 后结算为失败并继续下一条 | 是 |
| 唯一索引冲突（重复入队） | `INSERT` 报 `UNIQUE` | `INSERT OR IGNORE` 语义，忽略即可 | 否 |
| 照片在处理中被删 | `photo_id` 外键 CASCADE 已删任务 | `settle` 更新 0 行，静默跳过 | 否 |

---

## 7. 实现顺序建议

1. **迁移 0004 + 清理脏数据** —— 独立可验证（`cargo test --lib` 的迁移测试）。
2. **`jobs.rs` 纯 SQL 层 + 单测**（内存库，不需要模型）—— 状态机全路径可在此测完。
3. **`process_one` 抽取** —— 纯重构，现有三个命令改为薄封装，行为不变，跑一遍真实库确认向量数不变。
4. **runner 线程 + 取消 + 事件** —— 此时才引入并发，出问题好定位。
5. **命令层 + 前端进度条** —— 最后接 UI。

顺序理由：第 2 步之前完全不碰并发和模型，状态机 bug 能靠单测秒级定位；第 3 步是纯重构且可回归（`embeddings` 计数前后一致）；把并发留到第 4 步，避免"状态机错"和"线程错"两类 bug 混在一起。

---

## 8. 实现偏差记录（2026-12-02 实施后回填）

| 初稿设计 | 实际落地 | 原因 / 证据 |
|---|---|---|
| runner 在 `jobs.rs` 的 `runner` 子模块 | `commands.rs` 的 `start_runner` / `run_loop` | `jobs.rs` 保持"不认模型"边界；与 `process_one` 同模块避免循环依赖 |
| `process_one(state, kind, photo_id)` | 增加 `path: &str` 参数 | 路径由调用方短锁查一次；处理器内不重复查库 |
| 模型未加载时在 runner 内 `settle(err)` 并退出 | `run_jobs` 启动前直接返回中文错误 | 不把"调用顺序错"记成照片失败次数，避免白白消耗 3 次重试额度 |
| 旧命令"薄封装 = enqueue + 同步 drain" | 增加 `run_old_command` / `drain_jobs_sync`，与 runner 共用 claim/settle | 把两条路径进一步收敛到同一组 SQL；键名差异由 `commands::tests::legacy_command_results_keep_distinct_shapes` 钉死 |
| `ocr-progress` 保留到前端切换完成 | 本次切换完成，后端 emit 与前端监听一并删除 | 统一由 `job-progress` 供展示；`face-progress` 仍被 FaceAlbum 使用，保留 |
| 暂停/继续（SPEC 用户故事提及） | 未实现，延后 P0-2 | `CONTRACT.md` v1 冻结时没有 pause/resume 命令，不擅自扩接口 |
