# TASKS · 标签数据模型与迁移（P1-1）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 当前进度 | **11 / 11** |
| 迁移编号占用 | **0006**（独占） |
| 依赖 | 无 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [x] **T0.1** 复核 0001 的 `tags` / `photo_tags` 实际 DDL，确认只加列不建表 — `migrations/0001_init.sql` — 验证：贴出两表定义
- [x] **T0.2** 复核 `run_migrations` 与 `table_has_column`，确定事务插入点 — `src-tauri/src/db.rs` — 验证：贴出当前分支

## 阶段 1 · 迁移实现

- [x] **T1.1** 新建 `migrations/0006_tag_schema.sql`（两个索引） — `migrations/0006_tag_schema.sql` — 验收 G1 — 验证：内存库执行成功
- [x] **T1.2** `db.rs` 加常量、0006 事务、三个加列守卫、`SCHEMA_VERSION=6` — `src-tauri/src/db.rs` — 依赖 T1.1 — 验收 G1/G3 — 验证：`cargo check --lib`
- [x] **T1.3** G1/G3 单测：列/索引/版本齐全 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`cargo test --lib migration_0006_`
- [x] **T1.4** G2/G5 单测：预置标签与关联，重复迁移后逐字段比对 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：数据不丢
- [x] **T1.5** G4 单测：双向级联仍正常 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`photo_tags_cascade_both_directions`
- [x] **T1.6** G6 故障注入：制造索引失败，断言列/索引/版本全部回滚 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`migration_0006_rolls_back_on_failure`

## 阶段 2 · 回归

- [x] **T2.1** `hardening.rs` 迁移链扩到 v6，跑两遍并 `integrity_check` — `src-tauri/tests/hardening.rs` — 依赖 T1.2 — 验收 G1/G2 — 验证：`cargo test --test hardening migration_chain`
- [x] **T2.2** 启动 E2E 使用 v6 临时库，冷/温启动不退化 — `src-tauri/tests/startup_e2e.rs` — 依赖 T2.1 — 验证：启动测试通过
- [x] **T2.3** 全量回归 + 规范校验 — 仓库根 — 依赖 T2.1/T2.2 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| G1 | T1.1/T1.3/T2.1 | 迁移测试 |
| G2 | T1.4/T2.1 | 幂等测试 |
| G3 | T1.3 | 版本断言 |
| G4 | T1.5 | 级联测试 |
| G5 | T1.4 | 数据比对 |
| G6 | T1.6 | 故障注入 |

## 完成记录

> T0.1–T0.2、T1.1–T1.6、T2.1–T2.3 全部完成（2026-12-03）。本 spec 11/11 收口。

**T0.1** `migrations/0001_init.sql` 已有 `tags(id, name UNIQUE, kind DEFAULT 'auto', source, confidence)` 与 `photo_tags(photo_id, tag_id, confidence, source, PK, 双向 ON DELETE CASCADE)`。0006 不建表。

**T0.2** 原 `run_migrations` 在 0005 之后统一 `PRAGMA user_version = SCHEMA_VERSION`（当时为 5）。0006 改为单独事务：索引 → 三个 `table_has_column` 守卫 → `user_version=6` → commit。`StartupError::Database` 在代码里不存在；失败仍返回 `rusqlite::Error`，`startup.rs` 映射为 `migrationFailed`。

**T1.5** 仓库里没有既有的 `photo_tags_cascade_both_directions`，本次在 `db.rs` 新增该测试（v5 预置关联 → 升到 v6 → 删 tag / 删 photo）。

真实输出（2026-12-03，`src-tauri`）：

```
cargo test --lib migration_0006_
running 3 tests
test db::tests::migration_0006_is_idempotent_and_keeps_data ... ok
test db::tests::migration_0006_from_v5_extends_tag_schema ... ok
test db::tests::migration_0006_preserves_existing_tags ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 188 filtered out; finished in 0.02s

cargo test --lib photo_tags_cascade_both_directions
running 1 test
test db::tests::photo_tags_cascade_both_directions ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 190 filtered out; finished in 0.01s

cargo check --lib
Finished `dev` profile [unoptimized + debuginfo] target(s) in 12.89s
```

