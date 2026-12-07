# 跨规范统一约定

本文件是 6 条 P0 规范**共用的契约层**。各目录下的 `DESIGN.md` / `CONTRACT.md` / `TASKS.md` / `TESTPLAN.md` 只写本功能特有的内容，凡是这里已经定好的（命名、错误、迁移编号、事件、验证命令）一律引用本文件，**不重复定义**。

违反本文件的实现，即使功能正确也不予验收。

---

## 1. 文档地图

每个功能目录固定 5 份文件，各回答一个问题，**不允许内容互相抄**：

| 文件 | 回答的问题 | 谁在看 | 什么时候改 |
|---|---|---|---|
| `SPEC.md` | 做什么、为什么、验收什么 | 所有人 | 需求变化时 |
| `DESIGN.md` | 怎么实现（模块/数据流/SQL/伪代码/性能预算） | 后端 | 实现前定稿，实现中修正 |
| `CONTRACT.md` | 前后端怎么对接（签名/类型/错误/事件） | 前后端同时 | **实现前冻结**，改要双方确认 |
| `TASKS.md` | 按什么顺序做（勾选式，带文件路径与依赖） | 执行者 | 每完成一项就勾 |
| `TESTPLAN.md` | 怎么证明做对了（用例 ↔ 验收编号映射，可执行命令） | 验收者 | 验收前补齐证据 |

**分工红线**：`DESIGN.md` 里不写验收标准（在 SPEC），`CONTRACT.md` 里不写算法（在 DESIGN），`TASKS.md` 里不写设计理由（在 DESIGN），`TESTPLAN.md` 里不写新需求（回 SPEC 改）。

---

## 2. 命名与数据格式

### 2.1 Tauri 命令

| 项 | 约定 | 现有例证 |
|---|---|---|
| Rust 函数名 | `snake_case`，动词开头 | `scan_directory`、`list_photos`、`load_face_model` |
| 前端调用名 | 与 Rust 函数名**完全一致**（不做大小写转换） | `invoke("cluster_faces", { round })` |
| 前端参数 | `camelCase`，Tauri 自动映射到 Rust 的 `snake_case` 形参 | `invoke("set_root_enabled", { id, enabled })` |
| 返回类型 | `Result<T, String>`；`T` 为 `serde_json::Value` 或带 `#[serde(rename_all = "camelCase")]` 的 struct | — |
| 阻塞型命令 | **必须**加 `#[tauri::command(async)]` | 见 §2.5 |

⚠️ `#[tauri::command(async)]` 要求返回 `Result`，纯 `T` 会编译失败。

### 2.2 JSON 字段命名

后端返回给前端的**所有** JSON key 一律 `camelCase`。两种实现方式，二选一，不得混用：

```rust
// 方式 A：结构体 + serde 重命名（推荐，有类型检查）
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStats { pub pending: i64, pub running: i64 }

// 方式 B：serde_json::json! 手写（现有代码主流写法）
serde_json::json!({ "thumbPath": ..., "takenAt": ... })
```

数据库列名一律 `snake_case`（`is_missing`、`size_bytes`、`content_hash`），**不要**为了对齐前端而改列名。

### 2.3 ID 与时间

| 项 | 约定 |
|---|---|
| 主键 | ULID 字符串，`ulid::Ulid::new().to_string()`（26 字符，字典序=时间序） |
| 时间 | RFC3339 UTC 字符串，`chrono::Utc::now().to_rfc3339()`（现有 `now_iso()`） |
| 日期分组 | 从 `taken_at` 取前 4 字符作年份：`substr(taken_at, 1, 4)` |
| 空值 | 数据库用 `NULL`；JSON 用 `null`（Rust `Option<T>` → `T \| null`），**不用空字符串冒充** |

⚠️ 现有 `list_photos` 里对 `Option<String>` 用了 `.unwrap_or_default()`，把 `NULL` 变成 `""`。新代码**不要**沿用这个写法——空字符串会让前端无法区分"没有"和"空"。

### 2.4 表与索引命名

| 对象 | 规则 | 例 |
|---|---|---|
| 表 | 小写复数 `snake_case` | `photos`、`files`、`scan_excludes`、`jobs` |
| 索引 | `idx_<表>_<列...>` | `idx_files_photo`、`idx_jobs_status_priority` |
| 部分索引 | 同上，SQL 带 `WHERE` | `idx_jobs_active` |
| 外键列 | `<单数实体>_id` | `photo_id`、`person_id`、`root_id` |

### 2.5 命令线程模型

