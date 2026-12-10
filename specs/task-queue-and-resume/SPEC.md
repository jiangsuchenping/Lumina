# SPEC · 任务队列与断点续跑

| 项 | 值 |
|---|---|
| 规范 ID | P0-1 |
| 状态 | 已验收（2026-12-09：真机 A1–A5 与 T5.4 暂停/继续全过——A2 强杀续跑守恒零丢失、A3 日志恰 3 次解码失败、A4 取消计时；A5 RSS 884MB 用户裁决接受为环境偏差，A1-ui 不适用（幂等由 P1-16 自动化覆盖）；TASKS 27/27；证据 C:\t\evidence\TC-A2-C2.txt、a3.mjs、a4-cancel.mjs、face-pause.mjs、runner-states.mjs。**2026-12-10 追加 T7.1**：入队 SQL 跳过「有 files 行但全部文件已删除（is_missing=1）」的照片，修界面「失败 N」+「索引状态 N 项异常」红色提示的根因；TASKS 28/28） |
| 优先级 | P0（最高） |
| 依赖 | 无；是 P0-2 / P0-3 / P0-6 的前置 |
| 参考 | Immich（Job Queue、夜间作业、Missing 模式）、digiKam（批处理队列） |
| 影响模块 | `src-tauri/src/jobs.rs`（新增）、`commands.rs`、`db.rs`、`migrations/`、`src/App.vue` |

---

## 1. 问题与证据

现在三个批处理命令都是「一次性跑完」的形态，没有任何任务状态：

| 现状 | 代码位置 | 后果 |
|---|---|---|
| `embed_photos` 先 `SELECT ... WHERE e.photo_id IS NULL` **把全部待办读进 `Vec`**，再逐张处理 | `commands.rs` `embed_photos` | 10 万张时一次性持有 10 万条 `(id, path)`；中断即丢进度（虽靠"缺才处理"隐式续跑，但失败项每次重启都重试） |
| `ocr_photos` 同理，无 offset/resume | `commands.rs` `ocr_photos` | 同上 |
| `face_photos` 有 `limit` 但无「从第 N 张继续」 | `commands.rs` `face_photos` | 500 张上限之后没有下一批的入口 |
| 失败只 `eprintln!` | 三处命令体 | 用户不可见、无重试上限、无失败清单 |
| 无取消 | — | 跑起来只能杀进程 |
| 三个任务串行 await | `App.vue` `runAutoPipeline` | 一个卡住后面全不动；无法只跑其中一项 |

`jobs` 表在阶段 0 就已建好（`id / kind / photo_id / payload_json / priority / status / attempts / error_msg / created_at / started_at / finished_at`），**至今 0 行**——基础设施已就位，缺的是使用它的代码。

## 2. 目标

1. 所有长任务（向量化 / OCR / 人脸识别 / 扫描）统一表达为「任务行」，状态可查询。
2. 进程重启后自动续跑：**已完成的绝不重做，未完成的自动接着做，失败的按上限重试后放弃**。
3. 大库不一次性加载全部待办（分批取，单批 ≤ 200）。
4. 任务可取消、可暂停、可查看进度。
5. 队列状态可完全丢弃重建（符合「索引可抛弃」原则）。

## 3. 非目标

- 不做多进程 / 分布式 worker（单机单进程）。
- 不做用户自定义优先级 UI（先固定优先级，保留 `priority` 字段）。
- 不改模型推理实现与预处理。
- **暂停/继续已补齐（2026-12-03，T5.4）**：v1 冻结时未含 pause/resume，本轮按用户要求把契约扩到 **v1.1**，新增 `pause_jobs` / `resume_jobs` / `job_runner_states`（见 `CONTRACT.md` §2.4）。语义：暂停后不 claim 新任务、线程保留、当前这张跑完；状态不持久化（重启不续跑）。
- **真机强杀续跑、坏图三次失败、取消 ≤2s、GUI 进程内存峰值**不在本次自动化交付内：这类用例会改动用户真实库，必须由人在备份后按 `TESTPLAN.md` §4 执行。自动化侧已完成 SQL 层状态机、并发 claim、契约键名与 1 万条分批入队验证。

## 4. 用户故事

