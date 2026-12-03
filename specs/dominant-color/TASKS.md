# 主色提取与回填 — 任务分解

> 关联规范：SPEC.md（主文档）· DESIGN.md（设计决策）· CONTRACT.md（契约）· TESTPLAN.md（验收）

| 当前进度 | **16 / 16** |
|---|---|

## 依赖

- **T0** 阶段 0 复核（缩略图接入点 + image API + 全量基线）
- **T1** 阶段 1 提取算法（HSL + 缩放 + 直方图）
- **T2** 阶段 2 回填状态机
- **T3** 阶段 3 接线与验收

跨任务依赖（DAG）：
- T0.x → T1.x
- T1.x → T2.x
- T2.x → T3.x

## 阶段 0：复核与基线（T0）

- [x] **T0.1** 复核 `scanner::index_one` 缩略图生成，确认增量读取点 — 验证：复核记录
  - **产出**：`index_one` 在事务提交后生成缩略图（`engine.generate` → `INSERT OR REPLACE thumbnails`），
    其后接 `ensure_phash`。主色接入点定为**缩略图生成块之后、ensure_phash 之前**：
    未变化的快速路径在上面已 `return Ok(false)`，走到这里必是新照片/内容变化。
    缩略图失败则回退原图（`from_path(thumb).or_else(from_path(orig))`），两路失败不写颜色、不影响入库。
- [x] **T0.2** 确认 `image` crate resize API 与现有性能埋点方式 — 验证：复核记录
  - **产出**：`image 0.25` 已启用 `["jpeg","png"]`，`resize_exact(w, h, FilterType::Triangle)` 可直接用
    （`thumbnail.rs` 同款）。性能埋点复用 `crate::log_duration!("color_one", ...)` 宏（与 `index_one` 同格式，
    `scripts/perf-report.py` 可聚合）。无需新依赖。
  - **备注（实测发现）**：debug profile 下 `image`/`zune-jpeg` 无优化，color_one P95 虚高到 30ms 卡线；
    在 `Cargo.toml` 加 `[profile.dev.package.image]` 等 6 个解码 crate 的 `opt-level = 3`
    （只影响 dev/test，release 本就 -O），实测 P95 降至 3ms。

## 阶段 1：提取算法（T1）

- [x] **T1.1** 实现 HSL 归一化函数（0–360、0–1、0–1） — 验证：`cargo test`
- [x] **T1.2** 实现 `from_dynamic_image(img) -> (String, &'static str)`：先按比例缩到最长边 32px（宽高不同步缩放），再 4bit/通道量化 4096 桶 — 验证：`cargo test`
- [x] **T1.3** 单测：TC-I2a（纯红/蓝/灰/近黑/近白）、TC-I2b（8 色边界含 345/15 红）；TC-I3a（70%绿+30%蓝 归 green）、TC-I3b/I3c（1024×768、768×1024 纯色 → 精确 hex） — 验证：`cargo test`
  - **产出**：`dominant_color.rs::color_tests` 2 个测试。I3 的非正方形用例钉死"除数必须用实际
    `width*height`（缩放后 32×24=768 而非 1024）"——除错则纯色均值偏暗、hex 不精确。
    I2 的 8 色边界用例：`bucket_for` 用 `h < 15 || h >= 345 → red` 的开闭区间覆盖环绕。
- [x] **T1.4** 迁移 0007：SQL 放建表/索引/初始行，三列由 `table_has_column` 守卫 ALTER — 验证：`cargo test`
  - **产出**：`migrations/0007_dominant_color.sql`（`color_backfill_state` / `color_backfill_items`
    / `idx_color_backfill_status` / 初始行，全部 `IF NOT EXISTS`/`OR IGNORE`）；
    `db.rs` 加 `MIGRATION_0007` 常量、`SCHEMA_VERSION` 6→7、`current < 7` 分支（批次→守卫加列→版本→commit，
    与 0006 同构）。
- [x] **T1.5** I1 迁移测试：v6→v7 加 3 列、2 状态表，幂等且数据不丢，失败回滚 — 验证：`cargo test`
  - **产出**：`db.rs::migration_0007_from_v6_adds_color_schema`。新增 `open_v6()` fixture
    （批次 1–6 + 0006 三列守卫 ALTER，复刻真实 v6）。故障注入用**独立 fresh v6 连接**
    预建同名占位表撞索引名 → 断言版本停 6、半成品表/列均回滚、清障后升 7。
    （首版注入打在已迁移的连接上，索引已存在导致占位表建表即失败——按 0006 测试模式改用 fresh 连接。）

## 阶段 2：回填状态机（T2）