Tauri 的规则：**不带 `async` 的命令在主线程执行**。凡是有 IO / 模型推理 / 大批量 DB 的命令，必须标 `#[tauri::command(async)]`，否则会堵住事件循环（症状：窗口无法最大化、界面卡顿）。

已按此改造的 15 个命令：`scan_directory`、`scan_all`、`list_photos`、`read_thumbnail`、`read_face_thumbnail`、`load_model`、`embed_photos`、`load_ocr_model`、`ocr_photos`、`search_text`、`search_by_name`、`search_text_in_image`、`load_face_model`、`face_photos`、`cluster_faces`。

判定口径：**单次调用可能超过 5ms 的命令，一律 async**。纯内存读（如 `get_stats`）保持同步。

---

## 3. 事件约定

事件名 `kebab-case`，形如 `<域>-progress`。payload 必须含**分子与分母**，否则前端画不出进度。

现有事件清单（`emit` 位置：`commands.rs`）：

| 事件名 | payload | 消费方 | 状态 |
|---|---|---|---|
| `scan-progress` | `{ scanned, indexed, root?, index?, total? }` | `App.vue:591` | ✅ 已消费 |
| `face-progress` | `{ done, total, finished? }` | `FaceAlbum.vue:182` | ✅ 已消费 |
| `job-progress` | `{ kind, done, failed, pending, current, finished? }` | `App.vue` | ✅ 已消费；另有 1s `job_stats` 轮询兜底 |

已删除事件（P0-1 落地后）：`embed-progress`（后端 emit 但前端从未监听）、`ocr-progress`（前端已切换到 `job-progress`，emit 与监听一并移除）。

约定：

- emit 失败一律 `let _ = app.emit(...)`，**不得 unwrap**（窗口可能已关闭）。
- 高频事件必须节流：**≥ 20 条处理一次** 或 **≥ 100ms 一次**，取先到者。现有 `scan-progress` 是每 20 条一次，沿用这个口径。
- 事件只用于展示，**不得**作为业务状态来源。要状态就查命令（`job_stats` / `index_report`）。

---

## 4. 错误约定

### 4.1 类型

所有命令返回 `Result<T, String>`。`String` 是**给人看的中文消息**，不是错误码。

### 4.2 错误分类（`errorKind`）

P0-2 起，原始错误串保留原文，另算一个 `errorKind` 供 UI 分组。**这是全项目唯一的分类表**，其它规范引用它，不得另立一套：

| `errorKind` | 匹配关键字（对 `error_msg` 小写包含） | 中文提示 | 用户可做什么 |
|---|---|---|---|
| `decode` | `decode` / `format error` / `illegal start bytes` / `invalid png signature` | 图片格式损坏或扩展名不符 | 修复文件后重试 |
| `missing` | `no such file` / `os error 2` | 文件已不存在 | 重新扫描 |
| `permission` | `permission denied` / `os error 5` | 无读取权限 | 改权限后重试 |
| `unsupported` | `unsupported` | 不支持的格式 | 无法处理 |
| `busy` | `database is locked` / `sqlite_busy` | 数据库忙（应已被 P0-3 重试吸收，出现即为 bug） | 重试 |
| `unknown` | 其他 | 处理失败（附原始错误） | 重试 |

新增分类必须同时改这张表和 P0-2 的单测，两处不一致视为未完成。

### 4.3 消息规范

- 面向用户的错误：中文，说清**发生了什么 + 影响 + 建议动作**。例：`"索引库损坏，可重建索引（不影响原图）"`。
- 保留原始错误：附加在末尾，格式 `"{中文说明}: {原始错误}"`，原始错误不翻译。
- `error_msg` 入库前截断 **500 字符**（防止一条超长栈把 `jobs` 表撑大）。
- 日志用 `eprintln!("[模块] ...")`，模块标签小写：`[scan]` `[embed]` `[ocr]` `[face]` `[db]` `[watch]`。

---

## 5. 数据库迁移约定

### 5.1 编号分配（防止并行开发撞号）

现有：`0001_init` / `0002_scan_excludes` / `0003_face_quality_rejected`，`SCHEMA_VERSION = 3`。

**已分配，不得重复占用**：