- 我在索引 1 万张照片时关掉应用，下次打开它自己接着跑，不用重新点任何按钮。
- 我能看到「还剩 3200 张 / 失败 2 张」，并且能取消、暂停/继续、重试失败（暂停/继续于 2026-12-03 T5.4 补齐，见 §3）。
- 我能点开失败列表看到是哪几张、为什么失败，并单独重试。
- 我换了一个模型版本，旧的向量自动作废，队列自动按新版本重建。

## 5. 设计

### 5.1 数据模型

复用 `jobs` 表，**不改表结构**，只加一个部分唯一索引（迁移 0004，仅 `CREATE INDEX`）：

```sql
-- 同一 kind 下，同一张照片同时只能有一个"活跃"任务，防止重复入队
CREATE UNIQUE INDEX IF NOT EXISTS idx_jobs_active
  ON jobs(kind, photo_id)
  WHERE status IN ('pending', 'running');
```

状态机：

```
pending ──claim──> running ──ok──> done
   ↑                  │
   │                  ├──err, attempts < 3──> pending (priority - 1，降优先级延后)
   │                  └──err, attempts >= 3──> failed
   └──retry_failed──── failed
pending ──cancel──> cancelled
running ──cancel──> cancelled（runner 在处理完当前一条后检查标志）
```

**stale running 处理**：单进程模型下，启动时不可能存在活跃 worker，因此启动时直接：

```sql
UPDATE jobs SET status='pending', started_at=NULL
WHERE status='running';
```

不做心跳列（避免 `ALTER TABLE` 和定时器复杂度）。代价：若将来做多进程，此策略必须改为心跳超时——在 SPEC 中标注为已知限制。

### 5.2 模块 `jobs.rs`

```rust
pub enum JobKind { Embed, Ocr, Face }

pub struct JobStats {           // serde camelCase
    pub kind: String,
    pub pending: i64, pub running: i64,
    pub done: i64, pub failed: i64, pub cancelled: i64,
    pub total: i64,
}

/// 按"缺什么补什么"入队；已存在活跃任务的跳过。返回新增条数。
pub fn enqueue_missing(conn: &Connection, kind: JobKind) -> Result<usize, String>;

/// 取一条 pending（按 priority DESC, created_at ASC），置为 running。
pub fn claim_next(conn: &Connection, kind: JobKind) -> Result<Option<JobRow>, String>;

/// 完成：ok → done；err → attempts+1，未达上限回 pending 且 priority-1（降优先级延后），否则 failed。
pub fn settle(conn: &Connection, id: &str, result: Result<(), String>) -> Result<(), String>;

pub fn stats(conn: &Connection, kind: JobKind) -> Result<JobStats, String>;
pub fn cancel_pending(conn: &Connection, kind: JobKind) -> Result<usize, String>;
pub fn retry_failed(conn: &Connection, kind: JobKind) -> Result<usize, String>;
pub fn reset_stale_running(conn: &Connection) -> Result<usize, String>;
```

入队 SQL（以 embed 为例，**不把结果集读进内存**，直接 `INSERT ... SELECT`）：

```sql
INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
SELECT lower(hex(randomblob(16))), 'embed', p.id, 5, 'pending', 0, ?1
FROM photos p
JOIN files f ON f.id = p.primary_file_id
LEFT JOIN embeddings e ON e.photo_id = p.id AND e.model_version = ?2
WHERE e.photo_id IS NULL
  AND NOT EXISTS (SELECT 1 FROM jobs j
                  WHERE j.kind='embed' AND j.photo_id=p.id
                    AND j.status IN ('pending','running'))
LIMIT 200;
```

> 分批入队：一次最多 200 条，runner 消费到低水位（pending < 50）时再补一批，避免 10 万行一次性插入与长事务。

### 5.3 执行器 `JobRunner`

- 一个 `std::thread`（不用 tokio task，避免阻塞运行时 worker）。
- 单线程串行推理：CLIP/OCR/人脸模型都在 `Mutex<Option<Model>>` 里，**并发推理只会互相抢锁**，串行更稳且不拖慢 UI。
- 取消：`Arc<AtomicBool>`，每条处理前检查；同时把 pending 批量置 cancelled。
- 进度事件（新增，沿用现有命名风格）：

```json
{ "kind": "embed", "done": 120, "failed": 2, "pending": 3200, "current": "<photo_id>" }
```

事件名：`job-progress`。

- 每处理一条就 `settle`，**不整批持锁**；取任务与结算是两次短锁。

### 5.4 命令层