未跑：无。`hardening.rs` 断言、全量回归与 G6 故障注入已在 T2.1–T2.3 / T1.6 完成，见下。

**T1.6** G6 故障注入。在 v5 库里预建与**第二条**索引同名的表 `idx_photo_tags_tag` —— `CREATE INDEX IF NOT EXISTS` 只跳过同名索引、不识别同名表，第二条索引即报错 `there is already a table named idx_photo_tags_tag`。选第二条而非第一条是刻意的：此时 `idx_tags_name` 已写入事务，它必须随回滚一并消失，才是「事务回滚」的实证，而非只断言根本没执行到的步骤。断言四件事：`user_version` 停在 5、两条索引均不存在、三个新列未加、tags/photo_tags 表与数据完好；最后清除故障条件重跑，确认能正常升到 v6（回滚不留不可恢复状态）。

真实输出（2026-12-03，`src-tauri`）：

```
cargo test --lib migration_0006_
running 4 tests
test db::tests::migration_0006_rolls_back_on_failure ... ok
test db::tests::migration_0006_from_v5_extends_tag_schema ... ok
test db::tests::migration_0006_is_idempotent_and_keeps_data ... ok
test db::tests::migration_0006_preserves_existing_tags ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 188 filtered out; finished in 0.03s
```

**T2.1** `hardening.rs` 迁移链断言 `user_version == 5` → `6`（L298 空库迁移后、L309 重复迁移后），测试注释 `v0 → v5` → `v0 → v6`。`integrity_check`、行数/字段不丢断言保持不变；未新增 0006 专属用例（G1/G5 已在 `db.rs` 单测，G6 见上方 T1.6）。

**T2.2** `startup_e2e.rs` 经 `db::run_migrations` 建临时库，升级后自动到 v6，**无需改代码**；只验证冷/温启动不退化，不做精确耗时断言。

**T2.3** 全量回归 + 规范校验，12 组全过、0 失败。

真实输出（2026-12-03，`src-tauri` / 仓库根）：

```
cargo test --test hardening migration_chain
running 1 test
test migration_chain_is_idempotent_and_preserves_data ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 8 filtered out; finished in 0.01s

cargo test --test startup_e2e
running 2 tests
test cold_start_empty_db_under_3s ... ok
test warm_start_300_photos_under_3s ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s

node scripts/check-specs.mjs
跨规范任务依赖 6 条，均已解析
specs/ 规范集校验 — 检查了 14 个功能目录（crash-recovery-and-wal、dedupe-operations、dedupe-ui、dominant-color、failure-visibility-and-retry、file-watcher-incremental-index、index-diagnostics-and-rebuild、multi-filter、nightly-face-backfill、tag-crud、tag-schema、task-queue-and-resume、virtual-scroll-and-paging、xmp-sidecar）
✅ 全部通过（14 个功能目录，0 个警告）

bash scripts/test-all.sh
== L1-Rust lib 单测 ==                ✅ lib 单测全过（191 passed）
== L1-Rust 加固集成测试 ==            ✅ 加固测试全过（9 passed）
== L1-Rust 启动性能 E2E ==            ✅ 启动性能全过（2 passed）
== L1-Rust 性能埋点 E2E ==            ✅ 性能埋点全过（1 项，证据 C:\t\evidence\perf-sample.log）
== L2-前端纯逻辑 + 契约交叉校验 ==   ✅ test:rank / test:lru / test:logic / test:contract
== L1-真实模型 E2E（CLIP / OCR / 人脸） ==  ✅ 全部模型 E2E 通过（含 13 项真实模型链路，无跳过）
== L1-真机监听 E2E（TC-F1/F2/F4） ==  ✅ 真机监听全过（3 passed）
== 静态：规范与环境 ==                ✅ check-specs.mjs  ✅ doctor.sh
===================================
通过 12 组，失败 0 组
✅ 全功能自动化测试通过
```

> 注意：`test-all.sh` 必须用 **Git Bash** 跑（`C:\Program Files\Git\bin\bash.exe`）。在 PowerShell 直接 `bash scripts/test-all.sh` 时，`bash` 会解析到 WSL 的 bash，脚本进 `/mnt/c/...` 环境，因文件系统与工具链差异导致 8 组假红（模型路径、target 缓存、大小写敏感），并非代码问题。