| 编号 | 归属 | 内容 | 状态 |
|---|---|---|---|
| `0004` | P0-1 | `idx_jobs_active`（部分唯一索引） | 已占用（2026-12-02 落地，`SCHEMA_VERSION=4`） |
| `0005` | P0-6 | `idx_files_path_mtime` | 已占用（2026-12-03 占位空迁移，`SCHEMA_VERSION=5`） |
| `0006` | P1-1 | 既有 `tags` / `photo_tags` 增量加列与索引 | 已占用（2026-12-03 落地，`SCHEMA_VERSION=6`） |
| `0007` | P1-3 | `photos.dominant_color/color_bucket/color_version` + 回填状态表 | 已占用（2026-12-04 落地，`SCHEMA_VERSION=7`） |
| `0008` | P1-6 | `dedupe_actions` / `dedupe_action_targets` + 移除标记 | 已占用（2026-12-04 落地，`SCHEMA_VERSION=8`） |
| `0009` | P1-8 | `photos.xmp_synced_at` | 已占用（2026-12-04 落地，`SCHEMA_VERSION=9`） |
| `0010` | P2-1 | `archive_rules` / `archive_actions` / `archive_action_targets` 三表 | 已占用（2026-12-04 落地，`SCHEMA_VERSION=10`） |
| `0011` | 缺陷修复（入队死循环） | `idx_jobs_abandoned` 部分索引，为入队闸门的「已放弃任务」探测兜住 12 万行扫描 | 已占用（2026-12-07 落地，`SCHEMA_VERSION=11`） |
| `0010+` | 先到先得 | 新增前必须在 `TASKS.md` 里登记 | — |

P1 扩展规范与 P0 共用本契约层：命名、错误、事件、连接并发、前端约定、验证命令、勾选规则一律引用本文，不在 P1 各目录重复定义。

### 5.4 P1 专项约束（2026-12-03 深度评审修订）

1. **既有表优先增量迁移**：`tags` / `photo_tags` 已由 0001 创建，P1-1 只加列/索引，禁止重复建表或重建表。
2. **迁移原子性按迁移承诺**：0006–0009 各自的 DDL、加列、`user_version` 必须在单事务内；不得把含 `PRAGMA journal_mode=WAL` 的 0001 强行包进事务。
3. **去重可见性统一**：P1-6 提供照片可见性 SQL；分页、年份、统计、OCR、语义、人物、P1-4 筛选必须复用。exact 操作 `files.id`，similar 操作 `photos.id`。
4. **日期筛选语义**：`taken_from/taken_to` 只接受 `YYYY-MM-DD`，按 `substr(taken_at,1,10)` 包含两端比较，不混用时区转换。
5. **删除操作二次确认**：删标签、批量去标、去重 apply/undo、XMP 开启/写回/导入均需服务端 `confirm=true`；取消/Esc/遮罩零调用。
6. **新增依赖**：P1-8 候选 `quick-xml=0.39.4`、`atomicwrites=0.4.4` 均为 MIT；实现前完成依赖核查并更新 `THIRD_PARTY_NOTICES.md`，不允许绕过核查直接加入。

新增迁移的固定动作，缺一不可：

1. 新建 `migrations/000N_<snake_name>.sql`；
2. `db.rs` 加 `pub const MIGRATION_000N: &str = include_str!("../../migrations/000N_....sql");`；
3. `run_migrations` 加 `if current < N { ... }` 分支；
4. `SCHEMA_VERSION` 改 `N`；
5. 补一个 `migration_000N_upgrade_from_v{N-1}_keeps_data` 单测（照 `db.rs` 现有 3 个迁移测试的写法）。

### 5.2 允许的 DDL

| 允许 | 禁止 |
|---|---|
| `CREATE TABLE IF NOT EXISTS` | `DROP TABLE` |
| `CREATE INDEX IF NOT EXISTS` | `DROP COLUMN`（SQLite 版本相关，一律不用） |
| `ALTER TABLE ... ADD COLUMN` | 重建表（`CREATE new + INSERT SELECT + DROP old + RENAME`） |
| `CREATE VIRTUAL TABLE IF NOT EXISTS` | — |

**重建表是硬禁止**：`face_person.person_id` 外键带 `ON DELETE CASCADE`，重建父表会连带清空用户命名的人物簇。

### 5.3 幂等要求

每个迁移文件必须能被重复执行而不报错、不重复插入。SQLite 的 `ALTER TABLE ADD COLUMN` 不支持 `IF NOT EXISTS`，因此加列前必须用 `db::table_has_column` 判断（`db.rs:60` 已有该函数，照抄用法）。

---

## 6. 连接与并发约定