| 命令 | 语义 | 备注 |
|---|---|---|
| `job_stats(kind)` | 查询统计 | 同步（亚毫秒） |
| `enqueue_jobs(kind)` | 入队缺项，返回新增数 | async |
| `run_jobs(kind)` | 启动 runner；已在跑则直接返回 | async，立即返回不等待 |
| `cancel_jobs(kind)` | 取消 pending + 置标志 | async |
| `retry_failed_jobs(kind)` | failed → pending（attempts 归零） | async |

**向后兼容**：`embed_photos` / `ocr_photos` / `face_photos` 保留为薄封装 = `enqueue_missing` + 循环 drain 到空（同步语义），前端可先不改；新 UI 再切到 `run_jobs` + `job-stats`。

### 5.5 错误处理

- 单条失败不中断整队：`attempts += 1`；`attempts < 3` → 回 `pending` 且 `priority -= 1`（降优先级以延后重试，避免一张坏图卡住队头）。
  - ⚠️ 取任务是 `ORDER BY priority DESC`，所以数值越大越靠前；`+1` 会把刚失败的坏图**提到队头**，与"延后"相反。2026-12-02 评审时修正为 `-1`。
- `error_msg` 截断 500 字符，保留原始错误（供 P0-2 展示与分类）。
- 入队/结算的 DB 错误向上返回，由命令层转成可读消息。
- SQLITE_BUSY：复用 P0-3 的 `db::with_retry` 包装。

## 6. 红线与约束

- 队列只处理**衍生数据**（向量 / OCR 文本 / 人脸特征），绝不改动原图。
- `jobs` 可整体清空：清空后重新 `enqueue_missing` 即可重建，不丢任何用户数据。
- 不新增网络访问；不引入新 crate（`std::thread` + `rusqlite` 足够）。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| A1 | 入队幂等：连续两次 `enqueue_jobs(embed)`，第二次返回 0 | 单测 |
| A2 | 断点续跑：处理 100 条时强杀进程，重启后 `pending+running = 剩余数`，`done` 不回退 | 集成测试 + 真机 |
| A3 | 失败上限：坏图重试 3 次后 `status='failed'`、`attempts=3`，不再自动重试 | 单测 |
| A4 | 取消：`cancel_jobs` 后 2 秒内 runner 停止，pending 全部变 cancelled | 单测 + 真机 |
| A5 | 大库内存：1 万条待办时进程内存峰值 < 300MB（对比现状的全量 `Vec`） | 真机压测 |
| A6 | 不重复推理：同一条照片不会被两个 runner 同时处理（唯一索引保证） | 单测（并发 claim） |

## 8. 测试计划

- **单测**（`jobs.rs` 内，内存库）：状态机全路径、attempts 上限、幂等入队、stale 重置、cancel、retry。
- **集成**：1000 条假记录 + mock 处理器（不加载真模型），验证 runner 吞吐与取消。
- **真机**：真实库 266 张，跑到一半 `taskkill`，重启看续跑；再对 2 张已知坏图验证 attempts 上限。
- **回归**：现有 `cargo test --lib` 82 项必须全绿。

## 9. 任务拆分

1. 迁移 0004：`idx_jobs_active`（部分唯一索引）。
2. `jobs.rs`：`enqueue_missing` / `claim_next` / `settle` / `stats` / `cancel_pending` / `retry_failed` / `reset_stale_running` + 单测。
3. `JobRunner`：线程、取消标志、进度事件、低水位补队。
4. 三个处理器：把 `embed_photos` / `ocr_photos` / `face_photos` 的单张逻辑抽成 `process_one(kind, photo_id)`。
5. 命令层 + 旧命令薄封装。
6. 前端：状态栏显示队列进度（复用现有 `message` + 新增进度条），暂停/继续/取消按钮。
7. 失败列表（与 P0-2 合并交付）。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| runner 线程与 UI 命令抢模型锁，导致搜索变慢 | 串行 runner + 每条之间让出；必要时 runner 优先级降低（`thread::sleep(1ms)`） |
| 唯一索引与历史重复行冲突 | 迁移前先清理重复的 active 行（`DELETE` 保留最新一条） |
| 队列把磁盘 IO 打满影响浏览 | 批间休眠 5ms；缩略图读取走独立线程池（已有 8 并发） |
| 回滚 | 停用 runner、`DELETE FROM jobs`、旧命令薄封装恢复原状；无 schema 破坏性变更 |