- [x] **T2.1** 实现 items 初始化、批处理、状态更新、remaining 计算 — 验证：`cargo check`
- [x] **T2.2** I4 单测：20 张（含 missing/损坏）计数和 = 20，重复调用不重做成功项 — 验证：`cargo test`
- [x] **T2.3** I5 单测：取消后 pending 保留，再次调用从剩余项继续；remaining 最终归零 — 验证：`cargo test`
- [x] **T2.4** 定义 `ColorBackfillResult` / `ColorReport` 结构 — 验证：`cargo check`
  - **产出**（T2.1–T2.4 合并）：`dominant_color.rs` 状态机——
    `ensure_items`（`INSERT OR IGNORE … WHERE dominant_color IS NULL`）、
    `next_item`（pending 优先，`retryFailed` 时附带 `attempts < 3` 的 failed，按 photo_id 排序）、
    `remaining`（pending + 可重试 failed）、`process_one`（缩略图优先回退原图，每张短事务写两处；
    原图缺失/不存在 → skipped，两路解码失败 → failed + error_msg 截断 500）、
    `backfill_colors`（limit 非法先校验零副作用；每张前检查 `is_cancelled`，取消只停循环不删 pending）。
    I4：`backfill_colors_counts_every_photo`（18+1+1=20，二跑 processed=0，retryFailed 跑到 attempts=3 归零）；
    I5：`backfill_colors_cancel_and_resume`（100 张，30 张后取消 → pending=70 保留 → 续跑归零 → 100 done）；
    另加 `backfill_rejects_bad_limit`（0/2001 → Err 且 items 不初始化）。

## 阶段 3：接线与验收（T3）

- [x] **T3.1** 实现 `backfill_colors` / `cancel_color_backfill` / `color_report` 命令 + AppState 取消标志 — 验证：`cargo check`
  - **产出**：`commands.rs` 3 个命令（回填 async + 独立连接不占主锁、取消只置 `color_cancel`、报告 sync 短锁）；
    `AppState.color_cancel: Arc<AtomicBool>`（build_state 初始化 false）；`lib.rs` 注册。
    **取消残留**：`backfill_colors` 入口先清标志，避免上一轮取消立刻打断新一轮。
- [x] **T3.2** `scanner::index_one` 增量写主色（缩略图优先，失败回退原图，不影响入库） — 验证：`cargo test`
  - **产出**：缩略图块后插入 `color_one` 埋点 + `from_path(thumb).or_else(from_path(orig))` →
    `UPDATE photos` 三列；两路失败静默跳过（与缩略图同策略，回填命令兜底）。
- [x] **T3.3** I6 性能测试：真实扫描 20 张 + perf 日志聚合 — 验证：覆盖率 20/20、P95<30ms
  - **产出**：`perf_e2e.rs` 扩断言——`color_report` total/with_color=20、remaining=0、色桶和=20；
    20 条 `op=color_one` 解析 → 排序取 P95。**实测：min=2 p50=2 p95=3 max=3 ms**（远低于 30ms 线）。
- [x] **T3.4** 前端 `ColorBackfillResult`/`ColorReport` interface + contract/hardening 契约 — 验证：`npm run test:contract` + `cargo test --test hardening`
  - **产出**：`App.vue` 两 interface、`contract.test.mjs` PAIRS +2、`hardening.rs` CONTRACT_SNAPSHOTS +2
    与 `contract_snapshot_color_backfill` 测试。
- [x] **T3.5** 全量回归 + check-specs — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`
  - **产出**（全部真跑）：

```text
cargo test --lib dominant_color::  → 5 passed; 0 failed
cargo test --lib db::              → 18 passed; 0 failed
cargo test --lib                   → 208 passed; 0 failed; finished in 1.10s
cargo test --test hardening        → 11 passed; 0 failed
cargo test --test perf_e2e         → 1 passed（color_one: min=2 p50=2 p95=3 max=3 ms）
npm run test:contract              → # pass 2, # fail 0
node scripts/check-specs.mjs       → ✅ 14 个功能目录，0 个警告
cargo check --lib                  → exit=0，无 warning
bash scripts/test-all.sh (Git Bash) → 通过 12 组，失败 0 组 ✅
```

## 完成记录（2026-12-04）

**范围**：`migrations/0007_dominant_color.sql`（新增）、`db.rs`（+109）、`dominant_color.rs`（新增 ~560 行）、
`commands.rs`（+62）、`lib.rs`（+5）、`scanner.rs`（+15）、`Cargo.toml`（dev profile 解码链 opt-level）、
`App.vue`（+13）、`tests/contract.test.mjs`（+2）、`tests/hardening.rs`（+42）、`tests/perf_e2e.rs`（+30）。

**验收映射**：I1（迁移，db 单测）→ I2/I3（算法，color_tests）→ I4/I5（状态机，backfill_tests）→
I6（性能，perf_e2e）→ 契约（contract + hardening）——**12 条 TESTPLAN 用例全部由自动化覆盖，
本模块无 UI，无真机用例**（TESTPLAN §4 颜色筛选真机归 P1-4）。

**关键决策与踩坑**：
1. **I6 P95 卡线**：debug 下 image 解码链无优化，首跑 P95=30ms 恰好压线失败。
   处置不是放宽阈值，而是给 6 个解码 crate 加 dev opt-level——测的是算法真实性能，不是编译器性能。
2. **I1 故障注入**：首版在已迁移的连接上注入，索引已建成导致占位表 `CREATE TABLE` 即报错
   （错误虽含目标名但断言链错位）。改为独立 fresh v6 连接，回滚断言（表/列/版本三无）才真实有效。
3. **retryFailed 轮次语义**：一次 `backfill_colors(retry_failed=true)` 会把 failed 连续重试到
   `attempts=3`（终止条件），不是每轮只重试一次——I4 断言按此写。
4. **取消残留**：`backfill_colors` 入口必须先清 `color_cancel`，否则上一轮取消会让下一轮第一张就停。

**SPEC §7 验收项**：I1–I6 全覆盖；TS/Rust 契约 2 类型双侧钉死；全量回归 12 组 0 失败。