| 场景 | 用法 |
|---|---|
| 普通命令 | `state.conn`（`Mutex<Connection>`，`busy_timeout=5000`） |
| 长时间批量任务（扫描 / runner） | `open_scan_conn(&state)` 独立连接，`busy_timeout=15000`，**不整段持有主连接锁** |
| 只读高频查询 | 仍走 `state.conn`，但锁范围要短（拿到数据立刻释放） |

现有教训：`scan_directory` 曾整段持有 `state.conn`，导致扫描期间切人物相册排队。改独立连接后 100ms 就绪。**新的长任务一律照此办理。**

所有写操作走 P0-3 的 `db::with_retry`（`SQLITE_BUSY` / `SQLITE_LOCKED` 退避 50/150/400ms 重试 3 次）。读操作在 WAL 下不会 BUSY，不需要包。

---

## 7. 前端约定

| 项 | 约定 |
|---|---|
| 组件文件 | `src/components/<PascalCase>.vue`（`FaceAlbum.vue`、`IndexHealth.vue`） |
| 主界面逻辑 | 暂留 `src/App.vue`（已较大，新增逻辑优先拆组件） |
| 纯函数 | 抽到 `src/*.ts` 并可单测（先例：`src/searchRank.ts`） |
| 样式 | 组件内 `<style scoped>`；全局变量在 `App.vue` 的 `:root` |
| 主题 | 亮/深双主题，**全部色值走 token**：亮色定义在 `App.vue` 的 `:root`，深色在 `:root[data-theme="dark"]`，组件里禁止出现 `#hex` / `rgb()` 字面量（`npm run test:theme-tokens` 拦截）。token 分四类：随主题变的表面/描边/文字（`--bg --panel --panel-raised --sunken --subtle --line --line-soft --line-strong --text --muted --dim --faint`）、语义色（`--accent* --info* --ok* --warn* --danger* --violet-text`）、固定深色层（照片角标 `--pill-*`、查看器舞台 `--stage-*`、`--toast-bg`、`--wash-*` 白色叠加）、数据语义色卡（`--sw-*`，照片色彩标签）。新色值先加 token 再使用；亮色基线仍为正文 `#1f2328`、次要 `#6b7280`、边框 `#e5e7eb`、强调 `#2563eb` |
| 主题切换 | 用户显式选择，存 `localStorage` 的 `lumina.theme`，**不跟随系统**；纯逻辑在 `src/themeLogic.ts`（`npm run test:theme`），`main.ts` 挂载前贴 `data-theme`（深色偏好下首个内容帧即深色，实测约 79ms），`getCurrentWindow().setTheme()` 同步原生标题栏（需 `capabilities/default.json` 里的 `core:window:allow-set-theme`，缺权限会静默失败） |
| 大列表 | DOM 节点 ≤ 300（P0-4 红线），禁止 `v-for` 渲染全量 |
| 调用后端 | 统一 `invoke`，错误必须 `try/catch` 并转成用户可读文案，不得只 `console.error` |

---

## 8. 验证命令（DoD 的唯一口径）

任何一条 P0 交付前，以下 5 条必须全部通过，且把**真实输出**贴进对应 `TASKS.md` 的完成记录：

```bash
# 1. Rust 单测（2026-12-02 基线 100 项，只许增不许减）
cd src-tauri && cargo test --lib

# 2. Rust 静态检查：0 error 0 warning
cd src-tauri && CARGO_INCREMENTAL=0 cargo check --lib

# 3. 前端构建
npm run build

# 4. 前端纯函数单测（现有 searchRank 12 项）
npm run test:rank

# 5. 前端 LRU 单测（P0-4 交付；package.json 的 test:lru 脚本）
npm run test:lru
```

> 第 5 条由 P0-4 的 T2.2 负责加到 `package.json`。在 P0-4 落地之前，本条记为「不适用」而不是跳过不提。

⚠️ `cargo` 增量编译目录的锁文件在部分环境会报 `拒绝访问 os error 5`，那是环境告警不是代码 warning。**以 `CARGO_INCREMENTAL=0` 的结果为准**。

真机验证必须走**真实运行**：不接受的替代品——"应该没问题"、"逻辑上是对的"、手写截图、编造日志。

---

## 9. 文档勾选与状态约定

`TASKS.md` 用 GitHub 任务列表语法，只有两种状态：

```markdown
- [ ] 未开始 / 进行中
- [x] 已完成（**必须**在同一行末尾补 `（验证：<证据>）`）
```

`SPEC.md` 头部的「状态」字段流转：`草案` → `已评审` → `实现中` → `已验收`。改状态必须同时改 `specs/README.md` 的清单表，两处不一致视为未完成。
