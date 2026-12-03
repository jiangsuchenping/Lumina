# TASKS · 去重决策与撤销闭环（P1-6）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 当前进度 | **16 / 16** |
| 迁移编号占用 | **0008**（独占） |
| 依赖 | 无 |
| 最后更新 | 2026-12-04 |

---

## 阶段 0 · 前置

- [x] **T0.1** 复核 `DuplicateGroup` / `SimilarGroup` 真实字段与分组 SQL，确认 exact 是文件粒度 — `src-tauri/src/commands.rs` — 验证：`photos.content_hash UNIQUE` + `index_one` 按 content_hash 复用 photo_id，exact 组实为一 photo 多文件（见 L7 真实扫描测试）
- [x] **T0.2** 列出所有照片视图查询点，登记需接入可见性 SQL 的位置 — `src-tauri/src/*.rs` — 验证：清单为 `list_photos`/`list_photos_page`/`list_years`/`photo_offset_for_year`/`stats`（scanner）、`search_text_in_image`（ocr_store）、`search_text`（commands）、`search_by_name`（commands）、`load_face_album`（face_store），L6 测试逐视图断言

## 阶段 1 · 迁移与分组契约

- [x] **T1.1** 新建 `migrations/0008_dedupe_actions.sql`（两张表 + 索引） — `migrations/0008_dedupe_actions.sql` — 验收 L2/L4 — 验证：内存库执行成功（migration 测试全过）
- [x] **T1.2** `db.rs` 加迁移常量、事务分支、两个加列守卫、`SCHEMA_VERSION=8` — `src-tauri/src/db.rs` — 依赖 T1.1 — 验证：`cargo check --lib` 通过
- [x] **T1.3** 迁移测试：v7→v8、重复执行、数据保留、故障回滚 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`cargo test --lib migration_0008_` 通过（`migration_0008_from_v7_adds_dedupe_schema`）
- [x] **T1.4** 扩展 `DuplicateGroup.files`，保留 `paths`，更新契约快照 — `src-tauri/src/commands.rs`、`src-tauri/tests/hardening.rs` — 验收 L7/L8 — 验证：`cargo test --test hardening contract` 7 passed

## 阶段 2 · 后端 core

- [x] **T2.1** `dedupe.rs` 定义类型、分组键、成员校验、活跃重叠检查 — `src-tauri/src/dedupe.rs` — 验收 L5 — 验证：`cargo check --lib` 通过
- [x] **T2.2** 实现 `apply_core`：exact 写 files、similar 写 photos，事务内写 action/targets — `src-tauri/src/dedupe.rs` — 依赖 T2.1 — 验收 L2/L4 — 验证：`cargo test --lib dedupe_` 11 passed
- [x] **T2.3** 实现 `undo_core` / `history_core`，undo 做其他活跃引用检查 — `src-tauri/src/dedupe.rs` — 依赖 T2.1 — 验收 L4/L5 — 验证：`cargo test --lib dedupe_` 11 passed（含 `dedupe_rejects_overlap_and_double_undo`）
- [x] **T2.4** L1/L5 单测：confirm 硬门槛、重叠拒绝、重复 undo 拒绝 — `src-tauri/src/dedupe.rs` — 依赖 T2.2/T2.3 — 验证：`cargo test --lib dedupe_` 11 passed

## 阶段 3 · 视图与命令

- [x] **T3.1** 实现统一可见性 SQL 与主文件路径回退 — `src-tauri/src/dedupe.rs` — 依赖 T1.2 — 验收 L3/L6 — 验证：`photo_visible_where` / `visible_file_path_select` / `visible_photo_ids`，L6 测试通过
- [x] **T3.2** 接入分页/年份/统计/OCR/语义/人物视图 — `scanner.rs`、`ocr_store.rs`、`vector_store.rs`、`face_store.rs` — 依赖 T3.1 — 验收 L6 — 验证：`dedupe_removed_hidden_from_all_views` 通过（分页/年份/统计/OCR/语义/人物 6 视图 + undo 恢复）
- [x] **T3.3** L2/L3/L4/L7 单测：真实扫描造 exact 组、部分/全部隐藏、similar 恢复、原图 SHA256 — `src-tauri/src/dedupe.rs`、`src-tauri/tests/` — 依赖 T2.2/T3.2 — 验证：`cargo test --lib dedupe_` 11 passed，L2 SHA256 前后一致、L7 真实扫描 3 相同 PNG 得 1 photoId/3 fileId
- [x] **T3.4** `commands.rs` 3 命令 + `lib.rs` 注册 — `src-tauri/src/commands.rs`、`src-tauri/src/lib.rs` — 依赖 T2.3 — 验证：`cargo check --lib` 通过，`cargo test --lib` 220 passed

## 阶段 4 · 收口

- [x] **T4.1** 前端 TS interface + `contract.test.mjs` + `hardening.rs` 双向校验 — `src/`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 依赖 T1.4/T3.4 — 验收 L8 — 验证：`node tests/contract.test.mjs` 2/2 pass、`cargo test --test hardening contract` 7 passed
- [x] **T4.2** 全量回归与规范校验 — 仓库根 — 依赖 T4.1 — 验证：`& "C:\Program Files\Git\bin\bash.exe" scripts/test-all.sh` 全组 0 失败、`node scripts/check-specs.mjs` 0 error 0 warning（输出见完成记录）

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| L1 | T2.4 | confirm 单测 |
| L2 | T1.1/T1.2/T2.2/T3.3 | exact 部分隐藏 + SHA256 |
| L3 | T3.1/T3.3 | exact 全部隐藏 |
| L4 | T2.2/T2.3/T3.3 | similar undo |
| L5 | T2.1/T2.4 | 重叠与重复 undo |
| L6 | T3.1/T3.2 | 全视图测试 |
| L7 | T1.4/T3.3 | 真实扫描造数 |
| L8 | T4.1 | 契约双向测试 |

## 完成记录

> 实现时贴真实命令输出，禁止编造。

- **阶段 0（T0.1/T0.2）**：确认 `photos.content_hash UNIQUE` + `index_one` 按 hash 复用 photo_id → exact 组是「一 photo 多文件」，操作粒度 `files.id`；可见性查询点清单见 T0.2 验证行。
- **阶段 1（T1.1–T1.4）**：迁移 0008（两表 + 两索引，全 IF NOT EXISTS）+ `SCHEMA_VERSION=8` + v7→v8 分支与 `dedupe_removed` 双列守卫；`DuplicateGroup.files` 落地，契约快照同步。
- **阶段 2（T2.1–T2.4）**：`src-tauri/src/dedupe.rs` 落地 apply/undo/history 三 core，confirm 硬门槛、组成员校验、活跃重叠拒绝、undo 二次引用检查。

真实命令输出（2026-12-04）：

```text
cargo test --lib dedupe_
test result: ok. 11 passed; 0 failed

cargo test --lib
test result: ok. 220 passed; 0 failed

cargo test --test hardening contract
test result: ok. 7 passed; 0 failed

node tests/contract.test.mjs
# 2/2 pass

node scripts/check-specs.mjs
✅ 全部通过（14 个功能目录，0 个警告）
```

- **阶段 3（T3.1–T3.4）**：`photo_visible_where` / `visible_file_path_select` / `visible_photo_ids` 统一可见性 SQL，接入 scanner 5 查询 + OCR + 语义 + 按名 + 人物相册；`dedupe_apply` / `dedupe_undo` / `dedupe_history` 三命令注册。L2（SHA256 前后一致、主路径切换）/ L3（全部隐藏→四视图 0→undo 恢复）/ L4（similar 往返、tags/faces/embeddings 行数不变）/ L6（6 视图隐藏 + undo 恢复）/ L7（真实扫描 3 相同 PNG → 1 photoId/3 fileId）自动化全过。
- **阶段 4（T4.1/T4.2）**：前端 6 个 TS interface + `contract.test.mjs` 6 对 + `hardening.rs` 6 快照三向对齐；全量回归（2026-12-04，Git Bash 真跑）：

```text
== L1-Rust lib 单测 ==            ✅ lib 单测全过（220 passed）
== 加固集成测试 ==                 ✅ 加固测试全过（12 passed）
== 启动性能 E2E ==                ✅ 启动性能全过（2 passed）
== 性能埋点 E2E ==                ✅ 性能埋点全过（1 项）
== L2-前端纯逻辑 + 契约交叉校验 ==  ✅ test:rank / test:lru / test:logic / test:contract
== 真实模型 E2E ==                ✅ 全部模型 E2E 通过（13 项，无跳过）
== 真机监听 E2E ==                ✅ 真机监听全过（3 passed，TC-F1/F2/F4）
== 静态：规范与环境 ==             ✅ check-specs.mjs / doctor.sh
===================================
通过 12 组，失败 0 组
✅ 全功能自动化测试通过（exit=0）
```
